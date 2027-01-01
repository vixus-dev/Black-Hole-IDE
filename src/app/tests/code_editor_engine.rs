use crate::app::code_editor::{
    CodeEditorEngine,
    buffer::{LineCol, LineIndex, floor_char_boundary},
    cursor::{CursorSelection, EditorViewKey, NavMove, ScrollState},
};
use crate::documents::Document;
use std::time::{Duration, Instant};

#[test]
fn line_index_handles_ascii_crlf_ptbr_emojis_and_10k_lines() {
    let empty = LineIndex::build("", 1);
    assert_eq!(empty.line_count(), 1);
    assert_eq!(empty.line_str("", 0), "");
    assert_eq!(empty.byte_to_line_col("", 0), LineCol::new(0, 0));
    assert_eq!(empty.line_col_to_byte("", LineCol::new(5, 9)), 0);

    let sample = "ação 🚀!\r\nçãõ 😀 fim\n";
    let idx = LineIndex::build(sample, 1);
    assert_eq!(idx.line_count(), 3);
    assert_eq!(idx.line_str(sample, 0), "ação 🚀!");
    assert_eq!(idx.line_str(sample, 1), "çãõ 😀 fim");
    assert_eq!(idx.line_str(sample, 2), "");
    assert_eq!(idx.line_char_len(0), 7);
    assert_eq!(idx.line_char_len(1), 9);
    assert_eq!(idx.max_line_chars(), 9);

    // Mid-codepoint byte offsets must snap safely without panic.
    let rocket_byte = sample.find('🚀').unwrap();
    let snapped = floor_char_boundary(sample, rocket_byte + 2);
    assert_eq!(snapped, rocket_byte);
    assert_eq!(
        idx.byte_to_line_col(sample, rocket_byte + 2),
        LineCol::new(0, 5)
    );

    // Round-trip every valid char index and (line, col).
    for (char_i, (byte_i, _)) in sample.char_indices().enumerate() {
        let lc = idx.byte_to_line_col(sample, byte_i);
        assert_eq!(idx.char_idx_to_byte(sample, char_i), byte_i);
        assert_eq!(idx.byte_to_char_idx(sample, byte_i), char_i);
        assert_eq!(idx.char_idx_to_line_col(sample, char_i), lc);
        if sample[byte_i..]
            .chars()
            .next()
            .is_some_and(|c| c != '\r' && c != '\n')
        {
            assert_eq!(idx.line_col_to_byte(sample, lc), byte_i);
            assert_eq!(idx.line_col_to_char_idx(sample, lc), char_i);
        }
    }

    // 10,500 lines + incremental edit equivalence vs full rebuild.
    let mut big = String::with_capacity(320_000);
    for i in 0..10_500 {
        if i == 5_000 {
            big.push_str("linha ação 🚀 5000\r\n");
        } else {
            big.push_str(&format!("linha_{i:05} = {i};\n"));
        }
    }
    let mut doc = Document::sample(10, "Big.java", big);
    let mut inc = LineIndex::build(&doc.text, doc.revision);
    assert_eq!(inc.line_count(), 10_501);
    assert_eq!(inc.line_str(&doc.text, 5_000), "linha ação 🚀 5000");

    let edit_start = inc.line_range(&doc.text, 5_000).unwrap().start;
    let insert = "nova_linha_1 🚀\nnova_linha_2 çã\n";
    let rev = doc.replace_text_range(edit_start..edit_start, insert);
    inc.apply_edit(&doc.text, rev, edit_start, 0, insert.len());
    let full = LineIndex::build(&doc.text, rev);
    assert_eq!(inc.line_count(), full.line_count());
    assert_eq!(inc.max_line_chars(), full.max_line_chars());
    assert_eq!(
        inc.line_str(&doc.text, 5_000),
        full.line_str(&doc.text, 5_000)
    );
    assert_eq!(
        inc.line_str(&doc.text, 5_002),
        full.line_str(&doc.text, 5_002)
    );

    // Delete across multiple lines including the longest line.
    let del_start = inc.line_range(&doc.text, 5_000).unwrap().start;
    let del_end = inc.line_full_range(&doc.text, 5_002).unwrap().end;
    let rev2 = doc.replace_text_range(del_start..del_end, "");
    inc.apply_edit(&doc.text, rev2, del_start, del_end - del_start, 0);
    let full2 = LineIndex::build(&doc.text, rev2);
    assert_eq!(inc.line_count(), full2.line_count());
    assert_eq!(inc.max_line_chars(), full2.max_line_chars());
    assert_eq!(
        inc.line_str(&doc.text, 5_000),
        full2.line_str(&doc.text, 5_000)
    );
}

#[test]
fn navigation_selection_and_editing_preserve_invariants_and_revision() {
    let mut doc = Document::sample(
        1,
        "Main.java",
        "    alpha_beta ação 🚀\nhi\n    gamma_delta",
    );
    let mut engine = CodeEditorEngine::new();
    let key = EditorViewKey::new(1, doc.id);
    let t0 = Instant::now();
    let initial_rev = doc.revision;

    // Smart Home toggles between first non-whitespace (col 4) and column 0.
    let line0_end = engine
        .ensure_doc_index(&doc)
        .line_range(&doc.text, 0)
        .unwrap()
        .end;
    engine.set_cursor(key, &doc, CursorSelection::collapsed(line0_end));
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(0, 21));

    engine.navigate(
        key,
        &doc,
        NavMove::Home {
            extend: false,
            smart: true,
        },
    );
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(0, 4));
    engine.navigate(
        key,
        &doc,
        NavMove::Home {
            extend: false,
            smart: true,
        },
    );
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(0, 0));
    engine.navigate(key, &doc, NavMove::End { extend: false });
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(0, 21));

    // Preferred column preserved across short middle line ("hi").
    engine.navigate(key, &doc, NavMove::Down { extend: false });
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(1, 2));
    engine.navigate(key, &doc, NavMove::Down { extend: false });
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(2, 15));
    engine.navigate(key, &doc, NavMove::Up { extend: false });
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(1, 2));
    engine.navigate(key, &doc, NavMove::Up { extend: false });
    assert_eq!(engine.cursor_line_col(key, &doc), LineCol::new(0, 21));

    // Navigation does not bump revision.
    assert_eq!(doc.revision, initial_rev);

    // Word navigation, Shift selection, double-click word, triple-click line, Ctrl+A.
    engine.navigate(key, &doc, NavMove::DocStart { extend: false });
    engine.navigate(key, &doc, NavMove::WordRight { extend: true });
    assert_eq!(engine.selected_text(key, &doc), Some("    alpha_beta"));
    engine.navigate(key, &doc, NavMove::Left { extend: false });
    assert!(engine.view(key).unwrap().selection.is_empty());

    let acao_offset = doc.text.find("ação").unwrap() + 1;
    engine.select_word_at(key, &doc, acao_offset);
    assert_eq!(engine.selected_text(key, &doc), Some("ação"));

    engine.select_line_at(key, &doc, acao_offset);
    assert_eq!(
        engine.selected_text(key, &doc),
        Some("    alpha_beta ação 🚀\n")
    );

    engine.select_all(key, &doc);
    assert_eq!(engine.selected_text(key, &doc), Some(doc.text.as_str()));

    // PageUp / PageDown + ScrollState persistence.
    engine.navigate(key, &doc, NavMove::DocStart { extend: false });
    engine.navigate(
        key,
        &doc,
        NavMove::PageDown {
            extend: false,
            viewport_lines: 2,
        },
    );
    assert_eq!(engine.cursor_line_col(key, &doc).line, 2);
    engine.navigate(
        key,
        &doc,
        NavMove::PageUp {
            extend: false,
            viewport_lines: 2,
        },
    );
    assert_eq!(engine.cursor_line_col(key, &doc).line, 0);
    engine.set_scroll(
        key,
        &doc,
        ScrollState {
            first_visible_line: 1,
            offset_x: 12.5,
            offset_y: 22.0,
        },
    );
    assert_eq!(engine.view(key).unwrap().scroll.first_visible_line, 1);

    // Editing operations + revision bumps.
    engine.navigate(key, &doc, NavMove::DocStart { extend: false });
    assert!(engine.insert_text(key, &mut doc, "// ", t0));
    assert!(doc.text.starts_with("//     alpha_beta"));
    assert_eq!(doc.revision, initial_rev + 1);

    assert!(engine.delete_word_forward(key, &mut doc, t0));
    assert!(engine.backspace(key, &mut doc, t0));
    assert!(engine.delete(key, &mut doc, t0));
    assert!(engine.insert_newline(key, &mut doc, t0));
    assert!(engine.indent(key, &mut doc, t0));
    assert!(engine.unindent(key, &mut doc, t0));

    // Multiline Tab / Shift+Tab.
    engine.select_all(key, &doc);
    let before_indent = doc.text.clone();
    assert!(engine.indent(key, &mut doc, t0));
    assert_ne!(doc.text, before_indent);
    assert!(engine.unindent(key, &mut doc, t0));
    assert_eq!(doc.text, before_indent);
}

#[test]
fn undo_redo_coalesces_typing_restores_selection_and_tracks_dirty() {
    let mut doc = Document::sample(2, "Notes.txt", "olá");
    let mut engine = CodeEditorEngine::new();
    let key = EditorViewKey::new(1, doc.id);
    let t0 = Instant::now();

    assert!(!doc.is_dirty());
    engine.set_cursor(key, &doc, CursorSelection::collapsed(doc.text.len()));

    // Continuous typing within coalesce window (800ms) -> 1 undo group.
    engine.insert_text(key, &mut doc, " ", t0);
    engine.insert_text(key, &mut doc, "🚀", t0 + Duration::from_millis(120));
    engine.insert_text(key, &mut doc, "!", t0 + Duration::from_millis(250));
    assert_eq!(doc.text, "olá 🚀!");
    assert!(doc.is_dirty());
    assert_eq!(engine.history(doc.id).unwrap().undo_len(), 1);

    // Pause > 800ms starts a second undo group.
    engine.insert_text(key, &mut doc, " ok", t0 + Duration::from_millis(1200));
    assert_eq!(doc.text, "olá 🚀! ok");
    assert_eq!(engine.history(doc.id).unwrap().undo_len(), 2);

    // Mid-UTF-8 offset snaps safely; selecting full "olá" (4 bytes) works cleanly.
    engine.set_cursor(key, &doc, CursorSelection::new(0, 3));
    assert_eq!(engine.selected_text(key, &doc), Some("ol"));

    let ola_bytes = "olá".len();
    engine.set_cursor(key, &doc, CursorSelection::new(0, ola_bytes));
    engine.replace_selection(
        key,
        &mut doc,
        "bom\ndia",
        false,
        t0 + Duration::from_millis(1300),
    );
    assert_eq!(doc.text, "bom\ndia 🚀! ok");
    assert!(engine.undo(key, &mut doc));
    assert_eq!(doc.text, "olá 🚀! ok");
    assert_eq!(
        engine.view(key).unwrap().selection,
        CursorSelection::new(0, ola_bytes)
    );

    assert!(engine.redo(key, &mut doc));
    assert_eq!(doc.text, "bom\ndia 🚀! ok");
    assert_eq!(
        engine.view(key).unwrap().selection,
        CursorSelection::collapsed("bom\ndia".len())
    );

    // Undoing all edits restores clean baseline (`is_dirty() == false`).
    assert!(engine.undo(key, &mut doc));
    assert!(engine.undo(key, &mut doc));
    assert!(engine.undo(key, &mut doc));
    assert_eq!(doc.text, "olá");
    assert!(!doc.is_dirty());
    assert!(!engine.undo(key, &mut doc));

    // Redo then branch with a new edit clears redo stack.
    assert!(engine.redo(key, &mut doc));
    assert!(engine.history(doc.id).unwrap().can_redo());
    engine.insert_text(key, &mut doc, "x", t0 + Duration::from_millis(3000));
    assert!(!engine.history(doc.id).unwrap().can_redo());
}

#[test]
fn multi_split_syncs_cursors_and_selections_safely_across_utf8_edits() {
    let mut doc = Document::sample(3, "Shared.java", "int a = 1;\n// ação 🚀\nint b = 2;");
    let mut engine = CodeEditorEngine::new();
    let pane_a = EditorViewKey::new(10, doc.id);
    let pane_b = EditorViewKey::new(20, doc.id);
    let t0 = Instant::now();

    // Pane A points at line 0; Pane B selects "🚀" and "b" on later lines.
    engine.set_cursor(pane_a, &doc, CursorSelection::collapsed(0));
    let b_pos = doc.text.find("int b").unwrap();
    engine.set_cursor(pane_b, &doc, CursorSelection::new(b_pos, b_pos + 5));

    // Insert at top in Pane A -> Pane B's selection shifts forward cleanly.
    let prefix = "// header\n";
    engine.insert_text(pane_a, &mut doc, prefix, t0);
    let shifted_b = engine.view(pane_b).unwrap().selection;
    assert_eq!(&doc.text[shifted_b.range()], "int b");

    // Delete overlapping range containing emoji in Pane A while Pane B has selection inside it.
    let acao_pos = doc.text.find("ação").unwrap();
    let rocket_end = doc.text.find("🚀").unwrap() + "🚀".len();
    engine.set_cursor(pane_b, &doc, CursorSelection::new(acao_pos, rocket_end));
    engine.set_cursor(pane_a, &doc, CursorSelection::new(acao_pos, rocket_end));
    engine.replace_selection(pane_a, &mut doc, "ç", false, t0);

    let after_b = engine.view(pane_b).unwrap().selection;
    assert!(doc.text.is_char_boundary(after_b.anchor));
    assert!(doc.text.is_char_boundary(after_b.head));
    assert!(after_b.end() <= doc.text.len());

    // Undo in Pane A also keeps Pane B valid on UTF-8 boundaries.
    assert!(engine.undo(pane_a, &mut doc));
    let after_undo_b = engine.view(pane_b).unwrap().selection;
    assert!(doc.text.is_char_boundary(after_undo_b.anchor));
    assert!(doc.text.is_char_boundary(after_undo_b.head));
}
