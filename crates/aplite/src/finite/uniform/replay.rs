//! Evaluate the original Boolean DAG once per draw, independently of
//! clause normalization, propagation and the rank decoder.
use super::*;

enum Step {
    Read(String),
    Constant(bool),
    Not(usize),
    And(usize, usize),
    Or(usize, usize),
}

pub(super) struct Replay(Vec<Step>);

impl Replay {
    pub(super) fn new(formula: &Term, b: &mut Budget) -> Res<Self> {
        let mut steps = Vec::new();
        let mut slots = HashMap::new();
        let mut pending = vec![(formula, false)];
        while let Some((t, ready)) = pending.pop() {
            b.tick(1)?;
            if slots.contains_key(t) {
                continue;
            }
            if !ready && !t.0.args.is_empty() {
                pending.push((t, true));
                pending.extend(t.0.args.iter().map(|arg| (arg, false)));
                continue;
            }
            let arg = |i: usize| slots[&t.0.args[i]];
            let step = match operation(t)? {
                Op::Variable(name) => Step::Read(name),
                Op::Bool(v) => Step::Constant(v),
                Op::Not => Step::Not(arg(0)),
                Op::And => Step::And(arg(0), arg(1)),
                Op::Or => Step::Or(arg(0), arg(1)),
                _ => return Err("unsupported Boolean replay operation".into()),
            };
            slots.insert(t, steps.len());
            steps.push(step);
        }
        Ok(Self(steps))
    }

    pub(super) fn run(
        &self,
        projection: &Env,
        assignments: &BTreeMap<String, Scalar>,
        b: &mut Budget,
    ) -> Res<Option<BTreeMap<String, Scalar>>> {
        b.tick((self.0.len() + projection.len()) as u64)?;
        let read = |name: &str| match assignments.get(name) {
            Some(Scalar::Bool(v)) => Ok(*v),
            _ => Err(format!("missing Boolean witness for {name}")),
        };
        let mut values: Vec<bool> = Vec::with_capacity(self.0.len());
        for step in &self.0 {
            values.push(match *step {
                Step::Read(ref name) => read(name)?,
                Step::Constant(v) => v,
                Step::Not(i) => !values[i],
                Step::And(i, j) => values[i] & values[j],
                Step::Or(i, j) => values[i] | values[j],
            });
        }
        if values.last() != Some(&true) {
            return Ok(None);
        }
        let mut context = BTreeMap::new();
        for (label, term) in projection {
            // projection_names has already checked these are variables.
            context.insert(label.clone(), Scalar::Bool(read(&term.0.op[1..])?));
        }
        Ok(Some(context))
    }
}

#[test]
fn replay_checks_shared_source_nodes_and_hidden_witnesses() {
    let x = crate::var("x".into(), Sort::Bool);
    let y = crate::var("y".into(), Sort::Bool);
    let mut formula = crate::node(Sort::Bool, "or", vec![crate::not(x.clone()), y]);
    for _ in 0..32 {
        formula = crate::and(formula.clone(), formula);
    }
    let projection = Env::from([("label".into(), x)]);
    let mut b = Budget {
        limits: Limits::default(),
        start: Instant::now(),
        work: 0,
        time_check_in: 0,
    };
    let replay = Replay::new(&formula, &mut b).unwrap();
    let mut model = BTreeMap::from([("x".into(), Scalar::Bool(true))]);
    assert!(replay.run(&projection, &model, &mut b).is_err());
    for x in [false, true] {
        for y in [false, true] {
            model.insert("x".into(), Scalar::Bool(x));
            model.insert("y".into(), Scalar::Bool(y));
            assert_eq!(
                replay.run(&projection, &model, &mut b).unwrap(),
                replay_source(&formula, &projection, &model, &mut b).unwrap()
            );
        }
    }
}
