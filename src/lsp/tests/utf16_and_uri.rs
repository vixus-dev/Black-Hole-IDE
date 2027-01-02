use super::*;
use crate::lsp::utf16::{Utf16LineIndex, canonical_file_uri_key, try_apply_lsp_text_edits};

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
fn utf16_line_index_and_crlf_line_col_helpers_are_consistent() {
    let text = "primeira 🚀\r\nsegunda ação\nultima";
    let index = Utf16LineIndex::new(text);
    assert_eq!(index.line_count(), 3);

    for (byte_idx, _) in text.char_indices() {
        let pos = index.byte_to_position(text, byte_idx);
        assert_eq!(pos, utf8_byte_to_lsp_position(text, byte_idx));
        let expected_byte = lsp_position_to_utf8_byte(text, pos);
        assert_eq!(index.position_to_byte(text, pos), expected_byte);
    }
    assert_eq!(
        index.byte_to_position(text, text.len()),
        utf8_byte_to_lsp_position(text, text.len())
    );
    assert_eq!(
        index.range_to_utf8_bytes(
            text,
            LspRange {
                start: LspPosition {
                    line: 0,
                    character: 9
                },
                end: LspPosition {
                    line: 1,
                    character: 7
                },
            }
        ),
        lsp_range_to_utf8_bytes(
            text,
            LspRange {
                start: LspPosition {
                    line: 0,
                    character: 9
                },
                end: LspPosition {
                    line: 1,
                    character: 7
                },
            }
        )
    );

    // Linhas com \r\n e \n devem ignorar ambos terminadores
    assert_eq!(utf8_char_col_to_utf16("a🚀b\r\n", 99), 4);
    assert_eq!(utf8_char_col_to_utf16("a🚀b\n", 99), 4);
    assert_eq!(utf16_col_to_utf8_char("a🚀b\r\n", 99), 3);
    assert_eq!(utf16_col_to_utf8_char("a🚀b\n", 99), 3);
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
fn apply_lsp_text_edits_preserves_same_offset_order_and_rejects_overlaps_without_panic() {
    let base = "ab";
    let pos1 = LspPosition {
        line: 0,
        character: 1,
    };
    let same_offset_inserts = vec![
        LspTextEdit {
            range: LspRange {
                start: pos1,
                end: pos1,
            },
            new_text: "1".to_owned(),
        },
        LspTextEdit {
            range: LspRange {
                start: pos1,
                end: pos1,
            },
            new_text: "2".to_owned(),
        },
        LspTextEdit {
            range: LspRange {
                start: pos1,
                end: pos1,
            },
            new_text: "3".to_owned(),
        },
    ];
    assert_eq!(
        try_apply_lsp_text_edits(base, &same_offset_inserts).unwrap(),
        "a123b"
    );
    assert_eq!(apply_lsp_text_edits(base, &same_offset_inserts), "a123b");

    // Inserção adjacente a substituição no mesmo ponto inicial é válida (não sobreposta)
    let adjacent = vec![
        LspTextEdit {
            range: LspRange {
                start: pos1,
                end: pos1,
            },
            new_text: "[".to_owned(),
        },
        LspTextEdit {
            range: LspRange {
                start: pos1,
                end: LspPosition {
                    line: 0,
                    character: 2,
                },
            },
            new_text: "B]".to_owned(),
        },
    ];
    assert_eq!(try_apply_lsp_text_edits(base, &adjacent).unwrap(), "a[B]");

    // Sobreposição parcial não deve dar panic e deve retornar Err em try_apply
    let overlapping = vec![
        LspTextEdit {
            range: LspRange {
                start: LspPosition {
                    line: 0,
                    character: 0,
                },
                end: LspPosition {
                    line: 0,
                    character: 4,
                },
            },
            new_text: "XXXX".to_owned(),
        },
        LspTextEdit {
            range: LspRange {
                start: LspPosition {
                    line: 0,
                    character: 2,
                },
                end: LspPosition {
                    line: 0,
                    character: 5,
                },
            },
            new_text: "YYY".to_owned(),
        },
    ];
    assert!(try_apply_lsp_text_edits("abcdef", &overlapping).is_err());
    assert_eq!(apply_lsp_text_edits("abcdef", &overlapping), "abcdef");

    // Intervalo invertido deve falhar sem panic
    let inverted = vec![LspTextEdit {
        range: LspRange {
            start: LspPosition {
                line: 0,
                character: 4,
            },
            end: LspPosition {
                line: 0,
                character: 1,
            },
        },
        new_text: "Z".to_owned(),
    }];
    assert!(try_apply_lsp_text_edits("abcdef", &inverted).is_err());
    assert_eq!(apply_lsp_text_edits("abcdef", &inverted), "abcdef");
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

#[test]
fn file_uri_windows_normalization_validation_and_canonical_key() {
    // Rejeições universais
    assert!(file_uri_to_path("file://").is_none());
    assert!(file_uri_to_path("file://localhost").is_none());
    assert!(file_uri_to_path("file:///C:/Proj/bad%00.java").is_none());
    assert!(file_uri_to_path("http://example.com/Main.java").is_none());
    assert!(path_to_file_uri(Path::new("src/Main.java")).is_err());
    assert!(path_to_file_uri(Path::new("Main.java")).is_err());

    #[cfg(windows)]
    {
        let expected = PathBuf::from(r"C:\Users\Dev\Proj\Main.java");
        assert_eq!(
            file_uri_to_path("file:///c%3A/Users/Dev/Proj/Main.java").unwrap(),
            expected
        );
        assert_eq!(
            file_uri_to_path("file:/C:/Users/Dev/Proj/Main.java").unwrap(),
            expected
        );
        assert_eq!(
            file_uri_to_path("file:/c:/Users/Dev/Proj/Main.java").unwrap(),
            expected
        );
        assert_eq!(
            file_uri_to_path("file://LOCALHOST/c:/Users/Dev/Proj/Main.java").unwrap(),
            expected
        );
        assert_eq!(
            file_uri_to_path("file:///c:/Users/Dev/Proj/Main.java?version=1#L12").unwrap(),
            expected
        );
        // Caminho relativo ao drive (C:foo) ou sem drive (\foo) rejeitado no Windows
        assert!(path_to_file_uri(Path::new("C:relative.java")).is_err());
        assert!(path_to_file_uri(Path::new(r"\no-drive\Main.java")).is_err());
        // Drive minúsculo normalizado para maiúsculo e ':' interno codificado
        let uri = path_to_file_uri(Path::new(r"c:\proj\a:b.java")).unwrap();
        assert_eq!(uri, "file:///C:/proj/a%3Ab.java");
    }

    // Chave canônica unifica %3A vs :, file:/ vs file:///, localhost, query/fragment, case e barras finais
    let base_key = canonical_file_uri_key("file:///C:/Users/Dev/Proj");
    assert_eq!(
        canonical_file_uri_key("file:///c%3A/Users/Dev/Proj/"),
        base_key
    );
    assert_eq!(
        canonical_file_uri_key("file:/C:/Users/Dev/Proj//"),
        base_key
    );
    assert_eq!(
        canonical_file_uri_key("file:/c%3a/Users/Dev/Proj"),
        base_key
    );
    assert_eq!(
        canonical_file_uri_key("file://LOCALHOST/c:/Users/Dev/Proj?v=2#frag"),
        base_key
    );
    assert_eq!(
        canonical_file_uri_key("FILE:///C:/Users/Dev/Proj/"),
        base_key
    );
}
