//! Bind the implicit iterator and the optional selectors of an array method.
use super::*;
use celox_frontend_core::direct::{ArrayCall, ArrayKey, ArrayMethod, ArraySource, Selection};
use ff::containers::parameter;
use sv::ir::{ContainerKind, ContainerOp, LocatorKey, LocatorMethod, LocatorSource, ObjectOp};

impl Context<'_> {
    // The selector may call a function. Only the selected dimension
    // evaluates its query (including any side effects of its receiver).
    pub(super) fn array_dimension(&mut self, args: &[Option<SourceExpr>]) -> Option<Expr> {
        let (selector, dimensions) = args.split_first()?;
        let selector = self.expr(selector.as_ref()?, None)?;
        let width = selector.width.max(32);
        let signed = selector.signed;
        let mut values = Vec::with_capacity(2 * dimensions.len() + 2);
        values.push(resize(selector, width, signed));
        for (index, query) in dimensions.iter().enumerate() {
            values.push(Expr {
                width,
                signed,
                op: Op::Const((index + 1).into(), BigUint::default()),
            });
            // A hole requires a runtime diagnostic if selected.
            values.push(match query {
                Some(query) => self.expr(query, Some(32))?,
                None => Expr {
                    width: 32,
                    signed: true,
                    op: Op::Error(if index == 0 {
                        "an associative dimension requires an integral index for an array query"
                    } else {
                        "an inner variable-sized dimension cannot be queried"
                    }),
                },
            });
        }
        values.push(self.expr(&SourceExpr::Literal("32'sbx".into()), Some(32))?);
        Some(Expr {
            width: 32,
            signed: true,
            op: Op::Lookup(values),
        })
    }

    pub(super) fn array_call(
        &mut self,
        object: &ObjectOp,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        let [
            Some(array),
            Some(with),
            Some(SourceExpr::Ident(item)),
            Some(SourceExpr::Ident(a)),
            Some(SourceExpr::Ident(b)),
            tail @ ..,
        ] = args
        else {
            return None;
        };
        let (width, signed) = object.result_type();
        let (source, method, projection, position, index, selectors) = match object {
            ObjectOp::ProjectedReduction { source, op, .. } => {
                let [Some(SourceExpr::Ident(acc)), selectors @ ..] = tail else {
                    return None;
                };
                let (operator, projection) = match self.variables.get(self.names.get(acc)?)?.float {
                    Some(precision) => (
                        BinaryOp::Float {
                            op: floating::binary(op.reduction()?)?.0,
                            precision,
                        },
                        self.real_operand(with, precision)?,
                    ),
                    None => (
                        binary_op_from_sv(op.reduction()?, signed)?,
                        self.expr(with, Some(width))?,
                    ),
                };
                let method = ArrayMethod::Reduce {
                    op: operator,
                    empty_zero: matches!(
                        op,
                        ContainerOp::LegacyReduceProduct | ContainerOp::LegacyReduceAnd
                    ),
                };
                (source, method, projection, a, b, selectors)
            }
            ObjectOp::Locator(locator) => {
                let method = locator.method;
                let (key, projection) = match locator.key {
                    None => (None, self.logical(with)?),
                    Some(LocatorKey::Integral { width, signed }) => (
                        Some(ArrayKey::Integral),
                        Expr {
                            signed,
                            ..self.expr(with, Some(width as usize))?
                        },
                    ),
                    Some(LocatorKey::String) => (Some(ArrayKey::String), self.string_value(with)?),
                    Some(LocatorKey::Real) => (
                        Some(ArrayKey::Real),
                        // Locator keys are already encoded by $realtobits.
                        self.expr(with, None)?,
                    ),
                };
                let selection = match method {
                    LocatorMethod::Min | LocatorMethod::Max => Selection::Extremum {
                        key: key?,
                        minimum: method == LocatorMethod::Min,
                    },
                    LocatorMethod::Unique | LocatorMethod::UniqueIndex => Selection::Unique(key?),
                    _ => Selection::Find {
                        first: method.first() || method.last(),
                        backward: method.last(),
                    },
                };
                let name = if method.returns_index() { a } else { item };
                let result = if let Some(record) = &locator.box_result {
                    self.object(
                        &ObjectOp::Box(record.clone()),
                        &[Some(SourceExpr::Ident(name.clone()))],
                    )?
                } else {
                    let slot = self.lookup(name)?;
                    let var = self.variables.get(&SourceVarId(slot as u32))?;
                    if var.width > 64 || var.width != locator.result.width as usize {
                        return None;
                    }
                    Expr {
                        width: var.width,
                        signed: var.signed,
                        op: Op::Read(slot),
                    }
                };
                let method = ArrayMethod::Locate {
                    selection,
                    queue: parameter(&locator.result, self.four_state),
                    result,
                };
                (&locator.source, method, projection, b, a, tail)
            }
            _ => return None,
        };
        let (source, array) = match source {
            LocatorSource::Fixed { left, right } => (
                ArraySource::Fixed {
                    left: *left,
                    right: *right,
                },
                self.assignment(item, array, Driver::Comb)?.1,
            ),
            LocatorSource::Container(layout) => {
                if layout.width > 64 || layout.fixed_elements.is_some() {
                    return None;
                }
                let encoded_key = match layout.kind {
                    ContainerKind::Associative {
                        key_width: Some(w @ 65..),
                        signed,
                        ..
                    } => Some((w as usize, signed, false)),
                    kind if kind.wildcard_index() => Some((
                        self.variables.get(self.names.get(index)?)?.width,
                        false,
                        true,
                    )),
                    _ => None,
                };
                (
                    ArraySource::Container {
                        encoded_key,
                        layout: parameter(layout, self.four_state),
                        associative: matches!(layout.kind, ContainerKind::Associative { .. }),
                    },
                    self.expr(array, Some(32))?,
                )
            }
        };
        let mut captures = Vec::new();
        for pair in selectors.chunks(2) {
            let [Some(SourceExpr::Ident(name)), Some(rhs)] = pair else {
                return None;
            };
            captures.push(self.assignment(name, rhs, Driver::Comb)?);
        }
        let call = ArrayCall {
            source,
            method,
            array,
            projection,
            captures,
            item: self.lookup(item)?,
            position: self.lookup(position)?,
            index: self.lookup(index)?,
        };
        Some(Expr {
            width,
            signed,
            op: Op::Array(Box::new(call)),
        })
    }
}
