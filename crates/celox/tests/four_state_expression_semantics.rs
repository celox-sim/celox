use celox::{BigUint, Simulator};

#[path = "test_utils/mod.rs"]
#[macro_use]
mod test_utils;

all_backends! {

    fn two_state_zero_to_a_negative_power_clears_both_results(sim) {
        @build Simulator::builder(r#"
module Top (
    clk: input clock,
    a: input logic<8>,
    n: input signed logic<4>,
    y: output logic<8>,
    q: output logic<8>,
) {
    assign y = a ** n;
    always_ff (clk) {
        q = a ** n;
    }
}
"#, "Top").four_state(false);
        let clk = sim.event("clk");
        let a = sim.signal("a");
        let n = sim.signal("n");
        for (bits, exponent, expected) in [(1u8, 15u8, 1u8), (0, 15, 0), (0, 0, 1), (0, 14, 0)] {
            sim.modify(|io| {
                io.set(a, bits);
                io.set(n, exponent);
            }).unwrap();
            sim.tick(clk).unwrap();
            for name in ["y", "q"] {
                let out = sim.signal(name);
                assert_eq!(sim.get_as::<u8>(out), expected, "{name} base={bits} exponent={exponent}");
            }
        }
    }

    // Identical bits denote 255 and -1. Check both logic planes across
    // combinational evaluation and the following clock edge (Table 11-4).
    fn runtime_power_distinguishes_unsigned_max_from_minus_one(sim) {
        @build Simulator::builder(r#"
module Top (
    clk: input clock,
    a: input logic<8>,
    b: input signed logic<8>,
    n: input signed logic<4>,
    u: output logic<8>,
    s: output signed logic<8>,
    qu: output logic<8>,
    qs: output signed logic<8>,
) {
    assign u = a ** n;
    assign s = b ** n;
    always_ff (clk) {
        qu = a ** n;
        qs = b ** n;
    }
}
"#, "Top").four_state(true);
        let clk = sim.event("clk");
        let a = sim.signal("a");
        let b = sim.signal("b");
        let n = sim.signal("n");
        for (bits, exponent, unsigned, signed) in [
            (255u8, 15u8, 0u8, 255u8),
            (0, 15, 255, 255),
            (255, 14, 0, 1),
            (255, 3, 255, 255),
            (255, 0, 1, 1),
            (1, 15, 1, 1),
            (2, 14, 0, 0),
        ] {
            let mask = if bits == 0 { 255u8 } else { 0 };
            sim.modify(|io| {
                io.set(a, bits);
                io.set(b, bits);
                io.set(n, exponent);
            }).unwrap();
            sim.tick(clk).unwrap();
            for (name, expected) in [("u", unsigned), ("qu", unsigned), ("s", signed), ("qs", signed)] {
                let out = sim.signal(name);
                assert_eq!(sim.get_four_state(out), (BigUint::from(expected), BigUint::from(mask)), "{name} base={bits} exponent={exponent}");
            }
        }
    }

    // Check the payload as well as the mask. With a false integer
    // comparison, setting only the mask would encode Z instead of X.
    fn wide_relations_produce_x_for_either_unknown_operand(sim) {
        @omit_veryl;
        @build Simulator::builder(r#"
module Top (
    a: input logic<66>,
    b: input logic<66>,
    lt: output logic,
    ge: output logic,
    sa: input signed logic<130>,
    sb: input signed logic<130>,
    gt: output logic,
    le: output logic,
) {
    assign lt = a <: b;
    assign ge = a >= b;
    assign gt = sa >: sb;
    assign le = sa <= sb;
}
"#, "Top").four_state(true);

        for (left, right, first, second, high) in [
            ("a", "b", "lt", "ge", 65usize),
            ("sa", "sb", "gt", "le", 129),
        ] {
            let lhs = sim.signal(left);
            let rhs = sim.signal(right);
            let zero = BigUint::from(0u8);
            let one = BigUint::from(1u8);
            for index in [0, 64, high] {
                let bit = &one << index;
                for (value, mask) in [(&zero, &zero), (&zero, &bit), (&bit, &bit)] {
                    for swap in [false, true] {
                        let (a, b) = if swap { (rhs, lhs) } else { (lhs, rhs) };
                        sim.modify(|io| {
                            io.set_four_state(a, value.clone(), mask.clone());
                            io.set_four_state(b, zero.clone(), zero.clone());
                        }).unwrap();
                        for (out, known) in [(first, &zero), (second, &one)] {
                            let expected = if mask == &zero { (known, &zero) } else { (&one, &one) };
                            let (v, m) = sim.get_four_state(sim.signal(out));
                            assert_eq!((&v, &m), expected, "{out} bit={index} value={value} mask={mask} swap={swap}");
                        }
                    }
                }
            }
        }
    }

    fn ff_assert_uses_procedural_four_state_truth(sim) {
        @omit_veryl;
        @build Simulator::builder(r#"
module Top (
    clk: input clock,
    cond: input logic<130>,
) {
    always_ff (clk) {
        $assert_continue(cond, "bad condition");
    }
}
"#, "Top").four_state(true);

        let clk = sim.event("clk");
        let cond = sim.signal("cond");
        let known_one = BigUint::from(1u8) << 100usize;
        let unknown = BigUint::from(1u8) << 2usize;

        sim.modify(|io| {
            io.set_four_state(cond, &known_one | &unknown, unknown.clone());
        })
        .unwrap();
        sim.tick(clk).unwrap();
        assert!(bare(sim.drain_runtime_events()).is_empty());

        for (value, mask, label) in [
            (BigUint::from(0u8), BigUint::from(0u8), "0"),
            (unknown.clone(), unknown.clone(), "X"),
            (BigUint::from(0u8), unknown.clone(), "Z"),
        ] {
            sim.modify(|io| {
                io.set_four_state(cond, value.clone(), mask.clone());
            })
            .unwrap();
            sim.tick(clk).unwrap();
            assert_eq!(
                bare(sim.drain_runtime_events()),
                vec![celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"bad condition".to_vec()))],
                "cond={label}",
            );
        }
    }

    fn comb_assert_uses_procedural_four_state_truth(sim) {
        @omit_veryl;
        @build Simulator::builder(r#"
module Top (
    cond: input logic<130>,
) {
    always_comb {
        $assert_continue(cond, "bad condition");
    }
}
"#, "Top").four_state(true);

        let cond = sim.signal("cond");
        let known_one = BigUint::from(1u8) << 100usize;
        let unknown = BigUint::from(1u8) << 2usize;
        bare(sim.drain_runtime_events());

        for (unknown_value, label) in [(1u8, "X"), (0u8, "Z")] {
            sim.modify(|io| {
                io.set_four_state(
                    cond,
                    &known_one | (&unknown * unknown_value),
                    unknown.clone(),
                );
            })
            .unwrap();
            assert!(
                bare(sim.drain_runtime_events()).is_empty(),
                "known one plus {label} must pass",
            );

            sim.modify(|io| {
                io.set_four_state(cond, &unknown * unknown_value, unknown.clone());
            })
            .unwrap();
            assert_eq!(
                bare(sim.drain_runtime_events()),
                vec![celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"bad condition".to_vec()))],
                "only {label} must fail",
            );
        }
    }

}

/// The drained events without the time, scope, location and assertion of
/// their reports, which these tests do not check.
fn bare(events: Vec<celox::RuntimeEvent>) -> Vec<celox::RuntimeEvent> {
    events
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Report(report) => {
                celox::RuntimeEvent::Report(celox::Report::new(report.severity, report.message))
            }
            event => event,
        })
        .collect()
}
