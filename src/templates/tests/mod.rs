mod builtins_and_store;
mod parser_expansion;
mod scope_and_postfix;

use super::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct TempStoreDir {
    pub(super) path: PathBuf,
}

impl TempStoreDir {
    pub(super) fn new(label: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "black-hole-templates-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir for template tests");
        Self { path }
    }
}

impl Drop for TempStoreDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(super) fn expand_with_marker(
    template: &CodeTemplate,
    source_with_caret: &str,
    postfix_expr: Option<&str>,
) -> TemplateExpansion {
    let cursor_byte = source_with_caret
        .find('|')
        .expect("test source must contain '|' caret marker");
    let source = format!(
        "{}{}",
        &source_with_caret[..cursor_byte],
        &source_with_caret[cursor_byte + 1..]
    );
    let base_indent = line_base_indent(&source, cursor_byte);
    expand_template(
        template,
        TemplateExpandContext {
            source: &source,
            cursor_byte,
            base_indent,
            postfix_expr,
            line_ending: None,
        },
    )
    .expect("template expansion should succeed")
}
