mod probe;
mod worker;

use super::fs_io::validate_path_field;
use crate::runtime::{configure_child_command, jvm_safe_path, probe_system_maven};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub use probe::{
    ToolProbeHandle, probe_creation_tools, probe_creation_tools_async, probe_creation_tools_with,
    probe_creation_tools_with_async,
};
pub use worker::PostCreateWorker;

/// Identificador único de um job de pós-processamento na criação de projetos.
pub type PostCreateJobId = u64;

/// Resultado da sondagem de disponibilidade de uma ferramenta externa (`git` ou `mvn`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolAvailability {
    pub available: bool,
    pub executable: Option<PathBuf>,
    pub version: Option<String>,
    pub message: String,
}

impl Default for ToolAvailability {
    fn default() -> Self {
        Self {
            available: false,
            executable: None,
            version: None,
            message: "Ferramenta ainda não verificada.".to_owned(),
        }
    }
}

/// Disponibilidade consolidada de `git` e `mvn` para o Wizard de criação de projetos.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CreationToolsAvailability {
    pub git: ToolAvailability,
    pub maven: ToolAvailability,
}

/// Fontes configuráveis para localização de `git` e `mvn` (produção ou testes isolados).
#[derive(Clone, Debug)]
pub struct ToolProbeSources {
    pub git_override: Option<PathBuf>,
    pub maven_override: Option<PathBuf>,
    pub extra_search_dirs: Vec<PathBuf>,
    pub use_system_paths: bool,
    pub java_home: Option<PathBuf>,
}

impl ToolProbeSources {
    /// Configuração padrão de produção usando `PATH`, variáveis de ambiente e pastas padrão do SO.
    pub fn system(java_home: Option<PathBuf>) -> Self {
        Self {
            git_override: None,
            maven_override: None,
            extra_search_dirs: Vec::new(),
            use_system_paths: true,
            java_home,
        }
    }

    /// Configuração isolada (sem varrer `PATH`/pastas do sistema) para testes determinísticos.
    #[allow(dead_code)]
    pub fn isolated(java_home: Option<PathBuf>) -> Self {
        Self {
            git_override: None,
            maven_override: None,
            extra_search_dirs: Vec::new(),
            use_system_paths: false,
            java_home,
        }
    }
}

impl Default for ToolProbeSources {
    fn default() -> Self {
        Self::system(None)
    }
}

/// Tarefas opcionais de pós-processamento executadas em background após criar um projeto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostCreateRequest {
    pub project_root: PathBuf,
    pub project_name: String,
    pub run_git_init: bool,
    pub generate_maven_wrapper: bool,
    pub jdk_home: Option<PathBuf>,
}

impl PostCreateRequest {
    pub fn new(project_root: impl Into<PathBuf>, project_name: impl Into<String>) -> Self {
        Self {
            project_root: project_root.into(),
            project_name: project_name.into(),
            run_git_init: false,
            generate_maven_wrapper: false,
            jdk_home: None,
        }
    }

    pub const fn has_tasks(&self) -> bool {
        self.run_git_init || self.generate_maven_wrapper
    }
}

/// Etapa individual do pós-processamento de criação de projeto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostCreateStep {
    GitInit,
    MavenWrapper,
}

impl PostCreateStep {
    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GitInit => "git init",
            Self::MavenWrapper => "Maven Wrapper (mvnw)",
        }
    }
}

/// Resultado de uma etapa pós-criação (falhas viram avisos sem apagar o projeto).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostCreateStepOutcome {
    Succeeded {
        detail: String,
    },
    Warning {
        message: String,
        detail: Option<String>,
    },
}

impl PostCreateStepOutcome {
    pub const fn is_succeeded(&self) -> bool {
        matches!(self, Self::Succeeded { .. })
    }

    #[allow(dead_code)]
    pub const fn is_warning(&self) -> bool {
        matches!(self, Self::Warning { .. })
    }

    #[allow(dead_code)]
    pub fn summary_text(&self) -> &str {
        match self {
            Self::Succeeded { detail } => detail.as_str(),
            Self::Warning { message, .. } => message.as_str(),
        }
    }
}

/// Resumo final de um job de pós-processamento de projeto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostCreateJobSummary {
    pub job_id: PostCreateJobId,
    pub project_root: PathBuf,
    pub project_name: String,
    pub git_result: Option<PostCreateStepOutcome>,
    pub maven_wrapper_result: Option<PostCreateStepOutcome>,
    pub refresh_explorer: bool,
}

impl PostCreateJobSummary {
    #[allow(dead_code)]
    pub fn has_warnings(&self) -> bool {
        matches!(self.git_result, Some(PostCreateStepOutcome::Warning { .. }))
            || matches!(
                self.maven_wrapper_result,
                Some(PostCreateStepOutcome::Warning { .. })
            )
    }

    #[allow(dead_code)]
    pub fn warnings(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if let Some(PostCreateStepOutcome::Warning { message, .. }) = &self.git_result {
            out.push(message.as_str());
        }
        if let Some(PostCreateStepOutcome::Warning { message, .. }) = &self.maven_wrapper_result {
            out.push(message.as_str());
        }
        out
    }
}

/// Eventos estruturados emitidos pelo `PostCreateWorker` para a UI e refresh do Explorador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostCreateEvent {
    Started {
        job_id: PostCreateJobId,
        project_root: PathBuf,
        project_name: String,
    },
    StepStarted {
        job_id: PostCreateJobId,
        project_root: PathBuf,
        step: PostCreateStep,
    },
    StepFinished {
        job_id: PostCreateJobId,
        project_root: PathBuf,
        step: PostCreateStep,
        outcome: PostCreateStepOutcome,
        refresh_explorer: bool,
    },
    Completed(PostCreateJobSummary),
}

pub(super) fn resolve_git_executable(
    sources: &ToolProbeSources,
) -> Result<Option<PathBuf>, String> {
    if let Some(override_path) = &sources.git_override {
        validate_path_field(override_path, "git_override", false)?;
        return Ok(override_path
            .is_file()
            .then(|| jvm_safe_path(override_path)));
    }

    let git_names: &[&str] = if cfg!(windows) {
        &["git.exe", "git.cmd", "git.bat"]
    } else {
        &["git"]
    };

    if let Some(found) = find_executable_in_dirs(&sources.extra_search_dirs, git_names) {
        return Ok(Some(found));
    }

    if !sources.use_system_paths {
        return Ok(None);
    }

    let mut dirs = Vec::new();
    if let Some(path_env) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_env));
    }
    #[cfg(windows)]
    {
        dirs.push(PathBuf::from(r"C:\Program Files\Git\cmd"));
        dirs.push(PathBuf::from(r"C:\Program Files\Git\bin"));
        dirs.push(PathBuf::from(r"C:\Program Files (x86)\Git\cmd"));
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local_app_data).join(r"Programs\Git\cmd"));
        }
        if let Some(prog_w6432) = std::env::var_os("ProgramW6432") {
            dirs.push(PathBuf::from(prog_w6432).join(r"Git\cmd"));
        }
    }

    Ok(find_executable_in_dirs(&dirs, git_names))
}

pub(super) fn resolve_maven_executable(
    sources: &ToolProbeSources,
) -> Result<Option<PathBuf>, String> {
    if let Some(override_path) = &sources.maven_override {
        validate_path_field(override_path, "maven_override", false)?;
        return Ok(override_path
            .is_file()
            .then(|| jvm_safe_path(override_path)));
    }

    let mvn_names: &[&str] = if cfg!(windows) {
        &["mvn.cmd", "mvn.bat", "mvn"]
    } else {
        &["mvn"]
    };

    if let Some(found) = find_executable_in_dirs(&sources.extra_search_dirs, mvn_names) {
        return Ok(Some(found));
    }

    if !sources.use_system_paths {
        return Ok(None);
    }

    Ok(probe_system_maven())
}

fn find_executable_in_dirs(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(jvm_safe_path(&candidate));
            }
        }
    }
    None
}

pub(super) fn run_captured_command(
    exe: &Path,
    args: &[&str],
    current_dir: Option<&Path>,
    java_home: Option<&Path>,
) -> Result<Output, String> {
    let mut cmd = Command::new(exe);
    configure_child_command(&mut cmd);
    if let Some(dir) = current_dir {
        cmd.current_dir(jvm_safe_path(dir));
    }
    if let Some(jh) = java_home {
        cmd.env("JAVA_HOME", jvm_safe_path(jh));
    }
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    cmd.output()
        .map_err(|error| format!("Falha ao executar {}: {error}.", exe.display()))
}

pub(super) fn collect_command_output(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!("{stdout}{stderr}").trim().to_owned()
}

pub(super) fn first_non_empty_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}
