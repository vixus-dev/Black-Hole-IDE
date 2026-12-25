use super::jdk::jvm_safe_path;
use super::types::CompileDiagnostic;
use std::path::Path;

pub fn parse_javac_diagnostics(stderr: &str) -> Vec<CompileDiagnostic> {
    let mut diagnostics = Vec::new();
    for line in stderr.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(diag) = try_parse_javac_line(trimmed) {
            diagnostics.push(diag);
        }
    }
    if diagnostics.is_empty() && !stderr.trim().is_empty() {
        diagnostics.push(CompileDiagnostic {
            file: None,
            line: None,
            column: None,
            message: stderr
                .lines()
                .next()
                .unwrap_or("Erro de compilação")
                .trim()
                .to_owned(),
        });
    }
    diagnostics
}

fn try_parse_javac_line(line: &str) -> Option<CompileDiagnostic> {
    let cleaned = line
        .trim()
        .strip_prefix("[ERROR]")
        .or_else(|| line.trim().strip_prefix("[WARNING]"))
        .unwrap_or(line.trim())
        .trim();
    let java_idx = cleaned.to_ascii_lowercase().find(".java:")?;
    let mut file_part = &cleaned[..java_idx + 5];
    // Maven no Windows costuma prefixar o caminho absoluto com '/' (ex.: /C:/proj/Main.java)
    if file_part.starts_with('/') && file_part.as_bytes().get(2) == Some(&b':') {
        file_part = &file_part[1..];
    }
    let after_file = &cleaned[java_idx + 6..];

    // Formato Maven: /C:/.../Main.java:[12,24] mensagem
    if let Some(bracket_rest) = after_file.strip_prefix('[')
        && let Some((coords, msg_part)) = bracket_rest.split_once(']')
    {
        let (line_num, col_num) = if let Some((l, c)) = coords.split_once(',') {
            (
                l.trim().parse::<usize>().ok()?,
                c.trim().parse::<usize>().ok(),
            )
        } else {
            (coords.trim().parse::<usize>().ok()?, None)
        };
        let message = msg_part
            .trim()
            .strip_prefix("error:")
            .or_else(|| msg_part.trim().strip_prefix("erro:"))
            .unwrap_or(msg_part.trim())
            .trim()
            .to_owned();
        return Some(CompileDiagnostic {
            file: Some(jvm_safe_path(Path::new(file_part))),
            line: Some(line_num),
            column: col_num,
            message,
        });
    }

    // Formato javac padrão: C:\...\Main.java:12: error: mensagem
    let (line_str, rest) = after_file.split_once(':')?;
    let line_num = line_str.trim().parse::<usize>().ok()?;
    let message = rest
        .trim()
        .strip_prefix("error:")
        .or_else(|| rest.trim().strip_prefix("erro:"))
        .unwrap_or(rest)
        .trim()
        .to_owned();
    Some(CompileDiagnostic {
        file: Some(jvm_safe_path(Path::new(file_part))),
        line: Some(line_num),
        column: None,
        message,
    })
}
