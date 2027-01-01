use super::curl_downloader::SystemCurlDownloader;
use super::installer::install_tool_with_staging;
use super::registry::ToolRegistry;
use super::tar_extractor::SystemTarExtractor;
use super::types::{
    ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolId, ToolInstallEvent,
    ToolInstallStage, ToolProvider,
};
use crate::runtime::WakeCallback;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;

static NEXT_TOOL_JOB_ID: AtomicU64 = AtomicU64::new(1);

/// Handle retornado ao enfileirar uma instalação em background no `ToolManager`.
#[derive(Clone, Debug)]
pub struct ToolInstallHandle {
    pub job_id: u64,
    pub tool_id: ToolId,
    cancel: ToolCancelHandle,
}

impl ToolInstallHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn cancel_handle(&self) -> &ToolCancelHandle {
        &self.cancel
    }
}

struct QueuedToolJob {
    job_id: u64,
    provider: Arc<dyn ToolProvider>,
    cancel: ToolCancelHandle,
}

struct ActiveJobInfo {
    job_id: u64,
    tool_id: ToolId,
    cancel: ToolCancelHandle,
}

#[derive(Default)]
struct WorkerState {
    queue: VecDeque<QueuedToolJob>,
    active_job: Option<ActiveJobInfo>,
    shutdown: bool,
}

struct WorkerShared {
    tools_root: PathBuf,
    downloader: Arc<dyn ToolDownloader>,
    extractor: Arc<dyn ToolExtractor>,
    waker: Option<WakeCallback>,
    event_tx: mpsc::Sender<ToolInstallEvent>,
    state: Mutex<WorkerState>,
    cv: Condvar,
}

impl WorkerShared {
    fn emit(&self, event: ToolInstallEvent) {
        let _ = self.event_tx.send(event);
        if let Some(wake) = &self.waker {
            wake();
        }
    }
}

/// Gerenciador assíncrono em background para download, validação e instalação de ferramentas.
pub struct ToolManager {
    registry: ToolRegistry,
    shared: Arc<WorkerShared>,
    event_rx: Mutex<mpsc::Receiver<ToolInstallEvent>>,
    worker_join: Option<thread::JoinHandle<()>>,
}

impl ToolManager {
    /// Cria o gerenciador padrão usando `curl` e `tar` do sistema operacional.
    pub fn new(tools_root: PathBuf, waker: Option<WakeCallback>) -> Self {
        Self::with_backends(
            tools_root,
            ToolRegistry::with_defaults(),
            Arc::new(SystemCurlDownloader::new()),
            Arc::new(SystemTarExtractor::new()),
            waker,
        )
    }

    /// Cria o gerenciador com registro e backends injetáveis (usado em testes offline).
    pub fn with_backends(
        tools_root: PathBuf,
        registry: ToolRegistry,
        downloader: Arc<dyn ToolDownloader>,
        extractor: Arc<dyn ToolExtractor>,
        waker: Option<WakeCallback>,
    ) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let shared = Arc::new(WorkerShared {
            tools_root,
            downloader,
            extractor,
            waker,
            event_tx,
            state: Mutex::new(WorkerState::default()),
            cv: Condvar::new(),
        });

        let worker_shared = Arc::clone(&shared);
        let worker_join = thread::Builder::new()
            .name("black-hole-tools-manager".to_owned())
            .spawn(move || run_worker_loop(worker_shared))
            .ok();

        Self {
            registry,
            shared,
            event_rx: Mutex::new(event_rx),
            worker_join,
        }
    }

    pub fn tools_root(&self) -> &Path {
        &self.shared.tools_root
    }

    pub fn registry(&self) -> &ToolRegistry {
        &self.registry
    }

    /// Enfileira a instalação de uma ferramenta registrada; idempotente se já estiver ativa/enfileirada.
    pub fn enqueue_install(&self, tool_id: &ToolId) -> Result<ToolInstallHandle, String> {
        let provider = self.registry.get(tool_id).ok_or_else(|| {
            format!("Ferramenta '{tool_id}' não está registrada no ToolRegistry.")
        })?;

        let mut guard = self
            .shared
            .state
            .lock()
            .map_err(|_| "Estado interno do ToolManager corrompido.".to_owned())?;

        if guard.shutdown {
            return Err("ToolManager já foi encerrado.".to_owned());
        }

        if let Some(active) = &guard.active_job
            && &active.tool_id == tool_id
            && !active.cancel.is_cancelled()
        {
            return Ok(ToolInstallHandle {
                job_id: active.job_id,
                tool_id: active.tool_id.clone(),
                cancel: active.cancel.clone(),
            });
        }

        if let Some(queued) = guard
            .queue
            .iter()
            .find(|job| job.provider.id() == tool_id && !job.cancel.is_cancelled())
        {
            return Ok(ToolInstallHandle {
                job_id: queued.job_id,
                tool_id: tool_id.clone(),
                cancel: queued.cancel.clone(),
            });
        }

        let job_id = NEXT_TOOL_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let cancel = ToolCancelHandle::new();
        let has_active_or_queued = guard.active_job.is_some() || !guard.queue.is_empty();

        guard.queue.push_back(QueuedToolJob {
            job_id,
            provider,
            cancel: cancel.clone(),
        });
        self.shared.cv.notify_one();
        drop(guard);

        if has_active_or_queued {
            self.shared.emit(ToolInstallEvent::Progress {
                job_id,
                tool_id: tool_id.clone(),
                stage: ToolInstallStage::Queued,
            });
        }

        Ok(ToolInstallHandle {
            job_id,
            tool_id: tool_id.clone(),
            cancel,
        })
    }

    /// Reenfileira uma nova tentativa de instalação após falha ou cancelamento.
    pub fn retry_install(&self, tool_id: &ToolId) -> Result<ToolInstallHandle, String> {
        self.enqueue_install(tool_id)
    }

    /// Solicita o cancelamento da instalação ativa ou pendente para a ferramenta informada.
    pub fn cancel_tool(&self, tool_id: &ToolId) -> bool {
        let Ok(guard) = self.shared.state.lock() else {
            return false;
        };
        let mut matched = false;
        if let Some(active) = &guard.active_job
            && &active.tool_id == tool_id
        {
            active.cancel.cancel();
            matched = true;
        }
        for queued in &guard.queue {
            if queued.provider.id() == tool_id {
                queued.cancel.cancel();
                matched = true;
            }
        }
        matched
    }

    /// Solicita cancelamento de todos os jobs ativos e na fila.
    pub fn cancel_all(&self) {
        if let Ok(guard) = self.shared.state.lock() {
            if let Some(active) = &guard.active_job {
                active.cancel.cancel();
            }
            for queued in &guard.queue {
                queued.cancel.cancel();
            }
        }
    }

    pub fn is_busy(&self, tool_id: &ToolId) -> bool {
        let Ok(guard) = self.shared.state.lock() else {
            return false;
        };
        let active_match = guard
            .active_job
            .as_ref()
            .is_some_and(|job| &job.tool_id == tool_id);
        let queued_match = guard
            .queue
            .iter()
            .any(|job| job.provider.id() == tool_id && !job.cancel.is_cancelled());
        active_match || queued_match
    }

    /// Drena todos os eventos pendentes sem bloquear a thread chamadora (adequado ao frame loop da UI).
    pub fn poll_events(&self) -> Vec<ToolInstallEvent> {
        let Ok(rx) = self.event_rx.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Ok(event) = rx.try_recv() {
            out.push(event);
        }
        out
    }
}

impl Drop for ToolManager {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.shared.state.lock() {
            guard.shutdown = true;
            if let Some(active) = &guard.active_job {
                active.cancel.cancel();
            }
            for queued in &guard.queue {
                queued.cancel.cancel();
            }
            self.shared.cv.notify_all();
        }
        if let Some(join) = self.worker_join.take() {
            let _ = join.join();
        }
    }
}

fn run_worker_loop(shared: Arc<WorkerShared>) {
    loop {
        let next_job = {
            let mut guard = match shared.state.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            while guard.queue.is_empty() && !guard.shutdown {
                guard = match shared.cv.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.shutdown {
                return;
            }
            let Some(job) = guard.queue.pop_front() else {
                continue;
            };
            guard.active_job = Some(ActiveJobInfo {
                job_id: job.job_id,
                tool_id: job.provider.id().clone(),
                cancel: job.cancel.clone(),
            });
            job
        };

        let tool_id = next_job.provider.id().clone();
        let spec = next_job.provider.spec().clone();

        if next_job.cancel.is_cancelled() {
            shared.emit(ToolInstallEvent::Cancelled {
                job_id: next_job.job_id,
                tool_id: tool_id.clone(),
            });
        } else {
            shared.emit(ToolInstallEvent::Started {
                job_id: next_job.job_id,
                tool_id: tool_id.clone(),
                display_name: spec.display_name.clone(),
                version: spec.version.clone(),
            });

            let result = install_tool_with_staging(
                &shared.tools_root,
                next_job.job_id,
                next_job.provider.as_ref(),
                shared.downloader.as_ref(),
                shared.extractor.as_ref(),
                &next_job.cancel,
                &mut |stage| {
                    shared.emit(ToolInstallEvent::Progress {
                        job_id: next_job.job_id,
                        tool_id: tool_id.clone(),
                        stage,
                    });
                },
            );

            match result {
                Ok(outcome) => shared.emit(ToolInstallEvent::Completed {
                    job_id: next_job.job_id,
                    tool_id: tool_id.clone(),
                    version: outcome.version,
                    install_dir: outcome.install_dir,
                }),
                Err(ToolError::Cancelled) => shared.emit(ToolInstallEvent::Cancelled {
                    job_id: next_job.job_id,
                    tool_id: tool_id.clone(),
                }),
                Err(err) => shared.emit(ToolInstallEvent::Failed {
                    job_id: next_job.job_id,
                    tool_id: tool_id.clone(),
                    error: err.to_string(),
                    retryable: err.is_retryable(),
                }),
            }
        }

        if let Ok(mut guard) = shared.state.lock() {
            guard.active_job = None;
        }
    }
}
