use super::*;
use crate::tools::installer::promote_staged_dir_with;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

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

    let mut events = Vec::new();
    let completed = wait_until(Duration::from_secs(5), || {
        events.extend(manager.poll_events());
        events
            .iter()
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

    let mut events = Vec::new();
    let failed = wait_until(Duration::from_secs(5), || {
        events.extend(manager.poll_events());
        events
            .iter()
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

    let mut events = Vec::new();
    let failed = wait_until(Duration::from_secs(3), || {
        events.extend(manager.poll_events());
        events
            .iter()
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

    let mut events = Vec::new();
    let done = wait_until(Duration::from_secs(3), || {
        events.extend(manager.poll_events());
        events
            .iter()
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
