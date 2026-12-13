//! Recover total Boolean functions implied by mandatory CNF clauses.
//! The original clauses still participate in counting and source replay.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Literal<'a> {
    name: &'a str,
    negative: bool,
}

impl<'a> Literal<'a> {
    fn parse(t: &'a Term) -> Option<Self> {
        let negative = t.0.op == "not";
        let v = if negative { &t.0.args[0] } else { t };
        Some(Self {
            name: v.0.op.strip_prefix('@')?,
            negative,
        })
    }

    fn complement(self) -> Self {
        Self {
            negative: !self.negative,
            ..self
        }
    }

    fn term(self) -> Term {
        let v = crate::var(self.name.into(), Sort::Bool);
        if self.negative { crate::not(v) } else { v }
    }
}

#[derive(Default)]
pub(super) struct Clauses<'a> {
    pairs: HashSet<[Literal<'a>; 2]>,
    clauses: Vec<Vec<Literal<'a>>>,
}

impl<'a> Clauses<'a> {
    pub(super) fn add(&mut self, t: &'a Term) {
        if t.0.op != "or" {
            return;
        }
        let mut clause = Vec::new();
        for child in &t.0.args {
            let literals = if child.0.op == "or" {
                child.0.args.as_slice()
            } else {
                std::slice::from_ref(child)
            };
            for term in literals {
                let Some(lit) = Literal::parse(term) else {
                    return;
                };
                if clause.len() == 3 || clause.iter().any(|prev: &Literal| prev.name == lit.name) {
                    return;
                }
                clause.push(lit);
            }
        }
        clause.sort_unstable();
        if let [x, y] = clause.as_slice() {
            self.pairs.insert([*x, *y]);
        }
        self.clauses.push(clause);
    }

    pub(super) fn definitions(
        self,
        selected: &HashSet<&str>,
        b: &mut Budget,
    ) -> Res<Vec<Definition<'a>>> {
        let mut defs = Vec::new();
        if self.pairs.is_empty() || b.limits.max_depth < 3 {
            return Ok(defs);
        }
        let mut defined = HashSet::new();
        // Prefer two-input gates before assigning a direction to aliases.
        // Use a fixed priority for both halves of an equivalence so they
        // cannot introduce opposite definitions of the same pair.
        for size in [3, 2] {
            let gates = defined.clone();
            for clause in self.clauses.iter().filter(|c| c.len() == size) {
                b.tick(8)?;
                // (a OR b OR c), (!a OR !b), (!a OR !c) imply
                // a == !(b OR c). The same rule works for a single input.
                let output = clause
                    .iter()
                    .copied()
                    .filter(|out| {
                        clause.iter().all(|&arg| {
                            if arg == *out {
                                return true;
                            }
                            // A projected output must be fixed by projected
                            // inputs. A hidden output only supplies a witness.
                            if selected.contains(out.name) && !selected.contains(arg.name) {
                                return false;
                            }
                            let mut pair = [out.complement(), arg.complement()];
                            pair.sort_unstable();
                            self.pairs.contains(&pair)
                        })
                    })
                    .max_by_key(|out| {
                        (
                            !selected.contains(out.name),
                            !gates.contains(out.name),
                            out.name,
                        )
                    });
                let Some(output) = output else { continue };
                if !defined.insert(output.name) {
                    continue;
                }
                let args: Vec<_> = clause
                    .iter()
                    .copied()
                    .filter(|lit| *lit != output)
                    .collect();
                let mut value = args
                    .iter()
                    .copied()
                    .map(Literal::term)
                    .reduce(|x, y| node(Sort::Bool, "or", vec![x, y]))
                    .unwrap();
                if !output.negative {
                    value = crate::not(value);
                }
                // At most six source visits when replaying this definition.
                b.tick(6)?;
                defs.push(Definition {
                    equation: None,
                    name: output.name.into(),
                    value,
                    inputs: args.into_iter().map(|v| v.name).collect(),
                });
            }
        }
        Ok(defs)
    }
}
