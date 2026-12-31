use super::*;

fn preprocess(code: &str) -> String {
    Preprocessor::default()
        .preprocess(code, "original.sv")
        .unwrap()
        .text()
}

fn words(code: &str) -> String {
    Preprocessor::default()
        .preprocess(code, "original.sv")
        .unwrap()
        .tokens
        .iter()
        .filter(|token| !token.is_trivia())
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn parser_tokens_preserve_spelling_expansions_and_source_locations() {
    let path = Path::new("physical.sv");
    for strip_comments in [false, true] {
        let mut pp = Preprocessor::new(Options {
            includes: IncludePolicy::Ignore,
            strip_comments,
            ..Default::default()
        });
        let mut parser = pp.clone();
        let mut text = pp.clone();
        for code in [
            "module m; /* keep */ wire x; // trailing\r\nendmodule",
            "`timescale 1ns/1ps\r\nmodule m; wire \\name ; endmodule\n",
            "`default_nettype none\nmodule m; wire w; endmodule\n`resetall",
            "`default_nettype wire\n`line 18 \"mapped.sv\" 0\nmodule m; endmodule\n",
            "`default_nettype none\n`define NET wire\n`default_nettype `NET\n",
            "`default_nettype none\n`define default_nettype_suffix 7\n`default_nettype_suffix\n",
            "/* `timescale 1ns/1ns */ \"`timescale text\"",
            "`timescale\t1ps/1ps\n`default_nettype none\n`resetall\n",
            "`line 42 \"logical.sv\" 0\nmodule m; endmodule",
            "/* `line 2 */ \"inside `line text\" \n// `line bad\n",
            "`line 10 \"a.sv\" 0\r\nwire x;\n  `line 2 \"b.sv\" 1\nwire y;\n",
            "`line 31 \"first.sv\" 0\n// `define COMMENTED_OUT\n`timescale\t1ns/1ps\nwire \\x`y ; \"pass `MISSING\" /* `undef X */",
            "`line 21 \"second.sv\" 0\n`define WORD 32\nwire [`WORD-1:0] q;\n",
            "`line 4 \"third.sv\" 0\n`ifdef NOT_DEFINED\n`line 2 \"inactive.sv\" 0\n`endif\nwire x;\n",
            "wire x; // end\rwire y;\n",
            "module plain; wire \\data ; /* keep */ endmodule // EOF",
            "`include \"ignored.svh\"\n`define W 8\n",
            "`ifdef W\nmodule n; wire [`W-1:0] data; endmodule\n`endif",
        ] {
            let full = pp.preprocess(code, path).unwrap();
            assert_eq!(
                text.preprocess_text(code, path).unwrap(),
                (full.text(), full.warnings),
                "{code}"
            );
            let expected = full.tokens;
            let tokens = parser.parser_tokens(code, path).unwrap();
            assert_eq!(tokens, expected, "{code}");
            for token in tokens {
                let span = token.origin.spelling;
                assert_eq!(parser.sources.text(span), pp.sources.text(span));
                assert_eq!(
                    parser.sources.logical_location(span),
                    pp.sources.logical_location(span)
                );
            }
        }
    }
}

#[test]
fn conditional_text_keeps_spelling_errors_and_inactive_line_counts() {
    let path = Path::new("conditional.sv");
    let mut rendered = Preprocessor::default();
    let mut full = Preprocessor::default();
    for code in [
        "`define ON 1\n",
        "// license\nwire a = b;\n`ifdef ON\nmodule a; endmodule\n`endif",
        "`ifdef ON// enabled\nwire a = b;\n`endif",
        "`ifdef OFF\n`else wire// enabled\na = b;\n`endif",
        "`default_nettype none\n`ifdef ON\nmodule ok; assign a=b; endmodule\n`endif\n",
        "a-b/`ifdef /* flag */\n ON // still active\n x\n`else\n b /*\n c */ d\n`endif z",
        "`ifndef ON\na/* skipped\n\n text */ b\n`elsif ON\nc // text\n`else\nd\n`endif",
        "`ifdef OFF\n`ifndef ON\nfoo`else bar`endif baz\n`endif\n`resetall\n",
        "a`ifdef OFF ignored`endif b`ifdef ON c`endif d",
        "/* `ifdef ON */ a /* b */ c `ifdef ON\n\"`endif \"\n`endif",
        "`ifdef OFF\na\n`endif // comment without final newline",
        "`ifdef ON\na b c\n`endif\na`ifdef OFF\nx\n`endif\ny",
        "`ifdef ON\na b c\n`else\n`elsif ON\n`endif",
        "`ifdef ON\n`else\n`else\n`endif",
        "`ifdef /* no operand */",
        "`ifdef (ON)\n`endif",
        "`ifdef OFF\n/* malformed",
        "`undef ON\n",
        "`ifdef ON\nx\n`else y\n`endif",
    ] {
        let expected = full.preprocess(code, path).map(|p| (p.text(), p.warnings));
        assert_eq!(rendered.preprocess_text(code, path), expected, "{code}");
    }
    // Exercise joins between retained tokens and skipped or active text.
    for prefix in ["", "// x\n", "/* a */", "left", "x/", "a\n"] {
        for suffix in ["", "// tail", "z", "/* b */ y", "\nq"] {
            for body in [
                "// x\nwire w;",
                "x // end\nwire w;",
                " Q/* c */\n Z ",
                "a b c",
                "/*m\nn*/ x\ny",
                "a/**/b+z",
            ] {
                let code = format!("{prefix}`ifndef OFF {body}`else {body}`endif {suffix}");
                let expected = full.preprocess(&code, path).map(|p| (p.text(), p.warnings));
                assert_eq!(rendered.preprocess_text(&code, path), expected, "{code}");
            }
        }
    }
}

#[test]
fn parser_tokens_preserve_lexical_and_directive_errors() {
    let path = Path::new("invalid.sv");
    for code in [
        "`timescale 1ns/1ns\n/* unterminated",
        "`timescale_unknown 1ns/1ps",
        "`default_nettypeX none",
        "`default_nettype wire\n/* unterminated",
        "`resetall\n`DEFAULT",
        "`default_nettype none\n`line 0 \"bad.sv\" 0",
        "`line 0 \"bad.sv\" 0",
        "wire a; `line 2 \"b.sv\" 0",
        "`line 6 \"b.sv\" 2 /* bad */",
        "module broken; /* missing end",
        "`pragma // missing name",
        "`ifdef UNFINISHED\n",
        "`timescale 1ns/1ps\n`",
        "`line 3 \"later.sv\" 0\n`UNKNOWN",
        "/* `define x */ `\"",
        "``",
    ] {
        assert_eq!(
            Preprocessor::default()
                .preprocess_text(code, path)
                .unwrap_err(),
            Preprocessor::default().preprocess(code, path).unwrap_err(),
            "{code}"
        );
        assert_eq!(
            Preprocessor::default()
                .parser_tokens(code, path)
                .unwrap_err(),
            Preprocessor::default().preprocess(code, path).unwrap_err(),
            "{code}"
        );
    }
}

#[test]
fn pragmas_require_a_name_on_the_directive_line() {
    for code in [
        "`pragma",
        "`pragma \t",
        "`pragma // comment\nmodule M; endmodule",
        "`pragma /* comment */\nmodule M; endmodule",
        "`pragma\nmodule M; endmodule",
    ] {
        let error = Preprocessor::default()
            .preprocess(code, "pragma.sv")
            .unwrap_err();
        assert!(error.to_string().contains("expected a name after `pragma"));
    }
    for code in [
        "`pragma unknown",
        "`pragma /* comment */ unknown value=1\nmodule M; endmodule",
        "`ifdef UNDEFINED\n`pragma\n`endif\nmodule M; endmodule",
    ] {
        Preprocessor::default()
            .preprocess(code, "pragma.sv")
            .unwrap();
    }
}

#[test]
fn macro_generated_includes_end_at_each_invocation() {
    let mut pp = Preprocessor::new(Options {
        includes: IncludePolicy::Ignore,
        ..Default::default()
    });
    let output = pp.preprocess(
            "`define INCLUDE(F) `include F\n`INCLUDE(\"one.svh\") `INCLUDE(\"two.svh\")\nmodule M; endmodule",
            "macro-include.sv",
        ).unwrap();
    assert!(output.text().contains("module M; endmodule"));
}

#[cfg(unix)]
#[test]
fn includes_accept_readable_special_files() {
    let mut pp = Preprocessor::default();
    let output = pp
        .preprocess("`include \"/dev/null\"\nmodule M; endmodule", "include.sv")
        .unwrap();
    assert!(output.text().contains("module M; endmodule"));
}

#[test]
fn definitions_persist_and_inactive_directives_do_not_execute() {
    let mut pp = Preprocessor::default();
    pp.define("TOOL");
    pp.preprocess("`define SHARED 17\n", "first.sv").unwrap();
    let output = pp.preprocess("`ifdef TOOL\n`ifndef SHARED\nbad\n`elsif SHARED\n`SHARED\n`else\nbad\n`endif\n`else\n`undef SHARED\n`define HIDDEN 1\n`include \"missing\"\n`endif\n", "second.sv").unwrap();
    assert_eq!(output.text().trim(), "17");
    assert!(pp.is_defined("SHARED"));
    assert!(!pp.is_defined("HIDDEN"));
    pp.preprocess("`undef SHARED\n`undefineall\n", "third.sv")
        .unwrap();
    assert!(!pp.is_defined("TOOL"));
    assert!(!pp.is_defined("SHARED"));
}

#[test]
fn arguments_defaults_and_nested_delimiters_follow_22_5_1() {
    let definition = "`define M(a=5,b,c=\"C\") a+b+c\n";
    assert_eq!(words(&format!("{definition}`M(1,,3)")), "1 + + 3");
    assert_eq!(words(&format!("{definition}`M(,2,)")), "5 + 2 + \"C\"");
    assert_eq!(words(&format!("{definition}`M(,2)")), "5 + 2 + \"C\"");
    assert_eq!(words("`define M(a,b=) a+b\n`M(1)"), "1 +");
    assert_eq!(
        words("`define M(a,b) a+b\n`M({1,2},f(3,[4,5]))"),
        "{ 1 , 2 } + f ( 3 , [ 4 , 5 ] )"
    );
    assert_eq!(
        words("`define M(a) a\n`M(\\name,with)paren )"),
        "\\name,with)paren"
    );
    for usage in ["`M(1)", "`M()", "`M(1,2,3)", "`M", "`M(1,2]"] {
        assert!(
            Preprocessor::default()
                .preprocess(&format!("`define M(a,b) a+b\n{usage}"), "bad.sv")
                .is_err(),
            "{usage}"
        );
    }
    // Whitespace before a definition's '(' makes an object-like macro;
    // whitespace before an invocation's '(' is allowed.
    assert_eq!(words("`define M (a)\n`M"), "( a )");
    assert_eq!(words("`define M(a) a\n`M (2)"), "2");
    assert_eq!(words("`define \\M@CRO (a=5) a\n`\\M@CRO ( )"), "5");
}

#[test]
fn nested_expansion_alias_rescan_and_recursion() {
    assert_eq!(
        words("`define TOP(a,b) a+b\n`TOP(`TOP(b,1),`TOP(42,a))"),
        "b + 1 + 42 + a"
    );
    assert_eq!(
        words("`define ADD(x) x+1\n`define ALIAS `ADD\n`ALIAS(2) `ALIAS(3)"),
        "2 + 1 3 + 1"
    );
    assert_eq!(
        words("`define A `B\n`define B 4\n`A\n`define B 7\n`A"),
        "4 7"
    );
    for code in [
        "`define A `A\n`A",
        "`define A `B\n`define B `A\n`A",
        "`MISSING",
        "`define M(x=`M()) x\n`M()",
        "`define M(x=`N()) x\n`define N(x=`M()) x\n`M()",
        "`define Q(x=`Q()) `\"x`\"\n`Q()",
    ] {
        assert!(
            Preprocessor::default().preprocess(code, "bad.sv").is_err(),
            "{code}"
        );
    }
    assert_eq!(words("`define M(x=4) x\n`M(`M())"), "4");
}

#[test]
fn comments_strings_continuations_and_macro_operators() {
    assert_eq!(
        words("`define A 1 /* ignored\n comment */ + \\\n2 // ignored\n`A"),
        "1 + 2"
    );
    assert_eq!(words("`define A 1 // ignored \\\n+2\n`A"), "1 + 2");
    assert_eq!(
        words("`define H(x) \"Hello x `X\"\n`H(world)"),
        "\"Hello x `X\""
    );
    assert_eq!(
        words("`define append(f) f``_primary\n`append(clock)"),
        "clock_primary"
    );
    assert_eq!(
        words("`define QUOTE(x) `\"x`\"\n`QUOTE(hello world)"),
        "\"hello world\""
    );
    assert_eq!(
        words("`define HI hello\n`define Q(x) `\"`HI x`\"\n`Q(world)"),
        "\"hello world\""
    );
    assert_eq!(
        words("`define msg(x,y) `\"x: `\\`\"y`\\`\"`\"\n`msg(left side,right side)"),
        "\"left side: \\\"right side\\\"\""
    );
    assert_eq!(words("`define M(x) x``+\n`M(foo) 1"), "foo + 1");
    // A defined macro that ends at `` is expanded before the join; a
    // name without a definition is still being built.
    assert_eq!(
        words("`define P generic\n`define J(p, n) p``_``n\n`define N(n) `J(`P, n)\n`N(and2)"),
        "generic_and2"
    );
    assert_eq!(
        words("`define P a b\n`define J(n) `P``_``n\n`J(c)"),
        "a b_c"
    );
    assert_eq!(words("`define P_x 7\n`define J(n) `P_``n\n`J(x)"), "7");
    assert_eq!(words("`define E\n`define J(n) `E``n\n`J(c) d"), "c d");
    assert_eq!(words("`define E\n`define J(n) n```E\n`J(c) d"), "c d");
    assert_eq!(
        words(
            "`define A foo\n`define B bar\n`define JOIN(x, y) x``y\n\
             `define MK1 foo```B\n`define MK2 `A```B\n`define ID(x) x\n\
             `define MK3 `ID(foo)``_bar\n`define MK4 foo```ID(bar)\n\
             `define MK5 `ID(foo)```ID(bar)\n`define ALIAS `ID\n\
             `define MK6 `ALIAS(foo)``_```ALIAS(bar)\n\
             `JOIN(`A, `B) `MK1 `MK2 `MK3 `MK4 `MK5 `MK6 `JOIN(`JOIN(a, b), `JOIN(c, d))"
        ),
        "foobar foobar foobar foo_bar foobar foobar foo_bar abcd"
    );
    assert_eq!(
        words(
            "`define B bar\n`define P_bar 77\n`define J `P_```B\n\
             `define P a b\n`define K(n) n```P\n`J `K(c)"
        ),
        "77 ca b"
    );
    assert_eq!(
        words("`define E()\n`define J(a, b) `E()``a```E()``b```E()\n`J(foo, bar)"),
        "foobar"
    );
    // The operator can build the delimiters of a block comment.
    assert_eq!(
        words("`define C(x) /``* pragma `\"x`\" *``/ always @(x)\n`C(clk) begin end"),
        "always @ ( clk ) begin end"
    );
    assert!(
        Preprocessor::default()
            .preprocess("`define C /``* open\n`C", "bad.sv")
            .is_err()
    );
    // And the delimiter of a one-line comment, which runs to the end of its
    // line: the newline of a continued definition, or the line of the usage.
    assert_eq!(
        words("`define L(x) wire x; /``/ note x \\\n wire x``_n;\n`L(a) wire b;"),
        "wire a ; wire a_n ; wire b ;"
    );
    assert_eq!(
        words("`define L(x) wire x; /``/ note x\n`L(a) hidden;\nwire b;"),
        "wire a ; wire b ;"
    );
    assert_eq!(
        words("`define I(x) x /``/ inner\n`define O(x) `I(x) + 1\n`O(a)\nb"),
        "a b"
    );
    assert_eq!(
        words("`define S \"continued\\\nstring\"\n`S"),
        "\"continuedstring\""
    );
    assert_eq!(
        words("`define S \"continued\\\r\nstring\"\r\n`S"),
        "\"continuedstring\""
    );
    let code = "// retained\nmodule/**/Top; /* retained */ endmodule";
    assert_eq!(preprocess(code), code);
    let mut pp = Preprocessor::new(Options {
        strip_comments: true,
        ..Options::default()
    });
    let output = pp.preprocess(code, "comments.sv").unwrap().text();
    assert!(!output.contains("retained"));
    assert!(output.contains("module Top"));
}

#[test]
fn original_spelling_invocation_and_derived_contributors_survive() {
    let code = "`define INNER(x) x``_suffix\n`define OUTER(x) `INNER(x)\nmodule Top; wire `OUTER(clock); endmodule";
    let mut pp = Preprocessor::default();
    let output = pp.preprocess(code, "authored.sv").unwrap();
    let token = output
        .tokens
        .iter()
        .find(|t| t.text == "clock_suffix")
        .unwrap();
    assert_eq!(pp.sources.text(token.origin.spelling), "clock");
    assert!(token.contributors.len() >= 2);
    assert_eq!(pp.sources.text(pp.sources.invocation(token.origin)), "`");
    let inner = pp.sources.expansion(token.origin.expansion.unwrap());
    assert_eq!(inner.name, "INNER");
    let outer = pp.sources.expansion(inner.invocation.expansion.unwrap());
    assert_eq!(outer.name, "OUTER");
    assert_eq!(
        pp.sources.file(token.origin.spelling.file).path,
        Path::new("authored.sv")
    );
}

#[test]
fn line_directives_preserve_physical_spans_and_supply_logical_builtins() {
    let mut pp = Preprocessor::default();
    let output = pp
        .preprocess(
            "`line 90 \"generated.sv\" 0\n`__FILE__ `__LINE__\n",
            "physical.sv",
        )
        .unwrap();
    let tokens = significant(&output.tokens);
    assert_eq!(tokens[tokens.len() - 2].text, "\"generated.sv\"");
    let line = tokens[tokens.len() - 1];
    assert_eq!(line.text, "90");
    assert_eq!(
        pp.sources.file(line.origin.spelling.file).path,
        Path::new("physical.sv")
    );
    assert_eq!(
        pp.sources
            .file(line.origin.spelling.file)
            .line_column(line.origin.spelling.start)
            .0,
        2
    );
    let error = pp
        .preprocess("`line 40 \"logical.sv\" 0\n`MISSING", "physical.sv")
        .unwrap_err();
    assert_eq!((error.path, error.line), (PathBuf::from("logical.sv"), 40));
    let output = pp
        .preprocess("`line 5 \"a\\\\b\\\"c.sv\" 0\n`__FILE__", "physical.sv")
        .unwrap();
    assert_eq!(
        significant(&output.tokens).last().unwrap().text,
        "\"a\\\\b\\\"c.sv\""
    );
    let output = pp
        .preprocess(
            &format!("`line {} \"max.sv\" 0\n`__LINE__", usize::MAX),
            "physical.sv",
        )
        .unwrap();
    assert_eq!(
        significant(&output.tokens).last().unwrap().text,
        usize::MAX.to_string()
    );
    assert!(
        pp.preprocess(
            &format!("`line {} \"overflow.sv\" 0\n\n`__LINE__", usize::MAX),
            "physical.sv"
        )
        .unwrap_err()
        .message
        .contains("supported range")
    );
    for source in [
        "`line 1 \"x.sv\" 0 // comment\n",
        "/* comment */ `line 1 \"x.sv\" 0\n",
        "module Top; `line 1 \"x.sv\" 0\n",
    ] {
        assert!(
            pp.preprocess(source, "physical.sv")
                .unwrap_err()
                .message
                .contains("only whitespace")
        );
    }
}

#[test]
fn malformed_or_unsupported_preprocessing_fails_explicitly() {
    for source in [
        "`ifdef X\n",
        "`endif",
        "`else",
        "`ifdef X\n`else\n`else\n`endif",
        "`ifdef X\n`else\n`elsif Y\n`endif",
        "`define define 1",
        "`define M(x,x) x",
        "`ifdef (X && Y)\n`endif",
        "`define Q(x) `\"x\n`Q(a)",
        "`ifdef UNDEFINED\n/* unterminated",
    ] {
        assert!(
            Preprocessor::default()
                .preprocess(source, "bad.sv")
                .is_err(),
            "{source}"
        );
    }
}

#[test]
fn observations_retain_active_definitions_without_parser_tokens() {
    let mut pp = Preprocessor::default();
    let result = pp
        .preprocess(
            "`define UNUSED timeunit 1ns; // retained\nmodule Top; endmodule\n`undef UNUSED\n",
            "observed.sv",
        )
        .unwrap();
    assert!(!result.tokens.iter().any(|t| t.text == "timeunit"));
    assert!(result.observations.iter().any(|t| t.text == "timeunit"));
    assert!(result.inspection_text().contains("// retained"));
    assert!(result.inspection_text().contains("`undef UNUSED"));
    assert_eq!(
        words("`SV_COV_START `SV_COV_HIER `SV_COV_OVERFLOW"),
        "0 11 - 2"
    );
}

#[test]
fn macro_quotes_preserve_string_characters_and_keep_lexical_scope() {
    assert_eq!(words("`define Q(x) `\"λ x`\"\n`Q(world)"), "\"λ world\"");
    assert_eq!(words("`define Q(x) `\"λ``x`\"\n`Q(world)"), "\"λworld\"");
    assert_eq!(
        words("`define Q(x) `\"/*x*/ x`\"\n`Q(world)"),
        "\"/*world*/ world\""
    );
    assert_eq!(
        words("`define Q(x) `\"λ \\\nx`\"\n`Q(world)"),
        "\"λ world\""
    );
    assert_eq!(
        words("`define Q(x) `\"λ \\\r\nx`\"\r\n`Q(world)"),
        "\"λ world\""
    );
    let mut pp = Preprocessor::default();
    assert!(
        pp.preprocess("`define UNUSED `\"unclosed\nmodule λ; endmodule", "bad.sv")
            .is_err()
    );
    assert!(
        pp.preprocess(
            "`define UNUSED `\"unclosed\nmodule Top; endmodule",
            "unused.sv"
        )
        .is_ok()
    );
    assert!(
        pp.preprocess("`define Q(x) `\"unclosed\n`Q(world)", "bad.sv")
            .is_err()
    );
}

#[test]
fn includes_resolve_relative_and_search_paths_with_persistent_macros() {
    let directory = std::env::temp_dir().join(format!(
        "celox-sv-includes-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(directory.join("search")).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    std::fs::write(
        directory.join("first.svh"),
        "`define VALUE 19\n`include <second.svh>\n",
    )
    .unwrap();
    std::fs::write(
        directory.join("search/second.svh"),
        "wire included = `VALUE;\n",
    )
    .unwrap();
    let code = "`define HEADER `\"first.svh`\"\n`include `HEADER\n`VALUE\n";
    let mut pp = Preprocessor::new(Options {
        include_paths: vec![directory.join("search")],
        ..Options::default()
    });
    let output = pp.preprocess(code, directory.join("top.sv")).unwrap();
    assert!(
        output
            .text()
            .split_whitespace()
            .collect::<String>()
            .contains("wireincluded=19;")
    );
    assert_eq!(output.tokens.iter().filter(|t| t.text == "19").count(), 2);
    let wire = output.tokens.iter().find(|t| t.text == "wire").unwrap();
    assert_eq!(
        pp.sources.file(wire.origin.spelling.file).path,
        directory.join("search/second.svh")
    );
    assert!(
        pp.preprocess("`include \"missing.svh\"\n", directory.join("top.sv"))
            .is_err()
    );
    std::fs::write(
        directory.join("recursive.svh"),
        "`include \"recursive.svh\"\n",
    )
    .unwrap();
    assert!(
        pp.preprocess("`include \"recursive.svh\"\n", directory.join("top.sv"))
            .unwrap_err()
            .message
            .contains("nesting limit")
    );
    // Explicit Ignore policy performs no I/O and cannot leak active time
    // directives/macros from a header into either existing consumer.
    std::fs::write(
        directory.join("time.svh"),
        "`timescale 10ns/1ps\n`define HIDDEN 1\n",
    )
    .unwrap();
    let mut ignored = Preprocessor::new(Options {
        includes: IncludePolicy::Ignore,
        ..Options::default()
    });
    let output = ignored
        .preprocess(
            "`include \"time.svh\"\n`include \"missing.svh\"\nmodule Top; endmodule",
            directory.join("top.sv"),
        )
        .unwrap();
    assert!(!output.text().contains("timescale"));
    assert!(!ignored.is_defined("HIDDEN"));
    for source in [
        "`include \"time.svh\" module Hidden; endmodule",
        "`include",
        "`include 1",
        "`include `HEADER extra",
    ] {
        assert!(
            ignored
                .preprocess(source, directory.join("top.sv"))
                .is_err(),
            "{source}"
        );
    }
    // Header guards permit including the same physical file recursively
    // when the nested conditional suppresses the repeated include.
    std::fs::write(
        directory.join("guarded.svh"),
        "`ifndef GUARD\n`define GUARD\n`include \"guarded.svh\"\nwire guarded;\n`endif\n",
    )
    .unwrap();
    assert!(
        pp.preprocess("`include \"guarded.svh\"\n", directory.join("top.sv"))
            .unwrap()
            .text()
            .contains("wire guarded;")
    );
}

/// The text view keeps the line of every token: the lines of a branch left
/// out, of its block comments and of a definition's continuations stay
/// empty lines, so a diagnostic in a second parse of the text names the
/// source line.
#[test]
fn text_keeps_lines_of_skipped_branches_and_definitions() {
    let code = "module M;\n`ifdef UNDEFINED\n  wire a;\n  /* one\n  two */\n`define X 1\n`else\n  wire b;\n`endif\n`define Y 1 + \\\n  2\n  wire c;\nendmodule\n";
    let text = preprocess(code);
    let line = |text: &str, word: &str| {
        text.lines()
            .position(|line| line.contains(word))
            .map(|line| line + 1)
    };
    assert_eq!(line(&text, "wire b"), line(code, "wire b"), "{text}");
    assert_eq!(line(&text, "wire c"), line(code, "wire c"), "{text}");
    assert_eq!(line(&text, "endmodule"), line(code, "endmodule"), "{text}");
    assert_eq!(line(&text, "wire a"), None, "{text}");
}

#[test]
fn includes_ignore_trailing_semicolons_with_a_warning() {
    let directory = std::env::temp_dir().join(format!(
        "celox-sv-include-semicolon-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    std::fs::write(directory.join("macros.svh"), "`define VALUE 5\n").unwrap();
    let read = |code: &str| {
        Preprocessor::new(Options {
            include_paths: vec![directory.clone()],
            ..Options::default()
        })
        .preprocess(code, directory.join("top.sv"))
    };
    // IEEE 1800-2023 22.4 allows only white space or a comment after the
    // filename; semicolons there are ignored and reported.
    let code = "`include \"macros.svh\" ; ; // done\nwire w = `VALUE;\n";
    let output = read(code).unwrap();
    let mut text = Preprocessor::new(Options {
        include_paths: vec![directory.clone()],
        ..Options::default()
    });
    assert_eq!(
        text.preprocess_text(code, &directory.join("top.sv"))
            .unwrap(),
        (output.text(), output.warnings.clone())
    );
    assert!(
        output
            .text()
            .split_whitespace()
            .collect::<String>()
            .contains("wirew=5;")
    );
    assert_eq!(
        output.warnings,
        vec![PreprocessWarning {
            kind: PreprocessWarningKind::IncludeTrailingSemicolon,
            span: output.warnings[0].span,
        }]
    );
    let semicolon = code.find(';').unwrap();
    assert_eq!(output.warnings[0].span.range(), semicolon..semicolon + 1);
    // Without them nothing is reported; anything else after them fails.
    assert!(
        read("`include \"macros.svh\"\n")
            .unwrap()
            .warnings
            .is_empty()
    );
    let error = read("`include \"macros.svh\"; wire\n").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected only an include filename"),
        "{error}"
    );
}

#[test]
fn large_plain_source_preserves_comments_and_tokens() {
    let code = format!(
        "/* {} */\nmodule m; wire w; endmodule",
        "text".repeat(65536)
    );
    let path = Path::new("generated.sv");
    let mut pp = Preprocessor::default();
    let tokens = pp.parser_tokens(&code, path).unwrap();
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    assert_eq!(tokens.last().unwrap().text, "endmodule");
    assert_eq!(pp.preprocess_text(&code, path).unwrap().0, code);
}
