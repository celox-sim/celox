//! Compare the active values of unpacked tagged unions. The padding around
//! an inline member and the handle used to store a dynamic array are not
//! part of the member's value.
use super::*;
use celox_sv_syntax::{Declarations, ExprId, ExprKind};

pub(in crate::ast) fn comparison_type(
    operand: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Type>> {
    if unpacked_structs::native_union(operand, native, tree, session, dims)?.is_none() {
        return Ok(None);
    }
    let mut id = expression_binding::ungroup(operand, native);
    while let ExprKind::Conditional {
        then_expression, ..
    } = native.expression(id).kind
    {
        id = expression_binding::ungroup(then_expression, native);
    }
    let ty = if let ExprKind::Call { expression, .. } = native.expression(id).kind {
        expression_binding::callable_name(tree, expression, native)
            .and_then(|name| dims.functions.get(&name))
            .and_then(|function| function.return_type.clone())
    } else {
        bound_patterns::native_value_type(id, tree, session, dims)?
    };
    Ok(ty.filter(|ty| ty.tagged_identity().is_some()))
}

fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

fn slice(value: &Expr, offset: usize, width: usize) -> Expr {
    Expr::Select {
        expr: Box::new(value.clone()),
        msb: ConstExpr::Literal((offset + width - 1).to_string()),
        lsb: ConstExpr::Literal(offset.to_string()),
        signed: false,
    }
}

struct Equality<'a> {
    left: &'a Expr,
    right: &'a Expr,
    functions: &'a const_functions::ConstantFunctions,
    env: &'a ConstEnv,
    op: BinaryOp,
}

impl Equality<'_> {
    // Keep the expression shallow for large fixed arrays. The leaf type
    // determines how to compare an element, including signed zeros and NaNs.
    fn elements(
        &self,
        element: &Type,
        offset: usize,
        width: usize,
        stride: usize,
    ) -> Converted<Expr> {
        if width == stride {
            return self.payload(element, offset, width);
        }
        let split = (width / stride / 2) * stride;
        Ok(binary(
            self.elements(element, offset, split, stride)?,
            BinaryOp::LogicAnd,
            self.elements(element, offset + split, width - split, stride)?,
        ))
    }

    fn payload(&self, ty: &Type, offset: usize, width: usize) -> Converted<Expr> {
        let (left, right) = (
            slice(self.left, offset, width),
            slice(self.right, offset, width),
        );
        if let Some(container) = ty.container() {
            let op = if self.op == BinaryOp::EqCase {
                ContainerOp::CaseEqual
            } else {
                ContainerOp::Equal
            };
            let mut args = vec![left, right];
            if let Some(records) = containers::element_records(container, op)? {
                args.push(Expr::Literal(format!("64'd{records}")));
            }
            return Ok(containers::call(op, container.layout.clone(), args));
        }
        if !ty.unpacked_ranges().is_empty() {
            let stride = match ty.kind() {
                TypeKind::Real => 64,
                TypeKind::Shortreal => 32,
                _ if let Some(storage) = ty.unpacked_struct()
                    && expression_binding::holds_tagged(ty) =>
                {
                    storage.width()
                }
                _ => return Ok(binary(left, self.op, right)),
            };
            if width == 0 || stride == 0 || !width.is_multiple_of(stride) {
                return Err(unsupported("tagged comparison array width"));
            }
            let mut element = ty.clone();
            element.unpacked_ranges_mut().clear();
            return self.elements(&element, offset, width, stride);
        }
        if matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal) {
            let real = |bits| unpacked_structs::real_from_bits(Some(ty.kind()), bits);
            return Ok(binary(real(left), BinaryOp::Eq, real(right)));
        }
        if let Some(storage) = ty.unpacked_struct() {
            let mut end = offset + width;
            if !storage.variants.is_empty() {
                let tag_width = storage.members()[0].width;
                end -= tag_width;
                let mut alternatives = Vec::new();
                for name in &storage.variants {
                    let value = match storage.member(name) {
                        Some(field) => {
                            end -= field.width;
                            self.payload(&field.r#type, end, field.width)?
                        }
                        None => Expr::Literal("1'b1".into()),
                    };
                    alternatives.push(value);
                }
                return Ok(self.tagged(offset + width - tag_width, tag_width, alternatives));
            }
            let mut equal = Expr::Literal("1'b1".into());
            for field in storage.members() {
                end -= field.width;
                equal = binary(
                    equal,
                    BinaryOp::LogicAnd,
                    self.payload(&field.r#type, end, field.width)?,
                );
            }
            return Ok(equal);
        }
        if let Some((_, tag_width, payload_width)) =
            ty.members.first().and_then(PackedMember::tag_info)
        {
            let mut alternatives = Vec::new();
            for member in &ty.members {
                alternatives.push(if member.is_void {
                    Expr::Literal("1'b1".into())
                } else {
                    let width = expr_type_from_type(self.functions, &member.r#type, self.env)
                        .ok_or_else(|| unsupported("tagged comparison member width"))?
                        .width;
                    self.payload(&member.r#type, offset + member.offset, width)?
                });
            }
            return Ok(self.tagged(offset + payload_width, tag_width, alternatives));
        }
        Ok(binary(left, self.op, right))
    }

    fn tagged(&self, offset: usize, width: usize, values: Vec<Expr>) -> Expr {
        if width == 0 {
            return values
                .into_iter()
                .next()
                .expect("one untagged discriminator value");
        }
        let left = slice(self.left, offset, width);
        let right = slice(self.right, offset, width);
        let mut selected = Expr::Literal("1'b1".into());
        for (index, value) in values.into_iter().enumerate().rev() {
            selected = Expr::Mux {
                condition: Box::new(binary(
                    left.clone(),
                    BinaryOp::EqCase,
                    Expr::Literal(format!("{width}'d{index}")),
                )),
                then_expr: Box::new(value),
                else_expr: Box::new(selected),
            };
        }
        binary(binary(left, self.op, right), BinaryOp::LogicAnd, selected)
    }
}

pub(in crate::ast) fn comparison(
    ty: &Type,
    operator: &str,
    left: Expr,
    right: Expr,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let width = expr_type_from_type(&tree.functions, ty, &dims.const_env)
        .ok_or_else(|| unsupported("tagged comparison width"))?
        .width;
    let predicate = |left, right| {
        Equality {
            left,
            right,
            functions: &tree.functions,
            env: &dims.const_env,
            op: if matches!(operator, "===" | "!==") {
                BinaryOp::EqCase
            } else {
                BinaryOp::Eq
            },
        }
        .payload(ty, 0, width)
    };
    let equal = if inlining::effectful(&left) || inlining::effectful(&right) {
        let [a, b] = crate::ir::TAGGED_OPERANDS.map(|name| Expr::Ident(name.into()));
        classes::object_call(
            ObjectOp::TaggedEquality { width },
            vec![left, right, predicate(&a, &b)?],
        )
    } else {
        predicate(&left, &right)?
    };
    Ok(if matches!(operator, "!=" | "!==") {
        Expr::Unary {
            op: UnaryOp::LogicNot,
            expr: Box::new(equal),
        }
    } else {
        equal
    })
}
