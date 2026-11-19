use super::types::{DEFAULT_WINDOWS_JDK_HOME, JdkInfo};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
    if let Ok(env_home) = std::env::var("JAVA_HOME") {
        let env_path = PathBuf::from(env_home.trim());
        if !env_home.trim().is_empty()
            && env_path.join("bin").join(exe_name("javac")).is_file()
            && env_path.join("bin").join(exe_name("java")).is_file()
            && let Ok(info) = validate_jdk_home(&env_path)
        {
            return Ok(info);
        }
    }
    for vendor_dir in [
        r"C:\Program Files\Java",
        r"C:\Program Files\Eclipse Adoptium",
    ] {
        if let Ok(entries) = fs::read_dir(vendor_dir) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().starts_with("jdk-21"))
                })
                .collect();
            candidates.sort();
            candidates.reverse();
            for candidate in candidates {
                if let Ok(info) = validate_jdk_home(&candidate) {
                    return Ok(info);
                }
            }
        }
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
            "JDK 21 não encontrado em {}: {error}. Configure uma pasta válida de JDK 21.",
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
            "Executável java não encontrado em {}. Selecione a pasta raiz de um JDK 21 completo.",
            java_bin.display()
        ));
    }
    if !javac_bin.is_file() {
        return Err(format!(
            "Compilador javac não encontrado em {}. Um JRE sem javac não permite compilar projetos.",
            javac_bin.display()
        ));
    }

    let version = read_jdk_version(&safe_home, &javac_bin)?;
    Ok(JdkInfo {
        home: safe_home,
        version,
        java_bin,
        javac_bin,
    })
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_owned()
    }
}

fn read_jdk_version(home: &Path, javac_bin: &Path) -> Result<String, String> {
    let release_file = home.join("release");
    if let Ok(content) = fs::read_to_string(&release_file) {
        for line in content.lines() {
            if let Some(value) = line.strip_prefix("JAVA_VERSION=") {
                let trimmed = value.trim().trim_matches('"');
                if !trimmed.is_empty() {
                    return Ok(trimmed.to_owned());
                }
            }
        }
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

pub(super) fn configure_child_command(cmd: &mut Command) {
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
