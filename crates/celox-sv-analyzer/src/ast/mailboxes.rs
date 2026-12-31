//! The built-in mailbox class (IEEE 1800-2023 15.4). A mailbox
//! is a heap object holding a queue of its messages, which the scheduler
//! operates on.
use super::*;
use celox_design::ProcessOp;
use celox_sv_syntax::{Argument, Declarations, ExprId, ExprKind, TypeSegment};
use expression_binding::objects;
use semantic_types::{Decl, TyData, TyId};
use system_functions::HandleProperty;

/// The start of the class name of each `mailbox #(T)`.
const PREFIX: &str = "$builtin::mailbox#(";

/// A mailbox with the default type parameter checks each message at run time.
pub(super) const UNTYPED: &str = "$builtin::mailbox#()";

/// Whether class `name` is a mailbox.
pub(super) fn is_class(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// The message type of a mailbox, as its class name records it.
struct Message {
    width: u32,
    signed: bool,
    two_state: bool,
    handle: Option<HandleProperty>,
    /// A floating-point number or an opaque C handle, distinct from
    /// a packed integral value with the same representation.
    scalar: Option<TypeKind>,
    /// The specialized interface name including its modport (25.9).
    interface: Option<String>,
    /// The class of a message that is a class, process or event handle.
    class: Option<String>,
    /// The declaration of a structure, including when held in a heap record.
    structure: Option<String>,
}

impl Message {
    fn scalar(kind: TypeKind) -> Self {
        Self {
            width: if kind == TypeKind::Shortreal { 32 } else { 64 },
            signed: false,
            two_state: true,
            handle: None,
            scalar: Some(kind),
            interface: None,
            class: None,
            structure: None,
        }
    }

    /// The message type of `mailbox #(ty)`.
    fn of(
        functions: &const_functions::ConstantFunctions,
        table: &semantic_types::TyTable,
        ty: &Type,
        env: &ConstEnv,
    ) -> Converted<Self> {
        if !ty.unpacked_ranges.is_empty() || ty.container().is_some() || ty.is_unpacked_union() {
            return Err(unsupported(
                "mailbox messages that are unpacked arrays or unions",
            ));
        }
        if matches!(
            ty.kind(),
            TypeKind::Real | TypeKind::Shortreal | TypeKind::Chandle
        ) {
            return Ok(Self::scalar(ty.kind()));
        }
        let structure = ty.unpacked_struct_in(table);
        if let Some(aggregate) = structure
            && unpacked_structs::record(functions, aggregate, env)?.is_some()
        {
            return Ok(Self {
                width: classes::HANDLE_WIDTH as u32,
                signed: false,
                two_state: true,
                handle: Some(HandleProperty::Object),
                scalar: None,
                interface: None,
                class: None,
                structure: Some(aggregate.identity().into()),
            });
        }
        let shape = casts::expr_type_from_type(functions, ty, env)
            .ok_or_else(|| unsupported("mailbox message type"))?;
        let width = u32::try_from(shape.width)
            .ok()
            .filter(|&width| width != 0)
            .ok_or_else(|| unsupported("mailbox message width"))?;
        let handle = match ty.kind() {
            TypeKind::String => Some(HandleProperty::String),
            TypeKind::Object | TypeKind::Process => Some(HandleProperty::Object),
            _ => None,
        };
        Ok(Self {
            width,
            signed: shape.signed && handle.is_none(),
            two_state: handle.is_some()
                || matches!(
                    ty.kind(),
                    TypeKind::Bit | TypeKind::Process | TypeKind::Event
                ),
            handle,
            scalar: None,
            interface: ty.binding.get(table).and_then(|id| {
                matches!(table.data(id), TyData::VirtualInterface { .. }).then(|| table.spell(id))
            }),
            class: ty.class_in(table).map(|class| class.to_string()),
            structure: structure.map(|aggregate| aggregate.identity().into()),
        })
    }

    /// Infer a typeless mailbox operation's payload from the argument at
    /// this call site (15.4.9). Its tag describes the equivalence class
    /// (6.22.2), independent of the backend and of the simulation mode.
    fn dynamic(
        tree: &AnalysisContext<'_>,
        types: &semantic_types::TyTable,
        id: TyId,
        dimensions: &PackedDimensions,
    ) -> Converted<(Self, String)> {
        let mut message = Self {
            width: classes::HANDLE_WIDTH as u32,
            signed: false,
            two_state: true,
            handle: None,
            scalar: None,
            interface: None,
            class: None,
            structure: None,
        };
        let tag = match types.data(id) {
            TyData::Packed(packed) => {
                message.width = u32::try_from(packed.bits())
                    .ok()
                    .filter(|&width| width != 0)
                    .ok_or_else(|| unsupported("mailbox message width"))?;
                message.signed = packed.signed;
                message.two_state = !packed.four_state;
                // An enum is nominal. Other integral types, including
                // packed structures, need only width, states and signing.
                if types.is_enum(id) {
                    types.canonical_text(id)
                } else {
                    let base = if packed.four_state { "logic" } else { "bit" };
                    let signing = if packed.signed { " signed" } else { "" };
                    format!("{base}{signing} [{}:0]", message.width - 1)
                }
            }
            TyData::Class(Decl::Class(decl)) => {
                let name = types.decl(*decl).name.as_ref();
                message.class = Some(name.to_owned());
                if name != events::CLASS {
                    message.handle = Some(HandleProperty::Object);
                }
                format!("class {name}")
            }
            TyData::String => {
                message.handle = Some(HandleProperty::String);
                "string".to_owned()
            }
            TyData::Real => {
                message = Self::scalar(TypeKind::Real);
                "real".to_owned()
            }
            TyData::Shortreal => {
                message = Self::scalar(TypeKind::Shortreal);
                "shortreal".to_owned()
            }
            TyData::Chandle => {
                message = Self::scalar(TypeKind::Chandle);
                "chandle".to_owned()
            }
            TyData::VirtualInterface { .. } => {
                message.width = virtual_interfaces::WIDTH as u32;
                message.interface = Some(types.spell(id));
                types.canonical_text(id)
            }
            TyData::UnpackedStruct(_) => {
                let aggregate = types
                    .unpacked_struct(id)
                    .ok_or_else(|| unsupported("mailbox structure declaration"))?;
                message.structure = Some(aggregate.identity().to_owned());
                if unpacked_structs::record(&tree.functions, aggregate, &dimensions.const_env)?
                    .is_some()
                {
                    message.handle = Some(HandleProperty::Object);
                } else {
                    message.width = aggregate.width() as u32;
                    message.two_state = false;
                }
                types.canonical_text(id)
            }
            TyData::Null => "null".to_owned(),
            _ => return Err(unsupported("typeless mailbox message type")),
        };
        Ok((message, tag))
    }

    /// The class name of `mailbox #(ty)`: the spelling of the type, then the
    /// shape its methods use.
    fn class_name(
        &self,
        ty: &Type,
        table: &mut semantic_types::TyTable,
        functions: &const_functions::ConstantFunctions,
        env: &ConstEnv,
    ) -> String {
        format!(
            "{PREFIX}{})@{},{},{},{}",
            self.structure
                .clone()
                .unwrap_or_else(|| classes::specializations::spelling(ty, table, functions, env)),
            self.width,
            u8::from(self.signed),
            u8::from(self.two_state),
            match (self.handle, self.class.as_deref()) {
                (Some(HandleProperty::Object), _) if self.structure.is_some() => 5,
                (None, _) if self.structure.is_some() => 6,
                (None, _) if self.interface.is_some() => 10,
                (Some(HandleProperty::String), _) => 1,
                (Some(HandleProperty::Object), _) => 2,
                (None, Some(processes::CLASS)) => 3,
                (None, Some(events::CLASS)) => 4,
                (None, _) => match self.scalar {
                    Some(TypeKind::Real) => 7,
                    Some(TypeKind::Shortreal) => 8,
                    Some(TypeKind::Chandle) => 9,
                    _ => 0,
                },
            },
        )
    }

    /// The message type of mailbox class `name`.
    fn parse(name: &str) -> Option<Self> {
        let (spelling, shape) = name.strip_prefix(PREFIX)?.rsplit_once(")@")?;
        let mut fields = shape.split(',');
        let mut field = || fields.next()?.parse::<u32>().ok();
        let (width, signed, two_state, kind) = (field()?, field()?, field()?, field()?);
        let (handle, class) = match kind {
            0 | 10 => (None, None),
            1 => (Some(HandleProperty::String), None),
            2 => (Some(HandleProperty::Object), Some(spelling)),
            3 => (None, Some(processes::CLASS)),
            4 => (None, Some(events::CLASS)),
            5 => (Some(HandleProperty::Object), None),
            6 => (None, None),
            7 => return Some(Self::scalar(TypeKind::Real)),
            8 => return Some(Self::scalar(TypeKind::Shortreal)),
            9 => return Some(Self::scalar(TypeKind::Chandle)),
            _ => return None,
        };
        Some(Self {
            width,
            signed: signed != 0,
            two_state: two_state != 0,
            handle,
            scalar: None,
            interface: (kind == 10).then(|| spelling.to_owned()),
            class: class.map(str::to_owned),
            structure: matches!(kind, 5 | 6).then(|| spelling.to_owned()),
        })
    }

    /// Check the source type before virtual interfaces turn into integer
    /// identities. A put can pass an unrestricted instance to an input
    /// with a modport (25.9). A receiver must have the exact type (15.4.9).
    fn check_interface(
        &self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        argument: ExprId,
        native: &Declarations,
        dimensions: &PackedDimensions,
        op: ProcessOp,
    ) -> Converted<()> {
        if virtual_interfaces::declarations(session).is_none() {
            return Ok(());
        }
        let put = matches!(op, ProcessOp::MailboxPut | ProcessOp::MailboxTryPut);
        let mut pending = vec![argument];
        while let Some(id) = pending.pop() {
            let id = expression_binding::ungroup(id, native);
            if put
                && let ExprKind::Conditional {
                    then_expression,
                    else_expression,
                    ..
                } = &native.expression(id).kind
            {
                pending.extend([*else_expression, *then_expression]);
                continue;
            }
            let actual = if put {
                virtual_interfaces::native_value_type(tree, session, id, native, dimensions)
            } else {
                virtual_interfaces::native_type(tree, session, id, native, dimensions)
                    .map(|ty| Some(ty.as_ref().clone()))
                    .ok_or_else(|| "the destination".to_owned())
            };
            let detail = match (self.interface.as_deref(), actual) {
                (_, Ok(None)) | (None, Err(_)) => continue,
                (None, Ok(Some(view))) => {
                    format!("a `{}` is not a message of this mailbox", view.spelling())
                }
                (Some(expected), Ok(Some(view))) => {
                    let name = view.spelling();
                    if expected == name {
                        continue;
                    }
                    if put
                        && view.modport.is_none()
                        && let Some(port) = expected
                            .strip_prefix(&name)
                            .and_then(|s| s.strip_prefix('.'))
                        && virtual_interfaces::declarations(session)
                            .and_then(|decls| decls.interfaces.get(&view.key()))
                            .is_some_and(|decl| decl.modports.contains_key(port))
                    {
                        continue;
                    }
                    format!("a `{name}` is not compatible with `{expected}`")
                }
                (Some(expected), Err(actual)) => {
                    format!("{actual} is not compatible with `{expected}`")
                }
            };
            return Err(AnalyzerError::InvalidCallArguments {
                subroutine: system_functions::SystemFunction::Process(op).name().into(),
                detail,
            });
        }
        Ok(())
    }

    /// Both typeless messages and values wider than a queue word use
    /// one GC-traced box per message, including while a put is blocked.
    fn boxed_layout() -> u64 {
        celox_heap::containers::parameter(
            classes::HANDLE_WIDTH as u32,
            true,
            2,
            1,
            0,
            false,
            false,
            false,
        )
    }

    /// A typed message may exceed the element width of a heap queue.
    fn needs_box(&self) -> bool {
        self.width > u64::BITS
    }

    /// The heap container parameter of the queue of messages.
    fn layout(&self) -> u64 {
        if self.needs_box() {
            return Self::boxed_layout();
        }
        celox_heap::containers::parameter(
            self.width,
            self.two_state,
            match self.handle {
                None => 0,
                Some(HandleProperty::String) => 1,
                Some(HandleProperty::Object) => 2,
            },
            1,
            0,
            false,
            false,
            false,
        )
    }
}

/// A built-in `mailbox` or `std::mailbox`, with an optional type
/// parameter. A user-declared class shadows the unqualified name.
pub(super) fn named_type(
    path: &[TypeSegment],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Box<Type>>> {
    let segment = match path {
        [segment]
            if segment.name.spelling == "mailbox"
                && classes::resolve(tree, session, "mailbox").is_none() =>
        {
            segment
        }
        [std, segment] if std.name.spelling == "std" && segment.name.spelling == "mailbox" => {
            segment
        }
        _ => return Ok(None),
    };
    let argument = match segment.arguments.as_deref() {
        // A typeless mailbox checks message types at run time (15.4.9).
        None | Some([]) => return Ok(Some(Box::new(classes::handle(&mut session.types, UNTYPED)))),
        Some([argument]) if argument.name.is_none() => argument.value,
        Some(_) => return Err(unsupported("mailbox parameters")),
    };
    let argument = argument.ok_or_else(|| unsupported("mailbox message type"))?;
    // The type may name a constant that `context` does not know yet.
    let Some(message) = classes::specializations::type_argument(tree, session, argument, context)?
    else {
        return Ok(None);
    };
    let name = Message::of(
        &tree.functions,
        &session.types,
        &message,
        &context.const_env,
    )?
    .class_name(
        &message,
        &mut session.types,
        &tree.functions,
        &context.const_env,
    );
    if let Decl::Class(decl) = session.types.class(&name)
        && session.types.decl(decl).arguments.is_none()
        && let Some(arg) = semantic_types::of_declared(
            &mut session.types,
            &tree.functions,
            &message,
            &context.const_env,
        )
    {
        session.types.record_class_arguments(
            decl,
            std::sync::Arc::from([semantic_types::ClassArgument::Type(arg)]),
        );
    }
    Ok(Some(Box::new(classes::handle(&mut session.types, &name))))
}

/// `new(bound)` of mailbox class `class` (15.4.1).
pub(super) fn new(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    arguments: &[Argument],
    native: &Declarations,
    dimensions: &PackedDimensions,
    class: &str,
) -> Converted<Expr> {
    let layout = if class == UNTYPED {
        Message::boxed_layout()
    } else {
        Message::parse(class)
            .ok_or_else(|| unsupported("mailbox class"))?
            .layout()
    };
    // `new()` lists one empty argument.
    let arguments = match arguments {
        [argument] if argument.name.is_none() && argument.value.is_none() => &[],
        arguments => arguments,
    };
    let bound = match arguments {
        [] => Expr::Literal("32'sd0".into()),
        [argument]
            if argument
                .name
                .as_ref()
                .is_none_or(|name| name.spelling == "bound") =>
        {
            match argument.value {
                Some(value) => expression_binding::value(value, native, tree, session, dimensions)?,
                None => Expr::Literal("32'sd0".into()),
            }
        }
        _ => return Err(unsupported("arguments of mailbox new")),
    };
    Ok(events::call(
        ProcessOp::MailboxNew,
        vec![bound, Expr::Literal(format!("64'd{layout}"))],
    ))
}

/// A virtual member is a variable in the instance selected by the
/// handle when a receive starts. Dispatch before suspending the process
/// so a later reassignment of the handle cannot redirect the write
/// (IEEE 1800-2023 13.5.2, 15.4, 25.9).
struct Destination {
    handle: Expr,
    interface: std::sync::Arc<virtual_interfaces::VirtualInterface>,
    member: String,
    template: String,
}

pub(super) struct Call {
    pub(super) op: ProcessOp,
    args: Vec<Expr>,
    destination: Option<Box<Destination>>,
}

impl Call {
    pub(super) fn rename(&mut self, rename: impl Fn(&mut Expr)) {
        if let Some(destination) = &mut self.destination {
            rename(&mut destination.handle);
        }
        for argument in &mut self.args {
            rename(argument);
        }
    }

    pub(super) fn statement(self, session: &mut Session) -> Converted<Stmt> {
        let Some(destination) = self.destination else {
            return Ok(Stmt::Eval(events::call(self.op, self.args)));
        };
        virtual_interfaces::dispatch(
            session,
            destination.handle,
            &destination.interface,
            &destination.member,
            |_, signal| {
                let mut args = self.args.clone();
                args[1] =
                    virtual_interfaces::rename(args[1].clone(), &destination.template, &signal);
                Ok(vec![Stmt::Eval(events::call(self.op, args))])
            },
        )
    }

    pub(super) fn value(
        self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dimensions: &PackedDimensions,
    ) -> Converted<Expr> {
        let Some(destination) = self.destination else {
            return Ok(events::call(self.op, self.args));
        };
        // A try_get or try_peek call is evaluated only in the arm for
        // the selected instance, including when used in an expression.
        virtual_interfaces::selected_read(
            tree,
            session,
            destination.handle,
            &destination.interface,
            &destination.member,
            events::call(self.op, self.args),
            dimensions,
        )
    }
}

/// A call of a method of a mailbox (15.4.2–15.4.8), as a statement or, for
/// the methods that are functions, as a value.
pub(super) fn call(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    statement: bool,
) -> Converted<Option<Call>> {
    let id = expression_binding::ungroup(id, native);
    let (callee, arguments) = match &native.expression(id).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        _ => (id, &[][..]),
    };
    let ExprKind::Member {
        expression: receiver,
        separator,
        name,
    } = &native.expression(callee).kind
    else {
        return Ok(None);
    };
    if separator != "." {
        return Ok(None);
    }
    let Some(class) =
        expression_binding::object_native_class(tree, session, *receiver, native, dimensions)
            .filter(|class| is_class(class))
    else {
        return Ok(None);
    };
    let method = instances::normalize_identifier(&name.spelling);
    let op = match method.as_str() {
        "num" => ProcessOp::MailboxNum,
        "put" => ProcessOp::MailboxPut,
        "try_put" => ProcessOp::MailboxTryPut,
        "get" => ProcessOp::MailboxGet,
        "try_get" => ProcessOp::MailboxTryGet,
        "peek" => ProcessOp::MailboxPeek,
        "try_peek" => ProcessOp::MailboxTryPeek,
        _ => return Err(unsupported(format!("mailbox method `{method}`"))),
    };
    if !statement
        && matches!(
            op,
            ProcessOp::MailboxPut | ProcessOp::MailboxGet | ProcessOp::MailboxPeek
        )
    {
        return Err(unsupported(format!(
            "mailbox {method}, which is a task, used as a value"
        )));
    }
    // `m.num()` lists one empty argument.
    let arguments = match arguments {
        [argument] if argument.name.is_none() && argument.value.is_none() => &[],
        arguments => arguments,
    };
    let mailbox = expression_binding::value(*receiver, native, tree, session, dimensions)?;
    if op == ProcessOp::MailboxNum {
        if !arguments.is_empty() {
            return Err(unsupported("arguments of mailbox num"));
        }
        return Ok(Some(Call {
            op,
            args: vec![mailbox],
            destination: None,
        }));
    }
    let [argument] = arguments else {
        return Err(unsupported(format!("arguments of mailbox {method}")));
    };
    let Some(argument) = argument.value.filter(|_| {
        argument
            .name
            .as_ref()
            .is_none_or(|name| name.spelling == "message")
    }) else {
        return Err(unsupported(format!("arguments of mailbox {method}")));
    };
    let put = matches!(op, ProcessOp::MailboxPut | ProcessOp::MailboxTryPut);
    if !put {
        // The destination must be writable outside a synchronous
        // drive, regardless of how it is reached (14.16, 15.4).
        clocking::reject_write(argument, native, tree, session, dimensions)?;
    }
    // The first use of a name can be the message itself. A type
    // query alone cannot request a binding from another instance.
    // Let value binding request elaboration (23.6, 23.8.1), then the
    // retry can use the declared type for the mailbox tag (15.4).
    let argument_type = |session: &mut Session| {
        expression_types::type_of(tree, session, argument, native, dimensions).map_err(|missing| {
            match expression_binding::value(argument, native, tree, session, dimensions) {
                Err(error)
                    if matches!(
                        error.source_error(),
                        AnalyzerError::HierarchicalReference { .. }
                    ) =>
                {
                    error
                }
                _ => missing,
            }
        })
    };
    let (message, tag) = if class == UNTYPED {
        let id = argument_type(session)?;
        let (message, tag) = Message::dynamic(tree, &session.types, id, dimensions)?;
        (message, Some(tag))
    } else {
        let message = Message::parse(&class).ok_or_else(|| unsupported("mailbox class"))?;
        if let Some(kind) = message.scalar {
            let id = argument_type(session)?;
            let actual = session.types.data(id);
            let expected = match kind {
                TypeKind::Real if !matches!(actual, TyData::Real) => Some("real"),
                TypeKind::Shortreal if !matches!(actual, TyData::Shortreal) => Some("shortreal"),
                TypeKind::Chandle
                    if !matches!(actual, TyData::Chandle)
                        && !(put && matches!(actual, TyData::Null)) =>
                {
                    Some("chandle")
                }
                _ => None,
            };
            if let Some(expected) = expected {
                return Err(AnalyzerError::InvalidCallArguments {
                    subroutine: format!("mailbox.{method}"),
                    detail: format!(
                        "message type `{}` is not equivalent to `{expected}` (IEEE 1800-2023 15.4.9)",
                        session.types.spell(id)
                    ),
                });
            }
        }
        // An empty tag requests boxed storage. The type of a typed
        // mailbox was already checked at compile time (15.4.9).
        let tag = message.needs_box().then(String::new);
        (message, tag)
    };
    message.check_interface(tree, session, argument, native, dimensions, op)?;
    let class_matches = |session: &mut Session, id| {
        expression_binding::object_native_class(tree, session, id, native, dimensions)
            == message.class
    };
    let string = expression_binding::native_string(tree, session, argument, native, dimensions);
    let message_value = if message.scalar == Some(TypeKind::Chandle) {
        expression_binding::bind_chandle_value(argument, native, tree, session, dimensions, None)?
    } else if let Some(identity) = &message.structure {
        let aggregate =
            unpacked_structs::native_struct(argument, native, tree, session, dimensions)?
                .filter(|aggregate| aggregate.identity() == identity)
                .ok_or_else(|| {
                    unsupported(format!("mailbox {method} with a different structure type"))
                })?;
        let value = if !put
            && let Some((aggregate, class, receiver)) =
                objects::aggregate_property(tree, session, argument, native, dimensions)?
        {
            // The lowerer captures the receiver of a structure output once,
            // even when evaluating it has side effects.
            let handle = objects::receiver(tree, session, receiver, native, dimensions)?;
            Expr::Concat(objects::aggregate_parts(
                &aggregate,
                &class,
                &handle,
                &session.types,
            )?)
        } else {
            expression_binding::value(argument, native, tree, session, dimensions)?
        };
        // The queue stores a snapshot of the value. On a read the same
        // wrapper tells the frontend how to unpack the message into the
        // enclosed destination, only when the operation succeeds.
        match unpacked_structs::record(&tree.functions, &aggregate, &dimensions.const_env)? {
            Some(record) => classes::object_call(ObjectOp::Box(record), vec![value]),
            None => value,
        }
    } else if unpacked_structs::value_struct(argument, native, tree, session, dimensions).is_some()
    {
        return Err(unsupported(format!(
            "mailbox {method} with a different structure type"
        )));
    } else if put {
        match message.handle {
            Some(HandleProperty::Object) => {
                let class = message.class.as_deref().unwrap_or_default();
                if let Some(call) = expression_binding::object_constructor(
                    tree, session, argument, native, dimensions, class,
                )? {
                    call
                } else {
                    expression_binding::check_handle_assignment(
                        tree,
                        session,
                        argument,
                        native,
                        dimensions,
                        class,
                        || "mailbox message".to_owned(),
                    )?;
                    expression_binding::value(argument, native, tree, session, dimensions)?
                }
            }
            Some(HandleProperty::String) => {
                let value = expression_binding::value(argument, native, tree, session, dimensions)?;
                expression_binding::string_operand(value, dimensions)
            }
            None => {
                if let Some(class) = &message.class {
                    expression_binding::check_handle_assignment(
                        tree,
                        session,
                        argument,
                        native,
                        dimensions,
                        class,
                        || "mailbox message".to_owned(),
                    )?;
                }
                // The lowering converts it to the message type.
                expression_binding::value(argument, native, tree, session, dimensions)?
            }
        }
    } else {
        let compatible = match message.handle {
            Some(HandleProperty::String) => string,
            // A process or event message has its built-in class.
            Some(HandleProperty::Object) | None if message.class.is_some() => {
                class_matches(session, argument)
            }
            _ => {
                !string
                    && expression_binding::object_native_class(
                        tree, session, argument, native, dimensions,
                    )
                    .is_none()
            }
        };
        // An unresolved destination can also look like a non-string
        // on the first pass. Bind the actual before reporting a mismatch.
        let value = expression_binding::value(argument, native, tree, session, dimensions)?;
        if !compatible {
            return Err(unsupported(format!(
                "mailbox {method} into a variable of another type than its messages"
            )));
        }
        value
    };
    // A receive into a record field must keep all the other fields and
    // preserve earlier copies. Bind the same place as for an assignment,
    // including for class handles, strings and real-valued members.
    let message_value = if !put
        && let Expr::Call {
            callee: Callee::Object(op),
            ..
        } = &message_value
        && matches!(op.as_ref(), ObjectOp::Load(field) if field.nullable)
        && let Some(place) =
            expression_binding::object_place(argument, native, tree, session, dimensions)?
    {
        let value = expression_binding::place_output(&place, tree, dimensions)?;
        match value {
            // A record stores real members in their IEEE bit representation.
            // The host already supplies those bits on a successful receive.
            Expr::Call {
                callee:
                    Callee::System(
                        system_functions::SystemFunction::Bitstoreal
                        | system_functions::SystemFunction::Bitstoshortreal,
                    ),
                mut args,
                ..
            } => args
                .pop()
                .flatten()
                .ok_or_else(|| unsupported("mailbox real member"))?,
            _ => value,
        }
    } else {
        message_value
    };
    // Transfer floating-point messages bit for bit, without the implicit
    // conversion to an integer that a packed host slot would perform.
    let message_value =
        if put && let Some(ty @ (TypeKind::Real | TypeKind::Shortreal)) = message.scalar {
            unpacked_structs::real_bits(ty == TypeKind::Shortreal, message_value)
        } else {
            message_value
        };
    // The host slots describe the payload, which may be wider than a
    // queue element. Only a typeless mailbox needs the type at run time.
    let width = Expr::Literal(format!("32'd{}", message.width));
    let signed = Expr::Literal(format!("1'd{}", u8::from(message.signed)));
    // A structure property expands to a concatenation of leaf reads.
    // Keep it distinct from an explicit list of destinations.
    let structure = Expr::Literal(format!("1'd{}", u8::from(message.structure.is_some())));
    let kind = match message.handle {
        Some(HandleProperty::String) => "2'd2",
        Some(HandleProperty::Object) => "2'd3",
        None if message.scalar == Some(TypeKind::Real) => "3'd4",
        None if message.scalar == Some(TypeKind::Shortreal) => "3'd5",
        None if message.two_state => "2'd1",
        None => "2'd0",
    };
    let mut args = vec![
        mailbox,
        message_value,
        width,
        signed,
        structure,
        Expr::Literal(kind.into()),
    ];
    if let Some(tag) = tag {
        args.push(Expr::Literal(format!("\"{tag}\"")));
    }
    let destination = if !put
        && let Some((destination, target)) =
            virtual_destination(&method, argument, native, tree, session, dimensions)?
    {
        args[1] = target;
        Some(Box::new(destination))
    } else {
        None
    };
    Ok(Some(Call {
        op,
        args,
        destination,
    }))
}

/// A receive through a virtual interface binds a variable of the
/// selected instance, including a leaf of an unpacked structure or
/// an element of an unpacked array (IEEE 1800-2023 13.5.2, 15.4).
fn virtual_destination(
    method: &str,
    argument: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<(Destination, Expr)>> {
    let mut base = expression_binding::ungroup(argument, native);
    let mut indices = 0;
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(base).kind
        && matches!(dimension.kind, celox_sv_syntax::DimensionKind::Index(_))
    {
        base = expression_binding::ungroup(*expression, native);
        indices += 1;
    }
    let (access, field) = if let Some(access) =
        virtual_interfaces::native_member(tree, session, base, native, dimensions)
    {
        (access?, false)
    } else if matches!(native.expression(base).kind, ExprKind::Member { .. })
        && let Some(access) =
            virtual_interfaces::native_selected_member(tree, session, base, native, dimensions)?
    {
        (access, true)
    } else {
        return Ok(None);
    };
    let (receiver, interface, member) = access;
    virtual_interfaces::check_write(session, &interface, &member)?;
    let (found, _) = virtual_interfaces::member(session, &interface, &member)?;
    if found.is_net {
        return Err(AnalyzerError::InvalidCallArguments {
            subroutine: format!("mailbox.{method}"),
            detail: format!("net `{member}` is not a variable (IEEE 1800-2023 13.5.2)"),
        });
    }
    let template = virtual_interfaces::template(&interface.key(), &member);
    let ty = found.clone().type_in(&mut session.types);
    // A field must name its own variable, not a bit range of a
    // packed member (13.5.2). Bind it before applying array indices.
    let (name, rank, chandle) = if field {
        let invalid_field = || AnalyzerError::InvalidCallArguments {
            subroutine: format!("mailbox.{method}"),
            detail: "expected an unpacked structure member (IEEE 1800-2023 13.5.2)".into(),
        };
        let LValue::Ident(name) =
            expression_binding::variable_lvalue(base, native, tree, session, dimensions, true)?
        else {
            return Err(invalid_field());
        };
        let shape = dimensions
            .get(&name)
            .filter(|shape| {
                ty.structure_identity().is_some()
                    && name
                        .strip_prefix(&template)
                        .is_some_and(|path| path.starts_with('.'))
                    && shape.structure_declaration().is_none()
            })
            .ok_or_else(invalid_field)?;
        (name, shape.unpacked.len(), shape.chandle)
    } else {
        (
            template.clone(),
            ty.unpacked_ranges().len(),
            ty.is_chandle(),
        )
    };
    if indices != rank {
        return Err(AnalyzerError::InvalidCallArguments {
            subroutine: format!("mailbox.{method}"),
            detail: "expected an unpacked array element (IEEE 1800-2023 13.5.2)".into(),
        });
    }
    let target = if indices == 0 {
        Expr::Ident(name)
    } else {
        let target = expression_binding::variable_lvalue(
            argument, native, tree, session, dimensions, chandle,
        )?;
        statements::expr_from_lvalue(tree, &session.types, &target, dimensions)
    };
    let handle = expression_binding::value(receiver, native, tree, session, dimensions)?;
    Ok(Some((
        Destination {
            handle,
            interface,
            member,
            template,
        },
        target,
    )))
}
