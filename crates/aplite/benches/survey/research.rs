use super::*;

// Fixed, checked-in DIMACS subset. One clause per line, positive variable
// indices starting at 1. Keep declared variables even when unconstrained.
fn parse(input: &str) -> (Vec<Term>, Vec<Term>, Vec<Term>) {
    let mut lines = input
        .lines()
        .filter(|s| !s.starts_with("c ") || s.starts_with("c ind "));
    let header = lines.next().unwrap().strip_prefix("p cnf ").unwrap();
    let (n, m) = header.split_once(' ').unwrap();
    let vars: Vec<_> = (1..=n.parse::<usize>().unwrap())
        .map(|i| var(format!("v{i:03}"), Sort::Bool))
        .collect();
    let mut clauses = Vec::new();
    let mut support = Vec::new();
    for line in lines {
        let (ind, row) = match line.strip_prefix("c ind ") {
            Some(row) => (true, row),
            None => (false, line),
        };
        let mut literals = Vec::new();
        for field in row.strip_suffix(" 0").unwrap().split_whitespace() {
            let lit = field.parse::<i32>().unwrap();
            let v = vars[lit.unsigned_abs() as usize - 1].clone();
            if ind {
                assert!(lit > 0);
                support.push(v);
            } else {
                literals.push(if lit < 0 { not(v) } else { v });
            }
        }
        if !ind {
            clauses.push(
                literals
                    .into_iter()
                    .reduce(|x, y| compare("or", x, y))
                    .unwrap(),
            );
        }
    }
    assert_eq!(clauses.len(), m.parse::<usize>().unwrap());
    (vars, support, clauses)
}

pub(super) fn add(cases: &mut Vec<Counted>) {
    // Counts refer to the full assignment. The circuit fixtures also have
    // exactly one completion per feasible assignment of the input support.
    for (name, projected, input, count) in [
        (
            "zen_blasted_case206",
            None,
            include_str!("data/blasted_case206.cnf"),
            4u64,
        ),
        (
            "zen_blasted_case60",
            None,
            include_str!("data/blasted_case60.cnf"),
            16,
        ),
        (
            "zen_blasted_case103",
            None,
            include_str!("data/blasted_case103.cnf"),
            256,
        ),
        (
            "zen_jhipster",
            None,
            include_str!("data/jhipster.cnf"),
            26_256,
        ),
        (
            "zen_axtls",
            None,
            include_str!("data/axtls.cnf"),
            3_924_252_209_472,
        ),
        (
            "zen_s27_new_7_4",
            Some("zen_s27_new_7_4_inputs"),
            include_str!("data/s27_new_7_4.cnf"),
            48,
        ),
        (
            "zen_s27_3_2",
            Some("zen_s27_3_2_inputs"),
            include_str!("data/s27_3_2.cnf"),
            70,
        ),
        (
            "zen_s27_15_7",
            Some("zen_s27_15_7_inputs"),
            include_str!("data/s27_15_7.cnf"),
            70,
        ),
        (
            "zen_s298_3_2",
            Some("zen_s298_3_2_inputs"),
            include_str!("data/s298_3_2.cnf"),
            32_768,
        ),
    ] {
        let (vars, support, clauses) = parse(input);
        assert_eq!(!support.is_empty(), projected.is_some(), "{name}");
        if let Some(projection) = projected {
            cases.push(counted(projection, &support, clauses.clone(), count));
        }
        cases.push(counted(name, &vars, clauses, count));
    }
}
