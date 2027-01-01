//! Conversões exatas UTF-8 <-> UTF-16 (`line`, `character`) e manipulação de URIs `file://`.

use super::protocol::{LspPosition, LspRange, LspTextEdit};
use crate::runtime::jvm_safe_path;
use std::path::{Path, PathBuf};

/// Ajusta um byte offset para a fronteira UTF-8 válida igual ou anterior dentro de `text`.
pub fn floor_utf8_boundary(text: &str, idx: usize) -> usize {
    let mut pos = idx.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// Índice pré-computado de linhas UTF-8 (`O(N)` na construção) para conversões rápidas
/// entre byte offsets UTF-8 e posições LSP UTF-16 (`O(log L + col)` / `O(col)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Utf16LineIndex {
    /// Intervalos `(start_byte, content_end_byte)` de cada linha lógica (sem `\r`/`\n` final).
    lines: Vec<(usize, usize)>,
}

impl Utf16LineIndex {
    /// Constrói o índice de linhas em uma única passagem `O(N)` sobre `text`.
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut lines = Vec::new();
        let mut start = 0usize;

        for (idx, &b) in bytes.iter().enumerate() {
            if b == b'\n' {
                let content_end = if idx > start && bytes[idx - 1] == b'\r' {
                    idx - 1
                } else {
                    idx
                };
                lines.push((start, content_end));
                start = idx + 1;
            }
        }

        let tail_end = if bytes.len() > start && bytes[bytes.len() - 1] == b'\r' {
            bytes.len() - 1
        } else {
            bytes.len()
        };
        lines.push((start, tail_end));
        Self { lines }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Converte um byte offset UTF-8 para [`LspPosition`] em `O(log L + col)`.
    pub fn byte_to_position(&self, text: &str, byte_offset: usize) -> LspPosition {
        if self.lines.is_empty() {
            return LspPosition::default();
        }
        let target = floor_utf8_boundary(text, byte_offset);
        let line_idx = self
            .lines
            .partition_point(|&(start, _)| start <= target)
            .saturating_sub(1);
        let (start, content_end) = self.lines[line_idx];
        let safe_start = floor_utf8_boundary(text, start);
        let safe_end = floor_utf8_boundary(text, content_end).max(safe_start);
        let clamped = target.clamp(safe_start, safe_end);
        let utf16_col: u32 = text[safe_start..clamped]
            .chars()
            .map(|ch| ch.len_utf16() as u32)
            .sum();
        LspPosition {
            line: line_idx as u32,
            character: utf16_col,
        }
    }

    /// Converte uma [`LspPosition`] (UTF-16) para byte offset UTF-8 em `O(col)`.
    pub fn position_to_byte(&self, text: &str, pos: LspPosition) -> usize {
        let line_idx = pos.line as usize;
        if line_idx >= self.lines.len() {
            return text.len();
        }

        let (start, content_end) = self.lines[line_idx];
        let safe_start = floor_utf8_boundary(text, start);
        let safe_end = floor_utf8_boundary(text, content_end).max(safe_start);
        let line_str = &text[safe_start..safe_end];
        let mut utf16_acc = 0u32;

        for (rel_byte, ch) in line_str.char_indices() {
            let units = ch.len_utf16() as u32;
            if utf16_acc + units > pos.character {
                return safe_start + rel_byte;
            }
            utf16_acc += units;
        }

        safe_end
    }

    /// Converte um [`LspRange`] para intervalo ordenado `(start, end)` em bytes UTF-8.
    pub fn range_to_utf8_bytes(&self, text: &str, range: LspRange) -> (usize, usize) {
        let start = self.position_to_byte(text, range.start);
        let end = self.position_to_byte(text, range.end);
        if start <= end {
            (start, end)
        } else {
            (end, start)
        }
    }
}

/// Converte um deslocamento em bytes UTF-8 dentro de `text` para posição LSP (`line`, `character` UTF-16).
pub fn utf8_byte_to_lsp_position(text: &str, byte_offset: usize) -> LspPosition {
    Utf16LineIndex::new(text).byte_to_position(text, byte_offset)
}

/// Converte uma posição LSP (`line`, `character` UTF-16) para byte offset UTF-8 válido em `text`.
pub fn lsp_position_to_utf8_byte(text: &str, pos: LspPosition) -> usize {
    Utf16LineIndex::new(text).position_to_byte(text, pos)
}

/// Converte uma coluna em `char` Unicode (como `LineCol.col` do editor) para coluna UTF-16 LSP.
pub fn utf8_char_col_to_utf16(line_text: &str, char_col: usize) -> u32 {
    line_text
        .trim_end_matches(['\r', '\n'])
        .chars()
        .take(char_col)
        .map(|ch| ch.len_utf16() as u32)
        .sum()
}

/// Converte uma coluna UTF-16 LSP dentro de `line_text` para coluna em `char` Unicode.
pub fn utf16_col_to_utf8_char(line_text: &str, utf16_col: u32) -> usize {
    let clean = line_text.trim_end_matches(['\r', '\n']);
    let mut utf16_acc = 0u32;
    let mut char_col = 0usize;

    for ch in clean.chars() {
        let units = ch.len_utf16() as u32;
        if utf16_acc + units > utf16_col {
            break;
        }
        utf16_acc += units;
        char_col += 1;
    }

    char_col
}

/// Converte `(line, char_col)` 0-based em `text` para `LspPosition` (UTF-16).
pub fn utf8_line_col_to_lsp_position(text: &str, line: usize, char_col: usize) -> LspPosition {
    let index = Utf16LineIndex::new(text);
    if line >= index.lines.len() {
        let last_line = index.lines.len().saturating_sub(1);
        let (start, end) = index.lines[last_line];
        let character = text[start..end]
            .chars()
            .map(|ch| ch.len_utf16() as u32)
            .sum();
        return LspPosition {
            line: last_line as u32,
            character,
        };
    }

    let (start, end) = index.lines[line];
    LspPosition {
        line: line as u32,
        character: utf8_char_col_to_utf16(&text[start..end], char_col),
    }
}

/// Converte `LspPosition` (UTF-16) para `(line, char_col)` 0-based em `text`.
pub fn lsp_position_to_utf8_line_col(text: &str, pos: LspPosition) -> (usize, usize) {
    let index = Utf16LineIndex::new(text);
    if index.lines.is_empty() {
        return (0, 0);
    }
    let line_idx = (pos.line as usize).min(index.lines.len() - 1);
    let (start, end) = index.lines[line_idx];
    let char_col = if (pos.line as usize) >= index.lines.len() {
        text[start..end].chars().count()
    } else {
        utf16_col_to_utf8_char(&text[start..end], pos.character)
    };
    (line_idx, char_col)
}

/// Converte um `LspRange` para intervalo de bytes UTF-8 ordenado `(start, end)` em `text`.
pub fn lsp_range_to_utf8_bytes(text: &str, range: LspRange) -> (usize, usize) {
    Utf16LineIndex::new(text).range_to_utf8_bytes(text, range)
}

/// Valida não-sobreposição e aplica um conjunto de [`LspTextEdit`] preservando a ordem LSP
/// em inserções no mesmo offset. Retorna `Err` sem mutar o texto se houver intervalos invertidos
/// ou sobrepostos.
pub fn try_apply_lsp_text_edits(text: &str, edits: &[LspTextEdit]) -> Result<String, String> {
    if edits.is_empty() {
        return Ok(text.to_owned());
    }

    let index = Utf16LineIndex::new(text);
    let mut byte_edits: Vec<(usize, usize, usize, &str)> = Vec::with_capacity(edits.len());
    for (orig_idx, edit) in edits.iter().enumerate() {
        let start = index.position_to_byte(text, edit.range.start);
        let end = index.position_to_byte(text, edit.range.end);
        if start > end {
            return Err(format!(
                "LspTextEdit #{orig_idx} possui intervalo invertido ({start}..{end})."
            ));
        }
        byte_edits.push((start, end, orig_idx, edit.new_text.as_str()));
    }

    // Ordem reversa preserva offsets anteriores e mantém a ordem original para inserções no mesmo offset.
    byte_edits.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });

    for pair in byte_edits.windows(2) {
        let later = pair[0];
        let earlier = pair[1];
        if earlier.1 > later.0 {
            return Err(format!(
                "Edições LSP sobrepostas detectadas: #{} ({}..{}) conflita com #{} ({}..{}).",
                earlier.2, earlier.0, earlier.1, later.2, later.0, later.1
            ));
        }
    }

    let mut out = text.to_owned();
    for (start, end, _, new_text) in byte_edits {
        out.replace_range(start..end, new_text);
    }
    Ok(out)
}

/// Aplica um conjunto de `LspTextEdit` (ex.: `additionalTextEdits` de auto-import) em `text`
/// sem deslocar posições anteriores e sem causar `panic!` em caso de sobreposição.
pub fn apply_lsp_text_edits(text: &str, edits: &[LspTextEdit]) -> String {
    try_apply_lsp_text_edits(text, edits).unwrap_or_else(|_| text.to_owned())
}

/// Converte um caminho local absoluto em URI `file://` compatível com Eclipse JDT LS.
pub fn path_to_file_uri(path: &Path) -> Result<String, String> {
    let clean = jvm_safe_path(path);
    let raw = clean.to_string_lossy();
    if raw.trim().is_empty() {
        return Err("Caminho vazio não pode ser convertido para URI file://.".to_owned());
    }
    if raw.contains('\0') {
        return Err("Caminho contém byte NUL inválido para URI file://.".to_owned());
    }

    #[cfg(windows)]
    {
        if let Some(unc) = raw.strip_prefix(r"\\") {
            let slash = unc.replace('\\', "/");
            if slash.trim_matches('/').is_empty() {
                return Err(format!(
                    "Caminho UNC inválido para URI file://: {}",
                    clean.display()
                ));
            }
            return Ok(format!("file://{}", percent_encode_uri_path(&slash, false)));
        }
        let bytes = raw.as_bytes();
        let is_drive_abs = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/');
        if !is_drive_abs {
            return Err(format!(
                "Caminho relativo ou sem letra de drive não pode ser convertido para URI file://: {}",
                clean.display()
            ));
        }
        let drive = (bytes[0] as char).to_ascii_uppercase();
        let rest_slash = raw[1..].replace('\\', "/");
        let normalized = format!("{drive}{rest_slash}");
        Ok(format!(
            "file:///{}",
            percent_encode_uri_path(&normalized, true)
        ))
    }

    #[cfg(not(windows))]
    {
        if raw.starts_with('/') {
            Ok(format!("file://{}", percent_encode_uri_path(&raw, false)))
        } else {
            Err(format!(
                "Caminho relativo não pode ser convertido para URI file://: {}",
                clean.display()
            ))
        }
    }
}

enum ParsedFileUri {
    /// Caminho com autoridade vazia/localhost (`file:///...` ou `file:/...`), `path` inicia com `'/'`.
    LocalPath { path: String, single_slash: bool },
    /// Caminho com host não-localhost (ex.: UNC `file://server/share/file`).
    RemoteHostPath(String),
}

fn parse_file_uri_parts(uri: &str) -> Option<ParsedFileUri> {
    let base = uri.split(['?', '#']).next().unwrap_or("");
    if base.len() >= 7 && base[..7].eq_ignore_ascii_case("file://") {
        let rest = &base[7..];
        if rest.is_empty() {
            return None;
        }
        if rest.len() >= 10 && rest[..10].eq_ignore_ascii_case("localhost/") {
            let decoded = percent_decode_uri(&format!("/{}", &rest[10..]))?;
            return Some(ParsedFileUri::LocalPath {
                path: decoded,
                single_slash: false,
            });
        }
        if rest.eq_ignore_ascii_case("localhost") {
            return None;
        }
        let decoded = percent_decode_uri(rest)?;
        if decoded.starts_with('/') {
            Some(ParsedFileUri::LocalPath {
                path: decoded,
                single_slash: false,
            })
        } else {
            Some(ParsedFileUri::RemoteHostPath(decoded))
        }
    } else if base.len() >= 6 && base[..6].eq_ignore_ascii_case("file:/") {
        let decoded = percent_decode_uri(&base[5..])?;
        Some(ParsedFileUri::LocalPath {
            path: decoded,
            single_slash: true,
        })
    } else {
        None
    }
}

fn has_windows_drive_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'/')
}

/// Converte uma URI `file://` (ou `file:/<drive>:/...` de Java) recebida do servidor LSP em `PathBuf`.
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let parsed = parse_file_uri_parts(uri)?;

    #[cfg(windows)]
    {
        match parsed {
            ParsedFileUri::LocalPath { path, single_slash } => {
                if let Some(stripped) = path.strip_prefix('/')
                    && has_windows_drive_prefix(stripped)
                {
                    let drive = (stripped.as_bytes()[0] as char).to_ascii_uppercase();
                    let tail = stripped[1..].replace('/', "\\");
                    return Some(PathBuf::from(format!("{drive}{tail}")));
                }
                if single_slash || path == "/" {
                    return None;
                }
                Some(PathBuf::from(path.replace('/', "\\")))
            }
            ParsedFileUri::RemoteHostPath(decoded) => {
                if decoded.is_empty() {
                    return None;
                }
                Some(PathBuf::from(format!(r"\\{}", decoded.replace('/', "\\"))))
            }
        }
    }

    #[cfg(not(windows))]
    {
        match parsed {
            ParsedFileUri::LocalPath { path, .. } => Some(PathBuf::from(path)),
            ParsedFileUri::RemoteHostPath(decoded) => Some(PathBuf::from(decoded)),
        }
    }
}

/// Gera uma chave canônica para comparação de URIs `file://`, unificando `%3A` vs `:`,
/// `file:/` vs `file:///`, `localhost`, `?query`/`#fragment`, case de drive Windows e barras finais.
pub fn canonical_file_uri_key(uri: &str) -> String {
    let trimmed = uri.trim();
    if let Some(parsed) = parse_file_uri_parts(trimmed) {
        let canonical = match parsed {
            ParsedFileUri::LocalPath { path, .. } => {
                if let Some(stripped) = path.strip_prefix('/')
                    && has_windows_drive_prefix(stripped)
                {
                    let drive = (stripped.as_bytes()[0] as char).to_ascii_uppercase();
                    let rest = stripped[1..].trim_end_matches('/');
                    let normalized = format!("{drive}{rest}");
                    format!("file:///{}", percent_encode_uri_path(&normalized, true))
                } else {
                    let clean = path.trim_end_matches('/');
                    if clean.is_empty() {
                        "file:///".to_owned()
                    } else {
                        format!("file://{}", percent_encode_uri_path(clean, false))
                    }
                }
            }
            ParsedFileUri::RemoteHostPath(decoded) => {
                let clean = decoded.trim_end_matches('/');
                format!("file://{}", percent_encode_uri_path(clean, false))
            }
        };

        return if cfg!(windows) {
            canonical.to_ascii_lowercase()
        } else {
            canonical
        };
    }

    let fallback = trimmed.trim_end_matches('/');
    if cfg!(windows) {
        fallback.to_ascii_lowercase()
    } else {
        fallback.to_owned()
    }
}

fn percent_encode_uri_path(input: &str, allow_windows_drive_colon: bool) -> String {
    let bytes = input.as_bytes();
    let has_drive = allow_windows_drive_colon
        && bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':';
    let mut out = String::with_capacity(input.len());
    for (idx, &b) in bytes.iter().enumerate() {
        let is_windows_drive_colon = has_drive && b == b':' && idx == 1;
        let is_unreserved = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/')
            || is_windows_drive_colon;
        if is_unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(hex_upper((b >> 4) & 0x0f));
            out.push(hex_upper(b & 0x0f));
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

fn percent_decode_uri(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let decoded_byte = if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = from_hex_digit(bytes[i + 1])?;
            let lo = from_hex_digit(bytes[i + 2])?;
            i += 3;
            (hi << 4) | lo
        } else {
            let b = bytes[i];
            i += 1;
            b
        };
        if decoded_byte == 0 {
            return None;
        }
        out.push(decoded_byte);
    }
    String::from_utf8(out).ok()
}

fn from_hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
