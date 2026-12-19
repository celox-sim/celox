use celox::{BigUint, Simulator};

#[path = "test_utils/mod.rs"]
#[macro_use]
mod test_utils;

all_backends! {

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
