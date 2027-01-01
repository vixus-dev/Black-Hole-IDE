use super::types::{
    DownloadProgress, ToolCancelHandle, ToolDownloader, ToolError, ensure_not_link,
    ensure_safe_dir, is_link_or_reparse,
};
#[cfg(windows)]
use crate::runtime::ProcessJob;
use crate::runtime::configure_child_command;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_HEADERS_READ_BYTES: usize = 64 * 1024;
const MAX_STDERR_READ_BYTES: usize = 32 * 1024;

static SIDECAR_SEQ: AtomicU64 = AtomicU64::new(1);

/// Downloader de produção baseado no binário `curl` do sistema operacional.
#[derive(Clone, Debug, Default)]
pub struct SystemCurlDownloader;

impl SystemCurlDownloader {
    pub fn new() -> Self {
        Self
    }
}

struct ManagedCurlChild {
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<ProcessJob>,
}

impl ManagedCurlChild {
    fn new(child: Child) -> Self {
        #[cfg(windows)]
        let job = ProcessJob::attach(&child);
        Self {
            child: Some(child),
            #[cfg(windows)]
            job,
        }
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        let status = child.try_wait()?;
        if status.is_some() {
            self.child = None;
        }
        Ok(status)
    }

    fn terminate_and_wait(&mut self) {
        #[cfg(windows)]
        if let Some(job) = self.job.as_ref() {
            let _ = job.terminate();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ManagedCurlChild {
    fn drop(&mut self) {
        self.terminate_and_wait();
    }
}

struct DownloadTempGuard {
    part_file: PathBuf,
    headers_file: PathBuf,
    stderr_file: PathBuf,
    keep_part: bool,
}

impl Drop for DownloadTempGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.headers_file);
        let _ = fs::remove_file(&self.stderr_file);
        if !self.keep_part {
            let _ = fs::remove_file(&self.part_file);
        }
    }
}

impl ToolDownloader for SystemCurlDownloader {
    fn download(
        &self,
        url: &str,
        dest_part_file: &Path,
        cancel: &ToolCancelHandle,
        on_progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(), ToolError> {
        let parsed_url = parse_validated_download_url(url)?;
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        let parent = dest_part_file.parent().ok_or_else(|| {
            ToolError::InvalidConfig("Caminho de arquivo .part sem diretório pai.".to_owned())
        })?;
        ensure_safe_dir(parent).map_err(ToolError::Io)?;
        ensure_not_link(dest_part_file, "arquivo .part").map_err(ToolError::Io)?;

        let pid = std::process::id();
        let seq = SIDECAR_SEQ.fetch_add(1, Ordering::Relaxed);
        let headers_path = sidecar_path(dest_part_file, &format!(".{pid}-{seq}.headers"));
        let stderr_path = sidecar_path(dest_part_file, &format!(".{pid}-{seq}.stderr"));
        ensure_not_link(&headers_path, "arquivo temporário de headers").map_err(ToolError::Io)?;
        ensure_not_link(&stderr_path, "arquivo temporário de stderr").map_err(ToolError::Io)?;
        let _ = fs::remove_file(dest_part_file);

        let mut temp_guard = DownloadTempGuard {
            part_file: dest_part_file.to_path_buf(),
            headers_file: headers_path.clone(),
            stderr_file: stderr_path.clone(),
            keep_part: false,
        };

        let headers_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&headers_path)
            .map_err(|err| {
                ToolError::Io(format!(
                    "Não foi possível criar arquivo de headers de download {}: {err}.",
                    headers_path.display()
                ))
            })?;
        drop(headers_file);

        let stderr_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stderr_path)
            .map_err(|err| {
                ToolError::Io(format!(
                    "Não foi possível criar arquivo de log de download {}: {err}.",
                    stderr_path.display()
                ))
            })?;

        let proto_spec = if parsed_url.is_loopback_http {
            "=http,https"
        } else {
            "=https"
        };
        let max_filesize_arg = MAX_DOWNLOAD_BYTES.to_string();

        let mut cmd = Command::new(resolve_curl_binary());
        configure_child_command(&mut cmd);
        cmd.arg("-q").args([
            "--fail",
            "-L",
            "-sS",
            "-g",
            "--proto",
            proto_spec,
            "--proto-redir",
            proto_spec,
            "--max-redirs",
            "5",
            "--connect-timeout",
            "30",
            "--max-time",
            "900",
            "--speed-limit",
            "1024",
            "--speed-time",
            "60",
            "--max-filesize",
            &max_filesize_arg,
        ]);
        if parsed_url.is_loopback_http {
            cmd.args(["--noproxy", "127.0.0.1,localhost,::1"]);
        }
        cmd.arg("-D")
            .arg(&headers_path)
            .arg("-o")
            .arg(dest_part_file)
            .arg("--")
            .arg(parsed_url.trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_file));

        let child = cmd.spawn().map_err(|err| {
            ToolError::DownloadFailed(format!(
                "Não foi possível iniciar o curl para baixar a ferramenta ({}): {err}.",
                parsed_url.trimmed
            ))
        })?;
        let mut managed = ManagedCurlChild::new(child);

        let mut cached_total_bytes: Option<u64> = None;
        let mut last_reported: Option<(u64, Option<u64>)> = None;
        let status = loop {
            if cancel.is_cancelled() {
                managed.terminate_and_wait();
                return Err(ToolError::Cancelled);
            }

            let downloaded_bytes = regular_file_len(dest_part_file).unwrap_or(0);
            if downloaded_bytes > MAX_DOWNLOAD_BYTES {
                managed.terminate_and_wait();
                return Err(ToolError::DownloadFailed(format!(
                    "Download excedeu o limite máximo permitido ({MAX_DOWNLOAD_BYTES} bytes) para {}.",
                    parsed_url.trimmed
                )));
            }

            if cached_total_bytes.is_none() {
                cached_total_bytes = read_file_lossy_capped(&headers_path, MAX_HEADERS_READ_BYTES)
                    .ok()
                    .and_then(|raw| parse_last_content_length(&raw));
            }

            let progress_key = (downloaded_bytes, cached_total_bytes);
            if last_reported != Some(progress_key) {
                last_reported = Some(progress_key);
                on_progress(DownloadProgress {
                    downloaded_bytes,
                    total_bytes: cached_total_bytes,
                });
            }

            match managed.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(Duration::from_millis(80)),
                Err(err) => {
                    managed.terminate_and_wait();
                    return Err(ToolError::DownloadFailed(format!(
                        "Falha ao acompanhar processo curl: {err}."
                    )));
                }
            }
        };

        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        if !status.success() {
            let stderr_text =
                read_file_lossy_capped(&stderr_path, MAX_STDERR_READ_BYTES).unwrap_or_default();
            let detail = stderr_text.trim();
            let msg = if detail.is_empty() {
                format!(
                    "Download falhou para {} (curl encerrou com código {:?}).",
                    parsed_url.trimmed,
                    status.code()
                )
            } else {
                format!("Download falhou para {}: {detail}", parsed_url.trimmed)
            };
            return Err(ToolError::DownloadFailed(msg));
        }

        let final_bytes = match regular_file_len(dest_part_file) {
            Some(len) if len > 0 && len <= MAX_DOWNLOAD_BYTES => len,
            Some(0) | None => {
                return Err(ToolError::DownloadFailed(format!(
                    "Download concluído sem conteúdo válido em {} para {}.",
                    dest_part_file.display(),
                    parsed_url.trimmed
                )));
            }
            Some(_) => {
                return Err(ToolError::DownloadFailed(format!(
                    "Download excedeu o limite máximo permitido ({MAX_DOWNLOAD_BYTES} bytes) para {}.",
                    parsed_url.trimmed
                )));
            }
        };

        let final_total = cached_total_bytes
            .or_else(|| {
                read_file_lossy_capped(&headers_path, MAX_HEADERS_READ_BYTES)
                    .ok()
                    .and_then(|raw| parse_last_content_length(&raw))
            })
            .or(Some(final_bytes));
        temp_guard.keep_part = true;
        drop(temp_guard);

        if last_reported != Some((final_bytes, final_total)) {
            on_progress(DownloadProgress {
                downloaded_bytes: final_bytes,
                total_bytes: final_total,
            });
        }
        Ok(())
    }
}

struct ValidatedDownloadUrl<'a> {
    trimmed: &'a str,
    is_loopback_http: bool,
}

pub(super) fn validate_download_url(url: &str) -> Result<(), ToolError> {
    parse_validated_download_url(url).map(|_| ())
}

fn parse_validated_download_url(url: &str) -> Result<ValidatedDownloadUrl<'_>, ToolError> {
    if url.chars().any(char::is_control) {
        return Err(ToolError::InvalidConfig(
            "URL de download contém caracteres de controle inválidos.".to_owned(),
        ));
    }
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(ToolError::InvalidConfig(
            "URL de download vazia ou contendo espaços em branco internos.".to_owned(),
        ));
    }

    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(ToolError::InvalidConfig(format!(
            "URL de download sem esquema válido: '{trimmed}'."
        )));
    };
    let is_https = scheme.eq_ignore_ascii_case("https");
    let is_http = scheme.eq_ignore_ascii_case("http");
    if !is_https && !is_http {
        return Err(ToolError::InvalidConfig(format!(
            "URL de download deve usar https:// (ou http:// apenas em loopback): '{trimmed}'."
        )));
    }

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(ToolError::InvalidConfig(format!(
            "URL de download sem host válido ou com credenciais embutidas: '{trimmed}'."
        )));
    }
    let host = extract_authority_host(authority).ok_or_else(|| {
        ToolError::InvalidConfig(format!(
            "Host ou porta inválidos na URL de download: '{trimmed}'."
        ))
    })?;

    let is_loopback =
        host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]";
    if is_http && !is_loopback {
        return Err(ToolError::InvalidConfig(format!(
            "URL http:// externa rejeitada por segurança (use https://): '{trimmed}'."
        )));
    }

    Ok(ValidatedDownloadUrl {
        trimmed,
        is_loopback_http: is_http,
    })
}

fn extract_authority_host(authority: &str) -> Option<&str> {
    if authority.starts_with('[') {
        let end = authority.find(']')?;
        let host = &authority[..=end];
        if host.len() <= 2 {
            return None;
        }
        let after = &authority[end + 1..];
        if !after.is_empty() {
            let port = after.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            port.parse::<u16>().ok()?;
        }
        return Some(host);
    }

    let host = if let Some((h, port)) = authority.rsplit_once(':') {
        if h.contains(':') || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        port.parse::<u16>().ok()?;
        h
    } else {
        authority
    };
    if host.is_empty() {
        return None;
    }
    Some(host)
}

/// Extrai o `Content-Length` do último bloco de headers HTTP com status 200 ou 206 emitido por `curl -D`.
pub(super) fn parse_last_content_length(headers_raw: &str) -> Option<u64> {
    let mut last_block_start: Option<usize> = None;
    let mut offset = 0usize;
    for segment in headers_raw.split_inclusive('\n') {
        let trimmed = segment.trim();
        if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("HTTP/") {
            last_block_start = Some(offset);
        }
        offset += segment.len();
    }

    let final_block = &headers_raw[last_block_start?..];
    let mut lines = final_block.lines();
    let status_line = lines.next()?.trim();
    if !is_acceptable_content_status_line(status_line) {
        return None;
    }

    let mut found: Option<u64> = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
            && let Ok(parsed) = value.trim().parse::<u64>()
        {
            found = Some(parsed);
        }
    }
    found
}

fn is_acceptable_content_status_line(status_line: &str) -> bool {
    let mut parts = status_line.split_whitespace();
    let Some(proto) = parts.next() else {
        return false;
    };
    if proto.len() < 5 || !proto[..5].eq_ignore_ascii_case("HTTP/") {
        return false;
    }
    let Some(code_str) = parts.next() else {
        return false;
    };
    let Ok(code) = code_str.parse::<u16>() else {
        return false;
    };
    if code != 200 && code != 206 {
        return false;
    }
    let reason: String = parts.collect::<Vec<_>>().join(" ");
    !reason
        .to_ascii_lowercase()
        .contains("connection established")
}

fn regular_file_len(path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if is_link_or_reparse(&meta) || !meta.is_file() {
        return None;
    }
    Some(meta.len())
}

fn read_file_lossy_capped(path: &Path, max_bytes: usize) -> io::Result<String> {
    let file = File::open(path)?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut raw = base.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

fn resolve_curl_binary() -> PathBuf {
    #[cfg(windows)]
    {
        let roots = [
            std::env::var_os("SystemRoot").map(PathBuf::from),
            Some(PathBuf::from(r"C:\Windows")),
        ];
        for root in roots.into_iter().flatten() {
            let candidate = root.join("System32").join("curl.exe");
            if let Ok(meta) = fs::symlink_metadata(&candidate)
                && meta.is_file()
                && !is_link_or_reparse(&meta)
            {
                return candidate;
            }
        }
        PathBuf::from("curl.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("curl")
    }
}
