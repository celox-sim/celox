//! Compile a regular process whose only suspension is a leading event
//! control. Entry zero samples its sensitivity expressions. Entry one
//! runs the body first, then takes the same samples and rearms the wait.
use super::*;

pub(in crate::backend::interp::direct::jit) fn compile(
    k: &Kernel,
    signals: &[SignalSlot],
    observer: &Observer,
    size: usize,
) -> Option<HotspotCode> {
    if k.loop_count.is_some() || !k.rearms_first_wait() {
        return None;
    }
    let actions = &k.process.actions;
    let wait = actions.iter().position(|a| matches!(a, Action::Wait(0)))?;
    if k.continuations != [0, wait + 1] || actions.len() > 4096 {
        return None;
    }
    let resume = plain(k.resume)?;
    let delay = plain(k.delay)?;
    let status = plain(k.status)?;
    let mut steps = Vec::with_capacity(actions.len() + 3);
    // One branch replaces Wait. Body instruction pc maps to pc - wait.
    // A jump just past the body lands at the first sample.
    let arm = actions.len() - wait;
    steps.push(Step::Unless(
        vec![
            Emit::Read(resume.offset.try_into().ok()?, 0, 0),
            Emit::Truncate(resume.width),
        ],
        arm,
    ));
    let expression = |expr: &Expr| {
        let mut e = Expression {
            four_state: true,
            signals,
            ops: Vec::with_capacity(12),
        };
        e.expression(expr, 0)?;
        Some(e.ops)
    };
    let write = |expr: &Expr, out: Output| {
        if expr.width != usize::from(out.width) {
            return None;
        }
        Some(Step::Write(expression(expr)?, out))
    };
    for action in actions[wait + 1..].iter().chain(&actions[..wait]) {
        let step = match action {
            Action::Assign(i, e) => write(e, destination(signals, *i, observer, true)?)?,
            Action::Execute(Stmt::Store(i, pos, width, e)) if *width == e.width => {
                slice(signals, observer, *i, pos, *width, expression(e)?, true)?
            }
            // Sampling a baseline must not publish a value change.
            Action::Sample(i, e) => write(e, plain(*signals.get(*i)?)?)?,
            Action::Jump(to) if *to <= actions.len() => Step::Jump(to.checked_sub(wait)?),
            Action::IfFalse(e, to) if *to <= actions.len() => {
                Step::Unless(expression(e)?, to.checked_sub(wait)?)
            }
            _ => return None,
        };
        steps.push(step);
    }
    for (to, value) in [
        (resume, 1),
        (delay, 0),
        (status, ProcessStatus::Wait.code()),
    ] {
        steps.push(Step::Write(vec![Emit::Constant(u64::from(value), 0)], to));
    }
    HotspotCode::scalar_block(&steps, size)
}

// A clocked assertion has two fixed yields around its condition.
// Keep their native code shared by the scheduler. Jumping into a
// different executable mapping for each of many identical waits can
// otherwise cost more than performing the two stores.
pub(in crate::backend::interp::direct::jit) struct Assertion {
    resume: usize,
    control: Option<Control>,
}

struct Control {
    status: usize,
    delay: usize,
    known: Option<Known>,
}

struct Known {
    offset: usize,
    bit: u8,
    width: u8,
}

impl Known {
    // Reduction XOR is X if and only if a selected bit is X or Z.
    // A case inequality against X therefore needs only the mask. The
    // final truth conversion compares a known single bit with zero.
    fn bind(ops: &[Emit]) -> Option<Self> {
        let [
            Emit::Read(base, plane, bit),
            Emit::Truncate(width),
            Emit::Parity,
            Emit::Save,
            Emit::Constant(1, 1),
            Emit::Compare {
                case: true,
                not: true,
            },
            Emit::Save,
            Emit::Constant(0, 0),
            Emit::Compare {
                case: false,
                not: true,
            },
        ] = ops
        else {
            return None;
        };
        if *plane <= 0 {
            return None;
        }
        let offset = usize::try_from(*base).ok()?.checked_add(*plane as usize)?;
        Some(Self {
            offset,
            bit: *bit,
            width: *width,
        })
    }
}

pub(in crate::backend::interp::direct::jit) enum AssertionStep {
    Run,
    Yielded,
    Report,
}

impl Assertion {
    #[cfg(test)]
    pub(in crate::backend::interp::direct::jit) fn tests_mask(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(|slots| slots.known.is_some())
    }

    #[inline]
    pub(in crate::backend::interp::direct::jit) fn step(
        &self,
        memory: &mut MemoryImage,
    ) -> AssertionStep {
        let pc = read_lane_plane(memory.as_slice(), self.resume, 0, 16);
        if pc == 4 {
            return AssertionStep::Report;
        }
        let Some(slots) = &self.control else {
            return AssertionStep::Run;
        };
        let (next, status) = match pc {
            1 => (2u16, ProcessStatus::AssertionObserved),
            2 => {
                let Some(test) = &slots.known else {
                    return AssertionStep::Run;
                };
                let mask = read_lane_plane(
                    memory.as_slice(),
                    test.offset,
                    usize::from(test.bit),
                    usize::from(test.width),
                );
                (
                    if mask == 0 { 3 } else { 4 },
                    ProcessStatus::AssertionReactive,
                )
            }
            3 => {
                memory.write_bytes(slots.delay, &0u64.to_le_bytes());
                (1, ProcessStatus::Wait)
            }
            _ => return AssertionStep::Run,
        };
        memory.write_bytes(self.resume, &next.to_le_bytes());
        memory.write_bytes(slots.status, &[status.code()]);
        AssertionStep::Yielded
    }
}

// The assertion scheduler must see both yields, including the Reactive
// yield on success. Only the condition runs in Observed. A failure leaves
// the report pending in the image until the Reactive invocation.
pub(in crate::backend::interp::direct::jit) fn assertion(
    p: &Program,
    id: usize,
    size: usize,
) -> Option<(HotspotCode, Assertion)> {
    let k = p.kernels.get(id)?;
    let a = &k.process;
    if !a.repeats
        || !a.assertion
        || a.kind != celox_design::ProcessKind::Regular
        || a.deadline.is_some()
        || a.program.is_some()
        || a.frame.is_some()
        || a.waits.len() != 1
        || k.loop_count.is_some()
        || k.continuations != [0, 1, 2, 4, 6]
    {
        return None;
    }
    let [
        Action::Wait(0),
        Action::AssertionRegion { reactive: false },
        Action::IfFalse(condition, 5),
        Action::AssertionRegion { reactive: true },
        Action::Jump(7),
        Action::AssertionRegion { reactive: true },
        Action::Emit(site, _),
    ] = a.actions.as_slice()
    else {
        return None;
    };
    if p.sites.get(*site)?.0 == RuntimeEventKind::Finish
        || k.resume.width != 16
        || k.resume.is_4state
    {
        return None;
    }
    let resume = plain(k.resume)?;
    let delay = plain(k.delay)?;
    let status = plain(k.status)?;
    let mut emit = Expression {
        four_state: true,
        signals: &p.signals,
        ops: Vec::with_capacity(12),
    };
    emit.expression(condition, 0)?;
    let offset = i32::try_from(resume.offset).ok()?;
    let known = Known::bind(&emit.ops);
    let at = |id| {
        vec![
            Emit::Read(offset, 0, 0),
            Emit::Truncate(16),
            Emit::Save,
            Emit::Constant(id, 0),
            Emit::Compare {
                case: false,
                not: false,
            },
        ]
    };
    let put = |dst: Output, val: u8| Step::Write(vec![Emit::Constant(val.into(), 0)], dst);
    const OBSERVED: usize = 4;
    const FAIL: usize = 8;
    const REACTIVE: usize = 9;
    const REARM: usize = 11;
    const END: usize = 14;
    let steps = [
        // Entry 1: the clock event has fired.
        Step::Unless(at(1), OBSERVED),
        put(resume, 2),
        put(status, ProcessStatus::AssertionObserved.code()),
        Step::Jump(END),
        // Entry 2: evaluate against the sampled values.
        Step::Unless(at(2), REARM),
        Step::Unless(emit.ops, FAIL),
        put(resume, 3),
        Step::Jump(REACTIVE),
        put(resume, 4),
        put(status, ProcessStatus::AssertionReactive.code()),
        Step::Jump(END),
        // Entry 0 (initial), 3 (pass), or 4 (report delivered).
        put(resume, 1),
        put(delay, 0),
        put(status, ProcessStatus::Wait.code()),
    ];
    // The scalar compiler validates the extent of every read and write.
    // Share only control slots with these exact two-state storage widths.
    let code = HotspotCode::scalar_block(&steps, size)?;
    let control =
        (status.width == 8 && !status.four_state && delay.width == 64 && !delay.four_state)
            .then_some(Control {
                status: status.offset,
                delay: delay.offset,
                known,
            });
    Some((
        code,
        Assertion {
            resume: resume.offset,
            control,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assertion_control_preserves_yields_and_rechecks_sampled_mask_bits() {
        // Seven selected bits cross a word boundary in the unknown plane.
        let mut ops = [
            Emit::Read(0, 7, 4),
            Emit::Truncate(7),
            Emit::Parity,
            Emit::Save,
            Emit::Constant(1, 1),
            Emit::Compare {
                case: true,
                not: true,
            },
            Emit::Save,
            Emit::Constant(0, 0),
            Emit::Compare {
                case: false,
                not: true,
            },
        ];
        let known = Known::bind(&ops).unwrap();
        ops[4] = Emit::Constant(0, 1);
        assert!(
            Known::bind(&ops).is_none(),
            "Z is distinct from X in case equality"
        );
        ops[4] = Emit::Constant(1, 1);
        ops[0] = Emit::Read(0, 0, 4);
        assert!(Known::bind(&ops).is_none(), "two-state reads have no mask");
        let mut a = Assertion {
            resume: 16,
            control: Some(Control {
                status: 18,
                delay: 24,
                known: Some(known),
            }),
        };
        let mut m = MemoryImage::zeroed(4);
        let pos = |m: &MemoryImage| read_lane_plane(m.as_slice(), 16, 0, 16);
        let status = |m: &MemoryImage| read_lane_plane(m.as_slice(), 18, 0, 8) as u8;
        let step = |m: &mut MemoryImage| assert!(matches!(a.step(m), AssertionStep::Yielded));
        assert!(matches!(a.step(&mut m), AssertionStep::Run));
        m.write_bytes(16, &1u16.to_le_bytes());
        m.write_bytes(24, &u64::MAX.to_le_bytes());
        m.write_bytes(7, &[0xff, 0xff]);
        step(&mut m);
        assert_eq!(pos(&m), 2);
        assert_eq!(status(&m), ProcessStatus::AssertionObserved.code());
        m.write_bytes(7, &[0x0f, 0xf8]);
        step(&mut m);
        assert_eq!(pos(&m), 3);
        assert_eq!(status(&m), ProcessStatus::AssertionReactive.code());
        step(&mut m);
        assert_eq!(pos(&m), 1);
        assert_eq!(status(&m), ProcessStatus::Wait.code());
        assert_eq!(m.as_slice()[3], 0);
        step(&mut m);
        m.write_bytes(7, &[0x00, 0x04]);
        step(&mut m);
        assert_eq!(pos(&m), 4);
        assert_eq!(status(&m), ProcessStatus::AssertionReactive.code());
        let image = m.as_slice().to_vec();
        assert!(matches!(a.step(&mut m), AssertionStep::Report));
        assert_eq!(image, m.as_slice());
        a.control.as_mut().unwrap().known = None;
        m.write_bytes(16, &2u16.to_le_bytes());
        assert!(matches!(a.step(&mut m), AssertionStep::Run));
        assert_eq!(pos(&m), 2);
    }
}
