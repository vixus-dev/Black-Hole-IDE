use super::fs_io::{
    atomic_write_bytes, ensure_safe_dir, escape_value, is_link_or_reparse, path_to_utf8,
    unescape_value, validate_existing_project_dir, validate_path_field,
};
use super::model::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, PROJECT_METADATA_SCHEMA_VERSION,
    ProjectKind, ProjectMetadata,
};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Limite máximo de tamanho aceito para `.black-hole/project.dat` (512 KiB).
pub const MAX_PROJECT_METADATA_BYTES: u64 = 512 * 1024;

/// Limite defensivo de entradas de classpath em um único projeto.
pub const MAX_CLASSPATH_ENTRIES: usize = 1024;

/// Limite máximo de bytes UTF-8 para a descrição do projeto.
pub const MAX_DESCRIPTION_LEN: usize = 4096;

/// Retorna o caminho canônico `<projeto>/.black-hole/project.dat`.
pub fn project_metadata_path(project_root: &Path) -> PathBuf {
    project_root.join(".black-hole").join("project.dat")
}

/// Valida invariantes e segurança dos campos de [`ProjectMetadata`].
pub fn validate_project_metadata(metadata: &ProjectMetadata) -> Result<(), String> {
    if metadata.schema_version != PROJECT_METADATA_SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em project.dat: {} (esperado {PROJECT_METADATA_SCHEMA_VERSION}).",
            metadata.schema_version
        ));
    }

    let expected_spec =
        JavaVersionSpec::from_major(metadata.java_version.major).ok_or_else(|| {
            format!(
                "Versão Java fora da faixa suportada (1.8 a 25): {}.",
                metadata.java_version.major
            )
        })?;
    if expected_spec != metadata.java_version {
        return Err(format!(
            "Flag LTS inconsistente para Java {} em project.dat.",
            metadata.java_version.major
        ));
    }

    if let Some(jdk_home) = metadata.jdk_home.as_deref() {
        validate_path_field(jdk_home, "jdk_home", false)?;
    }

    if let Some(description) = metadata.description.as_deref() {
        if description.contains('\0') {
            return Err("A descrição do projeto contém byte NUL inválido.".to_owned());
        }
        if description.len() > MAX_DESCRIPTION_LEN {
            return Err(format!(
                "A descrição do projeto excede o limite de {MAX_DESCRIPTION_LEN} bytes."
            ));
        }
    }

    if metadata.classpath.len() > MAX_CLASSPATH_ENTRIES {
        return Err(format!(
            "O projeto excede o limite máximo de {MAX_CLASSPATH_ENTRIES} entradas de classpath."
        ));
    }

    for (index, entry) in metadata.classpath.iter().enumerate() {
        validate_path_field(&entry.path, &format!("classpath.{index}.path"), true)?;
        if entry.kind == ClasspathEntryKind::CopyToLib {
            validate_strict_relative_project_path(&entry.path, &format!("classpath.{index}.path"))?;
        }
    }

    Ok(())
}

/// Serializa [`ProjectMetadata`] no formato textual `.dat` determinístico (sem `serde`).
pub fn serialize_project_metadata(metadata: &ProjectMetadata) -> Result<String, String> {
    validate_project_metadata(metadata)?;

    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", metadata.schema_version));
    out.push_str(&format!("kind={}\n", metadata.kind.as_str()));
    out.push_str(&format!(
        "java_version={}\n",
        metadata.java_version.display_code()
    ));

    if let Some(jdk_home) = metadata.jdk_home.as_deref() {
        let utf8 = path_to_utf8(jdk_home, "jdk_home")?;
        out.push_str(&format!("jdk_home={}\n", escape_value(utf8)));
    }

    if let Some(description) = metadata.description.as_deref()
        && !description.trim().is_empty()
    {
        out.push_str(&format!("description={}\n", escape_value(description)));
    }

    out.push_str(&format!("classpath_count={}\n", metadata.classpath.len()));
    for (index, entry) in metadata.classpath.iter().enumerate() {
        let utf8 = path_to_utf8(&entry.path, &format!("classpath.{index}.path"))?;
        out.push_str(&format!("classpath.{index}.kind={}\n", entry.kind.as_str()));
        out.push_str(&format!("classpath.{index}.path={}\n", escape_value(utf8)));
    }

    Ok(out)
}

/// Desserializa o conteúdo textual de `.black-hole/project.dat` com validação estrita.
pub fn deserialize_project_metadata(input: &str) -> Result<ProjectMetadata, String> {
    let mut schema_version: Option<u32> = None;
    let mut kind: Option<ProjectKind> = None;
    let mut java_version: Option<JavaVersionSpec> = None;
    let mut jdk_home: Option<PathBuf> = None;
    let mut description: Option<String> = None;
    let mut classpath_count: Option<usize> = None;
    let mut classpath_entries: BTreeMap<usize, (Option<ClasspathEntryKind>, Option<PathBuf>)> =
        BTreeMap::new();

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em project.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };

        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em project.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "kind" => {
                let parsed = ProjectKind::parse(value).ok_or_else(|| {
                    format!("Tipo de projeto desconhecido em project.dat: '{value}'.")
                })?;
                kind = Some(parsed);
            }
            "java_version" => {
                let parsed = JavaVersionSpec::parse_exact_code(value).ok_or_else(|| {
                    format!(
                        "Versão Java inválida ou fora da faixa (1.8 a 25) em project.dat: '{value}'."
                    )
                })?;
                java_version = Some(parsed);
            }
            "jdk_home" => {
                let decoded = unescape_value(value)?;
                if decoded.trim().is_empty() {
                    return Err("Campo 'jdk_home' em project.dat não pode ser vazio.".to_owned());
                }
                jdk_home = Some(PathBuf::from(decoded));
            }
            "description" => {
                let decoded = unescape_value(value)?;
                if !decoded.trim().is_empty() {
                    description = Some(decoded);
                }
            }
            "classpath_count" => {
                let parsed = value
                    .parse::<usize>()
                    .map_err(|_| format!("classpath_count inválido em project.dat: '{value}'."))?;
                if parsed > MAX_CLASSPATH_ENTRIES {
                    return Err(format!(
                        "classpath_count em project.dat excede o limite de {MAX_CLASSPATH_ENTRIES}: {parsed}."
                    ));
                }
                classpath_count = Some(parsed);
            }
            other if other.starts_with("classpath.") => {
                parse_classpath_key(other, value, &mut classpath_entries)?;
            }
            _ => {
                return Err(format!(
                    "Chave desconhecida em project.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em project.dat.".to_owned())?;
    if version != PROJECT_METADATA_SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em project.dat: {version} (esperado {PROJECT_METADATA_SCHEMA_VERSION})."
        ));
    }

    let resolved_kind =
        kind.ok_or_else(|| "Campo obrigatório 'kind' ausente em project.dat.".to_owned())?;
    let resolved_java = java_version
        .ok_or_else(|| "Campo obrigatório 'java_version' ausente em project.dat.".to_owned())?;

    let expected_count = classpath_count.unwrap_or(classpath_entries.len());
    if classpath_entries.len() != expected_count {
        return Err(format!(
            "Quantidade de entradas de classpath inconsistente em project.dat: esperado {expected_count}, encontrado {}.",
            classpath_entries.len()
        ));
    }

    let mut classpath = Vec::with_capacity(expected_count);
    for index in 0..expected_count {
        let Some((entry_kind, entry_path)) = classpath_entries.remove(&index) else {
            return Err(format!(
                "Índice de classpath ausente em project.dat: esperado classpath.{index}."
            ));
        };
        let entry_kind = entry_kind.ok_or_else(|| {
            format!("Campo obrigatório 'classpath.{index}.kind' ausente em project.dat.")
        })?;
        let entry_path = entry_path.ok_or_else(|| {
            format!("Campo obrigatório 'classpath.{index}.path' ausente em project.dat.")
        })?;
        classpath.push(ClasspathEntry::new(entry_kind, entry_path));
    }

    let metadata = ProjectMetadata {
        schema_version: version,
        kind: resolved_kind,
        java_version: resolved_java,
        jdk_home,
        description,
        classpath,
    };
    validate_project_metadata(&metadata)?;
    Ok(metadata)
}

/// Persiste `metadata` de forma atômica em `<projeto>/.black-hole/project.dat`.
pub fn save_project_metadata(
    project_root: &Path,
    metadata: &ProjectMetadata,
) -> Result<PathBuf, String> {
    validate_existing_project_dir(project_root)?;
    let serialized = serialize_project_metadata(metadata)?;

    let hidden_dir = project_root.join(".black-hole");
    ensure_safe_dir(&hidden_dir)?;
    crate::runtime::mark_directory_hidden(&hidden_dir);

    let gitignore = hidden_dir.join(".gitignore");
    if fs::symlink_metadata(&gitignore).is_err() {
        let _ = atomic_write_bytes(&gitignore, b"*\n");
    }

    let destination = hidden_dir.join("project.dat");
    atomic_write_bytes(&destination, serialized.as_bytes())?;
    Ok(destination)
}

/// Lê `<projeto>/.black-hole/project.dat`, retornando `Ok(None)` se ainda não existir.
pub fn load_project_metadata(project_root: &Path) -> Result<Option<ProjectMetadata>, String> {
    let hidden_dir = project_root.join(".black-hole");
    match fs::symlink_metadata(&hidden_dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "Recusando ler diretório oculto que é link simbólico ou ponto de junção em {}.",
                    hidden_dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho {} existe mas não é uma pasta válida.",
                    hidden_dir.display()
                ));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "Não foi possível consultar {}: {error}.",
                hidden_dir.display()
            ));
        }
    }

    let path = project_metadata_path(project_root);
    match fs::symlink_metadata(&path) {
        Ok(_) => load_project_metadata_file(&path).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "Não foi possível consultar {}: {error}.",
            path.display()
        )),
    }
}

/// Lê e valida um arquivo `project.dat` específico.
pub fn load_project_metadata_file(path: &Path) -> Result<ProjectMetadata, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|error| format!("Não foi possível consultar {}: {error}.", path.display()))?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "Recusando ler link simbólico ou ponto de junção em {}.",
            path.display()
        ));
    }
    if !meta.is_file() {
        return Err(format!(
            "O caminho {} não é um arquivo regular de metadados.",
            path.display()
        ));
    }
    if meta.len() > MAX_PROJECT_METADATA_BYTES {
        return Err(format!(
            "O arquivo {} excede o tamanho máximo permitido ({MAX_PROJECT_METADATA_BYTES} bytes).",
            path.display()
        ));
    }
    let content = fs::read_to_string(path).map_err(|error| {
        format!(
            "Não foi possível ler {} como UTF-8 válido: {error}.",
            path.display()
        )
    })?;
    deserialize_project_metadata(&content)
}

fn parse_classpath_key(
    key: &str,
    value: &str,
    entries: &mut BTreeMap<usize, (Option<ClasspathEntryKind>, Option<PathBuf>)>,
) -> Result<(), String> {
    let rest = &key["classpath.".len()..];
    let Some((index_raw, field)) = rest.split_once('.') else {
        return Err(format!(
            "Chave de classpath malformada em project.dat: '{key}'."
        ));
    };
    let index = index_raw
        .parse::<usize>()
        .map_err(|_| format!("Índice de classpath inválido em project.dat: '{index_raw}'."))?;
    if index >= MAX_CLASSPATH_ENTRIES {
        return Err(format!(
            "Índice de classpath excede o limite permitido ({MAX_CLASSPATH_ENTRIES}): {index}."
        ));
    }
    let slot = entries.entry(index).or_insert((None, None));
    match field {
        "kind" => {
            let parsed = ClasspathEntryKind::parse(value).ok_or_else(|| {
                format!("Tipo de entrada de classpath inválido em '{key}': '{value}'.")
            })?;
            slot.0 = Some(parsed);
        }
        "path" => {
            let decoded = unescape_value(value)?;
            if decoded.trim().is_empty() {
                return Err(format!("Campo '{key}' em project.dat não pode ser vazio."));
            }
            slot.1 = Some(PathBuf::from(decoded));
        }
        _ => {
            return Err(format!(
                "Subcampo desconhecido de classpath em project.dat: '{key}'."
            ));
        }
    }
    Ok(())
}

fn validate_strict_relative_project_path(path: &Path, field: &str) -> Result<(), String> {
    if path.is_absolute() || path.has_root() {
        return Err(format!(
            "Entrada CopyToLib em {field} deve ser um caminho estritamente relativo ao projeto: {}.",
            path.display()
        ));
    }
    let mut has_normal_segment = false;
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                return Err(format!(
                    "Entrada CopyToLib em {field} contém prefixo, raiz ou '..' proibidos: {}.",
                    path.display()
                ));
            }
            Component::Normal(_) => has_normal_segment = true,
            Component::CurDir => {}
        }
    }
    if !has_normal_segment {
        return Err(format!(
            "Entrada CopyToLib em {field} precisa apontar para um caminho relativo válido: {}.",
            path.display()
        ));
    }
    Ok(())
}
