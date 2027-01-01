use super::curl_downloader::SystemCurlDownloader;
use super::installer::install_tool_with_staging;
use super::registry::ToolRegistry;
use super::tar_extractor::SystemTarExtractor;
use super::types::{
    ToolCancelHandle, ToolDownloader, ToolError, ToolExtractor, ToolId, ToolInstallEvent,
    ToolInstallStage, ToolProvider,
};
use crate::runtime::WakeCallback;
use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

static NEXT_TOOL_JOB_ID: AtomicU64 = AtomicU64::new(1);

const DROP_SHUTDOWN_WAIT: Duration = Duration::from_millis(250);
const DOWNLOAD_PROGRESS_MIN_INTERVAL: Duration = Duration::from_millis(40);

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
    worker_alive: bool,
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
    fn lock_state(&self) -> std::sync::MutexGuard<'_, WorkerState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn wake_now(&self) {
        if let Some(wake) = &self.waker {
            wake();
        }
    }

    fn emit_non_terminal(&self, event: ToolInstallEvent) {
        let should_wake = {
            let guard = self.lock_state();
            let _ = self.event_tx.send(event);
            !guard.shutdown
        };
        if should_wake {
            self.wake_now();
        }
    }

    fn finish_active_job(&self, event: ToolInstallEvent) {
        let should_wake = {
            let mut guard = self.lock_state();
            guard.active_job = None;
            let _ = self.event_tx.send(event);
            !guard.shutdown
        };
        if should_wake {
            self.wake_now();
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
            state: Mutex::new(WorkerState {
                worker_alive: true,
                ..WorkerState::default()
            }),
            cv: Condvar::new(),
        });

        let worker_shared = Arc::clone(&shared);
        let worker_join = match thread::Builder::new()
            .name("black-hole-tools-manager".to_owned())
            .spawn(move || run_worker_loop(worker_shared))
        {
            Ok(join) => Some(join),
            Err(_) => {
                if let Ok(mut guard) = shared.state.lock() {
                    guard.worker_alive = false;
                }
                None
            }
        };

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
        if !guard.worker_alive {
            return Err("Worker em background do ToolManager não está ativo.".to_owned());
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
        if has_active_or_queued {
            let _ = self.shared.event_tx.send(ToolInstallEvent::Progress {
                job_id,
                tool_id: tool_id.clone(),
                stage: ToolInstallStage::Queued,
            });
        }
        let should_wake = has_active_or_queued && !guard.shutdown;
        self.shared.cv.notify_one();
        drop(guard);

        if should_wake {
            self.shared.wake_now();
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
        let Ok(mut guard) = self.shared.state.lock() else {
            return false;
        };
        let mut matched = false;
        if let Some(active) = &guard.active_job
            && &active.tool_id == tool_id
        {
            active.cancel.cancel();
            matched = true;
        }

        let mut remaining = VecDeque::with_capacity(guard.queue.len());
        let mut cancelled_queued = Vec::new();
        while let Some(job) = guard.queue.pop_front() {
            if job.provider.id() == tool_id {
                job.cancel.cancel();
                cancelled_queued.push((job.job_id, job.provider.id().clone()));
                matched = true;
            } else {
                remaining.push_back(job);
            }
        }
        guard.queue = remaining;

        for (job_id, tid) in &cancelled_queued {
            let _ = self.shared.event_tx.send(ToolInstallEvent::Cancelled {
                job_id: *job_id,
                tool_id: tid.clone(),
            });
        }
        let should_wake = !cancelled_queued.is_empty() && !guard.shutdown;
        drop(guard);

        if should_wake {
            self.shared.wake_now();
        }
        matched
    }

    /// Solicita cancelamento de todos os jobs ativos e na fila.
    pub fn cancel_all(&self) {
        let Ok(mut guard) = self.shared.state.lock() else {
            return;
        };
        if let Some(active) = &guard.active_job {
            active.cancel.cancel();
        }
        let mut emitted_any = false;
        while let Some(job) = guard.queue.pop_front() {
            job.cancel.cancel();
            let _ = self.shared.event_tx.send(ToolInstallEvent::Cancelled {
                job_id: job.job_id,
                tool_id: job.provider.id().clone(),
            });
            emitted_any = true;
        }
        let should_wake = emitted_any && !guard.shutdown;
        drop(guard);

        if should_wake {
            self.shared.wake_now();
        }
    }

    pub fn is_busy(&self, tool_id: &ToolId) -> bool {
        let Ok(guard) = self.shared.state.lock() else {
            return false;
        };
        if guard.shutdown || !guard.worker_alive {
            return false;
        }
        let active_match = guard
            .active_job
            .as_ref()
            .is_some_and(|job| &job.tool_id == tool_id && !job.cancel.is_cancelled());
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
        let mut guard = self.shared.lock_state();
        guard.shutdown = true;
        if let Some(active) = &guard.active_job {
            active.cancel.cancel();
        }
        for queued in guard.queue.drain(..) {
            queued.cancel.cancel();
        }
        self.shared.cv.notify_all();

        let deadline = Instant::now() + DROP_SHUTDOWN_WAIT;
        while guard.worker_alive {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if remaining.is_zero() {
                break;
            }
            match self.shared.cv.wait_timeout(guard, remaining) {
                Ok((next_guard, wait_res)) => {
                    guard = next_guard;
                    if wait_res.timed_out() {
                        break;
                    }
                }
                Err(_) => return,
            }
        }
        let worker_finished = !guard.worker_alive;
        drop(guard);

        if worker_finished && let Some(join) = self.worker_join.take() {
            let _ = join.join();
        } else {
            // Evita bloquear indefinidamente a thread da UI caso o backend demore para encerrar.
            self.worker_join.take();
        }
    }
}

struct WorkerAliveGuard {
    shared: Arc<WorkerShared>,
}

impl Drop for WorkerAliveGuard {
    fn drop(&mut self) {
        let mut guard = self.shared.lock_state();
        guard.worker_alive = false;
        self.shared.cv.notify_all();
    }
}

struct ActiveJobGuard<'a> {
    shared: &'a WorkerShared,
    job_id: u64,
    tool_id: ToolId,
    completed: bool,
}

impl<'a> ActiveJobGuard<'a> {
    fn new(shared: &'a WorkerShared, job_id: u64, tool_id: ToolId) -> Self {
        Self {
            shared,
            job_id,
            tool_id,
            completed: false,
        }
    }

    fn finish(mut self, terminal_event: ToolInstallEvent) {
        self.completed = true;
        self.shared.finish_active_job(terminal_event);
    }
}

impl Drop for ActiveJobGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            self.shared.finish_active_job(ToolInstallEvent::Failed {
                job_id: self.job_id,
                tool_id: self.tool_id.clone(),
                error: "Instalação interrompida por falha interna inesperada.".to_owned(),
                retryable: true,
            });
        }
    }
}

#[derive(Default)]
struct DownloadProgressThrottle {
    last_emitted_at: Option<Instant>,
    emitted_complete: bool,
}

impl DownloadProgressThrottle {
    fn should_emit(&mut self, stage: &ToolInstallStage) -> bool {
        match stage {
            ToolInstallStage::Downloading {
                downloaded_bytes,
                total_bytes,
                ..
            } => {
                let now = Instant::now();
                let is_complete =
                    total_bytes.is_some_and(|total| total > 0 && *downloaded_bytes >= total);
                let emit = match self.last_emitted_at {
                    None => true,
                    Some(_) if is_complete && !self.emitted_complete => true,
                    Some(prev) => {
                        now.saturating_duration_since(prev) >= DOWNLOAD_PROGRESS_MIN_INTERVAL
                    }
                };
                if emit {
                    self.last_emitted_at = Some(now);
                    if is_complete {
                        self.emitted_complete = true;
                    }
                }
                emit
            }
            _ => {
                self.last_emitted_at = None;
                self.emitted_complete = false;
                true
            }
        }
    }
}

fn run_worker_loop(shared: Arc<WorkerShared>) {
    let _alive_guard = WorkerAliveGuard {
        shared: Arc::clone(&shared),
    };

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
            if job.cancel.is_cancelled() {
                let _ = shared.event_tx.send(ToolInstallEvent::Cancelled {
                    job_id: job.job_id,
                    tool_id: job.provider.id().clone(),
                });
                let should_wake = !guard.shutdown;
                drop(guard);
                if should_wake {
                    shared.wake_now();
                }
                continue;
            }
            guard.active_job = Some(ActiveJobInfo {
                job_id: job.job_id,
                tool_id: job.provider.id().clone(),
                cancel: job.cancel.clone(),
            });
            job
        };

        let tool_id = next_job.provider.id().clone();
        let spec = next_job.provider.spec().clone();
        let job_guard = ActiveJobGuard::new(&shared, next_job.job_id, tool_id.clone());

        shared.emit_non_terminal(ToolInstallEvent::Started {
            job_id: next_job.job_id,
            tool_id: tool_id.clone(),
            display_name: spec.display_name.clone(),
            version: spec.version.clone(),
        });

        let mut throttle = DownloadProgressThrottle::default();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            install_tool_with_staging(
                &shared.tools_root,
                next_job.job_id,
                next_job.provider.as_ref(),
                shared.downloader.as_ref(),
                shared.extractor.as_ref(),
                &next_job.cancel,
                &mut |stage| {
                    if throttle.should_emit(&stage) {
                        shared.emit_non_terminal(ToolInstallEvent::Progress {
                            job_id: next_job.job_id,
                            tool_id: tool_id.clone(),
                            stage,
                        });
                    }
                },
            )
        }));

        let terminal_event = match outcome {
            Ok(Ok(installed)) => ToolInstallEvent::Completed {
                job_id: next_job.job_id,
                tool_id: tool_id.clone(),
                version: installed.version,
                install_dir: installed.install_dir,
            },
            Ok(Err(ToolError::Cancelled)) => ToolInstallEvent::Cancelled {
                job_id: next_job.job_id,
                tool_id: tool_id.clone(),
            },
            Ok(Err(err)) => ToolInstallEvent::Failed {
                job_id: next_job.job_id,
                tool_id: tool_id.clone(),
                error: err.to_string(),
                retryable: err.is_retryable(),
            },
            Err(panic_payload) => ToolInstallEvent::Failed {
                job_id: next_job.job_id,
                tool_id: tool_id.clone(),
                error: format!(
                    "Falha interna inesperada durante a instalação: {}",
                    format_panic_payload(panic_payload)
                ),
                retryable: true,
            },
        };

        // Limpa `active_job` sob mutex ANTES de emitir o evento terminal + `wake()`.
        job_guard.finish(terminal_event);
    }
}

fn format_panic_payload(payload: Box<dyn Any + Send>) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "erro interno não especificado".to_owned()
    }
}
