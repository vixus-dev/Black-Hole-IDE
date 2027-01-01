use super::manifest::{ToolManifest, read_manifest_in_dir};
use super::types::{
    ToolArchiveFormat, ToolId, ToolProvider, ToolSpec, canonical_clean_path, is_link_or_reparse,
    strip_verbatim_prefix, validate_clean_path_str,
};
use crate::runtime::WakeCallback;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::thread;

const EDITOR_EXTENSION_PARENT_DIRS: &[&str] = &[
    ".vscode",
    ".vscode-insiders",
    ".vscode-oss",
    ".vscode-server",
    ".cursor",
    ".vscodium",
    ".windsurf",
];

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
        let portable_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(".tools").join("jdtls")));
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
        std::env::consts::OS,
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
    target_os: &str,
) -> PathBuf {
    let base = match target_os {
        "windows" => non_empty_os_path(local_app_data),
        "macos" => non_empty_os_path(home).map(|h| h.join("Library").join("Application Support")),
        _ => non_empty_os_path(xdg_data_home)
            .or_else(|| non_empty_os_path(home).map(|h| h.join(".local").join("share"))),
    };
    base.unwrap_or(temp_dir).join("BlackHoleIDE").join("tools")
}

fn non_empty_os_path(value: Option<OsString>) -> Option<PathBuf> {
    let trimmed = value?.to_string_lossy().trim().to_owned();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

/// Retorna as pastas padrão de instalação standalone do JDT LS na máquina (exclui extensões de editores).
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

/// Handle não bloqueante para detecção do Eclipse JDT LS em thread de background.
pub struct JdtlsDetectionHandle {
    rx: mpsc::Receiver<JdtlsDetectionOutcome>,
    join: Option<thread::JoinHandle<()>>,
}

impl JdtlsDetectionHandle {
    fn finish_join(&mut self) {
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }

    fn empty_missing() -> JdtlsDetectionOutcome {
        JdtlsDetectionOutcome::Missing {
            searched_locations: Vec::new(),
        }
    }

    /// Consulta se a detecção já terminou sem bloquear a thread chamadora (adequado à UI).
    pub fn try_take(&mut self) -> Option<JdtlsDetectionOutcome> {
        match self.rx.try_recv() {
            Ok(result) => {
                self.finish_join();
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.finish_join();
                Some(Self::empty_missing())
            }
        }
    }

    /// Aguarda a conclusão da thread de detecção e devolve o resultado.
    pub fn wait(mut self) -> JdtlsDetectionOutcome {
        let result = self.rx.recv().unwrap_or_else(|_| Self::empty_missing());
        self.finish_join();
        result
    }
}

impl Drop for JdtlsDetectionHandle {
    fn drop(&mut self) {
        self.join.take();
    }
}

/// Dispara a detecção do Eclipse JDT LS em background sem bloquear a thread de UI.
pub fn detect_jdtls_async(
    config: JdtlsSearchConfig,
    waker: Option<WakeCallback>,
) -> JdtlsDetectionHandle {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("black-hole-jdtls-detect".to_owned())
        .spawn(move || {
            let result = detect_jdtls_with_config(&config);
            let _ = tx.send(result);
            if let Some(wake) = waker {
                wake();
            }
        });

    match spawned {
        Ok(handle) => JdtlsDetectionHandle {
            rx,
            join: Some(handle),
        },
        Err(_) => {
            let (fallback_tx, fallback_rx) = mpsc::channel();
            let _ = fallback_tx.send(JdtlsDetectionHandle::empty_missing());
            JdtlsDetectionHandle {
                rx: fallback_rx,
                join: None,
            }
        }
    }
}

/// Detecta o Eclipse JDT LS seguindo rigorosamente a ordem 1 (manual) -> 2 (gerenciada/portátil) -> 3 (standalone).
pub fn detect_jdtls_with_config(config: &JdtlsSearchConfig) -> JdtlsDetectionOutcome {
    if let Some(manual) = config
        .manual_home
        .as_deref()
        .filter(|p| !p.to_string_lossy().trim().is_empty())
    {
        return match validate_jdtls_home_readonly(manual, false) {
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

    // Etapa 2b: fallback portátil local (.tools/jdtls junto ao executável)
    if let Some(portable_dir) = &config.portable_dir {
        searched_locations.push(portable_dir.clone());
        if let Some(install) = try_validate_managed(portable_dir, JdtlsInstallSource::Portable) {
            return JdtlsDetectionOutcome::Found(install);
        }
    }

    // Etapa 3: instalações standalone (`JDTLS_HOME`, `PATH`, pastas padrão; sem extensões de editores)
    let mut raw_candidates = Vec::new();
    if let Some(env_home) = &config.jdtls_home_env {
        raw_candidates.push(env_home.clone());
    }
    raw_candidates.extend(find_jdtls_candidates_in_path(&config.path_dirs));
    raw_candidates.extend(config.standalone_dirs.iter().cloned());

    for candidate in dedup_paths_preserving_order(raw_candidates) {
        if is_vscode_extension_path(&candidate) {
            continue;
        }
        searched_locations.push(candidate.clone());
        if let Ok(mut install) = validate_jdtls_home_readonly(&candidate, true) {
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
        install.update_available =
            is_installed_version_older(&manifest.version, JDTLS_PINNED_VERSION);
        install.manifest = Some(manifest);
    }
    Some(install)
}

pub(super) fn is_installed_version_older(installed: &str, pinned: &str) -> bool {
    let (inst, pin) = (installed.trim(), pinned.trim());
    if inst == pin {
        return false;
    }
    let inst_parts = parse_numeric_segments(inst);
    let pin_parts = parse_numeric_segments(pin);
    if inst_parts.is_empty() || pin_parts.is_empty() {
        return inst != pin;
    }
    inst_parts < pin_parts
}

fn validate_jdtls_home_readonly(
    home: &Path,
    reject_editor_extension: bool,
) -> Result<JdtlsInstallation, String> {
    validate_clean_path_str(home, "Eclipse JDT LS")?;
    let meta = fs::metadata(home).map_err(|err| {
        format!(
            "Instalação do Eclipse JDT LS não encontrada em {}: {err}.",
            home.display()
        )
    })?;
    if !meta.is_dir() {
        return Err(format!(
            "O caminho do Eclipse JDT LS não é uma pasta válida: {}.",
            home.display()
        ));
    }
    let canonical = fs::canonicalize(home).map_err(|err| {
        format!(
            "Falha ao resolver caminho absoluto {}: {err}.",
            home.display()
        )
    })?;
    let resolved = strip_verbatim_prefix(&canonical);
    if reject_editor_extension && is_vscode_extension_path(&resolved) {
        return Err(format!(
            "Instalação em pasta de extensões de outro editor ignorada: {}.",
            resolved.display()
        ));
    }
    validate_jdtls_home(&resolved)
}

fn find_jdtls_candidates_in_path(path_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let bin_names: &[&str] = if cfg!(windows) {
        &["jdtls.bat", "jdtls.cmd", "jdtls"]
    } else {
        &["jdtls"]
    };

    let mut candidates = Vec::new();
    for dir in path_dirs {
        if is_vscode_extension_path(dir) || !fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let resolved_dir = fs::canonicalize(dir)
            .map(|p| strip_verbatim_prefix(&p))
            .unwrap_or_else(|_| dir.clone());
        if is_vscode_extension_path(&resolved_dir) {
            continue;
        }
        for bin_name in bin_names {
            let bin_path = dir.join(bin_name);
            if !fs::metadata(&bin_path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let resolved_bin = fs::canonicalize(&bin_path)
                .map(|p| strip_verbatim_prefix(&p))
                .unwrap_or_else(|_| bin_path.clone());
            if is_vscode_extension_path(&resolved_bin) {
                break;
            }
            if let Some(bin_dir) = resolved_bin.parent() {
                push_bin_parent_candidates(bin_dir, &mut candidates);
            }
            if resolved_bin.parent() != Some(resolved_dir.as_path()) {
                push_bin_parent_candidates(&resolved_dir, &mut candidates);
            }
            break;
        }
    }
    candidates
}

fn push_bin_parent_candidates(bin_dir: &Path, candidates: &mut Vec<PathBuf>) {
    if bin_dir
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("bin"))
        && let Some(parent) = bin_dir.parent()
    {
        candidates.push(parent.to_path_buf());
        let libexec = parent.join("libexec");
        if libexec.is_dir() {
            candidates.push(libexec);
        }
    }
    candidates.push(bin_dir.to_path_buf());
}

fn dedup_paths_preserving_order(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|path| seen.insert(path_dedup_key(path)))
        .collect()
}

fn path_dedup_key(path: &Path) -> String {
    let raw = strip_verbatim_prefix(path).to_string_lossy().into_owned();
    let trimmed = raw.trim_end_matches(['/', '\\']);
    let base = if trimmed.is_empty() {
        raw.as_str()
    } else {
        trimmed
    };
    if cfg!(windows) {
        base.replace('/', "\\").to_ascii_lowercase()
    } else {
        base.to_owned()
    }
}

pub(super) fn is_vscode_extension_path(path: &Path) -> bool {
    let mut prev_is_editor_dir = false;
    for component in path.components() {
        match component {
            Component::Normal(segment) => {
                let lower = segment.to_string_lossy().to_ascii_lowercase();
                if prev_is_editor_dir && lower == "extensions" {
                    return true;
                }
                prev_is_editor_dir = EDITOR_EXTENSION_PARENT_DIRS.contains(&lower.as_str());
            }
            _ => prev_is_editor_dir = false,
        }
    }
    false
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
    let (config_dir, config_ini) = find_valid_config_dir(&safe_home)?;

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

fn find_valid_config_dir(safe_home: &Path) -> Result<(PathBuf, PathBuf), String> {
    let candidates = platform_config_dir_candidates();
    let mut last_err: Option<String> = None;

    for &config_name in candidates {
        let config_dir = safe_home.join(config_name);
        let config_meta = match fs::symlink_metadata(&config_dir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                last_err = Some(format!(
                    "Não foi possível consultar '{config_name}' em {}: {err}.",
                    safe_home.display()
                ));
                continue;
            }
        };
        if is_link_or_reparse(&config_meta) || !config_meta.is_dir() {
            return Err(format!(
                "Diretório de configuração '{config_name}' inválido ou link simbólico em {}.",
                config_dir.display()
            ));
        }

        let config_ini = config_dir.join("config.ini");
        let Ok(ini_meta) = fs::symlink_metadata(&config_ini) else {
            last_err = Some(format!(
                "Arquivo obrigatório '{config_name}/config.ini' ausente na instalação do Eclipse JDT LS em {}.",
                safe_home.display()
            ));
            continue;
        };
        if is_link_or_reparse(&ini_meta) || !ini_meta.is_file() {
            return Err(format!(
                "Arquivo '{config_name}/config.ini' inválido ou link simbólico em {}.",
                config_ini.display()
            ));
        }

        return Ok((config_dir, config_ini));
    }

    Err(last_err.unwrap_or_else(|| {
        format!(
            "Diretório de configuração '{}' ausente na instalação do Eclipse JDT LS em {}.",
            candidates.join("' ou '"),
            safe_home.display()
        )
    }))
}

fn find_deterministic_launcher_jar(plugins_dir: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(plugins_dir).map_err(|err| {
        format!(
            "Não foi possível listar 'plugins' em {}: {err}.",
            plugins_dir.display()
        )
    })?;

    let mut launchers: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let has_jar_ext = if cfg!(windows) {
            Path::new(&file_name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
        } else {
            file_name.ends_with(".jar")
        };
        if !file_name.starts_with("org.eclipse.equinox.launcher_") || !has_jar_ext {
            continue;
        }
        let path = entry.path();
        if let Ok(meta) = fs::symlink_metadata(&path)
            && !is_link_or_reparse(&meta)
            && meta.is_file()
            && meta.len() > 0
        {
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

pub(super) fn parse_numeric_segments(raw: &str) -> Vec<u64> {
    raw.split(|ch: char| !ch.is_ascii_digit())
        .filter(|seg| !seg.is_empty())
        .filter_map(|seg| seg.parse::<u64>().ok())
        .collect()
}

pub(super) fn config_dir_candidates_for(
    target_os: &str,
    target_arch: &str,
) -> &'static [&'static str] {
    match (target_os, target_arch == "aarch64") {
        ("windows", true) => &["config_win_arm", "config_win"],
        ("windows", false) => &["config_win"],
        ("macos", true) => &["config_mac_arm", "config_mac"],
        ("macos", false) => &["config_mac"],
        (_, true) => &["config_linux_arm", "config_linux"],
        (_, false) => &["config_linux"],
    }
}

fn platform_config_dir_candidates() -> &'static [&'static str] {
    config_dir_candidates_for(std::env::consts::OS, std::env::consts::ARCH)
}
