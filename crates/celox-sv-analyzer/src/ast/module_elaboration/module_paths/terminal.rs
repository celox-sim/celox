//! Bind path selects once, using the same flattened bit offsets as the
//! continuous assignments. Bit zero is the rightmost bit of a packed value.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Terminal<'a> {
    pub name: &'a str,
    pub start: usize,
    pub end: usize,
    pub width: usize,
    // Direct selects on a single packed range keep the port's declared
    // indices. Other values use a flattened, descending range.
    right: i128,
    ascending: bool,
    // Only declared vector indices are visible to SDF. Flattened offsets
    // of multidimensional ports are internal to the simulator.
    indexed: bool,
}

impl Terminal<'_> {
    pub fn len(self) -> usize {
        self.end - self.start
    }
    pub fn slice(self, start: usize, end: usize) -> Self {
        Self { start, end, ..self }
    }
    fn index(self, bit: usize) -> i128 {
        if self.ascending {
            self.right - bit as i128
        } else {
            self.right + bit as i128
        }
    }
    pub fn sdf_index(self, bit: usize) -> Option<i128> {
        self.indexed.then(|| self.index(bit))
    }
    pub fn input(self) -> PathInput {
        PathInput {
            name: self.name.into(),
            width: self.len(),
            bounds: (self.index(self.end - 1), self.index(self.start)),
            whole: self.len() == self.width,
            indexed: self.indexed,
        }
    }
}

pub(super) fn port<'a>(name: &str, input: bool, ports: &'a [Port]) -> Converted<&'a Port> {
    let invalid = |reason| AnalyzerError::InvalidModulePathTerminal {
        name: name.into(),
        reason,
    };
    let port = ports
        .iter()
        .find(|port| port.name() == name)
        .ok_or_else(|| invalid("does not name a module port"))?;
    if port.expression.is_some() {
        return Err(unsupported("module path with a port-expression terminal"));
    }
    if input
        && (!matches!(port.direction, PortDirection::Input | PortDirection::Inout) || !port.is_net)
    {
        return Err(invalid("source must be an input or inout net"));
    }
    if !input && !matches!(port.direction, PortDirection::Output | PortDirection::Inout) {
        return Err(invalid("destination must be an output or inout"));
    }
    Ok(port)
}

pub(super) fn bind<'a>(
    terminal: &celox_sv_syntax::ModulePathTerminal,
    input: bool,
    ports: &'a [Port],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Terminal<'a>> {
    let spelling = instances::normalize_identifier(&terminal.name.spelling);
    let name = spelling.as_str();
    let invalid = |reason| AnalyzerError::InvalidModulePathTerminal {
        name: name.into(),
        reason,
    };
    let port = port(name, input, ports)?;
    let shape = dimensions
        .get(name)
        .filter(|s| {
            s.unpacked.is_empty()
                && !s.real
                && !s.string
                && s.container().is_none()
                && !s.is_unpacked_struct_in(&session.types)
        })
        .ok_or_else(|| unsupported("module path requires packed terminals"))?;
    let width = lvalue_expr_type(&tree.functions, &LValue::Ident(name.into()), dimensions)
        .ok_or_else(|| unsupported("module path terminal width"))?
        .width;
    let eval = |expr: &ConstExpr| {
        eval_ast_const_expr(&tree.functions, expr, &dimensions.const_env)
            .ok_or_else(|| invalid("requires a constant, known index"))
    };
    let (right, ascending) = match shape.packed.as_slice() {
        [d] if !d.normalize_single => {
            let right = eval(&d.right)?;
            (right, eval(&d.left)? < right)
        }
        _ => (0, false),
    };
    let port = Terminal {
        right,
        ascending,
        indexed: matches!(shape.packed.as_slice(), [d] if !d.normalize_single),
        name: port.name(),
        start: 0,
        end: width,
        width,
    };
    let Some(select) = &terminal.select else {
        return Ok(port);
    };
    let dimension = shape
        .packed
        .first()
        .ok_or_else(|| invalid("cannot select a scalar terminal"))?;
    let mut constant = |id| {
        let value = constant_binding::bind(id, tree, session, dimensions)?
            .ok_or_else(|| invalid("requires a constant index"))?;
        eval(&value)
    };
    let (left, right) = (eval(&dimension.left)?, eval(&dimension.right)?);
    let count = usize::try_from(left.abs_diff(right))
        .ok()
        .and_then(|n| n.checked_add(1))
        .filter(|n| *n <= width && width.is_multiple_of(*n))
        .ok_or_else(|| invalid("unrepresentable packed dimension"))?;
    let offset = |index: i128| {
        if !(left.min(right)..=left.max(right)).contains(&index) {
            return Err(invalid("select outside port range"));
        }
        Ok(index.abs_diff(right) as usize)
    };
    let (high, low) = match &select.kind {
        DimensionKind::Index(id) => {
            let index = offset(constant(*id)?)?;
            (index, index)
        }
        DimensionKind::Range { left, right } => {
            (offset(constant(*left)?)?, offset(constant(*right)?)?)
        }
        DimensionKind::Indexed {
            base,
            operator,
            width,
        } => {
            let base = constant(*base)?;
            let count = constant(*width)?;
            if count <= 0 {
                return Err(invalid("requires a positive part-select width"));
            }
            let other = if operator == "+:" {
                base.checked_add(count - 1)
            } else {
                base.checked_sub(count - 1)
            }
            .ok_or_else(|| invalid("select outside port range"))?;
            let (a, b) = (offset(base)?, offset(other)?);
            (a.max(b), a.min(b))
        }
        _ => return Err(invalid("requires a bit- or part-select")),
    };
    if low > high {
        return Err(invalid("part-select direction disagrees with port"));
    }
    let stride = width / count;
    Ok(port.slice(low * stride, (high + 1) * stride))
}

/// Translate a static lvalue back to its range of bits in the output.
pub(super) fn driver_range(
    lhs: &LValue,
    port: Terminal<'_>,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
) -> Converted<std::ops::Range<usize>> {
    let width = port.width;
    match lhs {
        LValue::Ident(_) => Ok(0..width),
        LValue::Select { msb, lsb, .. } => {
            let index = |n| {
                eval_ast_const_expr(&tree.functions, n, &dimensions.const_env)
                    .and_then(|n| {
                        if port.ascending {
                            port.right.checked_sub(n)
                        } else {
                            n.checked_sub(port.right)
                        }
                    })
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n < width)
                    .ok_or_else(|| unsupported("module path requires a static driver selection"))
            };
            let (start, last) = (index(lsb)?, index(msb)?);
            if start > last {
                return Err(unsupported("reversed module path driver select"));
            }
            Ok(start..last + 1)
        }
        _ => Err(unsupported("module path with a nonintegral driver")),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn module_path_selects_require_constant_in_range_indices_and_matching_parallel_widths() {
        let analyze = |path: &str| {
            let source = format!(
                "module Cell(input wire [0:3] a, input wire b, output wire [4:1] y);
                    assign y = a;
                    specify ({path}) = 3; endspecify
                 endmodule"
            );
            crate::analyze_source(&source, Path::new("select.sv"))
        };
        for path in ["a => y", "a[0 +: 2] => y[4 -: 2]", "a[3] *> y", "b *> y"] {
            analyze(path).unwrap();
        }
        for path in [
            "a[0] => y",
            "a[4] => y[1]",
            "a[b] => y[2]",
            "a[3:2] => y[4:3]",
            "a => y[1:4]",
            "b[0] => y[1]",
            "posedge a => (y : a)",
            "b => (y[1:1] : b)",
        ] {
            assert!(analyze(path).is_err(), "{path}");
        }
        assert!(
            crate::analyze_source(
                "module Cell(input wire [1:0] a, output wire y);
              assign y=a[0]; specify (a[I] => y)=3; endspecify
              specparam I=0; endmodule",
                Path::new("late.sv"),
            )
            .is_err()
        );
    }
}
