//! Shared test-only QF_BV translation validator. The two executions share
//! initial memory, but have disjoint SSA names and independent control flow.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Write};
use std::io::Write as _;
use std::process::{Command, Stdio};

#[derive(Clone)]
pub struct Bv {
    pub width: usize,
    term: String,
}

impl Display for Bv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.term)
    }
}

impl Bv {
    pub fn new(width: usize, term: String) -> Self {
        assert!(width > 0);
        Self { width, term }
    }

    pub fn literal(width: usize, value: impl Display) -> Self {
        Self::new(width, format!("(_ bv{value} {width})"))
    }

    pub fn extract(&self, start: usize, width: usize) -> Self {
        let end = start.checked_add(width).unwrap();
        assert!(width > 0 && end <= self.width);
        Self::new(width, format!("((_ extract {} {start}) {self})", end - 1))
    }

    pub fn resize(&self, width: usize, signed: bool) -> Self {
        match width.cmp(&self.width) {
            std::cmp::Ordering::Equal => self.clone(),
            std::cmp::Ordering::Less => self.extract(0, width),
            std::cmp::Ordering::Greater => {
                let op = if signed { "sign_extend" } else { "zero_extend" };
                Self::new(width, format!("((_ {op} {}) {self})", width - self.width))
            }
        }
    }

    pub fn concat(&self, low: &Self) -> Self {
        Self::new(self.width + low.width, format!("(concat {self} {low})"))
    }

    pub fn binary(&self, op: &str, rhs: &Self) -> Self {
        assert_eq!(self.width, rhs.width);
        Self::new(self.width, format!("({op} {self} {rhs})"))
    }

    pub fn nonzero(&self) -> String {
        format!("(distinct {self} {})", Self::literal(self.width, 0))
    }

    pub fn select(cond: &str, yes: &Self, no: &Self) -> Self {
        assert_eq!(yes.width, no.width);
        Self::new(yes.width, format!("(ite {cond} {yes} {no})"))
    }
}

#[derive(Default)]
pub struct Query {
    script: String,
    inputs: BTreeSet<String>,
    next: usize,
}

impl Query {
    pub fn bind(&mut self, value: Bv) -> Bv {
        let name = format!("t{}", self.next);
        self.next += 1;
        writeln!(
            self.script,
            "(declare-const {name} (_ BitVec {}))\n(assert (= {name} {value}))",
            value.width
        )
        .unwrap();
        Bv::new(value.width, name)
    }

    fn input(&mut self, name: &str) -> Bv {
        if self.inputs.insert(name.to_owned()) {
            writeln!(self.script, "(declare-const {name} (_ BitVec 64))").unwrap();
        }
        Bv::new(64, name.to_owned())
    }

    // Each branch splits its incoming guard into mutually exclusive,
    // exhaustive paths. Compare even a store appearing on just one side
    // against the other side's untouched input. Include the exit status.
    pub fn check(mut self, before: &[Exit], after: &[Exit]) -> Result<(), String> {
        assert!(!before.is_empty() && !after.is_empty());
        let mut differences = String::from("(or false");
        for a in before {
            for b in after {
                write!(
                    differences,
                    " (and {} {} (or {}",
                    a.guard,
                    b.guard,
                    a.status != b.status
                )
                .unwrap();
                for key in a
                    .memory
                    .keys()
                    .chain(b.memory.keys())
                    .collect::<BTreeSet<_>>()
                {
                    let initial = self.input(key);
                    let x = a.memory.get(key).unwrap_or(&initial);
                    let y = b.memory.get(key).unwrap_or(&initial);
                    write!(differences, " (distinct {x} {y})").unwrap();
                }
                differences.push_str("))");
            }
        }
        // Eliminate SSA aliases before bit-blasting. This exposes shared
        // add/sub expressions across a branch converted to a wide mux.
        writeln!(self.script, "(assert {differences}))\n(check-sat-using (then simplify solve-eqs simplify bit-blast sat))").unwrap();
        self.solve()
    }

    fn solve(self) -> Result<(), String> {
        let mut child = Command::new("z3")
            .args(["-in", "-smt2", "-model", "-T:30"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("optimizer proofs require z3 on PATH");
        let mut stdin = child.stdin.take().unwrap();
        let write = write!(stdin, "(set-logic QF_BV)\n{}", self.script);
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        let answer = String::from_utf8(output.stdout).unwrap();
        assert!(
            write.is_ok() && output.status.success() && output.stderr.is_empty(),
            "Z3 failure {:?}: {answer} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        match answer.trim() {
            "unsat" => Ok(()),
            _ if answer.lines().next() == Some("sat") => Err(answer),
            _ => panic!("inconclusive Z3 result: {answer}"),
        }
    }
}

#[derive(Clone)]
pub struct State<R, V> {
    pub regs: BTreeMap<R, V>,
    memory: BTreeMap<String, Bv>,
    guard: String,
    visited: BTreeSet<usize>,
}

pub struct Exit {
    memory: BTreeMap<String, Bv>,
    guard: String,
    status: i64,
}

impl<R: Clone, V: Clone> State<R, V> {
    pub fn new() -> Self {
        Self {
            regs: BTreeMap::new(),
            memory: BTreeMap::new(),
            guard: "true".into(),
            visited: BTreeSet::new(),
        }
    }

    pub fn enter(&mut self, id: usize) {
        assert!(self.visited.insert(id), "cyclic CFG needs an invariant");
    }

    pub fn split(mut self, cond: &str) -> (Self, Self) {
        let mut yes = self.clone();
        yes.guard = format!("(and {} {cond})", self.guard);
        self.guard = format!("(and {} (not {cond}))", self.guard);
        (yes, self)
    }

    pub fn exit(self, status: i64) -> Exit {
        Exit {
            memory: self.memory,
            guard: self.guard,
            status,
        }
    }

    // Little-endian bit addressing, with an independent unconstrained word
    // for every 64 bits of each object. Overlapping accesses share bits.
    pub fn load(&self, q: &mut Query, object: &str, offset: usize, width: usize) -> Bv {
        let end = offset.checked_add(width).unwrap();
        let mut result: Option<Bv> = None;
        for i in offset / 64..end.div_ceil(64) {
            let key = format!("{object}_{i}");
            let word = self
                .memory
                .get(&key)
                .cloned()
                .unwrap_or_else(|| q.input(&key));
            let start = offset.saturating_sub(i * 64);
            let part = word.extract(start, (end - i * 64).min(64) - start);
            result = Some(match result {
                None => part,
                Some(low) => part.concat(&low),
            });
        }
        result.expect("zero-width access")
    }

    pub fn store(&mut self, q: &mut Query, object: &str, offset: usize, value: &Bv) {
        let end = offset.checked_add(value.width).unwrap();
        for i in offset / 64..end.div_ceil(64) {
            let base = i * 64;
            let start = offset.saturating_sub(base);
            let stop = (end - base).min(64);
            let mut part = value.extract(base.saturating_sub(offset), stop - start);
            if start > 0 {
                part = part.concat(&self.load(q, object, base, start));
            }
            if stop < 64 {
                part = self.load(q, object, base + stop, 64 - stop).concat(&part);
            }
            self.memory.insert(format!("{object}_{i}"), q.bind(part));
        }
    }
}
