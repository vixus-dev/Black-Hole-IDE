//! Local documents and a bounded project tree. This module does not start Java.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_TREE_DEPTH: usize = 32;
pub const MAX_TREE_NODES: usize = 10_000;
const MAX_TREE_ENTRIES: usize = MAX_TREE_NODES * 4;
static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct Document {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub text: String,
    baseline: String,
}

impl Document {
    pub fn sample(id: u64, name: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            id,
            name: name.into(),
            path: None,
            baseline: text.clone(),
            text,
        }
    }

    pub fn open(id: u64, path: impl AsRef<Path>) -> Result<Self, String> {
        let path = fs::canonicalize(path.as_ref())
            .map_err(|error| path_error("Não foi possível localizar", path.as_ref(), error))?;
        let text = read_text(&path)?;
        Ok(Self {
            id,
            name: file_name(&path),
            path: Some(path),
            baseline: text.clone(),
            text,
        })
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.baseline
    }

    /// Saving never refreshes the baseline after a failed write or conflict.
    pub fn save(&mut self) -> Result<(), String> {
        let path = self
            .path
            .as_ref()
            .ok_or_else(|| "Escolha um destino em Salvar como para este documento.".to_owned())?;
        validate_text(&self.text)?;
        self.check_baseline(path)?;
        if !self.is_dirty() {
            return Ok(());
        }
        let permissions = fs::metadata(path)
            .map_err(|error| path_error("Não foi possível consultar", path, error))?
            .permissions();
        if permissions.readonly() {
            return Err(format!(
                "O arquivo é somente leitura: {}. O texto foi preservado.",
                path.display()
            ));
        }
        let temporary = StagedFile::new(path, self.text.as_bytes())?;
        fs::set_permissions(&temporary.path, permissions).map_err(|error| {
            path_error("Não foi possível preparar as permissões de", path, error)
        })?;
        // Recheck after preparing the replacement, without deleting the destination.
        self.check_baseline(path)?;
        fs::rename(&temporary.path, path)
            .map_err(|error| path_error("Não foi possível salvar", path, error))?;
        self.baseline.clone_from(&self.text);
        Ok(())
    }

    /// A new destination must not replace an existing file, even an unopened one.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let requested_path = absolute_path(path.as_ref())?;
        if self
            .path
            .as_ref()
            .is_some_and(|current| same_file_path(current, &requested_path))
        {
            return self.save();
        }
        validate_text(&self.text)?;
        ensure_missing(&requested_path)?;
        let parent = requested_path
            .parent()
            .ok_or_else(|| "O destino precisa ter uma pasta válida.".to_owned())?;
        let parent = fs::canonicalize(parent)
            .map_err(|error| path_error("Não foi possível acessar a pasta", parent, error))?;
        let name = requested_path
            .file_name()
            .ok_or_else(|| "Escolha um nome de arquivo para salvar.".to_owned())?;
        let destination = parent.join(name);
        ensure_missing(&destination)?;
        let temporary = StagedFile::new(&destination, self.text.as_bytes())?;
        // Publication must also refuse a destination created after ensure_missing.
        publish_new(&temporary.path, &destination).map_err(|error| {
            format!(
                "Não foi possível criar {} sem sobrescrever arquivos: {}. O texto foi preservado.",
                destination.display(),
                error
            )
        })?;
        self.name = file_name(&destination);
        self.path = Some(destination);
        self.baseline.clone_from(&self.text);
        Ok(())
    }

    /// Extension for syntax selection; no language-service diagnostics are implied.
    pub fn language(&self) -> &'static str {
        let extension = Path::new(&self.name)
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match extension.as_str() {
            "java" => "java",
            "xml" => "xml",
            "rs" => "rs",
            "md" => "md",
            "json" => "json",
            "toml" => "toml",
            "yaml" | "yml" => "yaml",
            "html" | "htm" => "html",
            "css" => "css",
            "js" => "js",
            "ts" => "ts",
            "py" => "py",
            "c" => "c",
            "h" => "h",
            "cpp" | "cc" | "cxx" => "cpp",
            "sh" => "sh",
            _ => "txt",
        }
    }

    fn check_baseline(&self, path: &Path) -> Result<(), String> {
        if read_text(path)? != self.baseline {
            return Err(format!(
                "O arquivo foi alterado fora da IDE: {}. Nada foi sobrescrito; use Salvar como para preservar sua edição.",
                path.display()
            ));
        }
        Ok(())
    }
}

fn validate_text(text: &str) -> Result<(), String> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(
            "O editor local aceita arquivos de até 2 MiB. O texto foi preservado.".to_owned(),
        );
    }
    if text.contains('\0') {
        return Err(
            "O arquivo contém bytes NUL e não pode ser aberto como texto UTF-8.".to_owned(),
        );
    }
    Ok(())
}

fn read_text(path: &Path) -> Result<String, String> {
    let file =
        File::open(path).map_err(|error| path_error("Não foi possível abrir", path, error))?;
    let metadata = file
        .metadata()
        .map_err(|error| path_error("Não foi possível consultar", path, error))?;
    if !metadata.is_file() {
        return Err(format!(
            "O caminho não é um arquivo de texto: {}.",
            path.display()
        ));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!(
            "O arquivo excede o limite de 2 MiB: {}.",
            path.display()
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| path_error("Não foi possível ler", path, error))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("O arquivo não é texto UTF-8 válido: {}.", path.display()))?;
    validate_text(&text).map_err(|error| format!("{} ({})", error, path.display()))?;
    Ok(text)
}

struct StagedFile {
    path: PathBuf,
}

impl StagedFile {
    fn new(destination: &Path, bytes: &[u8]) -> Result<Self, String> {
        let parent = destination
            .parent()
            .ok_or_else(|| "O arquivo precisa de uma pasta de destino válida.".to_owned())?;
        for _ in 0..16 {
            let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                ".black-hole-save-{}-{sequence}.tmp",
                std::process::id()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    let staged = Self { path };
                    let result = file.write_all(bytes).and_then(|()| file.sync_all());
                    drop(file);
                    result.map_err(|error| {
                        path_error(
                            "Não foi possível preparar o salvamento de",
                            destination,
                            error,
                        )
                    })?;
                    return Ok(staged);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(path_error(
                        "Não foi possível preparar o salvamento de",
                        destination,
                        error,
                    ));
                }
            }
        }
        Err("Não foi possível criar um arquivo temporário exclusivo para salvar.".to_owned())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        // Only this uniquely created staging file is removed, never a destination.
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(windows)]
fn publish_new(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(source: *const u16, destination: *const u16) -> i32;
    }
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if source[..source.len() - 1].contains(&0) || destination[..destination.len() - 1].contains(&0)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "O caminho contém NUL.",
        ));
    }
    // SAFETY: Both buffers are valid NUL-terminated UTF-16 paths, remain alive
    // throughout the synchronous call, and are read only by the system API.
    // MoveFileW fails if the destination exists; no replace flag is available.
    // https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-movefilew
    if unsafe { MoveFileW(source.as_ptr(), destination.as_ptr()) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn publish_new(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::hard_link(source, destination)
}

fn ensure_missing(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!(
            "O destino já existe: {}. Escolha outro nome; nada foi sobrescrito.",
            path.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(path_error(
            "Não foi possível verificar o destino",
            path,
            error,
        )),
    }
}

fn path_error(action: &str, path: &Path, error: std::io::Error) -> String {
    format!("{action} {}: {error}.", path.display())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn absolute_path(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("Não foi possível localizar a pasta atual: {error}."))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    Ok(normalized)
}

/// Pure in-memory normalized path key with zero filesystem syscalls.
/// Strips Windows verbatim prefixes (`\\?\`, `\\?\UNC\`), normalizes separators and trailing
/// slashes, collapses `.`/`..`, and lowercases on Windows.
pub fn normalized_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        let mut s = raw.replace('/', "\\");
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            s = format!(r"\\{stripped}");
        } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
            s = stripped.to_owned();
        }
        let mut normalized = PathBuf::new();
        for component in Path::new(&s).components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    normalized.pop();
                }
                _ => normalized.push(component.as_os_str()),
            }
        }
        let mut out = normalized.to_string_lossy().into_owned();
        while out.len() > 3 && out.ends_with('\\') {
            out.pop();
        }
        out.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        let mut normalized = PathBuf::new();
        for component in Path::new(raw.as_ref()).components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    normalized.pop();
                }
                _ => normalized.push(component.as_os_str()),
            }
        }
        let mut out = normalized.to_string_lossy().into_owned();
        while out.len() > 1 && out.ends_with('/') {
            out.pop();
        }
        out
    }
}

/// Fast zero-syscall comparison for paths that are already absolute/canonicalized in memory.
pub fn same_normalized_path(first: &Path, second: &Path) -> bool {
    if first == second {
        return true;
    }
    normalized_path_key(first) == normalized_path_key(second)
}

/// Fast zero-syscall descendant check operating on pre-normalized path keys.
pub fn normalized_key_is_same_or_descendant(ancestor_key: &str, candidate_key: &str) -> bool {
    if ancestor_key == candidate_key {
        return true;
    }
    #[cfg(windows)]
    const SEP: char = '\\';
    #[cfg(not(windows))]
    const SEP: char = '/';

    if ancestor_key.ends_with(SEP) {
        candidate_key.starts_with(ancestor_key)
    } else {
        candidate_key
            .strip_prefix(ancestor_key)
            .is_some_and(|rest| rest.starts_with(SEP))
    }
}

pub fn same_file_path(first: &Path, second: &Path) -> bool {
    // Fast path: identical syntactic absolute paths never need NTFS/OS syscalls.
    if first.is_absolute() && second.is_absolute() && same_normalized_path(first, second) {
        return true;
    }
    let first =
        fs::canonicalize(first).or_else(|_| absolute_path(first).map_err(std::io::Error::other));
    let second =
        fs::canonicalize(second).or_else(|_| absolute_path(second).map_err(std::io::Error::other));
    match (first, second) {
        (Ok(first), Ok(second)) => {
            #[cfg(windows)]
            {
                first
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&second.to_string_lossy())
            }
            #[cfg(not(windows))]
            {
                first == second
            }
        }
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct FileNode {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub children: Vec<FileNode>,
    /// This node or one of its descendants reached the depth, node or scan limit.
    pub truncated: bool,
}

struct TreeBudget {
    nodes: usize,
    entries: usize,
}

pub fn read_project_tree(root: &Path) -> Result<FileNode, String> {
    let metadata = fs::symlink_metadata(root)
        .map_err(|error| path_error("Não foi possível abrir a pasta", root, error))?;
    if is_link_or_reparse(&metadata) {
        return Err(format!(
            "A pasta é um link ou ponto de junção e não será percorrida: {}.",
            root.display()
        ));
    }
    if !metadata.is_dir() {
        return Err(format!(
            "O caminho não é uma pasta de projeto: {}.",
            root.display()
        ));
    }
    let root = fs::canonicalize(root)
        .map_err(|error| path_error("Não foi possível localizar a pasta", root, error))?;
    build_node(
        root,
        true,
        0,
        &mut TreeBudget {
            nodes: 0,
            entries: 0,
        },
    )
}

fn build_node(
    path: PathBuf,
    is_dir: bool,
    depth: usize,
    budget: &mut TreeBudget,
) -> Result<FileNode, String> {
    budget.nodes += 1;
    let mut node = FileNode {
        name: file_name(&path),
        path,
        is_dir,
        children: Vec::new(),
        truncated: false,
    };
    if !is_dir {
        return Ok(node);
    }
    let entries = fs::read_dir(&node.path)
        .map_err(|error| path_error("Não foi possível ler a pasta", &node.path, error))?;
    let mut candidates = Vec::new();
    for entry in entries {
        if budget.nodes >= MAX_TREE_NODES || budget.entries >= MAX_TREE_ENTRIES {
            node.truncated = true;
            break;
        }
        budget.entries += 1;
        let entry = entry
            .map_err(|error| path_error("Não foi possível listar a pasta", &node.path, error))?;
        if matches!(
            entry.file_name().to_str(),
            Some(".git" | ".tools" | ".black-hole" | "target" | "node_modules")
        ) {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path())
            .map_err(|error| path_error("Não foi possível consultar", &entry.path(), error))?;
        if is_link_or_reparse(&metadata) || (!metadata.is_file() && !metadata.is_dir()) {
            continue;
        }
        if metadata.is_file()
            && entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("class"))
        {
            continue;
        }
        if depth >= MAX_TREE_DEPTH || candidates.len() >= MAX_TREE_NODES - budget.nodes {
            node.truncated = true;
            break;
        }
        candidates.push((entry.path(), metadata.is_dir()));
    }
    candidates.sort_by(|(first, first_dir), (second, second_dir)| {
        second_dir
            .cmp(first_dir)
            .then_with(|| {
                file_name(first)
                    .to_lowercase()
                    .cmp(&file_name(second).to_lowercase())
            })
            .then_with(|| first.cmp(second))
    });
    for (path, is_dir) in candidates {
        if budget.nodes >= MAX_TREE_NODES {
            node.truncated = true;
            break;
        }
        let child = build_node(path, is_dir, depth + 1, budget)?;
        node.truncated |= child.truncated;
        node.children.push(child);
    }
    Ok(node)
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT, including junctions.
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let root = std::env::current_dir()
            .unwrap()
            .join("target/document-tests")
            .join(format!(
                "{}-{}",
                std::process::id(),
                NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn count_nodes(node: &FileNode) -> usize {
        1 + node.children.iter().map(count_nodes).sum::<usize>()
    }

    #[test]
    fn sample_dirty_tracks_content_and_language() {
        let mut document = Document::sample(7, "Main.JAVA", "olá 😀\r\n");
        assert!(!document.is_dirty());
        assert_eq!(document.language(), "java");
        document.text.push('!');
        assert!(document.is_dirty());
        assert!(document.save().is_err());
        document.text.pop();
        assert!(!document.is_dirty());
    }

    #[test]
    fn unicode_save_preserves_line_endings_and_updates_baseline() {
        let root = fixture();
        let path = root.join("Olá.java");
        let original = "// Olá 😀\r\nclass Olá {}\r\n";
        fs::write(&path, original).unwrap();
        let mut document = Document::open(1, &path).unwrap();
        document.save().unwrap();
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
        document.text.push_str("// edição\r\n");
        document.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), document.text);
        assert!(!document.is_dirty());
        assert!(same_file_path(document.path.as_ref().unwrap(), &path));
    }

    #[test]
    fn external_change_is_not_overwritten_and_buffer_stays_dirty() {
        let root = fixture();
        let path = root.join("Main.java");
        fs::write(&path, "original").unwrap();
        let mut document = Document::open(1, &path).unwrap();
        document.text = "edição local".to_owned();
        fs::write(&path, "edição externa").unwrap();
        assert!(document.save().unwrap_err().contains("alterado fora"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "edição externa");
        assert_eq!(document.text, "edição local");
        assert!(document.is_dirty());
    }

    #[test]
    fn readonly_save_preserves_original_and_unsaved_buffer() {
        let root = fixture();
        let path = root.join("readonly.java");
        fs::write(&path, "original").unwrap();
        let mut document = Document::open(1, &path).unwrap();
        document.text = "local edit".to_owned();
        let original_permissions = fs::metadata(&path).unwrap().permissions();
        let mut readonly = original_permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        let result = document.save();
        fs::set_permissions(&path, original_permissions).unwrap();
        assert!(result.unwrap_err().contains("somente leitura"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        assert_eq!(document.text, "local edit");
        assert!(document.is_dirty());
    }

    #[test]
    fn save_as_creates_new_file_and_refuses_existing_destinations() {
        let root = fixture();
        let existing = root.join("exists.txt");
        fs::write(&existing, "externo").unwrap();
        let mut document = Document::sample(1, "Novo.java", "class Novo {}");
        document.text.push_str("\n// edição");
        assert!(document.save_as(&existing).is_err());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "externo");
        assert!(document.path.is_none());
        assert!(document.is_dirty());
        let destination = root.join("Novo.java");
        document.save_as(&destination).unwrap();
        assert_eq!(fs::read_to_string(&destination).unwrap(), document.text);
        assert!(!document.is_dirty());
        document.text.push_str("\n// novamente");
        document.save_as(&destination).unwrap();
        assert_eq!(fs::read_to_string(&destination).unwrap(), document.text);
        assert!(!document.is_dirty());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    }

    #[test]
    fn failed_save_as_keeps_path_baseline_and_buffer() {
        let root = fixture();
        let mut document = Document::sample(1, "Novo.java", "a");
        document.text = "b".to_owned();
        assert!(document.save_as(root.join("missing/Novo.java")).is_err());
        assert_eq!(document.text, "b");
        assert!(document.path.is_none());
        assert!(document.is_dirty());
    }

    #[test]
    fn publishing_new_file_refuses_a_destination_created_during_save() {
        let root = fixture();
        let destination = root.join("raced.txt");
        let stage = StagedFile::new(&destination, b"local").unwrap();
        fs::write(&destination, "external").unwrap();
        assert!(publish_new(&stage.path, &destination).is_err());
        assert_eq!(fs::read_to_string(&destination).unwrap(), "external");
        assert_eq!(fs::read_to_string(&stage.path).unwrap(), "local");
    }

    #[test]
    fn rejects_invalid_utf8_binary_large_and_directory() {
        let root = fixture();
        let invalid = root.join("invalid.bin");
        fs::write(&invalid, [0xff, 0xfe]).unwrap();
        assert!(Document::open(1, &invalid).unwrap_err().contains("UTF-8"));
        fs::write(&invalid, b"binary\0bytes").unwrap();
        assert!(Document::open(1, &invalid).unwrap_err().contains("NUL"));
        let large = root.join("large.txt");
        File::create(&large)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(Document::open(1, &large).unwrap_err().contains("2 MiB"));
        assert!(Document::open(1, &root).is_err());
    }

    #[test]
    fn tree_skips_caches_and_marks_depth_limit() {
        let root = fixture();
        fs::create_dir(root.join("target")).unwrap();
        fs::write(root.join("target/hidden.txt"), "hidden").unwrap();
        fs::write(root.join("pom.xml"), "<project/>").unwrap();
        let mut nested = root.clone();
        for _ in 0..MAX_TREE_DEPTH + 2 {
            nested.push("nested");
            fs::create_dir(&nested).unwrap();
        }
        fs::write(nested.join("too-deep.java"), "class Deep{}").unwrap();
        let tree = read_project_tree(&root).unwrap();
        assert!(tree.truncated);
        assert!(tree.children.iter().all(|child| child.name != "target"));
        assert!(tree.children.iter().any(|child| child.name == "pom.xml"));
        assert!(count_nodes(&tree) <= MAX_TREE_NODES);
        assert!(read_project_tree(&root.join("pom.xml")).is_err());
        assert!(read_project_tree(&root.join("absent")).is_err());
    }

    #[test]
    fn tree_never_exceeds_global_node_limit() {
        let root = fixture();
        for index in 0..MAX_TREE_NODES + 5 {
            File::create(root.join(format!("file-{index:04}.txt"))).unwrap();
        }
        let tree = read_project_tree(&root).unwrap();
        assert_eq!(count_nodes(&tree), MAX_TREE_NODES);
        assert!(tree.truncated);
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "Requer privilégio de criação de symlink; indisponível no executor Windows (erro 1314)."
    )]
    fn tree_does_not_follow_directory_links() {
        let root = fixture();
        let outside = fixture();
        fs::write(outside.join("outside.txt"), "outside").unwrap();
        let link = root.join("linked");
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_dir(&outside, &link);
        #[cfg(unix)]
        let created = std::os::unix::fs::symlink(&outside, &link);
        created.unwrap();
        assert!(read_project_tree(&root).unwrap().children.is_empty());
        assert!(read_project_tree(&link).is_err());
    }

    #[test]
    fn tree_hides_black_hole_cache_and_class_files_case_insensitively() {
        let root = fixture();
        fs::create_dir_all(root.join(".black-hole/build/snapshots")).unwrap();
        fs::write(
            root.join(".black-hole/build/snapshots/Main.class"),
            b"bytecode",
        )
        .unwrap();
        fs::write(root.join("Main.java"), "public class Main {}").unwrap();
        fs::write(root.join("Main.class"), b"bytecode").unwrap();
        fs::write(root.join("Greeter.CLASS"), b"bytecode").unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/Helper.java"), "class Helper {}").unwrap();
        fs::write(root.join("sub/Helper$1.ClAsS"), b"bytecode").unwrap();

        let tree = read_project_tree(&root).unwrap();
        let root_names: Vec<&str> = tree.children.iter().map(|c| c.name.as_str()).collect();
        assert!(!root_names.contains(&".black-hole"));
        assert!(!root_names.contains(&"Main.class"));
        assert!(!root_names.contains(&"Greeter.CLASS"));
        assert!(root_names.contains(&"Main.java"));
        assert!(root_names.contains(&"sub"));

        let sub = tree.children.iter().find(|c| c.name == "sub").unwrap();
        let sub_names: Vec<&str> = sub.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(sub_names, vec!["Helper.java"]);
    }
}
