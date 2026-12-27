use super::{
    MavenCatalogDependency, MavenCatalogModule, MavenModuleCategory, MavenScope, MavenSpecialEffect,
};
use crate::projects::model::JavaVersionSpec;

/// Versão padrão do `spring-boot-starter-parent` usada pelos módulos Spring Boot 3.x do catálogo.
pub const SPRING_BOOT_PARENT_VERSION: &str = "3.4.3";

/// Versão padrão do `maven-compiler-plugin` injetada quando `@Lombok` está ativo.
pub const MAVEN_COMPILER_PLUGIN_VERSION: &str = "3.13.0";

/// Versão padrão do `maven-surefire-plugin` injetada quando módulos de teste estão ativos.
pub const MAVEN_SUREFIRE_PLUGIN_VERSION: &str = "3.5.2";

/// Versão padrão do `org.projectlombok:lombok` no catálogo offline.
pub const LOMBOK_VERSION: &str = "1.18.38";

static LOMBOK_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.projectlombok",
    "lombok",
    Some(LOMBOK_VERSION),
    MavenScope::Provided,
)];
static LOMBOK_EFFECTS: &[MavenSpecialEffect] = &[MavenSpecialEffect::LombokAnnotationProcessor];

static DOTENV_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "io.github.cdimascio",
    "dotenv-java",
    Some("3.0.2"),
    MavenScope::Compile,
)];
static DOTENV_EFFECTS: &[MavenSpecialEffect] = &[MavenSpecialEffect::DotenvFiles];

static SPRING_WEB_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.springframework.boot",
    "spring-boot-starter-web",
    None,
    MavenScope::Compile,
)];
static SPRING_JPA_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.springframework.boot",
    "spring-boot-starter-data-jpa",
    None,
    MavenScope::Compile,
)];
static SPRING_SECURITY_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.springframework.boot",
    "spring-boot-starter-security",
    None,
    MavenScope::Compile,
)];
static SPRING_VALIDATION_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.springframework.boot",
    "spring-boot-starter-validation",
    None,
    MavenScope::Compile,
)];
static SPRING_DEVTOOLS_DEPS: &[MavenCatalogDependency] =
    &[MavenCatalogDependency::optional_runtime(
        "org.springframework.boot",
        "spring-boot-starter-devtools",
    )];
static SPRING_EFFECTS: &[MavenSpecialEffect] = &[MavenSpecialEffect::SpringBootApp];

static JUNIT5_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.junit.jupiter",
    "junit-jupiter",
    Some("5.11.4"),
    MavenScope::Test,
)];
static MOCKITO_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.mockito",
    "mockito-core",
    Some("5.14.2"),
    MavenScope::Test,
)];
static TESTING_EFFECTS: &[MavenSpecialEffect] = &[MavenSpecialEffect::TestingLayout];

static JACKSON_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "com.fasterxml.jackson.core",
    "jackson-databind",
    Some("2.18.2"),
    MavenScope::Compile,
)];
static GSON_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "com.google.code.gson",
    "gson",
    Some("2.11.0"),
    MavenScope::Compile,
)];
static SLF4J_LOGBACK_DEPS: &[MavenCatalogDependency] = &[
    MavenCatalogDependency::new(
        "org.slf4j",
        "slf4j-api",
        Some("2.0.16"),
        MavenScope::Compile,
    ),
    MavenCatalogDependency::new(
        "ch.qos.logback",
        "logback-classic",
        Some("1.5.16"),
        MavenScope::Compile,
    ),
];

static POSTGRES_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.postgresql",
    "postgresql",
    Some("42.7.5"),
    MavenScope::Compile,
)];
static MYSQL_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "com.mysql",
    "mysql-connector-j",
    Some("9.2.0"),
    MavenScope::Compile,
)];
static SQLITE_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "org.xerial",
    "sqlite-jdbc",
    Some("3.49.1.0"),
    MavenScope::Compile,
)];
static H2_DEPS: &[MavenCatalogDependency] = &[MavenCatalogDependency::new(
    "com.h2database",
    "h2",
    Some("2.3.232"),
    MavenScope::Compile,
)];

/// Lista curada offline dos módulos Maven disponíveis na IDE.
pub static OFFLINE_MAVEN_MODULES: &[MavenCatalogModule] = &[
    MavenCatalogModule {
        id: "lombok",
        name: "@Lombok",
        category: MavenModuleCategory::Productivity,
        summary: "Geração de getters/setters/builders e annotationProcessorPaths automático",
        min_java_major: None,
        recommended_java: None,
        dependencies: LOMBOK_DEPS,
        effects: LOMBOK_EFFECTS,
    },
    MavenCatalogModule {
        id: "dotenv-java",
        name: ".env (dotenv-java)",
        category: MavenModuleCategory::Productivity,
        summary: "Carrega variáveis de ambiente com .env.example, .env e inclusão no .gitignore",
        min_java_major: None,
        recommended_java: None,
        dependencies: DOTENV_DEPS,
        effects: DOTENV_EFFECTS,
    },
    MavenCatalogModule {
        id: "spring-boot-web",
        name: "Spring Boot Web",
        category: MavenModuleCategory::SpringBoot,
        summary: "APIs REST e servidor embutido com spring-boot-starter-parent (3.x)",
        min_java_major: Some(17),
        recommended_java: Some(JavaVersionSpec::JAVA_17),
        dependencies: SPRING_WEB_DEPS,
        effects: SPRING_EFFECTS,
    },
    MavenCatalogModule {
        id: "spring-boot-data-jpa",
        name: "Spring Data JPA",
        category: MavenModuleCategory::SpringBoot,
        summary: "Persistência relacional com Hibernate e Spring Data JPA (3.x)",
        min_java_major: Some(17),
        recommended_java: Some(JavaVersionSpec::JAVA_17),
        dependencies: SPRING_JPA_DEPS,
        effects: SPRING_EFFECTS,
    },
    MavenCatalogModule {
        id: "spring-boot-security",
        name: "Spring Security",
        category: MavenModuleCategory::SpringBoot,
        summary: "Autenticação e controle de acesso para aplicações Spring Boot (3.x)",
        min_java_major: Some(17),
        recommended_java: Some(JavaVersionSpec::JAVA_17),
        dependencies: SPRING_SECURITY_DEPS,
        effects: SPRING_EFFECTS,
    },
    MavenCatalogModule {
        id: "spring-boot-validation",
        name: "Spring Validation",
        category: MavenModuleCategory::SpringBoot,
        summary: "Validação declarativa Bean Validation / Jakarta Validation (3.x)",
        min_java_major: Some(17),
        recommended_java: Some(JavaVersionSpec::JAVA_17),
        dependencies: SPRING_VALIDATION_DEPS,
        effects: SPRING_EFFECTS,
    },
    MavenCatalogModule {
        id: "spring-boot-devtools",
        name: "Spring Boot DevTools",
        category: MavenModuleCategory::SpringBoot,
        summary: "Reinício rápido e utilitários de desenvolvimento para Spring Boot (3.x)",
        min_java_major: Some(17),
        recommended_java: Some(JavaVersionSpec::JAVA_17),
        dependencies: SPRING_DEVTOOLS_DEPS,
        effects: SPRING_EFFECTS,
    },
    MavenCatalogModule {
        id: "junit5",
        name: "JUnit 5",
        category: MavenModuleCategory::Testing,
        summary: "Framework de testes JUnit Jupiter, maven-surefire-plugin e src/test/java",
        min_java_major: None,
        recommended_java: None,
        dependencies: JUNIT5_DEPS,
        effects: TESTING_EFFECTS,
    },
    MavenCatalogModule {
        id: "mockito",
        name: "Mockito",
        category: MavenModuleCategory::Testing,
        summary: "Mocks e verificações para testes unitários (Java 11+)",
        min_java_major: Some(11),
        recommended_java: Some(JavaVersionSpec::JAVA_11),
        dependencies: MOCKITO_DEPS,
        effects: TESTING_EFFECTS,
    },
    MavenCatalogModule {
        id: "jackson-databind",
        name: "Jackson Databind",
        category: MavenModuleCategory::JsonAndLogging,
        summary: "Serialização e desserialização JSON com ObjectMapper",
        min_java_major: None,
        recommended_java: None,
        dependencies: JACKSON_DEPS,
        effects: &[],
    },
    MavenCatalogModule {
        id: "gson",
        name: "Gson",
        category: MavenModuleCategory::JsonAndLogging,
        summary: "Biblioteca leve do Google para conversão entre Java e JSON",
        min_java_major: None,
        recommended_java: None,
        dependencies: GSON_DEPS,
        effects: &[],
    },
    MavenCatalogModule {
        id: "slf4j-logback",
        name: "SLF4J + Logback",
        category: MavenModuleCategory::JsonAndLogging,
        summary: "Facade SLF4J com implementação Logback Classic (Java 11+)",
        min_java_major: Some(11),
        recommended_java: Some(JavaVersionSpec::JAVA_11),
        dependencies: SLF4J_LOGBACK_DEPS,
        effects: &[],
    },
    MavenCatalogModule {
        id: "postgresql-jdbc",
        name: "PostgreSQL (JDBC)",
        category: MavenModuleCategory::Database,
        summary: "Driver JDBC oficial para PostgreSQL",
        min_java_major: None,
        recommended_java: None,
        dependencies: POSTGRES_DEPS,
        effects: &[],
    },
    MavenCatalogModule {
        id: "mysql-jdbc",
        name: "MySQL (JDBC)",
        category: MavenModuleCategory::Database,
        summary: "Driver JDBC oficial MySQL Connector/J",
        min_java_major: None,
        recommended_java: None,
        dependencies: MYSQL_DEPS,
        effects: &[],
    },
    MavenCatalogModule {
        id: "sqlite-jdbc",
        name: "SQLite (JDBC)",
        category: MavenModuleCategory::Database,
        summary: "Driver JDBC embutido para bancos locais SQLite",
        min_java_major: None,
        recommended_java: None,
        dependencies: SQLITE_DEPS,
        effects: &[],
    },
    MavenCatalogModule {
        id: "h2-jdbc",
        name: "H2 Database (JDBC)",
        category: MavenModuleCategory::Database,
        summary: "Banco relacional Java em memória ou arquivo via JDBC",
        min_java_major: None,
        recommended_java: None,
        dependencies: H2_DEPS,
        effects: &[],
    },
];
