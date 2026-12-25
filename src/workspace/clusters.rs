use super::codec_manifest::{deserialize_clusters, serialize_clusters};
use super::fs_utils::{
    MAX_MANIFEST_BYTES, atomic_write_bytes, current_epoch_secs, ensure_safe_dir,
    is_link_or_reparse, same_clean_path, slugify_workspace_id, validate_workspace_id,
};
use super::models::{Cluster, WorkspaceManifest, WorkspaceStore};
use super::projects::{add_project, normalize_project_ref_path};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

impl WorkspaceStore {
    pub fn load_clusters(&self) -> Result<Vec<Cluster>, String> {
        let path = self.clusters_file_path();
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "O arquivo de clusters não pode ser um link simbólico: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho de clusters não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                if meta.len() > MAX_MANIFEST_BYTES {
                    return Err(format!(
                        "O arquivo de clusters excede o tamanho máximo suportado: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Vec::new());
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
        deserialize_clusters(&content)
    }

    pub fn list_clusters(&self) -> Vec<Cluster> {
        self.load_clusters().unwrap_or_default()
    }

    pub fn save_clusters(&self, clusters: &[Cluster]) -> Result<(), String> {
        let mut seen_ids = HashSet::new();
        for cluster in clusters {
            validate_cluster_id(&cluster.id)?;
            validate_cluster_name(&cluster.name)?;
            if let Some(ws_id) = cluster.local_workspace_id.as_deref() {
                validate_workspace_id(ws_id)?;
            }
            if !seen_ids.insert(cluster.id.clone()) {
                return Err(format!(
                    "Identificador de cluster duplicado: '{}'.",
                    cluster.id
                ));
            }
        }
        ensure_safe_dir(&self.root)?;
        let serialized = serialize_clusters(clusters)?;
        atomic_write_bytes(&self.clusters_file_path(), serialized.as_bytes())
    }

    pub fn create_cluster(
        &self,
        name: &str,
        bg_color: [u8; 4],
        accent_color: [u8; 4],
        preset_id: Option<String>,
        project_paths: Vec<PathBuf>,
    ) -> Result<Cluster, String> {
        self.create_cluster_with_scope(
            name,
            bg_color,
            accent_color,
            preset_id,
            project_paths,
            None,
            &[],
        )
    }

    /// Cria um cluster Global (`local_workspace_id = None`) ou Local (`Some(ws_id)`).
    /// Quando `workspace_cluster_ids` é informado, garante a invariante de um único cluster
    /// por projeto dentro do workspace removendo os caminhos selecionados dos demais clusters.
    #[allow(clippy::too_many_arguments)]
    pub fn create_cluster_with_scope(
        &self,
        name: &str,
        bg_color: [u8; 4],
        accent_color: [u8; 4],
        preset_id: Option<String>,
        project_paths: Vec<PathBuf>,
        local_workspace_id: Option<String>,
        workspace_cluster_ids: &[String],
    ) -> Result<Cluster, String> {
        let trimmed = validate_cluster_name(name)?;
        if let Some(ws_id) = local_workspace_id.as_deref() {
            validate_workspace_id(ws_id)?;
        }
        let mut clusters = self.load_clusters()?;
        let id = allocate_unique_cluster_id(trimmed, &clusters)?;
        let mut clean_paths = Vec::new();
        for path in project_paths {
            let clean = normalize_project_ref_path(&path);
            if !clean_paths
                .iter()
                .any(|existing: &PathBuf| same_clean_path(existing, &clean))
            {
                clean_paths.push(clean);
            }
        }
        // Invariante: um projeto só pode pertencer a um cluster por workspace.
        strip_paths_from_other_workspace_clusters(
            &mut clusters,
            workspace_cluster_ids,
            local_workspace_id.as_deref(),
            None,
            &clean_paths,
        );
        let cluster = Cluster {
            id,
            name: trimmed.to_owned(),
            project_paths: clean_paths,
            bg_color,
            accent_color,
            preset_id: preset_id.and_then(|p| {
                let t = p.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_owned())
                }
            }),
            local_workspace_id,
        };
        clusters.push(cluster.clone());
        self.save_clusters(&clusters)?;
        Ok(cluster)
    }

    pub fn save_cluster(&self, cluster: &Cluster) -> Result<Cluster, String> {
        validate_cluster_id(&cluster.id)?;
        let trimmed_name = validate_cluster_name(&cluster.name)?;
        if let Some(ws_id) = cluster.local_workspace_id.as_deref() {
            validate_workspace_id(ws_id)?;
        }
        let mut normalized = cluster.clone();
        normalized.name = trimmed_name.to_owned();
        let mut deduped_paths = Vec::new();
        for path in &cluster.project_paths {
            let clean = normalize_project_ref_path(path);
            if !deduped_paths
                .iter()
                .any(|existing: &PathBuf| same_clean_path(existing, &clean))
            {
                deduped_paths.push(clean);
            }
        }
        normalized.project_paths = deduped_paths;

        let mut clusters = self.load_clusters()?;
        if let Some(existing) = clusters.iter_mut().find(|c| c.id == normalized.id) {
            *existing = normalized.clone();
        } else {
            clusters.push(normalized.clone());
        }
        self.save_clusters(&clusters)?;

        if let Some(owner_ws_id) = normalized.local_workspace_id.as_deref() {
            self.detach_cluster_from_other_workspaces(&normalized.id, owner_ws_id);
        }
        Ok(normalized)
    }

    /// Salva um cluster no contexto de um workspace específico, garantindo:
    /// - Se o cluster for Local, ele pertence a `workspace_id` e é desvinculado de todos os outros workspaces.
    /// - Nenhum projeto em `cluster.project_paths` permanece em outro cluster do mesmo workspace.
    pub fn save_cluster_for_workspace(
        &self,
        cluster: &Cluster,
        workspace_id: &str,
        workspace_cluster_ids: &[String],
    ) -> Result<Cluster, String> {
        validate_workspace_id(workspace_id)?;
        validate_cluster_id(&cluster.id)?;
        let trimmed_name = validate_cluster_name(&cluster.name)?;
        if let Some(owner_ws) = cluster.local_workspace_id.as_deref() {
            validate_workspace_id(owner_ws)?;
            if owner_ws != workspace_id {
                return Err(format!(
                    "O cluster local '{}' pertence ao workspace '{}' e não pode ser salvo como local em '{}'.",
                    cluster.name, owner_ws, workspace_id
                ));
            }
        }

        let mut normalized = cluster.clone();
        normalized.name = trimmed_name.to_owned();
        let mut deduped_paths = Vec::new();
        for path in &cluster.project_paths {
            let clean = normalize_project_ref_path(path);
            if !deduped_paths
                .iter()
                .any(|existing: &PathBuf| same_clean_path(existing, &clean))
            {
                deduped_paths.push(clean);
            }
        }
        normalized.project_paths = deduped_paths;

        let mut clusters = self.load_clusters()?;
        strip_paths_from_other_workspace_clusters(
            &mut clusters,
            workspace_cluster_ids,
            Some(workspace_id),
            Some(&normalized.id),
            &normalized.project_paths,
        );
        if let Some(existing) = clusters.iter_mut().find(|c| c.id == normalized.id) {
            *existing = normalized.clone();
        } else {
            clusters.push(normalized.clone());
        }
        self.save_clusters(&clusters)?;

        if normalized.is_local() {
            self.detach_cluster_from_other_workspaces(&normalized.id, workspace_id);
        }
        Ok(normalized)
    }

    fn detach_cluster_from_other_workspaces(&self, cluster_id: &str, owner_workspace_id: &str) {
        for summary in self.list_workspaces() {
            if summary.id == owner_workspace_id {
                continue;
            }
            if let Ok(mut manifest) = self.load_workspace(&summary.id)
                && detach_cluster(&mut manifest, cluster_id)
            {
                let _ = self.save_workspace(&manifest);
            }
        }
    }

    pub fn delete_cluster(&self, cluster_id: &str) -> Result<bool, String> {
        validate_cluster_id(cluster_id)?;
        let mut clusters = self.load_clusters()?;
        let before = clusters.len();
        clusters.retain(|c| c.id != cluster_id);
        let removed = clusters.len() != before;
        if removed {
            self.save_clusters(&clusters)?;
        }
        // Remove referências pendentes em todos os workspaces salvos.
        for summary in self.list_workspaces() {
            if let Ok(mut manifest) = self.load_workspace(&summary.id)
                && detach_cluster(&mut manifest, cluster_id)
            {
                let _ = self.save_workspace(&manifest);
            }
        }
        Ok(removed)
    }

    pub fn assign_project_to_cluster(
        &self,
        cluster_id: &str,
        project_path: &Path,
    ) -> Result<Cluster, String> {
        validate_cluster_id(cluster_id)?;
        let mut clusters = self.load_clusters()?;
        let Some(cluster) = clusters.iter_mut().find(|c| c.id == cluster_id) else {
            return Err(format!("Cluster '{cluster_id}' não encontrado."));
        };
        cluster.add_project_path(project_path);
        let updated = cluster.clone();
        self.save_clusters(&clusters)?;
        Ok(updated)
    }

    pub fn remove_project_from_cluster(
        &self,
        cluster_id: &str,
        project_path: &Path,
    ) -> Result<Cluster, String> {
        validate_cluster_id(cluster_id)?;
        let mut clusters = self.load_clusters()?;
        let Some(cluster) = clusters.iter_mut().find(|c| c.id == cluster_id) else {
            return Err(format!("Cluster '{cluster_id}' não encontrado."));
        };
        cluster.remove_project_path(project_path);
        let updated = cluster.clone();
        self.save_clusters(&clusters)?;
        Ok(updated)
    }

    /// Move um projeto entre clusters dentro do escopo informado (`scope_cluster_ids`),
    /// removendo-o dos outros clusters do escopo e adicionando ao `target_cluster_id` (se `Some`).
    pub fn move_project_to_cluster(
        &self,
        project_path: &Path,
        target_cluster_id: Option<&str>,
        scope_cluster_ids: &[String],
    ) -> Result<Vec<Cluster>, String> {
        if let Some(target) = target_cluster_id {
            validate_cluster_id(target)?;
        }
        let mut clusters = self.load_clusters()?;
        if let Some(target) = target_cluster_id
            && !clusters.iter().any(|c| c.id == target)
        {
            return Err(format!("Cluster '{target}' não encontrado."));
        }
        for cluster in &mut clusters {
            let in_scope = scope_cluster_ids.is_empty()
                || scope_cluster_ids.iter().any(|id| id == &cluster.id);
            if in_scope && target_cluster_id != Some(cluster.id.as_str()) {
                cluster.remove_project_path(project_path);
            }
            if target_cluster_id == Some(cluster.id.as_str()) {
                cluster.add_project_path(project_path);
            }
        }
        self.save_clusters(&clusters)?;
        Ok(clusters)
    }
}

/// Valida um identificador global de cluster.
pub fn validate_cluster_id(id: &str) -> Result<(), String> {
    validate_workspace_id(id).map_err(|err| err.replace("workspace", "cluster"))
}

/// Valida um nome de cluster.
pub fn validate_cluster_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("O nome do cluster não pode estar vazio.".to_owned());
    }
    if trimmed.contains('\0') {
        return Err("O nome do cluster contém caractere NUL inválido.".to_owned());
    }
    Ok(trimmed)
}

fn allocate_unique_cluster_id(name: &str, existing: &[Cluster]) -> Result<String, String> {
    let raw = slugify_workspace_id(name);
    let base = if raw == "workspace" {
        "cluster".to_owned()
    } else {
        raw
    };
    if !existing.iter().any(|c| c.id == base) {
        validate_cluster_id(&base)?;
        return Ok(base);
    }
    for suffix in 2..10_000u32 {
        let candidate = format!("{base}-{suffix}");
        if !existing.iter().any(|c| c.id == candidate) {
            validate_cluster_id(&candidate)?;
            return Ok(candidate);
        }
    }
    Err("Não foi possível alocar um identificador único para o cluster.".to_owned())
}

/// Vincula um cluster global (por `id`) ao manifesto do workspace.
/// Retorna `Ok(true)` se adicionado, `Ok(false)` se já estava vinculado.
pub fn attach_cluster(manifest: &mut WorkspaceManifest, cluster_id: &str) -> Result<bool, String> {
    validate_cluster_id(cluster_id)?;
    if manifest.cluster_ids.iter().any(|id| id == cluster_id) {
        return Ok(false);
    }
    manifest.cluster_ids.push(cluster_id.to_owned());
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(true)
}

/// Desvincula um cluster global do manifesto do workspace (sem apagar o cluster global nem arquivos em disco).
pub fn detach_cluster(manifest: &mut WorkspaceManifest, cluster_id: &str) -> bool {
    let before = manifest.cluster_ids.len();
    manifest.cluster_ids.retain(|id| id != cluster_id);
    let removed = manifest.cluster_ids.len() != before;
    if removed {
        manifest.updated_at_epoch_secs = current_epoch_secs();
    }
    removed
}

/// Importa um cluster para o workspace: vincula seu `id` em `cluster_ids` e
/// adiciona ao workspace todas as pastas de projetos válidas pertencentes ao cluster.
/// Rejeita clusters locais pertencentes a outro workspace.
/// Retorna a quantidade de projetos novos adicionados ao workspace.
pub fn import_cluster_into_workspace(
    manifest: &mut WorkspaceManifest,
    cluster: &Cluster,
) -> Result<usize, String> {
    if cluster.is_local() && cluster.local_workspace_id.as_deref() != Some(manifest.id.as_str()) {
        return Err(format!(
            "O cluster local '{}' pertence a outro workspace e não pode ser importado.",
            cluster.name
        ));
    }
    attach_cluster(manifest, &cluster.id)?;
    let mut added = 0;
    for path in &cluster.project_paths {
        if let Ok(true) = add_project(manifest, path) {
            added += 1;
        }
    }
    Ok(added)
}

/// Retorna o conjunto de caminhos normalizados de projetos que já pertencem a OUTROS
/// clusters vinculados ao workspace (excluindo `editing_cluster_id`, quando em edição).
pub fn occupied_project_paths_in_other_clusters(
    clusters: &[Cluster],
    workspace_cluster_ids: &[String],
    editing_cluster_id: Option<&str>,
) -> HashSet<PathBuf> {
    let mut occupied = HashSet::new();
    for cluster in clusters {
        if editing_cluster_id == Some(cluster.id.as_str()) {
            continue;
        }
        if !workspace_cluster_ids.iter().any(|id| id == &cluster.id) {
            continue;
        }
        for path in &cluster.project_paths {
            occupied.insert(normalize_project_ref_path(path));
        }
    }
    occupied
}

/// Retorna `true` se `project_path` já pertence a algum outro cluster vinculado ao workspace
/// (ignorando `editing_cluster_id`), usando comparação segura/case-insensitive no Windows.
pub fn is_project_in_other_cluster(
    clusters: &[Cluster],
    workspace_cluster_ids: &[String],
    editing_cluster_id: Option<&str>,
    project_path: &Path,
) -> bool {
    clusters.iter().any(|cluster| {
        editing_cluster_id != Some(cluster.id.as_str())
            && workspace_cluster_ids.iter().any(|id| id == &cluster.id)
            && cluster.contains_project(project_path)
    })
}

fn strip_paths_from_other_workspace_clusters(
    clusters: &mut [Cluster],
    workspace_cluster_ids: &[String],
    workspace_id: Option<&str>,
    current_cluster_id: Option<&str>,
    paths_to_claim: &[PathBuf],
) {
    if paths_to_claim.is_empty() {
        return;
    }
    for cluster in clusters {
        if current_cluster_id == Some(cluster.id.as_str()) {
            continue;
        }
        let in_workspace = workspace_cluster_ids.iter().any(|id| id == &cluster.id)
            || workspace_id
                .is_some_and(|ws_id| cluster.local_workspace_id.as_deref() == Some(ws_id));
        if !in_workspace {
            continue;
        }
        for path in paths_to_claim {
            cluster.remove_project_path(path);
        }
    }
}
