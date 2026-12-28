//! Portable activation images identify process slots by their source path.
//! Preserve the SV temporary order, including storage a queued update needs
//! when resumed by a backend that stages nonblocking assignments.
use super::*;

// A constant initializer has no suspended activation. Put its writes in
// the initial image and number only runtime kernels, as required by the
// portable $initial[n] paths used when switching execution backends.
pub(super) fn fold_initializers(plan: &mut Plan, origins: &mut [usize]) {
    fn constant(value: &Expr) -> Option<SIRValue> {
        match &value.op {
            Op::Const(bits, mask) => Some(SIRValue::new_four_state(bits.clone(), mask.clone())),
            Op::Unary(UnaryOp::Ident, arg) => Some(resize_direct(constant(arg)?, arg.width, value)),
            Op::Unary(op, arg) => crate::interpreter::alu_unary(
                op,
                &constant(arg)?,
                arg.width,
                arg.signed,
                value.width,
            )
            .ok(),
            _ => None,
        }
    }

    if !plan
        .processes
        .iter()
        .any(|p| p.sv_index.is_some() && p.kind == celox_design::ProcessKind::Initializer)
    {
        return;
    }
    let mut numbers = HashMap::default();
    let mut programs = HashMap::default();
    let mut index = 0;
    // A runtime initializer may read a slot overwritten by a later
    // constant. Only fold the initial prefix so it sees the earlier value.
    let mut fold_prefix = true;
    let mut original = 0;
    plan.processes.retain_mut(|p| {
        let source_index = original;
        original += 1;
        let initializer = p.kind == celox_design::ProcessKind::Initializer;
        if fold_prefix && initializer && p.frame.is_none() && p.sv_index.is_some() {
            let start = plan.initial.len();
            let folded = p.actions.iter().all(|action| {
                let Action::Assign(id, expr) = action else {
                    return false;
                };
                let Some(value) = constant(expr) else {
                    return false;
                };
                plan.initial.push(InitialStateValue {
                    address: *id,
                    data: celox_design::InitialStateData::Packed {
                        value: value.payload,
                        mask: value.mask,
                        written_mask: low_mask(plan.variables[*id].width),
                    },
                });
                true
            });
            if folded {
                return false;
            }
            plan.initial.truncate(start);
        }
        fold_prefix &= !initializer;
        if let Some(source) = &mut p.sv_index {
            let next = numbers.entry(p.origin.scope.clone()).or_insert(0);
            *source = *next;
            *next += 1;
        }
        if let Some(first) = &mut p.program {
            *first = *programs.entry(*first).or_insert(index);
        }
        if !origins.is_empty() {
            origins[index] = source_index;
        }
        index += 1;
        true
    });
}

// Native SV numbers scratch storage per module. Direct execution places
// additional scratch slots in the root image, so those slots also need
// the owning instance's path. Frontend variables already carry it.
struct Temps<'a> {
    scope: Option<&'a str>,
    next: &'a mut usize,
}

impl Temps<'_> {
    fn local(&mut self, purpose: &str) -> String {
        let name = format!("{purpose}@t{}", self.next);
        *self.next += 1;
        name
    }

    fn root(&mut self, purpose: &str) -> String {
        let name = self.local(purpose);
        match self.scope {
            Some(scope) => format!("{scope}.{name}"),
            None => name,
        }
    }
}

fn instance_scope(process: &Process) -> Option<&str> {
    process
        .origin
        .scope
        .as_deref()?
        .split_once('.')
        .map(|(_, child)| child)
}

pub(super) fn bind(
    design: &mut RuntimeDesign,
    schema: &mut RuntimeSchema<AbsoluteAddr>,
    processes: &[Process],
    addresses: &[AbsoluteAddr],
    staging: &[Vec<(usize, usize)>],
) -> HashMap<usize, AbsoluteAddr> {
    // Gated event counters have their own numbering per SV instance.
    // Automatic gates live in the waiting frame and consume no index.
    let mut events = HashMap::default();
    for site in &schema.wait_sites {
        for pair in site
            .gates
            .iter()
            .flatten()
            .filter_map(|gate| gate.counters.as_ref())
        {
            let scope = instance_scope(&processes[site.process]);
            let next = events.entry(scope).or_insert(0usize);
            let path = match scope {
                Some(scope) => format!("{scope}.$event[{next}]"),
                None => format!("$event[{next}]"),
            };
            *next += 1;
            design.name_frame_slot(pair.all, format!("{path}.all"));
            design.name_frame_slot(pair.gated, path);
        }
    }
    let mut loop_counts = HashMap::default();
    let mut counters = HashMap::default();
    for (index, p) in processes.iter().enumerate() {
        let Some(source) = p.sv_index else { continue };
        let scope = instance_scope(p);
        let slots = &schema.processes[index];
        for (name, id) in [
            ("resume", slots.resume),
            ("status", slots.status),
            ("delay", slots.delay),
        ] {
            let mut path = format!("$initial[{source}].{name}");
            if let Some(scope) = scope {
                path = format!("{scope}.{path}");
            }
            design.name_frame_slot(id, path);
        }
        let mut frame = schema.process_frames[index].as_mut();
        let mut temp = Temps {
            scope,
            next: counters.entry(scope).or_default(),
        };
        if let Some(f) = frame.as_ref() {
            design.name_frame_slot(f.random, temp.root("urandom_state"));
        }
        // A continuous assignment with an inertial delay waits for
        // either a change or its deadline. That wait can be immediately
        // satisfied, so its back edge carries a persistent yield counter.
        if p.deadline.is_some() {
            let count = design.allocate_testbench_slot(u16::BITS as usize, false);
            design.name_frame_slot(count, temp.root("loop"));
            loop_counts.insert(index, count);
        }
        let mut nbas = staging[index].iter();
        let source = p.frame.as_ref();
        for (i, name) in source.into_iter().flat_map(|f| &f.locals) {
            design.name_frame_slot(addresses[*i], name.clone());
        }
        let mut requests = source.into_iter().flat_map(|f| &f.requests).filter(|site| {
            !(site.kind == celox_design::HostRequestKind::Sdf && site.operation == 1)
        });
        for action in &p.actions {
            match action {
                Action::Probe(i, _) => {
                    design.name_frame_slot(addresses[*i], temp.local("event_probe"))
                }
                Action::Assign(i, _)
                    if source
                        .is_some_and(|f| f.named.iter().any(|&(s, t)| p.waits[s][t].0 == *i)) =>
                {
                    design.name_frame_slot(addresses[*i], temp.local("event_handle"))
                }
                Action::NewEvent(_) => {
                    let slot = design.allocate_testbench_slot(celox_design::HANDLE_WIDTH, false);
                    design.name_frame_slot(slot, temp.root("object"));
                }
                Action::Assign(_, expr)
                | Action::Eval(expr)
                | Action::IfFalse(expr, _)
                | Action::Execute(Stmt::Store(_, _, _, expr)) => {
                    expression_slots(expr, design, &mut temp)
                }
                Action::Emit(_, args) => {
                    for arg in args {
                        expression_slots(arg, design, &mut temp);
                    }
                }
                Action::Host(_) => {
                    let request = requests.next().expect("host site");
                    use celox_design::{HostRequestKind, ProcessOp};
                    if request.kind == HostRequestKind::Process
                        && let Some(op) = ProcessOp::from_code(request.operation)
                        && op.is_mailbox()
                    {
                        // The portable mailbox frame reserves status before
                        // the receiver and its optional message.
                        design.name_frame_slot(
                            addresses[request.results[0].id],
                            temp.local("mailbox_status"),
                        );
                        let names = if op == ProcessOp::MailboxNew {
                            ["mailbox_bound", "mailbox_layout"]
                        } else {
                            ["mailbox", "mailbox_message"]
                        };
                        for (arg, name) in request
                            .args
                            .iter()
                            .chain(request.results.iter().skip(1))
                            .zip(names)
                        {
                            design.name_frame_slot(addresses[arg.id], temp.local(name));
                        }
                        continue;
                    }
                    let (arg_name, result_name) = match request.kind {
                        HostRequestKind::Format => ("format_arg", "format"),
                        HostRequestKind::Scan => ("scan_input", "scan_count"),
                        HostRequestKind::Sdf => ("file_arg", "file_result"),
                        HostRequestKind::FileIo => (
                            "file_arg",
                            if request.operation == 0 {
                                "fopen"
                            } else {
                                "file_result"
                            },
                        ),
                        _ => ("process_argument", "process_result"),
                    };
                    for (pos, arg) in request.args.iter().enumerate() {
                        // Monitors and the memory in a dump request can
                        // borrow live design variables. Only private copies
                        // receive a frame name for portable state files.
                        if request.kind == HostRequestKind::FileIo
                            && matches!((request.operation, pos), (16..=18, _) | (4 | 5, 1))
                            && !source.is_some_and(|s| s.private.contains(&arg.id))
                        {
                            continue;
                        }
                        design.name_frame_slot(addresses[arg.id], temp.local(arg_name));
                    }
                    for (pos, result) in request.results.iter().enumerate() {
                        let name = if request.kind == HostRequestKind::Scan && pos != 0 {
                            "scan_value"
                        } else if request.kind == HostRequestKind::FileIo && pos == 1 {
                            "file_text"
                        } else {
                            result_name
                        };
                        design.name_frame_slot(addresses[result.id], temp.local(name));
                    }
                }
                Action::Nonblocking(_, _, _, value, ..) => {
                    let &(_, site) = nbas.next().expect("NBA site");
                    let nba = &schema.nba_sites[site];
                    if let Some(position) = &nba.position {
                        design.name_frame_slot(position.offset, temp.root("nba_at"));
                        design.name_frame_slot(position.width, temp.root("nba_bits"));
                    }
                    // The sampled RHS precedes the destination's part.
                    let rhs = if design.state_objects[&nba.value].is_4state {
                        design.allocate_testbench_logic_slot(nba.width)
                    } else {
                        design.allocate_testbench_slot(nba.width, false)
                    };
                    design.name_frame_slot(rhs, temp.root("nba"));
                    if let Some(slot) = nba.string_index {
                        design.name_frame_slot(slot, temp.root("nba_string_index"));
                        let byte = design.allocate_testbench_slot(8, false);
                        design.name_frame_slot(byte, temp.root("nba_string_byte"));
                    }
                    expression_slots(value, design, &mut temp);
                    design.name_frame_slot(nba.value, temp.root("nba_part"));
                    if let Some(f) = &mut frame {
                        f.private.push(nba.value);
                    }
                    for (purpose, width) in [
                        ("nba_value", nba.width),
                        ("nba_pending", 1),
                        ("nba_staged", 1),
                    ] {
                        let id = if let Some(flag) = nba.pending
                            && purpose == "nba_pending"
                        {
                            flag
                        } else if purpose == "nba_value"
                            && design.state_objects[&nba.value].is_4state
                        {
                            design.allocate_testbench_logic_slot(width)
                        } else {
                            design.allocate_testbench_slot(width, false)
                        };
                        design.name_frame_slot(id, temp.root(purpose));
                        if let Some(f) = &mut frame {
                            f.private.push(id);
                        }
                    }
                    if nba.position.is_some() {
                        for purpose in ["nba_offset", "nba_width"] {
                            let id = design.allocate_testbench_slot(
                                celox_frontend_core::process::NBA_POSITION_WIDTH,
                                false,
                            );
                            design.name_frame_slot(id, temp.root(purpose));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    loop_counts
}

// A native kernel materializes the result of each heap operation. Keep
// those scratch slots in the portable layout even though direct evaluation
// consumes the handle before the next suspension.
fn expression_slots(e: &Expr, design: &mut RuntimeDesign, temp: &mut Temps<'_>) {
    use celox_frontend_core::direct::StringMethod;
    let string = match &e.op {
        Op::Array(call) => {
            for expr in call.expressions() {
                expression_slots(expr, design, temp);
            }
            return;
        }
        Op::Object(method, args) => {
            use celox_frontend_core::direct::ObjectMethod;
            let range = matches!(**method, ObjectMethod::Random { range: true });
            for arg in args {
                expression_slots(arg, design, temp);
                if range {
                    let slot = design.allocate_testbench_slot(32, false);
                    design.name_frame_slot(slot, temp.root("urandom_range_bound"));
                }
            }
            // The native kernel stores each draw before updating the
            // stream. The saved stream itself lives in the process frame.
            if matches!(
                **method,
                ObjectMethod::Random { .. } | ObjectMethod::New { .. }
            ) {
                let slot = design.allocate_testbench_slot(32, false);
                design.name_frame_slot(slot, temp.root("urandom_result"));
                if range {
                    let slot = design.allocate_testbench_slot(32, false);
                    design.name_frame_slot(slot, temp.root("urandom_range_result"));
                }
            }
            return;
        }
        Op::String(_) => return,
        Op::Resolve(_, args)
        | Op::TimeFormat(_, args)
        | Op::ReadSequence(_, args)
        | Op::ReadMemory(_, args) => {
            for arg in args {
                expression_slots(arg, design, temp);
            }
            return;
        }
        Op::StringMethod(method, args) => {
            for arg in args {
                if !matches!(method, StringMethod::Concat) || !matches!(arg.op, Op::String(_)) {
                    expression_slots(arg, design, temp);
                }
            }
            !matches!(
                method,
                StringMethod::Call { freeze: false, .. } | StringMethod::Inside(_)
            )
        }
        Op::Unary(_, v)
        | Op::Index(_, v)
        | Op::ElementOffset(v, ..)
        | Op::Window(v, ..)
        | Op::Select(v, _) => {
            return expression_slots(v, design, temp);
        }
        Op::Binary(_, a, b)
        | Op::Checked(_, a, b)
        | Op::StringCompare(_, a, b)
        | Op::Slice(a, b)
        | Op::Power(a, b) => {
            expression_slots(a, design, temp);
            return expression_slots(b, design, temp);
        }
        Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
            expression_slots(c, design, temp);
            expression_slots(a, design, temp);
            return expression_slots(b, design, temp);
        }
        Op::CountBits(parts) | Op::Concat(parts) => {
            for part in parts {
                expression_slots(part, design, temp);
            }
            return;
        }
        _ => return,
    };
    let slot = design.allocate_testbench_slot(e.width, string);
    design.name_frame_slot(slot, temp.root("string"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn borrowed_dump_buffers_keep_their_design_paths() {
        let source = r#"module Top;
            logic [7:0] bytes [0:3];
            logic [12:0] words [2:1];
            initial begin
                #1;
                bytes[1] = 8'h5a;
                words[2] = 13'h123;
                $writememh("hex.out", bytes, 1, 2);
                $writememb("bin.out", words);
            end
        endmodule"#;
        let sim = crate::Simulation::from_sv_sources(
            vec![(source, std::path::Path::new("borrowed.sv"))],
            "Top",
        )
        .four_state(true)
        .build_interpreter()
        .unwrap();
        let host = &sim.simulator;
        host.program().design.validate().unwrap();
        let signals = host.named_signals();
        let waveform = host.build_vcd_descs(true);
        for name in ["bytes", "words"] {
            let offset = sim.signal_layout(sim.signal(name)).offset;
            assert!(
                signals
                    .iter()
                    .any(|s| s.name == name && sim.signal_layout(s.signal).offset == offset)
            );
            assert!(
                waveform
                    .iter()
                    .any(|s| s.name == name && s.offset == offset)
            );
        }
    }
}
