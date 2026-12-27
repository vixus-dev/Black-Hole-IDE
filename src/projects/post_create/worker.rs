use super::{
    PostCreateEvent, PostCreateJobId, PostCreateJobSummary, PostCreateRequest, PostCreateStep,
    PostCreateStepOutcome, ToolProbeSources, collect_command_output, resolve_git_executable,
    resolve_maven_executable, run_captured_command,
};
use crate::projects::fs_io::{validate_existing_project_dir, validate_path_field};
use crate::runtime::{WakeCallback, jvm_safe_path, probe_jdk};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

static NEXT_POST_CREATE_JOB_ID: AtomicU64 = AtomicU64::new(1);

struct QueuedJob {
    job_id: PostCreateJobId,
    request: PostCreateRequest,
    tools: ToolProbeSources,
}

enum WorkerMessage {
    RunJob(Box<QueuedJob>),
    Shutdown,
}

/// Worker dedicado em background para executar `git init` e `mvn -B -N wrapper:wrapper`
/// sem bloquear a thread de UI e acordando a interface via `WakeCallback`.
pub struct PostCreateWorker {
    worker_tx: Option<mpsc::Sender<WorkerMessage>>,
    events_rx: mpsc::Receiver<PostCreateEvent>,
    events_tx_fallback: mpsc::Sender<PostCreateEvent>,
    worker_join: Option<thread::JoinHandle<()>>,
    waker: Option<WakeCallback>,
}

#[allow(dead_code)]
impl PostCreateWorker {
    pub fn new(waker: Option<WakeCallback>) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let worker_events_tx = events_tx.clone();
        let worker_waker = waker.clone();

        let spawned = thread::Builder::new()
            .name("black-hole-post-create".to_owned())
            .spawn(move || post_create_worker_loop(cmd_rx, worker_events_tx, worker_waker));

        match spawned {
            Ok(handle) => Self {
                worker_tx: Some(cmd_tx),
                events_rx,
                events_tx_fallback: events_tx,
                worker_join: Some(handle),
                waker,
            },
            Err(_) => Self {
                worker_tx: None,
                events_rx,
                events_tx_fallback: events_tx,
                worker_join: None,
                waker,
            },
        }
    }

    /// Agenda `git init` e/ou `mvn wrapper:wrapper` usando a detecção padrão de ferramentas.
    pub fn submit(&mut self, request: PostCreateRequest) -> PostCreateJobId {
        let tools = ToolProbeSources::system(request.jdk_home.clone());
        self.submit_with_tools(request, tools)
    }

    /// Agenda pós-processamento com fontes explícitas de ferramentas (útil para testes).
    pub fn submit_with_tools(
        &mut self,
        request: PostCreateRequest,
        tools: ToolProbeSources,
    ) -> PostCreateJobId {
        let job_id = NEXT_POST_CREATE_JOB_ID.fetch_add(1, Ordering::Relaxed);
        if let Some(tx) = &self.worker_tx
            && tx
                .send(WorkerMessage::RunJob(Box::new(QueuedJob {
                    job_id,
                    request: request.clone(),
                    tools: tools.clone(),
                })))
                .is_ok()
        {
            return job_id;
        }

        // Fallback defensivo se a thread worker não pôde ser iniciada.
        execute_post_create_job(
            job_id,
            request,
            tools,
            &self.events_tx_fallback,
            self.waker.as_ref(),
        );
        job_id
    }

    /// Drena todos os eventos já disponíveis sem bloquear a thread chamadora.
    pub fn poll_events(&self) -> Vec<PostCreateEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events_rx.try_recv() {
            events.push(event);
        }
        events
    }

    /// Aguarda o próximo evento até o timeout especificado (útil para testes).
    pub fn recv_event_timeout(&self, timeout: Duration) -> Option<PostCreateEvent> {
        self.events_rx.recv_timeout(timeout).ok()
    }

    /// Encerra a thread de pós-processamento aguardando o job corrente terminar com segurança.
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.worker_tx.take() {
            let _ = tx.send(WorkerMessage::Shutdown);
        }
        if let Some(handle) = self.worker_join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for PostCreateWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn post_create_worker_loop(
    rx: mpsc::Receiver<WorkerMessage>,
    events_tx: mpsc::Sender<PostCreateEvent>,
    waker: Option<WakeCallback>,
) {
    while let Ok(message) = rx.recv() {
        match message {
            WorkerMessage::RunJob(job) => execute_post_create_job(
                job.job_id,
                job.request,
                job.tools,
                &events_tx,
                waker.as_ref(),
            ),
            WorkerMessage::Shutdown => break,
        }
    }
}

fn emit_event(
    events_tx: &mpsc::Sender<PostCreateEvent>,
    waker: Option<&WakeCallback>,
    event: PostCreateEvent,
) {
    let _ = events_tx.send(event);
    if let Some(wake) = waker {
        wake();
    }
}

fn execute_post_create_job(
    job_id: PostCreateJobId,
    request: PostCreateRequest,
    tools: ToolProbeSources,
    events_tx: &mpsc::Sender<PostCreateEvent>,
    waker: Option<&WakeCallback>,
) {
    emit_event(
        events_tx,
        waker,
        PostCreateEvent::Started {
            job_id,
            project_root: request.project_root.clone(),
            project_name: request.project_name.clone(),
        },
    );

    if !request.has_tasks() {
        emit_event(
            events_tx,
            waker,
            PostCreateEvent::Completed(PostCreateJobSummary {
                job_id,
                project_root: request.project_root,
                project_name: request.project_name,
                git_result: None,
                maven_wrapper_result: None,
                refresh_explorer: false,
            }),
        );
        return;
    }

    let root_error = validate_existing_project_dir(&request.project_root).err();
    let mut refresh_explorer = false;

    let git_result = if request.run_git_init {
        emit_event(
            events_tx,
            waker,
            PostCreateEvent::StepStarted {
                job_id,
                project_root: request.project_root.clone(),
                step: PostCreateStep::GitInit,
            },
        );
        let outcome = match &root_error {
            Some(err) => PostCreateStepOutcome::Warning {
                message: format!(
                    "Não foi possível executar git init: pasta do projeto inválida ({err})."
                ),
                detail: None,
            },
            None => run_git_init_step(&request.project_root, &tools),
        };
        let step_refresh = outcome.is_succeeded() || request.project_root.join(".git").exists();
        refresh_explorer |= step_refresh;
        emit_event(
            events_tx,
            waker,
            PostCreateEvent::StepFinished {
                job_id,
                project_root: request.project_root.clone(),
                step: PostCreateStep::GitInit,
                outcome: outcome.clone(),
                refresh_explorer: step_refresh,
            },
        );
        Some(outcome)
    } else {
        None
    };

    let maven_wrapper_result = if request.generate_maven_wrapper {
        emit_event(
            events_tx,
            waker,
            PostCreateEvent::StepStarted {
                job_id,
                project_root: request.project_root.clone(),
                step: PostCreateStep::MavenWrapper,
            },
        );
        let outcome = match &root_error {
            Some(err) => PostCreateStepOutcome::Warning {
                message: format!(
                    "Não foi possível gerar o Maven Wrapper (mvnw): pasta do projeto inválida ({err})."
                ),
                detail: None,
            },
            None => run_maven_wrapper_step(
                &request.project_root,
                request.jdk_home.as_deref().or(tools.java_home.as_deref()),
                &tools,
            ),
        };
        let step_refresh = outcome.is_succeeded() || has_maven_wrapper_files(&request.project_root);
        refresh_explorer |= step_refresh;
        emit_event(
            events_tx,
            waker,
            PostCreateEvent::StepFinished {
                job_id,
                project_root: request.project_root.clone(),
                step: PostCreateStep::MavenWrapper,
                outcome: outcome.clone(),
                refresh_explorer: step_refresh,
            },
        );
        Some(outcome)
    } else {
        None
    };

    emit_event(
        events_tx,
        waker,
        PostCreateEvent::Completed(PostCreateJobSummary {
            job_id,
            project_root: request.project_root,
            project_name: request.project_name,
            git_result,
            maven_wrapper_result,
            refresh_explorer,
        }),
    );
}

fn run_git_init_step(project_root: &Path, tools: &ToolProbeSources) -> PostCreateStepOutcome {
    let git_bin = match resolve_git_executable(tools) {
        Ok(Some(path)) => path,
        Ok(None) => {
            return PostCreateStepOutcome::Warning {
                message: "Git não encontrado na máquina; o projeto foi criado normalmente sem inicializar o repositório (.git).".to_owned(),
                detail: None,
            };
        }
        Err(err) => {
            return PostCreateStepOutcome::Warning {
                message: format!(
                    "Caminho do Git inválido; o projeto foi criado normalmente: {err}"
                ),
                detail: None,
            };
        }
    };

    match run_captured_command(&git_bin, &["init"], Some(project_root), None) {
        Ok(output) if output.status.success() => PostCreateStepOutcome::Succeeded {
            detail: "Repositório Git inicializado com sucesso.".to_owned(),
        },
        Ok(output) => {
            let combined = collect_command_output(&output);
            PostCreateStepOutcome::Warning {
                message: "Falha ao executar 'git init'. O projeto foi criado normalmente e permanece íntegro.".to_owned(),
                detail: (!combined.is_empty()).then_some(combined),
            }
        }
        Err(err) => PostCreateStepOutcome::Warning {
            message: "Não foi possível iniciar o executável Git; o projeto foi criado normalmente."
                .to_owned(),
            detail: Some(err),
        },
    }
}

fn run_maven_wrapper_step(
    project_root: &Path,
    jdk_home: Option<&Path>,
    tools: &ToolProbeSources,
) -> PostCreateStepOutcome {
    if !project_root.join("pom.xml").is_file() {
        return PostCreateStepOutcome::Warning {
            message: "pom.xml não encontrado para gerar o Maven Wrapper (mvnw); o projeto permanece íntegro.".to_owned(),
            detail: None,
        };
    }

    let mvn_bin = match resolve_maven_executable(tools) {
        Ok(Some(path)) => path,
        Ok(None) => {
            return PostCreateStepOutcome::Warning {
                message: "Maven (mvn) não encontrado na máquina para gerar o Maven Wrapper (mvnw). O projeto foi criado normalmente sem o wrapper.".to_owned(),
                detail: None,
            };
        }
        Err(err) => {
            return PostCreateStepOutcome::Warning {
                message: format!(
                    "Caminho do Maven inválido; o projeto foi criado normalmente: {err}"
                ),
                detail: None,
            };
        }
    };

    let resolved_java_home = match resolve_effective_java_home(jdk_home) {
        Ok(path) => path,
        Err(err) => {
            return PostCreateStepOutcome::Warning {
                message: format!(
                    "JAVA_HOME do projeto inválido para gerar o Maven Wrapper (mvnw); o projeto permanece íntegro: {err}"
                ),
                detail: None,
            };
        }
    };

    match run_captured_command(
        &mvn_bin,
        &["-B", "-N", "wrapper:wrapper"],
        Some(project_root),
        resolved_java_home.as_deref(),
    ) {
        Ok(output) if output.status.success() => PostCreateStepOutcome::Succeeded {
            detail: "Maven Wrapper (mvnw) gerado com sucesso.".to_owned(),
        },
        Ok(output) => {
            let combined = collect_command_output(&output);
            let message = if looks_like_offline_error(&combined) {
                "Não foi possível gerar o Maven Wrapper (mvnw) porque o download falhou (modo offline ou sem acesso à rede). O projeto foi criado normalmente e permanece íntegro.".to_owned()
            } else {
                "Falha ao gerar o Maven Wrapper (mvnw). O projeto foi criado normalmente e permanece íntegro.".to_owned()
            };
            PostCreateStepOutcome::Warning {
                message,
                detail: (!combined.is_empty()).then_some(combined),
            }
        }
        Err(err) => PostCreateStepOutcome::Warning {
            message: "Não foi possível executar o Maven para gerar o wrapper (mvnw); o projeto permanece íntegro.".to_owned(),
            detail: Some(err),
        },
    }
}

fn resolve_effective_java_home(explicit: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(path) = explicit {
        validate_path_field(path, "jdk_home", false)?;
        return Ok(Some(jvm_safe_path(path)));
    }
    if let Some(env_home) = std::env::var_os("JAVA_HOME")
        && !env_home.to_string_lossy().trim().is_empty()
    {
        return Ok(None);
    }
    Ok(probe_jdk(None).ok().map(|jdk| jvm_safe_path(&jdk.home)))
}

fn has_maven_wrapper_files(project_root: &Path) -> bool {
    project_root.join("mvnw").is_file()
        || project_root.join("mvnw.cmd").is_file()
        || project_root.join(".mvn").is_dir()
}

fn looks_like_offline_error(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    [
        "unknownhostexception",
        "could not transfer artifact",
        "connectexception",
        "connection timed out",
        "network is unreachable",
        "offline",
        "repo.maven.apache.org",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}
