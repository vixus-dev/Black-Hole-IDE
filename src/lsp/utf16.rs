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

/// Retorna os intervalos `(start_byte, content_end_byte)` de cada linha lógica em `text`,
/// removendo `\r` final em linhas CRLF.
fn line_byte_ranges(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut start = 0usize;

    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let content_end = if idx > start && bytes[idx - 1] == b'\r' {
                idx - 1
            } else {
                idx
            };
            ranges.push((start, content_end));
            start = idx + 1;
        }
    }

    let tail_end = if bytes.len() > start && bytes[bytes.len() - 1] == b'\r' {
        bytes.len() - 1
    } else {
        bytes.len()
    };
    ranges.push((start, tail_end));
    ranges
}

/// Converte um deslocamento em bytes UTF-8 dentro de `text` para posição LSP (`line`, `character` UTF-16).
pub fn utf8_byte_to_lsp_position(text: &str, byte_offset: usize) -> LspPosition {
    let target = floor_utf8_boundary(text, byte_offset);
    let ranges = line_byte_ranges(text);

    for (line_idx, &(start, content_end)) in ranges.iter().enumerate() {
        let is_last = line_idx + 1 == ranges.len();
        let line_limit = if is_last {
            text.len()
        } else {
            // Inclui eventual `\r` antes do `\n` como pertencente ao fim desta linha.
            let next_start = ranges[line_idx + 1].0;
            next_start.saturating_sub(1)
        };
        if target <= line_limit || is_last {
            let clamped = target.clamp(start, content_end);
            let utf16_col: u32 = text[start..clamped]
                .chars()
                .map(|ch| ch.len_utf16() as u32)
                .sum();
            return LspPosition {
                line: line_idx as u32,
                character: utf16_col,
            };
        }
    }

    LspPosition::default()
}

/// Converte uma posição LSP (`line`, `character` UTF-16) para byte offset UTF-8 válido em `text`.
pub fn lsp_position_to_utf8_byte(text: &str, pos: LspPosition) -> usize {
    let ranges = line_byte_ranges(text);
    let line_idx = pos.line as usize;
    if line_idx >= ranges.len() {
        return text.len();
    }

    let (start, content_end) = ranges[line_idx];
    let line_str = &text[start..content_end];
    let mut utf16_acc = 0u32;

    for (rel_byte, ch) in line_str.char_indices() {
        let units = ch.len_utf16() as u32;
        if utf16_acc + units > pos.character {
            return start + rel_byte;
        }
        utf16_acc += units;
    }

    content_end
}

/// Converte uma coluna em `char` Unicode (como `LineCol.col` do editor) para coluna UTF-16 LSP.
pub fn utf8_char_col_to_utf16(line_text: &str, char_col: usize) -> u32 {
    line_text
        .trim_end_matches('\r')
        .chars()
        .take(char_col)
        .map(|ch| ch.len_utf16() as u32)
        .sum()
}

/// Converte uma coluna UTF-16 LSP dentro de `line_text` para coluna em `char` Unicode.
pub fn utf16_col_to_utf8_char(line_text: &str, utf16_col: u32) -> usize {
    let clean = line_text.trim_end_matches('\r');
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
    let ranges = line_byte_ranges(text);
    if line >= ranges.len() {
        let last_line = ranges.len().saturating_sub(1);
        let (start, end) = ranges[last_line];
        let character = text[start..end]
            .chars()
            .map(|ch| ch.len_utf16() as u32)
            .sum();
        return LspPosition {
            line: last_line as u32,
            character,
        };
    }

    let (start, end) = ranges[line];
    LspPosition {
        line: line as u32,
        character: utf8_char_col_to_utf16(&text[start..end], char_col),
    }
}

/// Converte `LspPosition` (UTF-16) para `(line, char_col)` 0-based em `text`.
pub fn lsp_position_to_utf8_line_col(text: &str, pos: LspPosition) -> (usize, usize) {
    let ranges = line_byte_ranges(text);
    if ranges.is_empty() {
        return (0, 0);
    }
    let line_idx = (pos.line as usize).min(ranges.len() - 1);
    let (start, end) = ranges[line_idx];
    let char_col = if (pos.line as usize) >= ranges.len() {
        text[start..end].chars().count()
    } else {
        utf16_col_to_utf8_char(&text[start..end], pos.character)
    };
    (line_idx, char_col)
}

/// Converte um `LspRange` para intervalo de bytes UTF-8 ordenado `(start, end)` em `text`.
pub fn lsp_range_to_utf8_bytes(text: &str, range: LspRange) -> (usize, usize) {
    let start = lsp_position_to_utf8_byte(text, range.start);
    let end = lsp_position_to_utf8_byte(text, range.end);
    if start <= end {
        (start, end)
    } else {
        (end, start)
    }
}

/// Aplica um conjunto de `LspTextEdit` (ex.: `additionalTextEdits` de auto-import) em `text`
/// sem deslocar posições anteriores.
pub fn apply_lsp_text_edits(text: &str, edits: &[LspTextEdit]) -> String {
    if edits.is_empty() {
        return text.to_owned();
    }

    let mut byte_edits: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|edit| {
            let (start, end) = lsp_range_to_utf8_bytes(text, edit.range);
            (start, end, edit.new_text.as_str())
        })
        .collect();

    // Ordem reversa evita invalidar offsets anteriores ao aplicar múltiplos edits.
    byte_edits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut out = text.to_owned();
    for (start, end, new_text) in byte_edits {
        out.replace_range(start..end, new_text);
    }
    out
}

/// Converte um caminho local em URI `file://` compatível com Eclipse JDT LS (Windows e Unix).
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
            return Ok(format!("file://{}", percent_encode_uri_path(&slash)));
        }
        let slash = raw.replace('\\', "/");
        if slash.starts_with('/') {
            Ok(format!("file://{}", percent_encode_uri_path(&slash)))
        } else {
            Ok(format!("file:///{}", percent_encode_uri_path(&slash)))
        }
    }

    #[cfg(not(windows))]
    {
        if raw.starts_with('/') {
            Ok(format!("file://{}", percent_encode_uri_path(&raw)))
        } else {
            Err(format!(
                "Caminho relativo não pode ser convertido para URI file://: {}",
                clean.display()
            ))
        }
    }
}

/// Converte uma URI `file://` recebida do servidor LSP em `PathBuf`.
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = if uri.len() >= 7 && uri[..7].eq_ignore_ascii_case("file://") {
        &uri[7..]
    } else {
        return None;
    };

    let path_part = if let Some(after_host) = rest.strip_prefix("localhost/") {
        format!("/{after_host}")
    } else {
        rest.to_owned()
    };

    let decoded = percent_decode_uri(&path_part)?;

    #[cfg(windows)]
    {
        // `file:///C:/foo` -> `/C:/foo` -> `C:\foo`
        if let Some(stripped) = decoded.strip_prefix('/') {
            let bytes = stripped.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                return Some(PathBuf::from(stripped.replace('/', "\\")));
            }
        }
        // `file://server/share/file` -> `\\server\share\file`
        if !decoded.starts_with('/') && !decoded.is_empty() {
            return Some(PathBuf::from(format!(r"\\{}", decoded.replace('/', "\\"))));
        }
        Some(PathBuf::from(decoded.replace('/', "\\")))
    }

    #[cfg(not(windows))]
    {
        Some(PathBuf::from(decoded))
    }
}

fn percent_encode_uri_path(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for (idx, b) in input.bytes().enumerate() {
        let is_windows_drive_colon = b == b':' && idx == 1;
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
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = from_hex_digit(bytes[i + 1])?;
            let lo = from_hex_digit(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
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
