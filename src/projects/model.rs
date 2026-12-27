use std::fmt;
use std::path::PathBuf;

/// Versão atual do schema do arquivo `.black-hole/project.dat`.
pub const PROJECT_METADATA_SCHEMA_VERSION: u32 = 1;

/// Menor versão major de Java suportada na seleção de projetos (`1.8`).
pub const MIN_SUPPORTED_JAVA_MAJOR: u16 = 8;

/// Maior versão major de Java suportada na seleção de projetos (`26`).
pub const MAX_SUPPORTED_JAVA_MAJOR: u16 = 26;

/// Especificação fixa de uma versão Java suportada pela IDE (`1.8` até `26`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JavaVersionSpec {
    pub major: u16,
    pub is_lts: bool,
}

impl JavaVersionSpec {
    pub const JAVA_8: Self = Self {
        major: 8,
        is_lts: true,
    };
    pub const JAVA_9: Self = Self {
        major: 9,
        is_lts: false,
    };
    pub const JAVA_10: Self = Self {
        major: 10,
        is_lts: false,
    };
    pub const JAVA_11: Self = Self {
        major: 11,
        is_lts: true,
    };
    pub const JAVA_12: Self = Self {
        major: 12,
        is_lts: false,
    };
    pub const JAVA_13: Self = Self {
        major: 13,
        is_lts: false,
    };
    pub const JAVA_14: Self = Self {
        major: 14,
        is_lts: false,
    };
    pub const JAVA_15: Self = Self {
        major: 15,
        is_lts: false,
    };
    pub const JAVA_16: Self = Self {
        major: 16,
        is_lts: false,
    };
    pub const JAVA_17: Self = Self {
        major: 17,
        is_lts: true,
    };
    pub const JAVA_18: Self = Self {
        major: 18,
        is_lts: false,
    };
    pub const JAVA_19: Self = Self {
        major: 19,
        is_lts: false,
    };
    pub const JAVA_20: Self = Self {
        major: 20,
        is_lts: false,
    };
    pub const JAVA_21: Self = Self {
        major: 21,
        is_lts: true,
    };
    pub const JAVA_22: Self = Self {
        major: 22,
        is_lts: false,
    };
    pub const JAVA_23: Self = Self {
        major: 23,
        is_lts: false,
    };
    pub const JAVA_24: Self = Self {
        major: 24,
        is_lts: false,
    };
    pub const JAVA_25: Self = Self {
        major: 25,
        is_lts: true,
    };
    pub const JAVA_26: Self = Self {
        major: 26,
        is_lts: false,
    };

    /// Constrói a especificação para uma versão major dentro da faixa `8..=26`.
    pub const fn from_major(major: u16) -> Option<Self> {
        match major {
            8 => Some(Self::JAVA_8),
            9 => Some(Self::JAVA_9),
            10 => Some(Self::JAVA_10),
            11 => Some(Self::JAVA_11),
            12 => Some(Self::JAVA_12),
            13 => Some(Self::JAVA_13),
            14 => Some(Self::JAVA_14),
            15 => Some(Self::JAVA_15),
            16 => Some(Self::JAVA_16),
            17 => Some(Self::JAVA_17),
            18 => Some(Self::JAVA_18),
            19 => Some(Self::JAVA_19),
            20 => Some(Self::JAVA_20),
            21 => Some(Self::JAVA_21),
            22 => Some(Self::JAVA_22),
            23 => Some(Self::JAVA_23),
            24 => Some(Self::JAVA_24),
            25 => Some(Self::JAVA_25),
            26 => Some(Self::JAVA_26),
            _ => None,
        }
    }

    /// Extrai o número major de uma string de versão Java/JDK (ex.: `"1.8.0_412"` → `8`,
    /// `"21.0.10"` → `21`, `"javac 25.0.1"` → `25`), mesmo fora da faixa suportada.
    pub fn parse_major_number(raw: &str) -> Option<u16> {
        let mut nums = Vec::new();
        let mut digits = String::new();
        for ch in raw.chars() {
            if ch.is_ascii_digit() {
                digits.push(ch);
            } else if !digits.is_empty() {
                if let Ok(value) = digits.parse::<u16>() {
                    nums.push(value);
                }
                digits.clear();
                if nums.len() >= 2 {
                    break;
                }
            }
        }
        if !digits.is_empty()
            && nums.len() < 2
            && let Ok(value) = digits.parse::<u16>()
        {
            nums.push(value);
        }

        match nums.as_slice() {
            [1, minor, ..] if *minor >= 2 => Some(*minor),
            [major, ..] if *major >= 2 => Some(*major),
            _ => None,
        }
    }

    /// Faz parsing de uma string de versão e valida se pertence à faixa suportada (`1.8`–`26`).
    pub fn parse(raw: &str) -> Option<Self> {
        Self::parse_major_number(raw).and_then(Self::from_major)
    }

    /// Faz parsing estrito do código canônico persistido em `project.dat` (`"1.8"` ou `"8"`..`"26"`),
    /// rejeitando qualquer caractere ou ruído extra ao redor da versão.
    pub fn parse_exact_code(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed == "1.8" {
            return Some(Self::JAVA_8);
        }
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        trimmed.parse::<u16>().ok().and_then(Self::from_major)
    }

    /// Representação canônica curta (`"1.8"` para Java 8, `"9"`..`"26"` para 9+).
    pub const fn display_code(self) -> &'static str {
        match self.major {
            8 => "1.8",
            9 => "9",
            10 => "10",
            11 => "11",
            12 => "12",
            13 => "13",
            14 => "14",
            15 => "15",
            16 => "16",
            17 => "17",
            18 => "18",
            19 => "19",
            20 => "20",
            21 => "21",
            22 => "22",
            23 => "23",
            24 => "24",
            25 => "25",
            26 => "26",
            _ => "21",
        }
    }

    /// Rótulo amigável para UI (ex.: `"Java 21 (LTS)"`, `"Java 1.8 (LTS)"`, `"Java 22"`).
    pub fn display_label(self) -> String {
        if self.is_lts {
            format!("Java {} (LTS)", self.display_code())
        } else {
            format!("Java {}", self.display_code())
        }
    }

    /// Valor numérico esperado pela flag `javac --release <N>` (JDK 9+) e `<maven.compiler.release>`.
    pub const fn javac_release_arg(self) -> &'static str {
        match self.major {
            8 => "8",
            9 => "9",
            10 => "10",
            11 => "11",
            12 => "12",
            13 => "13",
            14 => "14",
            15 => "15",
            16 => "16",
            17 => "17",
            18 => "18",
            19 => "19",
            20 => "20",
            21 => "21",
            22 => "22",
            23 => "23",
            24 => "24",
            25 => "25",
            26 => "26",
            _ => "21",
        }
    }

    /// Valor esperado em `<maven.compiler.source>` / `<maven.compiler.target>` no `pom.xml`.
    pub const fn maven_compiler_version(self) -> &'static str {
        self.display_code()
    }

    /// Versão major do bytecode `.class` correspondente (`44 + major`, ex.: Java 8 → 52, Java 21 → 65).
    pub const fn class_file_major(self) -> u16 {
        44u16.saturating_add(self.major)
    }

    /// Indica se o compilador alvo (JDK 8) exige `-source 1.8 -target 1.8` em vez de `--release`.
    pub const fn uses_legacy_source_target_on(self, jdk_major: u16) -> bool {
        jdk_major <= 8
    }
}

impl Default for JavaVersionSpec {
    fn default() -> Self {
        Self::JAVA_21
    }
}

impl fmt::Display for JavaVersionSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_code())
    }
}

/// Lista fixa ordenada de todas as versões Java suportadas (`1.8` até `26`).
pub const SUPPORTED_JAVA_VERSIONS: [JavaVersionSpec; 19] = [
    JavaVersionSpec::JAVA_8,
    JavaVersionSpec::JAVA_9,
    JavaVersionSpec::JAVA_10,
    JavaVersionSpec::JAVA_11,
    JavaVersionSpec::JAVA_12,
    JavaVersionSpec::JAVA_13,
    JavaVersionSpec::JAVA_14,
    JavaVersionSpec::JAVA_15,
    JavaVersionSpec::JAVA_16,
    JavaVersionSpec::JAVA_17,
    JavaVersionSpec::JAVA_18,
    JavaVersionSpec::JAVA_19,
    JavaVersionSpec::JAVA_20,
    JavaVersionSpec::JAVA_21,
    JavaVersionSpec::JAVA_22,
    JavaVersionSpec::JAVA_23,
    JavaVersionSpec::JAVA_24,
    JavaVersionSpec::JAVA_25,
    JavaVersionSpec::JAVA_26,
];

/// Tipo estrutural de projeto gerenciado pela IDE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ProjectKind {
    #[default]
    Java,
    Maven,
}

impl ProjectKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Java => "java",
            Self::Maven => "maven",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "java" => Some(Self::Java),
            "maven" => Some(Self::Maven),
            _ => None,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Java => "Java",
            Self::Maven => "Maven",
        }
    }
}

/// Modo de criação e configuração inicial de um projeto no fluxo de scaffolding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ProjectCreationMode {
    #[default]
    Simple,
    Advanced,
}

impl ProjectCreationMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Advanced => "advanced",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "simple" | "simples" => Some(Self::Simple),
            "advanced" | "avancado" | "avançado" => Some(Self::Advanced),
            _ => None,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Simple => "Simples",
            Self::Advanced => "Avançado",
        }
    }
}

/// Modo de vinculação de uma entrada de classpath do projeto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClasspathEntryKind {
    /// Biblioteca copiada para `lib/` dentro da pasta do projeto.
    CopyToLib,
    /// Referência externa por caminho (`.jar` ou diretório).
    Reference,
    /// Biblioteca compartilhada vinda das bibliotecas do Workspace.
    WorkspaceLib,
}

impl ClasspathEntryKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CopyToLib => "copy_to_lib",
            Self::Reference => "reference",
            Self::WorkspaceLib => "workspace_lib",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "copy_to_lib" => Some(Self::CopyToLib),
            "reference" => Some(Self::Reference),
            "workspace_lib" => Some(Self::WorkspaceLib),
            _ => None,
        }
    }
}

/// Entrada individual de classpath configurada nos metadados do projeto.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClasspathEntry {
    pub kind: ClasspathEntryKind,
    pub path: PathBuf,
}

impl ClasspathEntry {
    pub fn new(kind: ClasspathEntryKind, path: impl Into<PathBuf>) -> Self {
        Self {
            kind,
            path: path.into(),
        }
    }
}

/// Metadados persistidos por projeto em `<projeto>/.black-hole/project.dat`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectMetadata {
    pub schema_version: u32,
    pub kind: ProjectKind,
    pub java_version: JavaVersionSpec,
    pub jdk_home: Option<PathBuf>,
    pub description: Option<String>,
    pub classpath: Vec<ClasspathEntry>,
}

impl ProjectMetadata {
    pub fn new(kind: ProjectKind, java_version: JavaVersionSpec) -> Self {
        Self {
            schema_version: PROJECT_METADATA_SCHEMA_VERSION,
            kind,
            java_version,
            jdk_home: None,
            description: None,
            classpath: Vec::new(),
        }
    }
}

impl Default for ProjectMetadata {
    fn default() -> Self {
        Self::new(ProjectKind::Java, JavaVersionSpec::JAVA_21)
    }
}
