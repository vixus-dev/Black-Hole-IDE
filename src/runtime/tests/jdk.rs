use super::*;
use crate::projects::JavaVersionSpec;
use std::sync::atomic::{AtomicBool, Ordering};

fn create_fake_jdk(
    root: &Path,
    name: &str,
    java_version: &str,
    include_java: bool,
    include_javac: bool,
) -> PathBuf {
    let home = root.join(name);
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    if include_java {
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        fs::write(bin.join(exe), b"fake-java").unwrap();
    }
    if include_javac {
        let exe = if cfg!(windows) { "javac.exe" } else { "javac" };
        fs::write(bin.join(exe), b"fake-javac").unwrap();
    }
    fs::write(
        home.join("release"),
        format!("IMPLEMENTOR=\"Test\"\nJAVA_VERSION=\"{java_version}\"\n"),
    )
    .unwrap();
    home
}

#[test]
fn validate_jdk_home_accepts_versions_1_8_through_26_and_rejects_invalid_homes() {
    let root = test_root("validate-multi-jdk");

    for (folder, version, expected_major, expected_lts) in [
        ("jdk1.8.0_412", "1.8.0_412", 8, true),
        ("jdk-11.0.24", "11.0.24", 11, true),
        ("jdk-17.0.12", "17.0.12", 17, true),
        ("jdk-21.0.10", "21.0.10", 21, true),
        ("jdk-22.0.1", "22.0.1", 22, false),
        ("jdk-25.0.1", "25.0.1", 25, true),
        ("jdk-26.0.1", "26.0.1", 26, false),
    ] {
        let home = create_fake_jdk(&root, folder, version, true, true);
        let info = validate_jdk_home(&home)
            .unwrap_or_else(|err| panic!("esperado JDK válido para {version}: {err}"));
        assert_eq!(info.major_version, expected_major);
        assert_eq!(info.version, version);
        assert_eq!(info.vendor.as_deref(), Some("Test"));
        let spec = info.version_spec().unwrap();
        assert_eq!(spec.major, expected_major);
        assert_eq!(spec.is_lts, expected_lts);
    }

    // Normaliza fornecedores conhecidos a partir do arquivo release (ex.: Amazon Corretto, Adoptium).
    let corretto_home = create_fake_jdk(&root, "jdk21.0.13_1", "21.0.13.1", true, true);
    fs::write(
        corretto_home.join("release"),
        "IMPLEMENTOR=\"Amazon.com Inc.\"\nIMPLEMENTOR_VERSION=\"Corretto-21.0.13.1\"\nJAVA_VERSION=\"21.0.13.1\"\n",
    )
    .unwrap();
    let corretto_info = validate_jdk_home(&corretto_home).unwrap();
    assert_eq!(corretto_info.vendor_label(), "Amazon Corretto");
    assert_eq!(corretto_info.combo_label(), "Amazon Corretto · Java 21");
    assert_eq!(corretto_info.runtime_short_label(), "Amazon Corretto 21");

    // JRE sem javac deve falhar com mensagem clara.
    let jre_only = create_fake_jdk(&root, "jre-21", "21.0.10", true, false);
    let jre_err = validate_jdk_home(&jre_only).unwrap_err();
    assert!(jre_err.contains("javac"), "err={jre_err}");
    assert!(jre_err.contains("JRE"), "err={jre_err}");

    // Pasta sem executável java deve falhar sem restringir a JDK 21.
    let no_java = create_fake_jdk(&root, "broken-jdk", "17.0.12", false, true);
    let java_err = validate_jdk_home(&no_java).unwrap_err();
    assert!(java_err.contains("java"), "err={java_err}");
    assert!(!java_err.contains("JDK 21"), "err={java_err}");

    // Versões fora da faixa 1.8–26 (ex.: 1.7 e 27) são rejeitadas com mensagem clara.
    let jdk_7 = create_fake_jdk(&root, "jdk1.7.0_80", "1.7.0_80", true, true);
    let err_7 = validate_jdk_home(&jdk_7).unwrap_err();
    assert!(err_7.contains("1.8") && err_7.contains("26"), "err={err_7}");

    let jdk_27 = create_fake_jdk(&root, "jdk-27.0.1", "27.0.1", true, true);
    let err_27 = validate_jdk_home(&jdk_27).unwrap_err();
    assert!(err_27.contains("27"), "err={err_27}");

    // Caminho com caractere de controle é rejeitado.
    let control_err = validate_jdk_home(Path::new("C:\\jdk\ninvalido")).unwrap_err();
    assert!(control_err.contains("controle"), "err={control_err}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn discover_jdks_in_roots_sorts_deduplicates_and_prioritizes_jdk_21() {
    let root = test_root("discover-multi-jdk");
    let vendor_java = root.join("Java");
    let vendor_adoptium = root.join("Eclipse Adoptium");
    let vendor_jdks = root.join(".jdks");
    fs::create_dir_all(&vendor_java).unwrap();
    fs::create_dir_all(&vendor_adoptium).unwrap();
    fs::create_dir_all(&vendor_jdks).unwrap();

    let jdk_8 = create_fake_jdk(&vendor_java, "jdk1.8.0_412", "1.8.0_412", true, true);
    let jdk_17 = create_fake_jdk(&vendor_adoptium, "jdk-17.0.12", "17.0.12", true, true);
    let jdk_21_old = create_fake_jdk(&vendor_adoptium, "jdk-21.0.2", "21.0.2", true, true);
    let jdk_21_new = create_fake_jdk(&vendor_java, "jdk-21.0.10", "21.0.10", true, true);
    let jdk_25 = create_fake_jdk(&vendor_jdks, "jdk-25.0.1", "25.0.1", true, true);
    // Entradas inválidas ignoradas silenciosamente na varredura.
    let _jre = create_fake_jdk(&vendor_java, "jre-17", "17.0.12", true, false);
    let _jdk_7 = create_fake_jdk(&vendor_java, "jdk1.7.0_80", "1.7.0_80", true, true);
    fs::create_dir_all(vendor_java.join("not-a-jdk")).unwrap();

    // Passa `jdk_21_new` também como candidato direto (simulando JAVA_HOME) para validar deduplicação.
    let result = discover_jdks_in_roots(
        &[vendor_java, vendor_adoptium, vendor_jdks],
        std::slice::from_ref(&jdk_21_new),
    );

    let versions: Vec<&str> = result.jdks.iter().map(|j| j.version.as_str()).collect();
    assert_eq!(
        versions,
        vec!["25.0.1", "21.0.10", "21.0.2", "17.0.12", "1.8.0_412"]
    );
    assert_eq!(
        result.preferred().map(|j| j.version.as_str()),
        Some("21.0.10")
    );
    assert_eq!(
        result.preferred().and_then(|j| j.version_spec()),
        Some(JavaVersionSpec::JAVA_21)
    );

    // Sem JDK 21: prioriza a maior LTS instalada (17 antes de 24 não-LTS e 8).
    let no_21_root = test_root("discover-fallback-lts");
    let _jdk_24 = create_fake_jdk(&no_21_root, "jdk-24.0.1", "24.0.1", true, true);
    let _jdk_17b = create_fake_jdk(&no_21_root, "jdk-17.0.9", "17.0.9", true, true);
    let _jdk_8b = create_fake_jdk(&no_21_root, "jdk1.8.0_392", "1.8.0_392", true, true);
    let fallback_lts = discover_jdks_in_roots(std::slice::from_ref(&no_21_root), &[]);
    assert_eq!(fallback_lts.preferred().map(|j| j.major_version), Some(17));

    // Sem LTS: seleciona a versão mais recente disponível.
    let non_lts_root = test_root("discover-fallback-non-lts");
    let _jdk_22 = create_fake_jdk(&non_lts_root, "jdk-22.0.1", "22.0.1", true, true);
    let _jdk_24_only = create_fake_jdk(&non_lts_root, "jdk-24.0.1", "24.0.1", true, true);
    let fallback_newest = discover_jdks_in_roots(std::slice::from_ref(&non_lts_root), &[]);
    assert_eq!(
        fallback_newest.preferred().map(|j| j.major_version),
        Some(24)
    );

    // Mantém referências usadas em escopo para evitar warnings.
    assert!(jdk_8.is_dir() && jdk_17.is_dir() && jdk_21_old.is_dir() && jdk_25.is_dir());

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&no_21_root);
    let _ = fs::remove_dir_all(&non_lts_root);
}

#[test]
fn discover_jdks_in_roots_async_runs_in_background_and_notifies_waker() {
    let root = test_root("discover-async");
    let _jdk_11 = create_fake_jdk(&root, "jdk-11.0.24", "11.0.24", true, true);
    let _jdk_21 = create_fake_jdk(&root, "jdk-21.0.10", "21.0.10", true, true);

    let woke = Arc::new(AtomicBool::new(false));
    let woke_clone = Arc::clone(&woke);
    let waker: WakeCallback = Arc::new(move || {
        woke_clone.store(true, Ordering::Release);
    });

    let mut handle = discover_jdks_in_roots_async(vec![root.clone()], Vec::new(), Some(waker));
    let mut observed = None;
    assert!(wait_until(Duration::from_secs(5), || {
        if let Some(res) = handle.try_take() {
            observed = Some(res);
            true
        } else {
            false
        }
    }));

    let result = observed.unwrap();
    assert_eq!(result.jdks.len(), 2);
    assert_eq!(result.preferred().map(|j| j.major_version), Some(21));
    assert!(
        wait_until(Duration::from_secs(2), || woke.load(Ordering::Acquire)),
        "waker deveria ser acionado ao concluir a descoberta assíncrona"
    );

    let _ = fs::remove_dir_all(&root);
}
