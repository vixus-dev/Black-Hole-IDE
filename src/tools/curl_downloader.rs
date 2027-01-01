use super::types::{
    DownloadProgress, ToolCancelHandle, ToolDownloader, ToolError, ensure_not_link, ensure_safe_dir,
};
use crate::runtime::configure_child_command;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

/// Downloader de produção baseado no binário `curl` do sistema operacional.
#[derive(Clone, Debug, Default)]
pub struct SystemCurlDownloader;

impl SystemCurlDownloader {
    pub fn new() -> Self {
        Self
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
        validate_download_url(url)?;
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        let parent = dest_part_file.parent().ok_or_else(|| {
            ToolError::InvalidConfig("Caminho de arquivo .part sem diretório pai.".to_owned())
        })?;
        ensure_safe_dir(parent).map_err(ToolError::Io)?;
        ensure_not_link(dest_part_file, "arquivo .part").map_err(ToolError::Io)?;

        let headers_path = dest_part_file.with_extension("headers");
        let stderr_path = dest_part_file.with_extension("stderr");
        ensure_not_link(&headers_path, "arquivo temporário de headers").map_err(ToolError::Io)?;
        ensure_not_link(&stderr_path, "arquivo temporário de stderr").map_err(ToolError::Io)?;
        let _ = fs::remove_file(&headers_path);
        let _ = fs::remove_file(&stderr_path);
        let _ = fs::remove_file(dest_part_file);

        let stderr_file = File::create(&stderr_path).map_err(|err| {
            ToolError::Io(format!(
                "Não foi possível criar arquivo de log de download {}: {err}.",
                stderr_path.display()
            ))
        })?;

        let mut cmd = Command::new(curl_binary_name());
        configure_child_command(&mut cmd);
        cmd.args(["--fail", "-L", "-sS", "--connect-timeout", "30", "-D"])
            .arg(&headers_path)
            .arg("-o")
            .arg(dest_part_file)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_file));

        let mut child = cmd.spawn().map_err(|err| {
            cleanup_temp_files(dest_part_file, &headers_path, &stderr_path);
            ToolError::DownloadFailed(format!(
                "Não foi possível iniciar o curl para baixar a ferramenta ({url}): {err}."
            ))
        })?;

        let mut last_reported: Option<(u64, Option<u64>)> = None;
        let status = loop {
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                cleanup_temp_files(dest_part_file, &headers_path, &stderr_path);
                return Err(ToolError::Cancelled);
            }

            let downloaded_bytes = fs::metadata(dest_part_file).map(|m| m.len()).unwrap_or(0);
            let total_bytes = fs::read_to_string(&headers_path)
                .ok()
                .and_then(|raw| parse_last_content_length(&raw));

            if last_reported != Some((downloaded_bytes, total_bytes)) {
                last_reported = Some((downloaded_bytes, total_bytes));
                on_progress(DownloadProgress {
                    downloaded_bytes,
                    total_bytes,
                });
            }

            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(Duration::from_millis(80)),
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    cleanup_temp_files(dest_part_file, &headers_path, &stderr_path);
                    return Err(ToolError::DownloadFailed(format!(
                        "Falha ao acompanhar processo curl: {err}."
                    )));
                }
            }
        };

        if cancel.is_cancelled() {
            cleanup_temp_files(dest_part_file, &headers_path, &stderr_path);
            return Err(ToolError::Cancelled);
        }

        if !status.success() {
            let stderr_text = fs::read_to_string(&stderr_path).unwrap_or_default();
            cleanup_temp_files(dest_part_file, &headers_path, &stderr_path);
            let detail = stderr_text.trim();
            let msg = if detail.is_empty() {
                format!(
                    "Download falhou para {url} (curl encerrou com código {:?}).",
                    status.code()
                )
            } else {
                format!("Download falhou para {url}: {detail}")
            };
            return Err(ToolError::DownloadFailed(msg));
        }

        let final_bytes = fs::metadata(dest_part_file).map(|m| m.len()).unwrap_or(0);
        let total_bytes = fs::read_to_string(&headers_path)
            .ok()
            .and_then(|raw| parse_last_content_length(&raw))
            .or(Some(final_bytes));
        let _ = fs::remove_file(&headers_path);
        let _ = fs::remove_file(&stderr_path);

        on_progress(DownloadProgress {
            downloaded_bytes: final_bytes,
            total_bytes,
        });
        Ok(())
    }
}

pub(super) fn validate_download_url(url: &str) -> Result<(), ToolError> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.contains('\r')
        || trimmed.contains('\n')
    {
        return Err(ToolError::InvalidConfig(
            "URL de download inválida ou contendo caracteres de controle.".to_owned(),
        ));
    }
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(ToolError::InvalidConfig(format!(
            "URL de download deve usar http:// ou https://: '{trimmed}'."
        )));
    }
    Ok(())
}

/// Extrai o `Content-Length` do último bloco de headers HTTP emitido pelo `curl -D` após redirects.
pub(super) fn parse_last_content_length(headers_raw: &str) -> Option<u64> {
    let mut last_block_start = 0usize;
    let mut offset = 0usize;
    for segment in headers_raw.split_inclusive('\n') {
        let trimmed = segment.trim();
        if trimmed.to_ascii_uppercase().starts_with("HTTP/") {
            last_block_start = offset;
        }
        offset += segment.len();
    }

    let final_block = &headers_raw[last_block_start..];
    let mut found: Option<u64> = None;
    for line in final_block.lines() {
        let trimmed = line.trim();
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
            && let Ok(parsed) = value.trim().parse::<u64>()
        {
            found = Some(parsed);
        }
    }
    found
}

fn cleanup_temp_files(part_file: &Path, headers_file: &Path, stderr_file: &Path) {
    let _ = fs::remove_file(part_file);
    let _ = fs::remove_file(headers_file);
    let _ = fs::remove_file(stderr_file);
}

fn curl_binary_name() -> &'static str {
    if cfg!(windows) { "curl.exe" } else { "curl" }
}
