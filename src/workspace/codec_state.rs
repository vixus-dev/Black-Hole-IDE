use super::SCHEMA_VERSION;
use super::fs_utils::validate_workspace_id;
use super::models::WorkspaceGlobalState;
use crate::settings::{
    AssistConfirmKey, AssistInsertMode, AssistMethodArgMode, AssistSortOrder, IdePreferences,
    ShortcutAction, ShortcutBinding, ThemeId, UiDensity,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) fn path_to_utf8(path: &Path) -> Result<&str, String> {
    let text = path.to_str().ok_or_else(|| {
        format!(
            "O caminho contém caracteres não-UTF-8 e não pode ser serializado: {}.",
            path.display()
        )
    })?;
    if text.contains('\0') {
        return Err(format!(
            "O caminho contém byte NUL inválido: {}.",
            path.display()
        ));
    }
    Ok(text)
}

pub(super) fn escape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '\0' => out.push_str(r"\0"),
            c if c.is_control() => {
                out.push_str(&format!(r"\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

pub(super) fn unescape_value(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(next) = chars.next() else {
            return Err("Sequência de escape incompleta no arquivo de workspace.".to_owned());
        };
        match next {
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'u' => {
                if chars.next() != Some('{') {
                    return Err("Sequência de escape Unicode malformada (esperado '{').".to_owned());
                }
                let mut hex = String::new();
                let mut closed = false;
                for hc in chars.by_ref() {
                    if hc == '}' {
                        closed = true;
                        break;
                    }
                    hex.push(hc);
                }
                if !closed || hex.is_empty() {
                    return Err("Sequência de escape Unicode incompleta.".to_owned());
                }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| {
                    format!("Código hexadecimal inválido em escape Unicode: '{hex}'.")
                })?;
                let decoded = char::from_u32(code).ok_or_else(|| {
                    format!("Ponto de código Unicode inválido em escape: U+{code:X}.")
                })?;
                out.push(decoded);
            }
            other => {
                return Err(format!(
                    "Sequência de escape desconhecida '\\{other}' no arquivo de workspace."
                ));
            }
        }
    }
    Ok(out)
}

pub(super) fn serialize_state(state: &WorkspaceGlobalState) -> String {
    let mut out = String::new();
    out.push_str(&format!("schema_version={}\n", state.schema_version));
    if let Some(last_id) = state.last_workspace_id.as_deref() {
        out.push_str(&format!("last_workspace_id={}\n", escape_value(last_id)));
    }
    for recent_id in &state.recent_workspace_ids {
        out.push_str(&format!(
            "recent_workspace_id={}\n",
            escape_value(recent_id)
        ));
    }
    out
}

pub(super) fn deserialize_state(input: &str) -> Result<WorkspaceGlobalState, String> {
    let mut schema_version: Option<u32> = None;
    let mut last_workspace_id: Option<String> = None;
    let mut recent_workspace_ids: Vec<String> = Vec::new();
    let mut seen_recent: HashSet<String> = HashSet::new();

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em state.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };
        match key {
            "schema_version" => {
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("schema_version inválido em state.dat: '{value}'."))?;
                schema_version = Some(parsed);
            }
            "last_workspace_id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                last_workspace_id = Some(decoded);
            }
            "recent_workspace_id" => {
                let decoded = unescape_value(value)?;
                validate_workspace_id(&decoded)?;
                if seen_recent.insert(decoded.clone()) {
                    recent_workspace_ids.push(decoded);
                }
            }
            _ => {
                // Ignora chaves desconhecidas de versões compatíveis futuras? Não: schema_version=1 é estrito.
                return Err(format!(
                    "Chave desconhecida em state.dat (linha {}): '{key}'.",
                    line_idx + 1
                ));
            }
        }
    }

    let version = schema_version
        .ok_or_else(|| "Campo obrigatório 'schema_version' ausente em state.dat.".to_owned())?;
    if version != SCHEMA_VERSION {
        return Err(format!(
            "Versão de schema não suportada em state.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(WorkspaceGlobalState {
        schema_version: version,
        last_workspace_id,
        recent_workspace_ids,
    })
}

pub(super) fn serialize_preferences(prefs: &IdePreferences) -> String {
    let mut out = String::new();
    out.push_str(&format!("schema_version={SCHEMA_VERSION}\n"));
    out.push_str(&format!("theme_id={}\n", prefs.theme_id.as_str()));
    if let Some(version) = prefs.last_seen_changelog_version.as_deref() {
        out.push_str(&format!(
            "last_seen_changelog_version={}\n",
            escape_value(version)
        ));
    }
    if let Some(projects_dir) = prefs.default_projects_dir.as_deref()
        && let Ok(utf8) = path_to_utf8(projects_dir)
        && !utf8.trim().is_empty()
    {
        out.push_str(&format!("default_projects_dir={}\n", escape_value(utf8)));
    }
    if let Some(jdtls_path) = prefs.jdtls_manual_path.as_deref()
        && let Ok(utf8) = path_to_utf8(jdtls_path)
        && !utf8.trim().is_empty()
    {
        out.push_str(&format!("jdtls_manual_path={}\n", escape_value(utf8)));
    }
    if let Some(jdk_home) = prefs.jdtls_server_jdk_home.as_deref()
        && let Ok(utf8) = path_to_utf8(jdk_home)
        && !utf8.trim().is_empty()
    {
        out.push_str(&format!("jdtls_server_jdk_home={}\n", escape_value(utf8)));
    }
    out.push_str(&format!(
        "restore_last_workspace={}\n",
        prefs.restore_last_workspace
    ));
    out.push_str(&format!(
        "confirm_before_exit={}\n",
        prefs.confirm_before_exit
    ));
    out.push_str(&format!(
        "auto_check_updates={}\n",
        prefs.auto_check_updates
    ));
    out.push_str(&format!(
        "auto_save_on_focus_loss={}\n",
        prefs.auto_save_on_focus_loss
    ));
    out.push_str(&format!(
        "show_execution_notifications={}\n",
        prefs.show_execution_notifications
    ));
    out.push_str(&format!("hide_class_files={}\n", prefs.hide_class_files));
    out.push_str(&format!(
        "hide_black_hole_dir={}\n",
        prefs.hide_black_hole_dir
    ));
    out.push_str(&format!(
        "hide_build_and_ide_dirs={}\n",
        prefs.hide_build_and_ide_dirs
    ));
    out.push_str(&format!("tab_size={}\n", prefs.tab_size));
    out.push_str(&format!("insert_spaces={}\n", prefs.insert_spaces));
    out.push_str(&format!("word_wrap={}\n", prefs.word_wrap));
    out.push_str(&format!("show_line_numbers={}\n", prefs.show_line_numbers));
    out.push_str(&format!(
        "highlight_current_line={}\n",
        prefs.highlight_current_line
    ));
    out.push_str(&format!(
        "auto_close_brackets={}\n",
        prefs.auto_close_brackets
    ));
    out.push_str(&format!(
        "expand_prefix_with_tab={}\n",
        prefs.expand_prefix_with_tab
    ));
    out.push_str(&format!(
        "trim_trailing_whitespace={}\n",
        prefs.trim_trailing_whitespace
    ));
    out.push_str(&format!("format_on_save={}\n", prefs.format_on_save));
    out.push_str(&format!("glass_popups={}\n", prefs.glass_popups));
    out.push_str(&format!("accent_glow={}\n", prefs.accent_glow));
    out.push_str(&format!("ui_density={}\n", prefs.ui_density.as_str()));
    out.push_str(&format!(
        "assist_auto_activate={}\n",
        prefs.assist_auto_activate
    ));
    out.push_str(&format!(
        "assist_auto_activate_delay_ms={}\n",
        prefs.assist_auto_activate_delay_ms
    ));
    out.push_str(&format!(
        "assist_trigger_chars={}\n",
        escape_value(&prefs.assist_trigger_chars)
    ));
    out.push_str(&format!(
        "assist_confirm_key={}\n",
        prefs.assist_confirm_key.as_str()
    ));
    out.push_str(&format!(
        "assist_insert_mode={}\n",
        prefs.assist_insert_mode.as_str()
    ));
    out.push_str(&format!(
        "assist_auto_import={}\n",
        prefs.assist_auto_import
    ));
    out.push_str(&format!(
        "assist_fill_method_args={}\n",
        prefs.assist_fill_method_args
    ));
    out.push_str(&format!(
        "assist_method_arg_mode={}\n",
        prefs.assist_method_arg_mode.as_str()
    ));
    out.push_str(&format!(
        "assist_sort_order={}\n",
        prefs.assist_sort_order.as_str()
    ));
    out.push_str(&format!(
        "assist_match_camel_case={}\n",
        prefs.assist_match_camel_case
    ));
    out.push_str(&format!(
        "assist_match_subword={}\n",
        prefs.assist_match_subword
    ));
    out.push_str(&format!(
        "assist_hide_deprecated={}\n",
        prefs.assist_hide_deprecated
    ));
    out.push_str(&format!(
        "assist_hide_not_visible={}\n",
        prefs.assist_hide_not_visible
    ));
    for action in ShortcutAction::ALL {
        let binding = prefs.shortcuts.get(action);
        out.push_str(&format!(
            "shortcut.{}={}\n",
            action.key_id(),
            escape_value(&binding.serialize())
        ));
    }
    out
}

pub(super) fn deserialize_preferences(input: &str) -> Result<IdePreferences, String> {
    let mut prefs = IdePreferences::default();
    let mut schema_version: Option<u32> = None;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!(
                "Linha inválida em preferences.dat (linha {}): esperado 'chave=valor'.",
                line_idx + 1
            ));
        };
        match key {
            "schema_version" => {
                let parsed = value.parse::<u32>().map_err(|_| {
                    format!("schema_version inválido em preferences.dat: '{value}'.")
                })?;
                schema_version = Some(parsed);
            }
            "theme_id" => {
                prefs.theme_id = ThemeId::from_str_lossy(value);
            }
            "last_seen_changelog_version" => {
                let decoded = unescape_value(value)?;
                if !decoded.trim().is_empty() {
                    prefs.last_seen_changelog_version = Some(decoded);
                }
            }
            "default_projects_dir" => {
                let decoded = decode_path_value(value, key)?;
                if !decoded.to_string_lossy().trim().is_empty() {
                    prefs.default_projects_dir = Some(decoded);
                }
            }
            "jdtls_manual_path" => {
                let decoded = decode_path_value(value, key)?;
                if !decoded.to_string_lossy().trim().is_empty() {
                    prefs.jdtls_manual_path = Some(decoded);
                }
            }
            "jdtls_server_jdk_home" => {
                let decoded = decode_path_value(value, key)?;
                if !decoded.to_string_lossy().trim().is_empty() {
                    prefs.jdtls_server_jdk_home = Some(decoded);
                }
            }
            "restore_last_workspace" => {
                prefs.restore_last_workspace = parse_bool(value, key)?;
            }
            "confirm_before_exit" => {
                prefs.confirm_before_exit = parse_bool(value, key)?;
            }
            "auto_check_updates" => {
                prefs.auto_check_updates = parse_bool(value, key)?;
            }
            "auto_save_on_focus_loss" => {
                prefs.auto_save_on_focus_loss = parse_bool(value, key)?;
            }
            "show_execution_notifications" => {
                prefs.show_execution_notifications = parse_bool(value, key)?;
            }
            "hide_class_files" => {
                prefs.hide_class_files = parse_bool(value, key)?;
            }
            "hide_black_hole_dir" => {
                prefs.hide_black_hole_dir = parse_bool(value, key)?;
            }
            "hide_build_and_ide_dirs" => {
                prefs.hide_build_and_ide_dirs = parse_bool(value, key)?;
            }
            "tab_size" => {
                if let Ok(parsed) = value.parse::<u8>()
                    && matches!(parsed, 2 | 4 | 8)
                {
                    prefs.tab_size = parsed;
                }
            }
            "insert_spaces" => {
                prefs.insert_spaces = parse_bool(value, key)?;
            }
            "word_wrap" => {
                prefs.word_wrap = parse_bool(value, key)?;
            }
            "show_line_numbers" => {
                prefs.show_line_numbers = parse_bool(value, key)?;
            }
            "highlight_current_line" => {
                prefs.highlight_current_line = parse_bool(value, key)?;
            }
            "auto_close_brackets" => {
                prefs.auto_close_brackets = parse_bool(value, key)?;
            }
            "expand_prefix_with_tab" => {
                prefs.expand_prefix_with_tab = parse_bool(value, key)?;
            }
            "trim_trailing_whitespace" => {
                prefs.trim_trailing_whitespace = parse_bool(value, key)?;
            }
            "format_on_save" => {
                prefs.format_on_save = parse_bool(value, key)?;
            }
            "glass_popups" => {
                prefs.glass_popups = parse_bool(value, key)?;
            }
            "accent_glow" => {
                prefs.accent_glow = parse_bool(value, key)?;
            }
            "ui_density" => {
                prefs.ui_density = UiDensity::from_str_lossy(value);
            }
            "assist_auto_activate" => {
                prefs.assist_auto_activate = parse_bool(value, key)?;
            }
            "assist_auto_activate_delay_ms" => {
                if let Ok(parsed) = value.parse::<u32>() {
                    prefs.assist_auto_activate_delay_ms = parsed.min(5000);
                }
            }
            "assist_trigger_chars" => {
                prefs.assist_trigger_chars = unescape_value(value)?;
            }
            "assist_confirm_key" => {
                prefs.assist_confirm_key = AssistConfirmKey::from_str_lossy(value);
            }
            "assist_insert_mode" => {
                prefs.assist_insert_mode = AssistInsertMode::from_str_lossy(value);
            }
            "assist_auto_import" => {
                prefs.assist_auto_import = parse_bool(value, key)?;
            }
            "assist_fill_method_args" => {
                prefs.assist_fill_method_args = parse_bool(value, key)?;
            }
            "assist_method_arg_mode" => {
                prefs.assist_method_arg_mode = AssistMethodArgMode::from_str_lossy(value);
            }
            "assist_sort_order" => {
                prefs.assist_sort_order = AssistSortOrder::from_str_lossy(value);
            }
            "assist_match_camel_case" => {
                prefs.assist_match_camel_case = parse_bool(value, key)?;
            }
            "assist_match_subword" => {
                prefs.assist_match_subword = parse_bool(value, key)?;
            }
            "assist_hide_deprecated" => {
                prefs.assist_hide_deprecated = parse_bool(value, key)?;
            }
            "assist_hide_not_visible" => {
                prefs.assist_hide_not_visible = parse_bool(value, key)?;
            }
            other if other.starts_with("shortcut.") => {
                let id = &other["shortcut.".len()..];
                if let Some(action) = ShortcutAction::from_key_id(id) {
                    let decoded = unescape_value(value)?;
                    if let Some(binding) = ShortcutBinding::parse(&decoded) {
                        prefs.shortcuts.set(action, binding);
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(version) = schema_version
        && version != SCHEMA_VERSION
    {
        return Err(format!(
            "Versão de schema não suportada em preferences.dat: {version} (esperado {SCHEMA_VERSION})."
        ));
    }

    Ok(prefs)
}

pub(super) fn decode_path_value(raw: &str, field: &str) -> Result<PathBuf, String> {
    let decoded = unescape_value(raw)?;
    if decoded.is_empty() || decoded.contains('\0') {
        return Err(format!("Caminho inválido no campo '{field}'."));
    }
    Ok(PathBuf::from(decoded))
}

pub(super) fn parse_bool(value: &str, field: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("Valor booleano inválido em '{field}': '{value}'.")),
    }
}
