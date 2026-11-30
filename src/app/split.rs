use eframe::egui::{Pos2, Rect, Vec2};
use std::path::PathBuf;

pub(super) const MAX_EDITOR_PANES: usize = 16;
pub(super) const SPLITTER_THICKNESS: f32 = 5.0;
pub(super) const SPLIT_EDGE_THRESHOLD: f32 = 0.20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropZone {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl DropZone {
    pub(super) fn label(self, is_pane_drag: bool) -> &'static str {
        match (self, is_pane_drag) {
            (Self::Left, _) => "Dividir à esquerda",
            (Self::Right, _) => "Dividir à direita",
            (Self::Top, _) => "Dividir acima",
            (Self::Bottom, _) => "Dividir abaixo",
            (Self::Center, true) => "Trocar posição",
            (Self::Center, false) => "Adicionar às abas",
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LayoutPreset {
    Single,
    Split2Horizontal,
    Split2Vertical,
    Grid4,
    Grid8,
    Grid16,
    HalfTerminalHalfEditorHorizontal,
    HalfTerminalHalfEditorVertical,
    QuarterTerminalHalfFileQuarterFiles,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EditorPaneState {
    pub(super) tabs: Vec<u64>,
    pub(super) active: u64,
    pub(super) line: usize,
    pub(super) column: usize,
}

impl EditorPaneState {
    pub(super) fn new(tabs: Vec<u64>, active: u64) -> Self {
        let active = if active != 0 && tabs.contains(&active) {
            active
        } else {
            tabs.first().copied().unwrap_or(0)
        };
        Self {
            tabs,
            active,
            line: 1,
            column: 1,
        }
    }

    pub(super) fn activate(&mut self, doc_id: u64) {
        if doc_id == 0 {
            return;
        }
        if !self.tabs.contains(&doc_id) {
            self.tabs.push(doc_id);
        }
        self.active = doc_id;
        self.line = 1;
        self.column = 1;
    }

    pub(super) fn remove_tab(&mut self, doc_id: u64) {
        self.tabs.retain(|&id| id != doc_id);
        if self.active == doc_id {
            self.active = self.tabs.last().copied().unwrap_or(0);
            self.line = 1;
            self.column = 1;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PaneContent {
    Editor(EditorPaneState),
    Console,
}

#[derive(Clone, Debug)]
pub(super) enum SplitNode {
    Leaf {
        id: u64,
        content: PaneContent,
    },
    Split {
        id: u64,
        axis: SplitAxis,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

#[derive(Clone, Debug)]
pub(super) enum SplitDragPayload {
    Pane {
        pane_id: u64,
        label: String,
    },
    Tab {
        source_pane_id: u64,
        doc_id: u64,
        label: String,
    },
    ExplorerFile {
        path: Option<PathBuf>,
        sample_name: Option<&'static str>,
        label: String,
    },
}

impl SplitDragPayload {
    pub(super) fn display_label(&self) -> &str {
        match self {
            Self::Pane { label, .. }
            | Self::Tab { label, .. }
            | Self::ExplorerFile { label, .. } => label,
        }
    }

    pub(super) fn is_pane(&self) -> bool {
        matches!(self, Self::Pane { .. })
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PaneRect {
    pub(super) pane_id: u64,
    pub(super) is_editor: bool,
    pub(super) rect: Rect,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SplitterRect {
    pub(super) split_id: u64,
    pub(super) axis: SplitAxis,
    pub(super) rect: Rect,
    pub(super) parent_rect: Rect,
}

pub(super) struct SplitLayout {
    pub(super) root: SplitNode,
    pub(super) next_id: u64,
    pub(super) focused_editor: u64,
    pub(super) drag: Option<SplitDragPayload>,
}

impl SplitLayout {
    pub(super) fn new_with_tabs(tabs: Vec<u64>, active: u64, console_open: bool) -> Self {
        let editor_id = 1;
        let editor_leaf = SplitNode::Leaf {
            id: editor_id,
            content: PaneContent::Editor(EditorPaneState::new(tabs, active)),
        };
        let mut layout = Self {
            root: editor_leaf,
            next_id: 2,
            focused_editor: editor_id,
            drag: None,
        };
        if console_open {
            layout.ensure_console(true);
        }
        layout
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(super) fn editor_pane_count(&self) -> usize {
        count_editor_leaves(&self.root)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn has_console(&self) -> bool {
        find_console_id(&self.root).is_some()
    }

    pub(super) fn console_pane_id(&self) -> Option<u64> {
        find_console_id(&self.root)
    }

    pub(super) fn ensure_console(&mut self, should_be_open: bool) {
        let existing = find_console_id(&self.root);
        match (should_be_open, existing) {
            (true, None) => {
                let console_id = self.alloc_id();
                let split_id = self.alloc_id();
                let old_root = std::mem::replace(
                    &mut self.root,
                    SplitNode::Leaf {
                        id: 0,
                        content: PaneContent::Console,
                    },
                );
                self.root = SplitNode::Split {
                    id: split_id,
                    axis: SplitAxis::Vertical,
                    ratio: 0.70,
                    first: Box::new(old_root),
                    second: Box::new(SplitNode::Leaf {
                        id: console_id,
                        content: PaneContent::Console,
                    }),
                };
            }
            (false, Some(console_id)) => {
                self.remove_leaf_by_id(console_id);
            }
            _ => {}
        }
        self.ensure_valid_focus();
    }

    pub(super) fn ensure_valid_focus(&mut self) {
        if self.editor_pane(self.focused_editor).is_none()
            && let Some(first_id) = first_editor_id(&self.root)
        {
            self.focused_editor = first_id;
        }
    }

    pub(super) fn editor_pane(&self, pane_id: u64) -> Option<&EditorPaneState> {
        find_editor_pane(&self.root, pane_id)
    }

    pub(super) fn editor_pane_mut(&mut self, pane_id: u64) -> Option<&mut EditorPaneState> {
        find_editor_pane_mut(&mut self.root, pane_id)
    }

    pub(super) fn focused_pane(&self) -> Option<&EditorPaneState> {
        self.editor_pane(self.focused_editor)
    }

    pub(super) fn all_tab_ids_ordered(&self) -> Vec<u64> {
        let mut out = Vec::new();
        collect_tabs_ordered(&self.root, &mut out);
        out
    }

    pub(super) fn doc_open_in_other_pane(&self, doc_id: u64, exclude_pane_id: u64) -> bool {
        has_tab_in_other_pane(&self.root, doc_id, exclude_pane_id)
    }

    pub(super) fn find_pane_showing_doc(&self, doc_id: u64) -> Option<u64> {
        if let Some(focused) = self.focused_pane()
            && focused.tabs.contains(&doc_id)
        {
            return Some(self.focused_editor);
        }
        find_first_pane_with_tab(&self.root, doc_id)
    }

    pub(super) fn remove_doc_from_all_panes(&mut self, doc_id: u64) {
        let mut emptied = Vec::new();
        remove_tab_everywhere(&mut self.root, doc_id, &mut emptied);
        for pane_id in emptied {
            if self.editor_pane_count() <= 1 {
                break;
            }
            self.remove_leaf_by_id(pane_id);
        }
        self.ensure_valid_focus();
    }

    pub(super) fn split_pane(
        &mut self,
        target_pane_id: u64,
        axis: SplitAxis,
        duplicate_active_doc: bool,
    ) -> Option<u64> {
        let initial_doc = self
            .editor_pane(target_pane_id)
            .filter(|_| duplicate_active_doc)
            .map(|p| p.active)
            .filter(|&id| id != 0);
        let new_tabs: Vec<u64> = initial_doc.into_iter().collect();
        let new_active = new_tabs.first().copied().unwrap_or(0);
        let zone = match axis {
            SplitAxis::Horizontal => DropZone::Right,
            SplitAxis::Vertical => DropZone::Bottom,
        };
        self.insert_editor_leaf_beside(target_pane_id, zone, new_tabs, new_active)
    }

    pub(super) fn split_pane_with_doc(
        &mut self,
        target_pane_id: u64,
        zone: DropZone,
        doc_id: u64,
    ) -> Option<u64> {
        if doc_id == 0 {
            return None;
        }
        self.insert_editor_leaf_beside(target_pane_id, zone, vec![doc_id], doc_id)
    }

    fn insert_editor_leaf_beside(
        &mut self,
        target_pane_id: u64,
        zone: DropZone,
        tabs: Vec<u64>,
        active: u64,
    ) -> Option<u64> {
        if self.editor_pane_count() >= MAX_EDITOR_PANES {
            return None;
        }
        let new_pane_id = self.alloc_id();
        let split_id = self.alloc_id();
        let new_leaf = SplitNode::Leaf {
            id: new_pane_id,
            content: PaneContent::Editor(EditorPaneState::new(tabs, active)),
        };
        let old_root = std::mem::replace(
            &mut self.root,
            SplitNode::Leaf {
                id: 0,
                content: PaneContent::Console,
            },
        );
        let (updated, inserted) =
            insert_beside_node(old_root, target_pane_id, split_id, new_leaf, zone);
        self.root = updated;
        if inserted {
            self.focused_editor = new_pane_id;
            Some(new_pane_id)
        } else {
            None
        }
    }

    /// Closes an editor pane, transferring any unique tabs to another editor pane so unsaved edits
    /// are never silently lost. Returns `false` if this is the last remaining editor pane.
    pub(super) fn close_editor_pane(&mut self, target_pane_id: u64) -> bool {
        if self.editor_pane_count() <= 1 {
            return false;
        }
        let Some(closing_tabs) = self.editor_pane(target_pane_id).map(|p| p.tabs.clone()) else {
            return false;
        };
        if !self.remove_leaf_by_id(target_pane_id) {
            return false;
        }
        self.ensure_valid_focus();
        let fallback_pane = self.focused_editor;
        for doc_id in closing_tabs {
            if !self.doc_open_in_other_pane(doc_id, 0)
                && let Some(pane) = self.editor_pane_mut(fallback_pane)
                && !pane.tabs.contains(&doc_id)
            {
                pane.tabs.push(doc_id);
                if pane.active == 0 {
                    pane.active = doc_id;
                }
            }
        }
        true
    }

    fn remove_leaf_by_id(&mut self, target_id: u64) -> bool {
        let dummy = SplitNode::Leaf {
            id: 0,
            content: PaneContent::Console,
        };
        let old_root = std::mem::replace(&mut self.root, dummy);
        let (extracted, remaining) = extract_leaf_node(old_root, target_id);
        match (extracted, remaining) {
            (Some(_), Some(rem)) => {
                self.root = rem;
                true
            }
            (Some(orig), None) => {
                self.root = orig;
                false
            }
            (None, Some(orig)) => {
                self.root = orig;
                false
            }
            (None, None) => false,
        }
    }

    pub(super) fn swap_panes(&mut self, pane_a: u64, pane_b: u64) -> bool {
        if pane_a == pane_b {
            return false;
        }
        let Some(content_a) = find_leaf_content(&self.root, pane_a).cloned() else {
            return false;
        };
        let Some(content_b) = find_leaf_content(&self.root, pane_b).cloned() else {
            return false;
        };
        swap_two_leaves(&mut self.root, pane_a, &content_a, pane_b, &content_b);
        true
    }

    pub(super) fn move_pane(
        &mut self,
        dragged_pane: u64,
        target_pane: u64,
        zone: DropZone,
    ) -> bool {
        if dragged_pane == target_pane {
            return false;
        }
        if zone == DropZone::Center {
            return self.swap_panes(dragged_pane, target_pane);
        }
        let dummy = SplitNode::Leaf {
            id: 0,
            content: PaneContent::Console,
        };
        let old_root = std::mem::replace(&mut self.root, dummy);
        let (dragged_node, rem_root) = match extract_leaf_node(old_root, dragged_pane) {
            (Some(dragged_node), Some(rem_root)) => (dragged_node, rem_root),
            (extracted, remaining) => {
                if let Some(rest) = remaining.or(extracted) {
                    self.root = rest;
                }
                return false;
            }
        };
        let split_id = self.alloc_id();
        let (updated, inserted) =
            insert_beside_node(rem_root, target_pane, split_id, dragged_node, zone);
        self.root = updated;
        if inserted && self.editor_pane(dragged_pane).is_some() {
            self.focused_editor = dragged_pane;
        }
        inserted
    }

    pub(super) fn move_tab(
        &mut self,
        source_pane_id: u64,
        doc_id: u64,
        target_pane_id: u64,
        zone: DropZone,
    ) -> bool {
        let Some(source_tab_count) = self.editor_pane(source_pane_id).map(|p| p.tabs.len()) else {
            return false;
        };
        if !self
            .editor_pane(source_pane_id)
            .is_some_and(|p| p.tabs.contains(&doc_id))
        {
            return false;
        }

        let target_is_editor = self.editor_pane(target_pane_id).is_some();
        if zone == DropZone::Center {
            if !target_is_editor || source_pane_id == target_pane_id {
                return false;
            }
            let mut source_became_empty = false;
            if let Some(src) = self.editor_pane_mut(source_pane_id) {
                src.remove_tab(doc_id);
                source_became_empty = src.tabs.is_empty();
            }
            if let Some(dst) = self.editor_pane_mut(target_pane_id) {
                dst.activate(doc_id);
            }
            if source_became_empty && self.editor_pane_count() > 1 {
                self.remove_leaf_by_id(source_pane_id);
            }
            self.focused_editor = target_pane_id;
            self.ensure_valid_focus();
            return true;
        }

        if source_tab_count <= 1 {
            if source_pane_id == target_pane_id {
                return false;
            }
            return self.move_pane(source_pane_id, target_pane_id, zone);
        }

        if self.editor_pane_count() >= MAX_EDITOR_PANES {
            return false;
        }

        if let Some(src) = self.editor_pane_mut(source_pane_id) {
            src.remove_tab(doc_id);
        }
        let new_pane_id = self.alloc_id();
        let split_id = self.alloc_id();
        let new_leaf = SplitNode::Leaf {
            id: new_pane_id,
            content: PaneContent::Editor(EditorPaneState::new(vec![doc_id], doc_id)),
        };
        let old_root = std::mem::replace(
            &mut self.root,
            SplitNode::Leaf {
                id: 0,
                content: PaneContent::Console,
            },
        );
        let (updated, inserted) =
            insert_beside_node(old_root, target_pane_id, split_id, new_leaf, zone);
        self.root = updated;
        if inserted {
            self.focused_editor = new_pane_id;
        }
        inserted
    }

    pub(super) fn set_split_ratio(&mut self, split_id: u64, ratio: f32) {
        update_split_ratio(&mut self.root, split_id, ratio.clamp(0.10, 0.90));
    }

    /// Applies a layout preset, returning whether the Console pane should be open afterward.
    #[cfg(test)]
    pub(super) fn apply_preset(
        &mut self,
        preset: LayoutPreset,
        doc_ids: &[u64],
        active_doc: u64,
        console_currently_open: bool,
    ) -> bool {
        let mut ordered_docs = Vec::with_capacity(doc_ids.len());
        if active_doc != 0 && doc_ids.contains(&active_doc) {
            ordered_docs.push(active_doc);
        }
        for &id in doc_ids {
            if !ordered_docs.contains(&id) {
                ordered_docs.push(id);
            }
        }

        let want_console = match preset {
            LayoutPreset::HalfTerminalHalfEditorHorizontal
            | LayoutPreset::HalfTerminalHalfEditorVertical
            | LayoutPreset::QuarterTerminalHalfFileQuarterFiles => true,
            _ => console_currently_open,
        };

        let mut next_id = 1u64;
        let mut alloc = || {
            let id = next_id;
            next_id += 1;
            id
        };

        let mut make_editor_panes = |count: usize| -> Vec<(u64, SplitNode)> {
            let count = count.clamp(1, MAX_EDITOR_PANES);
            let mut panes_tabs: Vec<Vec<u64>> = vec![Vec::new(); count];
            for (i, &doc_id) in ordered_docs.iter().enumerate() {
                if i < count {
                    panes_tabs[i].push(doc_id);
                } else {
                    panes_tabs[0].push(doc_id);
                }
            }
            panes_tabs
                .into_iter()
                .map(|tabs| {
                    let id = alloc();
                    let active = tabs.first().copied().unwrap_or(0);
                    (
                        id,
                        SplitNode::Leaf {
                            id,
                            content: PaneContent::Editor(EditorPaneState::new(tabs, active)),
                        },
                    )
                })
                .collect()
        };

        let (root, focused_editor) = match preset {
            LayoutPreset::Single => {
                let id = alloc();
                let active = if active_doc != 0 && ordered_docs.contains(&active_doc) {
                    active_doc
                } else {
                    ordered_docs.first().copied().unwrap_or(0)
                };
                let editor = SplitNode::Leaf {
                    id,
                    content: PaneContent::Editor(EditorPaneState::new(ordered_docs, active)),
                };
                let root = if want_console {
                    SplitNode::Split {
                        id: alloc(),
                        axis: SplitAxis::Vertical,
                        ratio: 0.70,
                        first: Box::new(editor),
                        second: Box::new(SplitNode::Leaf {
                            id: alloc(),
                            content: PaneContent::Console,
                        }),
                    }
                } else {
                    editor
                };
                (root, id)
            }
            LayoutPreset::Split2Horizontal
            | LayoutPreset::Split2Vertical
            | LayoutPreset::Grid4
            | LayoutPreset::Grid8
            | LayoutPreset::Grid16 => {
                let (cols, rows) = match preset {
                    LayoutPreset::Split2Horizontal => (2, 1),
                    LayoutPreset::Split2Vertical => (1, 2),
                    LayoutPreset::Grid4 => (2, 2),
                    LayoutPreset::Grid8 => (4, 2),
                    LayoutPreset::Grid16 => (4, 4),
                    _ => unreachable!(),
                };
                let mut panes = make_editor_panes(cols * rows);
                let first_id = panes[0].0;
                let mut grid_rows = Vec::with_capacity(rows);
                for _r in 0..rows {
                    let row_nodes: Vec<SplitNode> =
                        panes.drain(0..cols).map(|(_, node)| node).collect();
                    grid_rows.push(balance_even_splits(
                        row_nodes,
                        SplitAxis::Horizontal,
                        &mut alloc,
                    ));
                }
                let editor_tree = balance_even_splits(grid_rows, SplitAxis::Vertical, &mut alloc);
                let root = if want_console {
                    SplitNode::Split {
                        id: alloc(),
                        axis: SplitAxis::Vertical,
                        ratio: 0.72,
                        first: Box::new(editor_tree),
                        second: Box::new(SplitNode::Leaf {
                            id: alloc(),
                            content: PaneContent::Console,
                        }),
                    }
                } else {
                    editor_tree
                };
                (root, first_id)
            }
            LayoutPreset::HalfTerminalHalfEditorHorizontal => {
                let id = alloc();
                let active = if active_doc != 0 && ordered_docs.contains(&active_doc) {
                    active_doc
                } else {
                    ordered_docs.first().copied().unwrap_or(0)
                };
                let editor = SplitNode::Leaf {
                    id,
                    content: PaneContent::Editor(EditorPaneState::new(ordered_docs, active)),
                };
                let console = SplitNode::Leaf {
                    id: alloc(),
                    content: PaneContent::Console,
                };
                let root = SplitNode::Split {
                    id: alloc(),
                    axis: SplitAxis::Horizontal,
                    ratio: 0.50,
                    first: Box::new(console),
                    second: Box::new(editor),
                };
                (root, id)
            }
            LayoutPreset::HalfTerminalHalfEditorVertical => {
                let id = alloc();
                let active = if active_doc != 0 && ordered_docs.contains(&active_doc) {
                    active_doc
                } else {
                    ordered_docs.first().copied().unwrap_or(0)
                };
                let editor = SplitNode::Leaf {
                    id,
                    content: PaneContent::Editor(EditorPaneState::new(ordered_docs, active)),
                };
                let console = SplitNode::Leaf {
                    id: alloc(),
                    content: PaneContent::Console,
                };
                let root = SplitNode::Split {
                    id: alloc(),
                    axis: SplitAxis::Vertical,
                    ratio: 0.50,
                    first: Box::new(editor),
                    second: Box::new(console),
                };
                (root, id)
            }
            LayoutPreset::QuarterTerminalHalfFileQuarterFiles => {
                let mut panes = make_editor_panes(3);
                let first_id = panes[0].0;
                let p0 = panes.remove(0).1;
                let p1 = panes.remove(0).1;
                let p2 = panes.remove(0).1;
                let right_quarter = SplitNode::Split {
                    id: alloc(),
                    axis: SplitAxis::Vertical,
                    ratio: 0.50,
                    first: Box::new(p1),
                    second: Box::new(p2),
                };
                let editors = SplitNode::Split {
                    id: alloc(),
                    axis: SplitAxis::Horizontal,
                    ratio: 2.0 / 3.0,
                    first: Box::new(p0),
                    second: Box::new(right_quarter),
                };
                let console = SplitNode::Leaf {
                    id: alloc(),
                    content: PaneContent::Console,
                };
                let root = SplitNode::Split {
                    id: alloc(),
                    axis: SplitAxis::Horizontal,
                    ratio: 0.25,
                    first: Box::new(console),
                    second: Box::new(editors),
                };
                (root, first_id)
            }
        };

        self.root = root;
        self.next_id = next_id;
        self.focused_editor = focused_editor;
        self.drag = None;
        want_console
    }

    pub(super) fn compute_geometry(&self, bounds: Rect) -> (Vec<PaneRect>, Vec<SplitterRect>) {
        let mut panes = Vec::new();
        let mut splitters = Vec::new();
        collect_geometry(&self.root, bounds, &mut panes, &mut splitters);
        (panes, splitters)
    }

    pub(super) fn serialize_spec(
        &self,
        doc_to_file_idx: &impl Fn(u64) -> Option<usize>,
    ) -> Option<String> {
        let mut out = String::new();
        if serialize_node(&self.root, self.focused_editor, doc_to_file_idx, &mut out) {
            Some(out)
        } else {
            None
        }
    }

    pub(super) fn from_spec(
        spec: &str,
        file_idx_to_doc: &[u64],
        console_open: bool,
    ) -> Result<Self, String> {
        let mut parser = SpecParser {
            bytes: spec.as_bytes(),
            pos: 0,
            next_id: 1,
            focused_editor: None,
            file_idx_to_doc,
        };
        let root = parser.parse_node()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err("Caracteres inesperados ao final de split_layout.".to_owned());
        }
        if count_editor_leaves(&root) == 0 {
            return Err("split_layout deve conter ao menos um painel de editor.".to_owned());
        }
        let focused = parser
            .focused_editor
            .or_else(|| first_editor_id(&root))
            .unwrap_or(1);
        let mut layout = Self {
            root,
            next_id: parser.next_id,
            focused_editor: focused,
            drag: None,
        };
        layout.ensure_console(console_open);
        Ok(layout)
    }
}

pub(super) fn compute_drop_zone(rect: Rect, pos: Pos2, allow_center: bool) -> DropZone {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let rx = ((pos.x - rect.left()) / w).clamp(0.0, 1.0);
    let ry = ((pos.y - rect.top()) / h).clamp(0.0, 1.0);
    let d_left = rx;
    let d_right = 1.0 - rx;
    let d_top = ry;
    let d_bottom = 1.0 - ry;
    let min_edge = d_left.min(d_right).min(d_top).min(d_bottom);

    if allow_center && min_edge >= SPLIT_EDGE_THRESHOLD {
        return DropZone::Center;
    }
    if (d_left - min_edge).abs() <= f32::EPSILON {
        DropZone::Left
    } else if (d_right - min_edge).abs() <= f32::EPSILON {
        DropZone::Right
    } else if (d_top - min_edge).abs() <= f32::EPSILON {
        DropZone::Top
    } else {
        DropZone::Bottom
    }
}

pub(super) fn drop_preview_rect(rect: Rect, zone: DropZone) -> Rect {
    match zone {
        DropZone::Left => Rect::from_min_max(rect.min, Pos2::new(rect.center().x, rect.bottom())),
        DropZone::Right => Rect::from_min_max(Pos2::new(rect.center().x, rect.top()), rect.max),
        DropZone::Top => Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.center().y)),
        DropZone::Bottom => Rect::from_min_max(Pos2::new(rect.left(), rect.center().y), rect.max),
        DropZone::Center => rect,
    }
}

#[cfg(test)]
fn balance_even_splits(
    mut nodes: Vec<SplitNode>,
    axis: SplitAxis,
    alloc: &mut impl FnMut() -> u64,
) -> SplitNode {
    if nodes.len() == 1 {
        return nodes.remove(0);
    }
    let mid = nodes.len() / 2;
    let right = nodes.split_off(mid);
    let left_count = nodes.len() as f32;
    let right_count = right.len() as f32;
    let left_node = balance_even_splits(nodes, axis, alloc);
    let right_node = balance_even_splits(right, axis, alloc);
    SplitNode::Split {
        id: alloc(),
        axis,
        ratio: left_count / (left_count + right_count),
        first: Box::new(left_node),
        second: Box::new(right_node),
    }
}

fn count_editor_leaves(node: &SplitNode) -> usize {
    match node {
        SplitNode::Leaf {
            content: PaneContent::Editor(_),
            ..
        } => 1,
        SplitNode::Leaf {
            content: PaneContent::Console,
            ..
        } => 0,
        SplitNode::Split { first, second, .. } => {
            count_editor_leaves(first) + count_editor_leaves(second)
        }
    }
}

fn find_console_id(node: &SplitNode) -> Option<u64> {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Console,
        } => Some(*id),
        SplitNode::Leaf { .. } => None,
        SplitNode::Split { first, second, .. } => {
            find_console_id(first).or_else(|| find_console_id(second))
        }
    }
}

fn first_editor_id(node: &SplitNode) -> Option<u64> {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(_),
        } => Some(*id),
        SplitNode::Leaf { .. } => None,
        SplitNode::Split { first, second, .. } => {
            first_editor_id(first).or_else(|| first_editor_id(second))
        }
    }
}

fn find_editor_pane(node: &SplitNode, target_id: u64) -> Option<&EditorPaneState> {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(pane),
        } if *id == target_id => Some(pane),
        SplitNode::Leaf { .. } => None,
        SplitNode::Split { first, second, .. } => {
            find_editor_pane(first, target_id).or_else(|| find_editor_pane(second, target_id))
        }
    }
}

fn find_editor_pane_mut(node: &mut SplitNode, target_id: u64) -> Option<&mut EditorPaneState> {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(pane),
        } if *id == target_id => Some(pane),
        SplitNode::Leaf { .. } => None,
        SplitNode::Split { first, second, .. } => find_editor_pane_mut(first, target_id)
            .or_else(|| find_editor_pane_mut(second, target_id)),
    }
}

fn find_leaf_content(node: &SplitNode, target_id: u64) -> Option<&PaneContent> {
    match node {
        SplitNode::Leaf { id, content } if *id == target_id => Some(content),
        SplitNode::Leaf { .. } => None,
        SplitNode::Split { first, second, .. } => {
            find_leaf_content(first, target_id).or_else(|| find_leaf_content(second, target_id))
        }
    }
}

fn swap_two_leaves(
    node: &mut SplitNode,
    id_a: u64,
    content_a: &PaneContent,
    id_b: u64,
    content_b: &PaneContent,
) {
    match node {
        SplitNode::Leaf { id, content } if *id == id_a => {
            *id = id_b;
            *content = content_b.clone();
        }
        SplitNode::Leaf { id, content } if *id == id_b => {
            *id = id_a;
            *content = content_a.clone();
        }
        SplitNode::Leaf { .. } => {}
        SplitNode::Split { first, second, .. } => {
            swap_two_leaves(first, id_a, content_a, id_b, content_b);
            swap_two_leaves(second, id_a, content_a, id_b, content_b);
        }
    }
}

fn collect_tabs_ordered(node: &SplitNode, out: &mut Vec<u64>) {
    match node {
        SplitNode::Leaf {
            content: PaneContent::Editor(pane),
            ..
        } => {
            for &id in &pane.tabs {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        SplitNode::Leaf { .. } => {}
        SplitNode::Split { first, second, .. } => {
            collect_tabs_ordered(first, out);
            collect_tabs_ordered(second, out);
        }
    }
}

fn has_tab_in_other_pane(node: &SplitNode, doc_id: u64, exclude_pane_id: u64) -> bool {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(pane),
        } => *id != exclude_pane_id && pane.tabs.contains(&doc_id),
        SplitNode::Leaf { .. } => false,
        SplitNode::Split { first, second, .. } => {
            has_tab_in_other_pane(first, doc_id, exclude_pane_id)
                || has_tab_in_other_pane(second, doc_id, exclude_pane_id)
        }
    }
}

fn find_first_pane_with_tab(node: &SplitNode, doc_id: u64) -> Option<u64> {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(pane),
        } if pane.tabs.contains(&doc_id) => Some(*id),
        SplitNode::Leaf { .. } => None,
        SplitNode::Split { first, second, .. } => find_first_pane_with_tab(first, doc_id)
            .or_else(|| find_first_pane_with_tab(second, doc_id)),
    }
}

fn remove_tab_everywhere(node: &mut SplitNode, doc_id: u64, emptied: &mut Vec<u64>) {
    match node {
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(pane),
        } => {
            let had_tabs = !pane.tabs.is_empty();
            pane.remove_tab(doc_id);
            if had_tabs && pane.tabs.is_empty() {
                emptied.push(*id);
            }
        }
        SplitNode::Leaf { .. } => {}
        SplitNode::Split { first, second, .. } => {
            remove_tab_everywhere(first, doc_id, emptied);
            remove_tab_everywhere(second, doc_id, emptied);
        }
    }
}

fn extract_leaf_node(node: SplitNode, target_id: u64) -> (Option<SplitNode>, Option<SplitNode>) {
    match node {
        SplitNode::Leaf { id, .. } if id == target_id => (Some(node), None),
        SplitNode::Leaf { .. } => (None, Some(node)),
        SplitNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let (ext_first, rem_first) = extract_leaf_node(*first, target_id);
            if let Some(ext) = ext_first {
                let remaining = match rem_first {
                    Some(rem) => SplitNode::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(rem),
                        second,
                    },
                    None => *second,
                };
                return (Some(ext), Some(remaining));
            }
            let first_restored = rem_first.expect("first branch preserved when nothing extracted");
            let (ext_second, rem_second) = extract_leaf_node(*second, target_id);
            if let Some(ext) = ext_second {
                let remaining = match rem_second {
                    Some(rem) => SplitNode::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(first_restored),
                        second: Box::new(rem),
                    },
                    None => first_restored,
                };
                return (Some(ext), Some(remaining));
            }
            let second_restored =
                rem_second.expect("second branch preserved when nothing extracted");
            (
                None,
                Some(SplitNode::Split {
                    id,
                    axis,
                    ratio,
                    first: Box::new(first_restored),
                    second: Box::new(second_restored),
                }),
            )
        }
    }
}

fn insert_beside_node(
    node: SplitNode,
    target_id: u64,
    split_id: u64,
    inserted: SplitNode,
    zone: DropZone,
) -> (SplitNode, bool) {
    match node {
        SplitNode::Leaf { id, .. } if id == target_id => {
            let (axis, inserted_first) = match zone {
                DropZone::Left => (SplitAxis::Horizontal, true),
                DropZone::Right | DropZone::Center => (SplitAxis::Horizontal, false),
                DropZone::Top => (SplitAxis::Vertical, true),
                DropZone::Bottom => (SplitAxis::Vertical, false),
            };
            let (first, second) = if inserted_first {
                (inserted, node)
            } else {
                (node, inserted)
            };
            (
                SplitNode::Split {
                    id: split_id,
                    axis,
                    ratio: 0.5,
                    first: Box::new(first),
                    second: Box::new(second),
                },
                true,
            )
        }
        SplitNode::Leaf { .. } => (node, false),
        SplitNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let (new_first, done_first) =
                insert_beside_node(*first, target_id, split_id, inserted.clone(), zone);
            if done_first {
                return (
                    SplitNode::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(new_first),
                        second,
                    },
                    true,
                );
            }
            let (new_second, done_second) =
                insert_beside_node(*second, target_id, split_id, inserted, zone);
            (
                SplitNode::Split {
                    id,
                    axis,
                    ratio,
                    first: Box::new(new_first),
                    second: Box::new(new_second),
                },
                done_second,
            )
        }
    }
}

fn update_split_ratio(node: &mut SplitNode, target_split_id: u64, new_ratio: f32) {
    match node {
        SplitNode::Leaf { .. } => {}
        SplitNode::Split {
            id,
            ratio,
            first,
            second,
            ..
        } => {
            if *id == target_split_id {
                *ratio = new_ratio;
            } else {
                update_split_ratio(first, target_split_id, new_ratio);
                update_split_ratio(second, target_split_id, new_ratio);
            }
        }
    }
}

fn collect_geometry(
    node: &SplitNode,
    bounds: Rect,
    panes: &mut Vec<PaneRect>,
    splitters: &mut Vec<SplitterRect>,
) {
    match node {
        SplitNode::Leaf { id, content } => {
            panes.push(PaneRect {
                pane_id: *id,
                is_editor: matches!(content, PaneContent::Editor(_)),
                rect: bounds,
            });
        }
        SplitNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let ratio = ratio.clamp(0.10, 0.90);
            match axis {
                SplitAxis::Horizontal => {
                    let usable_w = (bounds.width() - SPLITTER_THICKNESS).max(0.0);
                    let first_w = (usable_w * ratio).round();
                    let first_rect =
                        Rect::from_min_size(bounds.min, Vec2::new(first_w, bounds.height()));
                    let splitter_rect = Rect::from_min_size(
                        Pos2::new(first_rect.right(), bounds.top()),
                        Vec2::new(SPLITTER_THICKNESS, bounds.height()),
                    );
                    let second_rect = Rect::from_min_max(
                        Pos2::new(splitter_rect.right(), bounds.top()),
                        bounds.max,
                    );
                    splitters.push(SplitterRect {
                        split_id: *id,
                        axis: *axis,
                        rect: splitter_rect,
                        parent_rect: bounds,
                    });
                    collect_geometry(first, first_rect, panes, splitters);
                    collect_geometry(second, second_rect, panes, splitters);
                }
                SplitAxis::Vertical => {
                    let usable_h = (bounds.height() - SPLITTER_THICKNESS).max(0.0);
                    let first_h = (usable_h * ratio).round();
                    let first_rect =
                        Rect::from_min_size(bounds.min, Vec2::new(bounds.width(), first_h));
                    let splitter_rect = Rect::from_min_size(
                        Pos2::new(bounds.left(), first_rect.bottom()),
                        Vec2::new(bounds.width(), SPLITTER_THICKNESS),
                    );
                    let second_rect = Rect::from_min_max(
                        Pos2::new(bounds.left(), splitter_rect.bottom()),
                        bounds.max,
                    );
                    splitters.push(SplitterRect {
                        split_id: *id,
                        axis: *axis,
                        rect: splitter_rect,
                        parent_rect: bounds,
                    });
                    collect_geometry(first, first_rect, panes, splitters);
                    collect_geometry(second, second_rect, panes, splitters);
                }
            }
        }
    }
}

fn serialize_node(
    node: &SplitNode,
    focused_editor: u64,
    doc_to_file_idx: &impl Fn(u64) -> Option<usize>,
    out: &mut String,
) -> bool {
    match node {
        SplitNode::Leaf {
            content: PaneContent::Console,
            ..
        } => {
            out.push('C');
            true
        }
        SplitNode::Leaf {
            id,
            content: PaneContent::Editor(pane),
        } => {
            if *id == focused_editor {
                out.push_str("E*:");
            } else {
                out.push_str("E:");
            }
            let active_idx = doc_to_file_idx(pane.active)
                .map(|i| i as isize)
                .unwrap_or(-1);
            out.push_str(&active_idx.to_string());
            out.push(':');
            let tab_indices: Vec<String> = pane
                .tabs
                .iter()
                .filter_map(|&doc_id| doc_to_file_idx(doc_id).map(|i| i.to_string()))
                .collect();
            out.push_str(&tab_indices.join(","));
            true
        }
        SplitNode::Split {
            axis,
            ratio,
            first,
            second,
            ..
        } => {
            let tag = match axis {
                SplitAxis::Horizontal => 'H',
                SplitAxis::Vertical => 'V',
            };
            let milli = (ratio.clamp(0.10, 0.90) * 1000.0).round() as u32;
            out.push(tag);
            out.push(':');
            out.push_str(&milli.to_string());
            out.push_str(":(");
            if !serialize_node(first, focused_editor, doc_to_file_idx, out) {
                return false;
            }
            out.push('|');
            if !serialize_node(second, focused_editor, doc_to_file_idx, out) {
                return false;
            }
            out.push(')');
            true
        }
    }
}

struct SpecParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    next_id: u64,
    focused_editor: Option<u64>,
    file_idx_to_doc: &'a [u64],
}

impl<'a> SpecParser<'a> {
    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "Esperado '{}' em split_layout na posição {}.",
                expected as char, self.pos
            ))
        }
    }

    fn parse_node(&mut self) -> Result<SplitNode, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'C') => {
                self.pos += 1;
                Ok(SplitNode::Leaf {
                    id: self.alloc_id(),
                    content: PaneContent::Console,
                })
            }
            Some(b'E') => self.parse_editor_leaf(),
            Some(b'H') => self.parse_split(SplitAxis::Horizontal),
            Some(b'V') => self.parse_split(SplitAxis::Vertical),
            other => Err(format!(
                "Token inválido em split_layout: {:?}.",
                other.map(|b| b as char)
            )),
        }
    }

    fn parse_editor_leaf(&mut self) -> Result<SplitNode, String> {
        self.expect(b'E')?;
        let is_focused = if self.peek() == Some(b'*') {
            self.pos += 1;
            true
        } else {
            false
        };
        self.expect(b':')?;
        let active_raw = self.read_until(b':')?;
        let active_idx: isize = active_raw
            .parse()
            .map_err(|_| format!("Índice ativo inválido em split_layout: '{active_raw}'."))?;
        self.expect(b':')?;
        let tabs_raw = self.read_while(|b| b.is_ascii_digit() || b == b',');
        let mut tabs = Vec::new();
        if !tabs_raw.is_empty() {
            for part in tabs_raw.split(',') {
                if part.is_empty() {
                    continue;
                }
                let idx: usize = part
                    .parse()
                    .map_err(|_| format!("Índice de aba inválido em split_layout: '{part}'."))?;
                if let Some(&doc_id) = self.file_idx_to_doc.get(idx)
                    && doc_id != 0
                    && !tabs.contains(&doc_id)
                {
                    tabs.push(doc_id);
                }
            }
        }
        let active = if active_idx >= 0 {
            self.file_idx_to_doc
                .get(active_idx as usize)
                .copied()
                .filter(|id| tabs.contains(id))
                .unwrap_or_else(|| tabs.first().copied().unwrap_or(0))
        } else {
            tabs.first().copied().unwrap_or(0)
        };
        let id = self.alloc_id();
        if is_focused && self.focused_editor.is_none() {
            self.focused_editor = Some(id);
        }
        Ok(SplitNode::Leaf {
            id,
            content: PaneContent::Editor(EditorPaneState::new(tabs, active)),
        })
    }

    fn parse_split(&mut self, axis: SplitAxis) -> Result<SplitNode, String> {
        self.pos += 1;
        self.expect(b':')?;
        let milli_raw = self.read_until(b':')?;
        let milli: u32 = milli_raw
            .parse()
            .map_err(|_| format!("Proporção inválida em split_layout: '{milli_raw}'."))?;
        let ratio = (milli as f32 / 1000.0).clamp(0.10, 0.90);
        self.expect(b':')?;
        self.expect(b'(')?;
        let first = self.parse_node()?;
        self.expect(b'|')?;
        let second = self.parse_node()?;
        self.expect(b')')?;
        Ok(SplitNode::Split {
            id: self.alloc_id(),
            axis,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
        })
    }

    fn read_until(&mut self, delim: u8) -> Result<&'a str, String> {
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos] != delim {
            self.pos += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "UTF-8 inválido em split_layout.".to_owned())
    }

    fn read_while(&mut self, pred: impl Fn(u8) -> bool) -> &'a str {
        let start = self.pos;
        while self.pos < self.bytes.len() && pred(self.bytes[self.pos]) {
            self.pos += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("")
    }
}
