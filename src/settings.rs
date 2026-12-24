//! Configurações globais da IDE, temas disponíveis e atalhos personalizáveis.

use eframe::egui::{self, Color32, Key, Modifiers};
use std::collections::BTreeMap;

/// Identificador dos temas disponíveis (e em desenvolvimento) na IDE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThemeId {
    #[default]
    ObsidianGlacier,
}

impl ThemeId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ObsidianGlacier => "obsidian-glacier",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim() {
            "obsidian-glacier" => Self::ObsidianGlacier,
            _ => Self::ObsidianGlacier,
        }
    }
}

/// Metadados visuais para renderizar cards de preview de tema.
#[derive(Clone, Copy, Debug)]
pub struct ThemeCardSpec {
    pub id: Option<ThemeId>,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub available: bool,
    pub canvas: Color32,
    pub editor: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
}

pub const THEME_CATALOG: &[ThemeCardSpec] = &[
    ThemeCardSpec {
        id: Some(ThemeId::ObsidianGlacier),
        name: "Obsidian / Glacier",
        subtitle: "Vidro frio, relevo sutil e leitura sem distrações.",
        available: true,
        canvas: crate::theme::CANVAS,
        editor: crate::theme::EDITOR,
        surface: crate::theme::SURFACE,
        raised: crate::theme::RAISED,
        border: crate::theme::BORDER,
        text: crate::theme::TEXT,
        secondary: crate::theme::SECONDARY,
        accent: crate::theme::ACCENT,
        success: crate::theme::SUCCESS,
        warning: crate::theme::WARNING,
        error: crate::theme::ERROR,
    },
    ThemeCardSpec {
        id: None,
        name: "Solaris Nebula",
        subtitle: "Contraste profundo com destaque âmbar e violeta estelar.",
        available: false,
        canvas: Color32::from_rgb(18, 16, 28),
        editor: Color32::from_rgb(24, 21, 36),
        surface: Color32::from_rgb(34, 30, 50),
        raised: Color32::from_rgb(48, 42, 68),
        border: Color32::from_rgb(68, 59, 96),
        text: Color32::from_rgb(241, 238, 249),
        secondary: Color32::from_rgb(180, 170, 206),
        accent: Color32::from_rgb(245, 178, 72),
        success: Color32::from_rgb(110, 231, 183),
        warning: Color32::from_rgb(251, 191, 36),
        error: Color32::from_rgb(251, 113, 133),
    },
    ThemeCardSpec {
        id: None,
        name: "Event Horizon",
        subtitle: "Preto absoluto OLED com acento esmeralda de alta nitidez.",
        available: false,
        canvas: Color32::from_rgb(8, 10, 12),
        editor: Color32::from_rgb(11, 14, 17),
        surface: Color32::from_rgb(18, 23, 28),
        raised: Color32::from_rgb(28, 36, 44),
        border: Color32::from_rgb(38, 49, 59),
        text: Color32::from_rgb(236, 242, 248),
        secondary: Color32::from_rgb(150, 165, 178),
        accent: Color32::from_rgb(74, 222, 168),
        success: Color32::from_rgb(74, 222, 168),
        warning: Color32::from_rgb(250, 204, 21),
        error: Color32::from_rgb(248, 113, 113),
    },
];

/// Densidade visual da interface (configuração adicional de aparência).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UiDensity {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl UiDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Comfortable];

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compacta",
            Self::Standard => "Padrão",
            Self::Comfortable => "Confortável",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Comfortable => "comfortable",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim() {
            "compact" => Self::Compact,
            "comfortable" => Self::Comfortable,
            _ => Self::Standard,
        }
    }
}

/// Ações da IDE que possuem atalho configurável pelo usuário.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShortcutAction {
    Run,
    Save,
    SaveAs,
    OpenFile,
    OpenPalette,
    ToggleExplorer,
    ToggleConsole,
    SplitHorizontal,
    SplitVertical,
    CloseTab,
    OpenSettings,
}

impl ShortcutAction {
    pub const ALL: [Self; 11] = [
        Self::Run,
        Self::Save,
        Self::SaveAs,
        Self::OpenFile,
        Self::OpenPalette,
        Self::ToggleExplorer,
        Self::ToggleConsole,
        Self::SplitHorizontal,
        Self::SplitVertical,
        Self::CloseTab,
        Self::OpenSettings,
    ];

    pub fn key_id(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Save => "save",
            Self::SaveAs => "save_as",
            Self::OpenFile => "open_file",
            Self::OpenPalette => "open_palette",
            Self::ToggleExplorer => "toggle_explorer",
            Self::ToggleConsole => "toggle_console",
            Self::SplitHorizontal => "split_horizontal",
            Self::SplitVertical => "split_vertical",
            Self::CloseTab => "close_tab",
            Self::OpenSettings => "open_settings",
        }
    }

    pub fn from_key_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.key_id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Run => "Executar projeto Java",
            Self::Save => "Salvar arquivo",
            Self::SaveAs => "Salvar como",
            Self::OpenFile => "Abrir arquivo",
            Self::OpenPalette => "Busca rápida (Paleta)",
            Self::ToggleExplorer => "Alternar Explorador",
            Self::ToggleConsole => "Alternar Console",
            Self::SplitHorizontal => "Dividir editor horizontalmente",
            Self::SplitVertical => "Dividir editor verticalmente",
            Self::CloseTab => "Fechar aba",
            Self::OpenSettings => "Abrir Configurações",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Run => "Compila e executa o projeto ou arquivo Java ativo no Terminal Nativo.",
            Self::Save => "Salva as alterações do documento ativo em disco.",
            Self::SaveAs => "Salva o documento atual escolhendo um novo destino.",
            Self::OpenFile => "Abre o seletor de arquivos do sistema.",
            Self::OpenPalette => "Abre a busca rápida de arquivos, classes e símbolos.",
            Self::ToggleExplorer => "Mostra ou recolhe o painel lateral do Explorador.",
            Self::ToggleConsole => "Mostra ou recolhe o painel inferior de Terminal e Problemas.",
            Self::SplitHorizontal => "Divide o painel focado lado a lado.",
            Self::SplitVertical => "Divide o painel focado em cima e embaixo.",
            Self::CloseTab => "Fecha a aba ativa ou o painel focado.",
            Self::OpenSettings => "Abre ou fecha a janela de Configurações da IDE.",
        }
    }

    pub fn default_binding(self) -> ShortcutBinding {
        match self {
            Self::Run => ShortcutBinding::new(false, false, false, Key::F5),
            Self::Save => ShortcutBinding::new(true, false, false, Key::S),
            Self::SaveAs => ShortcutBinding::new(true, true, false, Key::S),
            Self::OpenFile => ShortcutBinding::new(true, false, false, Key::O),
            Self::OpenPalette => ShortcutBinding::new(true, false, false, Key::P),
            Self::ToggleExplorer => ShortcutBinding::new(true, false, false, Key::B),
            Self::ToggleConsole => ShortcutBinding::new(true, false, false, Key::J),
            Self::SplitHorizontal => ShortcutBinding::new(true, false, false, Key::Backslash),
            Self::SplitVertical => ShortcutBinding::new(true, true, false, Key::Backslash),
            Self::CloseTab => ShortcutBinding::new(true, false, false, Key::W),
            Self::OpenSettings => ShortcutBinding::new(true, false, false, Key::Comma),
        }
    }
}

/// Combinação de modificadores e uma ou mais teclas para um atalho da IDE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutBinding {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
    pub extra_keys: [Option<Key>; 2],
}

impl ShortcutBinding {
    pub const fn new(ctrl: bool, shift: bool, alt: bool, key: Key) -> Self {
        Self {
            ctrl,
            shift,
            alt,
            key,
            extra_keys: [None, None],
        }
    }

    pub fn from_keys(ctrl: bool, shift: bool, alt: bool, keys: &[Key]) -> Option<Self> {
        let &first = keys.first()?;
        Some(Self {
            ctrl,
            shift,
            alt,
            key: first,
            extra_keys: [keys.get(1).copied(), keys.get(2).copied()],
        })
    }

    pub fn keys(self) -> impl Iterator<Item = Key> {
        std::iter::once(self.key).chain(self.extra_keys.into_iter().flatten())
    }

    pub fn modifiers(self) -> Modifiers {
        Modifiers {
            alt: self.alt,
            ctrl: self.ctrl,
            shift: self.shift,
            mac_cmd: false,
            command: self.ctrl,
        }
    }

    pub fn format_label(self) -> String {
        let mut parts = Vec::with_capacity(6);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        for key in self.keys() {
            parts.push(pretty_key_name(key));
        }
        parts.join("+")
    }

    pub fn serialize(self) -> String {
        let mut parts = Vec::with_capacity(6);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        for key in self.keys() {
            parts.push(key.name());
        }
        parts.join("+")
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let tokens: Vec<&str> = trimmed.split('+').map(str::trim).collect();
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut keys = Vec::with_capacity(3);
        for tok in tokens {
            if keys.is_empty() {
                match tok.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" | "cmd" => {
                        ctrl = true;
                        continue;
                    }
                    "shift" => {
                        shift = true;
                        continue;
                    }
                    "alt" => {
                        alt = true;
                        continue;
                    }
                    _ => {}
                }
            }
            let parsed_key = Key::from_name(tok)?;
            if !keys.contains(&parsed_key) && keys.len() < 3 {
                keys.push(parsed_key);
            }
        }
        Self::from_keys(ctrl, shift, alt, &keys)
    }

    pub fn consume(self, ctx: &egui::Context) -> bool {
        let mods = self.modifiers();
        if self.extra_keys == [None, None] {
            return ctx.input_mut(|i| i.consume_key(mods, self.key));
        }
        ctx.input_mut(|i| {
            let mods_match = i.modifiers.alt == mods.alt
                && i.modifiers.shift == mods.shift
                && (i.modifiers.ctrl == mods.ctrl || i.modifiers.command == mods.command);
            if !mods_match {
                return false;
            }
            let mut keys = [self.key, self.key, self.key];
            let mut len = 1;
            for extra in self.extra_keys.into_iter().flatten() {
                keys[len] = extra;
                len += 1;
            }
            let slice = &keys[..len];
            let all_held = slice.iter().all(|k| i.key_down(*k) || i.key_pressed(*k));
            let any_fresh = slice.iter().any(|k| i.key_pressed(*k));
            if all_held && any_fresh {
                for &k in slice {
                    i.consume_key(mods, k);
                }
                true
            } else {
                false
            }
        })
    }
}

fn pretty_key_name(key: Key) -> &'static str {
    match key {
        Key::Backslash => "\\",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Slash => "/",
        Key::Semicolon => ";",
        Key::Minus => "-",
        Key::Equals => "=",
        Key::Plus => "+",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Backtick => "`",
        Key::Quote => "'",
        Key::Space => "Espaço",
        other => other.name(),
    }
}

/// Mapa completo de atalhos da IDE com detecção de conflitos e restauração de padrão.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutMap {
    bindings: BTreeMap<ShortcutAction, ShortcutBinding>,
}

impl Default for ShortcutMap {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for action in ShortcutAction::ALL {
            bindings.insert(action, action.default_binding());
        }
        Self { bindings }
    }
}

impl ShortcutMap {
    pub fn get(&self, action: ShortcutAction) -> ShortcutBinding {
        self.bindings
            .get(&action)
            .copied()
            .unwrap_or_else(|| action.default_binding())
    }

    pub fn set(&mut self, action: ShortcutAction, binding: ShortcutBinding) {
        self.bindings.insert(action, binding);
    }

    pub fn reset_one(&mut self, action: ShortcutAction) {
        self.bindings.insert(action, action.default_binding());
    }

    pub fn reset_all(&mut self) {
        *self = Self::default();
    }

    pub fn is_default(&self, action: ShortcutAction) -> bool {
        self.get(action) == action.default_binding()
    }

    pub fn conflict_for(&self, action: ShortcutAction) -> Option<ShortcutAction> {
        let current = self.get(action);
        ShortcutAction::ALL
            .into_iter()
            .find(|&other| other != action && self.get(other) == current)
    }
}

/// Preferências globais da IDE persistidas entre sessões e workspaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdePreferences {
    pub theme_id: ThemeId,
    pub shortcuts: ShortcutMap,
    pub last_seen_changelog_version: Option<String>,
    // Configurações gerais adicionais (comportamento da IDE)
    pub restore_last_workspace: bool,
    pub confirm_before_exit: bool,
    pub auto_check_updates: bool,
    pub auto_save_on_focus_loss: bool,
    pub show_execution_notifications: bool,
    pub hide_class_files: bool,
    pub hide_black_hole_dir: bool,
    // Configurações do editor (adicionais / prévia)
    pub tab_size: u8,
    pub insert_spaces: bool,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub highlight_current_line: bool,
    pub auto_close_brackets: bool,
    pub trim_trailing_whitespace: bool,
    pub format_on_save: bool,
    // Configurações de aparência adicionais
    pub glass_popups: bool,
    pub accent_glow: bool,
    pub ui_density: UiDensity,
}

impl Default for IdePreferences {
    fn default() -> Self {
        Self {
            theme_id: ThemeId::ObsidianGlacier,
            shortcuts: ShortcutMap::default(),
            last_seen_changelog_version: None,
            restore_last_workspace: true,
            confirm_before_exit: true,
            auto_check_updates: true,
            auto_save_on_focus_loss: false,
            show_execution_notifications: true,
            hide_class_files: true,
            hide_black_hole_dir: true,
            tab_size: 4,
            insert_spaces: true,
            word_wrap: false,
            show_line_numbers: true,
            highlight_current_line: true,
            auto_close_brackets: true,
            trim_trailing_whitespace: true,
            format_on_save: false,
            glass_popups: true,
            accent_glow: true,
            ui_density: UiDensity::Standard,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_binding_roundtrips_and_formats_cleanly() {
        let cases = [
            (
                ShortcutBinding::new(false, false, false, Key::F11),
                "F11",
                "F11",
            ),
            (
                ShortcutBinding::new(true, false, false, Key::S),
                "Ctrl+S",
                "Ctrl+S",
            ),
            (
                ShortcutBinding::new(true, true, false, Key::Backslash),
                "Ctrl+Shift+Backslash",
                "Ctrl+Shift+\\",
            ),
            (
                ShortcutBinding::new(true, false, false, Key::Comma),
                "Ctrl+Comma",
                "Ctrl+,",
            ),
            (
                ShortcutBinding::new(true, false, false, Key::Enter),
                "Ctrl+Enter",
                "Ctrl+Enter",
            ),
            (
                ShortcutBinding::from_keys(true, false, false, &[Key::K, Key::S]).unwrap(),
                "Ctrl+K+S",
                "Ctrl+K+S",
            ),
        ];

        for (binding, serialized, pretty) in cases {
            assert_eq!(binding.serialize(), serialized);
            assert_eq!(binding.format_label(), pretty);
            assert_eq!(ShortcutBinding::parse(serialized), Some(binding));
        }
    }

    #[test]
    fn shortcut_map_detects_conflicts_and_resets() {
        let mut map = ShortcutMap::default();
        assert_eq!(map.conflict_for(ShortcutAction::Run), None);

        let save_binding = map.get(ShortcutAction::Save);
        map.set(ShortcutAction::Run, save_binding);
        assert_eq!(
            map.conflict_for(ShortcutAction::Run),
            Some(ShortcutAction::Save)
        );
        assert!(!map.is_default(ShortcutAction::Run));

        map.reset_one(ShortcutAction::Run);
        assert_eq!(map.conflict_for(ShortcutAction::Run), None);
        assert!(map.is_default(ShortcutAction::Run));
    }
}
