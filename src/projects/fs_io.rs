use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn validate_existing_project_dir(project_root: &Path) -> Result<(), String> {
    let _ = path_to_utf8(project_root, "project_root")?;
    let meta = fs::symlink_metadata(project_root).map_err(|error| {
        format!(
            "Pasta do projeto inacessível em {}: {error}.",
            project_root.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "A pasta do projeto é um link simbólico ou ponto de junção e não pode receber project.dat: {}.",
            project_root.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "O caminho do projeto não é uma pasta válida: {}.",
            project_root.display()
        ));
    }
    Ok(())
}

pub(super) fn validate_path_field(
    path: &Path,
    field: &str,
    forbid_parent_dir: bool,
) -> Result<(), String> {
    let utf8 = path_to_utf8(path, field)?;
    if utf8.trim().is_empty() {
        return Err(format!("O campo '{field}' não pode estar vazio."));
    }
    if utf8.contains('\r') || utf8.contains('\n') {
        return Err(format!(
            "O campo '{field}' contém quebra de linha inválida."
        ));
    }
    if forbid_parent_dir
        && path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "O campo '{field}' contém sequência de navegação '..' proibida: {utf8}."
        ));
    }
    Ok(())
}

pub(super) fn path_to_utf8<'a>(path: &'a Path, field: &str) -> Result<&'a str, String> {
    let text = path.to_str().ok_or_else(|| {
        format!(
            "O caminho em '{field}' contém caracteres não-UTF-8: {}.",
            path.display()
        )
    })?;
    if text.contains('\0') {
        return Err(format!(
            "O caminho em '{field}' contém byte NUL inválido: {}.",
            path.display()
        ));
    }
    Ok(text)
}

pub(super) fn escape_value(value: &str) -> String {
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

pub(super) fn unescape_value(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(next) = chars.next() else {
            return Err("Sequência de escape incompleta em project.dat.".to_owned());
        };
        match next {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'u' => {
                if chars.next() != Some('{') {
                    return Err(
                        "Sequência de escape Unicode malformada em project.dat (esperado '{')."
                            .to_owned(),
                    );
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
                    return Err("Sequência de escape Unicode incompleta em project.dat.".to_owned());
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
                    "Sequência de escape desconhecida '\\{other}' em project.dat."
                ));
            }
        }
    }
    Ok(out)
}

pub(super) fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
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

pub(super) fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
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
    fn write_all_synced(destination: &Path, bytes: &[u8]) -> Result<Self, String> {
        let parent = destination
            .parent()
            .ok_or_else(|| "O arquivo de destino precisa ter uma pasta pai válida.".to_owned())?;
        ensure_safe_dir(parent)?;

        for _ in 0..32 {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate =
                parent.join(format!(".black-hole-proj-{}-{seq}.tmp", std::process::id()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(mut file) => {
                    let staged = Self { path: candidate };
                    file.write_all(bytes)
                        .and_then(|()| file.sync_all())
                        .map_err(|error| {
                            format!(
                                "Não foi possível gravar dados temporários para {}: {error}.",
                                destination.display()
                            )
                        })?;
                    drop(file);
                    return Ok(staged);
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
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(super) fn atomic_write_bytes(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_not_link_or_dir(destination)?;
    let staged = StagedFile::write_all_synced(destination, bytes)?;
    fs::rename(&staged.path, destination).map_err(|error| {
        format!(
            "Não foi possível gravar {} de forma atômica: {error}.",
            destination.display()
        )
    })
}

pub(super) fn validate_empty_or_new_project_root(project_root: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(project_root) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "A pasta destino é um link simbólico ou ponto de junção e não pode ser usada: {}.",
                    project_root.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho destino já existe como arquivo: {}.",
                    project_root.display()
                ));
            }
            let mut entries = fs::read_dir(project_root).map_err(|error| {
                format!(
                    "Não foi possível listar a pasta destino {}: {error}.",
                    project_root.display()
                )
            })?;
            if entries.next().is_some() {
                return Err(format!(
                    "A pasta destino já existe e não está vazia: {}.",
                    project_root.display()
                ));
            }
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            validate_nearest_existing_ancestor(project_root)?;
            Ok(false)
        }
        Err(error) => Err(format!(
            "Não foi possível consultar a pasta destino {}: {error}.",
            project_root.display()
        )),
    }
}

fn validate_nearest_existing_ancestor(path: &Path) -> Result<(), String> {
    let mut cursor = path.parent();
    while let Some(ancestor) = cursor {
        if ancestor.as_os_str().is_empty() {
            break;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "A pasta pai é um link simbólico ou ponto de junção proibido: {}.",
                        ancestor.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "Um ancestral da pasta destino existe mas não é diretório: {}.",
                        ancestor.display()
                    ));
                }
                return Ok(());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                cursor = ancestor.parent();
            }
            Err(error) => {
                return Err(format!(
                    "Não foi possível consultar a pasta pai {}: {error}.",
                    ancestor.display()
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_regular_source_file(source: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(source).map_err(|error| {
        format!(
            "Arquivo de origem para cópia no classpath não encontrado ou inacessível ({}): {error}.",
            source.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "Recusando copiar link simbólico ou ponto de junção para o classpath: {}.",
            source.display()
        ));
    }
    if !meta.is_file() {
        return Err(format!(
            "A origem selecionada para cópia em lib/ não é um arquivo regular: {}.",
            source.display()
        ));
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct ScaffoldRollbackGuard {
    created_files: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
    committed: bool,
}

impl ScaffoldRollbackGuard {
    pub(super) fn commit(&mut self) {
        self.committed = true;
    }

    pub(super) fn rollback(&mut self) {
        if self.committed {
            return;
        }
        for file in self.created_files.drain(..).rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.created_dirs.drain(..).rev() {
            let _ = fs::remove_dir(dir);
        }
        self.committed = true;
    }

    pub(super) fn create_dir_chain(&mut self, dir: &Path) -> Result<(), String> {
        let mut missing = Vec::new();
        let mut cursor = Some(dir);
        while let Some(path) = cursor {
            if path.as_os_str().is_empty() {
                break;
            }
            match fs::symlink_metadata(path) {
                Ok(meta) => {
                    if is_link_or_reparse(&meta) {
                        return Err(format!(
                            "Diretório é link simbólico ou ponto de junção proibido: {}.",
                            path.display()
                        ));
                    }
                    if !meta.is_dir() {
                        return Err(format!(
                            "O caminho existe mas não é uma pasta válida: {}.",
                            path.display()
                        ));
                    }
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    missing.push(path.to_path_buf());
                    cursor = path.parent();
                }
                Err(error) => {
                    return Err(format!(
                        "Não foi possível consultar o diretório {}: {error}.",
                        path.display()
                    ));
                }
            }
        }

        for subdir in missing.into_iter().rev() {
            fs::create_dir(&subdir).map_err(|error| {
                format!(
                    "Não foi possível criar o diretório {}: {error}.",
                    subdir.display()
                )
            })?;
            self.created_dirs.push(subdir);
        }
        Ok(())
    }

    pub(super) fn write_new_file(
        &mut self,
        destination: &Path,
        bytes: &[u8],
    ) -> Result<(), String> {
        if let Some(parent) = destination.parent() {
            self.create_dir_chain(parent)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(|error| {
                format!(
                    "Não foi possível criar arquivo {}: {error}.",
                    destination.display()
                )
            })?;
        self.created_files.push(destination.to_path_buf());
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| {
                format!(
                    "Não foi possível gravar arquivo {}: {error}.",
                    destination.display()
                )
            })
    }

    pub(super) fn copy_new_binary(
        &mut self,
        source: &Path,
        destination: &Path,
    ) -> Result<(), String> {
        validate_regular_source_file(source)?;
        if let Some(parent) = destination.parent() {
            self.create_dir_chain(parent)?;
        }
        let mut src_file = File::open(source).map_err(|error| {
            format!(
                "Não foi possível abrir o arquivo de origem {}: {error}.",
                source.display()
            )
        })?;
        let mut dst_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(|error| {
                format!(
                    "Não foi possível criar arquivo de destino {}: {error}.",
                    destination.display()
                )
            })?;
        self.created_files.push(destination.to_path_buf());
        io::copy(&mut src_file, &mut dst_file).map_err(|error| {
            format!(
                "Não foi possível copiar {} para {}: {error}.",
                source.display(),
                destination.display()
            )
        })?;
        dst_file.sync_all().map_err(|error| {
            format!(
                "Não foi possível sincronizar {} em disco: {error}.",
                destination.display()
            )
        })
    }
}

impl Drop for ScaffoldRollbackGuard {
    fn drop(&mut self) {
        self.rollback();
    }
}

/// Canonicaliza a raiz de um projeto recém-criado removendo o prefixo verbatim do Windows.
pub fn canonicalize_project_root(project_root: &Path) -> PathBuf {
    fs::canonicalize(project_root)
        .map(|p| crate::runtime::jvm_safe_path(&p))
        .unwrap_or_else(|_| project_root.to_path_buf())
}

/// Retorna a pasta-base padrão sugerida para criação de novos projetos Java/Maven.
pub fn default_projects_base_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let trimmed = profile.to_string_lossy().trim().to_owned();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("BlackHoleProjects");
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let trimmed = home.to_string_lossy().trim().to_owned();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("BlackHoleProjects");
            }
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("BlackHoleProjects")
}
