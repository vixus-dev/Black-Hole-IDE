//! Armazenamento em memória de diagnósticos LSP publicados pelo Eclipse JDT LS.
//!
//! Mantém fronteira de domínio sem dependência de `egui`/`eframe`.

use crate::documents::{Document, normalized_path_key};
use crate::lsp::{Diagnostic, DiagnosticCode, DiagnosticSeverity, file_uri_to_path};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Item achatado e ordenado de diagnóstico LSP para exibição na aba Problemas.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(in crate::app) struct ProblemDiagnosticItem {
    pub uri: String,
    pub path: Option<PathBuf>,
    pub display_name: String,
    pub line: usize,
    pub col: usize,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
}

#[derive(Clone, Debug)]
struct UriDiagnosticEntry {
    uri: String,
    path: Option<PathBuf>,
    diagnostics: Vec<Diagnostic>,
}

/// Repositório reativo de diagnósticos LSP indexado por URI/caminho normalizado.
#[derive(Default)]
pub(crate) struct DiagnosticsStore {
    entries: HashMap<String, UriDiagnosticEntry>,
    latest_versions: HashMap<String, i32>,
    revision: u64,
}

impl DiagnosticsStore {
    pub(in crate::app) fn new() -> Self {
        Self::default()
    }

    #[allow(dead_code)]
    pub(in crate::app) fn revision(&self) -> u64 {
        self.revision
    }

    #[allow(dead_code)]
    pub(in crate::app) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Substitui atomicamente os diagnósticos de uma URI, ignorando versões estritamente anteriores.
    pub(in crate::app) fn apply_published(
        &mut self,
        uri: String,
        path: Option<PathBuf>,
        version: Option<i32>,
        diagnostics: Vec<Diagnostic>,
    ) -> bool {
        let (key, resolved_path) = key_from_uri_and_path(&uri, path.as_deref());
        if let Some(incoming_version) = version {
            if let Some(&latest) = self.latest_versions.get(&key)
                && incoming_version < latest
            {
                return false;
            }
            self.latest_versions.insert(key.clone(), incoming_version);
        }

        if diagnostics.is_empty() {
            if self.entries.remove(&key).is_some() {
                self.revision = self.revision.wrapping_add(1);
            }
            return true;
        }

        self.entries.insert(
            key,
            UriDiagnosticEntry {
                uri,
                path: resolved_path,
                diagnostics,
            },
        );
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Retorna os diagnósticos ativos para o documento aberto (matching por caminho normalizado).
    #[allow(dead_code)]
    pub(in crate::app) fn diagnostics_for_document(&self, doc: &Document) -> &[Diagnostic] {
        if !doc.is_text() {
            return &[];
        }
        let Some(path) = doc.path.as_deref() else {
            return &[];
        };
        self.diagnostics_for_path(path)
    }

    #[allow(dead_code)]
    pub(in crate::app) fn diagnostics_for_path(&self, path: &Path) -> &[Diagnostic] {
        self.entries
            .get(&key_from_path(path))
            .map(|entry| entry.diagnostics.as_slice())
            .unwrap_or(&[])
    }

    #[allow(dead_code)]
    pub(in crate::app) fn diagnostics_for_uri(&self, uri: &str) -> &[Diagnostic] {
        self.entries
            .get(&key_from_uri(uri))
            .map(|entry| entry.diagnostics.as_slice())
            .unwrap_or(&[])
    }

    /// Lista ordenada e achatada de diagnósticos (1-based line/col) para a aba Problemas.
    #[allow(dead_code)]
    pub(in crate::app) fn problem_items(&self) -> Vec<ProblemDiagnosticItem> {
        let mut items = Vec::new();
        for entry in self.entries.values() {
            let display_name = entry
                .path
                .as_deref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| fallback_uri_display_name(&entry.uri));

            for diag in &entry.diagnostics {
                let code = diag.code.as_ref().map(|c| match c {
                    DiagnosticCode::Int(n) => n.to_string(),
                    DiagnosticCode::Str(s) => s.clone(),
                });
                items.push(ProblemDiagnosticItem {
                    uri: entry.uri.clone(),
                    path: entry.path.clone(),
                    display_name: display_name.clone(),
                    line: diag.range.start.line as usize + 1,
                    col: diag.range.start.character as usize + 1,
                    severity: diag.severity_kind(),
                    message: diag.message.clone(),
                    source: diag.source.clone(),
                    code,
                });
            }
        }

        items.sort_by(|a, b| {
            severity_rank(a.severity)
                .cmp(&severity_rank(b.severity))
                .then_with(|| {
                    a.display_name
                        .to_ascii_lowercase()
                        .cmp(&b.display_name.to_ascii_lowercase())
                })
                .then_with(|| a.uri.cmp(&b.uri))
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.col.cmp(&b.col))
                .then_with(|| a.message.cmp(&b.message))
        });
        items
    }

    /// Contagem agregada `(errors, warnings, infos)` onde `Hint` é contabilizado em `infos`.
    #[allow(dead_code)]
    pub(in crate::app) fn counts(&self) -> (usize, usize, usize) {
        let mut errors = 0usize;
        let mut warnings = 0usize;
        let mut infos = 0usize;
        for entry in self.entries.values() {
            for diag in &entry.diagnostics {
                match diag.severity_kind() {
                    DiagnosticSeverity::Error => errors += 1,
                    DiagnosticSeverity::Warning => warnings += 1,
                    DiagnosticSeverity::Information | DiagnosticSeverity::Hint => infos += 1,
                }
            }
        }
        (errors, warnings, infos)
    }

    pub(in crate::app) fn clear_all(&mut self) {
        if !self.entries.is_empty() || !self.latest_versions.is_empty() {
            self.entries.clear();
            self.latest_versions.clear();
            self.revision = self.revision.wrapping_add(1);
        }
    }

    #[allow(dead_code)]
    pub(in crate::app) fn remove_uri(&mut self, uri: &str) -> bool {
        let key = key_from_uri(uri);
        self.remove_by_key(&key)
    }

    #[allow(dead_code)]
    pub(in crate::app) fn remove_path(&mut self, path: &Path) -> bool {
        let key = key_from_path(path);
        self.remove_by_key(&key)
    }

    fn remove_by_key(&mut self, key: &str) -> bool {
        let removed_entry = self.entries.remove(key).is_some();
        let removed_ver = self.latest_versions.remove(key).is_some();
        if removed_entry {
            self.revision = self.revision.wrapping_add(1);
        }
        removed_entry || removed_ver
    }
}

fn severity_rank(severity: DiagnosticSeverity) -> u8 {
    match severity {
        DiagnosticSeverity::Error => 0,
        DiagnosticSeverity::Warning => 1,
        DiagnosticSeverity::Information => 2,
        DiagnosticSeverity::Hint => 3,
    }
}

fn key_from_path(path: &Path) -> String {
    format!("path:{}", normalized_path_key(path))
}

fn key_from_uri(uri: &str) -> String {
    if let Some(path) = file_uri_to_path(uri) {
        return key_from_path(&path);
    }
    let trimmed = uri.trim();
    if cfg!(windows) {
        format!("uri:{}", trimmed.to_ascii_lowercase())
    } else {
        format!("uri:{trimmed}")
    }
}

fn key_from_uri_and_path(uri: &str, path: Option<&Path>) -> (String, Option<PathBuf>) {
    if let Some(p) = path {
        return (key_from_path(p), Some(p.to_path_buf()));
    }
    if let Some(resolved) = file_uri_to_path(uri) {
        return (key_from_path(&resolved), Some(resolved));
    }
    (key_from_uri(uri), None)
}

fn fallback_uri_display_name(uri: &str) -> String {
    let clean = uri.split(['?', '#']).next().unwrap_or(uri);
    clean
        .rsplit('/')
        .find(|seg| !seg.is_empty())
        .unwrap_or(clean)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::{LspPosition, LspRange, path_to_file_uri};

    fn make_diag(
        line: u32,
        col: u32,
        severity: Option<u32>,
        msg: &str,
        code: Option<DiagnosticCode>,
        source: Option<&str>,
    ) -> Diagnostic {
        Diagnostic {
            range: LspRange {
                start: LspPosition {
                    line,
                    character: col,
                },
                end: LspPosition {
                    line,
                    character: col + 3,
                },
            },
            severity,
            code,
            code_description: None,
            source: source.map(str::to_owned),
            message: msg.to_owned(),
            tags: None,
            related_information: None,
            data: None,
        }
    }

    fn temp_java_path(name: &str) -> PathBuf {
        std::env::temp_dir().join("bh-diag-tests").join(name)
    }

    #[test]
    fn publish_replaces_atomically_and_empty_clears() {
        let mut store = DiagnosticsStore::new();
        let path = temp_java_path("Main.java");
        let uri = path_to_file_uri(&path).unwrap();

        assert!(store.apply_published(
            uri.clone(),
            Some(path.clone()),
            Some(1),
            vec![make_diag(
                0,
                4,
                Some(1),
                "cannot find symbol",
                None,
                Some("Java")
            )],
        ));
        assert_eq!(store.diagnostics_for_uri(&uri).len(), 1);
        assert_eq!(store.counts(), (1, 0, 0));

        // Nova publicação substitui atomicamente os diagnósticos anteriores.
        assert!(store.apply_published(
            uri.clone(),
            Some(path.clone()),
            Some(2),
            vec![make_diag(
                2,
                0,
                Some(2),
                "unused import",
                None,
                Some("Java")
            )],
        ));
        assert_eq!(store.diagnostics_for_uri(&uri).len(), 1);
        assert_eq!(store.diagnostics_for_uri(&uri)[0].message, "unused import");
        assert_eq!(store.counts(), (0, 1, 0));

        // Vetor vazio limpa os diagnósticos da URI.
        assert!(store.apply_published(uri.clone(), Some(path), Some(3), Vec::new()));
        assert!(store.diagnostics_for_uri(&uri).is_empty());
        assert!(store.is_empty());
        assert_eq!(store.counts(), (0, 0, 0));
    }

    #[test]
    fn ignores_strictly_older_versions_even_after_clear() {
        let mut store = DiagnosticsStore::new();
        let path = temp_java_path("Stale.java");
        let uri = path_to_file_uri(&path).unwrap();

        assert!(store.apply_published(
            uri.clone(),
            Some(path.clone()),
            Some(5),
            vec![make_diag(1, 2, Some(1), "v5 error", None, None)],
        ));
        // Versão 4 estritamente menor que 5 deve ser ignorada.
        assert!(!store.apply_published(
            uri.clone(),
            Some(path.clone()),
            Some(4),
            vec![make_diag(1, 2, Some(1), "v4 stale", None, None)],
        ));
        assert_eq!(store.diagnostics_for_uri(&uri)[0].message, "v5 error");

        // Versão 6 vazia limpa; versão 5 atrasada depois disso ainda deve ser ignorada.
        assert!(store.apply_published(uri.clone(), Some(path.clone()), Some(6), Vec::new()));
        assert!(!store.apply_published(
            uri.clone(),
            Some(path),
            Some(5),
            vec![make_diag(1, 2, Some(1), "v5 resurrected", None, None)],
        ));
        assert!(store.diagnostics_for_uri(&uri).is_empty());
    }

    #[test]
    fn document_lookup_matches_normalized_path_and_uri_variants() {
        let mut store = DiagnosticsStore::new();
        let path = temp_java_path("App.java");
        let uri = path_to_file_uri(&path).unwrap();
        let mut doc = Document::sample(1, "App.java", "class App {}");
        doc.path = Some(path.clone());

        assert!(store.apply_published(
            uri,
            None,
            Some(1),
            vec![make_diag(0, 0, Some(1), "syntax error", None, None)],
        ));
        assert_eq!(store.diagnostics_for_document(&doc).len(), 1);

        let sample = Document::sample(2, "Scratch.java", "class Scratch {}");
        assert!(store.diagnostics_for_document(&sample).is_empty());
    }

    #[test]
    fn problem_items_are_1_based_ordered_and_counted_and_removable() {
        let mut store = DiagnosticsStore::new();
        let path_a = temp_java_path("Beta.java");
        let path_b = temp_java_path("Alpha.java");
        let uri_a = path_to_file_uri(&path_a).unwrap();
        let uri_b = path_to_file_uri(&path_b).unwrap();

        store.apply_published(
            uri_a.clone(),
            Some(path_a.clone()),
            Some(1),
            vec![
                make_diag(
                    4,
                    7,
                    Some(2),
                    "warn in beta",
                    Some(DiagnosticCode::Int(42)),
                    Some("JDT"),
                ),
                make_diag(
                    9,
                    1,
                    Some(3),
                    "info in beta",
                    Some(DiagnosticCode::Str("I01".into())),
                    None,
                ),
            ],
        );
        store.apply_published(
            uri_b.clone(),
            Some(path_b),
            Some(1),
            vec![
                make_diag(0, 0, Some(1), "error in alpha", None, Some("Java")),
                make_diag(2, 3, Some(4), "hint in alpha", None, None),
            ],
        );

        assert_eq!(store.counts(), (1, 1, 2));
        let items = store.problem_items();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].severity, DiagnosticSeverity::Error);
        assert_eq!(items[0].display_name, "Alpha.java");
        assert_eq!((items[0].line, items[0].col), (1, 1));
        assert_eq!(items[1].severity, DiagnosticSeverity::Warning);
        assert_eq!((items[1].line, items[1].col), (5, 8));
        assert_eq!(items[1].code.as_deref(), Some("42"));
        assert_eq!(items[2].severity, DiagnosticSeverity::Information);
        assert_eq!(items[2].code.as_deref(), Some("I01"));
        assert_eq!(items[3].severity, DiagnosticSeverity::Hint);

        assert!(store.remove_path(&path_a));
        assert_eq!(store.counts(), (1, 0, 1));
        assert!(store.remove_uri(&uri_b));
        assert!(store.is_empty());

        store.apply_published(
            uri_a,
            Some(path_a),
            Some(1),
            vec![make_diag(0, 0, Some(1), "again", None, None)],
        );
        store.clear_all();
        assert!(store.is_empty());
        assert_eq!(store.counts(), (0, 0, 0));
    }
}
