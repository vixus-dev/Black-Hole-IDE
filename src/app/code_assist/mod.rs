//! Code Assistant no editor: ativação por `.` / `Ctrl+Space`, popup com ícones vetoriais,
//! painel lateral de Javadoc, filtros (*camelCase*, *subword*, `@Deprecated`, visibilidade),
//! ordenação, modo Inserir vs. Sobrescrever (`Ctrl`), auto-import e templates Prefix/Postfix.

pub(in crate::app) mod accept;
pub(in crate::app) mod editor_hook;
pub(in crate::app) mod lsp_convert;
pub(in crate::app) mod matching;
pub(in crate::app) mod model;
pub(in crate::app) mod state;
pub(in crate::app) mod ui;

pub(in crate::app) use state::CodeAssistState;
pub(in crate::app) use ui::{compute_assist_anchor, render_code_assist_popup};
