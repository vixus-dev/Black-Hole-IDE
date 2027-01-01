use super::types::{
    ExtractProgress, ToolCancelHandle, ToolError, ToolExtractor, ensure_not_link, ensure_safe_dir,
    is_link_or_reparse,
};
#[cfg(windows)]
use crate::runtime::ProcessJob;
use crate::runtime::configure_child_command;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const MAX_TAR_ENTRIES: usize = 100_000;
const MAX_LISTING_BYTES: usize = 32 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_STDERR_READ_BYTES: usize = 32 * 1024;
const LISTING_TIMEOUT: Duration = Duration::from_secs(60);

static TAR_SIDECAR_SEQ: AtomicU64 = AtomicU64::new(1);

/// Extrator de produção baseado no binário `tar` do sistema operacional com validação rígida.
#[derive(Clone, Debug, Default)]
pub struct SystemTarExtractor;

impl SystemTarExtractor {
    pub fn new() -> Self {
        Self
    }
}

struct ManagedTarChild {
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<ProcessJob>,
}

impl ManagedTarChild {
    fn new(child: Child) -> Self {
        #[cfg(windows)]
        let job = ProcessJob::attach(&child);
        Self {
            child: Some(child),
            #[cfg(windows)]
            job,
        }
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        let status = child.try_wait()?;
        if status.is_some() {
            self.child = None;
        }
        Ok(status)
    }

    fn terminate_and_wait(&mut self) {
        #[cfg(windows)]
        if let Some(job) = self.job.as_ref() {
            let _ = job.terminate();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ManagedTarChild {
    fn drop(&mut self) {
        self.terminate_and_wait();
    }
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl ToolExtractor for SystemTarExtractor {
    fn extract(
        &self,
        archive_path: &Path,
        dest_dir: &Path,
        cancel: &ToolCancelHandle,
        on_progress: &mut dyn FnMut(ExtractProgress),
    ) -> Result<(), ToolError> {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        ensure_not_link(archive_path, "arquivo tar.gz").map_err(ToolError::Io)?;
        if !archive_path.is_file() {
            return Err(ToolError::ExtractionFailed(format!(
                "Arquivo de pacote não encontrado: {}.",
                archive_path.display()
            )));
        }
        ensure_safe_dir(dest_dir).map_err(ToolError::Io)?;

        let total_entries = prevalidate_tar_archive(archive_path, cancel)?;
        on_progress(ExtractProgress {
            total_entries: Some(total_entries),
        });

        run_tar_extract(archive_path, dest_dir, cancel)?;
        verify_extracted_tree_safe_with_cancel(dest_dir, cancel)?;

        on_progress(ExtractProgress {
            total_entries: Some(total_entries),
        });
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ListingMode {
    Paths,
    Verbose,
}

fn prevalidate_tar_archive(archive: &Path, cancel: &ToolCancelHandle) -> Result<usize, ToolError> {
    let entries = run_tar_listing_streaming(archive, ListingMode::Paths, cancel)?;
    let _ = run_tar_listing_streaming(archive, ListingMode::Verbose, cancel)?;
    Ok(entries)
}

fn run_tar_listing_streaming(
    archive: &Path,
    mode: ListingMode,
    cancel: &ToolCancelHandle,
) -> Result<usize, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let flag = match mode {
        ListingMode::Paths => "-tf",
        ListingMode::Verbose => "-tvf",
    };

    let (stderr_file, stderr_guard) = create_sidecar_stderr(archive, "tar-list-stderr")?;
    let mut cmd = Command::new(resolve_tar_binary());
    configure_child_command(&mut cmd);
    cmd.arg(flag)
        .arg(archive)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr_file));

    let child = cmd.spawn().map_err(|e| {
        ToolError::ExtractionFailed(format!(
            "Falha ao executar tar ({flag}) em {}: {e}.",
            archive.display()
        ))
    })?;
    let mut managed = ManagedTarChild::new(child);
    let stdout = managed
        .child
        .as_mut()
        .and_then(|c| c.stdout.take())
        .ok_or_else(|| {
            ToolError::ExtractionFailed("Falha ao capturar stdout do tar.".to_owned())
        })?;

    let reader_done = Arc::new(AtomicBool::new(false));
    let reader_failed = Arc::new(AtomicBool::new(false));
    let (done_flag, fail_flag) = (Arc::clone(&reader_done), Arc::clone(&reader_failed));
    let reader_handle = thread::spawn(move || {
        let res = stream_validate_tar_stdout(stdout, mode);
        if res.is_err() {
            fail_flag.store(true, Ordering::Release);
        }
        done_flag.store(true, Ordering::Release);
        res
    });

    let started = Instant::now();
    let mut exit_status: Option<ExitStatus> = None;
    loop {
        if cancel.is_cancelled() {
            managed.terminate_and_wait();
            let _ = reader_handle.join();
            return Err(ToolError::Cancelled);
        }
        if started.elapsed() > LISTING_TIMEOUT {
            managed.terminate_and_wait();
            let _ = reader_handle.join();
            return Err(ToolError::ExtractionFailed(format!(
                "Tempo limite excedido ao inspecionar {}.",
                archive.display()
            )));
        }
        if reader_failed.load(Ordering::Acquire) {
            managed.terminate_and_wait();
            let res = reader_handle.join().unwrap_or_else(|_| {
                Err(ToolError::ExtractionFailed(
                    "Falha ao validar listagem tar.".to_owned(),
                ))
            });
            return res.map(|(n, _)| n);
        }
        if exit_status.is_none() {
            match managed.try_wait() {
                Ok(Some(st)) => exit_status = Some(st),
                Ok(None) => {}
                Err(e) => {
                    managed.terminate_and_wait();
                    let _ = reader_handle.join();
                    return Err(ToolError::ExtractionFailed(format!(
                        "Falha ao acompanhar tar ({flag}): {e}."
                    )));
                }
            }
        }
        if reader_done.load(Ordering::Acquire) && exit_status.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    let reader_res = reader_handle.join().unwrap_or_else(|_| {
        Err(ToolError::ExtractionFailed(
            "Falha ao concluir leitura do tar.".to_owned(),
        ))
    });
    let stderr = read_file_lossy_capped(&stderr_guard.0, MAX_STDERR_READ_BYTES).unwrap_or_default();
    drop(stderr_guard);

    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if !exit_status.expect("exit_status definido").success() {
        return Err(ToolError::ExtractionFailed(format!(
            "Falha ao inspecionar {}: {}",
            archive.display(),
            stderr.trim()
        )));
    }
    let (count, _) = reader_res?;
    if count == 0 {
        return Err(ToolError::UnsafeArchiveEntry(
            "O pacote tar está vazio.".to_owned(),
        ));
    }
    Ok(count)
}

fn stream_validate_tar_stdout<R: Read>(
    stdout: R,
    mode: ListingMode,
) -> Result<(usize, u64), ToolError> {
    let mut reader = BufReader::new(stdout.take((MAX_LISTING_BYTES + 1) as u64));
    let mut line = Vec::with_capacity(256);
    let (mut total_bytes, mut count, mut total_extracted) = (0usize, 0usize, 0u64);

    loop {
        line.clear();
        let read = match reader.read_until(b'\n', &mut line) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(ToolError::ExtractionFailed(format!(
                    "Erro lendo stdout tar: {e}."
                )));
            }
        };
        if read == 0 {
            break;
        }
        total_bytes = total_bytes.saturating_add(read);
        if total_bytes > MAX_LISTING_BYTES {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "Listagem excede limite de {MAX_LISTING_BYTES} bytes."
            )));
        }
        let trimmed = trim_line_crlf(&line);
        if trimmed.is_empty() {
            continue;
        }
        count += 1;
        if count > MAX_TAR_ENTRIES {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "Pacote excede limite de {MAX_TAR_ENTRIES} entradas."
            )));
        }
        match mode {
            ListingMode::Paths => {
                let text = std::str::from_utf8(trimmed).map_err(|_| {
                    ToolError::UnsafeArchiveEntry(
                        "Listagem do pacote contém nomes não-UTF-8.".to_owned(),
                    )
                })?;
                validate_tar_entry_path(text)?;
            }
            ListingMode::Verbose => {
                if let Some(size) = validate_tar_verbose_line_bytes(trimmed)? {
                    total_extracted = total_extracted.saturating_add(size);
                    if total_extracted > MAX_EXTRACTED_BYTES {
                        return Err(ToolError::UnsafeArchiveEntry(format!(
                            "Tamanho extraído excede limite de {MAX_EXTRACTED_BYTES} bytes."
                        )));
                    }
                }
            }
        }
    }
    Ok((count, total_extracted))
}

fn run_tar_extract(
    archive: &Path,
    dest_dir: &Path,
    cancel: &ToolCancelHandle,
) -> Result<(), ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let (stderr_file, stderr_guard) = create_sidecar_stderr(dest_dir, "tar-stderr")?;
    let mut cmd = Command::new(resolve_tar_binary());
    configure_child_command(&mut cmd);
    cmd.arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(dest_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));

    let child = cmd.spawn().map_err(|e| {
        ToolError::ExtractionFailed(format!(
            "Falha ao iniciar tar em {}: {e}.",
            archive.display()
        ))
    })?;
    let mut managed = ManagedTarChild::new(child);

    let status = loop {
        if cancel.is_cancelled() {
            managed.terminate_and_wait();
            return Err(ToolError::Cancelled);
        }
        match managed.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => thread::sleep(Duration::from_millis(60)),
            Err(e) => {
                managed.terminate_and_wait();
                return Err(ToolError::ExtractionFailed(format!(
                    "Falha ao acompanhar extração tar: {e}."
                )));
            }
        }
    };

    let stderr = read_file_lossy_capped(&stderr_guard.0, MAX_STDERR_READ_BYTES).unwrap_or_default();
    drop(stderr_guard);
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if !status.success() {
        return Err(ToolError::ExtractionFailed(format!(
            "Erro ao extrair {}: {}",
            archive.display(),
            stderr.trim()
        )));
    }
    Ok(())
}

/// Valida toda a listagem `tar -tf`, retornando a quantidade de entradas válidas.
#[allow(dead_code)]
pub(super) fn validate_tar_listing(listing: &str) -> Result<usize, ToolError> {
    let (count, _) = stream_validate_tar_stdout(listing.as_bytes(), ListingMode::Paths)?;
    if count == 0 {
        return Err(ToolError::UnsafeArchiveEntry(
            "O pacote tar está vazio.".to_owned(),
        ));
    }
    Ok(count)
}

/// Valida um caminho individual retornado por `tar -tf`.
pub(super) fn validate_tar_entry_path(raw: &str) -> Result<(), ToolError> {
    let reject =
        |reason: &str| ToolError::UnsafeArchiveEntry(format!("Entrada tar {reason}: '{raw}'."));
    if raw.is_empty() {
        return Err(ToolError::UnsafeArchiveEntry(
            "Entrada vazia no pacote.".to_owned(),
        ));
    }
    if raw.contains('\0') || raw.chars().any(char::is_control) {
        return Err(reject("com caractere de controle/NUL rejeitada"));
    }
    if raw.starts_with(['/', '\\']) {
        return Err(reject("com caminho absoluto rejeitada"));
    }
    if raw.contains(':') {
        return Err(reject("com ':' (drive/ADS) rejeitada"));
    }
    if raw.contains(['<', '>', '"', '|', '?', '*']) {
        return Err(reject("com caractere inválido para Windows rejeitada"));
    }
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(reject("com travessia '..' rejeitada"));
        }
        if segment.ends_with(['.', ' ']) {
            return Err(reject(
                "com segmento terminado em ponto ou espaço rejeitada",
            ));
        }
        if is_windows_reserved_name(segment) {
            return Err(reject("com nome reservado do Windows rejeitada"));
        }
    }
    Ok(())
}

/// Verifica se um segmento corresponde a um nome reservado de dispositivo Windows.
pub(super) fn is_windows_reserved_name(segment: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ');
    RESERVED.iter().any(|name| stem.eq_ignore_ascii_case(name))
}

/// Valida cada linha de `tar -tvf`, aceitando apenas arquivos regulares (`-`) e diretórios (`d`).
#[allow(dead_code)]
pub(super) fn validate_tar_verbose_listing(verbose_listing: &str) -> Result<(), ToolError> {
    validate_tar_verbose_listing_bytes(verbose_listing.as_bytes()).map(|_| ())
}

#[allow(dead_code)]
pub(super) fn validate_tar_verbose_listing_bytes(bytes: &[u8]) -> Result<u64, ToolError> {
    stream_validate_tar_stdout(bytes, ListingMode::Verbose).map(|(_, total)| total)
}

#[allow(dead_code)]
pub(super) fn validate_tar_verbose_line(line: &str) -> Result<(), ToolError> {
    validate_tar_verbose_line_bytes(line.as_bytes()).map(|_| ())
}

/// Valida uma linha bruta de `tar -tvf` sem exigir UTF-8 na coluna de data localizada.
pub(super) fn validate_tar_verbose_line_bytes(line: &[u8]) -> Result<Option<u64>, ToolError> {
    let &first = line.first().ok_or_else(|| {
        ToolError::UnsafeArchiveEntry("Linha vazia na inspeção tar -tvf.".to_owned())
    })?;
    match first {
        b'-' | b'd' => {}
        b'l' | b'h' => {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "Link simbólico/hardlink rejeitado: '{}'.",
                String::from_utf8_lossy(line)
            )));
        }
        other => {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "Tipo tar não suportado ('{}'): '{}'.",
                char::from(other),
                String::from_utf8_lossy(line)
            )));
        }
    }
    if first != b'-' {
        return Ok(None);
    }
    let size = extract_verbose_file_size(line);
    if let Some(bytes) = size
        && bytes > MAX_SINGLE_FILE_BYTES
    {
        return Err(ToolError::UnsafeArchiveEntry(format!(
            "Arquivo excede limite individual ({MAX_SINGLE_FILE_BYTES} bytes): '{}'.",
            String::from_utf8_lossy(line)
        )));
    }
    Ok(size)
}

fn extract_verbose_file_size(line: &[u8]) -> Option<u64> {
    let mut tokens = line
        .split(|b| b.is_ascii_whitespace())
        .filter(|t| !t.is_empty());
    let (_mode, col1) = (tokens.next()?, tokens.next()?);
    let size_tok = if col1.contains(&b'/') {
        tokens.next()?
    } else {
        let (_owner, _group) = (tokens.next()?, tokens.next()?);
        tokens.next()?
    };
    if size_tok.is_empty() || !size_tok.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(size_tok).ok()?.parse::<u64>().ok()
}

/// Verifica recursivamente após a extração que nenhuma pasta/arquivo extraído é symlink ou junção.
#[allow(dead_code)]
pub(super) fn verify_extracted_tree_safe(root: &Path) -> Result<(), ToolError> {
    verify_extracted_tree_safe_with_cancel(root, &ToolCancelHandle::new())
}

pub(super) fn verify_extracted_tree_safe_with_cancel(
    root: &Path,
    cancel: &ToolCancelHandle,
) -> Result<(), ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let root_meta = fs::symlink_metadata(root)
        .map_err(|e| ToolError::Io(format!("Falha ao inspecionar {}: {e}.", root.display())))?;
    if is_link_or_reparse(&root_meta) || !root_meta.is_dir() {
        return Err(ToolError::UnsafeArchiveEntry(format!(
            "Diretório de extração inválido ou link: {}.",
            root.display()
        )));
    }

    let mut stack = vec![root.to_path_buf()];
    let (mut entry_count, mut total_bytes) = (0usize, 0u64);
    while let Some(current) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let entries = fs::read_dir(&current)
            .map_err(|e| ToolError::Io(format!("Falha ao varrer {}: {e}.", current.display())))?;
        for entry_res in entries {
            if cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let path = entry_res
                .map_err(|e| {
                    ToolError::Io(format!(
                        "Falha ao ler entrada em {}: {e}.",
                        current.display()
                    ))
                })?
                .path();
            let meta = fs::symlink_metadata(&path).map_err(|e| {
                ToolError::Io(format!("Falha nos metadados de {}: {e}.", path.display()))
            })?;
            if is_link_or_reparse(&meta) {
                return Err(ToolError::UnsafeArchiveEntry(format!(
                    "Link simbólico ou junção após extração: {}.",
                    path.display()
                )));
            }
            if !(meta.is_file() || meta.is_dir()) {
                return Err(ToolError::UnsafeArchiveEntry(format!(
                    "Entrada extraída não é arquivo regular nem diretório: {}.",
                    path.display()
                )));
            }
            entry_count += 1;
            if entry_count > MAX_TAR_ENTRIES {
                return Err(ToolError::UnsafeArchiveEntry(format!(
                    "Árvore extraída excede limite de {MAX_TAR_ENTRIES} entradas."
                )));
            }
            if meta.is_file() {
                let len = meta.len();
                if len > MAX_SINGLE_FILE_BYTES {
                    return Err(ToolError::UnsafeArchiveEntry(format!(
                        "Arquivo extraído excede {MAX_SINGLE_FILE_BYTES} bytes: {}.",
                        path.display()
                    )));
                }
                total_bytes = total_bytes.saturating_add(len);
                if total_bytes > MAX_EXTRACTED_BYTES {
                    return Err(ToolError::UnsafeArchiveEntry(format!(
                        "Conteúdo extraído excede {MAX_EXTRACTED_BYTES} bytes."
                    )));
                }
            } else {
                stack.push(path);
            }
        }
    }
    Ok(())
}

fn create_sidecar_stderr(base: &Path, label: &str) -> Result<(File, TempFileGuard), ToolError> {
    let seq = TAR_SIDECAR_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut raw = base.as_os_str().to_os_string();
    raw.push(format!(".{}-{seq}.{label}", std::process::id()));
    let stderr_path = PathBuf::from(raw);
    ensure_not_link(&stderr_path, "log temporário do tar").map_err(ToolError::Io)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&stderr_path)
        .map_err(|e| {
            ToolError::Io(format!(
                "Falha ao criar log tar {}: {e}.",
                stderr_path.display()
            ))
        })?;
    Ok((file, TempFileGuard(stderr_path)))
}

fn read_file_lossy_capped(path: &Path, max_bytes: usize) -> io::Result<String> {
    let mut buf = Vec::new();
    File::open(path)?
        .take(max_bytes as u64)
        .read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn trim_line_crlf(raw: &[u8]) -> &[u8] {
    let no_lf = raw.strip_suffix(b"\n").unwrap_or(raw);
    no_lf.strip_suffix(b"\r").unwrap_or(no_lf)
}

pub(super) fn resolve_tar_binary() -> PathBuf {
    #[cfg(windows)]
    {
        let roots = [
            std::env::var_os("SystemRoot").map(PathBuf::from),
            Some(PathBuf::from(r"C:\Windows")),
        ];
        for root in roots.into_iter().flatten() {
            let candidate = root.join("System32").join("tar.exe");
            if let Ok(meta) = fs::symlink_metadata(&candidate)
                && meta.is_file()
                && !is_link_or_reparse(&meta)
            {
                return candidate;
            }
        }
        PathBuf::from("tar.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("tar")
    }
}
