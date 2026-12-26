use super::super::BlackHoleApp;
use super::super::explorer::tree::{collect_paths, file_icon_for_name};
use super::super::samples::sample_text;
use super::scope::{
    is_code_language_for_symbols, language_for_file_name, normalized_path_key, path_starts_with_ci,
    relative_project_path, sample_relative_path,
};
use super::symbols::extract_symbols_from_source;
use super::types::{
    MAX_INDEXED_CODE_FILES, MAX_SYMBOL_FILE_BYTES, PaletteFileEntry, PaletteFileTarget,
    PaletteIndex, PaletteSymbolEntry, PaletteSymbolKind, SearchScope, SymbolBatch,
};
use crate::{
    documents::{
        Document, FileNode, clean_display_path, format_project_display_path,
        normalized_key_is_same_or_descendant, same_normalized_path,
    },
    runtime::jvm_safe_path,
};
use eframe::egui;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

impl BlackHoleApp {
    pub(super) fn start_palette_index(&mut self, ctx: &egui::Context) {
        let scope = self.resolve_search_scope();
        let (index, mut disk_jobs) = build_palette_index_for_scope(
            &scope,
            &self.editor.documents,
            &self.explorer.projects,
            self.workspace.should_show_sample_demo(),
        );
        self.ui.palette.index = Some(index);
        self.ui.palette.index_rev = self.ui.palette.index_rev.wrapping_add(1);
        self.ui.palette.symbol_rx = None;

        if disk_jobs.is_empty() {
            return;
        }

        // Prioriza arquivos de código em src/ antes de diretórios secundários
        disk_jobs.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.file_index.cmp(&b.file_index))
        });
        disk_jobs.truncate(MAX_INDEXED_CODE_FILES);

        let generation = self.ui.palette.generation;
        let (tx, rx) = mpsc::channel();
        self.ui.palette.symbol_rx = Some(rx);
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            const BATCH_SIZE: usize = 20;
            let mut batch_syms = Vec::new();
            let mut batch_primary = Vec::new();
            let mut processed = 0usize;

            for job in disk_jobs {
                let Some(text) = read_small_code_file(&job.path) else {
                    continue;
                };
                let extracted = extract_symbols_from_source(job.language, &text);
                let mut first_class = None;
                for sym in extracted {
                    if first_class.is_none() && matches!(sym.kind, PaletteSymbolKind::Class(_)) {
                        first_class = Some(sym.line);
                    }
                    batch_syms.push(PaletteSymbolEntry {
                        name: sym.name,
                        display_title: sym.display_title,
                        detail: sym.detail,
                        kind: sym.kind,
                        file_index: job.file_index,
                        line: sym.line,
                    });
                }
                if let Some(line) = first_class {
                    batch_primary.push((job.file_index, line));
                }
                processed += 1;

                if processed.is_multiple_of(BATCH_SIZE)
                    && (!batch_syms.is_empty() || !batch_primary.is_empty())
                {
                    let msg = SymbolBatch {
                        generation,
                        symbols: std::mem::take(&mut batch_syms),
                        primary_class_lines: std::mem::take(&mut batch_primary),
                    };
                    if tx.send(msg).is_err() {
                        return;
                    }
                    repaint_ctx.request_repaint();
                }
            }

            if !batch_syms.is_empty() || !batch_primary.is_empty() {
                let _ = tx.send(SymbolBatch {
                    generation,
                    symbols: batch_syms,
                    primary_class_lines: batch_primary,
                });
                repaint_ctx.request_repaint();
            }
        });
    }
}

pub(super) struct DiskSymbolJob {
    pub(super) file_index: usize,
    pub(super) path: PathBuf,
    pub(super) language: &'static str,
    pub(super) priority: u8,
}

fn is_build_output_rel_path(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    lower.starts_with("bin\\")
        || lower.starts_with("bin/")
        || lower.contains("\\bin\\")
        || lower.contains("/bin/")
        || lower.starts_with("build\\")
        || lower.starts_with("build/")
        || lower.starts_with("out\\")
        || lower.starts_with("out/")
        || lower.starts_with("dist\\")
        || lower.starts_with("dist/")
}

pub(super) fn build_palette_index_for_scope(
    scope: &SearchScope,
    open_docs: &[Document],
    projects: &[FileNode],
    include_sample_demo: bool,
) -> (PaletteIndex, Vec<DiskSymbolJob>) {
    let mut files: Vec<PaletteFileEntry> = Vec::new();
    let mut symbols: Vec<PaletteSymbolEntry> = Vec::new();
    let mut seen_disk_keys: HashSet<String> = HashSet::new();
    let mut disk_jobs: Vec<DiskSymbolJob> = Vec::new();

    let mut push_in_memory_file_and_symbols =
        |entry: PaletteFileEntry, source_text: Option<&str>| {
            let file_index = files.len();
            let mut primary_class_line = None;
            if is_code_language_for_symbols(entry.language)
                && let Some(text) = source_text
            {
                let extracted = extract_symbols_from_source(entry.language, text);
                for sym in extracted {
                    if primary_class_line.is_none()
                        && matches!(sym.kind, PaletteSymbolKind::Class(_))
                    {
                        primary_class_line = Some(sym.line);
                    }
                    symbols.push(PaletteSymbolEntry {
                        name: sym.name,
                        display_title: sym.display_title,
                        detail: sym.detail,
                        kind: sym.kind,
                        file_index,
                        line: sym.line,
                    });
                }
            }
            let mut entry = entry;
            entry.primary_class_line = primary_class_line;
            files.push(entry);
        };

    let multi_project_scope = matches!(scope, SearchScope::Global | SearchScope::Cluster { .. });

    // 1. Documentos abertos que pertencem ao escopo (já estão em memória — 0 I/O)
    for doc in open_docs {
        let include = match (scope, &doc.path) {
            (SearchScope::Global, _) => true,
            (SearchScope::Sample, None) => true,
            (SearchScope::Standalone { doc_id, .. }, _) => doc.id == *doc_id,
            (SearchScope::Project { root, .. }, Some(doc_path)) => {
                path_starts_with_ci(&jvm_safe_path(doc_path), root)
            }
            (SearchScope::Cluster { roots, .. }, Some(doc_path)) => {
                let doc_key = normalized_path_key(doc_path);
                roots.iter().any(|root| {
                    normalized_key_is_same_or_descendant(&normalized_path_key(root), &doc_key)
                })
            }
            _ => false,
        };
        if !include {
            continue;
        }
        let display_path = match (scope, &doc.path) {
            (SearchScope::Project { root, .. }, Some(p)) => relative_project_path(root, p),
            (SearchScope::Global | SearchScope::Cluster { .. }, Some(p)) => {
                format_project_display_path(p, projects)
            }
            (SearchScope::Global, None) => {
                format!("orbit-demo\\{}", sample_relative_path(&doc.name))
            }
            (_, None) => sample_relative_path(&doc.name),
            (_, Some(_)) => doc.name.clone(),
        };
        if let Some(p) = &doc.path {
            seen_disk_keys.insert(normalized_path_key(p));
        }
        let language = doc.language();
        let entry = PaletteFileEntry {
            file_name: doc.name.clone(),
            display_path,
            target: PaletteFileTarget::OpenDoc(doc.id),
            is_open: true,
            is_sample: doc.path.is_none(),
            language,
            icon: file_icon_for_name(&doc.name),
            primary_class_line: None,
        };
        push_in_memory_file_and_symbols(entry, Some(&doc.text));
    }

    // 2. Exemplos padrão somente quando o demo está ativo no workspace e no escopo Sample ou sem projetos em disco
    if include_sample_demo
        && (matches!(scope, SearchScope::Sample)
            || (matches!(scope, SearchScope::Global) && projects.is_empty()))
    {
        for sample_name in ["Main.java", "Greeter.java", "pom.xml"] {
            let already_open = open_docs
                .iter()
                .any(|d| d.path.is_none() && d.name == sample_name);
            if already_open {
                continue;
            }
            let display_path = if matches!(scope, SearchScope::Global) {
                format!("orbit-demo\\{}", sample_relative_path(sample_name))
            } else {
                sample_relative_path(sample_name)
            };
            let entry = PaletteFileEntry {
                file_name: sample_name.to_owned(),
                display_path,
                target: PaletteFileTarget::Sample(sample_name),
                is_open: false,
                is_sample: true,
                language: language_for_file_name(sample_name),
                icon: file_icon_for_name(sample_name),
                primary_class_line: None,
            };
            push_in_memory_file_and_symbols(entry, Some(sample_text(sample_name)));
        }
    }

    // 3. Arquivos em disco do projeto atual, do cluster atual ou de todos os projetos no modo Global
    //    Nenhum arquivo em disco é lido na thread da UI; os caminhos já estão na árvore em memória.
    let scoped_projects: Vec<&FileNode> = match scope {
        SearchScope::Project { root, .. } => {
            let root_key = normalized_path_key(root);
            projects
                .iter()
                .filter(|p| {
                    let p_key = normalized_path_key(&p.path);
                    same_normalized_path(&p.path, root)
                        || normalized_key_is_same_or_descendant(&root_key, &p_key)
                })
                .collect()
        }
        SearchScope::Cluster { roots, .. } => {
            let root_keys: HashSet<String> = roots.iter().map(|r| normalized_path_key(r)).collect();
            projects
                .iter()
                .filter(|p| root_keys.contains(&normalized_path_key(&p.path)))
                .collect()
        }
        SearchScope::Global => projects.iter().collect(),
        SearchScope::Sample | SearchScope::Standalone { .. } | SearchScope::NoCluster { .. } => {
            Vec::new()
        }
    };

    for root in scoped_projects {
        let mut paths = Vec::new();
        collect_paths(root, &mut paths);
        for path in paths {
            if seen_disk_keys.contains(&normalized_path_key(&path)) {
                continue;
            }
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| clean_display_path(&path));
            let rel = relative_project_path(&root.path, &path);
            let display_path = if multi_project_scope {
                format!("{}\\{}", root.name, rel)
            } else {
                rel.clone()
            };
            let language = language_for_file_name(&file_name);
            let file_index = files.len();

            if is_code_language_for_symbols(language) && !is_build_output_rel_path(&rel) {
                let lower_rel = rel.to_ascii_lowercase();
                let priority = if lower_rel.contains("src\\") || lower_rel.contains("src/") {
                    2
                } else {
                    1
                };
                disk_jobs.push(DiskSymbolJob {
                    file_index,
                    path: path.clone(),
                    language,
                    priority,
                });
            }

            files.push(PaletteFileEntry {
                icon: file_icon_for_name(&file_name),
                file_name,
                display_path,
                target: PaletteFileTarget::Disk(path),
                is_open: false,
                is_sample: false,
                language,
                primary_class_line: None,
            });
        }
    }

    (
        PaletteIndex {
            scope: scope.clone(),
            files,
            symbols,
        },
        disk_jobs,
    )
}

fn read_small_code_file(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SYMBOL_FILE_BYTES {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    if text.contains('\0') {
        return None;
    }
    Some(text)
}
