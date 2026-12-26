use super::fs_io::{path_to_utf8, validate_path_field};
use super::metadata::{MAX_CLASSPATH_ENTRIES, MAX_DESCRIPTION_LEN, serialize_project_metadata};
use super::model::{
    ClasspathEntry, ClasspathEntryKind, JavaVersionSpec, ProjectCreationMode, ProjectKind,
    ProjectMetadata,
};
use super::scaffold::{
    PlannedFile, ProjectScaffoldProvider, is_forbidden_filename_char, is_reserved_windows_name,
    validate_java_package, validate_project_name,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Configuração completa para geração de projetos Java (Simples ou Avançado).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaProjectConfig {
    pub project_name: String,
    pub mode: ProjectCreationMode,
    pub java_version: JavaVersionSpec,
    pub jdk_home: Option<PathBuf>,
    pub create_main_class: bool,
    pub description: Option<String>,
    pub base_package: Option<String>,
    pub classpath: Vec<ClasspathEntry>,
    pub create_gitignore: bool,
    pub create_readme: bool,
}

impl JavaProjectConfig {
    /// Cria configuração padrão de projeto **Java Simples** (com `Main.java` habilitada).
    pub fn simple(project_name: impl Into<String>, java_version: JavaVersionSpec) -> Self {
        Self {
            project_name: project_name.into(),
            mode: ProjectCreationMode::Simple,
            java_version,
            jdk_home: None,
            create_main_class: true,
            description: None,
            base_package: None,
            classpath: Vec::new(),
            create_gitignore: false,
            create_readme: false,
        }
    }

    /// Cria configuração padrão de projeto **Java Avançado** (com `.gitignore` e `README.md`).
    pub fn advanced(project_name: impl Into<String>, java_version: JavaVersionSpec) -> Self {
        Self {
            project_name: project_name.into(),
            mode: ProjectCreationMode::Advanced,
            java_version,
            jdk_home: None,
            create_main_class: true,
            description: None,
            base_package: None,
            classpath: Vec::new(),
            create_gitignore: true,
            create_readme: true,
        }
    }

    /// Resolve os metadados finais de `.black-hole/project.dat` e o plano de arquivos
    /// mantendo fidelidade exata entre preview em memória e materialização em disco.
    pub fn build_plan_and_metadata(&self) -> Result<(Vec<PlannedFile>, ProjectMetadata), String> {
        let project_name = validate_project_name(&self.project_name)?;
        if let Some(jdk_home) = self.jdk_home.as_deref() {
            validate_path_field(jdk_home, "jdk_home", false)?;
        }

        let mut metadata = ProjectMetadata::new(ProjectKind::Java, self.java_version);
        metadata.jdk_home = self.jdk_home.clone();

        let mut package_segments: Option<Vec<&str>> = None;
        let mut package_dotted: Option<&str> = None;
        let mut lib_copies: Vec<PlannedFile> = Vec::new();
        let mut create_gitignore = false;
        let mut create_readme = false;

        if self.mode == ProjectCreationMode::Advanced {
            metadata.description = normalize_description(self.description.as_deref())?;

            if let Some(raw_pkg) = self.base_package.as_deref() {
                let segments = validate_java_package(raw_pkg)?;
                package_segments = Some(segments);
                package_dotted = Some(raw_pkg);
            }

            let resolved_cp = resolve_advanced_classpath(&self.classpath)?;
            metadata.classpath = resolved_cp.metadata_entries;
            lib_copies = resolved_cp.lib_copies;
            create_gitignore = self.create_gitignore;
            create_readme = self.create_readme;
        }

        let mut plan = Vec::new();
        let src_dir = PathBuf::from("src");
        plan.push(PlannedFile::directory(src_dir.clone()));

        let code_dir = if let Some(segments) = package_segments {
            let mut pkg_dir = src_dir;
            for segment in segments {
                pkg_dir.push(segment);
                plan.push(PlannedFile::directory(pkg_dir.clone()));
            }
            pkg_dir
        } else {
            src_dir
        };

        if self.create_main_class {
            let main_path = code_dir.join("Main.java");
            plan.push(PlannedFile::text(
                main_path,
                render_main_java(package_dotted),
            ));
        }

        if !lib_copies.is_empty() {
            plan.push(PlannedFile::directory("lib"));
            plan.extend(lib_copies);
        }

        if create_gitignore {
            plan.push(PlannedFile::text(".gitignore", render_java_gitignore()));
        }

        if create_readme {
            plan.push(PlannedFile::text(
                "README.md",
                render_readme(
                    project_name,
                    metadata.description.as_deref(),
                    self.java_version,
                ),
            ));
        }

        plan.push(PlannedFile::directory(".black-hole"));
        plan.push(PlannedFile::text(".black-hole/.gitignore", "*\n"));

        let serialized_metadata = serialize_project_metadata(&metadata)?;
        plan.push(PlannedFile::text(
            ".black-hole/project.dat",
            serialized_metadata,
        ));

        Ok((plan, metadata))
    }
}

impl ProjectScaffoldProvider for JavaProjectConfig {
    fn kind(&self) -> ProjectKind {
        ProjectKind::Java
    }

    fn plan_files(&self) -> Result<Vec<PlannedFile>, String> {
        let (plan, _) = self.build_plan_and_metadata()?;
        Ok(plan)
    }
}

struct ResolvedClasspath {
    metadata_entries: Vec<ClasspathEntry>,
    lib_copies: Vec<PlannedFile>,
}

fn resolve_advanced_classpath(entries: &[ClasspathEntry]) -> Result<ResolvedClasspath, String> {
    if entries.len() > MAX_CLASSPATH_ENTRIES {
        return Err(format!(
            "O classpath excede o limite máximo de {MAX_CLASSPATH_ENTRIES} entradas."
        ));
    }

    let mut metadata_entries = Vec::new();
    let mut lib_copies = Vec::new();
    let mut seen_inputs: HashSet<(ClasspathEntryKind, String)> = HashSet::new();
    let mut claimed_lib_names: HashSet<String> = HashSet::new();

    for (index, entry) in entries.iter().enumerate() {
        let field = format!("classpath.{index}.path");
        validate_path_field(&entry.path, &field, true)?;
        let utf8 = path_to_utf8(&entry.path, &field)?;
        let dedup_key = (entry.kind, normalize_dedup_key(utf8));
        if !seen_inputs.insert(dedup_key) {
            continue;
        }

        match entry.kind {
            ClasspathEntryKind::CopyToLib => {
                let target_rel = allocate_lib_destination(&entry.path, &mut claimed_lib_names)?;
                lib_copies.push(PlannedFile::binary_copy(
                    target_rel.clone(),
                    entry.path.clone(),
                ));
                metadata_entries.push(ClasspathEntry::new(
                    ClasspathEntryKind::CopyToLib,
                    target_rel,
                ));
            }
            ClasspathEntryKind::Reference | ClasspathEntryKind::WorkspaceLib => {
                metadata_entries.push(entry.clone());
            }
        }
    }

    Ok(ResolvedClasspath {
        metadata_entries,
        lib_copies,
    })
}

fn allocate_lib_destination(
    source: &Path,
    claimed_names: &mut HashSet<String>,
) -> Result<PathBuf, String> {
    let raw_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            format!(
                "Entrada CopyToLib precisa apontar para um arquivo .jar válido: {}.",
                source.display()
            )
        })?;

    if raw_name.trim() != raw_name
        || raw_name.starts_with('.')
        || raw_name.ends_with('.')
        || raw_name
            .chars()
            .any(|ch| ch.is_control() || is_forbidden_filename_char(ch))
        || is_reserved_windows_name(raw_name)
    {
        return Err(format!(
            "Nome de arquivo JAR inválido para cópia em lib/: '{raw_name}'."
        ));
    }

    let is_jar = Path::new(raw_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"));
    if !is_jar {
        return Err(format!(
            "Modo CopyToLib aceita apenas arquivos .jar (recebido '{}').",
            source.display()
        ));
    }

    let candidate_key = raw_name.to_ascii_lowercase();
    if claimed_names.insert(candidate_key) {
        return Ok(PathBuf::from("lib").join(raw_name));
    }

    let stem = Path::new(raw_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("library");
    for suffix in 2..10_000u32 {
        let disambiguated = format!("{stem}-{suffix}.jar");
        if claimed_names.insert(disambiguated.to_ascii_lowercase()) {
            return Ok(PathBuf::from("lib").join(disambiguated));
        }
    }

    Err(format!(
        "Muitas colisões de nome ao copiar '{}' para lib/.",
        raw_name
    ))
}

fn normalize_dedup_key(raw: &str) -> String {
    #[cfg(windows)]
    {
        raw.trim().replace('/', "\\").to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.trim().to_owned()
    }
}

fn normalize_description(raw: Option<&str>) -> Result<Option<String>, String> {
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

fn render_main_java(base_package: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(pkg) = base_package {
        out.push_str(&format!("package {pkg};\n\n"));
    }
    out.push_str(
        "public class Main {\n    public static void main(String[] args) {\n        System.out.println(\"Hello, World!\");\n    }\n}\n",
    );
    out
}

fn render_java_gitignore() -> String {
    "# Black Hole IDE\n.black-hole/\n\n# Artefatos compilados Java\n*.class\n*.war\n*.ear\nout/\nbuild/\ntarget/\n\n# Logs da JVM\nhs_err_pid*.log\nreplay_pid*.log\n*.log\n"
        .to_owned()
}

fn render_readme(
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
