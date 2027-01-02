use crate::app::code_editor::cursor::EditorViewKey;
use crate::icons::Icon;
use crate::lsp::CompletionItem;
use crate::templates::{CodeTemplate, PostfixTrigger};
use eframe::egui::Rect;
use std::collections::HashMap;

/// Categoria semântica de uma proposta no popup do Code Assistant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::app) enum ProposalKind {
    Method,
    Field,
    LocalVariable,
    Parameter,
    Class,
    AbstractClass,
    Interface,
    Enum,
    Package,
    Keyword,
    Constant,
    PrefixTemplate,
    PostfixTemplate,
    Other,
}

impl ProposalKind {
    pub(in crate::app) fn icon(self) -> Icon {
        match self {
            Self::Method => Icon::SymbolMethod,
            Self::Field => Icon::SymbolField,
            Self::LocalVariable => Icon::SymbolVariable,
            Self::Parameter => Icon::SymbolParameter,
            Self::Class => Icon::JavaClass,
            Self::AbstractClass => Icon::JavaAbstractClass,
            Self::Interface => Icon::JavaInterface,
            Self::Enum => Icon::JavaEnum,
            Self::Package => Icon::Package,
            Self::Keyword => Icon::SymbolKeyword,
            Self::Constant => Icon::SymbolConstant,
            Self::PrefixTemplate => Icon::TemplatePrefix,
            Self::PostfixTemplate => Icon::TemplatePostfix,
            Self::Other => Icon::Code,
        }
    }

    pub(in crate::app) fn badge_label(self) -> &'static str {
        match self {
            Self::Method => "Método",
            Self::Field => "Campo",
            Self::LocalVariable => "Variável",
            Self::Parameter => "Parâmetro",
            Self::Class => "Classe",
            Self::AbstractClass => "Classe Abstrata",
            Self::Interface => "Interface",
            Self::Enum => "Enum",
            Self::Package => "Pacote",
            Self::Keyword => "Palavra-chave",
            Self::Constant => "Constante",
            Self::PrefixTemplate => "Template Prefix",
            Self::PostfixTemplate => "Template Postfix",
            Self::Other => "Símbolo",
        }
    }
}

/// Origem concreta de uma proposta do Code Assistant.
#[derive(Clone, Debug)]
pub(in crate::app) enum ProposalSource {
    Lsp(Box<CompletionItem>),
    Template(CodeTemplate),
}

/// Item normalizado exibido no popup do Code Assistant.
#[derive(Clone, Debug)]
pub(in crate::app) struct AssistProposal {
    pub(in crate::app) id: String,
    pub(in crate::app) label: String,
    pub(in crate::app) filter_text: String,
    pub(in crate::app) sort_text: String,
    pub(in crate::app) kind: ProposalKind,
    pub(in crate::app) signature_or_params: Option<String>,
    pub(in crate::app) return_type: Option<String>,
    pub(in crate::app) origin_or_desc: Option<String>,
    pub(in crate::app) documentation: Option<String>,
    pub(in crate::app) full_signature: Option<String>,
    pub(in crate::app) deprecated: bool,
    pub(in crate::app) not_visible: bool,
    pub(in crate::app) preselect: bool,
    pub(in crate::app) source_rank: usize,
    pub(in crate::app) resolved: bool,
    pub(in crate::app) source: ProposalSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum AssistTriggerMode {
    Manual,
    AutoChar,
    DotPostfixOrMember,
}

#[derive(Clone, Debug)]
pub(in crate::app) struct PendingAutoTrigger {
    pub(in crate::app) view_key: EditorViewKey,
    pub(in crate::app) doc_revision: u64,
    pub(in crate::app) cursor_byte: usize,
    pub(in crate::app) trigger_char: char,
    pub(in crate::app) scheduled_at_secs: f64,
    pub(in crate::app) delay_ms: u32,
}

/// Estado completo do popup ativo do Code Assistant.
#[derive(Clone, Debug)]
pub(in crate::app) struct CodeAssistPopup {
    pub(in crate::app) view_key: EditorViewKey,
    pub(in crate::app) trigger_offset: usize,
    pub(in crate::app) anchor_offset: usize,
    pub(in crate::app) prefix_filter: String,
    pub(in crate::app) postfix_trigger: Option<PostfixTrigger>,
    pub(in crate::app) lsp_proposals: Vec<AssistProposal>,
    pub(in crate::app) template_proposals: Vec<AssistProposal>,
    pub(in crate::app) filtered: Vec<AssistProposal>,
    pub(in crate::app) selected_index: usize,
    pub(in crate::app) lsp_request_id: Option<u64>,
    pub(in crate::app) lsp_loading: bool,
    pub(in crate::app) resolve_request_id: Option<u64>,
    pub(in crate::app) resolve_target_id: Option<String>,
    pub(in crate::app) resolved_cache: HashMap<String, CompletionItem>,
    pub(in crate::app) popup_rect: Option<Rect>,
    pub(in crate::app) docs_rect: Option<Rect>,
    pub(in crate::app) just_opened: bool,
    pub(in crate::app) needs_refilter: bool,
}

impl CodeAssistPopup {
    pub(in crate::app) fn selected_proposal(&self) -> Option<&AssistProposal> {
        self.filtered.get(self.selected_index)
    }

    pub(in crate::app) fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.selected_index = 0;
            return;
        }
        let len = self.filtered.len() as isize;
        let cur = self.selected_index.min(self.filtered.len() - 1) as isize;
        self.selected_index = (cur + delta).rem_euclid(len) as usize;
    }

    pub(in crate::app) fn move_selection_clamped(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            self.selected_index = 0;
            return;
        }
        let max_idx = (self.filtered.len() - 1) as isize;
        let cur = self.selected_index.min(self.filtered.len() - 1) as isize;
        self.selected_index = (cur + delta).clamp(0, max_idx) as usize;
    }
}
