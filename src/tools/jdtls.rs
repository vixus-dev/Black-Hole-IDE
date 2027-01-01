use super::manifest::{ToolManifest, read_manifest_in_dir};
use super::types::{
    ToolArchiveFormat, ToolId, ToolProvider, ToolSpec, canonical_clean_path, is_link_or_reparse,
    validate_clean_path_str,
};
use std::cmp::Ordering;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Versão oficial fixada do Eclipse JDT Language Server (compatível com JDK 21+).
pub const JDTLS_PINNED_VERSION: &str = "1.60.0-202606262232";

/// URL oficial do tarball do Eclipse JDT LS fixado nesta versão da IDE.
pub const JDTLS_DOWNLOAD_URL: &str = "https://download.eclipse.org/jdtls/milestones/1.60.0/jdt-language-server-1.60.0-202606262232.tar.gz";

/// Digest SHA-256 esperado para o tarball oficial fixado do Eclipse JDT LS.
pub const JDTLS_SHA256: &str = "e94c303d8198f977930803582738771fd18c52c5492878410bf222b1aa81ef1d";

/// Provedor oficial do Eclipse JDT LS para registro no `ToolRegistry`.
#[derive(Clone, Debug)]
pub struct JdtlsToolProvider {
    spec: ToolSpec,
}

impl Default for JdtlsToolProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl JdtlsToolProvider {
    pub fn new() -> Self {
        Self {
            spec: ToolSpec {
                id: ToolId::JDTLS,
                display_name: "Eclipse JDT Language Server".to_owned(),
                version: JDTLS_PINNED_VERSION.to_owned(),
                download_url: JDTLS_DOWNLOAD_URL.to_owned(),
                sha256: JDTLS_SHA256.to_owned(),
                archive_format: ToolArchiveFormat::TarGz,
                relative_install_dir: "jdtls".to_owned(),
            },
        }
    }
}

impl ToolProvider for JdtlsToolProvider {
    fn id(&self) -> &ToolId {
        &self.spec.id
    }

    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    fn validate_install_dir(&self, install_dir: &Path) -> Result<(), String> {
        validate_jdtls_home(install_dir).map(|_| ())
    }
}

/// Origem da instalação do Eclipse JDT LS detectada na máquina.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JdtlsInstallSource {
    Manual,
    Managed,
    Portable,
    Standalone,
}

/// Metadados resolvidos e validados de uma instalação do Eclipse JDT LS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JdtlsInstallation {
    pub home: PathBuf,
    pub launcher_jar: PathBuf,
    pub config_dir: PathBuf,
    pub config_ini: PathBuf,
    pub source: JdtlsInstallSource,
    pub manifest: Option<ToolManifest>,
    pub update_available: bool,
}

/// Resultado da busca ordenada pelo Eclipse JDT LS (`CA-IS-01`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JdtlsDetectionOutcome {
    Found(JdtlsInstallation),
    Missing { searched_locations: Vec<PathBuf> },
    InvalidManualPath { path: PathBuf, reason: String },
}

/// Configuração injetável de busca para detecção determinística do Eclipse JDT LS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JdtlsSearchConfig {
    pub manual_home: Option<PathBuf>,
    pub managed_tools_root: PathBuf,
    pub portable_dir: Option<PathBuf>,
    pub jdtls_home_env: Option<PathBuf>,
    pub path_dirs: Vec<PathBuf>,
    pub standalone_dirs: Vec<PathBuf>,
}

impl JdtlsSearchConfig {
    pub fn from_env(manual_home: Option<PathBuf>) -> Self {
        let portable_dir = std::env::current_dir()
            .ok()
            .map(|cwd| cwd.join(".tools").join("jdtls"));
        let jdtls_home_env = std::env::var_os("JDTLS_HOME")
            .filter(|v| !v.to_string_lossy().trim().is_empty())
            .map(PathBuf::from);
        let path_dirs = std::env::var_os("PATH")
            .map(|raw| std::env::split_paths(&raw).collect())
            .unwrap_or_default();

        Self {
            manual_home,
            managed_tools_root: default_tools_root(),
            portable_dir,
            jdtls_home_env,
            path_dirs,
            standalone_dirs: standard_jdtls_standalone_dirs(),
        }
    }
}

/// Retorna a pasta raiz gerenciada para ferramentas da IDE.
pub fn default_tools_root() -> PathBuf {
    resolve_tools_root_from_env(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("HOME"),
        std::env::temp_dir(),
        cfg!(windows),
    )
}

/// Retorna a pasta gerenciada padrão do Eclipse JDT LS.
pub fn default_jdtls_managed_dir() -> PathBuf {
    default_tools_root().join("jdtls")
}

pub(super) fn resolve_tools_root_from_env(
    local_app_data: Option<OsString>,
    xdg_data_home: Option<OsString>,
    home: Option<OsString>,
    temp_dir: PathBuf,
    is_windows: bool,
) -> PathBuf {
    if is_windows {
        if let Some(local) = non_empty_os_path(local_app_data) {
            return local.join("BlackHoleIDE").join("tools");
        }
    } else {
        if let Some(xdg) = non_empty_os_path(xdg_data_home) {
            return xdg.join("BlackHoleIDE").join("tools");
        }
        if let Some(home_dir) = non_empty_os_path(home) {
            return home_dir
                .join(".local")
                .join("share")
                .join("BlackHoleIDE")
                .join("tools");
        }
    }
    temp_dir.join("BlackHoleIDE").join("tools")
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

/// Retorna as pastas padrão de instalação standalone do JDT LS na máquina (exclui `.vscode/extensions`).
pub fn standard_jdtls_standalone_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        dirs.push(PathBuf::from(r"C:\Program Files\jdtls"));
        dirs.push(PathBuf::from(r"C:\tools\jdtls"));
        if let Some(profile) = non_empty_os_path(std::env::var_os("USERPROFILE")) {
            dirs.push(
                profile
                    .join("scoop")
                    .join("apps")
                    .join("jdtls")
                    .join("current"),
            );
        }
    }
    #[cfg(not(windows))]
    {
        dirs.push(PathBuf::from("/opt/jdtls"));
        if let Some(home) = non_empty_os_path(std::env::var_os("HOME")) {
            dirs.push(home.join(".local").join("share").join("jdtls"));
        }
    }
    dirs
}

/// Detecta o Eclipse JDT LS usando a configuração padrão do ambiente.
pub fn detect_jdtls_installation(manual_home: Option<&Path>) -> JdtlsDetectionOutcome {
    let manual = manual_home
        .filter(|p| !p.to_string_lossy().trim().is_empty())
        .map(Path::to_path_buf);
    detect_jdtls_with_config(&JdtlsSearchConfig::from_env(manual))
}

/// Detecta o Eclipse JDT LS seguindo rigorosamente a ordem 1 (manual) -> 2 (gerenciada/portátil) -> 3 (standalone).
pub fn detect_jdtls_with_config(config: &JdtlsSearchConfig) -> JdtlsDetectionOutcome {
    if let Some(manual) = config
        .manual_home
        .as_deref()
        .filter(|p| !p.to_string_lossy().trim().is_empty())
    {
        return match validate_jdtls_home(manual) {
            Ok(mut install) => {
                install.source = JdtlsInstallSource::Manual;
                JdtlsDetectionOutcome::Found(install)
            }
            Err(reason) => JdtlsDetectionOutcome::InvalidManualPath {
                path: manual.to_path_buf(),
                reason,
            },
        };
    }

    let mut searched_locations = Vec::new();

    // Etapa 2a: pasta gerenciada pela IDE
    let managed_dir = config.managed_tools_root.join("jdtls");
    searched_locations.push(managed_dir.clone());
    if let Some(install) = try_validate_managed(&managed_dir, JdtlsInstallSource::Managed) {
        return JdtlsDetectionOutcome::Found(install);
    }

    // Etapa 2b: fallback portátil local (.tools/jdtls)
    if let Some(portable_dir) = &config.portable_dir {
        searched_locations.push(portable_dir.clone());
        if let Some(install) = try_validate_managed(portable_dir, JdtlsInstallSource::Portable) {
            return JdtlsDetectionOutcome::Found(install);
        }
    }

    // Etapa 3: instalações standalone (`JDTLS_HOME`, `PATH`, pastas padrão; sem `.vscode/extensions`)
    let mut standalone_candidates = Vec::new();
    if let Some(env_home) = &config.jdtls_home_env {
        standalone_candidates.push(env_home.clone());
    }
    standalone_candidates.extend(find_jdtls_candidates_in_path(&config.path_dirs));
    standalone_candidates.extend(config.standalone_dirs.iter().cloned());

    for candidate in standalone_candidates {
        if is_vscode_extension_path(&candidate) {
            continue;
        }
        searched_locations.push(candidate.clone());
        if let Ok(mut install) = validate_jdtls_home(&candidate) {
            install.source = JdtlsInstallSource::Standalone;
            return JdtlsDetectionOutcome::Found(install);
        }
    }

    JdtlsDetectionOutcome::Missing { searched_locations }
}

fn try_validate_managed(dir: &Path, source: JdtlsInstallSource) -> Option<JdtlsInstallation> {
    let mut install = validate_jdtls_home(dir).ok()?;
    install.source = source;
    if let Ok(Some(manifest)) = read_manifest_in_dir(&install.home)
        && manifest.tool_id == ToolId::JDTLS
    {
        install.update_available = manifest.version != JDTLS_PINNED_VERSION;
        install.manifest = Some(manifest);
    }
    Some(install)
}

fn find_jdtls_candidates_in_path(path_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let bin_names: &[&str] = if cfg!(windows) {
        &["jdtls.bat", "jdtls.cmd", "jdtls"]
    } else {
        &["jdtls"]
    };

    let mut candidates = Vec::new();
    for dir in path_dirs {
        if is_vscode_extension_path(dir) {
            continue;
        }
        let Ok(dir_meta) = fs::symlink_metadata(dir) else {
            continue;
        };
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            continue;
        }
        for bin_name in bin_names {
            let bin_path = dir.join(bin_name);
            let Ok(bin_meta) = fs::symlink_metadata(&bin_path) else {
                continue;
            };
            if is_link_or_reparse(&bin_meta) || !bin_meta.is_file() {
                continue;
            }
            if dir
                .file_name()
                .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("bin"))
                && let Some(parent) = dir.parent()
            {
                candidates.push(parent.to_path_buf());
            }
            candidates.push(dir.to_path_buf());
        }
    }
    candidates
}

fn is_vscode_extension_path(path: &Path) -> bool {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    normalized.contains("/.vscode/extensions")
        || normalized.contains("/.vscode-insiders/extensions")
}

/// Valida uma pasta raiz do Eclipse JDT LS, rejeitando symlinks/junções e escolhendo o launcher JAR de forma determinística.
pub fn validate_jdtls_home(home: &Path) -> Result<JdtlsInstallation, String> {
    validate_clean_path_str(home, "Eclipse JDT LS")?;
    let meta = fs::symlink_metadata(home).map_err(|err| {
        format!(
            "Instalação do Eclipse JDT LS não encontrada em {}: {err}.",
            home.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "A pasta do Eclipse JDT LS é um link simbólico ou ponto de junção e foi rejeitada: {}.",
            home.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "O caminho do Eclipse JDT LS não é uma pasta válida: {}.",
            home.display()
        ));
    }

    let safe_home = canonical_clean_path(home)?;
    let plugins_dir = safe_home.join("plugins");
    let plugins_meta = fs::symlink_metadata(&plugins_dir).map_err(|_| {
        format!(
            "Pasta 'plugins' ausente na instalação do Eclipse JDT LS em {}.",
            safe_home.display()
        )
    })?;
    if is_link_or_reparse(&plugins_meta) || !plugins_meta.is_dir() {
        return Err(format!(
            "Pasta 'plugins' inválida ou link simbólico em {}.",
            plugins_dir.display()
        ));
    }

    let launcher_jar = find_deterministic_launcher_jar(&plugins_dir)?;

    let config_name = platform_config_dir_name();
    let config_dir = safe_home.join(config_name);
    let config_meta = fs::symlink_metadata(&config_dir).map_err(|_| {
        format!(
            "Diretório de configuração '{}' ausente na instalação do Eclipse JDT LS em {}.",
            config_name,
            safe_home.display()
        )
    })?;
    if is_link_or_reparse(&config_meta) || !config_meta.is_dir() {
        return Err(format!(
            "Diretório de configuração '{}' inválido ou link simbólico em {}.",
            config_name,
            config_dir.display()
        ));
    }

    let config_ini = config_dir.join("config.ini");
    let ini_meta = fs::symlink_metadata(&config_ini).map_err(|_| {
        format!(
            "Arquivo obrigatório '{}/config.ini' ausente na instalação do Eclipse JDT LS em {}.",
            config_name,
            safe_home.display()
        )
    })?;
    if is_link_or_reparse(&ini_meta) || !ini_meta.is_file() {
        return Err(format!(
            "Arquivo '{}/config.ini' inválido ou link simbólico em {}.",
            config_name,
            config_ini.display()
        ));
    }

    Ok(JdtlsInstallation {
        home: safe_home,
        launcher_jar,
        config_dir,
        config_ini,
        source: JdtlsInstallSource::Standalone,
        manifest: None,
        update_available: false,
    })
}

fn find_deterministic_launcher_jar(plugins_dir: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(plugins_dir).map_err(|err| {
        format!(
            "Não foi possível listar 'plugins' em {}: {err}.",
            plugins_dir.display()
        )
    })?;

    let mut launchers: Vec<(String, PathBuf)> = Vec::new();
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            continue;
        };
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !file_name.starts_with("org.eclipse.equinox.launcher_") || !file_name.ends_with(".jar") {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !is_link_or_reparse(&meta) && meta.is_file() {
            launchers.push((file_name, path));
        }
    }

    if launchers.is_empty() {
        return Err(format!(
            "Launcher 'org.eclipse.equinox.launcher_*.jar' não encontrado em {}.",
            plugins_dir.display()
        ));
    }

    launchers.sort_by(|(name_a, _), (name_b, _)| compare_launcher_names_desc(name_a, name_b));
    Ok(launchers.into_iter().next().expect("lista não vazia").1)
}

fn compare_launcher_names_desc(a: &str, b: &str) -> Ordering {
    let ver_a = parse_numeric_segments(a);
    let ver_b = parse_numeric_segments(b);
    ver_b.cmp(&ver_a).then_with(|| b.cmp(a))
}

pub(super) fn parse_numeric_segments(raw: &str) -> Vec<u32> {
    let mut parts = Vec::new();
    let mut digits = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            if let Ok(val) = digits.parse::<u32>() {
                parts.push(val);
            }
            digits.clear();
        }
    }
    if !digits.is_empty()
        && let Ok(val) = digits.parse::<u32>()
    {
        parts.push(val);
    }
    parts
}

fn platform_config_dir_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "config_win"
    } else if cfg!(target_os = "macos") {
        "config_mac"
    } else {
        "config_linux"
    }
}
