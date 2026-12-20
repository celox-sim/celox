//! Bind cycle-based Veryl host calls to the ordinary testbench runtime.
//! It owns clock scheduling, tick limits, and assertion reporting. A host
//! expression gets an entry immediately after the procedure entries.

use super::*;
use celox_design::{ProcessKind, RuntimeEventSite};
use celox_frontend_core::direct::Request;
use celox_testbench::{
    AssertMessage, ClockCount, ExprBytecode, ExpressionKernel, KernelRequest, SemanticArgument,
    SemanticSignal, SourceLocation, StateLocation, TestbenchClock, TestbenchKernel,
    TestbenchProgram, TestbenchStatement, TestbenchTarget,
};

#[derive(Default)]
pub(super) struct Bindings {
    pub program: Option<TestbenchProgram<AbsoluteAddr>>,
    pub expressions: Vec<(AbsoluteAddr, Expr)>,
    pub calls: Vec<Calls>,
}

/// Only clock and reset waits survive a scheduler boundary. Number them
/// before the synchronous host services, which can differ between lowerings.
/// Each range stays in instruction order for reverse lookup.
pub(super) struct Calls {
    pub pcs: Vec<usize>,
    pub waits: usize,
}

/// The host renders both passing and failing assertions and display calls.
/// Preserve the original field widths and signedness alongside each argument.
fn message(
    site: &RuntimeEventSite,
    values: &[Expr],
    mut bind: impl FnMut(&Expr, bool) -> ExprBytecode<StateLocation<AbsoluteAddr>>,
) -> Option<AssertMessage<SemanticArgument<AbsoluteAddr>>> {
    let args = values
        .iter()
        .enumerate()
        .map(|(i, value)| SemanticArgument {
            expr: bind(value, site.arg_is_string[i]),
            width: site.arg_widths[i],
            signed: site.arg_signed[i],
            is_string: site.arg_is_string[i],
            float_precision: site.arg_float_precision[i],
        })
        .collect::<Vec<_>>();
    match &site.template {
        Some(template) => Some(AssertMessage::Formatted {
            template: template.clone(),
            args,
        }),
        None if !args.is_empty() => Some(AssertMessage::DynamicArgs(args)),
        None => None,
    }
}

pub(super) fn bind(
    processes: &[Process],
    locals: &[usize],
    schema: &RuntimeSchema<AbsoluteAddr>,
    design: &mut RuntimeDesign,
    addresses: &[AbsoluteAddr],
    four_state: bool,
) -> Bindings {
    let mut bindings = Bindings::default();
    let mut clocks = std::collections::BTreeMap::new();
    let mut kernels = Vec::new();
    let mut blocks = Vec::new();
    let mut expression = |design: &mut RuntimeDesign, value: &Expr, is_string: bool| {
        let result = if four_state {
            design.allocate_testbench_logic_slot(value.width)
        } else {
            design.allocate_testbench_slot(value.width, false)
        };
        let mut expr = ExprBytecode::new(Vec::new());
        expr.set_kernel(ExpressionKernel {
            constant: None,
            entry: processes.len() + bindings.expressions.len(),
            result: StateLocation {
                address: result,
                byte_offset: 0,
            },
            width: value.width,
            is_string,
            writes: Vec::new(),
            four_state,
        });
        bindings.expressions.push((result, value.clone()));
        expr
    };
    for (entry, process) in processes.iter().enumerate() {
        if process.kind != ProcessKind::Callable {
            continue;
        }
        let mut block = Vec::new();
        let mut waits = Vec::new();
        let mut services = Vec::new();
        let mut display_sites = Vec::new();
        for (pc, action) in process.actions.iter().enumerate() {
            // Retain the public expression entry even though the procedure
            // itself executes the store before returning Written to the host.
            if let Action::Execute(Stmt::Assign(index, value)) = action {
                let address = addresses[*index];
                let width = design.state_objects[&address].width;
                block.push(TestbenchStatement::Assign {
                    dst: TestbenchTarget {
                        signal: SemanticSignal { address, width },
                        selection: None,
                        width,
                    },
                    expr: expression(design, value, false),
                });
            }
            let Action::Testbench(request) = action else {
                continue;
            };
            let calls = if matches!(request, Request::Next { .. } | Request::Reset { .. }) {
                &mut waits
            } else {
                &mut services
            };
            let mut emit = |request| calls.push((pc + 1, request));
            let position = block.len();
            let mut statement = |statement| {
                emit(KernelRequest::Statement(position));
                block.push(statement);
            };
            let mut clock = |index: usize, period| {
                let event = design.events.canonical(addresses[index]);
                clocks.entry(event).or_insert(period);
                event
            };
            let mut duration = |design: &mut RuntimeDesign, count: &ClockCount<Expr>| match count {
                ClockCount::Static(n) => ClockCount::Static(*n),
                ClockCount::Dynamic(value) => ClockCount::Dynamic(expression(design, value, false)),
            };
            match request {
                Request::Resource(call) => {
                    use celox_frontend_core::direct::ResourceMethod;
                    let handle = call.handle.clone();
                    let ret = call.ret.as_ref().map(|target| {
                        let address = addresses[target.signal];
                        let width = design.state_objects[&address].width;
                        TestbenchTarget {
                            signal: SemanticSignal { address, width },
                            selection: target.selection.as_ref().map(|sel| {
                                celox_testbench::TestbenchSelection {
                                    offset: expression(design, &sel.offset, false),
                                    width: sel.width,
                                }
                            }),
                            width: target.width,
                        }
                    });
                    statement(match &call.method {
                        ResourceMethod::Queue {
                            op,
                            value,
                            width,
                            signed,
                            four_state,
                            capacity,
                        } => TestbenchStatement::Queue {
                            handle,
                            op: *op,
                            value: value.as_ref().map(|e| expression(design, e, false)),
                            value_target: None,
                            value_mask: BigUint::default(),
                            value_width: *width as usize,
                            value_signed: *signed,
                            width: *width,
                            signed: *signed,
                            four_state: *four_state,
                            capacity: *capacity,
                            ret,
                        },
                        ResourceMethod::RandomSeed(value) => TestbenchStatement::RandomSeed {
                            handle,
                            value: expression(design, value, false),
                        },
                        ResourceMethod::RandomGet {
                            width,
                            signed,
                            range: None,
                        } => TestbenchStatement::RandomGet {
                            handle,
                            width: *width,
                            signed: *signed,
                            ret,
                        },
                        ResourceMethod::RandomGet {
                            width,
                            signed,
                            range: Some((min, max)),
                        } => TestbenchStatement::RandomGetRange {
                            handle,
                            width: *width,
                            signed: *signed,
                            ret,
                            min: expression(design, min, false),
                            max: expression(design, max, false),
                        },
                        ResourceMethod::RuntimeArg {
                            name,
                            default,
                            string,
                        } => TestbenchStatement::RuntimeArg {
                            name: expression(design, name, true),
                            default: default
                                .as_ref()
                                .map(|value| expression(design, value, *string)),
                            string: *string,
                            ret,
                        },
                        ResourceMethod::RandomGetSeed => {
                            TestbenchStatement::RandomGetSeed { handle, ret }
                        }
                    });
                }
                Request::Written(i) => {
                    let address = addresses[*i];
                    emit(KernelRequest::Written {
                        address,
                        width: design.state_objects[&address].width,
                    });
                }
                Request::Settle => emit(KernelRequest::Settle { reads: Vec::new() }),
                Request::Start {
                    name,
                    clock: i,
                    limit,
                    period,
                } => {
                    let clock_event = clock(*i, *period);
                    statement(TestbenchStatement::ClockStart {
                        clock_event,
                        name: name.clone(),
                        max_cycles: limit.as_ref().map(|value| expression(design, value, false)),
                        period: *period,
                    });
                }
                Request::Next {
                    clock: i,
                    cycles,
                    period,
                } => statement(TestbenchStatement::ClockNext {
                    clock_event: clock(*i, *period),
                    count: duration(design, cycles),
                    period: *period,
                }),
                Request::Reset {
                    signal,
                    clock: i,
                    cycles,
                    period,
                    low,
                } => {
                    let address = addresses[*signal];
                    statement(TestbenchStatement::ResetAssert {
                        reset_signal: SemanticSignal { address, width: 1 },
                        reset_event: Some(design.events.canonical(address)),
                        clock_event: clock(*i, *period),
                        duration: duration(design, cycles),
                        period: *period,
                        assert_value: u8::from(!*low),
                        deassert_value: u8::from(*low),
                    });
                }
                Request::Assert {
                    site,
                    args,
                    value,
                    keep_going,
                    location,
                } => {
                    let expr = expression(design, value, false);
                    statement(TestbenchStatement::Assert {
                        expr,
                        site_id: *site as u32,
                        continue_on_fail: *keep_going,
                        message: message(
                            &schema.runtime_event_sites[*site],
                            args,
                            |arg, is_string| expression(design, arg, is_string),
                        ),
                        location: location
                            .as_ref()
                            .map(|(file, line, column)| SourceLocation {
                                file: file.clone(),
                                line: *line,
                                column: *column,
                            }),
                    });
                }
                Request::Display { site, args } => {
                    display_sites.push((position, *site as u32));
                    let info = &schema.runtime_event_sites[*site];
                    statement(TestbenchStatement::Display {
                        message: message(info, args, |arg, is_string| {
                            expression(design, arg, is_string)
                        }),
                        newline: matches!(info.kind, RuntimeEventKind::Display),
                    });
                }
                Request::NonProgressingLoop => emit(KernelRequest::Error(
                    "non-progressing stepped for loop".into(),
                )),
                Request::Finish => statement(TestbenchStatement::Finish),
            }
        }
        let wait_count = waits.len();
        let mut pcs = Vec::with_capacity(1 + wait_count + services.len());
        pcs.push(0);
        let mut requests = Vec::with_capacity(wait_count + services.len());
        for (pc, request) in waits.into_iter().chain(services) {
            pcs.push(pc);
            requests.push(request);
        }
        bindings.calls.push(Calls {
            pcs,
            waits: wait_count,
        });
        let slots = &schema.processes[entry];
        kernels.push(TestbenchKernel {
            entry,
            resume: slots.resume,
            status: slots.status,
            request: slots.delay,
            requests,
            display_sites,
        });
        blocks.push(block);
    }
    if !blocks.is_empty() {
        let mut program = TestbenchProgram::from_processes(blocks).with_clocks(
            clocks
                .into_iter()
                .map(|(event, period)| TestbenchClock { event, period })
                .collect(),
        );
        if kernels.len() > 1 {
            program =
                program.with_private_variables(locals.iter().map(|&i| addresses[i]).collect());
        }
        program.set_kernels(kernels);
        bindings.program = Some(program);
    }
    bindings
}

#[test]
fn display_and_write_do_not_shift_assertion_messages() {
    use crate::simulator::Simulator;
    use crate::testbench::{compile_initial_testbench, run_testbench_detailed};

    let source = r#"#[test(Top)] module Top {
        var d: logic<8>;
        initial {
            d = 8'h2a;
            $write("d=%h", d);
            $display("!");
            $assert_continue(1'b0, "first=%d", d);
            $assert(d == 8'h2a, "second=%h", d);
            $finish();
        }
    }"#;
    let mut sim = Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    let program = compile_initial_testbench(&sim).unwrap();
    assert!(matches!(
        program.statements(),
        [
            TestbenchStatement::Assign { .. },
            TestbenchStatement::Display { newline: false, .. },
            TestbenchStatement::Display { newline: true, .. },
            ..
        ]
    ));
    let result = run_testbench_detailed(&mut sim, &program);
    let [failed, passed] = result.assertions.as_slice() else {
        panic!("unexpected assertion outcomes: {result:?}");
    };
    assert!(!failed.passed);
    assert!(passed.passed);
    assert_eq!(failed.message.as_deref(), Some(b"first=42".as_slice()));
    assert_eq!(passed.message.as_deref(), Some(b"second=2a".as_slice()));
    assert_eq!(failed.location.as_ref().map(|l| l.line), Some(7));
}

#[test]
fn testbench_loop_retains_its_bound_and_break_targets_across_waits() {
    use crate::simulator::Simulator;
    use crate::testbench::{
        TestResult, compile_initial_testbench, run_compiled_testbench_to_finish,
    };

    let source = r#"#[test(Top)] module Top {
        inst clk: $tb::clock_gen;
        var bound: u32;
        var observed: u32;
        initial {
            observed = 0;
            bound = 4;
            for i in 0..bound {
                if i == 3 { break; }
                for j in 0..2 {
                    if j == 1 { break; }
                    clk.next();
                    observed += 1;
                }
            }
            bound = 0;
            for _i in 1..bound { observed = 0; }
            $assert(observed == 3, "observed=%d", observed);
            $finish();
        }
    }"#;
    let mut sim = Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    let tb = compile_initial_testbench(&sim).unwrap();
    assert_eq!(
        run_compiled_testbench_to_finish(&mut sim, &tb),
        TestResult::Pass
    );
}

#[test]
fn testbench_loop_rejects_an_unreachable_dynamic_endpoint_before_the_body() {
    use crate::simulator::Simulator;
    use crate::testbench::{
        TestResult, compile_initial_testbench, run_compiled_testbench_to_finish,
    };

    let source = r#"#[test(Top)] module Top {
        var bound: u32;
        initial {
            bound = 32'hffff_ffff;
            for _i in 0..bound { break; }
            $finish();
        }
    }"#;
    let mut sim = Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    let tb = compile_initial_testbench(&sim).unwrap();
    let TestResult::Fail(message) = run_compiled_testbench_to_finish(&mut sim, &tb) else {
        panic!("expected a diagnostic");
    };
    assert!(message.contains("non-progressing stepped for loop"));
}

#[test]
fn testbench_hierarchical_reads_use_each_instance_and_its_loop_state() {
    use crate::simulator::Simulator;
    use crate::testbench::{
        TestResult, compile_initial_testbench, run_compiled_testbench_to_finish,
    };
    let source = r#"#[test(Worker)] module Worker #(param N: u32 = 1) {
        inst clk: $tb::clock_gen;
        var q: u32;
        initial {
            q = 0;
            for _i in 0..N { clk.next(); q += 1; }
        }
    }
    #[test(Top)] module Top {
        inst a: Worker;
        inst b: Worker #(N: 2);
        inst clk: $tb::clock_gen;
        initial {
            for _i in 0..3 { clk.next(); }
            $assert(a.q == 1 && b.q == 2, "a=%d b=%d", a.q, b.q);
            $finish();
        }
    }"#;
    let mut sim = Simulator::builder(source, "Top")
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    let tb = compile_initial_testbench(&sim).unwrap();
    assert_eq!(
        run_compiled_testbench_to_finish(&mut sim, &tb),
        TestResult::Pass
    );
}

#[test]
fn testbench_formats_string_contents_in_message_arguments() {
    use crate::simulator::Simulator;
    use crate::testbench::{compile_initial_testbench, run_testbench_detailed};

    let source = r#"#[test(Top)] module Top {
        var msg: string;
        initial {
            msg = "hello world";
            $assert_continue(1'b0, "msg=%s", msg);
            $assert(1'b1, "msg=%s", msg);
            $finish();
        }
    }"#;
    for four_state in [false, true] {
        let mut sim = Simulator::builder(source, "Top")
            .four_state(four_state)
            .build_interpreter()
            .unwrap();
        assert!(sim.backend.is_direct());
        let program = compile_initial_testbench(&sim).unwrap();
        let result = run_testbench_detailed(&mut sim, &program);
        assert_eq!(result.assertions.len(), 2);
        for assertion in &result.assertions {
            assert_eq!(
                assertion.message.as_deref(),
                Some(b"msg=hello world".as_slice())
            );
        }
    }
}

#[test]
fn host_methods_keep_queue_masks_and_random_seeds_across_waits() {
    use crate::simulator::Simulator;
    use crate::testbench::{compile_initial_testbench, run_testbench_detailed};

    let source = r#"#[test(Top)] module Top {
        inst clk: $tb::clock_gen;
        gen element: type = logic<8>;
        var q: $tb::queue::<element>;
        var r: $tb::random::<u8>;
        var observed: element;
        var sample: u8;
        initial {
            r.seed(123);
            q.push_back(8'b1010_xz00);
            clk.next();
            observed = q.pop_front();
            sample = r.get_range(7, 7);
            $assert(sample == 7);
            $assert(r.get_seed() == 123);
            $finish();
        }
    }"#;
    let mut sim = Simulator::builder(source, "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    assert!(sim.backend.is_direct());
    let program = compile_initial_testbench(&sim).unwrap();
    let result = run_testbench_detailed(&mut sim, &program);
    assert!(result.passed, "{result:?}");
    assert_eq!(
        sim.get_four_state(sim.signal("observed")),
        (0xa8u8.into(), 0x0cu8.into())
    );
}
