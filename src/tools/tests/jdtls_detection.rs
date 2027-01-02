use super::*;
use crate::projects::JavaVersionSpec;
use crate::tools::jdtls::{
    config_dir_candidates_for, is_vscode_extension_path, resolve_tools_root_from_env,
};
use std::borrow::Borrow;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::str::FromStr;

fn base_search_config(managed_tools_root: PathBuf) -> JdtlsSearchConfig {
    JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root,
        portable_dir: None,
        jdtls_home_env: None,
        path_dirs: Vec::new(),
        standalone_dirs: Vec::new(),
    }
}

#[test]
fn resolves_platform_managed_tools_roots() {
    let win = resolve_tools_root_from_env(
        Some(OsString::from(r"C:\Users\dev\AppData\Local")),
        None,
        None,
        PathBuf::from(r"C:\Temp"),
        "windows",
    );
    assert_eq!(
        win,
        PathBuf::from(r"C:\Users\dev\AppData\Local")
            .join("BlackHoleIDE")
            .join("tools")
    );

    let macos = resolve_tools_root_from_env(
        None,
        Some(OsString::from("/Users/dev/.xdg")),
        Some(OsString::from("/Users/dev")),
        PathBuf::from("/tmp"),
        "macos",
    );
    assert_eq!(
        macos,
        PathBuf::from("/Users/dev/Library/Application Support/BlackHoleIDE/tools")
    );

    let unix_xdg = resolve_tools_root_from_env(
        None,
        Some(OsString::from("/home/dev/.xdg-data")),
        Some(OsString::from("/home/dev")),
        PathBuf::from("/tmp"),
        "linux",
    );
    assert_eq!(
        unix_xdg,
        PathBuf::from("/home/dev/.xdg-data/BlackHoleIDE/tools")
    );

    let unix_home = resolve_tools_root_from_env(
        None,
        None,
        Some(OsString::from("/home/dev")),
        PathBuf::from("/tmp"),
        "linux",
    );
    assert_eq!(
        unix_home,
        PathBuf::from("/home/dev/.local/share/BlackHoleIDE/tools")
    );
}

#[test]
fn validate_jdtls_home_picks_launcher_deterministically_and_rejects_broken_or_links() {
    let root = test_root("validate-jdtls");

    let valid = create_fake_jdtls_dir(
        &root.path.join("valid"),
        &[
            "org.eclipse.equinox.launcher_1.6.900.v20240613.jar",
            "org.eclipse.equinox.launcher_1.10.0.v20260101.jar",
            "org.eclipse.equinox.launcher_1.7.0.v20250331.jar",
        ],
        true,
    );
    let info = validate_jdtls_home(&valid).unwrap();
    assert_eq!(
        info.launcher_jar.file_name().unwrap().to_string_lossy(),
        "org.eclipse.equinox.launcher_1.10.0.v20260101.jar"
    );
    assert!(info.config_dir.ends_with(platform_config_name()));
    assert!(info.config_ini.ends_with("config.ini"));

    let no_ini = create_fake_jdtls_dir(
        &root.path.join("no-ini"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        false,
    );
    let err_ini = validate_jdtls_home(&no_ini).unwrap_err();
    assert!(err_ini.contains("config.ini"), "err={err_ini}");

    let no_launcher = create_fake_jdtls_dir(&root.path.join("no-launcher"), &[], true);
    let err_launcher = validate_jdtls_home(&no_launcher).unwrap_err();
    assert!(
        err_launcher.contains("equinox.launcher"),
        "err={err_launcher}"
    );

    let link_home = root.path.join("junction-jdtls");
    if create_junction_or_symlink(&link_home, &valid) {
        let err_link = validate_jdtls_home(&link_home).unwrap_err();
        assert!(
            err_link.contains("link simbólico") || err_link.contains("junção"),
            "err={err_link}"
        );
    }
}

#[test]
fn detection_order_manual_invalid_fails_explicitly_without_fallback() {
    let root = test_root("detect-manual-fail");
    let tools_root = root.path.join("tools");
    create_fake_jdtls_dir(
        &tools_root.join("jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );

    let bad_manual = root.path.join("does-not-exist");
    let mut cfg = base_search_config(tools_root);
    cfg.manual_home = Some(bad_manual.clone());

    let outcome = detect_jdtls_with_config(&cfg);
    match outcome {
        JdtlsDetectionOutcome::InvalidManualPath { path, reason } => {
            assert_eq!(path, bad_manual);
            assert!(reason.contains("não encontrada") || reason.contains("Eclipse JDT LS"));
        }
        other => panic!("esperado InvalidManualPath sem fallback, obtido {other:?}"),
    }
}

#[test]
fn detection_order_prefers_manual_then_managed_then_portable_then_standalone_excluding_vscode() {
    let root = test_root("detect-order");
    let tools_root = root.path.join("tools");
    let managed = create_fake_jdtls_dir(
        &tools_root.join("jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    let portable = create_fake_jdtls_dir(
        &root.path.join(".tools").join("jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    let env_home = create_fake_jdtls_dir(
        &root.path.join("env-jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    let path_home = create_fake_jdtls_dir(
        &root.path.join("path-jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    let path_bin = path_home.join("bin");
    fs::create_dir_all(&path_bin).unwrap();
    let bin_name = if cfg!(windows) { "jdtls.bat" } else { "jdtls" };
    fs::write(path_bin.join(bin_name), b"@echo off").unwrap();

    let manual = create_fake_jdtls_dir(
        &root.path.join("manual-jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );

    // 1) Manual vence sobre tudo
    let cfg_manual = JdtlsSearchConfig {
        manual_home: Some(manual.clone()),
        managed_tools_root: tools_root.clone(),
        portable_dir: Some(portable.clone()),
        jdtls_home_env: Some(env_home.clone()),
        path_dirs: vec![path_bin.clone()],
        standalone_dirs: Vec::new(),
    };
    match detect_jdtls_with_config(&cfg_manual) {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Manual);
            assert_eq!(inst.home, manual);
        }
        other => panic!("esperado Manual, obtido {other:?}"),
    }

    // 2) Gerenciada com versão antiga mantém uso local-first e sinaliza update_available = true
    write_manifest_atomic(
        &managed,
        &ToolManifest::new(ToolId::JDTLS, "1.50.0-old", JDTLS_SHA256),
    )
    .unwrap();
    let cfg_managed = JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root: tools_root,
        portable_dir: Some(portable.clone()),
        jdtls_home_env: Some(env_home.clone()),
        path_dirs: vec![path_bin.clone()],
        standalone_dirs: Vec::new(),
    };
    match detect_jdtls_with_config(&cfg_managed) {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Managed);
            assert_eq!(inst.home, managed);
            assert!(inst.update_available);
        }
        other => panic!("esperado Managed, obtido {other:?}"),
    }

    // 3) Sem gerenciada -> usa portátil (.tools/jdtls)
    let cfg_portable = JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root: root.path.join("empty-tools"),
        portable_dir: Some(portable.clone()),
        jdtls_home_env: Some(env_home.clone()),
        path_dirs: vec![path_bin.clone()],
        standalone_dirs: Vec::new(),
    };
    match detect_jdtls_with_config(&cfg_portable) {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Portable);
            assert_eq!(inst.home, portable);
        }
        other => panic!("esperado Portable, obtido {other:?}"),
    }

    // 4) Sem gerenciada/portátil -> JDTLS_HOME antes de PATH
    let mut cfg_env = base_search_config(root.path.join("empty-tools"));
    cfg_env.jdtls_home_env = Some(env_home.clone());
    cfg_env.path_dirs = vec![path_bin.clone()];
    match detect_jdtls_with_config(&cfg_env) {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Standalone);
            assert_eq!(inst.home, env_home);
        }
        other => panic!("esperado Standalone via JDTLS_HOME, obtido {other:?}"),
    }

    // 5) PATH bin/jdtls
    let mut cfg_path = base_search_config(root.path.join("empty-tools"));
    cfg_path.path_dirs = vec![path_bin];
    match detect_jdtls_with_config(&cfg_path) {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Standalone);
            assert_eq!(inst.home, path_home);
        }
        other => panic!("esperado Standalone via PATH, obtido {other:?}"),
    }

    // 6) Nunca busca em .vscode/extensions
    let vscode_server = create_fake_jdtls_dir(
        &root
            .path
            .join("user")
            .join(".vscode")
            .join("extensions")
            .join("redhat.java-1.0")
            .join("server"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    let mut cfg_vscode = base_search_config(root.path.join("empty-tools"));
    cfg_vscode.path_dirs = vec![vscode_server.clone()];
    cfg_vscode.standalone_dirs = vec![vscode_server];
    assert!(matches!(
        detect_jdtls_with_config(&cfg_vscode),
        JdtlsDetectionOutcome::Missing { .. }
    ));
}

#[test]
fn jdk_21_plus_policy_enforces_manual_and_prioritizes_21_then_lts_then_latest() {
    let root = test_root("jdtls-jdk-policy");
    let vendors = root.path.join("vendors");
    fs::create_dir_all(&vendors).unwrap();

    let jdk_17 = create_fake_jdk(&vendors, "jdk-17.0.12", "17.0.12", true, true);
    let _jdk_21_old = create_fake_jdk(&vendors, "jdk-21.0.2", "21.0.2", true, true);
    let _jdk_21_new = create_fake_jdk(&vendors, "jdk-21.0.10", "21.0.10", true, true);
    let jdk_25 = create_fake_jdk(&vendors, "jdk-25.0.1", "25.0.1", true, true);
    let _jdk_26 = create_fake_jdk(&vendors, "jdk-26.0.1", "26.0.1", true, true);

    // Manual < 21 falha explicitamente sem fallback para o JDK 21 instalado
    match select_jdtls_jdk_in_roots(Some(&jdk_17), std::slice::from_ref(&vendors), &[]) {
        JdtlsJdkSelection::InvalidManual { reason, .. } => {
            assert!(reason.contains("21+"), "reason={reason}");
        }
        other => panic!("esperado InvalidManual para JDK 17 manual, obtido {other:?}"),
    }

    // Manual inválido falha sem fallback
    match select_jdtls_jdk_in_roots(
        Some(&root.path.join("missing-jdk")),
        std::slice::from_ref(&vendors),
        &[],
    ) {
        JdtlsJdkSelection::InvalidManual { .. } => {}
        other => panic!("esperado InvalidManual para caminho ausente, obtido {other:?}"),
    }

    // Manual >= 21 válido funciona mesmo sendo 25
    match select_jdtls_jdk_in_roots(Some(&jdk_25), std::slice::from_ref(&vendors), &[]) {
        JdtlsJdkSelection::Selected { jdk, is_manual } => {
            assert!(is_manual);
            assert_eq!(jdk.major_version, 25);
        }
        other => panic!("esperado Selected manual 25, obtido {other:?}"),
    }

    // Automático prioriza JDK 21 (mais recente) mesmo existindo 25 e 26
    match select_jdtls_jdk_in_roots(None, std::slice::from_ref(&vendors), &[]) {
        JdtlsJdkSelection::Selected { jdk, is_manual } => {
            assert!(!is_manual);
            assert_eq!(jdk.version, "21.0.10");
            assert_eq!(jdk.version_spec(), Some(JavaVersionSpec::JAVA_21));
        }
        other => panic!("esperado Selected automático 21.0.10, obtido {other:?}"),
    }

    // Sem JDK 21: prioriza maior LTS >= 21 (25 antes de 26)
    let no_21 = root.path.join("no-21");
    fs::create_dir_all(&no_21).unwrap();
    create_fake_jdk(&no_21, "jdk-17.0.12", "17.0.12", true, true);
    create_fake_jdk(&no_21, "jdk-24.0.1", "24.0.1", true, true);
    create_fake_jdk(&no_21, "jdk-25.0.1", "25.0.1", true, true);
    create_fake_jdk(&no_21, "jdk-26.0.1", "26.0.1", true, true);
    match select_jdtls_jdk_in_roots(None, &[no_21], &[]) {
        JdtlsJdkSelection::Selected { jdk, .. } => assert_eq!(jdk.major_version, 25),
        other => panic!("esperado LTS 25, obtido {other:?}"),
    }

    // Sem LTS >= 21: prioriza maior >= 21 (24 antes de 22 e 17)
    let non_lts = root.path.join("non-lts");
    fs::create_dir_all(&non_lts).unwrap();
    create_fake_jdk(&non_lts, "jdk-17.0.12", "17.0.12", true, true);
    create_fake_jdk(&non_lts, "jdk-22.0.1", "22.0.1", true, true);
    create_fake_jdk(&non_lts, "jdk-24.0.1", "24.0.1", true, true);
    match select_jdtls_jdk_in_roots(None, &[non_lts], &[]) {
        JdtlsJdkSelection::Selected { jdk, .. } => assert_eq!(jdk.major_version, 24),
        other => panic!("esperado 24, obtido {other:?}"),
    }

    // Apenas JDKs < 21 -> MissingJdk21 não-fatal e explicável, com versões deduplicadas
    let only_legacy = root.path.join("only-legacy");
    fs::create_dir_all(&only_legacy).unwrap();
    create_fake_jdk(&only_legacy, "jdk1.8.0_412", "1.8.0_412", true, true);
    create_fake_jdk(&only_legacy, "jdk-17.0.10", "17.0.10", true, true);
    create_fake_jdk(&only_legacy, "jdk-17.0.12", "17.0.12", true, true);
    match select_jdtls_jdk_in_roots(None, &[only_legacy], &[]) {
        JdtlsJdkSelection::MissingJdk21 {
            detected_jdks,
            reason,
        } => {
            assert_eq!(detected_jdks.len(), 3);
            assert!(reason.contains("JDK 21+"), "reason={reason}");
            assert!(reason.contains("F5"), "reason={reason}");
            assert_eq!(reason.matches("Java 17").count(), 1, "reason={reason}");
        }
        other => panic!("esperado MissingJdk21, obtido {other:?}"),
    }
}

#[test]
fn jdtls_from_env_uses_exe_dir_and_config_supports_arm64() {
    let cfg = JdtlsSearchConfig::from_env(None);
    let expected = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(".tools").join("jdtls")));
    assert_eq!(cfg.portable_dir, expected);

    assert_eq!(
        config_dir_candidates_for("windows", "aarch64"),
        &["config_win_arm", "config_win"]
    );
    assert_eq!(
        config_dir_candidates_for("macos", "aarch64"),
        &["config_mac_arm", "config_mac"]
    );
    assert_eq!(
        config_dir_candidates_for("linux", "aarch64"),
        &["config_linux_arm", "config_linux"]
    );
    assert_eq!(
        config_dir_candidates_for("windows", "x86_64"),
        &["config_win"]
    );
}

#[test]
fn launcher_jar_handles_12_digit_timestamps_empty_jars_and_windows_case() {
    let root = test_root("launcher-timestamps");
    let dir = create_fake_jdtls_dir(
        &root.path.join("jdtls"),
        &[
            "org.eclipse.equinox.launcher_1.7.0.v20250501.jar",
            "org.eclipse.equinox.launcher_1.7.0.v202606262232.jar",
        ],
        true,
    );
    // JAR vazio mais novo deve ser ignorado
    fs::write(
        dir.join("plugins")
            .join("org.eclipse.equinox.launcher_9.9.9.v209901010000.jar"),
        b"",
    )
    .unwrap();
    let info = validate_jdtls_home(&dir).unwrap();
    assert_eq!(
        info.launcher_jar.file_name().unwrap().to_string_lossy(),
        "org.eclipse.equinox.launcher_1.7.0.v202606262232.jar"
    );

    #[cfg(windows)]
    {
        let upper = create_fake_jdtls_dir(
            &root.path.join("upper-jar"),
            &["org.eclipse.equinox.launcher_1.7.0.v202606262232.JAR"],
            true,
        );
        assert!(validate_jdtls_home(&upper).is_ok());
    }
}

#[test]
fn editor_extension_filter_and_version_comparison_and_scoop_junction() {
    for blocked in [
        Path::new(".vscode/extensions/redhat.java/server"),
        Path::new(r"C:\Users\dev\.Cursor\EXTENSIONS\redhat.java\server"),
        Path::new("/home/dev/.vscodium/extensions/redhat.java"),
        Path::new(".windsurf/extensions/java"),
        Path::new("/opt/.vscode-oss/extensions/a"),
        Path::new("/home/dev/.vscode-server/extensions/b"),
        Path::new(".vscode-insiders/extensions/c"),
    ] {
        assert!(
            is_vscode_extension_path(blocked),
            "esperava bloqueio para {}",
            blocked.display()
        );
    }
    assert!(!is_vscode_extension_path(Path::new(
        r"C:\Users\dev\.vscode\custom\extensions"
    )));
    assert!(!is_vscode_extension_path(Path::new(
        r"C:\Users\dev\scoop\apps\jdtls\current"
    )));

    // Versão gerenciada mais nova não sugere downgrade
    let root = test_root("scoop-and-newer");
    let tools_root = root.path.join("tools");
    let managed = create_fake_jdtls_dir(
        &tools_root.join("jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.v202606262232.jar"],
        true,
    );
    write_manifest_atomic(
        &managed,
        &ToolManifest::new(ToolId::JDTLS, "1.61.0-202701010000", JDTLS_SHA256),
    )
    .unwrap();
    let newer_cfg = base_search_config(tools_root);
    match detect_jdtls_with_config(&newer_cfg) {
        JdtlsDetectionOutcome::Found(inst) => assert!(!inst.update_available),
        other => panic!("esperado Found sem update_available, obtido {other:?}"),
    }

    // Junction/symlink estilo Scoop funciona em Standalone e Manual, mas é rejeitado se apontar para .vscode/extensions
    let real_scoop = create_fake_jdtls_dir(
        &root.path.join("scoop").join("1.60.0"),
        &["org.eclipse.equinox.launcher_1.7.0.v202606262232.jar"],
        true,
    );
    let scoop_current = root.path.join("scoop").join("current");
    if create_junction_or_symlink(&scoop_current, &real_scoop) {
        let mut cfg_scoop = base_search_config(root.path.join("no-managed"));
        cfg_scoop.standalone_dirs = vec![scoop_current.clone(), scoop_current.clone()];
        match detect_jdtls_with_config(&cfg_scoop) {
            JdtlsDetectionOutcome::Found(inst) => {
                assert_eq!(inst.source, JdtlsInstallSource::Standalone);
                assert_eq!(inst.home, real_scoop);
            }
            other => panic!("esperado Standalone via Scoop junction, obtido {other:?}"),
        }

        let mut cfg_manual_link = base_search_config(root.path.join("no-managed"));
        cfg_manual_link.manual_home = Some(scoop_current);
        match detect_jdtls_with_config(&cfg_manual_link) {
            JdtlsDetectionOutcome::Found(inst) => {
                assert_eq!(inst.source, JdtlsInstallSource::Manual);
                assert_eq!(inst.home, real_scoop);
            }
            other => panic!("esperado Manual via junction, obtido {other:?}"),
        }
    }

    let hidden_vscode = create_fake_jdtls_dir(
        &root
            .path
            .join("user")
            .join(".vscode")
            .join("extensions")
            .join("redhat.java")
            .join("server"),
        &["org.eclipse.equinox.launcher_1.7.0.jar"],
        true,
    );
    let sneak_link = root.path.join("innocent-link");
    if create_junction_or_symlink(&sneak_link, &hidden_vscode) {
        let mut cfg_sneak = base_search_config(root.path.join("no-managed"));
        cfg_sneak.standalone_dirs = vec![sneak_link];
        assert!(matches!(
            detect_jdtls_with_config(&cfg_sneak),
            JdtlsDetectionOutcome::Missing { .. }
        ));
    }
}

#[test]
fn jdk_27_plus_is_accepted_for_jdtls_and_async_handles_work() {
    let root = test_root("jdk27-and-async");
    let vendors = root.path.join("vendors");
    fs::create_dir_all(&vendors).unwrap();
    let jdk_27 = create_fake_jdk(&vendors, "jdk-27.0.1", "27.0.1", true, true);

    // Manual JDK 27+ aceito para JVM do JDT LS
    match select_jdtls_jdk_in_roots(Some(&jdk_27), &[], &[]) {
        JdtlsJdkSelection::Selected { jdk, is_manual } => {
            assert!(is_manual);
            assert_eq!(jdk.major_version, 27);
            assert_eq!(jdk.display_major_code(), "27");
        }
        other => panic!("esperado Selected manual JDK 27, obtido {other:?}"),
    }

    // Automático encontra JDK 27+ mesmo quando apenas JDK 27 está instalado
    match select_jdtls_jdk_in_roots(None, std::slice::from_ref(&vendors), &[]) {
        JdtlsJdkSelection::Selected { jdk, is_manual } => {
            assert!(!is_manual);
            assert_eq!(jdk.major_version, 27);
        }
        other => panic!("esperado Selected automático JDK 27, obtido {other:?}"),
    }

    // Async handles com waker
    let (woke_jdtls, wake_jdtls) = make_wake_flag();
    let jdtls_dir = create_fake_jdtls_dir(
        &root.path.join("async-jdtls"),
        &["org.eclipse.equinox.launcher_1.7.0.v202606262232.jar"],
        true,
    );
    let mut async_cfg = base_search_config(root.path.join("empty"));
    async_cfg.manual_home = Some(jdtls_dir.clone());
    let handle = detect_jdtls_async(async_cfg, Some(wake_jdtls));
    match handle.wait() {
        JdtlsDetectionOutcome::Found(inst) => assert_eq!(inst.home, jdtls_dir),
        other => panic!("esperado Found assíncrono, obtido {other:?}"),
    }
    assert!(woke_jdtls.load(Ordering::SeqCst));

    let (woke_jdk, wake_jdk) = make_wake_flag();
    let jdk_handle = select_jdtls_jdk_async(Some(jdk_27), Some(wake_jdk));
    match jdk_handle.wait() {
        JdtlsJdkSelection::Selected { jdk, is_manual } => {
            assert!(is_manual);
            assert_eq!(jdk.major_version, 27);
        }
        other => panic!("esperado Selected assíncrono JDK 27, obtido {other:?}"),
    }
    assert!(woke_jdk.load(Ordering::SeqCst));

    // Traits auxiliares em types.rs
    let parsed = ToolId::from_str("jdtls").unwrap();
    assert_eq!(parsed.as_ref(), "jdtls");
    let borrowed: &str = parsed.borrow();
    assert_eq!(borrowed, "jdtls");
    let err: &dyn Error = &ToolError::Cancelled;
    assert!(!err.to_string().is_empty());
    assert_eq!(
        types::strip_verbatim_prefix(Path::new(r"\\?\c:\tools\jdtls")),
        PathBuf::from(r"c:\tools\jdtls")
    );
    assert_eq!(
        types::strip_verbatim_prefix(Path::new(r"\\?\UNC\srv\share\jdtls")),
        PathBuf::from(r"\\srv\share\jdtls")
    );
}
