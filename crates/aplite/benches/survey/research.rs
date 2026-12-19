use super::*;

// Fixed DIMACS subset. One clause per line, positive variable
// indices starting at 1. Keep declared variables even when unconstrained.
fn parse(input: &str) -> (Vec<Term>, Vec<Term>, Vec<Term>) {
    let mut lines = input
        .lines()
        .map(str::trim)
        .take_while(|s| *s != "%")
        .filter(|s| !s.is_empty())
        .filter(|s| !s.starts_with('c') || s.starts_with("c ind ") || s.starts_with("c p show "));
    let header = lines.next().unwrap().strip_prefix("p cnf ").unwrap();
    let mut fields = header.split_whitespace();
    let n = fields.next().unwrap();
    let m = fields.next().unwrap();
    assert!(fields.next().is_none());
    let vars: Vec<_> = (1..=n.parse::<usize>().unwrap())
        .map(|i| var(format!("v{i:03}"), Sort::Bool))
        .collect();
    let mut clauses = Vec::new();
    let mut support = Vec::new();
    for line in lines {
        let (ind, row) = match line
            .strip_prefix("c ind ")
            .or_else(|| line.strip_prefix("c p show "))
        {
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

// The SATLIB archives number their files 01, 02, ..., 09, 010, ..., 050.
// Counts independently checked with Ganak and SPUR on all variables.
pub(super) fn satlib(dir: &std::path::Path) -> Vec<Counted> {
    let mut cases = Vec::new();
    for (prefix, subdir, counts) in [
        (
            "uf20",
            "",
            [
                8u64, 29, 1, 3, 2, 4, 23, 4, 1, 9, 30, 83, 4, 6, 17, 5, 4, 1, 2, 7, 2, 4, 8, 2, 1,
                2, 9, 6, 1, 30, 1, 1, 11, 30, 5, 4, 1, 55, 3, 3, 1, 4, 2, 8, 6, 15, 8, 1, 2, 1,
            ],
        ),
        (
            "uf50",
            "",
            [
                24, 6, 1362, 8, 5347, 4, 140, 2, 156, 156, 8, 350, 175, 77, 264, 115, 33, 1714, 12,
                195, 388, 7, 558, 18, 6, 68, 1414, 443, 18, 2, 96, 122, 151, 181, 98, 32, 31, 28,
                979, 857, 12, 8, 38, 95, 35, 607, 27, 16, 31, 64,
            ],
        ),
        ("uuf50", "UUF50.218.1000", [0; 50]),
    ] {
        for (i, count) in counts.into_iter().enumerate() {
            let name = format!("{prefix}-0{}", i + 1);
            let path = dir.join(subdir).join(format!("{name}.cnf"));
            let input = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let (vars, _, clauses) = parse(&input);
            cases.push(counted(name, &vars, clauses, count));
        }
    }
    cases
}

// Track 1 counts every declared variable. Track 3 counts exactly the
// variables on the show line, even when a tuple has many completions.
pub(super) fn mc(year: u16, dir: &std::path::Path, manifest: &str) -> Vec<Counted> {
    manifest
        .lines()
        .skip(1)
        .map(|row| {
            let fields: Vec<_> = row.split(',').collect();
            let &[track, id, n, shown, count] = fields.as_slice() else {
                panic!("bad MC {year} reference row {row}");
            };
            let name = format!("mc{year}_track{track}_{id}");
            let path = dir.join(format!("{name}.cnf"));
            let input = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let (vars, support, clauses) = parse(&input);
            assert_eq!(vars.len(), n.parse::<usize>().unwrap(), "{name}");
            assert_eq!(support.len(), shown.parse::<usize>().unwrap(), "{name}");
            let projection = match track {
                "1" if support.is_empty() => &vars,
                "3" if !support.is_empty() => &support,
                _ => panic!("unexpected projection in {name}"),
            };
            counted(name, projection, clauses, count.parse::<BigUint>().unwrap())
        })
        .collect()
}
