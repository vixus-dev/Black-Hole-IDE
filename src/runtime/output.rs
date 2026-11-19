use super::types::{MAX_OUTPUT_BYTES, MAX_OUTPUT_LINES, StreamKind, TerminalEntry};
use std::collections::VecDeque;

#[derive(Clone, Debug, Default)]
pub struct InstanceOutputBuffer {
    completed: VecDeque<TerminalEntry>,
    partial_stdout: String,
    partial_stderr: String,
    total_bytes: usize,
    truncated: bool,
    revision: u64,
}

impl InstanceOutputBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn clear(&mut self) {
        self.completed.clear();
        self.partial_stdout.clear();
        self.partial_stderr.clear();
        self.total_bytes = 0;
        self.truncated = false;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn push_line(&mut self, stream: StreamKind, line: impl Into<String>) {
        let text = line.into().trim_end_matches(['\r', '\n']).to_owned();
        self.push_completed_entry(TerminalEntry {
            stream,
            text,
            complete_line: true,
        });
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn push_chunk(&mut self, stream: StreamKind, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        match stream {
            StreamKind::Stdout | StreamKind::Stderr => {
                let mut remaining = chunk;
                while let Some(newline_pos) = remaining.find('\n') {
                    let segment = &remaining[..newline_pos];
                    let completed_line = {
                        let partial = self.partial_mut(stream);
                        partial.push_str(segment);
                        if partial.ends_with('\r') {
                            partial.pop();
                        }
                        std::mem::take(partial)
                    };
                    self.push_completed_entry(TerminalEntry {
                        stream,
                        text: completed_line,
                        complete_line: true,
                    });
                    remaining = &remaining[newline_pos + 1..];
                }
                if !remaining.is_empty() {
                    let partial = self.partial_mut(stream);
                    partial.push_str(remaining);
                    if partial.len() > MAX_OUTPUT_BYTES / 4 {
                        let text = std::mem::take(partial);
                        self.push_completed_entry(TerminalEntry {
                            stream,
                            text,
                            complete_line: false,
                        });
                    }
                }
            }
            StreamKind::StdinEcho | StreamKind::System => {
                if !self.partial_stdout.is_empty() {
                    let text = std::mem::take(&mut self.partial_stdout);
                    self.push_completed_entry(TerminalEntry {
                        stream,
                        text,
                        complete_line: false,
                    });
                }
                self.push_line(stream, chunk);
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn row_count(&self) -> usize {
        self.completed.len()
            + usize::from(!self.partial_stdout.is_empty())
            + usize::from(!self.partial_stderr.is_empty())
    }

    pub fn row_at(&self, index: usize) -> Option<(StreamKind, &str, bool)> {
        if index < self.completed.len() {
            let entry = &self.completed[index];
            return Some((entry.stream, entry.text.as_str(), entry.complete_line));
        }
        let mut idx = index - self.completed.len();
        if !self.partial_stdout.is_empty() {
            if idx == 0 {
                return Some((StreamKind::Stdout, self.partial_stdout.as_str(), false));
            }
            idx -= 1;
        }
        if !self.partial_stderr.is_empty() && idx == 0 {
            return Some((StreamKind::Stderr, self.partial_stderr.as_str(), false));
        }
        None
    }

    pub fn has_stream(&self, stream: StreamKind) -> bool {
        let has_partial = match stream {
            StreamKind::Stdout => !self.partial_stdout.is_empty(),
            StreamKind::Stderr => !self.partial_stderr.is_empty(),
            _ => false,
        };
        has_partial || self.completed.iter().any(|entry| entry.stream == stream)
    }

    pub fn entries(&self) -> Vec<TerminalEntry> {
        let mut out: Vec<TerminalEntry> = self.completed.iter().cloned().collect();
        if !self.partial_stdout.is_empty() {
            out.push(TerminalEntry {
                stream: StreamKind::Stdout,
                text: self.partial_stdout.clone(),
                complete_line: false,
            });
        }
        if !self.partial_stderr.is_empty() {
            out.push(TerminalEntry {
                stream: StreamKind::Stderr,
                text: self.partial_stderr.clone(),
                complete_line: false,
            });
        }
        out
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn combined_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.completed {
            out.push_str(&entry.text);
            if entry.complete_line {
                out.push('\n');
            }
        }
        if !self.partial_stdout.is_empty() {
            out.push_str(&self.partial_stdout);
        }
        if !self.partial_stderr.is_empty() {
            out.push_str(&self.partial_stderr);
        }
        out
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    pub fn is_empty(&self) -> bool {
        self.completed.is_empty()
            && self.partial_stdout.is_empty()
            && self.partial_stderr.is_empty()
    }

    fn partial_mut(&mut self, stream: StreamKind) -> &mut String {
        match stream {
            StreamKind::Stderr => &mut self.partial_stderr,
            _ => &mut self.partial_stdout,
        }
    }

    fn push_completed_entry(&mut self, entry: TerminalEntry) {
        self.total_bytes += entry.text.len();
        self.completed.push_back(entry);
        while self.completed.len() > MAX_OUTPUT_LINES || self.total_bytes > MAX_OUTPUT_BYTES {
            if let Some(removed) = self.completed.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.text.len());
                self.truncated = true;
            } else {
                break;
            }
        }
    }
}

pub(super) fn decode_utf8_prefix(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(valid) => {
                out.push_str(valid);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid_len = error.valid_up_to();
                if valid_len > 0 {
                    if let Ok(valid_prefix) = std::str::from_utf8(&pending[..valid_len]) {
                        out.push_str(valid_prefix);
                    }
                    pending.drain(..valid_len);
                }
                if let Some(invalid_len) = error.error_len() {
                    out.push('\u{FFFD}');
                    pending.drain(..invalid_len);
                } else {
                    // Incomplete multi-byte UTF-8 sequence at the end of the chunk (1..=3 bytes).
                    break;
                }
            }
        }
    }
    out
}
