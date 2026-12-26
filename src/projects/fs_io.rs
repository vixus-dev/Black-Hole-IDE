use std::fs::{self, OpenOptions};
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
