use super::fs_io::{
    ScaffoldRollbackGuard, path_to_utf8, validate_empty_or_new_project_root, validate_path_field,
    validate_regular_source_file,
};
use super::metadata::MAX_DESCRIPTION_LEN;
use super::model::{JavaVersionSpec, ProjectKind};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Tamanho máximo permitido em bytes UTF-8 para o nome de pasta de um projeto.
pub const MAX_PROJECT_NAME_LEN: usize = 128;

/// Tamanho máximo permitido em bytes UTF-8 para um pacote base Java.
pub const MAX_JAVA_PACKAGE_LEN: usize = 255;

/// Tipo de item planejado no scaffolding de um projeto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlannedFileKind {
    /// Diretório a ser criado dentro da raiz do projeto.
    Directory,
    /// Arquivo textual UTF-8 gerado deterministicamente em memória.
    TextFile { content: String },
    /// Cópia de arquivo binário existente em disco (ex.: `.jar` para `lib/`).
    BinaryCopy { source: PathBuf },
}

/// Entrada individual do plano em memória de criação de um projeto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub relative_path: PathBuf,
    pub kind: PlannedFileKind,
}

impl PlannedFile {
    pub fn directory(relative_path: impl Into<PathBuf>) -> Self {
        Self {
            relative_path: relative_path.into(),
            kind: PlannedFileKind::Directory,
        }
    }

    pub fn text(relative_path: impl Into<PathBuf>, content: impl Into<String>) -> Self {
        Self {
            relative_path: relative_path.into(),
            kind: PlannedFileKind::TextFile {
                content: content.into(),
            },
        }
    }

    pub fn binary_copy(relative_path: impl Into<PathBuf>, source: impl Into<PathBuf>) -> Self {
        Self {
            relative_path: relative_path.into(),
            kind: PlannedFileKind::BinaryCopy {
                source: source.into(),
            },
        }
    }

    pub const fn is_dir(&self) -> bool {
        matches!(self.kind, PlannedFileKind::Directory)
    }

    pub fn preview_text(&self) -> Option<&str> {
        match &self.kind {
            PlannedFileKind::TextFile { content } => Some(content.as_str()),
            PlannedFileKind::Directory | PlannedFileKind::BinaryCopy { .. } => None,
        }
    }

    /// Representação normalizada com `/` para exibição e comparação determinística em preview.
    pub fn relative_display_path(&self) -> String {
        self.relative_path
            .components()
            .filter_map(|component| match component {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// Contrato desacoplado por provedor de linguagem/template para gerar planos de scaffolding.
pub trait ProjectScaffoldProvider {
    fn kind(&self) -> ProjectKind;
    fn plan_files(&self) -> Result<Vec<PlannedFile>, String>;
}

/// Gera e valida o plano completo em memória (`Vec<PlannedFile>`) sem tocar no disco.
pub fn plan_project_files<P: ProjectScaffoldProvider + ?Sized>(
    provider: &P,
) -> Result<Vec<PlannedFile>, String> {
    let plan = provider.plan_files()?;
    validate_planned_files(&plan)?;
    Ok(plan)
}

/// Planeja e materializa um projeto em disco com validação e rollback seguro.
pub fn scaffold_project<P: ProjectScaffoldProvider + ?Sized>(
    project_root: &Path,
    provider: &P,
) -> Result<Vec<PlannedFile>, String> {
    let plan = plan_project_files(provider)?;
    materialize_project(project_root, &plan)?;
    Ok(plan)
}

/// Valida estritamente um nome de projeto para uso seguro como pasta no Windows e POSIX.
pub fn validate_project_name(name: &str) -> Result<&str, String> {
    if name.trim().is_empty() {
        return Err("O nome do projeto não pode estar vazio.".to_owned());
    }
    if name.trim() != name {
        return Err(format!(
            "O nome do projeto não pode ter espaços nas extremidades: '{name}'."
        ));
    }
    if name.len() > MAX_PROJECT_NAME_LEN {
        return Err(format!(
            "O nome do projeto excede o limite de {MAX_PROJECT_NAME_LEN} bytes."
        ));
    }
    if name == "." || name == ".." || name.contains("..") {
        return Err(format!(
            "O nome do projeto contém sequência de navegação '..' proibida: '{name}'."
        ));
    }
    if name.starts_with('.') || name.ends_with('.') {
        return Err(format!(
            "O nome do projeto não pode começar nem terminar com '.': '{name}'."
        ));
    }
    for ch in name.chars() {
        if ch.is_control() || is_forbidden_filename_char(ch) {
            return Err(format!(
                "O nome do projeto contém caractere inválido '{ch}' em '{name}'."
            ));
        }
    }
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!(
                "O nome do projeto deve ser um único segmento de pasta válido: '{name}'."
            ));
        }
    }
    if is_reserved_windows_name(name) {
        return Err(format!(
            "O nome do projeto usa um identificador reservado do Windows: '{name}'."
        ));
    }
    Ok(name)
}

/// Valida sintaticamente um caminho de pasta destino, rejeitando path traversal (`..`).
pub fn validate_target_dir_syntax(path: &Path) -> Result<(), String> {
    let utf8 = path_to_utf8(path, "pasta destino")?;
    if utf8.trim().is_empty() {
        return Err("A pasta destino do projeto não pode estar vazia.".to_owned());
    }
    if utf8.contains('\r') || utf8.contains('\n') {
        return Err("A pasta destino do projeto contém quebra de linha inválida.".to_owned());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "A pasta destino contém navegação '..' proibida (path traversal): {utf8}."
        ));
    }
    if path.file_name().is_none() {
        return Err(format!(
            "A pasta destino precisa apontar para uma subpasta de projeto válida: {utf8}."
        ));
    }
    Ok(())
}

/// Resolve e valida `<pasta_base>/<nome_do_projeto>` rejeitando path traversal e nomes inválidos.
pub fn resolve_project_root(base_dir: &Path, project_name: &str) -> Result<PathBuf, String> {
    let base_utf8 = path_to_utf8(base_dir, "pasta base")?;
    if base_utf8.trim().is_empty() {
        return Err("A pasta base de projetos não pode estar vazia.".to_owned());
    }
    if base_utf8.contains('\r') || base_utf8.contains('\n') {
        return Err("A pasta base de projetos contém quebra de linha inválida.".to_owned());
    }
    if base_dir
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "A pasta base contém navegação '..' proibida (path traversal): {base_utf8}."
        ));
    }
    let valid_name = validate_project_name(project_name)?;
    let root = base_dir.join(valid_name);
    validate_target_dir_syntax(&root)?;
    Ok(root)
}

/// Valida um pacote base Java (ex.: `com.gemini.inc`), garantindo identificadores Java válidos
/// e segmentos seguros para criação de subpastas no sistema de arquivos.
pub fn validate_java_package(package: &str) -> Result<Vec<&str>, String> {
    if package.trim().is_empty() {
        return Err("O pacote base Java não pode estar vazio.".to_owned());
    }
    if package.trim() != package {
        return Err(format!(
            "O pacote base Java não pode conter espaços nas extremidades: '{package}'."
        ));
    }
    if package.len() > MAX_JAVA_PACKAGE_LEN {
        return Err(format!(
            "O pacote base Java excede o limite de {MAX_JAVA_PACKAGE_LEN} bytes."
        ));
    }
    if package.starts_with('.') || package.ends_with('.') || package.contains("..") {
        return Err(format!(
            "Pacote base Java malformado (ponto inicial, final ou consecutivo): '{package}'."
        ));
    }

    let mut segments = Vec::new();
    for segment in package.split('.') {
        validate_java_package_segment(segment, package)?;
        segments.push(segment);
    }
    Ok(segments)
}

fn validate_java_package_segment(segment: &str, full_package: &str) -> Result<(), String> {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return Err(format!(
            "Pacote base Java contém segmento vazio: '{full_package}'."
        ));
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return Err(format!(
            "Segmento inválido '{segment}' no pacote '{full_package}': deve iniciar com letra ASCII, '_' ou '$'."
        ));
    }
    for ch in chars {
        if !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '$') {
            return Err(format!(
                "Segmento '{segment}' no pacote '{full_package}' contém caractere inválido '{ch}'."
            ));
        }
    }
    if segment == "_" || is_java_keyword_or_literal(segment) {
        return Err(format!(
            "Segmento '{segment}' no pacote '{full_package}' é uma palavra reservada do Java."
        ));
    }
    if is_reserved_windows_name(segment) {
        return Err(format!(
            "Segmento '{segment}' no pacote '{full_package}' é um nome de dispositivo reservado do Windows."
        ));
    }
    Ok(())
}

/// Valida que todos os itens de um plano têm caminhos relativos estritos e sem conflitos.
pub fn validate_planned_files(plan: &[PlannedFile]) -> Result<(), String> {
    let mut seen_dirs = HashSet::new();
    let mut seen_files = HashSet::new();

    for item in plan {
        let key = validate_planned_relative_path(&item.relative_path)?;
        if let PlannedFileKind::BinaryCopy { source } = &item.kind {
            validate_path_field(source, "origem de cópia binária", true)?;
        }
        if item.is_dir() {
            if seen_files.contains(&key) {
                return Err(format!(
                    "Conflito no plano de scaffolding: '{key}' foi declarado como arquivo e pasta."
                ));
            }
            if !seen_dirs.insert(key.clone()) {
                return Err(format!(
                    "Diretório duplicado no plano de scaffolding: '{key}'."
                ));
            }
        } else {
            if seen_dirs.contains(&key) {
                return Err(format!(
                    "Conflito no plano de scaffolding: '{key}' foi declarado como pasta e arquivo."
                ));
            }
            if !seen_files.insert(key.clone()) {
                return Err(format!(
                    "Arquivo duplicado no plano de scaffolding: '{key}'."
                ));
            }
        }
    }

    Ok(())
}

fn validate_planned_relative_path(path: &Path) -> Result<String, String> {
    let utf8 = path_to_utf8(path, "caminho relativo planejado")?;
    if utf8.trim().is_empty() || utf8.contains('\r') || utf8.contains('\n') {
        return Err(format!("Caminho relativo planejado inválido: '{utf8}'."));
    }

    let mut segments = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let seg = part
                    .to_str()
                    .ok_or_else(|| format!("Segmento não-UTF-8 no caminho planejado: '{utf8}'."))?;
                if seg.is_empty()
                    || seg == "."
                    || seg == ".."
                    || seg.ends_with('.')
                    || seg.trim() != seg
                    || seg
                        .chars()
                        .any(|ch| ch.is_control() || is_forbidden_filename_char(ch))
                    || is_reserved_windows_name(seg)
                {
                    return Err(format!(
                        "Segmento inseguro '{seg}' no caminho planejado '{utf8}'."
                    ));
                }
                segments.push(seg.to_owned());
            }
            Component::Prefix(_)
            | Component::RootDir
            | Component::ParentDir
            | Component::CurDir => {
                return Err(format!(
                    "Caminho planejado deve ser estritamente relativo sem '.', '..' ou raiz: '{utf8}'."
                ));
            }
        }
    }

    if segments.is_empty() {
        return Err("Caminho relativo planejado não pode estar vazio.".to_owned());
    }
    Ok(segments.join("/"))
}

/// Materializa `plan` em `project_root` com validação de pasta vazia, pré-validação de origens
/// binárias e rollback automático caso ocorra qualquer erro parcial durante a gravação.
pub fn materialize_project(project_root: &Path, plan: &[PlannedFile]) -> Result<(), String> {
    materialize_project_inner(project_root, plan, None)
}

#[cfg(test)]
pub(super) fn materialize_project_failing_after(
    project_root: &Path,
    plan: &[PlannedFile],
    fail_after_writes: usize,
) -> Result<(), String> {
    materialize_project_inner(project_root, plan, Some(fail_after_writes))
}

fn materialize_project_inner(
    project_root: &Path,
    plan: &[PlannedFile],
    fail_after_writes: Option<usize>,
) -> Result<(), String> {
    validate_target_dir_syntax(project_root)?;
    validate_planned_files(plan)?;
    let root_preexisted = validate_empty_or_new_project_root(project_root)?;
    prevalidate_binary_sources(plan)?;

    let mut guard = ScaffoldRollbackGuard::default();
    if !root_preexisted {
        guard.create_dir_chain(project_root)?;
    }

    let mut completed_writes = 0usize;
    let outcome = (|| -> Result<(), String> {
        for item in plan {
            let target = project_root.join(&item.relative_path);
            match &item.kind {
                PlannedFileKind::Directory => {
                    guard.create_dir_chain(&target)?;
                    if item.relative_path == Path::new(".black-hole") {
                        crate::runtime::mark_directory_hidden(&target);
                    }
                }
                PlannedFileKind::TextFile { content } => {
                    if let Some(fail_at) = fail_after_writes
                        && completed_writes >= fail_at
                    {
                        return Err("Falha simulada durante gravação de arquivo.".to_owned());
                    }
                    guard.write_new_file(&target, content.as_bytes())?;
                    completed_writes += 1;
                }
                PlannedFileKind::BinaryCopy { source } => {
                    if let Some(fail_at) = fail_after_writes
                        && completed_writes >= fail_at
                    {
                        return Err("Falha simulada durante cópia de binário.".to_owned());
                    }
                    guard.copy_new_binary(source, &target)?;
                    completed_writes += 1;
                }
            }
        }
        Ok(())
    })();

    match outcome {
        Ok(()) => {
            guard.commit();
            Ok(())
        }
        Err(error) => {
            guard.rollback();
            Err(error)
        }
    }
}

fn prevalidate_binary_sources(plan: &[PlannedFile]) -> Result<(), String> {
    for item in plan {
        if let PlannedFileKind::BinaryCopy { source } = &item.kind {
            validate_regular_source_file(source)?;
        }
    }
    Ok(())
}

pub(super) fn normalize_description(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(text) = raw else {
        return Ok(None);
    };
    if text.contains('\0') {
        return Err("A descrição do projeto contém byte NUL inválido.".to_owned());
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_DESCRIPTION_LEN {
        return Err(format!(
            "A descrição do projeto excede o limite de {MAX_DESCRIPTION_LEN} bytes."
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(super) fn render_standard_main_java(base_package: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(pkg) = base_package {
        out.push_str(&format!("package {pkg};\n\n"));
    }
    out.push_str(
        "public class Main {\n    public static void main(String[] args) {\n        System.out.println(\"Hello, World!\");\n    }\n}\n",
    );
    out
}

pub(super) fn render_project_readme(
    project_name: &str,
    description: Option<&str>,
    java_version: JavaVersionSpec,
) -> String {
    match description {
        Some(desc) => format!("# {project_name}\n\n{desc}\n"),
        None => format!(
            "# {project_name}\n\nProjeto criado na Black Hole IDE ({}).\n",
            java_version.display_label()
        ),
    }
}

pub(super) fn is_forbidden_filename_char(ch: char) -> bool {
    matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

pub(super) fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn is_java_keyword_or_literal(segment: &str) -> bool {
    matches!(
        segment,
        "abstract"
            | "assert"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extends"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "instanceof"
            | "int"
            | "interface"
            | "long"
            | "native"
            | "new"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "short"
            | "static"
            | "strictfp"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "try"
            | "void"
            | "volatile"
            | "while"
            | "true"
            | "false"
            | "null"
    )
}
