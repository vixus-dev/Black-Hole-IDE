use super::*;
use crate::tools::curl_downloader::parse_last_content_length;
use crate::tools::tar_extractor::{
    validate_tar_entry_path, validate_tar_listing, validate_tar_verbose_listing,
    verify_extracted_tree_safe,
};
use std::fs;
use std::process::Command;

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

    let one_million_a = vec![b'a'; 1_000_000];
    assert_eq!(
        sha256_hex(&one_million_a),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn sha256_incremental_matches_one_shot_across_padding_boundaries() {
    for len in [55usize, 56, 63, 64, 65, 119, 120, 128, 1025] {
        let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let expected = sha256_hex(&data);

        let mut inc = Sha256::new();
        for chunk in data.chunks(7) {
            inc.update(chunk);
        }
        assert_eq!(sha256::encode_hex_lower(&inc.finalize()), expected);
    }
}

#[test]
fn sha256_file_supports_streaming_and_cancellation() {
    let root = test_root("sha256-file");
    let file_path = root.path.join("sample.bin");
    let payload = b"black-hole-ide-jdtls-integrity-check";
    fs::write(&file_path, payload).unwrap();

    let cancel = ToolCancelHandle::new();
    let hex = sha256_file_with_cancel(&file_path, &cancel).unwrap();
    assert_eq!(hex, sha256_hex(payload));

    cancel.cancel();
    let cancelled = sha256_file_with_cancel(&file_path, &cancel);
    assert_eq!(cancelled, Err(ToolError::Cancelled));
}

#[test]
fn manifest_round_trip_and_validation() {
    let root = test_root("manifest");
    let original = ToolManifest::new(ToolId::JDTLS, JDTLS_PINNED_VERSION, JDTLS_SHA256);
    write_manifest_atomic(&root.path, &original).unwrap();

    let loaded = read_manifest_in_dir(&root.path).unwrap().unwrap();
    assert_eq!(loaded, original);

    assert!(deserialize_manifest("schema_version=99\ntool_id=jdtls\nversion=1\nsha256=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_err());
    assert!(deserialize_manifest("schema_version=1\ntool_id=../bad\nversion=1\nsha256=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_err());
    assert!(
        deserialize_manifest("schema_version=1\ntool_id=jdtls\nversion=1\nsha256=short").is_err()
    );
}

#[test]
fn tar_listing_validation_rejects_traversal_absolute_drive_nul_and_links() {
    assert!(
        validate_tar_listing(
            "plugins/\nplugins/org.eclipse.equinox.launcher_1.7.0.jar\nconfig_win/config.ini\n"
        )
        .is_ok()
    );

    for bad in [
        "../outside.txt",
        "plugins/../../outside.txt",
        "/etc/passwd",
        r"\Windows\win.ini",
        "C:relative.txt",
        "C:/absolute.txt",
        r"\\server\share\file",
        "plugins/bad\0name.jar",
    ] {
        assert!(
            validate_tar_entry_path(bad).is_err(),
            "esperava rejeição para '{bad}'"
        );
    }

    assert!(validate_tar_listing("").is_err());
    assert!(
        validate_tar_verbose_listing(
            "drwxr-xr-x 0/0 0 plugins/\n-rw-r--r-- 0/0 12 plugins/a.jar\n"
        )
        .is_ok()
    );
    assert!(
        validate_tar_verbose_listing("lrwxrwxrwx 0/0 0 plugins/link -> /etc/passwd\n").is_err()
    );
    assert!(
        validate_tar_verbose_listing("hrw-r--r-- 0/0 0 plugins/hard -> plugins/a.jar\n").is_err()
    );
    assert!(validate_tar_verbose_listing("crw-rw-rw- 0/0 0 dev/null\n").is_err());
}

#[test]
fn post_extraction_tree_check_rejects_reparse_or_symlink() {
    let root = test_root("post-extract-check");
    let extract_dir = root.path.join("extracted");
    let target_dir = root.path.join("outside-target");
    fs::create_dir_all(extract_dir.join("plugins")).unwrap();
    fs::create_dir_all(&target_dir).unwrap();
    fs::write(extract_dir.join("plugins/a.jar"), b"ok").unwrap();

    assert!(verify_extracted_tree_safe(&extract_dir).is_ok());

    let link_path = extract_dir.join("evil-link");
    if create_junction_or_symlink(&link_path, &target_dir) {
        let err = verify_extracted_tree_safe(&extract_dir).unwrap_err();
        assert!(
            matches!(err, ToolError::UnsafeArchiveEntry(_)),
            "err={err:?}"
        );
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
    let tar_bin = if cfg!(windows) { "tar.exe" } else { "tar" };
    let created = Command::new(tar_bin)
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&source_dir)
        .arg(".")
        .status();

    let Ok(status) = created else {
        return;
    };
    if !status.success() {
        return;
    }

    let dest = root.path.join("dest");
    let cancel = ToolCancelHandle::new();
    let mut progress_events = Vec::new();
    SystemTarExtractor::new()
        .extract(&archive, &dest, &cancel, &mut |p| progress_events.push(p))
        .unwrap();

    assert!(!progress_events.is_empty());
    assert!(validate_jdtls_home(&dest).is_ok());
}

#[test]
fn curl_header_parser_picks_final_response_content_length() {
    let redirect_then_ok = "\
HTTP/1.1 302 Found\r\n\
Location: https://mirror.example.org/jdtls.tar.gz\r\n\
Content-Length: 0\r\n\
\r\n\
HTTP/2 200\r\n\
content-type: application/gzip\r\n\
Content-Length: 543210\r\n\
\r\n";
    assert_eq!(parse_last_content_length(redirect_then_ok), Some(543210));

    let redirect_then_chunked = "\
HTTP/1.1 302 Found\r\n\
Content-Length: 120\r\n\
\r\n\
HTTP/1.1 200 OK\r\n\
Transfer-Encoding: chunked\r\n\
\r\n";
    assert_eq!(parse_last_content_length(redirect_then_chunked), None);
}
