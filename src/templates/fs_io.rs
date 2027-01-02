use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

static TEMPLATE_TMP_SEQ: AtomicU64 = AtomicU64::new(1);
const RENAME_RETRY_DELAYS_MS: [u64; 5] = [40, 80, 120, 160, 200];

pub(super) fn dir_exists_and_validate(dir: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "Pasta global de templates inválida ou link simbólico: {}.",
                    dir.display()
                ));
            }
            Ok(true)
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!(
            "Não foi possível consultar pasta de templates {}: {err}.",
            dir.display()
        )),
    }
}

pub(super) fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
    if !dir_exists_and_validate(dir)? {
        fs::create_dir_all(dir).map_err(|err| {
            format!(
                "Não foi possível criar a pasta de templates {}: {err}.",
                dir.display()
            )
        })?;
    }
    Ok(())
}

pub(super) fn ensure_not_link_or_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) || meta.is_dir() {
                return Err(format!(
                    "Recusando sobrescrever pasta ou link simbólico: {}.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "Não foi possível consultar destino {}: {err}.",
            path.display()
        )),
    }
}

pub(super) fn atomic_write_bytes(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = destination
        .parent()
        .ok_or_else(|| "Destino sem diretório pai válido.".to_owned())?;
    let mut temp_path = None;
    for _ in 0..32 {
        let seq = TEMPLATE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".black-hole-tpl-{}-{seq}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(format!(
                        "Falha ao gravar arquivo temporário de templates {}: {err}.",
                        candidate.display()
                    ));
                }
                temp_path = Some(candidate);
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Falha ao criar arquivo temporário em {}: {err}.",
                    parent.display()
                ));
            }
        }
    }
    let temp = temp_path.ok_or_else(|| {
        "Não foi possível alocar arquivo temporário único para salvar templates.".to_owned()
    })?;

    for delay_ms in std::iter::once(0).chain(RENAME_RETRY_DELAYS_MS.iter().copied()) {
        if delay_ms > 0 {
            thread::sleep(Duration::from_millis(delay_ms));
        }
        match fs::rename(&temp, destination) {
            Ok(()) => return Ok(()),
            Err(err) => {
                if delay_ms == *RENAME_RETRY_DELAYS_MS.last().unwrap_or(&0) {
                    let _ = fs::remove_file(&temp);
                    return Err(format!(
                        "Falha ao substituir catálogo de templates {}: {err}.",
                        destination.display()
                    ));
                }
            }
        }
    }
    let _ = fs::remove_file(&temp);
    Err(format!(
        "Falha ao substituir catálogo de templates {}.",
        destination.display()
    ))
}

pub(super) fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}
