use super::builtins::{builtin_presets, find_builtin_preset, is_builtin_preset_id};
use super::codec::{deserialize_project_preset, serialize_project_preset};
use super::{
    MAX_PRESET_FILE_BYTES, MAX_PRESET_ID_LEN, MAX_PRESET_NAME_LEN, PROJECT_PRESET_SCHEMA_VERSION,
    ProjectPreset, slugify_preset_id, validate_preset_id, validate_preset_name,
};
use crate::projects::fs_io::{
    atomic_write_bytes, ensure_safe_dir, is_link_or_reparse, validate_path_field,
};
use crate::workspace::default_workspace_root;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Armazenamento global de Presets de Projeto em `<root>/presets/<preset-id>.dat`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectPresetStore {
    root: PathBuf,
}

impl ProjectPresetStore {
    /// Cria um store apontando para uma raiz `.blackhole` específica (produção ou testes).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Cria um store apontando para `%LOCALAPPDATA%\.blackhole` (ou equivalente da plataforma).
    pub fn default_global() -> Self {
        Self::new(default_workspace_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn presets_dir(&self) -> PathBuf {
        self.root.join("presets")
    }

    pub fn preset_file_path(&self, id: &str) -> PathBuf {
        self.presets_dir().join(format!("{id}.dat"))
    }

    /// Lista todos os presets disponíveis: nativos de fábrica seguidos pelos presets do usuário.
    pub fn list_presets(&self) -> Result<Vec<ProjectPreset>, String> {
        let mut presets = builtin_presets();
        let mut user_presets = self.load_user_presets()?;
        user_presets.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.to_lowercase().cmp(&b.id.to_lowercase()))
        });
        presets.extend(user_presets);
        Ok(presets)
    }

    /// Carrega um preset específico pelo identificador (nativo ou salvo em `presets/`).
    pub fn load_preset(&self, id: &str) -> Result<ProjectPreset, String> {
        validate_preset_id(id)?;
        if let Some(builtin) = find_builtin_preset(id) {
            return Ok(builtin);
        }

        let dir = self.presets_dir();
        validate_existing_dir_if_present(&dir)?;

        let path = self.preset_file_path(id);
        let mut loaded = read_preset_file(&path)?;
        loaded.is_builtin = false;
        if !loaded.id.eq_ignore_ascii_case(id) {
            return Err(format!(
                "O identificador interno do preset ('{}') diverge do arquivo '{id}.dat'.",
                loaded.id
            ));
        }
        Ok(loaded)
    }

    /// Cria e persiste um novo preset de usuário, alocando um slug único se `preset.id` estiver vazio.
    pub fn create_preset(&self, mut preset: ProjectPreset) -> Result<ProjectPreset, String> {
        if preset.is_builtin {
            return Err(
                "Presets nativos de fábrica são somente leitura e não podem ser criados diretamente."
                    .to_owned(),
            );
        }

        let existing = self.list_presets()?;
        if preset.id.trim().is_empty() {
            preset.id = allocate_unique_preset_id(&preset.name, &existing)?;
        } else {
            validate_preset_id(&preset.id)?;
            if is_builtin_preset_id(&preset.id) {
                return Err(format!(
                    "O identificador '{}' é reservado a um preset nativo de fábrica.",
                    preset.id
                ));
            }
            if has_preset_id(&existing, &preset.id) {
                return Err(format!(
                    "Já existe um preset com o identificador '{}'.",
                    preset.id
                ));
            }
        }

        preset.schema_version = PROJECT_PRESET_SCHEMA_VERSION;
        preset.is_builtin = false;
        normalize_preset_text_fields(&mut preset)?;
        self.save_user_preset(&preset)?;
        Ok(preset)
    }

    /// Atualiza um preset de usuário existente (rejeita presets nativos somente leitura).
    pub fn update_preset(&self, mut preset: ProjectPreset) -> Result<ProjectPreset, String> {
        validate_preset_id(&preset.id)?;
        if preset.is_builtin || is_builtin_preset_id(&preset.id) {
            return Err(
                "Presets nativos de fábrica são somente leitura e não podem ser editados diretamente. Duplique o preset para personalizar."
                    .to_owned(),
            );
        }

        let path = self.preset_file_path(&preset.id);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "Recusando sobrescrever link simbólico ou ponto de junção: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho do preset não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(format!(
                    "Preset '{}' não encontrado para atualização.",
                    preset.id
                ));
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível consultar {}: {error}.",
                    path.display()
                ));
            }
        }

        preset.schema_version = PROJECT_PRESET_SCHEMA_VERSION;
        preset.is_builtin = false;
        normalize_preset_text_fields(&mut preset)?;
        self.save_user_preset(&preset)?;
        Ok(preset)
    }

    /// Duplica um preset existente (nativo ou de usuário) para um novo preset editável.
    pub fn duplicate_preset(
        &self,
        source_id: &str,
        new_name: Option<&str>,
    ) -> Result<ProjectPreset, String> {
        let source = self.load_preset(source_id)?;
        let existing = self.list_presets()?;

        let target_name = match new_name {
            Some(raw) => validate_preset_name(raw)?.to_owned(),
            None => allocate_unique_suffixed_name(&source.name, "Cópia", &existing)?,
        };
        let target_id = allocate_unique_preset_id(&target_name, &existing)?;

        let mut duplicated = source;
        duplicated.schema_version = PROJECT_PRESET_SCHEMA_VERSION;
        duplicated.id = target_id;
        duplicated.name = target_name;
        duplicated.is_builtin = false;

        self.save_user_preset(&duplicated)?;
        Ok(duplicated)
    }

    /// Exclui um preset de usuário (protege presets nativos contra exclusão).
    pub fn delete_preset(&self, id: &str) -> Result<bool, String> {
        validate_preset_id(id)?;
        if is_builtin_preset_id(id) {
            return Err("Presets nativos de fábrica não podem ser excluídos.".to_owned());
        }

        let dir = self.presets_dir();
        if !validate_existing_dir_if_present(&dir)? {
            return Ok(false);
        }

        let path = self.preset_file_path(id);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "Recusando excluir link simbólico ou ponto de junção: {}.",
                        path.display()
                    ));
                }
                if !meta.is_file() {
                    return Err(format!(
                        "O caminho do preset não é um arquivo regular: {}.",
                        path.display()
                    ));
                }
                fs::remove_file(&path).map_err(|error| {
                    format!(
                        "Não foi possível excluir o preset {}: {error}.",
                        path.display()
                    )
                })?;
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!(
                "Não foi possível consultar {}: {error}.",
                path.display()
            )),
        }
    }

    /// Exporta um preset (nativo ou de usuário) pelo ID para um arquivo `.bhpreset`.
    pub fn export_preset(&self, id: &str, dest_path: &Path) -> Result<(), String> {
        let preset = self.load_preset(id)?;
        export_preset_to_file(&preset, dest_path)
    }

    /// Importa um arquivo `.bhpreset`, resolvendo automaticamente colisões de ID e nome.
    pub fn import_preset_from_file(&self, src_path: &Path) -> Result<ProjectPreset, String> {
        let mut imported = parse_bhpreset_file(src_path)?;
        let existing = self.list_presets()?;

        imported.schema_version = PROJECT_PRESET_SCHEMA_VERSION;
        imported.is_builtin = false;

        if is_builtin_preset_id(&imported.id) || has_preset_id(&existing, &imported.id) {
            imported.id = allocate_unique_id_from_base(&imported.id, &existing)?;
        }

        let trimmed_name = validate_preset_name(&imported.name)?.to_owned();
        imported.name = if has_preset_name(&existing, &trimmed_name) {
            allocate_unique_suffixed_name(&trimmed_name, "Importado", &existing)?
        } else {
            trimmed_name
        };

        self.save_user_preset(&imported)?;
        Ok(imported)
    }

    fn save_user_preset(&self, preset: &ProjectPreset) -> Result<(), String> {
        ensure_safe_dir(&self.root)?;
        ensure_safe_dir(&self.presets_dir())?;
        let serialized = serialize_project_preset(preset)?;
        atomic_write_bytes(&self.preset_file_path(&preset.id), serialized.as_bytes())
    }

    fn load_user_presets(&self) -> Result<Vec<ProjectPreset>, String> {
        let dir = self.presets_dir();
        if !validate_existing_dir_if_present(&dir)? {
            return Ok(Vec::new());
        }

        let entries = fs::read_dir(&dir).map_err(|error| {
            format!(
                "Não foi possível listar a pasta de presets {}: {error}.",
                dir.display()
            )
        })?;

        let mut loaded = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("dat") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Ok(mut preset) = read_preset_file(&path) {
                if is_builtin_preset_id(&preset.id) || !stem.eq_ignore_ascii_case(&preset.id) {
                    continue;
                }
                preset.is_builtin = false;
                loaded.push(preset);
            }
        }
        Ok(loaded)
    }
}

/// Exporta um [`ProjectPreset`] para `dest_path` no formato `.bhpreset` com escrita atômica.
pub fn export_preset_to_file(preset: &ProjectPreset, dest_path: &Path) -> Result<(), String> {
    validate_path_field(dest_path, "dest_path", false)?;
    let serialized = serialize_project_preset(preset)?;
    atomic_write_bytes(dest_path, serialized.as_bytes())
}

/// Lê e valida estritamente um arquivo `.bhpreset` sem persistir no store.
pub fn parse_bhpreset_file(src_path: &Path) -> Result<ProjectPreset, String> {
    validate_path_field(src_path, "src_path", false)?;
    read_preset_file(src_path)
}

fn normalize_preset_text_fields(preset: &mut ProjectPreset) -> Result<(), String> {
    preset.name = validate_preset_name(&preset.name)?.to_owned();
    if let Some(desc) = preset.description.take()
        && !desc.trim().is_empty()
    {
        preset.description = Some(desc.trim().to_owned());
    }
    if let Some(cluster_name) = preset.default_cluster_name.take() {
        preset.default_cluster_name =
            Some(super::validate_cluster_name_text(&cluster_name)?.to_owned());
    }
    Ok(())
}

fn read_preset_file(path: &Path) -> Result<ProjectPreset, String> {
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
            "O caminho {} não é um arquivo regular de preset.",
            path.display()
        ));
    }
    if meta.len() == 0 {
        return Err(format!(
            "O arquivo de preset {} está vazio.",
            path.display()
        ));
    }
    if meta.len() > MAX_PRESET_FILE_BYTES {
        return Err(format!(
            "O arquivo de preset {} excede o tamanho máximo permitido ({MAX_PRESET_FILE_BYTES} bytes).",
            path.display()
        ));
    }
    let content = fs::read_to_string(path).map_err(|error| {
        format!(
            "Não foi possível ler {} como UTF-8 válido: {error}.",
            path.display()
        )
    })?;
    deserialize_project_preset(&content)
}

fn validate_existing_dir_if_present(dir: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "O diretório de presets é um link simbólico ou ponto de junção e não será usado: {}.",
                    dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho de presets existe mas não é uma pasta: {}.",
                    dir.display()
                ));
            }
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!(
            "Não foi possível consultar a pasta de presets {}: {error}.",
            dir.display()
        )),
    }
}

fn has_preset_id(existing: &[ProjectPreset], candidate_id: &str) -> bool {
    existing
        .iter()
        .any(|preset| preset.id.eq_ignore_ascii_case(candidate_id))
}

fn has_preset_name(existing: &[ProjectPreset], candidate_name: &str) -> bool {
    let trimmed = candidate_name.trim();
    existing
        .iter()
        .any(|preset| preset.name.trim().eq_ignore_ascii_case(trimmed))
}

fn allocate_unique_preset_id(name: &str, existing: &[ProjectPreset]) -> Result<String, String> {
    let base = slugify_preset_id(name);
    allocate_unique_id_from_base(&base, existing)
}

fn allocate_unique_id_from_base(base: &str, existing: &[ProjectPreset]) -> Result<String, String> {
    if !is_builtin_preset_id(base) && !has_preset_id(existing, base) {
        validate_preset_id(base)?;
        return Ok(base.to_owned());
    }

    for suffix in 2..10_000u32 {
        let suffix_text = format!("-{suffix}");
        let max_prefix = MAX_PRESET_ID_LEN.saturating_sub(suffix_text.len());
        let prefix: String = base.chars().take(max_prefix).collect();
        let trimmed_prefix = prefix.trim_end_matches(['-', '.']);
        let candidate = if trimmed_prefix.is_empty() {
            format!("preset{suffix_text}")
        } else {
            format!("{trimmed_prefix}{suffix_text}")
        };

        if !is_builtin_preset_id(&candidate)
            && !has_preset_id(existing, &candidate)
            && validate_preset_id(&candidate).is_ok()
        {
            return Ok(candidate);
        }
    }

    Err("Não foi possível alocar um identificador único para o preset.".to_owned())
}

fn allocate_unique_suffixed_name(
    base_name: &str,
    tag: &str,
    existing: &[ProjectPreset],
) -> Result<String, String> {
    let trimmed = base_name.trim();
    for index in 1..10_000u32 {
        let suffix = if index == 1 {
            format!(" ({tag})")
        } else {
            format!(" ({tag} {index})")
        };
        let max_base_len = MAX_PRESET_NAME_LEN.saturating_sub(suffix.len());
        let prefix = truncate_utf8_prefix(trimmed, max_base_len).trim_end();
        let candidate = format!("{prefix}{suffix}");
        if !has_preset_name(existing, &candidate) {
            return Ok(candidate);
        }
    }
    Err("Não foi possível alocar um nome único para o preset.".to_owned())
}

fn truncate_utf8_prefix(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = 0;
    for (idx, ch) in text.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    &text[..end]
}
