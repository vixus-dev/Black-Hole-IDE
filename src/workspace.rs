//! Persistência e gerenciamento de Workspaces locais do Black Hole IDE.
//!
//! Layout em disco sob `<root>` (por padrão `%LOCALAPPDATA%\.blackhole` no Windows):
//! - `state.dat`: `schema_version=1`, `last_workspace_id`, `recent_workspace_ids` ordenados.
//! - `workspaces/<workspace-id>/workspace.dat`: manifesto do workspace (projetos e preferências).
//! - `workspaces/<workspace-id>/jars/<workspace-id>.jar`: artefato JAR exportado do workspace.
//! - `workspaces/<workspace-id>/libs/*.jar`: bibliotecas `.jar` externas do workspace.
//!
//! Este módulo nunca inicia processos Java, nunca persiste sessões/PIDs de JVM ativos
//! (`CA-EP-09`) e nunca apaga pastas de projetos do usuário em disco ao remover projetos
//! ou excluir workspaces.

#![allow(dead_code)]

use crate::documents::{FileNode, read_project_tree, same_file_path};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: u32 = 1;
const MAX_WORKSPACE_ID_LEN: usize = 64;
const MAX_SLUG_BASE_LEN: usize = 48;
const MAX_RECENT_WORKSPACES: usize = 32;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const DEFAULT_FONT_SIZE: f32 = 15.0;

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceGlobalState {
    pub schema_version: u32,
    pub last_workspace_id: Option<String>,
    pub recent_workspace_ids: Vec<String>,
}

impl Default for WorkspaceGlobalState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            last_workspace_id: None,
            recent_workspace_ids: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceProjectRef {
    pub path: PathBuf,
    pub label: Option<String>,
    pub jdk_home: Option<PathBuf>,
}

impl WorkspaceProjectRef {
    pub fn display_name(&self) -> String {
        if let Some(label) = self.label.as_deref().map(str::trim)
            && !label.is_empty()
        {
            return label.to_owned();
        }
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSettings {
    pub auto_save_run: bool,
    pub jdk_home: Option<PathBuf>,
    pub font_size: f32,
    pub explorer_open: bool,
    pub console_open: bool,
    pub show_sample_demo: bool,
    pub open_files: Vec<PathBuf>,
    pub active_file: Option<PathBuf>,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            auto_save_run: false,
            jdk_home: None,
            font_size: DEFAULT_FONT_SIZE,
            explorer_open: true,
            console_open: true,
            show_sample_demo: false,
            open_files: Vec::new(),
            active_file: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
    pub projects: Vec<WorkspaceProjectRef>,
    pub settings: WorkspaceSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub project_count: usize,
    pub created_at_epoch_secs: u64,
    pub updated_at_epoch_secs: u64,
}

#[derive(Clone, Debug)]
pub enum MountedProject {
    Loaded {
        reference: WorkspaceProjectRef,
        root: FileNode,
    },
    Missing {
        reference: WorkspaceProjectRef,
        reason: String,
    },
}

impl MountedProject {
    pub fn reference(&self) -> &WorkspaceProjectRef {
        match self {
            Self::Loaded { reference, .. } | Self::Missing { reference, .. } => reference,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
}

#[derive(Clone, Debug)]
pub struct MountedWorkspace {
    pub workspace_id: String,
    pub workspace_name: String,
    pub projects: Vec<MountedProject>,
}

impl MountedWorkspace {
    pub fn loaded_projects(&self) -> impl Iterator<Item = (&WorkspaceProjectRef, &FileNode)> {
        self.projects.iter().filter_map(|project| match project {
            MountedProject::Loaded { reference, root } => Some((reference, root)),
            MountedProject::Missing { .. } => None,
        })
    }

    pub fn missing_projects(&self) -> impl Iterator<Item = (&WorkspaceProjectRef, &str)> {
        self.projects.iter().filter_map(|project| match project {
            MountedProject::Missing { reference, reason } => Some((reference, reason.as_str())),
            MountedProject::Loaded { .. } => None,
        })
    }

    pub fn loaded_count(&self) -> usize {
        self.projects
            .iter()
            .filter(|project| !project.is_missing())
            .count()
    }

    pub fn missing_count(&self) -> usize {
        self.projects
            .iter()
            .filter(|project| project.is_missing())
            .count()
    }
}

#[derive(Clone, Debug)]
pub struct WorkspaceStore {
    root: PathBuf,
}

impl WorkspaceStore {
    /// Cria um armazenamento apontando para um diretório raiz explícito.
    /// Em testes, sempre use um diretório temporário isolado.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Cria o armazenamento no diretório padrão do usuário:
    /// `%LOCALAPPDATA%\.blackhole` no Windows (com fallback para `$HOME/.blackhole` ou temp dir).
    pub fn default_local() -> Self {
        Self::new(default_workspace_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn state_file_path(&self) -> PathBuf {
        self.root.join("state.dat")
    }

    pub fn workspaces_dir(&self) -> PathBuf {
        self.root.join("workspaces")
    }

    pub fn workspace_dir(&self, id: &str) -> Result<PathBuf, String> {
        validate_workspace_id(id)?;
        Ok(self.workspaces_dir().join(id))
    }

    pub fn workspace_manifest_path(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("workspace.dat"))
    }

    pub fn workspace_jars_dir(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("jars"))
    }

    pub fn workspace_libs_dir(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.workspace_dir(id)?.join("libs"))
    }

    pub fn workspace_artifact_jar_path(
        &self,
        manifest: &WorkspaceManifest,
    ) -> Result<PathBuf, String> {
        let jars_dir = self.workspace_jars_dir(&manifest.id)?;
        Ok(jars_dir.join(format!("{}.jar", manifest.id)))
    }

    pub fn load_state(&self) -> Result<WorkspaceGlobalState, String> {
        let path = self.state_file_path();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "O arquivo de estado do workspace não pode ser um link simbólico: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho de estado do workspace não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                if meta.len() > MAX_MANIFEST_BYTES {
                    return Err(format!(
                        "O arquivo de estado excede o tamanho máximo suportado: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(WorkspaceGlobalState::default());
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível consultar {}: {error}.",
                    path.display()
                ));
            }
        }
        let content = fs::read_to_string(&path)
            .map_err(|error| format!("Não foi possível ler {}: {error}.", path.display()))?;
        deserialize_state(&content)
    }

    pub fn save_state(&self, state: &WorkspaceGlobalState) -> Result<(), String> {
        if state.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "Versão de schema não suportada para state.dat: {}.",
                state.schema_version
            ));
        }
        if let Some(last_id) = state.last_workspace_id.as_deref() {
            validate_workspace_id(last_id)?;
        }
        for recent_id in &state.recent_workspace_ids {
            validate_workspace_id(recent_id)?;
        }
        ensure_safe_dir(&self.root)?;
        let serialized = serialize_state(state);
        atomic_write_bytes(&self.state_file_path(), serialized.as_bytes())
    }

    pub fn create_workspace(&self, name: &str) -> Result<WorkspaceManifest, String> {
        let trimmed = validate_workspace_name(name)?;
        ensure_safe_dir(&self.root)?;
        let workspaces_dir = self.workspaces_dir();
        ensure_safe_dir(&workspaces_dir)?;

        let id = self.allocate_unique_id(trimmed)?;
        let ws_dir = self.workspace_dir(&id)?;
        ensure_safe_dir(&ws_dir)?;
        ensure_safe_dir(&ws_dir.join("jars"))?;
        ensure_safe_dir(&ws_dir.join("libs"))?;

        let now = current_epoch_secs();
        let manifest = WorkspaceManifest {
            schema_version: SCHEMA_VERSION,
            id,
            name: trimmed.to_owned(),
            created_at_epoch_secs: now,
            updated_at_epoch_secs: now,
            projects: Vec::new(),
            settings: WorkspaceSettings::default(),
        };
        self.save_workspace(&manifest)?;
        self.set_last_workspace(&manifest.id)?;
        Ok(manifest)
    }

    pub fn list_workspaces(&self) -> Vec<WorkspaceSummary> {
        let workspaces_dir = self.workspaces_dir();
        let Ok(dir_meta) = fs::symlink_metadata(&workspaces_dir) else {
            return Vec::new();
        };
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&workspaces_dir) else {
            return Vec::new();
        };

        let recent_rank: HashMap<String, usize> = self
            .load_state()
            .map(|state| {
                state
                    .recent_workspace_ids
                    .into_iter()
                    .enumerate()
                    .map(|(index, id)| (id, index))
                    .collect()
            })
            .unwrap_or_default();

        let mut summaries = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_link_or_reparse(&meta) || !meta.is_dir() {
                continue;
            }
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if validate_workspace_id(&id).is_err() {
                continue;
            }
            if let Ok(manifest) = self.load_workspace(&id) {
                summaries.push(WorkspaceSummary {
                    id: manifest.id,
                    name: manifest.name,
                    project_count: manifest.projects.len(),
                    created_at_epoch_secs: manifest.created_at_epoch_secs,
                    updated_at_epoch_secs: manifest.updated_at_epoch_secs,
                });
            }
        }

        summaries.sort_by(|a, b| {
            let rank_a = recent_rank.get(&a.id).copied().unwrap_or(usize::MAX);
            let rank_b = recent_rank.get(&b.id).copied().unwrap_or(usize::MAX);
            rank_a
                .cmp(&rank_b)
                .then_with(|| b.updated_at_epoch_secs.cmp(&a.updated_at_epoch_secs))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });

        summaries
    }

    pub fn load_workspace(&self, id: &str) -> Result<WorkspaceManifest, String> {
        validate_workspace_id(id)?;
        let ws_dir = self.workspace_dir(id)?;
        let dir_meta = fs::symlink_metadata(&ws_dir).map_err(|error| {
            format!(
                "Workspace '{}' não encontrado em {}: {error}.",
                id,
                ws_dir.display()
            )
        })?;
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Err(format!(
                "A pasta do workspace '{}' é inválida ou um link simbólico: {}.",
                id,
                ws_dir.display()
            ));
        }

        let manifest_path = ws_dir.join("workspace.dat");
        let file_meta = fs::symlink_metadata(&manifest_path).map_err(|error| {
            format!(
                "Manifesto do workspace '{}' não encontrado em {}: {error}.",
                id,
                manifest_path.display()
            )
        })?;
        if is_link_or_reparse(&file_meta) || !file_meta.is_file() {
            return Err(format!(
                "O manifesto do workspace '{}' é inválido ou um link simbólico: {}.",
                id,
                manifest_path.display()
            ));
        }
        if file_meta.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "O manifesto do workspace '{}' excede o limite de tamanho suportado.",
                id
            ));
        }

        let content = fs::read_to_string(&manifest_path).map_err(|error| {
            format!(
                "Não foi possível ler o manifesto {}: {error}.",
                manifest_path.display()
            )
        })?;
        let manifest = deserialize_manifest(&content)?;
        if manifest.id != id {
            return Err(format!(
                "O manifesto em {} declara id '{}', diferente do esperado '{}'.",
                manifest_path.display(),
                manifest.id,
                id
            ));
        }
        Ok(manifest)
    }

    pub fn save_workspace(&self, manifest: &WorkspaceManifest) -> Result<(), String> {
        validate_manifest(manifest)?;
        ensure_safe_dir(&self.root)?;
        ensure_safe_dir(&self.workspaces_dir())?;
        let ws_dir = self.workspace_dir(&manifest.id)?;
        ensure_safe_dir(&ws_dir)?;
        ensure_safe_dir(&ws_dir.join("jars"))?;
        ensure_safe_dir(&ws_dir.join("libs"))?;

        let serialized = serialize_manifest(manifest)?;
        let manifest_path = ws_dir.join("workspace.dat");
        atomic_write_bytes(&manifest_path, serialized.as_bytes())
    }

    pub fn rename_workspace(&self, id: &str, new_name: &str) -> Result<WorkspaceManifest, String> {
        let trimmed = validate_workspace_name(new_name)?;
        let mut manifest = self.load_workspace(id)?;
        manifest.name = trimmed.to_owned();
        manifest.updated_at_epoch_secs = current_epoch_secs();
        self.save_workspace(&manifest)?;
        Ok(manifest)
    }

    /// Remove exclusivamente os metadados do workspace sob `<root>/workspaces/<id>`.
    /// Nunca apaga pastas de projetos em disco.
    pub fn delete_workspace(&self, id: &str) -> Result<(), String> {
        validate_workspace_id(id)?;
        let ws_dir = self.workspace_dir(id)?;
        let meta = fs::symlink_metadata(&ws_dir).map_err(|error| {
            format!(
                "Não foi possível localizar o workspace '{}' para exclusão: {error}.",
                id
            )
        })?;
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Recusando excluir link simbólico ou ponto de junção: {}.",
                ws_dir.display()
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "O caminho do workspace '{}' não é uma pasta: {}.",
                id,
                ws_dir.display()
            ));
        }
        fs::remove_dir_all(&ws_dir).map_err(|error| {
            format!(
                "Não foi possível remover os metadados do workspace '{}' em {}: {error}.",
                id,
                ws_dir.display()
            )
        })?;

        let mut state = self.load_state().unwrap_or_default();
        state.recent_workspace_ids.retain(|recent| recent != id);
        if state.last_workspace_id.as_deref() == Some(id) {
            state.last_workspace_id = state
                .recent_workspace_ids
                .iter()
                .find(|candidate| {
                    self.workspace_manifest_path(candidate)
                        .ok()
                        .and_then(|path| fs::symlink_metadata(path).ok())
                        .is_some_and(|m| !is_link_or_reparse(&m) && m.is_file())
                })
                .cloned();
        }
        self.save_state(&state)?;
        Ok(())
    }

    pub fn set_last_workspace(&self, id: &str) -> Result<(), String> {
        validate_workspace_id(id)?;
        let manifest_path = self.workspace_manifest_path(id)?;
        let meta = fs::symlink_metadata(&manifest_path).map_err(|error| {
            format!(
                "Workspace '{}' não existe em {}: {error}.",
                id,
                manifest_path.display()
            )
        })?;
        if is_link_or_reparse(&meta) || !meta.is_file() {
            return Err(format!(
                "Manifesto inválido para o workspace '{}': {}.",
                id,
                manifest_path.display()
            ));
        }

        let mut state = self.load_state().unwrap_or_default();
        state.last_workspace_id = Some(id.to_owned());
        state.recent_workspace_ids.retain(|existing| existing != id);
        state.recent_workspace_ids.insert(0, id.to_owned());
        state.recent_workspace_ids.truncate(MAX_RECENT_WORKSPACES);
        self.save_state(&state)
    }

    pub fn load_last_workspace(&self) -> Result<Option<WorkspaceManifest>, String> {
        let state = self.load_state()?;
        let Some(last_id) = state.last_workspace_id else {
            return Ok(None);
        };
        let manifest_path = self.workspace_manifest_path(&last_id)?;
        match fs::symlink_metadata(&manifest_path) {
            Ok(_) => self.load_workspace(&last_id).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!(
                "Não foi possível consultar o último workspace '{}': {error}.",
                last_id
            )),
        }
    }

    /// Lista todos os arquivos `.jar` regulares dentro de `workspaces/<id>/libs/`,
    /// ignorando symlinks, pontos de junção e subpastas.
    pub fn list_workspace_lib_jars(&self, id: &str) -> Vec<PathBuf> {
        let Ok(libs_dir) = self.workspace_libs_dir(id) else {
            return Vec::new();
        };
        let Ok(dir_meta) = fs::symlink_metadata(&libs_dir) else {
            return Vec::new();
        };
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&libs_dir) else {
            return Vec::new();
        };

        let mut jars = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_link_or_reparse(&meta) || !meta.is_file() {
                continue;
            }
            if !has_jar_extension(&path) {
                continue;
            }
            let normalized = fs::canonicalize(&path)
                .map(|p| strip_verbatim_prefix(&p))
                .unwrap_or(path);
            jars.push(normalized);
        }

        jars.sort_by(|a, b| {
            let name_a = a
                .file_name()
                .unwrap_or(a.as_os_str())
                .to_string_lossy()
                .to_lowercase();
            let name_b = b
                .file_name()
                .unwrap_or(b.as_os_str())
                .to_string_lossy()
                .to_lowercase();
            name_a.cmp(&name_b).then_with(|| a.cmp(b))
        });
        jars
    }

    /// Importa um arquivo `.jar` externo para `workspaces/<id>/libs/<arquivo>.jar`
    /// com gravação atômica, rejeitando symlinks/reparse points e arquivos não-JAR.
    pub fn import_lib_jar(&self, id: &str, src_jar: &Path) -> Result<PathBuf, String> {
        validate_workspace_id(id)?;
        let ws_dir = self.workspace_dir(id)?;
        let ws_meta = fs::symlink_metadata(&ws_dir).map_err(|error| {
            format!(
                "Workspace '{}' não encontrado em {}: {error}.",
                id,
                ws_dir.display()
            )
        })?;
        if is_link_or_reparse(&ws_meta) || !ws_meta.is_dir() {
            return Err(format!("Pasta do workspace '{}' inválida.", id));
        }

        let src_meta = fs::symlink_metadata(src_jar).map_err(|error| {
            format!(
                "Não foi possível acessar a biblioteca {}: {error}.",
                src_jar.display()
            )
        })?;
        if is_link_or_reparse(&src_meta) {
            return Err(format!(
                "Links simbólicos ou pontos de junção não são permitidos em libs/: {}.",
                src_jar.display()
            ));
        }
        if !src_meta.is_file() {
            return Err(format!(
                "A origem informada não é um arquivo .jar regular: {}.",
                src_jar.display()
            ));
        }
        if !has_jar_extension(src_jar) {
            return Err(format!(
                "Apenas arquivos com extensão .jar podem ser importados em libs/: {}.",
                src_jar.display()
            ));
        }

        let jar_name = src_jar
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                format!(
                    "Nome de arquivo .jar inválido ou não-UTF-8: {}.",
                    src_jar.display()
                )
            })?;
        validate_jar_filename(jar_name)?;

        let libs_dir = self.workspace_libs_dir(id)?;
        ensure_safe_dir(&libs_dir)?;
        let destination = libs_dir.join(jar_name);

        if same_clean_path(src_jar, &destination) {
            let normalized = fs::canonicalize(&destination)
                .map(|p| strip_verbatim_prefix(&p))
                .unwrap_or(destination);
            return Ok(normalized);
        }

        let bytes = fs::read(src_jar)
            .map_err(|error| format!("Não foi possível ler {}: {error}.", src_jar.display()))?;
        atomic_write_bytes(&destination, &bytes)?;

        let normalized = fs::canonicalize(&destination)
            .map(|p| strip_verbatim_prefix(&p))
            .unwrap_or(destination);
        Ok(normalized)
    }

    /// Remove um arquivo `.jar` específico de `workspaces/<id>/libs/<jar_name>`.
    pub fn remove_lib_jar(&self, id: &str, jar_name: &str) -> Result<(), String> {
        validate_workspace_id(id)?;
        validate_jar_filename(jar_name)?;

        let libs_dir = self.workspace_libs_dir(id)?;
        let dir_meta = fs::symlink_metadata(&libs_dir).map_err(|error| {
            format!(
                "Pasta libs do workspace '{}' inacessível ({}): {error}.",
                id,
                libs_dir.display()
            )
        })?;
        if is_link_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return Err(format!(
                "A pasta libs do workspace '{}' é inválida ou um link simbólico.",
                id
            ));
        }

        let target = libs_dir.join(jar_name);
        let meta = fs::symlink_metadata(&target).map_err(|error| {
            format!(
                "Biblioteca '{}' não encontrada em {}: {error}.",
                jar_name,
                libs_dir.display()
            )
        })?;
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Recusando remover link simbólico ou ponto de junção: {}.",
                target.display()
            ));
        }
        if !meta.is_file() {
            return Err(format!(
                "O item '{}' em libs/ não é um arquivo regular.",
                jar_name
            ));
        }
        fs::remove_file(&target)
            .map_err(|error| format!("Não foi possível remover {}: {error}.", target.display()))
    }

    /// Empacota todos os projetos carregados do workspace em
    /// `workspaces/<id>/jars/<id>.jar` com substituição atômica.
    pub fn export_workspace_jar(
        &self,
        manifest: &WorkspaceManifest,
        mounted: &MountedWorkspace,
    ) -> Result<PathBuf, String> {
        validate_workspace_id(&manifest.id)?;
        if mounted.workspace_id != manifest.id {
            return Err(format!(
                "O workspace montado ('{}') não corresponde ao manifesto ('{}').",
                mounted.workspace_id, manifest.id
            ));
        }

        let loaded: Vec<(&WorkspaceProjectRef, &FileNode)> = mounted.loaded_projects().collect();
        if loaded.is_empty() {
            return Err(
                "Não há projetos carregados no workspace para exportar como JAR.".to_owned(),
            );
        }

        let mut entries: Vec<(String, Vec<u8>)> = vec![(
            "META-INF/MANIFEST.MF".to_owned(),
            b"Manifest-Version: 1.0\r\nCreated-By: Black Hole IDE\r\n\r\n".to_vec(),
        )];
        let mut used_prefixes: HashSet<String> = HashSet::new();

        for (reference, root) in loaded {
            let meta = fs::symlink_metadata(&root.path).map_err(|error| {
                format!(
                    "Não foi possível acessar o projeto {} para exportar: {error}.",
                    root.path.display()
                )
            })?;
            if is_link_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "A pasta do projeto não é um diretório regular exportável: {}.",
                    root.path.display()
                ));
            }
            let raw_label = reference
                .label
                .as_deref()
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .unwrap_or(&root.name);
            let prefix = unique_archive_prefix(raw_label, &mut used_prefixes);
            collect_dir_for_archive(&root.path, &prefix, &mut entries)?;
        }

        let jars_dir = self.workspace_jars_dir(&manifest.id)?;
        ensure_safe_dir(&self.root)?;
        ensure_safe_dir(&self.workspaces_dir())?;
        ensure_safe_dir(&self.workspace_dir(&manifest.id)?)?;
        ensure_safe_dir(&jars_dir)?;

        let jar_path = self.workspace_artifact_jar_path(manifest)?;
        ensure_not_link_or_dir(&jar_path)?;

        let staged = StagedFile::create_empty(&jar_path)?;
        write_zip_file(&staged.path, &entries).map_err(|error| {
            format!(
                "Não foi possível gravar o JAR do workspace em {}: {error}.",
                jar_path.display()
            )
        })?;
        fs::rename(&staged.path, &jar_path).map_err(|error| {
            format!(
                "Não foi possível publicar o JAR do workspace em {}: {error}.",
                jar_path.display()
            )
        })?;
        Ok(jar_path)
    }

    fn allocate_unique_id(&self, name: &str) -> Result<String, String> {
        let base = slugify_workspace_id(name);
        let workspaces_dir = self.workspaces_dir();
        if fs::symlink_metadata(workspaces_dir.join(&base)).is_err() {
            validate_workspace_id(&base)?;
            return Ok(base);
        }
        for suffix in 2..10_000u32 {
            let candidate = format!("{base}-{suffix}");
            if fs::symlink_metadata(workspaces_dir.join(&candidate)).is_err() {
                validate_workspace_id(&candidate)?;
                return Ok(candidate);
            }
        }
        Err("Não foi possível alocar um identificador único para o workspace.".to_owned())
    }
}

/// Resolve o diretório raiz padrão de workspaces do usuário.
pub fn default_workspace_root() -> PathBuf {
    resolve_default_root(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
        std::env::temp_dir(),
    )
}

fn resolve_default_root(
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

/// Adiciona uma pasta de projeto existente ao manifesto do workspace, convertendo para
/// caminho absoluto e deduplicando via `crate::documents::same_file_path`.
/// Retorna `Ok(true)` quando adicionado e `Ok(false)` se já fazia parte do workspace.
pub fn add_project(manifest: &mut WorkspaceManifest, path: &Path) -> Result<bool, String> {
    let canonical = normalize_existing_dir(path)?;
    if manifest
        .projects
        .iter()
        .any(|existing| same_clean_path(&existing.path, &canonical))
    {
        return Ok(false);
    }
    manifest.projects.push(WorkspaceProjectRef {
        path: canonical,
        label: None,
        jdk_home: None,
    });
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(true)
}

/// Remove apenas a referência do projeto do manifesto, sem tocar nos arquivos em disco.
/// Retorna `true` se alguma referência correspondente foi removida.
pub fn remove_project(manifest: &mut WorkspaceManifest, path: &Path) -> bool {
    let before = manifest.projects.len();
    manifest
        .projects
        .retain(|existing| !same_clean_path(&existing.path, path));
    let removed = manifest.projects.len() != before;
    if removed {
        manifest.updated_at_epoch_secs = current_epoch_secs();
    }
    removed
}

/// Substitui a referência de um projeto (por exemplo, ausente/movido) por uma pasta válida,
/// deduplicando via `crate::documents::same_file_path`. Nunca apaga arquivos em disco.
pub fn relocate_project(
    manifest: &mut WorkspaceManifest,
    old_path: &Path,
    new_path: &Path,
) -> Result<(), String> {
    let canonical_new = normalize_existing_dir(new_path)?;
    let Some(old_index) = manifest
        .projects
        .iter()
        .position(|existing| same_clean_path(&existing.path, old_path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace para realocação: {}.",
            old_path.display()
        ));
    };

    let duplicate_index = manifest
        .projects
        .iter()
        .enumerate()
        .find(|(idx, existing)| {
            *idx != old_index && same_clean_path(&existing.path, &canonical_new)
        })
        .map(|(idx, _)| idx);

    if let Some(dup_idx) = duplicate_index {
        let removed = manifest.projects.remove(old_index);
        let adjusted_dup_idx = if old_index < dup_idx {
            dup_idx - 1
        } else {
            dup_idx
        };
        if let Some(target) = manifest.projects.get_mut(adjusted_dup_idx) {
            if target.label.is_none() {
                target.label = removed.label;
            }
            if target.jdk_home.is_none() {
                target.jdk_home = removed.jdk_home;
            }
        }
    } else {
        manifest.projects[old_index].path = canonical_new;
    }

    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Monta todos os projetos declarados no manifesto usando `read_project_tree`.
/// Uma pasta ausente ou movida produz `MountedProject::Missing` sem impedir a montagem
/// dos demais projetos válidos (`CA-EP-01`, `CA-EP-10`).
pub fn mount_workspace(manifest: &WorkspaceManifest) -> MountedWorkspace {
    let projects = manifest
        .projects
        .iter()
        .map(|reference| match read_project_tree(&reference.path) {
            Ok(root) => MountedProject::Loaded {
                reference: reference.clone(),
                root,
            },
            Err(reason) => MountedProject::Missing {
                reference: reference.clone(),
                reason,
            },
        })
        .collect();

    MountedWorkspace {
        workspace_id: manifest.id.clone(),
        workspace_name: manifest.name.clone(),
        projects,
    }
}

fn validate_workspace_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do workspace não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') {
        return Err("O nome do workspace contém caractere NUL inválido.".to_owned());
    }
    Ok(trimmed)
}

fn validate_manifest(manifest: &WorkspaceManifest) -> Result<(), String> {
    if manifest.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada para workspace.dat: {}.",
            manifest.schema_version
        ));
    }
    validate_workspace_id(&manifest.id)?;
    validate_workspace_name(&manifest.name)?;
    if !manifest.settings.font_size.is_finite() || manifest.settings.font_size <= 0.0 {
        return Err(format!(
            "Tamanho de fonte inválido no workspace: {}.",
            manifest.settings.font_size
        ));
    }
    Ok(())
}

fn validate_jar_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name.trim() != name || name.starts_with('.') || name.ends_with('.') {
        return Err(format!("Nome de arquivo .jar inválido: '{name}'."));
    }
    if name == "." || name == ".." || name.contains("..") {
        return Err(format!(
            "Nome de arquivo .jar contém navegação de diretório: '{name}'."
        ));
    }
    for ch in name.chars() {
        if ch == '\0'
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            return Err(format!(
                "Nome de arquivo .jar contém caractere proibido: '{name}'."
            ));
        }
    }
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!(
                "Nome de arquivo .jar deve ser um único nome de arquivo: '{name}'."
            ));
        }
    }
    if is_reserved_windows_name(name) {
        return Err(format!(
            "Nome de arquivo .jar usa nome reservado do Windows: '{name}'."
        ));
    }
    if !has_jar_extension(Path::new(name)) {
        return Err(format!(
            "O nome de biblioteca deve terminar com '.jar': '{name}'."
        ));
    }
    Ok(())
}

fn has_jar_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
}

fn is_reserved_windows_name(name: &str) -> bool {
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

fn normalize_existing_dir(path: &Path) -> Result<PathBuf, String> {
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

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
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

fn same_clean_path(first: &Path, second: &Path) -> bool {
    let first_clean = strip_verbatim_prefix(first);
    let second_clean = strip_verbatim_prefix(second);
    same_file_path(&first_clean, &second_clean)
}

fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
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

fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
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

fn ensure_not_link_or_dir(path: &Path) -> Result<(), String> {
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

struct StagedFile {
    path: PathBuf,
}

impl StagedFile {
    fn create_empty(destination: &Path) -> Result<Self, String> {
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
            .and_then(|()| file.sync_all())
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

fn atomic_write_bytes(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_not_link_or_dir(destination)?;
    let staged = StagedFile::write_all_synced(destination, bytes)?;
    fs::rename(&staged.path, destination).map_err(|error| {
        format!(
            "Não foi possível gravar {} de forma atômica: {error}.",
            destination.display()
        )
    })
}

fn path_to_utf8(path: &Path) -> Result<&str, String> {
    let text = path.to_str().ok_or_else(|| {
        format!(
            "O caminho contém caracteres não-UTF-8 e não pode ser serializado: {}.",
            path.display()
        )
    })?;
    if text.contains('\0') {
        return Err(format!(
            "O caminho contém byte NUL inválido: {}.",
            path.display()
        ));
    }
    Ok(text)
}

fn escape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '\0' => out.push_str(r"\0"),
            c if c.is_control() => {
                out.push_str(&format!(r"\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn unescape_value(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(next) = chars.next() else {
            return Err("Sequência de escape incompleta no arquivo de workspace.".to_owned());
        };
        match next {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'u' => {
                if chars.next() != Some('{') {
                    return Err("Sequência de escape Unicode malformada (esperado '{').".to_owned());
                }
                let mut hex = String::new();
                let mut closed = false;
                for hc in chars.by_ref() {
                    if hc == '}' {
                        closed = true;
                        break;
                    }
                    hex.push(hc);
                }
                if !closed || hex.is_empty() {
                    return Err("Sequência de escape Unicode incompleta.".to_owned());
                }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| {
                    format!("Código hexadecimal inválido em escape Unicode: '{hex}'.")
                })?;
                let decoded = char::from_u32(code).ok_or_else(|| {
                    format!("Ponto de código Unicode inválido em escape: U+{code:X}.")
                })?;
                out.push(decoded);
            }
            other => {
                return Err(format!(
                    "Sequência de escape desconhecida '\\{other}' no arquivo de workspace."
                ));
            }
        }
    }
    Ok(out)
}

fn serialize_state(state: &WorkspaceGlobalState) -> String {
    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", state.schema_version));
    if let Some(last_id) = state.last_workspace_id.as_deref() {
        out.push_str(&format!("last_workspace_id={}\n", escape_value(last_id)));
    }
    for recent_id in &state.recent_workspace_ids {
        out.push_str(&format!(
            "recent_workspace_id={}\n",
            escape_value(recent_id)
        ));
    }
    out
}

fn deserialize_state(input: &str) -> Result<WorkspaceGlobalState, String> {
    let mut schema_version: Option<u32> = None;
    let mut last_workspace_id: Option<String> = None;
    let mut recent_workspace_ids: Vec<String> = Vec::new();
    let mut seen_recent: HashSet<String> = HashSet::new();

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em state.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };
        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em state.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "last_workspace_id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                last_workspace_id = Some(decoded);
            }
            "recent_workspace_id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                if seen_recent.insert(decoded.clone()) {
                    recent_workspace_ids.push(decoded);
                }
            }
            _ => {
                // Ignora chaves desconhecidas de versões compatíveis futuras? Não: schema_version=1 é estrito.
                return Err(format!(
                    "Chave desconhecida em state.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em state.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em state.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(WorkspaceGlobalState {
        schema_version: version,
        last_workspace_id,
        recent_workspace_ids,
    })
}

fn serialize_manifest(manifest: &WorkspaceManifest) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", manifest.schema_version));
    out.push_str(&format!("id={}\n", escape_value(&manifest.id)));
    out.push_str(&format!("name={}\n", escape_value(&manifest.name)));
    out.push_str(&format!(
        "created_at_epoch_secs={}\n",
        manifest.created_at_epoch_secs
    ));
    out.push_str(&format!(
        "updated_at_epoch_secs={}\n",
        manifest.updated_at_epoch_secs
    ));

    let s = &manifest.settings;
    out.push_str(&format!("setting.auto_save_run={}\n", s.auto_save_run));
    if let Some(jdk_home) = s.jdk_home.as_deref() {
        out.push_str(&format!(
            "setting.jdk_home={}\n",
            escape_value(path_to_utf8(jdk_home)?)
        ));
    }
    out.push_str(&format!("setting.font_size={}\n", s.font_size));
    out.push_str(&format!("setting.explorer_open={}\n", s.explorer_open));
    out.push_str(&format!("setting.console_open={}\n", s.console_open));
    out.push_str(&format!(
        "setting.show_sample_demo={}\n",
        s.show_sample_demo
    ));
    if let Some(active_file) = s.active_file.as_deref() {
        out.push_str(&format!(
            "setting.active_file={}\n",
            escape_value(path_to_utf8(active_file)?)
        ));
    }
    for open_file in &s.open_files {
        out.push_str(&format!(
            "setting.open_file={}\n",
            escape_value(path_to_utf8(open_file)?)
        ));
    }

    for project in &manifest.projects {
        out.push_str("project.start\n");
        out.push_str(&format!(
            "project.path={}\n",
            escape_value(path_to_utf8(&project.path)?)
        ));
        if let Some(label) = project.label.as_deref() {
            out.push_str(&format!("project.label={}\n", escape_value(label)));
        }
        if let Some(jdk_home) = project.jdk_home.as_deref() {
            out.push_str(&format!(
                "project.jdk_home={}\n",
                escape_value(path_to_utf8(jdk_home)?)
            ));
        }
        out.push_str("project.end\n");
    }

    Ok(out)
}

#[derive(Default)]
struct PendingProject {
    path: Option<PathBuf>,
    label: Option<String>,
    jdk_home: Option<PathBuf>,
}

fn deserialize_manifest(input: &str) -> Result<WorkspaceManifest, String> {
    let mut schema_version: Option<u32> = None;
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut created_at_epoch_secs: u64 = 0;
    let mut updated_at_epoch_secs: u64 = 0;
    let mut settings = WorkspaceSettings::default();
    let mut projects: Vec<WorkspaceProjectRef> = Vec::new();
    let mut current_project: Option<PendingProject> = None;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "project.start" {
            if current_project.is_some() {
                return Err(format!(
                    "Bloco 'project.start' aninhado sem 'project.end' (linha {}).",
                    line_idx + 1
                ));
            }
            current_project = Some(PendingProject::default());
            continue;
        }
        if line == "project.end" {
            let pending = current_project.take().ok_or_else(|| {
                format!(
                    "'project.end' encontrado sem 'project.start' (linha {}).",
                    line_idx + 1
                )
            })?;
            let path = pending.path.ok_or_else(|| {
                format!(
                    "Bloco de projeto sem 'project.path' (linha {}).",
                    line_idx + 1
                )
            })?;
            projects.push(WorkspaceProjectRef {
                path,
                label: pending.label,
                jdk_home: pending.jdk_home,
            });
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em workspace.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };

        if let Some(pending) = current_project.as_mut() {
            match key {
                "project.path" => {
                    let decoded = decode_path_value(value, "project.path")?;
                    pending.path = Some(decoded);
                }
                "project.label" => {
                    let decoded = unescape_value(value)?;
                    if decoded.contains('\0') {
                        return Err("Rótulo de projeto contém byte NUL inválido.".to_owned());
                    }
                    pending.label = Some(decoded);
                }
                "project.jdk_home" => {
                    let decoded = decode_path_value(value, "project.jdk_home")?;
                    pending.jdk_home = Some(decoded);
                }
                _ => {
                    return Err(format!(
                        "Chave inesperada dentro de bloco de projeto (linha {}): '{key}'.",
                        line_idx + 1
                    ));
                }
            }
            continue;
        }

        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em workspace.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                id = Some(decoded);
            }
            "name" => {
                let decoded = unescape_value(value)?;
                validate_workspace_name(&decoded)?;
                name = Some(decoded);
            }
            "created_at_epoch_secs" => {
                created_at_epoch_secs = value.parse::<u64>().map_err(|_| {
                    format!("created_at_epoch_secs inválido em workspace.dat: '{value}'.")
                })?;
            }
            "updated_at_epoch_secs" => {
                updated_at_epoch_secs = value.parse::<u64>().map_err(|_| {
                    format!("updated_at_epoch_secs inválido em workspace.dat: '{value}'.")
                })?;
            }
            "setting.auto_save_run" => {
                settings.auto_save_run = parse_bool(value, "setting.auto_save_run")?;
            }
            "setting.jdk_home" => {
                settings.jdk_home = Some(decode_path_value(value, "setting.jdk_home")?);
            }
            "setting.font_size" => {
                let parsed = value.parse::<f32>().map_err(|_| {
                    format!("setting.font_size inválido em workspace.dat: '{value}'.")
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    return Err(format!(
                        "setting.font_size fora do intervalo válido: '{value}'."
                    ));
                }
                settings.font_size = parsed;
            }
            "setting.explorer_open" => {
                settings.explorer_open = parse_bool(value, "setting.explorer_open")?;
            }
            "setting.console_open" => {
                settings.console_open = parse_bool(value, "setting.console_open")?;
            }
            "setting.show_sample_demo" => {
                settings.show_sample_demo = parse_bool(value, "setting.show_sample_demo")?;
            }
            "setting.active_file" => {
                settings.active_file = Some(decode_path_value(value, "setting.active_file")?);
            }
            "setting.open_file" => {
                settings
                    .open_files
                    .push(decode_path_value(value, "setting.open_file")?);
            }
            _ => {
                return Err(format!(
                    "Chave desconhecida em workspace.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    if current_project.is_some() {
        return Err("Bloco 'project.start' não foi encerrado com 'project.end'.".to_owned());
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em workspace.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em workspace.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }
    let id = id.ok_or_else(|| "Campo obrigatório 'id' ausente em workspace.dat.".to_owned())?;
    let name =
        name.ok_or_else(|| "Campo obrigatório 'name' ausente em workspace.dat.".to_owned())?;

    let manifest = WorkspaceManifest {
        schema_version: version,
        id,
        name,
        created_at_epoch_secs,
        updated_at_epoch_secs,
        projects,
        settings,
    };
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn decode_path_value(raw: &str, field: &str) -> Result<PathBuf, String> {
    let decoded = unescape_value(raw)?;
    if decoded.is_empty() || decoded.contains('\0') {
        return Err(format!("Caminho inválido no campo '{field}'."));
    }
    Ok(PathBuf::from(decoded))
}

fn parse_bool(value: &str, field: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("Valor booleano inválido em '{field}': '{value}'.")),
    }
}

fn unique_archive_prefix(raw_name: &str, used: &mut HashSet<String>) -> String {
    let sanitized = sanitize_archive_segment(raw_name);
    let key = sanitized.to_lowercase();
    if used.insert(key) {
        return sanitized;
    }
    for index in 2..10_000u32 {
        let candidate = format!("{sanitized}-{index}");
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{sanitized}-extra")
}

fn sanitize_archive_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "projeto".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn collect_dir_for_archive(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut dir_entries: Vec<_> = fs::read_dir(dir)
        .map_err(|error| format!("Não foi possível ler a pasta {}: {error}.", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Erro ao listar {}: {error}.", dir.display()))?;
    dir_entries.sort_by_key(|entry| entry.file_name());

    for entry in dir_entries {
        if out.len() >= MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "Limite de {MAX_ARCHIVE_ENTRIES} arquivos atingido na exportação do workspace."
            ));
        }
        let name = entry.file_name();
        if matches!(
            name.to_str(),
            Some(".git" | ".tools" | ".black-hole" | "node_modules")
        ) {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|error| format!("Não foi possível consultar {}: {error}.", path.display()))?;
        if is_link_or_reparse(&meta) {
            continue;
        }
        let rel = if prefix.is_empty() {
            name.to_string_lossy().into_owned()
        } else {
            format!("{prefix}/{}", name.to_string_lossy())
        };
        if meta.is_dir() {
            collect_dir_for_archive(&path, &rel, out)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path)
                .map_err(|error| format!("Não foi possível ler {}: {error}.", path.display()))?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// Escreve um arquivo ZIP/JAR compatível com `explorer_ops.rs` (método Store,
/// bit 11 UTF-8 e CRC-32 IEEE).
fn write_zip_file(dest: &Path, entries: &[(String, Vec<u8>)]) -> io::Result<()> {
    let mut file = File::create(dest)?;
    let mut central_dir = Vec::new();
    let mut offset: u32 = 0;

    const UTF8_FLAG: u16 = 0x0800;
    const VERSION: u16 = 20;
    const METHOD_STORE: u16 = 0;

    for (name, data) in entries {
        let normalized_name = name.replace('\\', "/");
        let name_bytes = normalized_name.as_bytes();
        let crc = crc32_ieee(data);
        let size = u32::try_from(data.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Arquivo muito grande para formato ZIP/JAR clássico: {normalized_name}"),
            )
        })?;
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Nome de entrada muito longo para ZIP/JAR.",
            )
        })?;

        // Local File Header (30 bytes + name)
        file.write_all(&0x0403_4b50u32.to_le_bytes())?;
        file.write_all(&VERSION.to_le_bytes())?;
        file.write_all(&UTF8_FLAG.to_le_bytes())?;
        file.write_all(&METHOD_STORE.to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?;
        file.write_all(&0x0021u16.to_le_bytes())?;
        file.write_all(&crc.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&name_len.to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?;
        file.write_all(name_bytes)?;
        file.write_all(data)?;

        // Central Directory Header (46 bytes + name)
        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_dir.extend_from_slice(&VERSION.to_le_bytes());
        central_dir.extend_from_slice(&VERSION.to_le_bytes());
        central_dir.extend_from_slice(&UTF8_FLAG.to_le_bytes());
        central_dir.extend_from_slice(&METHOD_STORE.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0x0021u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&name_len.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u32.to_le_bytes());
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);

        let entry_total = 30u32
            .checked_add(u32::from(name_len))
            .and_then(|v| v.checked_add(size))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Arquivo JAR excede 4 GiB.")
            })?;
        offset = offset.checked_add(entry_total).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Arquivo JAR excede 4 GiB.")
        })?;
    }

    let cd_offset = offset;
    let cd_size = u32::try_from(central_dir.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Diretório central excede 4 GiB.",
        )
    })?;
    let entry_count = u16::try_from(entries.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Muitas entradas para JAR clássico.",
        )
    })?;

    file.write_all(&central_dir)?;

    // End of Central Directory Record (22 bytes)
    file.write_all(&0x0605_4b50u32.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.write_all(&entry_count.to_le_bytes())?;
    file.write_all(&entry_count.to_le_bytes())?;
    file.write_all(&cd_size.to_le_bytes())?;
    file.write_all(&cd_offset.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?;
    file.sync_all()?;
    Ok(())
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

    fn temp_fixture(label: &str) -> PathBuf {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("workspace-tests")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_root_resolution_prefers_localappdata_then_home_then_temp() {
        let with_local = resolve_default_root(
            Some(OsString::from(r"C:\Users\dev\AppData\Local")),
            Some(OsString::from(r"C:\Users\dev")),
            PathBuf::from(r"C:\Temp"),
        );
        assert_eq!(
            with_local,
            PathBuf::from(r"C:\Users\dev\AppData\Local\.blackhole")
        );

        let with_home = resolve_default_root(
            None,
            Some(OsString::from("/home/dev")),
            PathBuf::from("/tmp"),
        );
        assert_eq!(with_home, PathBuf::from("/home/dev/.blackhole"));

        let empty_env = resolve_default_root(
            Some(OsString::new()),
            Some(OsString::new()),
            PathBuf::from("/tmp/fallback"),
        );
        assert_eq!(empty_env, PathBuf::from("/tmp/fallback/.blackhole"));
    }

    #[test]
    fn roundtrip_unicode_settings_open_files_and_multi_directory_projects() {
        let root = temp_fixture("roundtrip-unicode");
        let store = WorkspaceStore::new(root.join("store"));

        let proj_a = root.join("externo-alpha").join("Projeto Órbita");
        let proj_b = root.join("externo-beta").join("Serviço Café");
        let jdk_dir = root.join("jdk-21");
        fs::create_dir_all(proj_a.join("src")).unwrap();
        fs::create_dir_all(proj_b.join("src")).unwrap();
        fs::create_dir_all(&jdk_dir).unwrap();
        let file_a = proj_a.join("src").join("Olá.java");
        let file_b = proj_b.join("src").join("Café.java");
        fs::write(&file_a, "public class Olá {}\n").unwrap();
        fs::write(&file_b, "public class Café {}\n").unwrap();

        let mut manifest = store
            .create_workspace("Estação Órbita — São Paulo\t(v1)")
            .unwrap();
        assert_eq!(manifest.schema_version, SCHEMA_VERSION);
        assert!(add_project(&mut manifest, &proj_a).unwrap());
        assert!(add_project(&mut manifest, &proj_b).unwrap());
        manifest.projects[0].label = Some("Núcleo\nPrincipal\\A".to_owned());
        manifest.projects[0].jdk_home = Some(jdk_dir.clone());

        manifest.settings = WorkspaceSettings {
            auto_save_run: true,
            jdk_home: Some(jdk_dir.clone()),
            font_size: 16.5,
            explorer_open: false,
            console_open: true,
            show_sample_demo: true,
            open_files: vec![file_a.clone(), file_b.clone()],
            active_file: Some(file_b.clone()),
        };

        store.save_workspace(&manifest).unwrap();
        let reloaded = store.load_workspace(&manifest.id).unwrap();
        assert_eq!(reloaded, manifest);

        let renamed = store
            .rename_workspace(&manifest.id, "Estação Final 🚀")
            .unwrap();
        assert_eq!(renamed.id, manifest.id);
        assert_eq!(renamed.name, "Estação Final 🚀");
        assert_eq!(
            store.load_workspace(&manifest.id).unwrap().name,
            "Estação Final 🚀"
        );

        // Verifica escaping determinístico com caracteres especiais e Unicode.
        let sample = "linha 1\nlinha 2\r\tbarra\\fim 😀";
        assert_eq!(unescape_value(&escape_value(sample)).unwrap(), sample);
    }

    #[test]
    fn last_workspace_tracking_recent_ordering_and_safe_deletion() {
        let root = temp_fixture("last-and-recents");
        let store = WorkspaceStore::new(root.join("store"));
        assert!(store.load_last_workspace().unwrap().is_none());
        assert!(store.list_workspaces().is_empty());

        let project_dir = root.join("meu-projeto-real");
        fs::create_dir_all(&project_dir).unwrap();
        let source_file = project_dir.join("Main.java");
        fs::write(&source_file, "public class Main {}").unwrap();

        let mut ws1 = store.create_workspace("Alpha").unwrap();
        add_project(&mut ws1, &project_dir).unwrap();
        store.save_workspace(&ws1).unwrap();

        let ws2 = store.create_workspace("Beta").unwrap();
        let ws3 = store.create_workspace("Gamma").unwrap();

        assert_eq!(store.load_last_workspace().unwrap().unwrap().id, ws3.id);
        let ordered_ids: Vec<String> = store
            .list_workspaces()
            .into_iter()
            .map(|summary| summary.id)
            .collect();
        assert_eq!(
            ordered_ids,
            vec![ws3.id.clone(), ws2.id.clone(), ws1.id.clone()]
        );

        // Seleciona Alpha como último workspace e valida reordenação dos recentes.
        store.set_last_workspace(&ws1.id).unwrap();
        let state = store.load_state().unwrap();
        assert_eq!(state.last_workspace_id.as_deref(), Some(ws1.id.as_str()));
        assert_eq!(
            state.recent_workspace_ids,
            vec![ws1.id.clone(), ws3.id.clone(), ws2.id.clone()]
        );
        let ordered_ids: Vec<String> = store
            .list_workspaces()
            .into_iter()
            .map(|summary| summary.id)
            .collect();
        assert_eq!(
            ordered_ids,
            vec![ws1.id.clone(), ws3.id.clone(), ws2.id.clone()]
        );

        // Excluir workspace remove apenas metadados e NUNCA toca no projeto em disco.
        store.delete_workspace(&ws1.id).unwrap();
        assert!(store.load_workspace(&ws1.id).is_err());
        assert!(project_dir.is_dir());
        assert_eq!(
            fs::read_to_string(&source_file).unwrap(),
            "public class Main {}"
        );

        let after_delete = store.load_last_workspace().unwrap().unwrap();
        assert_eq!(after_delete.id, ws3.id);

        store.delete_workspace(&ws3.id).unwrap();
        store.delete_workspace(&ws2.id).unwrap();
        assert!(store.load_last_workspace().unwrap().is_none());
        assert!(store.list_workspaces().is_empty());
    }

    #[test]
    fn missing_project_mounts_gracefully_and_relocate_remove_preserve_disk() {
        let root = temp_fixture("missing-and-relocate");
        let store = WorkspaceStore::new(root.join("store"));

        let valid_dir = root.join("valid-service");
        let moved_orig = root.join("moved-original");
        let moved_dest = root.join("moved-new-home");
        fs::create_dir_all(valid_dir.join("src")).unwrap();
        fs::write(valid_dir.join("src/Valid.java"), "class Valid {}").unwrap();
        fs::create_dir_all(moved_orig.join("src")).unwrap();
        fs::write(moved_orig.join("src/Moved.java"), "class Moved {}").unwrap();

        let mut manifest = store.create_workspace("Multi Projeto").unwrap();
        assert!(add_project(&mut manifest, &valid_dir).unwrap());
        assert!(add_project(&mut manifest, &moved_orig).unwrap());
        manifest.projects[1].label = Some("Serviço Movido".to_owned());
        store.save_workspace(&manifest).unwrap();

        // Simula pasta movida fora da IDE (CA-EP-01 / CA-EP-10).
        fs::rename(&moved_orig, &moved_dest).unwrap();

        let mounted = mount_workspace(&manifest);
        assert_eq!(mounted.loaded_count(), 1);
        assert_eq!(mounted.missing_count(), 1);
        assert!(matches!(mounted.projects[0], MountedProject::Loaded { .. }));
        assert!(matches!(
            mounted.projects[1],
            MountedProject::Missing { .. }
        ));

        // Realoca o projeto ausente para o novo caminho e remonta com sucesso.
        let stored_missing_path = manifest.projects[1].path.clone();
        relocate_project(&mut manifest, &stored_missing_path, &moved_dest).unwrap();
        assert_eq!(
            manifest.projects[1].label.as_deref(),
            Some("Serviço Movido")
        );
        store.save_workspace(&manifest).unwrap();

        let remounted = mount_workspace(&manifest);
        assert_eq!(remounted.loaded_count(), 2);
        assert_eq!(remounted.missing_count(), 0);

        // Remover projeto do workspace remove apenas a referência, preservando os arquivos em disco.
        assert!(remove_project(&mut manifest, &moved_dest));
        assert_eq!(manifest.projects.len(), 1);
        assert!(moved_dest.join("src/Moved.java").is_file());

        // Realocar apontando para projeto já existente deduplica sem duplicar entrada.
        let extra = root.join("extra-temp");
        fs::create_dir_all(&extra).unwrap();
        assert!(add_project(&mut manifest, &extra).unwrap());
        assert_eq!(manifest.projects.len(), 2);
        relocate_project(&mut manifest, &extra, &valid_dir).unwrap();
        assert_eq!(manifest.projects.len(), 1);
        assert!(same_clean_path(&manifest.projects[0].path, &valid_dir));
    }

    #[test]
    fn deduplication_and_security_validation_for_workspace_ids_and_libs() {
        let root = temp_fixture("dedup-and-security");
        let store = WorkspaceStore::new(root.join("store"));

        // Valida rejeição de path traversal, NUL e nomes reservados do Windows.
        for bad_id in [
            "",
            " ",
            ".",
            "..",
            "../escape",
            "..\\escape",
            "a/b",
            "a\\b",
            "foo..bar",
            "abc\0def",
            "CON",
            "con",
            "NUL",
            "AUX",
            "PRN",
            "COM1",
            "com9",
            "LPT1",
            "lpt9.dat",
            "trailing.",
            ".leading",
            "bad:name",
        ] {
            assert!(
                validate_workspace_id(bad_id).is_err(),
                "esperado erro para workspace id inválido: {bad_id:?}"
            );
            assert!(store.load_workspace(bad_id).is_err());
            assert!(store.delete_workspace(bad_id).is_err());
        }

        // Nomes reservados ao criar workspace geram IDs seguros prefixados e únicos.
        let ws_con1 = store.create_workspace("CON").unwrap();
        let ws_con2 = store.create_workspace("CON").unwrap();
        assert_eq!(ws_con1.id, "ws-con");
        assert_eq!(ws_con2.id, "ws-con-2");
        assert!(validate_workspace_id(&ws_con1.id).is_ok());

        // Deduplicação de projetos via same_file_path (incluindo segmentos `.` e caixa no Windows).
        let proj = root.join("OrbitApp");
        fs::create_dir_all(&proj).unwrap();
        let mut manifest = store.load_workspace(&ws_con1.id).unwrap();
        assert!(add_project(&mut manifest, &proj).unwrap());
        assert!(!add_project(&mut manifest, &proj.join(".")).unwrap());
        #[cfg(windows)]
        {
            let upper = PathBuf::from(proj.to_string_lossy().to_uppercase());
            assert!(!add_project(&mut manifest, &upper).unwrap());
        }
        assert_eq!(manifest.projects.len(), 1);

        // Rejeita adicionar arquivo (não diretório) ou pasta inexistente.
        let regular_file = root.join("not-a-dir.java");
        fs::write(&regular_file, "class X {}").unwrap();
        assert!(add_project(&mut manifest, &regular_file).is_err());
        assert!(add_project(&mut manifest, &root.join("does-not-exist")).is_err());

        // Rejeita path traversal em remove_lib_jar.
        assert!(
            store
                .remove_lib_jar(&ws_con1.id, "../workspace.dat")
                .is_err()
        );
        assert!(store.remove_lib_jar(&ws_con1.id, "sub/lib.jar").is_err());
        assert!(store.remove_lib_jar(&ws_con1.id, "notes.txt").is_err());
    }

    #[test]
    fn workspace_libs_import_list_remove_and_workspace_jar_export() {
        let root = temp_fixture("libs-and-jar");
        let store = WorkspaceStore::new(root.join("store"));

        let proj_a = root.join("app-core");
        let proj_b = root.join("app-cli");
        fs::create_dir_all(proj_a.join("src")).unwrap();
        fs::create_dir_all(proj_b.join("src")).unwrap();
        fs::write(proj_a.join("src/Core.java"), "public class Core {}").unwrap();
        fs::write(proj_b.join("src/Cli.java"), "public class Cli {}").unwrap();

        let mut manifest = store.create_workspace("Workspace Export").unwrap();
        add_project(&mut manifest, &proj_a).unwrap();
        add_project(&mut manifest, &proj_b).unwrap();
        store.save_workspace(&manifest).unwrap();

        // Importação e listagem em libs/.
        let external_libs = root.join("external-libs");
        fs::create_dir_all(&external_libs).unwrap();
        let jar1_src = external_libs.join("helper-lib.jar");
        let jar2_src = external_libs.join("AlphaLib.JAR");
        let not_jar = external_libs.join("readme.txt");
        fs::write(&jar1_src, b"PK\x03\x04helper-v1").unwrap();
        fs::write(&jar2_src, b"PK\x03\x04alpha-v1").unwrap();
        fs::write(&not_jar, b"text").unwrap();

        let imported1 = store.import_lib_jar(&manifest.id, &jar1_src).unwrap();
        let imported2 = store.import_lib_jar(&manifest.id, &jar2_src).unwrap();
        assert!(store.import_lib_jar(&manifest.id, &not_jar).is_err());

        // Cria um diretório falso com extensão .jar dentro de libs/ — deve ser ignorado.
        let fake_jar_dir = store
            .workspace_libs_dir(&manifest.id)
            .unwrap()
            .join("dir.jar");
        fs::create_dir_all(&fake_jar_dir).unwrap();

        let listed = store.list_workspace_lib_jars(&manifest.id);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].file_name().unwrap(), "AlphaLib.JAR");
        assert_eq!(listed[1].file_name().unwrap(), "helper-lib.jar");
        assert!(same_clean_path(&listed[0], &imported2));
        assert!(same_clean_path(&listed[1], &imported1));

        // Remoção limpa de uma biblioteca.
        store
            .remove_lib_jar(&manifest.id, "helper-lib.jar")
            .unwrap();
        let listed_after = store.list_workspace_lib_jars(&manifest.id);
        assert_eq!(listed_after.len(), 1);
        assert_eq!(listed_after[0].file_name().unwrap(), "AlphaLib.JAR");

        // Exportação do JAR do workspace em workspaces/<id>/jars/<id>.jar.
        let mounted = mount_workspace(&manifest);
        let jar_path = store.export_workspace_jar(&manifest, &mounted).unwrap();
        assert_eq!(
            jar_path,
            store.workspace_artifact_jar_path(&manifest).unwrap()
        );
        assert_eq!(jar_path.file_name().unwrap(), "workspace-export.jar");

        let jar_bytes = fs::read(&jar_path).unwrap();
        assert_eq!(&jar_bytes[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(
            jar_bytes
                .windows(b"META-INF/MANIFEST.MF".len())
                .any(|w| w == b"META-INF/MANIFEST.MF")
        );
        assert!(
            jar_bytes
                .windows(b"app-core/src/Core.java".len())
                .any(|w| w == b"app-core/src/Core.java")
        );
        assert!(
            jar_bytes
                .windows(b"app-cli/src/Cli.java".len())
                .any(|w| w == b"app-cli/src/Cli.java")
        );

        // Re-exportação sobrescreve o mesmo artefato de forma atômica, sem arquivos extras.
        fs::write(
            proj_a.join("src/Core.java"),
            "public class Core { int v = 2; }",
        )
        .unwrap();
        let jar_path_2 = store.export_workspace_jar(&manifest, &mounted).unwrap();
        assert_eq!(jar_path_2, jar_path);
        let jar_bytes_2 = fs::read(&jar_path_2).unwrap();
        assert!(
            jar_bytes_2
                .windows(b"int v = 2;".len())
                .any(|w| w == b"int v = 2;")
        );
        let jars_dir_entries: Vec<_> =
            fs::read_dir(store.workspace_jars_dir(&manifest.id).unwrap())
                .unwrap()
                .collect();
        assert_eq!(jars_dir_entries.len(), 1);

        // Exportar com um projeto ausente ainda empacota os carregados.
        fs::remove_dir_all(&proj_b).unwrap();
        let partial_mounted = mount_workspace(&manifest);
        assert_eq!(partial_mounted.loaded_count(), 1);
        assert_eq!(partial_mounted.missing_count(), 1);
        let partial_jar = store
            .export_workspace_jar(&manifest, &partial_mounted)
            .unwrap();
        assert_eq!(partial_jar, jar_path);

        // Se todos os projetos estiverem ausentes, export falha e preserva o JAR anterior.
        fs::remove_dir_all(&proj_a).unwrap();
        let empty_mounted = mount_workspace(&manifest);
        assert_eq!(empty_mounted.loaded_count(), 0);
        assert!(
            store
                .export_workspace_jar(&manifest, &empty_mounted)
                .is_err()
        );
        assert!(jar_path.is_file());
    }

    #[test]
    fn rejects_corrupt_or_unsupported_schema_versions() {
        let root = temp_fixture("schema-validation");
        let store = WorkspaceStore::new(root.join("store"));
        let ws = store.create_workspace("Schema Test").unwrap();

        let state_path = store.state_file_path();
        fs::write(&state_path, "schema_version=99\n").unwrap();
        assert!(store.load_state().is_err());

        let manifest_path = store.workspace_manifest_path(&ws.id).unwrap();
        fs::write(
            &manifest_path,
            format!("schema_version=99\nid={}\nname=Schema Test\n", ws.id),
        )
        .unwrap();
        assert!(store.load_workspace(&ws.id).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn reparse_point_junction_is_rejected_for_projects_and_libs() {
        let root = temp_fixture("junction-guard");
        let store = WorkspaceStore::new(root.join("store"));
        let mut manifest = store.create_workspace("Junction Guard").unwrap();

        let real_dir = root.join("real-target");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(real_dir.join("secret.jar"), b"PK\x03\x04secret").unwrap();

        let junction_proj = root.join("junction-proj");
        let output = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_proj.to_string_lossy(),
                &real_dir.to_string_lossy(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "mklink /J deve funcionar sem elevação"
        );

        assert!(add_project(&mut manifest, &junction_proj).is_err());

        // Testa também uma junção dentro de libs/ terminando com .jar.
        let libs_dir = store.workspace_libs_dir(&manifest.id).unwrap();
        let junction_jar = libs_dir.join("evil.jar");
        let output2 = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_jar.to_string_lossy(),
                &real_dir.to_string_lossy(),
            ])
            .output()
            .unwrap();
        assert!(output2.status.success());

        assert!(store.list_workspace_lib_jars(&manifest.id).is_empty());
        assert!(store.remove_lib_jar(&manifest.id, "evil.jar").is_err());

        // Limpa as junções com remove_dir (remove apenas a junção, nunca o alvo).
        let _ = fs::remove_dir(&junction_proj);
        let _ = fs::remove_dir(&junction_jar);
        assert!(real_dir.join("secret.jar").is_file());
    }
}
