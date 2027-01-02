//! Transições de ciclo de vida do coordenador LSP (start/update, restart, stop e spawn de sessão).

use super::jdtls_config::{
    LspWorkspaceConfig, WorkspaceLspSettingsSnapshot, build_jdtls_launch_spec,
    build_workspace_lsp_snapshot, ensure_isolated_jdtls_data_dir,
};
use super::session::{
    ActiveSession, CoordinatorShared, LspEvent, LspServerStatus, SessionSyncState,
    apply_incremental_workspace_update_locked, send_initialize_request, terminate_session,
};
use super::session_events::{handle_transport_event, spawn_stderr_drain};
use super::transport::LspTransport;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

static NEXT_SESSION_GEN: AtomicU64 = AtomicU64::new(1);

pub(super) fn run_start_or_update_workspace(
    shared: &Arc<CoordinatorShared>,
    config: LspWorkspaceConfig,
) -> Result<(), String> {
    if config.projects.is_empty() {
        if let Ok(mut guard) = shared.inner.lock() {
            if guard
                .last_config
                .as_ref()
                .is_some_and(|prev| prev.workspace_id != config.workspace_id)
            {
                guard.open_docs.clear();
            }
            guard.last_config = Some(config);
        }
        run_stop_with_status(
            shared,
            LspServerStatus::Unavailable {
                reason: "Nenhum projeto Java/Maven em disco no workspace ativo.".to_owned(),
            },
        );
        return Ok(());
    }

    let snapshot = build_workspace_lsp_snapshot(&config)?;
    let compatible_update = {
        let mut guard = shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do coordenador LSP corrompido.".to_owned())?;
        let is_alive = !matches!(guard.status, LspServerStatus::Unavailable { .. });
        let matched = guard
            .session
            .as_ref()
            .filter(|s| is_alive && s.is_compatible_with(&config))
            .cloned();

        if let Some(session) = matched {
            guard.last_config = Some(config.clone());
            let mut sync_state = session
                .sync_state
                .lock()
                .map_err(|_| "Estado de sincronização LSP corrompido.".to_owned())?;
            if sync_state.initialized {
                apply_incremental_workspace_update_locked(&session, snapshot.clone())?;
            } else {
                // Sessão ainda em `Initializing`: enfileira snapshot sem matar nem recriar JVM.
                sync_state.pending_snapshot = Some(snapshot.clone());
            }
            true
        } else {
            false
        }
    };

    if compatible_update {
        return Ok(());
    }

    start_fresh_session(shared, config, snapshot)
}

pub(super) fn run_restart(shared: &Arc<CoordinatorShared>) -> Result<(), String> {
    let last_config = shared
        .inner
        .lock()
        .ok()
        .and_then(|g| g.last_config.clone())
        .ok_or_else(|| "Nenhuma configuração de workspace registrada para reiniciar.".to_owned())?;

    if last_config.projects.is_empty() {
        run_stop_with_status(
            shared,
            LspServerStatus::Unavailable {
                reason: "Nenhum projeto Java/Maven em disco no workspace ativo.".to_owned(),
            },
        );
        return Ok(());
    }

    let snapshot = build_workspace_lsp_snapshot(&last_config)?;
    start_fresh_session(shared, last_config, snapshot)
}

pub(super) fn run_stop_with_status(shared: &Arc<CoordinatorShared>, status: LspServerStatus) {
    let (old_session, new_gen, changed) = {
        let Ok(mut guard) = shared.inner.lock() else {
            return;
        };
        let new_gen = NEXT_SESSION_GEN.fetch_add(1, Ordering::Relaxed);
        guard.current_generation = new_gen;
        guard.service_ready = false;
        guard.active_progress_tokens.clear();
        let changed = guard.status != status;
        guard.status = status.clone();
        (guard.session.take(), new_gen, changed)
    };

    if let Some(sess) = old_session {
        terminate_session(&sess);
    }
    if changed {
        shared.emit(LspEvent::StatusChanged {
            generation: new_gen,
            status,
        });
    }
}

fn start_fresh_session(
    shared: &Arc<CoordinatorShared>,
    config: LspWorkspaceConfig,
    snapshot: WorkspaceLspSettingsSnapshot,
) -> Result<(), String> {
    let data_dir =
        ensure_isolated_jdtls_data_dir(&config.resolved_data_root(), &config.workspace_id)?;
    let spec = build_jdtls_launch_spec(
        &config.jdtls,
        &config.server_jdk,
        &data_dir,
        config.effective_max_heap_mb(),
    );

    let generation = NEXT_SESSION_GEN.fetch_add(1, Ordering::Relaxed);
    let old_session = {
        let mut guard = shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        if guard
            .last_config
            .as_ref()
            .is_some_and(|prev| prev.workspace_id != config.workspace_id)
        {
            guard.open_docs.clear();
        }
        guard.current_generation = generation;
        guard.service_ready = false;
        guard.active_progress_tokens.clear();
        guard.last_config = Some(config.clone());
        guard.status = LspServerStatus::Initializing;
        guard.session.take()
    };
    if let Some(old) = old_session {
        terminate_session(&old);
    }
    shared.emit(LspEvent::StatusChanged {
        generation,
        status: LspServerStatus::Initializing,
    });

    let spawned = match shared.spawner.spawn(&spec) {
        Ok(proc_io) => proc_io,
        Err(err) => {
            shared.update_status_for_generation(
                generation,
                LspServerStatus::Unavailable {
                    reason: err.clone(),
                },
            );
            return Err(err);
        }
    };

    let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
    if let Some(stderr_stream) = spawned.stderr {
        spawn_stderr_drain(
            stderr_stream,
            Arc::clone(shared),
            generation,
            Arc::clone(&stderr_tail),
        );
    }

    let settings_snapshot = Arc::new(Mutex::new(snapshot.clone()));
    let session_holder: Arc<Mutex<Option<Weak<ActiveSession>>>> = Arc::new(Mutex::new(None));

    let shared_for_events = Arc::clone(shared);
    let snap_for_events = Arc::clone(&settings_snapshot);
    let holder_for_events = Arc::clone(&session_holder);
    let tail_for_events = Arc::clone(&stderr_tail);
    let transport = LspTransport::start(
        spawned.stdout,
        spawned.stdin,
        Arc::new(move |ev| {
            handle_transport_event(
                ev,
                generation,
                &shared_for_events,
                &snap_for_events,
                &holder_for_events,
                &tail_for_events,
            );
        }),
    );

    let max_heap_mb = config.effective_max_heap_mb();
    let session = Arc::new(ActiveSession {
        generation,
        workspace_id: config.workspace_id,
        jdtls_home: config.jdtls.home,
        server_jdk_home: config.server_jdk.home,
        max_heap_mb,
        initialized: AtomicBool::new(false),
        terminated: AtomicBool::new(false),
        transport,
        process: spawned.handle,
        settings_snapshot,
        sync_state: Mutex::new(SessionSyncState::new()),
        server_capabilities: Mutex::new(None),
        in_flight_requests: Mutex::new(HashMap::new()),
        stderr_tail,
    });

    if let Ok(mut holder) = session_holder.lock() {
        *holder = Some(Arc::downgrade(&session));
    }

    {
        let mut guard = shared
            .inner
            .lock()
            .map_err(|_| "Estado interno do LSP corrompido.".to_owned())?;
        if guard.current_generation != generation {
            drop(guard);
            terminate_session(&session);
            return Ok(());
        }
        guard.session = Some(Arc::clone(&session));
    }

    if let Err(err) = send_initialize_request(&session, &snapshot, Arc::clone(shared)) {
        if let Ok(mut guard) = shared.inner.lock()
            && guard.current_generation == generation
        {
            guard.session = None;
        }
        terminate_session(&session);
        shared.update_status_for_generation(
            generation,
            LspServerStatus::Unavailable {
                reason: err.clone(),
            },
        );
        return Err(err);
    }

    Ok(())
}
