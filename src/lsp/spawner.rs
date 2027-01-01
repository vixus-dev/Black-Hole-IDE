//! Abstração e implementação padrão de spawn do processo do servidor Eclipse JDT LS.

use super::jdtls_config::JdtlsLaunchSpec;
#[cfg(windows)]
use crate::runtime::ProcessJob;
use crate::runtime::{configure_child_command, kill_process_tree_fallback};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// Handle abstrato para o processo do servidor LSP (OS real ou mock em memória).
pub trait LspProcessHandle: Send + Sync {
    fn terminate(&self);
}

/// Fluxos I/O e handle de processo retornados pelo [`LspSpawner`].
pub struct SpawnedLspProcess {
    pub stdout: Box<dyn Read + Send>,
    pub stdin: Box<dyn Write + Send>,
    pub stderr: Option<Box<dyn Read + Send>>,
    pub handle: Box<dyn LspProcessHandle>,
}

/// Estratégia de criação do processo do servidor LSP (injetável para testes offline).
pub trait LspSpawner: Send + Sync {
    fn spawn(&self, spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String>;
}

struct SystemProcessHandle {
    child: Mutex<Option<Child>>,
    #[cfg(windows)]
    job: Mutex<Option<ProcessJob>>,
}

impl LspProcessHandle for SystemProcessHandle {
    fn terminate(&self) {
        let pid = self
            .child
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(Child::id));

        #[cfg(windows)]
        let mut job_terminated = false;
        #[cfg(windows)]
        if let Ok(mut job_guard) = self.job.lock()
            && let Some(job) = job_guard.take()
        {
            job_terminated = job.terminate();
        }

        #[cfg(windows)]
        if !job_terminated
            && let Some(pid) = pid
            && pid != 0
        {
            kill_process_tree_fallback(pid);
        }
        #[cfg(not(windows))]
        if let Some(pid) = pid
            && pid != 0
        {
            kill_process_tree_fallback(pid);
        }

        if let Ok(mut child_guard) = self.child.lock()
            && let Some(mut child) = child_guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for SystemProcessHandle {
    fn drop(&mut self) {
        self.terminate();
    }
}

/// Spawner padrão que executa o Eclipse JDT LS via `java` com Win32 Job Object.
#[derive(Default)]
pub struct SystemJdtlsSpawner;

impl LspSpawner for SystemJdtlsSpawner {
    fn spawn(&self, spec: &JdtlsLaunchSpec) -> Result<SpawnedLspProcess, String> {
        let mut cmd = Command::new(&spec.java_bin);
        configure_child_command(&mut cmd);
        cmd.env("JAVA_HOME", &spec.java_home)
            .args(&spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|err| {
            format!(
                "Falha ao iniciar processo do Eclipse JDT LS ({}): {err}",
                spec.java_bin.display()
            )
        })?;

        #[cfg(windows)]
        let job = ProcessJob::attach(&child);

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Processo JDT LS sem stdout capturável.".to_owned())?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Processo JDT LS sem stdin gravável.".to_owned())?;
        let stderr = child.stderr.take();

        Ok(SpawnedLspProcess {
            stdout: Box::new(stdout),
            stdin: Box::new(stdin),
            stderr: stderr.map(|s| Box::new(s) as Box<dyn Read + Send>),
            handle: Box::new(SystemProcessHandle {
                child: Mutex::new(Some(child)),
                #[cfg(windows)]
                job: Mutex::new(job),
            }),
        })
    }
}
