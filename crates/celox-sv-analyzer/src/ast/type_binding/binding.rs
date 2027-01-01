//! Datatype semantics scheduled exclusively by authored native handles.
use super::*;
use celox_sv_syntax::{Dimension, DimensionKind, ExprId, ExprKind};

pub(in crate::ast) fn bind(
    root: TypeId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Type>> {
    bind_in(root, tree.declarations(), tree, session, context)
}

pub(in crate::ast) fn bind_in(
    root: TypeId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Type>> {
    let mut ty = bind_in_mode(root, native, tree, session, context, BindingMode::Use)?;
    if let Some(ty) = &mut ty {
        semantic_types::bind_declared(&mut session.types, &tree.functions, ty, &context.const_env);
    }
    Ok(ty)
}

/// Bind the element of the sole unsized packed dimension of an
/// imported DPI argument. Dimensions inside a typedef still apply.
pub(in crate::ast) fn dpi_packed_element(
    root: TypeId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Type>> {
    bind_in_mode(
        root,
        tree.declarations(),
        tree,
        session,
        context,
        BindingMode::DpiPackedElement,
    )
}

/// Typedef discovery precedes enum constant resolution, so dependent aliases
/// may still have provisional widths. The initial pass can also wait for
/// enclosing constants before specializing a class default.
pub(in crate::ast) fn bind_alias_in(
    root: TypeId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    defer_defaults: bool,
) -> Converted<Option<Type>> {
    bind_in_mode(
        root,
        native,
        tree,
        session,
        context,
        BindingMode::Alias { defer_defaults },
    )
}

#[derive(Clone, Copy)]
enum BindingMode {
    Use,
    DpiPackedElement,
    Alias { defer_defaults: bool },
}

impl BindingMode {
    fn specialize(
        self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        generic: &str,
        arguments: &[celox_sv_syntax::Argument],
        context: &PackedDimensions,
    ) -> Converted<Option<String>> {
        if matches!(
            self,
            Self::Alias {
                defer_defaults: true
            }
        ) {
            super::super::classes::specializations::specialize_if_ready(
                tree, session, generic, arguments, context,
            )
        } else {
            super::super::classes::specializations::specialize(
                tree, session, generic, arguments, context,
            )
            .map(Some)
        }
    }
}

// Keep member-array binding temporaries off the recursive type-binding frame.
fn append_member_dimensions(
    values: &mut Vec<Type>,
    dimensions: &[Dimension],
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<()> {
    // A dynamic array, queue or associative array member (7.2.1, 7.4): the
    // member is a container, which the structure's flat value holds by its
    // handle. An associative array is indexed by `*` or by a type: a data
    // type, a type name or a class (7.8).
    let container = match dimensions.first().map(|dimension| &dimension.kind) {
        Some(DimensionKind::Unsized | DimensionKind::Queue(_) | DimensionKind::Wildcard) => true,
        Some(DimensionKind::Index(id)) => match &native.expression(*id).kind {
            celox_sv_syntax::ExprKind::Type(_) => true,
            celox_sv_syntax::ExprKind::Name(name) => {
                let name = instances::normalize_identifier(&name.spelling);
                context.type_aliases.contains_key(&name)
                    || context.get(&name).is_none()
                        && super::super::classes::resolve(tree, session, &name).is_some()
            }
            _ => false,
        },
        _ => false,
    };
    if container {
        let ty = values
            .pop()
            .ok_or_else(|| unsupported("structure member type"))?;
        values.push(containers::with_dimensions(
            ty, dimensions, tree, session, context,
        )?);
        return Ok(());
    }
    let mut bound = |id| {
        constant_binding::expression(
            id,
            native,
            tree,
            session,
            &context.const_env,
            &context.type_aliases,
        )?
        .ok_or_else(|| unsupported("unresolved structure member array dimension"))
    };
    let ranges = dimensions
        .iter()
        .map(|dimension| match dimension.kind {
            DimensionKind::Range { left, right } => {
                Ok(UnpackedRange::new(bound(left)?, bound(right)?))
            }
            DimensionKind::Index(size) => Ok(UnpackedRange::sized(bound(size)?)),
            _ => Err(unsupported("non-fixed structure member array dimension")),
        })
        .collect::<Converted<Vec<_>>>()?;
    types::validate_unpacked_dimension_sizes(&tree.functions, &ranges, &context.const_env)?;
    let ty = values
        .pop()
        .ok_or_else(|| unsupported("structure member type"))?;
    values.push(type_with_unpacked_ranges(ty, ranges)?);
    Ok(())
}

/// Bind an aggregate type as soon as its members are, so that binding the
/// type that holds it converts one level (see
/// [`semantic_types::bind_declared`]): a deeply nested declaration would
/// otherwise be converted in one deep recursion.
fn bind_nested(
    ty: &mut Type,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) {
    semantic_types::bind_declared(&mut session.types, &tree.functions, ty, &context.const_env);
}

fn bind_in_mode(
    root: TypeId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    mode: BindingMode,
) -> Converted<Option<Type>> {
    enum Job {
        Enter(TypeId),
        Void,
        MemberDimensions(Vec<celox_sv_syntax::Dimension>),
        Enum(TypeId, Vec<PackedRange>),
        Aggregate {
            owner: Arc<str>,
            scope: Option<Arc<str>>,
            union: bool,
            soft: bool,
            tagged: bool,
            voids: Vec<bool>,
            signed: bool,
            names: Vec<String>,
            defaults: Vec<Option<celox_sv_syntax::ExprId>>,
            ranges: Vec<PackedRange>,
            packed: bool,
        },
    }
    let mut jobs = vec![Job::Enter(root)];
    let mut values = Vec::<Type>::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Void => values.push(Type::new(TypeKind::Bit)),
            Job::MemberDimensions(dimensions) => {
                append_member_dimensions(&mut values, &dimensions, native, tree, session, context)?;
            }
            Job::Enter(id) => {
                let data = native.data_type(id);
                let ranges = if id == root && matches!(mode, BindingMode::DpiPackedElement) {
                    Vec::new()
                } else if matches!(data.kind, DataTypeKind::Struct { .. }) {
                    bind_ranges(&data.packed_dimensions, tree, session, context)?
                } else {
                    packed_ranges(&data.packed_dimensions, tree, session, context)?
                };
                match &data.kind {
                    DataTypeKind::Implicit => {
                        let mut ty = Type::implicit();
                        ty.is_signed = data.signed.unwrap_or(false);
                        ty.packed_ranges = ranges;
                        values.push(ty);
                    }
                    DataTypeKind::Builtin(name) => {
                        let Some(mut ty) = builtin_type_in(&mut session.types, name, data.signed)
                        else {
                            return Ok(None);
                        };
                        if ty.is_chandle() {
                            session.types.declare_chandle();
                        }
                        if ty.packed_ranges.is_empty() {
                            ty.packed_ranges = ranges;
                        }
                        values.push(ty);
                    }
                    DataTypeKind::Named(path) => {
                        if let Some(ty) =
                            super::super::processes::builtin_type(path, tree, session, context)?
                        {
                            values.push(types::enclose_aliased_packed_type(*ty, ranges));
                            continue;
                        }
                        // A class with a parameter value assignment, or one
                        // whose defaults the name alone refers to (IEEE
                        // 1800-2023 8.25).
                        if let [part] = path.as_slice() {
                            let name = normalize_identifier(&part.name.spelling);
                            if (part.arguments.is_some()
                                || !context.type_aliases.contains_key(&name))
                                && let Some(name) =
                                    super::super::classes::resolve(tree, session, &name)
                                && super::super::classes::is_parameterized(tree, session, &name)
                            {
                                let Some(name) = mode.specialize(
                                    tree,
                                    session,
                                    &name,
                                    part.arguments.as_deref().unwrap_or_default(),
                                    context,
                                )?
                                else {
                                    return Ok(None);
                                };
                                values
                                    .push(super::super::classes::handle(&mut session.types, &name));
                                continue;
                            }
                        }
                        if let [package, class, member] = path.as_slice() {
                            let name = scope::qualified_name(
                                tree,
                                &normalize_identifier(&package.name.spelling),
                                &normalize_identifier(&class.name.spelling),
                            );
                            if let Some(class) =
                                class_scope_named(class, tree, session, context, mode, name)?
                            {
                                let member = normalize_identifier(&member.name.spelling);
                                let Some(ty) = super::super::classes::specializations::member_type(
                                    tree, session, &class, &member,
                                ) else {
                                    let error = member_type_error(tree, session, &class, &member);
                                    if matches!(
                                        mode,
                                        BindingMode::Alias {
                                            defer_defaults: true
                                        }
                                    ) && error.is_unsupported()
                                    {
                                        return Ok(None);
                                    }
                                    return Err(error);
                                };
                                values.push(types::enclose_aliased_packed_type(ty, ranges));
                                continue;
                            }
                        }
                        // A type that a class declares, `C::T` (IEEE 1800-2023
                        // 8.23, 8.25.1).
                        if let [scope, member] = path.as_slice()
                            && let Some(class) = class_scope(scope, tree, session, context, mode)?
                        {
                            let member = normalize_identifier(&member.name.spelling);
                            let Some(ty) = super::super::classes::specializations::member_type(
                                tree, session, &class, &member,
                            ) else {
                                let error = member_type_error(tree, session, &class, &member);
                                if matches!(
                                    mode,
                                    BindingMode::Alias {
                                        defer_defaults: true
                                    }
                                ) && error.is_unsupported()
                                {
                                    return Ok(None);
                                }
                                return Err(error);
                            };
                            values.push(types::enclose_aliased_packed_type(ty, ranges));
                            continue;
                        }
                        if path.iter().any(|part| part.arguments.is_some()) {
                            // A specialization is made where the class is
                            // declared, from its declaration.
                            let imported = scope::imported(tree);
                            let class = match path.as_slice() {
                                [part] => imported
                                    .aliases
                                    .get(&normalize_identifier(&part.name.spelling))
                                    .cloned(),
                                [package, member] => Some(scope::qualified_name(
                                    tree,
                                    &normalize_identifier(&package.name.spelling),
                                    &normalize_identifier(&member.name.spelling),
                                )),
                                _ => None,
                            };
                            if let Some(class) = class.as_deref().and_then(|class| {
                                session
                                    .foreign
                                    .contains(class)
                                    .then(|| class.to_owned())
                                    .or_else(|| {
                                        super::super::classes::resolve(tree, session, class)
                                            .filter(|resolved| session.foreign.contains(resolved))
                                    })
                            }) {
                                let arguments = path
                                    .last()
                                    .and_then(|part| part.arguments.as_deref())
                                    .unwrap_or_default();
                                let Some(name) =
                                    mode.specialize(tree, session, &class, arguments, context)?
                                else {
                                    return Ok(None);
                                };
                                values.push(types::enclose_aliased_packed_type(
                                    super::super::classes::handle(&mut session.types, &name),
                                    ranges,
                                ));
                                continue;
                            }
                            if let Some(class) = class.filter(|class| {
                                imported
                                    .classes
                                    .iter()
                                    .any(|known| known.name.starts_with(&format!("{class}#(")))
                                    || imported.aliases.values().any(|known| known == class)
                            }) {
                                return Err(unsupported(format!(
                                    "specialization of parameterized class `{class}` outside the scope that declares it"
                                )));
                            }
                            return unresolved_specialization(
                                tree,
                                session,
                                context,
                                path,
                                use_site(native, tree, data),
                            );
                        }
                        let name = match path.as_slice() {
                            [part] => normalize_identifier(&part.name.spelling),
                            [package, member] => scope::qualified_name(
                                tree,
                                &normalize_identifier(&package.name.spelling),
                                &normalize_identifier(&member.name.spelling),
                            ),
                            _ => return Ok(None),
                        };
                        let Some(ty) = context.type_aliases.get(&name) else {
                            // Inside its package, `p::C` is a name of the
                            // package itself, whose classes are declared
                            // under their qualified names.
                            let class = match path.as_slice() {
                                [_] => super::super::classes::resolve(tree, session, &name),
                                _ => super::super::classes::handle_type(tree, session, &name)
                                    .map(|_| name.clone())
                                    .or_else(|| {
                                        super::super::classes::resolve(tree, session, &name)
                                    }),
                            };
                            if let Some(class) = class.and_then(|class| {
                                super::super::classes::handle_type(tree, session, &class)
                            }) {
                                values.push(class);
                                continue;
                            }
                            // A name nothing visible declares is no type
                            // (IEEE 1800-2023 6.18); one that names a
                            // declaration the binder does not model, such as
                            // a typedef it cannot bind yet, is not known.
                            return unresolved_type_name(
                                tree,
                                context,
                                &name,
                                path,
                                use_site(native, tree, data),
                            );
                        };
                        values.push(types::enclose_aliased_packed_type(ty.clone(), ranges));
                    }
                    DataTypeKind::Enum { base, .. } => {
                        if let Some(base) = base {
                            jobs.push(Job::Enum(id, ranges));
                            jobs.push(Job::Enter(*base));
                        } else {
                            let mut ty = builtin_type("int", None).unwrap();
                            bind_enum(&mut ty, id, native, tree, session, context, ranges, mode)?;
                            values.push(ty);
                        }
                    }
                    DataTypeKind::Struct {
                        union,
                        soft,
                        tagged,
                        packed,
                        fields,
                    } => {
                        let mut names = Vec::new();
                        let mut voids = Vec::new();
                        let mut seen = HashSet::default();
                        for field in fields {
                            if field.random.is_some()
                                || !field.dimensions.is_empty() && (*packed || *soft)
                                || field.default.is_some() && (*packed || *soft || *tagged)
                            {
                                return Ok(None);
                            }
                            let name = normalize_identifier(&field.name.spelling);
                            if !seen.insert(name.clone()) {
                                return Err(unsupported(format!(
                                    "duplicate aggregate field `{name}`"
                                )));
                            }
                            let is_void = matches!(&native.data_type(field.data_type).kind, DataTypeKind::Builtin(name) if name == "void");
                            if is_void && !tagged {
                                return Ok(None);
                            }
                            voids.push(is_void);
                            names.push(name);
                        }
                        let scope = types::declaring_scope(
                            classes::enclosing_unit(native, data.tokens),
                            native,
                            data.tokens,
                            tree,
                            false,
                            session,
                        );
                        // The declaration, in the elaborated scope that
                        // declares it: the identity its semantic type's
                        // declaration has too, so that the instances and
                        // class specializations that declare a type apart
                        // also name it apart (IEEE 1800-2023 6.22, 8.25).
                        let position = declaration_position(tree, native, data);
                        let owner = match &scope {
                            Some(scope) => Arc::from(format!("{scope}/{position}")),
                            None => position,
                        };
                        jobs.push(Job::Aggregate {
                            owner,
                            scope,
                            union: *union,
                            soft: *soft,
                            tagged: *tagged,
                            voids: voids.clone(),
                            signed: data.signed.unwrap_or(false),
                            names,
                            defaults: fields.iter().map(|field| field.default).collect(),
                            ranges,
                            packed: *packed || *soft,
                        });
                        for (field, is_void) in fields.iter().zip(voids).rev() {
                            if is_void {
                                jobs.push(Job::Void);
                            } else {
                                if !field.dimensions.is_empty() {
                                    jobs.push(Job::MemberDimensions(field.dimensions.clone()));
                                }
                                jobs.push(Job::Enter(field.data_type));
                            }
                        }
                    }
                    DataTypeKind::TypeOf(expression) => {
                        let inner = match &native.expression(*expression).kind {
                            ExprKind::Type(inner) => Some(*inner),
                            ExprKind::Cast { target, .. }
                                if matches!(
                                    native.expression(*target).kind,
                                    ExprKind::Type(inner)
                                        if matches!(
                                            native.data_type(inner).kind,
                                            DataTypeKind::Builtin(_) | DataTypeKind::Struct { .. }
                                        )
                                ) =>
                            {
                                let ExprKind::Type(inner) = native.expression(*target).kind else {
                                    unreachable!("a cast to a data type")
                                };
                                Some(inner)
                            }
                            // A type alias `type(T)`, or an expression,
                            // including a size or signing cast.
                            _ => {
                                if !push_operand_type(
                                    &mut values,
                                    ranges,
                                    *expression,
                                    native,
                                    tree,
                                    session,
                                    context,
                                ) {
                                    return Ok(None);
                                }
                                continue;
                            }
                        };
                        if let Some(inner) = inner {
                            jobs.push(Job::Enter(inner));
                        }
                    }
                    DataTypeKind::VirtualInterface {
                        name,
                        arguments,
                        modport,
                    } => {
                        // A virtual interface names an interface (IEEE
                        // 1800-2023 25.9).
                        values.push(super::super::virtual_interfaces::bind_type(
                            tree,
                            native,
                            session,
                            name,
                            arguments.as_deref(),
                            modport.as_ref(),
                            context,
                        )?);
                    }
                    DataTypeKind::Interface { .. } => return Ok(None),
                }
            }
            Job::Enum(id, ranges) => {
                let Some(mut ty) = values.pop() else {
                    return Err(unsupported("enum base type"));
                };
                if let Some(detail) = types::illegal_enum_base(&ty) {
                    return types::invalid_enumeration(detail.into());
                }
                bind_enum(&mut ty, id, native, tree, session, context, ranges, mode)?;
                values.push(ty);
            }
            Job::Aggregate {
                owner,
                scope,
                union,
                soft,
                tagged,
                voids,
                signed,
                names,
                defaults,
                ranges,
                packed,
            } => {
                let start = values
                    .len()
                    .checked_sub(names.len())
                    .ok_or_else(|| unsupported("aggregate fields"))?;
                if union
                    && !tagged
                    && !packed
                    && values[start..].iter().any(|ty| {
                        !semantic_types::of_declared(
                            &mut session.types,
                            &tree.functions,
                            ty,
                            &context.const_env,
                        )
                        .is_some_and(|id| plain_union_member(&session.types, id))
                    })
                {
                    return Ok(None);
                }
                if union && !packed && !tagged {
                    // A declarator's initializer must type-check. The default
                    // of a union variable comes from its first member's type (7.3).
                    for ((name, ty), initializer) in
                        names.iter().zip(&values[start..]).zip(&defaults)
                    {
                        if let Some(id) = *initializer {
                            let target = semantic_types::of_declared(
                                &mut session.types,
                                &tree.functions,
                                ty,
                                &context.const_env,
                            )
                            .ok_or_else(|| unsupported("unpacked union member type"))?;
                            assignments::check_assign(
                                tree,
                                session,
                                id,
                                native,
                                context,
                                target,
                                || format!("initializer of union member `{name}`"),
                            )?;
                            let shape = procedural::dimensions_from_type(ty);
                            expression_binding::bind_value(
                                id,
                                native,
                                tree,
                                session,
                                context,
                                Some(&shape),
                            )?;
                        }
                    }
                }
                if tagged
                    && !packed
                    && values[start..].iter().any(|ty| {
                        ty.container().is_some()
                            || ty.unpacked_struct().is_some_and(|s| s.holds_container())
                    })
                {
                    let fields = names
                        .into_iter()
                        .zip(values.split_off(start))
                        .zip(voids)
                        .map(|((name, ty), void)| (name, ty, void))
                        .collect();
                    let Some(mut ty) = unpacked_structs::tagged_storage(
                        &tree.functions,
                        owner,
                        scope,
                        fields,
                        &context.const_env,
                    ) else {
                        return Ok(None);
                    };
                    bind_nested(&mut ty, tree, session, context);
                    values.push(ty);
                    continue;
                }
                // A container typedef cannot occupy a packed member either.
                if values[start..].iter().any(|ty| ty.container().is_some()) && (packed || union) {
                    return Ok(None);
                }
                if !packed && !union {
                    if !ranges.is_empty() {
                        return Ok(None);
                    }
                    let fields = names
                        .into_iter()
                        .zip(values.split_off(start))
                        .zip(defaults)
                        .map(|((name, ty), default)| (name, ty, default))
                        .collect();
                    let Some(fields) =
                        unpacked_member_defaults(fields, native, tree, session, context, mode)?
                    else {
                        return Ok(None);
                    };
                    let Some(mut ty) = unpacked_structs::native_type(
                        &tree.functions,
                        owner,
                        scope.clone(),
                        fields,
                        &context.const_env,
                    ) else {
                        return Ok(None);
                    };
                    bind_nested(&mut ty, tree, session, context);
                    values.push(ty);
                    continue;
                }
                let fields = names
                    .into_iter()
                    .zip(values.split_off(start))
                    .zip(voids)
                    .map(|((name, ty), is_void)| (name, ty, is_void))
                    .collect::<Vec<_>>();
                // A member of a tagged union may itself be an unpacked
                // structure: the union holds its packed form, which has
                // the same flat layout (7.2, 7.3.2). Other aggregates
                // keep rejecting such a member.
                let Some(fields) = fields
                    .into_iter()
                    .map(|(name, ty, is_void)| {
                        let ty = if union && !tagged && !packed {
                            Some(unpacked_structs::flat_structure_storage(ty))
                        } else if is_void || !tagged {
                            Some(ty)
                        } else {
                            packed_form(tree, session, &ty, &context.const_env)
                        };
                        ty.map(|ty| (name, ty, is_void))
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    return Ok(None);
                };
                let keyword = (!soft && !tagged).then_some(if union { "union" } else { "struct" });
                let Some(mut ty) = packed_structs::native_type(
                    tree,
                    if tagged {
                        packed_structs::AggregateKind::TaggedUnion { packed }
                    } else if soft {
                        packed_structs::AggregateKind::SoftUnion
                    } else if union && !packed {
                        packed_structs::AggregateKind::UnpackedUnion
                    } else if union {
                        packed_structs::AggregateKind::HardUnion
                    } else {
                        packed_structs::AggregateKind::Struct
                    },
                    signed,
                    packed_structs::AggregateDeclaration::new(owner, keyword, scope.clone()),
                    fields,
                    ranges,
                    &context.const_env,
                ) else {
                    return Ok(None);
                };
                bind_nested(&mut ty, tree, session, context);
                values.push(ty);
            }
        }
    }
    if values
        .last()
        .is_some_and(|ty| ty.is_unpacked_union() && ty.packed_ranges.len() > 1)
    {
        return Err(unsupported("packed array of an unpacked union"));
    }
    // A chandle has its own packed range only; it is no packed array
    // element or enumeration base (IEEE 1800-2023 6.14, 6.19), such as
    // through a typedef. This checks in place, which keeps the recursive
    // frame small.
    if let Some(ty) = values.last()
        && ty.is_chandle()
    {
        if ty.enumeration().is_some() {
            return types::chandle_enum();
        }
        if ty.packed_ranges.len() > 1 {
            return types::packed_chandles();
        }
    }
    Ok(values.pop())
}

/// An untagged union cannot contain a dynamic type or a chandle (7.3).
fn plain_union_member(table: &semantic_types::TyTable, ty: semantic_types::TyId) -> bool {
    use semantic_types::{ArrayKind, TyData};
    let mut pending = vec![ty];
    while let Some(ty) = pending.pop() {
        match table.data(ty) {
            TyData::Packed(_) | TyData::Real | TyData::Shortreal => {}
            TyData::Array {
                kind: ArrayKind::Fixed(_),
                element,
            } => pending.push(*element),
            TyData::UnpackedStruct(semantic_types::Decl::Aggregate { members, .. })
            | TyData::UnpackedUnion(semantic_types::Decl::Aggregate { members, .. }) => {
                pending.extend(members.iter().map(|(_, ty)| *ty));
            }
            _ => return false,
        }
    }
    true
}

/// The packed form of `ty`: an unpacked structure type becomes the packed
/// structure of its members in declaration order, which has the same flat
/// layout (IEEE 1800-2023 7.2); any other type is itself. A member with a
/// default value has no packed form here, as the union would lose it.
fn packed_form(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    ty: &Type,
    env: &ConstEnv,
) -> Option<Type> {
    let Some(aggregate) = ty.unpacked_struct_in(&session.types).cloned() else {
        return Some(ty.clone());
    };
    if !aggregate.variants.is_empty() || aggregate.holds_container() {
        return None;
    }
    let fields = aggregate
        .members()
        .iter()
        .map(|member| {
            if member.default.is_some() {
                return None;
            }
            Some((
                member.name.clone(),
                packed_form(tree, session, &member.r#type, env)?,
                false,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    packed_structs::native_type(
        tree,
        packed_structs::AggregateKind::Struct,
        false,
        packed_structs::AggregateDeclaration::new(Arc::from(aggregate.identity()), None, None),
        fields,
        Vec::new(),
        env,
    )
}

pub(in crate::ast) fn packed_ranges(
    dimensions: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Vec<PackedRange>> {
    if dimensions.is_empty() {
        return Ok(Vec::new());
    }
    // Preserve the existing width contract for datatype-bearing bounds: the
    // historical primitive/alias kernel includes nested datatype dimensions.
    // Aggregate fields use their own independently scheduled type ranges.
    let mut all = dimensions.to_vec();
    let bounds = dimensions
        .iter()
        .map(|dimension| dimension.tokens)
        .collect::<Vec<_>>();
    for id in tree.spans().types.within(&bounds) {
        let data = tree.declarations().data_type(id);
        if dimensions.iter().any(|bound| {
            bound.tokens.start <= data.tokens.start && data.tokens.end <= bound.tokens.end
        }) {
            all.extend(data.packed_dimensions.iter().cloned());
        }
    }
    all.sort_by_key(|dimension| dimension.tokens.start);
    all.dedup_by_key(|dimension| dimension.tokens);
    bind_ranges(&all, tree, session, context)
}

/// The source position of the declaration of anonymous type `data`, which
/// tells it apart from another of the same structure (IEEE 1800-2023
/// 6.22.1 c).
fn declaration_position(
    tree: &AnalysisContext<'_>,
    native: &celox_sv_syntax::Declarations,
    data: &celox_sv_syntax::DataType,
) -> Arc<str> {
    let token = native.token_slice().at(data.tokens.start);
    let span = token.origin.spelling;
    Arc::from(format!(
        "{}:{}:{}:{}",
        tree.syntax_tree.root_name().unwrap_or_default(),
        native.sources.file(span.file).path.display(),
        span.start,
        data.tokens.start
    ))
}

/// Make `ty`, the base type of enumeration `id`, the enumerated type it
/// declares with members `domain`, if resolved: a typedef of it names it
/// later, else it is an anonymous type of its own (6.22.1 c), declared in
/// the elaborated scope around it. The type keeps its declaration, and
/// `ranges`, the packed dimensions that follow its members, make a packed
/// array of it (7.4.1) that keeps it too.
#[allow(clippy::too_many_arguments)]
fn bind_enum(
    ty: &mut Type,
    id: TypeId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    ranges: Vec<PackedRange>,
    mode: BindingMode,
) -> Converted<()> {
    let domain = enum_values(id, native, tree, session, context, ty);
    let retain_words = domain.as_ref().is_none_or(|domain| domain.has_unknown());
    let exact = if !matches!(mode, BindingMode::Alias { .. }) {
        validate_enum_initializers(id, native, tree, session, context, ty, retain_words)?
    } else if retain_words {
        // An alias can still await the values of its parameters.
        validate_enum_initializers(id, native, tree, session, context, ty, true)
            .ok()
            .flatten()
    } else {
        None
    };
    let data = native.data_type(id);
    let scope = types::declaring_scope(
        classes::enclosing_unit(native, data.tokens),
        native,
        data.tokens,
        tree,
        true,
        session,
    );
    let position = declaration_position(tree, native, data);
    let dims = ty.packed_ranges.len();
    // A typedef used as the base may already be bound. The new enum
    // keeps its representation but has its own element type (6.19).
    ty.binding.forget();
    ty.element.forget();
    ty.keep_enumeration(semantic_types::EnumBinding::new(
        semantic_types::EnumDeclaration {
            name: Some(position),
            named: false,
            scope,
            typename: None,
            exact,
            domain,
            dims,
        },
    ));
    if !data.packed_dimensions.is_empty() || !ranges.is_empty() {
        ty.reshape_keeping_enumeration(|shape| {
            shape.packed_ranges = ranges
                .into_iter()
                .chain(std::mem::take(&mut shape.packed_ranges))
                .collect();
        });
    }
    Ok(())
}

fn bind_ranges(
    dimensions: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Vec<PackedRange>> {
    let mut result = Vec::new();
    for dimension in dimensions {
        let DimensionKind::Range { left, right } = dimension.kind else {
            return Err(unsupported("unsized packed dimension"));
        };
        let left = constant_binding::bind(left, tree, session, context)?;
        let right = constant_binding::bind(right, tree, session, context)?;
        if let (Some(left), Some(right)) = (left, right) {
            result.push(PackedRange::new(left, right));
        }
    }
    Ok(result)
}

/// The binding of type name `path`, normalized `name`, that the binder's
/// scoped lookup does not resolve. A single or package-qualified name that
/// no type visible in the scope declares is an error (IEEE 1800-2023 6.18); a declared type
/// without a binding, such as a typedef whose constants are not known yet,
/// has none yet. A type declared in the scope is visible after its
/// declaration, at token `at` of the use. A context that does not record
/// the types visible in its scope tells neither. A tail call, so that the binder's frame, which
/// nested specializations multiply, keeps its size.
#[cold]
#[inline(never)]
fn unresolved_type_name(
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
    name: &str,
    path: &[celox_sv_syntax::TypeSegment],
    at: usize,
) -> Converted<Option<Type>> {
    let Some(declarations) = &context.type_declarations else {
        return Ok(None);
    };
    // `p::T` names a type of package `p`, which the record holds under that
    // qualified name, or under `T` inside `p` itself (IEEE 1800-2023 26.3).
    // `C::T` of a class `C` whose specialization is not known yet names
    // a type of the class, which the record does not hold.
    let spelled = match path {
        [part] => part.name.value().to_owned(),
        [package, member]
            if {
                let package = normalize_identifier(&package.name.spelling);
                scope::imported(tree).package_scopes.contains(&package)
                    && !types::declares_type(declarations, &package, at)
            } =>
        {
            format!("{}::{}", package.name.value(), member.name.value())
        }
        _ => return Ok(None),
    };
    // A covergroup the analysis does not model is a type it cannot bind,
    // which its uses report (IEEE 1800-2023 19.3).
    if let Some(error) = super::super::covergroups::unmodelled(tree, name) {
        return Err(error);
    }
    if types::declares_type(declarations, name, at) {
        return Ok(None);
    }
    Err(AnalyzerError::UndeclaredIdentifier {
        name: spelled,
        context: "no type of this name is visible".into(),
    })
}

/// The token of type `data` of `native`, where a declaration of the scope
/// of `tree` must precede it, or past every token when `native` holds
/// another source's declarations.
fn use_site(
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    data: &celox_sv_syntax::DataType,
) -> usize {
    if std::ptr::eq(native, tree.declarations()) {
        data.tokens.start
    } else {
        usize::MAX
    }
}

/// A specialization `C#(...)` no visible class matched: a single name that
/// no visible typedef or class declares is undeclared (IEEE
/// 1800-2023 6.18, 8.25).
#[cold]
#[inline(never)]
fn unresolved_specialization(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    path: &[celox_sv_syntax::TypeSegment],
    at: usize,
) -> Converted<Option<Type>> {
    if let [part] = path {
        let name = normalize_identifier(&part.name.spelling);
        if !context.type_aliases.contains_key(&name)
            && super::super::classes::resolve(tree, session, &name).is_none()
        {
            return unresolved_type_name(tree, context, &name, path, at);
        }
    }
    Ok(None)
}

/// The error of `C::member` when class `class` has no type `member`: an
/// undeclared name when neither it nor a class it extends declares a
/// typedef or type parameter of that name, and otherwise a type Celox does
/// not support.
#[cold]
#[inline(never)]
fn member_type_error(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    class: &str,
    member: &str,
) -> AnalyzerError {
    use celox_sv_syntax::ParameterKind;
    let native = tree.declarations();
    let mut next = Some(class.to_owned());
    let mut seen = HashSet::default();
    while let Some(name) = next.take() {
        if !seen.insert(name.clone()) {
            break;
        }
        let Some(declaration) = super::super::classes::declaration(tree, session, &name) else {
            return unsupported(format!("type `{member}` of class `{class}`"));
        };
        let declares =
            declaration.type_aliases.iter().any(|&alias| {
                normalize_identifier(&native.type_alias(alias).name.spelling) == member
            }) || declaration
                .parameter_ports
                .iter()
                .chain(&declaration.parameters)
                .flat_map(|&id| &native.parameter_declaration(id).parameters)
                .any(|parameter| {
                    matches!(parameter.kind, ParameterKind::Type { .. })
                        && normalize_identifier(&parameter.name.spelling) == member
                });
        if declares {
            return unsupported(format!("type `{member}` of class `{class}`"));
        }
        next = declaration.base.as_ref().and_then(|base| {
            match &native.data_type(base.data_type).kind {
                celox_sv_syntax::DataTypeKind::Named(path) => path.last().and_then(|part| {
                    super::super::classes::resolve(
                        tree,
                        session,
                        &normalize_identifier(&part.name.spelling),
                    )
                }),
                _ => None,
            }
        });
    }
    AnalyzerError::UndeclaredIdentifier {
        name: member.to_owned(),
        context: format!("class `{class}` declares no type of this name"),
    }
}

/// The class that `scope` of a class-scoped type `C::T` names: inside a
/// parameterized class its name alone refers to the specialization, and
/// elsewhere a parameterized class needs one (IEEE 1800-2023 8.25.1).
fn class_scope(
    scope: &celox_sv_syntax::TypeSegment,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    mode: BindingMode,
) -> Converted<Option<String>> {
    class_scope_named(
        scope,
        tree,
        session,
        context,
        mode,
        normalize_identifier(&scope.name.spelling),
    )
}

fn class_scope_named(
    scope: &celox_sv_syntax::TypeSegment,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    mode: BindingMode,
    name: String,
) -> Converted<Option<String>> {
    if scope.arguments.is_none()
        && let Some(class) = context
            .type_aliases
            .get(&super::super::classes::specializations::scope_key(&name))
            .or_else(|| {
                // A class of a package is declared under its qualified name.
                let class = super::super::classes::resolve(tree, session, &name)?;
                context
                    .type_aliases
                    .get(&super::super::classes::specializations::scope_key(&class))
            })
            .or_else(|| context.type_aliases.get(&name))
            .and_then(|ty| ty.class_in(&session.types).map(|class| class.to_string()))
    {
        return Ok(Some(class));
    }
    let Some(class) = super::super::classes::resolve(tree, session, &name) else {
        return Ok(None);
    };
    // Resolve a user package before std's implicit class fallback for this
    // qualified type; explicit std::process remains unambiguous (26.7).
    if class == super::super::processes::CLASS
        && scope::imported(tree).package_scopes.contains(&name)
    {
        return Ok(None);
    }
    let name = class;
    if !super::super::classes::is_parameterized(tree, session, &name) {
        if scope
            .arguments
            .as_ref()
            .is_some_and(|arguments| !arguments.is_empty())
        {
            return Err(unsupported(format!(
                "parameter value assignment of class `{name}`, which has no parameters"
            )));
        }
        // Its members are those of its one specialization.
        if super::super::classes::handle_type(tree, session, &name).is_some()
            && super::super::classes::specializations::lookup(session, &name).is_none()
            && super::super::classes::is_declared(tree, session, &name)
            && mode
                .specialize(tree, session, &name, &[], context)?
                .is_none()
        {
            return Ok(None);
        }
        return Ok(Some(name));
    }
    let Some(arguments) = &scope.arguments else {
        return Err(AnalyzerError::UnspecializedClassScope { class: name });
    };
    mode.specialize(tree, session, &name, arguments, context)
}

pub(in crate::ast) fn expression_type(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<ExprType>> {
    if let ExprKind::Type(id) = tree.declarations().expression(root).kind {
        return Ok(bind(id, tree, session, context)?
            .and_then(|ty| expr_type_from_type(&tree.functions, &ty, &context.const_env)));
    }
    if let Some((name, ranges)) = argument_alias(root, tree.declarations())
        && context.get(&name).is_none()
        && !context.const_env.contains_key(&name)
        && !context
            .const_env
            .contains_key(&parameter_width_marker(&name))
        && !context.parameter_values.contains_key(&name)
        && let Some(ty) = context.type_aliases.get(&name)
    {
        let ty = types::enclose_aliased_packed_type(
            ty.clone(),
            packed_ranges(&ranges, tree, session, context)?,
        );
        return Ok(expr_type_from_type(
            &tree.functions,
            &ty,
            &context.const_env,
        ));
    }
    // A fixed-size array property is of its type, though an object holds
    // its elements in a container (see `classes::Property::storage`).
    if let Some((property, _)) =
        expression_binding::object_property(tree, session, root, tree.declarations(), context)?
        && let Some(storage) = &property.storage
    {
        let size = storage.fixed_size().expect("a fixed-size array") as usize;
        return Ok(
            expr_type_from_type(&tree.functions, &storage.element, &context.const_env).map(
                |element| ExprType {
                    width: element.width * size,
                    signed: false,
                },
            ),
        );
    }
    let mut query = context.clone();
    query.expression_signedness.extend(
        context
            .iter()
            .map(|(name, shape)| (name.clone(), shape.signed)),
    );
    query.type_query = true;
    query.functions = Arc::default();
    let value = expression_binding::bind(root, tree, session, &query)?;
    Ok(dimensions::bound_bits_type(tree, &value, &query))
}

/// IEEE 1800-2023 6.19 imposes declaration rules even when no enum member
/// is used. When requested, keep the complete, base-width member patterns for
/// consumers that need four-state values or words wider than 128 bits.
pub(in crate::ast) fn validate_enum_initializers(
    id: TypeId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    ty: &Type,
    retain_words: bool,
) -> Converted<Option<Arc<enums::ExactEnum>>> {
    let DataTypeKind::Enum { base, items } = &native.data_type(id).kind else {
        return Ok(None);
    };
    let Some(shape) = casts::expr_type_from_type(&tree.functions, ty, &context.const_env) else {
        return Ok(None);
    };
    let mut env = context.const_env.clone();
    let mut unknown_literals = HashMap::default();
    let mut previous_unknown = false;
    let mut next = Some(0i128);
    // The values of the members before, as the bits of their base type,
    // which shall be unique (6.19), and those of the last one, unless it is
    // not known yet or has X/Z bits.
    let mut values = EnumValues::new(shape.width, shape.signed);
    let mut names = HashSet::default();
    for item in items {
        let name = normalize_identifier(&item.name.spelling);
        if !names.insert(name.clone()) {
            return types::invalid_enumeration(format!("duplicate enumeration member `{name}`"));
        }
        if !item.dimensions.is_empty() {
            return Err(unsupported(format!(
                "unexpanded ranged enum member `{name}`"
            )));
        }
        let Some(value) = item.value else {
            if previous_unknown {
                return Err(unsupported(format!(
                    "enum member `{name}` cannot implicitly increment an X/Z value"
                )));
            }
            values.increment(&name)?;
            // Keep a value too wide for the numeric environment for the
            // members that name it.
            if next.is_none()
                && let Some(value) = values.last.clone()
            {
                unknown_literals.insert(
                    name.clone(),
                    Expr::Literal(resize_integral_literal_for_cast(
                        typecheck::IntegralLiteral {
                            width: shape.width,
                            signed: shape.signed,
                            value,
                            mask: num_bigint::BigUint::default(),
                        },
                        shape.width,
                        shape.signed,
                    )),
                );
            }
            if let Some(value) = next {
                env.insert(name.clone(), value);
                dimensions::insert_parameter_type_markers(&mut env, &name, shape);
                next = value.checked_add(1);
            }
            continue;
        };
        // Check authored syntax, not a folded expression: a parameter, cast,
        // or arithmetic expression is not a sized literal constant.
        let mut literal_id = value;
        while let ExprKind::Group(inner) = native.expression(literal_id).kind {
            literal_id = inner;
        }
        if let ExprKind::Literal(text) = &native.expression(literal_id).kind
            && let Some((size, _)) = text.split_once('\'')
            && !size.is_empty()
            && let Ok(width) = size.replace('_', "").parse::<usize>()
            && width != shape.width
        {
            return Err(unsupported(format!(
                "enum member `{name}` sized literal width {width} differs from base width {}",
                shape.width
            )));
        }
        // During signature discovery some constants are still unresolved.
        // Leave their resolution to the ordinary constant-binding pass.
        let expr =
            constant_binding::expression(value, native, tree, session, &env, &context.type_aliases)
                .ok()
                .flatten()
                .and_then(|expr| {
                    let substituted = constants::substitute_expr_constants_with_parameter_literals(
                        tree,
                        session,
                        const_expr_to_expr(expr),
                        &env,
                        &unknown_literals,
                    );
                    expr_to_const(session, substituted)
                });
        let expr = expr.map(|expr| match expr {
            ConstExpr::Literal(text) => ConstExpr::Literal(
                resize_unbased_fill_literal_for_cast(&text, shape.width, shape.signed)
                    .unwrap_or(text),
            ),
            expr => expr,
        });
        let literal = expr.as_ref().and_then(|expr| {
            typecheck::eval_const_integral_literal_with_lookup(expr, &*env, &|name| {
                dimensions::parameter_type_from_const_env(&env, name)
                    .map(|ty| (ty.width, ty.signed))
            })
        });
        previous_unknown = literal
            .as_ref()
            .is_some_and(|value| value.mask != Default::default());
        if previous_unknown
            && (base.is_none() || matches!(ty.kind, TypeKind::Bit | TypeKind::Chandle))
        {
            return Err(unsupported(format!(
                "enum member `{name}` X/Z value requires an explicit four-state base type"
            )));
        }
        if previous_unknown {
            // Preserve masks when a later enumerator refers to this member.
            // Numeric constant environments cannot represent X/Z values.
            unknown_literals.insert(
                name.clone(),
                Expr::Literal(resize_integral_literal_for_cast(
                    literal.clone().unwrap(),
                    shape.width,
                    shape.signed,
                )),
            );
            env.remove(&name);
        }
        next = expr
            .as_ref()
            .and_then(|expr| eval_ast_const_expr(&tree.functions, expr, &env))
            .map(|value| {
                parameters::coerce_const_parameter_value(value, shape.width, shape.signed)
            });
        match (literal.as_ref(), next) {
            (Some(literal), _) => values.assign(&name, literal)?,
            // A value only the numeric evaluation resolves, such as that
            // of a constant function call.
            (None, Some(value)) => values.assign(
                &name,
                &typecheck::IntegralLiteral {
                    width: 128,
                    signed: true,
                    value: num_bigint::BigUint::from(value as u128),
                    mask: num_bigint::BigUint::default(),
                },
            )?,
            (None, None) => values.unknown(),
        }
        // The numeric environment cannot hold a value wider than 128 bits
        // either; keep its literal for the members that name it.
        if next.is_none()
            && !previous_unknown
            && let Some(literal) = literal.clone()
        {
            unknown_literals.insert(
                name.clone(),
                Expr::Literal(resize_integral_literal_for_cast(
                    literal,
                    shape.width,
                    shape.signed,
                )),
            );
        }
        if let Some(value) = next {
            env.insert(name.clone(), value);
            dimensions::insert_parameter_type_markers(&mut env, &name, shape);
            next = value.checked_add(1);
        }
    }
    if !retain_words || values.members.len() != items.len() {
        return Ok(None);
    }
    let mut patterns: Vec<_> = values.members.into_iter().collect();
    patterns.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    let mut words = Vec::with_capacity(items.len());
    let mut members = vec![(String::new(), 0); items.len()];
    for (word, (name, ordinal)) in patterns {
        members[ordinal] = (name, words.len());
        words.push(word);
    }
    Ok(Some(Arc::new(enums::ExactEnum { words, members })))
}

/// The values of the members of an enumeration, as the bits of its base
/// type of `width` bits, which are unique (IEEE 1800-2023 6.19).
struct EnumValues {
    width: usize,
    signed: bool,
    members: HashMap<celox_design::EnumWord, (String, usize)>,
    /// The value of the last member, if it is known and has no X/Z bits;
    /// before the first member, the value an implicit first member takes.
    last: Option<num_bigint::BigUint>,
    first: bool,
}

impl EnumValues {
    fn new(width: usize, signed: bool) -> Self {
        Self {
            width,
            signed,
            members: HashMap::default(),
            last: Some(num_bigint::BigUint::default()),
            first: true,
        }
    }

    fn keep(&self) -> num_bigint::BigUint {
        (num_bigint::BigUint::from(1u8) << self.width) - 1u8
    }

    /// A member whose value is not known here, or has X/Z bits.
    fn unknown(&mut self) {
        self.first = false;
        self.last = None;
    }

    /// Member `name` without a value, which increments the last one; it
    /// shall not increment the maximum representable value (6.19).
    fn increment(&mut self, name: &str) -> Converted<()> {
        let first = std::mem::replace(&mut self.first, false);
        let Some(last) = self.last.take() else {
            return Ok(());
        };
        let value = if first {
            last
        } else {
            let maximum = if self.signed {
                (num_bigint::BigUint::from(1u8) << (self.width - 1)) - 1u8
            } else {
                self.keep()
            };
            if last == maximum {
                return types::invalid_enumeration(format!(
                    "member `{name}` increments the maximum value of the base type"
                ));
            }
            (last + 1u8) & self.keep()
        };
        self.insert(
            name,
            celox_design::EnumWord {
                value,
                mask: Default::default(),
            },
        )
    }

    /// Member `name` of the value `literal` gives, cast to the base type.
    fn assign(&mut self, name: &str, literal: &typecheck::IntegralLiteral) -> Converted<()> {
        self.first = false;
        let literal =
            typecheck::resize_const_integral_literal(literal.clone(), self.width, self.signed);
        self.insert(
            name,
            celox_design::EnumWord {
                value: literal.value,
                mask: literal.mask,
            },
        )
    }

    fn insert(&mut self, name: &str, word: celox_design::EnumWord) -> Converted<()> {
        let value = &word.value;
        if let Some((other, _)) = self.members.get(&word) {
            let shown = if word.mask.bits() != 0 {
                resize_integral_literal_for_cast(
                    typecheck::IntegralLiteral {
                        width: self.width,
                        signed: self.signed,
                        value: value.clone(),
                        mask: word.mask.clone(),
                    },
                    self.width,
                    self.signed,
                )
            } else if self.signed && value.bit((self.width - 1) as u64) {
                format!(
                    "-{}",
                    (num_bigint::BigUint::from(1u8) << self.width) - value
                )
            } else {
                value.to_string()
            };
            return types::invalid_enumeration(format!(
                "members `{other}` and `{name}` have the same value {shown}"
            ));
        }
        self.last = (word.mask.bits() == 0).then(|| value.clone());
        self.members
            .insert(word, (name.to_owned(), self.members.len()));
        Ok(())
    }
}

/// IEEE 1800-2023 6.19: truncation may discard only zeros for an unsigned
/// base, or copies of the result's sign bit for a signed base.
fn enum_literal_fits_base_type(literal: &typecheck::IntegralLiteral, base: ExprType) -> bool {
    if literal.width <= base.width {
        return true;
    }
    if base.width == 0 {
        return false;
    }
    let extension = (num_bigint::BigUint::from(1u8) << (literal.width - base.width))
        - num_bigint::BigUint::from(1u8);
    let expected = if base.signed && literal.value.bit((base.width - 1) as u64) {
        extension
    } else {
        Default::default()
    };
    (&literal.value >> base.width) == expected
}

/// Domain metadata is best-effort during signature discovery. Only a caller
/// requesting randomization requires a resolved domain; unused types must not
/// start reporting new errors merely because this metadata is collected.
fn enum_values(
    id: TypeId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    ty: &Type,
) -> Option<Arc<enums::EnumDomain>> {
    let data = native.data_type(id);
    // The selected element of a packed array keeps its enum domain (7.4.1).
    let DataTypeKind::Enum { base, items } = &data.kind else {
        return None;
    };
    let shape = casts::expr_type_from_type(&tree.functions, ty, &context.const_env)?;
    // Member values are held as the bits of their base type (6.19), in two's
    // complement in an `i128` alongside a `u128` unknown-bit mask;
    // `MemberValue` interprets them.
    if shape.width == 0 || shape.width > 128 {
        return None;
    }
    let four_state = !matches!(ty.kind(), TypeKind::Bit | TypeKind::Chandle);
    let keep = if shape.width == 128 {
        u128::MAX
    } else {
        (1u128 << shape.width) - 1
    };
    let maximum = if shape.signed {
        (1u128 << (shape.width - 1)) - 1
    } else {
        keep
    };
    let mut env = context.const_env.clone();
    let mut unknown_literals = context.parameter_values.clone();
    let mut first = true;
    let mut last: Option<u128> = Some(0);
    let mut values = HashSet::default();
    let mut names = HashSet::default();
    let mut members = Vec::new();
    for item in items {
        if !item.dimensions.is_empty() {
            return None;
        }
        let name = normalize_identifier(&item.name.spelling);
        if !names.insert(name.clone()) {
            return None;
        }
        let (bits, mask) = if let Some(expr_id) = item.value {
            first = false;
            // Check authored syntax for sized literal width mismatch (6.19) so
            // invalid declarations keep `domain = None` for diagnostics.
            let mut literal_id = expr_id;
            while let ExprKind::Group(inner) = native.expression(literal_id).kind {
                literal_id = inner;
            }
            if let ExprKind::Literal(text) = &native.expression(literal_id).kind
                && let Some((size, _)) = text.split_once('\'')
                && !size.is_empty()
                && let Ok(width) = size.replace('_', "").parse::<usize>()
                && width != shape.width
            {
                return None;
            }
            let expr = constant_binding::expression(
                expr_id,
                native,
                tree,
                session,
                &env,
                &context.type_aliases,
            )
            .ok()??;
            let expr = if !unknown_literals.is_empty() {
                let substituted = constants::substitute_expr_constants_with_parameter_literals(
                    tree,
                    session,
                    const_expr_to_expr(expr.clone()),
                    &env,
                    &unknown_literals,
                );
                expr_to_const(session, substituted).unwrap_or(expr)
            } else {
                expr
            };
            // Unbased fills and unsized based X/Z literals take the enum base's
            // width and signedness, just as they do when resolving the declared
            // enum constants (5.7.1, 6.19).
            let expr = match expr {
                ConstExpr::Literal(literal) => ConstExpr::Literal(
                    resize_unbased_fill_literal_for_cast(&literal, shape.width, shape.signed)
                        .or_else(|| {
                            typecheck::unsized_based_xz_extension(&literal).and_then(|_| {
                                let resized = typecheck::parse_integral_literal_for_width(
                                    &literal,
                                    Some(shape.width),
                                )?;
                                Some(resize_integral_literal_for_cast(
                                    resized,
                                    shape.width,
                                    shape.signed,
                                ))
                            })
                        })
                        .unwrap_or(literal),
                ),
                expr => expr,
            };
            if let Some(value) = eval_ast_const_expr(&tree.functions, &expr, &env) {
                let value_type =
                    parameters::infer_const_expr_type_with_functions(&tree.functions, &expr, &env)?;
                if !parameters::enum_initializer_fits_base_type(value, value_type, shape) {
                    return None;
                }
                let coerced =
                    parameters::coerce_const_parameter_value(value, shape.width, shape.signed);
                ((coerced as u128) & keep, 0u128)
            } else {
                let literal =
                    typecheck::eval_const_integral_literal_with_lookup(&expr, &*env, &|name| {
                        dimensions::parameter_type_from_const_env(&env, name)
                            .map(|ty| (ty.width, ty.signed))
                    })?;
                let has_unknown = literal.mask != Default::default();
                if has_unknown && (base.is_none() || !four_state) {
                    return None;
                }
                if !has_unknown && !enum_literal_fits_base_type(&literal, shape) {
                    return None;
                }
                let resized =
                    typecheck::resize_const_integral_literal(literal, shape.width, shape.signed);
                let bits = u128::try_from(&resized.value).ok()? & keep;
                let mask = u128::try_from(&resized.mask).ok()? & keep;
                (bits, mask)
            }
        } else {
            let is_first = std::mem::replace(&mut first, false);
            let prev = last?;
            let bits = if is_first {
                prev
            } else if prev == maximum {
                return None;
            } else {
                prev.wrapping_add(1) & keep
            };
            (bits, 0u128)
        };
        if !values.insert((bits, mask)) {
            return None;
        }
        let stored_value = if mask == 0 {
            parameters::coerce_const_parameter_value(bits as i128, shape.width, shape.signed)
        } else {
            bits as i128
        };
        members.push(enums::EnumMember {
            name: name.clone(),
            value: stored_value,
            mask,
        });
        if mask == 0 {
            unknown_literals.remove(&name);
            env.insert(name.clone(), stored_value);
            dimensions::insert_parameter_type_markers(&mut env, &name, shape);
            last = Some(bits);
        } else {
            env.remove(&name);
            dimensions::insert_parameter_type_markers(&mut env, &name, shape);
            unknown_literals.insert(
                name,
                Expr::Literal(resize_integral_literal_for_cast(
                    typecheck::IntegralLiteral {
                        width: shape.width,
                        signed: shape.signed,
                        value: num_bigint::BigUint::from(bits),
                        mask: num_bigint::BigUint::from(mask),
                    },
                    shape.width,
                    shape.signed,
                )),
            );
            last = None;
        }
    }
    (!members.is_empty()).then(|| {
        Arc::new(enums::EnumDomain {
            members,
            width: shape.width,
            signed: shape.signed,
            four_state,
        })
    })
}

// Keep expression-sized temporaries off the recursive type-binding frame.
fn unpacked_member_defaults(
    fields: Vec<(String, Type, Option<celox_sv_syntax::ExprId>)>,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    mode: BindingMode,
) -> Converted<Option<Vec<(String, Type, Option<Expr>)>>> {
    let mut bound = Vec::with_capacity(fields.len());
    for (name, ty, default) in fields {
        // A null handle represents an empty dynamic member. A fixed outer
        // array needs its own allocated storage inside every structure value.
        if ty
            .container()
            .is_some_and(|c| c.fixed.is_some() && c.mixed_dimensions())
        {
            return Err(unsupported(
                "fixed array of dynamic arrays or queues as an unpacked structure member",
            ));
        }
        let default = if let Some(root) = default {
            let Some(value) =
                unpacked_structs::member_default(root, &ty, native, tree, session, context)?
            else {
                // The preliminary alias pass precedes parameter collection.
                if matches!(
                    mode,
                    BindingMode::Alias {
                        defer_defaults: true
                    }
                ) {
                    return Ok(None);
                }
                return Err(unsupported(
                    "nonconstant or unresolved unpacked structure member initial value",
                ));
            };
            Some(value)
        } else {
            None
        };
        bound.push((name, ty, default));
    }
    Ok(Some(bound))
}

/// Push to `values` the type, packed in `ranges`, that a type operator
/// applied to `id` names: that of a type parameter or type alias, `type(T)`,
/// or the self-determined type of an expression, which is not evaluated
/// (IEEE 1800-2023 6.23). Returns whether `id` names one. Kept out of
/// [`bind_in_mode`], whose frame the recursion of class specializations
/// repeats.
#[allow(clippy::too_many_arguments)]
fn push_operand_type(
    values: &mut Vec<Type>,
    ranges: Vec<PackedRange>,
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> bool {
    let id = expression_binding::ungroup(id, native);
    let ty = match &native.expression(id).kind {
        ExprKind::Name(name)
            if context
                .type_aliases
                .contains_key(&normalize_identifier(&name.spelling)) =>
        {
            context.type_aliases[&normalize_identifier(&name.spelling)].clone()
        }
        // A variable keeps its declared type, an enumeration or a struct
        // among them (6.23).
        ExprKind::Name(name)
            if context
                .get(&normalize_identifier(&name.spelling))
                .and_then(super::super::type_names::declared_type)
                .is_some() =>
        {
            super::super::type_names::declared_type(
                context
                    .get(&normalize_identifier(&name.spelling))
                    .expect("a declared variable"),
            )
            .expect("a declared type")
            .clone()
        }
        _ => match self_determined_type(id, native, tree, session, context) {
            Some(ty) => ty,
            None => return false,
        },
    };
    values.push(types::enclose_aliased_packed_type(ty, ranges));
    true
}

/// A type reference (6.23) and a clockvar associated with an expression
/// (14.5) both need the self-determined type. Keep the ranges after a
/// select and the declaration behind the members of a packed result.
pub(in crate::ast) fn self_determined_type(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Option<Type> {
    use semantic_types::{ArrayKind, TyData};

    let mut element = expression_types::type_of(tree, session, id, native, context).ok()?;
    // Each fixed dimension surrounds the entire element type. A slice
    // keeps the bounds selected from the source array (7.4.5).
    let mut ranges = Vec::new();
    while let TyData::Array {
        kind: ArrayKind::Fixed(range),
        element: inner,
    } = session.types.data(element)
    {
        ranges.push(UnpackedRange::new(
            types::bound_literal(range.left),
            types::bound_literal(range.right),
        ));
        element = *inner;
    }
    let ty = match session.types.data(element) {
        TyData::Real => builtin_type("real", None)?,
        TyData::Shortreal => builtin_type("shortreal", None)?,
        TyData::String => builtin_type("string", None)?,
        TyData::Packed(_) => packed_result(id, native, tree, session, context, element)?,
        _ => return None,
    };
    types::type_with_unpacked_ranges(ty, ranges).ok()
}

fn packed_result(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    result: semantic_types::TyId,
) -> Option<Type> {
    use semantic_types::{PackedElement, TyData};
    let TyData::Packed(bits) = session.types.data(result) else {
        return None;
    };
    let mut ty = Type::packed_bits(bits);
    if matches!(bits.element, PackedElement::Bits) {
        return Some(ty);
    }
    if let Some(enumeration) = semantic_types::EnumBinding::of(&session.types, result) {
        ty.keep_enumeration(enumeration);
        return Some(ty);
    }

    let id = expression_binding::ungroup(id, native);
    let shape = match native.expression(id).kind {
        celox_sv_syntax::ExprKind::Call { expression, .. } => {
            let name = expression_binding::callable_name(tree, expression, native)?;
            let declared = context
                .function_return_types
                .get(&name)?
                .pattern_type
                .as_ref()?;
            procedural::dimensions_from_type(declared)
        }
        _ => dimensions::operand_shape(id, tree, session, context).ok()??,
    };
    ty.members = shape.members.clone();
    ty.keep_enumeration(shape.retained_enumeration());
    Some(ty)
}
