use super::lsp_convert::build_lsp_item_expansion;
use super::model::{AssistProposal, CodeAssistPopup, ProposalSource};
use crate::app::code_editor::{
    CodeEditorEngine, buffer::floor_char_boundary, cursor::EditorViewKey,
};
use crate::documents::Document;
use crate::lsp::{CompletionItem, CompletionTextEdit, Utf16LineIndex};
use crate::settings::{AssistInsertMode, IdePreferences};
use crate::templates::{TemplateExpandContext, expand_template, line_base_indent};
use std::ops::Range;
use std::time::Instant;

/// Aceita uma proposta do Code Assistant aplicando templates Prefix/Postfix,
/// modos Inserir vs. Sobrescrever, auto-import (`additionalTextEdits`) e placeholders de argumentos.
pub(in crate::app) fn accept_proposal(
    popup: &CodeAssistPopup,
    proposal: &AssistProposal,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    prefs: &IdePreferences,
    ctrl_held: bool,
    now: Instant,
) -> bool {
    let key: EditorViewKey = popup.view_key;
    let cursor_byte = engine.view_mut(key, doc).selection.head;

    match &proposal.source {
        ProposalSource::Template(template) => {
            if let Some(postfix) = &popup.postfix_trigger {
                let replace_start = floor_char_boundary(&doc.text, postfix.replace_range.start);
                let replace_end = floor_char_boundary(&doc.text, cursor_byte).max(replace_start);
                let line_ending = doc.text.contains("\r\n").then_some("\r\n");
                let Ok(expansion) = expand_template(
                    template,
                    TemplateExpandContext {
                        source: &doc.text,
                        cursor_byte: replace_start,
                        base_indent: &postfix.base_indent,
                        postfix_expr: Some(&postfix.expr),
                        line_ending,
                    },
                ) else {
                    return false;
                };
                return engine.apply_template_expansion(
                    key,
                    doc,
                    replace_start..replace_end,
                    expansion,
                    now,
                );
            }

            let replace_start = floor_char_boundary(&doc.text, popup.trigger_offset);
            let replace_end = floor_char_boundary(&doc.text, cursor_byte).max(replace_start);
            let base_indent = line_base_indent(&doc.text, replace_start).to_owned();
            let line_ending = doc.text.contains("\r\n").then_some("\r\n");
            let Ok(expansion) = expand_template(
                template,
                TemplateExpandContext {
                    source: &doc.text,
                    cursor_byte: replace_start,
                    base_indent: &base_indent,
                    postfix_expr: None,
                    line_ending,
                },
            ) else {
                return false;
            };
            engine.apply_template_expansion(key, doc, replace_start..replace_end, expansion, now)
        }
        ProposalSource::Lsp(item) => accept_lsp_item(
            popup,
            proposal,
            item,
            doc,
            engine,
            prefs,
            ctrl_held,
            cursor_byte,
            now,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn accept_lsp_item(
    popup: &CodeAssistPopup,
    proposal: &AssistProposal,
    item: &CompletionItem,
    doc: &mut Document,
    engine: &mut CodeEditorEngine,
    prefs: &IdePreferences,
    ctrl_held: bool,
    cursor_byte: usize,
    now: Instant,
) -> bool {
    let key = popup.view_key;
    let effective_mode = if ctrl_held {
        prefs.assist_insert_mode.flipped()
    } else {
        prefs.assist_insert_mode
    };

    let main_range = resolve_lsp_replace_range(
        &doc.text,
        popup.trigger_offset,
        cursor_byte,
        item,
        effective_mode,
    );

    let expansion = build_lsp_item_expansion(
        item,
        proposal.kind,
        proposal.signature_or_params.as_deref(),
        &doc.text,
        main_range.start,
        prefs,
    );

    let extra_edits = if prefs.assist_auto_import {
        convert_additional_edits(&doc.text, item, &main_range)
    } else {
        Vec::new()
    };

    engine.apply_assist_edits(key, doc, main_range, expansion, extra_edits, now)
}

fn resolve_lsp_replace_range(
    text: &str,
    trigger_offset: usize,
    cursor_byte: usize,
    item: &CompletionItem,
    mode: AssistInsertMode,
) -> Range<usize> {
    let safe_trigger = floor_char_boundary(text, trigger_offset);
    let safe_cursor = floor_char_boundary(text, cursor_byte);
    let ident_end = identifier_end_after(text, safe_cursor);

    if let Some(edit) = &item.text_edit {
        let index = Utf16LineIndex::new(text);
        match edit {
            CompletionTextEdit::InsertReplace(ir) => {
                let target_range = match mode {
                    AssistInsertMode::Insert => ir.insert,
                    AssistInsertMode::Overwrite => ir.replace,
                };
                let (s, e) = index.range_to_utf8_bytes(text, target_range);
                let start = s.min(safe_trigger);
                let end = match mode {
                    AssistInsertMode::Insert => safe_cursor.max(start),
                    AssistInsertMode::Overwrite => e.max(ident_end).max(safe_cursor),
                };
                return floor_char_boundary(text, start)..floor_char_boundary(text, end);
            }
            CompletionTextEdit::TextEdit(te) => {
                let (s, e) = index.range_to_utf8_bytes(text, te.range);
                let start = s.min(safe_trigger);
                let end = match mode {
                    AssistInsertMode::Insert => safe_cursor.max(start),
                    AssistInsertMode::Overwrite => e.max(ident_end).max(safe_cursor),
                };
                return floor_char_boundary(text, start)..floor_char_boundary(text, end);
            }
        }
    }

    let start = safe_trigger.min(safe_cursor);
    let end = match mode {
        AssistInsertMode::Insert => safe_cursor,
        AssistInsertMode::Overwrite => ident_end,
    };
    start..end.max(start)
}

fn identifier_end_after(text: &str, offset: usize) -> usize {
    let clamped = floor_char_boundary(text, offset);
    let mut end = clamped;
    for (rel, ch) in text[clamped..].char_indices() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$') {
            end = clamped + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    end
}

fn convert_additional_edits(
    text: &str,
    item: &CompletionItem,
    main_range: &Range<usize>,
) -> Vec<(Range<usize>, String)> {
    let Some(edits) = item.additional_text_edits.as_deref() else {
        return Vec::new();
    };
    if edits.is_empty() {
        return Vec::new();
    }
    let index = Utf16LineIndex::new(text);
    let mut out = Vec::with_capacity(edits.len());
    for edit in edits {
        let (s, e) = index.range_to_utf8_bytes(text, edit.range);
        let safe_s = floor_char_boundary(text, s);
        let safe_e = floor_char_boundary(text, e).max(safe_s);
        let overlaps_main = safe_e > main_range.start && safe_s < main_range.end;
        if !overlaps_main {
            out.push((safe_s..safe_e, edit.new_text.clone()));
        }
    }
    out
}
