#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TokKind {
    Ident(String),
    Number,
    StringLit,
    CharLit,
    Punct(char),
}

#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) kind: TokKind,
    pub(super) start: usize,
}

impl Token {
    pub(super) fn is_ident(&self, expected: &str) -> bool {
        matches!(&self.kind, TokKind::Ident(name) if name == expected)
    }

    pub(super) fn as_ident(&self) -> Option<&str> {
        match &self.kind {
            TokKind::Ident(name) => Some(name.as_str()),
            _ => None,
        }
    }
}

pub(super) struct Lexed {
    pub(super) tokens: Vec<Token>,
    pub(super) ended_in_comment_or_string: bool,
}

pub(super) fn tokenize_java(input: &str) -> Lexed {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut idx = 0usize;
    let mut ended_in_comment_or_string = false;

    while idx < bytes.len() {
        let b = bytes[idx];
        if b.is_ascii_whitespace() {
            idx += 1;
            continue;
        }
        if b == b'/' && idx + 1 < bytes.len() {
            if bytes[idx + 1] == b'/' {
                idx += 2;
                while idx < bytes.len() && bytes[idx] != b'\n' {
                    idx += 1;
                }
                if idx >= bytes.len() {
                    ended_in_comment_or_string = true;
                }
                continue;
            }
            if bytes[idx + 1] == b'*' {
                idx += 2;
                let mut closed = false;
                while idx + 1 < bytes.len() {
                    if bytes[idx] == b'*' && bytes[idx + 1] == b'/' {
                        idx += 2;
                        closed = true;
                        break;
                    }
                    idx += 1;
                }
                if !closed {
                    ended_in_comment_or_string = true;
                    break;
                }
                continue;
            }
        }
        if b == b'"' {
            let start = idx;
            if idx + 2 < bytes.len() && bytes[idx + 1] == b'"' && bytes[idx + 2] == b'"' {
                idx += 3;
                let mut closed = false;
                while idx + 2 < bytes.len() {
                    if bytes[idx] == b'"'
                        && bytes[idx + 1] == b'"'
                        && bytes[idx + 2] == b'"'
                        && !is_escaped_at(bytes, idx)
                    {
                        idx += 3;
                        closed = true;
                        break;
                    }
                    idx += 1;
                }
                if !closed {
                    ended_in_comment_or_string = true;
                    break;
                }
            } else {
                idx += 1;
                let mut closed = false;
                while idx < bytes.len() {
                    if bytes[idx] == b'\\' {
                        idx = (idx + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[idx] == b'"' {
                        idx += 1;
                        closed = true;
                        break;
                    }
                    if bytes[idx] == b'\n' {
                        break;
                    }
                    idx += 1;
                }
                if !closed {
                    ended_in_comment_or_string = true;
                    break;
                }
            }
            tokens.push(Token {
                kind: TokKind::StringLit,
                start,
            });
            continue;
        }
        if b == b'\'' {
            let start = idx;
            idx += 1;
            let mut closed = false;
            while idx < bytes.len() {
                if bytes[idx] == b'\\' {
                    idx = (idx + 2).min(bytes.len());
                    continue;
                }
                if bytes[idx] == b'\'' {
                    idx += 1;
                    closed = true;
                    break;
                }
                if bytes[idx] == b'\n' {
                    break;
                }
                idx += 1;
            }
            if !closed {
                ended_in_comment_or_string = true;
                break;
            }
            tokens.push(Token {
                kind: TokKind::CharLit,
                start,
            });
            continue;
        }
        if b.is_ascii_digit() {
            let start = idx;
            idx += 1;
            while idx < bytes.len()
                && (bytes[idx].is_ascii_alphanumeric() || matches!(bytes[idx], b'_' | b'.'))
            {
                idx += 1;
            }
            tokens.push(Token {
                kind: TokKind::Number,
                start,
            });
            continue;
        }
        if is_ident_start(input, idx) {
            let start = idx;
            idx += next_ident_len(&input[idx..]);
            tokens.push(Token {
                kind: TokKind::Ident(input[start..idx].to_owned()),
                start,
            });
            continue;
        }
        let ch = input[idx..].chars().next().unwrap_or(' ');
        tokens.push(Token {
            kind: TokKind::Punct(ch),
            start: idx,
        });
        idx += ch.len_utf8();
    }

    Lexed {
        tokens,
        ended_in_comment_or_string,
    }
}

pub(super) fn is_escaped_at(bytes: &[u8], idx: usize) -> bool {
    let mut backslashes = 0usize;
    let mut pos = idx;
    while pos > 0 && bytes[pos - 1] == b'\\' {
        backslashes += 1;
        pos -= 1;
    }
    backslashes % 2 == 1
}

pub(super) fn floor_char_boundary(text: &str, idx: usize) -> usize {
    let mut pos = idx.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn is_ident_start(input: &str, idx: usize) -> bool {
    input[idx..]
        .chars()
        .next()
        .is_some_and(|ch| ch == '_' || ch == '$' || ch.is_alphabetic())
}

fn next_ident_len(slice: &str) -> usize {
    let mut len = 0usize;
    for ch in slice.chars() {
        if ch == '_' || ch == '$' || ch.is_alphanumeric() {
            len += ch.len_utf8();
        } else {
            break;
        }
    }
    len
}
