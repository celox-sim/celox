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

/// An element that is itself a container is a whole container: its size
/// depends on its elements, so a query of it is rejected like a query of
/// the outer container.
#[test]
fn bits_of_a_nested_container_element_is_no_constant() {
    let source =
        "module Top; int nested [$][$]; initial $display(\"%0d\", $bits(nested[0])); endmodule";
    Simulation::from_sv_sources(vec![(source, Path::new("queries.sv"))], "Top")
        .build()
        .expect_err("the query is rejected");
}

/// The size of a whole container depends on its elements; that is not a
/// constant, and is not supported as a value either.
#[test]
fn bits_of_a_whole_container_is_no_constant() {
    let error = Simulation::from_sv_sources(
        vec![(
            "module Top; int queue [$]; initial $display(\"%0d\", $bits(queue)); endmodule",
            Path::new("queries.sv"),
        )],
        "Top",
    )
    .build()
    .expect_err("the query is rejected")
    .to_string();
    assert!(error.contains("$bits"), "{error}");
}

#[test]
fn queries_keep_the_negative_bound_of_a_fixed_row() {
    let source = r#"
module Top;
typedef int row_t[-2:1];
row_t rows[];
initial begin
    rows = new[1];
    rows[0][-2]=11; rows[0][1]=19;
    $display("%0d %0d %0d %0d %0d", $left(rows[0]),$right(rows[0]),$size(rows[0]),rows[0][-2],rows[0][1]);
end
endmodule
"#;
    assert_eq!(display(source, false), ["-2 1 4 11 19"]);
}

#[test]
fn selecting_a_nested_record_can_reread_a_fixed_array_position() {
    let source = r#"module Top;
        typedef struct {string label; bit [2:0] tag;} pair_t;
        typedef struct {pair_t pair; int number;} row_t;
        class C; row_t rows[-2:1]; int positive[2]; endclass
        C c; pair_t p; row_t row;
        initial begin
            c=new; row.pair.label="abc"; row.pair.tag=5; c.rows[-1]=row;
            c.positive[0]+=3;
            p=c.rows[-1].pair; $display("%s %0d %0d",p.label,p.tag,c.positive[0]);
        end endmodule"#;
    assert_eq!(display(source, false), ["abc 5 3"]);
}

#[test]
fn event_on_a_fixed_row_element_observes_its_value() {
    let source = r#"`timescale 1ns/1ns
module Top;
  typedef int row_t[-2:1];
  row_t rows[]; bit ready;
  initial begin rows=new[1]; #2; rows[0][-2]=4; end
  initial begin #1; @(rows[0][-2]); ready=1; end
  initial begin #3; $display("%0d",ready); end
endmodule"#;
    assert_eq!(display(source, false), ["1"]);
}

#[test]
fn pattern_format_reads_an_enum_at_a_signed_property_index() {
    let source = r#"module Top;
        typedef enum {A, B} e_t;
        class C; e_t values[-1:0]; endclass
        C c;
        initial begin
            c=new; c.values[-1]=B; c.values[0]=A;
            $display("%p %p", c.values[-1], c.values[0]);
        end
    endmodule"#;
    assert_eq!(display(source, true), ["B A"]);
    let effectful = source
        .replace("C c;", "C c; int indices[$];")
        .replace("c.values[-1],", "c.values[indices.pop_front()],");
    let error = Simulation::from_sv_sources(vec![(&effectful, Path::new("format.sv"))], "Top")
        .build()
        .expect_err("formatting must not duplicate a queue pop")
        .to_string();
    assert!(error.contains("effects"), "{error}");
}

#[test]
fn multidimensional_property_defaults_and_out_of_range_reads_survive_row_writes() {
    let source = r#"module Top;
        class C;
            logic [7:0] grid[2][2][2];
            bit bits[2][2][2][2];
        endclass
        C h, other;
        initial begin
            h=new; other=new;
            h.bits[0][0][0][0]=0;
            $display("%0d %0d", h.bits==other.bits, h.bits[5]==other.bits[0]);
            h.bits[0][0][0][0]=1; $display("%0d", h.bits==other.bits);
            $display("%b %b",h.grid[0][0][0],h.grid[5][1][0]);
            h.grid[1][0][1]=31; h.grid[5][1][1]=42;
            $display("%0d %b",h.grid[1][0][1],h.grid[1][1][1]);
        end endmodule"#;
    assert_eq!(
        display(source, true),
        ["1 1", "0", "xxxxxxxx xxxxxxxx", "31 xxxxxxxx"]
    );
}
