use super::*;
#[test]
fn source_items_retain_native_payload_order_attributes_and_macro_origins() {
    let tree=Declarations::parse("`define V(x) ((x)+1)\ntypedef logic[3:0]T;(* keep=1 *) T g[2]=`V(5);module M;endmodule function automatic int f();return 1;endfunction",Path::new("source-items.sv")).unwrap();
    assert_eq!(tree.source_items.len(), 4);
    let SourceItemKind::Declaration(alias) = tree.source_items[0].kind else {
        panic!()
    };
    assert!(matches!(
        tree.body_item(alias).kind,
        BodyItemKind::TypeAlias(_)
    ));
    let SourceItemKind::Declaration(global) = tree.source_items[1].kind else {
        panic!()
    };
    let BodyItemKind::Data(data) = tree.body_item(global).kind else {
        panic!()
    };
    let DataDeclaration::Variables(data) = tree.data_declaration(data) else {
        panic!()
    };
    assert_eq!(data.variables[0].name.spelling, "g");
    assert_eq!(data.variables[0].dimensions.len(), 1);
    assert!(
        tree.token_text(tree.source_items[1].tokens)
            .starts_with("(* keep=1 *)")
    );
    let value = tree.expression(data.variables[0].value.unwrap());
    assert!(
        tree.tokens[value.tokens.range()]
            .iter()
            .any(|token| token.origin.expansion.is_some())
    );
    let SourceItemKind::Unit(unit) = tree.source_items[2].kind else {
        panic!()
    };
    assert_eq!(tree.source_unit(unit).name.spelling, "M");
    assert_eq!(
        tree.all_units()
            .map(|unit| unit.name.spelling.as_str())
            .collect::<Vec<_>>(),
        ["M"]
    );
    let SourceItemKind::Declaration(function) = tree.source_items[3].kind else {
        panic!()
    };
    assert!(matches!(
        tree.body_item(function).kind,
        BodyItemKind::Subroutine(_)
    ));
}
#[test]
fn opaque_source_scopes_keep_metadata_without_leaking_global_declarations() {
    let tree=Declarations::parse("class C;int member;typedef int T;function void method();endfunction endclass:C int g=1;module M;endmodule",Path::new("source-scopes.sv")).unwrap();
    assert_eq!(tree.source_items.len(), 3);
    let SourceItemKind::Declaration(class) = tree.source_items[0].kind else {
        panic!()
    };
    assert!(
        matches!(&tree.body_item(class).kind,BodyItemKind::Unconverted{category,..} if category=="class")
    );
    assert!(
        tree.token_text(tree.source_items[0].tokens)
            .ends_with("endclass:C")
    );
    assert_eq!(tree.data_declarations.len(), 1);
    assert_eq!(tree.type_aliases.len(), 1);
    assert_eq!(tree.subroutines.len(), 1);
}
#[test]
fn source_declarations_reject_partial_ranges_and_preserve_prototype_boundaries() {
    for source in [
        "int g=",
        "int g[2;module M;endmodule",
        "class C;int member;",
        "bind M N n(;",
    ] {
        assert!(
            Declarations::parse(source, Path::new("bad-source.sv")).is_err(),
            "{source}"
        );
    }
    let tree = Declarations::parse(
        "extern function int f(input int x);int g=1;module M;endmodule",
        Path::new("source-prototype.sv"),
    )
    .unwrap();
    assert_eq!(tree.source_items.len(), 3);
    assert!(tree.subroutines[0].prototype);
    assert!(
        tree.token_text(tree.source_items[0].tokens)
            .starts_with("extern function")
    );
}
#[test]
fn deep_source_scopes_and_global_expression_clone_and_drop_on_the_default_stack() {
    let source = format!(
        "{}{}int g={}1{};module M;endmodule",
        "class C;".repeat(10_000),
        "endclass ".repeat(10_000),
        "(".repeat(10_000),
        ")".repeat(10_000)
    );
    let tree = Declarations::parse(&source, Path::new("deep-source.sv")).unwrap();
    assert_eq!(tree.source_items.len(), 3);
    assert_eq!(tree.data_declarations.len(), 1);
    let copy = tree.clone();
    drop(tree);
    drop(copy);
}

#[test]
fn covergroup_sampling_header_does_not_consume_the_next_global_function() {
    let tree=Declarations::parse("covergroup cg with function sample(int x);coverpoint x;endgroup function int f();return 1;endfunction",Path::new("source-sampling.sv")).unwrap();
    assert_eq!(tree.source_items.len(), 2);
    let SourceItemKind::Declaration(covergroup) = tree.source_items[0].kind else {
        panic!()
    };
    let BodyItemKind::Covergroup(covergroup) = tree.body_item(covergroup).kind else {
        panic!()
    };
    assert!(matches!(
        &tree.covergroup(covergroup).kind,
        CovergroupKind::Declared { ports: None, event: Some(CoverageEvent::Sample(formals)) }
            if formals.len() == 1
    ));
    assert_eq!(tree.subroutines.len(), 1);
    assert_eq!(tree.subroutines[0].name.spelling, "f");
}

/// Select expressions and bins nest and repeat without native recursion:
/// 10,000 nested select groups, a 10,000-term `&&` chain and 10,000 bins
/// parse, clone and drop on the default stack.
#[test]
fn deep_and_long_covergroup_bodies_clone_and_drop_on_the_default_stack() {
    let cross = |select: String| {
        format!("covergroup cg;cross a,b{{bins s={select};}}endgroup module M;endmodule")
    };
    let nested = cross(format!(
        "{}binsof(a){}",
        "(".repeat(10_000),
        ")".repeat(10_000)
    ));
    let chain = cross(format!("{}binsof(b)", "binsof(a)&&".repeat(10_000)));
    let bins = format!(
        "covergroup cg;coverpoint x{{{}}}endgroup module M;endmodule",
        (0..10_000)
            .map(|index| format!("bins b{index}={{{index}}};"))
            .collect::<String>()
    );
    for (source, selects, items) in [(nested, 10_001, 1), (chain, 20_001, 1), (bins, 0, 10_000)] {
        let tree = Declarations::parse(&source, Path::new("deep-coverage.sv")).unwrap();
        assert_eq!(tree.coverage_selects.len(), selects);
        let count = match &tree.covergroups[0].items[0] {
            CoverageItem::Coverpoint(point) => point.items.len(),
            CoverageItem::Cross(cross) => cross.body_items.len(),
            CoverageItem::Option(_) => panic!(),
        };
        assert_eq!(count, items);
        let copy = tree.clone();
        drop(tree);
        drop(copy);
    }
}

#[test]
fn execution_trivia_keeps_origins_and_original_spelling() {
    let path = Path::new("input.sv");
    let code = format!(
        r#"/* {} */
     `line 42 "generated.sv" 0
     `timescale 1ns/1ps
     module M;
         wire \escaped.name  = 1 /* λ */ + 2;
         string msg = "/* `define */"; // `resetall
     endmodule
"#,
        "abc".repeat(12000)
    )
    .replace('\n', "\r\n");
    let full = Declarations::parse(&code, path).unwrap();
    let small = Declarations::parse_for_execution(&code, path, |_| true)
        .unwrap()
        .unwrap();
    assert!(full.contiguous_text().is_none());
    assert_eq!(small.contiguous_text().unwrap().as_ref(), code);
    assert!(small.tokens.len() < full.tokens.len());
    let mut indexed = Declarations::parse_indexed(&code, path, |tokens| {
        assert!(tokens.iter().eq(small.token_slice().iter()));
        true
    })
    .unwrap()
    .unwrap();
    assert!(indexed.tokens.is_empty());
    assert!(indexed.token_slice().iter().eq(small.token_slice().iter()));
    let count = indexed.token_slice().len();
    assert_eq!(
        indexed.token_text(TokenRange {
            start: 0,
            end: count
        }),
        code
    );
    assert_eq!(
        indexed.token_text(TokenRange {
            start: count,
            end: count
        }),
        ""
    );
    for i in 0..count {
        let range = TokenRange {
            start: i,
            end: i + 1,
        };
        assert_eq!(indexed.token_text(range), small.token_text(range));
        let span = indexed.token_slice().at(i).origin.spelling;
        assert_eq!(
            indexed.sources.logical_location(span),
            small.sources.logical_location(span)
        );
    }
    assert_eq!(
        indexed.token_text(indexed.units[0].tokens),
        small.token_text(small.units[0].tokens)
    );
    indexed.materialize_tokens();
    assert_eq!(indexed.tokens, small.tokens);
    assert!(indexed.token_slice().iter().eq(small.token_slice().iter()));
    assert!(
        full.tokens
            .iter()
            .filter(|t| !t.is_trivia())
            .eq(small.tokens.iter().filter(|t| !t.is_trivia()))
    );
    assert_eq!(full.time_directives.len(), 1);
    assert_eq!(small.time_directives.len(), 1);
    assert_eq!(
        small.token_text(small.units[0].tokens),
        full.token_text(full.units[0].tokens)
    );
    assert_eq!(small.token_text(TokenRange::default()), "");
    assert_eq!(
        small.token_text(TokenRange {
            start: 0,
            end: small.tokens.len()
        }),
        code
    );
    let mut pp = Preprocessor::new(Options::default());
    assert_eq!(pp.parser_tokens(&code, path).unwrap(), full.tokens);
}

#[test]
fn execution_trivia_preserves_eof_and_directive_errors() {
    let path = Path::new("input.sv");
    for tail in [
        "`line 42 \"generated.sv\" 0\nmodule M; wire w; /* no end */\r\n  ",
        "`line 24 \"new.sv\" 0 // error\nmodule M; endmodule",
        "module M;\n`line 123 \"new.sv\" 0\n wire ;\nendmodule",
        "`timescale 1ns/\n",
        "`",
    ] {
        let code = format!("/*{}*/ \n{tail}", "x".repeat(35000));
        let error = Declarations::parse(&code, path).unwrap_err();
        let actual = Declarations::parse_for_execution(&code, path, |_| true).unwrap_err();
        assert_eq!(error.kind, actual.kind);
        assert_eq!(error.to_string(), actual.to_string(), "{tail}");
        let indexed = Declarations::parse_indexed(&code, path, |_| true).unwrap_err();
        assert_eq!(indexed, actual, "{tail}");
    }
}

#[test]
fn execution_trivia_keeps_full_tokens_when_the_stream_can_change() {
    let path = Path::new("input.sv");
    for body in [
        "`define X 3\nmodule T; wire w=`X; endmodule",
        "`begin_keywords \"1364-2001\"\nmodule T; wire logic; endmodule\n`end_keywords",
        "module T; endmodule module Child; endmodule bind T Child u();",
    ] {
        let code = format!("module M; /*{}*/ endmodule\n{body}", "x".repeat(35000));
        let full = Declarations::parse(&code, path).unwrap();
        let tree = Declarations::parse_for_execution(&code, path, |_| true)
            .unwrap()
            .unwrap();
        assert!(tree.contiguous_text().is_none());
        assert_eq!(tree.tokens, full.tokens);
        let indexed = Declarations::parse_indexed(&code, path, |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(indexed.tokens, full.tokens);
    }
}

#[test]
fn borrowed_tokens_preserve_expansion_locations_spelling_and_order() {
    let code = "`define NAME M\nmodule `NAME; /* π */ logic \\signal.with.dots ; endmodule\n";
    let tree = Declarations::parse(code, Path::new("tokens.sv")).unwrap();
    let tokens = tree.token_slice();
    assert_eq!(tokens.len(), tree.tokens.len());
    assert!(!tokens.is_empty());
    assert!(tokens.iter().any(|t| t.origin.expansion.is_some()));
    assert!(
        tokens
            .iter()
            .any(|t| t.identifier() == Some("signal.with.dots"))
    );
    for (index, owned) in tree.tokens.iter().enumerate() {
        let view = tokens.get(index).unwrap();
        assert_eq!(view, tokens.at(index));
        assert_eq!(view.kind, owned.kind);
        assert_eq!(view.text, owned.text);
        assert_eq!(view.origin, owned.origin);
        assert_eq!(view.is_trivia(), owned.is_trivia());
        assert_eq!(view.identifier(), owned.identifier());
    }
    let range = tree.units[0].tokens.range();
    assert!(
        tokens
            .get_range(range.clone())
            .unwrap()
            .rev()
            .map(|t| t.origin)
            .eq(tree.tokens[range].iter().rev().map(|t| t.origin))
    );
    let end = tokens.len();
    assert!(tokens.get(end).is_none());
    assert!(tokens.get_range(end..end).unwrap().next().is_none());
    assert!(tokens.get_range(end..end + 1).is_none());
    assert!(tokens.get_range(end..0).is_none());
}

#[test]
fn indexed_exclusions_check_range_bounds_before_splicing() {
    let path = Path::new("exclude.sv");
    for text in [
        "module A; endmodule",
        "`define NAME A\nmodule `NAME; endmodule",
    ] {
        for invalid in [
            vec![0..1, 1..1],
            vec![0..2, 1..3],
            vec![2..3, 0..1],
            vec![0..1, 1..usize::MAX],
        ] {
            let error = Declarations::parse_indexed_excluding(text, path, |_| invalid).unwrap_err();
            assert_eq!(error.diagnostic.message, "invalid token exclusion range");
        }
    }
}

#[test]
fn indexed_exclusions_preserve_trivia_around_compact_declarations() {
    let path = Path::new("compact.sv");
    let code =
        "module A; endmodule\n/* abc */ module B; broken +; endmodule\n// end\nmodule C; endmodule";
    let kept = Declarations::parse_indexed_excluding(code, path, |input| {
        let start = input
            .iter()
            .enumerate()
            .filter(|(_, t)| t.text == "module")
            .nth(1)
            .unwrap()
            .0;
        let end = input
            .iter()
            .enumerate()
            .filter(|(_, t)| t.text == "endmodule")
            .nth(1)
            .unwrap()
            .0;
        std::iter::once(start..end + 1).collect()
    })
    .unwrap();
    let rendered = kept
        .token_slice()
        .iter()
        .map(|token| token.text)
        .collect::<String>();
    assert_eq!(rendered, code.replace("module B; broken +; endmodule", ""));
}
