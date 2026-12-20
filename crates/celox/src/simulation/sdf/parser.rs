//! SDF delay files (IEEE 1497) for specify path annotation (IEEE 1800-2023 §32).
//! Keep the order and the absent values intact until matching each instance.

use super::delays::Decimal;

#[derive(Debug, Clone)]
pub(super) struct DelayFile {
    pub(super) timescale_fs: u64,
    pub(super) cells: Vec<Cell>,
    pub(super) warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Cell {
    pub(super) cell_type: String,
    /// `None` selects every instance of this type, an empty path selects the scope itself.
    pub(super) instance: Option<Vec<String>>,
    pub(super) paths: Vec<IoPath>,
}

#[derive(Debug, Clone)]
pub(super) struct IoPath {
    pub(super) input: Port,
    pub(super) output: Port,
    pub(super) edge: Option<Edge>,
    pub(super) increment: bool,
    /// One min:typ:max triple per transition, in SDF units.
    pub(super) delays: Vec<[Option<Decimal>; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Posedge,
    Negedge,
}

pub(super) fn parse(text: &str) -> Result<DelayFile, String> {
    let mut parser = Parser {
        rest: text,
        warnings: Vec::new(),
    };
    parser.delay_file().map_err(|message| {
        let consumed = &text[..text.len() - parser.rest.len()];
        let line = 1 + consumed.bytes().filter(|&b| b == b'\n').count();
        format!("SDF line {line}: {message}")
    })
}

struct Parser<'a> {
    rest: &'a str,
    warnings: Vec<String>,
}

impl<'a> Parser<'a> {
    fn delay_file(&mut self) -> Result<DelayFile, String> {
        // IEEE 1497 §5.2 defaults to a period and one nanosecond.
        let mut divider = '.';
        let mut timescale_fs = 1_000_000;
        let mut cells = Vec::new();
        self.expect_group("DELAYFILE")?;
        while !self.eat(')')? {
            match self.group()?.as_str() {
                "DIVIDER" => {
                    divider = match self.atom()? {
                        "/" => '/',
                        "." => '.',
                        other => return Err(format!("invalid hierarchy divider '{other}'")),
                    };
                    self.expect(')')?;
                }
                "TIMESCALE" => timescale_fs = self.timescale()?,
                "CELL" => cells.push(self.cell(divider)?),
                "SDFVERSION" | "DESIGN" | "DATE" | "VENDOR" | "PROGRAM" | "VERSION" | "VOLTAGE"
                | "PROCESS" | "TEMPERATURE" => self.skip_group()?,
                other => return Err(format!("unexpected {other} in DELAYFILE")),
            }
        }
        self.space()?;
        if !self.rest.is_empty() {
            return Err("unexpected data after DELAYFILE".into());
        }
        if cells.is_empty() {
            return Err("expected CELL in DELAYFILE".into());
        }
        Ok(DelayFile {
            timescale_fs,
            cells,
            warnings: std::mem::take(&mut self.warnings),
        })
    }

    fn timescale(&mut self) -> Result<u64, String> {
        let first = self.atom()?;
        let (number, unit) = match first.find(|c: char| c.is_ascii_alphabetic()) {
            Some(i) => first.split_at(i),
            None => (first, self.atom()?),
        };
        self.expect(')')?;
        let multiplier = match number {
            "1" | "1.0" => 1,
            "10" | "10.0" => 10,
            "100" | "100.0" => 100,
            _ => return Err(format!("invalid TIMESCALE multiplier '{number}'")),
        };
        let unit_fs = match unit.to_ascii_lowercase().as_str() {
            "fs" => 1,
            "ps" => 1_000,
            "ns" => 1_000_000,
            "us" => 1_000_000_000,
            "ms" => 1_000_000_000_000,
            "s" => 1_000_000_000_000_000,
            _ => return Err(format!("invalid TIMESCALE unit '{unit}'")),
        };
        Ok(multiplier * unit_fs)
    }

    fn cell(&mut self, divider: char) -> Result<Cell, String> {
        self.expect_group("CELLTYPE")?;
        let name = self.atom()?;
        let name = name
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or("expected a quoted CELLTYPE")?;
        let cell_type = identifier(name)?;
        self.expect(')')?;
        self.expect_group("INSTANCE")?;
        let instance = if self.eat(')')? {
            Some(Vec::new())
        } else {
            let path = self.atom()?;
            self.expect(')')?;
            if path == "*" {
                None
            } else {
                Some(instance_path(path, divider)?)
            }
        };
        let mut paths = Vec::new();
        while !self.eat(')')? {
            match self.group()?.as_str() {
                "DELAY" => self.delay(&mut paths)?,
                // Unrelated to SystemVerilog timing (IEEE 1800-2023 §32.3).
                "TIMINGENV" => self.skip_group()?,
                other => self.unsupported(other)?,
            }
        }
        Ok(Cell {
            cell_type,
            instance,
            paths,
        })
    }

    fn delay(&mut self, paths: &mut Vec<IoPath>) -> Result<(), String> {
        while !self.eat(')')? {
            let increment = match self.group()?.as_str() {
                "ABSOLUTE" => false,
                "INCREMENT" => true,
                other => {
                    self.unsupported(other)?;
                    continue;
                }
            };
            while !self.eat(')')? {
                match self.group()?.as_str() {
                    "IOPATH" => self.io_path(increment, paths)?,
                    other => self.unsupported(other)?,
                }
            }
        }
        Ok(())
    }

    fn io_path(&mut self, increment: bool, paths: &mut Vec<IoPath>) -> Result<(), String> {
        let edge = if self.eat('(')? {
            match self.atom()?.to_ascii_lowercase().as_str() {
                "posedge" => Some(Edge::Posedge),
                "negedge" => Some(Edge::Negedge),
                edge => {
                    self.skip_group()?;
                    return self.unsupported(&format!("IOPATH edge {edge}"));
                }
            }
        } else {
            None
        };
        let input = Port::parse(self.atom()?)?;
        if edge.is_some() {
            self.expect(')')?;
        }
        let output = Port::parse(self.atom()?)?;
        let mut delays = Vec::new();
        while !self.eat(')')? {
            self.expect('(')?;
            if self.eat('(')? {
                let delay = self.rvalue()?;
                self.expect('(')?;
                self.rvalue()?;
                if self.eat('(')? {
                    self.rvalue()?;
                }
                self.expect(')')?;
                self.warnings.push(format!(
                    "cannot annotate IOPATH {input} {output} pulse limits"
                ));
                delays.push(delay);
            } else if self
                .rest
                .get(..6)
                .is_some_and(|s| s.eq_ignore_ascii_case("RETAIN"))
            {
                // RETAIN may be ignored (IEEE 1800-2023 Table 32-1).
                self.skip_group()?;
            } else {
                delays.push(self.rvalue()?);
            }
        }
        // IEEE 1497 allows trailing nulls to be omitted from six- and twelve-value lists.
        match delays.len() {
            1 | 2 | 3 | 6 | 12 => {}
            4 | 5 => delays.resize(6, [None, None, None]),
            7..=11 => delays.resize(12, [None, None, None]),
            n => return Err(format!("expected 1 to 12 IOPATH delays, found {n}")),
        }
        paths.push(IoPath {
            input,
            output,
            edge,
            increment,
            delays,
        });
        Ok(())
    }

    // Parse the inside of an rvalue, including its closing parenthesis.
    fn rvalue(&mut self) -> Result<[Option<Decimal>; 3], String> {
        let first = self.number()?;
        if self.eat(')')? {
            return Ok([first.clone(), first.clone(), first]);
        }
        self.expect(':')?;
        let typical = self.number()?;
        self.expect(':')?;
        let last = self.number()?;
        self.expect(')')?;
        if first.is_none() && typical.is_none() && last.is_none() {
            return Err("empty min:typ:max triple".into());
        }
        Ok([first, typical, last])
    }

    fn number(&mut self) -> Result<Option<Decimal>, String> {
        self.space()?;
        if self.rest.starts_with([':', ')']) {
            return Ok(None);
        }
        let end = self
            .rest
            .find(|c: char| c.is_whitespace() || matches!(c, ':' | ')' | '/'))
            .unwrap_or(self.rest.len());
        let (literal, rest) = self.rest.split_at(end);
        let value = Decimal::parse(literal)?;
        self.rest = rest;
        Ok(Some(value))
    }

    fn space(&mut self) -> Result<(), String> {
        loop {
            self.rest = self.rest.trim_start();
            if self.rest.starts_with("//") {
                self.rest = self
                    .rest
                    .split_once(['\r', '\n'])
                    .map_or("", |(_, rest)| rest);
            } else if let Some(comment) = self.rest.strip_prefix("/*") {
                self.rest = comment.split_once("*/").ok_or("unterminated comment")?.1;
            } else {
                return Ok(());
            }
        }
    }

    fn eat(&mut self, c: char) -> Result<bool, String> {
        self.space()?;
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest;
            return Ok(true);
        }
        Ok(false)
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c)? {
            Ok(())
        } else {
            Err(format!("expected '{c}'"))
        }
    }

    // Keep escapes intact until we know the hierarchy divider.
    fn atom(&mut self) -> Result<&'a str, String> {
        self.space()?;
        let start = self.rest;
        let quoted = self.rest.starts_with('"');
        if quoted {
            self.rest = &self.rest[1..];
        }
        while let Some(c) = self.rest.chars().next() {
            if !quoted
                && (c.is_whitespace()
                    || matches!(c, '(' | ')')
                    || self.rest.starts_with("/*")
                    || self.rest.starts_with("//"))
            {
                break;
            }
            self.rest = &self.rest[c.len_utf8()..];
            if c == '\\' {
                let next = self.rest.chars().next().ok_or("unterminated escape")?;
                self.rest = &self.rest[next.len_utf8()..];
            } else if quoted && c == '"' {
                return Ok(&start[..start.len() - self.rest.len()]);
            }
        }
        if quoted {
            return Err("unterminated quoted string".into());
        }
        if start.len() == self.rest.len() {
            return Err("expected an SDF token".into());
        }
        Ok(&start[..start.len() - self.rest.len()])
    }

    fn group(&mut self) -> Result<String, String> {
        self.expect('(')?;
        Ok(self.atom()?.to_ascii_uppercase())
    }

    fn expect_group(&mut self, keyword: &str) -> Result<(), String> {
        let found = self.group()?;
        if found == keyword {
            Ok(())
        } else {
            Err(format!("expected {keyword}, found {found}"))
        }
    }

    fn unsupported(&mut self, keyword: &str) -> Result<(), String> {
        self.warnings.push(format!("cannot annotate {keyword}"));
        self.skip_group()
    }

    // Consume a balanced group without recursing into unknown expressions.
    fn skip_group(&mut self) -> Result<(), String> {
        let mut depth = 1usize;
        while depth > 0 {
            if self.eat('(')? {
                depth += 1;
            } else if self.eat(')')? {
                depth -= 1;
            } else {
                self.atom()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(super) struct Port {
    name: String,
    bits: Option<(i128, i128)>,
}

impl Port {
    // SDF escapes individual punctuation characters. Split before
    // decoding, so a\[0\] and a[0] remain distinct.
    fn parse(text: &str) -> Result<Self, String> {
        let mut escaped = false;
        let separate = |c| {
            let split = !escaped && c == '[';
            escaped = !escaped && c == '\\';
            split
        };
        let (name, select) = match text.split_once(separate) {
            None => (text, ""),
            Some((base, tail)) => {
                let select = tail
                    .strip_suffix(']')
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("invalid port selection {text}"))?;
                (base, select)
            }
        };
        Self::new(identifier(name)?, select)
    }

    pub(super) fn new(name: String, select: &str) -> Result<Self, String> {
        let bits = if select.is_empty() {
            None
        } else {
            let (left, right) = select.split_once(':').unwrap_or((select, select));
            let index = |s: &str| {
                s.parse::<i128>()
                    .map_err(|_| format!("invalid port index {s}"))
            };
            Some((index(left)?, index(right)?))
        };
        Ok(Self { name, bits })
    }

    pub(super) fn covers(&self, table: &Self) -> bool {
        if self.name != table.name {
            return false;
        }
        let Some((a, b)) = self.bits else {
            return true;
        };
        table
            .bits
            .is_some_and(|(c, d)| a.min(b) <= c.min(d) && a.max(b) >= c.max(d))
    }
}

impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for c in self.name.chars() {
            if matches!(c, '[' | ']' | '\\') {
                f.write_str("\\")?;
            }
            write!(f, "{c}")?;
        }
        match self.bits {
            None => Ok(()),
            Some((a, b)) if a == b => write!(f, "[{a}]"),
            Some((a, b)) => write!(f, "[{a}:{b}]"),
        }
    }
}

fn identifier(text: &str) -> Result<String, String> {
    decode_name(text, false)
}

// An escaped bracket belongs to the identifier. Keep it distinct from
// the unescaped brackets of an instance array subscript.
fn decode_name(text: &str, instance: bool) -> Result<String, String> {
    let mut name = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let escaped = chars.next().ok_or("unterminated escape")?;
            if instance && matches!(escaped, '[' | ']' | '\\') {
                name.push('\\');
            }
            name.push(escaped);
        } else {
            name.push(c);
        }
    }
    if name.is_empty() {
        return Err("empty identifier".into());
    }
    Ok(name)
}

fn instance_path(text: &str, divider: char) -> Result<Vec<String>, String> {
    let mut escaped = false;
    text.split(|c| {
        let split = !escaped && c == divider;
        escaped = !escaped && c == '\\';
        split
    })
    .map(|part| decode_name(part, true))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_names_order_and_partial_values() {
        let file = parse(
            r#"
            /* Ignore ( punctuation */ (delayfile (DESIGN "chip) // top")
              (DIVIDER /) (TIMESCALE 10.0 ps)
              (CELL (CELLTYPE "Buf") (INSTANCE sub/\&dut\[0\]\/cell)
                (DELAY // retain the order of updates
                  (ABSOLUTE (IOPATH (posedge C) Z (0.3 :: 0.5) () (1) (2)))
                  (INCREMENT (IOPATH (negedge C) Z (-1e-2)))))
              (CELL (CELLTYPE "Buf") (INSTANCE *))
              (CELL (CELLTYPE "Buf") (INSTANCE)))"#,
        )
        .unwrap();
        assert_eq!(file.timescale_fs, 10_000);
        assert!(file.warnings.is_empty());
        assert_eq!(file.cells[1].instance, None);
        assert_eq!(file.cells[2].instance, Some(Vec::new()));
        let cell = &file.cells[0];
        assert_eq!(cell.cell_type, "Buf");
        assert_eq!(cell.instance.as_ref().unwrap(), &["sub", r"&dut\[0\]/cell"]);
        let [first, second] = cell.paths.as_slice() else {
            panic!()
        };
        assert_eq!(first.input.name, "C");
        assert_eq!(first.output.name, "Z");
        assert_eq!(first.edge, Some(Edge::Posedge));
        assert!(!first.increment);
        assert_eq!(
            first.delays[0],
            [
                Some(Decimal::parse("0.3").unwrap()),
                None,
                Some(Decimal::parse("0.5").unwrap())
            ]
        );
        assert_eq!(first.delays[1], [None, None, None]);
        assert!(first.delays[4..].iter().flatten().all(Option::is_none));
        assert_eq!(second.edge, Some(Edge::Negedge));
        assert!(second.increment);
        assert_eq!(second.delays[0][0], Some(Decimal::parse("-0.01").unwrap()));
    }

    #[test]
    fn warns_only_for_unhandled_timing_data() {
        let file = parse(
            r#"
            (DELAYFILE (CELL (CELLTYPE "AND") (INSTANCE a.b)
              (DELAY (PATHPULSEPERCENT (30))
                     (ABSOLUTE (IOPATH A Q (RETAIN (4)) (2))))
              (TIMINGCHECK (WIDTH (posedge A) (1)))
              (TIMINGENV (PERIOD A (100)))))"#,
        )
        .unwrap();
        assert_eq!(file.timescale_fs, 1_000_000);
        assert_eq!(file.cells[0].instance.as_ref().unwrap(), &["a", "b"]);
        assert_eq!(
            file.cells[0].paths[0].delays[0][1],
            Some(Decimal::parse("2").unwrap())
        );
        assert_eq!(file.warnings.len(), 2);
        assert!(file.warnings[0].contains("PATHPULSEPERCENT"));
        assert!(file.warnings[1].contains("TIMINGCHECK"));
    }

    #[test]
    fn rejects_invalid_delay_or_truncated_file() {
        for value in ["1:2", "::", "NaN", "1e+", "1 2"] {
            let text = format!(
                "(DELAYFILE (CELL (CELLTYPE \"A\") (INSTANCE)\n(DELAY (ABSOLUTE (IOPATH I O ({value}))))))"
            );
            assert!(parse(&text).unwrap_err().contains("line 2"), "{value}");
        }
        for text in [
            "(DELAYFILE /*",
            "(DELAYFILE (DESIGN \"x)",
            "(DELAYFILE (DESIGN \"x\")",
        ] {
            assert!(parse(text).is_err());
        }
    }
}
