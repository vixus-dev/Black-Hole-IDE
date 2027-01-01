use std::borrow::{Borrow, Cow};
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Identificador único de uma ferramenta gerenciada pela IDE.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ToolId(Cow<'static, str>);

impl ToolId {
    /// Identificador oficial do Eclipse JDT Language Server.
    pub const JDTLS: Self = Self(Cow::Borrowed("jdtls"));

    /// Cria um identificador validado para registro de novos provedores de ferramentas.
    pub fn new(raw: impl Into<String>) -> Result<Self, String> {
        let value = raw.into();
        validate_tool_id(&value)?;
        Ok(Self(Cow::Owned(value)))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl fmt::Display for ToolId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for ToolId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for ToolId {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for ToolId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

pub(super) fn validate_tool_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 {
        return Err("O identificador da ferramenta deve ter entre 1 e 64 caracteres.".to_owned());
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "Identificador de ferramenta inválido '{id}': use apenas letras minúsculas, dígitos, '-' ou '_'."
        ));
    }
    Ok(())
}

/// Formato de pacote suportado pelo instalador de ferramentas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolArchiveFormat {
    TarGz,
}

/// Especificação declarativa de uma ferramenta gerenciável pela IDE.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    pub id: ToolId,
    pub display_name: String,
    pub version: String,
    pub download_url: String,
    pub sha256: String,
    pub archive_format: ToolArchiveFormat,
    pub relative_install_dir: String,
}

/// Handle cooperativo de cancelamento compartilhado entre UI, gerente e processos filhos.
#[derive(Clone, Debug, Default)]
pub struct ToolCancelHandle {
    cancelled: Arc<AtomicBool>,
}

impl ToolCancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Progresso reportado durante o download de um pacote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

impl DownloadProgress {
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total_bytes?;
        if total == 0 {
            return None;
        }
        Some((self.downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }
}

/// Progresso reportado durante a extração do pacote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ExtractProgress {
    pub total_entries: Option<usize>,
}

/// Estágio atual de uma tarefa de instalação no pipeline.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolInstallStage {
    Queued,
    Downloading {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        fraction: Option<f32>,
    },
    VerifyingSha256,
    Extracting {
        total_entries: Option<usize>,
    },
    Promoting,
}

/// Eventos emitidos pelo `ToolManager` para observadores (ex.: barra de status e painel de tarefas).
#[derive(Clone, Debug, PartialEq)]
pub enum ToolInstallEvent {
    Started {
        job_id: u64,
        tool_id: ToolId,
        display_name: String,
        version: String,
    },
    Progress {
        job_id: u64,
        tool_id: ToolId,
        stage: ToolInstallStage,
    },
    Completed {
        job_id: u64,
        tool_id: ToolId,
        version: String,
        install_dir: PathBuf,
    },
    Cancelled {
        job_id: u64,
        tool_id: ToolId,
    },
    Failed {
        job_id: u64,
        tool_id: ToolId,
        error: String,
        retryable: bool,
    },
}

impl ToolInstallEvent {
    pub fn job_id(&self) -> u64 {
        match self {
            Self::Started { job_id, .. }
            | Self::Progress { job_id, .. }
            | Self::Completed { job_id, .. }
            | Self::Cancelled { job_id, .. }
            | Self::Failed { job_id, .. } => *job_id,
        }
    }

    pub fn tool_id(&self) -> &ToolId {
        match self {
            Self::Started { tool_id, .. }
            | Self::Progress { tool_id, .. }
            | Self::Completed { tool_id, .. }
            | Self::Cancelled { tool_id, .. }
            | Self::Failed { tool_id, .. } => tool_id,
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Completed { .. } | Self::Cancelled { .. } | Self::Failed { .. }
        )
    }
}

/// Erro estruturado do pipeline de provisionamento de ferramentas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    Cancelled,
    InvalidConfig(String),
    DownloadFailed(String),
    ChecksumMismatch { expected: String, actual: String },
    UnsafeArchiveEntry(String),
    ExtractionFailed(String),
    ValidationFailed(String),
    Io(String),
}

impl ToolError {
    pub fn is_retryable(&self) -> bool {
        !matches!(self, Self::Cancelled | Self::InvalidConfig(_))
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Instalação cancelada pelo usuário."),
            Self::InvalidConfig(msg)
            | Self::DownloadFailed(msg)
            | Self::UnsafeArchiveEntry(msg)
            | Self::ExtractionFailed(msg)
            | Self::ValidationFailed(msg)
            | Self::Io(msg) => f.write_str(msg),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "Falha de integridade SHA-256 no pacote baixado (esperado: {expected}, obtido: {actual})."
            ),
        }
    }
}

impl Error for ToolError {}

/// Abstração de download para permitir uso de `curl` real e mocks determinísticos nos testes.
pub trait ToolDownloader: Send + Sync {
    fn download(
        &self,
        url: &str,
        dest_part_file: &Path,
        cancel: &ToolCancelHandle,
        on_progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(), ToolError>;
}

/// Abstração de extração para permitir uso de `tar` real e mocks determinísticos nos testes.
pub trait ToolExtractor: Send + Sync {
    fn extract(
        &self,
        archive_path: &Path,
        dest_dir: &Path,
        cancel: &ToolCancelHandle,
        on_progress: &mut dyn FnMut(ExtractProgress),
    ) -> Result<(), ToolError>;
}

/// Contrato de provedor extensível para ferramentas provisionadas pela IDE.
pub trait ToolProvider: Send + Sync {
    fn id(&self) -> &ToolId;
    fn spec(&self) -> &ToolSpec;
    fn validate_install_dir(&self, install_dir: &Path) -> Result<(), String>;
}

pub(super) fn validate_clean_path_str(path: &Path, label: &str) -> Result<(), String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        return Err(format!(
            "O caminho de {label} contém caracteres de controle inválidos."
        ));
    }
    Ok(())
}

pub(super) fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(super) fn ensure_safe_dir(dir: &Path) -> Result<(), String> {
    validate_clean_path_str(dir, "diretório")?;
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "O diretório é um link simbólico ou ponto de junção e foi rejeitado por segurança: {}.",
                    dir.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "O caminho existe mas não é uma pasta: {}.",
                    dir.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => fs::create_dir_all(dir)
            .map_err(|e| format!("Não foi possível criar a pasta {}: {e}.", dir.display())),
        Err(err) => Err(format!(
            "Não foi possível inspecionar a pasta {}: {err}.",
            dir.display()
        )),
    }
}

pub(super) fn ensure_not_link(path: &Path, label: &str) -> Result<(), String> {
    validate_clean_path_str(path, label)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "{label} é um link simbólico ou ponto de junção e foi rejeitado: {}.",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "Não foi possível consultar {label} em {}: {err}.",
            path.display()
        )),
    }
}

pub(super) fn strip_verbatim_prefix(path: &Path) -> PathBuf {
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

pub(super) fn canonical_clean_path(path: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|err| format!("Caminho inacessível em {}: {err}.", path.display()))?;
    if is_link_or_reparse(&meta) {
        return Err(format!(
            "Link simbólico ou ponto de junção não permitido em {}.",
            path.display()
        ));
    }
    let canonical = fs::canonicalize(path).map_err(|err| {
        format!(
            "Falha ao resolver caminho absoluto {}: {err}.",
            path.display()
        )
    })?;
    Ok(strip_verbatim_prefix(&canonical))
}

pub(super) fn remove_dir_all_if_exists(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                return Err(format!(
                    "Recusando remover diretório que é link simbólico ou ponto de junção: {}.",
                    dir.display()
                ));
            }
            if meta.is_dir() {
                fs::remove_dir_all(dir).map_err(|err| {
                    format!("Não foi possível remover a pasta {}: {err}.", dir.display())
                })
            } else {
                fs::remove_file(dir)
                    .map_err(|err| format!("Não foi possível remover {}: {err}.", dir.display()))
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "Não foi possível consultar {} para remoção: {err}.",
            dir.display()
        )),
    }
}
