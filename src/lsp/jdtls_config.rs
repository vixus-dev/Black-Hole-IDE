//! Configuração isolada do Eclipse JDT LS para workspaces multi-root (runtimes, settings e comando).

use super::jdtls_classpath::{
    ProjectLspInput, ResolvedProjectLspProfile, resolve_project_lsp_profile,
};
pub use super::jdtls_paths::{
    default_jdtls_data_root, ensure_isolated_jdtls_data_dir, workspace_hash_hex,
};
pub(super) use super::jdtls_paths::{normalize_uri_key, same_path_ci};
use super::protocol::WorkspaceFolder;
use crate::projects::ProjectKind;
use crate::runtime::{JdkInfo, jvm_safe_path, validate_jdk_home};
use crate::tools::{JdtlsInstallation, JdtlsJdkSelection, select_jdtls_jdk_from_discovery};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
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
    pub java_home: PathBuf,
    pub args: Vec<String>,
    pub data_dir: PathBuf,
    pub workspace_config_dir: PathBuf,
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
        if let Some(proj) = project {
            if proj.kind == ProjectKind::Java {
                java_obj.insert(
                    "project".to_owned(),
                    json!({
                        "sourcePaths": proj.source_paths,
                        "referencedLibraries": proj.referenced_libraries,
                    }),
                );
            }
        } else if let Some(global_project) = self
            .global_settings
            .get("java")
            .and_then(|j| j.get("project"))
        {
            java_obj.insert("project".to_owned(), global_project.clone());
        }
        Value::Object(java_obj)
    }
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
    let safe_shared_config = jvm_safe_path(&install.config_dir);
    let shared_config_posix = safe_shared_config.to_string_lossy().replace('\\', "/");
    let safe_data = jvm_safe_path(data_dir);
    let safe_workspace_config = safe_data.join("config");
    let safe_java_home = jvm_safe_path(&server_jdk.home);

    let args = vec![
        "-Declipse.application=org.eclipse.jdt.ls.core.id1".to_owned(),
        "-Dosgi.bundles.defaultStartLevel=4".to_owned(),
        "-Declipse.product=org.eclipse.jdt.ls.core.product".to_owned(),
        "-Dosgi.checkConfiguration=true".to_owned(),
        format!("-Dosgi.sharedConfiguration.area={shared_config_posix}"),
        "-Dosgi.sharedConfiguration.area.readOnly=true".to_owned(),
        "-Dosgi.configuration.cascaded=true".to_owned(),
        "-Dfile.encoding=UTF-8".to_owned(),
        "-Dstdout.encoding=UTF-8".to_owned(),
        "-Dstderr.encoding=UTF-8".to_owned(),
        "-Dlog.level=INFO".to_owned(),
        format!("-Xmx{heap_mb}m"),
        "--add-modules=ALL-SYSTEM".to_owned(),
        "--add-opens".to_owned(),
        "java.base/java.util=ALL-UNNAMED".to_owned(),
        "--add-opens".to_owned(),
        "java.base/java.lang=ALL-UNNAMED".to_owned(),
        "-jar".to_owned(),
        safe_launcher.to_string_lossy().into_owned(),
        "-configuration".to_owned(),
        safe_workspace_config.to_string_lossy().into_owned(),
        "-data".to_owned(),
        safe_data.to_string_lossy().into_owned(),
    ];

    JdtlsLaunchSpec {
        java_bin: jvm_safe_path(&server_jdk.java_bin),
        java_home: safe_java_home,
        args,
        data_dir: safe_data,
        workspace_config_dir: safe_workspace_config,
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

/// Constrói a lista deduplicada de runtimes `java.configuration.runtimes` para Java `1.8`–`26`,
/// priorizando `preferred_home` quando houver múltiplos JDKs com o mesmo `ExecutionEnvironment`.
pub fn build_jdtls_runtimes(
    available_jdks: &[JdkInfo],
    preferred_home: Option<&Path>,
) -> Vec<JdtlsRuntimeEntry> {
    let preferred_clean = preferred_home.map(jvm_safe_path);
    let mut by_env: HashMap<String, &JdkInfo> = HashMap::new();

    for jdk in available_jdks {
        if !(8..=26).contains(&jdk.major_version) {
            continue;
        }
        let env_name = jdtls_execution_environment(jdk.major_version);
        let jdk_is_preferred = preferred_clean
            .as_ref()
            .is_some_and(|pref| same_path_ci(pref, &jvm_safe_path(&jdk.home)));

        match by_env.get(&env_name) {
            None => {
                by_env.insert(env_name, jdk);
            }
            Some(_) if jdk_is_preferred => {
                by_env.insert(env_name, jdk);
            }
            Some(_) => {}
        }
    }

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
    if let Some(ws_jdk_home) = config.workspace_jdk_home.as_deref() {
        push_valid_jdk_home_if_missing(&mut runtimes_pool, ws_jdk_home);
    }
    for project in &config.projects {
        if let Some(proj_jdk_home) = project.jdk_home.as_deref() {
            push_valid_jdk_home_if_missing(&mut runtimes_pool, proj_jdk_home);
        }
    }

    let preferred_home = config
        .workspace_jdk_home
        .as_deref()
        .or(Some(config.server_jdk.home.as_path()));
    let runtimes = build_jdtls_runtimes(&runtimes_pool, preferred_home);

    let mut workspace_folders = Vec::new();
    let mut project_profiles = HashMap::new();
    let mut ordered_java_keys = Vec::new();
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
        if profile.kind == ProjectKind::Java {
            ordered_java_keys.push(uri_key.clone());
        }
        project_profiles.insert(uri_key, profile);
    }

    let mut global_java = base_java_settings_map(&runtimes);
    let java_profiles: Vec<&ResolvedProjectLspProfile> = ordered_java_keys
        .iter()
        .filter_map(|key| project_profiles.get(key))
        .collect();

    if java_profiles.len() == 1 {
        let only = java_profiles[0];
        global_java.insert(
            "project".to_owned(),
            json!({
                "sourcePaths": only.source_paths,
                "referencedLibraries": only.referenced_libraries,
            }),
        );
    } else if java_profiles.len() >= 2 {
        let (merged_sources, merged_libs) = merge_java_project_settings(&java_profiles);
        global_java.insert(
            "project".to_owned(),
            json!({
                "sourcePaths": merged_sources,
                "referencedLibraries": merged_libs,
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

fn push_valid_jdk_home_if_missing(pool: &mut Vec<JdkInfo>, home: &Path) {
    let safe_home = jvm_safe_path(home);
    if pool
        .iter()
        .any(|j| same_path_ci(&jvm_safe_path(&j.home), &safe_home))
    {
        return;
    }
    if let Ok(valid) = validate_jdk_home(&safe_home) {
        let valid_safe = jvm_safe_path(&valid.home);
        if !pool
            .iter()
            .any(|j| same_path_ci(&jvm_safe_path(&j.home), &valid_safe))
        {
            pool.push(valid);
        }
    }
}

fn merge_java_project_settings(
    profiles: &[&ResolvedProjectLspProfile],
) -> (Vec<String>, Vec<String>) {
    let mut source_paths = Vec::new();
    let mut seen_sources = HashSet::new();
    let mut referenced_libraries = Vec::new();
    let mut seen_libs = HashSet::new();

    for profile in profiles {
        push_sanitized_unique(&profile.source_paths, &mut source_paths, &mut seen_sources);
        push_sanitized_unique(
            &profile.referenced_libraries,
            &mut referenced_libraries,
            &mut seen_libs,
        );
    }

    (source_paths, referenced_libraries)
}

fn push_sanitized_unique(items: &[String], out: &mut Vec<String>, seen: &mut HashSet<String>) {
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty()
            || trimmed.contains('\0')
            || trimmed.contains('\r')
            || trimmed.contains('\n')
        {
            continue;
        }
        let key = if cfg!(windows) {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_owned()
        };
        if seen.insert(key) {
            out.push(trimmed.to_owned());
        }
    }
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
