use super::types::{DEFAULT_WINDOWS_JDK_HOME, JdkDiscoveryResult, JdkInfo, WakeCallback};
use crate::projects::{JavaVersionSpec, MAX_SUPPORTED_JAVA_MAJOR, MIN_SUPPORTED_JAVA_MAJOR};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Converts Windows verbatim paths (`\\?\C:\...` or `\\?\UNC\...`) produced by
/// `fs::canonicalize` into standard paths accepted by `javac.exe` and `java.exe`.
pub fn jvm_safe_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Extrai a versão major numérica a partir de uma string de versão de JDK/javac.
#[allow(dead_code)]
pub fn parse_jdk_major_version(raw: &str) -> Option<u16> {
    JavaVersionSpec::parse_major_number(raw)
}

/// Retorna a lista de diretórios padrão de fornecedores onde JDKs costumam ser instalados.
pub fn standard_jdk_vendor_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        for vendor in [
            r"C:\Program Files\Java",
            r"C:\Program Files\Eclipse Adoptium",
            r"C:\Program Files\Microsoft",
            r"C:\Program Files\Zulu",
            r"C:\Program Files\Amazon Corretto",
            r"C:\Program Files\BellSoft",
        ] {
            dirs.push(PathBuf::from(vendor));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let trimmed = profile.to_string_lossy().trim().to_owned();
            if !trimmed.is_empty() {
                dirs.push(PathBuf::from(trimmed).join(".jdks"));
            }
        }
    }
    #[cfg(not(windows))]
    {
        dirs.push(PathBuf::from("/usr/lib/jvm"));
        if let Some(home) = std::env::var_os("HOME") {
            let trimmed = home.to_string_lossy().trim().to_owned();
            if !trimmed.is_empty() {
                dirs.push(PathBuf::from(&trimmed).join(".jdks"));
                dirs.push(PathBuf::from(&trimmed).join(".sdkman/candidates/java"));
            }
        }
    }
    dirs
}

/// Retorna candidatos diretos de JDK configurados no ambiente (`JAVA_HOME` e caminho padrão).
pub fn standard_jdk_direct_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(env_home) = std::env::var("JAVA_HOME") {
        let trimmed = env_home.trim();
        if !trimmed.is_empty() {
            candidates.push(PathBuf::from(trimmed));
        }
    }
    #[cfg(windows)]
    {
        candidates.push(PathBuf::from(DEFAULT_WINDOWS_JDK_HOME));
    }
    candidates
}

/// Varre os diretórios informados e retorna todos os JDKs válidos (`1.8`–`26`), ordenados e
/// deduplicados por caminho canônico, juntamente com o índice do JDK padrão recomendado.
pub fn discover_jdks_in_roots(
    vendor_dirs: &[PathBuf],
    direct_candidates: &[PathBuf],
) -> JdkDiscoveryResult {
    let mut candidate_paths: Vec<PathBuf> = Vec::new();
    candidate_paths.extend(direct_candidates.iter().cloned());

    for vendor_dir in vendor_dirs {
        if !vendor_dir.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(vendor_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    candidate_paths.push(path);
                }
            }
        }
    }

    let mut seen_homes: HashSet<String> = HashSet::new();
    let mut jdks: Vec<JdkInfo> = Vec::new();

    for candidate in candidate_paths {
        if let Ok(info) = validate_jdk_home(&candidate) {
            let key = canonical_dedup_key(&info.home);
            if seen_homes.insert(key) {
                jdks.push(info);
            }
        }
    }

    jdks.sort_by(compare_jdks_desc);
    let preferred_index = select_preferred_jdk_index(&jdks);

    JdkDiscoveryResult {
        jdks,
        preferred_index,
    }
}

/// Varre os locais padrão da máquina e retorna os JDKs instalados (`1.8`–`26`).
pub fn discover_installed_jdks() -> JdkDiscoveryResult {
    discover_jdks_in_roots(
        &standard_jdk_vendor_dirs(),
        &standard_jdk_direct_candidates(),
    )
}

/// Seleciona o índice do JDK padrão recomendado: prioriza JDK 21 (mais recente), depois a maior
/// LTS instalada (`25`, `17`, `11`, `8`) e, por fim, o JDK mais recente detectado.
pub fn select_preferred_jdk_index(jdks: &[JdkInfo]) -> Option<usize> {
    if jdks.is_empty() {
        return None;
    }
    if let Some(pos) = jdks
        .iter()
        .position(|jdk| jdk.major_version == JavaVersionSpec::JAVA_21.major)
    {
        return Some(pos);
    }
    if let Some(pos) = jdks
        .iter()
        .position(|jdk| jdk.version_spec().is_some_and(|spec| spec.is_lts))
    {
        return Some(pos);
    }
    Some(0)
}

/// Retorna a referência do JDK padrão recomendado a partir de uma lista ordenada de JDKs.
#[allow(dead_code)]
pub fn select_preferred_jdk(jdks: &[JdkInfo]) -> Option<&JdkInfo> {
    select_preferred_jdk_index(jdks).and_then(|idx| jdks.get(idx))
}

/// Handle não bloqueante para descoberta de JDKs em thread de background.
#[allow(dead_code)]
pub struct JdkDiscoveryHandle {
    rx: mpsc::Receiver<JdkDiscoveryResult>,
    join: Option<thread::JoinHandle<()>>,
}

#[allow(dead_code)]
impl JdkDiscoveryHandle {
    /// Consulta se a varredura já terminou sem bloquear a thread chamadora (adequado à UI).
    pub fn try_take(&mut self) -> Option<JdkDiscoveryResult> {
        match self.rx.try_recv() {
            Ok(result) => {
                if let Some(handle) = self.join.take() {
                    let _ = handle.join();
                }
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                if let Some(handle) = self.join.take() {
                    let _ = handle.join();
                }
                Some(JdkDiscoveryResult::default())
            }
        }
    }

    /// Aguarda a conclusão da thread de descoberta e devolve o resultado.
    pub fn wait(mut self) -> JdkDiscoveryResult {
        let result = self.rx.recv().unwrap_or_default();
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        result
    }
}

impl Drop for JdkDiscoveryHandle {
    fn drop(&mut self) {
        // Não bloqueia no drop caso a UI descarte o handle enquanto a varredura ainda roda.
        self.join.take();
    }
}

/// Dispara a descoberta de JDKs instalados em background sem bloquear a thread de UI.
#[allow(dead_code)]
pub fn discover_installed_jdks_async(waker: Option<WakeCallback>) -> JdkDiscoveryHandle {
    discover_jdks_in_roots_async(
        standard_jdk_vendor_dirs(),
        standard_jdk_direct_candidates(),
        waker,
    )
}

/// Dispara a descoberta de JDKs em background sobre raízes informadas (útil para testes e filtros).
#[allow(dead_code)]
pub fn discover_jdks_in_roots_async(
    vendor_dirs: Vec<PathBuf>,
    direct_candidates: Vec<PathBuf>,
    waker: Option<WakeCallback>,
) -> JdkDiscoveryHandle {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("black-hole-jdk-discovery".to_owned())
        .spawn(move || {
            let result = discover_jdks_in_roots(&vendor_dirs, &direct_candidates);
            let _ = tx.send(result);
            if let Some(wake) = waker {
                wake();
            }
        });

    match spawned {
        Ok(handle) => JdkDiscoveryHandle {
            rx,
            join: Some(handle),
        },
        Err(_) => {
            let (fallback_tx, fallback_rx) = mpsc::channel();
            let _ = fallback_tx.send(JdkDiscoveryResult::default());
            JdkDiscoveryHandle {
                rx: fallback_rx,
                join: None,
            }
        }
    }
}

pub fn probe_jdk(custom_home: Option<&Path>) -> Result<JdkInfo, String> {
    if let Some(custom) = custom_home {
        return validate_jdk_home(custom);
    }

    let default_path = PathBuf::from(DEFAULT_WINDOWS_JDK_HOME);
    if default_path.is_dir()
        && let Ok(info) = validate_jdk_home(&default_path)
    {
        return Ok(info);
    }

    let discovered = discover_installed_jdks();
    if let Some(preferred) = discovered.preferred() {
        return Ok(preferred.clone());
    }

    validate_jdk_home(&default_path)
}

pub fn validate_jdk_home(home: &Path) -> Result<JdkInfo, String> {
    let raw_str = home.to_string_lossy();
    if raw_str.contains('\0') || raw_str.contains('\r') || raw_str.contains('\n') {
        return Err("O caminho do JDK contém caracteres de controle inválidos.".to_owned());
    }
    let metadata = fs::metadata(home).map_err(|error| {
        format!(
            "JDK não encontrado em {}: {error}. Configure uma pasta válida de JDK (versões 1.8 a 26).",
            home.display()
        )
    })?;
    if !metadata.is_dir() {
        return Err(format!(
            "O caminho do JDK não é uma pasta: {}.",
            home.display()
        ));
    }
    let canonical = fs::canonicalize(home).map_err(|error| {
        format!(
            "Não foi possível resolver o caminho absoluto do JDK {}: {error}.",
            home.display()
        )
    })?;
    let safe_home = jvm_safe_path(&canonical);
    let bin_dir = safe_home.join("bin");
    let java_bin = bin_dir.join(exe_name("java"));
    let javac_bin = bin_dir.join(exe_name("javac"));

    if !java_bin.is_file() {
        return Err(format!(
            "Executável java não encontrado em {}. Selecione a pasta raiz de um JDK completo (1.8 a 26).",
            java_bin.display()
        ));
    }
    if !javac_bin.is_file() {
        return Err(format!(
            "Compilador javac não encontrado em {}. Um JRE sem javac não permite compilar projetos.",
            javac_bin.display()
        ));
    }

    let release_content = fs::read_to_string(safe_home.join("release")).ok();
    let version = read_jdk_version(release_content.as_deref(), &javac_bin)?;
    let major_version = JavaVersionSpec::parse_major_number(&version).ok_or_else(|| {
        format!(
            "Não foi possível identificar a versão do JDK em {} (versão informada: '{version}').",
            safe_home.display()
        )
    })?;
    if JavaVersionSpec::from_major(major_version).is_none() {
        return Err(format!(
            "Versão de JDK não suportada em {} (Java {major_version}, '{version}'). Utilize um JDK entre 1.{MIN_SUPPORTED_JAVA_MAJOR} e {MAX_SUPPORTED_JAVA_MAJOR}.",
            safe_home.display()
        ));
    }
    let vendor = detect_jdk_vendor(&safe_home, release_content.as_deref());

    Ok(JdkInfo {
        home: safe_home,
        version,
        major_version,
        vendor,
        java_bin,
        javac_bin,
    })
}

fn canonical_dedup_key(path: &Path) -> String {
    let raw = jvm_safe_path(path).to_string_lossy().into_owned();
    if cfg!(windows) {
        raw.to_ascii_lowercase()
    } else {
        raw
    }
}

fn parse_version_components(raw: &str) -> Vec<u32> {
    let mut parts = Vec::new();
    let mut digits = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            if let Ok(value) = digits.parse::<u32>() {
                parts.push(value);
            }
            digits.clear();
        }
    }
    if !digits.is_empty()
        && let Ok(value) = digits.parse::<u32>()
    {
        parts.push(value);
    }
    parts
}

fn compare_jdks_desc(a: &JdkInfo, b: &JdkInfo) -> Ordering {
    b.major_version
        .cmp(&a.major_version)
        .then_with(|| {
            parse_version_components(&b.version).cmp(&parse_version_components(&a.version))
        })
        .then_with(|| b.version.cmp(&a.version))
        .then_with(|| a.home.cmp(&b.home))
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_owned()
    }
}

fn read_release_field<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    for line in content.lines() {
        if let Some(value) = line.strip_prefix(&prefix) {
            let trimmed = value.trim().trim_matches('"').trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn normalize_vendor_hint(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("corretto") || lower.contains("amazon") {
        return Some("Amazon Corretto".to_owned());
    }
    if lower.contains("adoptium") || lower.contains("temurin") {
        return Some("Eclipse Adoptium".to_owned());
    }
    if lower.contains("microsoft") {
        return Some("Microsoft OpenJDK".to_owned());
    }
    if lower.contains("zulu") || lower.contains("azul") {
        return Some("Azul Zulu".to_owned());
    }
    if lower.contains("bellsoft") || lower.contains("liberica") {
        return Some("BellSoft Liberica".to_owned());
    }
    if lower.contains("graalvm") {
        return Some("GraalVM".to_owned());
    }
    if lower.contains("jetbrains") {
        return Some("JetBrains Runtime".to_owned());
    }
    if lower.contains("semeru") || lower.contains("ibm") {
        return Some("IBM Semeru".to_owned());
    }
    if lower.contains("sapmachine") || lower.contains("sap se") {
        return Some("SapMachine".to_owned());
    }
    if lower.contains("red hat") {
        return Some("Red Hat OpenJDK".to_owned());
    }
    if lower.contains("oracle") {
        return Some("Oracle JDK".to_owned());
    }
    None
}

fn detect_jdk_vendor(home: &Path, release_content: Option<&str>) -> Option<String> {
    if let Some(content) = release_content {
        for key in ["IMPLEMENTOR_VERSION", "IMPLEMENTOR"] {
            if let Some(val) = read_release_field(content, key)
                && let Some(known) = normalize_vendor_hint(val)
            {
                return Some(known);
            }
        }
    }
    let home_str = home.to_string_lossy();
    if let Some(known) = normalize_vendor_hint(&home_str) {
        return Some(known);
    }
    if let Some(content) = release_content
        && let Some(implementor) = read_release_field(content, "IMPLEMENTOR")
        && !implementor.eq_ignore_ascii_case("n/a")
    {
        return Some(implementor.to_owned());
    }
    None
}

fn read_jdk_version(release_content: Option<&str>, javac_bin: &Path) -> Result<String, String> {
    if let Some(content) = release_content
        && let Some(value) = read_release_field(content, "JAVA_VERSION")
    {
        return Ok(value.to_owned());
    }
    let mut cmd = Command::new(javac_bin);
    configure_child_command(&mut cmd);
    cmd.arg("-version");
    let output = cmd.output().map_err(|error| {
        format!(
            "Não foi possível executar {} para verificar a versão do JDK: {error}.",
            javac_bin.display()
        )
    })?;
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let version = combined.lines().next().unwrap_or("JDK").trim().to_owned();
    if !output.status.success() {
        return Err(format!(
            "Falha ao verificar a versão do compilador em {}: {}.",
            javac_bin.display(),
            version
        ));
    }
    Ok(version)
}

pub(crate) fn configure_child_command(cmd: &mut Command) {
    for var in [
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTC",
        "CARGO_HOME",
        "CARGO_TARGET_DIR",
    ] {
        cmd.env_remove(var);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}
