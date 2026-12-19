//! A wildcard import makes the names of its package candidates for the
//! references after it, and only those (IEEE 1800-2023 26.3): a reference
//! before it binds a declaration of an outer scope, in a module, a generate
//! block and a procedural block alike.

use std::path::Path;

/// Two packages declaring `f` and `c`, and a compilation unit declaring
/// them too.
const DECLARATIONS: &str = r#"`timescale 1ns/1ns
function automatic int f(); return 1; endfunction
int c = 1;
package pf; function automatic int f(); return 10; endfunction int c = 10; endpackage
package qf; function automatic int f(); return 20; endfunction int c = 20; endpackage
"#;

fn displays(sim: &mut celox::Simulation) -> Vec<String> {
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

fn build(source: &str, four_state: bool) -> Result<celox::Simulation, celox::SimulatorError> {
    let source = format!("{DECLARATIONS}{source}");
    celox::Simulation::from_sv_sources(vec![(source.as_str(), Path::new("imports.sv"))], "top")
        .four_state(four_state)
        .build()
}

/// The displays of `source` after the declarations, in each state mode.
fn run(source: &str) -> Vec<Vec<String>> {
    [false, true]
        .into_iter()
        .map(|four_state| {
            let mut sim = build(source, four_state).unwrap_or_else(|error| panic!("{error}"));
            sim.run_until(1).unwrap();
            displays(&mut sim)
        })
        .collect()
}

#[test]
fn references_before_a_wildcard_import_of_a_module_bind_the_compilation_unit() {
    let source = r#"module top;
  int x, y;
  initial begin x = f(); y = c; $display("%0d %0d", x, y); end
  import qf::*;
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["1 1"]);
    }
}

#[test]
fn references_after_a_wildcard_import_of_a_module_bind_the_package() {
    let source = r#"module top;
  import qf::*;
  initial $display("%0d %0d", f(), c);
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["20 20"]);
    }
}

#[test]
fn a_later_wildcard_import_of_a_module_is_no_conflict_for_earlier_references() {
    let source = r#"module top;
  import pf::*;
  initial $display("%0d %0d", f(), c);
  import qf::*;
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["10 10"]);
    }
}

#[test]
fn references_before_a_wildcard_import_of_a_generate_block_bind_the_compilation_unit() {
    let source = r#"module top;
  if (1) begin : g
    initial $display("%0d %0d", f(), c);
    import qf::*;
  end
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["1 1"]);
    }
}

#[test]
fn a_later_wildcard_import_of_a_generate_block_is_no_conflict_for_earlier_references() {
    let source = r#"module top;
  if (1) begin : g
    import pf::*;
    initial $display("%0d %0d", f(), c);
    import qf::*;
  end
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["10 10"]);
    }
}

#[test]
fn references_before_a_wildcard_import_of_a_procedural_block_bind_the_compilation_unit() {
    let source = r#"module top;
  initial begin
    int x = f();
    int y = c;
    import qf::*;
    $display("%0d %0d", x, y);
  end
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["1 1"]);
    }
}

/// (An initializer of a block local that reads a package variable through
/// a wildcard import of the block is not supported yet, so only `f` is
/// read here.)
#[test]
fn a_later_wildcard_import_of_a_procedural_block_is_no_conflict_for_earlier_references() {
    let source = r#"module top;
  initial begin
    import pf::*;
    int x = f();
    import qf::*;
    $display("%0d", x);
  end
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["10"]);
    }
}

#[test]
fn wildcard_references_prevent_later_declarations_in_the_same_scope() {
    for items in [
        "initial $display(c); int c;",
        "class C; function int get(); return c; endfunction endclass int c;",
        "class C; int x=c; typedef enum {c} E; endclass int c;",
        "class C; typedef enum {c} E; endclass
         class D; function int get(); return c; endfunction endclass int c;",
        "class C; typedef enum {P} E; extern function logic [1:0] get(); endclass
         function logic [P:0] C::get(); return P; endfunction parameter P=2;",
        "T x; typedef logic T;",
        "localparam int n = P; parameter P = 2;",
    ] {
        let source = format!(
            "package pkg; int c; typedef int T; parameter P=1; endpackage
             module top; import pkg::*; {items} endmodule"
        );
        let Err(error) = build(&source, false) else {
            panic!("accepted a later declaration after a wildcard reference: {items}");
        };
        assert!(
            error.to_string().contains("declared after a reference"),
            "{items}: {error}"
        );
    }
    for items in [
        "int c; initial $display(c);",
        "initial begin int c; $display(c); end int c;",
        "class C #(int c = 0); int v = c; endclass int c;",
        "class C; int c; function int get(); return c; endfunction endclass int c;",
        "class C; typedef enum {c=1, d=c+1} E; extern function int get(); endclass
         function int C::get(); return c; endfunction int c;",
        "class B; int c; endclass
         class D extends B; function int get(); return c; endfunction endclass int c;",
        "class C; function int f(); return 1; endfunction
         function int g(); return f(); endfunction endclass int f;",
        "initial $display(f()); function automatic int f(); return 5; endfunction",
    ] {
        let source = format!("module top; import pf::*; {items} endmodule");
        build(&source, false).unwrap_or_else(|e| panic!("{items}: {e}"));
    }
}

#[test]
fn class_enumerators_shadow_wildcard_candidates_in_methods() {
    for declaration in ["typedef enum {c=7} E;", "enum {c=7} state;"] {
        let source = format!(
            "module top;
                import pf::*;
                class C;
                    {declaration}
                    function int get(); return c; endfunction
                endclass
                int c = 9;
                C obj;
                initial begin obj = new; $display(\"%0d %0d\", obj.get(), c); end
            endmodule"
        );
        for displays in run(&source) {
            assert_eq!(displays, ["7 9"], "{declaration}");
        }
    }
}

/// A name is bound once for a module: references before and after the
/// import would bind different declarations, which is rejected.
#[test]
fn references_on_both_sides_of_a_wildcard_import_of_a_module_are_rejected() {
    let source = r#"module top;
  initial $display("%0d", f());
  import qf::*;
  initial $display("%0d", f());
endmodule
"#;
    let Err(error) = build(source, false) else {
        panic!("references on both sides of the import must be rejected");
    };
    let error = error.to_string();
    assert!(error.contains("both before and after"), "{error}");
}

/// Packages only, for compilation units that import them.
const PACKAGES: &str = r#"`timescale 1ns/1ns
package pf; function automatic int f(); return 10; endfunction endpackage
package qf; function automatic int f(); return 20; endfunction endpackage
"#;

fn build_unit(source: &str) -> Result<celox::Simulation, celox::SimulatorError> {
    let source = format!("{PACKAGES}{source}");
    celox::Simulation::from_sv_sources(vec![(source.as_str(), Path::new("imports.sv"))], "top")
        .build()
}

/// A module may import again what its compilation unit imports: references
/// before and after its own import denote one declaration then.
#[test]
fn a_wildcard_import_of_a_module_may_repeat_one_of_its_compilation_unit() {
    let source = r#"import qf::*;
module top;
  initial $display("%0d", f());
  import qf::*;
  initial #1 $display("%0d", f());
endmodule
"#;
    let mut sim = build_unit(source).unwrap_or_else(|error| panic!("{error}"));
    sim.run_until(2).unwrap();
    assert_eq!(displays(&mut sim), ["20", "20"]);
}

/// The compilation unit imports another package than the module: the
/// references on the two sides of the module's import denote different
/// declarations.
#[test]
fn references_around_an_import_of_another_package_than_the_compilation_unit_are_rejected() {
    let source = r#"import pf::*;
module top;
  initial $display("%0d", f());
  import qf::*;
  initial $display("%0d", f());
endmodule
"#;
    let Err(error) = build_unit(source) else {
        panic!("references denoting different declarations must be rejected");
    };
    let error = error.to_string();
    assert!(error.contains("both before and after"), "{error}");
}

/// The same for a generate block: its import binds the name in the whole
/// block, so references before and after it that denote different
/// declarations are rejected.
#[test]
fn references_on_both_sides_of_a_wildcard_import_of_a_generate_block_are_rejected() {
    let source = r#"module top;
  if (1) begin : g
    initial $display("%0d", f());
    import qf::*;
    initial $display("%0d", f());
  end
endmodule
"#;
    let Err(error) = build(source, false) else {
        panic!("references on both sides of the block's import must be rejected");
    };
    let error = error.to_string();
    assert!(error.contains("both before and after"), "{error}");
}

/// A generate block may import again a package the module imports before
/// it: references on both sides of its import denote one declaration.
#[test]
fn a_wildcard_import_of_a_generate_block_may_repeat_one_of_its_module() {
    let source = r#"module top;
  import qf::*;
  if (1) begin : g
    initial $display("%0d", f());
    import qf::*;
    initial #1 $display("%0d", f());
  end
endmodule
"#;
    for four_state in [false, true] {
        let mut sim = build(source, four_state).unwrap_or_else(|error| panic!("{error}"));
        sim.run_until(2).unwrap();
        assert_eq!(displays(&mut sim), ["20", "20"]);
    }
}

/// The first reference to a name that a wildcard import provides imports
/// that declaration, which is then locally visible: references after a
/// second wildcard import whose package declares the name too bind it, in a
/// procedural block, a generate block and a module alike (IEEE 1800-2023
/// 26.3).
#[test]
fn a_name_an_earlier_reference_imported_binds_the_references_after_another_import() {
    for source in [
        r#"module top;
  initial begin
    import pf::*;
    int x = f();
    import qf::*;
    int y = f();
    $display("%0d %0d", x, y);
  end
endmodule
"#,
        r#"module top;
  if (1) begin : g
    import pf::*;
    initial $display("%0d", f());
    import qf::*;
    initial #1 $display("%0d", f());
  end
endmodule
"#,
        r#"module top;
  import pf::*;
  initial $display("%0d", f());
  import qf::*;
  initial #1 $display("%0d", f());
endmodule
"#,
    ] {
        for four_state in [false, true] {
            let mut sim = build(source, four_state).unwrap_or_else(|error| panic!("{error}"));
            sim.run_until(2).unwrap();
            assert_eq!(displays(&mut sim).join(" "), "10 10", "{source}");
        }
    }
}

/// An explicit import, a declaration of the scope and an export before the
/// reference come before the wildcard candidates (IEEE 1800-2023 26.3,
/// 26.6): two wildcard imports that both provide the name are then no
/// conflict.
#[test]
fn explicit_imports_declarations_and_exports_come_before_wildcard_candidates() {
    for (source, expected) in [
        (
            r#"module top;
  import pf::f;
  import pf::*;
  import qf::*;
  initial $display("%0d", f());
endmodule
"#,
            "10",
        ),
        (
            r#"module top;
  import pf::*;
  import qf::*;
  function automatic int f(); return 5; endfunction
  initial $display("%0d", f());
endmodule
"#,
            "5",
        ),
        (
            r#"package ex;
  import pf::*;
  import qf::*;
  export pf::f;
  function automatic int a(); return f(); endfunction
endpackage
module top;
  initial $display("%0d", ex::a());
endmodule
"#,
            "10",
        ),
    ] {
        for displays in run(source) {
            assert_eq!(displays, [expected], "{source}");
        }
    }
}

/// A reference that two wildcard imports before it both provide, with no
/// earlier reference that imported one of them, is their conflict, in a
/// procedural block, a generate block and a module alike.
#[test]
fn a_reference_after_two_wildcard_imports_that_provide_it_is_rejected() {
    for source in [
        r#"module top;
  initial begin
    import pf::*;
    import qf::*;
    int y = f();
    $display("%0d", y);
  end
endmodule
"#,
        r#"module top;
  if (1) begin : g
    import pf::*;
    import qf::*;
    initial $display("%0d", f());
  end
endmodule
"#,
        r#"module top;
  import pf::*;
  import qf::*;
  initial $display("%0d", f());
endmodule
"#,
    ] {
        let Err(error) = build(source, false) else {
            panic!("a reference after both imports must be rejected:\n{source}");
        };
        let error = error.to_string();
        assert!(
            error.contains("declared by both wildcard-imported packages"),
            "{error}"
        );
    }
}

/// The import of an inner generate block binds the name in the whole inner
/// block, also for a reference there before it that the enclosing block's
/// import resolves: they denote different declarations, so it is rejected.
#[test]
fn references_inherited_from_an_enclosing_generate_import_are_checked() {
    let source = r#"module top;
  if (1) begin : g
    import pf::*;
    if (1) begin : h
      initial $display("%0d", f());
      import qf::*;
      initial #1 $display("%0d", f());
    end
  end
endmodule
"#;
    let Err(error) = build(source, false) else {
        panic!("the reference inherited from the enclosing import must be checked");
    };
    let error = error.to_string();
    assert!(error.contains("both before and after"), "{error}");
}

/// A reference after another wildcard import that also declares the name
/// binds the declaration an earlier reference imported, which the package
/// then exports (IEEE 1800-2023 26.3, 26.6).
#[test]
fn references_before_an_export_bind_the_declaration_an_earlier_reference_imported() {
    let source = r#"package ex;
  import pf::*;
  function automatic int a(); return f(); endfunction
  import qf::*;
  function automatic int b(); return f(); endfunction
  export pf::f;
endpackage
module top;
  initial $display("%0d %0d", ex::a(), ex::b());
endmodule
"#;
    for displays in run(source) {
        assert_eq!(displays, ["10 10"]);
    }
}
