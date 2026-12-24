use super::*;

sv_backends! {
    // An omitted index skips the string's only dimension, so the body runs
    // once whatever the string's length (12.7.3).
    fn string_foreach_omitted_index_runs_once(sim) {
        @setup {
            let source = r#"
                module Top;
                    string s = "abc";
                    string empty;
                    int n, m;
                    initial begin
                        foreach (s[]) n++;
                        foreach (empty[]) m++;
                        $display("%0d %0d", n, m);
                    end
                endmodule
            "#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("omitted.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.drain_runtime_events(), vec![
            celox::RuntimeEvent::Display { message: b"1 1".to_vec() },
        ]);
    }
}

#[test]
fn string_array_mutations_require_a_complete_element() {
    for receiver in ["names", "names[0]", "names[0:1]"] {
        let source =
            format!("module Top; string names[2][2]; initial {receiver}.putc(0, \"a\"); endmodule");
        assert!(
            Simulator::from_sv_sources(vec![(&source, Path::new("strings.sv"))], "Top")
                .build_cranelift()
                .is_err(),
            "array-valued receiver accepted: {source}"
        );
    }
}

#[test]
fn fixed_string_array_state_roundtrip() {
    let source = r#"
        module Top(output bit same);
            timeunit 1ns / 1ns;
            string words[3];
            initial begin
                words[0] = {"ke", "pt"};
                words[1] = {"al", "so"};
                words[2] = {"sa", "fe"};
                #2;
                same = words[0] == "kept" && words[1] == "also" && words[2] == "safe";
            end
        endmodule
    "#;
    for four_state in [false, true] {
        let build = || {
            celox::Simulation::from_sv_sources(vec![(source, Path::new("strings.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap()
        };
        let mut first = build();
        first.run_until(1).unwrap();
        let checkpoint = first.save_state().unwrap();
        let mut bytes = Vec::new();
        checkpoint.write_to(&mut bytes).unwrap();
        let checkpoint = celox::StateFile::read_from(bytes.as_slice()).unwrap();
        let mut loaded = build();
        loaded.load_state(&checkpoint).unwrap();
        loaded.run_until(2).unwrap();
        let same = loaded.signal("same");
        assert_eq!(loaded.get(same), 1u8.into());
    }
}

#[test]
fn automatic_strings_cannot_receive_nonblocking_character_assignments() {
    for declaration in ["automatic string s;", "automatic string s[1];"] {
        let lhs = if declaration.contains('[') {
            "s[0][0]"
        } else {
            "s[0]"
        };
        let source = format!("module Top; initial begin {declaration} {lhs} <= 65; end endmodule");
        let Err(error) =
            Simulator::from_sv_sources(vec![(&source, Path::new("strings.sv"))], "Top")
                .build_cranelift()
        else {
            panic!("accepted an NBA to {lhs}")
        };
        assert!(
            error
                .to_string()
                .contains("nonblocking character assignment to an automatic string"),
            "{error}"
        );
    }
}

#[test]
fn a_static_string_formal_survives_character_nba_publication() {
    let source = r#"`timescale 1ps/1ps
module Top(output bit same);
    task static replace(input string text);
        text[0] <= "X";
        #1; same = text == "Xbc";
    endtask
    initial replace("abc");
endmodule"#;
    let mut sim = celox::Simulation::from_sv_sources(vec![(source, Path::new("formal.sv"))], "Top")
        .build_native()
        .unwrap();
    sim.run_until(2).unwrap();
    assert_eq!(sim.get(sim.signal("same")), 1u8.into());
}

#[test]
fn string_literals_replicated_by_a_variable_count() {
    // A replication of string literals by a count that is not constant is a
    // string replication (IEEE 1800-2023 Table 6-9, 11.4.12.2): the result
    // is that many copies, none for a zero count. A negative count, which
    // the multiplier must not be, gives none too. A constant count keeps the
    // integral replication.
    let source = r#"
        module Top(output bit ok, output int dash_len, output bit [23:0] packed_value);
            int three = 3;
            int zero = 0;
            int negative = -2;
            initial begin
                string dash = {three{"-"}};
                string pair = {three{"ab", "c"}};
                string none = {zero{"x"}};
                string below = {negative{"x"}};
                string framed = {"<", {three - 1{" "}}, ">"};
                packed_value = {3{"a"}};
                dash_len = dash.len();
                ok = dash == "---" && pair == "abcabcabc" && none == "" && below == ""
                    && framed == "<  >";
            end
        endmodule
    "#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("strings.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(0).unwrap();
        let ok = sim.signal("ok");
        let dash_len = sim.signal("dash_len");
        let packed_value = sim.signal("packed_value");
        assert_eq!(sim.get(ok), 1u8.into(), "four-state {four_state}");
        assert_eq!(sim.get(dash_len), 3u8.into(), "four-state {four_state}");
        assert_eq!(
            sim.get(packed_value),
            0x61_61_61u32.into(),
            "four-state {four_state}"
        );
    }
}

#[test]
fn unused_automatic_string_argument_avoids_per_slot_native_service_calls() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [31:0] count_out);
    bit clk;
    logic [31:0] count = 0;
    logic [31:0] next_count;
    assign count_out = next_count;

    task automatic step;
        input string unused_name;
        input logic [31:0] value;
        next_count = value + 1;
    endtask

    always @* step("inc", count);
    always #5 clk = ~clk;

    always @(posedge clk) begin
        count <= next_count;
        if (count == 1999) begin
            $finish;
        end
    end
endmodule"#;
    let mut native =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("unused_str.sv"))], "Top")
            .four_state(false)
            .build_native()
            .unwrap();
    native.run_until(100_000).unwrap();
    assert_eq!(native.get(native.signal("count_out")), 2000u32.into());
    let stats = native.scheduler_stats();
    assert_eq!(stats.native_service_calls, 0, "{stats:?}");

    let mut interp =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("unused_str.sv"))], "Top")
            .four_state(false)
            .build_interpreter()
            .unwrap();
    interp.run_until(100_000).unwrap();
    assert_eq!(interp.get(interp.signal("count_out")), 2000u32.into());
}

#[test]
fn used_constant_string_in_comb_task_avoids_native_service_calls_and_survives_state_file() {
    let source = r#"`timescale 1ns/1ns
module Top(output logic [31:0] count_out, output bit matched);
    bit clk;
    logic [31:0] count = 0;
    logic [31:0] next_count;
    string last_op;
    assign count_out = next_count;
    assign matched = (last_op == "inc");

    task automatic step;
        input string name;
        input logic [31:0] value;
        next_count = value + 1;
        last_op = name;
    endtask

    always @* step("inc", count);
    always #5 clk = ~clk;

    always @(posedge clk) begin
        count <= next_count;
        if (count == 1999) begin
            $finish;
        end
    end
endmodule"#;
    let mut native =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("used_str.sv"))], "Top")
            .four_state(false)
            .build_native()
            .unwrap();
    native.run_until(500).unwrap();
    assert_eq!(native.get(native.signal("matched")), 1u8.into());
    let saved = native.save_state().unwrap();

    let mut restored =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("used_str.sv"))], "Top")
            .four_state(false)
            .build_native()
            .unwrap();
    restored.load_state(&saved).unwrap();
    restored.run_until(100_000).unwrap();
    assert_eq!(restored.get(restored.signal("count_out")), 2000u32.into());
    assert_eq!(restored.get(restored.signal("matched")), 1u8.into());
    let stats = restored.scheduler_stats();
    assert_eq!(stats.native_service_calls, 0, "{stats:?}");

    let mut tiered =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("used_str.sv"))], "Top")
            .four_state(false)
            .build_tiered()
            .unwrap();
    tiered.run_until(100_000).unwrap();
    assert_eq!(tiered.get(tiered.signal("count_out")), 2000u32.into());
    assert_eq!(tiered.get(tiered.signal("matched")), 1u8.into());
}

#[test]
fn unused_automatic_input_preserves_actual_side_effects_and_static_formals() {
    let source = r#"
module Top(output int side_effects, output bit static_kept);
    int calls = 0;

    function automatic string bump();
        calls = calls + 1;
        return "hi";
    endfunction

    task automatic ignore_arg(input string unused_name);
    endtask

    task static record_static(input string kept);
    endtask

    initial begin
        ignore_arg(bump());
        record_static("saved");
        side_effects = calls;
        static_kept = (record_static.kept == "saved");
    end
endmodule"#;
    for four_state in [false, true] {
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("side_effects.sv"))], "Top")
                .four_state(four_state)
                .build()
                .unwrap();
        sim.run_until(0).unwrap();
        assert_eq!(
            sim.get(sim.signal("side_effects")),
            1u32.into(),
            "four-state {four_state}"
        );
        assert_eq!(
            sim.get(sim.signal("static_kept")),
            1u8.into(),
            "four-state {four_state}"
        );
    }
}

#[test]
fn inline_heap_attention_still_triggers_gc_and_faults_in_compiled_scheduler() {
    // Dynamic string allocation crossing MIN_COLLECTION_INTERVAL (1024) must
    // still return to the host for garbage collection even without SLOT_END
    // service calls.
    let gc_source = r#"`timescale 1ns/1ns
module Top(output int done_count);
    bit clk;
    int n = 0;
    string s;
    assign done_count = n;
    always #5 clk = ~clk;
    always @(posedge clk) begin
        s.itoa(n);
        n <= n + 1;
        if (n == 1500) $finish;
    end
endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(gc_source, Path::new("inline_gc.sv"))], "Top")
            .four_state(false)
            .build_native()
            .unwrap();
    sim.run_until(100_000).unwrap();
    assert_eq!(sim.get(sim.signal("done_count")), 1500u32.into());
    let stats = sim.scheduler_stats();
    assert_eq!(stats.native_service_calls, 0, "{stats:?}");
    // Multiple compiled runs confirm the inline attention flag returned to host
    // when the heap crossed the collection threshold.
    assert!(stats.compiled_runs >= 2, "{stats:?}");

    // A null dereference fault inside the compiled scheduler must still be
    // surfaced immediately via the inline attention check.
    let fault_source = r#"`timescale 1ns/1ns
module Top;
    class Box;
        int x;
    endclass
    bit clk;
    int n = 0;
    Box b;
    always #5 clk = ~clk;
    always @(posedge clk) begin
        n <= n + 1;
        if (n == 5) b.x = 1;
    end
endmodule"#;
    let mut fault_sim = celox::Simulation::from_sv_sources(
        vec![(fault_source, Path::new("inline_fault.sv"))],
        "Top",
    )
    .four_state(false)
    .build_native()
    .unwrap();
    let err = fault_sim.run_until(200).unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("null"),
        "expected null dereference error, got: {err}"
    );
}
