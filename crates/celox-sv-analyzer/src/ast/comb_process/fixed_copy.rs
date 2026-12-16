//! Repeated assignments between fully selected integral signals. In a
//! generate loop with no other declarations, only the signed genvars can
//! change the meaning of the subscripts. Bind and validate the first copy
//! normally before specializing the same syntax in later iterations.
use super::*;
use celox_sv_syntax::{DimensionKind, ExprId, ExprKind};

pub(super) fn assignment(
    item: &generate::Item,
    tree: &AnalysisContext<'_>,
    session: &Session,
    dimensions: &PackedDimensions,
) -> Option<CombProcess> {
    #[cfg(test)]
    if DISABLED.get() {
        return None;
    }
    let native = tree.declarations();
    let celox_sv_syntax::BodyItemKind::Assign(id) = native.body_item(item.id).kind else {
        return None;
    };
    let assign = native.assign_statement(id);
    let [pair] = assign.assignments.as_slice() else {
        return None;
    };
    if assign.delay.is_some() || assign.strength.is_some() {
        return None;
    }
    let scope = Binding {
        tree,
        dimensions,
        item,
    };
    let lhs = scope.selection(pair.left, false)?;
    let read = scope.selection(pair.right, true)?;
    let rhs = expr_from_lvalue(tree, &session.types, &read, dimensions);
    Some(CombProcess::new(
        CombProcessKind::ContinuousAssign,
        None,
        vec![Assignment::new(lhs, rhs)],
    ))
}

struct Binding<'s, 'a> {
    tree: &'s AnalysisContext<'a>,
    dimensions: &'s PackedDimensions,
    item: &'s generate::Item,
}

impl Binding<'_, '_> {
    // Keep only known, nonnegative signed ints. This makes every operand
    // and intermediate 32 bits without any context-dependent conversions.
    // Leave general expression typing and overflow to the expression binder.
    fn integer(&self, id: ExprId, depth: u8) -> Option<i32> {
        if depth == 8 {
            return None;
        }
        let inner = |i| self.integer(i, depth + 1);
        let d = self.dimensions;
        match &self.tree.declarations().expression(id).kind {
            ExprKind::Group(i) => inner(*i),
            ExprKind::Literal(t) => selects::fixed_int_text(t),
            ExprKind::Name(n) => {
                let name = &n.spelling;
                if d.generate_shadowed.as_ref()?.contains(name) {
                    let Expr::Literal(t) = self.item.literals.get(name)? else {
                        return None;
                    };
                    return selects::fixed_int_text(t);
                }
                let value = *d.const_env.get(name)?;
                if d.array_parameter_values.contains_key(name)
                    || d.const_env.get(&parameter_marker(name)) != Some(&value)
                {
                    return None;
                }
                let ty = parameter_type_from_const_env(&d.const_env, name)?;
                if ty.width != 32 || !ty.signed {
                    return None;
                }
                i32::try_from(value).ok().filter(|i| *i >= 0)
            }
            ExprKind::Binary {
                left,
                operator,
                right,
            } => {
                let op = match operator.as_str() {
                    "+" => i32::checked_add,
                    "-" => i32::checked_sub,
                    "*" => i32::checked_mul,
                    _ => return None,
                };
                op(inner(*left)?, inner(*right)?).filter(|i| *i >= 0)
            }
            _ => None,
        }
    }

    // Preserve the spelling of literal indices and implicit localparams.
    // Other constant expressions fold to binary in the expression binder.
    fn index(&self, id: ExprId) -> Option<ConstExpr> {
        let text = match &self.tree.declarations().expression(id).kind {
            ExprKind::Name(name)
                if self
                    .dimensions
                    .generate_shadowed
                    .as_ref()?
                    .contains(&name.spelling) =>
            {
                let Expr::Literal(t) = self.item.literals.get(&name.spelling)? else {
                    return None;
                };
                selects::fixed_int_text(t)?;
                t.clone()
            }
            ExprKind::Literal(t) if selects::fixed_int_text(t).is_some() => t.clone(),
            _ => format!("32'sb{:032b}", self.integer(id, 0)?),
        };
        Some(ConstExpr::Literal(text))
    }

    fn selection(&self, mut expr: ExprId, read: bool) -> Option<LValue> {
        let n = self.tree.declarations();
        let d = self.dimensions;
        let mut indices = Vec::new();
        let mut range = None;
        while let ExprKind::Select {
            expression,
            dimension,
        } = &n.expression(expr).kind
        {
            match &dimension.kind {
                DimensionKind::Index(i) => indices.push(self.index(*i)?),
                DimensionKind::Indexed {
                    base,
                    operator,
                    width,
                } if indices.is_empty() && range.is_none() => {
                    range = Some((
                        self.index(*base)?,
                        operator == "+:",
                        i128::from(self.integer(*width, 0)?),
                    ))
                }
                _ => return None,
            }
            expr = *expression;
        }
        let ExprKind::Name(name) = &n.expression(expr).kind else {
            return None;
        };
        let name = &name.spelling;
        let v = d.get(name)?;
        if v.packed.is_empty()
            || v.packed.len() + v.unpacked.len() != indices.len() + usize::from(range.is_some())
            || v.real
            || v.is_2state
            || v.chandle
            || v.string
            || !v.members.is_empty()
            || v.container().is_some()
            || v.structure_declaration().is_some()
            || d.const_env.contains_key(name)
            || d.parameter_values.contains_key(name)
            || d.array_parameter_values.contains_key(name)
        {
            return None;
        }
        indices.reverse();
        // The same range checks, directions and strides apply in each
        // iteration. Preserve the read/write distinction for clipped reads.
        let selected = if let Some((base, plus, width)) = range {
            let (msb, lsb) = selects::indexed_select_bounds_values(
                self.tree,
                base,
                plus,
                width,
                (Some(name), indices.len()),
                d,
            )
            .ok()?;
            selects::lvalue_from_range(self.tree, name.clone(), indices, msb, lsb, read, d).ok()?
        } else {
            selects::lvalue_from_indices(self.tree, name.clone(), indices, d).ok()?
        };
        // Symbolic bounds and invalid-element guards still require
        // substitution in the complete assignment.
        matches!(
            selected,
            LValue::Select {
                msb: ConstExpr::Literal(_),
                lsb: ConstExpr::Literal(_),
                window: None,
                array_slice_width: None,
                ..
            }
        )
        .then_some(selected)
    }
}

#[cfg(test)]
thread_local! {
    static DISABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn compare(text: &str) -> usize {
        let analyze = || crate::analyze_source(text, Path::new("generated_copy.sv")).unwrap();
        REUSED.set(0);
        let shared = analyze();
        let hits = REUSED.get();
        DISABLED.set(true);
        let regular = analyze();
        DISABLED.set(false);
        assert_eq!(shared, regular);
        hits
    }

    #[test]
    fn generated_copy_matches_each_ordinary_bit_and_part_select() {
        let hits = compare(
            "module Top(input wire [0:7] data [3:0], input wire [31:0] word,
                  output wire [3:0] bits [0:7], output wire [0:7] parts [3:0]);
            for (genvar i=0; i<4; i++) begin : rows
                for (genvar j=0; j<8; j++) begin : cols
                    assign bits[j][i] = data[i][j];
                end
                for (genvar k=0; k<4; k++) begin : slices
                    assign parts[i][k*2 +: 2] = word[(4*i+k)*2+1 -: 2];
                end
            end
         endmodule",
        );
        assert!(hits >= 46, "{hits} copies");
    }

    #[test]
    fn generated_copy_keeps_scoped_widths_and_symbolic_indices() {
        assert_eq!(
            compare(
                "module Top(input wire [7:0] a, input wire [2:0] pos,
                         output wire [7:0] b,c);
            for (genvar i=0; i<8; ++i) begin : local_width
                localparam int M = 7-i;
                assign b[i] = a[M];
            end
            for (genvar i=0; i<8; ++i) begin : dynamic_index
                assign c[i] = a[i+pos];
            end
         endmodule"
            ),
            0
        );
    }
}
