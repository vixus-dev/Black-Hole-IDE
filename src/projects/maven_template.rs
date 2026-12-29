use super::fs_io::validate_path_field;
use super::maven_catalog::{
    LOMBOK_VERSION, MAVEN_COMPILER_PLUGIN_VERSION, MAVEN_SUREFIRE_PLUGIN_VERSION,
    MavenCompatibilityIssue, MavenCoordinate, MavenSpecialEffect, SPRING_BOOT_PARENT_VERSION,
    resolve_catalog_modules, validate_maven_coordinate_part, validate_maven_module_compatibility,
    validate_maven_version,
};
use super::metadata::serialize_project_metadata;
use super::model::{JavaVersionSpec, ProjectCreationMode, ProjectKind, ProjectMetadata};
use super::scaffold::{
    PlannedFile, ProjectScaffoldProvider, normalize_description, render_project_readme,
    render_standard_main_java, validate_java_package, validate_project_name,
};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;

/// `groupId` padrão aplicado no `pom.xml` quando nenhum grupo explícito é informado.
pub const DEFAULT_MAVEN_GROUP_ID: &str = "com.example";

/// Versão padrão inicial de projetos Maven recém-criados.
pub const DEFAULT_MAVEN_VERSION: &str = "0.0.1-SNAPSHOT";

/// Configuração completa para geração de projetos Maven (Simples ou Avançado).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MavenProjectConfig {
    pub project_name: String,
    pub mode: ProjectCreationMode,
    pub java_version: JavaVersionSpec,
    pub jdk_home: Option<PathBuf>,
    pub create_main_class: bool,
    pub group_id: Option<String>,
    pub artifact_id: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub selected_modules: Vec<String>,
    pub manual_dependencies: Vec<MavenCoordinate>,
    pub create_gitignore: bool,
    pub create_readme: bool,
}

impl MavenProjectConfig {
    /// Cria configuração padrão de projeto **Maven Simples** (`Main.java` habilitada e defaults).
    pub fn simple(project_name: impl Into<String>, java_version: JavaVersionSpec) -> Self {
        Self {
            project_name: project_name.into(),
            mode: ProjectCreationMode::Simple,
            java_version,
            jdk_home: None,
            create_main_class: true,
            group_id: None,
            artifact_id: None,
            version: None,
            description: None,
            selected_modules: Vec::new(),
            manual_dependencies: Vec::new(),
            create_gitignore: false,
            create_readme: false,
        }
    }

    /// Cria configuração padrão de projeto **Maven Avançado** (`.gitignore`, `README.md`, `0.0.1-SNAPSHOT`).
    pub fn advanced(project_name: impl Into<String>, java_version: JavaVersionSpec) -> Self {
        Self {
            project_name: project_name.into(),
            mode: ProjectCreationMode::Advanced,
            java_version,
            jdk_home: None,
            create_main_class: true,
            group_id: None,
            artifact_id: None,
            version: Some(DEFAULT_MAVEN_VERSION.to_owned()),
            description: None,
            selected_modules: Vec::new(),
            manual_dependencies: Vec::new(),
            create_gitignore: true,
            create_readme: true,
        }
    }

    /// Verifica incompatibilidades entre os módulos selecionados e a versão Java configurada.
    pub fn check_compatibility(&self) -> Vec<MavenCompatibilityIssue> {
        if self.mode == ProjectCreationMode::Simple {
            return Vec::new();
        }
        validate_maven_module_compatibility(&self.selected_modules, self.java_version)
    }

    /// Renderiza o conteúdo do `pom.xml` em memória sem gravar nada em disco (ideal para preview).
    pub fn preview_pom_xml(&self) -> Result<String, String> {
        let resolved = self.resolve()?;
        Ok(render_pom_xml(&resolved))
    }

    /// Resolve os metadados finais de `.black-hole/project.dat` e o plano completo em memória
    /// mantendo fidelidade exata entre preview e materialização em disco.
    pub fn build_plan_and_metadata(&self) -> Result<(Vec<PlannedFile>, ProjectMetadata), String> {
        let resolved = self.resolve()?;
        let mut metadata = ProjectMetadata::new(ProjectKind::Maven, self.java_version);
        metadata.jdk_home = self.jdk_home.clone();
        metadata.description = resolved.description.clone();

        let mut plan = Vec::new();
        plan.push(PlannedFile::directory("src"));
        plan.push(PlannedFile::directory("src/main"));
        let main_java_root = PathBuf::from("src/main/java");
        plan.push(PlannedFile::directory(main_java_root.clone()));

        let main_code_dir = push_package_directories(
            &mut plan,
            main_java_root,
            resolved.package_segments.as_deref(),
        );

        if self.create_main_class {
            let main_content = if resolved.effects.has_spring_boot {
                render_spring_boot_main_java(resolved.package_dotted)
            } else {
                render_standard_main_java(resolved.package_dotted)
            };
            plan.push(PlannedFile::text(
                main_code_dir.join("Main.java"),
                main_content,
            ));
        }

        plan.push(PlannedFile::directory("src/main/resources"));
        if resolved.effects.has_spring_boot {
            plan.push(PlannedFile::text(
                "src/main/resources/application.properties",
                render_application_properties(&resolved.artifact_id),
            ));
        }

        if resolved.effects.has_testing {
            plan.push(PlannedFile::directory("src/test"));
            let test_java_root = PathBuf::from("src/test/java");
            plan.push(PlannedFile::directory(test_java_root.clone()));
            let _ = push_package_directories(
                &mut plan,
                test_java_root,
                resolved.package_segments.as_deref(),
            );
        }

        plan.push(PlannedFile::text("pom.xml", render_pom_xml(&resolved)));

        if resolved.effects.has_dotenv {
            plan.push(PlannedFile::text(
                ".env.example",
                "# Variáveis de ambiente locais (copie ou preencha em .env)\nAPP_ENV=development\n",
            ));
            plan.push(PlannedFile::text(".env", ""));
        }

        if resolved.create_full_gitignore {
            plan.push(PlannedFile::text(
                ".gitignore",
                render_maven_gitignore(resolved.effects.has_dotenv),
            ));
        } else if resolved.effects.has_dotenv {
            plan.push(PlannedFile::text(".gitignore", ".env\n"));
        }

        if resolved.create_readme {
            plan.push(PlannedFile::text(
                "README.md",
                render_project_readme(
                    resolved.project_name,
                    resolved.description.as_deref(),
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

    fn resolve(&self) -> Result<ResolvedMavenPlan<'_>, String> {
        let project_name = validate_project_name(&self.project_name)?;
        if let Some(jdk_home) = self.jdk_home.as_deref() {
            validate_path_field(jdk_home, "jdk_home", false)?;
        }

        if self.mode == ProjectCreationMode::Simple {
            return Ok(ResolvedMavenPlan {
                project_name,
                java_version: self.java_version,
                group_id: DEFAULT_MAVEN_GROUP_ID.to_owned(),
                artifact_id: slugify_maven_artifact_id(project_name),
                version: DEFAULT_MAVEN_VERSION.to_owned(),
                description: None,
                package_segments: None,
                package_dotted: None,
                dependencies: Vec::new(),
                effects: ActiveEffects::default(),
                create_full_gitignore: false,
                create_readme: false,
            });
        }

        let description = normalize_description(self.description.as_deref())?;

        let (group_id, package_segments, package_dotted) = match self.group_id.as_deref() {
            Some(raw_group) => {
                let segments = validate_java_package(raw_group)?
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                (raw_group.to_owned(), Some(segments), Some(raw_group))
            }
            None => (DEFAULT_MAVEN_GROUP_ID.to_owned(), None, None),
        };

        let artifact_id = match self.artifact_id.as_deref() {
            Some(raw_artifact) => {
                validate_maven_coordinate_part(raw_artifact, "artifactId")?.to_owned()
            }
            None => slugify_maven_artifact_id(project_name),
        };

        let version = match self.version.as_deref() {
            Some(raw_version) => validate_maven_version(raw_version)?.to_owned(),
            None => DEFAULT_MAVEN_VERSION.to_owned(),
        };

        let modules = resolve_catalog_modules(&self.selected_modules)?;
        let mut effects = ActiveEffects::default();
        let mut dependencies = Vec::new();
        let mut seen_coords: HashSet<(String, String)> = HashSet::new();

        for module in modules {
            for effect in module.effects {
                match effect {
                    MavenSpecialEffect::LombokAnnotationProcessor => {
                        effects.has_lombok = true;
                    }
                    MavenSpecialEffect::DotenvFiles => {
                        effects.has_dotenv = true;
                    }
                    MavenSpecialEffect::SpringBootApp => {
                        effects.has_spring_boot = true;
                    }
                    MavenSpecialEffect::TestingLayout => {
                        effects.has_testing = true;
                    }
                }
            }
            for dep in module.dependencies {
                let coord = dep.to_coordinate();
                let key = (
                    coord.group_id.to_ascii_lowercase(),
                    coord.artifact_id.to_ascii_lowercase(),
                );
                if seen_coords.insert(key) {
                    dependencies.push(coord);
                }
            }
        }

        for coord in &self.manual_dependencies {
            coord.validate()?;
            let key = (
                coord.group_id.to_ascii_lowercase(),
                coord.artifact_id.to_ascii_lowercase(),
            );
            if seen_coords.insert(key) {
                dependencies.push(coord.clone());
            }
        }

        Ok(ResolvedMavenPlan {
            project_name,
            java_version: self.java_version,
            group_id,
            artifact_id,
            version,
            description,
            package_segments,
            package_dotted,
            dependencies,
            effects,
            create_full_gitignore: self.create_gitignore,
            create_readme: self.create_readme,
        })
    }
}

impl ProjectScaffoldProvider for MavenProjectConfig {
    fn kind(&self) -> ProjectKind {
        ProjectKind::Maven
    }

    fn plan_files(&self) -> Result<Vec<PlannedFile>, String> {
        let (plan, _) = self.build_plan_and_metadata()?;
        Ok(plan)
    }
}

#[derive(Default)]
struct ActiveEffects {
    has_lombok: bool,
    has_dotenv: bool,
    has_spring_boot: bool,
    has_testing: bool,
}

impl ActiveEffects {
    const fn has_plugins(&self) -> bool {
        self.has_lombok || self.has_testing || self.has_spring_boot
    }
}

struct ResolvedMavenPlan<'a> {
    project_name: &'a str,
    java_version: JavaVersionSpec,
    group_id: String,
    artifact_id: String,
    version: String,
    description: Option<String>,
    package_segments: Option<Vec<String>>,
    package_dotted: Option<&'a str>,
    dependencies: Vec<MavenCoordinate>,
    effects: ActiveEffects,
    create_full_gitignore: bool,
    create_readme: bool,
}

/// Converte um nome livre de projeto em um `artifactId` Maven ASCII válido e seguro.
pub fn slugify_maven_artifact_id(project_name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;

    for ch in project_name.chars() {
        let mapped = fold_latin_char(ch);
        if mapped.is_ascii_alphanumeric() || mapped == '.' || mapped == '_' {
            if mapped == '.' && slug.ends_with('.') {
                continue;
            }
            slug.push(mapped.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }

    let trimmed = slug.trim_matches(['-', '.']);
    let mut clean = trimmed.to_owned();
    if clean.len() > 128 {
        clean.truncate(128);
        clean = clean.trim_end_matches(['-', '.']).to_owned();
    }

    if clean.is_empty()
        || !clean
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
    {
        return "maven-app".to_owned();
    }
    clean
}

/// Escapa caracteres especiais XML em texto de elemento (`&`, `<`, `>`, `"`, `'`) e remove
/// caracteres de controle inválidos no padrão XML 1.0.
pub fn escape_xml_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn sanitize_xml_comment(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\t'))
        .collect();
    while out.contains("--") {
        out = out.replace("--", "- -");
    }
    out
}

fn fold_latin_char(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

fn push_package_directories(
    plan: &mut Vec<PlannedFile>,
    mut root: PathBuf,
    segments: Option<&[String]>,
) -> PathBuf {
    if let Some(parts) = segments {
        for segment in parts {
            root.push(segment);
            plan.push(PlannedFile::directory(root.clone()));
        }
    }
    root
}

fn render_pom_xml(plan: &ResolvedMavenPlan<'_>) -> String {
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<project xmlns=\"http://maven.apache.org/POM/4.0.0\"\n");
    xml.push_str("         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"\n");
    xml.push_str("         xsi:schemaLocation=\"http://maven.apache.org/POM/4.0.0 https://maven.apache.org/xsd/maven-4.0.0.xsd\">\n");
    xml.push_str("    <modelVersion>4.0.0</modelVersion>\n\n");

    if plan.effects.has_spring_boot {
        xml.push_str("    <parent>\n");
        xml.push_str("        <groupId>org.springframework.boot</groupId>\n");
        xml.push_str("        <artifactId>spring-boot-starter-parent</artifactId>\n");
        let _ = writeln!(
            xml,
            "        <version>{SPRING_BOOT_PARENT_VERSION}</version>"
        );
        xml.push_str("        <relativePath/>\n");
        xml.push_str("    </parent>\n\n");
    }

    let _ = writeln!(
        xml,
        "    <groupId>{}</groupId>",
        escape_xml_text(&plan.group_id)
    );
    let _ = writeln!(
        xml,
        "    <artifactId>{}</artifactId>",
        escape_xml_text(&plan.artifact_id)
    );
    let _ = writeln!(
        xml,
        "    <version>{}</version>",
        escape_xml_text(&plan.version)
    );
    let _ = writeln!(
        xml,
        "    <name>{}</name>",
        escape_xml_text(plan.project_name)
    );
    if let Some(desc) = plan.description.as_deref() {
        let _ = writeln!(
            xml,
            "    <description>{}</description>",
            escape_xml_text(desc)
        );
    }

    xml.push_str("\n    <properties>\n");
    xml.push_str("        <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>\n");
    if plan.java_version.major <= 8 {
        let ver = plan.java_version.maven_compiler_version();
        let _ = writeln!(
            xml,
            "        <maven.compiler.source>{ver}</maven.compiler.source>"
        );
        let _ = writeln!(
            xml,
            "        <maven.compiler.target>{ver}</maven.compiler.target>"
        );
    } else {
        let release = plan.java_version.javac_release_arg();
        if plan.effects.has_spring_boot {
            let _ = writeln!(xml, "        <java.version>{release}</java.version>");
        }
        let _ = writeln!(
            xml,
            "        <maven.compiler.release>{release}</maven.compiler.release>"
        );
    }
    xml.push_str("    </properties>\n");

    if !plan.dependencies.is_empty() {
        xml.push_str("\n    <dependencies>\n");
        for dep in &plan.dependencies {
            if let Some(desc) = dep
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let _ = writeln!(xml, "        <!-- {} -->", sanitize_xml_comment(desc));
            }
            xml.push_str("        <dependency>\n");
            let _ = writeln!(
                xml,
                "            <groupId>{}</groupId>",
                escape_xml_text(&dep.group_id)
            );
            let _ = writeln!(
                xml,
                "            <artifactId>{}</artifactId>",
                escape_xml_text(&dep.artifact_id)
            );
            if let Some(ver) = dep.version.as_deref() {
                let _ = writeln!(
                    xml,
                    "            <version>{}</version>",
                    escape_xml_text(ver)
                );
            }
            if let Some(scope) = dep.scope.xml_scope() {
                let _ = writeln!(xml, "            <scope>{scope}</scope>");
            }
            if dep.optional {
                xml.push_str("            <optional>true</optional>\n");
            }
            xml.push_str("        </dependency>\n");
        }
        xml.push_str("    </dependencies>\n");
    }

    if plan.effects.has_plugins() {
        xml.push_str("\n    <build>\n        <plugins>\n");
        if plan.effects.has_lombok {
            xml.push_str("            <plugin>\n");
            xml.push_str("                <groupId>org.apache.maven.plugins</groupId>\n");
            xml.push_str("                <artifactId>maven-compiler-plugin</artifactId>\n");
            let _ = writeln!(
                xml,
                "                <version>{MAVEN_COMPILER_PLUGIN_VERSION}</version>"
            );
            xml.push_str("                <configuration>\n");
            xml.push_str("                    <annotationProcessorPaths>\n");
            xml.push_str("                        <path>\n");
            xml.push_str("                            <groupId>org.projectlombok</groupId>\n");
            xml.push_str("                            <artifactId>lombok</artifactId>\n");
            let _ = writeln!(
                xml,
                "                            <version>{LOMBOK_VERSION}</version>"
            );
            xml.push_str("                        </path>\n");
            xml.push_str("                    </annotationProcessorPaths>\n");
            xml.push_str("                </configuration>\n");
            xml.push_str("            </plugin>\n");
        }
        if plan.effects.has_testing {
            xml.push_str("            <plugin>\n");
            xml.push_str("                <groupId>org.apache.maven.plugins</groupId>\n");
            xml.push_str("                <artifactId>maven-surefire-plugin</artifactId>\n");
            let _ = writeln!(
                xml,
                "                <version>{MAVEN_SUREFIRE_PLUGIN_VERSION}</version>"
            );
            xml.push_str("            </plugin>\n");
        }
        if plan.effects.has_spring_boot {
            xml.push_str("            <plugin>\n");
            xml.push_str("                <groupId>org.springframework.boot</groupId>\n");
            xml.push_str("                <artifactId>spring-boot-maven-plugin</artifactId>\n");
            xml.push_str("            </plugin>\n");
        }
        xml.push_str("        </plugins>\n    </build>\n");
    }

    xml.push_str("</project>\n");
    xml
}

fn render_spring_boot_main_java(base_package: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(pkg) = base_package {
        let _ = writeln!(out, "package {pkg};\n");
    }
    out.push_str("import org.springframework.boot.SpringApplication;\n");
    out.push_str("import org.springframework.boot.autoconfigure.SpringBootApplication;\n\n");
    out.push_str("@SpringBootApplication\n");
    out.push_str("public class Main {\n");
    out.push_str("    public static void main(String[] args) {\n");
    out.push_str("        SpringApplication.run(Main.class, args);\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn render_application_properties(artifact_id: &str) -> String {
    format!("spring.application.name={artifact_id}\n")
}

fn render_maven_gitignore(include_dotenv: bool) -> String {
    let mut out = String::from(
        "# Black Hole IDE\n.black-hole/\n\n# Artefatos Maven e Java\ntarget/\n*.class\n*.war\n*.ear\n\n# Logs da JVM\nhs_err_pid*.log\nreplay_pid*.log\n*.log\n",
    );
    if include_dotenv {
        out.push_str("\n# Variáveis de ambiente locais\n.env\n");
    }
    out
}
