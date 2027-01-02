use super::*;

#[test]
fn prefix_fori_expands_with_indentation_mirrored_tabstops_and_cursor() {
    let fori = find_builtin_template("builtin-prefix-fori").expect("fori builtin");
    let source =
        "public class App {\n    void run() {\n        int limitCount = 5;\n        |\n    }\n}\n";
    let expanded = expand_with_marker(&fori, source, None);

    let expected = concat!(
        "for (int index = 0; index < limitCount; index++) {\n",
        "            \n",
        "        }"
    );
    assert_eq!(expanded.text, expected);

    // O cursor final deve cair dentro do corpo do `for`, já com 12 espaços de indentação.
    let expected_cursor = "for (int index = 0; index < limitCount; index++) {\n            ".len();
    assert_eq!(expanded.cursor_offset, expected_cursor);

    // Tabstop `index` deve aparecer 3 vezes e todas as ocorrências devem fatiar exatamente `"index"`.
    let index_group = expanded
        .tabstops
        .iter()
        .find(|group| group.id == "index")
        .expect("index tabstop");
    assert_eq!(index_group.initial_value, "index");
    assert_eq!(index_group.occurrences.len(), 3);
    for occ in &index_group.occurrences {
        assert_eq!(&expanded.text[occ.byte_range.clone()], "index");
    }

    let limit_group = expanded
        .tabstops
        .iter()
        .find(|group| group.id == "limit")
        .expect("limit tabstop");
    assert_eq!(limit_group.initial_value, "limitCount");
    assert_eq!(limit_group.suggestions, vec!["limitCount".to_owned()]);
    assert_eq!(limit_group.occurrences.len(), 1);
}

#[test]
fn prefix_soutv_links_string_label_and_expression_occurrences() {
    let soutv = find_builtin_template("builtin-prefix-soutv").expect("soutv builtin");
    let source = "void test() {\n    String usuario = \"Ana\";\n    |\n}\n";
    let expanded = expand_with_marker(&soutv, source, None);

    assert_eq!(
        expanded.text,
        "System.out.println(\"usuario = \" + usuario);"
    );
    assert_eq!(expanded.cursor_offset, expanded.text.len());

    let var_group = expanded
        .tabstops
        .iter()
        .find(|group| group.id == "var")
        .expect("var tabstop");
    assert_eq!(var_group.occurrences.len(), 2);
    for occ in &var_group.occurrences {
        assert_eq!(&expanded.text[occ.byte_range.clone()], "usuario");
    }
}

#[test]
fn expansion_preserves_tabs_and_crlf_line_endings() {
    let if_tpl = find_builtin_template("builtin-prefix-if").expect("if builtin");
    let source = "void f(boolean ativo) {\r\n\t\t|\r\n}\r\n";
    let expanded = expand_with_marker(&if_tpl, source, None);

    assert_eq!(expanded.text, "if (ativo) {\r\n\t\t    \r\n\t\t}");
}

#[test]
fn parser_supports_literal_dollar_and_rejects_invalid_syntax() {
    let custom = CodeTemplate::new_custom(
        "custom-dollar",
        "price",
        "Texto com cifrão literal",
        TemplateMode::Prefix,
        PostfixContext::Any,
        "String msg = \"$$${amount:100}\";${cursor}",
    );
    let expanded = expand_template(
        &custom,
        TemplateExpandContext {
            source: "",
            cursor_byte: 0,
            base_indent: "",
            postfix_expr: None,
            line_ending: Some("\n"),
        },
    )
    .expect("dollar literal should expand");
    assert_eq!(expanded.text, "String msg = \"$100\";");
    assert_eq!(expanded.tabstops[0].initial_value, "100");

    assert!(parse_template_body("broken ${cursor").is_err());
    assert!(parse_template_body("empty ${}").is_err());
    assert!(parse_template_body("bad ${1abc}").is_err());
    assert!(
        validate_template_syntax("System.out.println(${expr});", TemplateMode::Prefix).is_err()
    );
    assert!(
        validate_template_syntax("System.out.println(${expr});", TemplateMode::Postfix).is_ok()
    );
}
