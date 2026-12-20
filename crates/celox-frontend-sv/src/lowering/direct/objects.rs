//! Bind object layouts once. Offsets and handle kinds come from the analyzer.
use super::*;
use celox_frontend_core::direct::{ContainerMethod, Field, ObjectMethod as Method};
use celox_heap::{HandleKind, ops, randomization::Registered};
use ff::objects::two_state_program;
use sv::ir::{HandleProperty, ObjectField, ObjectOp, SystemFunction};

pub(super) fn handle(h: HandleProperty) -> HandleKind {
    match h {
        HandleProperty::Object => HandleKind::Object,
        HandleProperty::String => HandleKind::String,
    }
}

impl Context<'_> {
    pub(super) fn external_call(
        &mut self,
        import: &sv::ir::DpiImport,
        args: &[Option<SourceExpr>],
        order: &[usize],
    ) -> Option<Expr> {
        use celox_frontend_core::direct::DpiValue;
        use celox_sir::extern_abi::ExternValue;
        use sv::ir::DpiType;
        let function = self.externs.extern_function(import);
        let signature = &self.externs.functions[function as usize].signature;
        if import.arguments().iter().any(|a| {
            a.is_output() || a.is_array() || a.r#type().is_vector() || a.structure().is_some()
        }) || signature.needs_adapter(celox_sir::MAX_EXTERN_CALL_ARGUMENTS)
            || args.len() != import.arguments().len()
        {
            return None;
        }
        let four_state = self.four_state;
        let abi = |ty: DpiType| {
            if ty == DpiType::String {
                return DpiValue::String;
            }
            DpiValue::Scalar(if ty == DpiType::Logic && four_state {
                ExternValue::Logic
            } else {
                ExternValue::Integer {
                    width: ty.width(),
                    signed: ty.is_signed(),
                }
            })
        };
        let mut operands = Vec::with_capacity(args.len());
        let mut actuals = Vec::with_capacity(args.len());
        for index in 0..args.len() {
            let position = if order.is_empty() {
                index
            } else {
                *order.get(index)?
            };
            let ty = import.arguments().get(position)?.r#type();
            let arg = args[position].as_ref()?;
            operands.push(if ty == DpiType::String {
                self.string_value(arg)?
            } else {
                self.expr(arg, Some(ty.width()))?
            });
            actuals.push((position, abi(ty)));
        }
        let result = import.return_type();
        let (width, signed) = result.map_or((1, false), |ty| (ty.width(), ty.is_signed()));
        self.calls.observable = true;
        Some(Expr {
            width,
            signed,
            op: Op::Object(
                Box::new(Method::Extern {
                    function,
                    actuals,
                    result: result.map(abi),
                }),
                operands,
            ),
        })
    }

    /// UVM's built-in DPI functions share the simulation heap. The analyzer
    /// has already checked the signatures of these imports.
    pub(super) fn heap_builtin(
        &mut self,
        import: &sv::ir::DpiImport,
        args: &[Option<SourceExpr>],
        order: &[usize],
    ) -> Option<Expr> {
        use celox_heap::ops;
        use sv::ir::{DpiBuiltin::*, DpiType};
        let op = match import.builtin()? {
            ReComp => ops::UVM_RE_COMP,
            ReExec => ops::UVM_RE_EXEC,
            ReFree => ops::UVM_RE_FREE,
            ReDeglobbed => ops::UVM_RE_DEGLOBBED,
            ReCompExec => ops::UVM_RE_COMPEXEC,
            ReCompExecFree => ops::UVM_RE_COMPEXECFREE,
            ReBuffer => ops::UVM_RE_BUFFER,
            NextArg => ops::UVM_NEXT_ARG,
            ToolName => ops::UVM_TOOL_NAME,
            ToolVersion => ops::UVM_TOOL_VERSION,
            ReMatch => ops::UVM_RE_MATCH,
            GlobToRe => ops::UVM_GLOB_TO_RE,
            RegComp => ops::UVM_DPI_REGCOMP,
            DumpReCache => ops::UVM_DUMP_RE_CACHE,
            ReportInt | ReportString => ops::UVM_REPORT_FIELD,
            Unavailable => {
                let (width, signed) = import
                    .return_type()
                    .map_or((1, false), |ty| (ty.width(), ty.is_signed()));
                return Some(Expr {
                    width,
                    signed,
                    op: Op::Const(0u8.into(), Default::default()),
                });
            }
            HdlRead => return None,
        };
        if !order.is_sorted() || import.arguments().len() != args.len() {
            return None;
        }
        let mut operands = Vec::new();
        for (arg, param) in args.iter().zip(import.arguments()) {
            let value = arg.as_ref()?;
            let ty = param.r#type();
            operands.push(if param.is_output() {
                if self.process_random.is_none() && !self.clocked {
                    return None;
                }
                let actual = self.place_operand(value)?;
                let slot = match &actual.op {
                    Op::Read(i) => *i,
                    Op::Select(base, _) | Op::Slice(base, _) => {
                        let Op::Read(i) = base.op else { return None };
                        i
                    }
                    _ => return None,
                };
                self.calls.writes.push(slot);
                actual
            } else if ty == DpiType::String {
                self.string_value(value)?
            } else {
                self.expr(value, Some(ty.width()))?
            });
        }
        let (width, signed) = import
            .return_type()
            .map_or((1, false), |ty| (ty.width(), ty.is_signed()));
        Some(Expr {
            width,
            signed,
            op: Op::Object(Box::new(Method::Heap(op)), operands),
        })
    }

    fn heap_method(
        &mut self,
        object: &ObjectOp,
        args: &[Option<SourceExpr>],
    ) -> Option<(Method, Vec<Expr>)> {
        use ObjectOp::*;
        let constant = |n: u32| Expr {
            width: 32,
            signed: false,
            op: Op::Const(n.into(), 0u8.into()),
        };
        let mode = |offset: u32, random: bool| u64::from(offset) | (u64::from(random) << 32);
        let mut operands = Vec::new();
        let opcode = match object {
            NewEvent => ops::EVENT_NEW,
            ArgumentValue(i) => ops::encode(ops::OBJECT_ARGUMENT_VALUE, u64::from(*i)),
            ProgramRegistered(class) => {
                operands.push(constant(*class));
                ops::OBJECT_PROGRAM_REGISTERED
            }
            VisitBegin => ops::OBJECT_VISIT_BEGIN,
            VisitSolved => ops::OBJECT_VISIT_SOLVED,
            VisitExpand => ops::OBJECT_VISIT_EXPAND,
            Visit => ops::OBJECT_VISIT,
            VisitEnd => ops::OBJECT_VISIT_END,
            Random => ops::OBJECT_RANDOM,
            RandomCyclic { offset, .. } => {
                ops::encode(ops::OBJECT_RANDOM_CYCLIC, u64::from(*offset))
            }
            Check(class) => ops::encode(ops::OBJECT_CHECK, u64::from(*class)),
            ModeGet(offset, random) => ops::encode(ops::OBJECT_MODE_GET, mode(*offset, *random)),
            ModeSet(offset) => ops::encode(ops::OBJECT_MODE_SET, u64::from(*offset)),
            ModePush => ops::OBJECT_MODE_PUSH,
            ModePop => ops::OBJECT_MODE_POP,
            ModeSelect(offset, random) => {
                ops::encode(ops::OBJECT_MODE_SELECT, mode(*offset, *random))
            }
            ModeSelected(offset) => ops::encode(ops::OBJECT_MODE_SELECTED, u64::from(*offset)),
            ConstraintModeGet(index) => {
                ops::encode(ops::OBJECT_CONSTRAINT_MODE_GET, u64::from(*index))
            }
            ConstraintModeSet(index) => ops::encode(
                ops::OBJECT_CONSTRAINT_MODE_SET,
                u64::from(index.unwrap_or(u32::MAX)),
            ),
            Seed => ops::OBJECT_SEED,
            GetRandstate => ops::OBJECT_GET_RANDSTATE,
            SetRandstate => ops::OBJECT_SET_RANDSTATE,
            _ => return None,
        };
        for (i, arg) in args.iter().enumerate() {
            let arg = arg.as_ref()?;
            operands.push(match (i, object) {
                (1, SetRandstate) => self.string_value(arg)?,
                (1, ConstraintModeSet(_) | ModeSet(_) | ModeSelect(..)) => {
                    self.expr(arg, Some(1))?
                }
                (0, Visit) => self.expr(arg, Some(64))?,
                _ => self.expr(arg, Some(32))?,
            });
        }
        if let RandomCyclic { count, .. } = object {
            operands.push(constant(*count));
        }
        (operands.len() <= 2).then_some((Method::Heap(opcode), operands))
    }

    fn require_random(&mut self) -> Option<()> {
        self.process_random?;
        self.process_random = Some(true);
        Some(())
    }

    pub(super) fn uniform(&mut self, args: &[Option<SourceExpr>]) -> Option<Expr> {
        let mut operands = Vec::with_capacity(args.len());
        if let Some((seed, bounds)) = args.split_first() {
            let actual = seed.as_ref()?;
            if !procedural::tagged_actual_guards(actual).is_empty() {
                let seed = self.place_operand(actual)?;
                let Op::Checked(_, _, inner) = &seed.op else {
                    return None;
                };
                if !matches!(&inner.op,Op::Select(base,_) if matches!(base.op,Op::Read(_))) {
                    return None;
                }
                operands.push(seed);
                for bound in bounds {
                    operands.push(self.expr(bound.as_ref()?, Some(32))?);
                }
                return Some(Expr {
                    width: 32,
                    signed: true,
                    op: Op::Object(Box::new(Method::Uniform), operands),
                });
            }
            if let SourceExpr::Select { expr, .. } = actual
                && let SourceExpr::Ident(name) = expr.as_ref()
            {
                let (slot, _) = self.target(name, Driver::Comb)?;
                let seed = self.place_operand(actual)?;
                if !matches!(&seed.op,Op::Select(src,_)|Op::Slice(src,_) if matches!(src.op,Op::Read(id) if id==slot))
                {
                    return None;
                }
                operands.push(seed);
                if !self.clocked && self.process_random.is_none() {
                    if !self.calls.initialized.contains(&slot) {
                        return None;
                    }
                } else if !self.clocked {
                    self.calls.writes.push(slot);
                }
                for bound in bounds {
                    operands.push(self.expr(bound.as_ref()?, Some(32))?);
                }
                return Some(Expr {
                    width: 32,
                    signed: true,
                    op: Op::Object(Box::new(Method::Uniform), operands),
                });
            }
            let SourceExpr::Ident(name) = actual else {
                return None;
            };
            let (slot, width) = self.target(name, Driver::Comb)?;
            let var = self.variables.get(self.names.get(name)?)?;
            if var.float.is_some() || var.value_kind.is_handle() {
                return None;
            }
            // The seed is an inout int. Read its original value before
            // evaluating the bounds and write back only after the draw.
            operands.push(Expr {
                width,
                signed: var.signed,
                op: Op::Read(slot),
            });
            if !self.clocked && self.process_random.is_none() {
                if !self.calls.initialized.contains(&slot) {
                    return None;
                }
            } else if !self.clocked {
                self.calls.writes.push(slot);
            }
            for bound in bounds {
                operands.push(self.expr(bound.as_ref()?, Some(32))?);
            }
        } else if self.clocked || self.comb_random || self.process_random.is_some() {
            self.signed_random = true;
        } else {
            return None;
        }
        Some(Expr {
            width: 32,
            signed: true,
            op: Op::Object(Box::new(Method::Uniform), operands),
        })
    }

    pub(super) fn random(
        &mut self,
        function: SystemFunction,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        if self.clocked
            || self.comb_random
                && matches!(
                    function,
                    SystemFunction::Urandom | SystemFunction::UrandomRange
                )
        {
            self.rtl_random = true;
        } else {
            self.require_random()?;
        }
        if matches!(
            function,
            SystemFunction::ScopeRandomize | SystemFunction::ScopeRandomizeEnum
        ) {
            let enumeration = function == SystemFunction::ScopeRandomizeEnum;
            let mut operands = Vec::with_capacity(args.len());
            let mut destination_width = None;
            for arg in args {
                let arg = arg.as_ref()?;
                if enumeration && let Some(width) = destination_width {
                    operands.push(self.expr(arg, Some(width))?);
                    continue;
                }
                let SourceExpr::Ident(name) = arg else {
                    return None;
                };
                let (slot, width) = self.target(name, Driver::Comb)?;
                self.calls.writes.push(slot);
                operands.push(Expr {
                    width,
                    signed: false,
                    op: Op::Read(slot),
                });
                destination_width = Some(width);
            }
            if enumeration && operands.len() < 2 {
                return None;
            }
            return Some(Expr {
                width: 32,
                signed: true,
                op: Op::Object(Box::new(Method::Randomize { enumeration }), operands),
            });
        }
        let args = args
            .iter()
            .map(|arg| self.expr(arg.as_ref()?, Some(32)))
            .collect::<Option<_>>()?;
        Some(Expr {
            width: 32,
            signed: false,
            op: Op::Object(
                Box::new(Method::Random {
                    range: function == SystemFunction::UrandomRange,
                }),
                args,
            ),
        })
    }

    pub(in crate::lowering) fn object(
        &mut self,
        object: &ObjectOp,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        let (width, signed) = object.result_type();
        let four_state = self.four_state;
        let field = |f: &ObjectField| {
            Some(Field {
                offset: f.offset as usize,
                width: f.width as usize,
                nullable: f.nullable,
                four_state: four_state && f.four_state,
            })
        };
        let owner = |this: &mut Self| this.expr(args.first()?.as_ref()?, Some(32));
        let (method, mut operands) = match object {
            ObjectOp::ArrayDimension => return self.array_dimension(args),
            ObjectOp::Locator(_) | ObjectOp::ProjectedReduction { .. } => {
                return self.array_call(object, args);
            }
            ObjectOp::Coverage(op) => return self.coverage(op, args),
            ObjectOp::Concat(concat) => {
                return self.operand(&ff::concat_expression(concat, args).ok()?);
            }
            ObjectOp::Stream(op) => return self.heap_stream(op, args),
            ObjectOp::Container { .. } => return self.container(object, args),
            ObjectOp::ContainerValue => {
                return Some(Expr {
                    width,
                    signed,
                    op: Op::Container(
                        ContainerMethod::Call(celox_heap::containers::REF_VALUE),
                        0,
                        vec![owner(self)?],
                    ),
                });
            }
            ObjectOp::New {
                class,
                size,
                handles,
            } => {
                // Construction seeds the object's random stream with a
                // draw from the enclosing process, including an RTL edge.
                if self.clocked {
                    self.rtl_random = true;
                } else {
                    self.require_random()?;
                }
                (
                    Method::New {
                        class: *class,
                        size: *size as usize,
                        handles: handles.iter().map(|&(i, h)| (i, handle(h))).collect(),
                    },
                    vec![],
                )
            }
            ObjectOp::Copy => (Method::Copy, vec![owner(self)?]),
            ObjectOp::ClassOf => (Method::ClassOf, vec![owner(self)?]),
            ObjectOp::Load(f) => (Method::Load(field(f)?), vec![owner(self)?]),
            ObjectOp::Store(f) => {
                // Both an edge and a timed process execute the store once.
                // An ordinary settle expression could replay it.
                if !self.clocked {
                    self.process_random?;
                }
                let rhs = args.get(1)?.as_ref()?;
                let value = if let Some(p) = floating::field_precision(f) {
                    self.real_operand(rhs, p)?
                } else {
                    // The analyzer already converted string operands. A
                    // select from a flat record carries the handle itself.
                    self.expr(rhs, Some(f.width as usize))?
                };
                (Method::Store(field(f)?), vec![owner(self)?, value])
            }
            ObjectOp::Box(record) => {
                let fields = record
                    .fields
                    .iter()
                    .map(|f| Some((field(f)?, f.handle.map(handle))))
                    .collect::<Option<_>>()?;
                (
                    Method::Box {
                        size: record.size as usize,
                        fields,
                    },
                    vec![self.expr(args.first()?.as_ref()?, Some(record.width()))?],
                )
            }
            ObjectOp::Unbox(record) => (
                Method::Unbox(record.fields.iter().map(field).collect::<Option<_>>()?),
                vec![owner(self)?],
            ),
            ObjectOp::RegisterProgram(class, program) => {
                let reg = match program {
                    Registered::Program(p) => Registered::Program(
                        two_state_program(self.four_state, p).into_owned().into(),
                    ),
                    other => other.clone(),
                };
                (Method::Register(*class, reg), vec![])
            }
            ObjectOp::RegisterStaticBlocks(class, blocks) => {
                (Method::StaticBlocks(*class, blocks.clone()), vec![])
            }
            ObjectOp::ScopeRandomize(program) => {
                self.require_random()?;
                let (targets, inputs) = args.split_at_checked(program.fields.len())?;
                let mut operands = Vec::with_capacity(args.len());
                for target in targets {
                    let target = target.as_ref()?;
                    let value = self.operand(target)?;
                    match (target, &value.op) {
                        (SourceExpr::Ident(name), Op::Read(slot)) => {
                            self.target(name, Driver::Comb)?;
                            self.calls.writes.push(*slot);
                        }
                        // The analyzer resolves a class property through this.
                        (_, Op::Object(method, _)) if matches!(**method, Method::Load(_)) => {}
                        _ => return None,
                    }
                    operands.push(value);
                }
                for arg in inputs {
                    operands.push(self.expr(arg.as_ref()?, Some(64))?);
                }
                (
                    Method::ScopeSolve(two_state_program(self.four_state, program).into_owned()),
                    operands,
                )
            }
            ObjectOp::SolveArguments(program) | ObjectOp::Randomize(program) => {
                let arguments = matches!(object, ObjectOp::SolveArguments(_));
                let program = two_state_program(self.four_state, program).into_owned();
                let mut values = vec![owner(self)?, self.expr(args.get(1)?.as_ref()?, Some(1))?];
                for arg in &args[2..] {
                    values.push(self.expr(arg.as_ref()?, Some(64))?);
                }
                (
                    Method::Solve {
                        inputs: args.len() - 2,
                        program,
                        arguments,
                    },
                    values,
                )
            }
            _ => self.heap_method(object, args)?,
        };
        if let ObjectOp::Load(f) | ObjectOp::Store(f) = object
            && let sv::ir::ChangeKey::Property(key) = f.key
            && let Some(counter) = self.property_changes.get(&key)
        {
            operands.push(counter.clone());
        }
        if matches!(object, ObjectOp::Randomize(_)) {
            // The solver can update any watched field, including nested objects.
            operands.extend(self.property_changes.values().cloned());
        }
        Some(Expr {
            width,
            signed,
            op: Op::Object(Box::new(method), operands),
        })
    }
}
