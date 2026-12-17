//! Repeated assignments of selected integral signals. In a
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
    let rhs = scope.value(pair, session)?;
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

    // For a comparison or a mux each operand selects one bit or one
    // array element. Changing an index cannot change the operand types.
    // Keep indexed part selects (whose width may depend on a genvar)
    // confined to plain copies.
    fn value(&self, pair: &celox_sv_syntax::AssignmentSyntax, session: &Session) -> Option<Expr> {
        let native = self.tree.declarations();
        let id = expression_binding::ungroup(pair.right, native);
        let read = |id| {
            let selected = self.selection(id, true)?;
            Some(expr_from_lvalue(
                self.tree,
                &session.types,
                &selected,
                self.dimensions,
            ))
        };
        if matches!(native.expression(id).kind, ExprKind::Select { .. }) {
            return read(id);
        }
        let indexed = |id| {
            let id = expression_binding::ungroup(id, native);
            let ExprKind::Select { dimension, .. } = &native.expression(id).kind else {
                return None;
            };
            matches!(dimension.kind, DimensionKind::Index(_)).then_some(id)
        };
        indexed(pair.left)?;
        let operand = |id| read(indexed(id)?).map(Box::new);
        Some(match &native.expression(id).kind {
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => Expr::Mux {
                condition: operand(*condition)?,
                then_expr: operand(*then_expression)?,
                else_expr: operand(*else_expression)?,
            },
            ExprKind::Binary {
                left,
                operator,
                right,
            } if matches!(operator.as_str(), "<" | ">" | "<=" | ">=" | "==" | "!=") => {
                Expr::Binary {
                    left: operand(*left)?,
                    op: constants::binary_op_from_text(operator)?,
                    right: operand(*right)?,
                }
            }
            ExprKind::Literal(t) if typecheck::parse_small_bits(t).is_some() => {
                Expr::Literal(t.clone())
            }
            _ => return None,
        })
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
        let element =
            !v.unpacked.is_empty() && indices.len() == v.unpacked.len() && range.is_none();
        let packed = !v.packed.is_empty()
            && v.packed.len() + v.unpacked.len() == indices.len() + usize::from(range.is_some());
        if !(element || packed)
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

pub(super) enum Template {
    General,
    Bits { copy: Box<BitCopy>, first: usize },
}

// A bit copy through a fixed set of unpacked and packed dimensions.
// Each coordinate is an implicit localparam of an enclosing loop.
pub(super) struct BitCopy {
    target: Bit,
    source: Bit,
}

struct Bit {
    name: String,
    axes: Vec<(String, selects::FixedAxis)>,
    signed: bool,
}

impl Bit {
    fn bind(tree: &AnalysisContext<'_>, d: &PackedDimensions, mut id: ExprId) -> Option<Self> {
        let native = tree.declarations();
        let mut indices = Vec::new();
        while let ExprKind::Select {
            expression,
            dimension,
        } = &native.expression(id).kind
        {
            let DimensionKind::Index(i) = dimension.kind else {
                return None;
            };
            let ExprKind::Name(n) = &native.expression(i).kind else {
                return None;
            };
            if !d.generate_shadowed.as_ref()?.contains(&n.spelling) {
                return None;
            }
            indices.push(n.spelling.clone());
            id = *expression;
        }
        let ExprKind::Name(n) = &native.expression(id).kind else {
            return None;
        };
        let name = &n.spelling;
        let v = d.get(name)?;
        if v.unpacked.is_empty()
            || v.packed.is_empty()
            || v.dpi_open.is_some()
            || v.packed.len() + v.unpacked.len() != indices.len()
        {
            return None;
        }
        let axes = indices
            .into_iter()
            .rev()
            .zip(selects::fixed_axes(tree, d, v))
            .map(|(index, axis)| Some((index, axis?)))
            .collect::<Option<Vec<_>>>()?;
        // Check the entire shape, not only this iteration's offset.
        axes.iter()
            .try_fold(1i32, |product, (_, axis)| product.checked_mul(axis.width))?;
        Some(Self {
            name: name.clone(),
            axes,
            signed: v.signed_element_depth == Some(v.packed.len()),
        })
    }
    fn offset(&self, item: &generate::Item) -> Option<String> {
        let mut start = 0;
        for (name, axis) in &self.axes {
            let index = i32::try_from(*item.env.get(name)?).ok()?;
            start = axis.position(start, index)?;
        }
        Some(start.to_string())
    }
}

impl BitCopy {
    // The caller has verified the ordinary fixed copy, including the
    // signal types, against the fully bound first iteration. Declaration
    // bounds containing a genvar cannot yield a fixed axis. Only the
    // coordinates change between instances of this item, and every
    // coordinate must pass its bounds check again before use.
    pub(super) fn bind(
        item: &generate::Item,
        tree: &AnalysisContext<'_>,
        d: &PackedDimensions,
        first: &CombProcess,
    ) -> Option<Self> {
        let n = tree.declarations();
        let celox_sv_syntax::BodyItemKind::Assign(a) = n.body_item(item.id).kind else {
            return None;
        };
        let [p] = n.assign_statement(a).assignments.as_slice() else {
            return None;
        };
        let copy = Self {
            target: Bit::bind(tree, d, p.left)?,
            source: Bit::bind(tree, d, p.right)?,
        };
        (copy.instantiate(item)? == *first).then_some(copy)
    }
    pub(super) fn instantiate(&self, item: &generate::Item) -> Option<CombProcess> {
        let lhs = self.target.offset(item)?;
        let rhs = self.source.offset(item)?;
        let lhs = LValue::Select {
            name: self.target.name.clone(),
            msb: ConstExpr::Literal(lhs.clone()),
            lsb: ConstExpr::Literal(lhs),
            signed: self.target.signed,
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
            is_2state: false,
        };
        let rhs = Expr::Select {
            expr: Box::new(Expr::Ident(self.source.name.clone())),
            msb: ConstExpr::Literal(rhs.clone()),
            lsb: ConstExpr::Literal(rhs),
            signed: self.source.signed,
        };
        Some(CombProcess::new(
            CombProcessKind::ContinuousAssign,
            None,
            vec![Assignment::new(lhs, rhs)],
        ))
    }
}

#[cfg(test)]
thread_local! {
    static DISABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static BIT_COPIES:std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    fn repeated_bit_copies_recheck_each_index_and_preserve_signedness() {
        BIT_COPIES.set(0);
        compare(
            "module Top(input wire signed [3:1] data [1:2], output wire [1:2] q [3:1]);
              for (genvar i=1; i<=2; i++) begin : rows
                  for (genvar j=3; j>=1; j--) begin : columns
                      assign q[j][i] = data[i][j];
                  end
              end
            endmodule",
        );
        assert_eq!(BIT_COPIES.get(), 5);
        BIT_COPIES.set(0);
        compare(
            "module Top(input wire [1:0] data [1:0], output wire [1:0] q [0:2]);
              for (genvar i=0; i<3; i++) begin : rows
                  for (genvar j=0; j<2; j++) begin : columns
                      assign q[i][j] = data[i][j];
                  end
              end
            endmodule",
        );
        assert_eq!(BIT_COPIES.get(), 3);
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
    fn generated_element_comparisons_and_muxes_match_each_binding() {
        let hits = compare(
            "module Top(input wire signed [4:0] data [0:7],
                         output wire signed [4:0] winner [3:0],
                         output wire tied [0:3]);
                wire smaller [0:3];
                for (genvar i=0; i<4; ++i) begin : pairs
                    assign smaller[i] = (data[2*i] < data[(2*i)+1]);
                    assign winner[i] = smaller[i] ? data[2*i+1] : data[2*i];
                    assign tied[i] = 1'b0;
                end
             endmodule",
        );
        assert_eq!(hits, 9);
    }

    #[test]
    fn generated_element_operands_recheck_every_subscript() {
        let hits = compare(
            "module Top(input wire [2:0] a [2:0], input wire [2:0] b [0:3],
                         input wire [1:0] pos,
                         output wire [3:0] less, output wire [2:0] x [3:0]);
                for (genvar i=0; i<4; ++i) begin : rows
                    assign less[i] = a[i] <= b[i];
                    assign x[i] = less[i] ? a[pos] : b[i];
                end
             endmodule",
        );
        // Only the comparisons at i=1 and i=2 are fixed in-range repeats.
        assert_eq!(hits, 2);
    }

    #[test]
    fn generated_comparison_keeps_context_of_each_indexed_target() {
        assert_eq!(
            compare(
                "module Top(input wire [3:0] a, b, output wire [15:0] q);
                    for (genvar i=0; i<4; ++i) begin : variable_width
                        assign q[i*4 +: i+1] = a[i] == b[i];
                    end
                 endmodule"
            ),
            0
        );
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
