mod actions;
mod context_menu;
pub(super) mod panel_ui;
pub(super) mod tree;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum NewItemMockKind {
    MavenProject,
    Package,
    Class,
    Interface,
    Record,
    Enum,
    FileWithExtension,
    Folder,
    FileOfType(&'static str),
}
