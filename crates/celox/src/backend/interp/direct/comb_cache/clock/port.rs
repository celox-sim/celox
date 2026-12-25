//! A large memory can stay out of the word snapshot when a single
//! clocked group owns the port and its reads and writes are exclusive.
//! Range writes from outside the program still wake that group.
use super::*;

pub(in crate::backend::interp::direct::comb_cache) struct Port {
    range: std::ops::Range<usize>,
    domain: usize,
    bit: usize,
    disabled: bool,
}

fn overlap(a: &std::ops::Range<usize>, b: &std::ops::Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

#[derive(Default)]
struct Access {
    read: bool,
    write: bool,
}

impl Access {
    fn sequence(&mut self, next: Self) -> Option<()> {
        if self.read && next.write || self.write && next.read {
            return None;
        }
        self.read |= next.read;
        self.write |= next.write;
        Some(())
    }
}

// A write must not affect what repeating the same group would read.
// Check aliases by address, including a read in an address or guard.
fn access(
    stmts: &[Stmt],
    signals: &[SignalSlot],
    range: &std::ops::Range<usize>,
) -> Option<Access> {
    let reads = |src| matches!(src,Input::Signal(i) if overlap(&span(signals[i]),range));
    let mut result = Access::default();
    for stmt in stmts {
        let mut part = Access::default();
        match stmt {
            Stmt::If(test, yes, no) => {
                test.inputs(&mut |i| part.read |= reads(i));
                let a = access(yes, signals, range)?;
                let b = access(no, signals, range)?;
                part.sequence(Access {
                    read: a.read || b.read,
                    write: a.write || b.write,
                })?;
            }
            Stmt::Block(body) | Stmt::Parallel(body) => part = access(body, signals, range)?,
            Stmt::Store(..) | Stmt::Assign(..) => {
                stmt.accesses(&mut |i| part.read |= reads(i), &mut |i| {
                    part.write |= overlap(&span(signals[i]), range)
                });
                if part.read && part.write {
                    return None;
                }
            }
            _ => return None,
        }
        result.sequence(part)?;
    }
    Some(result)
}

impl Port {
    pub(super) fn bind(
        signal: SignalSlot,
        chunk: &[Stmt],
        signals: &[SignalSlot],
        domain: usize,
        bit: usize,
    ) -> Option<Self> {
        let range = span(signal);
        access(chunk, signals, &range)?.write.then_some(Self {
            range,
            domain,
            bit,
            disabled: false,
        })
    }
}

impl Cache {
    pub(in crate::backend::interp::direct::comb_cache) fn bind_ports(p: &mut Program) {
        let mut ports = std::mem::take(&mut p.cache.ports);
        if ports.is_empty() {
            return;
        }
        ports.sort_unstable_by_key(|port| port.range.start);
        // A group already forced to run by the overlap check needs no
        // subscription. If two surviving ports overlap, retain neither.
        let mut end = 0;
        for i in 0..ports.len() {
            if i > 0 && ports[i].range.start < end {
                ports[i - 1].disabled = true;
                ports[i].disabled = true;
            }
            end = end.max(ports[i].range.end);
        }
        let activate = |port: &Port, cache: &mut Cache| {
            let Some(clock) = cache.clocks[port.domain].as_mut() else {
                return;
            };
            clock.always[port.bit / 64 - clock.blocks.start] |= 1u64 << (port.bit % 64);
        };
        ports.retain(|port| {
            if port.disabled {
                activate(port, &mut p.cache);
            }
            !port.disabled
        });
        // Known writes in the same domain from a second group, and
        // active writes, are already covered by bind_clock. Unbounded
        // writers reconcile the entire cache, including the port bits.
        let mut exclude = |signal: SignalSlot, domain: Option<usize>| {
            let other = span(signal);
            let start = ports.partition_point(|port| port.range.end <= other.start);
            for port in &mut ports[start..] {
                if port.range.start >= other.end {
                    break;
                }
                if domain != Some(port.domain) {
                    port.disabled = true;
                }
            }
        };
        for stmt in p.comb.iter() {
            stmt.accesses(&mut |_| {}, &mut |i| exclude(p.signals[i], None));
        }
        for (id, domain) in p.domains.iter().enumerate() {
            for stmt in domain.body.iter() {
                stmt.accesses(&mut |_| {}, &mut |i| exclude(p.signals[i], Some(id)));
            }
        }
        for (id, k) in p.kernels.iter().enumerate() {
            if let Some(writes) = p.kernel_writes(id) {
                for s in writes {
                    exclude(s, None);
                }
                for a in &k.process.actions {
                    if let Action::Nonblocking(i, ..) = a {
                        exclude(p.signals[*i], None);
                    }
                }
            }
        }
        ports.retain(|port| {
            if port.disabled || p.cache.words.is_empty() {
                activate(port, &mut p.cache);
                return false;
            }
            true
        });
        p.cache.ports = ports;
    }

    #[inline]
    pub(in crate::backend::interp::direct::comb_cache) fn mark_ports(
        &mut self,
        offset: usize,
        len: usize,
    ) {
        let Some(last) = self.ports.last() else {
            return;
        };
        let end = offset.saturating_add(len);
        if end <= self.ports[0].range.start || offset >= last.range.end {
            return;
        }
        let start = self.ports.partition_point(|port| port.range.end <= offset);
        for port in &self.ports[start..] {
            if port.range.start >= end {
                break;
            }
            self.pending[port.bit / 64] |= 1u64 << (port.bit % 64);
        }
    }
}
