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

pub(super) struct UnlabeledCase {
    pub(super) name: String,
    pub(super) formula: Term,
    pub(super) context: Env,
}

fn any(mut terms: Vec<Term>) -> Term {
    if terms.len() <= 1 {
        return terms.pop().unwrap_or_else(|| boolv(false));
    }
    let right = terms.split_off(terms.len() / 2);
    compare("or", any(terms), any(right))
}

/// Collect all `.cnf` files under `dir` (recursively) matching substring `filter`,
/// sorted deterministically by case name.
pub(super) fn cnf_dir_paths(
    dir: &std::path::Path,
    filter: &str,
) -> Vec<(String, std::path::PathBuf)> {
    fn walk(
        root: &std::path::Path,
        cur: &std::path::Path,
        out: &mut Vec<(String, std::path::PathBuf)>,
    ) {
        let entries = std::fs::read_dir(cur).unwrap_or_else(|e| panic!("{}: {e}", cur.display()));
        for entry in entries {
            let entry = entry.unwrap_or_else(|e| panic!("{}: {e}", cur.display()));
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("cnf") {
                let rel = path.strip_prefix(root).unwrap_or(&path);
                let name = rel
                    .with_extension("")
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                out.push((name, path));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    out.retain(|(name, _)| name.contains(filter));
    out
}

/// Built-in MC 2020-2026 reference counts keyed by instance name (`mcYEAR_trackT_ID`).
pub(super) fn builtin_mc_references() -> std::collections::HashMap<String, BigUint> {
    let mut refs = std::collections::HashMap::new();
    for (year, manifest) in [
        (2020u16, include_str!("mc2020.csv")),
        (2021, include_str!("mc2021.csv")),
        (2022, include_str!("mc2022.csv")),
        (2023, include_str!("mc2023.csv")),
        (2024, include_str!("mc2024.csv")),
        (2024, include_str!("mc2024_extra.csv")),
        (2024, include_str!("mc2024_wide.csv")),
        (2025, include_str!("mc2025.csv")),
        (2026, include_str!("mc2026.csv")),
    ] {
        for row in manifest.lines().skip(1) {
            let fields: Vec<_> = row.split(',').collect();
            let &[track, id, _n, _shown, count] = fields.as_slice() else {
                continue;
            };
            refs.insert(
                format!("mc{year}_track{track}_{id}"),
                count.parse::<BigUint>().unwrap(),
            );
        }
    }
    refs
}

/// Stream-parse a general DIMACS `.cnf` file (supporting `c t mc` / `c t pmc`,
/// single or multiple `c p show` / `c ind` lines, multi-line clauses, empty
/// clauses, and `%` EOF markers) with sound early `Limits` bailout before huge
/// `Term` trees are constructed.
pub(super) fn parse_cnf_file(
    name: String,
    path: &std::path::Path,
    limits: &Limits,
) -> Result<UnlabeledCase, String> {
    use std::collections::HashSet;
    use std::io::BufRead;

    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut reader = std::io::BufReader::new(file);
    let mut line = String::new();

    let mut declared_vars: Option<usize> = None;
    let mut has_show = false;
    let mut support_ids = Vec::<usize>::new();
    let mut support_seen = HashSet::<usize>::new();
    let mut clauses = Vec::<Vec<i32>>::new();
    let mut seen_clauses = HashSet::<Vec<i32>>::new();
    let mut used_vars = HashSet::<usize>::new();
    let mut cur_clause = Vec::<i32>::new();
    let mut has_empty_clause = false;

    loop {
        line.clear();
        let n_read = reader
            .read_line(&mut line)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if n_read == 0 {
            break;
        }
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        if s == "%" {
            break;
        }
        if let Some(rest) = s.strip_prefix("p cnf ") {
            let mut fields = rest.split_whitespace();
            let n = fields
                .next()
                .ok_or_else(|| format!("{}: missing variable count", path.display()))?
                .parse::<usize>()
                .map_err(|e| format!("{}: bad variable count: {e}", path.display()))?;
            let _m = fields
                .next()
                .ok_or_else(|| format!("{}: missing clause count", path.display()))?
                .parse::<usize>()
                .map_err(|e| format!("{}: bad clause count: {e}", path.display()))?;
            declared_vars = Some(n);
            continue;
        }
        if let Some(rest) = s
            .strip_prefix("c p show")
            .or_else(|| s.strip_prefix("c ind"))
            .filter(|r| r.is_empty() || r.starts_with(char::is_whitespace))
        {
            has_show = true;
            for tok in rest.split_whitespace() {
                let v = tok
                    .parse::<i32>()
                    .map_err(|e| format!("{}: bad projection id {tok}: {e}", path.display()))?;
                if v == 0 {
                    break;
                }
                if v < 0 {
                    return Err(format!("{}: negative projection id {v}", path.display()));
                }
                let idx = v as usize;
                if support_seen.insert(idx) {
                    support_ids.push(idx);
                    if support_ids.len() > limits.max_terms {
                        return Err("finite solver term budget exhausted".into());
                    }
                }
            }
            continue;
        }
        if s.starts_with('c') {
            continue;
        }
        for tok in s.split_whitespace() {
            let lit = tok
                .parse::<i32>()
                .map_err(|e| format!("{}: bad literal {tok}: {e}", path.display()))?;
            if lit == 0 {
                if cur_clause.is_empty() {
                    has_empty_clause = true;
                } else {
                    let cl = std::mem::take(&mut cur_clause);
                    if seen_clauses.insert(cl.clone()) && seen_clauses.len() > limits.max_terms {
                        return Err("finite solver term budget exhausted".into());
                    }
                    clauses.push(cl);
                }
            } else {
                let v = lit.unsigned_abs() as usize;
                if used_vars.insert(v) && used_vars.len() > limits.max_terms {
                    return Err("finite solver term budget exhausted".into());
                }
                cur_clause.push(lit);
            }
        }
    }
    if !cur_clause.is_empty() {
        let cl = std::mem::take(&mut cur_clause);
        if seen_clauses.insert(cl.clone()) && seen_clauses.len() > limits.max_terms {
            return Err("finite solver term budget exhausted".into());
        }
        clauses.push(cl);
    }

    let n = declared_vars.ok_or_else(|| format!("{}: missing p cnf header", path.display()))?;
    let proj_len = if has_show { support_ids.len() } else { n };
    if proj_len > limits.max_terms {
        return Err("finite solver term budget exhausted".into());
    }
    if proj_len > limits.max_variables || used_vars.len() > limits.max_variables {
        return Err("finite solver variable limit exceeded".into());
    }

    // Lazily materialize only referenced or projected variable `Term`s so huge
    // Track 3 `n` with small active support does not allocate millions of unused terms.
    let mut pos_terms = std::collections::HashMap::<usize, Term>::new();
    let mut neg_terms = std::collections::HashMap::<usize, Term>::new();
    let mut get_pos = |idx: usize| -> Term {
        pos_terms
            .entry(idx)
            .or_insert_with(|| var(format!("v{idx:03}"), Sort::Bool))
            .clone()
    };

    let mut context = Env::new();
    if has_show {
        for idx in support_ids {
            if idx == 0 || idx > n {
                return Err(format!(
                    "{}: projection var {idx} out of 1..={n}",
                    path.display()
                ));
            }
            let term = get_pos(idx);
            context.insert(term.0.op[1..].into(), term);
        }
    } else {
        for idx in 1..=n {
            let term = get_pos(idx);
            context.insert(term.0.op[1..].into(), term);
        }
    }

    let formula = if has_empty_clause {
        boolv(false)
    } else {
        let mut clause_terms = Vec::with_capacity(clauses.len());
        for cl in clauses {
            let mut lits = Vec::with_capacity(cl.len());
            for lit in cl {
                let idx = lit.unsigned_abs() as usize;
                if idx == 0 || idx > n {
                    return Err(format!("{}: literal {lit} out of 1..={n}", path.display()));
                }
                if lit < 0 {
                    let t = neg_terms
                        .entry(idx)
                        .or_insert_with(|| not(get_pos(idx)))
                        .clone();
                    lits.push(t);
                } else {
                    lits.push(get_pos(idx));
                }
            }
            clause_terms.push(any(lits));
        }
        all(clause_terms)
    };

    Ok(UnlabeledCase {
        name,
        formula,
        context,
    })
}
