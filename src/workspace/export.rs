use super::fs_utils::{
    MAX_ARCHIVE_ENTRIES, StagedFile, atomic_write_bytes, ensure_not_link_or_dir, ensure_safe_dir,
    is_link_or_reparse, is_reserved_windows_name, same_clean_path, strip_verbatim_prefix,
    validate_workspace_id,
};
use super::models::{MountedWorkspace, WorkspaceManifest, WorkspaceProjectRef, WorkspaceStore};
use crate::documents::FileNode;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

impl WorkspaceStore {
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
    /// `workspaces/<id>/exports/<id>.zip` com substituição atômica.
    pub fn export_workspace_zip(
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
                "Não há projetos carregados no workspace para exportar como ZIP.".to_owned(),
            );
        }

        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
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

        let exports_dir = self.workspace_exports_dir(&manifest.id)?;
        ensure_safe_dir(&self.root)?;
        ensure_safe_dir(&self.workspaces_dir())?;
        ensure_safe_dir(&self.workspace_dir(&manifest.id)?)?;
        ensure_safe_dir(&exports_dir)?;

        let zip_path = self.workspace_artifact_zip_path(manifest)?;
        ensure_not_link_or_dir(&zip_path)?;

        let staged = StagedFile::create_empty(&zip_path)?;
        write_zip_file(&staged.path, &entries).map_err(|error| {
            format!(
                "Não foi possível gravar o ZIP do workspace em {}: {error}.",
                zip_path.display()
            )
        })?;
        fs::rename(&staged.path, &zip_path).map_err(|error| {
            format!(
                "Não foi possível publicar o ZIP do workspace em {}: {error}.",
                zip_path.display()
            )
        })?;
        Ok(zip_path)
    }
}

pub(super) fn validate_jar_filename(name: &str) -> Result<(), String> {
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

pub(super) fn has_jar_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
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
pub(super) fn write_zip_file(dest: &Path, entries: &[(String, Vec<u8>)]) -> io::Result<()> {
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

pub(super) fn crc32_ieee(bytes: &[u8]) -> u32 {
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
