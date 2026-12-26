use super::SCHEMA_VERSION;
use super::codec_manifest::{deserialize_manifest, serialize_manifest};
use super::codec_state::{
    deserialize_preferences, deserialize_state, serialize_preferences, serialize_state,
};
use super::fs_utils::{
    MAX_MANIFEST_BYTES, MAX_RECENT_WORKSPACES, NEXT_TEMP_SEQ, atomic_write_bytes,
    current_epoch_secs, ensure_safe_dir, is_link_or_reparse, slugify_workspace_id,
    validate_manifest, validate_workspace_id, validate_workspace_name,
};
use super::models::{
    WorkspaceGlobalState, WorkspaceManifest, WorkspaceSettings, WorkspaceStore, WorkspaceSummary,
};
use crate::settings::IdePreferences;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::sync::atomic::Ordering;

impl WorkspaceStore {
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

    pub fn load_preferences(&self) -> Result<IdePreferences, String> {
        let path = self.preferences_file_path();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "O arquivo de preferências não pode ser um link simbólico: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho de preferências não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                if meta.len() > MAX_MANIFEST_BYTES {
                    return Err(format!(
                        "O arquivo de preferências excede o tamanho máximo suportado: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(IdePreferences::default());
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
        deserialize_preferences(&content)
    }

    pub fn save_preferences(&self, prefs: &IdePreferences) -> Result<(), String> {
        ensure_safe_dir(&self.root)?;
        let serialized = serialize_preferences(prefs);
        atomic_write_bytes(&self.preferences_file_path(), serialized.as_bytes())
    }

    pub fn create_workspace(&self, name: &str) -> Result<WorkspaceManifest, String> {
        let trimmed = validate_workspace_name(name)?;
        ensure_safe_dir(&self.root)?;
        let workspaces_dir = self.workspaces_dir();
        ensure_safe_dir(&workspaces_dir)?;

        let id = self.allocate_unique_id(trimmed)?;
        let ws_dir = self.workspace_dir(&id)?;
        ensure_safe_dir(&ws_dir)?;
        ensure_safe_dir(&ws_dir.join("exports"))?;
        ensure_safe_dir(&ws_dir.join("libs"))?;

        let now = current_epoch_secs();
        let manifest = WorkspaceManifest {
            schema_version: SCHEMA_VERSION,
            id,
            name: trimmed.to_owned(),
            created_at_epoch_secs: now,
            updated_at_epoch_secs: now,
            projects: Vec::new(),
            cluster_ids: Vec::new(),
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
                    cluster_count: manifest.cluster_ids.len(),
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
        ensure_safe_dir(&ws_dir.join("exports"))?;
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

    /// Atualiza o nome e/ou identificador (`id`) de um workspace existente,
    /// movendo sua pasta sob `workspaces/` e atualizando referências em `state.dat`.
    pub fn update_workspace_identity(
        &self,
        old_id: &str,
        new_id: &str,
        new_name: &str,
    ) -> Result<WorkspaceManifest, String> {
        validate_workspace_id(old_id)?;
        let trimmed_id = new_id.trim();
        validate_workspace_id(trimmed_id)?;
        let trimmed_name = validate_workspace_name(new_name)?;

        let mut manifest = self.load_workspace(old_id)?;
        if trimmed_id == old_id {
            manifest.name = trimmed_name.to_owned();
            manifest.updated_at_epoch_secs = current_epoch_secs();
            self.save_workspace(&manifest)?;
            return Ok(manifest);
        }

        let old_dir = self.workspace_dir(old_id)?;
        let new_dir = self.workspace_dir(trimmed_id)?;
        let case_only_rename = cfg!(windows) && old_id.eq_ignore_ascii_case(trimmed_id);

        if !case_only_rename && fs::symlink_metadata(&new_dir).is_ok() {
            return Err(format!(
                "Já existe um workspace com o identificador '{trimmed_id}'."
            ));
        }

        if case_only_rename {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let temp_dir = self
                .workspaces_dir()
                .join(format!(".ws-rename-{}-{seq}", std::process::id()));
            fs::rename(&old_dir, &temp_dir).map_err(|error| {
                format!("Não foi possível preparar a renomeação do workspace '{old_id}': {error}.")
            })?;
            if let Err(error) = fs::rename(&temp_dir, &new_dir) {
                let _ = fs::rename(&temp_dir, &old_dir);
                return Err(format!(
                    "Não foi possível renomear o workspace '{old_id}' para '{trimmed_id}': {error}."
                ));
            }
        } else {
            fs::rename(&old_dir, &new_dir).map_err(|error| {
                format!(
                    "Não foi possível mover a pasta do workspace '{old_id}' para '{trimmed_id}': {error}."
                )
            })?;
        }

        // Se existir artefato ZIP com o ID antigo, renomeia em melhor esforço.
        let old_zip = new_dir.join("exports").join(format!("{old_id}.zip"));
        let new_zip = new_dir.join("exports").join(format!("{trimmed_id}.zip"));
        if fs::symlink_metadata(&old_zip).is_ok_and(|m| !is_link_or_reparse(&m) && m.is_file()) {
            let _ = fs::rename(&old_zip, &new_zip);
        }

        manifest.id = trimmed_id.to_owned();
        manifest.name = trimmed_name.to_owned();
        manifest.updated_at_epoch_secs = current_epoch_secs();
        self.save_workspace(&manifest)?;

        let mut state = self.load_state().unwrap_or_default();
        if state.last_workspace_id.as_deref() == Some(old_id) {
            state.last_workspace_id = Some(trimmed_id.to_owned());
        }
        let mut updated_recents = Vec::with_capacity(state.recent_workspace_ids.len());
        let mut seen = HashSet::new();
        for recent in state.recent_workspace_ids {
            let mapped = if recent == old_id {
                trimmed_id.to_owned()
            } else {
                recent
            };
            if seen.insert(mapped.clone()) {
                updated_recents.push(mapped);
            }
        }
        state.recent_workspace_ids = updated_recents;
        self.save_state(&state)?;

        // Atualiza `local_workspace_id` de clusters locais vinculados ao workspace renomeado.
        if let Ok(mut clusters) = self.load_clusters() {
            let mut changed = false;
            for cluster in &mut clusters {
                if cluster.local_workspace_id.as_deref() == Some(old_id) {
                    cluster.local_workspace_id = Some(trimmed_id.to_owned());
                    changed = true;
                }
            }
            if changed {
                self.save_clusters(&clusters)?;
            }
        }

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

        // Remove clusters locais que pertenciam exclusivamente ao workspace excluído.
        if let Ok(mut clusters) = self.load_clusters() {
            let before = clusters.len();
            clusters.retain(|c| c.local_workspace_id.as_deref() != Some(id));
            if clusters.len() != before {
                let _ = self.save_clusters(&clusters);
            }
        }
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
