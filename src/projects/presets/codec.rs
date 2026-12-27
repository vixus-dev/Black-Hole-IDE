use super::{
    MAX_PRESET_FILE_BYTES, MAX_PRESET_MANUAL_DEPS, MAX_PRESET_MODULES,
    PROJECT_PRESET_SCHEMA_VERSION, ProjectPreset, validate_project_preset,
};
use crate::projects::fs_io::{escape_value, path_to_utf8, unescape_value};
use crate::projects::maven_catalog::{MavenCoordinate, MavenScope};
use crate::projects::metadata::MAX_CLASSPATH_ENTRIES;
use crate::projects::model::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectCreationMode, ProjectKind,
};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

/// Serializa [`ProjectPreset`] no formato textual determinístico usado em `.dat` e `.bhpreset`.
pub fn serialize_project_preset(preset: &ProjectPreset) -> Result<String, String> {
    validate_project_preset(preset)?;

    let mut out = String::from("# Black Hole IDE Project Preset\n");
    let _ = writeln!(out, "schema_version={}", preset.schema_version);
    let _ = writeln!(out, "id={}", escape_value(&preset.id));
    let _ = writeln!(out, "name={}", escape_value(preset.name.trim()));
    let _ = writeln!(out, "is_builtin={}", preset.is_builtin);
    let _ = writeln!(out, "kind={}", preset.kind.as_str());
    let _ = writeln!(out, "mode={}", preset.mode.as_str());
    let _ = writeln!(out, "java_version={}", preset.java_version.display_code());

    if let Some(jdk_home) = preset.jdk_home.as_deref() {
        let utf8 = path_to_utf8(jdk_home, "jdk_home")?;
        let _ = writeln!(out, "jdk_home={}", escape_value(utf8));
    }

    let _ = writeln!(out, "create_main={}", preset.create_main);
    if let Some(description) = preset.description.as_deref()
        && !description.trim().is_empty()
    {
        let _ = writeln!(out, "description={}", escape_value(description.trim()));
    }

    let _ = writeln!(out, "use_group={}", preset.use_group);
    if let Some(group_id) = preset.group_id.as_deref() {
        let _ = writeln!(out, "group_id={}", escape_value(group_id));
    }
    if let Some(artifact_version) = preset.artifact_version.as_deref() {
        let _ = writeln!(out, "artifact_version={}", escape_value(artifact_version));
    }

    let _ = writeln!(
        out,
        "selected_modules_count={}",
        preset.selected_modules.len()
    );
    for (index, module_id) in preset.selected_modules.iter().enumerate() {
        let _ = writeln!(out, "selected_module.{index}={}", escape_value(module_id));
    }

    let _ = writeln!(
        out,
        "manual_dependencies_count={}",
        preset.manual_dependencies.len()
    );
    for (index, dep) in preset.manual_dependencies.iter().enumerate() {
        let _ = writeln!(
            out,
            "manual_dependency.{index}.group_id={}",
            escape_value(&dep.group_id)
        );
        let _ = writeln!(
            out,
            "manual_dependency.{index}.artifact_id={}",
            escape_value(&dep.artifact_id)
        );
        if let Some(version) = dep.version.as_deref() {
            let _ = writeln!(
                out,
                "manual_dependency.{index}.version={}",
                escape_value(version)
            );
        }
        let _ = writeln!(
            out,
            "manual_dependency.{index}.scope={}",
            dep.scope.as_str()
        );
        let _ = writeln!(out, "manual_dependency.{index}.optional={}", dep.optional);
        if let Some(desc) = dep.description.as_deref()
            && !desc.trim().is_empty()
        {
            let _ = writeln!(
                out,
                "manual_dependency.{index}.description={}",
                escape_value(desc.trim())
            );
        }
    }

    let _ = writeln!(out, "classpath_count={}", preset.classpath.len());
    for (index, entry) in preset.classpath.iter().enumerate() {
        let utf8 = path_to_utf8(&entry.path, &format!("classpath.{index}.path"))?;
        let _ = writeln!(out, "classpath.{index}.kind={}", entry.kind.as_str());
        let _ = writeln!(out, "classpath.{index}.path={}", escape_value(utf8));
    }

    let _ = writeln!(out, "create_gitignore={}", preset.create_gitignore);
    let _ = writeln!(out, "create_readme={}", preset.create_readme);
    let _ = writeln!(out, "run_git_init={}", preset.run_git_init);
    let _ = writeln!(
        out,
        "generate_maven_wrapper={}",
        preset.generate_maven_wrapper
    );

    if let Some(base_dir) = preset.default_base_dir.as_deref() {
        let utf8 = path_to_utf8(base_dir, "default_base_dir")?;
        let _ = writeln!(out, "default_base_dir={}", escape_value(utf8));
    }
    if let Some(cluster_id) = preset.default_cluster_id.as_deref() {
        let _ = writeln!(out, "default_cluster_id={}", escape_value(cluster_id));
    }
    if let Some(cluster_name) = preset.default_cluster_name.as_deref() {
        let _ = writeln!(
            out,
            "default_cluster_name={}",
            escape_value(cluster_name.trim())
        );
    }

    Ok(out)
}

#[derive(Default)]
struct ManualDependencySlot {
    group_id: Option<String>,
    artifact_id: Option<String>,
    version: Option<String>,
    scope: Option<MavenScope>,
    optional: Option<bool>,
    description: Option<String>,
}

/// Desserializa e valida estritamente o conteúdo textual de um preset (`.dat` ou `.bhpreset`).
pub fn deserialize_project_preset(input: &str) -> Result<ProjectPreset, String> {
    if input.len() as u64 > MAX_PRESET_FILE_BYTES {
        return Err(format!(
            "Conteúdo do preset excede o limite máximo de {MAX_PRESET_FILE_BYTES} bytes."
        ));
    }
    if input.contains('\0') {
        return Err("O arquivo de preset contém byte NUL inválido.".to_owned());
    }

    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut schema_version: Option<u32> = None;
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut is_builtin: Option<bool> = None;
    let mut kind: Option<ProjectKind> = None;
    let mut mode: Option<ProjectCreationMode> = None;
    let mut java_version: Option<JavaVersionSpec> = None;
    let mut jdk_home: Option<PathBuf> = None;
    let mut create_main: Option<bool> = None;
    let mut description: Option<String> = None;
    let mut use_group: Option<bool> = None;
    let mut group_id: Option<String> = None;
    let mut artifact_version: Option<String> = None;
    let mut selected_modules_count: Option<usize> = None;
    let mut selected_modules_map: BTreeMap<usize, String> = BTreeMap::new();
    let mut manual_deps_count: Option<usize> = None;
    let mut manual_deps_map: BTreeMap<usize, ManualDependencySlot> = BTreeMap::new();
    let mut classpath_count: Option<usize> = None;
    let mut classpath_map: BTreeMap<usize, (Option<ClasspathEntryKind>, Option<PathBuf>)> =
        BTreeMap::new();
    let mut create_gitignore: Option<bool> = None;
    let mut create_readme: Option<bool> = None;
    let mut run_git_init: Option<bool> = None;
    let mut generate_maven_wrapper: Option<bool> = None;
    let mut default_base_dir: Option<PathBuf> = None;
    let mut default_cluster_id: Option<String> = None;
    let mut default_cluster_name: Option<String> = None;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida no preset (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };
        if !seen_keys.insert(key.to_owned()) {
            return Err(format!(
                "Chave duplicada no preset (linha {}): '{key}'.",
                line_idx + 1
            ));
        }

        match key {
            "schema_version" => {
                schema_version = Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| format!("schema_version inválido no preset: '{value}'."))?,
                );
            }
            "id" => id = Some(unescape_value(value)?),
            "name" => name = Some(unescape_value(value)?),
            "is_builtin" => is_builtin = Some(parse_bool(key, value)?),
            "kind" => {
                kind = Some(ProjectKind::parse(value).ok_or_else(|| {
                    format!("Tipo de projeto desconhecido no preset: '{value}'.")
                })?);
            }
            "mode" => {
                mode = Some(ProjectCreationMode::parse(value).ok_or_else(|| {
                    format!("Modo de criação desconhecido no preset: '{value}'.")
                })?);
            }
            "java_version" => {
                java_version = Some(JavaVersionSpec::parse_exact_code(value).ok_or_else(|| {
                    format!(
                        "Versão Java inválida ou fora da faixa (1.8 a 26) no preset: '{value}'."
                    )
                })?);
            }
            "jdk_home" => {
                let decoded = unescape_value(value)?;
                if decoded.trim().is_empty() {
                    return Err("Campo 'jdk_home' no preset não pode ser vazio.".to_owned());
                }
                jdk_home = Some(PathBuf::from(decoded));
            }
            "create_main" => create_main = Some(parse_bool(key, value)?),
            "description" => {
                let decoded = unescape_value(value)?;
                if !decoded.trim().is_empty() {
                    description = Some(decoded);
                }
            }
            "use_group" => use_group = Some(parse_bool(key, value)?),
            "group_id" => group_id = Some(unescape_value(value)?),
            "artifact_version" => artifact_version = Some(unescape_value(value)?),
            "selected_modules_count" => {
                let parsed = parse_bounded_count(key, value, MAX_PRESET_MODULES)?;
                selected_modules_count = Some(parsed);
            }
            other if other.starts_with("selected_module.") => {
                let idx = parse_indexed_key(
                    &other["selected_module.".len()..],
                    other,
                    MAX_PRESET_MODULES,
                )?;
                selected_modules_map.insert(idx, unescape_value(value)?);
            }
            "manual_dependencies_count" => {
                let parsed = parse_bounded_count(key, value, MAX_PRESET_MANUAL_DEPS)?;
                manual_deps_count = Some(parsed);
            }
            other if other.starts_with("manual_dependency.") => {
                parse_manual_dependency_key(other, value, &mut manual_deps_map)?;
            }
            "classpath_count" => {
                let parsed = parse_bounded_count(key, value, MAX_CLASSPATH_ENTRIES)?;
                classpath_count = Some(parsed);
            }
            other if other.starts_with("classpath.") => {
                parse_classpath_key(other, value, &mut classpath_map)?;
            }
            "create_gitignore" => create_gitignore = Some(parse_bool(key, value)?),
            "create_readme" => create_readme = Some(parse_bool(key, value)?),
            "run_git_init" => run_git_init = Some(parse_bool(key, value)?),
            "generate_maven_wrapper" => generate_maven_wrapper = Some(parse_bool(key, value)?),
            "default_base_dir" => {
                let decoded = unescape_value(value)?;
                if decoded.trim().is_empty() {
                    return Err("Campo 'default_base_dir' no preset não pode ser vazio.".to_owned());
                }
                default_base_dir = Some(PathBuf::from(decoded));
            }
            "default_cluster_id" => default_cluster_id = Some(unescape_value(value)?),
            "default_cluster_name" => default_cluster_name = Some(unescape_value(value)?),
            _ => {
                return Err(format!(
                    "Chave desconhecida no preset (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente no preset.".to_owned())?;
    if version != PROJECT_PRESET_SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada no preset: {version} (esperado {PROJECT_PRESET_SCHEMA_VERSION})."
        ));
    }

    let resolved_id = id.ok_or_else(|| "Campo obrigatório 'id' ausente no preset.".to_owned())?;
    let resolved_name =
        name.ok_or_else(|| "Campo obrigatório 'name' ausente no preset.".to_owned())?;
    let resolved_kind =
        kind.ok_or_else(|| "Campo obrigatório 'kind' ausente no preset.".to_owned())?;
    let resolved_mode =
        mode.ok_or_else(|| "Campo obrigatório 'mode' ausente no preset.".to_owned())?;
    let resolved_java = java_version
        .ok_or_else(|| "Campo obrigatório 'java_version' ausente no preset.".to_owned())?;

    let selected_modules = assemble_selected_modules(selected_modules_count, selected_modules_map)?;
    let manual_dependencies = assemble_manual_dependencies(manual_deps_count, manual_deps_map)?;
    let classpath = assemble_classpath(classpath_count, classpath_map)?;

    let preset = ProjectPreset {
        schema_version: version,
        id: resolved_id,
        name: resolved_name,
        is_builtin: is_builtin.unwrap_or(false),
        kind: resolved_kind,
        mode: resolved_mode,
        java_version: resolved_java,
        jdk_home,
        create_main: create_main.unwrap_or(true),
        description,
        use_group: use_group.unwrap_or(false),
        group_id,
        artifact_version,
        selected_modules,
        manual_dependencies,
        classpath,
        create_gitignore: create_gitignore
            .unwrap_or(resolved_mode == ProjectCreationMode::Advanced),
        create_readme: create_readme.unwrap_or(resolved_mode == ProjectCreationMode::Advanced),
        run_git_init: run_git_init.unwrap_or(false),
        generate_maven_wrapper: generate_maven_wrapper.unwrap_or(false),
        default_base_dir,
        default_cluster_id,
        default_cluster_name,
    };

    validate_project_preset(&preset)?;
    Ok(preset)
}

fn parse_bool(key: &str, value: &str) -> Result<bool, String> {
    match value.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!(
            "Valor booleano inválido em '{key}': '{value}' (esperado 'true' ou 'false')."
        )),
    }
}

fn parse_bounded_count(key: &str, value: &str, max: usize) -> Result<usize, String> {
    let parsed = value
        .parse::<usize>()
        .map_err(|_| format!("Contador inválido em '{key}': '{value}'."))?;
    if parsed > max {
        return Err(format!(
            "'{key}' excede o limite máximo de {max}: {parsed}."
        ));
    }
    Ok(parsed)
}

fn parse_indexed_key(raw_idx: &str, full_key: &str, max: usize) -> Result<usize, String> {
    let idx = raw_idx
        .parse::<usize>()
        .map_err(|_| format!("Índice inválido em '{full_key}': '{raw_idx}'."))?;
    if idx >= max {
        return Err(format!(
            "Índice em '{full_key}' excede o limite máximo ({max}): {idx}."
        ));
    }
    Ok(idx)
}

fn parse_manual_dependency_key(
    key: &str,
    value: &str,
    entries: &mut BTreeMap<usize, ManualDependencySlot>,
) -> Result<(), String> {
    let rest = &key["manual_dependency.".len()..];
    let Some((index_raw, field)) = rest.split_once('.') else {
        return Err(format!(
            "Chave de dependência malformada no preset: '{key}'."
        ));
    };
    let index = parse_indexed_key(index_raw, key, MAX_PRESET_MANUAL_DEPS)?;
    let slot = entries.entry(index).or_default();
    match field {
        "group_id" => slot.group_id = Some(unescape_value(value)?),
        "artifact_id" => slot.artifact_id = Some(unescape_value(value)?),
        "version" => slot.version = Some(unescape_value(value)?),
        "scope" => {
            slot.scope = Some(
                MavenScope::parse(value)
                    .ok_or_else(|| format!("Escopo Maven inválido em '{key}': '{value}'."))?,
            );
        }
        "optional" => slot.optional = Some(parse_bool(key, value)?),
        "description" => {
            let decoded = unescape_value(value)?;
            if !decoded.trim().is_empty() {
                slot.description = Some(decoded);
            }
        }
        _ => {
            return Err(format!(
                "Subcampo desconhecido de dependência manual no preset: '{key}'."
            ));
        }
    }
    Ok(())
}

fn parse_classpath_key(
    key: &str,
    value: &str,
    entries: &mut BTreeMap<usize, (Option<ClasspathEntryKind>, Option<PathBuf>)>,
) -> Result<(), String> {
    let rest = &key["classpath.".len()..];
    let Some((index_raw, field)) = rest.split_once('.') else {
        return Err(format!("Chave de classpath malformada no preset: '{key}'."));
    };
    let index = parse_indexed_key(index_raw, key, MAX_CLASSPATH_ENTRIES)?;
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
                return Err(format!("Campo '{key}' no preset não pode ser vazio."));
            }
            slot.1 = Some(PathBuf::from(decoded));
        }
        _ => {
            return Err(format!(
                "Subcampo desconhecido de classpath no preset: '{key}'."
            ));
        }
    }
    Ok(())
}

fn assemble_selected_modules(
    count: Option<usize>,
    mut map: BTreeMap<usize, String>,
) -> Result<Vec<String>, String> {
    let expected = count.unwrap_or(map.len());
    if map.len() != expected {
        return Err(format!(
            "Quantidade de módulos inconsistente no preset: esperado {expected}, encontrado {}.",
            map.len()
        ));
    }
    let mut modules = Vec::with_capacity(expected);
    for index in 0..expected {
        let module = map.remove(&index).ok_or_else(|| {
            format!("Índice de módulo ausente no preset: esperado selected_module.{index}.")
        })?;
        modules.push(module);
    }
    Ok(modules)
}

fn assemble_manual_dependencies(
    count: Option<usize>,
    mut map: BTreeMap<usize, ManualDependencySlot>,
) -> Result<Vec<MavenCoordinate>, String> {
    let expected = count.unwrap_or(map.len());
    if map.len() != expected {
        return Err(format!(
            "Quantidade de dependências manuais inconsistente no preset: esperado {expected}, encontrado {}.",
            map.len()
        ));
    }
    let mut deps = Vec::with_capacity(expected);
    for index in 0..expected {
        let slot = map.remove(&index).ok_or_else(|| {
            format!("Índice de dependência ausente no preset: esperado manual_dependency.{index}.")
        })?;
        let group_id = slot.group_id.ok_or_else(|| {
            format!("Campo obrigatório 'manual_dependency.{index}.group_id' ausente no preset.")
        })?;
        let artifact_id = slot.artifact_id.ok_or_else(|| {
            format!("Campo obrigatório 'manual_dependency.{index}.artifact_id' ausente no preset.")
        })?;
        deps.push(
            MavenCoordinate {
                group_id,
                artifact_id,
                version: slot.version,
                scope: slot.scope.unwrap_or_default(),
                optional: slot.optional.unwrap_or(false),
                description: None,
            }
            .with_description(slot.description),
        );
    }
    Ok(deps)
}

fn assemble_classpath(
    count: Option<usize>,
    mut map: BTreeMap<usize, (Option<ClasspathEntryKind>, Option<PathBuf>)>,
) -> Result<Vec<ClasspathEntry>, String> {
    let expected = count.unwrap_or(map.len());
    if map.len() != expected {
        return Err(format!(
            "Quantidade de entradas de classpath inconsistente no preset: esperado {expected}, encontrado {}.",
            map.len()
        ));
    }
    let mut classpath = Vec::with_capacity(expected);
    for index in 0..expected {
        let (kind, path) = map.remove(&index).ok_or_else(|| {
            format!("Índice de classpath ausente no preset: esperado classpath.{index}.")
        })?;
        let kind = kind.ok_or_else(|| {
            format!("Campo obrigatório 'classpath.{index}.kind' ausente no preset.")
        })?;
        let path = path.ok_or_else(|| {
            format!("Campo obrigatório 'classpath.{index}.path' ausente no preset.")
        })?;
        classpath.push(ClasspathEntry::new(kind, path));
    }
    Ok(classpath)
}
