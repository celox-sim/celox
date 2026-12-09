//! Array locator methods (IEEE 1800-2023 7.12.1) and iterator index
//! querying (7.12.4).
//!
//! A locator call binds to an [`ObjectOp::Locator`] call that the frontend
//! lowers as a loop where the call is evaluated. The `with` expression reads
//! the element and its index through two hidden locals of the enclosing
//! procedural body, the way `foreach` declares its loop variables.
use super::*;
use celox_sv_syntax::{Declarations, ExprId, ExprKind};
use system_functions::{
    ContainerKind, ContainerLayout, ContainerOp, Locator, LocatorKey, LocatorMethod, LocatorSource,
};

/// Where the locals that locator methods declare while a procedural body
/// binds its expressions are collected, which the body then declares (see
/// [`procedural::BodyBuilder`]). The locals are kept in the session, by the
/// sink's id: binding contexts pass the sink by copy, and binding has the
/// session by `&mut`.
#[derive(Debug, Clone)]
pub(super) struct LocalSink {
    id: u64,
    /// What joins the source name and the site in a local's name.
    prefix: Arc<str>,
    /// Whether that names the body's subroutine (see `LocalVariable::owned`).
    owned: bool,
}

/// A body's sink is its own: binding contexts compare equal regardless.
impl PartialEq for LocalSink {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for LocalSink {}

impl LocalSink {
    pub(super) fn new(session: &mut Session, prefix: usize) -> Self {
        Self::open(session, format!("@{prefix}."), false)
    }

    /// The sink of the body of subroutine `owner`, whose locals its name
    /// tells apart from those of every other body, in every analysis that
    /// lowers it (see `BodyBuilder::declare`).
    pub(super) fn owned(session: &mut Session, owner: &str) -> Self {
        Self::open(
            session,
            format!("%{:016x}@", fxhash::hash64(&(owner, "locator"))),
            true,
        )
    }

    fn open(session: &mut Session, prefix: String, owned: bool) -> Self {
        session.next_locator_sink += 1;
        Self {
            id: session.next_locator_sink,
            prefix: prefix.into(),
            owned,
        }
    }

    /// Declare local `source` of the locator call at `site`. The name joins
    /// what tells the body apart from the others of the scope, its
    /// subroutine or the local counter when it started, and the site.
    pub(super) fn declare(
        &self,
        site: &str,
        source: &str,
        r#type: Type,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dims: &PackedDimensions,
    ) -> String {
        let name = format!("{source}{}{site}", self.prefix);
        if session
            .locator_locals
            .get(&self.id)
            .is_some_and(|locals| locals.iter().any(|local| local.name == name))
        {
            return name;
        }
        // The local is declared where the call is (IEEE 1800-2023 6.18).
        let mut r#type = procedural::scoped_type(r#type, &dims.const_env);
        semantic_types::bind_declared(
            &mut session.types,
            &tree.functions,
            &mut r#type,
            &dims.const_env,
        );
        let r#type = super::ir_type(session, &tree.functions, r#type, &dims.const_env);
        session
            .locator_locals
            .entry(self.id)
            .or_default()
            .push(LocalVariable {
                name: name.clone(),
                source_name: source.to_string(),
                r#type,
                owned: self.owned,
            });
        name
    }

    /// The locals declared since the last call.
    pub(super) fn take(&self, session: &mut Session) -> Vec<LocalVariable> {
        session
            .locator_locals
            .get_mut(&self.id)
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Forget the sink, once its body is complete.
    pub(super) fn close(&self, session: &mut Session) {
        session.locator_locals.remove(&self.id);
    }
}

/// Give an implicit process its array-method locals, as in a procedural body.
pub(super) fn with_locals<T>(
    session: &mut Session,
    counter: &mut usize,
    locals: &mut Vec<LocalVariable>,
    dims: &PackedDimensions,
    bind: impl FnOnce(&mut Session, &PackedDimensions) -> Converted<T>,
) -> Converted<T> {
    let sink = LocalSink::new(session, *counter);
    let mut scope = dims.clone();
    scope.locator_locals = Some(sink.clone());
    let result = bind(session, &scope);
    let declared = sink.take(session);
    *counter += declared.len();
    locals.extend(declared);
    sink.close(session);
    result
}

/// The iterator of an enclosing `with` expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Iterator {
    source: String,
    /// The name of the index querying method (7.12.4), if the iterator has
    /// one.
    method: String,
    /// The local holding the index.
    index: String,
    wildcard_index: bool,
    /// For elements of unpacked structure type kept as records, the
    /// container and the local holding the record of the element.
    record: Option<(Arc<ContainerType>, String)>,
}

impl Iterator {
    pub(super) fn hide_index(scope: &mut PackedDimensions) {
        Arc::make_mut(&mut scope.locator_iterators)
            .last_mut()
            .unwrap()
            .wildcard_index = true;
    }

    pub(super) fn scope(
        dims: &PackedDimensions,
        names: (&str, &str),
        index: &str,
        element: &Type,
        index_type: &Type,
        record: Option<(Arc<ContainerType>, String)>,
    ) -> PackedDimensions {
        let (iterator, method) = names;
        // The iterator is visible in the with expression only (7.12).
        let mut scope = dims.clone();
        let shape = procedural::dimensions_from_type(element);
        for key in parameters::binding_keys(iterator, &scope.const_env, shape.packed.len()) {
            scope.const_env.remove(&key);
        }
        scope.parameter_values.remove(iterator);
        if record.is_some() {
            scope.remove(iterator);
            scope.expression_signedness.remove(iterator);
        } else {
            scope.insert(iterator.to_owned(), shape);
            scope
                .expression_signedness
                .insert(iterator.to_owned(), element.is_signed());
        }
        Arc::make_mut(&mut scope.locator_iterators).push(Iterator {
            source: iterator.to_owned(),
            method: method.to_owned(),
            index: index.to_string(),
            wildcard_index: false,
            record,
        });
        scope.insert(
            index.to_string(),
            procedural::dimensions_from_type(index_type),
        );
        scope
            .expression_signedness
            .insert(index.to_string(), index_type.is_signed());
        scope
    }
}

pub(super) fn record_handle_type() -> Type {
    let mut handle = Type::new(TypeKind::Object);
    handle.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("31".into()),
        ConstExpr::Literal("0".into()),
    ));
    handle
}

/// The array a locator method searches.
enum Array {
    Container(Arc<ContainerType>),
    Fixed {
        left: i128,
        right: i128,
        element: Type,
        /// The container that holds a fixed-size array class property,
        /// whose positions are not its indices (see
        /// `classes::Property::storage`).
        storage: Option<Arc<ContainerType>>,
    },
}

impl Array {
    fn element(&self) -> &Type {
        match self {
            Self::Container(container) => &container.element,
            Self::Fixed { element, .. } => element,
        }
    }

    fn wildcard_index(&self) -> bool {
        matches!(self, Self::Container(container) if container.layout.kind.wildcard_index())
    }

    fn index(&self) -> Type {
        match self {
            // A wildcard locator iterates opaque heap keys internally. Its
            // caller can observe the elements, but cannot query their indices.
            _ if self.wildcard_index() => {
                type_binding::builtin_type("string", None).expect("string is a builtin type")
            }
            Self::Container(container) => {
                container.key.clone().unwrap_or_else(procedural::int_type)
            }
            Self::Fixed { .. } => procedural::int_type(),
        }
    }

    /// The queue of elements or indices returned by this locator (7.12.1).
    fn result(
        &self,
        method: LocatorMethod,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dims: &PackedDimensions,
    ) -> Converted<Arc<ContainerType>> {
        if method.returns_index() {
            let queue = containers::queue_of(self.index(), tree, session, dims)?;
            return Ok(queue.container().expect("a queue type").clone());
        }
        let Self::Container(container) = self else {
            let queue = containers::queue_of(self.element().clone(), tree, session, dims)?;
            return Ok(queue.container().expect("a queue type").clone());
        };
        let (layout, record) = (&container.layout, container.record.clone());
        Ok(Arc::new(ContainerType {
            key: None,
            layout: ContainerLayout {
                kind: ContainerKind::Queue { capacity: 0 },
                ..layout.clone()
            },
            element: self.element().clone(),
            record,
            fixed: None,
            binding: Default::default(),
        }))
    }
}

/// A locator method call, before its `with` expression is bound.
struct Call {
    method: LocatorMethod,
    base: ExprId,
    array: Array,
    iterator: String,
    index_method: String,
    predicate: Option<ExprId>,
}

fn parse(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Call>> {
    let (method_call, predicate) = match &native.expression(id).kind {
        ExprKind::ArrayMethodWith {
            expression,
            predicate,
        } => (*expression, Some(*predicate)),
        ExprKind::Call { .. } | ExprKind::Member { .. } => (id, None),
        _ => return Ok(None),
    };
    let (member, arguments) = match &native.expression(method_call).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        _ => (method_call, &[][..]),
    };
    let ExprKind::Member {
        expression: base,
        separator,
        name,
    } = &native.expression(member).kind
    else {
        return Ok(None);
    };
    let Some(method) = LocatorMethod::from_name(&name.spelling) else {
        return Ok(None);
    };
    if separator != "." {
        return Ok(None);
    }
    let Some(array) = array(*base, native, tree, session, dims)? else {
        return Ok(None);
    };
    if predicate.is_none()
        && !method.finds()
        && array
            .element()
            .container()
            .is_some_and(|c| c.fixed.is_some())
    {
        return Err(AnalyzerError::IllegalOperand {
            operator: name.spelling.clone(),
            operand: "unpacked array",
        });
    }
    if method.returns_index() && array.wildcard_index() {
        return Err(unsupported(
            "array locator returning a wildcard associative index (IEEE 1800-2023 7.8.1)",
        ));
    }
    // `a.min()` lists one empty argument.
    let arguments = match arguments {
        [argument] if argument.name.is_none() && argument.value.is_none() => &[],
        arguments => arguments,
    };
    let mut names = Vec::new();
    for argument in arguments {
        if argument.name.is_some() {
            return Err(unsupported("named array locator method argument"));
        }
        names.push(match argument.value {
            None => None,
            Some(value) => match &native.expression(value).kind {
                ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
                _ => return Err(unsupported("array locator method iterator argument")),
            },
        });
    }
    if names.len() > 2 {
        return Err(unsupported("array locator method arguments"));
    }
    if predicate.is_none() && !names.is_empty() {
        return Err(AnalyzerError::Parse(format!(
            "`{}` names an iterator without a with clause (IEEE 1800-2023 7.12)",
            name.spelling
        )));
    }
    if predicate.is_none() && method.finds() {
        return Err(AnalyzerError::Parse(format!(
            "`{}` requires a with clause (IEEE 1800-2023 7.12.1)",
            name.spelling
        )));
    }
    let mut names = names.into_iter();
    Ok(Some(Call {
        method,
        base: *base,
        array,
        iterator: names.next().flatten().unwrap_or_else(|| "item".into()),
        index_method: names.next().flatten().unwrap_or_else(|| "index".into()),
        predicate,
    }))
}

/// Chandles have no relational operators to order them (6.14, 7.12.1).
fn min_max_chandles() -> AnalyzerError {
    AnalyzerError::IllegalChandleUse {
        detail: "the minimum or maximum of chandles".into(),
    }
}

/// The array that `base` names, if it is an unpacked array whose elements a
/// locator method can return.
fn array(
    base: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Array>> {
    if let Some(container) = containers::native_type(base, native, tree, session, dims)? {
        // A fixed-size array property whose range does not run from 0 up
        // is searched by its indices, which `item.index` and the index
        // methods return (7.12.4).
        if let Some((left, right)) = container.fixed
            && (left != 0 || right < left)
        {
            return Ok(Some(Array::Fixed {
                left,
                right,
                element: container.element.clone(),
                storage: Some(container),
            }));
        }
        return Ok(Some(Array::Container(container)));
    }
    let Some((name, prefix)) = containers::fixed_receiver(base, tree) else {
        return Ok(None);
    };
    let Some(shape) = dims.get(&name) else {
        return Ok(None);
    };
    if containers::holds_container(shape, tree, session, dims) || shape.unpacked.is_empty() {
        return Ok(None);
    }
    if prefix.len() >= shape.unpacked.len() {
        return Ok(None);
    }
    if shape.is_unpacked_union() {
        return Err(unsupported(
            "array locator method on unpacked union elements",
        ));
    }
    let bound = |expr: &ConstExpr| {
        eval_ast_const_expr(&tree.functions, expr, &dims.const_env)
            .ok_or_else(|| unsupported("nonconstant fixed array bounds"))
    };
    let left = bound(&shape.unpacked[prefix.len()].left)?;
    let right = bound(&shape.unpacked[prefix.len()].right)?;
    let depth = prefix.len() + 1;
    let element = if depth < shape.unpacked.len() {
        let mut row = type_names::declared_type(shape)
            .cloned()
            .ok_or_else(|| unsupported("fixed array locator element type"))?;
        row.unpacked_ranges_mut().drain(..depth);
        semantic_types::bind_declared(
            &mut session.types,
            &tree.functions,
            &mut row,
            &dims.const_env,
        );
        let mut storage =
            (*containers::fixed_storage(&row, &session.types, tree, dims, "locator row")?).clone();
        storage.binding = row.binding.clone();
        containers::of(storage)
    } else if shape.real {
        type_binding::builtin_type(if shape.shortreal { "shortreal" } else { "real" }, None)
            .expect("builtin floating-point type")
    } else if shape.string {
        type_binding::builtin_type("string", None).expect("string is a builtin type")
    } else if let Some(class) = expression_binding::objects::shape_class(shape, tree, session, dims)
    {
        classes::handle(&mut session.types, &class)
    } else {
        let mut ty = Type::new(if shape.is_2state {
            TypeKind::Bit
        } else {
            TypeKind::Logic
        });
        ty.is_signed = shape.signed;
        ty.packed_ranges = shape
            .packed
            .iter()
            .map(|dimension| PackedRange::new(dimension.left.clone(), dimension.right.clone()))
            .collect();
        ty.members = shape.members.clone();
        ty.signed_element_depth = shape.signed_element_depth;
        ty = ty.with_chandle(shape.chandle);
        // The element keeps the enumerated type of the array's elements,
        // even where the shape records no members of it.
        ty.keep_enumeration(shape.retained_enumeration());
        ty
    };
    Ok(Some(Array::Fixed {
        left,
        right,
        element,
        storage: None,
    }))
}

/// The queue type that locator call `id` returns, if it is one.
pub(super) fn result_type(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Arc<ContainerType>>> {
    let Some(call) = parse(id, native, tree, session, dims)? else {
        return Ok(None);
    };
    call.array
        .result(call.method, tree, session, dims)
        .map(Some)
}

/// Bind locator call `id`, if it is one.
pub(super) fn bind(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let Some(call) = parse(id, native, tree, session, dims)? else {
        return Ok(None);
    };
    let sink = dims
        .locator_locals
        .as_ref()
        .ok_or_else(|| unsupported("array locator method outside a procedural body"))?;
    let element = call.array.element().clone();
    // An element kept as a record is read through its record handle, as
    // `q[i].m` reads it.
    let record = match &call.array {
        Array::Container(container)
        | Array::Fixed {
            storage: Some(container),
            ..
        } if container.record.is_some() => Some(container.clone()),
        _ => None,
    };
    // The tokens of the call tell it apart from the calls in its arguments.
    let tokens = native.expression(id).tokens;
    let site = format!("{}.{}", tokens.start, tokens.end);
    let local_type = if record.is_some() {
        record_handle_type()
    } else {
        element.clone()
    };
    // The iterator and the index method may have the same name.
    let iterator = sink.declare(
        &format!("{site}.item"),
        &call.iterator,
        local_type,
        tree,
        session,
        dims,
    );
    let index = sink.declare(
        &format!("{site}.index"),
        &call.index_method,
        call.array.index(),
        tree,
        session,
        dims,
    );
    let position = match &call.array {
        Array::Fixed { left, right, .. }
            if LocatorSource::fixed_index_width(*left, *right) > 32 =>
        {
            sink.declare(
                &format!("{site}.position"),
                "$celox_position",
                procedural::vector_type(LocatorSource::fixed_index_width(*left, *right), true),
                tree,
                session,
                dims,
            )
        }
        _ => index.clone(),
    };
    let (predicate, key) = match call.predicate {
        Some(predicate) => {
            let mut scope = Iterator::scope(
                dims,
                (&call.iterator, &call.index_method),
                &index,
                &element,
                &call.array.index(),
                record
                    .clone()
                    .map(|container| (container, iterator.clone())),
            );
            if call.array.wildcard_index() {
                Iterator::hide_index(&mut scope);
            }
            // A find tests its expression as a Boolean, and `unique`
            // compares the values for equality, either of which takes a
            // chandle (6.14); the order `min` and `max` take does not.
            let mut value = if call.method.finds() {
                expression_binding::condition(predicate, tree, session, &scope)?
            } else if matches!(call.method, LocatorMethod::Min | LocatorMethod::Max) {
                expression_binding::value(predicate, native, tree, session, &scope)?
            } else {
                expression_binding::bind_chandle_value(
                    predicate, native, tree, session, &scope, None,
                )?
            };
            if expression_types::type_of(tree, session, predicate, native, &scope).is_ok_and(|ty| {
                matches!(session.types.data(ty), semantic_types::TyData::Array { .. })
            }) {
                return Err(AnalyzerError::IllegalOperand {
                    operator: "array locator with".into(),
                    operand: "unpacked array",
                });
            }
            let key = if call.method.finds() {
                None
            } else if expression_binding::string_value(&value, &scope) {
                Some(LocatorKey::String)
            } else if expression_binding::real_value(&value, &scope) {
                Some(LocatorKey::Real)
            } else {
                let r#type = dimensions::bound_bits_type(tree, &value, &scope)
                    .ok_or_else(|| unsupported("nonintegral locator comparison key"))?;
                value = Expr::Resize {
                    expr: Box::new(value),
                    width: r#type.width,
                    signed: r#type.signed,
                };
                Some(LocatorKey::Integral {
                    width: r#type.width.try_into().map_err(|_| {
                        unsupported("locator key width exceeds addressable storage")
                    })?,
                    signed: r#type.signed,
                })
            };
            procedural::rename_expr_idents(&mut value, &mut |name| {
                if *name == call.iterator {
                    *name = iterator.clone();
                }
                None
            });
            (value, key)
        }
        None => {
            let key = match &call.array {
                _ if element.kind() == TypeKind::String => LocatorKey::String,
                _ if matches!(element.kind(), TypeKind::Real | TypeKind::Shortreal) => {
                    LocatorKey::Real
                }
                _ if element.is_chandle()
                    && matches!(call.method, LocatorMethod::Min | LocatorMethod::Max) =>
                {
                    return Err(min_max_chandles());
                }
                _ if element.class_in(&session.types).is_some()
                    || element.is_unpacked_struct_in(&session.types)
                    || element.container().is_some() =>
                {
                    return Err(unsupported(
                        "array locator method comparing nonintegral elements requires a with expression",
                    ));
                }
                _ => {
                    let bits =
                        casts::expr_type_from_type(&tree.functions, &element, &dims.const_env)
                            .ok_or_else(|| unsupported("nonintegral locator comparison key"))?;
                    LocatorKey::Integral {
                        width: bits.width.try_into().map_err(|_| {
                            unsupported("locator key width exceeds addressable storage")
                        })?,
                        signed: bits.signed,
                    }
                }
            };
            let value = Expr::Ident(iterator.clone());
            let value = if let Some(container) = &record {
                containers::element_read(container, &session.types, value)
            } else {
                value
            };
            (value, Some(key))
        }
    };
    let predicate = if key == Some(LocatorKey::Real) {
        unpacked_structs::real_bits(false, predicate)
    } else {
        predicate
    };
    if matches!(call.method, LocatorMethod::Min | LocatorMethod::Max) && key.is_none() {
        return Err(AnalyzerError::Parse("invalid array locator call".into()));
    }
    let mut captures = Vec::new();
    let (source, array) = match &call.array {
        Array::Container(container) => (
            LocatorSource::Container(container.layout.clone()),
            expression_binding::value(call.base, native, tree, session, dims)?,
        ),
        Array::Fixed {
            left,
            right,
            storage: Some(storage),
            ..
        } => {
            let receiver = expression_binding::value(call.base, native, tree, session, dims)?;
            let saved = sink.declare(
                &format!("{site}.array"),
                "$celox_array",
                record_handle_type(),
                tree,
                session,
                dims,
            );
            captures = vec![Expr::Ident(saved.clone()), receiver];
            let offset = containers::fixed_position(storage, Expr::Ident(position.clone()))?;
            let value = containers::call(
                ContainerOp::Get,
                storage.layout.clone(),
                vec![Expr::Ident(saved), offset],
            );
            (
                LocatorSource::Fixed {
                    left: *left,
                    right: *right,
                },
                storage
                    .layout
                    .decode_element(value, containers::scalar_call),
            )
        }
        Array::Fixed { left, right, .. } => {
            let (array, initializers) = fixed_element(
                call.base,
                &position,
                &site,
                element.container().map(AsRef::as_ref),
                tree,
                session,
                dims,
            )?;
            captures = initializers;
            (
                LocatorSource::Fixed {
                    left: *left,
                    right: *right,
                },
                array,
            )
        }
    };
    let result = call.array.result(call.method, tree, session, dims)?;
    let locator = Locator {
        method: call.method,
        source,
        result: result.layout.clone(),
        box_result: if call.method.returns_index()
            || matches!(&call.array, Array::Fixed { storage: None, .. })
        {
            result.record.clone()
        } else {
            None
        },
        // A queue of keys supplies its record layout when a key spans heap words.
        seen_record: if let Some(LocatorKey::Integral { width, signed }) = key
            && matches!(
                call.method,
                LocatorMethod::Unique | LocatorMethod::UniqueIndex
            ) {
            let ty = containers::queue_of(
                procedural::vector_type(width as usize, signed),
                tree,
                session,
                dims,
            )?;
            ty.container().expect("a queue type").record.clone()
        } else {
            None
        },
        key,
    };
    let mut args = vec![
        array,
        predicate,
        Expr::Ident(iterator),
        Expr::Ident(index),
        Expr::Ident(position),
    ];
    args.extend(captures);
    Ok(Some(classes::object_call(ObjectOp::Locator(locator), args)))
}

/// Read a row element at the method's iterator index. Evaluate the row's
/// selectors once before traversal, even if the predicate changes their values.
pub(super) fn fixed_element(
    base: ExprId,
    index: &str,
    site: &str,
    row: Option<&ContainerType>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<(Expr, Vec<Expr>)> {
    let (name, prefix) = containers::fixed_receiver(base, tree).expect("fixed method receiver");
    let sink = dims
        .locator_locals
        .as_ref()
        .expect("array method in procedural scope");
    let mut indices = Vec::new();
    let mut captures = Vec::new();
    for (n, selector) in prefix.into_iter().enumerate() {
        let value = expression_binding::value(selector, tree.declarations(), tree, session, dims)?;
        let bits = dimensions::bound_bits_type(tree, &value, dims)
            .ok_or_else(|| unsupported("fixed array selector type"))?;
        let local = sink.declare(
            &format!("{site}.row{n}"),
            "$celox_row",
            procedural::vector_type(bits.width, bits.signed),
            tree,
            session,
            dims,
        );
        indices.push(ConstExpr::Ident(local.clone()));
        captures.extend([Expr::Ident(local), value]);
    }
    indices.push(ConstExpr::Ident(index.to_string()));
    if let Some(row) = row {
        let ranges = &dims.get(&name).expect("fixed variable").unpacked[indices.len()..];
        let value = containers::fixed_variable_row(
            &name,
            ranges,
            &mut indices,
            row,
            tree,
            &session.types,
            dims,
        )?;
        return Ok((value, captures));
    }
    let string = dims
        .get(&name)
        .is_some_and(|s| s.string && s.unpacked.len() == indices.len());
    let lhs = selects::lvalue_from_indices(tree, name, indices, dims)?;
    let value = statements::expr_from_lvalue(tree, &session.types, &lhs, dims);
    let value = if string {
        expression_binding::string_call(StringOp::FromHandle, vec![value])
    } else {
        value
    };
    Ok((value, captures))
}

/// The container and the record handle of the iterator that `id` names when
/// the elements it visits are kept as records, for member reads such as
/// `item.m` (see `containers::element_member`).
pub(super) fn record_iterator(
    id: ExprId,
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<(Arc<ContainerType>, Expr)> {
    let ExprKind::Name(name) = &native.expression(id).kind else {
        return None;
    };
    let name = instances::normalize_identifier(&name.spelling);
    let iterator = dims
        .locator_iterators
        .iter()
        .rev()
        .find(|iterator| iterator.source == name)?;
    let (container, handle) = iterator.record.as_ref()?;
    Some((container.clone(), Expr::Ident(handle.clone())))
}

/// A query of the index of the iterator of an enclosing `with` expression,
/// such as `item.index` (IEEE 1800-2023 7.12.4).
pub(super) fn index(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    if dims.locator_iterators.is_empty() {
        return Ok(None);
    }
    // The whole value of an element kept as a record.
    if let Some((container, handle)) = record_iterator(id, native, dims) {
        return Ok(Some(containers::element_read(
            &container,
            &session.types,
            handle,
        )));
    }
    let (member, arguments) = match &native.expression(id).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, arguments.as_slice()),
        ExprKind::Member { .. } => (id, &[][..]),
        _ => return Ok(None),
    };
    let ExprKind::Member {
        expression: base,
        separator,
        name,
    } = &native.expression(member).kind
    else {
        return Ok(None);
    };
    let ExprKind::Name(receiver) = &native.expression(*base).kind else {
        return Ok(None);
    };
    let receiver = instances::normalize_identifier(&receiver.spelling);
    // An inner iterator hides an outer one of the same name.
    let Some(iterator) = dims
        .locator_iterators
        .iter()
        .rev()
        .find(|iterator| iterator.source == receiver)
    else {
        return Ok(None);
    };
    if separator != "." || iterator.method != name.spelling.as_str() {
        return Ok(None);
    }
    if iterator.wildcard_index {
        return Err(unsupported(
            "iterator index query on a wildcard associative array (IEEE 1800-2023 7.12.4)",
        ));
    }
    // A bare member can denote a field of the element. The optional index
    // method name lets a with clause address both values (7.12.4).
    if member == id {
        let field = instances::normalize_identifier(&name.spelling);
        if iterator.record.as_ref().is_some_and(|(storage, _)| {
            storage
                .element_struct(&session.types)
                .is_some_and(|s| s.member(&field).is_some())
                || storage.element.members.iter().any(|m| m.name() == field)
        }) || dims
            .get(&receiver)
            .is_some_and(|shape| shape.members.iter().any(|m| m.name() == field))
            || expression_binding::objects::property(tree, session, id, native, dims)?.is_some()
        {
            return Ok(None);
        }
    }
    let arguments = match arguments {
        [argument] if argument.name.is_none() && argument.value.is_none() => &[],
        arguments => arguments,
    };
    match arguments {
        [] => {}
        [argument] if argument.name.is_none() => {
            let dimension = match argument.value {
                Some(value) => {
                    constant_binding::bind(value, tree, session, dims)?.and_then(|value| {
                        eval_ast_const_expr(&tree.functions, &value, &dims.const_env)
                    })
                }
                None => None,
            };
            if dimension != Some(1) {
                return Err(unsupported(
                    "iterator index query of a dimension other than the first",
                ));
            }
        }
        _ => return Err(unsupported("iterator index query arguments")),
    }
    Ok(Some(Expr::Ident(iterator.index.clone())))
}
