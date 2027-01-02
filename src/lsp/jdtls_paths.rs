//! Isolamento de diretórios de dados/configuração do Eclipse JDT LS e normalização de URIs/caminhos.

use super::jdtls_classpath::is_link_or_reparse;
use crate::runtime::jvm_safe_path;
use crate::tools::sha256_hex;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Retorna a pasta raiz padrão para os caches de dados isolados do JDT LS.
pub fn default_jdtls_data_root() -> PathBuf {
    resolve_jdtls_data_root_from_env(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
        std::env::temp_dir(),
        cfg!(windows),
    )
}

pub(super) fn resolve_jdtls_data_root_from_env(
    local_app_data: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home: Option<OsString>,
    temp_dir: PathBuf,
    is_windows: bool,
) -> PathBuf {
    if is_windows {
        if let Some(local) = non_empty_os_path(local_app_data) {
            return local.join("BlackHoleIDE").join("jdtls-data");
        }
    } else {
        if let Some(xdg) = non_empty_os_path(xdg_data_home) {
            return xdg.join("BlackHoleIDE").join("jdtls-data");
        }
        if let Some(home_dir) = non_empty_os_path(home) {
            return home_dir
                .join(".local")
                .join("share")
                .join("BlackHoleIDE")
                .join("jdtls-data");
        }
    }
    temp_dir.join("BlackHoleIDE").join("jdtls-data")
}

/// Calcula um hash determinístico SHA-256 truncado (128 bits = 32 hex chars) para isolar o data dir.
pub fn workspace_hash_hex(workspace_key: &str) -> String {
    let digest = sha256_hex(workspace_key.trim().as_bytes());
    digest[..32].to_owned()
}

/// Garante o diretório isolado `<data_root>/<workspace-hash>` e a subpasta gravável `<data_dir>/config`,
/// rejeitando links simbólicos/junções em `data_root`, ancestrais e alvos, com validação de contenção.
pub fn ensure_isolated_jdtls_data_dir(
    data_root: &Path,
    workspace_key: &str,
) -> Result<PathBuf, String> {
    if workspace_key.trim().is_empty() {
        return Err("Identificador de workspace vazio para diretório de dados JDT LS.".to_owned());
    }

    ensure_ancestors_not_links(data_root, "raiz de dados do JDT LS")?;
    ensure_real_directory(data_root, "raiz de dados do JDT LS")?;

    let canonical_root = canonical_non_link_dir(data_root, "raiz de dados do JDT LS")?;
    let hash = workspace_hash_hex(workspace_key);
    let data_dir = canonical_root.join(hash);

    ensure_real_directory(&data_dir, "diretório de dados do JDT LS")?;
    let canonical_data = canonical_non_link_dir(&data_dir, "diretório de dados do JDT LS")?;
    if !path_starts_with_ci(&canonical_data, &canonical_root)
        || same_path_ci(&canonical_data, &canonical_root)
    {
        return Err(format!(
            "Diretório de dados do JDT LS escapou da raiz isolada: {}",
            canonical_data.display()
        ));
    }

    let workspace_config_dir = canonical_data.join("config");
    ensure_real_directory(
        &workspace_config_dir,
        "diretório de configuração gravável do JDT LS",
    )?;
    let canonical_config = canonical_non_link_dir(
        &workspace_config_dir,
        "diretório de configuração gravável do JDT LS",
    )?;
    if !path_starts_with_ci(&canonical_config, &canonical_data)
        || same_path_ci(&canonical_config, &canonical_data)
    {
        return Err(format!(
            "Diretório de configuração do JDT LS escapou do data dir isolado: {}",
            canonical_config.display()
        ));
    }

    Ok(canonical_data)
}

pub(super) fn normalize_uri_key(uri: &str) -> String {
    let decoded = uri.trim().replace("%3A", ":").replace("%3a", ":");
    let unified = if decoded
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"))
    {
        let rest = &decoded[5..];
        let body = if let Some(after_slashes) = rest.strip_prefix("//") {
            if after_slashes
                .get(..10)
                .is_some_and(|host| host.eq_ignore_ascii_case("localhost/"))
            {
                format!("//{}", &after_slashes[9..])
            } else {
                rest.to_owned()
            }
        } else if rest.starts_with('/') {
            format!("//{rest}")
        } else {
            rest.to_owned()
        };
        format!("file:{body}")
    } else {
        decoded
    };
    let trimmed = unified.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn same_path_ci(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

fn ensure_ancestors_not_links(path: &Path, label: &str) -> Result<(), String> {
    for ancestor in path.ancestors() {
        if ancestor.parent().is_none() || ancestor.as_os_str().is_empty() {
            break;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "Ancestral de {label} é um link simbólico ou junção e foi rejeitado: {}",
                        ancestor.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "Ancestral de {label} não é uma pasta válida: {}",
                        ancestor.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(format!(
                    "Não foi possível validar ancestral de {label} em {}: {err}",
                    ancestor.display()
                ));
            }
        }
    }
    Ok(())
}

fn ensure_real_directory(dir: &Path, label: &str) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "{label} é um link simbólico ou junção e foi rejeitado: {}",
                    dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!("{label} não é uma pasta válida: {}", dir.display()));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).map_err(|create_err| {
                format!(
                    "Não foi possível criar {label} em {}: {create_err}",
                    dir.display()
                )
            })
        }
        Err(err) => Err(format!(
            "Não foi possível consultar {label} em {}: {err}",
            dir.display()
        )),
    }
}

fn canonical_non_link_dir(dir: &Path, label: &str) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(dir).map_err(|err| {
        format!(
            "Não foi possível consultar {label} em {}: {err}",
            dir.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "{label} é um link simbólico ou junção e foi rejeitado: {}",
            dir.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!("{label} não é uma pasta válida: {}", dir.display()));
    }
    let canonical = fs::canonicalize(dir).map_err(|err| {
        format!(
            "Não foi possível resolver caminho canônico de {label} em {}: {err}",
            dir.display()
        )
    })?;
    let canon_meta = fs::symlink_metadata(&canonical).map_err(|err| {
        format!(
            "Não foi possível validar caminho canônico de {label} em {}: {err}",
            canonical.display()
        )
    })?;
    if is_link_or_reparse(&canon_meta) || !canon_meta.is_dir() {
        return Err(format!(
            "Caminho canônico de {label} é inválido ou link simbólico: {}",
            canonical.display()
        ));
    }
    Ok(jvm_safe_path(&canonical))
}

fn path_starts_with_ci(path: &Path, prefix: &Path) -> bool {
    if !cfg!(windows) {
        return path.starts_with(prefix);
    }
    let mut path_comps = path.components();
    for pref_comp in prefix.components() {
        let Some(p_comp) = path_comps.next() else {
            return false;
        };
        if !p_comp
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&pref_comp.as_os_str().to_string_lossy())
        {
            return false;
        }
    }
    true
}

fn non_empty_os_path(value: Option<OsString>) -> Option<PathBuf> {
    let os = value?;
    let trimmed = os.to_string_lossy().trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}
