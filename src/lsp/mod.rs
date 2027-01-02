//! Cliente LSP (JSON-RPC 2.0 sobre `stdin`/`stdout`) e ciclo de vida do Eclipse JDT LS.
//!
//! Mantém fronteira estrita de domínio/infraestrutura (sem dependência de `eframe`/`egui` ou `crate::app`).

#[allow(dead_code)]
mod async_worker;
#[allow(dead_code)]
mod coordinator;
#[allow(dead_code)]
mod jdtls_classpath;
#[allow(dead_code)]
mod jdtls_config;
#[allow(dead_code)]
mod jdtls_paths;
#[allow(dead_code)]
mod lifecycle;
#[allow(dead_code)]
mod protocol;
#[allow(dead_code)]
mod session;
#[allow(dead_code)]
mod session_events;
#[allow(dead_code)]
mod spawner;
#[allow(dead_code)]
mod transport;
#[allow(dead_code)]
mod utf16;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use coordinator::LspCoordinator;
#[allow(unused_imports)]
pub use jdtls_classpath::{
    ProjectLspInput, ResolvedProjectLspProfile, collect_simple_java_referenced_libraries,
    detect_simple_java_source_paths, resolve_project_lsp_profile,
};
#[allow(unused_imports)]
pub use jdtls_config::{
    DEFAULT_JDTLS_MAX_HEAP_MB, JdtlsLaunchSpec, JdtlsRuntimeEntry, LspWorkspaceConfig,
    WorkspaceLspSettingsSnapshot, build_jdtls_launch_spec, build_jdtls_runtimes,
    build_workspace_lsp_snapshot, default_jdtls_data_root, ensure_isolated_jdtls_data_dir,
    jdtls_execution_environment, workspace_hash_hex,
};
#[allow(unused_imports)]
pub use protocol::{
    COMPLETION_ITEM_TAG_DEPRECATED, ClientCapabilities, ClientInfo, CompletionContext,
    CompletionDocumentation, CompletionItem, CompletionItemClientCapabilities,
    CompletionItemLabelDetails, CompletionList, CompletionParams, CompletionResponse,
    CompletionTextEdit, CompletionTriggerKind, ConfigurationItem, ConfigurationParams, Diagnostic,
    DiagnosticCode, DiagnosticSeverity, DidChangeConfigurationParams, DidChangeTextDocumentParams,
    DidChangeWorkspaceFoldersParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DidSaveTextDocumentParams, INSERT_TEXT_FORMAT_SNIPPET, IncomingJsonRpc, InitializeParams,
    InitializeResult, JsonRpcError, JsonRpcId, JsonRpcNotification, JsonRpcRequest,
    JsonRpcResponse, LanguageStatusParams, LspPosition, LspRange, LspTextEdit, MarkupContent,
    ProgressParams, PublishDiagnosticsParams, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem, VersionedTextDocumentIdentifier, WorkspaceFolder,
    WorkspaceFoldersChangeEvent, parse_incoming_jsonrpc,
};
#[allow(unused_imports)]
pub use session::{LspEvent, LspOpenDocument, LspServerStatus};
#[allow(unused_imports)]
pub use spawner::{LspProcessHandle, LspSpawner, SpawnedLspProcess, SystemJdtlsSpawner};
#[allow(unused_imports)]
pub use transport::{
    LspTransport, MAX_LSP_FRAME_BYTES, TransportIncomingEvent, encode_lsp_frame, read_lsp_frame,
};
#[allow(unused_imports)]
pub use utf16::{
    Utf16LineIndex, apply_lsp_text_edits, file_uri_to_path, floor_utf8_boundary,
    lsp_position_to_utf8_byte, lsp_position_to_utf8_line_col, lsp_range_to_utf8_bytes,
    path_to_file_uri, utf8_byte_to_lsp_position, utf8_char_col_to_utf16,
    utf8_line_col_to_lsp_position, utf16_col_to_utf8_char,
};
