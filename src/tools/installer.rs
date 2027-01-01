use super::manifest::{ToolManifest, write_manifest_atomic};
use super::sha256::{is_valid_sha256_hex, sha256_file_with_cancel};
use super::tar_extractor::{is_windows_reserved_name, verify_extracted_tree_safe_with_cancel};
use super::types::{
    ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolId, ToolInstallStage,
    ToolProvider, ensure_not_link, is_link_or_reparse, remove_dir_all_if_exists,
    validate_clean_path_str,
};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_SPEC_VERSION_CHARS: usize = 128;
const RENAME_RETRY_DELAYS_MS: [u64; 5] = [40, 80, 120, 160, 200];
const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(3);

static LAST_UNIQUE_NANOS: AtomicU64 = AtomicU64::new(0);

/// Resultado bem-sucedido de uma instalação no diretório gerenciado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolInstallOutcome {
    pub install_dir: PathBuf,
    pub version: String,
    pub sha256: String,
}

struct StagingGuard(PathBuf);

impl Drop for StagingGuard {
    fn drop(&mut self) {
        let _ = remove_dir_all_if_exists(&self.0);
    }
}

pub(super) struct ToolLockGuard(File);

impl Drop for ToolLockGuard {
    fn drop(&mut self) {
        lock_ffi::unlock_exclusive(&self.0);
    }
}

pub(super) fn acquire_tool_lock_with_timeout(
    locks_root: &Path,
    tool_id: &ToolId,
    cancel: &ToolCancelHandle,
    timeout: Duration,
) -> Result<ToolLockGuard, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    ensure_safe_dir_stepwise(locks_root).map_err(ToolError::Io)?;
    let lock_path = locks_root.join(format!("{}.lock", tool_id.as_str()));
    ensure_not_link(&lock_path, "arquivo de lock").map_err(ToolError::Io)?;

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| {
            ToolError::Io(format!(
                "Falha ao abrir lockfile {}: {e}.",
                lock_path.display()
            ))
        })?;
    let meta = file.metadata().map_err(|e| {
        ToolError::Io(format!(
            "Falha ao consultar lockfile {}: {e}.",
            lock_path.display()
        ))
    })?;
    if is_link_or_reparse(&meta) || !meta.is_file() {
        return Err(ToolError::Io(format!(
            "Lockfile inválido ou link em {}.",
            lock_path.display()
        )));
    }

    let deadline = Instant::now() + timeout;
    loop {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        match lock_ffi::try_lock_exclusive(&file) {
            Ok(true) => return Ok(ToolLockGuard(file)),
            Ok(false) => {
                if Instant::now() >= deadline {
                    return Err(ToolError::Io(format!(
                        "Outra instância já está instalando a ferramenta '{tool_id}'."
                    )));
                }
                if sleep_cancelable(Duration::from_millis(40), cancel) {
                    return Err(ToolError::Cancelled);
                }
            }
            Err(e) => {
                return Err(ToolError::Io(format!(
                    "Falha ao adquirir lock de '{tool_id}' em {}: {e}.",
                    lock_path.display()
                )));
            }
        }
    }
}

/// Executa o pipeline completo de instalação de uma ferramenta com staging atômico e rollback.
pub fn install_tool_with_staging(
    tools_root: &Path,
    job_id: u64,
    provider: &dyn ToolProvider,
    downloader: &dyn ToolDownloader,
    extractor: &dyn ToolExtractor,
    cancel: &ToolCancelHandle,
    on_stage: &mut dyn FnMut(ToolInstallStage),
) -> Result<ToolInstallOutcome, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    let spec = provider.spec();
    validate_tool_spec_security(spec)?;

    ensure_safe_dir_stepwise(tools_root).map_err(ToolError::Io)?;
    let _tool_lock = acquire_tool_lock_with_timeout(
        &tools_root.join(".locks"),
        &spec.id,
        cancel,
        DEFAULT_LOCK_TIMEOUT,
    )?;

    let (staging_root, backups_root) = (tools_root.join(".staging"), tools_root.join(".backups"));
    ensure_safe_dir_stepwise(&staging_root).map_err(ToolError::Io)?;
    ensure_safe_dir_stepwise(&backups_root).map_err(ToolError::Io)?;

    let run_tag = format!(
        "{}-{}-{job_id}-{}",
        spec.id.as_str(),
        std::process::id(),
        next_unique_nanos()
    );
    let staging_job_dir = staging_root.join(&run_tag);
    create_exclusive_safe_dir(&staging_job_dir).map_err(ToolError::Io)?;
    let _staging_guard = StagingGuard(staging_job_dir.clone());

    let part_path = staging_job_dir.join("archive.tar.gz.part");
    let archive_path = staging_job_dir.join("archive.tar.gz");
    let extract_dir = staging_job_dir.join("extract");
    let backup_dir = backups_root.join(&run_tag);
    create_exclusive_safe_dir(&extract_dir).map_err(ToolError::Io)?;

    // 1. Download
    on_stage(ToolInstallStage::Downloading {
        downloaded_bytes: 0,
        total_bytes: None,
        fraction: None,
    });
    downloader.download(&spec.download_url, &part_path, cancel, &mut |progress| {
        on_stage(ToolInstallStage::Downloading {
            downloaded_bytes: progress.downloaded_bytes,
            total_bytes: progress.total_bytes,
            fraction: progress.fraction(),
        });
    })?;
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    // 2. Verificação SHA-256
    on_stage(ToolInstallStage::VerifyingSha256);
    let actual_sha = sha256_file_with_cancel(&part_path, cancel)?;
    let expected_sha = spec.sha256.trim().to_ascii_lowercase();
    if actual_sha != expected_sha {
        return Err(ToolError::ChecksumMismatch {
            expected: expected_sha,
            actual: actual_sha,
        });
    }
    rename_with_retry(
        &part_path,
        &archive_path,
        cancel,
        RENAME_RETRY_DELAYS_MS.len(),
        &mut |a, b| fs::rename(a, b),
    )
    .map_err(|err| match err {
        RenameStepError::Cancelled => ToolError::Cancelled,
        RenameStepError::Io(e) => {
            ToolError::Io(format!("Falha ao preparar pacote verificado: {e}."))
        }
    })?;

    // 3. Extração e validação pós-extração
    on_stage(ToolInstallStage::Extracting {
        total_entries: None,
    });
    extractor.extract(&archive_path, &extract_dir, cancel, &mut |progress| {
        on_stage(ToolInstallStage::Extracting {
            total_entries: progress.total_entries,
        });
    })?;
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    verify_extracted_tree_safe_with_cancel(&extract_dir, cancel)?;
    provider
        .validate_install_dir(&extract_dir)
        .map_err(ToolError::ValidationFailed)?;

    // 4. Gravação do manifesto dentro do staging antes da promoção atômica
    let manifest = ToolManifest::new(spec.id.clone(), &spec.version, &expected_sha);
    write_manifest_atomic(&extract_dir, &manifest).map_err(ToolError::Io)?;
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    // 5. Promoção atômica com rollback preservando instalação anterior
    on_stage(ToolInstallStage::Promoting);
    let dest_dir = tools_root.join(&spec.relative_install_dir);
    promote_staged_dir_with_retry(&extract_dir, &dest_dir, &backup_dir, cancel, |a, b| {
        fs::rename(a, b)
    })?;

    Ok(ToolInstallOutcome {
        install_dir: dest_dir,
        version: spec.version.clone(),
        sha256: expected_sha,
    })
}

pub(super) fn validate_tool_spec_security(spec: &super::types::ToolSpec) -> Result<(), ToolError> {
    if spec.version.chars().any(char::is_control) {
        return Err(ToolError::InvalidConfig(format!(
            "Versão de '{}' contém caracteres de controle inválidos.",
            spec.id
        )));
    }
    let version = spec.version.trim();
    if version.is_empty() || version.chars().count() > MAX_SPEC_VERSION_CHARS {
        return Err(ToolError::InvalidConfig(format!(
            "Versão inválida para '{}' (1..={MAX_SPEC_VERSION_CHARS} chars).",
            spec.id
        )));
    }
    let rel = spec.relative_install_dir.as_str();
    if rel.is_empty()
        || matches!(rel, "." | "..")
        || rel.chars().any(char::is_control)
        || rel.contains(['/', '\\', ':', '\0', '<', '>', '"', '|', '?', '*'])
        || rel.ends_with(['.', ' '])
        || rel.eq_ignore_ascii_case(".staging")
        || rel.eq_ignore_ascii_case(".locks")
        || rel.eq_ignore_ascii_case(".backups")
        || is_windows_reserved_name(rel)
    {
        return Err(ToolError::InvalidConfig(format!(
            "Pasta relativa de instalação inválida para '{}': '{rel}'.",
            spec.id
        )));
    }
    if !is_valid_sha256_hex(spec.sha256.trim()) {
        return Err(ToolError::InvalidConfig(format!(
            "SHA-256 esperado inválido na especificação de '{}'.",
            spec.id
        )));
    }
    validate_clean_path_str(Path::new(rel), "destino relativo").map_err(ToolError::InvalidConfig)
}

#[allow(dead_code)]
pub(super) fn promote_staged_dir(
    staged_dir: &Path,
    dest_dir: &Path,
    backup_dir: &Path,
) -> Result<(), ToolError> {
    promote_staged_dir_with_retry(
        staged_dir,
        dest_dir,
        backup_dir,
        &ToolCancelHandle::new(),
        |a, b| fs::rename(a, b),
    )
}

#[allow(dead_code)]
pub(super) fn promote_staged_dir_with<F>(
    staged_dir: &Path,
    dest_dir: &Path,
    backup_dir: &Path,
    rename_fn: F,
) -> Result<(), ToolError>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    promote_staged_dir_core(
        staged_dir,
        dest_dir,
        backup_dir,
        &ToolCancelHandle::new(),
        0,
        rename_fn,
    )
}

pub(super) fn promote_staged_dir_with_retry<F>(
    staged_dir: &Path,
    dest_dir: &Path,
    backup_dir: &Path,
    cancel: &ToolCancelHandle,
    rename_fn: F,
) -> Result<(), ToolError>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    promote_staged_dir_core(
        staged_dir,
        dest_dir,
        backup_dir,
        cancel,
        RENAME_RETRY_DELAYS_MS.len(),
        rename_fn,
    )
}

fn promote_staged_dir_core<F>(
    staged_dir: &Path,
    dest_dir: &Path,
    backup_dir: &Path,
    cancel: &ToolCancelHandle,
    max_retries: usize,
    mut rename_fn: F,
) -> Result<(), ToolError>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    walk_safe_path_components(dest_dir, false).map_err(ToolError::Io)?;
    if let Some(backup_parent) = backup_dir.parent() {
        ensure_safe_dir_stepwise(backup_parent).map_err(ToolError::Io)?;
    }
    ensure_not_link(dest_dir, "destino da ferramenta").map_err(ToolError::Io)?;
    ensure_not_link(backup_dir, "backup da ferramenta").map_err(ToolError::Io)?;
    remove_dir_all_if_exists(backup_dir).map_err(ToolError::Io)?;

    let had_existing = match fs::symlink_metadata(dest_dir) {
        Ok(meta) if is_link_or_reparse(&meta) => {
            return Err(ToolError::Io(format!(
                "Destino {} é link simbólico ou ponto de junção.",
                dest_dir.display()
            )));
        }
        Ok(_) => true,
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Err(err) => {
            return Err(ToolError::Io(format!(
                "Não foi possível inspecionar destino {}: {err}.",
                dest_dir.display()
            )));
        }
    };

    if had_existing {
        rename_with_retry(dest_dir, backup_dir, cancel, max_retries, &mut rename_fn).map_err(
            |err| match err {
                RenameStepError::Cancelled => ToolError::Cancelled,
                RenameStepError::Io(e) => ToolError::Io(format!(
                    "Falha ao mover instalação anterior {} para backup: {e}.",
                    dest_dir.display()
                )),
            },
        )?;
    }

    if let Err(step_err) =
        rename_with_retry(staged_dir, dest_dir, cancel, max_retries, &mut rename_fn)
    {
        let mut msg = match &step_err {
            RenameStepError::Cancelled => {
                format!("Promoção para {} cancelada.", dest_dir.display())
            }
            RenameStepError::Io(e) => {
                format!(
                    "Falha ao promover nova instalação para {}: {e}.",
                    dest_dir.display()
                )
            }
        };
        if had_existing {
            // Rollback não é abortado por cancelamento e preserva `backup_dir` em falha dupla.
            let no_cancel = ToolCancelHandle::new();
            if let Err(rb_err) = rename_with_retry(
                backup_dir,
                dest_dir,
                &no_cancel,
                max_retries,
                &mut rename_fn,
            ) {
                let detail = match rb_err {
                    RenameStepError::Io(e) => e.to_string(),
                    RenameStepError::Cancelled => "cancelado".to_owned(),
                };
                msg.push_str(&format!(
                    " Falha ao restaurar backup ({detail}); backup preservado em {}.",
                    backup_dir.display()
                ));
                return Err(ToolError::Io(msg));
            }
            msg.push_str(" Instalação anterior restaurada via rollback.");
        }
        return match step_err {
            RenameStepError::Cancelled => Err(ToolError::Cancelled),
            RenameStepError::Io(_) => Err(ToolError::Io(msg)),
        };
    }

    if had_existing {
        let _ = remove_dir_all_if_exists(backup_dir);
    }
    Ok(())
}

enum RenameStepError {
    Cancelled,
    Io(io::Error),
}

fn rename_with_retry<F>(
    from: &Path,
    to: &Path,
    cancel: &ToolCancelHandle,
    max_retries: usize,
    rename_fn: &mut F,
) -> Result<(), RenameStepError>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let mut attempt = 0usize;
    loop {
        if cancel.is_cancelled() {
            return Err(RenameStepError::Cancelled);
        }
        match rename_fn(from, to) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < max_retries && is_retryable_rename_error(&err) => {
                let delay_ms = RENAME_RETRY_DELAYS_MS.get(attempt).copied().unwrap_or(200);
                attempt += 1;
                if sleep_cancelable(Duration::from_millis(delay_ms), cancel) {
                    return Err(RenameStepError::Cancelled);
                }
            }
            Err(err) => return Err(RenameStepError::Io(err)),
        }
    }
}

fn is_retryable_rename_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return true;
    }
    #[cfg(windows)]
    if matches!(err.raw_os_error(), Some(5 | 32 | 33)) {
        return true;
    }
    false
}

fn sleep_cancelable(total: Duration, cancel: &ToolCancelHandle) -> bool {
    let deadline = Instant::now() + total;
    while Instant::now() < deadline {
        if cancel.is_cancelled() {
            return true;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        thread::sleep(rem.min(Duration::from_millis(20)));
    }
    cancel.is_cancelled()
}

pub(super) fn ensure_safe_dir_stepwise(dir: &Path) -> Result<(), String> {
    walk_safe_path_components(dir, true)
}

fn walk_safe_path_components(path: &Path, create_missing: bool) -> Result<(), String> {
    validate_clean_path_str(path, "diretório")?;
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(p) => current.push(p.as_os_str()),
            Component::RootDir => current.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!(
                    "Caminho contém '..' não permitido: {}.",
                    path.display()
                ));
            }
            Component::Normal(part) => {
                current.push(part);
                match fs::symlink_metadata(&current) {
                    Ok(meta) if create_missing => validate_real_dir_meta(&current, &meta)?,
                    Ok(meta) if is_link_or_reparse(&meta) => {
                        return Err(format!(
                            "Ancestral é link simbólico ou junção: {}.",
                            current.display()
                        ));
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        if !create_missing {
                            break;
                        }
                        if let Err(ce) = fs::create_dir(&current)
                            && ce.kind() != io::ErrorKind::AlreadyExists
                        {
                            return Err(format!("Falha ao criar {}: {ce}.", current.display()));
                        }
                        let meta = fs::symlink_metadata(&current)
                            .map_err(|e| format!("Falha ao validar {}: {e}.", current.display()))?;
                        validate_real_dir_meta(&current, &meta)?;
                    }
                    Err(e) => {
                        return Err(format!("Falha ao inspecionar {}: {e}.", current.display()));
                    }
                }
            }
        }
    }
    if create_missing && current.as_os_str().is_empty() {
        return Err("Caminho de diretório vazio.".to_owned());
    }
    Ok(())
}

fn create_exclusive_safe_dir(dir: &Path) -> Result<(), String> {
    validate_clean_path_str(dir, "diretório de staging")?;
    fs::create_dir(dir)
        .map_err(|e| format!("Falha ao criar dir exclusivo {}: {e}.", dir.display()))?;
    let meta = fs::symlink_metadata(dir)
        .map_err(|e| format!("Falha ao validar dir exclusivo {}: {e}.", dir.display()))?;
    validate_real_dir_meta(dir, &meta)
}

fn validate_real_dir_meta(dir: &Path, meta: &fs::Metadata) -> Result<(), String> {
    if is_link_or_reparse(meta) {
        return Err(format!(
            "Diretório é link simbólico ou junção: {}.",
            dir.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "Caminho existe mas não é pasta: {}.",
            dir.display()
        ));
    }
    Ok(())
}

fn next_unique_nanos() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(1);
    let mut prev = LAST_UNIQUE_NANOS.load(Ordering::Relaxed);
    loop {
        let next = now.max(prev.saturating_add(1));
        match LAST_UNIQUE_NANOS.compare_exchange_weak(
            prev,
            next,
            Ordering::SeqCst,
            Ordering::Relaxed,
        ) {
            Ok(_) => return next,
            Err(actual) => prev = actual,
        }
    }
}

#[cfg(windows)]
mod lock_ffi {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LockFileEx(
            h: *mut c_void,
            flags: u32,
            res: u32,
            lo: u32,
            hi: u32,
            ov: *mut Overlapped,
        ) -> i32;
        fn UnlockFileEx(h: *mut c_void, res: u32, lo: u32, hi: u32, ov: *mut Overlapped) -> i32;
    }

    fn zero_ov() -> Overlapped {
        Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            h_event: std::ptr::null_mut(),
        }
    }

    pub(super) fn try_lock_exclusive(file: &File) -> Result<bool, io::Error> {
        let mut ov = zero_ov();
        // SAFETY: handle pertence a `file` aberto; `ov` é inicializado com zeros.
        let ok = unsafe { LockFileEx(file.as_raw_handle(), 0x3, 0, 1, 0, &raw mut ov) };
        if ok != 0 {
            return Ok(true);
        }
        let err = io::Error::last_os_error();
        if matches!(err.raw_os_error(), Some(32 | 33)) {
            Ok(false)
        } else {
            Err(err)
        }
    }

    pub(super) fn unlock_exclusive(file: &File) {
        let mut ov = zero_ov();
        // SAFETY: handle pertence a `file` aberto; destrava o intervalo 0..1.
        unsafe {
            let _ = UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &raw mut ov);
        }
    }
}

#[cfg(unix)]
mod lock_ffi {
    use std::ffi::c_int;
    use std::fs::File;
    use std::io;
    use std::os::unix::io::AsRawFd;

    unsafe extern "C" {
        fn flock(fd: c_int, operation: c_int) -> c_int;
    }

    pub(super) fn try_lock_exclusive(file: &File) -> Result<bool, io::Error> {
        loop {
            // SAFETY: `file.as_raw_fd()` é um descritor válido enquanto `file` existir.
            if unsafe { flock(file.as_raw_fd(), 2 | 4) } == 0 {
                return Ok(true);
            }
            let err = io::Error::last_os_error();
            match err.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => return Ok(false),
                _ => return Err(err),
            }
        }
    }

    pub(super) fn unlock_exclusive(file: &File) {
        // SAFETY: `file.as_raw_fd()` é válido enquanto `file` existir.
        unsafe {
            let _ = flock(file.as_raw_fd(), 8);
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod lock_ffi {
    use std::fs::File;
    use std::io;
    pub(super) fn try_lock_exclusive(_file: &File) -> Result<bool, io::Error> {
        Ok(true)
    }
    pub(super) fn unlock_exclusive(_file: &File) {}
}
