//! Binding of dynamically sized unpacked value containers (clause 7).
use super::*;
use celox_sv_syntax::{Dimension, DimensionKind, ExprId, ExprKind};
use system_functions::{
    ContainerConcat, ContainerKind, ContainerLayout, ContainerOp, HandleProperty,
};

/// `base` with the unpacked dimensions `dims` of a declaration in
/// `context`, bound to its semantic type there, where the declaration is
/// (IEEE 1800-2023 6.18). Without dimensions it is `base` itself.
pub(super) fn with_dimensions(
    base: Type,
    dims: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Type> {
    if dims.is_empty() {
        return Ok(base);
    }
    let ty = dimensioned(base, dims, tree, session, context)?;
    Ok(bind_dimensions(ty, tree, session, context))
}

fn bind_dimensions(
    mut ty: Type,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Type {
    semantic_types::bind_declared(
        &mut session.types,
        &tree.functions,
        &mut ty,
        &context.const_env,
    );
    // A reader that has the container alone takes the binding from it.
    if let Some(container) = ty.container() {
        let mut container = (**container).clone();
        container.binding = ty.binding.clone();
        ty.keep_container(Some(Arc::new(container)));
    }
    ty
}

fn associative_index_type(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Option<Type>> {
    Ok(match &tree.declarations().expression(id).kind {
        ExprKind::Type(id) => type_binding::bind(*id, tree, session, context)?,
        ExprKind::Name(name) => {
            let name = instances::normalize_identifier(&name.spelling);
            match context.type_aliases.get(&name) {
                Some(ty) => Some(ty.clone()),
                // A class: the index is an object handle (IEEE
                // 1800-2023 7.8.5).
                None if context.get(&name).is_none() => classes::resolve(tree, session, &name)
                    .and_then(|class| classes::handle_type(tree, session, &class)),
                None => None,
            }
        }
        _ => None,
    })
}

fn dimensioned(
    base: Type,
    dims: &[Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Type> {
    let Some(first) = dims.first() else {
        return Ok(base);
    };
    let mut index_type = None;
    let mut key_enum_values = None;
    let kind = match first.kind {
        DimensionKind::Unsized => Some(ContainerKind::Dynamic),
        DimensionKind::Queue(bound) => {
            let capacity = match bound {
                None => 0,
                Some(id) => {
                    let bound = constant_binding::bind(id, tree, session, context)?
                        .and_then(|v| eval_ast_const_expr(&tree.functions, &v, &context.const_env))
                        .and_then(|v| u32::try_from(v).ok())
                        .filter(|v| *v > 0 && *v < u32::MAX)
                        .ok_or_else(|| {
                            unsupported("queue bound must be a positive integer below 2^32-1")
                        })?;
                    bound + 1
                }
            };
            Some(ContainerKind::Queue { capacity })
        }
        DimensionKind::Index(id) => {
            let key_type = associative_index_type(id, tree, session, context)?;
            match key_type {
                None => None,
                Some(ty) => {
                    index_type = Some(ty.clone());
                    let string = ty.kind() == TypeKind::String;
                    let object = ty.kind() == TypeKind::Object && ty.container().is_none();
                    let shape =
                        casts::expr_type_from_type(&tree.functions, &ty, &context.const_env)
                            .ok_or_else(|| unsupported("associative index type"))?;
                    key_enum_values = ty
                        .enum_file_words(shape.width)
                        .map(crate::system_functions::EnumValues::new);
                    // A process handle is an identity, so it serves as an
                    // integral key whose entry outlives the process (IEEE
                    // 1800-2023 7.8.5, 9.7): the key keeps the heap object
                    // that names the process, as a class key keeps its
                    // object.
                    if !string
                        && !object
                        && (!matches!(
                            ty.kind(),
                            TypeKind::Bit
                                | TypeKind::Chandle
                                | TypeKind::Logic
                                | TypeKind::Reg
                                | TypeKind::Process
                        ) || !ty.unpacked_ranges.is_empty())
                    {
                        return Err(unsupported(
                            "associative indices require strings, class or process handles or integral types",
                        ));
                    }
                    Some(ContainerKind::Associative {
                        key_width: Some(shape.width as u32),
                        signed: shape.signed && !object,
                        string,
                        object: object || ty.kind() == TypeKind::Process,
                    })
                }
            }
        }
        DimensionKind::Wildcard => Some(ContainerKind::Associative {
            key_width: None,
            signed: false,
            string: false,
            object: false,
        }),
        _ => None,
    };
    let Some(kind) = kind else {
        // Fixed dimensions outside a variable-size dimension each hold
        // independently indexed container values (7.4). Keep ordinary
        // fixed arrays in their usual unpacked-range representation.
        let mut fixed_count = 1;
        for dim in &dims[1..] {
            let variable = match dim.kind {
                DimensionKind::Unsized | DimensionKind::Queue(_) | DimensionKind::Wildcard => true,
                DimensionKind::Index(id) => {
                    associative_index_type(id, tree, session, context)?.is_some()
                }
                _ => false,
            };
            if variable {
                break;
            }
            fixed_count += 1;
        }
        let (fixed_dims, suffix) = dims.split_at(fixed_count);
        if suffix.is_empty()
            && !base
                .container()
                .is_some_and(|c| c.fixed.is_none() || c.mixed_dimensions())
        {
            return types::type_with_unpacked_ranges(
                base,
                constant_binding::bind_unpacked_ranges(dims, tree, session, context)?,
            );
        }
        let mut element = with_dimensions(base, suffix, tree, session, context)?;
        for (index, dim) in fixed_dims.iter().enumerate().rev() {
            let range = constant_binding::bind_unpacked_dimension(dim, tree, session, context)?;
            let fixed = fixed_bounds(&range, tree, context, "array of dynamically sized arrays")?;
            element = container_type(
                element,
                ContainerKind::Dynamic,
                None,
                None,
                Some(fixed),
                tree,
                context,
            )?;
            if index != 0 {
                element = bind_dimensions(element, tree, session, context);
            }
        }
        return Ok(element);
    };
    // `T a[x][y]`: each element of `a` is a container `T [y]` (IEEE
    // 1800-2023 7.4.5, 7.8), held by its handle like any container value.
    let base = if dims.len() > 1 {
        with_dimensions(base, &dims[1..], tree, session, context)?
    } else {
        base
    };
    // `T a[x][N]`: each element is a fixed-size array `T [N]`, held in a
    // container of its own as a fixed-size array class property is.
    let base = if !base.unpacked_ranges.is_empty() && base.container().is_none() {
        let mut storage = (*fixed_storage(
            &base,
            &session.types,
            tree,
            context,
            "dynamic container element",
        )?)
        .clone();
        if storage
            .element
            .container()
            .is_some_and(|inner| inner.fixed.is_none())
            || !storage.element.unpacked_ranges.is_empty()
        {
            return Err(unsupported(
                "dynamic container of fixed-size unpacked arrays of unpacked arrays",
            ));
        }
        storage.binding = base.binding.clone();
        of(storage)
    } else {
        base
    };
    if base.container().is_none() && dims.len() > 1 {
        return Err(unsupported(
            "dynamic container of fixed-size unpacked arrays",
        ));
    }
    container_type(base, kind, index_type, key_enum_values, None, tree, context)
}

/// The type of a queue of `base` elements (IEEE 1800-2023 7.10), as `T
/// q[$]` declares one in `context`, bound to its semantic type there.
pub(super) fn queue_of(
    base: Type,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Type> {
    let mut ty = container_type(
        base,
        ContainerKind::Queue { capacity: 0 },
        None,
        None,
        None,
        tree,
        context,
    )?;
    semantic_types::bind_declared(
        &mut session.types,
        &tree.functions,
        &mut ty,
        &context.const_env,
    );
    Ok(ty)
}

/// The type of a container of kind `kind` of `base` elements, indexed by
/// `index_type` for an associative array, holding the fixed-size array
/// with range `fixed`.
fn container_type(
    base: Type,
    kind: ContainerKind,
    index_type: Option<Type>,
    key_enum_values: Option<crate::system_functions::EnumValues>,
    fixed: Option<(i128, i128)>,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
) -> Converted<Type> {
    let real = matches!(base.kind(), TypeKind::Real | TypeKind::Shortreal);
    // An element read through a method is not classified as a whole
    // union, which the checks of one need (7.3).
    if base.is_unpacked_union() {
        return Err(unsupported("dynamic container of unpacked unions"));
    }
    let shape = casts::expr_type_from_type(&tree.functions, &base, &context.const_env)
        .ok_or_else(|| unsupported("dynamic container element type"))?;
    let record = match base.unpacked_struct() {
        Some(aggregate) => {
            unpacked_structs::container_record(&tree.functions, aggregate, &context.const_env)?
        }
        // An integral element wider than a container word is held in a
        // record of one field, like a structure element.
        None if shape.width > 64
            && base.container().is_none()
            && matches!(
                base.kind(),
                TypeKind::Bit
                    | TypeKind::Chandle
                    | TypeKind::Logic
                    | TypeKind::Reg
                    | TypeKind::Implicit
            ) =>
        {
            let mut field = classes::field(&tree.functions, &base, &context.const_env, 0)?;
            // A missing element reads as the default of its type.
            field.nullable = true;
            Some(crate::system_functions::Record {
                size: field.storage(),
                fields: vec![field],
            })
        }
        None => None,
    };
    if record.is_none() && (shape.width == 0 || shape.width > 64) {
        return Err(unsupported("dynamic container elements wider than 64 bits"));
    }
    // Allocating elements would need a synchronization object for each
    // (IEEE 1800-2023 15.5).
    if base.kind() == TypeKind::Event && base.container().is_none() {
        return Err(unsupported("array of named events"));
    }
    let handle = match base.kind() {
        // An element in a record, or a nested container, is a handle.
        _ if record.is_some() || base.container().is_some() => Some(HandleProperty::Object),
        TypeKind::String => Some(HandleProperty::String),
        TypeKind::Object | TypeKind::Process => Some(HandleProperty::Object),
        _ => None,
    };
    let record_default = if let (Some(record), Some(aggregate)) = (&record, base.unpacked_struct())
        && aggregate.has_member_defaults()
    {
        let width = aggregate.width();
        if width > MAX_CONSTANT_VALUE_BITS {
            return Err(unsupported("structure default width"));
        }
        let literal = aggregate
            .default_literal(width, &tree.functions, &context.const_env)
            .ok_or_else(|| unsupported("structure element default"))?;
        Some(Arc::new(system_functions::RecordDefault {
            record: record.clone(),
            literal,
        }))
    } else {
        None
    };
    let layout = ContainerLayout {
        kind,
        real,
        record_default,
        width: if record.is_some() {
            classes::HANDLE_WIDTH as u32
        } else {
            shape.width as u32
        },
        signed: shape.signed && record.is_none(),
        two_state: real
            || matches!(
                base.kind(),
                TypeKind::Bit | TypeKind::Chandle | TypeKind::Process | TypeKind::Event
            )
            || handle.is_some(),
        handle,
        key_enum_values,
        // A fixed-size array element is a container of its own (7.4).
        fixed_elements: base.container().and_then(|inner| {
            Some(Box::new(crate::system_functions::FixedElements {
                count: u32::try_from(inner.fixed_size()?).ok()?,
                layout: inner.layout.clone(),
            }))
        }),
        enum_values: base
            .enum_file_words(shape.width)
            .map(crate::system_functions::EnumValues::new),
    };
    Ok(of(ContainerType {
        key: index_type,
        layout,
        element: base,
        record,
        fixed,
        binding: Default::default(),
    }))
}

/// The most elements of a fixed-size array class property, those of the
/// largest container the heap makes (see `celox_heap::randomization`).
pub(super) const MAX_FIXED_PROPERTY_ELEMENTS: u128 = 1 << 24;

/// The container that holds a fixed-size unpacked array class property of
/// type `ty` in an object (see `classes::Property::storage`): one element
/// for each index of its range, in order from left to right (IEEE
/// 1800-2023 7.4).
pub(super) fn fixed_storage(
    ty: &Type,
    table: &semantic_types::TyTable,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
    what: &str,
) -> Converted<Arc<ContainerType>> {
    let Some((range, inner_ranges)) = ty.unpacked_ranges.split_first() else {
        return Err(unsupported(format!("{what} without an unpacked dimension")));
    };
    let fixed = fixed_bounds(range, tree, context, what)?;
    let mut element = ty.clone();
    *element.unpacked_ranges_mut() = inner_ranges.to_vec();
    // Preserve the element's declared type even when a nested fixed row
    // is stored as a container handle.
    if let Some(semantic_types::TyData::Array { element: id, .. }) =
        ty.binding.get(table).map(|id| table.data(id))
    {
        element.bind(table, *id);
    }
    if !inner_ranges.is_empty() {
        let mut inner = (*fixed_storage(&element, table, tree, context, what)?).clone();
        inner.binding = element.binding.clone();
        element = of(inner);
    }
    let storage = container_type(
        element,
        ContainerKind::Dynamic,
        None,
        None,
        Some(fixed),
        tree,
        context,
    )?;
    Ok(storage.container().cloned().expect("a container type"))
}

/// Bounds of a fixed-size container, within the limits of its heap storage
/// and the integer indices that its array methods use.
fn fixed_bounds(
    range: &UnpackedRange,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
    what: &str,
) -> Converted<(i128, i128)> {
    let bound = |expr: &ConstExpr| {
        eval_ast_const_expr(&tree.functions, expr, &context.const_env)
            .ok_or_else(|| unsupported(format!("{what} with a range that is not constant")))
    };
    // The checks of every fixed-size unpacked dimension, then a count of
    // elements a container holds.
    types::validate_unpacked_dimension_sizes(
        &tree.functions,
        std::slice::from_ref(range),
        &context.const_env,
    )?;
    let fixed = (bound(range.left())?, bound(range.right())?);
    if fixed
        .0
        .abs_diff(fixed.1)
        .checked_add(1)
        .is_none_or(|count| count > MAX_FIXED_PROPERTY_ELEMENTS)
    {
        return Err(unsupported(format!(
            "fixed-size array {what} of more than {MAX_FIXED_PROPERTY_ELEMENTS} elements"
        )));
    }
    Ok(fixed)
}

impl ContainerType {
    /// Whether an element can carry a reference cell, even inside another array.
    pub(super) fn contains_element_references(&self) -> bool {
        std::iter::successors(Some(self), |level| {
            level.element.container().map(AsRef::as_ref)
        })
        .any(|level| {
            matches!(
                level.layout.kind,
                ContainerKind::Queue { .. } | ContainerKind::Dynamic
            ) && level.fixed.is_none()
        })
    }

    /// The semantic type of the container's elements: the element's own
    /// binding, else the element of the container's semantic type.
    fn element_id(&self, table: &semantic_types::TyTable) -> Option<semantic_types::TyId> {
        self.element.binding.get(table).or_else(|| {
            match self.binding.get(table).map(|id| table.data(id)) {
                Some(semantic_types::TyData::Array { element, .. }) => Some(*element),
                _ => None,
            }
        })
    }

    /// The semantic type of the index of an associative array, as
    /// [`Self::element_id`] tells that of its elements.
    fn key_id(&self, table: &semantic_types::TyTable) -> Option<semantic_types::TyId> {
        self.key.as_ref()?.binding.get(table).or_else(|| {
            match self.binding.get(table).map(|id| table.data(id)) {
                Some(semantic_types::TyData::Array {
                    kind: semantic_types::ArrayKind::Associative { key },
                    ..
                }) => *key,
                _ => None,
            }
        })
    }

    /// The class of the elements of a container of handles (IEEE 1800-2023
    /// 8.4), from their semantic type.
    pub(super) fn element_class(&self, table: &semantic_types::TyTable) -> Option<Arc<str>> {
        Self::part_class(self.element_id(table), table)
    }

    /// The class of the index of an associative array with a class index
    /// (7.8.5), from its semantic type.
    pub(super) fn key_class(&self, table: &semantic_types::TyTable) -> Option<Arc<str>> {
        Self::part_class(self.key_id(table), table)
    }

    /// Associative arrays may use a virtual interface as their key (7.8.5).
    fn interface_key(
        &self,
        table: &semantic_types::TyTable,
    ) -> Option<Arc<virtual_interfaces::VirtualInterface>> {
        virtual_interfaces::of_type(table, self.key_id(table)?)
    }

    pub(super) fn is_dynamic_sequence(&self) -> bool {
        self.fixed.is_none()
            && matches!(
                self.layout.kind,
                ContainerKind::Dynamic | ContainerKind::Queue { .. }
            )
    }

    /// Whether the container's elements are of an unpacked structure type
    /// (7.2), from their semantic type.
    pub(super) fn element_is_unpacked_struct(&self, table: &semantic_types::TyTable) -> bool {
        // A row stored as a handle retains the fixed array's semantic
        // type. Its records are elements of the inner container (7.4.2).
        self.element.container().is_none()
            && unpacked_structs::is_struct(
                self.element_id(table),
                table,
                self.element.unpacked_struct().is_some(),
            )
    }

    /// The declaration of the unpacked structure type of the container's
    /// elements (7.2), from their semantic type.
    pub(super) fn element_struct<'a>(
        &'a self,
        table: &'a semantic_types::TyTable,
    ) -> Option<&'a Arc<unpacked_structs::UnpackedStruct>> {
        if self.element.container().is_some() {
            return None;
        }
        unpacked_structs::declaration_of(
            self.element_id(table),
            table,
            self.element.unpacked_struct(),
        )
    }

    /// The enumeration of the container's elements (6.19), from their
    /// semantic type.
    pub(super) fn element_enumeration(
        &self,
        table: &semantic_types::TyTable,
    ) -> enums::Enumeration {
        enums::Enumeration::of(self.element_id(table), table)
    }

    /// The enumeration of the index of an associative array (7.8.4), from
    /// its semantic type; none without an index.
    pub(super) fn key_enumeration(&self, table: &semantic_types::TyTable) -> enums::Enumeration {
        if self.key.is_none() {
            return enums::Enumeration::default();
        }
        enums::Enumeration::of(self.key_id(table), table)
    }

    /// The class of the element or index type of the container whose
    /// semantic type is `id`.
    fn part_class(
        id: Option<semantic_types::TyId>,
        table: &semantic_types::TyTable,
    ) -> Option<Arc<str>> {
        id.and_then(|id| table.handle_class(id)).cloned()
    }

    /// Whether the unpacked dimensions include both fixed and variable sizes.
    pub(super) fn mixed_dimensions(&self) -> bool {
        let mut level = self;
        while let Some(inner) = level.element.container() {
            if inner.fixed.is_some() != self.fixed.is_some() {
                return true;
            }
            level = inner;
        }
        false
    }

    /// The declared fixed-size array type and bounds of the container (7.4).
    pub(super) fn fixed_type(&self) -> Option<Type> {
        let (left, right) = self.fixed?;
        let mut ty = self
            .element
            .container()
            .and_then(|inner| inner.fixed_type())
            .unwrap_or_else(|| self.element.clone());
        ty.unpacked_ranges_mut().insert(
            0,
            UnpackedRange::new(
                parameters::const_expr_from_i128(left),
                parameters::const_expr_from_i128(right),
            ),
        );
        ty.binding = self.binding.clone();
        Some(ty)
    }

    /// A slice of a stored structure array must keep its record handles,
    /// including when it selects whole rows of a multidimensional array.
    pub(super) fn stores_structs(&self) -> bool {
        let mut element = &self.element;
        while let Some((Some(_), inner)) = element.sequence_dimension() {
            element = inner;
        }
        element.unpacked_struct().is_some()
    }

    /// Layout of a fixed array of structures stored as a class member.
    pub(super) fn record_array(&self) -> crate::ir::RecordArray<'_> {
        let mut innermost = self;
        while let Some(inner) = innermost.element.container() {
            innermost = inner;
        }
        crate::ir::RecordArray {
            count: self.fixed_size().expect("fixed-size member") as usize,
            layout: &self.layout,
            record: innermost.record.as_ref(),
        }
    }

    /// The number of elements of the fixed-size array the container holds.
    pub(super) fn fixed_size(&self) -> Option<u64> {
        self.fixed
            .map(|(left, right)| left.abs_diff(right) as u64 + 1)
    }
}

/// The type of a container of type `container`: a heap handle.
pub(super) fn of(container: ContainerType) -> Type {
    let binding = container.binding.clone();
    let mut ty = Type::new(TypeKind::Object);
    ty.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("31".into()),
        ConstExpr::Literal("0".into()),
    ));
    ty.keep_container(Some(Arc::new(container)));
    // A container's type is the one it was bound to, if it was, and so is
    // its element type, as it has no unpacked dimensions.
    ty.element = binding.clone();
    ty.binding = binding;
    ty
}

/// The shape of a value of container type `container`.
pub(super) fn shape(container: &ContainerType) -> VariableDimensions {
    procedural::dimensions_from_type(&of(container.clone()))
}

/// Whether declared shape `shape` holds dynamically sized arrays: it is a
/// dynamic array, queue or associative array, or a fixed-size array of
/// them (7.5, 7.8, 7.10), as its type tells.
pub(super) fn holds_container(
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> bool {
    shape_holds_container(shape, &mut session.types, &tree.functions, &dims.const_env)
}

/// [`holds_container`] with the constants of `env`. A shape whose type
/// cannot be formed in `env` is told by its container metadata, which every
/// shape keeps until declarations bind their types.
fn shape_holds_container(
    shape: &VariableDimensions,
    table: &mut semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
) -> bool {
    // A fixed array of records with managed members also occupies a
    // container. Its declared type keeps the fixed dimension.
    if shape
        .container()
        .is_some_and(|storage| storage.fixed.is_some())
    {
        return true;
    }
    let metadata = shape.container().is_some();
    let Some(mut ty) = shape.type_id(table, functions, env) else {
        return metadata;
    };
    while let semantic_types::TyData::Array {
        kind: semantic_types::ArrayKind::Fixed(_),
        element,
    } = table.data(ty)
    {
        ty = *element;
    }
    let found = matches!(table.data(ty), semantic_types::TyData::Array { .. });
    debug_assert_eq!(
        found, metadata,
        "the type and the container metadata of a shape disagree"
    );
    found
}

/// The type of native expression `id` when it is a dynamic array, queue
/// or associative array value (7.5, 7.8, 7.10), as its type tells, or
/// `None` for another value or one whose type is not known.
pub(super) fn value_container(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<semantic_types::TyId> {
    let ty = expression_types::type_of(tree, session, id, native, dims).ok()?;
    matches!(
        session.types.data(ty),
        semantic_types::TyData::Array { kind, .. }
            if !matches!(kind, semantic_types::ArrayKind::Fixed(_))
    )
    .then_some(ty)
}

/// The semantic type of native expression `id` when it is an array held
/// in a container: a dynamically sized one (see [`value_container`]), or a
/// fixed-size one that a container holds, a class property or an element
/// of a container. A fixed-size array variable takes its elements (IEEE
/// 1800-2023 7.6).
pub(super) fn held_array(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<semantic_types::TyId> {
    value_container(id, native, tree, session, dims).or_else(|| {
        native_type(id, native, tree, session, dims)
            .ok()
            .flatten()
            .filter(|container| container.fixed.is_some())?;
        expression_types::type_of(tree, session, id, native, dims).ok()
    })
}

pub(super) fn native_type(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Arc<ContainerType>>> {
    let ungrouped = expression_binding::ungroup(id, native);
    if matches!(
        native.expression(ungrouped).kind,
        ExprKind::Pattern {
            target: Some(_),
            ..
        }
    ) && std::ptr::eq(native, tree.declarations())
        && let Some(shape) = patterns::typed_shape(ungrouped, tree, dims)?
        && let Some(storage) = shape.container()
        && storage.is_dynamic_sequence()
    {
        return Ok(Some(storage.clone()));
    }
    if let ExprKind::Cast { target, .. } = native.expression(ungrouped).kind
        && let Some(shape) = expression_binding::cast_shape(target, native, tree, session, dims)?
        && let Some(storage) = shape.container()
        && storage.is_dynamic_sequence()
    {
        return Ok(Some(storage.clone()));
    }
    // The result of a function or method call that returns a container
    // (IEEE 1800-2023 13.4.1), whose callee may also name a variable.
    if let ExprKind::Call { .. } = &native.expression(ungrouped).kind
        && let Some(container) = returned_container(ungrouped, true, native, tree, session, dims)
    {
        return Ok(Some(container));
    }
    // A variable, also a package variable named `p::q` (IEEE 1800-2023
    // 26.3).
    if let Some(name) = expression_binding::native_name(tree, id, native)
        && let Some(shape) = dims.get(&name)
    {
        return Ok(shape.container().cloned());
    }
    // A member of a variable of unpacked structure type, which is a leaf
    // variable of its own (see `unpacked_structs`).
    if let Some(name) = unpacked_structs::native_member(id, native, &session.types, dims)
        && let Some(shape) = dims.get(&name)
    {
        return Ok(shape.container().cloned());
    }
    // A container member of a container element, `q[i].m`.
    if matches!(native.expression(ungrouped).kind, ExprKind::Member { .. })
        && let Some((member, _)) = element_member(id, native, tree, session, dims)?
    {
        return Ok(member.container().cloned());
    }
    // A hierarchical name, or the name of a member of an interface, is
    // bound to a local variable of the type of the object it denotes.
    if matches!(native.expression(ungrouped).kind, ExprKind::Member { .. })
        && let Some(name) = expression_binding::path_signal(tree, session, ungrouped, native, dims)
        && let Some(shape) = dims.get(&name)
    {
        return Ok(shape.container().cloned());
    }
    if let Some((property, _)) =
        expression_binding::object_property(tree, session, id, native, dims)?
    {
        return Ok(property.storage.or(property.r#type.container().cloned()));
    }
    if let Some(name) = expression_binding::object_static_property(tree, session, id, native, dims)?
        && let Some(shape) = dims.get(&name)
    {
        return Ok(shape.container().cloned());
    }
    // A conditional of containers, whose operands have equivalent types
    // (IEEE 1800-2023 11.4.11), has their type.
    if let ExprKind::Conditional {
        then_expression,
        else_expression,
        ..
    } = &native.expression(ungrouped).kind
    {
        for operand in [*then_expression, *else_expression] {
            if let Some(container) = native_type(operand, native, tree, session, dims)? {
                return Ok(Some(container));
            }
        }
        return Ok(None);
    }
    // An element popped from a queue of containers.
    let callee = match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        ExprKind::Call { expression, .. } => Some(*expression),
        ExprKind::Member { .. } => Some(expression_binding::ungroup(id, native)),
        _ => None,
    };
    if let Some(callee) = callee
        && let ExprKind::Member {
            expression, name, ..
        } = &native.expression(callee).kind
        && matches!(name.spelling.as_str(), "pop_front" | "pop_back")
        && let Some(outer) = native_type(*expression, native, tree, session, dims)?
        && let Some(inner) = outer.element.container().cloned()
    {
        return Ok(Some(inner));
    }
    // The result of a method called without parentheses, `h.m` (13.4.1,
    // 13.5.5).
    if matches!(native.expression(ungrouped).kind, ExprKind::Member { .. })
        && let Some(container) = returned_container(ungrouped, false, native, tree, session, dims)
    {
        return Ok(Some(container));
    }
    // A slice retains the element type. An index into a container of
    // containers selects its inner type, as for `m[a]` of `m[a][b]`.
    if let ExprKind::Select {
        expression,
        dimension,
    } = &native
        .expression(expression_binding::ungroup(id, native))
        .kind
        && let Some(outer) = native_type(*expression, native, tree, session, dims)?
    {
        if matches!(
            dimension.kind,
            DimensionKind::Range { .. }
                | DimensionKind::Queue(Some(_))
                | DimensionKind::Indexed { .. }
        ) {
            match outer.layout.kind {
                ContainerKind::Dynamic if outer.fixed.is_none() || outer.stores_structs() => {
                    // These elements still live in a heap sequence, but
                    // the slice itself is a fixed-size array (7.4.5).
                    // Keep its type for assignment and sized DPI formals.
                    if let Ok(ty) = expression_types::type_of(tree, session, id, native, dims)
                        && let semantic_types::TyData::Array {
                            kind: semantic_types::ArrayKind::Fixed(range),
                            ..
                        } = session.types.data(ty)
                    {
                        let mut slice = (*outer).clone();
                        slice.fixed = Some((range.left, range.right));
                        slice.binding.set(&session.types, ty);
                        return Ok(Some(Arc::new(slice)));
                    }
                }
                ContainerKind::Queue { .. } => {
                    let mut slice = (*outer).clone();
                    slice.layout.kind = ContainerKind::Queue { capacity: 0 };
                    return Ok(Some(Arc::new(slice)));
                }
                _ => {}
            }
        }
        if matches!(
            dimension.kind,
            DimensionKind::Index(_) | DimensionKind::Queue(None)
        ) {
            return Ok(outer.element.container().cloned());
        }
    }
    locators::result_type(
        expression_binding::ungroup(id, native),
        native,
        tree,
        session,
        dims,
    )
}

/// The container type that `call` returns: a method's, or for a call with
/// parentheses (`called`), a function's.
fn returned_container(
    call: ExprId,
    called: bool,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<Arc<ContainerType>> {
    let method = expression_binding::object_call_method(tree, session, call, native, dims);
    let name = match method.ok().flatten() {
        Some((name, ..)) => name,
        None if called => expression_binding::callable_name(
            tree,
            expression_binding::call_callee(call, native),
            native,
        )?,
        None => return None,
    };
    dims.function_return_types.get(&name)?.container.clone()
}

/// The layout of the container `target` that receives a conditional when its
/// `condition` may be ambiguous: a condition with X or Z bits evaluates both
/// operands, which the target receives converted, and merges them rather
/// than selecting one (IEEE 1800-2023 11.4.11), see `ContainerOp::Conditional`.
pub(super) fn conditional<'a>(
    condition: ExprId,
    target: Option<&'a VariableDimensions>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    native: &celox_sv_syntax::Declarations,
    dims: &PackedDimensions,
) -> Option<&'a ContainerType> {
    let target = target
        .filter(|shape| shape.unpacked.is_empty())
        .and_then(|shape| shape.container().map(|c| &**c))?;
    expression_types::type_of(tree, session, condition, native, dims)
        .is_ok_and(|ty| {
            matches!(
                session.types.data(ty),
                semantic_types::TyData::Packed(packed) if packed.four_state
            )
        })
        .then_some(target)
}

pub(super) fn call(op: ContainerOp, layout: ContainerLayout, args: Vec<Expr>) -> Expr {
    classes::object_call(ObjectOp::Container { op, layout }, args)
}

/// The destination of `$readmemh` or `$readmemb` when native expression
/// `id` is a container: the store of a sequence or associative array element,
/// which lowering completes with the index and value of each word (IEEE
/// 1800-2023 21.4.1). The indices are of an integral type; a word is a
/// packed value, here one that an element holds without a record.
pub(super) fn memory_load(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let native = tree.declarations();
    let Some(target) = native_type(id, native, tree, session, dims)? else {
        return Ok(None);
    };
    if matches!(
        target.layout.kind,
        ContainerKind::Associative { string: true, .. }
            | ContainerKind::Associative { object: true, .. }
    ) {
        return Err(unsupported(
            "memory load into an associative array without integral indices",
        ));
    }
    check_written_storage(id, tree, session, dims)?;
    check_memory_word_type(&target, tree, dims)?;
    // The file loads the array the argument names, not a copy that a call
    // or an operator gives (21.4).
    check_memory_variable(id, native, tree, session, dims)?;
    let container = expression_binding::array_value(id, native, tree, session, dims)?;
    // The element store is completed by lowering. A fixed array property
    // also supplies the declared bounds used to interpret file addresses.
    let mut operands = vec![container];
    if let Some((left, right)) = target.fixed {
        operands.extend([
            Expr::Literal(left.to_string()),
            Expr::Literal(right.to_string()),
        ]);
    }
    Ok(Some(call(
        ContainerOp::Set,
        target.layout.clone(),
        operands,
    )))
}

/// The layout needed to dump a dynamic array, queue or integral-indexed
/// associative array. Only the stored words of an associative array are output.
pub(super) fn memory_dump(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(u32, system_functions::MemoryDumpKind)>> {
    let Some(target) = native_type(id, tree.declarations(), tree, session, dims)? else {
        return Ok(None);
    };
    if matches!(
        target.layout.kind,
        ContainerKind::Associative { string: true, .. }
            | ContainerKind::Associative { object: true, .. }
    ) {
        return Err(unsupported(
            "memory dump of an associative array without integral indices",
        ));
    }
    check_memory_variable(id, tree.declarations(), tree, session, dims)?;
    check_memory_word_type(&target, tree, dims)?;
    use system_functions::MemoryDumpKind;
    let kind = match (target.fixed, target.layout.kind) {
        (Some((left, right)), _) => MemoryDumpKind::Fixed { left, right },
        (
            _,
            ContainerKind::Associative {
                key_width, signed, ..
            },
        ) => MemoryDumpKind::Associative {
            key_width: key_width.unwrap_or(32),
            signed,
        },
        _ => MemoryDumpKind::Sequence,
    };
    Ok(Some((target.layout.width, kind)))
}

fn check_memory_variable(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let ungrouped = expression_binding::ungroup(id, native);
    if !matches!(
        native.expression(ungrouped).kind,
        ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Select { .. }
    ) || matches!(native.expression(ungrouped).kind, ExprKind::Member { .. })
        && returned_container(ungrouped, false, native, tree, session, dims).is_some()
    {
        return Err(unsupported("memory task operand is not a variable"));
    }
    Ok(())
}

fn check_memory_word_type(
    target: &ContainerType,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<()> {
    // A file address names an integral index (21.4.1): not a process or a
    // chandle, which are identities (7.8.5, 9.7, 6.14). The memory-file
    // reader gives addresses in 64 bits.
    let integral = |r#type: &Type| {
        matches!(
            r#type.kind(),
            TypeKind::Bit | TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
        ) && r#type.container().is_none()
            && r#type.unpacked_ranges.is_empty()
    };
    if let Some(key) = &target.key
        && (!integral(key)
            || casts::expr_type_from_type(&tree.functions, key, &dims.const_env)
                .is_none_or(|key| key.width > 64))
    {
        return Err(unsupported(
            "memory I/O on an associative array whose index type is not integral of at most 64 bits",
        ));
    }
    // A word is a packed value: not a process, an event or a chandle.
    if target.record.is_some() || target.layout.handle.is_some() || !integral(&target.element) {
        return Err(unsupported(
            "memory I/O on a container whose elements are not integral values of at most 64 bits",
        ));
    }
    Ok(())
}

/// `new[size]` or `new[size](init)`, which only an assignment or a
/// declaration initializer may use (IEEE 1800-2023 7.5.1).
pub(super) fn dynamic_array_new(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Option<(&Dimension, Option<ExprId>)> {
    let root = expression_binding::ungroup(root, native);
    let (construct, initializer) = match &native.expression(root).kind {
        ExprKind::Call {
            expression,
            arguments,
        } if arguments.len() == 1 && arguments[0].name.is_none() => {
            (*expression, arguments[0].value)
        }
        _ => (root, None),
    };
    match &native.expression(construct).kind {
        ExprKind::Select {
            expression,
            dimension,
        } if matches!(&native.expression(*expression).kind, ExprKind::Name(n) if n.spelling == "new") => {
            Some((dimension, initializer))
        }
        _ => None,
    }
}

/// Preserve the element type whether the receiving formal uses heap
/// storage for the records or expects their flat value.
pub(super) fn record_concatenation(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    shape: &VariableDimensions,
) -> Converted<Option<Expr>> {
    if let Some(target) = shape.container()
        && shape.unpacked.is_empty()
        && target.element_is_unpacked_struct(&session.types)
    {
        return assignment(id, tree, session, dims, target).map(Some);
    }
    if shape.unpacked.len() != 1 || shape.structure_declaration().is_none() {
        return Ok(None);
    }
    let Some(ty) = type_names::declared_type(shape) else {
        return Err(unsupported(
            "type of an unpacked record array concatenation",
        ));
    };
    let target = fixed_storage(ty, &session.types, tree, dims, "record array concatenation")?;
    let value = fixed_assignment(id, tree, session, dims, &target)?;
    fixed_bits(value, &target).map(Some)
}

/// A fixed-size input formal receives a sequence by value. Check its
/// current length before converting the captured handle (7.6, 13.5.1).
pub(super) fn argument(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let native = tree.declarations();
    if let Some(size) = target.fixed_size()
        && let Some(source) = native_type(root, native, tree, session, dims)?
        && source.fixed.is_none()
    {
        check_fixed_compatible(root, tree, session, dims, target, "fixed-size array input")?;
        let value = expression_binding::array_value(root, native, tree, session, dims)?;
        return Ok(convert(
            checked_fixed_value(value, &source.layout, size),
            target,
        ));
    }
    assignment(root, tree, session, dims, target)
}

/// Container assignment is value assignment, whereas object elements are handles.
pub(super) fn assignment(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    if target.fixed.is_some() {
        return fixed_assignment(root, tree, session, dims, target);
    }
    assignment_value(root, tree, session, dims, target)
}

/// Bind a sequence value before applying any fixed destination length check.
pub(super) fn assignment_value(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let native = tree.declarations();
    let root = expression_binding::ungroup(root, native);
    // The operands of a conditional received by a container are received by
    // it as the conditional is (IEEE 1800-2023 10.8): the conditional is
    // bound as any other, its condition a Boolean test, with the container
    // as the target of its operands, each converted to it as any container
    // value (see `conditional`).
    if let ExprKind::Conditional { .. } = &native.expression(root).kind {
        return expression_binding::bind_value(
            root,
            native,
            tree,
            session,
            dims,
            Some(&procedural::dimensions_from_type(&of(target.clone()))),
        );
    }
    if let Some((dimension, initializer)) = dynamic_array_new(root, native) {
        if target.layout.kind != ContainerKind::Dynamic {
            return Err(unsupported("new[] requires a dynamic array"));
        }
        let DimensionKind::Index(size) = dimension.kind else {
            return Err(unsupported("dynamic array size"));
        };
        expression_binding::check_chandle_array_operand(size, native, tree, session, dims)?;
        virtual_interfaces::check_operator(tree, session, size, native, dims, "array size")?;
        let size = expression_binding::value(size, native, tree, session, dims)?;
        let init = match initializer {
            // `'{default: v}` gives each of the `size` elements the value
            // `v` (10.9.1: every element is covered): an empty array whose
            // default element is `v`, which `New` takes for the elements
            // past the ones it copies.
            Some(id)
                if let Some(value) = default_only_pattern(id, native)
                    && target.element.container().is_none()
                    && !target.element_is_unpacked_struct(&session.types) =>
            {
                let value = element_value(value, tree, session, dims, target)?;
                call(ContainerOp::WithDefault, target.layout.clone(), vec![value])
            }
            // An assignment pattern is an array of the target's type, as
            // when it is assigned to the array (10.9.1).
            Some(id)
                if matches!(
                    native
                        .expression(expression_binding::ungroup(id, native))
                        .kind,
                    ExprKind::Pattern { target: None, .. }
                ) =>
            {
                assignment(id, tree, session, dims, target)?
            }
            Some(id) => sequence_value(id, tree, session, dims, target)?,
            None => Expr::Literal("0".into()),
        };
        // The elements copied from `src` are assigned to the elements of
        // the new array (7.5.1), converted as any container value is.
        return Ok(inner_levels(
            call(ContainerOp::New, target.layout.clone(), vec![size, init]),
            target,
        ));
    }
    // An associative array pattern: a value for each key, and one for the
    // keys it does not name with `default` (IEEE 1800-2023 10.9.1).
    if matches!(target.layout.kind, ContainerKind::Associative { .. })
        && let ExprKind::Pattern {
            target: None,
            items,
        } = &native.expression(root).kind
        && !items.is_empty()
        && items.iter().all(|item| item.key.is_some())
    {
        let is_default = |key: ExprId| {
            matches!(
                &native.expression(expression_binding::ungroup(key, native)).kind,
                ExprKind::Literal(text) if text == "default"
            )
        };
        let mut default = None;
        let mut pairs = Vec::new();
        for item in items {
            let key = item.key.expect("checked: every item is keyed");
            if is_default(key) {
                if default.is_some() {
                    return Err(unsupported("assignment pattern with two defaults"));
                }
                default = Some(element_value(item.value, tree, session, dims, target)?);
            } else {
                validation::validate_pattern_index(key, tree, session, dims)?;
                pairs.push(index_value(key, root, tree, session, dims, target)?);
                pairs.push(element_value(item.value, tree, session, dims, target)?);
            }
        }
        if pairs.is_empty() {
            return Ok(call(
                ContainerOp::WithDefault,
                target.layout.clone(),
                default.into_iter().collect(),
            ));
        }
        let keyed = ContainerOp::Keyed {
            default: default.is_some(),
        };
        return Ok(call(
            keyed,
            target.layout.clone(),
            default.into_iter().chain(pairs).collect(),
        ));
    }
    if target.is_dynamic_sequence()
        && matches!(
            native.expression(root).kind,
            ExprKind::Pattern { target: None, .. }
        )
    {
        return patterns::bind_native(root, native, tree, session, dims, Some(&shape(target)));
    }
    let items = match &native.expression(root).kind {
        ExprKind::Concatenation(items) => Some(items.clone()),
        ExprKind::Pattern {
            target: None,
            items,
        } if items.iter().all(|item| item.key.is_none()) => {
            Some(items.iter().map(|item| item.value).collect())
        }
        _ => None,
    };
    if let Some(items) = items {
        if matches!(target.layout.kind, ContainerKind::Associative { .. }) {
            return Err(unsupported("associative array assignment pattern"));
        }
        // An item of a concatenation that is itself an array contributes its
        // elements (IEEE 1800-2023 10.10); an associative array has no order
        // to concatenate. An assignment pattern item is one element (10.9).
        let concatenation = matches!(native.expression(root).kind, ExprKind::Concatenation(_));
        let mut parts = Vec::with_capacity(items.len());
        let mut values = Vec::with_capacity(items.len());
        for id in items {
            if concatenation && target.element_is_unpacked_struct(&session.types) {
                // A pattern without an explicit type cannot take its type
                // from the surrounding concatenation (10.10).
                expression_types::type_of(tree, session, id, native, dims)?;
            }
            if concatenation
                && (target.layout.handle.is_none() || target.record.is_some())
                && let Some(part) = numeric_array_item(id, tree, session, dims, target)?
            {
                parts.push(Some(target.layout.clone()));
                values.push(part);
                continue;
            }
            match native_type(id, native, tree, session, dims)? {
                // An item that is itself an array of the target's elements
                // contributes them; of a target whose elements are
                // containers, an item of the element type is one element.
                Some(item)
                    if concatenation
                        && (target.element.container().is_none()
                            || array_item(id, native, tree, session, dims, target)) =>
                {
                    if matches!(item.layout.kind, ContainerKind::Associative { .. }) {
                        return Err(unsupported(
                            "associative array in an unpacked array concatenation",
                        ));
                    }
                    check_compatible(id, native, tree, session, dims, target, true)?;
                    parts.push(Some(item.layout.clone()));
                    values.push(expression_binding::array_value(
                        id, native, tree, session, dims,
                    )?);
                }
                None if concatenation
                    && let Some(value) =
                        fixed_sequence_operand(id, tree, session, dims, target)? =>
                {
                    parts.push(Some(target.layout.clone()));
                    values.push(value);
                }
                None if concatenation
                    && let Some(value) = expression_binding::fixed_chandle_item(
                        id, tree, session, dims, target,
                    )? =>
                {
                    parts.push(Some(target.layout.clone()));
                    values.push(value);
                }
                _ => {
                    parts.push(None);
                    values.push(element_value(id, tree, session, dims, target)?);
                }
            }
        }
        if parts.iter().any(Option::is_some) {
            return Ok(inner_levels(
                classes::object_call(
                    ObjectOp::Concat(Box::new(ContainerConcat {
                        result: target.layout.clone(),
                        parts,
                    })),
                    values,
                ),
                target,
            ));
        }
        return Ok(call(ContainerOp::Literal, target.layout.clone(), values));
    }
    Ok(convert(
        sequence_value(root, tree, session, dims, target)?,
        target,
    ))
}

/// An array in an unpacked concatenation contributes its elements as
/// individual assignments (10.10). Whole-array assignment (7.6) requires
/// equivalent elements and does not perform these numeric conversions.
fn numeric_array_item(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Option<Expr>> {
    use semantic_types::{ArrayKind, TyData};

    let native = tree.declarations();
    let Ok(source) = expression_types::type_of(tree, session, id, native, dims) else {
        return Ok(None);
    };
    let TyData::Array { ref kind, element } = *session.types.data(source) else {
        return Ok(None);
    };
    let fixed = match kind {
        ArrayKind::Fixed(_) => true,
        ArrayKind::Dynamic | ArrayKind::Queue { .. } => false,
        ArrayKind::Associative { .. } => return Ok(None),
    };
    let Some(destination) = semantic_types::of_type(
        &mut session.types,
        &tree.functions,
        &target.element,
        &dims.const_env,
    ) else {
        return Ok(None);
    };
    if !session.types.data(element).is_numeric() || !session.types.data(destination).is_numeric() {
        return Ok(None);
    }
    let equivalent = session.types.equivalent(element, destination);
    let variable = array_variable_name(id, tree).and_then(|name| dims.get(&name));
    let storage = native_type(id, native, tree, session, dims)?;
    if equivalent && (storage.is_some() || variable.is_some()) {
        return Ok(None);
    }
    session
        .types
        .assignable(element, destination)
        .map_err(|_| {
            unsupported("incompatible numeric element of an unpacked array concatenation")
        })?;
    let (item, value) = if let Some(item) = storage {
        (
            item,
            expression_binding::array_value(id, native, tree, session, dims)?,
        )
    } else if let Some(shape) = variable {
        let declared = type_names::declared_type(shape)
            .ok_or_else(|| unsupported("type of a fixed array concatenation item"))?;
        let item = fixed_storage(
            declared,
            &session.types,
            tree,
            dims,
            "numeric concatenation item",
        )?;
        let value = fixed_array_literal(id, tree, &session.types, dims, &item)?;
        (item, value)
    } else if fixed {
        // Slices and function results are flat values. Split them at
        // the source width before performing any element conversions.
        let item = numeric_storage(source, tree, &session.types, dims)?;
        let value = expression_binding::array_value(id, native, tree, session, dims)?;
        let value = store_fixed_expression(value, &item)?;
        (item, value)
    } else {
        return Ok(None);
    };
    if equivalent {
        return Ok(Some(value));
    }
    Ok(Some(convert_numeric_elements(value, &item, target)))
}

fn numeric_storage(
    source: semantic_types::TyId,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
) -> Converted<Arc<ContainerType>> {
    let semantic_types::TyData::Array {
        kind: semantic_types::ArrayKind::Fixed(range),
        element,
    } = *table.data(source)
    else {
        return Err(unsupported("fixed numeric array operand"));
    };
    let mut ty = Type::numeric(table.data(element))
        .ok_or_else(|| unsupported("numeric array concatenation item"))?;
    ty.unpacked_ranges_mut().push(UnpackedRange::new(
        parameters::const_expr_from_i128(range.left),
        parameters::const_expr_from_i128(range.right),
    ));
    ty.bind(table, source);
    fixed_storage(&ty, table, tree, dims, "numeric concatenation item")
}

fn convert_numeric_elements(value: Expr, item: &ContainerType, target: &ContainerType) -> Expr {
    // Numeric elements wider than a word use a record whose handle is
    // unsigned and two-state. Convert the declared field, not that handle.
    let wide = |array: &ContainerType| array.record.as_ref().map(|record| record.fields[0]);
    let shape = |field: crate::system_functions::ObjectField| (field.width, field.four_state);
    let source_field = wide(item);
    call(
        ContainerOp::ConvertElements {
            signed: source_field.map_or(item.layout.signed, |field| field.signed),
            wide_source: source_field.map(shape),
            wide_target: wide(target).map(shape),
        },
        ContainerLayout {
            kind: ContainerKind::Dynamic,
            ..target.layout.clone()
        },
        vec![value],
    )
}

/// Read a sequence once for assignment or as the initializer of new[].
fn sequence_value(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    if let Some(value) = fixed_sequence_operand(id, tree, session, dims, target)? {
        return Ok(value);
    }
    let native = tree.declarations();
    check_compatible(id, native, tree, session, dims, target, true)?;
    expression_binding::array_value(id, native, tree, session, dims)
}

/// Materialize an ordinary fixed array's elements in declaration order only
/// when the source is assignment-compatible with the whole sequence (7.6).
/// Otherwise a concatenation may need to treat the array as one element.
fn fixed_sequence_operand(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Option<Expr>> {
    // An array member can be a flat value even when its destination
    // holds record handles. Use the source's own bounds for this part.
    if target.element_is_unpacked_struct(&session.types)
        && let Ok(source) = expression_types::type_of(tree, session, id, tree.declarations(), dims)
        && let semantic_types::TyData::Array {
            kind: semantic_types::ArrayKind::Fixed(range),
            ..
        } = session.types.data(source)
    {
        let mut part = target.clone();
        part.fixed = Some((range.left, range.right));
        part.layout.kind = ContainerKind::Dynamic;
        part.binding = Default::default();
        return fixed_assignment(id, tree, session, dims, &part).map(Some);
    }
    let Some(shape) = array_variable_name(id, tree).and_then(|name| dims.get(&name)) else {
        return Ok(None);
    };
    if shape.unpacked.is_empty()
        || shape.container().is_some()
        || !array_item(id, tree.declarations(), tree, session, dims, target)
    {
        return Ok(None);
    }
    let declared = type_names::declared_type(shape)
        .ok_or_else(|| unsupported("type of a fixed array sequence operand"))?;
    let storage = fixed_storage(declared, &session.types, tree, dims, "sequence operand")?;
    fixed_array_literal(id, tree, &session.types, dims, &storage).map(Some)
}

/// Capture a flat fixed array once, then extract its elements in
/// declaration order. The two-argument Convert shares that snapshot
/// across the selectors even when the expression has side effects.
fn store_fixed_expression(value: Expr, target: &ContainerType) -> Converted<Expr> {
    let array = target.record_array();
    let width = array
        .checked_width()
        .filter(|width| (1..=constant_folding::MAX_CONSTANT_VALUE_BITS).contains(width))
        .ok_or_else(|| unsupported("fixed array storage width"))?;
    let value = Expr::Resize {
        expr: Box::new(value),
        width,
        signed: false,
    };
    let elements = array.store(&value.clone().into(), 0).into();
    Ok(call(
        ContainerOp::Convert,
        target.layout.clone(),
        vec![value, elements],
    ))
}

/// A cast gives its operand an assignment context (6.24.1, 10.8).
/// In particular, a concatenation of reals has no packed type to
/// convert. Collect its items directly in the fixed element type.
pub(super) fn fixed_numeric_cast(
    id: ExprId,
    items: &[ExprId],
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let ty =
        type_names::declared_type(shape).ok_or_else(|| unsupported("fixed array cast type"))?;
    let target = fixed_storage(ty, &session.types, tree, dims, "array cast")?;
    // Parameters are evaluated before the runtime heap exists. Keep a
    // concatenation of integral scalars and flat arrays in its bit layout.
    if let Some(value) = flat_integral_cast(items, tree, session, dims, &target)? {
        return Ok(value);
    }
    let value = fixed_concatenation(id, items, tree, session, dims, &target)?;
    fixed_bits(value, &target)
}

fn flat_integral_cast(
    items: &[ExprId],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Option<Expr>> {
    use semantic_types::{ArrayKind, TyData};

    let native = tree.declarations();
    let Some(destination) = semantic_types::of_type(
        &mut session.types,
        &tree.functions,
        &target.element,
        &dims.const_env,
    ) else {
        return Ok(None);
    };
    let TyData::Packed(bits) = session.types.data(destination) else {
        return Ok(None);
    };
    let width = bits.bits();
    let size = u128::from(target.fixed_size().expect("fixed cast"));
    let limit = constant_folding::MAX_CONSTANT_VALUE_BITS as u128;
    if width == 0 || size.saturating_mul(width) > limit {
        return Ok(None);
    }
    // Decide the representation before binding any operands. A call
    // must be bound once even when its result needs a runtime conversion.
    let mut layout = Vec::with_capacity(items.len());
    let mut length = 0u128;
    for &id in items {
        let Ok(ty) = expression_types::type_of(tree, session, id, native, dims) else {
            return Ok(None);
        };
        let (element, row) = match *session.types.data(ty) {
            TyData::Array {
                kind: ArrayKind::Fixed(range),
                element,
            } => {
                if native_type(id, native, tree, session, dims)?.is_some() {
                    return Ok(None);
                }
                (element, Some(range.size()))
            }
            _ => (ty, None),
        };
        let TyData::Packed(source) = session.types.data(element) else {
            return Ok(None);
        };
        if session.types.assignable(element, destination).is_err() {
            return Ok(None);
        }
        let count = row.unwrap_or(1);
        if source.bits() == 0 || source.bits().saturating_mul(count) > limit {
            return Ok(None);
        }
        length = length.saturating_add(count);
        layout.push((id, ty, row, source.bits(), source.signed));
    }
    if length != size {
        return Ok(None);
    }
    let element = procedural::dimensions_from_type(&target.element);
    let mut parts = Vec::with_capacity(items.len());
    for (id, ty, row, source, signed) in layout {
        let Some(count) = row else {
            let value =
                expression_binding::bind_value(id, native, tree, session, dims, Some(&element))?;
            parts.push(patterns::assignment_value(
                tree, session, &value, signed, None, &element, dims, false,
            )?);
            continue;
        };
        let value = expression_binding::array_value(id, native, tree, session, dims)?;
        let part = if source == width {
            Expr::Resize {
                expr: Box::new(value),
                width: (count * width) as usize,
                signed: false,
            }
        } else {
            let flat = substitute_expr_idents(value.clone(), &dims.array_parameter_values);
            if let Expr::Literal(text) =
                fold_const_integral_expr_preserving_mask(tree, session, flat, &dims.const_env)
                && let Some(literal) = typecheck::parse_integral_literal(&text)
                && source * count == literal.width as u128
            {
                resize_integral_row(literal, source as usize, width as usize, signed)
            } else {
                // Use the same element conversion as an open array for
                // a nonconstant row. Capture the source only once.
                let storage = numeric_storage(ty, tree, &session.types, dims)?;
                let stored = store_fixed_expression(value, &storage)?;
                let mut row = target.clone();
                row.fixed = storage.fixed;
                let converted = convert_numeric_elements(stored, &storage, &row);
                fixed_bits(converted, &row)?
            }
        };
        parts.push(if element.is_2state {
            Expr::Unary {
                op: UnaryOp::ToTwoState,
                expr: Box::new(part),
            }
        } else {
            part
        });
    }
    // The first declared index occupies the low bits.
    parts.reverse();
    Ok(Some(Expr::Concat(parts)))
}

/// A wider element extends its own sign and four-state mask. Extending
/// the entire row would shift the boundaries between adjacent elements.
fn resize_integral_row(
    row: typecheck::IntegralLiteral,
    source: usize,
    width: usize,
    signed: bool,
) -> Expr {
    let mut result = typecheck::IntegralLiteral {
        width: row.width / source * width,
        signed: false,
        value: Default::default(),
        mask: Default::default(),
    };
    for index in 0..row.width / source {
        for bit in 0..width {
            if bit >= source && !signed {
                break;
            }
            let from = (index * source + bit.min(source - 1)) as u64;
            let to = (index * width + bit) as u64;
            result.value.set_bit(to, row.value.bit(from));
            result.mask.set_bit(to, row.mask.bit(from));
        }
    }
    Expr::Literal(typecheck::format_integral_literal_binary(&result))
}

/// An array contributes each of its elements, including when its own
/// length differs from the destination's (10.10).
fn fixed_concatenation(
    id: ExprId,
    items: &[ExprId],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let native = tree.declarations();
    let size = target.fixed_size().expect("fixed array concatenation");
    let mut length = Some(0u128);
    for &item in items {
        let ty = expression_types::type_of(tree, session, item, native, dims)?;
        let count = match session.types.data(ty) {
            semantic_types::TyData::Array {
                kind: semantic_types::ArrayKind::Fixed(range),
                ..
            } => range.size(),
            semantic_types::TyData::Array { .. } => {
                length = None;
                break;
            }
            _ => 1,
        };
        length = length.map(|n| n.saturating_add(count));
    }
    if let Some(n) = length
        && n != u128::from(size)
    {
        return Err(AnalyzerError::IncompatibleAssignment {
            context: "fixed-size array".into(),
            actual: format!(
                "an unpacked array concatenation of {n} element{}",
                if n == 1 { "" } else { "s" }
            ),
            target: format!("an array of {size} elements"),
        });
    }
    // Check the element type of every part, and the length of
    // the whole result only after capturing dynamically sized parts.
    let mut sequence = target.clone();
    sequence.fixed = None;
    sequence.binding = Default::default();
    let value = assignment_value(id, tree, session, dims, &sequence)?;
    Ok(if length.is_none() {
        checked_fixed_value(value, &target.layout, size)
    } else {
        value
    })
}

/// Materialize a fixed array pattern in declaration order. The pattern
/// binder has already checked each element against its declared type.
pub(super) fn fixed_pattern_literal(target: &ContainerType, values: Vec<Expr>) -> Expr {
    let parts = values
        .into_iter()
        .map(|value| stored_element(target, value))
        .collect();
    call(ContainerOp::Literal, target.layout.clone(), parts)
}

/// The value received by the container `target` holds of a fixed-size
/// unpacked array class property (see `classes::Property::storage`): an
/// assignment pattern or an unpacked array concatenation of one value for
/// each element (IEEE 1800-2023 10.9.1, 10.10), or a fixed-size array
/// property of as many elements, whose elements it copies (7.6).
pub(super) fn fixed_assignment(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let native = tree.declarations();
    let size = target
        .fixed_size()
        .expect("the container of a fixed-size array");
    let mismatch = |actual: String| AnalyzerError::IncompatibleAssignment {
        context: "fixed-size array class property".into(),
        actual,
        target: format!("an array of {size} elements"),
    };
    if dynamic_array_new(root, native).is_some() {
        return Err(mismatch("new[]".into()));
    }
    let id = expression_binding::ungroup(root, native);
    match &native.expression(id).kind {
        ExprKind::Pattern {
            target: explicit,
            items,
        } if let Some(ty) = target.fixed_type()
            && (ty.unpacked_struct().is_some()
                || explicit.is_some()
                || items.iter().any(|item| item.key.is_some())) =>
        {
            if explicit.is_some() {
                // A typed dynamic pattern supplies a sequence of its
                // own length. Check it before storing it as a fixed row.
                if native_type(id, native, tree, session, dims)?
                    .is_some_and(|source| source.is_dynamic_sequence())
                {
                    return argument(id, tree, session, dims, target);
                }
                check_fixed_compatible(
                    id,
                    tree,
                    session,
                    dims,
                    target,
                    "fixed-size array class property",
                )?;
            }
            let shape = procedural::dimensions_from_type(&ty);
            return patterns::bind_pattern(
                id,
                native,
                tree,
                session,
                dims,
                Some(&shape),
                Some(target),
            );
        }
        ExprKind::Pattern {
            target: None,
            items,
        } if items.iter().all(|item| item.key.is_none()) => {
            if items.len() as u64 != size {
                return Err(mismatch(format!(
                    "an assignment pattern of {} elements",
                    items.len()
                )));
            }
        }
        ExprKind::Concatenation(items) if target.element_is_unpacked_struct(&session.types) => {
            return fixed_concatenation(id, items, tree, session, dims, target);
        }
        // An unpacked array concatenation of one value for each element
        // (10.10); one with an array among its items, of whatever kind,
        // stays unsupported, since such an item stands for its elements.
        ExprKind::Concatenation(items) => {
            for &item in items {
                let array = native_type(item, native, tree, session, dims)?.is_some()
                    || expression_types::type_of(tree, session, item, native, dims).is_ok_and(
                        |ty| matches!(session.types.data(ty), semantic_types::TyData::Array { .. }),
                    );
                if array {
                    return Err(unsupported(
                        "an array in a concatenation for a fixed-size array class property",
                    ));
                }
            }
            if items.len() as u64 != size {
                return Err(mismatch(format!(
                    "an unpacked array concatenation of {} elements",
                    items.len()
                )));
            }
        }
        ExprKind::Pattern { .. } => {
            return Err(unsupported(
                "keyed assignment pattern for a fixed-size array class property",
            ));
        }
        _ => match native_type(root, native, tree, session, dims)? {
            // The types decide (7.6): an array of as many elements of an
            // equivalent type. Containers do not change once made (an
            // update makes another), so the handle of the source's is a
            // copy of its elements.
            Some(source) if source.fixed.is_some() => {
                check_fixed_compatible(
                    root,
                    tree,
                    session,
                    dims,
                    target,
                    "fixed-size array class property",
                )?;
                if source.layout != target.layout {
                    return Err(unsupported(
                        "assignment between fixed-size array class properties of differently held elements",
                    ));
                }
                let value = expression_binding::array_value(root, native, tree, session, dims)?;
                let value = if target.contains_element_references() {
                    classes::object_call(ObjectOp::ContainerValue, vec![value])
                } else {
                    value
                };
                return Ok(inner_levels(value, target));
            }
            None => {
                check_fixed_compatible(
                    root,
                    tree,
                    session,
                    dims,
                    target,
                    "fixed-size array class property",
                )?;
                if target.stores_structs() && array_variable_name(root, tree).is_none() {
                    // Structure members and expressions such as casts can
                    // carry a fixed array as a flat value. Build the same
                    // rows as for a variable without repeating the source.
                    let value = expression_binding::array_value(root, native, tree, session, dims)?;
                    return store_fixed_expression(value, target);
                }
                return fixed_array_literal(root, tree, &session.types, dims, target);
            }
            Some(_) => {
                return Err(unsupported(
                    "assignment to a fixed-size array class property from other than a pattern or a fixed-size array",
                ));
            }
        },
    }
    assignment_value(root, tree, session, dims, target)
}

/// Keep the source handle after checking its length. The lowerer evaluates
/// the source just once, including when it is a function or queue method.
fn checked_fixed_value(value: Expr, layout: &ContainerLayout, size: u64) -> Expr {
    let count = u32::try_from(size).expect("validated fixed array length");
    call(
        ContainerOp::Fixed { count },
        layout.clone(),
        vec![value.clone(), value],
    )
}

/// Check the length of a captured source before a fixed-size assignment or
/// inout copy-in (7.6). On a mismatch, raise the heap's array size error
/// and run any caller-specific recovery, such as returning from the task.
pub(super) fn guard_fixed_size(
    source: Expr,
    layout: &ContainerLayout,
    size: u64,
    matched: Vec<Stmt>,
    mut mismatch: Vec<Stmt>,
) -> Stmt {
    let len = call(ContainerOp::Size, layout.clone(), vec![source.clone()]);
    mismatch.insert(0, Stmt::Eval(checked_fixed_value(source, layout, size)));
    Stmt::If {
        condition: Expr::Binary {
            left: Box::new(len),
            op: BinaryOp::Eq,
            right: Box::new(Expr::Literal(size.to_string())),
        },
        then_body: matched,
        else_body: mismatch,
    }
}

/// The container `target` holds of the elements of ordinary fixed-size
/// array `id`, a variable named by itself, from its left index to its right
/// one (IEEE 1800-2023 7.6), for an assignment or a comparison.
/// The variable that native expression `id` names: by its name, or by its
/// package's (`p::a`, IEEE 1800-2023 26.3).
pub(super) fn array_variable_name(id: ExprId, tree: &AnalysisContext<'_>) -> Option<String> {
    let native = tree.declarations();
    match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
        ExprKind::Member {
            expression: package,
            separator,
            name,
        } if separator == "::" => {
            let ExprKind::Name(package) = &native
                .expression(expression_binding::ungroup(*package, native))
                .kind
            else {
                return None;
            };
            Some(super::scope::qualified_name(
                tree,
                &instances::normalize_identifier(&package.spelling),
                &instances::normalize_identifier(&name.spelling),
            ))
        }
        _ => None,
    }
}

/// A fixed unpacked variable and the indices that select a row from it.
pub(super) fn fixed_receiver(
    mut id: ExprId,
    tree: &AnalysisContext<'_>,
) -> Option<(String, Vec<ExprId>)> {
    let native = tree.declarations();
    let mut indices = Vec::new();
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        let celox_sv_syntax::DimensionKind::Index(index) = dimension.kind else {
            return None;
        };
        indices.push(index);
        id = *expression;
    }
    indices.reverse();
    Some((array_variable_name(id, tree)?, indices))
}

/// Materialize the sequence of a one-dimensional fixed-size variable
/// from its left bound to its right bound (7.6).
pub(super) fn fixed_array_literal(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let other =
        || unsupported("fixed-size array class property with an array other than a variable");
    let name = array_variable_name(id, tree).ok_or_else(other)?;
    let shape = dims.get(&name).ok_or_else(other)?;
    if shape.container().is_some() {
        return Err(other());
    }
    fixed_variable_row(
        &name,
        &shape.unpacked,
        &mut Vec::new(),
        target,
        tree,
        table,
        dims,
    )
}

/// Pack a row of an ordinary unpacked variable in declaration order.
/// Its indices come from the source ranges, which may differ from the
/// receiving ranges in both origin and direction (7.6).
pub(super) fn fixed_variable_row(
    name: &str,
    ranges: &[UnpackedDimension],
    indices: &mut Vec<ConstExpr>,
    target: &ContainerType,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let shape = || unsupported("matching fixed-size unpacked array dimensions");
    let (range, rest) = ranges.split_first().ok_or_else(shape)?;
    let bound = |expr: &ConstExpr| {
        eval_ast_const_expr(&tree.functions, expr, &dims.const_env).ok_or_else(shape)
    };
    let (left, right) = (bound(&range.left)?, bound(&range.right)?);
    if left.abs_diff(right) >= MAX_FIXED_PROPERTY_ELEMENTS {
        return Err(unsupported(
            "fixed-size array exceeds the container element limit",
        ));
    }
    let count = target.fixed_size().ok_or_else(shape)?;
    if left.abs_diff(right).checked_add(1) != Some(u128::from(count)) {
        return Err(shape());
    }
    let mut values = Vec::new();
    for at in 0..i128::from(count) {
        let index = if left <= right { left + at } else { left - at };
        indices.push(parameters::const_expr_from_i128(index));
        let value = if let Some(inner) = target.element.container() {
            fixed_variable_row(name, rest, indices, inner, tree, table, dims)?
        } else {
            if !rest.is_empty() {
                return Err(shape());
            }
            let lvalue =
                selects::lvalue_from_indices(tree, name.to_owned(), indices.clone(), dims)?;
            let value = statements::expr_from_lvalue(tree, table, &lvalue, dims);
            stored_element(target, value)
        };
        indices.pop();
        values.push(value);
    }
    Ok(call(ContainerOp::Literal, target.layout.clone(), values))
}

/// The container of `target`'s elements that a new object holds for a
/// fixed-size array class property without an initializer: each element
/// the default of its type (IEEE 1800-2023 7.4, 8.7).
pub(super) fn fixed_default(target: &ContainerType) -> Expr {
    let size = target
        .fixed_size()
        .expect("the container of a fixed-size array");
    inner_levels(
        call(
            ContainerOp::New,
            target.layout.clone(),
            vec![Expr::Literal(size.to_string()), Expr::Literal("0".into())],
        ),
        target,
    )
}

/// Whether item `id` of an unpacked array concatenation received by
/// `target` is an array whose elements it contributes (10.10): one that
/// may be assigned to `target` itself.
fn array_item(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> bool {
    let Ok(source) = expression_types::type_of(tree, session, id, native, dims) else {
        return false;
    };
    let Some(target) = semantic_types::of_type(
        &mut session.types,
        &tree.functions,
        &of(target.clone()),
        &dims.const_env,
    ) else {
        return false;
    };
    session.types.assignable_array(source, target).is_ok()
}

/// Container `value`, of a type that may be assigned to `target` (7.6),
/// converted to `target`: every path that makes a container value of
/// `target` from another container's goes through this or, when its
/// operation already makes the outer container of `target`, through
/// [`inner_levels`].
pub(super) fn convert(value: Expr, target: &ContainerType) -> Expr {
    inner_levels(
        call(ContainerOp::Convert, target.layout.clone(), vec![value]),
        target,
    )
}

/// Container `value`, converted to `target` at its outer level, converted
/// at each inner level too: a container whose elements are equivalent to
/// the target's (7.6) differs from them at most in the bounds of queues,
/// and each element assigned to a bounded queue is kept to its bound
/// (IEEE 1800-2023 7.10.5), the default of an associative array included.
fn inner_levels(mut value: Expr, target: &ContainerType) -> Expr {
    let mut depth = 0;
    let mut level = target;
    while let Some(inner) = level.element.container().map(|c| &**c) {
        depth += 1;
        if matches!(inner.layout.kind, ContainerKind::Queue { capacity } if capacity != 0) {
            value = call(
                ContainerOp::Bound { depth },
                inner.layout.clone(),
                vec![value],
            );
        }
        level = inner;
    }
    value
}
/// An output or inout container formal is copied back to its actual, and an
/// inout one is copied in from it, as the handle of its value: the actual is
/// a container whose assignment from the formal, and for an inout to it,
/// keeps every element (IEEE 1800-2023 13.5.1, 7.6, 7.10).
pub(super) fn check_written_actual(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    formal: &ContainerType,
    inout: bool,
) -> Converted<()> {
    let native = tree.declarations();
    if formal.fixed.is_some() {
        check_fixed_compatible(id, tree, session, dims, formal, "fixed-size array argument")?;
    } else {
        check_compatible(id, native, tree, session, dims, formal, false)?;
    }
    let actual = native_type(id, native, tree, session, dims)?
        .ok_or_else(|| unsupported("output or inout container argument that is not a variable"))?;
    let bound = |kind| match kind {
        ContainerKind::Queue { capacity } => capacity,
        _ => 0,
    };
    // The formal is copied out as it is, without the conversion an
    // assignment makes (see `convert`): its inner queues must have the
    // actual's bounds.
    let (mut actual, mut formal) = (&*actual, formal);
    let mut outer = true;
    loop {
        let (a, f) = (bound(actual.layout.kind), bound(formal.layout.kind));
        if if outer {
            a != 0 && a != f || inout && f != 0 && f != a
        } else {
            a != f
        } {
            return Err(unsupported(
                "output or inout container argument of another queue bound",
            ));
        }
        match (
            actual.element.container().map(|c| &**c),
            formal.element.container().map(|c| &**c),
        ) {
            (Some(a), Some(f)) => (actual, formal) = (a, f),
            _ => return Ok(()),
        }
        outer = false;
    }
}

/// The value of assignment pattern `id` when it is `'{default: value}`.
fn default_only_pattern(id: ExprId, native: &celox_sv_syntax::Declarations) -> Option<ExprId> {
    let ExprKind::Pattern {
        target: None,
        items,
    } = &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    else {
        return None;
    };
    let [item] = items.as_slice() else {
        return None;
    };
    let key = item.key?;
    matches!(
        &native.expression(expression_binding::ungroup(key, native)).kind,
        ExprKind::Literal(text) if text == "default"
    )
    .then_some(item.value)
}

fn check_compatible(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
    allow_fixed_source: bool,
) -> Converted<()> {
    // The type system decides, from the value's own type whatever the kind
    // of expression it is: a container is assigned a dynamic array, queue or
    // associative array whose elements are equivalent to its elements, and
    // an associative array only one with an equivalent index type (IEEE
    // 1800-2023 7.6, 7.9.9).
    let incompatible = || unsupported("container assignment requires a compatible container");
    let source = match expression_types::type_of(tree, session, id, native, dims) {
        Ok(source) => source,
        Err(_) => {
            // A locator returning wildcard indices has no possible result
            // type. Report the invalid method before diagnosing assignment.
            locators::result_type(id, native, tree, session, dims)?;
            return Err(incompatible());
        }
    };
    // Copying elements can also read a fixed array held in a container.
    // Copy-back and comparisons have their own fixed-size checks.
    match session.types.data(source) {
        semantic_types::TyData::Array {
            kind: semantic_types::ArrayKind::Fixed(_),
            ..
        } => {
            if !allow_fixed_source
                || !native_type(id, native, tree, session, dims)?.is_some_and(|s| s.fixed.is_some())
            {
                return Err(incompatible());
            }
        }
        semantic_types::TyData::Array { .. } => {}
        _ => return Err(incompatible()),
    }
    let target = semantic_types::of_type(
        &mut session.types,
        &tree.functions,
        &of(target.clone()),
        &dims.const_env,
    )
    .ok_or_else(|| unsupported("type of a container"))?;
    assignments::check_types(tree, session, dims, source, target, &|| {
        "container assignment".into()
    })
}

/// Check the static assignment compatibility of the source with a stored
/// fixed-size target (IEEE 1800-2023 6.22.2, 7.6). For a dynamic source,
/// its length is checked when the assignment executes.
pub(super) fn check_fixed_compatible(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
    context: &str,
) -> Converted<()> {
    let native = tree.declarations();
    let source = expression_types::type_of(tree, session, id, native, dims)
        .map_err(|_| unsupported(format!("{context} from a value of unknown type")))?;
    let ty = target.fixed_type().expect("a fixed-size array");
    let target = semantic_types::of_type(&mut session.types, &tree.functions, &ty, &dims.const_env)
        .ok_or_else(|| unsupported("type of a stored fixed-size array"))?;
    assignments::check_types(tree, session, dims, source, target, &|| context.into())
}

pub(super) fn element_value(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let native = tree.declarations();
    // An element that is itself a container takes a container value, as an
    // assignment to a container variable does.
    if let Some(inner) = target.element.container().map(|c| &**c) {
        // A fixed-size array element takes an array of as many elements,
        // as a fixed-size array class property does (7.6).
        if inner.fixed.is_some() {
            return fixed_assignment(id, tree, session, dims, inner);
        }
        return assignment(id, tree, session, dims, inner);
    }
    if native_type(id, native, tree, session, dims)?.is_some() {
        return Err(unsupported("container used as an element"));
    }
    if let Some(class) = target.element_class(&session.types).as_deref() {
        if let Some(call) =
            expression_binding::object_constructor(tree, session, id, native, dims, class)?
        {
            return Ok(call);
        }
        expression_binding::check_handle_assignment(
            tree,
            session,
            id,
            native,
            dims,
            class,
            || "container element assignment".into(),
        )?;
    }
    if target.element_is_unpacked_struct(&session.types) {
        let structure = unpacked_structs::type_id(&target.element, tree, session, dims)?;
        unpacked_structs::check_value(structure, id, native, tree, session, dims)?;
    }
    expression_binding::check_chandle_assignment(
        target.element.is_chandle() && target.element.unpacked_ranges.is_empty(),
        id,
        tree,
        native,
        dims,
        session,
    )?;
    let shape = procedural::dimensions_from_type(&target.element);
    let value = expression_binding::bind_value(id, native, tree, session, dims, Some(&shape))?;
    let value = if target.layout.handle == Some(HandleProperty::String) {
        expression_binding::string_operand(value, dims)
    } else {
        value
    };
    // A wide integral element is boxed as bits. Apply real-to-integral
    // assignment rounding (6.12.1) before the box can take the raw bits.
    let value = if let Some(record) = &target.record
        && !target.element_is_unpacked_struct(&session.types)
        && expression_types::type_of(tree, session, id, native, dims).is_ok_and(|ty| {
            matches!(
                session.types.data(ty),
                semantic_types::TyData::Real | semantic_types::TyData::Shortreal
            )
        }) {
        Expr::Resize {
            expr: Box::new(value),
            width: record.width(),
            signed: record.fields[0].signed,
        }
    } else {
        value
    };
    Ok(stored_element(target, value))
}

pub(super) fn scalar_call(function: SystemFunction, value: Expr) -> Expr {
    Expr::Call {
        callee: Callee::System(function),
        args: vec![Some(value)],
        arg_order: Vec::new(),
    }
}

/// Convert an element value to the representation used by the heap.
pub(super) fn stored_element(target: &ContainerType, value: Expr) -> Expr {
    if let Some(record) = &target.record {
        classes::object_call(ObjectOp::Box(record.clone()), vec![value])
    } else {
        target.layout.encode_element(value, scalar_call)
    }
}
/// A slice or a selection of an effectful queue binds the size to
/// its already evaluated receiver (7.10). A saved assignment index
/// can instead read its stable queue independently.
fn last_index(target: &ContainerType, receiver: Option<Expr>) -> Converted<Expr> {
    let receiver = receiver.filter(|expr| !inlining::effectful(expr));
    Ok(Expr::Binary {
        left: Box::new(call(
            ContainerOp::Size,
            target.layout.clone(),
            receiver.into_iter().collect(),
        )),
        op: BinaryOp::Sub,
        right: Box::new(Expr::Literal("1".into())),
    })
}

fn index_value(
    id: ExprId,
    base: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let index = index_value_in(id, Some(base), tree, session, dims, target)?;
    fixed_position(target, index)
}

/// Check that native expression `id`, which a write of an element or a
/// method that changes the array names, may write the fixed-size array
/// property it is or selects into: every write of the elements of one is a
/// write of the property (IEEE 1800-2023 8.19), as a write of it whole is.
/// A container member of a structure element of a container, `q[i].m`, is
/// written in place by such a write, but equal elements may share the
/// record that holds it (see `unpacked_structs::record`): the write stays
/// unsupported rather than change the other elements too.
pub(super) fn check_written_storage(
    mut id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let native = tree.declarations();
    loop {
        id = expression_binding::ungroup(id, native);
        if matches!(native.expression(id).kind, ExprKind::Member { .. })
            && element_member(id, native, tree, session, dims)?
                .is_some_and(|(member, _)| member.container().is_some())
        {
            return Err(unsupported(
                "update of a container member of a structure element of a container",
            ));
        }
        if let Some((property, _)) =
            expression_binding::object_property(tree, session, id, native, dims)?
            && property.storage.is_some()
        {
            return expression_binding::check_writable(&property, dims, &session.types);
        }
        id = match &native.expression(id).kind {
            ExprKind::Select { expression, .. } => *expression,
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "." => *expression,
            _ => return Ok(()),
        };
    }
}

/// The position in container `target` of the element at index `index`:
/// for a fixed-size array the container holds, its distance from the left
/// bound of the range (IEEE 1800-2023 7.4.6).
pub(super) fn fixed_position(target: &ContainerType, index: Expr) -> Converted<Expr> {
    let Some((left, right)) = target.fixed else {
        return Ok(index);
    };
    Ok(call(
        ContainerOp::Position { left, right },
        target.layout.clone(),
        vec![index],
    ))
}

/// Convert the base of a fixed slice to declaration order. A base up to
/// width - 1 elements outside the declaration still selects valid elements.
/// Extend the index check on that side, then undo the shift. A base farther
/// away, or X/Z, maps to -1 before the shift and cannot select any element.
fn slice_position(
    layout: &ContainerLayout,
    (left, right): (i128, i128),
    index: Expr,
    span: i64,
) -> Converted<Expr> {
    let distance = i128::from(span.unsigned_abs() - 1);
    let delta = if left > right { -distance } else { distance };
    let overflow = || unsupported("fixed array slice base range");
    let (left, right) = if span > 0 {
        (left.checked_sub(delta).ok_or_else(overflow)?, right)
    } else {
        (left, right.checked_add(delta).ok_or_else(overflow)?)
    };
    let position = call(
        ContainerOp::Position { left, right },
        layout.clone(),
        vec![index],
    );
    if span < 0 || distance == 0 {
        return Ok(position);
    }
    Ok(Expr::Binary {
        left: Box::new(position),
        op: BinaryOp::Sub,
        right: Box::new(Expr::Literal(format!("64'sd{distance}"))),
    })
}

/// Bind the queue's special constant in the current select expression
/// (6.20.7, 7.10). Let ordinary expression binding handle the surrounding
/// operators and their types. Nested selects supply their own indices.
pub(super) fn queue_index_context(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
    dims: &PackedDimensions,
    last: impl FnOnce() -> Converted<Expr>,
) -> Converted<Option<PackedDimensions>> {
    let mut pending = vec![root];
    let mut positions = Vec::new();
    while let Some(id) = pending.pop() {
        match &native.expression(id).kind {
            ExprKind::Name(name) if name.spelling == "$" => positions.push(id),
            ExprKind::Select { expression, .. } | ExprKind::StreamSelect { expression, .. } => {
                pending.push(*expression);
            }
            ExprKind::Set(items) => {
                expression_binding::push_inside_operands(items, native, dims, &mut pending);
            }
            _ => pending.extend(parameters::skipped::children(id, native)),
        }
    }
    if positions.is_empty() {
        return Ok(None);
    }
    let last = last()?;
    let mut context = dims.clone();
    let values = Arc::make_mut(&mut context.effect_values);
    for id in positions {
        values.insert(id, last.clone());
    }
    Ok(Some(context))
}

fn index_value_in(
    id: ExprId,
    base: Option<ExprId>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    let native = tree.declarations();
    expression_binding::check_chandle_array_operand(id, native, tree, session, dims)?;
    // An interface identity is only a key for a compatible virtual
    // interface index. It cannot supply an offset into a sequence.
    if let Some(view) = target.interface_key(&session.types) {
        virtual_interfaces::check_assignment(tree, session, id, native, dims, &view)?;
    } else {
        virtual_interfaces::check_operator(tree, session, id, native, dims, "index")?;
    }
    // A class index takes handles of its class or a derived one.
    if let Some(class) = target.key_class(&session.types).filter(|_| {
        matches!(
            target.layout.kind,
            ContainerKind::Associative { object: true, .. }
        )
    }) {
        expression_binding::check_handle_assignment(
            tree,
            session,
            id,
            native,
            dims,
            &class,
            || "associative array index".into(),
        )?;
    }
    // Only an associative array indexed by chandles takes a chandle index.
    let chandle = target.key.as_ref().is_some_and(|key| key.is_chandle());
    expression_binding::check_chandle_assignment(chandle, id, tree, native, dims, session)?;
    // An integral key, declared or wildcard, takes only an integral
    // index: nonintegral values are illegal (7.8.1). A string literal is
    // not a string value here; it casts to a bit vector (7.8.1).
    let integral_key = matches!(
        target.layout.kind,
        ContainerKind::Associative {
            string: false,
            object: false,
            ..
        }
    ) && !chandle;
    if integral_key
        && (expression_binding::native_string(tree, session, id, native, dims)
            || matches!(&native.expression(expression_binding::ungroup(id, native)).kind,
            ExprKind::Name(name) if dims
                .get(&instances::normalize_identifier(&name.spelling))
                .is_some_and(|ty| {
                    // A process handle is an integral identity, not
                    // an object key (7.8.5).
                    ty.class_in(&session.types)
                        .is_some_and(|class| &*class != processes::CLASS)
                        || ty.container().is_some()
                })))
    {
        return Err(unsupported("nonintegral associative array index"));
    }
    if matches!(
        target.layout.kind,
        ContainerKind::Associative { string: true, .. }
    ) && !expression_binding::native_string(tree, session, id, native, dims)
        && !matches!(&native.expression(expression_binding::ungroup(id, native)).kind, ExprKind::Literal(text) if text.starts_with('"'))
    {
        return Err(unsupported(
            "string associative index requires a string value",
        ));
    }
    let value = match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        _ if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
            let index = queue_index_context(id, native, dims, || {
                let receiver = base
                    .map(|id| expression_binding::array_value(id, native, tree, session, dims))
                    .transpose()?;
                last_index(target, receiver)
            })?;
            expression_binding::value(id, native, tree, session, index.as_ref().unwrap_or(dims))?
        }
        ExprKind::Binary {
            left,
            operator,
            right,
        } if !chandle && (operator == "+" || operator == "-") => Expr::Binary {
            left: Box::new(index_value_in(*left, base, tree, session, dims, target)?),
            op: if operator == "+" {
                BinaryOp::Add
            } else {
                BinaryOp::Sub
            },
            right: Box::new(index_value_in(*right, base, tree, session, dims, target)?),
        },
        _ if chandle => {
            expression_binding::bind_chandle_value(id, native, tree, session, dims, None)?
        }
        _ => expression_binding::value(id, native, tree, session, dims)?,
    };
    if integral_key && expression_binding::real_value(&value, dims) {
        return Err(unsupported("nonintegral associative array index"));
    }
    Ok(
        if matches!(
            target.layout.kind,
            ContainerKind::Associative { string: true, .. }
        ) {
            expression_binding::string_operand(value, dims)
        } else {
            value
        },
    )
}

/// Describe the element at the bottom of a container comparison. Interned
/// handles suffice only if their identity implies exactly the requested
/// equality. A NaN is unequal to itself and signed zeroes compare equal.
pub(super) fn element_records(target: &ContainerType, op: ContainerOp) -> Converted<Option<Expr>> {
    use celox_heap::containers::{ComparisonField, ComparisonKind, four_state_records};

    let mut level = target;
    let mut depth = 0;
    while let Some(inner) = level.element.container() {
        level = inner;
        depth += 1;
    }
    let Some(record) = &level.record else {
        return Ok(None);
    };
    let logical = matches!(op, ContainerOp::Equal | ContainerOp::Conditional)
        && record.fields.iter().any(|field| field.four_state);
    let Some(aggregate) = level.element.unpacked_struct() else {
        // A wide integral value occupies one field at byte zero.
        return Ok(logical.then(|| {
            let arg = four_state_records(record.fields[0].width, depth);
            Expr::Literal(format!("64'd{arg}"))
        }));
    };
    let leaves = aggregate.stored_members()?;
    if leaves.iter().any(|leaf| leaf.r#type.container().is_some()) {
        // The flat field descriptor cannot describe a nested dynamic
        // member. Preserve the existing merge for those records.
        if op == ContainerOp::Conditional {
            return Ok(None);
        }
        return Err(unsupported(
            "comparison of dynamic containers of unpacked structures with dynamic container members",
        ));
    }
    if !logical && !aggregate.has_real_members() {
        return Ok(None);
    }
    if leaves.len() != record.fields.len() {
        return Err(unsupported("record comparison field layout"));
    }
    let layout = ComparisonField::encode(leaves.iter().zip(&record.fields).map(|(leaf, field)| {
        let kind = match leaf.r#type.kind() {
            TypeKind::Real => ComparisonKind::Real,
            TypeKind::Shortreal => ComparisonKind::Shortreal,
            _ if field.four_state => ComparisonKind::Logic,
            _ => ComparisonKind::Bits,
        };
        ComparisonField {
            offset: field.offset,
            width: field.width,
            kind,
        }
    }));
    let handle = expression_binding::string_call(
        system_functions::StringOp::FromBits,
        vec![Expr::Literal(format!("\"{layout}\""))],
    );
    Ok(Some(Expr::Concat(vec![
        Expr::Literal(format!("32'd{}", ComparisonField::header(depth))),
        handle,
    ])))
}

/// Read fixed storage in declaration order without evaluating the source
/// once per element. The result can carry its own bounds, as for a slice
/// or a conditional passed to an open array.
pub(super) fn fixed_bits(source: Expr, target: &ContainerType) -> Converted<Expr> {
    let array = target.record_array();
    if !matches!(
        array.checked_width(),
        Some(1..=constant_folding::MAX_CONSTANT_VALUE_BITS)
    ) {
        return Err(unsupported("fixed array storage width"));
    }
    let bits = array.read(&source.clone().into()).into();
    Ok(call(
        ContainerOp::Fixed {
            count: array.count as u32,
        },
        target.layout.clone(),
        vec![source, bits],
    ))
}

/// A fixed property lives in heap storage, but a slice has the same
/// layout as a slice of a fixed variable (7.4.5). Bind every index in
/// that layout and evaluate the receiver once, even across several rows.
fn fixed_slice(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    use expression_binding::value_selects;
    // A dynamic, queue or associative index loads a separate row.
    // Only the contiguous fixed dimensions belong to its bit layout.
    let mut base = id;
    let mut fixed = None;
    while let ExprKind::Select { expression, .. } = native.expression(base).kind {
        let parent = expression_binding::ungroup(expression, native);
        let Some(target) =
            native_type(parent, native, tree, session, dims)?.filter(|ty| ty.fixed.is_some())
        else {
            break;
        };
        fixed = Some(target);
        base = parent;
    }
    let target = fixed.ok_or_else(|| unsupported("fixed array slice receiver"))?;
    let ty = target
        .fixed_type()
        .ok_or_else(|| unsupported("slice of a nested container"))?;
    let source = expression_binding::array_value(base, native, tree, session, dims)?;
    let value = fixed_bits(source, &target)?;
    let steps = value_selects::steps(id, base, native)
        .ok_or_else(|| unsupported("fixed array slice selection"))?;
    value_selects::read(value, &ty, &steps, native, tree, session, dims)
}

pub(super) fn value(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    statement: bool,
) -> Converted<Option<Expr>> {
    if let Some(query) = query(id, native, tree, session, dims, |_| true)? {
        return Ok(Some(query));
    }
    match &native.expression(id).kind {
        ExprKind::Binary {
            left,
            operator,
            right,
        } if native_type(*left, native, tree, session, dims)?.is_some()
            || native_type(*right, native, tree, session, dims)?.is_some() =>
        {
            // A fixed-size array property may be either operand.
            let (left, right) = match native_type(*left, native, tree, session, dims)? {
                None if native_type(*right, native, tree, session, dims)?
                    .is_some_and(|right| right.fixed.is_some()) =>
                {
                    (right, left)
                }
                _ => (left, right),
            };
            let Some(target) = native_type(*left, native, tree, session, dims)? else {
                return Err(unsupported("container comparison requires two containers"));
            };
            // A fixed-size array property compares with an array of its
            // type, which the types decide (IEEE 1800-2023 7.6, 11.4.5): one
            // held as it is, or an ordinary array of its elements.
            let mut other = None;
            let source = if target.fixed.is_some() {
                check_fixed_compatible(
                    *right,
                    tree,
                    session,
                    dims,
                    &target,
                    "comparison of a fixed-size array class property",
                )?;
                match native_type(*right, native, tree, session, dims)? {
                    Some(source) if source.fixed.is_some() && source.layout == target.layout => {
                        source
                    }
                    Some(_) => {
                        return Err(unsupported(
                            "comparison of a fixed-size array class property with other than one of as many elements",
                        ));
                    }
                    None => {
                        other = Some(fixed_array_literal(
                            *right,
                            tree,
                            &session.types,
                            dims,
                            &target,
                        )?);
                        target.clone()
                    }
                }
            } else {
                check_compatible(*right, native, tree, session, dims, &target, false)?;
                native_type(*right, native, tree, session, dims)?.expect("checked compatibility")
            };
            if std::mem::discriminant(&source.layout.kind)
                != std::mem::discriminant(&target.layout.kind)
            {
                return Err(unsupported(
                    "container comparison requires equivalent array kinds",
                ));
            }

            let op = match operator.as_str() {
                "==" | "!=" => ContainerOp::Equal,
                "===" | "!==" => ContainerOp::CaseEqual,
                _ => return Err(unsupported("integral operator on a dynamic container")),
            };
            // Inner containers compare by their elements (IEEE 1800-2023
            // 7.6, 11.4.5), which the heap compares through their handles.
            let records = element_records(&target, op)?;
            let right = match other {
                Some(other) => other,
                None => expression_binding::array_value(*right, native, tree, session, dims)?,
            };
            let mut args = vec![
                expression_binding::array_value(*left, native, tree, session, dims)?,
                right,
            ];
            if let Some(records) = records {
                args.push(records);
            }
            let value = call(op, target.layout.clone(), args);
            Ok(Some(if matches!(operator.as_str(), "!=" | "!==") {
                Expr::Unary {
                    op: UnaryOp::LogicNot,
                    expr: Box::new(value),
                }
            } else {
                value
            }))
        }
        ExprKind::Select {
            expression,
            dimension,
        } => {
            let Some(target) = native_type(*expression, native, tree, session, dims)? else {
                return Ok(None);
            };
            if target.fixed.is_some()
                && !target.stores_structs()
                && matches!(
                    dimension.kind,
                    DimensionKind::Range { .. } | DimensionKind::Indexed { .. }
                )
            {
                return fixed_slice(id, native, tree, session, dims).map(Some);
            }
            let queue = matches!(target.layout.kind, ContainerKind::Queue { .. });
            let dynamic = target.layout.kind == ContainerKind::Dynamic;
            let slice = match dimension.kind {
                DimensionKind::Range { .. } | DimensionKind::Indexed { .. } => queue || dynamic,
                DimensionKind::Queue(Some(_)) => queue,
                _ => false,
            };
            if slice {
                let mut constant = |id| {
                    constant_binding::bind(id, tree, session, dims).map(|v| {
                        v.and_then(|v| eval_ast_const_expr(&tree.functions, &v, &dims.const_env))
                    })
                };
                // Only a queue range takes two run-time bounds. A dynamic
                // array range has constant size and keeps invalid slots.
                let (mut op, left, right) = match dimension.kind {
                    DimensionKind::Range { left, right } if dynamic => {
                        let (Some(l), Some(r)) = (constant(left)?, constant(right)?) else {
                            return Err(unsupported("dynamic array slice bounds must be constant"));
                        };
                        let width = u32::try_from(l.abs_diff(r))
                            .ok()
                            .and_then(|w| w.checked_add(1))
                            .ok_or_else(|| unsupported("dynamic array slice width"))?;
                        let reverse = l > r;
                        let span = if reverse {
                            -i64::from(width)
                        } else {
                            i64::from(width)
                        };
                        (
                            ContainerOp::IndexedSlice { span, reverse },
                            Some(left),
                            None,
                        )
                    }
                    DimensionKind::Range { left, right } => {
                        (ContainerOp::Slice, Some(left), Some(right))
                    }
                    // The parser represents q[$:hi] as a bounded queue dimension.
                    DimensionKind::Queue(Some(right)) => (ContainerOp::Slice, None, Some(right)),
                    DimensionKind::Indexed {
                        base,
                        ref operator,
                        width,
                    } => {
                        let n = constant(width)?.filter(|&w| w > 0).ok_or_else(|| {
                            if queue {
                                unsupported("indexed queue slice width must be a positive constant")
                            } else {
                                unsupported(
                                    "indexed dynamic array slice width must be a positive constant",
                                )
                            }
                        })?;
                        let n = u32::try_from(n).map_err(|_| {
                            unsupported(if queue {
                                "indexed queue slice width exceeds 32 bits"
                            } else {
                                "indexed dynamic array slice width exceeds 32 bits"
                            })
                        })?;
                        let span = if operator == "+:" {
                            i64::from(n)
                        } else {
                            -i64::from(n)
                        };
                        (
                            ContainerOp::IndexedSlice {
                                span,
                                reverse: false,
                            },
                            Some(base),
                            None,
                        )
                    }
                    _ => unreachable!(),
                };
                let receiver =
                    expression_binding::array_value(*expression, native, tree, session, dims)?;
                let mut args = vec![receiver];
                if left.is_none() {
                    args.push(last_index(&target, None)?);
                }
                for id in [left, right].into_iter().flatten() {
                    let bound = index_value_in(id, None, tree, session, dims, &target)?;
                    if expression_binding::real_value(&bound, dims)
                        || expression_binding::native_string(tree, session, id, native, dims)
                        || expression_types::type_of(tree, session, id, native, dims).is_ok_and(
                            |ty| {
                                !matches!(session.types.data(ty), semantic_types::TyData::Packed(_))
                            },
                        )
                    {
                        return Err(unsupported(if queue {
                            "queue slice bounds require integral expressions"
                        } else {
                            "dynamic array slice bounds require integral expressions"
                        }));
                    }
                    // A stored record slice retains the handles of its elements.
                    // Its base is an SV index, while the heap works in positions
                    // from the declaration's left bound (7.4.5, 7.6).
                    let bound = if let Some(bounds) = target.fixed
                        && let ContainerOp::IndexedSlice { span, reverse } = &mut op
                    {
                        if bounds.0 > bounds.1 {
                            *span = -*span;
                            *reverse =
                                *span < 0 && matches!(dimension.kind, DimensionKind::Range { .. });
                        }
                        slice_position(&target.layout, bounds, bound, *span)?
                    } else {
                        bound
                    };
                    args.push(bound);
                }
                let mut layout = target.layout.clone();
                if queue {
                    layout.kind = ContainerKind::Queue { capacity: 0 };
                }
                return Ok(Some(call(op, layout, args)));
            }
            let index = match dimension.kind {
                DimensionKind::Index(index) => Some(index),
                DimensionKind::Queue(None)
                    if matches!(target.layout.kind, ContainerKind::Queue { .. }) =>
                {
                    None
                }
                _ => return Err(unsupported("dynamic container slice")),
            };
            let get = call(
                ContainerOp::Get,
                target.layout.clone(),
                vec![
                    expression_binding::array_value(*expression, native, tree, session, dims)?,
                    match index {
                        Some(index) => {
                            index_value(index, *expression, tree, session, dims, &target)?
                        }
                        None => last_index(
                            &target,
                            Some(expression_binding::array_value(
                                *expression,
                                native,
                                tree,
                                session,
                                dims,
                            )?),
                        )?,
                    },
                ],
            );
            Ok(Some(element_read(&target, &session.types, get)))
        }
        ExprKind::Call { .. } | ExprKind::Member { .. } => {
            // No-argument built-in methods also permit the bare member form,
            // e.g. q.size, q.pop_front and map.delete (clauses 7.9 and 7.10).
            let (expression, arguments) = match &native.expression(id).kind {
                ExprKind::Call {
                    expression,
                    arguments,
                } => (*expression, arguments.as_slice()),
                _ => (id, &[][..]),
            };
            let ExprKind::Member {
                expression: base,
                separator,
                name,
            } = &native.expression(expression).kind
            else {
                return Ok(None);
            };
            let Some(target) = native_type(*base, native, tree, session, dims)? else {
                return Ok(None);
            };
            if separator != "." {
                return Err(unsupported("container scoped call"));
            }
            // `rand_mode` of a random array property is no array method
            // (IEEE 1800-2023 18.8).
            if name.spelling == "rand_mode" {
                return Ok(None);
            }
            let (op, count) = match name.spelling.as_str() {
                // A fixed-size array property has the methods of its type,
                // the array methods of 7.12, whose locators and reductions
                // are bound elsewhere; the methods of dynamic arrays, queues
                // and associative arrays (7.5, 7.9, 7.10) are not its own.
                method
                    if target.fixed.is_some()
                        && !matches!(method, "reverse" | "sort" | "rsort" | "shuffle") =>
                {
                    return Err(AnalyzerError::Parse(format!(
                        "`{method}` is no method of a fixed-size array (IEEE 1800-2023 7.12)"
                    )));
                }
                "reverse" | "sort" | "rsort" | "shuffle"
                    if !matches!(target.layout.kind, ContainerKind::Associative { .. }) =>
                {
                    let op = match name.spelling.as_str() {
                        "reverse" => ContainerOp::Reverse,
                        "sort" => ContainerOp::Sort,
                        "shuffle" => ContainerOp::Shuffle,
                        _ => ContainerOp::Rsort,
                    };
                    if matches!(op, ContainerOp::Sort | ContainerOp::Rsort)
                        && target.element_is_unpacked_struct(&session.types)
                    {
                        return Err(unsupported(
                            "sorting unpacked structures requires a with expression",
                        ));
                    }
                    if matches!(op, ContainerOp::Sort | ContainerOp::Rsort)
                        && target.record.is_some()
                    {
                        return Err(unsupported("sorting elements wider than 64 bits"));
                    }
                    // Chandles have no relational operators (6.14, 7.12.2).
                    if matches!(op, ContainerOp::Sort | ContainerOp::Rsort)
                        && target.element.is_chandle()
                    {
                        return Err(AnalyzerError::IllegalChandleUse {
                            detail: "sorting chandles".into(),
                        });
                    }
                    if matches!(op, ContainerOp::Sort | ContainerOp::Rsort)
                        && target.layout.handle == Some(HandleProperty::Object)
                    {
                        return Err(unsupported(
                            "sorting class handles requires a with expression",
                        ));
                    }
                    (op, 0)
                }
                "size" | "num"
                    if name.spelling == "size"
                        || matches!(target.layout.kind, ContainerKind::Associative { .. }) =>
                {
                    (ContainerOp::Size, 0)
                }
                "delete" if arguments.is_empty() => (ContainerOp::Clear, 0),
                "delete" if target.layout.kind != ContainerKind::Dynamic => {
                    (ContainerOp::Delete, 1)
                }
                "insert" if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
                    (ContainerOp::Insert, 2)
                }
                "push_front" if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
                    (ContainerOp::PushFront, 1)
                }
                "push_back" if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
                    (ContainerOp::PushBack, 1)
                }
                "pop_front" if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
                    (ContainerOp::PopFront, 0)
                }
                "pop_back" if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
                    (ContainerOp::PopBack, 0)
                }
                "exists" if matches!(target.layout.kind, ContainerKind::Associative { .. }) => {
                    (ContainerOp::Exists, 1)
                }
                "first" if matches!(target.layout.kind, ContainerKind::Associative { .. }) => {
                    (ContainerOp::First, 1)
                }
                "last" if matches!(target.layout.kind, ContainerKind::Associative { .. }) => {
                    (ContainerOp::Last, 1)
                }
                "next" if matches!(target.layout.kind, ContainerKind::Associative { .. }) => {
                    (ContainerOp::Next, 1)
                }
                "prev" if matches!(target.layout.kind, ContainerKind::Associative { .. }) => {
                    (ContainerOp::Prev, 1)
                }
                _ => return Err(unsupported(format!("container method `{}`", name.spelling))),
            };
            if op.mutates()
                && !matches!(op, ContainerOp::PopFront | ContainerOp::PopBack)
                && !statement
            {
                return Err(unsupported("void container method used as a value"));
            }
            if op.mutates() {
                check_written_storage(*base, tree, session, dims)?;
            }
            if arguments.len() != count
                || arguments
                    .iter()
                    .any(|arg| arg.name.is_some() || arg.value.is_none())
            {
                return Err(unsupported(format!(
                    "arguments of container method `{}`",
                    name.spelling
                )));
            }
            if dims.type_query
                && matches!(op, ContainerOp::PopFront | ContainerOp::PopBack)
                && target.layout.handle.is_some()
                // A fixed-size record (including a wide integer) is
                // unboxed by element_read. Its expression has the full
                // bit-stream size even in an unevaluated query (20.6.2).
                && !target.record.as_ref().is_some_and(|record| {
                    record.fields.iter().all(|field| field.handle.is_none())
                })
            {
                return Err(unsupported("type queries on nonintegral queue pop results"));
            }
            let mut args = vec![expression_binding::array_value(
                *base, native, tree, session, dims,
            )?];
            for (index, arg) in arguments.iter().enumerate() {
                let id = arg.value.unwrap();
                if matches!(
                    op,
                    ContainerOp::First | ContainerOp::Last | ContainerOp::Next | ContainerOp::Prev
                ) {
                    let ExprKind::Name(name) = &native.expression(id).kind else {
                        return Err(unsupported(
                            "associative traversal requires an index variable",
                        ));
                    };
                    let shape = dims
                        .get(&instances::normalize_identifier(&name.spelling))
                        .ok_or_else(|| unsupported("associative traversal index variable"))?;
                    // A traversal writes a key into its argument (7.9.8).
                    // next and prev also use the argument as a search key.
                    if let Some(key) = target.interface_key(&session.types) {
                        let source = key.type_id(&mut session.types);
                        let destination =
                            expression_types::type_of(tree, session, id, native, dims)?;
                        assignments::check_types(
                            tree,
                            session,
                            dims,
                            source,
                            destination,
                            &|| "associative traversal index".into(),
                        )?;
                        if matches!(op, ContainerOp::Next | ContainerOp::Prev) {
                            virtual_interfaces::check_assignment(
                                tree, session, id, native, dims, &key,
                            )?;
                        }
                    } else {
                        virtual_interfaces::check_operator(
                            tree,
                            session,
                            id,
                            native,
                            dims,
                            "associative traversal",
                        )?;
                    }
                    // The index variable of a class index is passed by
                    // reference, so it has the index's class (IEEE 1800-2023
                    // 7.9.4).
                    let key_class = target.key_class(&session.types);
                    // So is the variable of a chandle index, which is no
                    // integral variable (6.14).
                    if shape.chandle != target.key.as_ref().is_some_and(|key| key.is_chandle()) {
                        return Err(AnalyzerError::IllegalChandleUse {
                            detail: "an associative traversal index of another type than the index"
                                .into(),
                        });
                    }
                    if let ContainerKind::Associative { string, object, .. } = target.layout.kind
                        && (shape.string != string
                            || holds_container(shape, tree, session, dims)
                            || !shape.unpacked.is_empty()
                            || object
                                && expression_binding::objects::shape_class(
                                    shape, tree, session, dims,
                                )
                                .as_deref()
                                    != key_class.as_deref())
                    {
                        return Err(unsupported(
                            "incompatible associative traversal index variable",
                        ));
                    }
                    args.push(if shape.chandle {
                        expression_binding::bind_chandle_value(
                            id, native, tree, session, dims, None,
                        )?
                    } else {
                        expression_binding::value(id, native, tree, session, dims)?
                    });
                } else if matches!(op, ContainerOp::PushFront | ContainerOp::PushBack)
                    || op == ContainerOp::Insert && index == 1
                {
                    args.push(element_value(id, tree, session, dims, &target)?);
                } else {
                    args.push(index_value(id, *base, tree, session, dims, &target)?);
                }
            }
            let value = call(op, target.layout.clone(), args);
            Ok(Some(
                if matches!(op, ContainerOp::PopFront | ContainerOp::PopBack) {
                    element_read(&target, &session.types, value)
                } else {
                    value
                },
            ))
        }
        _ => Ok(None),
    }
}

/// Describe the physical storage of a record array using the declared
/// member types for widths and the boxed record layout for field reads.
fn record_array_size(
    array: &ContainerType,
    table: &semantic_types::TyTable,
) -> Option<system_functions::BitStreamSize> {
    use system_functions::BitStreamSize as Size;
    fn element(
        array: &ContainerType,
        id: semantic_types::TyId,
        table: &semantic_types::TyTable,
    ) -> Option<Size> {
        if let Some(width) = table.bit_stream(id)? {
            return Some(Size::Fixed(width as u32));
        }
        match table.data(id) {
            semantic_types::TyData::String => Some(Size::String),
            semantic_types::TyData::Array { .. } => {
                let inner = array
                    .element
                    .container()
                    .map(AsRef::as_ref)
                    .or_else(|| table.container(id).map(AsRef::as_ref))?;
                record_array_size(inner, table)
            }
            semantic_types::TyData::UnpackedStruct(_) => {
                let aggregate = table.unpacked_struct(id)?;
                let record = array.record.as_ref()?;
                let mut fixed = 0u32;
                let mut fields = Vec::new();
                // The enclosing bit-stream check excludes non-stream
                // fields. Only strings and nested containers vary in size.
                for (member, field) in aggregate
                    .stored_members()
                    .ok()?
                    .into_iter()
                    .zip(&record.fields)
                {
                    match field.handle {
                        Some(HandleProperty::String) => {
                            fields.extend(field.handle_slots().map(|slot| (slot, Size::String)));
                        }
                        Some(HandleProperty::Object) => {
                            let size = record_array_size(member.r#type.container()?, table)?;
                            fields.push((*field, size));
                        }
                        None => fixed = fixed.wrapping_add(field.width),
                    }
                }
                Some(Size::Record { fixed, fields })
            }
            _ => None,
        }
    }
    let size = element(array, array.element_id(table)?, table)?;
    Some(Size::Array(array.layout.clone(), Box::new(size)))
}

/// Compute the current bit-stream size from a container handle (20.6.2).
pub(super) fn bit_size(
    target: &ContainerType,
    value: Expr,
    table: &semantic_types::TyTable,
) -> Converted<Expr> {
    let invalid =
        || unsupported("$bits of a container whose element bit-stream size is unavailable");
    let mut element = target.element_id(table).ok_or_else(invalid)?;
    let mut depth = 0;
    let element_bits = loop {
        if let Some(Some(bits)) = table.bit_stream(element) {
            // The result is a 32-bit integer, including on overflow.
            break Some(bits as u32);
        }
        match table.data(element) {
            semantic_types::TyData::String => break None,
            semantic_types::TyData::Array { element: inner, .. } => {
                depth += 1;
                element = *inner;
            }
            semantic_types::TyData::UnpackedStruct(_) => {
                let size = record_array_size(target, table).ok_or_else(invalid)?;
                return Ok(classes::object_call(
                    ObjectOp::RecordArrayBits(Box::new(size)),
                    vec![value],
                ));
            }
            _ => return Err(invalid()),
        }
    };
    Ok(call(
        ContainerOp::BitSize {
            depth,
            element_bits,
        },
        target.layout.clone(),
        vec![value],
    ))
}

pub(super) fn query(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    applies: impl FnOnce(&ContainerType) -> bool,
) -> Converted<Option<Expr>> {
    let ExprKind::Call {
        expression,
        arguments,
    } = &native.expression(id).kind
    else {
        return Ok(None);
    };
    let ExprKind::Name(name) = &native.expression(*expression).kind else {
        return Ok(None);
    };
    let Some(function) = SystemFunction::from_name(&name.spelling).filter(|f| f.is_data_query())
    else {
        return Ok(None);
    };
    let Some(base) = arguments.first().and_then(|a| a.value) else {
        return Ok(None);
    };
    let Some(target) = native_type(base, native, tree, session, dims)? else {
        return Ok(None);
    };
    if !applies(&target) {
        return Ok(None);
    }
    if arguments
        .iter()
        .any(|arg| arg.name.is_some() || arg.value.is_none())
    {
        return Err(unsupported("dynamic array query arguments"));
    }
    // A fixed-size array property is of its type, however it is held: the
    // queries of that type answer for it (IEEE 1800-2023 20.7).
    let mixed = target.mixed_dimensions();
    if target.fixed.is_some()
        && !mixed
        && !(name.spelling == "$bits"
            && target
                .element_id(&session.types)
                .is_some_and(|id| session.types.bit_stream(id) == Some(None)))
    {
        return Ok(None);
    }
    if target.fixed.is_none()
        && function != SystemFunction::Bits
        && session.constant_query == Some(id)
    {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: function.name().into(),
            detail: "a constant array query requires a fixed-size operand type".into(),
        });
    }
    if matches!(
        name.spelling.as_str(),
        "$dimensions" | "$unpacked_dimensions"
    ) {
        if arguments.len() != 1 {
            return Err(unsupported("dynamic array query arguments"));
        }
        if let Some(element) = target.element_id(&session.types) {
            let (total, unpacked) = session.types.dimension_counts(element);
            let inner = if function == SystemFunction::Dimensions {
                total
            } else {
                unpacked
            };
            return Ok(Some(Expr::Literal((inner + 1).to_string())));
        }
        // A container of containers has one unpacked dimension per level.
        let mut innermost = target.clone();
        let mut unpacked = 1;
        while let Some(inner) = innermost.element.container().cloned() {
            innermost = inner;
            unpacked += 1;
        }
        return Ok(Some(Expr::Literal(
            if name.spelling == "$unpacked_dimensions" {
                unpacked
            } else {
                // A chandle has no packed dimensions (IEEE 1800-2023 6.14).
                unpacked
                    // An integral element kept in a record keeps its
                    // packed dimensions; a structure has none.
                    + if innermost.layout.handle.is_some()
                        && (innermost.record.is_none()
                            || innermost.element_is_unpacked_struct(&session.types))
                        || innermost.element.is_chandle()
                    {
                        0
                    } else {
                        innermost.element.packed_ranges.len()
                    }
            }
            .to_string(),
        )));
    }
    if name.spelling == "$bits" {
        if arguments.len() != 1 {
            return Err(unsupported("$bits requires one argument"));
        }
        expression_binding::reject_dynamic_size_calls(base, tree, session, dims)?;
        let value = expression_binding::value(base, native, tree, session, dims)?;
        if !expression_binding::rereadable(&value) {
            return Err(unsupported(
                "$bits of a dynamically sized expression with side effects",
            ));
        }
        return bit_size(&target, value, &session.types).map(Some);
    }
    if arguments.len() > 2 {
        return Err(unsupported("dynamic array query arguments"));
    }
    let literal = |v| Expr::Literal(format_typed_parameter_literal(v, 32, true));
    let selector = if let Some(id) = arguments.get(1).and_then(|a| a.value) {
        if let Ok(ty) = expression_types::type_of(tree, session, id, native, dims)
            && !matches!(session.types.data(ty), semantic_types::TyData::Packed(_))
        {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: function.name().into(),
                detail: "the dimension selector must be integral".into(),
            });
        }
        expression_binding::value(id, native, tree, session, dims)?
    } else {
        literal(1)
    };
    let dimension = expr_to_index_const(tree, session, selector.clone(), dims)
        .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &dims.const_env));
    let inner_value = |bounds: semantic_types::Range| match function {
        SystemFunction::ArrayQuery(query) => literal(query.at_bounds(bounds.left, bounds.right)),
        SystemFunction::Size => literal(bounds.size() as i128),
        _ => unreachable!(),
    };
    let element = target.element_id(&session.types);
    if let Some(dimension) = dimension.filter(|d| *d != 1) {
        let element =
            element.ok_or_else(|| unsupported("query of a dynamic container element type"))?;
        let inner = dimension
            .checked_sub(2)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| session.types.array_dimensions(element).nth(index));
        return match inner {
            Some(semantic_types::ArrayKind::Fixed(bounds)) => Ok(Some(inner_value(bounds))),
            Some(_) => Err(AnalyzerError::InvalidSystemTfCall {
                name: name.spelling.clone(),
                detail: "an inner variable-sized dimension cannot be queried".into(),
            }),
            None => Ok(Some(Expr::Literal("32'sbx".into()))),
        };
    }
    if dimension == Some(1) {
        let outer = outer_query(function, base, &target, tree, session, dims)?;
        return outer
            .map(Some)
            .ok_or_else(|| AnalyzerError::InvalidSystemTfCall {
                name: function.name().into(),
                detail: "an associative dimension requires an integral index for an array query"
                    .into(),
            });
    }
    let element =
        element.ok_or_else(|| unsupported("query of a dynamic container element type"))?;
    let outer = outer_query(function, base, &target, tree, session, dims)?;
    // Only the selected dimension supplies a value. A missing slot signals
    // a runtime error if the selector names that dimension (20.7.1).
    let mut args = vec![Some(selector), outer];
    for kind in session.types.array_dimensions(element) {
        args.push(match kind {
            semantic_types::ArrayKind::Fixed(bounds) => Some(inner_value(bounds)),
            _ => None,
        });
    }
    Ok(Some(Expr::Call {
        callee: Callee::Object(Box::new(ObjectOp::ArrayDimension)),
        args,
        arg_order: Vec::new(),
    }))
}

fn outer_query(
    function: SystemFunction,
    base: ExprId,
    target: &ContainerType,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    if let Some((left, right)) = target.fixed {
        let value = match function {
            SystemFunction::ArrayQuery(query) => query.at_bounds(left, right),
            SystemFunction::Size => left
                .max(right)
                .checked_sub(left.min(right))
                .and_then(|distance| distance.checked_add(1))
                .ok_or_else(|| unsupported("fixed array dimension too large"))?,
            _ => unreachable!(),
        };
        return Ok(Some(Expr::Literal(format_typed_parameter_literal(
            value, 32, true,
        ))));
    }
    let largest_index = if let ContainerKind::Associative {
        key_width, signed, ..
    } = target.layout.kind
    {
        let key = target.key_id(&session.types).or_else(|| {
            semantic_types::of_type(
                &mut session.types,
                &tree.functions,
                target.key.as_ref()?,
                &dims.const_env,
            )
        });
        if !key
            .is_some_and(|key| matches!(session.types.data(key), semantic_types::TyData::Packed(_)))
        {
            return Ok(None);
        }
        // The greatest possible index is independent of allocation. Only
        // its low 32 bits contribute to the signed integer result (20.7).
        let magnitude_bits = (key_width.unwrap_or(32) - u32::from(signed)).min(32);
        Some((1i128 << magnitude_bits) - 1)
    } else {
        None
    };
    let mut read = |op| -> Converted<Expr> {
        Ok(call(
            op,
            target.layout.clone(),
            vec![expression_binding::array_value(
                base,
                tree.declarations(),
                tree,
                session,
                dims,
            )?],
        ))
    };
    Ok(Some(match function {
        SystemFunction::Size => read(ContainerOp::Size)?,
        SystemFunction::ArrayQuery(ArrayQuery::Low) if largest_index.is_some() => {
            read(ContainerOp::LowestKey)?
        }
        SystemFunction::ArrayQuery(ArrayQuery::High) if largest_index.is_some() => {
            read(ContainerOp::HighestKey)?
        }
        SystemFunction::ArrayQuery(ArrayQuery::Left | ArrayQuery::Low) => {
            Expr::Literal("32'sd0".into())
        }
        SystemFunction::ArrayQuery(ArrayQuery::Increment) => Expr::Literal("32'shffffffff".into()),
        SystemFunction::ArrayQuery(ArrayQuery::Right | ArrayQuery::High) => match largest_index {
            Some(max) => Expr::Literal(format_typed_parameter_literal(max, 32, true)),
            None => Expr::Binary {
                left: Box::new(read(ContainerOp::Size)?),
                op: BinaryOp::Sub,
                right: Box::new(Expr::Literal("1".into())),
            },
        },
        _ => unreachable!(),
    }))
}

/// The element `c[k]` of a dynamic array, queue or associative array of
/// integral elements that native target `left` is, or selects bits or
/// packed structure members of, as in `c[k][i] = v` or `c[k].f = v`: its
/// native expression, the container's type, and the values of the
/// container and the index.
pub(super) fn selected_element(
    left: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(ExprId, Arc<ContainerType>, Expr, Expr)>> {
    let native = tree.declarations();
    // The target itself, `c[k]`, or what one of its selects selects.
    let mut element = expression_binding::ungroup(left, native);
    loop {
        if let ExprKind::Select {
            expression: container,
            dimension,
        } = &native.expression(element).kind
            && matches!(
                dimension.kind,
                DimensionKind::Index(_) | DimensionKind::Queue(None)
            )
            && let Some(target) = native_type(*container, native, tree, session, dims)?
        {
            let ty = &target.element;
            // An integral element wider than a container word, held in a
            // record of one field (see `container_type`), is read and
            // written whole through the record (see `ObjectPlace::Element`).
            let wide =
                target.record.is_some() && !target.element_is_unpacked_struct(&session.types);
            // A select of an element that is a container selects its
            // elements, see `set`; other elements have no bits to select.
            if ty.container().is_some()
                || target.element_class(&session.types).is_some()
                || ty.is_chandle()
                || ty.is_unpacked_struct_in(&session.types)
                || !ty.unpacked_ranges.is_empty()
                || (!wide && (target.layout.handle.is_some() || target.record.is_some()))
                || matches!(
                    ty.kind(),
                    TypeKind::Real
                        | TypeKind::Shortreal
                        | TypeKind::String
                        | TypeKind::Object
                        | TypeKind::Event
                        | TypeKind::Process
                )
            {
                return Ok(None);
            }
            let Some((container_value, index)) = element_address(
                element,
                *container,
                &dimension.kind,
                &target,
                tree,
                session,
                dims,
            )?
            else {
                return Ok(None);
            };
            return Ok(Some((element, target, container_value, index)));
        }
        // A select, or a member of a packed structure element (7.2.1).
        element = match &native.expression(element).kind {
            ExprKind::Select { expression, .. } => *expression,
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "." => *expression,
            _ => return Ok(None),
        };
        element = expression_binding::ungroup(element, native);
    }
}

/// The value of container `container`, of type `target`, and the index of
/// its element `element`, which selects it by `dimension`: `c[k]`, or
/// `c[$]` of a queue.
#[allow(clippy::too_many_arguments)]
fn element_address(
    element: ExprId,
    container: ExprId,
    dimension: &DimensionKind,
    target: &ContainerType,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Expr, Expr)>> {
    let native = tree.declarations();
    let container_value = expression_binding::array_value(container, native, tree, session, dims)?;
    let index = match dimension {
        DimensionKind::Index(index) => index_value(*index, container, tree, session, dims, target)?,
        // `q[$]`, the last element of a queue: its index, which an
        // assignment may have saved (see `last_index`).
        DimensionKind::Queue(None) if matches!(target.layout.kind, ContainerKind::Queue { .. }) => {
            match dims.last_indices.get(&element) {
                Some(index) => index.clone(),
                None => last_index(target, Some(container_value.clone()))?,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some((container_value, index)))
}

/// The index of the element that native select `select`, `c[k]` or `c[$]`
/// of a container of any element type, names: what the address of a place
/// it is or holds evaluates once (IEEE 1800-2023 11.4.1).
pub(super) fn element_index(
    select: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    Ok(element_slot(select, tree, session, dims)?.map(|(_, _, index)| index))
}

/// The container type, receiver and index for a selected whole element.
pub(super) fn element_slot(
    select: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Arc<ContainerType>, Expr, Expr)>> {
    let native = tree.declarations();
    let select = expression_binding::ungroup(select, native);
    let ExprKind::Select {
        expression: container,
        dimension,
    } = &native.expression(select).kind
    else {
        return Ok(None);
    };
    let Some(target) = native_type(*container, native, tree, session, dims)? else {
        return Ok(None);
    };
    Ok(element_address(
        select,
        *container,
        &dimension.kind,
        &target,
        tree,
        session,
        dims,
    )?
    .map(|(container, index)| (target, container, index)))
}

/// The element of unpacked structure type that native expression `id`
/// selects of a container, `c[k]` or `c[$]`, as a place a member write goes
/// through: the container's type, its value and the index.
pub(super) fn struct_element_place(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Arc<ContainerType>, Expr, Expr)>> {
    let native = tree.declarations();
    let id = expression_binding::ungroup(id, native);
    let ExprKind::Select {
        expression: container,
        dimension,
    } = &native.expression(id).kind
    else {
        return Ok(None);
    };
    let Some(target) = native_type(*container, native, tree, session, dims)? else {
        return Ok(None);
    };
    if !target.element_is_unpacked_struct(&session.types) {
        return Ok(None);
    }
    let Some((container_value, index)) = element_address(
        id,
        *container,
        &dimension.kind,
        &target,
        tree,
        session,
        dims,
    )?
    else {
        return Ok(None);
    };
    Ok(Some((target, container_value, index)))
}

pub(super) fn set(
    left: ExprId,
    right: ExprId,
    op: &str,
    nonblocking: bool,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Stmt>> {
    let native = tree.declarations();
    let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(left).kind
    else {
        return Ok(None);
    };
    let Some(target) = native_type(*expression, native, tree, session, dims)? else {
        return Ok(None);
    };
    check_written_storage(*expression, tree, session, dims)?;
    if nonblocking {
        return Err(unsupported("nonblocking dynamic element assignment"));
    }
    let (container, index) = element_address(
        left,
        *expression,
        &dimension.kind,
        &target,
        tree,
        session,
        dims,
    )?
    .ok_or_else(|| unsupported("dynamic element slice assignment"))?;
    let value = if op == "=" {
        element_value(right, tree, session, dims, &target)?
    } else {
        let value = compound_value(op, right, &container, &index, tree, session, dims, &target)?;
        stored_element(&target, value)
    };
    Ok(Some(Stmt::Eval(call(
        ContainerOp::Set,
        target.layout.clone(),
        vec![container, index, value],
    ))))
}

/// The value that `c[k] op= right` stores: the element combined with
/// `right` by the operator of `op`. The container and the index are
/// evaluated once, as the left operand is (IEEE 1800-2023 11.4.1), so here
/// they must have no side effects.
fn compound_value(
    op: &str,
    right: ExprId,
    container: &Expr,
    index: &Expr,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Expr> {
    if packed_structs::effectful_address(container) || inlining::effectful(index) {
        return Err(unsupported(
            "compound assignment to a dynamic element selected with a side effect",
        ));
    }
    let element = &target.element;
    // An integral element wider than a container word is a number held in a
    // record of one field (see `container_type`); `set` boxes the result.
    let wide = target.record.is_some() && !target.element_is_unpacked_struct(&session.types);
    if element.container().is_some()
        || target.element_class(&session.types).is_some()
        || (!wide && (target.layout.handle.is_some() || target.record.is_some()))
    {
        return Err(unsupported(format!(
            "assignment operator `{op}` on a dynamic element that is not a number"
        )));
    }
    let real = matches!(element.kind(), TypeKind::Real | TypeKind::Shortreal);
    let operator = match op.strip_suffix('=') {
        Some("+") => BinaryOp::Add,
        Some("-") => BinaryOp::Sub,
        Some("*") => BinaryOp::Mul,
        Some("/") => BinaryOp::Div,
        Some("%") if !real => BinaryOp::Mod,
        Some("&") if !real => BinaryOp::BitAnd,
        Some("|") if !real => BinaryOp::BitOr,
        Some("^") if !real => BinaryOp::BitXor,
        Some("<<" | "<<<") if !real => BinaryOp::Shl,
        Some(">>") if !real => BinaryOp::Shr,
        Some(">>>") if !real => BinaryOp::Sar,
        _ => return Err(unsupported(format!("assignment operator `{op}`"))),
    };
    let current = element_read(
        target,
        &session.types,
        call(
            ContainerOp::Get,
            target.layout.clone(),
            vec![container.clone(), index.clone()],
        ),
    );
    Ok(Expr::Binary {
        left: Box::new(current),
        op: operator,
        right: Box::new(expression_binding::value(
            right,
            tree.declarations(),
            tree,
            session,
            dims,
        )?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `logic [N-1:0] q[$]`, a queue whose element width names `N`.
    fn symbolic_queue() -> VariableDimensions {
        let mut element = Type::new(TypeKind::Logic);
        element.packed_ranges.push(PackedRange::new(
            ConstExpr::Binary {
                left: Box::new(ConstExpr::Ident("N".into())),
                op: BinaryOp::Sub,
                right: Box::new(ConstExpr::Literal("1".into())),
            },
            ConstExpr::Literal("0".into()),
        ));
        // A container is held by its handle (see `with_dimensions`).
        let mut queue = Type::new(TypeKind::Object);
        queue.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("31".into()),
            ConstExpr::Literal("0".into()),
        ));
        queue.keep_container(Some(Arc::new(ContainerType {
            key: None,
            layout: ContainerLayout {
                kind: ContainerKind::Queue { capacity: 0 },
                real: false,
                width: 4,
                signed: false,
                two_state: false,
                handle: None,
                enum_values: None,
                key_enum_values: None,
                fixed_elements: None,
                record_default: None,
            },
            element,
            record: None,
            fixed: None,
            binding: Default::default(),
        })));
        procedural::dimensions_from_type(&queue)
    }

    #[test]
    fn shapes_of_a_container_are_not_those_of_its_handle() {
        // A queue (IEEE 1800-2023 7.10) is held by a handle of the shape of
        // a class handle: the closed-shape cache, which keys on the shape,
        // does not give a shape that keeps a queue the type of a handle
        // typed before it, nor the other way round.
        let env = ConstEnv::from_iter([("N".into(), 4)]);
        let functions = const_functions::ConstantFunctions::default();
        let mut table = semantic_types::TyTable::default();
        let mut handle = Type::new(TypeKind::Bit);
        handle.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("31".into()),
            ConstExpr::Literal("0".into()),
        ));
        let queue = symbolic_queue();
        let handle = VariableDimensions::new(VariableShape {
            declared: type_names::Declared::default(),
            ..queue.clone_shape()
        });
        let handle = handle.type_id(&mut table, &functions, &env);
        let queue = queue.type_id(&mut table, &functions, &env).unwrap();
        assert_ne!(handle, Some(queue));
        assert!(matches!(
            table.data(queue),
            semantic_types::TyData::Array {
                kind: semantic_types::ArrayKind::Queue { .. },
                ..
            }
        ));
    }

    #[test]
    fn shapes_whose_type_is_not_formed_keep_their_container_metadata() {
        // An output-only queue formal whose element width names a constant
        // that the caller's scope lacks is still a queue: the guards that
        // ask leave it out of the values a call passes in (13.5.1).
        let queue = symbolic_queue();
        assert!(queue.container().is_some());
        let functions = const_functions::ConstantFunctions::default();
        let mut table = semantic_types::TyTable::default();
        assert!(
            queue
                .type_id(&mut table, &functions, &ConstEnv::default())
                .is_none()
        );
        assert!(shape_holds_container(
            &queue,
            &mut table,
            &functions,
            &ConstEnv::default()
        ));
        let env = ConstEnv::from_iter([("N".into(), 4)]);
        assert!(shape_holds_container(&queue, &mut table, &functions, &env));
        // A vector of that width is no container, formed or not.
        let mut vector = Type::new(TypeKind::Logic);
        vector
            .packed_ranges
            .push(queue.container().unwrap().element.packed_ranges[0].clone());
        let vector = procedural::dimensions_from_type(&vector);
        assert!(!shape_holds_container(
            &vector,
            &mut table,
            &functions,
            &ConstEnv::default()
        ));
        assert!(!shape_holds_container(
            &vector, &mut table, &functions, &env
        ));
    }
    #[test]
    fn dynamic_slices_require_constant_width_and_integral_base() {
        for (select, expected) in [
            (
                "i +: i",
                "indexed part-select width that is not a positive constant",
            ),
            ("i -: 0", "indexed part-select width 0"),
            (
                "1 +: 65'd4294967296",
                "indexed dynamic array slice width exceeds 32 bits",
            ),
            (
                "b -: 2",
                "dynamic array slice bounds require integral expressions",
            ),
        ] {
            let source =
                format!("module Top; int a[], r[], i; real b; initial r=a[{select}]; endmodule");
            let error = crate::analyze_source(&source, Path::new("dynamic_slice.sv"))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn indexed_queue_slice_needs_a_positive_constant_width() {
        for (width, diagnostic) in [
            ("0", "indexed part-select width 0"),
            ("-1", "indexed part-select width -1"),
            (
                "n",
                "indexed part-select width that is not a positive constant",
            ),
            (
                "65'd4294967296",
                "indexed queue slice width exceeds 32 bits",
            ),
        ] {
            let source =
                format!("module Top; int q[$], r[$], n; initial r=q[1 +: {width}]; endmodule");
            let error = crate::analyze_source(&source, Path::new("queue_indexed_width.sv"))
                .unwrap_err()
                .to_string();
            assert!(error.contains(diagnostic), "{error}");
        }
    }

    #[test]
    fn queue_slice_rejects_nonintegral_bounds() {
        for (declaration, bound) in [
            ("real b;", "b"),
            ("", "1.5"),
            ("string b;", "b"),
            ("int b[2];", "b"),
            ("class C; endclass C b;", "b"),
        ] {
            for range in [format!("{bound}:2"), format!("0:{bound}")] {
                let source = format!(
                    "module Top; int q[$], r[$]; {declaration} initial r=q[{range}]; endmodule"
                );
                let error = crate::analyze_source(&source, Path::new("queue_slice_bounds.sv"))
                    .unwrap_err()
                    .to_string();
                assert!(
                    error.contains("queue slice bounds require integral expressions"),
                    "{source}: {error}"
                );
            }
        }
    }

    #[test]
    fn record_array_properties_check_keys_and_reference_types() {
        for (statement, expected) in [
            (
                "h.item.rows = '{0:'{1}, 0:'{2}, default:'{3}};",
                "duplicate assignment pattern key",
            ),
            (
                "h.item.rows = '{default:'{1}, default:'{2}};",
                "duplicate assignment pattern key",
            ),
            (
                "h.item.rows = '{2:'{1}, default:'{3}};",
                "outside the target",
            ),
            ("h.item.rows = '{0:'{1}};", "without a value"),
            (
                "h.item.rows = '{default: other_t'{1}};",
                "not assignment compatible",
            ),
            ("edit(h.item);", "not equivalent"),
        ] {
            let source = format!(
                r#"
                module Top;
                    typedef struct {{ bit [7:0] n; }} row_t;
                    typedef struct {{ bit [7:0] n; }} other_t;
                    typedef struct {{ row_t rows[2]; }} packet_t;
                    typedef struct {{ row_t rows[2]; }} unrelated_t;
                    class Holder; packet_t item; endclass
                    Holder h;
                    task automatic edit(ref unrelated_t p); p.rows[0].n = 3; endtask
                    initial begin h = new; {statement} end
                endmodule
            "#
            );
            let error = crate::analyze_source(&source, Path::new("record_array_properties.sv"))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{statement}: {error}");
        }
    }

    #[test]
    fn class_containers_preserve_access_and_compatibility_checks() {
        for (source, expected) in [
            (
                "module Top; class C; local int q[$]; endclass C c; initial begin c=new; c.q.push_back(1); end endmodule",
                "local",
            ),
            (
                "module Top; class C; protected int q[$]; endclass C c; int v; initial begin c=new; v=$size(c.q); end endmodule",
                "protected",
            ),
            (
                "module Top; class C; const int q[$]; endclass C c; initial c=new; endmodule",
                "const dynamic",
            ),
            (
                "module Top; class C; int q[$]; byte a[]; endclass C c; initial begin c=new; c.q=c.a; end endmodule",
                "not assignment compatible",
            ),
            (
                "module Top; class C; int q[$]; endclass C c; initial begin c=new; c.q[0]<=1; end endmodule",
                "nonblocking",
            ),
            (
                "module Top; class C; static int q[2]; endclass C c; initial c=new; endmodule",
                "static class property with unpacked dimensions",
            ),
            (
                "module Top; class C; int q[2] = '{1, 2, 3}; endclass C c; initial c=new; endmodule",
                "an assignment pattern of 3 elements",
            ),
        ] {
            let error = crate::analyze_source(source, Path::new("class-container-rejection.sv"))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn unsupported_container_forms_fail_before_lowering() {
        for (source, expected) in [
            (
                "module Top; int a[int], n; function int k(); n++; return n; endfunction initial a[k()] += 1; endmodule",
                "compound assignment to a dynamic element selected with a side effect",
            ),
            (
                "module Top; string a[$]; initial begin a.push_back(\"x\"); a[0] += \"y\"; end endmodule",
                "on a dynamic element that is not a number",
            ),
            (
                "module Top; int m[int], q[$]; initial q = {m}; endmodule",
                "associative array in an unpacked array concatenation",
            ),
            (
                "module Top; int a[$], q[$]; initial q = '{a}; endmodule",
                "container used as an element",
            ),
            (
                "module Top; int a[][2][3]; initial a[0]=new[3]; endmodule",
                "an array of 2 elements",
            ),
            (
                "module Top; int a[][2][3]; initial a[0]='{'{1,2},'{3,4}}; endmodule",
                "an array of 3 elements",
            ),
            (
                "module Top; class A; endclass class B; endclass int m[A]; B b; initial begin b = new; m[b] = 1; end endmodule",
                "associative array index",
            ),
            (
                "module Top; class A; endclass class B; endclass int m[A]; B k; initial void'(m.first(k)); endmodule",
                "incompatible associative traversal index variable",
            ),
            (
                "module Top; int a[string]; initial a[123] = 7; endmodule",
                "requires a string",
            ),
            (
                "module Top; int q[$], value; initial value = q.push_back(7); endmodule",
                "void container",
            ),
            (
                "module Top; int a[], q[$]; bit value; initial value = a == q; endmodule",
                "equivalent array kinds",
            ),
            (
                "module Top; int a[]; initial a[0] <= 7; endmodule",
                "nonblocking",
            ),
        ] {
            let tree = crate::source_tree::parse_source(source, Path::new("rejected_container.sv"))
                .unwrap();
            let error = Source::from_syntax(&tree).unwrap_err().to_string();
            assert!(error.contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn typedef_container_metadata_survives_discovery() {
        let tree = crate::source_tree::parse_source(
            "module Top; typedef bit[7:0] queue_t[$]; queue_t q; endmodule",
            Path::new("container.sv"),
        )
        .unwrap();
        let source = Source::from_syntax(&tree).unwrap();
        let q = source.modules()[0]
            .signals()
            .iter()
            .find(|s| s.name() == "q")
            .unwrap();
        assert!(q.r#type().container().is_some(), "{:?}", q.r#type());
        let tree = crate::source_tree::parse_source("module Top; bit[7:0] a[] = new[2]; typedef bit[7:0] queue_t[$]; queue_t q; initial begin automatic bit[7:0] b[] = new[3]; q.push_back(9); a[1]=7; b[2]=8; if(a.size()==2 && b.size()==3 && q[0]==9)begin end end endmodule", Path::new("container.sv")).unwrap();
        Source::from_syntax(&tree).unwrap();
    }
}

#[cfg(test)]
mod method_call_tests {
    use super::*;

    #[test]
    fn ordering_methods_reject_unsupported_receivers_arguments_and_void_values() {
        for statement in [
            "map.shuffle;",
            "q.shuffle(1);",
            "value = q.shuffle();",
            "map.sort;",
            "map.rsort();",
            "map.reverse;",
            "objects.sort();",
            "objects.rsort;",
            "q.sort(1);",
            "q.reverse(.item(1));",
            "q.rsort(item);",
            "value = q.sort;",
            "value = a.reverse();",
            "value = $bits(q.rsort());",
            "value = $dimensions(a.sort);",
        ] {
            let source = format!(
                "module Top; int q[$], a[], map[int], value;
                 class Cell; int n; endclass Cell objects[$];
                 initial begin {statement} end endmodule"
            );
            let result = crate::analyze_source(&source, Path::new("ordering-rejection.sv"));
            assert!(
                matches!(
                    result.as_ref().map_err(AnalyzerError::source_error),
                    Err(AnalyzerError::Unsupported(_))
                ),
                "{statement}: {result:?}"
            );
        }
    }

    #[test]
    fn ordering_with_clauses_are_not_silently_ignored() {
        // Only sort and rsort accept with, and neither applies to associative arrays (7.12.2).
        for call in [
            "a.reverse with (item)",
            "a.shuffle with (item)",
            "m.sort with (item)",
        ] {
            let source = format!("module Top; int a[], f[4], m[int]; initial {call}; endmodule");
            assert!(
                crate::analyze_source(&source, Path::new("ordering-with.sv")).is_err(),
                "{call}"
            );
        }
    }

    #[test]
    fn ordering_with_receivers_are_read_once() {
        let source = "module Top; class H; int q[$]; endclass H h;
             function H get(); return h; endfunction
             initial get().q.sort with (item); endmodule";
        crate::analyze_source(source, Path::new("ordering-receiver.sv")).unwrap();
    }

    #[test]
    fn bare_methods_keep_argument_and_void_result_checks() {
        for statement in [
            "q.push_back;",
            "q.push_front;",
            "q.insert;",
            "map.exists;",
            "map.first;",
            "map.last;",
            "map.next;",
            "map.prev;",
            "value = q.delete;",
            "value = a.delete;",
            "value = map.delete;",
            "value = q.num;",
            "value = $bits(strings.pop_front);",
            "value = $dimensions(strings.pop_back());",
            "value = $bits(objects.pop_front());",
            "value = $dimensions(objects.pop_back);",
        ] {
            let source = format!(
                "module Top; int q[$], a[], map[int], value; string strings[$];
                 class Cell; int n; endclass Cell objects[$];
                 initial begin {statement} end endmodule"
            );
            let result = crate::analyze_source(&source, Path::new("bare-container-method.sv"));
            assert!(
                matches!(
                    result.as_ref().map_err(AnalyzerError::source_error),
                    Err(AnalyzerError::Unsupported(_))
                ),
                "{statement}: {result:?}"
            );
        }
    }
}

/// An element that `get` reads, as a whole value: the flat structure value
/// of a record element.
pub(super) fn element_read(
    target: &ContainerType,
    table: &semantic_types::TyTable,
    get: Expr,
) -> Expr {
    match &target.record {
        // An integral element keeps its signedness.
        Some(record) if !target.element_is_unpacked_struct(table) => {
            classes::object_call(ObjectOp::Load(record.fields[0]), vec![get])
        }
        Some(record) => classes::object_call(ObjectOp::Unbox(record.clone()), vec![get]),
        None => target.layout.decode_element(get, scalar_call),
    }
}

/// The container and the element read of native expression `id` when it
/// reads an element of unpacked structure type (`q[i]`, `q.pop_front()`),
/// before a record element is unboxed.
fn struct_element(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Arc<ContainerType>, Expr)>> {
    let id = expression_binding::ungroup(id, native);
    if let Some(found) = locators::record_iterator(id, native, dims) {
        return Ok(Some(found));
    }
    let base = match &native.expression(id).kind {
        ExprKind::Select { expression, .. } => *expression,
        ExprKind::Call { .. } | ExprKind::Member { .. } => {
            let callee = match &native.expression(id).kind {
                ExprKind::Call { expression, .. } => *expression,
                _ => id,
            };
            match &native.expression(callee).kind {
                ExprKind::Member {
                    expression, name, ..
                } if matches!(name.spelling.as_str(), "pop_front" | "pop_back") => *expression,
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    let Some(target) = native_type(base, native, tree, session, dims)? else {
        return Ok(None);
    };
    if !target.element_is_unpacked_struct(&session.types) {
        return Ok(None);
    }
    let Some(value) = value(id, native, tree, session, dims, false)? else {
        return Ok(None);
    };
    let raw = match value {
        Expr::Call {
            callee: Callee::Object(op),
            mut args,
            ..
        } if matches!(*op, ObjectOp::Unbox(_)) => args
            .pop()
            .flatten()
            .ok_or_else(|| unsupported("structure record read"))?,
        value => value,
    };
    Ok(Some((target, raw)))
}

/// The unpacked structure type of native expression `id` when it reads a
/// container element of such a type.
pub(super) fn native_struct_element(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Arc<unpacked_structs::UnpackedStruct>>> {
    let id = expression_binding::ungroup(id, native);
    if let Some((target, _)) = locators::record_iterator(id, native, dims) {
        return Ok(target.element_struct(&session.types).cloned());
    }
    let base = match &native.expression(id).kind {
        ExprKind::Select { expression, .. } => *expression,
        ExprKind::Call { expression, .. } => match &native.expression(*expression).kind {
            ExprKind::Member {
                expression, name, ..
            } if matches!(name.spelling.as_str(), "pop_front" | "pop_back") => *expression,
            _ => return Ok(None),
        },
        ExprKind::Member {
            expression, name, ..
        } if matches!(name.spelling.as_str(), "pop_front" | "pop_back") => *expression,
        _ => return Ok(None),
    };
    Ok(native_type(base, native, tree, session, dims)?
        .and_then(|target| target.element_struct(&session.types).cloned()))
}

/// A member `e.m` (or `e.m.n`) of a container element `e` of unpacked
/// structure type: its type and its value.
pub(super) fn element_member(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Type, Expr)>> {
    let mut names = Vec::new();
    let mut current = expression_binding::ungroup(id, native);
    let element = loop {
        let ExprKind::Member {
            expression,
            separator,
            name,
        } = &native.expression(current).kind
        else {
            return Ok(None);
        };
        if separator != "." {
            return Ok(None);
        }
        names.push(instances::normalize_identifier(&name.spelling));
        current = expression_binding::ungroup(*expression, native);
        if let Some((storage, handle)) = locators::record_iterator(current, native, dims)
            && !storage.element.members.is_empty()
            && !storage.element_is_unpacked_struct(&session.types)
        {
            names.reverse();
            if !storage.element.members.iter().any(|m| m.name() == names[0]) {
                return Ok(None);
            }
            let value = element_read(&storage, &session.types, handle);
            return packed_member_path(storage.element.clone(), value, names, tree, dims);
        }
        if native_struct_element(current, native, tree, session, dims)?.is_some() {
            break current;
        }
        // A fixed array of integral records occupies one leaf of the
        // container element. Read that leaf once, then select within it.
        let mut base = current;
        let mut indices = 0;
        while let ExprKind::Select {
            expression,
            dimension,
        } = &native.expression(base).kind
        {
            if !matches!(dimension.kind, DimensionKind::Index(_)) {
                return Ok(None);
            }
            base = expression_binding::ungroup(*expression, native);
            indices += 1;
        }
        if indices != 0
            && matches!(native.expression(base).kind, ExprKind::Member { .. })
            && let Some((array, value)) = element_member(base, native, tree, session, dims)?
            && !array.members.is_empty()
            && indices == array.unpacked_ranges().len()
        {
            let mut ty = &array;
            for (index, name) in names.iter().rev().enumerate() {
                if index != 0 && !ty.unpacked_ranges().is_empty() {
                    return Err(unsupported("member of an unindexed array"));
                }
                let Some(member) = ty.members.iter().find(|member| member.name() == name) else {
                    return Ok(None);
                };
                ty = member.r#type();
            }
            let steps = expression_binding::value_selects::steps(id, base, native)
                .ok_or_else(|| unsupported("member of a record array value"))?;
            let result = expression_binding::value_selects::read(
                value, &array, &steps, native, tree, session, dims,
            )?;
            return Ok(Some((ty.clone(), result)));
        }
    };
    names.reverse();
    let Some((target, raw)) = struct_element(element, native, tree, session, dims)? else {
        return Ok(None);
    };
    let aggregate = target
        .element_struct(&session.types)
        .expect("a structure element")
        .clone();
    // A path into a packed structure member selects its bits; a path
    // through a class handle member continues as a property access.
    let mut packed = Vec::new();
    let (member_type, leaves) = loop {
        if let Some(found) = unpacked_structs::member_leaves(&aggregate, &names) {
            break found;
        }
        let Some(name) = names.pop() else {
            return Ok(None);
        };
        packed.insert(0, name);
    };
    if !packed.is_empty() && !member_type.unpacked_ranges().is_empty() {
        return Err(unsupported("member of an unindexed array"));
    }
    if !packed.is_empty() && member_type.members.is_empty() {
        return Ok(None);
    }
    // The member has its type in the element's semantic type (7.2).
    let mut member_type = member_type;
    if member_type.binding.get(&session.types).is_none()
        && let Some(id) = target.element_id(&session.types).and_then(|id| {
            names
                .iter()
                .try_fold(id, |id, name| session.types.member(id, name))
        })
    {
        member_type.bind(&session.types, id);
    }
    let parts = leaves
        .iter()
        .map(|leaf| record_leaf(&target, &raw, leaf))
        .collect::<Vec<_>>();
    // Each leaf is read from the element, which a pop or any other call
    // with an effect (a subroutine, `$urandom`) would change.
    if parts.len() > 1 && inlining::effectful(&raw) {
        return Err(unsupported(
            "structure member with several members of an element read with a side effect",
        ));
    }
    // A one-element string array has the width of a scalar handle. Keep
    // the aggregate wrapper so equality compares arrays of handles (11.2.2)
    // without converting the other operand to a string.
    let string_array =
        member_type.kind() == TypeKind::String && !member_type.unpacked_ranges().is_empty();
    let value = if member_type.is_unpacked_struct_in(&session.types) || string_array {
        Expr::Concat(parts)
    } else {
        parts.into_iter().next().expect("one leaf")
    };
    packed_member_path(member_type, value, packed, tree, dims)
}

/// A declared member can span multiple storage fields when its elements
/// use different representations. Keep a typed load for a single field.
pub(in crate::ast) fn record_leaf(
    target: &ContainerType,
    raw: &Expr,
    leaf: &unpacked_structs::Leaf,
) -> Expr {
    let value = if let Some(record) = &target.record {
        let mut offset = 0;
        for &field in record.fields.iter().rev() {
            if offset == leaf.offset && field.width as usize == leaf.width {
                return classes::object_call(ObjectOp::Load(field), vec![raw.clone()]);
            }
            offset += field.width as usize;
            if offset > leaf.offset {
                break;
            }
        }
        classes::object_call(ObjectOp::Unbox(record.clone()), vec![raw.clone()])
    } else {
        raw.clone()
    };
    Expr::Select {
        expr: Box::new(value),
        msb: ConstExpr::Literal((leaf.offset + leaf.width - 1).to_string()),
        lsb: ConstExpr::Literal(leaf.offset.to_string()),
        signed: leaf.r#type.is_signed,
    }
}

fn packed_member_path(
    mut member_type: Type,
    value: Expr,
    packed: Vec<String>,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<Option<(Type, Expr)>> {
    if packed.is_empty() {
        return Ok(Some((member_type, value)));
    }
    let (mut value, source) = packed_structs::checked_source(value, &member_type);
    let guards =
        packed_structs::element_guards(&member_type.members, &packed, || Ok(value.clone()))?
            .ok_or_else(|| unsupported("structure member"))?
            .0;
    for name in packed {
        let Some(member) = member_type
            .members
            .iter()
            .find(|member| member.name() == name)
            .cloned()
        else {
            return Err(unsupported(format!("structure member `{name}`")));
        };
        let width = casts::expr_type_from_type(&tree.functions, member.r#type(), &dims.const_env)
            .ok_or_else(|| unsupported("structure member width"))?
            .width;
        value = Expr::Select {
            expr: Box::new(value),
            msb: ConstExpr::Literal((member.offset() + width - 1).to_string()),
            lsb: ConstExpr::Literal(member.offset().to_string()),
            signed: member.r#type().is_signed(),
        };
        member_type = member.r#type().clone();
    }
    let value = packed_structs::sampled_member(source, guards, value, tree, dims)?;
    Ok(Some((member_type, value)))
}
