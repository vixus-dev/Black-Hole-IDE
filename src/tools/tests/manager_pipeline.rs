use super::*;
use crate::tools::installer::promote_staged_dir_with;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn collect_events_until<F>(
    manager: &ToolManager,
    timeout: Duration,
    mut predicate: F,
) -> (bool, Vec<ToolInstallEvent>)
where
    F: FnMut(&[ToolInstallEvent]) -> bool,
{
    let mut events = Vec::new();
    let ok = wait_until(timeout, || {
        events.extend(manager.poll_events());
        predicate(&events)
    });
    (ok, events)
}

fn registry_with_custom_sha(sha256: &str) -> ToolRegistry {
    struct CustomJdtlsProvider(ToolSpec);
    impl ToolProvider for CustomJdtlsProvider {
        fn id(&self) -> &ToolId {
            &self.0.id
        }
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        fn validate_install_dir(&self, install_dir: &Path) -> Result<(), String> {
            validate_jdtls_home(install_dir).map(|_| ())
        }
    }

    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(CustomJdtlsProvider(ToolSpec {
        id: ToolId::JDTLS,
        display_name: "Eclipse JDT Language Server".to_owned(),
        version: JDTLS_PINNED_VERSION.to_owned(),
        download_url: "https://example.invalid/jdtls.tar.gz".to_owned(),
        sha256: sha256.to_owned(),
        archive_format: ToolArchiveFormat::TarGz,
        relative_install_dir: "jdtls".to_owned(),
    })));
    registry
}

#[test]
fn manager_pipeline_installs_with_progress_waker_manifest_and_cleans_staging() {
    let root = test_root("manager-success");
    let tools_root = root.path.join("tools");
    let payload = b"deterministic-jdtls-tarball-payload".to_vec();
    let payload_sha = sha256_hex(&payload);

    let (woke, wake_cb) = make_wake_flag();
    let downloader = Arc::new(MockDownloader::from_bytes(payload));
    let extractor = Arc::new(MockExtractor::jdtls_fixture("v1"));

    let manager = ToolManager::with_backends(
        tools_root.clone(),
        registry_with_custom_sha(&payload_sha),
        downloader,
        extractor,
        Some(wake_cb),
    );

    let handle = manager.enqueue_install(&ToolId::JDTLS).unwrap();
    // Segunda chamada enquanto ativo/pendente retorna o mesmo job_id (idempotente)
    let dup = manager.enqueue_install(&ToolId::JDTLS).unwrap();
    assert_eq!(dup.job_id, handle.job_id);

    let (completed, events) = collect_events_until(&manager, Duration::from_secs(5), |evs| {
        evs.iter()
            .any(|ev| matches!(ev, ToolInstallEvent::Completed { .. }))
    });
    assert!(completed, "eventos recebidos: {events:?}");
    assert!(woke.load(Ordering::SeqCst));

    assert!(
        events
            .iter()
            .any(|e| matches!(e, ToolInstallEvent::Started { .. }))
    );
    assert!(events.iter().any(|e| matches!(
        e,
        ToolInstallEvent::Progress {
            stage: ToolInstallStage::Downloading { .. },
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        ToolInstallEvent::Progress {
            stage: ToolInstallStage::VerifyingSha256,
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        ToolInstallEvent::Progress {
            stage: ToolInstallStage::Extracting { .. },
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        ToolInstallEvent::Progress {
            stage: ToolInstallStage::Promoting,
            ..
        }
    )));

    let outcome = detect_jdtls_with_config(&JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root: tools_root.clone(),
        portable_dir: None,
        jdtls_home_env: None,
        path_dirs: Vec::new(),
        standalone_dirs: Vec::new(),
    });
    match outcome {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Managed);
            assert!(!inst.update_available);
            assert_eq!(
                inst.manifest.as_ref().map(|m| m.sha256.as_str()),
                Some(payload_sha.as_str())
            );
        }
        other => panic!("esperado Found gerenciada, obtido {other:?}"),
    }

    let staging_entries: Vec<_> = fs::read_dir(tools_root.join(".staging")).unwrap().collect();
    assert!(staging_entries.is_empty(), "staging deveria estar vazio");
}

#[test]
fn manager_checksum_mismatch_cleans_staging_and_preserves_previous_install() {
    let root = test_root("manager-sha-fail");
    let tools_root = root.path.join("tools");
    let existing = create_fake_jdtls_dir(
        &tools_root.join("jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    fs::write(existing.join("keep-me.txt"), b"previous-version").unwrap();

    let expected_sha = sha256_hex(b"expected-official-bytes");
    let downloader = Arc::new(MockDownloader::from_bytes(b"tampered-bytes".to_vec()));
    let extractor = Arc::new(MockExtractor::jdtls_fixture("should-not-run"));

    let manager = ToolManager::with_backends(
        tools_root.clone(),
        registry_with_custom_sha(&expected_sha),
        downloader,
        extractor.clone(),
        None,
    );

    manager.enqueue_install(&ToolId::JDTLS).unwrap();

    let (failed, events) = collect_events_until(&manager, Duration::from_secs(5), |evs| {
        evs.iter()
            .any(|ev| matches!(ev, ToolInstallEvent::Failed { .. }))
    });
    assert!(failed, "eventos={events:?}");
    assert_eq!(extractor.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        fs::read_to_string(existing.join("keep-me.txt")).unwrap(),
        "previous-version"
    );
    let staging_entries: Vec<_> = fs::read_dir(tools_root.join(".staging")).unwrap().collect();
    assert!(staging_entries.is_empty());
}

#[test]
fn manager_cancellation_cleans_temp_files_and_supports_retry() {
    let root = test_root("manager-cancel-retry");
    let tools_root = root.path.join("tools");
    let payload = vec![b'x'; 8 * 1024];
    let payload_sha = sha256_hex(&payload);

    let downloader = Arc::new(MockDownloader::slow_chunks(
        payload.clone(),
        512,
        Duration::from_millis(25),
    ));
    let extractor = Arc::new(MockExtractor::jdtls_fixture("retry-ok"));

    let manager = ToolManager::with_backends(
        tools_root.clone(),
        registry_with_custom_sha(&payload_sha),
        downloader.clone(),
        extractor,
        None,
    );

    let handle = manager.enqueue_install(&ToolId::JDTLS).unwrap();
    let mut events = Vec::new();
    let saw_download = wait_until(Duration::from_secs(3), || {
        events.extend(manager.poll_events());
        events.iter().any(|e| {
            matches!(
                e,
                ToolInstallEvent::Progress {
                    stage: ToolInstallStage::Downloading { .. },
                    ..
                }
            )
        })
    });
    assert!(saw_download);

    handle.cancel();
    let saw_cancel = wait_until(Duration::from_secs(3), || {
        events.extend(manager.poll_events());
        events
            .iter()
            .any(|e| matches!(e, ToolInstallEvent::Cancelled { .. }))
    });
    assert!(saw_cancel, "eventos={events:?}");
    assert!(!tools_root.join("jdtls").exists());
    let staging_entries: Vec<_> = fs::read_dir(tools_root.join(".staging")).unwrap().collect();
    assert!(staging_entries.is_empty());

    // Agora faz retry rápido com sucesso
    downloader.set_payload(payload);
    manager.retry_install(&ToolId::JDTLS).unwrap();
    let completed = wait_until(Duration::from_secs(5), || {
        events.extend(manager.poll_events());
        events
            .iter()
            .any(|e| matches!(e, ToolInstallEvent::Completed { .. }))
    });
    assert!(completed, "eventos={events:?}");
    assert!(validate_jdtls_home(&tools_root.join("jdtls")).is_ok());
}

#[test]
fn manager_unsafe_extraction_cleans_staging_without_touching_destination() {
    let root = test_root("manager-unsafe-extract");
    let tools_root = root.path.join("tools");
    let payload = b"ok-bytes".to_vec();
    let sha = sha256_hex(&payload);

    let downloader = Arc::new(MockDownloader::from_bytes(payload));
    let extractor = Arc::new(MockExtractor::custom(|_dest, _cancel| {
        Err(ToolError::UnsafeArchiveEntry(
            "entrada ../evil bloqueada".to_owned(),
        ))
    }));

    let manager = ToolManager::with_backends(
        tools_root.clone(),
        registry_with_custom_sha(&sha),
        downloader,
        extractor,
        None,
    );
    manager.enqueue_install(&ToolId::JDTLS).unwrap();

    let (failed, _) = collect_events_until(&manager, Duration::from_secs(3), |evs| {
        evs.iter()
            .any(|e| matches!(e, ToolInstallEvent::Failed { .. }))
    });
    assert!(failed);
    assert!(!tools_root.join("jdtls").exists());
    assert!(
        fs::read_dir(tools_root.join(".staging"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn promote_staged_dir_rolls_back_previous_install_on_second_rename_failure() {
    let root = test_root("promote-rollback");
    let dest = root.path.join("jdtls");
    let staged = root.path.join("staged");
    let backup = root.path.join("backup");

    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("marker.txt"), b"old-stable").unwrap();
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("marker.txt"), b"new-broken").unwrap();

    let mut step = 0usize;
    let err = promote_staged_dir_with(&staged, &dest, &backup, |from, to| {
        step += 1;
        if step == 2 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated promote failure",
            ));
        }
        fs::rename(from, to)
    })
    .unwrap_err();

    assert!(err.to_string().contains("rollback"), "err={err}");
    assert_eq!(
        fs::read_to_string(dest.join("marker.txt")).unwrap(),
        "old-stable"
    );
}

#[test]
fn tool_registry_supports_additional_providers_beyond_jdtls() {
    struct MockPythonProvider(ToolSpec);
    impl ToolProvider for MockPythonProvider {
        fn id(&self) -> &ToolId {
            &self.0.id
        }
        fn spec(&self) -> &ToolSpec {
            &self.0
        }
        fn validate_install_dir(&self, install_dir: &Path) -> Result<(), String> {
            if install_dir.join("python.bin").is_file() {
                Ok(())
            } else {
                Err("python.bin ausente".to_owned())
            }
        }
    }

    let root = test_root("registry-extensible");
    let tools_root = root.path.join("tools");
    let payload = b"python-bundle".to_vec();
    let sha = sha256_hex(&payload);
    let python_id = ToolId::new("python").unwrap();

    let mut registry = ToolRegistry::with_defaults();
    registry.register(Arc::new(MockPythonProvider(ToolSpec {
        id: python_id.clone(),
        display_name: "Python Toolchain".to_owned(),
        version: "3.13.0".to_owned(),
        download_url: "https://example.invalid/python.tar.gz".to_owned(),
        sha256: sha,
        archive_format: ToolArchiveFormat::TarGz,
        relative_install_dir: "python".to_owned(),
    })));
    assert_eq!(registry.list_specs().len(), 2);

    let downloader = Arc::new(MockDownloader::from_bytes(payload));
    let extractor = Arc::new(MockExtractor::custom(|dest, _| {
        fs::write(dest.join("python.bin"), b"ok").map_err(|e| ToolError::Io(e.to_string()))
    }));

    let manager =
        ToolManager::with_backends(tools_root.clone(), registry, downloader, extractor, None);
    manager.enqueue_install(&python_id).unwrap();

    let (done, events) = collect_events_until(&manager, Duration::from_secs(3), |evs| {
        evs.iter()
            .any(|e| matches!(e, ToolInstallEvent::Completed { .. }))
    });
    assert!(done, "eventos={events:?}");
    assert!(tools_root.join("python").join("python.bin").is_file());
    assert!(
        read_manifest_in_dir(&tools_root.join("python"))
            .unwrap()
            .is_some()
    );
}

#[test]
fn manager_download_failure_emits_retryable_error_and_retry_succeeds() {
    let root = test_root("manager-download-fail-retry");
    let tools_root = root.path.join("tools");
    let payload = b"recovered-payload".to_vec();
    let sha = sha256_hex(&payload);

    let downloader = Arc::new(MockDownloader::failing(ToolError::DownloadFailed(
        "HTTP 503 Service Unavailable".to_owned(),
    )));
    let extractor = Arc::new(MockExtractor::jdtls_fixture("recovered"));

    let manager = ToolManager::with_backends(
        tools_root.clone(),
        registry_with_custom_sha(&sha),
        downloader.clone(),
        extractor,
        None,
    );
    assert_eq!(manager.tools_root(), tools_root.as_path());
    assert_eq!(manager.registry().list_specs().len(), 1);

    let first_handle = manager.enqueue_install(&ToolId::JDTLS).unwrap();
    assert_eq!(first_handle.tool_id, ToolId::JDTLS);
    assert!(!first_handle.is_cancelled());

    let mut events = Vec::new();
    let saw_fail = wait_until(Duration::from_secs(3), || {
        events.extend(manager.poll_events());
        events.iter().any(|e| {
            matches!(
                e,
                ToolInstallEvent::Failed {
                    retryable: true,
                    ..
                }
            )
        })
    });
    assert!(saw_fail, "eventos={events:?}");
    assert!(!manager.is_busy(&ToolId::JDTLS));

    downloader.set_payload(payload);
    manager.retry_install(&ToolId::JDTLS).unwrap();
    let completed = wait_until(Duration::from_secs(3), || {
        events.extend(manager.poll_events());
        events
            .iter()
            .any(|e| matches!(e, ToolInstallEvent::Completed { .. }))
    });
    assert!(completed, "eventos={events:?}");
}

struct SimpleFileProvider {
    spec: ToolSpec,
    marker_file: &'static str,
}

impl ToolProvider for SimpleFileProvider {
    fn id(&self) -> &ToolId {
        &self.spec.id
    }
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    fn validate_install_dir(&self, install_dir: &Path) -> Result<(), String> {
        if install_dir.join(self.marker_file).is_file() {
            Ok(())
        } else {
            Err(format!("{} ausente", self.marker_file))
        }
    }
}

fn two_tool_registry(sha: &str) -> (ToolRegistry, ToolId, ToolId) {
    let tool_a = ToolId::new("alpha").unwrap();
    let tool_b = ToolId::new("beta").unwrap();
    let mut reg = ToolRegistry::new();
    for (id, dir) in [(&tool_a, "alpha"), (&tool_b, "beta")] {
        reg.register(Arc::new(SimpleFileProvider {
            spec: ToolSpec {
                id: id.clone(),
                display_name: format!("Tool {dir}"),
                version: "1.0.0".to_owned(),
                download_url: format!("https://example.invalid/{dir}.tar.gz"),
                sha256: sha.to_owned(),
                archive_format: ToolArchiveFormat::TarGz,
                relative_install_dir: dir.to_owned(),
            },
            marker_file: "ok.bin",
        }));
    }
    (reg, tool_a, tool_b)
}

#[test]
fn manager_queue_emits_queued_strictly_before_started_and_completed() {
    let root = test_root("manager-queue-order");
    let tools_root = root.path.join("tools");
    let payload = vec![b'a'; 2048];
    let sha = sha256_hex(&payload);
    let (registry, tool_a, tool_b) = two_tool_registry(&sha);

    let downloader = Arc::new(MockDownloader::slow_chunks(
        payload,
        512,
        Duration::from_millis(15),
    ));
    let extractor = Arc::new(MockExtractor::custom(|dest, _| {
        fs::write(dest.join("ok.bin"), b"ok").map_err(|e| ToolError::Io(e.to_string()))
    }));
    let manager = ToolManager::with_backends(tools_root, registry, downloader, extractor, None);

    let h_a = manager.enqueue_install(&tool_a).unwrap();
    let h_b = manager.enqueue_install(&tool_b).unwrap();
    assert_ne!(h_a.job_id, h_b.job_id);

    let (done, events) = collect_events_until(&manager, Duration::from_secs(5), |evs| {
        evs.iter()
            .filter(|e| matches!(e, ToolInstallEvent::Completed { .. }))
            .count()
            == 2
    });
    assert!(done, "eventos={events:?}");

    let b_events: Vec<&ToolInstallEvent> = events
        .iter()
        .filter(|e| e.tool_id() == &tool_b && e.job_id() == h_b.job_id)
        .collect();
    let idx_queued = b_events
        .iter()
        .position(|e| {
            matches!(
                e,
                ToolInstallEvent::Progress {
                    stage: ToolInstallStage::Queued,
                    ..
                }
            )
        })
        .expect("Queued ausente para beta");
    let idx_started = b_events
        .iter()
        .position(|e| matches!(e, ToolInstallEvent::Started { .. }))
        .expect("Started ausente para beta");
    let idx_completed = b_events
        .iter()
        .position(|e| e.is_terminal())
        .expect("Completed ausente para beta");
    assert!(idx_queued < idx_started && idx_started < idx_completed);
}

#[test]
fn manager_cancel_tool_and_cancel_all_remove_queued_immediately() {
    let root = test_root("manager-cancel-queue");
    let tools_root = root.path.join("tools");
    let payload = vec![b'b'; 8 * 1024];
    let sha = sha256_hex(&payload);
    let (registry, tool_a, tool_b) = two_tool_registry(&sha);

    let downloader = Arc::new(MockDownloader::slow_chunks(
        payload,
        512,
        Duration::from_millis(30),
    ));
    let extractor = Arc::new(MockExtractor::custom(|dest, _| {
        fs::write(dest.join("ok.bin"), b"ok").map_err(|e| ToolError::Io(e.to_string()))
    }));
    let manager = ToolManager::with_backends(tools_root, registry, downloader, extractor, None);

    let _h_a = manager.enqueue_install(&tool_a).unwrap();
    let h_b = manager.enqueue_install(&tool_b).unwrap();
    assert!(manager.is_busy(&tool_b));

    assert!(manager.cancel_tool(&tool_b));
    assert!(!manager.is_busy(&tool_b));
    let immediate = manager.poll_events();
    assert!(
        immediate.iter().any(|e| matches!(
            e,
            ToolInstallEvent::Cancelled { job_id, tool_id }
                if *job_id == h_b.job_id && tool_id == &tool_b
        )),
        "cancelamento imediato não emitido: {immediate:?}"
    );

    let h_b2 = manager.enqueue_install(&tool_b).unwrap();
    assert_ne!(h_b2.job_id, h_b.job_id);
    manager.cancel_all();
    assert!(!manager.is_busy(&tool_a));
    assert!(!manager.is_busy(&tool_b));

    let (all_cancelled, events) = collect_events_until(&manager, Duration::from_secs(3), |evs| {
        evs.iter().any(|e| {
            matches!(e, ToolInstallEvent::Cancelled { tool_id, .. } if tool_id == &tool_a)
        }) && evs.iter().any(|e| {
            matches!(e, ToolInstallEvent::Cancelled { job_id, tool_id } if *job_id == h_b2.job_id && tool_id == &tool_b)
        })
    });
    assert!(all_cancelled, "eventos={events:?}");
}

#[test]
fn manager_immediate_retry_after_failed_is_never_deduplicated_and_recovers_from_panic() {
    struct PanickingOnceDownloader {
        should_panic: AtomicBool,
    }
    impl ToolDownloader for PanickingOnceDownloader {
        fn download(
            &self,
            _url: &str,
            _dest: &Path,
            _cancel: &ToolCancelHandle,
            _on_progress: &mut dyn FnMut(DownloadProgress),
        ) -> Result<(), ToolError> {
            if self.should_panic.swap(false, Ordering::SeqCst) {
                panic!("falha simulada no downloader");
            }
            Err(ToolError::DownloadFailed("erro de rede".to_owned()))
        }
    }

    let root = test_root("manager-retry-race-panic");
    let tools_root = root.path.join("tools");
    let sha = sha256_hex(b"ok");
    let downloader = Arc::new(PanickingOnceDownloader {
        should_panic: AtomicBool::new(true),
    });
    let extractor = Arc::new(MockExtractor::jdtls_fixture("v1"));
    let manager = ToolManager::with_backends(
        tools_root,
        registry_with_custom_sha(&sha),
        downloader,
        extractor,
        None,
    );

    // 1) Panic gera Failed e mantém worker vivo; 2) retries imediatos após Failed nunca deduplicam
    let mut prev_job_id = manager.enqueue_install(&ToolId::JDTLS).unwrap().job_id;
    for round in 0..8 {
        let mut saw_failed = false;
        let ok = wait_until(Duration::from_secs(3), || {
            for ev in manager.poll_events() {
                if matches!(ev, ToolInstallEvent::Failed { job_id, .. } if job_id == prev_job_id) {
                    saw_failed = true;
                }
            }
            saw_failed
        });
        assert!(
            ok,
            "round={round} não recebeu Failed para job {prev_job_id}"
        );
        assert!(!manager.is_busy(&ToolId::JDTLS), "round={round}");
        let next = manager.retry_install(&ToolId::JDTLS).unwrap();
        assert_ne!(
            next.job_id, prev_job_id,
            "retry deduplicado no round={round}"
        );
        prev_job_id = next.job_id;
    }
}

#[test]
fn manager_drop_is_bounded_and_suppresses_wake_after_shutdown() {
    struct StuckDownloader {
        started: Arc<AtomicBool>,
        release: Arc<AtomicBool>,
    }
    impl ToolDownloader for StuckDownloader {
        fn download(
            &self,
            _url: &str,
            _dest: &Path,
            _cancel: &ToolCancelHandle,
            _on_progress: &mut dyn FnMut(DownloadProgress),
        ) -> Result<(), ToolError> {
            self.started.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(2);
            while !self.release.load(Ordering::SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(20));
            }
            Err(ToolError::Cancelled)
        }
    }

    let root = test_root("manager-drop-clean");
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let woke_after_drop = Arc::new(AtomicBool::new(false));
    let dropped = Arc::new(AtomicBool::new(false));

    let woke_ref = Arc::clone(&woke_after_drop);
    let dropped_ref = Arc::clone(&dropped);
    let waker: crate::runtime::WakeCallback = Arc::new(move || {
        if dropped_ref.load(Ordering::SeqCst) {
            woke_ref.store(true, Ordering::SeqCst);
        }
    });

    let manager = ToolManager::with_backends(
        root.path.join("tools"),
        registry_with_custom_sha(&sha256_hex(b"x")),
        Arc::new(StuckDownloader {
            started: Arc::clone(&started),
            release: Arc::clone(&release),
        }),
        Arc::new(MockExtractor::jdtls_fixture("v1")),
        Some(waker),
    );
    manager.enqueue_install(&ToolId::JDTLS).unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        started.load(Ordering::SeqCst)
    }));

    let drop_start = Instant::now();
    drop(manager);
    let drop_elapsed = drop_start.elapsed();
    dropped.store(true, Ordering::SeqCst);
    assert!(
        drop_elapsed < Duration::from_secs(1),
        "Drop bloqueou demais: {drop_elapsed:?}"
    );

    release.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(100));
    assert!(!woke_after_drop.load(Ordering::SeqCst));
}
