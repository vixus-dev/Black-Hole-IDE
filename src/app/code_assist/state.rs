use super::accept::accept_proposal;
use super::lsp_convert::{proposal_from_lsp, resolve_cache_key};
use super::matching::filter_and_sort_proposals;
use super::model::{
    AssistProposal, AssistTriggerMode, CodeAssistPopup, PendingAutoTrigger, ProposalKind,
    ProposalSource,
};
use crate::app::code_editor::{CodeEditorEngine, cursor::EditorViewKey};
use crate::app::lsp_bridge::LspBridge;
use crate::documents::Document;
use crate::lsp::{CompletionItem, CompletionList, CompletionTriggerKind};
use crate::settings::IdePreferences;
use crate::templates::{
    CodeTemplate, TemplateCatalog, TemplateMode, extract_postfix_trigger, extract_prefix_trigger,
    is_inside_comment_or_string,
};
use eframe::egui::Key;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::app) struct AssistKeyOutcome {
    pub(in crate::app) handled: bool,
    pub(in crate::app) text_changed: bool,
    pub(in crate::app) cursor_moved: bool,
}

/// Controlador de ciclo de vida do Code Assistant (disparo, filtragem, Javadoc e confirmação).
#[derive(Default)]
pub(in crate::app) struct CodeAssistState {
    pub(in crate::app) popup: Option<CodeAssistPopup>,
    pub(in crate::app) pending_auto: Option<PendingAutoTrigger>,
}

impl CodeAssistState {
    pub(in crate::app) fn has_open_popup(&self, view_key: EditorViewKey) -> bool {
        self.popup.as_ref().is_some_and(|p| p.view_key == view_key)
    }

    pub(in crate::app) fn close(&mut self, lsp: &LspBridge) {
        self.pending_auto = None;
        if let Some(popup) = self.popup.take() {
            if let Some(req_id) = popup.lsp_request_id {
                lsp.cancel_request(req_id);
            }
            if let Some(req_id) = popup.resolve_request_id {
                lsp.cancel_request(req_id);
            }
        }
    }

    pub(in crate::app) fn clear(&mut self) {
        self.popup = None;
        self.pending_auto = None;
    }

    pub(in crate::app) fn open_manual(
        &mut self,
        view_key: EditorViewKey,
        doc: &Document,
        engine: &mut CodeEditorEngine,
        lsp: &LspBridge,
        prefs: &IdePreferences,
    ) -> bool {
        if !doc.is_text() || doc.language() != "java" {
            return false;
        }
        let cursor_byte = engine.view_mut(view_key, doc).selection.head;
        if is_inside_comment_or_string(&doc.text, cursor_byte) {
            return false;
        }
        self.open_at_cursor(
            view_key,
            doc,
            cursor_byte,
            AssistTriggerMode::Manual,
            None,
            engine.template_catalog(),
            lsp,
            prefs,
        );
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn on_text_inserted(
        &mut self,
        view_key: EditorViewKey,
        doc: &Document,
        engine: &mut CodeEditorEngine,
        lsp: &LspBridge,
        prefs: &IdePreferences,
        inserted: &str,
        now_secs: f64,
    ) {
        if !doc.is_text() || doc.language() != "java" {
            self.close(lsp);
            return;
        }
        let cursor_byte = engine.view_mut(view_key, doc).selection.head;
        let last_char = inserted.chars().last();

        if self.has_open_popup(view_key) {
            if last_char == Some('.') {
                self.close(lsp);
            } else if inserted
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$'))
            {
                self.refresh_open_filter(doc, cursor_byte, lsp, prefs);
                return;
            } else {
                self.close(lsp);
                return;
            }
        }

        self.pending_auto = None;
        if !prefs.assist_auto_activate || is_inside_comment_or_string(&doc.text, cursor_byte) {
            return;
        }
        let Some(trigger_ch) = last_char else {
            return;
        };
        if !prefs.assist_trigger_chars.contains(trigger_ch) {
            return;
        }

        if prefs.assist_auto_activate_delay_ms == 0 {
            let mode = if trigger_ch == '.' {
                AssistTriggerMode::DotPostfixOrMember
            } else {
                AssistTriggerMode::AutoChar
            };
            self.open_at_cursor(
                view_key,
                doc,
                cursor_byte,
                mode,
                Some(trigger_ch.to_string()),
                engine.template_catalog(),
                lsp,
                prefs,
            );
        } else {
            self.pending_auto = Some(PendingAutoTrigger {
                view_key,
                doc_revision: doc.revision,
                cursor_byte,
                trigger_char: trigger_ch,
                scheduled_at_secs: now_secs,
                delay_ms: prefs.assist_auto_activate_delay_ms,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn poll_pending_trigger(
        &mut self,
        view_key: EditorViewKey,
        doc: &Document,
        engine: &mut CodeEditorEngine,
        lsp: &LspBridge,
        prefs: &IdePreferences,
        now_secs: f64,
    ) -> Option<Duration> {
        let pending = self.pending_auto.as_ref()?;
        if pending.view_key != view_key {
            return None;
        }
        let cursor_byte = engine.view_mut(view_key, doc).selection.head;
        if pending.doc_revision != doc.revision || pending.cursor_byte != cursor_byte {
            self.pending_auto = None;
            return None;
        }
        let target_secs = f64::from(pending.delay_ms) / 1000.0;
        let elapsed_secs = (now_secs - pending.scheduled_at_secs).max(0.0);
        if elapsed_secs + 1e-6 < target_secs {
            return Some(Duration::from_secs_f64(
                (target_secs - elapsed_secs).max(0.001),
            ));
        }

        let fired = self.pending_auto.take()?;
        if prefs.assist_auto_activate && !is_inside_comment_or_string(&doc.text, cursor_byte) {
            let mode = if fired.trigger_char == '.' {
                AssistTriggerMode::DotPostfixOrMember
            } else {
                AssistTriggerMode::AutoChar
            };
            self.open_at_cursor(
                view_key,
                doc,
                cursor_byte,
                mode,
                Some(fired.trigger_char.to_string()),
                engine.template_catalog(),
                lsp,
                prefs,
            );
        }
        None
    }

    pub(in crate::app) fn on_backspace_or_delete(
        &mut self,
        view_key: EditorViewKey,
        doc: &Document,
        engine: &mut CodeEditorEngine,
        lsp: &LspBridge,
        prefs: &IdePreferences,
    ) {
        self.pending_auto = None;
        let Some(popup) = self.popup.as_ref() else {
            return;
        };
        if popup.view_key != view_key {
            return;
        }
        let cursor_byte = engine.view_mut(view_key, doc).selection.head;
        if cursor_byte < popup.trigger_offset {
            self.close(lsp);
            return;
        }
        let slice = &doc.text[popup.trigger_offset..cursor_byte];
        if !slice
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$'))
        {
            self.close(lsp);
            return;
        }
        self.refresh_open_filter(doc, cursor_byte, lsp, prefs);
    }

    pub(in crate::app) fn on_cursor_navigated(&mut self, view_key: EditorViewKey, lsp: &LspBridge) {
        if self
            .pending_auto
            .as_ref()
            .is_some_and(|p| p.view_key == view_key)
        {
            self.pending_auto = None;
        }
        if self.has_open_popup(view_key) {
            self.close(lsp);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn handle_key_press(
        &mut self,
        key: Key,
        shift: bool,
        ctrl_held: bool,
        view_key: EditorViewKey,
        doc: &mut Document,
        engine: &mut CodeEditorEngine,
        lsp: &LspBridge,
        prefs: &IdePreferences,
        now: Instant,
    ) -> AssistKeyOutcome {
        if !self.has_open_popup(view_key) {
            return AssistKeyOutcome::default();
        }
        if shift {
            return AssistKeyOutcome::default();
        }

        match key {
            Key::ArrowUp => {
                if let Some(popup) = self.popup.as_mut() {
                    popup.move_selection(-1);
                }
                self.ensure_selected_resolved(lsp);
                AssistKeyOutcome {
                    handled: true,
                    ..Default::default()
                }
            }
            Key::ArrowDown => {
                if let Some(popup) = self.popup.as_mut() {
                    popup.move_selection(1);
                }
                self.ensure_selected_resolved(lsp);
                AssistKeyOutcome {
                    handled: true,
                    ..Default::default()
                }
            }
            Key::PageUp => {
                if let Some(popup) = self.popup.as_mut() {
                    popup.move_selection_clamped(-6);
                }
                self.ensure_selected_resolved(lsp);
                AssistKeyOutcome {
                    handled: true,
                    ..Default::default()
                }
            }
            Key::PageDown => {
                if let Some(popup) = self.popup.as_mut() {
                    popup.move_selection_clamped(6);
                }
                self.ensure_selected_resolved(lsp);
                AssistKeyOutcome {
                    handled: true,
                    ..Default::default()
                }
            }
            Key::Escape => {
                self.close(lsp);
                AssistKeyOutcome {
                    handled: true,
                    ..Default::default()
                }
            }
            Key::Tab => {
                if prefs.assist_confirm_key.accepts_tab() && self.has_selected_proposal() {
                    let applied = self.accept_selected(doc, engine, lsp, prefs, ctrl_held, now);
                    return AssistKeyOutcome {
                        handled: true,
                        text_changed: applied,
                        cursor_moved: applied,
                    };
                }
                self.close(lsp);
                AssistKeyOutcome::default()
            }
            Key::Enter => {
                if prefs.assist_confirm_key.accepts_enter() && self.has_selected_proposal() {
                    let applied = self.accept_selected(doc, engine, lsp, prefs, ctrl_held, now);
                    return AssistKeyOutcome {
                        handled: true,
                        text_changed: applied,
                        cursor_moved: applied,
                    };
                }
                self.close(lsp);
                AssistKeyOutcome::default()
            }
            _ => AssistKeyOutcome::default(),
        }
    }

    pub(in crate::app) fn accept_selected(
        &mut self,
        doc: &mut Document,
        engine: &mut CodeEditorEngine,
        lsp: &LspBridge,
        prefs: &IdePreferences,
        ctrl_held: bool,
        now: Instant,
    ) -> bool {
        let Some(popup) = self.popup.take() else {
            return false;
        };
        if let Some(req_id) = popup.lsp_request_id {
            lsp.cancel_request(req_id);
        }
        if let Some(req_id) = popup.resolve_request_id {
            lsp.cancel_request(req_id);
        }
        let Some(proposal) = popup.selected_proposal().cloned() else {
            return false;
        };
        accept_proposal(&popup, &proposal, doc, engine, prefs, ctrl_held, now)
    }

    pub(in crate::app) fn select_index(&mut self, idx: usize, lsp: &LspBridge) {
        if let Some(popup) = self.popup.as_mut()
            && idx < popup.filtered.len()
        {
            popup.selected_index = idx;
            self.ensure_selected_resolved(lsp);
        }
    }

    pub(in crate::app) fn on_lsp_completion_result(
        &mut self,
        request_id: u64,
        _uri: String,
        result: Result<CompletionList, String>,
    ) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        if popup.lsp_request_id != Some(request_id) {
            return;
        }
        popup.lsp_request_id = None;
        popup.lsp_loading = false;

        if let Ok(list) = result {
            popup.lsp_proposals = list
                .items
                .into_iter()
                .enumerate()
                .map(|(idx, item)| proposal_from_lsp(item, idx))
                .collect();
            popup.needs_refilter = true;
        }
    }

    pub(in crate::app) fn sync_popup_after_lsp_events(
        &mut self,
        lsp: &LspBridge,
        prefs: &IdePreferences,
    ) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        if popup.needs_refilter {
            popup.needs_refilter = false;
            Self::rebuild_filtered(popup, prefs);
            self.ensure_selected_resolved(lsp);
        }
    }

    pub(in crate::app) fn on_lsp_item_resolved(
        &mut self,
        request_id: u64,
        result: Result<Box<CompletionItem>, String>,
    ) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        if popup.resolve_request_id == Some(request_id) {
            popup.resolve_request_id = None;
        }
        let Ok(resolved_item) = result else {
            return;
        };
        let cache_key = resolve_cache_key(&resolved_item);
        popup
            .resolved_cache
            .insert(cache_key, (*resolved_item).clone());
        let updated = proposal_from_lsp(*resolved_item, 0);

        for list in [&mut popup.lsp_proposals, &mut popup.filtered] {
            for prop in list.iter_mut() {
                if let ProposalSource::Lsp(existing) = &prop.source
                    && resolve_cache_key(existing)
                        == resolve_cache_key(match &updated.source {
                            ProposalSource::Lsp(it) => it.as_ref(),
                            ProposalSource::Template(_) => continue,
                        })
                {
                    prop.documentation =
                        updated.documentation.clone().or(prop.documentation.clone());
                    prop.full_signature = updated
                        .full_signature
                        .clone()
                        .or(prop.full_signature.clone());
                    prop.origin_or_desc = updated
                        .origin_or_desc
                        .clone()
                        .or(prop.origin_or_desc.clone());
                    prop.return_type = updated.return_type.clone().or(prop.return_type.clone());
                    prop.resolved = true;
                    prop.source = updated.source.clone();
                }
            }
        }
    }

    pub(in crate::app) fn ensure_selected_resolved(&mut self, lsp: &LspBridge) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        let Some(selected) = popup.filtered.get_mut(popup.selected_index) else {
            return;
        };
        let ProposalSource::Lsp(item) = &selected.source else {
            return;
        };
        let key = resolve_cache_key(item);
        if let Some(cached) = popup.resolved_cache.get(&key).cloned() {
            let updated = proposal_from_lsp(cached, selected.source_rank);
            selected.documentation = updated.documentation.or(selected.documentation.take());
            selected.full_signature = updated.full_signature.or(selected.full_signature.take());
            selected.resolved = true;
            selected.source = updated.source;
            return;
        }
        if selected.resolved || popup.resolve_target_id.as_deref() == Some(selected.id.as_str()) {
            return;
        }
        if let Some(prev_req) = popup.resolve_request_id.take() {
            lsp.cancel_request(prev_req);
        }
        if let Ok(req_id) = lsp.resolve_completion_item((**item).clone()) {
            popup.resolve_request_id = Some(req_id);
            popup.resolve_target_id = Some(selected.id.clone());
        }
    }

    fn has_selected_proposal(&self) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|p| p.selected_proposal().is_some())
    }

    #[allow(clippy::too_many_arguments)]
    fn open_at_cursor(
        &mut self,
        view_key: EditorViewKey,
        doc: &Document,
        cursor_byte: usize,
        mode: AssistTriggerMode,
        trigger_char: Option<String>,
        catalog: &TemplateCatalog,
        lsp: &LspBridge,
        prefs: &IdePreferences,
    ) {
        self.close(lsp);

        let postfix_trigger = extract_postfix_trigger(&doc.text, cursor_byte);
        let (trigger_offset, prefix_filter, effective_mode) = if let Some(ref pf) = postfix_trigger
        {
            let start = cursor_byte.saturating_sub(pf.shortcut_prefix.len());
            (
                start,
                pf.shortcut_prefix.clone(),
                AssistTriggerMode::DotPostfixOrMember,
            )
        } else if let Some(pre) = extract_prefix_trigger(&doc.text, cursor_byte) {
            (pre.replace_range.start, pre.prefix, mode)
        } else {
            (cursor_byte, String::new(), mode)
        };

        let template_proposals = build_template_proposals(catalog, postfix_trigger.as_ref());

        let (lsp_request_id, lsp_loading) = if lsp.is_completion_available() && doc.path.is_some() {
            let (kind, ch) = match effective_mode {
                AssistTriggerMode::DotPostfixOrMember => (
                    CompletionTriggerKind::TriggerCharacter,
                    Some(".".to_owned()),
                ),
                AssistTriggerMode::AutoChar => {
                    (CompletionTriggerKind::TriggerCharacter, trigger_char)
                }
                AssistTriggerMode::Manual => (CompletionTriggerKind::Invoked, None),
            };
            match lsp.request_completion(doc, cursor_byte, kind, ch) {
                Ok((req_id, _)) => (Some(req_id), true),
                Err(_) => (None, false),
            }
        } else {
            (None, false)
        };

        let mut popup = CodeAssistPopup {
            view_key,
            trigger_offset,
            anchor_offset: trigger_offset,
            prefix_filter,
            postfix_trigger,
            lsp_proposals: Vec::new(),
            template_proposals,
            filtered: Vec::new(),
            selected_index: 0,
            lsp_request_id,
            lsp_loading,
            resolve_request_id: None,
            resolve_target_id: None,
            resolved_cache: HashMap::new(),
            popup_rect: None,
            docs_rect: None,
            just_opened: true,
            needs_refilter: false,
        };
        Self::rebuild_filtered(&mut popup, prefs);
        self.popup = Some(popup);
        self.ensure_selected_resolved(lsp);
    }

    fn refresh_open_filter(
        &mut self,
        doc: &Document,
        cursor_byte: usize,
        lsp: &LspBridge,
        prefs: &IdePreferences,
    ) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        if cursor_byte >= popup.trigger_offset && cursor_byte <= doc.text.len() {
            popup.prefix_filter = doc.text[popup.trigger_offset..cursor_byte].to_owned();
            if let Some(ref mut pf) = popup.postfix_trigger {
                pf.shortcut_prefix = popup.prefix_filter.clone();
                pf.replace_range.end = cursor_byte;
            }
        }
        Self::rebuild_filtered(popup, prefs);
        self.ensure_selected_resolved(lsp);
    }

    pub(in crate::app) fn rebuild_filtered(popup: &mut CodeAssistPopup, prefs: &IdePreferences) {
        let prev_id = popup.selected_proposal().map(|p| p.id.clone());
        let mut combined =
            Vec::with_capacity(popup.lsp_proposals.len() + popup.template_proposals.len());
        combined.extend(popup.lsp_proposals.iter().cloned());
        combined.extend(popup.template_proposals.iter().cloned());

        popup.filtered = filter_and_sort_proposals(&combined, &popup.prefix_filter, prefs);
        if let Some(id) = prev_id
            && let Some(pos) = popup.filtered.iter().position(|p| p.id == id)
        {
            popup.selected_index = pos;
        } else {
            popup.selected_index = 0;
        }
    }
}

fn build_template_proposals(
    catalog: &TemplateCatalog,
    postfix: Option<&crate::templates::PostfixTrigger>,
) -> Vec<AssistProposal> {
    let entries = catalog.list_entries();
    let mut out = Vec::new();
    for (rank, entry) in entries.into_iter().enumerate() {
        let tpl: CodeTemplate = entry.template;
        if !tpl.enabled {
            continue;
        }
        match (postfix, tpl.mode) {
            (Some(pf), TemplateMode::Postfix) => {
                if !tpl.postfix_context.matches_expr_kind(pf.expr_kind) {
                    continue;
                }
                let shortcut = tpl.shortcut.clone();
                out.push(AssistProposal {
                    id: format!("tpl-post:{}", tpl.id),
                    label: format!(".{shortcut}"),
                    filter_text: shortcut.clone(),
                    sort_text: format!("zz_tpl_{shortcut}"),
                    kind: ProposalKind::PostfixTemplate,
                    signature_or_params: None,
                    return_type: Some("Postfix".to_owned()),
                    origin_or_desc: Some(tpl.description.clone()),
                    documentation: Some(format!(
                        "Template Postfix (.{shortcut})\nExpressão capturada: {}\n\n{}",
                        pf.expr, tpl.body
                    )),
                    full_signature: Some(format!("{}.{}", pf.expr, shortcut)),
                    deprecated: false,
                    not_visible: false,
                    preselect: false,
                    source_rank: 10_000 + rank,
                    resolved: true,
                    source: ProposalSource::Template(tpl),
                });
            }
            (None, TemplateMode::Prefix) => {
                let shortcut = tpl.shortcut.clone();
                out.push(AssistProposal {
                    id: format!("tpl-pre:{}", tpl.id),
                    label: shortcut.clone(),
                    filter_text: shortcut.clone(),
                    sort_text: format!("zz_tpl_{shortcut}"),
                    kind: ProposalKind::PrefixTemplate,
                    signature_or_params: None,
                    return_type: Some("Template".to_owned()),
                    origin_or_desc: Some(tpl.description.clone()),
                    documentation: Some(format!("Template Prefix ({shortcut})\n\n{}", tpl.body)),
                    full_signature: Some(shortcut),
                    deprecated: false,
                    not_visible: false,
                    preselect: false,
                    source_rank: 10_000 + rank,
                    resolved: true,
                    source: ProposalSource::Template(tpl),
                });
            }
            _ => {}
        }
    }
    out
}
