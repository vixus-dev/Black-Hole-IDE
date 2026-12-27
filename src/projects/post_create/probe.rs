use super::{
    CreationToolsAvailability, ToolAvailability, ToolProbeSources, collect_command_output,
    first_non_empty_line, resolve_git_executable, resolve_maven_executable, run_captured_command,
};
use crate::projects::fs_io::validate_path_field;
use crate::runtime::{WakeCallback, jvm_safe_path};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

/// Handle não bloqueante para a sonda assíncrona de `git` e `mvn` em background.
pub struct ToolProbeHandle {
    rx: mpsc::Receiver<CreationToolsAvailability>,
    join: Option<thread::JoinHandle<()>>,
}

#[allow(dead_code)]
impl ToolProbeHandle {
    /// Consulta se a sonda já terminou sem bloquear a thread chamadora (adequado à UI).
    pub fn try_take(&mut self) -> Option<CreationToolsAvailability> {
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
                Some(CreationToolsAvailability::default())
            }
        }
    }

    /// Aguarda a conclusão da thread de sondagem e retorna o resultado consolidado.
    pub fn wait(mut self) -> CreationToolsAvailability {
        let result = self.rx.recv().unwrap_or_default();
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        result
    }
}

impl Drop for ToolProbeHandle {
    fn drop(&mut self) {
        // Nunca bloqueia a thread de UI caso o handle seja descartado antes da conclusão.
        self.join.take();
    }
}

/// Sonda leve síncrona que verifica disponibilidade de `git` e `mvn` sem abrir janelas de console.
#[allow(dead_code)]
pub fn probe_creation_tools(java_home: Option<&Path>) -> CreationToolsAvailability {
    let sources = ToolProbeSources::system(java_home.map(Path::to_path_buf));
    probe_creation_tools_with(&sources)
}

/// Sonda leve com fontes configuráveis (`git_override`, `maven_override`, diretórios extras).
pub fn probe_creation_tools_with(sources: &ToolProbeSources) -> CreationToolsAvailability {
    CreationToolsAvailability {
        git: probe_git_availability(sources),
        maven: probe_maven_availability(sources),
    }
}

/// Dispara a sonda de ferramentas em background e acorda a UI via `WakeCallback` ao concluir.
#[allow(dead_code)]
pub fn probe_creation_tools_async(
    java_home: Option<PathBuf>,
    waker: Option<WakeCallback>,
) -> ToolProbeHandle {
    probe_creation_tools_with_async(ToolProbeSources::system(java_home), waker)
}

/// Variante configurável de `probe_creation_tools_async` para testes e customizações.
pub fn probe_creation_tools_with_async(
    sources: ToolProbeSources,
    waker: Option<WakeCallback>,
) -> ToolProbeHandle {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("black-hole-tool-probe".to_owned())
        .spawn(move || {
            let result = probe_creation_tools_with(&sources);
            let _ = tx.send(result);
            if let Some(wake) = waker {
                wake();
            }
        });

    match spawned {
        Ok(handle) => ToolProbeHandle {
            rx,
            join: Some(handle),
        },
        Err(_) => {
            let (fallback_tx, fallback_rx) = mpsc::channel();
            let _ = fallback_tx.send(CreationToolsAvailability::default());
            ToolProbeHandle {
                rx: fallback_rx,
                join: None,
            }
        }
    }
}

fn probe_git_availability(sources: &ToolProbeSources) -> ToolAvailability {
    let exe = match resolve_git_executable(sources) {
        Ok(Some(path)) => path,
        Ok(None) => {
            return ToolAvailability {
                available: false,
                executable: None,
                version: None,
                message: "Git não encontrado no PATH nem nas pastas padrão.".to_owned(),
            };
        }
        Err(err) => {
            return ToolAvailability {
                available: false,
                executable: None,
                version: None,
                message: err,
            };
        }
    };

    match run_captured_command(&exe, &["--version"], None, None) {
        Ok(output) if output.status.success() => {
            let combined = collect_command_output(&output);
            let version = first_non_empty_line(&combined).unwrap_or_else(|| "Git".to_owned());
            ToolAvailability {
                available: true,
                executable: Some(exe),
                message: format!("Git disponível ({version})."),
                version: Some(version),
            }
        }
        Ok(output) => {
            let detail = first_non_empty_line(&collect_command_output(&output))
                .unwrap_or_else(|| "código de saída diferente de zero".to_owned());
            ToolAvailability {
                available: false,
                executable: Some(exe),
                version: None,
                message: format!("Git encontrado, mas falhou ao responder '--version': {detail}."),
            }
        }
        Err(err) => ToolAvailability {
            available: false,
            executable: Some(exe),
            version: None,
            message: format!("Falha ao executar Git: {err}"),
        },
    }
}

fn probe_maven_availability(sources: &ToolProbeSources) -> ToolAvailability {
    let exe = match resolve_maven_executable(sources) {
        Ok(Some(path)) => path,
        Ok(None) => {
            return ToolAvailability {
                available: false,
                executable: None,
                version: None,
                message: "Maven (mvn) não encontrado no MAVEN_HOME, M2_HOME ou PATH.".to_owned(),
            };
        }
        Err(err) => {
            return ToolAvailability {
                available: false,
                executable: None,
                version: None,
                message: err,
            };
        }
    };

    let java_home = match sources.java_home.as_deref() {
        Some(path) => match validate_path_field(path, "java_home", false) {
            Ok(()) => Some(jvm_safe_path(path)),
            Err(err) => {
                return ToolAvailability {
                    available: false,
                    executable: Some(exe),
                    version: None,
                    message: err,
                };
            }
        },
        None => None,
    };

    match run_captured_command(&exe, &["--version"], None, java_home.as_deref()) {
        Ok(output) if output.status.success() => {
            let combined = collect_command_output(&output);
            let version = first_non_empty_line(&combined).unwrap_or_else(|| "Maven".to_owned());
            ToolAvailability {
                available: true,
                executable: Some(exe),
                message: format!("Maven disponível ({version})."),
                version: Some(version),
            }
        }
        Ok(output) => {
            let combined = collect_command_output(&output);
            if java_home.is_none() && combined.to_ascii_uppercase().contains("JAVA_HOME") {
                return ToolAvailability {
                    available: true,
                    executable: Some(exe),
                    version: None,
                    message: "Maven encontrado (usará o JDK do projeto ao gerar o wrapper)."
                        .to_owned(),
                };
            }
            let detail = first_non_empty_line(&combined)
                .unwrap_or_else(|| "código de saída diferente de zero".to_owned());
            ToolAvailability {
                available: false,
                executable: Some(exe),
                version: None,
                message: format!(
                    "Maven encontrado, mas falhou ao responder '--version': {detail}."
                ),
            }
        }
        Err(err) => ToolAvailability {
            available: false,
            executable: Some(exe),
            version: None,
            message: format!("Falha ao executar Maven: {err}"),
        },
    }
}
