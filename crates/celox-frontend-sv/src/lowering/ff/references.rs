//! Reference formals bound to class properties and array elements (IEEE
//! 1800-2023 13.5.2).
//!
//! A call evaluates the object handle of an actual `h.p`, or the index of an
//! actual `a[i]`, once; the inlined body then reads and writes that property
//! of that object, or that element, wherever it names the formal.

use super::*;
use sv::ir::{ConstExpr, Expr, LValue, ObjectOp, Stmt};

/// Freeze the element index at call entry. A bit offset in a temporary
/// loses the element stride and can look like a select inside word zero.
pub(in crate::lowering) fn element_index(
    lsb: &ConstExpr,
    width: usize,
    constants: &HashMap<String, i128>,
    types: &HashMap<String, (usize, bool)>,
) -> ConstExpr {
    if width == 1 {
        return lsb.clone();
    }
    element_index_position(lsb, width, constants, types).unwrap_or_else(|| ConstExpr::Binary {
        left: Box::new(lsb.clone()),
        op: sv::ir::BinaryOp::Div,
        right: Box::new(ConstExpr::Literal(width.to_string())),
    })
}

pub(in crate::lowering) fn frozen_element(
    name: String,
    position: String,
    formal: &SvVariable,
) -> LValue {
    let width = formal.width;
    let index = ConstExpr::Ident(position);
    let lsb = if width == 1 {
        index
    } else {
        ConstExpr::Binary {
            left: Box::new(index),
            op: sv::ir::BinaryOp::Mul,
            right: Box::new(ConstExpr::Literal(width.to_string())),
        }
    };
    let msb = ConstExpr::Binary {
        left: Box::new(lsb.clone()),
        op: sv::ir::BinaryOp::Add,
        right: Box::new(ConstExpr::Literal((width - 1).to_string())),
    };
    LValue::Select {
        name,
        msb,
        lsb,
        array_slice_width: floating::array_element_width(formal),
        array_slice_reversed: false,
        window: None,
    }
}

/// The purpose of the hidden variables holding the object of a reference
/// formal bound to a class property.
pub(super) const OBJECT_TEMP: &str = "ref_object";

/// The purpose of the hidden variables holding the box of an automatic
/// variable that a fork's children share with their parent (see
/// `Ff::share_forked`).
pub(super) const BOX_TEMP: &str = "fork_box";

/// Whether `handle` names a hidden variable that holds an object for the
/// whole of a call made with it: the object of a reference formal or the
/// box of a shared variable, which an output written through it finds as
/// the call found it.
pub(super) fn holds_object_for_calls(handle: &str) -> bool {
    handle.starts_with(OBJECT_TEMP) || handle.starts_with(BOX_TEMP)
}

/// What a reference formal stands for in the inlined body.
pub(in crate::lowering) struct Alias {
    pub formal: String,
    /// The formal's name as written, for diagnostics.
    pub source_name: String,
    pub target: Target,
}

pub(in crate::lowering) enum Target {
    /// Property `field` of the object whose handle hidden variable `handle`
    /// holds.
    Property {
        handle: String,
        field: sv::ir::ObjectField,
        array_precision: Option<celox_sir::FloatPrecision>,
        queue: Option<(Box<Expr>, Box<sv::ir::ContainerLayout>)>,
    },
    /// The caller's property holds a sequence while the formal uses a
    /// flat bit vector. The receiver in this expansion is already frozen.
    RecordArray {
        actual: Box<Expr>,
        bits: sv::ir::ObjectField,
    },
    /// A queue stored in a fixed array backed by a heap container. Its
    /// position stays fixed even if the caller replaces the whole array.
    QueueRow {
        array: Box<Expr>,
        index: String,
        layout: Box<sv::ir::ContainerLayout>,
    },
    /// An element of an unpacked array, its positions fixed at the call.
    /// The element is `width` bits of an array of `total` bits.
    Element {
        element: Box<LValue>,
        signed: bool,
        width: usize,
        total: usize,
    },
}

/// Expose the property load to the existing address capture code in
/// both execution paths. Keep its conversion for subsequent reads.
pub(in crate::lowering) fn take_array(actual: &mut Expr) -> Option<(Expr, sv::ir::ObjectField)> {
    let (load, array) = sv::ir::RecordArray::from_argument(actual)?;
    let (_, field) = super::process::property_load(load)?;
    let bits = sv::ir::ObjectField {
        width: u32::try_from(array.width()).ok()?,
        signed: false,
        four_state: array.four_state(),
        handle: None,
        ..field
    };
    let load = load.clone();
    Some((std::mem::replace(actual, load), bits))
}

impl Target {
    pub(in crate::lowering) fn property(
        handle: String,
        field: sv::ir::ObjectField,
        array_precision: Option<celox_sir::FloatPrecision>,
        array: Option<(Expr, sv::ir::ObjectField)>,
    ) -> Self {
        let Some((actual, bits)) = array else {
            return Self::Property {
                handle,
                field,
                array_precision,
                queue: None,
            };
        };
        let (load, _) = sv::ir::RecordArray::from_argument(&actual).expect("fixed array actual");
        // Replace the complete load so no other operand of the
        // expansion can be mistaken for the original receiver.
        let captured = Expr::Call {
            callee: sv::ir::Callee::Object(Box::new(ObjectOp::Load(field))),
            args: vec![Some(Expr::Ident(handle))],
            arg_order: Vec::new(),
        };
        let read = super::containers::replace_expr(&actual, load, &captured);
        Self::RecordArray {
            actual: Box::new(read),
            bits,
        }
    }
}

impl Alias {
    pub(in crate::lowering) fn load(&self) -> Expr {
        match &self.target {
            Target::Property {
                handle,
                queue: Some((queue, layout)),
                ..
            } => Expr::Call {
                callee: sv::ir::Callee::Object(Box::new(ObjectOp::Container {
                    op: sv::ir::ContainerOp::RefValue,
                    layout: (**layout).clone(),
                })),
                args: vec![Some((**queue).clone()), Some(Expr::Ident(handle.clone()))],
                arg_order: Vec::new(),
            },
            Target::Property { handle, field, .. } => Expr::Call {
                callee: sv::ir::Callee::Object(Box::new(ObjectOp::Load(*field))),
                args: vec![Some(Expr::Ident(handle.clone()))],
                arg_order: Vec::new(),
            },
            Target::RecordArray { actual, .. } => (**actual).clone(),
            Target::QueueRow {
                array,
                index,
                layout,
            } => super::locators::container(
                sv::ir::ContainerOp::Get,
                (**layout).clone(),
                vec![(**array).clone(), Expr::Ident(index.clone())],
            ),
            Target::Element {
                element, signed, ..
            } => {
                let LValue::Select {
                    name,
                    msb,
                    lsb,
                    array_slice_width,
                    ..
                } = &**element
                else {
                    unreachable!("an element is a select")
                };
                // A reference to a row still reads the whole array payload.
                // Selects within the row use the scalar storage directly.
                let base = Expr::Ident(name.clone());
                Expr::Select {
                    expr: Box::new(if array_slice_width.is_some() {
                        Expr::Concat(vec![base])
                    } else {
                        base
                    }),
                    msb: msb.clone(),
                    lsb: lsb.clone(),
                    signed: *signed,
                }
            }
        }
    }

    fn load_const(&self) -> ConstExpr {
        match &self.target {
            Target::Property {
                handle,
                queue: Some((queue, layout)),
                ..
            } => ConstExpr::Function {
                callee: sv::ir::Callee::Object(Box::new(ObjectOp::Container {
                    op: sv::ir::ContainerOp::RefValue,
                    layout: (**layout).clone(),
                })),
                args: vec![
                    queue.to_const().expect("captured queue location"),
                    ConstExpr::Ident(handle.clone()),
                ],
                site: None,
            },
            Target::Property { handle, field, .. } => ConstExpr::Function {
                callee: sv::ir::Callee::Object(Box::new(ObjectOp::Load(*field))),
                args: vec![ConstExpr::Ident(handle.clone())],
                site: None,
            },
            Target::RecordArray { actual, .. } => {
                let (load, array) =
                    sv::ir::RecordArray::from_argument(actual).expect("fixed array actual");
                array.index_value(load)
            }
            Target::QueueRow { .. } => self.load().to_const().expect("captured row position"),
            Target::Element {
                element, signed, ..
            } => {
                let LValue::Select { name, msb, lsb, .. } = &**element else {
                    unreachable!("an element is a select")
                };
                ConstExpr::SelectRange {
                    expr: Box::new(ConstExpr::Ident(name.clone())),
                    msb: Box::new(msb.clone()),
                    lsb: Box::new(lsb.clone()),
                    signed: *signed,
                }
            }
        }
    }

    /// `formal = value`.
    fn store(&self, value: Expr, nonblocking: bool) -> Stmt {
        match &self.target {
            Target::Property {
                handle,
                queue: Some((queue, layout)),
                ..
            } => Stmt::Eval(Expr::Call {
                callee: sv::ir::Callee::Object(Box::new(ObjectOp::Container {
                    op: sv::ir::ContainerOp::RefStore,
                    layout: (**layout).clone(),
                })),
                args: vec![
                    Some((**queue).clone()),
                    Some(Expr::Ident(handle.clone())),
                    Some(value),
                ],
                arg_order: Vec::new(),
            }),
            Target::Property { handle, field, .. } => Stmt::Eval(Expr::Call {
                callee: sv::ir::Callee::Object(Box::new(ObjectOp::Store(*field))),
                args: vec![Some(Expr::Ident(handle.clone())), Some(value)],
                arg_order: Vec::new(),
            }),
            Target::RecordArray { actual, .. } => {
                let record = sv::ir::RecordArray::from_argument(actual)
                    .and_then(super::PropertyRecord::from_expansion)
                    .expect("fixed array property");
                Stmt::Eval(
                    record
                        .stores(record.owner, &value)
                        .pop()
                        .expect("one property"),
                )
            }
            Target::QueueRow {
                array,
                index,
                layout,
            } => Stmt::Eval(super::locators::container(
                sv::ir::ContainerOp::Set,
                (**layout).clone(),
                vec![(**array).clone(), Expr::Ident(index.clone()), value],
            )),
            Target::Element { element, .. } => Stmt::Assign {
                lhs: (**element).clone(),
                rhs: value,
                nonblocking,
            },
        }
    }

    /// `body` with the formal replaced by what it refers to. `constant` is
    /// the value of a constant position expression; `scratch` makes a
    /// variable of a property's type, for writes to part of a property.
    pub fn rewrite(
        &self,
        body: Vec<Stmt>,
        constant: &dyn Fn(&ConstExpr) -> Option<i128>,
        scratch: &mut dyn FnMut(&sv::ir::ObjectField) -> Option<String>,
    ) -> Result<Vec<Stmt>, sv::AnalyzerError> {
        let body = self.constant_positions(body, constant)?;
        let unsupported_write = || {
            unsupported(format!(
                "write to part of ref argument `{}` bound to a class property or an element",
                self.source_name
            ))
        };
        let mut error = None;
        let mut value = None;
        let mut body = body;
        for stmt in &mut body {
            stmt.walk_mut(&mut |stmt| match stmt {
                Stmt::Wait(_) | Stmt::WaitEvent(_) | Stmt::WaitImplicit { .. }
                    if let Target::Property {
                        handle,
                        field,
                        array_precision,
                        queue: Some(_),
                    } = &self.target =>
                {
                    // Watches read the cell even after its element is removed.
                    // The queue operand is needed only for writes and forwarding.
                    let reader = Alias {
                        formal: self.formal.clone(),
                        source_name: self.source_name.clone(),
                        target: Target::Property {
                            handle: handle.clone(),
                            field: *field,
                            array_precision: *array_precision,
                            queue: None,
                        },
                    };
                    stmt.visit_mut(
                        &mut |expr| *expr = reader.expr(expr.clone()),
                        &mut |_| {},
                        &mut |_| {},
                    );
                }
                Stmt::Assign {
                    lhs: LValue::Ident(name),
                    rhs,
                    nonblocking,
                } if *name == self.formal && !matches!(self.target, Target::RecordArray { .. }) => {
                    let value = std::mem::replace(rhs, Expr::Literal(String::new()));
                    *stmt = self.store(value, *nonblocking);
                }
                // A write to part of a property, as of a class property
                // (IEEE 1800-2023 8.4): the property's value is loaded into
                // a variable of its type, the variable's part written, and
                // the variable stored back. The store is the whole write of
                // the formal this walk then rewrites.
                Stmt::Assign {
                    lhs, nonblocking, ..
                } if lhs.name() == self.formal
                    && matches!(
                        self.target,
                        Target::Property { .. } | Target::RecordArray { .. }
                    ) =>
                {
                    if *nonblocking {
                        error.get_or_insert_with(unsupported_write);
                        return;
                    }
                    match self.part_write(stmt, &mut value, scratch) {
                        Some(write) => *stmt = write,
                        None => {
                            error.get_or_insert_with(unsupported_write);
                        }
                    }
                }
                Stmt::AssignConcat {
                    parts, nonblocking, ..
                } if parts.iter().any(|part| part.name() == self.formal)
                    && matches!(
                        self.target,
                        Target::Property { .. } | Target::RecordArray { .. }
                    ) =>
                {
                    if *nonblocking {
                        error.get_or_insert_with(unsupported_write);
                        return;
                    }
                    match self.part_write(stmt, &mut value, scratch) {
                        Some(write) => *stmt = write,
                        None => {
                            error.get_or_insert_with(unsupported_write);
                        }
                    }
                }
                Stmt::Assign { lhs, .. } if lhs.name() == self.formal => {
                    let guard = match lhs {
                        LValue::Select { msb, .. } if !matches!(msb, ConstExpr::Literal(_)) => {
                            match self.inside(msb) {
                                Some(inside) => Some(inside),
                                None => {
                                    error.get_or_insert_with(unsupported_write);
                                    return;
                                }
                            }
                        }
                        _ => None,
                    };
                    match self.within(lhs) {
                        Some(within) => *lhs = within,
                        None => {
                            error.get_or_insert_with(unsupported_write);
                            return;
                        }
                    }
                    // Past the element, a write at a run-time position
                    // writes nothing.
                    if let Some(inside) = guard {
                        let write = std::mem::replace(stmt, Stmt::Break);
                        *stmt = Stmt::If {
                            condition: inside,
                            then_body: vec![write],
                            else_body: Vec::new(),
                        };
                    }
                }
                Stmt::AssignConcat { parts, .. }
                    if parts.iter().any(|part| part.name() == self.formal) =>
                {
                    for part in parts.iter_mut().filter(|part| part.name() == self.formal) {
                        match self.within(part) {
                            Some(within) => *part = within,
                            None => {
                                error.get_or_insert_with(unsupported_write);
                            }
                        }
                    }
                }
                _ => {}
            });
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(body
            .into_iter()
            .map(|stmt| {
                stmt.map(&mut |expr| self.expr(expr), &mut |lvalue| {
                    self.lvalue(lvalue)
                })
            })
            .collect())
    }

    /// Stage a property update in `value` (made by `scratch` on first
    /// use). Partial writes load the current value first. A flat record
    /// array always needs a temporary before rebuilding its sequence.
    fn part_write(
        &self,
        write: &mut Stmt,
        value: &mut Option<String>,
        scratch: &mut dyn FnMut(&sv::ir::ObjectField) -> Option<String>,
    ) -> Option<Stmt> {
        let (field, array_precision) = match &self.target {
            Target::Property {
                field,
                array_precision,
                ..
            } => (field, *array_precision),
            Target::RecordArray { bits, .. } => (bits, None),
            _ => return None,
        };
        if field.handle.is_some() || field.real {
            return None;
        }
        let value = match value {
            Some(name) => name.clone(),
            None => value.insert(scratch(field)?).clone(),
        };
        // Stage even a whole array assignment: rebuilding each element
        // from a repeated RHS could repeat a function call.
        let whole = matches!(
            write,
            Stmt::Assign {
                lhs: LValue::Ident(_),
                ..
            }
        );
        let mut write = std::mem::replace(write, Stmt::Break);
        let rename = |lvalue: &mut LValue| match lvalue {
            LValue::Ident(name) | LValue::Select { name, .. } if *name == self.formal => {
                *name = value.clone();
            }
            _ => {}
        };
        match &mut write {
            Stmt::Assign { lhs, rhs, .. } => {
                // A scalar write updates the selected payload in the raw
                // field. Whole rows already hold all their element bits.
                if let Some(precision) = array_precision
                    && matches!(
                        lhs,
                        LValue::Select {
                            array_slice_width: None,
                            ..
                        }
                    )
                {
                    use sv::ir::SystemFunction as F;
                    let encode = match precision {
                        celox_sir::FloatPrecision::F32 => F::Shortrealtobits,
                        celox_sir::FloatPrecision::F64 => F::Realtobits,
                    };
                    *rhs = super::locators::system(encode, rhs.clone());
                }
                rename(lhs);
            }
            Stmt::AssignConcat { parts, .. } => parts.iter_mut().for_each(rename),
            _ => unreachable!("a write to part of the formal"),
        }
        let mut then_body = Vec::new();
        if !whole {
            then_body.push(Stmt::Assign {
                lhs: LValue::Ident(value.clone()),
                rhs: Expr::Ident(self.formal.clone()),
                nonblocking: false,
            });
        }
        then_body.push(write);
        then_body.push(self.store(Expr::Ident(value), false));
        Some(Stmt::If {
            condition: Expr::Literal("1'b1".into()),
            then_body,
            else_body: Vec::new(),
        })
    }

    /// `body` with the constant positions of every select of an element
    /// formal as literals, and each read at a run-time position guarded: past
    /// the element it reads like a select past the array. Writes are guarded
    /// in [`Self::rewrite`].
    fn constant_positions(
        &self,
        body: Vec<Stmt>,
        constant: &dyn Fn(&ConstExpr) -> Option<i128>,
    ) -> Result<Vec<Stmt>, sv::AnalyzerError> {
        let Target::Element { width, total, .. } = &self.target else {
            return Ok(body);
        };
        let literal = |position: ConstExpr| match constant(&position) {
            Some(value) => ConstExpr::Literal(value.to_string()),
            None => position,
        };
        // The width of a select at a run-time position, which does not
        // depend on that position.
        let select_width = |msb: &ConstExpr, lsb: &ConstExpr| {
            let sample = |position: &ConstExpr| constant(&sampled(position));
            Some(sample(msb)?.abs_diff(sample(lsb)?) + 1)
        };
        let mut failed = false;
        let mut read = |base: Box<Expr>, msb: ConstExpr, lsb: ConstExpr, signed: bool| {
            let (msb, lsb) = (literal(msb), literal(lsb));
            let select = |msb, lsb| Expr::Select {
                expr: base.clone(),
                msb,
                lsb,
                signed,
            };
            if matches!(msb, ConstExpr::Literal(_)) {
                return select(msb, lsb);
            }
            // A whole row can itself be a ref actual. Guard the position
            // rather than the value so it remains a writable selection.
            // A bad row must stay past the caller's entire array when
            // place() adds the captured base (7.4.5, 13.5.2).
            if matches!(*base, Expr::Concat(_))
                && let ConstExpr::Binary {
                    left,
                    op: sv::ir::BinaryOp::Add,
                    right,
                } = &msb
                && **left == lsb
            {
                let low = ConstExpr::Mux {
                    condition: Box::new(ConstExpr::Binary {
                        left: Box::new(msb.clone()),
                        op: sv::ir::BinaryOp::Lt,
                        right: Box::new(ConstExpr::Literal(width.to_string())),
                    }),
                    then_expr: Box::new(lsb),
                    else_expr: Box::new(ConstExpr::Literal(total.to_string())),
                };
                return select(offset(&low, (**right).clone()), low);
            }
            let (Some(inside), Some(bits)) = (self.inside(&msb), select_width(&msb, &lsb)) else {
                failed = true;
                return select(msb, lsb);
            };
            let past = |offset: u128| ConstExpr::Literal((*width as u128 + offset).to_string());
            Expr::Mux {
                condition: Box::new(inside),
                then_expr: Box::new(select(msb, lsb)),
                else_expr: Box::new(select(past(bits - 1), past(0))),
            }
        };
        let body: Vec<Stmt> = body
            .into_iter()
            .map(|stmt| {
                stmt.map(
                    &mut |expr| self.select_positions(expr, &mut read),
                    &mut |lvalue| match lvalue {
                        LValue::Select {
                            name,
                            msb,
                            lsb,
                            array_slice_width,
                            array_slice_reversed,
                            window,
                        } if name == self.formal => LValue::Select {
                            name,
                            msb: literal(msb),
                            lsb: literal(lsb),
                            array_slice_width,
                            array_slice_reversed,
                            window,
                        },
                        lvalue => lvalue,
                    },
                )
            })
            .collect();
        if failed {
            return Err(unsupported(format!(
                "run-time select of ref argument `{}` bound to an array element",
                self.source_name
            )));
        }
        Ok(body)
    }

    fn select_positions(
        &self,
        expr: Expr,
        read: &mut dyn FnMut(Box<Expr>, ConstExpr, ConstExpr, bool) -> Expr,
    ) -> Expr {
        let mut inner = |expr| self.select_positions(expr, read);
        match expr {
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } if self.selection_base(&expr).is_some() => read(expr, msb, lsb, signed),
            expr => map_operands(expr, &mut inner),
        }
    }

    /// Whether the select of an element formal whose highest bit is at `msb`
    /// stays within the element.
    fn inside(&self, msb: &ConstExpr) -> Option<Expr> {
        let Target::Element { width, .. } = &self.target else {
            return None;
        };
        Some(Expr::Binary {
            left: Box::new(expr_from_const_expr(msb)?),
            op: sv::ir::BinaryOp::Lt,
            right: Box::new(Expr::Literal(width.to_string())),
        })
    }

    /// The element bits that `lvalue`, a target naming the formal, writes.
    fn within(&self, lvalue: &LValue) -> Option<LValue> {
        let Target::Element { element, .. } = &self.target else {
            return None;
        };
        let LValue::Select {
            name, lsb: base, ..
        } = &**element
        else {
            return None;
        };
        Some(match lvalue {
            LValue::Ident(_) => (**element).clone(),
            LValue::Select {
                msb,
                lsb,
                array_slice_width,
                array_slice_reversed,
                window,
                ..
            } => {
                let (msb, lsb) =
                    self.place(self.const_expr(msb.clone()), self.const_expr(lsb.clone()));
                // The window counts from bit 0 of the formal, or of its
                // element at `at`; in the caller's array the formal starts
                // at the element's base.
                let window = window.as_ref().map(|window| {
                    let at = window.at.as_deref().map_or_else(
                        || ConstExpr::Literal("0".into()),
                        |at| self.const_expr(at.clone()),
                    );
                    sv::ir::SelectWindow {
                        at: Some(Box::new(offset(base, at))),
                        ..window.clone()
                    }
                });
                LValue::Select {
                    name: name.clone(),
                    msb,
                    lsb,
                    array_slice_width: array_slice_width
                        .as_deref()
                        .map(|width| Box::new(self.const_expr(width.clone()))),
                    array_slice_reversed: *array_slice_reversed,
                    window,
                }
            }
        })
    }

    /// The array positions of bits `msb:lsb` of an element formal, which
    /// [`Self::constant_positions`] has made literals. A select beyond the
    /// element stays beyond the array, so it reads and writes nothing instead
    /// of reaching a neighbouring element.
    fn place(&self, msb: ConstExpr, lsb: ConstExpr) -> (ConstExpr, ConstExpr) {
        let Target::Element {
            element,
            width,
            total,
            ..
        } = &self.target
        else {
            unreachable!("only an element formal has positions")
        };
        let LValue::Select { lsb: base, .. } = &**element else {
            unreachable!("an element is a select")
        };
        let value = |position: &ConstExpr| match position {
            ConstExpr::Literal(value) => value.parse::<i128>().ok(),
            _ => None,
        };
        // A select past the element moves past the whole array.
        match (value(&msb), value(&lsb)) {
            (Some(high), Some(low)) if high >= *width as i128 || low >= *width as i128 => {
                let total = *total as i128;
                (
                    ConstExpr::Literal((total + high - low.min(high)).to_string()),
                    ConstExpr::Literal((total + low - low.min(high)).to_string()),
                )
            }
            _ => (offset(base, msb), offset(base, lsb)),
        }
    }

    fn lvalue(&self, lvalue: LValue) -> LValue {
        match lvalue {
            LValue::Select {
                name,
                msb,
                lsb,
                array_slice_width,
                array_slice_reversed,
                window,
            } => LValue::Select {
                name,
                msb: self.const_expr(msb),
                lsb: self.const_expr(lsb),
                array_slice_width: array_slice_width.map(|width| Box::new(self.const_expr(*width))),
                array_slice_reversed,
                // The position of a run-time element names the index.
                window: window.map(|window| sv::ir::SelectWindow {
                    at: window.at.map(|at| Box::new(self.const_expr(*at))),
                    ..window
                }),
            },
            lvalue => lvalue,
        }
    }

    /// Fold a subrow selection into the captured position before passing
    /// it on. Keep the singleton concatenation that marks a whole real row.
    fn selection_base(&self, base: &Expr) -> Option<Expr> {
        let Target::Element { element, .. } = &self.target else {
            return None;
        };
        let LValue::Select {
            name,
            array_slice_width,
            ..
        } = &**element
        else {
            unreachable!("an element is a select")
        };
        match base {
            Expr::Ident(formal) if *formal == self.formal => Some(Expr::Ident(name.clone())),
            Expr::Concat(parts)
                if array_slice_width.is_some()
                    && matches!(parts.as_slice(), [Expr::Ident(formal)] if *formal == self.formal) =>
            {
                Some(Expr::Concat(vec![Expr::Ident(name.clone())]))
            }
            _ => None,
        }
    }

    fn expr(&self, expr: Expr) -> Expr {
        let boxed = |expr: Box<Expr>| Box::new(self.expr(*expr));
        match expr {
            Expr::Ident(name) if name == self.formal => self.load(),
            Expr::Ident(_) | Expr::Literal(_) => expr,
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => {
                let (msb, lsb) = (self.const_expr(msb), self.const_expr(lsb));
                // A scalar reads the element precision of the formal. A
                // concatenation-marked subrow remains a raw array copy.
                if let Target::Property {
                    array_precision: Some(precision),
                    ..
                } = &self.target
                    && matches!(&*expr, Expr::Ident(name) if *name == self.formal)
                {
                    use sv::ir::SystemFunction as F;
                    let decode = match precision {
                        celox_sir::FloatPrecision::F32 => F::Bitstoshortreal,
                        celox_sir::FloatPrecision::F64 => F::Bitstoreal,
                    };
                    return super::locators::system(
                        decode,
                        Expr::Select {
                            expr: Box::new(self.load()),
                            msb,
                            lsb,
                            signed,
                        },
                    );
                }
                let (expr, msb, lsb) = if let Some(base) = self.selection_base(&expr) {
                    let (msb, lsb) = self.place(msb, lsb);
                    (Box::new(base), msb, lsb)
                } else {
                    (boxed(expr), msb, lsb)
                };
                Expr::Select {
                    expr,
                    msb,
                    lsb,
                    signed,
                }
            }
            Expr::Concat(parts) => {
                Expr::Concat(parts.into_iter().map(|part| self.expr(part)).collect())
            }
            Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
                count: self.const_expr(count),
                parts: parts.into_iter().map(|part| self.expr(part)).collect(),
            },
            Expr::Resize {
                expr,
                width,
                signed,
            } => Expr::Resize {
                expr: boxed(expr),
                width,
                signed,
            },
            Expr::Unary { op, expr } => Expr::Unary {
                op,
                expr: boxed(expr),
            },
            Expr::Binary { left, op, right } => Expr::Binary {
                left: boxed(left),
                op,
                right: boxed(right),
            },
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Expr::Mux {
                condition: boxed(condition),
                then_expr: boxed(then_expr),
                else_expr: boxed(else_expr),
            },
            Expr::Call {
                callee,
                args,
                arg_order,
            } => Expr::Call {
                callee,
                args: args
                    .into_iter()
                    .map(|arg| arg.map(|arg| self.expr(arg)))
                    .collect(),
                arg_order,
            },
            Expr::Inside { expr, items } => Expr::Inside {
                expr: boxed(expr),
                items: items
                    .iter()
                    .map(|item| item.map(&mut |e| self.expr(e.clone())))
                    .collect(),
            },
        }
    }

    fn const_expr(&self, expr: ConstExpr) -> ConstExpr {
        let boxed = |expr: Box<ConstExpr>| Box::new(self.const_expr(*expr));
        match expr {
            ConstExpr::Ident(name) if name == self.formal => self.load_const(),
            ConstExpr::Ident(_) | ConstExpr::Literal(_) => expr,
            ConstExpr::Select { expr, bit } => ConstExpr::Select {
                expr: boxed(expr),
                bit: boxed(bit),
            },
            ConstExpr::SelectRange {
                expr,
                msb,
                lsb,
                signed,
            } => ConstExpr::SelectRange {
                expr: boxed(expr),
                msb: boxed(msb),
                lsb: boxed(lsb),
                signed,
            },
            ConstExpr::Resize {
                expr,
                width,
                signed,
            } => ConstExpr::Resize {
                expr: boxed(expr),
                width,
                signed,
            },
            ConstExpr::Function { callee, args, site } => ConstExpr::Function {
                callee,
                args: args.into_iter().map(|arg| self.const_expr(arg)).collect(),
                site,
            },
            ConstExpr::Unary { op, expr } => ConstExpr::Unary {
                op,
                expr: boxed(expr),
            },
            ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
                left: boxed(left),
                op,
                right: boxed(right),
            },
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => ConstExpr::Mux {
                condition: boxed(condition),
                then_expr: boxed(then_expr),
                else_expr: boxed(else_expr),
            },
        }
    }
}

/// Position `position` of an element that starts at `base`.
fn offset(base: &ConstExpr, position: ConstExpr) -> ConstExpr {
    ConstExpr::Binary {
        left: Box::new(base.clone()),
        op: sv::ir::BinaryOp::Add,
        right: Box::new(position),
    }
}

/// `expr` with `f` applied to each operand expression.
pub(in crate::lowering) fn map_operands(expr: Expr, f: &mut dyn FnMut(Expr) -> Expr) -> Expr {
    let mut boxed = |expr: Box<Expr>| Box::new(f(*expr));
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => expr,
        Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } => Expr::Select {
            expr: boxed(expr),
            msb,
            lsb,
            signed,
        },
        Expr::Concat(parts) => Expr::Concat(parts.into_iter().map(f).collect()),
        Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
            count,
            parts: parts.into_iter().map(f).collect(),
        },
        Expr::Resize {
            expr,
            width,
            signed,
        } => Expr::Resize {
            expr: boxed(expr),
            width,
            signed,
        },
        Expr::Unary { op, expr } => Expr::Unary {
            op,
            expr: boxed(expr),
        },
        Expr::Binary { left, op, right } => {
            let left = boxed(left);
            Expr::Binary {
                left,
                op,
                right: boxed(right),
            }
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let condition = boxed(condition);
            let then_expr = boxed(then_expr);
            Expr::Mux {
                condition,
                then_expr,
                else_expr: boxed(else_expr),
            }
        }
        Expr::Call {
            callee,
            args,
            arg_order,
        } => Expr::Call {
            callee,
            args: args.into_iter().map(|arg| arg.map(&mut *f)).collect(),
            arg_order,
        },
        Expr::Inside { expr, items } => Expr::Inside {
            expr: boxed(expr),
            items: items
                .iter()
                .map(|item| item.map(&mut |e| f(e.clone())))
                .collect(),
        },
    }
}

/// `position` with every variable it reads replaced by 0.
fn sampled(position: &ConstExpr) -> ConstExpr {
    let boxed = |expr: &ConstExpr| Box::new(sampled(expr));
    match position {
        ConstExpr::Ident(_) => ConstExpr::Literal("0".into()),
        ConstExpr::Literal(_) => position.clone(),
        ConstExpr::Select { expr, bit } => ConstExpr::Select {
            expr: boxed(expr),
            bit: boxed(bit),
        },
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => ConstExpr::SelectRange {
            expr: boxed(expr),
            msb: boxed(msb),
            lsb: boxed(lsb),
            signed: *signed,
        },
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => ConstExpr::Resize {
            expr: boxed(expr),
            width: *width,
            signed: *signed,
        },
        ConstExpr::Function { callee, args, site } => ConstExpr::Function {
            callee: callee.clone(),
            args: args.iter().map(sampled).collect(),
            site: *site,
        },
        ConstExpr::Unary { op, expr } => ConstExpr::Unary {
            op: *op,
            expr: boxed(expr),
        },
        ConstExpr::Binary { left, op, right } => ConstExpr::Binary {
            left: boxed(left),
            op: *op,
            right: boxed(right),
        },
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => ConstExpr::Mux {
            condition: boxed(condition),
            then_expr: boxed(then_expr),
            else_expr: boxed(else_expr),
        },
    }
}
