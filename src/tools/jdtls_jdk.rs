use super::jdtls::parse_numeric_segments;
use crate::runtime::{
    JdkDiscoveryResult, JdkInfo, discover_installed_jdks, discover_jdks_in_roots,
    select_preferred_jdk_index, validate_jdk_home,
};
use std::path::{Path, PathBuf};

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

/// Seleciona o JDK 21+ para o Eclipse JDT LS usando os JDKs padrão da máquina.
pub fn select_jdtls_jdk(manual_jdk_home: Option<&Path>) -> JdtlsJdkSelection {
    let manual = manual_jdk_home.filter(|p| !p.to_string_lossy().trim().is_empty());
    if let Some(path) = manual {
        return validate_manual_jdtls_jdk(path);
    }
    let discovery = discover_installed_jdks();
    select_jdtls_jdk_from_discovery(None, &discovery)
}

/// Seleciona o JDK 21+ em raízes específicas (útil para testes determinísticos).
pub fn select_jdtls_jdk_in_roots(
    manual_jdk_home: Option<&Path>,
    vendor_dirs: &[PathBuf],
    direct_candidates: &[PathBuf],
) -> JdtlsJdkSelection {
    let manual = manual_jdk_home.filter(|p| !p.to_string_lossy().trim().is_empty());
    if let Some(path) = manual {
        return validate_manual_jdtls_jdk(path);
    }
    let discovery = discover_jdks_in_roots(vendor_dirs, direct_candidates);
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
            let found_versions: Vec<String> = discovery
                .jdks
                .iter()
                .map(|j| format!("Java {}", j.display_major_code()))
                .collect();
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
    match validate_jdk_home(path) {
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
