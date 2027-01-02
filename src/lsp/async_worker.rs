//! Worker assíncrono dedicado para executar operações bloqueantes de ciclo de vida do JDT LS
//! (snapshot de disco, spawn de JVM e shutdown/terminate) fora da thread de UI.

use super::jdtls_config::LspWorkspaceConfig;
use super::lifecycle::{run_restart, run_start_or_update_workspace, run_stop_with_status};
use super::session::{CoordinatorShared, LspEvent, LspServerStatus};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::thread;

pub(super) enum LifecycleCommand {
    StartOrUpdate {
        seq: u64,
        config: Box<LspWorkspaceConfig>,
    },
    Restart {
        seq: u64,
    },
    Stop {
        seq: u64,
    },
}

pub(super) struct AsyncLifecycleWorker {
    tx: mpsc::Sender<LifecycleCommand>,
}

impl AsyncLifecycleWorker {
    pub(super) fn spawn(shared: Arc<CoordinatorShared>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<LifecycleCommand>();
        thread::Builder::new()
            .name("black-hole-lsp-lifecycle".to_owned())
            .spawn(move || run_worker_loop(shared, rx))
            .map_err(|err| format!("Falha ao iniciar worker assíncrono do LSP: {err}"))?;
        Ok(Self { tx })
    }

    pub(super) fn send(&self, cmd: LifecycleCommand) -> Result<(), String> {
        self.tx
            .send(cmd)
            .map_err(|_| "Worker assíncrono do LSP foi encerrado.".to_owned())
    }
}

fn run_worker_loop(shared: Arc<CoordinatorShared>, rx: mpsc::Receiver<LifecycleCommand>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            LifecycleCommand::StartOrUpdate { seq, config } => {
                if shared.async_op_seq.load(Ordering::SeqCst) != seq {
                    continue;
                }
                if let Err(err) = run_start_or_update_workspace(&shared, *config)
                    && shared.async_op_seq.load(Ordering::SeqCst) == seq
                {
                    shared.emit(LspEvent::ServerLog {
                        message: err.clone(),
                    });
                    run_stop_with_status(&shared, LspServerStatus::Unavailable { reason: err });
                }
            }
            LifecycleCommand::Restart { seq } => {
                if shared.async_op_seq.load(Ordering::SeqCst) != seq {
                    continue;
                }
                if let Err(err) = run_restart(&shared)
                    && shared.async_op_seq.load(Ordering::SeqCst) == seq
                {
                    shared.emit(LspEvent::ServerLog {
                        message: err.clone(),
                    });
                    run_stop_with_status(&shared, LspServerStatus::Unavailable { reason: err });
                }
            }
            LifecycleCommand::Stop { seq } => {
                if shared.async_op_seq.load(Ordering::SeqCst) != seq {
                    continue;
                }
                run_stop_with_status(
                    &shared,
                    LspServerStatus::Unavailable {
                        reason: "Servidor Eclipse JDT LS encerrado.".to_owned(),
                    },
                );
            }
        }
    }
}
