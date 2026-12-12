//! Regressions for the test harness itself, independent of Celox backends.
#[path = "test_utils/veryl_sim.rs"]
mod veryl_sim;

use std::path::Path;
use veryl_sim::build_veryl_adapter;

#[test]
fn function_loop_bounds_remain_runtime_values_in_child_instances() {
    let code = r#"
        module Counter #(
            param P: u32 = 3,
        ) (clk: input clock, n: input logic<4>, q: output logic<4>) {
            function count (limit: input logic<4>) -> logic<4> {
                var c: logic<4>;
                c = 0;
                for i in 0..limit { c += 4'd1; }
                return c;
            }
            function fixed_count () -> logic<4> {
                var c: logic<4>;
                c = 0;
                for i in 0..P { c += 4'd1; }
                return c;
            }
            always_ff (clk) {
                q = count(n) + count(4'd2) + fixed_count();
            }
        }
        module Top (clk: input clock, n: input logic<4>, q: output logic<4>) {
            inst counter: Counter (clk, n, q);
        }
    "#;
    for use_4state in [false, true] {
        let mut sim = build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", use_4state);
        let clk = sim.event("clk");
        let n = sim.signal("n");
        let q = sim.signal("q");
        for value in [0u8, 3, 8, 1] {
            sim.modify(|io| io.set(n, value)).unwrap();
            sim.tick(clk).unwrap();
            assert_eq!(sim.get(q), (value + 5).into());
        }
    }
}

#[test]
fn scalar_writes_preserve_all_128_bits() {
    let code = r#"
        module Top (a: input logic<128>, y: output logic<128>) {
            assign y = a;
        }
    "#;
    let mut sim = build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
    let a = sim.signal("a");
    let y = sim.signal("y");
    for value in [
        1u128 << 127,
        0x123456789abcdef0_fedcba9876543210,
        u128::MAX,
        0,
    ] {
        sim.modify(|io| io.set(a, value)).unwrap();
        assert_eq!(sim.get(y), value.into());
        sim.set(a, !value);
        assert_eq!(sim.get(y), (!value).into());
    }
    sim.modify(|io| io.set(a, i128::MIN)).unwrap();
    assert_eq!(sim.get(y), (i128::MIN as u128).into());
    sim.set(a, -2i128);
    assert_eq!(sim.get(y), (-2i128 as u128).into());
}

#[test]
#[should_panic(expected = "MismatchType")]
fn invalid_array_assignment_is_rejected_before_simulation() {
    let code = r#"
        module Top (o: output logic<8> [3]) {
            assign o = '{0};
        }
    "#;
    build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
}

#[test]
#[should_panic(expected = "UndefinedIdentifier")]
fn undefined_identifier_is_rejected_before_simulation() {
    let code = r#"
        module Top (o: output logic) {
            assign o = missing;
        }
    "#;
    build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
}

#[test]
#[should_panic(expected = "CombinationalLoop")]
fn combinational_loop_is_rejected_by_post_pass_validation() {
    let code = r#"
        module Top (a: input logic, o: output logic) {
            assign o = a ^ o;
        }
    "#;
    build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
}

#[test]
fn initial_outputs_are_readable_without_an_explicit_settle() {
    let code = r#"
        module Top (y: output logic<8>) {
            assign y = 8'h89;
        }
    "#;
    let mut sim = build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
    let y = sim.signal("y");
    assert_eq!(sim.get(y), 0x89u32.into());
}

#[test]
fn empty_modify_still_reports_initial_fatal_diagnostics() {
    let code = r#"
        module Top {
            always_comb { $assert(1'd0, "initial fatal from empty modify"); }
        }
    "#;
    let mut sim = build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
    assert_eq!(
        sim.modify(|_| {}).unwrap_err(),
        celox::RuntimeErrorCode::Fatal {
            message: "initial fatal from empty modify".to_string(),
            signals: Vec::new(),
        },
    );
}

#[test]
fn reverse_loop_bounds_can_be_driven_before_the_first_settle() {
    let code = r#"
        module Top (start: input u32, count: input u32, y: output u32) {
            always_comb {
                y = 0;
                for i in rev start..=count { y = i; }
            }
        }
    "#;
    let mut sim = build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", false);
    let start = sim.signal("start");
    let count = sim.signal("count");
    let y = sim.signal("y");
    sim.modify(|io| {
        io.set(start, 4u32);
        io.set(count, 4u32);
    })
    .unwrap();
    assert_eq!(sim.get(y), 4u32.into());
}

#[test]
fn unpacked_ports_preserve_each_element_and_its_unknown_bits() {
    let code = r#"
        module Top (a: input logic<5>[3], y: output logic<5>[3]) {
            for i in 0..3 :copy {
                assign y[i] = a[i];
            }
        }
    "#;
    let mut sim = build_veryl_adapter(&[(code, Path::new("test.veryl"))], "Top", true);
    let a = sim.signal("a");
    let y = sim.signal("y");
    sim.modify(|io| io.set_four_state(a, 0x5132u32.into(), 0x4044u32.into()))
        .unwrap();
    assert_eq!(sim.get_four_state(y), (0x5132u32.into(), 0x4044u32.into()));
    sim.set(a, 0x4321u32);
    assert_eq!(sim.get_four_state(y), (0x4321u32.into(), 0u32.into()));
}
