use super::SCHEMA_VERSION;
use super::clusters::validate_cluster_id;
use super::models::WorkspaceManifest;
use super::projects::validate_project_id;
use crate::documents::same_file_path;
#[cfg(test)]
use std::cell::Cell;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const MAX_WORKSPACE_ID_LEN: usize = 64;
const MAX_SLUG_BASE_LEN: usize = 48;
pub(super) const MAX_RECENT_WORKSPACES: usize = 32;
pub(super) const MAX_ARCHIVE_ENTRIES: usize = 10_000;
pub(super) const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

pub(super) static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
thread_local! {
    static THREAD_SYNC_ALL_COUNT: Cell<u64> = const { Cell::new(0) };
}

#[cfg(test)]
pub(super) fn sync_all_count_on_current_thread() -> u64 {
    THREAD_SYNC_ALL_COUNT.with(Cell::get)
}

/// Resolve o diretório raiz padrão de workspaces do usuário.
pub fn default_workspace_root() -> PathBuf {
    resolve_default_root(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
        std::env::temp_dir(),
    )
}

pub(super) fn resolve_default_root(
    local_app_data: Option<OsString>,
    home: Option<OsString>,
    temp_dir: PathBuf,
) -> PathBuf {
    if let Some(local) = local_app_data.filter(|value| !value.to_string_lossy().trim().is_empty()) {
        return PathBuf::from(local).join(".blackhole");
    }
    if let Some(home) = home.filter(|value| !value.to_string_lossy().trim().is_empty()) {
        return PathBuf::from(home).join(".blackhole");
    }
    temp_dir.join(".blackhole")
}

/// Valida se um ID de workspace é seguro para uso como nome de pasta no Windows e Unix.
pub fn validate_workspace_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("O identificador do workspace não pode estar vazio.".to_owned());
    }
    if id.len() > MAX_WORKSPACE_ID_LEN {
        return Err(format!(
            "O identificador do workspace excede {MAX_WORKSPACE_ID_LEN} bytes."
        ));
    }
    if id.trim() != id || id.starts_with('.') || id.ends_with('.') {
        return Err(format!(
            "Identificador de workspace inválido (espaços ou pontos nas extremidades): '{id}'."
        ));
    }
    if id == "." || id == ".." || id.contains("..") {
        return Err(format!(
            "Identificador de workspace inválido (sequência de navegação '..'): '{id}'."
        ));
    }
    for ch in id.chars() {
        if ch == '\0'
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            return Err(format!(
                "Identificador de workspace contém caractere proibido: '{id}'."
            ));
        }
    }
    let mut components = Path::new(id).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!(
                "Identificador de workspace deve ser um único segmento de caminho: '{id}'."
            ));
        }
    }
    if is_reserved_windows_name(id) {
        return Err(format!(
            "Identificador de workspace usa nome reservado do Windows: '{id}'."
        ));
    }
    Ok(())
}

/// Gera um slug ASCII seguro e válido para sistema de arquivos a partir do nome do workspace.
pub fn slugify_workspace_id(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;

    for ch in name.chars() {
        if let Some(ascii) = fold_to_ascii_alnum(ch) {
            slug.push(ascii);
            last_dash = false;
        } else if (ch.is_whitespace() || matches!(ch, '-' | '_' | '.' | '/' | '\\'))
            && !slug.is_empty()
            && !last_dash
        {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= MAX_SLUG_BASE_LEN {
            break;
        }
    }

    let trimmed = slug.trim_matches('-').to_owned();
    let base = if trimmed.is_empty() {
        "workspace".to_owned()
    } else {
        trimmed
    };

    if is_reserved_windows_name(&base) {
        format!("ws-{base}")
    } else {
        base
    }
}

pub(super) fn validate_workspace_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do workspace não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') {
        return Err("O nome do workspace contém caractere NUL inválido.".to_owned());
    }
    Ok(trimmed)
}

pub(super) fn validate_manifest(manifest: &WorkspaceManifest) -> Result<(), String> {
    if manifest.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada para workspace.dat: {}.",
            manifest.schema_version
        ));
    }
    validate_workspace_id(&manifest.id)?;
    validate_workspace_name(&manifest.name)?;
    for cluster_id in &manifest.cluster_ids {
        validate_cluster_id(cluster_id)?;
    }
    for project in &manifest.projects {
        if !project.id.is_empty() {
            validate_project_id(&project.id)?;
        }
    }
    if !manifest.settings.font_size.is_finite() || manifest.settings.font_size <= 0.0 {
        return Err(format!(
            "Tamanho de fonte inválido no workspace: {}.",
            manifest.settings.font_size
        ));
    }
    Ok(())
}

pub(super) fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn fold_to_ascii_alnum(ch: char) -> Option<char> {
    if ch.is_ascii_alphanumeric() {
        return Some(ch.to_ascii_lowercase());
    }
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' | 'Å' => {
            Some('a')
        }
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => Some('e'),
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => Some('i'),
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => Some('o'),
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => Some('u'),
        'ç' | 'Ç' => Some('c'),
        'ñ' | 'Ñ' => Some('n'),
        'ý' | 'ÿ' | 'Ý' => Some('y'),
        _ => None,
    }
}

pub(super) fn normalize_existing_dir(path: &Path) -> Result<PathBuf, String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') {
        return Err("O caminho do projeto contém caractere NUL inválido.".to_owned());
    }
    let meta = fs::symlink_metadata(path).map_err(|error| {
        format!(
            "Não foi possível localizar a pasta do projeto {}: {error}.",
            path.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "A pasta do projeto é um link simbólico ou ponto de junção e não pode ser adicionada: {}.",
            path.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "O caminho informado não é uma pasta de projeto: {}.",
            path.display()
        ));
    }
    let canonical = fs::canonicalize(path).map_err(|error| {
        format!(
            "Não foi possível resolver o caminho absoluto da pasta {}: {error}.",
            path.display()
        )
    })?;
    let clean = strip_verbatim_prefix(&canonical);
    if clean.to_str().is_none() {
        return Err(format!(
            "O caminho do projeto contém caracteres Unicode inválidos: {}.",
            clean.display()
        ));
    }
    Ok(clean)
}

pub(super) fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

pub(super) fn same_clean_path(first: &Path, second: &Path) -> bool {
    let first_clean = strip_verbatim_prefix(first);
    let second_clean = strip_verbatim_prefix(second);
    same_file_path(&first_clean, &second_clean)
}

pub(super) fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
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

pub(super) fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "O diretório é um link simbólico ou ponto de junção e não será usado: {}.",
                    dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho existe mas não é uma pasta: {}.",
                    dir.display()
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).map_err(|create_err| {
                format!(
                    "Não foi possível criar a pasta {}: {create_err}.",
                    dir.display()
                )
            })
        }
        Err(error) => Err(format!(
            "Não foi possível consultar a pasta {}: {error}.",
            dir.display()
        )),
    }
}

pub(super) fn ensure_not_link_or_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "Recusando sobrescrever link simbólico ou ponto de junção: {}.",
                    path.display()
                ));
            }
            if meta.is_dir() {
                return Err(format!(
                    "O destino é uma pasta e não pode ser sobrescrito como arquivo: {}.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "Não foi possível consultar o destino {}: {error}.",
            path.display()
        )),
    }
}

pub(super) struct StagedFile {
    pub(super) path: PathBuf,
}

impl StagedFile {
    pub(super) fn create_empty(destination: &Path) -> Result<Self, String> {
        let parent = destination
            .parent()
            .ok_or_else(|| "O arquivo de destino precisa ter uma pasta pai válida.".to_owned())?;
        ensure_safe_dir(parent)?;
        for _ in 0..32 {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".black-hole-ws-{}-{seq}.tmp", std::process::id()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    drop(file);
                    return Ok(Self { path: candidate });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "Não foi possível criar arquivo temporário para {}: {error}.",
                        destination.display()
                    ));
                }
            }
        }
        Err(format!(
            "Não foi possível alocar arquivo temporário exclusivo para {}.",
            destination.display()
        ))
    }

    fn write_all_synced(destination: &Path, bytes: &[u8]) -> Result<Self, String> {
        let staged = Self::create_empty(destination)?;
        let mut file = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&staged.path)
            .map_err(|error| {
                format!(
                    "Não foi possível abrir arquivo temporário para {}: {error}.",
                    destination.display()
                )
            })?;
        file.write_all(bytes)
            .and_then(|()| {
                #[cfg(test)]
                THREAD_SYNC_ALL_COUNT.with(|counter| counter.set(counter.get() + 1));
                file.sync_all()
            })
            .map_err(|error| {
                format!(
                    "Não foi possível gravar dados temporários para {}: {error}.",
                    destination.display()
                )
            })?;
        drop(file);
        Ok(staged)
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(super) fn atomic_write_bytes(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_not_link_or_dir(destination)?;
    let staged = StagedFile::write_all_synced(destination, bytes)?;
    fs::rename(&staged.path, destination).map_err(|error| {
        format!(
            "Não foi possível gravar {} de forma atômica: {error}.",
            destination.display()
        )
    })
}
