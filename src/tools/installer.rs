use super::manifest::{ToolManifest, write_manifest_atomic};
use super::sha256::{is_valid_sha256_hex, sha256_file_with_cancel};
use super::tar_extractor::verify_extracted_tree_safe;
use super::types::{
    ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolInstallStage, ToolProvider,
    ensure_not_link, ensure_safe_dir, is_link_or_reparse, remove_dir_all_if_exists,
    validate_clean_path_str,
};
use std::fs;
use std::path::{Path, PathBuf};

/// Resultado bem-sucedido de uma instalação no diretório gerenciado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolInstallOutcome {
    pub install_dir: PathBuf,
    pub version: String,
    pub sha256: String,
}

struct StagingGuard {
    staging_job_dir: PathBuf,
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        let _ = remove_dir_all_if_exists(&self.staging_job_dir);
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

    ensure_safe_dir(tools_root).map_err(ToolError::Io)?;
    let staging_root = tools_root.join(".staging");
    ensure_safe_dir(&staging_root).map_err(ToolError::Io)?;

    let staging_job_dir = staging_root.join(format!("{}-{job_id}", spec.id.as_str()));
    remove_dir_all_if_exists(&staging_job_dir).map_err(ToolError::Io)?;
    ensure_safe_dir(&staging_job_dir).map_err(ToolError::Io)?;
    let _guard = StagingGuard {
        staging_job_dir: staging_job_dir.clone(),
    };

    let part_path = staging_job_dir.join("archive.tar.gz.part");
    let archive_path = staging_job_dir.join("archive.tar.gz");
    let extract_dir = staging_job_dir.join("extract");
    let backup_dir = staging_job_dir.join("backup_prev");
    ensure_safe_dir(&extract_dir).map_err(ToolError::Io)?;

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
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }

    fs::rename(&part_path, &archive_path).map_err(|err| {
        ToolError::Io(format!(
            "Não foi possível preparar pacote verificado para extração: {err}."
        ))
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

    verify_extracted_tree_safe(&extract_dir)?;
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
    promote_staged_dir(&extract_dir, &dest_dir, &backup_dir)?;

    Ok(ToolInstallOutcome {
        install_dir: dest_dir,
        version: spec.version.clone(),
        sha256: expected_sha,
    })
}

fn validate_tool_spec_security(spec: &super::types::ToolSpec) -> Result<(), ToolError> {
    if spec.relative_install_dir.is_empty()
        || spec.relative_install_dir == "."
        || spec.relative_install_dir == ".."
        || spec.relative_install_dir.contains(['/', '\\', ':', '\0'])
    {
        return Err(ToolError::InvalidConfig(format!(
            "Pasta relativa de instalação inválida para '{}': '{}'.",
            spec.id, spec.relative_install_dir
        )));
    }
    if !is_valid_sha256_hex(spec.sha256.trim()) {
        return Err(ToolError::InvalidConfig(format!(
            "SHA-256 esperado inválido na especificação de '{}'.",
            spec.id
        )));
    }
    validate_clean_path_str(Path::new(&spec.relative_install_dir), "destino relativo")
        .map_err(ToolError::InvalidConfig)?;
    Ok(())
}

pub(super) fn promote_staged_dir(
    staged_dir: &Path,
    dest_dir: &Path,
    backup_dir: &Path,
) -> Result<(), ToolError> {
    promote_staged_dir_with(staged_dir, dest_dir, backup_dir, |from, to| {
        fs::rename(from, to)
    })
}

pub(super) fn promote_staged_dir_with<F>(
    staged_dir: &Path,
    dest_dir: &Path,
    backup_dir: &Path,
    mut rename_fn: F,
) -> Result<(), ToolError>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    ensure_not_link(dest_dir, "diretório de destino da ferramenta").map_err(ToolError::Io)?;
    remove_dir_all_if_exists(backup_dir).map_err(ToolError::Io)?;

    let had_existing = match fs::symlink_metadata(dest_dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(ToolError::Io(format!(
                    "Destino {} é um link simbólico ou ponto de junção.",
                    dest_dir.display()
                )));
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            return Err(ToolError::Io(format!(
                "Não foi possível inspecionar destino {}: {err}.",
                dest_dir.display()
            )));
        }
    };

    if had_existing {
        rename_fn(dest_dir, backup_dir).map_err(|err| {
            ToolError::Io(format!(
                "Não foi possível mover instalação anterior de {} para backup: {err}.",
                dest_dir.display()
            ))
        })?;
    }

    if let Err(err) = rename_fn(staged_dir, dest_dir) {
        let mut msg = format!(
            "Falha ao promover nova instalação para {}: {err}.",
            dest_dir.display()
        );
        if had_existing {
            if let Err(rollback_err) = rename_fn(backup_dir, dest_dir) {
                msg.push_str(&format!(
                    " Falha adicional ao restaurar backup anterior: {rollback_err}."
                ));
            } else {
                msg.push_str(" Instalação anterior restaurada via rollback.");
            }
        }
        return Err(ToolError::Io(msg));
    }

    if had_existing {
        let _ = remove_dir_all_if_exists(backup_dir);
    }
    Ok(())
}
