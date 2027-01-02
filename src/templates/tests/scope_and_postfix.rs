use super::*;

#[test]
fn postfix_triggers_and_expansions_rewrite_expression_before_dot() {
    // Caso 1: `total.fori`
    let src_fori = "void demo(int total) {\n    total.fori|\n}\n";
    let caret_fori = src_fori.find('|').unwrap();
    let clean_fori = src_fori.replace('|', "");
    let trig_fori = extract_postfix_trigger(&clean_fori, caret_fori).expect("postfix trigger");
    assert_eq!(trig_fori.expr, "total");
    assert_eq!(trig_fori.expr_kind, PostfixExprKind::Numeric);
    assert_eq!(trig_fori.shortcut_prefix, "fori");
    assert_eq!(trig_fori.base_indent, "    ");
    assert_eq!(&clean_fori[trig_fori.replace_range.clone()], "total.fori");

    let tpl_fori = find_builtin_template("builtin-postfix-fori").unwrap();
    let exp_fori = expand_template(
        &tpl_fori,
        TemplateExpandContext {
            source: &clean_fori,
            cursor_byte: trig_fori.replace_range.start,
            base_indent: &trig_fori.base_indent,
            postfix_expr: Some(&trig_fori.expr),
            line_ending: None,
        },
    )
    .unwrap();
    assert_eq!(
        exp_fori.text,
        "for (int index = 0; index < total; index++) {\n        \n    }"
    );

    // Caso 2: `lista.for` com inferência de elemento de `List<Customer>`
    let src_for = "void demo(List<Customer> customers) {\n        customers.for|\n}\n";
    let caret_for = src_for.find('|').unwrap();
    let clean_for = src_for.replace('|', "");
    let trig_for = extract_postfix_trigger(&clean_for, caret_for).expect("postfix trigger");
    assert_eq!(trig_for.expr, "customers");
    assert_eq!(trig_for.expr_kind, PostfixExprKind::IterableOrArray);
    let tpl_for = find_builtin_template("builtin-postfix-for").unwrap();
    let exp_for = expand_template(
        &tpl_for,
        TemplateExpandContext {
            source: &clean_for,
            cursor_byte: trig_for.replace_range.start,
            base_indent: &trig_for.base_indent,
            postfix_expr: Some(&trig_for.expr),
            line_ending: None,
        },
    )
    .unwrap();
    assert_eq!(
        exp_for.text,
        "for (Customer customer : customers) {\n            \n        }"
    );

    // Caso 3: `obj.ifn`
    let src_ifn = "void demo(String obj) {\n    obj.ifn|\n}\n";
    let caret_ifn = src_ifn.find('|').unwrap();
    let clean_ifn = src_ifn.replace('|', "");
    let trig_ifn = extract_postfix_trigger(&clean_ifn, caret_ifn).expect("postfix trigger");
    assert_eq!(trig_ifn.expr, "obj");
    assert_eq!(trig_ifn.expr_kind, PostfixExprKind::Reference);
    let tpl_ifn = find_builtin_template("builtin-postfix-ifn").unwrap();
    let exp_ifn = expand_template(
        &tpl_ifn,
        TemplateExpandContext {
            source: &clean_ifn,
            cursor_byte: trig_ifn.replace_range.start,
            base_indent: &trig_ifn.base_indent,
            postfix_expr: Some(&trig_ifn.expr),
            line_ending: None,
        },
    )
    .unwrap();
    assert_eq!(exp_ifn.text, "if (obj == null) {\n        \n    }");
}

#[test]
fn postfix_trigger_handles_chained_calls_strings_brackets_and_ignores_comments() {
    let chained = "    map.get(\"a.b\").ifn";
    let trig = extract_postfix_trigger(chained, chained.len()).expect("chained postfix");
    assert_eq!(trig.expr, "map.get(\"a.b\")");
    assert_eq!(trig.shortcut_prefix, "ifn");

    let indexed = "    matrix[i + 1].sout";
    let trig_idx = extract_postfix_trigger(indexed, indexed.len()).expect("indexed postfix");
    assert_eq!(trig_idx.expr, "matrix[i + 1]");

    let parenthesized = "    (a + b).par";
    let trig_par =
        extract_postfix_trigger(parenthesized, parenthesized.len()).expect("par postfix");
    assert_eq!(trig_par.expr, "(a + b)");

    let new_ctor = "    new ArrayList<String>().var";
    let trig_new = extract_postfix_trigger(new_ctor, new_ctor.len()).expect("new postfix");
    assert_eq!(trig_new.expr, "new ArrayList<String>()");
    assert_eq!(trig_new.expr_kind, PostfixExprKind::IterableOrArray);

    let after_dot = "    lista.";
    let trig_dot =
        extract_postfix_trigger(after_dot, after_dot.len()).expect("empty prefix after dot");
    assert_eq!(trig_dot.expr, "lista");
    assert_eq!(trig_dot.shortcut_prefix, "");

    assert!(extract_postfix_trigger("    // lista.for", 16).is_none());
    assert!(extract_postfix_trigger("    String s = \"lista.for", 25).is_none());
    assert!(extract_postfix_trigger("    .for", 8).is_none());
    assert!(extract_prefix_trigger("    lista.for", 13).is_none());
    assert_eq!(
        extract_prefix_trigger("    sys", 7).map(|t| t.prefix),
        Some("sys".to_owned())
    );
}

#[test]
fn postfix_catalog_filters_by_inferred_expression_kind() {
    let catalog = TemplateCatalog::from_defaults();

    let numeric: Vec<String> = catalog
        .matching_postfix("", PostfixExprKind::Numeric)
        .into_iter()
        .map(|t| t.shortcut)
        .collect();
    assert!(numeric.contains(&"fori".to_owned()));
    assert!(numeric.contains(&"forr".to_owned()));
    assert!(numeric.contains(&"sout".to_owned()));
    assert!(!numeric.contains(&"for".to_owned()));
    assert!(!numeric.contains(&"ifn".to_owned()));

    let iterable: Vec<String> = catalog
        .matching_postfix("", PostfixExprKind::IterableOrArray)
        .into_iter()
        .map(|t| t.shortcut)
        .collect();
    assert!(iterable.contains(&"for".to_owned()));
    assert!(iterable.contains(&"ifn".to_owned()));
    assert!(!iterable.contains(&"fori".to_owned()));
}

#[test]
fn scope_prioritizes_last_cited_or_declared_compatible_variable_and_ignores_closed_blocks() {
    let source = concat!(
        "class Demo {\n",
        "    private int fieldCount = 99;\n",
        "    void process(int paramLimit, List<String> nomes) {\n",
        "        int firstCount = 10;\n",
        "        int secondCount = 20;\n",
        "        if (secondCount > 0) {\n",
        "            int closedTemp = 5;\n",
        "            System.out.println(closedTemp);\n",
        "        }\n",
        "        var items = new ArrayList<Order>();\n",
        "        System.out.println(firstCount);\n",
        "        |\n",
        "    }\n",
        "}\n",
    );
    let caret = source.find('|').unwrap();
    let clean = source.replace('|', "");
    let scope = analyze_scope(&clean, caret);

    // `closedTemp` pertence a bloco já fechado e não pode vazar.
    assert!(scope.find_variable("closedTemp").is_none());

    // `firstCount` foi citado por último após `secondCount`, portanto deve vir antes de `secondCount` e `paramLimit`.
    let int_candidates = scope.candidates_for(&["int".to_owned(), "long".to_owned()]);
    assert_eq!(
        int_candidates,
        vec![
            "firstCount".to_owned(),
            "secondCount".to_owned(),
            "paramLimit".to_owned(),
            "fieldCount".to_owned(),
        ]
    );

    // `items` foi declarado depois de `nomes`, então lidera os iteráveis; `foreach` deve inferir `Order item`.
    let iter_candidates = scope.candidates_for(&["Iterable".to_owned(), "array".to_owned()]);
    assert_eq!(
        iter_candidates,
        vec!["items".to_owned(), "nomes".to_owned()]
    );

    let foreach = find_builtin_template("builtin-prefix-foreach").unwrap();
    let expanded = expand_with_marker(&foreach, source, None);
    assert_eq!(
        expanded.text,
        "for (Order item : items) {\n            \n        }"
    );
}
