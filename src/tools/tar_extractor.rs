use super::types::{
    ExtractProgress, ToolCancelHandle, ToolError, ToolExtractor, ensure_not_link, ensure_safe_dir,
    is_link_or_reparse,
};
use crate::runtime::configure_child_command;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const MAX_TAR_ENTRIES: usize = 100_000;

/// Extrator de produção baseado no binário `tar` do sistema operacional com validação rígida.
#[derive(Clone, Debug, Default)]
pub struct SystemTarExtractor;

impl SystemTarExtractor {
    pub fn new() -> Self {
        Self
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
        verify_extracted_tree_safe(dest_dir)?;

        on_progress(ExtractProgress {
            total_entries: Some(total_entries),
        });
        Ok(())
    }
}

fn prevalidate_tar_archive(
    archive_path: &Path,
    cancel: &ToolCancelHandle,
) -> Result<usize, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    let list_output = run_tar_listing(archive_path, "-tf", cancel)?;
    let entries = validate_tar_listing(&list_output)?;

    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    let verbose_output = run_tar_listing(archive_path, "-tvf", cancel)?;
    validate_tar_verbose_listing(&verbose_output)?;

    Ok(entries)
}

fn run_tar_listing(
    archive_path: &Path,
    flag: &str,
    cancel: &ToolCancelHandle,
) -> Result<String, ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let mut cmd = Command::new(tar_binary_name());
    configure_child_command(&mut cmd);
    cmd.arg(flag).arg(archive_path);
    let output = cmd.output().map_err(|err| {
        ToolError::ExtractionFailed(format!(
            "Não foi possível executar tar ({flag}) em {}: {err}.",
            archive_path.display()
        ))
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ToolError::ExtractionFailed(format!(
            "Falha ao inspecionar pacote {}: {}",
            archive_path.display(),
            stderr.trim()
        )));
    }
    String::from_utf8(output.stdout).map_err(|_| {
        ToolError::UnsafeArchiveEntry(
            "A listagem do pacote contém nomes de arquivos não-UTF-8.".to_owned(),
        )
    })
}

fn run_tar_extract(
    archive_path: &Path,
    dest_dir: &Path,
    cancel: &ToolCancelHandle,
) -> Result<(), ToolError> {
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let stderr_path = dest_dir.with_extension("tar-stderr");
    ensure_not_link(&stderr_path, "log temporário do tar").map_err(ToolError::Io)?;
    let _ = fs::remove_file(&stderr_path);

    let stderr_file = File::create(&stderr_path).map_err(|err| {
        ToolError::Io(format!(
            "Não foi possível criar log do tar em {}: {err}.",
            stderr_path.display()
        ))
    })?;

    let mut cmd = Command::new(tar_binary_name());
    configure_child_command(&mut cmd);
    cmd.arg("-xzf")
        .arg(archive_path)
        .arg("-C")
        .arg(dest_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));

    let mut child = cmd.spawn().map_err(|err| {
        let _ = fs::remove_file(&stderr_path);
        ToolError::ExtractionFailed(format!(
            "Não foi possível iniciar tar para extrair {}: {err}.",
            archive_path.display()
        ))
    })?;

    let status = loop {
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&stderr_path);
            return Err(ToolError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(60)),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&stderr_path);
                return Err(ToolError::ExtractionFailed(format!(
                    "Falha ao acompanhar extração tar: {err}."
                )));
            }
        }
    };

    let stderr_text = fs::read_to_string(&stderr_path).unwrap_or_default();
    let _ = fs::remove_file(&stderr_path);

    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if !status.success() {
        return Err(ToolError::ExtractionFailed(format!(
            "Erro ao extrair pacote {}: {}",
            archive_path.display(),
            stderr_text.trim()
        )));
    }
    Ok(())
}

/// Valida toda a listagem `tar -tf`, retornando a quantidade de entradas válidas.
pub(super) fn validate_tar_listing(listing: &str) -> Result<usize, ToolError> {
    let mut count = 0usize;
    for raw_line in listing.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        validate_tar_entry_path(line)?;
        count += 1;
        if count > MAX_TAR_ENTRIES {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "O pacote excede o limite de segurança de {MAX_TAR_ENTRIES} entradas."
            )));
        }
    }
    if count == 0 {
        return Err(ToolError::UnsafeArchiveEntry(
            "O pacote tar está vazio.".to_owned(),
        ));
    }
    Ok(count)
}

/// Valida um caminho individual retornado por `tar -tf`.
pub(super) fn validate_tar_entry_path(raw: &str) -> Result<(), ToolError> {
    if raw.is_empty() {
        return Err(ToolError::UnsafeArchiveEntry(
            "Entrada vazia encontrada no pacote.".to_owned(),
        ));
    }
    if raw.contains('\0') || raw.chars().any(char::is_control) {
        return Err(ToolError::UnsafeArchiveEntry(format!(
            "Entrada tar com caractere de controle/NUL rejeitada: '{raw}'."
        )));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(ToolError::UnsafeArchiveEntry(format!(
            "Entrada tar com caminho absoluto rejeitada: '{raw}'."
        )));
    }
    if has_windows_drive_or_unc(raw) {
        return Err(ToolError::UnsafeArchiveEntry(format!(
            "Entrada tar com prefixo de drive/UNC rejeitada: '{raw}'."
        )));
    }
    for segment in raw.split(['/', '\\']) {
        if segment == ".." {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "Entrada tar com travessia '..' rejeitada: '{raw}'."
            )));
        }
        if has_windows_drive_or_unc(segment) {
            return Err(ToolError::UnsafeArchiveEntry(format!(
                "Entrada tar com prefixo de drive em segmento rejeitada: '{raw}'."
            )));
        }
    }
    Ok(())
}

/// Valida cada linha de `tar -tvf`, aceitando apenas arquivos regulares (`-`) e diretórios (`d`).
pub(super) fn validate_tar_verbose_listing(verbose_listing: &str) -> Result<(), ToolError> {
    for raw_line in verbose_listing.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        validate_tar_verbose_line(line)?;
    }
    Ok(())
}

pub(super) fn validate_tar_verbose_line(line: &str) -> Result<(), ToolError> {
    let first = line.chars().next().ok_or_else(|| {
        ToolError::UnsafeArchiveEntry("Linha vazia na inspeção tar -tvf.".to_owned())
    })?;
    match first {
        '-' | 'd' => Ok(()),
        'l' | 'h' => Err(ToolError::UnsafeArchiveEntry(format!(
            "Entrada tar é link simbólico ou hardlink e foi rejeitada: '{line}'."
        ))),
        other => Err(ToolError::UnsafeArchiveEntry(format!(
            "Tipo de entrada tar não suportado ('{other}'): '{line}'."
        ))),
    }
}

/// Verifica recursivamente após a extração que nenhuma pasta/arquivo extraído é symlink ou junção.
pub(super) fn verify_extracted_tree_safe(root: &Path) -> Result<(), ToolError> {
    let root_meta = fs::symlink_metadata(root).map_err(|err| {
        ToolError::Io(format!(
            "Falha ao inspecionar raiz extraída {}: {err}.",
            root.display()
        ))
    })?;
    if is_link_or_reparse(&root_meta) || !root_meta.is_dir() {
        return Err(ToolError::UnsafeArchiveEntry(format!(
            "Diretório de extração inválido ou link simbólico: {}.",
            root.display()
        )));
    }

    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = fs::read_dir(&current).map_err(|err| {
            ToolError::Io(format!(
                "Falha ao varrer conteúdo extraído em {}: {err}.",
                current.display()
            ))
        })?;
        for entry_res in entries {
            let entry = entry_res.map_err(|err| {
                ToolError::Io(format!(
                    "Falha ao ler entrada extraída em {}: {err}.",
                    current.display()
                ))
            })?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|err| {
                ToolError::Io(format!(
                    "Falha ao inspecionar metadados de {}: {err}.",
                    path.display()
                ))
            })?;
            if is_link_or_reparse(&meta) {
                return Err(ToolError::UnsafeArchiveEntry(format!(
                    "Link simbólico ou ponto de junção encontrado após extração: {}.",
                    path.display()
                )));
            }
            if meta.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(())
}

fn has_windows_drive_or_unc(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    raw.starts_with(r"\\") || raw.starts_with("//")
}

fn tar_binary_name() -> &'static str {
    if cfg!(windows) { "tar.exe" } else { "tar" }
}
