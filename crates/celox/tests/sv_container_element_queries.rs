//! A data query of an element of a dynamic array, a queue or an associative
//! array is one of the element type of the container (IEEE 1800-2023
//! 20.6.2, 20.7): the index is not evaluated, and the element need not
//! exist.
use celox::Simulation;
use std::path::Path;

/// Runs `source`, whose `initial` blocks print lines, and returns them.
fn display(source: &str, four_state: bool) -> Vec<String> {
    let mut sim = Simulation::from_sv_sources(vec![(source, Path::new("queries.sv"))], "Top")
        .four_state(four_state)
        .build()
        .unwrap();
    sim.run_until(100).unwrap();
    sim.drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => {
                Some(String::from_utf8_lossy(&message).into_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn queries_of_container_elements_have_the_element_type() {
    let source = r#"
    `timescale 1ns/1ns
    module Top;
      typedef struct packed { logic [3:0] a; logic [8:0] b; } pair_t;
      bit   [11:0]      assoc [bit [31:0]];
      int               queue [$];
      logic [7:0]       dynamic [];
      logic [2:1][3:0]  wide [string];
      pair_t            pairs [$];
      int               nested [$][$];
      logic [99:0]      big [$];
      bit [$bits(assoc[0])-1:0] sized;
      initial begin
        $display("bits: %0d %0d %0d %0d %0d %0d", $bits(assoc[32'h10]), $bits(queue[0]),
                 $bits(dynamic[5]), $bits(wide["k"]), $bits(pairs[0]), $bits(nested[0][0]));
        $display("last: %0d sized: %0d", $bits(queue[$]), $bits(sized));
        $display("shape: %0d %0d %0d %0d", $left(wide["k"]), $right(wide["k"]),
                 $size(wide["k"]), $dimensions(wide["k"]));
        $display("select: %0d %0d", $bits(wide["k"][1]), $bits(assoc[1][3:0]));
        $display("big: %0d %0d", $bits(big[0]), $bits(big[0][99]));
      end
    endmodule
    "#;
    for four_state in [false, true] {
        assert_eq!(
            display(source, four_state),
            [
                "bits: 12 32 8 8 13 32",
                "last: 32 sized: 12",
                "shape: 2 1 2 2",
                "select: 4 4",
                "big: 100 1",
            ],
            "four-state {four_state}"
        );
    }
}

/// A query does not evaluate its index, but the index must still be a
/// declared, well-typed expression.
#[test]
fn queries_reject_an_undeclared_container_index() {
    for declaration in [
        "int queue [$];",
        "bit [11:0] assoc [bit [31:0]];",
        "logic [7:0] dynamic [];",
    ] {
        let container = if declaration.contains("assoc") {
            "assoc"
        } else if declaration.contains("dynamic") {
            "dynamic"
        } else {
            "queue"
        };
        let source = format!(
            "module Top; {declaration} initial $display(\"%0d\", $bits({container}[missing])); endmodule"
        );
        Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
            .build()
            .expect_err("the query is rejected");
    }
    // An undeclared index in a select inside the queried select is
    // rejected too.
    let source = "module Top; int nested [$][$]; \
                  initial $display(\"%0d\", $bits(nested[missing][0])); endmodule";
    Simulation::from_sv_sources(vec![(source, Path::new("queries.sv"))], "Top")
        .build()
        .expect_err("the query is rejected");
}

/// A query does not evaluate its container either, but the expression
/// that produces the container must still be well typed: a function
/// result's arguments and a conditional's condition and branches are
/// checked, not just taken from the return-type metadata.
#[test]
fn queries_reject_an_ill_typed_container_base() {
    for operand in [
        "make_queue(missing)[0]",
        "(flag ? queue : missing_q)[0]",
        "(missing ? queue : other)[0]",
        "(flag ? make_queue(1) : make_queue(missing))[0]",
    ] {
        let source = format!(
            "module Top; \
             typedef int queue_t [$]; \
             int queue [$]; int other [$]; bit flag; \
             function queue_t make_queue(int x); queue_t q; q.push_back(x); return q; endfunction \
             initial $display(\"%0d\", $bits({operand})); endmodule"
        );
        let result =
            Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
                .build();
        assert!(result.is_err(), "{operand} is rejected");
    }
    // The same bases are accepted when they are well typed.
    let source = "module Top; \
        typedef int queue_t [$]; \
        int queue [$]; bit flag; \
        function queue_t make_queue(int x); queue_t q; q.push_back(x); return q; endfunction \
        initial begin \
          $display(\"%0d %0d\", $bits(make_queue(1)[0]), $bits((flag ? queue : make_queue(2))[0])); \
        end endmodule";
    assert_eq!(display(source, false), ["32 32"]);
}

/// Only a fixed-size expression can supply an elaboration-time size.
#[test]
fn dynamically_sized_operands_are_not_constant() {
    for operand in ["nested[0]", "nested"] {
        let source = format!(
            "module Top; int nested [$][$]; localparam int N = $bits({operand}); initial $display(\"%0d\", N); endmodule"
        );
        Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
            .build()
            .expect_err("a dynamically sized operand is not constant");
    }
}

#[test]
fn runtime_bits_can_select_the_last_row_of_a_nested_queue() {
    let source = r#"module Top;
        int rows[$][$], row[$];
        initial begin
            row.push_back(4); rows.push_back(row);
            row.push_back(5); rows.push_back(row);
            $display("%0d %0d", $bits(rows[$]), $bits(rows[rows.size()-1]));
            rows.delete();
            $display("%0d %0d", $bits(rows[$]), $bits(rows[rows.size()-1]));
        end endmodule"#;
    assert_eq!(display(source, false), ["64 64", "0 0"]);
}

#[test]
fn runtime_bits_rejects_dynamic_types_and_function_results() {
    for operand in [
        "row_t",
        "make_row()",
        "make_row",
        "rows.pop_front()",
        "rows.pop_back",
        "rows, 1",
    ] {
        let source = format!(
            "module Top; typedef int row_t[$]; row_t rows[$]; function row_t make_row(); return rows[0]; endfunction initial $display(\"%0d\", $bits({operand})); endmodule"
        );
        let result =
            Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
                .build();
        assert!(result.is_err(), "accepted {operand}");
    }
}

#[test]
fn bits_observes_container_changes_in_continuous_and_procedural_queries() {
    let source = r#"
      `timescale 1ns/1ns
      module Top;
        typedef byte row_t[3];
        typedef struct { bit [2:0] a; byte b; } pair_t;
        row_t a[], b[];
        pair_t pairs[];
        bit select_a;
        wire [31:0] current_bits = $bits(a);
        initial begin
          a = new[2];
          pairs = new[3];
          #1;
          $display("%0d %0d %0d", current_bits, $bits(select_a ? a : b), $bits(pairs));
          select_a = 1;
          a = new[1];
          #1;
          $display("%0d %0d", current_bits, $bits(select_a ? a : b));
        end
      endmodule
    "#;
    assert_eq!(display(source, false), ["48 0 33", "24 24"]);
}

#[test]
fn bits_rejects_string_types_and_dynamic_function_results() {
    for operand in [
        "string",
        "text_t",
        "make_text()",
        "s.toupper()",
        "s.toupper",
        "{s, s.substr(0, 1)}",
        "{s, $typename(int)}",
        "{s, e.name}",
        "q.pop_front()",
        "q.pop_back",
    ] {
        let source = format!(
            "module Top; typedef string text_t; enum {{ A, B }} e; string s, q[$]; function string make_text(); return s; endfunction initial $display(\"%0d\", $bits({operand})); endmodule"
        );
        let result =
            Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
                .build();
        assert!(result.is_err(), "accepted {operand}");
    }
    let source = "module Top; string s; localparam int N = $bits(s); initial $display(\"%0d\", N); endmodule";
    Simulation::from_sv_sources(vec![(source, Path::new("queries.sv"))], "Top")
        .build()
        .expect_err("a dynamic string has no constant width");
}

#[test]
fn conditional_string_array_properties_use_their_container_storage() {
    let source = r#"module Top;
        class C; string labels[2]; endclass
        C a, b; string flat[2]; logic choose;
        initial begin
            a=new; b=new; a.labels[0]="a"; a.labels[1]="bc"; b.labels[0]="wxyz";
            choose=1; $display("%0d",$bits(choose ? a.labels : b.labels));
            choose=0; $display("%0d",$bits(choose ? a.labels : b.labels));
            choose='x; $display("%0d",$bits(choose ? a.labels : b.labels));
            b.labels=a.labels; $display("%0d",$bits(choose ? a.labels : b.labels));
            flat='{"a","bc"}; $display("%0d",$bits(choose ? flat : a.labels));
        end endmodule"#;
    assert_eq!(display(source, true), ["24", "32", "0", "24", "24"]);
}

#[test]
fn fixed_arrays_of_strings_are_dynamically_sized() {
    for use_site in [
        "initial $display(\"%0d\", $bits(row_t));",
        "localparam int N = $bits(labels); initial $display(\"%0d\", N);",
        "localparam int N = $bits(rows[0]); initial $display(\"%0d\", N);",
    ] {
        let source = format!(
            "module Top; typedef string row_t[2]; row_t labels; string rows[3][2]; {use_site} endmodule"
        );
        let error =
            Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
                .build()
                .expect_err("a fixed array of strings has no static bit-stream width")
                .to_string();
        assert!(error.contains("$bits"), "{error}");
    }
}

#[test]
fn fixed_string_array_size_visits_all_elements_of_large_arrays() {
    let source = r#"
      module Top;
        string words[4097];
        initial begin
          words[0] = "ab";
          words[2000] = "c";
          words[4096] = "de";
          $display("%0d", $bits(words));
        end
      endmodule
    "#;
    assert_eq!(display(source, false), ["40"]);
}

#[test]
fn dynamically_sized_structure_types_and_functions_have_no_constant_width() {
    let pattern = r#"module Top; typedef struct {bit [2:0] tag; string s;} entry_t;
        string text="ab"; initial $display("%0d", $bits(entry_t'{tag:0, s:text})); endmodule"#;
    assert_eq!(display(pattern, false), ["19"]);
    for use_site in [
        "initial $display(\"%0d\", $bits(entry_t));",
        "localparam int W = $bits(e); initial $display(\"%0d\", W);",
        "initial $display(\"%0d\", $bits(get()));",
        "initial $display(\"%0d\", $bits(1 ? e : get()));",
        "initial $display(\"%0d\", $bits(1 ? entry_t'{tag:0, s:e.s.toupper()} : e));",
        "initial $display(\"%0d\", $bits(entry_t'{tag:0, s:$typename(e)}));",
    ] {
        let source = format!(
            "module Top; typedef struct {{bit [2:0] tag; string s;}} entry_t; entry_t e;
             function automatic entry_t get(); return e; endfunction {use_site} endmodule"
        );
        let error =
            Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
                .build()
                .err()
                .unwrap_or_else(|| panic!("accepted dynamic structure size query: {use_site}"));
        assert!(error.to_string().contains("$bits"), "{use_site}: {error}");
    }
}

#[test]
fn ambiguous_structure_pattern_members_default_independently() {
    let source = r#"module Top;
        typedef struct {bit tag; string text;} inner_t;
        typedef struct {inner_t child; string sibling;} outer_t;
        inner_t a,b; logic choose;
        initial begin
            choose='x; a.text="ab"; b.text="ab"; a.tag=0; b.tag=1;
            $display("%0d",$bits(outer_t'{child:choose ? a : b, sibling:"z"}));
            b.tag=0;
            $display("%0d",$bits(outer_t'{child:choose ? a : b, sibling:"z"}));
            choose=1; b.tag=1;
            $display("%0d",$bits(outer_t'{child:choose ? a : b, sibling:"z"}));
        end endmodule"#;
    assert_eq!(display(source, true), ["9", "25", "25"]);
}

#[test]
fn nested_ambiguous_structures_consider_only_reachable_values() {
    let choices = (0..8).fold(String::from("a"), |tail, i| {
        format!("(choose[{i}] ? b : {tail})")
    });
    let source = format!(
        r#"module Top;
        typedef struct {{ bit tag; string name; }} entry_t;
        entry_t a, b;
        logic [7:0] choose;
        initial begin
            a.name="abc"; b.name="abc"; choose='x;
            $display("%0d", $bits({choices}));
            b.name="d";
            $display("%0d", $bits({choices}));
            choose[7]=1;
            $display("%0d", $bits({choices}));
        end endmodule"#
    );
    assert_eq!(display(&source, true), ["25", "1", "9"]);
}

#[test]
fn reading_a_boxed_structure_for_bits_preserves_its_container() {
    let declarations = "typedef struct {bit [1:0] tag; string text;} row_t;
        row_t q[$], by_key[int], a; int indices[$];";
    let source = format!(
        r#"module Top; {declarations}
        initial begin
            a.text="cat"; q.push_back(a); a.text="ab"; by_key[31]=a;
            $display("%0d %0d %0d %0d", $bits(q[indices.size()]), $bits(by_key[31]), $bits(by_key[7]), q.size());
        end endmodule"#
    );
    assert_eq!(display(&source, false), ["26 18 2 1"]);
    let source = format!(
        r#"module Top; {declarations}
        int n; function automatic int next_index(); n++; return n; endfunction
        initial $display("%0d",$bits(q[next_index()])); endmodule"#
    );
    let error =
        Simulation::from_sv_sources(vec![(source.as_str(), Path::new("queries.sv"))], "Top")
            .build()
            .expect_err("a size query cannot repeat a side effect in the element index");
    assert!(error.to_string().contains("$bits"), "{error}");
}

#[test]
fn queries_follow_replacements_of_immutable_record_arrays() {
    let source = r#"`timescale 1ns/1ns
    module Top;
        typedef struct {bit bit0; string text;} row_t;
        row_t rows[$], r; wire int n=$bits(rows); int observed;
        initial begin
            #1; r.text="a"; rows.push_back(r); #1; r.text="abcd"; rows[0]=r;
            #1; $display("%0d %0d", n,observed); rows.delete(); #1; $display("%0d",n);
        end
        initial begin @($bits(rows)); observed=$bits(rows); end
    endmodule"#;
    assert_eq!(display(source, false), ["33 9", "0"]);
    let invalid = r#"module Top; typedef struct {string name;} row_t; row_t rows[$];
        localparam int width=$bits(rows); initial $display("%0d",width); endmodule"#;
    let error = Simulation::from_sv_sources(vec![(invalid, Path::new("queries.sv"))], "Top")
        .build()
        .expect_err("the current size of a record array is unavailable at elaboration");
    assert!(error.to_string().contains("$bits"), "{error}");
}
