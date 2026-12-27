use super::fs_utils::{
    MAX_WORKSPACE_ID_LEN, current_epoch_secs, is_link_or_reparse, normalize_existing_dir,
    same_clean_path, slugify_workspace_id, strip_verbatim_prefix,
};
use super::models::{
    DiscoveredProject, MountedProject, MountedWorkspace, WorkspaceManifest, WorkspaceProjectRef,
};
use crate::documents::{ProjectTreeFilter, read_project_tree_with_options};
use std::fs;
use std::path::{Path, PathBuf};

/// Valida um identificador de projeto dentro de um workspace.
pub fn validate_project_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("O identificador do projeto não pode estar vazio.".to_owned());
    }
    if trimmed != id {
        return Err(format!(
            "O identificador do projeto não pode ter espaços nas extremidades: '{id}'."
        ));
    }
    if id.len() > MAX_WORKSPACE_ID_LEN {
        return Err(format!(
            "O identificador do projeto excede {MAX_WORKSPACE_ID_LEN} bytes."
        ));
    }
    for ch in id.chars() {
        if ch == '\0'
            || ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            return Err(format!(
                "Identificador de projeto contém caractere proibido: '{id}'."
            ));
        }
    }
    Ok(())
}

/// Gera o identificador padrão de um projeto a partir do nome da pasta.
pub fn default_project_id(path: &Path) -> String {
    let raw = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let slug = slugify_workspace_id(&raw);
    if slug == "workspace" {
        "projeto".to_owned()
    } else {
        slug
    }
}

pub(super) fn allocate_unique_project_id(existing: &[WorkspaceProjectRef], path: &Path) -> String {
    let base = default_project_id(path);
    if !existing.iter().any(|p| p.id == base) {
        return base;
    }
    for suffix in 2..10_000u32 {
        let candidate = format!("{base}-{suffix}");
        if !existing.iter().any(|p| p.id == candidate) {
            return candidate;
        }
    }
    format!("{base}-extra")
}

pub(super) fn normalize_project_ref_path(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .map(|p| strip_verbatim_prefix(&p))
        .unwrap_or_else(|_| strip_verbatim_prefix(path))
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
    let project_id = allocate_unique_project_id(&manifest.projects, &canonical);
    manifest.projects.push(WorkspaceProjectRef {
        id: project_id,
        path: canonical,
        label: None,
        jdk_home: None,
    });
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(true)
}

/// Renomeia o rótulo de exibição de um projeto no manifesto do workspace.
/// Passar `None` ou string vazia limpa o rótulo e volta a usar o nome da pasta.
pub fn rename_project(
    manifest: &mut WorkspaceManifest,
    path: &Path,
    new_label: Option<&str>,
) -> Result<(), String> {
    let Some(project) = manifest
        .projects
        .iter_mut()
        .find(|existing| same_clean_path(&existing.path, path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace: {}.",
            path.display()
        ));
    };
    let normalized_label = match new_label.map(str::trim) {
        Some(trimmed) if !trimmed.is_empty() => {
            if trimmed.contains('\0') {
                return Err("O nome do projeto contém caractere NUL inválido.".to_owned());
            }
            Some(trimmed.to_owned())
        }
        _ => None,
    };
    project.label = normalized_label;
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Atualiza o identificador (`id`) e o rótulo de exibição (`label`) de um projeto no manifesto.
pub fn update_project_identity(
    manifest: &mut WorkspaceManifest,
    path: &Path,
    new_id: &str,
    new_label: Option<&str>,
) -> Result<(), String> {
    let trimmed_id = new_id.trim();
    validate_project_id(trimmed_id)?;
    let Some(target_idx) = manifest
        .projects
        .iter()
        .position(|existing| same_clean_path(&existing.path, path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace: {}.",
            path.display()
        ));
    };
    if manifest
        .projects
        .iter()
        .enumerate()
        .any(|(idx, existing)| idx != target_idx && existing.id == trimmed_id)
    {
        return Err(format!(
            "Já existe outro projeto com o identificador '{trimmed_id}' neste workspace."
        ));
    }
    let normalized_label = match new_label.map(str::trim) {
        Some(trimmed) if !trimmed.is_empty() => {
            if trimmed.contains('\0') {
                return Err("O nome do projeto contém caractere NUL inválido.".to_owned());
            }
            Some(trimmed.to_owned())
        }
        _ => None,
    };
    manifest.projects[target_idx].id = trimmed_id.to_owned();
    manifest.projects[target_idx].label = normalized_label;
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Atualiza o caminho de JDK específico (`jdk_home`) associado a um projeto no manifesto.
pub fn set_project_jdk_home(
    manifest: &mut WorkspaceManifest,
    path: &Path,
    jdk_home: Option<PathBuf>,
) -> Result<(), String> {
    let Some(project) = manifest
        .projects
        .iter_mut()
        .find(|existing| same_clean_path(&existing.path, path))
    else {
        return Err(format!(
            "Projeto não encontrado no workspace: {}.",
            path.display()
        ));
    };
    project.jdk_home = jdk_home;
    manifest.updated_at_epoch_secs = current_epoch_secs();
    Ok(())
}

/// Escaneia uma pasta selecionada pelo usuário e retorna os projetos/subpastas encontrados
/// para seleção em checkboxes no Assistente de Novo Workspace e no Editor de Workspace.
pub fn discover_projects_in_folder(dir: &Path) -> Result<Vec<DiscoveredProject>, String> {
    let canonical = normalize_existing_dir(dir)?;
    let entries = fs::read_dir(&canonical).map_err(|error| {
        format!(
            "Não foi possível listar a pasta {}: {error}.",
            canonical.display()
        )
    })?;

    let mut child_dirs: Vec<(PathBuf, String)> = Vec::new();
    let mut has_direct_java = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link_or_reparse(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_file() {
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
            {
                has_direct_java = true;
            }
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        if name.starts_with('.') || is_ignored_discovery_dir(&name) {
            continue;
        }
        let clean = fs::canonicalize(&path)
            .map(|p| strip_verbatim_prefix(&p))
            .unwrap_or(path);
        child_dirs.push((clean, name));
    }

    let root_build_kind = detect_build_marker(&canonical);
    let only_internal_project_dirs = !child_dirs.is_empty()
        && child_dirs.iter().all(|(_, name)| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "src" | "resources" | "lib" | "libs" | "docs" | "test" | "tests"
            )
        });

    if root_build_kind.is_some()
        || child_dirs.is_empty()
        || (only_internal_project_dirs && (has_direct_java || canonical.join("src").is_dir()))
    {
        let root_name = canonical
            .file_name()
            .unwrap_or(canonical.as_os_str())
            .to_string_lossy()
            .into_owned();
        let kind_label = detect_project_kind(&canonical);
        return Ok(vec![DiscoveredProject {
            path: canonical.clone(),
            name: root_name,
            kind_label,
            source_folder: canonical,
        }]);
    }

    child_dirs.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then(a.0.cmp(&b.0))
    });
    let discovered = child_dirs
        .into_iter()
        .map(|(path, name)| {
            let kind_label = detect_project_kind(&path);
            DiscoveredProject {
                path,
                name,
                kind_label,
                source_folder: canonical.clone(),
            }
        })
        .collect();
    Ok(discovered)
}

fn is_ignored_discovery_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "target" | "node_modules" | "build" | "out" | "bin" | "dist" | "__pycache__"
    )
}

fn detect_build_marker(dir: &Path) -> Option<String> {
    if dir.join("pom.xml").is_file() {
        return Some("Maven".to_owned());
    }
    if dir.join("build.gradle").is_file() || dir.join("build.gradle.kts").is_file() {
        return Some("Gradle".to_owned());
    }
    if dir.join("Cargo.toml").is_file() {
        return Some("Rust".to_owned());
    }
    if dir.join("package.json").is_file() {
        return Some("Node".to_owned());
    }
    None
}

fn detect_project_kind(dir: &Path) -> Option<String> {
    if let Some(marker) = detect_build_marker(dir) {
        return Some(marker);
    }
    if dir.join("src").is_dir() {
        return Some("Java".to_owned());
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("java"))
            {
                return Some("Java".to_owned());
            }
        }
    }
    None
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
    mount_workspace_with_filter(manifest, ProjectTreeFilter::default())
}

/// Monta todos os projetos declarados no manifesto aplicando o filtro de visibilidade informado.
pub fn mount_workspace_with_filter(
    manifest: &WorkspaceManifest,
    filter: ProjectTreeFilter,
) -> MountedWorkspace {
    let projects = manifest
        .projects
        .iter()
        .map(
            |reference| match read_project_tree_with_options(&reference.path, filter) {
                Ok(root) => MountedProject::Loaded {
                    reference: reference.clone(),
                    root,
                },
                Err(reason) => MountedProject::Missing {
                    reference: reference.clone(),
                    reason,
                },
            },
        )
        .collect();

    MountedWorkspace {
        workspace_id: manifest.id.clone(),
        workspace_name: manifest.name.clone(),
        projects,
    }
}
