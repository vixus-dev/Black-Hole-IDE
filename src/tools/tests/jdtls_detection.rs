use super::*;
use crate::projects::JavaVersionSpec;
use crate::tools::jdtls::resolve_tools_root_from_env;
use std::ffi::OsString;
use std::fs;

#[test]
fn resolves_platform_managed_tools_roots() {
    let win = resolve_tools_root_from_env(
        Some(OsString::from(r"C:\Users\dev\AppData\Local")),
        None,
        None,
        PathBuf::from(r"C:\Temp"),
        true,
    );
    assert_eq!(
        win,
        PathBuf::from(r"C:\Users\dev\AppData\Local")
            .join("BlackHoleIDE")
            .join("tools")
    );

    let unix_xdg = resolve_tools_root_from_env(
        None,
        Some(OsString::from("/home/dev/.xdg-data")),
        Some(OsString::from("/home/dev")),
        PathBuf::from("/tmp"),
        false,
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
        false,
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
    let cfg = JdtlsSearchConfig {
        manual_home: Some(bad_manual.clone()),
        managed_tools_root: tools_root,
        portable_dir: None,
        jdtls_home_env: None,
        path_dirs: Vec::new(),
        standalone_dirs: Vec::new(),
    };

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
    let cfg_env = JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root: root.path.join("empty-tools"),
        portable_dir: None,
        jdtls_home_env: Some(env_home.clone()),
        path_dirs: vec![path_bin.clone()],
        standalone_dirs: Vec::new(),
    };
    match detect_jdtls_with_config(&cfg_env) {
        JdtlsDetectionOutcome::Found(inst) => {
            assert_eq!(inst.source, JdtlsInstallSource::Standalone);
            assert_eq!(inst.home, env_home);
        }
        other => panic!("esperado Standalone via JDTLS_HOME, obtido {other:?}"),
    }

    // 5) PATH bin/jdtls
    let cfg_path = JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root: root.path.join("empty-tools"),
        portable_dir: None,
        jdtls_home_env: None,
        path_dirs: vec![path_bin],
        standalone_dirs: Vec::new(),
    };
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
    let cfg_vscode = JdtlsSearchConfig {
        manual_home: None,
        managed_tools_root: root.path.join("empty-tools"),
        portable_dir: None,
        jdtls_home_env: None,
        path_dirs: vec![vscode_server.clone()],
        standalone_dirs: vec![vscode_server],
    };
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

    // Apenas JDKs < 21 -> MissingJdk21 não-fatal e explicável
    let only_legacy = root.path.join("only-legacy");
    fs::create_dir_all(&only_legacy).unwrap();
    create_fake_jdk(&only_legacy, "jdk1.8.0_412", "1.8.0_412", true, true);
    create_fake_jdk(&only_legacy, "jdk-17.0.12", "17.0.12", true, true);
    match select_jdtls_jdk_in_roots(None, &[only_legacy], &[]) {
        JdtlsJdkSelection::MissingJdk21 {
            detected_jdks,
            reason,
        } => {
            assert_eq!(detected_jdks.len(), 2);
            assert!(reason.contains("JDK 21+"), "reason={reason}");
            assert!(reason.contains("F5"), "reason={reason}");
        }
        other => panic!("esperado MissingJdk21, obtido {other:?}"),
    }
}
