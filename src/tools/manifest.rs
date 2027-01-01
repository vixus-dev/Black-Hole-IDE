use super::sha256::is_valid_sha256_hex;
use super::types::{ToolId, ensure_not_link, ensure_safe_dir, is_link_or_reparse};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const TOOL_MANIFEST_FILENAME: &str = ".blackhole-tool.dat";
pub const TOOL_MANIFEST_SCHEMA_VERSION: u32 = 1;

static MANIFEST_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Metadados gravados em `.blackhole-tool.dat` dentro da pasta gerenciada da ferramenta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolManifest {
    pub schema_version: u32,
    pub tool_id: ToolId,
    pub version: String,
    pub sha256: String,
    pub installed_epoch_secs: u64,
}

impl ToolManifest {
    pub fn new(tool_id: ToolId, version: impl Into<String>, sha256: impl Into<String>) -> Self {
        Self {
            schema_version: TOOL_MANIFEST_SCHEMA_VERSION,
            tool_id,
            version: version.into(),
            sha256: sha256.into().to_ascii_lowercase(),
            installed_epoch_secs: current_epoch_secs(),
        }
    }
}

pub fn serialize_manifest(manifest: &ToolManifest) -> Result<String, String> {
    validate_manifest(manifest)?;
    Ok(format!(
        "schema_version={}\ntool_id={}\nversion={}\nsha256={}\ninstalled_epoch_secs={}\n",
        manifest.schema_version,
        manifest.tool_id.as_str(),
        manifest.version.trim(),
        manifest.sha256.trim().to_ascii_lowercase(),
        manifest.installed_epoch_secs
    ))
}

pub fn deserialize_manifest(raw: &str) -> Result<ToolManifest, String> {
    let mut schema_version: Option<u32> = None;
    let mut tool_id: Option<ToolId> = None;
    let mut version: Option<String> = None;
    let mut sha256: Option<String> = None;
    let mut installed_epoch_secs: Option<u64> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            return Err(format!(
                "Linha inválida no manifesto de ferramenta: '{trimmed}'."
            ));
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido no manifesto: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "tool_id" => {
                tool_id = Some(ToolId::new(value)?);
            }
            "version" => {
                version = Some(value.to_owned());
            }
            "sha256" => {
                sha256 = Some(value.to_ascii_lowercase());
            }
            "installed_epoch_secs" => {
                let parsed = value.parse::<u64>().map_err(|_| {
                    format!("installed_epoch_secs inválido no manifesto: '{value}'.")
                })?;
                installed_epoch_secs = Some(parsed);
            }
            _ => {}
        }
    }

    let manifest = ToolManifest {
        schema_version: schema_version
            .ok_or_else(|| "Manifesto de ferramenta sem schema_version.".to_owned())?,
        tool_id: tool_id.ok_or_else(|| "Manifesto de ferramenta sem tool_id.".to_owned())?,
        version: version.ok_or_else(|| "Manifesto de ferramenta sem version.".to_owned())?,
        sha256: sha256.ok_or_else(|| "Manifesto de ferramenta sem sha256.".to_owned())?,
        installed_epoch_secs: installed_epoch_secs.unwrap_or(0),
    };
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn validate_manifest(manifest: &ToolManifest) -> Result<(), String> {
    if manifest.schema_version != TOOL_MANIFEST_SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema de manifesto não suportada: {}.",
            manifest.schema_version
        ));
    }
    let version = manifest.version.trim();
    if version.is_empty()
        || version.contains('\0')
        || version.contains('\r')
        || version.contains('\n')
    {
        return Err("Versão inválida no manifesto de ferramenta.".to_owned());
    }
    if !is_valid_sha256_hex(manifest.sha256.trim()) {
        return Err(format!(
            "SHA-256 inválido no manifesto de ferramenta: '{}'.",
            manifest.sha256
        ));
    }
    Ok(())
}

pub fn read_manifest_in_dir(install_dir: &Path) -> Result<Option<ToolManifest>, String> {
    let manifest_path = install_dir.join(TOOL_MANIFEST_FILENAME);
    let meta = match fs::symlink_metadata(&manifest_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(format!(
                "Não foi possível consultar manifesto em {}: {err}.",
                manifest_path.display()
            ));
        }
    };
    if is_link_or_reparse(&meta) || !meta.is_file() {
        return Err(format!(
            "Manifesto inválido ou link simbólico em {}.",
            manifest_path.display()
        ));
    }
    let content = fs::read_to_string(&manifest_path).map_err(|err| {
        format!(
            "Não foi possível ler o manifesto {}: {err}.",
            manifest_path.display()
        )
    })?;
    deserialize_manifest(&content).map(Some)
}

pub fn write_manifest_atomic(install_dir: &Path, manifest: &ToolManifest) -> Result<(), String> {
    ensure_safe_dir(install_dir)?;
    let destination = install_dir.join(TOOL_MANIFEST_FILENAME);
    ensure_not_link(&destination, "manifesto de ferramenta")?;
    let serialized = serialize_manifest(manifest)?;

    let seq = MANIFEST_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = install_dir.join(format!(".blackhole-tool-{}-{seq}.tmp", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|err| {
                format!(
                    "Não foi possível criar arquivo temporário de manifesto {}: {err}.",
                    tmp_path.display()
                )
            })?;
        file.write_all(serialized.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|err| {
                format!(
                    "Não foi possível gravar manifesto temporário {}: {err}.",
                    tmp_path.display()
                )
            })?;
        drop(file);
        fs::rename(&tmp_path, &destination).map_err(|err| {
            format!(
                "Não foi possível finalizar gravação de {}: {err}.",
                destination.display()
            )
        })
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
