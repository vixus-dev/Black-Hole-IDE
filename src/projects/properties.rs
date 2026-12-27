use super::fs_io::{
    ScaffoldRollbackGuard, is_link_or_reparse, path_to_utf8, validate_existing_project_dir,
    validate_path_field,
};
use super::java_template::{allocate_lib_destination, normalize_dedup_key};
use super::metadata::{MAX_CLASSPATH_ENTRIES, load_project_metadata, save_project_metadata};
use super::model::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, PROJECT_METADATA_SCHEMA_VERSION,
    ProjectKind, ProjectMetadata,
};
use super::scaffold::normalize_description;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Resultado do carregamento de propriedades de um projeto existente no explorador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedProjectProperties {
    pub kind: ProjectKind,
    pub has_pom_xml: bool,
    pub metadata: ProjectMetadata,
    pub metadata_existed: bool,
}

/// Alterações solicitadas no diálogo de Propriedades do Projeto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectPropertiesUpdate {
    pub kind: ProjectKind,
    pub java_version: JavaVersionSpec,
    pub jdk_home: Option<PathBuf>,
    pub description: Option<String>,
    pub classpath: Vec<ClasspathEntry>,
}

/// Detecta o tipo efetivo do projeto (`Maven` se existir `pom.xml` na raiz; caso contrário,
/// usa o tipo salvo em `project.dat` ou `Java` como padrão).
pub fn detect_project_kind(project_root: &Path, metadata: Option<&ProjectMetadata>) -> ProjectKind {
    if project_root.join("pom.xml").is_file() {
        ProjectKind::Maven
    } else {
        metadata.map_or(ProjectKind::Java, |m| m.kind)
    }
}

/// Carrega metadados atuais e tipo detectado de um projeto existente em disco.
pub fn load_project_properties(project_root: &Path) -> Result<LoadedProjectProperties, String> {
    validate_existing_project_dir(project_root)?;
    let loaded = load_project_metadata(project_root)?;
    let metadata_existed = loaded.is_some();
    let has_pom_xml = project_root.join("pom.xml").is_file();
    let kind = detect_project_kind(project_root, loaded.as_ref());
    let mut metadata =
        loaded.unwrap_or_else(|| ProjectMetadata::new(kind, JavaVersionSpec::JAVA_21));
    metadata.kind = kind;

    Ok(LoadedProjectProperties {
        kind,
        has_pom_xml,
        metadata,
        metadata_existed,
    })
}

/// Persiste alterações em `.black-hole/project.dat`, copia novos JARs `CopyToLib` para `lib/`
/// e remove da pasta `lib/` eventuais JARs gerenciados que foram retirados do classpath.
pub fn apply_project_properties_update(
    project_root: &Path,
    update: &ProjectPropertiesUpdate,
) -> Result<ProjectMetadata, String> {
    validate_existing_project_dir(project_root)?;
    if let Some(jdk_home) = update.jdk_home.as_deref() {
        validate_path_field(jdk_home, "jdk_home", false)?;
    }

    let description = normalize_description(update.description.as_deref())?;
    let previous = load_project_metadata(project_root)?;
    let effective_kind = if project_root.join("pom.xml").is_file() {
        ProjectKind::Maven
    } else {
        update.kind
    };

    let mut rollback = ScaffoldRollbackGuard::default();
    let final_classpath = match effective_kind {
        ProjectKind::Maven => previous
            .as_ref()
            .map(|m| m.classpath.clone())
            .unwrap_or_default(),
        ProjectKind::Java => {
            resolve_and_copy_classpath(project_root, &update.classpath, &mut rollback)?
        }
    };

    let metadata = ProjectMetadata {
        schema_version: PROJECT_METADATA_SCHEMA_VERSION,
        kind: effective_kind,
        java_version: update.java_version,
        jdk_home: update.jdk_home.clone(),
        description,
        classpath: final_classpath,
    };

    save_project_metadata(project_root, &metadata)?;
    rollback.commit();

    if effective_kind == ProjectKind::Java
        && let Some(prev) = previous.as_ref()
    {
        cleanup_removed_managed_lib_jars(project_root, &prev.classpath, &metadata.classpath);
    }

    Ok(metadata)
}

fn resolve_and_copy_classpath(
    project_root: &Path,
    entries: &[ClasspathEntry],
    rollback: &mut ScaffoldRollbackGuard,
) -> Result<Vec<ClasspathEntry>, String> {
    if entries.len() > MAX_CLASSPATH_ENTRIES {
        return Err(format!(
            "O classpath excede o limite máximo de {MAX_CLASSPATH_ENTRIES} entradas."
        ));
    }

    let lib_dir = project_root.join("lib");
    let mut claimed_lib_names = existing_lib_file_names(&lib_dir)?;
    let mut resolved = Vec::with_capacity(entries.len());
    let mut seen_inputs: HashSet<(ClasspathEntryKind, String)> = HashSet::new();

    for (index, entry) in entries.iter().enumerate() {
        let field = format!("classpath.{index}.path");
        validate_path_field(&entry.path, &field, true)?;
        let utf8 = path_to_utf8(&entry.path, &field)?;
        let dedup_key = (entry.kind, normalize_dedup_key(utf8));
        if !seen_inputs.insert(dedup_key) {
            continue;
        }

        match entry.kind {
            ClasspathEntryKind::CopyToLib => {
                if let Some(existing_rel) = existing_project_lib_rel_path(project_root, &entry.path)
                {
                    if let Some(name) = existing_rel.file_name().and_then(|n| n.to_str()) {
                        claimed_lib_names.insert(name.to_ascii_lowercase());
                    }
                    resolved.push(ClasspathEntry::new(
                        ClasspathEntryKind::CopyToLib,
                        existing_rel,
                    ));
                    continue;
                }

                ensure_safe_lib_dir(&lib_dir)?;
                let target_rel = allocate_lib_destination(&entry.path, &mut claimed_lib_names)?;
                let target_abs = project_root.join(&target_rel);
                rollback.copy_new_binary(&entry.path, &target_abs)?;
                resolved.push(ClasspathEntry::new(
                    ClasspathEntryKind::CopyToLib,
                    target_rel,
                ));
            }
            ClasspathEntryKind::Reference | ClasspathEntryKind::WorkspaceLib => {
                resolved.push(entry.clone());
            }
        }
    }

    Ok(resolved)
}

fn ensure_safe_lib_dir(lib_dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(lib_dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "A pasta {} é um link simbólico ou ponto de junção e não pode receber bibliotecas.",
                    lib_dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho {} existe e não é um diretório válido.",
                    lib_dir.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "Não foi possível consultar {}: {err}.",
            lib_dir.display()
        )),
    }
}

fn existing_lib_file_names(lib_dir: &Path) -> Result<HashSet<String>, String> {
    let mut names = HashSet::new();
    match fs::symlink_metadata(lib_dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) || !meta.is_dir() {
                return Err(format!(
                    "A pasta {} não é um diretório seguro para bibliotecas.",
                    lib_dir.display()
                ));
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(names),
        Err(err) => {
            return Err(format!(
                "Não foi possível consultar {}: {err}.",
                lib_dir.display()
            ));
        }
    }
    let entries = fs::read_dir(lib_dir)
        .map_err(|err| format!("Não foi possível listar {}: {err}.", lib_dir.display()))?;
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            names.insert(name.to_ascii_lowercase());
        }
    }
    Ok(names)
}

fn existing_project_lib_rel_path(project_root: &Path, entry_path: &Path) -> Option<PathBuf> {
    if is_strict_lib_jar_rel(entry_path) {
        let candidate = project_root.join(entry_path);
        let meta = fs::symlink_metadata(&candidate).ok()?;
        if meta.is_file() && !is_link_or_reparse(&meta) {
            return Some(entry_path.to_path_buf());
        }
        return None;
    }

    if entry_path.is_absolute() {
        let lib_dir = fs::canonicalize(project_root.join("lib")).ok()?;
        let canon_entry = fs::canonicalize(entry_path).ok()?;
        if let Ok(rel) = canon_entry.strip_prefix(&lib_dir)
            && rel.components().count() == 1
        {
            let file_name = rel.as_os_str();
            let candidate_rel = PathBuf::from("lib").join(file_name);
            let meta = fs::symlink_metadata(&canon_entry).ok()?;
            if meta.is_file() && !is_link_or_reparse(&meta) {
                return Some(candidate_rel);
            }
        }
    }
    None
}

fn is_strict_lib_jar_rel(path: &Path) -> bool {
    if path.is_absolute() || path.has_root() {
        return false;
    }
    let mut comps = path
        .components()
        .filter(|c| !matches!(c, Component::CurDir));
    let Some(Component::Normal(first)) = comps.next() else {
        return false;
    };
    let Some(Component::Normal(file)) = comps.next() else {
        return false;
    };
    if comps.next().is_some() {
        return false;
    }
    first == "lib"
        && Path::new(file)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
}

fn cleanup_removed_managed_lib_jars(
    project_root: &Path,
    previous: &[ClasspathEntry],
    current: &[ClasspathEntry],
) {
    let retained: HashSet<String> = current
        .iter()
        .filter(|e| e.kind == ClasspathEntryKind::CopyToLib)
        .filter_map(|e| e.path.to_str().map(normalize_dedup_key))
        .collect();

    let mut removed_any = false;
    for entry in previous {
        if entry.kind != ClasspathEntryKind::CopyToLib || !is_strict_lib_jar_rel(&entry.path) {
            continue;
        }
        let Some(key) = entry.path.to_str().map(normalize_dedup_key) else {
            continue;
        };
        if retained.contains(&key) {
            continue;
        }
        let target = project_root.join(&entry.path);
        if let Ok(meta) = fs::symlink_metadata(&target)
            && meta.is_file()
            && !is_link_or_reparse(&meta)
            && fs::remove_file(&target).is_ok()
        {
            removed_any = true;
        }
    }

    if removed_any {
        let lib_dir = project_root.join("lib");
        if let Ok(meta) = fs::symlink_metadata(&lib_dir)
            && meta.is_dir()
            && !is_link_or_reparse(&meta)
        {
            let _ = fs::remove_dir(&lib_dir);
        }
    }
}
