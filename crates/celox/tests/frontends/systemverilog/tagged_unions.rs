use super::*;

#[test]
fn packed_union_fields_check_the_tag_of_the_selected_element() {
    for statement in ["y = p.slots[i].Data;", "p.slots[i].Data[2:0] = 3;"] {
        let source = format!(
            r#"
            module Top(output logic [7:0] y);
                typedef union tagged packed {{ void Empty; logic [7:0] Data; }} item_t;
                typedef struct {{ item_t slots[3:2]; }} frame_t;
                frame_t p;
                int i;
                initial begin
                    p.slots[2] = tagged Data 8'h55;
                    p.slots[3] = tagged Empty;
                    i = 3;
                    {statement}
                end
            endmodule
            "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, Path::new("tagged_slots.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let error = sim.step().unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
    }
}

#[test]
fn continuous_assignment_cannot_set_an_elements_tag_from_bits() {
    let source = r#"
        module Top(input logic [8:0] bits);
            typedef union tagged packed { void Empty; logic [7:0] Data; } item_t;
            typedef struct { item_t slots[3:2]; } frame_t;
            frame_t p;
            assign p.slots[2] = bits;
        endmodule
    "#;
    let error = celox_sv_analyzer::analyze_source(source, Path::new("assign_slot.sv"))
        .expect_err("raw bits cannot set a union tag");
    assert!(error.to_string().contains("same union type"), "{error}");
}

#[test]
fn packed_union_array_fields_reject_updates_that_forge_a_tag() {
    for statement in [
        "p.slots[i] = 9'h155;",
        "p.slots[i][8] = 1;",
        "p.slots[i]++;",
        "bad(p.slots[i]);",
    ] {
        let source = format!(
            r#"
            module Top;
                typedef union tagged packed {{ void Empty; logic [7:0] Data; }} item_t;
                typedef struct {{ item_t slots[3:2]; }} frame_t;
                frame_t p;
                int i;
                task automatic bad(output logic [8:0] bits); bits = 9'h155; endtask
                initial begin
                    i = 2;
                    p.slots[i] = tagged Empty;
                    {statement}
                end
            endmodule
            "#
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("invalid_slots.sv")).is_err(),
            "{statement}"
        );
    }
}

#[test]
fn container_record_arrays_check_the_indexed_elements_tag() {
    for statement in [
        "y = q[0].items[i].u.Full;",
        "q[0].items[i].u.Full = 42;",
        "y = q.pop_front().items[i].u.Full;",
        "y = mixed[i].u.Full;",
        "mixed[i].u.Full = 42;",
    ] {
        let source = format!(
            r#"
            module Top(output logic [7:0] y);
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} variant_t;
                typedef struct {{ variant_t u; logic [7:0] neighbor; }} item_t;
                typedef struct {{ item_t items[2]; }} packet_t;
                typedef struct {{ variant_t u; byte neighbor; }} mixed_t;
                mixed_t mixed[2];
                packet_t q[$], blank;
                int i;
                initial begin
                    q.push_back(blank);
                    i = 1;
                    q[0].items[0].u = tagged Full 31;
                    q[0].items[i].u = tagged Empty;
                    mixed[i].u = tagged Empty;
                    if (q[0].items[0].u.Full != 31) $fatal;
                    {statement}
                end
            endmodule
            "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("tagged_record.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let error = sim.step().unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
    }
}

#[test]
fn inactive_payload_is_checked_before_indexing_a_record_array() {
    for statement in [
        "y = u.Payload.items[i].value;",
        "u.Payload.items[i].value = 41;",
        "u.Payload.items[i].value[3:0] = 3;",
        "u.Payload.items[i].value++;",
    ] {
        let source = format!(
            r#"
            module Top(output int y);
                typedef struct {{ int value; }} item_t;
                typedef struct {{ item_t items[2]; }} data_t;
                typedef union tagged {{ void Empty; data_t Payload; int Other[]; }} variant_t;
                variant_t u;
                int i;
                initial begin
                    i = 1;
                    u = tagged Empty;
                    {statement}
                end
            endmodule
            "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("inactive_payload.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let error = sim.step().unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
    }
}

#[test]
fn inactive_member_read_and_write_report_runtime_errors() {
    for statement in [
        "y = item.Full;",
        "item.Full = 8'hff;",
        "y = row[i].Full;",
        "row[i].Full[3:0] = 4'hf;",
        "row[i].Full[3:0] = '{1'b1, 1'b0, 1'b1, 1'b0};",
    ] {
        let source = format!(
            r#"
            module Top(output logic [7:0] y);
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} value_t;
                value_t item, row[2];
                int i;
                initial begin
                    i = 1;
                    item = tagged Empty;
                    row = '{{tagged Full 8'h42, tagged Empty}};
                    {statement}
                end
            endmodule
        "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("tagged_error.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let error = sim.step().unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
    }
}

#[test]
fn virtual_interface_fields_reject_integral_updates_to_tagged_unions() {
    for update in [
        "v.rec.item += 1;",
        "v.items[i].item |= 1;",
        "v.item -= 1;",
        "v.options[i] <<= 1;",
        "v.item++;",
    ] {
        let source = format!(
            "interface Bus;
                typedef union tagged packed {{ void Empty; bit [7:0] Full; }} item_t;
                typedef struct packed {{ item_t item; bit [3:0] n; }} record_t;
                record_t rec;
                record_t [1:0] items;
                item_t item;
                item_t [1:0] options;
            endinterface
            module Top;
                Bus bus();
                virtual Bus v = bus;
                int i;
                initial {update}
            endmodule"
        );
        let Err(error) = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("tagged_virtual.sv"))],
            "Top",
        )
        .build_interpreter() else {
            panic!("accepted {update}");
        };
        assert!(
            error.to_string().contains("tagged union"),
            "{update}: {error}"
        );
    }
}

#[test]
fn virtual_interface_fields_check_the_selected_instances_tag() {
    for statement in [
        "y = v.item.Full;",
        "v.item.Full = 1;",
        "v.item.Full[2:1] <= 3;",
        "v.item.Full += 1;",
    ] {
        let source = format!(
            r#"`timescale 1ns/1ns
            interface Bus;
                typedef union tagged packed {{ void Empty; bit [7:0] Full; }} option_t;
                option_t item;
            endinterface
            module Top(output bit [7:0] y);
                Bus a(), b();
                virtual Bus v;
                initial begin
                    a.item = tagged Full 8'h55;
                    b.item = tagged Empty;
                    v = a;
                    {statement}
                    #1;
                    v = b;
                    {statement}
                end
            endmodule
            "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("tagged_virtual.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        sim.run_until(0).unwrap();
        let error = sim.run_until(2).expect_err(statement);
        assert!(
            error.to_string().contains("tagged union member"),
            "{statement}: {error}"
        );
    }
}

/// A member of an element of a packed array member that a path through a
/// member of a tagged union selects, at a constant or a run-time index, is
/// read and written while the member is active, and checks the tag
/// otherwise (IEEE 1800-2023 7.3.2).
#[test]
fn members_of_array_elements_under_tags_check_the_tag() {
    let types = r#"
                typedef struct packed { logic [3:0] q; logic qe; } k_t;
                typedef struct packed { k_t [3:0] regs; } p_t;
                typedef union tagged packed { p_t Payload; logic [19:0] Other; } u_t;
    "#;
    let active = format!(
        r#"`timescale 1ns/1ns
            module Top;
                {types}
                u_t u;
                int i;
                logic [3:0] a, b;
                initial begin
                    u = tagged Payload '0;
                    i = 2;
                    u.Payload.regs[i].q = 4'h9;
                    u.Payload.regs[1].q = 4'h6;
                    a = u.Payload.regs[i].q;
                    b = u.Payload.regs[1].q;
                    $display("%h %h %h", a, b, u);
                end
            endmodule
        "#
    );
    let mut sim = celox::Simulation::from_sv_sources(
        vec![(&active, std::path::Path::new("tagged_elements.sv"))],
        "Top",
    )
    .build()
    .unwrap();
    sim.run_until(10).unwrap();
    let lines: Vec<_> = sim
        .drain_runtime_events()
        .into_iter()
        .filter_map(|event| match event {
            celox::RuntimeEvent::Display { message } => {
                Some(String::from_utf8_lossy(&message).into_owned())
            }
            _ => None,
        })
        .collect();
    assert_eq!(lines, ["9 6 004980"]);
    for statement in [
        "y = u.Payload.regs[i].q;",
        "y = u.Payload.regs[1].q;",
        "u.Payload.regs[i].q = 4'hf;",
        "u.Payload.regs[1].q = 4'hf;",
    ] {
        let source = format!(
            r#"
            module Top(output logic [3:0] y);
                {types}
                u_t u;
                int i;
                initial begin
                    u = tagged Other 20'h12345;
                    i = 1;
                    {statement}
                end
            endmodule
        "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, std::path::Path::new("tagged_elements.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let error = sim.step().unwrap_err();
        assert!(
            error.to_string().contains("tagged union member"),
            "{statement}: {error}"
        );
    }
}

#[test]
fn rejects_invalid_tagged_constructors() {
    for rhs in [
        "tagged Missing 1",
        "tagged Empty 1",
        "tagged Full",
        "8'hff",
        "other",
    ] {
        let source = format!(
            r#"
            module Top;
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} first_t;
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} second_t;
                first_t item;
                second_t other;
                initial item = {rhs};
            endmodule
        "#
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, std::path::Path::new("tagged_invalid.sv"))
                .is_err(),
            "{rhs}"
        );
    }
}

sv_backends! {
    fn inactive_read_fails_on_clock(sim) {
        @setup {
            let source = r#"
                module Top(input bit clk, output logic [7:0] y);
                    union tagged packed { void Empty; logic [7:0] Full; } item;
                    always_ff @(posedge clk) begin
                        item = tagged Empty;
                        y <= item.Full;
                    end
                endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("tagged_read.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        assert!(sim.tick(clk).is_err());
        let reports: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .map(|event| match event {
                celox::RuntimeEvent::Report(report) => (report.severity, report.message),
                event => panic!("unexpected event {event:?}"),
            })
            .collect();
        assert_eq!(reports, vec![(
            celox::Severity::Fatal,
            b"tagged union member does not match the active tag".to_vec(),
        )]);
    }
    fn inactive_write_fails_on_clock(sim) {
        @setup {
            let source = r#"
                module Top(input bit clk, output logic [7:0] y);
                    union tagged packed { void Empty; logic [7:0] Full; } item;
                    always_ff @(posedge clk) begin
                        item = tagged Empty;
                        item.Full = 8'hff;
                        y <= 0;
                    end
                endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("tagged_write.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        assert!(sim.tick(clk).is_err());
        let reports: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .map(|event| match event {
                celox::RuntimeEvent::Report(report) => (report.severity, report.message),
                event => panic!("unexpected event {event:?}"),
            })
            .collect();
        assert_eq!(reports, vec![(
            celox::Severity::Fatal,
            b"tagged union member does not match the active tag".to_vec(),
        )]);
    }
    fn uninitialized_tag_fails_on_clock(sim) {
        @setup {
            let source = r#"
                module Top(input bit clk, output logic [7:0] y);
                    union tagged packed { void Empty; logic [7:0] Full; } item;
                    always_ff @(posedge clk) y <= item.Full;
                endmodule
            "#;
        }
        @build Simulator::from_sv_sources(vec![(source, Path::new("tagged_unknown.sv"))], "Top").four_state(true);
        let clk = sim.event("clk");
        assert!(sim.tick(clk).is_err());
        let reports: Vec<_> = sim
            .drain_runtime_events()
            .into_iter()
            .map(|event| match event {
                celox::RuntimeEvent::Report(report) => (report.severity, report.message),
                event => panic!("unexpected event {event:?}"),
            })
            .collect();
        assert_eq!(reports, vec![(
            celox::Severity::Fatal,
            b"tagged union member does not match the active tag".to_vec(),
        )]);
    }
}

#[test]
fn rejects_writes_that_bypass_the_tag() {
    for statement in [
        "item[8] = 1;",
        "item += 1;",
        "item++;",
        "{item} = 9'h100;",
        "{item.Full} = 8'hff;",
        "assign item.Full = 8'hff;",
    ] {
        let source = format!(
            "module Top; union tagged packed {{ void Empty; logic [7:0] Full; }} item; {} endmodule",
            if statement.starts_with("assign") {
                statement.to_owned()
            } else {
                format!("initial begin {statement} end")
            }
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("tagged_write.sv")).is_err(),
            "{statement}"
        );
    }
}

#[test]
fn ports_reject_fabricated_tags_and_different_union_types() {
    for (direction, actual_type, expr) in [
        ("input", "logic [8:0]", "value"),
        ("output", "logic [8:0]", "value"),
        ("input", "Types::second_t", "value"),
        ("input", "Types::first_t", "9'h100"),
    ] {
        let source = format!(
            r#"
            package Types;
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} first_t;
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} second_t;
            endpackage
            module Child({direction} Types::first_t item); endmodule
            module Top;
                {actual_type} value;
                Child child(.item({expr}));
            endmodule
        "#
        );
        let result = celox::Simulation::from_sv_sources(
            vec![(&source, Path::new("tagged_ports_invalid.sv"))],
            "Top",
        )
        .build();
        let error = match result {
            Ok(_) => panic!("incompatible tagged union port must fail"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("requires a signal"), "{error}");
    }
}

#[test]
fn writable_arguments_check_active_tags_and_recheck_copyout() {
    for (setup, body, call) in [
        (
            "item = tagged Empty;",
            "value = 42;",
            "set_value(item.Full);",
        ),
        (
            "item = tagged Empty;",
            "value += 1;",
            "increment(item.Full);",
        ),
        (
            "item = tagged Full 0;",
            "item = tagged Empty; value = 42;",
            "set_value(item.Full);",
        ),
        (
            "item = tagged Empty;",
            "value = 42;",
            "count = $sscanf(\"42\", \"%d\", item.Full);",
        ),
        (
            "item = tagged Full 123;",
            "value = 42;",
            "count = $dist_uniform(item.Full, change_tag(), 10);",
        ),
        (
            "item = tagged Full 0; other = tagged Empty;",
            "value = 42;",
            "set_value({item.Full[3:0], other.Full[3:0]});",
        ),
    ] {
        let source = format!(
            r#"
            module Top(output logic [7:0] y);
                union tagged packed {{ void Empty; logic [7:0] Full; }} item, other;
                int count;
                function automatic int change_tag(); item = tagged Empty; return 1; endfunction
                task automatic set_value(output logic [7:0] value); {body} endtask
                task automatic increment(inout logic [7:0] value); {body} endtask
                initial begin {setup} {call} y = 0; end
            endmodule
        "#
        );
        let mut sim = celox::Simulation::from_sv_sources(
            vec![(&source, Path::new("tagged_argument_error.sv"))],
            "Top",
        )
        .build()
        .unwrap();
        let error = sim.step().unwrap_err();
        assert!(error.to_string().contains("tagged union member"), "{error}");
    }
}

#[test]
fn copyout_rejects_fabricated_union_tags() {
    for direction in ["output", "inout"] {
        for actual in ["item", "{item}"] {
            let source = format!(
                r#"
                module Top;
                    union tagged packed {{ void Empty; logic [7:0] Full; }} item;
                    task automatic fill({direction} logic [8:0] value); value = 9'h100; endtask
                    initial begin item = tagged Empty; fill({actual}); end
                endmodule
            "#
            );
            assert!(
                celox_sv_analyzer::analyze_source(&source, Path::new("tagged_copyout.sv")).is_err(),
                "{direction} {actual}"
            );
        }
    }
}

#[test]
fn unused_index_argument_preserves_tag_check() {
    let source = r#"
        module Top(output logic y);
            union tagged packed { void Empty; logic [7:0] Full; } item;
            logic [7:0] data;
            function automatic int zero(input logic [7:0] value); return 0; endfunction
            initial begin
                item = tagged Empty;
                data = 8'hff;
                y = data[zero(item.Full)];
            end
        endmodule
    "#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("tagged_index.sv"))], "Top")
            .build()
            .unwrap();
    let error = sim.step().unwrap_err();
    assert!(error.to_string().contains("tagged union member"), "{error}");
}

#[test]
fn rejects_integral_system_copyout_and_invalid_factory_returns() {
    for statement in [
        "count = $sscanf(\"256\", \"%d\", item);",
        "count = $random(item);",
        "count = $fread(item, 0);",
    ] {
        let source = format!(
            "module Top; union tagged packed {{ void Empty; logic [7:0] Full; }} item; int count; initial begin {statement} end endmodule"
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("tagged_system_copyout.sv"))
                .is_err(),
            "{statement}"
        );
    }
    for value in ["9'h100", "other"] {
        let source = format!(
            r#"
            module Top;
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} item_t;
                union tagged packed {{ void Empty; logic [7:0] Full; }} other;
                item_t item;
                function automatic item_t make(); return {value}; endfunction
                initial item = make();
            endmodule
        "#
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("tagged_invalid_return.sv"))
                .is_err(),
            "{value}"
        );
    }
}

#[test]
fn output_port_concatenations_cannot_fabricate_tags() {
    for actual in ["{item}", "{{item}}", "{pad, item}"] {
        let source = format!(
            r#"
            module Child(output logic [9:0] value); assign value = 10'h100; endmodule
            module Top;
                union tagged packed {{ void Empty; logic [7:0] Full; }} item;
                logic pad;
                Child child(.value({actual}));
            endmodule
        "#
        );
        let result = celox::Simulation::from_sv_sources(
            vec![(&source, Path::new("tagged_concat_port.sv"))],
            "Top",
        )
        .build();
        assert!(result.is_err(), "{actual}");
    }
}

#[test]
fn rejects_invalid_tagged_argument_defaults() {
    for default in ["9'h100", "tagged Missing 1", "tagged Full"] {
        let source = format!(
            r#"
            module Top;
                typedef union tagged packed {{ void Empty; logic [7:0] Full; }} item_t;
                function automatic logic [7:0] get(input item_t value = {default}); return value.Full; endfunction
                logic [7:0] result;
                initial result = get();
            endmodule
        "#
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("tagged_invalid_default.sv"))
                .is_err(),
            "{default}"
        );
    }
}

#[test]
fn inactive_constant_member_cannot_supply_packed_bound() {
    let source = r#"
module Top(output logic [N-1:0] data);
    typedef union tagged packed { logic [7:0] Empty; logic [7:0] Full; } item_t;
    function automatic int size();
        item_t item;
        item = tagged Empty 8'd4;
        return item.Full;
    endfunction
    localparam int N = size();
    assign data = '1;
endmodule
"#;
    assert!(
        celox::Simulation::from_sv_sources(
            vec![(source, Path::new("tagged_inactive_constant.sv"))],
            "Top",
        )
        .build()
        .is_err()
    );
}

#[test]
fn tagged_chandle_rejects_integer_payloads_and_packed_declarations() {
    for (qualifier, statement) in [
        ("", "item = tagged Pointer 42;"),
        ("", "item.Pointer = 42;"),
        ("", "n = item.Pointer + 1;"),
        ("", "n = item;"),
        ("", "n = item.Pointer[0];"),
        ("", "if (item matches tagged Pointer .ptr) n = ptr + 1;"),
        ("", "if (item matches tagged Pointer 42) n = 1;"),
        ("packed", "item = tagged Empty;"),
    ] {
        let source = format!(
            "module Top;
                union tagged {qualifier} {{ void Empty; chandle Pointer; int Number; }} item;
                int n;
                initial begin {statement} end
             endmodule"
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("tagged_chandle.sv")).is_err(),
            "accepted union tagged {qualifier} with {statement}"
        );
    }
}

#[test]
fn inactive_chandle_member_reports_runtime_errors() {
    for access in ["h = item.Pointer;", "item.Pointer = null;"] {
        let source = format!(
            "module Top;
                union tagged {{ void Empty; chandle Pointer; }} item;
                chandle h;
                initial begin item = tagged Empty; {access} end
             endmodule"
        );
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("inactive.sv"))], "Top")
                .build()
                .unwrap();
        assert!(
            sim.run_until(0)
                .unwrap_err()
                .to_string()
                .contains("tagged union member"),
            "{access}"
        );
    }
}

#[test]
fn tagged_union_members_require_the_declared_payload_type() {
    for statement in [
        "item = tagged Payload a_different_union;",
        "item.Payload = a_different_union;",
        "n = item.Payload;",
        "union tagged packed { payload_t Bad; void Empty; } invalid;",
    ] {
        let source = format!(
            "module Top;
                typedef union {{ bit [7:0] raw; int number; }} payload_t;
                typedef union {{ bit [7:0] raw; int number; }} different_t;
                union tagged {{ payload_t Payload; void Empty; }} item;
                different_t a_different_union;
                int n;
                initial begin {statement} end
             endmodule"
        );
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("tagged_types.sv")).is_err(),
            "accepted {statement}"
        );
    }
}

#[test]
fn inactive_real_and_dynamic_array_members_report_runtime_errors() {
    for access in [
        "x = v.R;",
        "v.R = 1.5;",
        "a = v.A;",
        "v.A = new[2];",
        "i = v.A.size();",
        "i = v.A[0];",
        "v.A[0] = 9;",
        "v.A.delete();",
        "v.B[0] = 1;",
        "v.B[3:2] = 2;",
    ] {
        let source = format!(
            "module Top; union tagged {{ void Empty; real R; int A[]; bit [7:0] B; }} v;
            real x; int a[], i; initial begin v = tagged Empty; {access} end endmodule"
        );
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("inactive.sv"))], "Top")
                .build()
                .unwrap_or_else(|error| panic!("{access}: {error}"));
        assert!(
            sim.run_until(0)
                .unwrap_err()
                .to_string()
                .contains("tagged union member"),
            "{access}"
        );
    }
}

#[test]
fn tagged_payloads_keep_array_and_real_types() {
    for body in [
        "union tagged packed { void E; real R; } v; initial v = tagged E;",
        "typedef int A[]; union tagged packed { void E; A D; } v; initial v = tagged E;",
        "union tagged { void E; real R; } v; int a[]; initial v = tagged R a;",
        "union tagged { void E; real R; } v; string s; initial begin v = tagged R 1; v.R = s; end",
        "union tagged { int D[]; bit [7:0] B; } v; bit b; initial {v.B[0],b} = 3;",
        "union tagged { void E; int D[]; } v; initial v = tagged D 17;",
        "union tagged { void E; int D[]; } v; byte a[]; initial v = tagged D a;",
        "union tagged { void E; int D[]; } v; initial v = '{default:0};",
    ] {
        let source = format!("module Top; {body} endmodule");
        assert!(
            celox_sv_analyzer::analyze_source(&source, Path::new("bad_payload.sv")).is_err(),
            "{body}"
        );
    }
}
