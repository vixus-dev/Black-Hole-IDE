use super::jdtls::parse_numeric_segments;
use crate::projects::{JavaVersionSpec, MAX_SUPPORTED_JAVA_MAJOR};
use crate::runtime::{
    DEFAULT_WINDOWS_JDK_HOME, JdkDiscoveryResult, JdkInfo, WakeCallback, discover_installed_jdks,
    discover_jdks_in_roots, jvm_safe_path, select_preferred_jdk_index, validate_jdk_home,
};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

/// Versão major mínima de JDK exigida para executar o processo do Eclipse JDT LS.
pub const JDTLS_MIN_JDK_MAJOR: u16 = 21;

/// Resultado da seleção de JDK 21+ para executar o servidor Eclipse JDT LS (`CA-IS-03`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JdtlsJdkSelection {
    Selected {
        jdk: JdkInfo,
        is_manual: bool,
    },
    InvalidManual {
        configured_path: PathBuf,
        reason: String,
    },
    MissingJdk21 {
        detected_jdks: Vec<JdkInfo>,
        reason: String,
    },
}

/// Handle não bloqueante para seleção de JDK 21+ do Eclipse JDT LS em background.
pub struct JdtlsJdkSelectionHandle {
    rx: mpsc::Receiver<JdtlsJdkSelection>,
    join: Option<thread::JoinHandle<()>>,
}

impl JdtlsJdkSelectionHandle {
    /// Consulta se a seleção já terminou sem bloquear a thread chamadora (adequado à UI).
    pub fn try_take(&mut self) -> Option<JdtlsJdkSelection> {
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
                Some(JdtlsJdkSelection::MissingJdk21 {
                    detected_jdks: Vec::new(),
                    reason: "A detecção em background de JDK 21+ foi interrompida.".to_owned(),
                })
            }
        }
    }

    /// Aguarda a conclusão da thread de seleção e devolve o resultado.
    pub fn wait(mut self) -> JdtlsJdkSelection {
        let result = self
            .rx
            .recv()
            .unwrap_or_else(|_| JdtlsJdkSelection::MissingJdk21 {
                detected_jdks: Vec::new(),
                reason: "A detecção em background de JDK 21+ foi interrompida.".to_owned(),
            });
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        result
    }
}

impl Drop for JdtlsJdkSelectionHandle {
    fn drop(&mut self) {
        self.join.take();
    }
}

/// Dispara a seleção de JDK 21+ para o Eclipse JDT LS em thread de background sem bloquear a UI.
pub fn select_jdtls_jdk_async(
    manual_jdk_home: Option<PathBuf>,
    waker: Option<WakeCallback>,
) -> JdtlsJdkSelectionHandle {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("black-hole-jdtls-jdk-select".to_owned())
        .spawn(move || {
            let result = select_jdtls_jdk(manual_jdk_home.as_deref());
            let _ = tx.send(result);
            if let Some(wake) = waker {
                wake();
            }
        });

    match spawned {
        Ok(handle) => JdtlsJdkSelectionHandle {
            rx,
            join: Some(handle),
        },
        Err(_) => {
            let (fallback_tx, fallback_rx) = mpsc::channel();
            let _ = fallback_tx.send(JdtlsJdkSelection::MissingJdk21 {
                detected_jdks: Vec::new(),
                reason: "Não foi possível iniciar a thread de detecção de JDK 21+.".to_owned(),
            });
            JdtlsJdkSelectionHandle {
                rx: fallback_rx,
                join: None,
            }
        }
    }
}

/// Seleciona o JDK 21+ para o Eclipse JDT LS usando os JDKs padrão da máquina (incluindo JDK 27+).
pub fn select_jdtls_jdk(manual_jdk_home: Option<&Path>) -> JdtlsJdkSelection {
    let manual = manual_jdk_home.filter(|p| !p.to_string_lossy().trim().is_empty());
    if let Some(path) = manual {
        return validate_manual_jdtls_jdk(path);
    }
    let mut discovery = discover_installed_jdks();
    append_modern_jdks_from_roots(
        &mut discovery,
        &standard_modern_jdk_vendor_dirs(),
        &standard_modern_jdk_direct_candidates(),
    );
    select_jdtls_jdk_from_discovery(None, &discovery)
}

/// Seleciona o JDK 21+ em raízes específicas (útil para testes determinísticos, incluindo JDK 27+).
pub fn select_jdtls_jdk_in_roots(
    manual_jdk_home: Option<&Path>,
    vendor_dirs: &[PathBuf],
    direct_candidates: &[PathBuf],
) -> JdtlsJdkSelection {
    let manual = manual_jdk_home.filter(|p| !p.to_string_lossy().trim().is_empty());
    if let Some(path) = manual {
        return validate_manual_jdtls_jdk(path);
    }
    let mut discovery = discover_jdks_in_roots(vendor_dirs, direct_candidates);
    append_modern_jdks_from_roots(&mut discovery, vendor_dirs, direct_candidates);
    select_jdtls_jdk_from_discovery(None, &discovery)
}

/// Seleciona o JDK 21+ a partir de um resultado prévio de descoberta (sem I/O adicional quando automático).
pub fn select_jdtls_jdk_from_discovery(
    manual_jdk_home: Option<&Path>,
    discovery: &JdkDiscoveryResult,
) -> JdtlsJdkSelection {
    if let Some(path) = manual_jdk_home.filter(|p| !p.to_string_lossy().trim().is_empty()) {
        return validate_manual_jdtls_jdk(path);
    }

    let mut eligible: Vec<JdkInfo> = discovery
        .jdks
        .iter()
        .filter(|jdk| jdk.major_version >= JDTLS_MIN_JDK_MAJOR)
        .cloned()
        .collect();

    if eligible.is_empty() {
        let reason = if discovery.jdks.is_empty() {
            "Nenhum JDK 21+ encontrado na máquina para iniciar o Eclipse JDT LS. Editor, templates e execução F5 continuam funcionando normalmente."
                .to_owned()
        } else {
            let mut found_versions: Vec<String> = Vec::new();
            for jdk in &discovery.jdks {
                let label = format!("Java {}", jdk.display_major_code());
                if !found_versions.contains(&label) {
                    found_versions.push(label);
                }
            }
            format!(
                "O Eclipse JDT LS exige JDK 21+, mas foram encontrados apenas: {}. Instale um JDK 21+ ou configure o caminho manualmente. Editor, templates e execução F5 continuam funcionando.",
                found_versions.join(", ")
            )
        };
        return JdtlsJdkSelection::MissingJdk21 {
            detected_jdks: discovery.jdks.clone(),
            reason,
        };
    }

    // Garante ordenação descendente por major/versão antes de reutilizar `select_preferred_jdk_index`.
    eligible.sort_by(|a, b| {
        b.major_version
            .cmp(&a.major_version)
            .then_with(|| {
                parse_numeric_segments(&b.version).cmp(&parse_numeric_segments(&a.version))
            })
            .then_with(|| b.version.cmp(&a.version))
            .then_with(|| a.home.cmp(&b.home))
    });

    let idx = select_preferred_jdk_index(&eligible).unwrap_or(0);
    JdtlsJdkSelection::Selected {
        jdk: eligible.swap_remove(idx),
        is_manual: false,
    }
}

fn validate_manual_jdtls_jdk(path: &Path) -> JdtlsJdkSelection {
    match validate_jdtls_jdk_home(path) {
        Ok(jdk) if jdk.major_version >= JDTLS_MIN_JDK_MAJOR => JdtlsJdkSelection::Selected {
            jdk,
            is_manual: true,
        },
        Ok(jdk) => JdtlsJdkSelection::InvalidManual {
            configured_path: path.to_path_buf(),
            reason: format!(
                "O JDK configurado manualmente em {} é Java {} ({}), mas o Eclipse JDT LS exige JDK {JDTLS_MIN_JDK_MAJOR}+.",
                jdk.home.display(),
                jdk.display_major_code(),
                jdk.version
            ),
        },
        Err(reason) => JdtlsJdkSelection::InvalidManual {
            configured_path: path.to_path_buf(),
            reason,
        },
    }
}

fn validate_jdtls_jdk_home(home: &Path) -> Result<JdkInfo, String> {
    match validate_jdk_home(home) {
        Ok(jdk) => Ok(jdk),
        Err(err) => validate_modern_jdtls_jdk_fallback(home).ok_or(err),
    }
}

/// Fallback para JDKs mais novos que `MAX_SUPPORTED_JAVA_MAJOR` (ex.: JDK 27+), aceitos para a JVM do JDT LS.
fn validate_modern_jdtls_jdk_fallback(home: &Path) -> Option<JdkInfo> {
    let raw_str = home.to_string_lossy();
    if raw_str.contains('\0') || raw_str.contains('\r') || raw_str.contains('\n') {
        return None;
    }
    let metadata = fs::metadata(home).ok()?;
    if !metadata.is_dir() {
        return None;
    }
    let canonical = fs::canonicalize(home).ok()?;
    let safe_home = jvm_safe_path(&canonical);
    let bin_dir = safe_home.join("bin");
    let java_bin = bin_dir.join(exe_name("java"));
    if !java_bin.is_file() {
        return None;
    }
    let javac_bin = bin_dir.join(exe_name("javac"));

    let release_content = fs::read_to_string(safe_home.join("release")).ok()?;
    let version = read_release_field(&release_content, "JAVA_VERSION")?.to_owned();
    let major_version = JavaVersionSpec::parse_major_number(&version)?;
    if major_version <= MAX_SUPPORTED_JAVA_MAJOR || major_version < JDTLS_MIN_JDK_MAJOR {
        return None;
    }
    let vendor = read_release_field(&release_content, "IMPLEMENTOR")
        .filter(|value| !value.eq_ignore_ascii_case("n/a"))
        .map(str::to_owned);

    Some(JdkInfo {
        home: safe_home,
        version,
        major_version,
        vendor,
        java_bin,
        javac_bin,
    })
}

fn append_modern_jdks_from_roots(
    discovery: &mut JdkDiscoveryResult,
    vendor_dirs: &[PathBuf],
    direct_candidates: &[PathBuf],
) {
    let mut seen_homes: HashSet<String> = discovery
        .jdks
        .iter()
        .map(|jdk| canonical_dedup_key(&jdk.home))
        .collect();

    let mut candidates: Vec<PathBuf> = direct_candidates.to_vec();
    for vendor_dir in vendor_dirs {
        if !vendor_dir.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(vendor_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    candidates.push(path);
                }
            }
        }
    }

    for candidate in candidates {
        if let Some(info) = validate_modern_jdtls_jdk_fallback(&candidate) {
            let key = canonical_dedup_key(&info.home);
            if seen_homes.insert(key) {
                discovery.jdks.push(info);
            }
        }
    }
}

fn standard_modern_jdk_vendor_dirs() -> Vec<PathBuf> {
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

fn standard_modern_jdk_direct_candidates() -> Vec<PathBuf> {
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

fn canonical_dedup_key(path: &Path) -> String {
    let raw = jvm_safe_path(path).to_string_lossy().into_owned();
    if cfg!(windows) {
        raw.to_ascii_lowercase()
    } else {
        raw
    }
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_owned()
    }
}
