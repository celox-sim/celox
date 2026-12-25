use celox::{RuntimeErrorCode, Simulation};

#[test]
fn test_simulation_step() {
    let code = r#"
        module Top (
            clk: input  clock,
            rst: input  reset,
            cnt: output logic<8>
        ) {
            var counter: logic<8>;
            always_ff (clk, rst) {
                if_reset {
                    counter = 8'd0;
                } else {
                    counter = counter + 8'd1;
                }
            }
            assign cnt = counter;
        }
    "#;

    let mut vsim = Simulation::builder(code, "Top").build().unwrap();
    vsim.add_clock("clk", 10, 0); // period 10, delay 0
    let rst = vsim.signal("rst");
    let cnt = vsim.signal("cnt");

    // Release reset at t=0 (AsyncLow: rst=1 means inactive)
    vsim.modify(|io| io.set::<u8>(rst, 1)).unwrap();

    // Step 0: clk 0 -> 1 at t=0.
    vsim.step().unwrap();
    assert_eq!(vsim.time(), 0);
    let val0 = vsim.get(cnt);

    // Step 1: clk 1 -> 0 at t=5
    vsim.step().unwrap();
    assert_eq!(vsim.time(), 5);

    // Step 2: clk 0 -> 1 at t=10
    vsim.step().unwrap();
    assert_eq!(vsim.time(), 10);
    let val10 = vsim.get(cnt);

    // Assert that counter increments on clk edges
    assert!(val10 > val0);
}

#[test]
fn test_next_event_time() {
    let code = r#"
        module Top (
            clk: input clock
        ) {
            always_ff (clk) {}
        }
    "#;
    let mut vsim = Simulation::builder(code, "Top").build().unwrap();
    vsim.add_clock("clk", 100, 0); // period 100, delay 0

    assert_eq!(vsim.next_event_time(), Some(0));
    vsim.step().unwrap();
    assert_eq!(vsim.next_event_time(), Some(50));
    vsim.step().unwrap();
    assert_eq!(vsim.next_event_time(), Some(100));
}

#[test]
fn test_scheduled_clock_event_remains_one_shot() {
    let code = r#"
        module Top (
            clk: input clock
        ) {
            always_ff (clk) {}
        }
    "#;
    let mut vsim = Simulation::builder(code, "Top").build().unwrap();
    vsim.add_clock("clk", 10, 0);
    vsim.schedule("clk", 2, 0).unwrap();

    let event_times: Vec<_> = (0..4).map(|_| vsim.step().unwrap().unwrap()).collect();

    assert_eq!(event_times, vec![0, 2, 5, 10]);
    assert_eq!(vsim.next_event_time(), Some(15));
}

#[test]
fn test_scheduled_clock_event_does_not_duplicate_a_periodic_edge() {
    let code = r#"
        module Top (
            clk: input clock
        ) {
            always_ff (clk) {}
        }
    "#;
    let mut vsim = Simulation::builder(code, "Top").build().unwrap();
    let clk = vsim.signal("clk");
    vsim.add_clock("clk", 10, 0);
    vsim.schedule("clk", 0, 0).unwrap();

    assert_eq!(vsim.step().unwrap(), Some(0));
    assert_eq!(vsim.get(clk), 1u8.into());

    assert_eq!(vsim.step().unwrap(), Some(5));
    assert_eq!(vsim.get(clk), 0u8.into());
    assert_eq!(vsim.next_event_time(), Some(10));
}

#[test]
fn test_step_decorates_runtime_errors() {
    let code = r#"
        module Top (
            clk: input clock,
            start: input logic<8>,
            count: input logic<8>,
            q: output logic<8>
        ) {
            always_ff (clk) {
                q = 0;
                for i in start..count step *= 2 {
                    q = i as 8;
                }
            }
        }
    "#;

    let mut vsim = Simulation::builder(code, "Top").build().unwrap();
    let start = vsim.signal("start");
    let count = vsim.signal("count");

    vsim.modify(|io| {
        io.set(start, 0u8);
        io.set(count, 4u8);
    })
    .unwrap();
    vsim.add_clock("clk", 10, 0);

    assert_eq!(
        vsim.step().unwrap_err().to_string(),
        "Non-progressing for loop in always_ff (loop variable `i`): i"
    );
}

#[test]
fn test_simulation_by_id_methods_validate_before_enqueuing() {
    let code = r#"
        module Top (
            clk: input clock,
            q: output logic
        ) {
            always_ff (clk) {
                q = ~q;
            }
        }
    "#;
    let mut sim = Simulation::builder(code, "Top").build().unwrap();
    let events = sim.named_events();
    assert_eq!(events.len(), 1);
    let event_id = events[0].id as u32;
    assert_eq!(event_id, 0);
    let first_unknown_id = events.len() as u32;

    assert_eq!(sim.next_event_time(), None);
    assert_eq!(
        sim.schedule_by_id(first_unknown_id, 5, 1),
        Err(RuntimeErrorCode::NotAnEvent(format!(
            "event_id={first_unknown_id}"
        )))
    );
    assert_eq!(
        sim.schedule_by_id(u32::MAX, 5, 1),
        Err(RuntimeErrorCode::NotAnEvent(format!(
            "event_id={}",
            u32::MAX
        )))
    );
    assert_eq!(
        sim.try_add_clock_by_id(first_unknown_id, 10, 0),
        Err(RuntimeErrorCode::NotAnEvent(format!(
            "event_id={first_unknown_id}"
        )))
    );
    assert_eq!(
        sim.try_add_clock_by_id(u32::MAX, 10, 0),
        Err(RuntimeErrorCode::NotAnEvent(format!(
            "event_id={}",
            u32::MAX
        )))
    );

    sim.add_clock_by_id(first_unknown_id, 10, 0);
    sim.add_clock_by_id(u32::MAX, 10, 0);
    assert_eq!(sim.next_event_time(), None);

    sim.try_add_clock_by_id(event_id, 10, 30).unwrap();
    assert_eq!(sim.next_event_time(), Some(30));
    sim.add_clock_by_id(event_id, 10, 20);
    assert_eq!(sim.next_event_time(), Some(20));
    sim.schedule_by_id(event_id, 5, 1).unwrap();
    assert_eq!(sim.next_event_time(), Some(5));
}

#[test]
fn test_simulation_by_id_methods_reject_ids_when_no_events_exist() {
    let code = r#"
        module Top (
            q: output logic
        ) {
            assign q = 0;
        }
    "#;
    let mut sim = Simulation::builder(code, "Top").build().unwrap();
    assert!(sim.named_events().is_empty());

    assert_eq!(
        sim.schedule_by_id(0, 5, 1),
        Err(RuntimeErrorCode::NotAnEvent("event_id=0".to_string()))
    );
    assert_eq!(
        sim.try_add_clock_by_id(0, 10, 0),
        Err(RuntimeErrorCode::NotAnEvent("event_id=0".to_string()))
    );
    sim.add_clock_by_id(0, 10, 0);
    assert_eq!(sim.next_event_time(), None);
}

#[test]
fn host_writes_settle_combinationally_driven_events() {
    use std::path::Path;

    // 1. Gated clock driven by enabling `en` while `clk` stays high (2-state & 4-state, JIT & interp).
    let gated_sv = r#"
        module Top(
            input logic clk,
            input logic en,
            input logic [7:0] d,
            output logic [7:0] q
        );
            wire gclk = clk & en;
            always_ff @(posedge gclk) q <= d;
        endmodule
    "#;
    fn check_gated<B: celox::SimBackend>(mut sim: Simulation<B>, four_state: bool) {
        let clk = sim.signal("clk");
        let en = sim.signal("en");
        let d = sim.signal("d");
        let q = sim.signal("q");

        sim.modify(|io| {
            io.set(clk, 1u8);
            io.set(en, 0u8);
            io.set(d, 0x5au8);
        })
        .unwrap();
        // In 2-state, `gclk` stays 0 so no event changed; in 4-state it moved X -> 0.
        assert_eq!(sim.step().unwrap(), four_state.then_some(0));
        if four_state {
            // In 4-state, `gclk` went X -> 0 (falling edge only), so `q` stays X.
            let (_, mask) = sim.get_four_state(q);
            assert_ne!(mask, 0u8.into());
        } else {
            assert_eq!(sim.get(q), 0u8.into());
        }

        // Changing unrelated data `d` does not schedule a spurious host step.
        sim.modify(|io| io.set(d, 0x5au8)).unwrap();
        assert_eq!(sim.next_event_time(), None);

        // Raising `en` while `clk` is high creates a rising edge on `gclk`.
        sim.modify(|io| io.set(en, 1u8)).unwrap();
        assert_eq!(sim.next_event_time(), Some(0));
        assert_eq!(sim.step().unwrap(), Some(0));
        assert_eq!(sim.get(q), 0x5au8.into());
        assert_eq!(sim.next_event_time(), None);
    }

    for four_state in [false, true] {
        check_gated(
            Simulation::from_sv_sources(vec![(gated_sv, Path::new("gated.sv"))], "Top")
                .four_state(four_state)
                .build_interpreter()
                .unwrap(),
            four_state,
        );
        check_gated(
            Simulation::from_sv_sources(vec![(gated_sv, Path::new("gated.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap(),
            four_state,
        );
    }

    // 2. Pure data-driven clock (`wire c = a & b`) with no parent clock event at all.
    let data_clk_sv = r#"
        module Top(
            input logic a,
            input logic b,
            input logic [7:0] d,
            output logic [7:0] q
        );
            wire c = a & b;
            always_ff @(posedge c) q <= d;
        endmodule
    "#;
    for interp in [true, false] {
        let builder =
            Simulation::from_sv_sources(vec![(data_clk_sv, Path::new("data_clk.sv"))], "Top");
        if interp {
            let mut sim = builder.build_interpreter().unwrap();
            let (a, b, d, q) = (
                sim.signal("a"),
                sim.signal("b"),
                sim.signal("d"),
                sim.signal("q"),
            );
            sim.modify(|io| {
                io.set(a, 1u8);
                io.set(b, 0u8);
                io.set(d, 0x3cu8);
            })
            .unwrap();
            sim.step().unwrap();
            assert_eq!(sim.get(q), 0u8.into());
            sim.modify(|io| io.set(b, 1u8)).unwrap();
            assert_eq!(sim.step().unwrap(), Some(0));
            assert_eq!(sim.get(q), 0x3cu8.into());
        } else {
            let mut sim = builder.build().unwrap();
            let (a, b, d, q) = (
                sim.signal("a"),
                sim.signal("b"),
                sim.signal("d"),
                sim.signal("q"),
            );
            sim.modify(|io| {
                io.set(a, 1u8);
                io.set(b, 0u8);
                io.set(d, 0x3cu8);
            })
            .unwrap();
            sim.step().unwrap();
            assert_eq!(sim.get(q), 0u8.into());
            sim.modify(|io| io.set(b, 1u8)).unwrap();
            assert_eq!(sim.step().unwrap(), Some(0));
            assert_eq!(sim.get(q), 0x3cu8.into());
        }
    }

    // 3. Combinational async reset (`wire rst_int = rst_a | rst_b`).
    let comb_rst_sv = r#"
        module Top(
            input logic clk,
            input logic rst_a,
            input logic rst_b,
            input logic [7:0] d,
            output logic [7:0] q
        );
            wire rst_int = rst_a | rst_b;
            always_ff @(posedge clk or posedge rst_int) begin
                if (rst_int) q <= 8'h77;
                else q <= d;
            end
        endmodule
    "#;
    {
        let mut sim =
            Simulation::from_sv_sources(vec![(comb_rst_sv, Path::new("comb_rst.sv"))], "Top")
                .build()
                .unwrap();
        let (clk, rst_b, d, q) = (
            sim.signal("clk"),
            sim.signal("rst_b"),
            sim.signal("d"),
            sim.signal("q"),
        );
        sim.modify(|io| {
            io.set(clk, 1u8);
            io.set(d, 0x12u8);
        })
        .unwrap();
        sim.step().unwrap();
        assert_eq!(sim.get(q), 0x12u8.into());

        sim.modify(|io| io.set(rst_b, 1u8)).unwrap();
        assert_eq!(sim.step().unwrap(), Some(0));
        assert_eq!(sim.get(q), 0x77u8.into());
    }

    // 4. Raw memory write + `note_raw_writes` also triggers the gated clock.
    {
        let mut sim = Simulation::from_sv_sources(vec![(gated_sv, Path::new("gated.sv"))], "Top")
            .build()
            .unwrap();
        let (clk, en, d, q) = (
            sim.signal("clk"),
            sim.signal("en"),
            sim.signal("d"),
            sim.signal("q"),
        );
        sim.modify(|io| {
            io.set(clk, 1u8);
            io.set(en, 0u8);
            io.set(d, 0xa5u8);
        })
        .unwrap();
        sim.step().unwrap();
        let en_offset = sim.signal_layout(en).offset;
        let (ptr, len) = sim.memory_as_mut_ptr();
        assert!(en_offset < len);
        // SAFETY: `en` is a 1-bit scalar located within the simulation memory buffer.
        unsafe { *ptr.add(en_offset) = 1 };
        sim.note_raw_writes();
        assert_eq!(sim.step().unwrap(), Some(0));
        assert_eq!(sim.get(q), 0xa5u8.into());
    }

    // 5. With a periodic clock, a host write to `en` settles at the current time
    //    before advancing to the next scheduled clock edge.
    {
        let periodic_gated_sv = r#"
            module Top(
                input logic clk,
                input logic en,
                input logic [7:0] d,
                output logic [7:0] direct,
                output logic [7:0] q
            );
                wire gclk = clk & en;
                always_ff @(posedge clk) direct <= d;
                always_ff @(posedge gclk) q <= d;
            endmodule
        "#;
        let mut sim = Simulation::from_sv_sources(
            vec![(periodic_gated_sv, Path::new("periodic_gated.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let (en, d, q) = (sim.signal("en"), sim.signal("d"), sim.signal("q"));
        sim.add_clock("clk", 10, 5);
        sim.modify(|io| {
            io.set(en, 0u8);
            io.set(d, 0x44u8);
        })
        .unwrap();
        assert_eq!(sim.next_event_time(), Some(5));
        assert_eq!(sim.step().unwrap(), Some(5));
        assert_eq!(sim.get(q), 0u8.into());

        // At t=5 `clk` is high; enabling `en` fires `gclk` at t=5, then `step` advances to t=10.
        sim.modify(|io| io.set(en, 1u8)).unwrap();
        assert_eq!(sim.next_event_time(), Some(5));
        assert_eq!(sim.step().unwrap(), Some(10));
        assert_eq!(sim.get(q), 0x44u8.into());
    }

    // 6. Ordinary synchronous designs without combinational events do NOT mark
    //    `host_pending` on non-event data writes.
    {
        let sync_sv = r#"
            module Top(
                input logic clk,
                input logic [7:0] d,
                output logic [7:0] q
            );
                always_ff @(posedge clk) q <= d;
            endmodule
        "#;
        let mut sim = Simulation::from_sv_sources(vec![(sync_sv, Path::new("sync.sv"))], "Top")
            .build()
            .unwrap();
        let d = sim.signal("d");
        sim.add_clock("clk", 10, 5);
        sim.modify(|io| io.set(d, 0x99u8)).unwrap();
        assert_eq!(sim.next_event_time(), Some(5));
    }
}
