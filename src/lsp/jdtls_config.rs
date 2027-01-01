//! Configuração isolada do Eclipse JDT LS para workspaces multi-root (data dir, runtimes e comando).

use super::jdtls_classpath::{
    ProjectLspInput, ResolvedProjectLspProfile, is_link_or_reparse, resolve_project_lsp_profile,
};
use super::protocol::WorkspaceFolder;
use crate::projects::ProjectKind;
use crate::runtime::{JdkInfo, jvm_safe_path};
use crate::tools::{JdtlsInstallation, JdtlsJdkSelection, select_jdtls_jdk_from_discovery};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Limite padrão de heap da JVM para o servidor Eclipse JDT LS (1 GiB).
pub const DEFAULT_JDTLS_MAX_HEAP_MB: u32 = 1024;

/// Configuração completa para inicializar ou atualizar o Eclipse JDT LS de um workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspWorkspaceConfig {
    pub workspace_id: String,
    pub jdtls: JdtlsInstallation,
    pub server_jdk: JdkInfo,
    pub available_jdks: Vec<JdkInfo>,
    pub workspace_jdk_home: Option<PathBuf>,
    pub workspace_libs: Vec<PathBuf>,
    pub include_workspace_libs_fallback: bool,
    pub projects: Vec<ProjectLspInput>,
    pub data_root: Option<PathBuf>,
    pub max_heap_mb: u32,
}

impl LspWorkspaceConfig {
    pub fn effective_max_heap_mb(&self) -> u32 {
        if self.max_heap_mb == 0 {
            DEFAULT_JDTLS_MAX_HEAP_MB
        } else {
            self.max_heap_mb
        }
    }

    pub fn resolved_data_root(&self) -> PathBuf {
        self.data_root
            .clone()
            .unwrap_or_else(default_jdtls_data_root)
    }

    /// Seleciona automaticamente um JDK 21+ usando a política de `src/tools/` quando disponível.
    #[allow(dead_code)]
    pub fn resolve_server_jdk(
        manual_jdk_home: Option<&Path>,
        available_jdks: &[JdkInfo],
    ) -> JdtlsJdkSelection {
        let discovery = crate::runtime::JdkDiscoveryResult {
            jdks: available_jdks.to_vec(),
            preferred_index: None,
        };
        select_jdtls_jdk_from_discovery(manual_jdk_home, &discovery)
    }
}

/// Entrada `java.configuration.runtimes` esperada pelo Eclipse JDT LS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JdtlsRuntimeEntry {
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

/// Especificação pronta de comando para iniciar o processo Java do Eclipse JDT LS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JdtlsLaunchSpec {
    pub java_bin: PathBuf,
    pub args: Vec<String>,
    pub data_dir: PathBuf,
}

/// Snapshot imutável das configurações LSP por workspace e por `scopeUri` de projeto.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceLspSettingsSnapshot {
    pub workspace_folders: Vec<WorkspaceFolder>,
    pub runtimes: Vec<JdtlsRuntimeEntry>,
    pub global_settings: Value,
    pub project_profiles: HashMap<String, ResolvedProjectLspProfile>,
}

impl WorkspaceLspSettingsSnapshot {
    /// Responde a um item de `workspace/configuration` com base em `scope_uri` e `section`.
    pub fn resolve_configuration_item(
        &self,
        scope_uri: Option<&str>,
        section: Option<&str>,
    ) -> Value {
        let project = scope_uri.and_then(|uri| self.find_project_by_uri(uri));
        let full_java = self.build_java_section_for_project(project);

        let Some(section) = section.map(str::trim).filter(|s| !s.is_empty()) else {
            return json!({ "java": full_java });
        };

        if section == "java" {
            return full_java;
        }
        if let Some(subpath) = section.strip_prefix("java.") {
            return lookup_dotted_json(&full_java, subpath).unwrap_or(Value::Null);
        }
        Value::Null
    }

    fn find_project_by_uri(&self, uri: &str) -> Option<&ResolvedProjectLspProfile> {
        let normalized = normalize_uri_key(uri);
        if let Some(exact) = self.project_profiles.get(&normalized) {
            return Some(exact);
        }
        // Também casa URIs de arquivos internos dentro de um projeto.
        self.project_profiles
            .iter()
            .filter(|(proj_key, _)| {
                let prefix = proj_key.trim_end_matches('/');
                normalized == *prefix || normalized.starts_with(&format!("{prefix}/"))
            })
            .max_by_key(|(proj_key, _)| proj_key.len())
            .map(|(_, profile)| profile)
    }

    fn build_java_section_for_project(&self, project: Option<&ResolvedProjectLspProfile>) -> Value {
        let mut java_obj = base_java_settings_map(&self.runtimes);
        if let Some(proj) = project
            && proj.kind == ProjectKind::Java
        {
            java_obj.insert(
                "project".to_owned(),
                json!({
                    "sourcePaths": proj.source_paths,
                    "referencedLibraries": proj.referenced_libraries,
                }),
            );
        }
        Value::Object(java_obj)
    }
}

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

/// Calcula um hash determinístico (128 bits em hex) para isolar o data dir do workspace.
pub fn workspace_hash_hex(workspace_key: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x9e37_79b9_7f4a_7c15;
    for &b in workspace_key.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(b).wrapping_add(0x51);
        h2 = h2.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h1:016x}{h2:016x}")
}

/// Garante o diretório isolado `<data_root>/<workspace-hash>`, rejeitando links simbólicos/junções.
pub fn ensure_isolated_jdtls_data_dir(
    data_root: &Path,
    workspace_key: &str,
) -> Result<PathBuf, String> {
    if workspace_key.trim().is_empty() {
        return Err("Identificador de workspace vazio para diretório de dados JDT LS.".to_owned());
    }
    let hash = workspace_hash_hex(workspace_key);
    let data_dir = data_root.join(hash);

    if let Ok(meta) = fs::symlink_metadata(&data_dir) {
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Diretório de dados do JDT LS é um link simbólico ou junção e foi rejeitado: {}",
                data_dir.display()
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "Caminho de dados do JDT LS não é uma pasta válida: {}",
                data_dir.display()
            ));
        }
    } else {
        fs::create_dir_all(&data_dir).map_err(|err| {
            format!(
                "Não foi possível criar diretório isolado de dados do JDT LS em {}: {err}",
                data_dir.display()
            )
        })?;
    }

    Ok(jvm_safe_path(&data_dir))
}

/// Constrói a especificação de linha de comando para iniciar o Eclipse JDT LS com JDK 21+.
pub fn build_jdtls_launch_spec(
    install: &JdtlsInstallation,
    server_jdk: &JdkInfo,
    data_dir: &Path,
    max_heap_mb: u32,
) -> JdtlsLaunchSpec {
    let heap_mb = if max_heap_mb == 0 {
        DEFAULT_JDTLS_MAX_HEAP_MB
    } else {
        max_heap_mb
    };
    let safe_launcher = jvm_safe_path(&install.launcher_jar);
    let safe_config = jvm_safe_path(&install.config_dir);
    let safe_data = jvm_safe_path(data_dir);

    let args = vec![
        "-Declipse.application=org.eclipse.jdt.ls.core.id1".to_owned(),
        "-Dosgi.bundles.defaultStartLevel=4".to_owned(),
        "-Declipse.product=org.eclipse.jdt.ls.core.product".to_owned(),
        "-Dlog.level=ALL".to_owned(),
        format!("-Xmx{heap_mb}m"),
        "--add-modules=ALL-SYSTEM".to_owned(),
        "--add-opens".to_owned(),
        "java.base/java.util=ALL-UNNAMED".to_owned(),
        "--add-opens".to_owned(),
        "java.base/java.lang=ALL-UNNAMED".to_owned(),
        "-jar".to_owned(),
        safe_launcher.to_string_lossy().into_owned(),
        "-configuration".to_owned(),
        safe_config.to_string_lossy().into_owned(),
        "-data".to_owned(),
        safe_data.to_string_lossy().into_owned(),
    ];

    JdtlsLaunchSpec {
        java_bin: jvm_safe_path(&server_jdk.java_bin),
        args,
        data_dir: safe_data,
    }
}

/// Mapeia a versão major Java (`1.8`–`26`) para o identificador `ExecutionEnvironment` do JDT LS.
pub fn jdtls_execution_environment(major: u16) -> String {
    if major <= 8 {
        "JavaSE-1.8".to_owned()
    } else {
        format!("JavaSE-{major}")
    }
}

/// Constrói a lista deduplicada de runtimes `java.configuration.runtimes` para Java `1.8`–`26`.
pub fn build_jdtls_runtimes(
    available_jdks: &[JdkInfo],
    preferred_home: Option<&Path>,
) -> Vec<JdtlsRuntimeEntry> {
    let mut by_env: HashMap<String, &JdkInfo> = HashMap::new();
    for jdk in available_jdks {
        if !(8..=26).contains(&jdk.major_version) {
            continue;
        }
        let env_name = jdtls_execution_environment(jdk.major_version);
        by_env.entry(env_name).or_insert(jdk);
    }

    let preferred_clean = preferred_home.map(jvm_safe_path);
    let mut entries: Vec<(u16, JdtlsRuntimeEntry)> = by_env
        .into_iter()
        .map(|(name, jdk)| {
            let safe_home = jvm_safe_path(&jdk.home);
            let is_default = preferred_clean
                .as_ref()
                .is_some_and(|pref| same_path_ci(pref, &safe_home));
            (
                jdk.major_version,
                JdtlsRuntimeEntry {
                    name,
                    path: safe_home.to_string_lossy().into_owned(),
                    default: is_default,
                },
            )
        })
        .collect();

    entries.sort_by_key(|(major, _)| *major);
    let mut out: Vec<JdtlsRuntimeEntry> = entries.into_iter().map(|(_, e)| e).collect();
    if !out.iter().any(|e| e.default) {
        if let Some(idx) = out.iter().position(|e| e.name == "JavaSE-21") {
            out[idx].default = true;
        } else if let Some(last) = out.last_mut() {
            last.default = true;
        }
    }
    out
}

/// Resolve o snapshot completo de pastas, runtimes e settings LSP sem criar arquivos nos projetos.
pub fn build_workspace_lsp_snapshot(
    config: &LspWorkspaceConfig,
) -> Result<WorkspaceLspSettingsSnapshot, String> {
    let mut runtimes_pool = config.available_jdks.clone();
    if !runtimes_pool.iter().any(|j| {
        same_path_ci(
            &jvm_safe_path(&j.home),
            &jvm_safe_path(&config.server_jdk.home),
        )
    }) {
        runtimes_pool.push(config.server_jdk.clone());
    }
    let preferred_home = config
        .workspace_jdk_home
        .as_deref()
        .or(Some(config.server_jdk.home.as_path()));
    let runtimes = build_jdtls_runtimes(&runtimes_pool, preferred_home);

    let mut workspace_folders = Vec::new();
    let mut project_profiles = HashMap::new();
    let mut seen_uris = HashSet::new();

    for project in &config.projects {
        let profile = resolve_project_lsp_profile(
            project,
            &config.workspace_libs,
            config.include_workspace_libs_fallback,
        )?;
        let uri_key = normalize_uri_key(&profile.folder_uri);
        if !seen_uris.insert(uri_key.clone()) {
            continue;
        }
        workspace_folders.push(WorkspaceFolder {
            uri: profile.folder_uri.clone(),
            name: profile.name.clone(),
        });
        project_profiles.insert(uri_key, profile);
    }

    let mut global_java = base_java_settings_map(&runtimes);
    // Se houver apenas um projeto Java simples no workspace, também expõe no global `java.project`.
    let java_profiles: Vec<&ResolvedProjectLspProfile> = project_profiles
        .values()
        .filter(|p| p.kind == ProjectKind::Java)
        .collect();
    if java_profiles.len() == 1 && project_profiles.len() == 1 {
        let only = java_profiles[0];
        global_java.insert(
            "project".to_owned(),
            json!({
                "sourcePaths": only.source_paths,
                "referencedLibraries": only.referenced_libraries,
            }),
        );
    }

    Ok(WorkspaceLspSettingsSnapshot {
        workspace_folders,
        runtimes,
        global_settings: json!({ "java": global_java }),
        project_profiles,
    })
}

fn base_java_settings_map(runtimes: &[JdtlsRuntimeEntry]) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(
        "import".to_owned(),
        json!({
            "generatesMetadataFilesAtProjectRoot": false,
            "maven": { "enabled": true },
            "gradle": { "enabled": false },
        }),
    );
    map.insert("autobuild".to_owned(), json!({ "enabled": true }));
    map.insert(
        "configuration".to_owned(),
        json!({
            "updateBuildConfiguration": "automatic",
            "runtimes": runtimes,
        }),
    );
    map
}

fn lookup_dotted_json(root: &Value, subpath: &str) -> Option<Value> {
    let mut cursor = root;
    for part in subpath.split('.') {
        cursor = cursor.get(part)?;
    }
    Some(cursor.clone())
}

fn normalize_uri_key(uri: &str) -> String {
    let trimmed = uri.trim().trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

fn same_path_ci(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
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
