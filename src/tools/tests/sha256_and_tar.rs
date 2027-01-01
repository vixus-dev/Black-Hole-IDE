use super::*;
use crate::tools::curl_downloader::{parse_last_content_length, validate_download_url};
use crate::tools::installer::{
    acquire_tool_lock_with_timeout, ensure_safe_dir_stepwise, promote_staged_dir_with_retry,
    validate_tool_spec_security,
};
use crate::tools::tar_extractor::{
    resolve_tar_binary, validate_tar_entry_path, validate_tar_listing,
    validate_tar_verbose_listing, validate_tar_verbose_listing_bytes, verify_extracted_tree_safe,
    verify_extracted_tree_safe_with_cancel,
};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

#[test]
fn sha256_matches_nist_fips_180_4_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    assert_eq!(
        sha256_hex(&vec![b'a'; 1_000_000]),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn sha256_incremental_matches_one_shot_across_padding_boundaries() {
    for len in [55usize, 56, 63, 64, 65, 119, 120, 128, 1025] {
        let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let mut inc = Sha256::new();
        for chunk in data.chunks(7) {
            inc.update(chunk);
        }
        assert_eq!(sha256::encode_hex_lower(&inc.finalize()), sha256_hex(&data));
    }
}

#[test]
fn sha256_file_supports_streaming_and_cancellation() {
    let root = test_root("sha256-file");
    let file_path = root.path.join("sample.bin");
    let payload = b"black-hole-ide-jdtls-integrity-check";
    fs::write(&file_path, payload).unwrap();

    let cancel = ToolCancelHandle::new();
    assert_eq!(
        sha256_file_with_cancel(&file_path, &cancel).unwrap(),
        sha256_hex(payload)
    );
    cancel.cancel();
    assert_eq!(
        sha256_file_with_cancel(&file_path, &cancel),
        Err(ToolError::Cancelled)
    );
    assert!(sha256_file_with_cancel(&root.path, &ToolCancelHandle::new()).is_err());
}

#[test]
fn manifest_round_trip_and_validation() {
    let root = test_root("manifest");
    let original = ToolManifest::new(ToolId::JDTLS, JDTLS_PINNED_VERSION, JDTLS_SHA256);
    write_manifest_atomic(&root.path, &original).unwrap();
    assert_eq!(read_manifest_in_dir(&root.path).unwrap().unwrap(), original);

    let manifest_path = root.path.join(TOOL_MANIFEST_FILENAME);
    let mut perms = fs::metadata(&manifest_path).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&manifest_path, perms).unwrap();
    let updated = ToolManifest::new(ToolId::JDTLS, "1.59.0", JDTLS_SHA256);
    write_manifest_atomic(&root.path, &updated).unwrap();
    assert_eq!(read_manifest_in_dir(&root.path).unwrap().unwrap(), updated);

    let sha = JDTLS_SHA256;
    let with_bom = format!(
        "\u{FEFF}schema_version=1\ntool_id=jdtls\nversion=1.0.0\nsha256={sha}\ninstalled_epoch_secs=1700000000\n"
    );
    assert_eq!(
        deserialize_manifest(&with_bom)
            .unwrap()
            .installed_epoch_secs,
        1_700_000_000
    );

    let long_ver = "v".repeat(129);
    let bad_manifests = [
        format!(
            "schema_version=99\ntool_id=jdtls\nversion=1\nsha256={sha}\ninstalled_epoch_secs=1"
        ),
        format!(
            "schema_version=1\ntool_id=../bad\nversion=1\nsha256={sha}\ninstalled_epoch_secs=1"
        ),
        "schema_version=1\ntool_id=jdtls\nversion=1\nsha256=short\ninstalled_epoch_secs=1".into(),
        format!(
            "schema_version=1\ntool_id=jdtls\nversion=1\nversion=2\nsha256={sha}\ninstalled_epoch_secs=1"
        ),
        format!(
            "schema_version=1\ntool_id=jdtls\nversion=1\nsha256={sha}\ninstalled_epoch_secs=1\nextra=x"
        ),
        format!("schema_version=1\ntool_id=jdtls\nversion=1\nsha256={sha}\n"),
        "schema_version=1\ntool_id=jdtls\ntruncated_line".into(),
        format!(
            "schema_version=1\ntool_id=jdtls\nversion={long_ver}\nsha256={sha}\ninstalled_epoch_secs=1"
        ),
        format!(
            "schema_version=1\ntool_id=jdtls\nversion=1.0\x07\nsha256={sha}\ninstalled_epoch_secs=1"
        ),
    ];
    for bad in bad_manifests {
        assert!(deserialize_manifest(&bad).is_err(), "esperava erro: {bad}");
    }

    let oversized_dir = root.path.join("oversized");
    fs::create_dir_all(&oversized_dir).unwrap();
    fs::write(
        oversized_dir.join(TOOL_MANIFEST_FILENAME),
        vec![b'a'; 20_000],
    )
    .unwrap();
    assert!(read_manifest_in_dir(&oversized_dir).is_err());
}

#[test]
fn tar_listing_validation_rejects_traversal_ads_reserved_and_verbose_limits() {
    assert!(validate_tar_listing(
        "./\n./.eclipseproduct\nplugins/\nplugins/org.eclipse.equinox.launcher_1.7.0.jar\nconfig_win/config.ini\n"
    ).is_ok());

    let bad_entries = [
        "../outside.txt",
        "plugins/../../outside.txt",
        "/etc/passwd",
        r"\Windows\win.ini",
        "C:relative.txt",
        "C:/absolute.txt",
        r"\\server\share\file",
        "plugins/bad\0name.jar",
        "plugins/a.jar:Zone.Identifier",
        "dir:ads/file.txt",
        "plugins/a<b.jar",
        "plugins/a>b.jar",
        "plugins/a\"b.jar",
        "plugins/a|b.jar",
        "plugins/a?b.jar",
        "plugins/a*b.jar",
        "CON",
        "plugins/con.jar",
        "NUL.txt",
        "plugins/PRN",
        "AUX.dat",
        "COM1",
        "plugins/com9.jar",
        "LPT1",
        "lpt9.txt",
        "plugins/trailing.",
        "plugins/trailing ",
        "dir./file.txt",
        "dir /file.txt",
    ];
    for bad in bad_entries {
        assert!(validate_tar_entry_path(bad).is_err(), "rejeição: '{bad}'");
    }

    assert!(validate_tar_listing("").is_err());
    assert!(
        validate_tar_verbose_listing(
            "drwxr-xr-x 0/0 0 plugins/\n-rw-r--r-- 0/0 12 plugins/a.jar\n"
        )
        .is_ok()
    );
    // Linha -tvf do Windows bsdtar com mês não-UTF-8 (0xe9 = 'é' em CP1252)
    let non_utf8_bsdtar = b"drwxr-xr-x  0 0      0           0 f\xe9vr. 12 2025 plugins/\n\
                            -rw-r--r--  0 0      0        4096 f\xe9vr. 12 2025 plugins/a.jar\n";
    assert_eq!(
        validate_tar_verbose_listing_bytes(non_utf8_bsdtar).unwrap(),
        4096
    );

    let too_big = b"-rw-r--r--  0 0      0   536870913 f\xe9vr. 12 2025 huge.bin\n";
    assert!(matches!(
        validate_tar_verbose_listing_bytes(too_big),
        Err(ToolError::UnsafeArchiveEntry(_))
    ));

    let mut bomb = Vec::new();
    for idx in 0..5 {
        bomb.extend_from_slice(
            format!("-rw-r--r--  0 0      0   524288000 May  1 2025 chunk{idx}.bin\n").as_bytes(),
        );
    }
    assert!(matches!(
        validate_tar_verbose_listing_bytes(&bomb),
        Err(ToolError::UnsafeArchiveEntry(_))
    ));
    assert!(
        validate_tar_verbose_listing("lrwxrwxrwx 0/0 0 plugins/link -> /etc/passwd\n").is_err()
    );
    assert!(
        validate_tar_verbose_listing("hrw-r--r-- 0/0 0 plugins/hard -> plugins/a.jar\n").is_err()
    );
    assert!(validate_tar_verbose_listing("crw-rw-rw- 0/0 0 dev/null\n").is_err());
}

#[test]
fn post_extraction_tree_check_rejects_reparse_or_symlink_and_respects_cancel() {
    let root = test_root("post-extract-check");
    let extract_dir = root.path.join("extracted");
    let target_dir = root.path.join("outside-target");
    fs::create_dir_all(extract_dir.join("plugins")).unwrap();
    fs::create_dir_all(&target_dir).unwrap();
    fs::write(extract_dir.join("plugins/a.jar"), b"ok").unwrap();

    assert!(verify_extracted_tree_safe(&extract_dir).is_ok());
    let cancelled = ToolCancelHandle::new();
    cancelled.cancel();
    assert_eq!(
        verify_extracted_tree_safe_with_cancel(&extract_dir, &cancelled),
        Err(ToolError::Cancelled)
    );

    let link_path = extract_dir.join("evil-link");
    if create_junction_or_symlink(&link_path, &target_dir) {
        assert!(matches!(
            verify_extracted_tree_safe(&extract_dir),
            Err(ToolError::UnsafeArchiveEntry(_))
        ));
    }
}

#[test]
fn system_tar_extractor_extracts_valid_tar_gz_archive() {
    let root = test_root("real-tar");
    let source_dir = root.path.join("src_pkg");
    create_fake_jdtls_dir(
        &source_dir,
        &["org.eclipse.equinox.launcher_1.7.0.v2025.jar"],
        true,
    );

    let archive = root.path.join("pkg.tar.gz");
    let tar_bin = resolve_tar_binary();
    let status = Command::new(&tar_bin)
        .args(["-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(&source_dir)
        .arg(".")
        .status()
        .unwrap_or_else(|err| panic!("falha ao invocar tar '{}': {err}", tar_bin.display()));
    assert!(status.success(), "criação de tar.gz falhou: {status:?}");

    let dest = root.path.join("dest");
    let mut progress_events = Vec::new();
    SystemTarExtractor::new()
        .extract(&archive, &dest, &ToolCancelHandle::new(), &mut |p| {
            progress_events.push(p)
        })
        .unwrap();
    assert!(!progress_events.is_empty());
    assert!(validate_jdtls_home(&dest).is_ok());
}

#[test]
fn curl_validate_url_and_header_parser_enforce_security_rules() {
    for good in [
        "https://download.eclipse.org/jdtls/jdt-language-server.tar.gz",
        "  https://mirror.example.org/file.tar.gz  ",
        "http://127.0.0.1:8080/pkg.tar.gz",
        "http://[::1]:8080/pkg.tar.gz",
        "http://localhost:9000/pkg.tar.gz",
    ] {
        assert!(validate_download_url(good).is_ok(), "esperava Ok: '{good}'");
    }
    for bad in [
        "",
        "   ",
        "https://",
        "https:///no-host",
        "https://:443/no-host",
        "http://example.org/file.tar.gz",
        "http://localhost.evil.org/file.tar.gz",
        "http://localhost@evil.org/file.tar.gz",
        "http://127.0.0.1.evil.org/file.tar.gz",
        "file:///etc/passwd",
        "https://example.org/has space.tar.gz",
        "https://example.org/has\ttab.tar.gz",
        "https://example.org/has\nnewline.tar.gz",
        "https://example.org/has\0nul.tar.gz",
    ] {
        assert!(validate_download_url(bad).is_err(), "esperava Err: '{bad}'");
    }

    assert_eq!(
        parse_last_content_length(
            "HTTP/1.1 302 Found\r\nLocation: https://mirror/x\r\nContent-Length: 999\r\n\r\n"
        ),
        None
    );
    assert_eq!(
        parse_last_content_length(
            "HTTP/1.1 200 Connection established\r\nContent-Length: 55\r\n\r\n"
        ),
        None
    );
    assert_eq!(
        parse_last_content_length(
            "HTTP/1.1 200 Connection established\r\n\r\n\
         HTTP/1.1 302 Found\r\nLocation: https://mirror/jdtls.tar.gz\r\nContent-Length: 0\r\n\r\n\
         HTTP/2 200\r\ncontent-type: application/gzip\r\nContent-Length: 543210\r\n\r\n"
        ),
        Some(543210)
    );
    assert_eq!(
        parse_last_content_length("HTTP/1.1 206 Partial Content\r\nContent-Length: 4096\r\n\r\n"),
        Some(4096)
    );
    assert_eq!(
        parse_last_content_length(
            "HTTP/1.1 302 Found\r\nContent-Length: 120\r\n\r\n\
         HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
        ),
        None
    );
}

#[test]
fn curl_downloader_offline_loopback_200_redirect_500_and_cancel() {
    let root = test_root("curl-offline");
    let downloader = SystemCurlDownloader::new();

    // 1) 200 OK
    let payload_200 = b"offline-curl-200-payload-black-hole-ide".repeat(64);
    let resp_200 = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload_200.len()
    );
    let (addr_200, srv_200) = spawn_one_shot_server(resp_200.into_bytes(), payload_200.clone());
    let part_200 = root.path.join("ok.tar.gz.part");
    let mut events_200 = Vec::new();
    downloader
        .download(
            &format!("http://{addr_200}/ok.tar.gz"),
            &part_200,
            &ToolCancelHandle::new(),
            &mut |p| events_200.push(p),
        )
        .unwrap();
    srv_200.join().unwrap();
    assert_eq!(fs::read(&part_200).unwrap(), payload_200);
    assert_eq!(
        events_200.last().copied(),
        Some(DownloadProgress {
            downloaded_bytes: payload_200.len() as u64,
            total_bytes: Some(payload_200.len() as u64),
        })
    );
    assert!(events_200.windows(2).all(|w| w[0] != w[1]));

    // 2) Redirect 302 (Content-Length 11 ignorado) -> 200 OK
    let payload_redir = b"redirected-target-bytes".repeat(32);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let redir_addr = listener.local_addr().unwrap();
    let expected_redir = payload_redir.clone();
    let srv_redir = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = [0u8; 1024];
            let n = stream.read(&mut req).unwrap_or(0);
            if String::from_utf8_lossy(&req[..n]).starts_with("GET /start ") {
                let hdr = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{redir_addr}/final\r\nContent-Length: 11\r\nConnection: close\r\n\r\nredirecting"
                );
                let _ = stream.write_all(hdr.as_bytes());
            } else {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    expected_redir.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&expected_redir);
            }
            let _ = stream.flush();
        }
    });
    let part_redir = root.path.join("redir.tar.gz.part");
    let mut events_redir = Vec::new();
    downloader
        .download(
            &format!("http://{redir_addr}/start"),
            &part_redir,
            &ToolCancelHandle::new(),
            &mut |p| events_redir.push(p),
        )
        .unwrap();
    srv_redir.join().unwrap();
    assert_eq!(fs::read(&part_redir).unwrap(), payload_redir);
    assert!(events_redir.iter().all(|p| p.total_bytes != Some(11)));
    assert_eq!(
        events_redir.last().and_then(|p| p.total_bytes),
        Some(payload_redir.len() as u64)
    );

    // 3) HTTP 500 falha e limpa .part
    let (addr_500, srv_500) = spawn_one_shot_server(
        b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\nConnection: close\r\n\r\n"
            .to_vec(),
        b"boom".to_vec(),
    );
    let part_500 = root.path.join("err500.tar.gz.part");
    let err_500 = downloader
        .download(
            &format!("http://{addr_500}/fail"),
            &part_500,
            &ToolCancelHandle::new(),
            &mut |_| {},
        )
        .unwrap_err();
    srv_500.join().unwrap();
    assert!(matches!(err_500, ToolError::DownloadFailed(_)));
    assert!(!part_500.exists());

    // 4) Cancelamento interrompe curl em andamento e limpa temporários
    let cancel_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    cancel_listener.set_nonblocking(true).unwrap();
    let cancel_addr = cancel_listener.local_addr().unwrap();
    let stop_server = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop_server);
    let cancel = ToolCancelHandle::new();
    let cancel_on_connect = cancel.clone();
    let srv_cancel = thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && !stop_flag.load(Ordering::Acquire) {
            match cancel_listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut req = [0u8; 512];
                    let _ = stream.read(&mut req);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\npartial",
                    );
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(60));
                    cancel_on_connect.cancel();
                    while std::time::Instant::now() < deadline && !stop_flag.load(Ordering::Acquire)
                    {
                        thread::sleep(Duration::from_millis(25));
                    }
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    });
    let part_cancel = root.path.join("cancel.tar.gz.part");
    let cancel_res = downloader.download(
        &format!("http://{cancel_addr}/slow"),
        &part_cancel,
        &cancel,
        &mut |_| {},
    );
    stop_server.store(true, Ordering::Release);
    srv_cancel.join().unwrap();
    assert_eq!(cancel_res, Err(ToolError::Cancelled));
    assert!(!part_cancel.exists());

    let leftovers: Vec<_> = fs::read_dir(&root.path)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".headers") || n.ends_with(".stderr"))
        .collect();
    assert!(leftovers.is_empty(), "sidecars residuais: {leftovers:?}");
}

#[test]
fn installer_hardening_spec_lock_retry_backup_and_ancestors() {
    let root = test_root("installer-hardening");
    let base_spec = ToolSpec {
        id: ToolId::JDTLS,
        display_name: "JDTLS".to_owned(),
        version: "1.58.0".to_owned(),
        download_url: "https://example.invalid/jdtls.tar.gz".to_owned(),
        sha256: JDTLS_SHA256.to_owned(),
        archive_format: ToolArchiveFormat::TarGz,
        relative_install_dir: "jdtls".to_owned(),
    };
    assert!(validate_tool_spec_security(&base_spec).is_ok());

    for bad_dir in [
        ".staging", ".locks", ".backups", "CON", "NUL.txt", "LPT1", "jdtls.", "jdtls ",
    ] {
        let mut s = base_spec.clone();
        s.relative_install_dir = bad_dir.to_owned();
        assert!(validate_tool_spec_security(&s).is_err(), "dir={bad_dir}");
    }
    for bad_ver in ["", "   ", &"v".repeat(129), "1.0\n2"] {
        let mut s = base_spec.clone();
        s.version = bad_ver.to_owned();
        assert!(validate_tool_spec_security(&s).is_err(), "ver={bad_ver}");
    }

    let locks = root.path.join(".locks");
    let short = Duration::from_millis(100);
    let g1 =
        acquire_tool_lock_with_timeout(&locks, &ToolId::JDTLS, &ToolCancelHandle::new(), short)
            .unwrap();
    assert!(matches!(
        acquire_tool_lock_with_timeout(&locks, &ToolId::JDTLS, &ToolCancelHandle::new(), short),
        Err(ToolError::Io(_))
    ));
    drop(g1);
    let _g2 =
        acquire_tool_lock_with_timeout(&locks, &ToolId::JDTLS, &ToolCancelHandle::new(), short)
            .unwrap();

    // Retry curto em PermissionDenied transitório na promoção
    let (dest, staged, backup) = (
        root.path.join("tool-retry"),
        root.path.join("staged-retry"),
        root.path.join(".backups").join("b1"),
    );
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("ok.txt"), b"v2").unwrap();
    let mut attempts = 0usize;
    promote_staged_dir_with_retry(&staged, &dest, &backup, &ToolCancelHandle::new(), |a, b| {
        attempts += 1;
        if attempts < 3 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "sharing violation",
            ));
        }
        fs::rename(a, b)
    })
    .unwrap();
    assert_eq!(attempts, 3);
    assert_eq!(fs::read_to_string(dest.join("ok.txt")).unwrap(), "v2");

    // Falha dupla preserva backup_dir intacto
    let (dest2, staged2, backup2) = (
        root.path.join("tool-double"),
        root.path.join("staged-double"),
        root.path.join(".backups").join("preserved-backup"),
    );
    fs::create_dir_all(&dest2).unwrap();
    fs::write(dest2.join("keep.txt"), b"stable-v1").unwrap();
    fs::create_dir_all(&staged2).unwrap();
    fs::write(staged2.join("keep.txt"), b"broken-v2").unwrap();
    let mut moved = false;
    let err = promote_staged_dir_with_retry(
        &staged2,
        &dest2,
        &backup2,
        &ToolCancelHandle::new(),
        |a, b| {
            if !moved {
                moved = true;
                return fs::rename(a, b);
            }
            Err(std::io::Error::other("persistent failure"))
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("backup preservado"), "err={err}");
    assert_eq!(
        fs::read_to_string(backup2.join("keep.txt")).unwrap(),
        "stable-v1"
    );

    // Ancestral symlink/junção rejeitado antes de criar subdiretórios
    let (real_target, link_ancestor) = (
        root.path.join("real-target"),
        root.path.join("link-ancestor"),
    );
    fs::create_dir_all(&real_target).unwrap();
    if create_junction_or_symlink(&link_ancestor, &real_target) {
        assert!(ensure_safe_dir_stepwise(&link_ancestor.join(".staging").join("job")).is_err());
        assert!(!real_target.join(".staging").exists());
    }
}

fn spawn_one_shot_server(headers: Vec<u8>, body: Vec<u8>) -> (SocketAddr, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut req = [0u8; 1024];
                    let _ = stream.read(&mut req);
                    let _ = stream.write_all(&headers);
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (addr, handle)
}
