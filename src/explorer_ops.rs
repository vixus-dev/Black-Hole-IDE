//! Operações de sistema de arquivos do Explorador: copiar/colar e exportar (ZIP / JAR).

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Limite de segurança para operações recursivas (evita travamentos em árvores gigantes).
const MAX_COPY_ENTRIES: usize = 10_000;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Zip,
    Jar,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Jar => "jar",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Jar => "JAR",
        }
    }
}

/// Origem de exportação: caminho em disco ou conjunto de arquivos em memória (ex.: orbit-demo).
#[derive(Clone, Debug)]
pub enum ExportSource {
    Disk(PathBuf),
    InMemory {
        base_name: String,
        /// Pares `(caminho_relativo_com_barra, conteúdo_bytes)`.
        files: Vec<(String, Vec<u8>)>,
    },
}

/// Resolve a pasta `Downloads` do usuário atual (Windows / Unix).
pub fn downloads_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| {
            "Não foi possível localizar a pasta do usuário para salvar em Downloads.".to_owned()
        })?;
    let downloads = home.join("Downloads");
    if downloads.is_dir() {
        return Ok(downloads);
    }
    fs::create_dir_all(&downloads).map_err(|error| {
        format!(
            "Não foi possível acessar ou criar a pasta Downloads ({}): {error}.",
            downloads.display()
        )
    })?;
    Ok(downloads)
}

/// Retorna `true` se `candidate` for igual a `ancestor` ou estiver dentro de `ancestor`.
pub fn is_same_or_descendant(ancestor: &Path, candidate: &Path) -> bool {
    if ancestor.is_absolute() && candidate.is_absolute() {
        let a_key = crate::documents::normalized_path_key(ancestor);
        let c_key = crate::documents::normalized_path_key(candidate);
        if crate::documents::normalized_key_is_same_or_descendant(&a_key, &c_key) {
            return true;
        }
    }
    let a = fs::canonicalize(ancestor).unwrap_or_else(|_| ancestor.to_path_buf());
    let c = fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_path_buf());
    #[cfg(windows)]
    {
        let normalize = |p: &Path| -> String {
            let mut s = p.to_string_lossy().replace('/', "\\");
            if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
                s = format!(r"\\{stripped}");
            } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
                s = stripped.to_owned();
            }
            while s.len() > 3 && s.ends_with('\\') {
                s.pop();
            }
            s.to_ascii_lowercase()
        };
        let a_str = normalize(&a);
        let c_str = normalize(&c);
        if a_str == c_str {
            return true;
        }
        let prefix = if a_str.ends_with('\\') {
            a_str
        } else {
            format!("{a_str}\\")
        };
        c_str.starts_with(&prefix)
    }
    #[cfg(not(windows))]
    {
        c.starts_with(&a)
    }
}

/// Gera um caminho único dentro de `dest_dir` sem sobrescrever arquivos ou pastas existentes.
pub fn unique_destination_path(dest_dir: &Path, desired_name: &str, is_dir: bool) -> PathBuf {
    let direct = dest_dir.join(desired_name);
    if !path_exists(&direct) {
        return direct;
    }

    let (stem, ext) = if is_dir {
        (desired_name.to_owned(), String::new())
    } else {
        match desired_name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_owned(), format!(".{e}")),
            _ => (desired_name.to_owned(), String::new()),
        }
    };

    let first_copy = dest_dir.join(format!("{stem}-copia{ext}"));
    if !path_exists(&first_copy) {
        return first_copy;
    }

    for n in 2..10_000 {
        let candidate = dest_dir.join(format!("{stem}-copia-{n}{ext}"));
        if !path_exists(&candidate) {
            return candidate;
        }
    }
    dest_dir.join(format!("{stem}-copia-extra{ext}"))
}

/// Gera um nome de arquivo único para exportação na pasta `dest_dir` (ex.: `nome.zip`, `nome (1).zip`).
pub fn unique_archive_path(dest_dir: &Path, base_name: &str, ext: &str) -> PathBuf {
    let clean_base = sanitize_filename(base_name);
    let direct = dest_dir.join(format!("{clean_base}.{ext}"));
    if !path_exists(&direct) {
        return direct;
    }
    for n in 1..10_000 {
        let candidate = dest_dir.join(format!("{clean_base} ({n}).{ext}"));
        if !path_exists(&candidate) {
            return candidate;
        }
    }
    dest_dir.join(format!("{clean_base}-export.{ext}"))
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "exportacao".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn path_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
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

/// Copia um arquivo ou pasta inteira (`source`) para dentro de `dest_dir`,
/// gerando automaticamente um nome livre se já existir colisão.
/// Retorna o caminho final criado.
pub fn copy_entry_to_dir(source: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    let src_meta = fs::symlink_metadata(source).map_err(|error| {
        format!(
            "Não foi possível acessar a origem {}: {error}.",
            source.display()
        )
    })?;
    if is_link_or_reparse(&src_meta) {
        return Err(format!(
            "Links simbólicos ou pontos de junção não são copiados: {}.",
            source.display()
        ));
    }
    let dest_meta = fs::symlink_metadata(dest_dir).map_err(|error| {
        format!(
            "Não foi possível acessar a pasta de destino {}: {error}.",
            dest_dir.display()
        )
    })?;
    if !dest_meta.is_dir() {
        return Err(format!(
            "O destino não é uma pasta válida: {}.",
            dest_dir.display()
        ));
    }
    if src_meta.is_dir() && is_same_or_descendant(source, dest_dir) {
        return Err(format!(
            "Não é possível colar a pasta '{}' dentro dela mesma.",
            source
                .file_name()
                .unwrap_or(source.as_os_str())
                .to_string_lossy()
        ));
    }

    let name = source
        .file_name()
        .ok_or_else(|| format!("Caminho sem nome de arquivo válido: {}.", source.display()))?
        .to_string_lossy();
    let target = unique_destination_path(dest_dir, &name, src_meta.is_dir());

    if src_meta.is_file() {
        fs::copy(source, &target).map_err(|error| {
            format!(
                "Não foi possível copiar {} para {}: {error}.",
                source.display(),
                target.display()
            )
        })?;
        return Ok(target);
    }

    if src_meta.is_dir() {
        let mut copied = 0usize;
        copy_dir_recursive(source, &target, &mut copied)?;
        return Ok(target);
    }

    Err(format!(
        "Tipo de item não suportado para cópia: {}.",
        source.display()
    ))
}

fn copy_dir_recursive(src: &Path, dst: &Path, count: &mut usize) -> Result<(), String> {
    *count += 1;
    if *count > MAX_COPY_ENTRIES {
        return Err(format!(
            "Limite de {MAX_COPY_ENTRIES} itens atingido durante a cópia."
        ));
    }
    fs::create_dir(dst)
        .map_err(|error| format!("Não foi possível criar a pasta {}: {error}.", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|error| {
        format!(
            "Não foi possível listar a pasta {}: {error}.",
            src.display()
        )
    })?;
    for entry in entries {
        let entry = entry
            .map_err(|error| format!("Erro ao ler item da pasta {}: {error}.", src.display()))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|error| format!("Não foi possível consultar {}: {error}.", path.display()))?;
        if is_link_or_reparse(&meta) {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive(&path, &target, count)?;
        } else if meta.is_file() {
            *count += 1;
            if *count > MAX_COPY_ENTRIES {
                return Err(format!(
                    "Limite de {MAX_COPY_ENTRIES} itens atingido durante a cópia."
                ));
            }
            fs::copy(&path, &target).map_err(|error| {
                format!(
                    "Não foi possível copiar {} para {}: {error}.",
                    path.display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Apaga permanentemente um arquivo ou pasta do disco (não segue symlinks nem permite apagar raiz de drive).
pub fn delete_path_permanently(path: &Path) -> Result<(), String> {
    if path.parent().is_none() {
        return Err("Não é permitido apagar a raiz do sistema de arquivos.".to_owned());
    }
    let meta = fs::symlink_metadata(path).map_err(|error| {
        format!(
            "Não foi possível localizar {} para apagar: {error}.",
            path.display()
        )
    })?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "Links simbólicos ou pontos de junção não são apagados por esta ação: {}.",
            path.display()
        ));
    }
    if meta.is_dir() {
        fs::remove_dir_all(path).map_err(|error| {
            format!(
                "Não foi possível apagar a pasta {}: {error}.",
                path.display()
            )
        })
    } else if meta.is_file() {
        fs::remove_file(path).map_err(|error| {
            format!(
                "Não foi possível apagar o arquivo {}: {error}.",
                path.display()
            )
        })
    } else {
        Err(format!(
            "Tipo de item não suportado para exclusão: {}.",
            path.display()
        ))
    }
}

/// Exporta `source` no formato escolhido (`Zip` ou `Jar`) para `dest_dir` (normalmente Downloads).
/// Retorna o caminho do arquivo gerado.
pub fn export_to_archive(
    source: &ExportSource,
    format: ExportFormat,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    if !dest_dir.is_dir() {
        fs::create_dir_all(dest_dir).map_err(|error| {
            format!(
                "Não foi possível acessar a pasta de destino {}: {error}.",
                dest_dir.display()
            )
        })?;
    }

    let (base_name, mut entries) = match source {
        ExportSource::Disk(path) => {
            let meta = fs::symlink_metadata(path).map_err(|error| {
                format!(
                    "Não foi possível localizar {} para exportar: {error}.",
                    path.display()
                )
            })?;
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "Links simbólicos não podem ser exportados: {}.",
                    path.display()
                ));
            }
            let base = if meta.is_file() {
                path.file_stem()
                    .or_else(|| path.file_name())
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            } else {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            };
            let mut collected = Vec::new();
            if meta.is_file() {
                let file_name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                let data = fs::read(path).map_err(|error| {
                    format!("Não foi possível ler {}: {error}.", path.display())
                })?;
                collected.push((file_name, data));
            } else if meta.is_dir() {
                collect_dir_for_archive(path, "", &mut collected)?;
            } else {
                return Err(format!(
                    "Tipo de item não suportado para exportação: {}.",
                    path.display()
                ));
            }
            (base, collected)
        }
        ExportSource::InMemory { base_name, files } => (base_name.clone(), files.clone()),
    };

    if format == ExportFormat::Jar
        && !entries
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("META-INF/MANIFEST.MF"))
    {
        let manifest = b"Manifest-Version: 1.0\r\nCreated-By: Black Hole IDE\r\n\r\n".to_vec();
        entries.insert(0, ("META-INF/MANIFEST.MF".to_owned(), manifest));
    }

    let archive_path = unique_archive_path(dest_dir, &base_name, format.extension());
    write_zip_file(&archive_path, &entries).map_err(|error| {
        let _ = fs::remove_file(&archive_path);
        format!(
            "Não foi possível gravar o arquivo {} em {}: {error}.",
            format.label(),
            archive_path.display()
        )
    })?;
    Ok(archive_path)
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
    dir_entries.sort_by_key(|e| e.file_name());

    for entry in dir_entries {
        if out.len() >= MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "Limite de {MAX_ARCHIVE_ENTRIES} arquivos atingido na exportação."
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

/// Escreve um arquivo ZIP padrão (método Store, UTF-8 flag bit 11, CRC-32 IEEE) em `dest`.
fn write_zip_file(dest: &Path, entries: &[(String, Vec<u8>)]) -> io::Result<()> {
    let mut file = File::create(dest)?;
    let mut central_dir = Vec::new();
    let mut offset: u32 = 0;

    // Bit 11 (0x0800): nomes de arquivo em UTF-8.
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
                format!("Arquivo muito grande para formato ZIP clássico: {normalized_name}"),
            )
        })?;
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Nome de entrada muito longo para ZIP.",
            )
        })?;

        // Local File Header (30 bytes + name)
        file.write_all(&0x0403_4b50u32.to_le_bytes())?;
        file.write_all(&VERSION.to_le_bytes())?;
        file.write_all(&UTF8_FLAG.to_le_bytes())?;
        file.write_all(&METHOD_STORE.to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?; // mod time
        file.write_all(&0x0021u16.to_le_bytes())?; // mod date (1980-01-01)
        file.write_all(&crc.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&size.to_le_bytes())?;
        file.write_all(&name_len.to_le_bytes())?;
        file.write_all(&0u16.to_le_bytes())?; // extra len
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
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);

        let entry_total = 30u32
            .checked_add(u32::from(name_len))
            .and_then(|v| v.checked_add(size))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Arquivo ZIP excede 4 GiB.")
            })?;
        offset = offset.checked_add(entry_total).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Arquivo ZIP excede 4 GiB.")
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
            "Muitas entradas para ZIP clássico.",
        )
    })?;

    file.write_all(&central_dir)?;

    // End of Central Directory Record (22 bytes)
    file.write_all(&0x0605_4b50u32.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?; // disk num
    file.write_all(&0u16.to_le_bytes())?; // cd start disk
    file.write_all(&entry_count.to_le_bytes())?;
    file.write_all(&entry_count.to_le_bytes())?;
    file.write_all(&cd_size.to_le_bytes())?;
    file.write_all(&cd_offset.to_le_bytes())?;
    file.write_all(&0u16.to_le_bytes())?; // comment len
    file.sync_all()?;
    Ok(())
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target/explorer-ops-tests")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT_TEST.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn crc32_matches_known_standard_vector() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_ieee(b""), 0x0000_0000);
    }

    #[test]
    fn copy_file_generates_non_colliding_names() {
        let root = temp_dir("copy-file");
        let file = root.join("Main.java");
        fs::write(&file, "class Main {}").unwrap();

        let copy1 = copy_entry_to_dir(&file, &root).unwrap();
        assert_eq!(copy1.file_name().unwrap(), "Main-copia.java");
        assert_eq!(fs::read_to_string(&copy1).unwrap(), "class Main {}");

        let copy2 = copy_entry_to_dir(&file, &root).unwrap();
        assert_eq!(copy2.file_name().unwrap(), "Main-copia-2.java");
        assert_eq!(fs::read_to_string(&copy2).unwrap(), "class Main {}");
    }

    #[test]
    fn copy_folder_recursively_and_blocks_self_descendant() {
        let root = temp_dir("copy-folder");
        let project = root.join("meu-projeto");
        let pkg = project.join("src/main/java/demo");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("App.java"), "public class App {}").unwrap();
        fs::write(project.join("pom.xml"), "<project/>").unwrap();

        // Colar uma pasta dentro de sua própria subpasta deve falhar com erro claro.
        let err = copy_entry_to_dir(&project, &pkg).unwrap_err();
        assert!(err.contains("dentro dela mesma"));

        // Colar o projeto como irmão na pasta pai cria cópia completa.
        let duplicated = copy_entry_to_dir(&project, &root).unwrap();
        assert_eq!(duplicated.file_name().unwrap(), "meu-projeto-copia");
        assert_eq!(
            fs::read_to_string(duplicated.join("src/main/java/demo/App.java")).unwrap(),
            "public class App {}"
        );
        assert_eq!(
            fs::read_to_string(duplicated.join("pom.xml")).unwrap(),
            "<project/>"
        );
    }

    #[test]
    fn export_zip_and_jar_produce_valid_archives_without_overwriting() {
        let root = temp_dir("export-archives");
        let project = root.join("demo-app");
        let out_dir = root.join("downloads");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("src/Olá.java"), "class Olá {}").unwrap();

        let zip1 = export_to_archive(
            &ExportSource::Disk(project.clone()),
            ExportFormat::Zip,
            &out_dir,
        )
        .unwrap();
        assert_eq!(zip1.file_name().unwrap(), "demo-app.zip");
        let zip_bytes = fs::read(&zip1).unwrap();
        assert_eq!(&zip_bytes[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(
            zip_bytes
                .windows(b"src/Ol\xc3\xa1.java".len())
                .any(|w| w == b"src/Ol\xc3\xa1.java")
        );

        let zip2 = export_to_archive(
            &ExportSource::Disk(project.clone()),
            ExportFormat::Zip,
            &out_dir,
        )
        .unwrap();
        assert_eq!(zip2.file_name().unwrap(), "demo-app (1).zip");

        let jar1 =
            export_to_archive(&ExportSource::Disk(project), ExportFormat::Jar, &out_dir).unwrap();
        assert_eq!(jar1.file_name().unwrap(), "demo-app.jar");
        let jar_bytes = fs::read(&jar1).unwrap();
        assert_eq!(&jar_bytes[0..4], &0x0403_4b50u32.to_le_bytes());
        assert!(
            jar_bytes
                .windows(b"META-INF/MANIFEST.MF".len())
                .any(|w| w == b"META-INF/MANIFEST.MF")
        );
    }

    #[test]
    fn export_in_memory_sample_works_for_zip_and_jar() {
        let out_dir = temp_dir("export-memory");
        let source = ExportSource::InMemory {
            base_name: "orbit-demo".to_owned(),
            files: vec![("Main.java".to_owned(), b"class Main {}".to_vec())],
        };
        let jar = export_to_archive(&source, ExportFormat::Jar, &out_dir).unwrap();
        assert_eq!(jar.file_name().unwrap(), "orbit-demo.jar");
        let bytes = fs::read(&jar).unwrap();
        assert!(
            bytes
                .windows(b"META-INF/MANIFEST.MF".len())
                .any(|w| w == b"META-INF/MANIFEST.MF")
        );
        assert!(bytes.windows(b"Main.java".len()).any(|w| w == b"Main.java"));
    }

    #[test]
    fn delete_path_permanently_removes_files_and_folders() {
        let root = temp_dir("delete-ops");
        let file = root.join("Temp.java");
        fs::write(&file, "class Temp {}").unwrap();
        delete_path_permanently(&file).unwrap();
        assert!(!file.exists());

        let folder = root.join("projeto-temp");
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join("src/App.java"), "class App {}").unwrap();
        delete_path_permanently(&folder).unwrap();
        assert!(!folder.exists());

        assert!(delete_path_permanently(&folder).is_err());
    }

    #[test]
    fn is_same_or_descendant_handles_deleted_and_verbatim_paths() {
        let root = temp_dir("descendant-check");
        let proj = root.join("meu-proj");
        let file = proj.join("src/Main.java");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "class Main {}").unwrap();

        let file_canon = fs::canonicalize(&file).unwrap();
        fs::remove_dir_all(&proj).unwrap();

        assert!(is_same_or_descendant(&proj, &file_canon));
        assert!(!is_same_or_descendant(
            &proj,
            &root.join("meu-proj-2/Main.java")
        ));
    }
}
