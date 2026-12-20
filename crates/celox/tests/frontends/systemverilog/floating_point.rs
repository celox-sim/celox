use super::*;

sv_backends! {
    @direct
    fn wide_real_payloads_preserve_low_bit_rounding_and_overflow(sim) {
        @setup { let source = r#"
            module Top(input bit [1099:0] a,
                       output bit [63:0] db, output bit [31:0] sb,
                       output bit [1099:0] from_d, from_s);
                real d;
                shortreal s;
                assign d = a;
                assign s = a;
                assign db = $realtobits(d);
                assign sb = $shortrealtobits(s);
                assign from_d = d;
                assign from_s = s;
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("wide_real.sv"))], "Top");
        let a = sim.signal("a");
        let bit = |n: usize| BigUint::from(1u8) << n;
        // The bottom bit puts the input just above a midpoint for the
        // target precision, even when it is many words from the top.
        sim.modify(|io| io.set_wide(a, bit(128) + bit(75) + bit(0))).unwrap();
        assert_eq!(sim.get(sim.signal("db")), BigUint::from(0x47f0_0000_0000_0001u64));
        assert_eq!(sim.get(sim.signal("from_d")), bit(128) + bit(76));
        assert_eq!(sim.get(sim.signal("sb")), BigUint::from(f32::INFINITY.to_bits()));
        sim.modify(|io| io.set_wide(a, bit(100) + bit(76) + bit(0))).unwrap();
        assert_eq!(sim.get(sim.signal("sb")), BigUint::from(0x7180_0001u32));
        assert_eq!(sim.get(sim.signal("from_s")), bit(100) + bit(77));
        sim.modify(|io| io.set_wide(a, bit(1024))).unwrap();
        assert_eq!(sim.get(sim.signal("db")), BigUint::from(f64::INFINITY.to_bits()));
        assert_eq!(sim.get(sim.signal("from_d")), BigUint::default());
    }

    fn combinational_real_display_and_assertion_messages(sim) {
        @setup { let source = r#"
            module Top(input logic enabled, input logic [63:0] bits);
                real x;
                assign x = $bitstoreal(bits);
                always_comb if (enabled) begin
                    $display("comb=%.2f expression=%.1f", x, x * 2.0);
                    assert (x < 0.0) else $error("assert=%.2f", x);
                end
            endmodule
        "#; }
        @build Simulator::from_sv_sources(vec![(source, Path::new("real_comb_display.sv"))], "Top").four_state(true);
        bare(sim.drain_runtime_events());
        let enabled = sim.signal("enabled");
        let bits = sim.signal("bits");
        sim.modify(|io| { io.set(bits, 0x3ff8000000000000u64); io.set(enabled, 1u8); }).unwrap();
        assert_eq!(sim.get(sim.signal("x")), BigUint::from(0x3ff8000000000000u64));
        let events = bare(sim.drain_runtime_events());
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(events.contains(&celox::RuntimeEvent::Display { message: b"comb=1.50 expression=3.0".to_vec() }), "{events:?}");
        assert!(events.contains(&celox::RuntimeEvent::Report(celox::Report::new(celox::Severity::Error, b"assert=1.50".to_vec()))), "{events:?}");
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
