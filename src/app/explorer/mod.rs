mod actions;
mod context_menu;
mod menu_widgets;
pub(super) mod panel_ui;
mod reveal;
pub(super) mod tree;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum NewItemMockKind {
    Package,
    Class,
    Interface,
    Record,
    Enum,
    FileWithExtension,
    Folder,
    FileOfType(&'static str),
}
