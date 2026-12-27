//! A fixed array in a class property is held in a heap sequence.
//! A whole structure or slice instead contains the elements' bits.
//! Use the same mapping for assignments and subroutine copy-in/copy-out.
use super::{Callee, ConstExpr, ContainerLayout, ContainerOp, Expr, ObjectOp, Record};

#[derive(Clone, Copy, PartialEq)]
pub struct RecordArray<'a> {
    pub(crate) count: usize,
    pub(crate) layout: &'a ContainerLayout,
    pub(crate) record: Option<&'a Record>,
}

fn call(op: ObjectOp, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Object(Box::new(op)),
        args: args.into_iter().map(Some).collect(),
        arg_order: Vec::new(),
    }
}

impl<'a> RecordArray<'a> {
    fn inner(self) -> Option<Self> {
        let inner = self.layout.fixed_elements.as_ref()?;
        Some(Self {
            count: inner.count as usize,
            layout: &inner.layout,
            ..self
        })
    }

    fn element_width(self) -> usize {
        if let Some(inner) = self.inner() {
            inner.width()
        } else {
            self.record
                .map_or(self.layout.width as usize, Record::width)
        }
    }

    pub(crate) fn checked_width(self) -> Option<usize> {
        let width = match self.inner() {
            Some(inner) => inner.checked_width()?,
            None => self.element_width(),
        };
        self.count.checked_mul(width)
    }

    pub fn width(self) -> usize {
        self.checked_width().expect("validated fixed array width")
    }

    pub fn four_state(self) -> bool {
        if let Some(inner) = self.inner() {
            inner.four_state()
        } else {
            self.record.map_or(!self.layout.two_state, |r| {
                r.fields.iter().any(|f| f.four_state)
            })
        }
    }

    fn sequence(self, op: ContainerOp, args: Vec<Expr>) -> Expr {
        call(
            ObjectOp::Container {
                op,
                layout: self.layout.clone(),
            },
            args,
        )
    }

    /// The first declared index is at the low end of a flat array.
    pub fn read(self, storage: &Expr) -> Expr {
        Expr::Concat(
            (0..self.count)
                .rev()
                .map(|index| {
                    let value = self.sequence(
                        ContainerOp::Get,
                        vec![storage.clone(), Expr::Literal(index.to_string())],
                    );
                    if let Some(inner) = self.inner() {
                        inner.read(&value)
                    } else if let Some(record) = self.record {
                        call(ObjectOp::Unbox(record.clone()), vec![value])
                    } else {
                        value
                    }
                })
                .collect(),
        )
    }

    /// A selector may itself read a member of a referenced array.
    /// ConstExpr has no concatenation, so join the integral elements
    /// at their declared widths in the same order as `read`.
    pub fn index_value(self, storage: &Expr) -> ConstExpr {
        use super::BinaryOp;
        // Keep the expression depth logarithmic even for wide rows.
        fn join(parts: &[Expr], width: usize) -> ConstExpr {
            if let [only] = parts {
                return match only {
                    Expr::Concat(children) => join(children, width),
                    _ => only.to_const().expect("captured record element"),
                };
            }
            let (high, low) = parts.split_at(parts.len() / 2);
            let shift = (width / parts.len()) * low.len();
            let extend = |part| {
                Box::new(ConstExpr::Resize {
                    expr: Box::new(part),
                    width,
                    signed: false,
                })
            };
            ConstExpr::Binary {
                left: Box::new(ConstExpr::Binary {
                    left: extend(join(high, width - shift)),
                    op: BinaryOp::Shl,
                    right: Box::new(ConstExpr::Literal(shift.to_string())),
                }),
                op: BinaryOp::BitOr,
                right: extend(join(low, shift)),
            }
        }
        let Expr::Concat(parts) = self.read(storage) else {
            unreachable!("fixed array expansion")
        };
        join(&parts, self.width())
    }

    /// Construct independent array storage from a slice of the whole
    /// structure. The caller has already evaluated the value once.
    pub fn store(self, value: &Expr, lsb: usize) -> Expr {
        let width = self.element_width();
        let elements = (0..self.count)
            .map(|index| {
                let low = lsb + index * width;
                if let Some(inner) = self.inner() {
                    return inner.store(value, low);
                }
                let bits = Expr::Select {
                    expr: Box::new(value.clone()),
                    msb: ConstExpr::Literal((low + width - 1).to_string()),
                    lsb: ConstExpr::Literal(low.to_string()),
                    signed: false,
                };
                if let Some(record) = self.record {
                    call(ObjectOp::Box(record.clone()), vec![bits])
                } else {
                    bits
                }
            })
            .collect();
        self.sequence(ContainerOp::Literal, elements)
    }

    /// A separate array argument carries a length check. The same array
    /// inside a structure argument is already part of the flat value.
    pub fn from_argument(expr: &'a Expr) -> Option<(&'a Expr, Self)> {
        Self::from_fixed(expr).or_else(|| Self::from_read(expr))
    }

    /// The wrapper used when assigning a container to a flat array
    /// checks its length and evaluates its source once. For copy-out the
    /// expansion must read that same source in declaration order.
    pub fn from_fixed(expr: &'a Expr) -> Option<(&'a Expr, Self)> {
        let Expr::Call {
            callee: Callee::Object(op),
            args,
            arg_order,
        } = expr
        else {
            return None;
        };
        let ObjectOp::Container {
            op: ContainerOp::Fixed { count },
            layout,
        } = op.as_ref()
        else {
            return None;
        };
        let [Some(load), Some(bits)] = args.as_slice() else {
            return None;
        };
        let (storage, array) = Self::from_read(bits)?;
        (arg_order.is_empty()
            && storage == load
            && layout == array.layout
            && *count as usize == array.count)
            .then_some((load, array))
    }

    /// Recover the storage read for a structure actual. Only accept the
    /// full declaration-order expansion, including the same receiver at
    /// every index. Other concatenations may have separate side effects.
    pub fn from_read(expr: &'a Expr) -> Option<(&'a Expr, Self)> {
        let Expr::Concat(parts) = expr else {
            return None;
        };
        let mut result = None;
        for (index, part) in parts.iter().rev().enumerate() {
            // Walk the actual expression without expanding a second copy
            // of the array or allocating from unverified layout counts.
            let (element, record, inner) = match part {
                Expr::Concat(_) => {
                    let (parent, nested) = Self::from_read(part)?;
                    (parent, nested.record, Some(nested))
                }
                Expr::Call {
                    callee: Callee::Object(op),
                    args,
                    arg_order,
                } if let ObjectOp::Unbox(record) = op.as_ref() => {
                    let [Some(element)] = args.as_slice() else {
                        return None;
                    };
                    if !arg_order.is_empty() {
                        return None;
                    }
                    (element, Some(record), None)
                }
                _ => match Self::from_fixed(part) {
                    Some((parent, nested)) => (parent, nested.record, Some(nested)),
                    None => (part, None, None),
                },
            };
            let Expr::Call {
                callee: Callee::Object(op),
                args,
                arg_order,
            } = element
            else {
                return None;
            };
            let ObjectOp::Container {
                op: ContainerOp::Get,
                layout,
            } = op.as_ref()
            else {
                return None;
            };
            let [Some(storage), Some(Expr::Literal(position))] = args.as_slice() else {
                return None;
            };
            let array = Self {
                count: parts.len(),
                layout,
                record,
            };
            if !arg_order.is_empty() || position != &index.to_string() || array.inner() != inner {
                return None;
            }
            if *result.get_or_insert((storage, array)) != (storage, array) {
                return None;
            }
        }
        result
    }
}
