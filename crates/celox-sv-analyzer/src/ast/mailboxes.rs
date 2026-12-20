//! The built-in parameterized mailbox class (IEEE 1800-2023 15.4). A mailbox
//! is a heap object holding a queue of its messages, which the scheduler
//! operates on.
use super::*;
use celox_design::ProcessOp;
use celox_sv_syntax::{Argument, Declarations, ExprId, ExprKind, TypeSegment};
use expression_binding::objects;
use system_functions::HandleProperty;

/// The start of the class name of each `mailbox #(T)`.
const PREFIX: &str = "$builtin::mailbox#(";

/// Whether class `name` is a `mailbox #(T)`.
pub(super) fn is_class(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// The message type of a mailbox, as its class name records it.
struct Message {
    width: u32,
    signed: bool,
    two_state: bool,
    handle: Option<HandleProperty>,
    /// The class of a message that is a class, process or event handle.
    class: Option<String>,
    /// The declaration of a structure, including when held in a heap record.
    structure: Option<String>,
}

impl Message {
    /// The message type of `mailbox #(ty)`.
    fn of(
        functions: &const_functions::ConstantFunctions,
        table: &semantic_types::TyTable,
        ty: &Type,
        env: &ConstEnv,
    ) -> Converted<Self> {
        if !ty.unpacked_ranges.is_empty()
            || ty.container().is_some()
            || ty.is_unpacked_union()
            || matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal)
        {
            return Err(unsupported(
                "mailbox messages that are not integral values, unpacked structures, strings or handles",
            ));
        }
        if ty.is_chandle() {
            return Err(unsupported("mailbox messages that are chandles"));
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
                class: None,
                structure: Some(aggregate.identity().into()),
            });
        }
        let shape = casts::expr_type_from_type(functions, ty, env)
            .ok_or_else(|| unsupported("mailbox message type"))?;
        if shape.width == 0 || shape.width > 64 {
            return Err(unsupported("mailbox messages wider than 64 bits"));
        }
        let handle = match ty.kind() {
            TypeKind::String => Some(HandleProperty::String),
            TypeKind::Object | TypeKind::Process => Some(HandleProperty::Object),
            _ => None,
        };
        Ok(Self {
            width: shape.width as u32,
            signed: shape.signed && handle.is_none(),
            two_state: handle.is_some()
                || matches!(
                    ty.kind(),
                    TypeKind::Bit | TypeKind::Chandle | TypeKind::Process | TypeKind::Event
                ),
            handle,
            class: ty.class_in(table).map(|class| class.to_string()),
            structure: structure.map(|aggregate| aggregate.identity().into()),
        })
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
                (Some(HandleProperty::String), _) => 1,
                (Some(HandleProperty::Object), _) => 2,
                (None, Some(processes::CLASS)) => 3,
                (None, Some(events::CLASS)) => 4,
                (None, _) => 0,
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
            0 => (None, None),
            1 => (Some(HandleProperty::String), None),
            2 => (Some(HandleProperty::Object), Some(spelling)),
            3 => (None, Some(processes::CLASS)),
            4 => (None, Some(events::CLASS)),
            5 => (Some(HandleProperty::Object), None),
            6 => (None, None),
            _ => return None,
        };
        Some(Self {
            width,
            signed: signed != 0,
            two_state: two_state != 0,
            handle,
            class: class.map(str::to_owned),
            structure: matches!(kind, 5 | 6).then(|| spelling.to_owned()),
        })
    }

    /// The heap container parameter of the queue of messages.
    fn layout(&self) -> u64 {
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

/// The handle type of `mailbox #(T)` or `std::mailbox #(T)`, unless a class
/// of the design is named `mailbox`.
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
        None | Some([]) => return Err(unsupported("mailbox without a message type")),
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
    let message = Message::parse(class).ok_or_else(|| unsupported("mailbox class"))?;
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
        vec![bound, Expr::Literal(format!("64'd{}", message.layout()))],
    ))
}

/// A call of a method of a mailbox (15.4.2–15.4.8), as a statement or, for
/// the methods that are functions, as a value.
pub(super) fn value(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    statement: bool,
) -> Converted<Option<Expr>> {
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
    let message = Message::parse(&class).ok_or_else(|| unsupported("mailbox class"))?;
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
        return Ok(Some(events::call(op, vec![mailbox])));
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
    // A message has the type of the mailbox (15.4.9).
    let class_matches = |session: &mut Session, id| {
        expression_binding::object_native_class(tree, session, id, native, dimensions)
            == message.class
    };
    let string = expression_binding::native_string(tree, session, argument, native, dimensions);
    let message_value = if let Some(identity) = &message.structure {
        let aggregate =
            unpacked_structs::native_struct(argument, native, tree, session, dimensions)?
                .filter(|aggregate| aggregate.identity() == identity)
                .ok_or_else(|| {
                    unsupported(format!("mailbox {method} with a different structure type"))
                })?;
        let value = if !matches!(op, ProcessOp::MailboxPut | ProcessOp::MailboxTryPut)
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
    } else if matches!(op, ProcessOp::MailboxPut | ProcessOp::MailboxTryPut) {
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
        if !compatible {
            return Err(unsupported(format!(
                "mailbox {method} into a variable of another type than its messages"
            )));
        }
        expression_binding::value(argument, native, tree, session, dimensions)?
    };
    // The lowering takes the message shape from the layout, which it does
    // not pass on to the scheduler, and copies a message out as a value of
    // its signedness.
    let layout = Expr::Literal(format!("64'd{}", message.layout()));
    let signed = Expr::Literal(format!("1'd{}", u8::from(message.signed)));
    // A structure property expands to a concatenation of leaf reads.
    // Preserve the distinction from an explicit list of destinations,
    // including for structures with an entirely integral layout.
    let structure = Expr::Literal(format!("1'd{}", u8::from(message.structure.is_some())));
    Ok(Some(events::call(
        op,
        vec![mailbox, message_value, layout, signed, structure],
    )))
}
