use std::path::Path;

#[test]
fn nested_queue_ref_accesses_do_not_repeat_the_receiver_selector() {
    let source = r#"`timescale 1ns/1ns
    module Top(output int calls, observed);
        typedef int row_t[$];
        row_t rows[$];
        function automatic int pick();
            calls++;
            return 0;
        endfunction
        task automatic delayed(ref int value);
            observed = value;
            value += 1;
            #1;
            value += 2;
            observed += value;
        endtask
        task automatic forward(ref row_t row);
            delayed(row[0]);
            observed += row[0];
        endtask
        initial begin
            row_t row;
            row.push_back(7);
            rows.push_back(row);
            forward(rows[pick()]);
        end
    endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("nested-selector.sv"))],
                "Top",
            )
        },
        &[
            (0, "observed", 7),
            (0, "calls", 1),
            (2, "observed", 27),
            (2, "calls", 1),
        ],
    );
}

#[test]
fn functions_keep_fixed_rows_at_the_captured_position() {
    let source = r#"`timescale 1ns/1ns
    module Top(output int observed);
        typedef int queue_t[$];
        queue_t rows[4:3], replacement[4:3];
        int i = 3;
        function automatic void append(ref queue_t q);
            i = 4;
            rows = replacement;
            observed = q[0];
            q = '{5};
            q.push_back(7);
        endfunction
        function automatic void forward(ref queue_t row);
            append(row);
        endfunction
        task automatic delayed(ref queue_t row);
            #1;
            forward(row);
        endtask
        initial begin
            replacement[3].push_back(3);
            forward(rows[i]);
            observed += rows[3][0] + rows[3][1] + rows[4].size();
            if (observed != 15) $fatal;
            rows[3] = '{9};
            i = 3;
            delayed(rows[i]);
            observed += rows[3][0] + rows[3][1] + rows[4].size();
        end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("row.sv"))], "Top"),
        &[(0, "observed", 15), (2, "observed", 15)],
    );
}

/// A ref actual of an enumerated type is equivalent only to a formal of the
/// same enumerated type (IEEE 1800-2023 6.22.2): not to its base type, nor
/// to another enumeration of the same base and values.
#[test]
fn ref_actuals_of_enumerated_types_match_only_their_enumeration() {
    let source = |formal: &str, actual: &str| {
        format!(
            "module Top(output logic [1:0] y);
               typedef enum bit [1:0] {{A, B, C}} E;
               typedef enum bit [1:0] {{P, Q, R}} F;
               typedef bit [1:0] U;
               {actual} v = {actual}'(1);
               function automatic void advance(ref {formal} x);
                 x = {formal}'(x + 1);
               endfunction
               initial begin advance(v); y = v; end
             endmodule"
        )
    };
    let build = |formal: &str, actual: &str| {
        let source = source(formal, actual);
        celox::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("ref_enums.sv"))],
            "Top",
        )
        .build()
        .map_err(|error| format!("{error:?}"))
    };
    let mut sim = build("E", "E").unwrap();
    sim.run_until(0).unwrap();
    let y = sim.signal("y");
    assert_eq!(sim.get(y), num_bigint::BigUint::from(2u8));
    for (formal, actual) in [("E", "F"), ("F", "E"), ("E", "U"), ("U", "E")] {
        let error = build(formal, actual)
            .err()
            .unwrap_or_else(|| panic!("ref {formal} from {actual} must be rejected"));
        assert!(
            error.contains("the actual's type is not equivalent to the formal's"),
            "ref {formal} from {actual}: {error}"
        );
    }
}

/// An element of an unpacked array of a structure type is of that type
/// (IEEE 1800-2023 7.4), which a ref formal of it matches (6.22.1, 6.22.2),
/// from a one- or two-dimensional array: a ref binding to such an element
/// is not rejected as of another type. An element of another structure
/// type of the same members is still of that type.
#[test]
fn ref_actuals_selected_from_arrays_of_a_structure_are_of_its_type() {
    let source = |actual: &str| {
        format!(
            "module Top;
               typedef struct {{ int a; }} s_t;
               typedef struct {{ int a; }} t_t;
               s_t one [2];
               s_t two [2][2];
               t_t other [2];
               task automatic set(ref s_t x); x.a = 5; endtask
               initial set({actual});
             endmodule"
        )
    };
    let build = |actual: &str| {
        let source = source(actual);
        celox::Simulation::from_sv_sources(
            vec![(source.as_str(), std::path::Path::new("ref_structures.sv"))],
            "Top",
        )
        .build()
        .map(|_| ())
        .map_err(|error| format!("{error:?}"))
    };
    for actual in ["one[0]", "two[1][0]"] {
        // A ref binding to an element of an unpacked array of structures
        // is not supported yet; it is not of another type.
        let error = build(actual).expect_err("ref binding to an array element of a structure");
        assert!(
            !error.contains("not equivalent") && error.contains("ref argument `x` of `set`"),
            "ref s_t from {actual}: {error}"
        );
    }
    let error = build("other[0]").expect_err("ref s_t from a t_t");
    assert!(
        error.contains("the actual's type is not equivalent to the formal's"),
        "ref s_t from other[0]: {error}"
    );
}

#[track_caller]
fn check_references<'a>(
    build: impl Fn() -> celox::SimulatorBuilder<'a, celox::Simulation>,
    samples: &[(u64, &str, u8)],
) {
    #[track_caller]
    fn check<B: celox::SimBackend>(mut sim: celox::Simulation<B>, samples: &[(u64, &str, u8)]) {
        let mut at = None;
        for &(time, name, expected) in samples {
            if at != Some(time) {
                sim.run_until(time).unwrap();
                at = Some(time);
            }
            assert_eq!(
                sim.get(sim.signal(name)),
                expected.into(),
                "{name} at {time}"
            );
        }
    }
    check(build().build().unwrap(), samples);
    check(build().build_interpreter().unwrap(), samples);
    check(build().build_tiered().unwrap(), samples);
}

#[test]
fn queue_element_refs_survive_moves_and_detach_on_whole_queue_assignment() {
    let source = r#"module Top(output bit done);
        logic [7:0] q[$], copy[$];
        task automatic write_value(ref logic [7:0] value);
            value = 8'haz;
        endtask
        task automatic fill(output logic [7:0] value); value = 8'h0a; endtask
        task automatic edit(ref logic [7:0] a, ref logic [7:0] b);
            q.push_front(21);
            q.delete(1);
            q.reverse();
            write_value(a);
            if (b !== 8'haz || q[1] !== 8'haz) $fatal(1, "forwarded ref");
            fill(a);
            if (b !== 10 || q[1] !== 10) $fatal(1, "forwarded output");
            copy = q;
            copy[1] = 24;
            if (a !== 10) $fatal(1, "queue copy changed reference");
            q[1] = 9;
            if (b !== 9) $fatal(1, "direct write not seen");
            q = q;
            a = 18;
            if (b !== 18 || q[1] !== 9 || copy[1] !== 24) $fatal(1, "detached reference");
        endtask
        initial begin
            q = '{3, 1, 5};
            edit(q[1], q[1]);
            done = 1;
        end
    endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("queue-element-refs.sv"))],
                "Top",
            )
            .four_state(true)
        },
        &[(1, "done", 1)],
    );
}

#[test]
fn queue_value_result_formals_own_their_elements_on_entry_and_return() {
    let source = r#"module Top(output bit done);
        int q[$];
        task automatic change(inout int values[$], ref int captured);
            values[0] = 9;
            if (captured != 4) $fatal(1, "inout wrote caller before return");
        endtask
        task automatic noop(inout int values[$]); endtask
        task automatic check_change(ref int captured);
            change(q, captured);
            if (captured != 4 || q[0] != 9) $fatal;
            captured = 8;
            if (q[0] != 9) $fatal;
        endtask
        task automatic check_noop(ref int captured);
            noop(q);
            q[0] = 2;
            if (captured != 9) $fatal(1, "copy-out preserved element reference");
        endtask
        initial begin
            q = '{4};
            fork begin check_change(q[0]); check_noop(q[0]); end join
            done = 1;
        end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("queue-inout.sv"))], "Top"),
        &[(1, "done", 1)],
    );
}

#[test]
fn queue_ref_system_output_updates_an_attached_or_detached_element() {
    let source = r#"module Top(output bit done);
        int q[$];
        task automatic parse(ref int x);
            if ($sscanf("17", "%d", x) != 1 || q[0] != 17) $fatal;
            q.delete();
            if ($sscanf("25", "%d", x) != 1 || x != 25 || q.size() != 0) $fatal;
        endtask
        initial begin q = '{4}; parse(q[0]); done = 1; end
    endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("queue-ref-scan.sv"))],
                "Top",
            )
        },
        &[(1, "done", 1)],
    );
}

#[test]
fn forked_activation_can_wait_on_its_automatic_queue() {
    let source = r#"`timescale 1ps/1ps
        module Top(output bit done);
        task automatic watch();
            int q[$];
            fork
                begin @(q); done = q[0] == 7; end
                begin #2; q.push_back(7); end
            join
        endtask
        initial watch();
    endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("auto-queue-event.sv"))],
                "Top",
            )
        },
        &[(4, "done", 1)],
    );
}

#[test]
fn capturing_a_queue_element_does_not_trigger_a_change_event() {
    for sensitivity in ["@(q);", "@* begin automatic int first = q[0]; end"] {
        let source = format!(
            r#"`timescale 1ps/1ps
            module Top(output int observed);
            int q[$], garbage[$];
            task automatic read(ref int x); #1; if (x != 4) $fatal; endtask
            initial begin
                q = '{{4,4,4}}; #2; read(q[0]);
                q[1] = 8; #1;
                for (int i=0; i<2048; i++) garbage.push_back(i);
                #1; read(q[2]); #1; q[0] = 5;
            end
            initial begin #1; forever begin {sensitivity} observed++; end end
        endmodule"#
        );
        check_references(
            || {
                celox::Simulation::from_sv_sources(
                    vec![(&source, Path::new("queue-event.sv"))],
                    "Top",
                )
            },
            &[(2, "observed", 0), (6, "observed", 1), (8, "observed", 2)],
        );
    }
}

#[test]
fn implicit_wait_on_an_automatic_queue_ignores_reference_capture() {
    let source = r#"`timescale 1ps/1ps
        module Top(output int observed);
            task automatic read(ref int x); if (x != 4) $fatal; endtask
            task automatic watch();
                int q[$]; q.push_back(4);
                fork
                    begin @* if (q[0] == 5) observed++; else $fatal; end
                    begin #1; read(q[0]); #1; q[0] = 5; end
                join
            endtask
            initial watch();
        endmodule"#;
    let formal = source
        .replace(
            "watch();\n                int q[$];",
            "watch(input int q[$]);",
        )
        .replace(
            "initial watch();",
            "initial begin int empty[$]; watch(empty); end",
        );
    for source in [source, &formal] {
        check_references(
            || {
                celox::Simulation::from_sv_sources(
                    vec![(source, Path::new("local-queue.sv"))],
                    "Top",
                )
            },
            &[(3, "observed", 1)],
        );
    }
}

#[test]
fn implicit_wait_on_a_queue_ref_observes_its_contents() {
    let source = r#"`timescale 1ps/1ps
        module Top(output int observed);
        typedef int inner[$];
        inner outer[$];
        task automatic watch(ref inner x); @* observed = x.size(); endtask
        task automatic capture(ref int x); if (x != 4) $fatal; endtask
        task automatic update(ref inner x); capture(x[0]); #2; x.push_back(7); endtask
        initial begin inner row; row.push_back(4); outer.push_back(row); #1; watch(outer[0]); end
        initial begin #2; update(outer[0]); end
        endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("queue-ref-event.sv"))],
                "Top",
            )
        },
        &[(3, "observed", 0), (5, "observed", 2)],
    );
}

#[test]
fn string_queue_reference_copies_the_referenced_text() {
    let source = r#"module Top(output bit done);
        string q[$];
        task automatic copy(ref string x);
            string saved;
            saved = x;
            if (saved != "first") $fatal;
            q.delete();
            x = "second";
            saved = x;
            if (saved != "second" || q.size() != 0) $fatal;
        endtask
        initial begin q.push_back("first"); copy(q[0]); done = 1; end
        endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("queue-ref-string.sv"))],
                "Top",
            )
        },
        &[(1, "done", 1)],
    );
}

#[test]
fn real_queue_reference_keeps_the_elements_precision() {
    let source = r#"module Top(output bit done);
        real q[$];
        task automatic change(ref real x);
            x = x + 0.125;
            if (q[0] != 2.625) $fatal;
        endtask
        initial begin q.push_back(2.5); change(q[0]); done = 1; end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("real-ref.sv"))], "Top"),
        &[(1, "done", 1)],
    );
}

#[test]
fn mutating_a_container_through_a_queue_element_ref_updates_its_cell() {
    let source = r#"module Top(output bit done);
        typedef int inner[$];
        inner outer[$];
        task automatic set_value(ref int y, input int v); y = v; endtask
        task automatic edit(ref inner x);
            inner stored;
            set_value(x[0], 19);
            stored = outer[0];
            if (stored[0] != 19) $fatal;
            x.push_back(7);
            stored = outer[0];
            if (stored.size() != 2 || stored[1] != 7) $fatal;
            outer.delete();
            set_value(x[0], 24);
            if (x[0] != 24) $fatal;
            x.pop_front();
            if (x.size() != 1 || x[0] != 7 || outer.size() != 0) $fatal;
        endtask
        initial begin inner first; first = '{1}; outer.push_back(first); edit(outer[0]); done=1; end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("nested-ref.sv"))], "Top"),
        &[(1, "done", 1)],
    );
}

#[test]
fn nested_queue_value_copy_keeps_captured_elements_independent() {
    let source = r#"module Top(output bit done);
        typedef int inner[$];
        inner outer[$], copied[$];
        task automatic update(ref int element);
            copied = outer;
            copied[0][0] = 9;
            if (element != 4 || outer[0][0] != 4) $fatal;
            element = 7;
            if (outer[0][0] != 7 || copied[0][0] != 9) $fatal;
        endtask
        task automatic edit(ref inner x); update(x[0]); endtask
        initial begin inner row; row.push_back(4); outer.push_back(row); edit(outer[0]); done=1; end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("nested-copy.sv"))], "Top"),
        &[(1, "done", 1)],
    );
}

#[test]
fn a_dynamic_array_queue_ref_keeps_the_original_object() {
    let source = r#"module Top(output int original, output int rebound);
        class Item;
            int rows[][$];
        endclass
        Item item, saved;
        task automatic append(ref int q[$]);
            item = new;
            item.rows = new[1];
            q.push_back(17);
        endtask
        initial begin
            item = new;
            item.rows = new[1];
            saved = item;
            append(item.rows[0]);
            original = saved.rows[0][0];
            rebound = item.rows[0].size();
        end
    endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("queue-row-property-ref.sv"))],
                "Top",
            )
        },
        &[(1, "original", 17), (1, "rebound", 0)],
    );
}

#[test]
fn a_fixed_array_row_binds_to_a_whole_queue_ref() {
    let source = r#"module Top(output int observed);
        typedef int queue_t[$];
        queue_t rows[2], replacement[2];
        int i = 1;
        task automatic set_element(ref int x); x = 7; endtask
        task automatic append(ref queue_t q);
            i = 0;
            rows = replacement;
            if (q[0] != 3) $fatal;
            q = '{5};
            set_element(q[0]);
        endtask
        task automatic forward(ref queue_t row); append(row); endtask
        initial begin
            replacement[1].push_back(3);
            fork forward(rows[i]); join
            observed = rows[1][0] + rows[0].size();
        end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("queue-row-ref.sv"))], "Top"),
        &[(1, "observed", 7)],
    );
}

#[test]
fn fixed_array_of_queues_exposes_only_its_values_on_copy_and_change() {
    let source = r#"`timescale 1ps/1ps
        module Top(output int wakes, output bit done);
        typedef int queue_t[$];
        queue_t rows[2], copied[2];
        task automatic modify(inout queue_t a[2], ref int live);
            a[0][0] = 9;
            if (live != 4 || rows[0][0] != 4) $fatal;
        endtask
        task automatic check(ref int live);
            #1;
            if (wakes != 0) $fatal;
            copied = rows;
            copied[0][0] = 8;
            if (live != 4 || rows[0][0] != 4) $fatal;
            modify(rows, live);
            if (rows[0][0] != 9 || live != 4) $fatal;
            live = 5;
            if (rows[0][0] != 9) $fatal;
            done = 1;
        endtask
        task automatic capture(ref queue_t row); check(row[0]); endtask
        initial begin rows[0].push_back(4); #2; capture(rows[0]); end
        initial begin #1; forever begin @(rows); wakes++; end end
        endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("queue-row-values.sv"))],
                "Top",
            )
        },
        &[(5, "done", 1), (5, "wakes", 1)],
    );
}

#[test]
fn whole_fixed_array_event_observes_each_queue() {
    let source = r#"`timescale 1ps/1ps
        module Top(output int wakes);
            int rows[2][$];
            initial begin #2; rows[0].push_back(1); #2; rows[1].push_back(2); end
            initial begin #1; repeat (2) begin @(rows); wakes++; end end
        endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("queue-rows.sv"))], "Top"),
        &[(5, "wakes", 2)],
    );
}

#[test]
fn omitted_ref_actual_wakes_on_a_queue_write() {
    let source = r#"`timescale 1ps/1ps
        module Top(output bit done);
            int q[$];
            task automatic watch(ref int x = q[0]); @(x); done = x == 7; endtask
            initial begin q.push_back(4); #1; watch(); end
            initial begin #2; q[0] = 7; end
        endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("default-ref.sv"))], "Top"),
        &[(4, "done", 1)],
    );
}

#[test]
fn dynamic_array_element_refs_keep_their_indices_during_ordering() {
    let source = r#"module Top(output bit done);
        class Item;
            int a[];
        endclass
        Item item;
        task automatic edit(ref int first, ref int last);
            item.a.reverse();
            if (first != 22 || last != 31) $fatal;
            item.a.sort();
            if (first != 14 || last != 31) $fatal;
            item.a.rsort();
            if (first != 31 || last != 14) $fatal;
            item.a.rsort with (item % 10);
            if (first != 14 || last != 31) $fatal;
            item.a.shuffle();
            if (first != item.a[0] || last != item.a[2]) $fatal;
            first = 5;
            last = 9;
            if (item.a[0] != 5 || item.a[2] != 9) $fatal;
        endtask
        initial begin
            item = new;
            item.a = '{31, 14, 22};
            edit(item.a[0], item.a[2]);
            done = 1;
        end
    endmodule"#;
    check_references(
        || {
            celox::Simulation::from_sv_sources(
                vec![(source, Path::new("dynamic-array-ordered-refs.sv"))],
                "Top",
            )
        },
        &[(1, "done", 1)],
    );
}

#[test]
fn queue_element_ref_follows_a_projected_sort() {
    let source = r#"module Top(output bit done);
        int q[$];
        task automatic edit(ref int x);
            q.sort with (item % 10);
            if (x != 31 || q[0] != 31 || q[1] != 21) $fatal;
            x = 41;
            q.rsort with (item % 10);
            x = 51;
            if (q[2] != 51 || q[3] != 21) $fatal;
        endtask
        initial begin q = '{14,31,21,12}; edit(q[1]); done=1; end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("sorted-ref.sv"))], "Top"),
        &[(1, "done", 1)],
    );
}

#[test]
fn waiting_on_a_queue_element_ref_observes_direct_and_detached_writes() {
    let source = r#"`timescale 1ps/1ps
    module Top(output int observed);
        int q[$];
        task automatic watch(ref int x);
            @(x); if (x != 5) $fatal; observed++;
            @* if (x == 6) observed++; else $fatal;
            @(x + 1); if (x != 7) $fatal; observed++;
        endtask
        task automatic change(ref int x);
            #2; q[0] = 5; #1; q.delete(); #1; x = 6; #1; x = 7;
        endtask
        initial begin q.push_back(4); #1; change(q[0]); end
        initial begin #2; watch(q[0]); end
    endmodule"#;
    check_references(
        || celox::Simulation::from_sv_sources(vec![(source, Path::new("watched-ref.sv"))], "Top"),
        &[(7, "observed", 3)],
    );
}
