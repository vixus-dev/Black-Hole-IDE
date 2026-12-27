//! Local documents (text in any common encoding, images, and binary media) and a bounded project tree.
//! This module does not start Java.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_TREE_DEPTH: usize = 32;
pub const MAX_TREE_NODES: usize = 10_000;
const MAX_TREE_ENTRIES: usize = MAX_TREE_NODES * 4;
static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

/// Mapping of Windows-1252 bytes 0x80..=0x9F to Unicode code points.
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextEncoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl TextEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DocumentKind {
    #[default]
    Text,
    Image {
        format: String,
        width: u32,
        height: u32,
        file_size: u64,
    },
    Binary {
        extension: String,
        file_size: u64,
    },
}

#[derive(Clone, Debug)]
pub struct Document {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub text: String,
    pub encoding: TextEncoding,
    pub kind: DocumentKind,
    pub revision: u64,
    baseline: String,
}

impl Document {
    pub fn sample(id: u64, name: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            id,
            name: name.into(),
            path: None,
            encoding: TextEncoding::Utf8,
            kind: DocumentKind::Text,
            revision: 1,
            baseline: text.clone(),
            text,
        }
    }

    pub fn open(id: u64, path: impl AsRef<Path>) -> Result<Self, String> {
        let path = fs::canonicalize(path.as_ref())
            .map_err(|error| path_error("Não foi possível localizar", path.as_ref(), error))?;
        let metadata = fs::metadata(&path)
            .map_err(|error| path_error("Não foi possível consultar", &path, error))?;
        if !metadata.is_file() {
            return Err(format!(
                "O caminho não é um arquivo: {}.",
                clean_display_path(&path)
            ));
        }
        let name = file_name(&path);
        let file_size = metadata.len();

        if is_image_extension(&path) {
            let format = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_uppercase())
                .unwrap_or_else(|| "IMG".to_owned());
            // Dimensions are resolved asynchronously in the media viewer to avoid blocking the UI thread.
            return Ok(Self {
                id,
                name,
                path: Some(path),
                text: String::new(),
                encoding: TextEncoding::Utf8,
                kind: DocumentKind::Image {
                    format,
                    width: 0,
                    height: 0,
                    file_size,
                },
                revision: 1,
                baseline: String::new(),
            });
        }

        if is_known_binary_extension(&path) {
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_uppercase())
                .unwrap_or_else(|| "BIN".to_owned());
            return Ok(Self {
                id,
                name,
                path: Some(path),
                text: String::new(),
                encoding: TextEncoding::Utf8,
                kind: DocumentKind::Binary {
                    extension,
                    file_size,
                },
                revision: 1,
                baseline: String::new(),
            });
        }

        if file_size > MAX_FILE_BYTES {
            return Err(format!(
                "O arquivo excede o limite de 2 MiB: {}.",
                clean_display_path(&path)
            ));
        }

        match read_text(&path)? {
            Some((text, encoding)) => Ok(Self {
                id,
                name,
                path: Some(path),
                encoding,
                kind: DocumentKind::Text,
                revision: 1,
                baseline: text.clone(),
                text,
            }),
            None => {
                let extension = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_else(|| "BIN".to_owned());
                Ok(Self {
                    id,
                    name,
                    path: Some(path),
                    text: String::new(),
                    encoding: TextEncoding::Utf8,
                    kind: DocumentKind::Binary {
                        extension,
                        file_size,
                    },
                    revision: 1,
                    baseline: String::new(),
                })
            }
        }
    }

    pub fn is_text(&self) -> bool {
        matches!(self.kind, DocumentKind::Text)
    }

    pub fn is_image(&self) -> bool {
        matches!(self.kind, DocumentKind::Image { .. })
    }

    pub fn is_binary(&self) -> bool {
        matches!(self.kind, DocumentKind::Binary { .. })
    }

    pub fn is_markdown(&self) -> bool {
        self.is_text() && self.language() == "md"
    }

    pub fn encoding_label(&self) -> &'static str {
        self.encoding.label()
    }

    pub fn is_dirty(&self) -> bool {
        self.is_text() && self.text != self.baseline
    }

    pub fn bump_revision(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    /// Replaces a UTF-8 byte range in `self.text` and increments `self.revision`.
    pub fn replace_text_range(&mut self, range: std::ops::Range<usize>, replacement: &str) -> u64 {
        debug_assert!(range.start <= range.end);
        debug_assert!(self.text.is_char_boundary(range.start));
        debug_assert!(self.text.is_char_boundary(range.end));
        self.text.replace_range(range, replacement);
        self.bump_revision()
    }

    /// Saving never refreshes the baseline after a failed write or conflict.
    pub fn save(&mut self) -> Result<(), String> {
        if !self.is_text() {
            return Err("Arquivos de mídia ou binários são somente leitura.".to_owned());
        }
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
                clean_display_path(path)
            ));
        }
        let bytes = encode_text(&self.text, self.encoding);
        let temporary = StagedFile::new(path, &bytes)?;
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
        if !self.is_text() {
            return Err("Arquivos de mídia ou binários são somente leitura.".to_owned());
        }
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
        let bytes = encode_text(&self.text, self.encoding);
        let temporary = StagedFile::new(&destination, &bytes)?;
        // Publication must also refuse a destination created after ensure_missing.
        publish_new(&temporary.path, &destination).map_err(|error| {
            format!(
                "Não foi possível criar {} sem sobrescrever arquivos: {}. O texto foi preservado.",
                clean_display_path(&destination),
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
        if self.is_image() {
            return "img";
        }
        if self.is_binary() {
            return "bin";
        }
        let extension = Path::new(&self.name)
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match extension.as_str() {
            "java" => "java",
            "xml" | "svg" => "xml",
            "rs" => "rs",
            "md" | "markdown" => "md",
            "json" => "json",
            "toml" => "toml",
            "yaml" | "yml" => "yaml",
            "html" | "htm" => "html",
            "css" => "css",
            "js" | "jsx" => "js",
            "ts" | "tsx" => "ts",
            "py" => "py",
            "c" => "c",
            "h" => "h",
            "cpp" | "cc" | "cxx" | "hpp" => "cpp",
            "sh" => "sh",
            _ => "txt",
        }
    }

    fn check_baseline(&self, path: &Path) -> Result<(), String> {
        let Some((disk_text, _)) = read_text(path)? else {
            return Err(format!(
                "O arquivo foi substituído por um binário fora da IDE: {}. Nada foi sobrescrito.",
                clean_display_path(path)
            ));
        };
        if disk_text != self.baseline {
            return Err(format!(
                "O arquivo foi alterado fora da IDE: {}. Nada foi sobrescrito; use Salvar como para preservar sua edição.",
                clean_display_path(path)
            ));
        }
        Ok(())
    }
}

pub fn is_image_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff"
    )
}

const KNOWN_BINARY_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "ogg", "flac", "m4a", "aac", "wma", "mp4", "mkv", "avi", "mov", "webm", "wmv",
    "pdf", "zip", "jar", "7z", "rar", "tar", "gz", "exe", "dll", "so", "dylib", "class", "ttf",
    "otf", "woff", "woff2", "bin", "dat",
];

pub fn is_known_binary_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    KNOWN_BINARY_EXTENSIONS.contains(&ext.as_str())
}

/// Decodes raw bytes as text in UTF-8 (with or without BOM), UTF-16 LE/BE (with BOM),
/// or Windows-1252 fallback. Returns `Err(())` only for binary data containing NUL bytes.
pub fn decode_text_bytes(bytes: &[u8]) -> Result<(String, TextEncoding), ()> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if rest.contains(&0) {
            return Err(());
        }
        return match std::str::from_utf8(rest) {
            Ok(text) => Ok((text.to_owned(), TextEncoding::Utf8Bom)),
            Err(_) => Ok((decode_windows_1252(rest), TextEncoding::Windows1252)),
        };
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE])
        && rest.len().is_multiple_of(2)
    {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        if units.contains(&0) {
            return Err(());
        }
        return Ok((String::from_utf16_lossy(&units), TextEncoding::Utf16Le));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF])
        && rest.len().is_multiple_of(2)
    {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        if units.contains(&0) {
            return Err(());
        }
        return Ok((String::from_utf16_lossy(&units), TextEncoding::Utf16Be));
    }
    if bytes.contains(&0) {
        return Err(());
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok((text.to_owned(), TextEncoding::Utf8)),
        Err(_) => Ok((decode_windows_1252(bytes), TextEncoding::Windows1252)),
    }
}

fn decode_windows_1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if (0x80..=0x9F).contains(&b) {
            out.push(CP1252_HIGH[(b - 0x80) as usize]);
        } else {
            out.push(b as char);
        }
    }
    out
}

pub fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(3 + text.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            out
        }
        TextEncoding::Utf16Le => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        TextEncoding::Utf16Be => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        TextEncoding::Windows1252 => {
            let mut out = Vec::with_capacity(text.len());
            for ch in text.chars() {
                let code = ch as u32;
                if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
                    out.push(code as u8);
                } else if let Some(idx) = CP1252_HIGH.iter().position(|&c| c == ch) {
                    out.push(0x80 + idx as u8);
                } else {
                    out.push(b'?');
                }
            }
            out
        }
    }
}

fn validate_text(text: &str) -> Result<(), String> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(
            "O editor local aceita arquivos de até 2 MiB. O texto foi preservado.".to_owned(),
        );
    }
    if text.contains('\0') {
        return Err("O arquivo contém bytes NUL e não pode ser salvo como texto.".to_owned());
    }
    Ok(())
}

/// Returns `Ok(None)` when the file contains binary NUL bytes so callers can open it as binary.
fn read_text(path: &Path) -> Result<Option<(String, TextEncoding)>, String> {
    let file =
        File::open(path).map_err(|error| path_error("Não foi possível abrir", path, error))?;
    let metadata = file
        .metadata()
        .map_err(|error| path_error("Não foi possível consultar", path, error))?;
    if !metadata.is_file() {
        return Err(format!(
            "O caminho não é um arquivo de texto: {}.",
            clean_display_path(path)
        ));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!(
            "O arquivo excede o limite de 2 MiB: {}.",
            clean_display_path(path)
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| path_error("Não foi possível ler", path, error))?;
    let Ok((text, encoding)) = decode_text_bytes(&bytes) else {
        return Ok(None);
    };
    validate_text(&text).map_err(|error| format!("{} ({})", error, clean_display_path(path)))?;
    Ok(Some((text, encoding)))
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
            clean_display_path(path)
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
    format!("{action} {}: {error}.", clean_display_path(path))
}

/// Strips Windows verbatim prefixes (`\\?\`, `\\?\UNC\`) for human-readable display.
pub fn clean_display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{stripped}");
        }
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return stripped.to_owned();
        }
    }
    raw.into_owned()
}

/// Strips Windows verbatim prefixes (`\\?\`, `\\?\UNC\`) from a raw string.
pub fn strip_verbatim_str(raw: &str) -> String {
    #[cfg(windows)]
    {
        raw.replace(r"\\?\UNC\", r"\\").replace(r"\\?\", "")
    }
    #[cfg(not(windows))]
    {
        raw.to_owned()
    }
}

/// Formats `path` relative to a project root prefixed with `root_name`
/// (e.g. `RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png`).
pub fn format_relative_under_root(root: &Path, root_name: &str, path: &Path) -> String {
    let root_clean = clean_display_path(root);
    let path_clean = clean_display_path(path);
    #[cfg(windows)]
    const SEP: char = '\\';
    #[cfg(not(windows))]
    const SEP: char = '/';

    let root_trimmed = root_clean.trim_end_matches(SEP);
    let path_trimmed = path_clean.trim_end_matches(SEP);

    let matches_exact = if cfg!(windows) {
        path_trimmed.eq_ignore_ascii_case(root_trimmed)
    } else {
        path_trimmed == root_trimmed
    };
    if matches_exact {
        return root_name.to_owned();
    }

    let root_key = normalized_path_key(Path::new(root_trimmed));
    let path_key = normalized_path_key(Path::new(path_trimmed));
    if normalized_key_is_same_or_descendant(&root_key, &path_key) {
        let root_char_len = root_trimmed.len();
        if path_trimmed.len() > root_char_len {
            let suffix = &path_trimmed[root_char_len..];
            let rel = suffix.trim_start_matches(['\\', '/']);
            if !rel.is_empty() {
                return format!("{root_name}{SEP}{rel}");
            }
        }
    }
    path_clean
}

/// Formats `path` as `<project_name>\<relative>` when it belongs to any loaded project,
/// falling back to `clean_display_path(path)` otherwise.
pub fn format_project_display_path(path: &Path, projects: &[FileNode]) -> String {
    let path_key = normalized_path_key(path);
    let best = projects
        .iter()
        .filter(|p| p.is_dir)
        .filter_map(|p| {
            let root_key = normalized_path_key(&p.path);
            normalized_key_is_same_or_descendant(&root_key, &path_key)
                .then_some((root_key.len(), p))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, p)| p);
    if let Some(proj) = best {
        format_relative_under_root(&proj.path, &proj.name, path)
    } else {
        clean_display_path(path)
    }
}

/// Cleans verbatim prefixes and shortens absolute loaded-project paths inside user-facing text.
pub fn sanitize_message_paths(message: &str, projects: &[FileNode]) -> String {
    let mut out = strip_verbatim_str(message);
    let mut roots: Vec<(String, &str)> = projects
        .iter()
        .filter(|p| p.is_dir)
        .map(|p| {
            let clean = clean_display_path(&p.path);
            (
                clean.trim_end_matches(['\\', '/']).to_owned(),
                p.name.as_str(),
            )
        })
        .filter(|(r, _)| !r.is_empty())
        .collect();
    roots.sort_by_key(|(a, _)| std::cmp::Reverse(a.len()));
    for (root, name) in roots {
        out = replace_path_prefix_ci(&out, &root, name);
    }
    out
}

fn replace_path_prefix_ci(text: &str, root: &str, replacement: &str) -> String {
    let root_with_sep = format!("{root}\\");
    let lower_text = text.to_ascii_lowercase();
    let lower_target = root_with_sep.to_ascii_lowercase();
    if !lower_text.contains(&lower_target) {
        return text.to_owned();
    }
    let mut result = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(rel_idx) = lower_text[cursor..].find(&lower_target) {
        let start = cursor + rel_idx;
        let end = start + root_with_sep.len();
        result.push_str(&text[cursor..start]);
        result.push_str(replacement);
        result.push('\\');
        cursor = end;
    }
    result.push_str(&text[cursor..]);
    result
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

/// Opções de filtragem aplicadas na montagem da árvore de arquivos do projeto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectTreeFilter {
    pub hide_class_files: bool,
    pub hide_black_hole_dir: bool,
    pub hide_build_and_ide_dirs: bool,
}

impl Default for ProjectTreeFilter {
    fn default() -> Self {
        Self {
            hide_class_files: true,
            hide_black_hole_dir: true,
            hide_build_and_ide_dirs: true,
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn read_project_tree(root: &Path) -> Result<FileNode, String> {
    read_project_tree_with_options(root, ProjectTreeFilter::default())
}

pub fn read_project_tree_with_options(
    root: &Path,
    filter: ProjectTreeFilter,
) -> Result<FileNode, String> {
    match read_project_tree_with_options_cancellable(root, filter, None)? {
        Some(node) => Ok(node),
        None => Err(format!(
            "Leitura da pasta cancelada antes de concluir: {}.",
            clean_display_path(root)
        )),
    }
}

/// Lê a árvore de arquivos do projeto permitindo cancelamento cooperativo em varreduras assíncronas.
/// Retorna `Ok(None)` quando `is_cancelled` sinalizar cancelamento.
pub fn read_project_tree_with_options_cancellable(
    root: &Path,
    filter: ProjectTreeFilter,
    is_cancelled: Option<&dyn Fn() -> bool>,
) -> Result<Option<FileNode>, String> {
    if is_cancelled.is_some_and(|check| check()) {
        return Ok(None);
    }
    let metadata = fs::symlink_metadata(root)
        .map_err(|error| path_error("Não foi possível abrir a pasta", root, error))?;
    if is_link_or_reparse(&metadata) {
        return Err(format!(
            "A pasta é um link ou ponto de junção e não será percorrida: {}.",
            clean_display_path(root)
        ));
    }
    if !metadata.is_dir() {
        return Err(format!(
            "O caminho não é uma pasta de projeto: {}.",
            clean_display_path(root)
        ));
    }
    let root = fs::canonicalize(root)
        .map_err(|error| path_error("Não foi possível localizar a pasta", root, error))?;
    let root_is_src = file_name(&root).eq_ignore_ascii_case("src");
    build_node(
        root,
        true,
        0,
        root_is_src,
        filter,
        &mut TreeBudget {
            nodes: 0,
            entries: 0,
        },
        is_cancelled,
    )
}

fn is_always_ignored_dir_name(name: &str) -> bool {
    matches!(name, ".git" | ".tools" | "target" | "node_modules")
}

fn is_ide_metadata_dir_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(".gradle") || name.eq_ignore_ascii_case(".idea")
}

fn is_build_output_dir_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("build")
        || name.eq_ignore_ascii_case("out")
        || name.eq_ignore_ascii_case("dist")
}

fn build_node(
    path: PathBuf,
    is_dir: bool,
    depth: usize,
    under_src: bool,
    filter: ProjectTreeFilter,
    budget: &mut TreeBudget,
    is_cancelled: Option<&dyn Fn() -> bool>,
) -> Result<Option<FileNode>, String> {
    if is_cancelled.is_some_and(|check| check()) {
        return Ok(None);
    }
    budget.nodes += 1;
    let mut node = FileNode {
        name: file_name(&path),
        path,
        is_dir,
        children: Vec::new(),
        truncated: false,
    };
    if !is_dir {
        return Ok(Some(node));
    }
    let entries = fs::read_dir(&node.path)
        .map_err(|error| path_error("Não foi possível ler a pasta", &node.path, error))?;
    let mut candidates = Vec::new();
    for entry in entries {
        if budget.entries & 63 == 0 && is_cancelled.is_some_and(|check| check()) {
            return Ok(None);
        }
        if budget.nodes >= MAX_TREE_NODES || budget.entries >= MAX_TREE_ENTRIES {
            node.truncated = true;
            break;
        }
        budget.entries += 1;
        let entry = entry
            .map_err(|error| path_error("Não foi possível listar a pasta", &node.path, error))?;
        let entry_name = entry.file_name();
        if let Some(name_str) = entry_name.to_str() {
            if is_always_ignored_dir_name(name_str) {
                continue;
            }
            if filter.hide_black_hole_dir && name_str.eq_ignore_ascii_case(".black-hole") {
                continue;
            }
            if filter.hide_build_and_ide_dirs {
                if is_ide_metadata_dir_name(name_str) {
                    continue;
                }
                if !under_src
                    && is_build_output_dir_name(name_str)
                    && entry.file_type().is_ok_and(|ft| ft.is_dir())
                {
                    continue;
                }
            }
        }
        let metadata = fs::symlink_metadata(entry.path())
            .map_err(|error| path_error("Não foi possível consultar", &entry.path(), error))?;
        if is_link_or_reparse(&metadata) || (!metadata.is_file() && !metadata.is_dir()) {
            continue;
        }
        if filter.hide_class_files
            && metadata.is_file()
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
        if is_cancelled.is_some_and(|check| check()) {
            return Ok(None);
        }
        if budget.nodes >= MAX_TREE_NODES {
            node.truncated = true;
            break;
        }
        let child_under_src = under_src || (is_dir && file_name(&path).eq_ignore_ascii_case("src"));
        let Some(child) = build_node(
            path,
            is_dir,
            depth + 1,
            child_under_src,
            filter,
            budget,
            is_cancelled,
        )?
        else {
            return Ok(None);
        };
        node.truncated |= child.truncated;
        node.children.push(child);
    }
    Ok(Some(node))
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
    fn opens_windows1252_utf16_images_and_binary_without_utf8_error() {
        let root = fixture();
        // Windows-1252 accented text ("ação")
        let cp1252 = root.join("legacy.txt");
        fs::write(&cp1252, [b'a', 0xE7, 0xE3, b'o']).unwrap();
        let mut doc_cp = Document::open(1, &cp1252).unwrap();
        assert!(doc_cp.is_text());
        assert_eq!(doc_cp.text, "ação");
        assert_eq!(doc_cp.encoding, TextEncoding::Windows1252);
        doc_cp.text.push('!');
        doc_cp.save().unwrap();
        assert_eq!(fs::read(&cp1252).unwrap(), [b'a', 0xE7, 0xE3, b'o', b'!']);

        // UTF-16 LE with BOM ("Olá")
        let u16_path = root.join("utf16.txt");
        let mut u16_bytes = vec![0xFF, 0xFE];
        for unit in "Olá".encode_utf16() {
            u16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&u16_path, u16_bytes).unwrap();
        let doc_u16 = Document::open(2, &u16_path).unwrap();
        assert!(doc_u16.is_text());
        assert_eq!(doc_u16.text, "Olá");
        assert_eq!(doc_u16.encoding, TextEncoding::Utf16Le);

        // Binary with NUL opens cleanly as Binary instead of failing with UTF-8 error
        let binary = root.join("binary.bin");
        fs::write(&binary, b"binary\0bytes").unwrap();
        let mut doc_bin = Document::open(3, &binary).unwrap();
        assert!(doc_bin.is_binary());
        assert!(!doc_bin.is_dirty());
        assert!(doc_bin.save().is_err());

        // PNG image opens cleanly as Image
        let img_path = root.join("sprite.png");
        image::save_buffer_with_format(
            &img_path,
            &[255, 0, 0, 255],
            1,
            1,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        let doc_img = Document::open(4, &img_path).unwrap();
        assert!(doc_img.is_image());
        assert_eq!(
            doc_img.kind,
            DocumentKind::Image {
                format: "PNG".to_owned(),
                width: 0,
                height: 0,
                file_size: fs::metadata(&img_path).unwrap().len(),
            }
        );

        let large = root.join("large.txt");
        File::create(&large)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(Document::open(5, &large).unwrap_err().contains("2 MiB"));
        assert!(Document::open(6, &root).is_err());
    }

    #[test]
    fn formats_and_sanitizes_project_display_paths() {
        let proj = FileNode {
            name: "RPG_DANTES_MK5".to_owned(),
            path: PathBuf::from(r"\\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5"),
            is_dir: true,
            children: Vec::new(),
            truncated: false,
        };
        let target = PathBuf::from(
            r"\\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png",
        );
        assert_eq!(
            format_project_display_path(&target, std::slice::from_ref(&proj)),
            r"RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png"
        );
        let msg = r"Erro ao abrir \\?\C:\Users\vixus\RPGS\RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png.";
        assert_eq!(
            sanitize_message_paths(msg, std::slice::from_ref(&proj)),
            r"Erro ao abrir RPG_DANTES_MK5\src\main\resources\effects\armadura_quebrada.png."
        );
        assert_eq!(
            format_project_display_path(&proj.path, std::slice::from_ref(&proj)),
            "RPG_DANTES_MK5"
        );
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

        let visible_tree = read_project_tree_with_options(
            &root,
            ProjectTreeFilter {
                hide_class_files: false,
                hide_black_hole_dir: false,
                hide_build_and_ide_dirs: false,
            },
        )
        .unwrap();
        let visible_names: Vec<&str> = visible_tree
            .children
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert!(visible_names.contains(&".black-hole"));
        assert!(visible_names.contains(&"Main.class"));
        assert!(visible_names.contains(&"Greeter.CLASS"));
    }

    #[test]
    fn tree_hides_build_and_ide_dirs_without_hiding_src_packages_or_files() {
        let root = fixture();
        fs::create_dir_all(root.join(".gradle/caches/modules")).unwrap();
        fs::write(root.join(".gradle/caches/modules/cache.bin"), b"x").unwrap();
        fs::create_dir_all(root.join(".idea/libraries")).unwrap();
        fs::write(root.join(".idea/workspace.xml"), "<project/>").unwrap();
        fs::create_dir_all(root.join("build/classes/java/main")).unwrap();
        fs::write(root.join("build/classes/java/main/App.txt"), "output").unwrap();
        fs::create_dir_all(root.join("out/production")).unwrap();
        fs::write(root.join("out/production/App.txt"), "output").unwrap();
        fs::create_dir_all(root.join("dist/bundle")).unwrap();
        fs::write(root.join("dist/bundle/app.js"), "console.log(1)").unwrap();
        fs::create_dir_all(root.join("submodule/build/generated")).unwrap();
        fs::write(
            root.join("submodule/build/generated/Gen.java"),
            "class Gen{}",
        )
        .unwrap();
        fs::write(root.join("submodule/pom.xml"), "<project/>").unwrap();

        // Fontes legítimos do usuário dentro de `src/` com nomes `build`/`out`/`dist` devem permanecer visíveis.
        fs::create_dir_all(root.join("src/main/java/com/acme/build")).unwrap();
        fs::write(
            root.join("src/main/java/com/acme/build/Builder.java"),
            "package com.acme.build; public class Builder {}",
        )
        .unwrap();
        fs::create_dir_all(root.join("src/out")).unwrap();
        fs::write(root.join("src/out/Helper.java"), "class Helper {}").unwrap();
        // Arquivo regular chamado literalmente `out` dentro de submódulo não é diretório de saída.
        fs::write(root.join("submodule/out"), "literal-file").unwrap();
        fs::write(root.join("build.gradle"), "plugins {}").unwrap();

        let filtered = read_project_tree(&root).unwrap();
        let root_names: Vec<&str> = filtered.children.iter().map(|c| c.name.as_str()).collect();
        for hidden in [".gradle", ".idea", "build", "out", "dist"] {
            assert!(
                !root_names.contains(&hidden),
                "pasta de build/IDE '{hidden}' deveria estar oculta por padrão: {root_names:?}"
            );
        }
        assert!(root_names.contains(&"build.gradle"));
        assert!(root_names.contains(&"src"));
        assert!(root_names.contains(&"submodule"));

        let sub = filtered
            .children
            .iter()
            .find(|c| c.name == "submodule")
            .unwrap();
        let sub_names: Vec<&str> = sub.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(sub_names, vec!["out", "pom.xml"]);

        fn contains_file_named(node: &FileNode, target: &str) -> bool {
            if !node.is_dir && node.name == target {
                return true;
            }
            node.children
                .iter()
                .any(|child| contains_file_named(child, target))
        }
        assert!(contains_file_named(&filtered, "Builder.java"));
        assert!(contains_file_named(&filtered, "Helper.java"));

        // Com hide_build_and_ide_dirs = false, todas as pastas aparecem normalmente.
        let visible = read_project_tree_with_options(
            &root,
            ProjectTreeFilter {
                hide_class_files: true,
                hide_black_hole_dir: true,
                hide_build_and_ide_dirs: false,
            },
        )
        .unwrap();
        let visible_root_names: Vec<&str> =
            visible.children.iter().map(|c| c.name.as_str()).collect();
        for expected in [".gradle", ".idea", "build", "out", "dist"] {
            assert!(
                visible_root_names.contains(&expected),
                "pasta '{expected}' deveria ficar visível com filtro desligado: {visible_root_names:?}"
            );
        }
    }

    #[test]
    fn tree_read_cancellable_aborts_early_when_flag_is_set() {
        let root = fixture();
        for idx in 0..200 {
            fs::write(root.join(format!("File{idx:03}.java")), "class F {}").unwrap();
        }
        let cancelled = read_project_tree_with_options_cancellable(
            &root,
            ProjectTreeFilter::default(),
            Some(&|| true),
        )
        .unwrap();
        assert!(cancelled.is_none());

        let completed = read_project_tree_with_options_cancellable(
            &root,
            ProjectTreeFilter::default(),
            Some(&|| false),
        )
        .unwrap();
        assert!(completed.is_some());
    }
}
