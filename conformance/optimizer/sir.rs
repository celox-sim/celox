//! Check each changed execution unit against the preceding pass boundary.
mod smt;
use super::super::builder::PipelineBuilder;
use super::{ExecutionUnitPass, ExecutionUnitPassManager};
use crate::ir::*;
use crate::{OptimizationContext, PassOptions};
use smt::{Bv, Exit, Query, State};

type Unit = ExecutionUnit<RegionedAbsoluteAddr>;
type Path = State<RegisterId, Value>;

// Keep the payload and unknown mask independent. In particular Z (0,1)
// must survive data movement, whereas arithmetic normalizes it to X (1,1).
#[derive(Clone)]
struct Value {
    data: Bv,
    mask: Bv,
}

fn not(x: &Bv) -> Bv {
    Bv::new(x.width, format!("(bvnot {x})"))
}

impl Value {
    fn map(&self, f: impl Fn(&Bv) -> Bv) -> Self {
        Self {
            data: f(&self.data),
            mask: f(&self.mask),
        }
    }

    fn normalized(data: Bv, mask: Bv) -> Self {
        Self {
            data: data.binary("bvor", &mask),
            mask,
        }
    }

    fn select(cond: &str, yes: &Self, no: &Self) -> Self {
        Self {
            data: Bv::select(cond, &yes.data, &no.data),
            mask: Bv::select(cond, &yes.mask, &no.mask),
        }
    }

    fn mux(&self, a: &Self, b: &Self) -> Self {
        let diff = a
            .data
            .binary("bvxor", &b.data)
            .binary("bvor", &a.mask.binary("bvxor", &b.mask));
        let merged = a.map(|x| x.binary("bvor", &diff));
        let known = self.data.binary("bvand", &not(&self.mask));
        Self::select(
            &known.nonzero(),
            a,
            &Self::select(&self.mask.nonzero(), &merged, b),
        )
    }

    fn unary(&self, op: &UnaryOp, signed: bool, width: usize) -> Self {
        let x = &self.data;
        let m = &self.mask;
        match op {
            UnaryOp::Ident => self.map(|v| v.resize(width, signed && width <= 64)),
            UnaryOp::ToTwoState => Self {
                data: x.binary("bvand", &not(m)),
                mask: Bv::literal(width, 0),
            },
            UnaryOp::BitNot => Self::normalized(not(x), m.clone()),
            UnaryOp::Xor => {
                let parity = (0..x.width)
                    .map(|i| x.extract(i, 1))
                    .reduce(|a, b| a.binary("bvxor", &b))
                    .unwrap();
                Self::normalized(parity, Bv::new(1, format!("(bvredor {m})")))
            }
            UnaryOp::Or | UnaryOp::LogicNot => {
                let ones = x.binary("bvand", &not(m));
                let truth = Bv::new(1, format!("(bvredor {ones})"));
                let mask = not(&truth).binary("bvand", &Bv::new(1, format!("(bvredor {m})")));
                Self::normalized(
                    if *op == UnaryOp::Or {
                        truth
                    } else {
                        not(&truth)
                    },
                    mask,
                )
            }
            _ => panic!("unsupported unary {op:?}"),
        }
    }

    fn binary(&self, op: &BinaryOp, rhs: &Self, signed: bool, width: usize) -> Self {
        use BinaryOp::*;
        let common = width.max(self.data.width).max(rhs.data.width);
        let sign = match op {
            Shl => signed,
            Shr => false,
            Sar => true,
            _ => signed && common <= 64,
        };
        let a = self.map(|x| x.resize(common, sign));
        let b = rhs.map(|x| x.resize(common, false));
        let (x, y) = (&a.data, &b.data);
        let unknown = a.mask.binary("bvor", &b.mask);
        let result = match op {
            Xor => Self::normalized(x.binary("bvxor", y), unknown),
            And | Or => {
                let controlling = |v: &Self| {
                    let bits = if *op == And {
                        not(&v.data)
                    } else {
                        v.data.clone()
                    };
                    bits.binary("bvand", &not(&v.mask))
                };
                let known = controlling(&a).binary("bvor", &controlling(&b));
                let mask = unknown.binary("bvand", &not(&known));
                Self::normalized(x.binary(if *op == And { "bvand" } else { "bvor" }, y), mask)
            }
            Add | Sub | Mul => {
                let name = match op {
                    Add => "bvadd",
                    Sub => "bvsub",
                    _ => "bvmul",
                };
                let zero = Bv::literal(common, 0);
                Self::normalized(
                    x.binary(name, y),
                    Bv::select(&unknown.nonzero(), &not(&zero), &zero),
                )
            }
            Shl | Shr | Sar => {
                let name = match op {
                    Shl => "bvshl",
                    Shr => "bvlshr",
                    _ => "bvashr",
                };
                a.map(|v| {
                    Bv::select(
                        &b.mask.nonzero(),
                        &not(&Bv::literal(common, 0)),
                        &v.binary(name, y),
                    )
                })
            }
            Eq | Ne => {
                let mismatch = x
                    .binary("bvxor", y)
                    .binary("bvand", &not(&unknown))
                    .nonzero();
                let bad = format!("(and (not {mismatch}) {})", unknown.nonzero());
                let flag = |c: &str| Bv::new(1, format!("(ite {c} #b1 #b0)"));
                let ne = flag(&mismatch);
                Self::normalized(if *op == Ne { ne } else { not(&ne) }, flag(&bad))
            }
            _ => panic!("unsupported binary {op:?}"),
        };
        result.map(|v| v.resize(width, false))
    }
}

fn object(a: &RegionedAbsoluteAddr) -> String {
    assert_eq!(a.region, STABLE_REGION, "only independent stable objects");
    format!("state_{}_{}", a.instance_id.0, a.var_id.0)
}

fn execute(q: &mut Query, eu: &Unit, four: bool) -> Vec<Exit> {
    use SIRInstruction::*;
    eu.verify_result().unwrap();
    let mut todo = vec![(eu.entry_block_id, Path::new())];
    let mut exits = vec![];
    let ty = |id: &RegisterId| &eu.register_map[id];
    while let Some((id, mut path)) = todo.pop() {
        path.enter(id.0);
        let block = &eu.blocks[&id];
        for inst in &block.instructions {
            let r = &path.regs;
            let (dst, v) = match inst {
                Imm(d, v) => {
                    let w = ty(d).width();
                    (
                        d,
                        Value {
                            data: Bv::literal(w, &v.payload),
                            mask: if four {
                                Bv::literal(w, &v.mask)
                            } else {
                                Bv::literal(w, 0)
                            },
                        },
                    )
                }
                Load(d, a, SIROffset::Static(start), w) => {
                    let name = object(a);
                    let data = path.load(q, &name, *start, *w);
                    // Only a narrow two-state load uses load_u64. A wider
                    // load can return X/Z even in a two-state unit.
                    let mask = if four || *w > 64 {
                        path.load(q, &format!("mask_{name}"), *start, *w)
                    } else {
                        Bv::literal(*w, 0)
                    };
                    (d, Value { data, mask })
                }
                Store(a, SIROffset::Static(start), w, src, triggers, sites)
                    if triggers.is_empty() && sites.is_empty() =>
                {
                    let v = r[src].map(|x| x.resize(*w, false));
                    let name = object(a);
                    path.store(q, &name, *start, &v.data);
                    path.store(q, &format!("mask_{name}"), *start, &v.mask);
                    continue;
                }
                Slice(d, src, offset, w) => (d, r[src].map(|v| v.extract(*offset, *w))),
                Concat(d, src) => (
                    d,
                    src.iter()
                        .map(|s| r[s].clone())
                        .reduce(|a, b| Value {
                            data: a.data.concat(&b.data),
                            mask: a.mask.concat(&b.mask),
                        })
                        .unwrap(),
                ),
                Unary(d, op, x) => (d, r[x].unary(op, ty(x).is_signed(), ty(d).width())),
                Binary(d, x, op, y) => {
                    (d, r[x].binary(op, &r[y], ty(x).is_signed(), ty(d).width()))
                }
                Mux(d, c, x, y) => (d, r[c].mux(&r[x], &r[y])),
                _ => panic!("unsupported SIR {inst:?}"),
            };
            assert_eq!(ty(dst).width(), v.data.width);
            assert_eq!(v.data.width, v.mask.width);
            path.regs.insert(
                *dst,
                Value {
                    data: q.bind(v.data),
                    mask: q.bind(v.mask),
                },
            );
        }
        let mut edge = |target: BlockId, args: &[RegisterId], mut p: Path| {
            let values = args.iter().map(|r| p.regs[r].clone()).collect::<Vec<_>>();
            p.regs
                .extend(eu.blocks[&target].params.iter().copied().zip(values));
            todo.push((target, p));
        };
        match &block.terminator {
            SIRTerminator::Return => exits.push(path.exit(0)),
            SIRTerminator::Error(code) => {
                assert_ne!(*code, 0);
                exits.push(path.exit(*code));
            }
            SIRTerminator::Jump(target, args) => edge(*target, args, path),
            SIRTerminator::Branch {
                cond,
                true_block,
                false_block,
            } => {
                let test = path.regs[cond].data.nonzero();
                let (yes, no) = path.split(&test);
                edge(true_block.0, &true_block.1, yes);
                edge(false_block.0, &false_block.1, no);
            }
            SIRTerminator::Switch {
                selector,
                cases,
                default,
            } => {
                let x = path.regs[selector].data.clone();
                for case in cases {
                    let (yes, no) =
                        path.split(&format!("(= {x} {})", Bv::literal(x.width, &case.value)));
                    edge(case.target, &[], yes);
                    path = no;
                }
                edge(*default, &[], path);
            }
        }
    }
    exits
}

fn equivalent(before: &Unit, after: &Unit, four: bool) -> Result<(), String> {
    let mut q = Query::default();
    let a = execute(&mut q, before, four);
    let b = execute(&mut q, after, four);
    q.check(&a, &b)
}

type Builder = SIRBuilder<RegionedAbsoluteAddr>;
fn addr(id: u32) -> RegionedAbsoluteAddr {
    RegionedAbsoluteAddr {
        region: STABLE_REGION,
        instance_id: InstanceId(0),
        var_id: StateObjectId(id),
    }
}

fn load(b: &mut Builder, id: u32, w: usize) -> RegisterId {
    let x = b.alloc_logic(w);
    b.emit(SIRInstruction::Load(x, addr(id), SIROffset::Static(0), w));
    x
}

fn store(b: &mut Builder, id: u32, start: usize, x: RegisterId) {
    b.emit(SIRInstruction::Store(
        addr(id),
        SIROffset::Static(start),
        b.register(&x).width(),
        x,
        vec![],
        vec![],
    ));
}

fn parity(w: usize, bits: &[usize]) -> Unit {
    let mut b = Builder::new();
    let src = load(&mut b, 0, w);
    let mut acc = None;
    for &pos in bits {
        let bit = b.alloc_logic(1);
        b.emit(SIRInstruction::Slice(bit, src, pos, 1));
        acc = Some(if let Some(prev) = acc {
            let out = b.alloc_logic(1);
            b.emit(SIRInstruction::Binary(out, prev, BinaryOp::Xor, bit));
            out
        } else {
            bit
        });
    }
    store(&mut b, 1, 0, acc.unwrap());
    b.flush_eu().unwrap()
}

fn extract(shift: u64, mask: u64, shifted: usize, output: usize) -> Unit {
    let mut b = Builder::new();
    let src = load(&mut b, 0, 64);
    let k = b.alloc_bit(64, false);
    let m = b.alloc_bit(64, false);
    let tmp = b.alloc_logic(shifted);
    let dst = b.alloc_logic(output);
    b.emit(SIRInstruction::Imm(k, SIRValue::new(shift)));
    b.emit(SIRInstruction::Imm(m, SIRValue::new(mask)));
    b.emit(SIRInstruction::Binary(tmp, src, BinaryOp::Shr, k));
    b.emit(SIRInstruction::Binary(dst, tmp, BinaryOp::And, m));
    store(&mut b, 1, 61, dst);
    b.flush_eu().unwrap()
}

fn diamond(w: usize) -> Unit {
    let mut b = Builder::new();
    let cond = load(&mut b, 0, 1);
    let x = load(&mut b, 1, w);
    let y = load(&mut b, 2, w);
    let out = b.alloc_logic(w);
    let yes = b.new_block();
    let no = b.new_block();
    let join = b.new_block_with(vec![out]);
    b.seal_block(SIRTerminator::Branch {
        cond,
        true_block: (yes, vec![]),
        false_block: (no, vec![]),
    });
    for (id, op) in [(yes, BinaryOp::Add), (no, BinaryOp::Sub)] {
        b.switch_to_block(id);
        let value = b.alloc_logic(w);
        b.emit(SIRInstruction::Binary(value, x, op, y));
        b.seal_block(SIRTerminator::Jump(join, vec![value]));
    }
    b.switch_to_block(join);
    store(&mut b, 3, 0, out);
    b.flush_eu().unwrap()
}

fn repeated_loads(w: usize) -> Unit {
    let mut b = Builder::new();
    let x = load(&mut b, 0, w);
    let y = load(&mut b, 0, w);
    let sum = b.alloc_logic(w);
    b.emit(SIRInstruction::Binary(sum, x, BinaryOp::Add, y));
    store(&mut b, 1, 0, sum);
    b.flush_eu().unwrap()
}

fn adjacent_slices(w: usize, split_low: bool) -> Unit {
    let mut b = Builder::new();
    let x = load(&mut b, 0, w);
    let hi = b.alloc_logic(w - 3);
    let out = b.alloc_logic(w);
    b.emit(SIRInstruction::Slice(hi, x, 3, w - 3));
    // Three arguments reach concat folding. Keep the two-argument
    // case as well because it reaches later vectorization passes.
    let mut parts = vec![hi];
    let low: &[(usize, usize)] = if split_low {
        &[(1, 2), (0, 1)]
    } else {
        &[(0, 3)]
    };
    for &(start, width) in low {
        let part = b.alloc_logic(width);
        b.emit(SIRInstruction::Slice(part, x, start, width));
        parts.push(part);
    }
    b.emit(SIRInstruction::Concat(out, parts));
    store(&mut b, 1, 0, out);
    b.flush_eu().unwrap()
}

fn memory(w: usize) -> Unit {
    let mut b = Builder::new();
    let x = load(&mut b, 0, w);
    store(&mut b, 1, 0, x);
    let y = load(&mut b, 1, w);
    let z = load(&mut b, 1, w);
    let out = b.alloc_logic(w);
    b.emit(SIRInstruction::Binary(out, y, BinaryOp::Or, z));
    store(&mut b, 2, 0, out);
    store(&mut b, 2, w, x);
    b.flush_eu().unwrap()
}

fn validate(pass: &dyn ExecutionUnitPass, eu: &mut Unit, options: &PassOptions) -> bool {
    let before = eu.clone();
    pass.run(eu, options);
    if *eu == before {
        return false;
    }
    equivalent(&before, eu, options.four_state).unwrap_or_else(|model| {
        panic!(
            "{} (four_state={}): {model}\n{before}\n=>\n{eu}",
            pass.name(),
            options.four_state
        )
    });
    true
}

#[test]
#[ignore = "requires z3"]
fn formal_sir_parity() {
    use crate::optimizer::XorChainFoldingPass;
    for four_state in [false, true] {
        let options = PassOptions {
            four_state,
            ..Default::default()
        };
        for w in [8, 64, 65, 129] {
            for bits in [[0, 2, w - 1], [0, 0, w - 1], [0, 2, 0]] {
                let changed = validate(&XorChainFoldingPass, &mut parity(w, &bits), &options);
                let clear = !four_state && w <= 64;
                assert_eq!(
                    changed,
                    clear || bits == [0, 2, w - 1],
                    "{options:?} {w} {bits:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires z3"]
fn formal_sir_extract() {
    use crate::optimizer::BitExtractPeepholePass;
    for four_state in [true, false] {
        let options = PassOptions {
            four_state,
            ..Default::default()
        };
        for (k, mask, tmp, w) in [
            (0, 1, 64, 1),
            (13, 255, 64, 32),
            (3, 255, 4, 16),
            (56, 255, 64, 4),
            (63, 1, 64, 64),
            (u64::MAX, 1, 64, 1),
        ] {
            let changed = validate(
                &BitExtractPeepholePass,
                &mut extract(k, mask, tmp, w),
                &options,
            );
            if !four_state && tmp == 64 && k < 64 {
                assert!(changed);
            }
        }
    }
}

#[test]
#[ignore = "requires z3"]
fn formal_sir_pipelines() {
    let mut sir = SirProgram {
        updates: Default::default(),
        parallel: None,
        processes: vec![],
        functions: vec![],
    };
    let context = OptimizationContext {
        sir: &mut sir,
        design: &Default::default(),
        runtime_schema: &Default::default(),
        layout_requirements: &mut Default::default(),
    };
    let mut covered = std::collections::BTreeMap::new();
    for four_state in [false, true] {
        let options = PassOptions {
            four_state,
            ..Default::default()
        };
        let builder = PipelineBuilder::new(
            &options.optimize_options,
            Default::default(),
            Default::default(),
        );
        for manager in [builder.combinational(&context), builder.fused_ff(&context)] {
            let ExecutionUnitPassManager { passes, .. } = manager;
            for w in [8, 64, 65] {
                for mut eu in [
                    memory(w),
                    repeated_loads(w),
                    adjacent_slices(w, false),
                    adjacent_slices(w, true),
                    diamond(w),
                    parity(w, &[0, 2, w - 1]),
                    extract(7, 255, 64, w),
                ] {
                    for pass in &passes {
                        if validate(pass.as_ref(), &mut eu, &options) {
                            *covered.entry(pass.name()).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
    }
    println!("proved changed SIR passes {covered:?}");
    for name in [
        "bit_extract_peephole",
        "coalesce_stores",
        "concat_folding",
        "gvn",
        "if_conversion",
        "store_load_forwarding",
        "xor_chain_folding",
    ] {
        assert!(covered.contains_key(name), "no changed unit for {name}");
    }
}

#[test]
#[ignore = "requires z3"]
fn formal_sir_rejects_mutations() {
    // Pretend a wide load cannot supply an unknown bit, then check the
    // resulting rewrite against unrestricted memory in two-state mode.
    use crate::optimizer::XorChainFoldingPass;
    let wide = parity(65, &[0, 0, 64]);
    let mut folded = wide.clone();
    let options = PassOptions {
        known_two_state_objects: Some(std::sync::Arc::new(
            [addr(0).absolute_addr()].into_iter().collect(),
        )),
        ..Default::default()
    };
    XorChainFoldingPass.run(&mut folded, &options);
    assert!(equivalent(&wide, &folded, false).is_err());

    let a = extract(2, 255, 64, 8);
    assert!(equivalent(&a, &extract(3, 255, 64, 8), false).is_err());
    let mut bad = a.clone();
    bad.blocks
        .get_mut(&bad.entry_block_id)
        .unwrap()
        .instructions
        .pop();
    assert!(equivalent(&a, &bad, true).is_err());
    let mut bad = diamond(8);
    let original = bad.clone();
    let SIRTerminator::Branch {
        true_block,
        false_block,
        ..
    } = &mut bad.blocks.get_mut(&bad.entry_block_id).unwrap().terminator
    else {
        unreachable!()
    };
    std::mem::swap(true_block, false_block);
    assert!(equivalent(&original, &bad, false).is_err());
}

// Keep the counterexamples in the ordinary unit suite even without Z3.
#[test]
fn preserves_truncation_and_unknown_bits() {
    use crate::optimizer::{BitExtractPeepholePass, XorChainFoldingPass};
    let two = PassOptions::default();
    let four = PassOptions {
        four_state: true,
        ..Default::default()
    };
    // 0x780 >> 3 narrows to 4'b0000. An 8-bit load would return 0xf0.
    for (pass, original, options) in [
        (
            &BitExtractPeepholePass as &dyn ExecutionUnitPass,
            extract(3, 255, 4, 16),
            &two,
        ),
        // Z & 1 gives X. Replacing the pair with a load preserves Z.
        (&BitExtractPeepholePass, extract(0, 1, 64, 1), &four),
        // Z ^ Z ^ 0 gives X. Dropping the two Z inputs gives 0.
        (&XorChainFoldingPass, parity(8, &[0, 0, 7]), &four),
    ] {
        let mut unit = original.clone();
        pass.run(&mut unit, options);
        assert_eq!(unit, original);
    }
}

#[test]
#[ignore = "requires z3"]
fn formal_sir_signed_slice() {
    use crate::optimizer::BitExtractPeepholePass;
    let mut b = Builder::new();
    let src = load(&mut b, 0, 16);
    let slice = b.alloc_bit(4, true);
    let wide = b.alloc_bit(32, true);
    b.emit(SIRInstruction::Slice(slice, src, 5, 4));
    b.emit(SIRInstruction::Unary(wide, UnaryOp::Ident, slice));
    store(&mut b, 1, 0, wide);
    let mut eu = b.flush_eu().unwrap();
    assert!(validate(
        &BitExtractPeepholePass,
        &mut eu,
        &PassOptions::default()
    ));
}

#[test]
#[ignore = "requires z3"]
fn formal_sir_four_state_counterexamples() {
    // Compare the actual two-state rewrites under the stronger four-state
    // contract. This exercises the unknown rails independently of payload.
    use crate::optimizer::{BitExtractPeepholePass, XorChainFoldingPass};
    for (pass, original) in [
        (
            &BitExtractPeepholePass as &dyn ExecutionUnitPass,
            extract(0, 1, 64, 1),
        ),
        (&XorChainFoldingPass, parity(8, &[0, 0, 7])),
    ] {
        let mut transformed = original.clone();
        pass.run(&mut transformed, &PassOptions::default());
        assert!(equivalent(&original, &transformed, true).is_err());
    }
}

#[test]
fn xor_reduction_requires_an_unsigned_one_bit_result() {
    use crate::optimizer::XorChainFoldingPass;
    for (width, signed) in [(1, true), (8, false)] {
        let mut eu = parity(8, &[0, 1, 2]);
        let block = &mut eu.blocks.get_mut(&eu.entry_block_id).unwrap().instructions;
        let Some(SIRInstruction::Store(_, _, bits, src, ..)) = block.last_mut() else {
            unreachable!()
        };
        *bits = width;
        eu.register_map
            .insert(*src, RegisterType::Bit { width, signed });
        eu.verify_result().unwrap();
        XorChainFoldingPass.run(&mut eu, &PassOptions::default());
        eu.verify_result().unwrap();
    }
}
