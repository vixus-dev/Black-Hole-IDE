use super::*;

#[test]
fn utf8_and_utf16_positions_match_ascii_ptbr_crlf_lf_and_emojis() {
    // Linha 0 (CRLF): "ação 🚀 b"
    // 'a'(1) 'ç'(1) 'ã'(1) 'o'(1) ' '(1) '🚀'(2 UTF-16, 4 bytes UTF-8) ' '(1) 'b'(1)
    // Linha 1 (LF): "José\t🦀!"
    let text = "ação 🚀 b\r\nJosé\t🦀!\n";

    // Antes do emoji na linha 0: "ação " -> 5 code units UTF-16
    let rocket_byte = text.find('🚀').unwrap();
    let pos_before_rocket = utf8_byte_to_lsp_position(text, rocket_byte);
    assert_eq!(
        pos_before_rocket,
        LspPosition {
            line: 0,
            character: 5
        }
    );
    assert_eq!(
        lsp_position_to_utf8_byte(text, pos_before_rocket),
        rocket_byte
    );

    // Logo após o emoji (4 bytes UTF-8, 2 code units UTF-16 -> character 7)
    let after_rocket_byte = rocket_byte + '🚀'.len_utf8();
    let pos_after_rocket = utf8_byte_to_lsp_position(text, after_rocket_byte);
    assert_eq!(
        pos_after_rocket,
        LspPosition {
            line: 0,
            character: 7
        }
    );
    assert_eq!(
        lsp_position_to_utf8_byte(text, pos_after_rocket),
        after_rocket_byte
    );

    // Posição no meio do surrogate pair (character 6) deve recuar com segurança para início do emoji
    assert_eq!(
        lsp_position_to_utf8_byte(
            text,
            LspPosition {
                line: 0,
                character: 6
            }
        ),
        rocket_byte
    );

    // Byte apontando para '\r' antes de '\n' deve mapear para fim lógico da linha 0 (9 UTF-16)
    let cr_byte = text.find('\r').unwrap();
    assert_eq!(
        utf8_byte_to_lsp_position(text, cr_byte),
        LspPosition {
            line: 0,
            character: 9
        }
    );

    // Linha 1 com acento + tab + emoji 4-bytes: "José\t🦀!"
    let crab_byte = text.find('🦀').unwrap();
    let pos_crab = utf8_byte_to_lsp_position(text, crab_byte);
    assert_eq!(
        pos_crab,
        LspPosition {
            line: 1,
            character: 5
        }
    );
    assert_eq!(lsp_position_to_utf8_byte(text, pos_crab), crab_byte);

    let excl_byte = text.find('!').unwrap();
    let pos_excl = utf8_byte_to_lsp_position(text, excl_byte);
    assert_eq!(
        pos_excl,
        LspPosition {
            line: 1,
            character: 7
        }
    );
    assert_eq!(lsp_position_to_utf8_byte(text, pos_excl), excl_byte);

    // Conversão com (line, char_col) do editor
    assert_eq!(
        utf8_line_col_to_lsp_position(text, 1, 6),
        LspPosition {
            line: 1,
            character: 7
        }
    );
    assert_eq!(
        lsp_position_to_utf8_line_col(
            text,
            LspPosition {
                line: 1,
                character: 7
            }
        ),
        (1, 6)
    );
}

#[test]
fn utf16_out_of_bounds_and_multi_text_edits_apply_cleanly() {
    let source = "package app;\r\n\r\npublic class Main {\r\n    String s = \"🚀\";\r\n}\r\n";

    // Clamp além do fim do arquivo e além do fim da linha
    assert_eq!(
        lsp_position_to_utf8_byte(
            source,
            LspPosition {
                line: 99,
                character: 10
            }
        ),
        source.len()
    );
    let line0_end = source.find('\r').unwrap();
    assert_eq!(
        lsp_position_to_utf8_byte(
            source,
            LspPosition {
                line: 0,
                character: 500
            }
        ),
        line0_end
    );

    // Simula completion + additionalTextEdits (auto-import no topo)
    let edits = vec![
        LspTextEdit {
            range: LspRange {
                start: LspPosition {
                    line: 1,
                    character: 0,
                },
                end: LspPosition {
                    line: 1,
                    character: 0,
                },
            },
            new_text: "import java.util.List;\r\n".to_owned(),
        },
        LspTextEdit {
            range: LspRange {
                start: LspPosition {
                    line: 3,
                    character: 18,
                },
                end: LspPosition {
                    line: 3,
                    character: 18,
                },
            },
            new_text: "List.of()".to_owned(),
        },
    ];
    let updated = apply_lsp_text_edits(source, &edits);
    assert!(updated.contains("import java.util.List;\r\n"));
    assert!(updated.contains("String s = \"🚀List.of()\";"));
}

#[test]
fn file_uri_roundtrip_handles_spaces_and_accents() {
    let temp = test_root("uri-roundtrip");
    let nested = temp
        .path
        .join("Meus Projetos")
        .join("Ação Java")
        .join("Main.java");
    fs::create_dir_all(nested.parent().unwrap()).unwrap();
    fs::write(&nested, "class Main {}").unwrap();

    let uri = path_to_file_uri(&nested).unwrap();
    assert!(uri.starts_with("file:///"));
    assert!(uri.contains("%20"));
    assert!(!uri.contains(' '));

    let back = file_uri_to_path(&uri).unwrap();
    assert_eq!(back, nested);
}
