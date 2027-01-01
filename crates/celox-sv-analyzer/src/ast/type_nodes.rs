//! Types and ranges of the AST: construction, accessors and conversion to IR types.

use super::*;

impl Type {
    pub(super) fn implicit() -> Self {
        Self::from(TypeShape {
            kind: TypeKind::Implicit,
            is_signed: false,
            packed_ranges: Vec::new(),
            unpacked_ranges: Vec::new(),
            members: Default::default(),
            signed_element_depth: None,
            keyword: type_names::Keyword::default(),
        })
    }

    pub(super) fn new(kind: TypeKind) -> Self {
        Self::from(TypeShape {
            kind,
            is_signed: false,
            packed_ranges: Vec::new(),
            unpacked_ranges: Vec::new(),
            members: Default::default(),
            signed_element_depth: None,
            keyword: type_names::Keyword::default(),
        })
    }

    /// Storage type for the value of a numeric expression. The semantic
    /// type still decides whether assignment to the destination is legal.
    pub(super) fn numeric(data: &semantic_types::TyData) -> Option<Self> {
        Some(match data {
            semantic_types::TyData::Packed(bits) => Self::packed_bits(bits),
            semantic_types::TyData::Real => type_binding::builtin_type("real", None)?,
            semantic_types::TyData::Shortreal => type_binding::builtin_type("shortreal", None)?,
            _ => return None,
        })
    }

    /// The bits of a packed value with its self-determined dimensions.
    /// A named element also needs the members or enumeration of its declaration.
    pub(super) fn packed_bits(bits: &semantic_types::Packed) -> Self {
        let mut ty = Type::new(if bits.four_state {
            TypeKind::Logic
        } else {
            TypeKind::Bit
        });
        ty.is_signed = bits.signed;
        ty.packed_ranges = bits
            .dims
            .iter()
            .map(|range| {
                PackedRange::new(
                    types::bound_literal(range.left),
                    types::bound_literal(range.right),
                )
            })
            .collect();
        ty.signed_element_depth = bits.signed_element_depth;
        if let Some(keyword) = bits.keyword {
            ty.keyword = type_names::Keyword::new(keyword);
        }
        ty
    }

    /// Name an enumeration, struct or union type after typedef `name`,
    /// unless an earlier typedef already named it (`typedef A B` names the
    /// type of `A`). `typename` is how `$typename` writes the name.
    /// `scope` is the elaborated scope that declares the typedef (see
    /// [`types::unit_scope`]). An enumerated type the type keeps is named
    /// too.
    pub(super) fn name_declaration(
        &mut self,
        scope: Option<Arc<str>>,
        name: impl FnOnce() -> (String, type_names::TypedefName),
    ) {
        if (self.enumeration().is_some()
            || !self.members.is_empty()
            || self.unpacked_struct().is_some())
            && self.declaration_name().is_none()
        {
            let (name, typename) = name();
            let mut enumeration = self.enumeration.binding();
            enumeration.name(&name, scope.as_ref(), &typename);
            // The declaration of a structure or union keeps the typedef
            // that names it.
            let naming = type_names::Naming::named(
                name.as_str().into(),
                Some(typename.clone()),
                scope.clone(),
            );
            let structure = self
                .structure
                .declaration()
                .map(|structure| Arc::new(structure.named(naming.clone())));
            self.reshape_keeping_declarations(|shape| {
                packed_structs::name_members(&mut shape.members, &naming);
            });
            self.keep_enumeration(enumeration);
            if structure.is_some() {
                self.keep_structure(structure);
            }
        }
    }

    /// Whether the type is a chandle or an unpacked structure with a
    /// chandle member, which no port may have and no randomization fill
    /// (IEEE 1800-2023 6.14).
    pub(in crate::ast) fn holds_chandle(&self) -> bool {
        self.is_chandle()
            || self.unpacked_struct().is_some_and(|aggregate| {
                aggregate
                    .leaves()
                    .iter()
                    .any(|leaf| leaf.r#type.is_chandle())
            })
    }

    /// The declaration of the unpacked structure type the type is, or
    /// whose elements a fixed-size unpacked array of it has (IEEE 1800-2023
    /// 7.2, 7.4.2), as the type keeps it.
    pub(in crate::ast) fn unpacked_struct(&self) -> Option<&Arc<unpacked_structs::UnpackedStruct>> {
        self.structure.declaration()
    }

    /// The container type (IEEE 1800-2023 7.5, 7.10, 7.8) the type is, or
    /// whose elements a fixed-size unpacked array of it has (7.4.2), as the
    /// type keeps it.
    pub(in crate::ast) fn container(&self) -> Option<&Arc<ContainerType>> {
        self.kept_container.declaration()
    }

    /// Whether the container can hold element references.
    pub fn contains_element_references(&self) -> bool {
        self.container()
            .is_some_and(|container| container.contains_element_references())
    }

    /// Whether this type includes a queue.
    pub fn contains_queue(&self) -> bool {
        std::iter::successors(Some(self), |ty| ty.container().map(|c| &c.element))
            .any(|ty| ty.queue_layout().is_some())
    }

    /// Layout of a queue variable.
    pub fn queue_layout(&self) -> Option<&crate::ir::ContainerLayout> {
        let layout = &self.container()?.layout;
        matches!(layout.kind, crate::ir::ContainerKind::Queue { .. }).then_some(layout)
    }

    /// The type selected by one container index, including an
    /// associative key. The selected element may itself be an array.
    pub fn container_element_type(&self) -> Option<&Self> {
        Some(&self.container()?.element)
    }

    /// An unpacked dimension stored as a sequence, its fixed bounds (if
    /// any), and the type one index selects, including any inner dimensions.
    pub fn sequence_dimension(&self) -> Option<(Option<(i128, i128)>, &Self)> {
        use crate::ir::ContainerKind;
        let container = self.container()?;
        matches!(
            container.layout.kind,
            ContainerKind::Dynamic | ContainerKind::Queue { .. }
        )
        .then_some((container.fixed, &container.element))
    }

    /// The original unpacked dimensions of a heap-backed fixed array.
    pub fn fixed_sequence_type(&self) -> Option<Self> {
        self.container()?.fixed_type()
    }

    /// The heap layout used to allocate a new sequence for copy-out.
    pub fn sequence_layout(&self) -> Option<&crate::ir::ContainerLayout> {
        self.sequence_dimension()?;
        Some(&self.container()?.layout)
    }

    /// Physical layout when sequence elements are held in immutable records.
    pub fn sequence_record(&self) -> Option<&crate::system_functions::Record> {
        self.container()?.record.as_ref()
    }

    /// Bit positions of the string handles in a flat record or a fixed
    /// array of them. A scalar record normally has separate leaf variables,
    /// but an array member uses a single bit vector for all its elements.
    pub fn embedded_strings(&self, width: usize) -> Result<Vec<usize>, crate::AnalyzerError> {
        let Some(record) = self.unpacked_struct() else {
            return Ok(Vec::new());
        };
        let mut pending = vec![record];
        let mut found = false;
        while let Some(ty) = pending.pop() {
            for member in ty.members() {
                if member.r#type.kind() == TypeKind::String {
                    found = true;
                    break;
                }
                if let Some(child) = member.r#type.unpacked_struct() {
                    pending.push(child);
                }
            }
            if found {
                break;
            }
        }
        if !found {
            return Ok(Vec::new());
        }
        let mut offsets = Vec::new();
        let mut bit = 0usize;
        for field in record.stored_members()?.into_iter().rev() {
            let end = bit
                .checked_add(field.width)
                .ok_or_else(|| unsupported("record size overflow"))?;
            if field.r#type.kind() == TypeKind::String {
                if !field.width.is_multiple_of(celox_design::HANDLE_WIDTH)
                    || (offsets.len() + field.width / celox_design::HANDLE_WIDTH) as u128
                        > containers::MAX_FIXED_PROPERTY_ELEMENTS
                {
                    return Err(unsupported("invalid size of a string field in a record"));
                }
                offsets.extend((bit..end).step_by(celox_design::HANDLE_WIDTH));
            }
            bit = end;
        }
        if bit == 0 || !width.is_multiple_of(bit) {
            return Err(unsupported(
                "inconsistent storage for a record with string members",
            ));
        }
        let count = offsets.len();
        if (width / bit)
            .checked_mul(count)
            .is_none_or(|n| n as u128 > containers::MAX_FIXED_PROPERTY_ELEMENTS)
        {
            return Err(unsupported("too many string fields in a record array"));
        }
        for start in (bit..width).step_by(bit) {
            for i in 0..count {
                offsets.push(start + offsets[i]);
            }
        }
        Ok(offsets)
    }

    /// An unpacked array occupying a whole leaf of a flattened structure
    /// element. Its declared range remains visible through DPI open arrays.
    pub fn fixed_array_member(&self, offset: usize, width: usize) -> Option<Self> {
        let record = self.unpacked_struct()?;
        let bit = offset.checked_rem(record.width())?;
        record
            .leaves()
            .into_iter()
            .find(|leaf| {
                leaf.offset == bit
                    && leaf.width == width
                    && !leaf.r#type.unpacked_ranges().is_empty()
            })
            .map(|leaf| leaf.r#type)
    }

    /// Width and four-state storage of a packed sequence element, even
    /// for an empty array. A wide packed value occupies a one-field record.
    pub fn sequence_element_layout(&self) -> Option<(usize, bool)> {
        use crate::ir::ContainerKind;
        let container = self.container()?;
        let layout = &container.layout;
        if !matches!(
            layout.kind,
            ContainerKind::Queue { .. } | ContainerKind::Dynamic
        ) {
            return None;
        }
        if let Some(record) = &container.record {
            let [field] = record.fields.as_slice() else {
                return None;
            };
            return Some((field.width as usize, field.four_state));
        }
        Some((layout.width as usize, !layout.two_state))
    }

    pub(crate) fn structure_identity(&self) -> Option<&str> {
        self.unpacked_struct().map(|ty| ty.identity())
    }

    /// Non-storage aggregate paths, including the root, retained for member typing.
    pub(crate) fn structure_aggregates(&self, base: &str) -> Vec<(String, Self)> {
        self.unpacked_struct()
            .map_or_else(Vec::new, |_| unpacked_structs::aggregates(base, self))
    }

    pub(crate) fn structure_leaves(&self) -> Vec<(String, Self)> {
        self.unpacked_struct().map_or_else(Vec::new, |ty| {
            ty.leaves()
                .into_iter()
                .map(|leaf| (leaf.path.join("."), leaf.r#type))
                .collect()
        })
    }

    /// Whether a value of the type may hold a handle of a class that `class`
    /// is true of, as the classes its bindings retain tell, without a table:
    /// a handle or a fixed-size array of them, a container with such
    /// elements or keys, or an unpacked structure with such a member
    /// (IEEE 1800-2023 8.4, 7.2, 7.4, 7.5, 7.8, 7.10).
    pub(in crate::ast) fn retains_class(&self, class: &dyn Fn(&str) -> bool) -> bool {
        [&self.binding, &self.element]
            .into_iter()
            .filter_map(semantic_types::Binding::retained_class)
            .any(|name| class(name))
            || self.container().is_some_and(|container| {
                container.element.retains_class(class)
                    || container
                        .key
                        .as_ref()
                        .is_some_and(|key| key.retains_class(class))
            })
            || self.unpacked_struct().is_some_and(|structure| {
                structure
                    .members()
                    .iter()
                    .any(|member| member.r#type.retains_class(class))
            })
    }

    /// A virtual interface signature comes from a separate analysis.
    /// Preserve the class names of its handles and bind them in the
    /// reader's table, including those inside records and associative
    /// arrays (7.2, 7.8, 8.4, 25.9).
    pub(in crate::ast) fn bind_signature_handles(&mut self, table: &mut semantic_types::TyTable) {
        if !self.retains_class(&|_| true) {
            return;
        }
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            for binding in [&mut ty.binding, &mut ty.element] {
                if let Some(name) = binding.retained_class() {
                    let id = classes::handle_type_id(table, name);
                    binding.set(table, id);
                }
            }
            if let Some(record) = ty.structure.declaration_mut() {
                pending.extend(record.member_types_mut());
            }
            if let Some(container) = ty.kept_container.declaration_mut() {
                pending.push(&mut container.element);
                pending.extend(container.key.iter_mut());
            }
        }
    }

    /// The class of an object handle type, or of the elements of a
    /// fixed-size array of them, as its semantic type in `table` tells.
    pub(in crate::ast) fn class_in(&self, table: &semantic_types::TyTable) -> Option<Arc<str>> {
        debug_assert!(
            !self.binding.class_outside(table) && !self.element.class_outside(table),
            "a class handle type is read in a table that does not hold it: {self:?}"
        );
        let class = self
            .binding
            .get(table)
            .or_else(|| self.element.get(table))
            .and_then(|id| table.handle_class(id));
        class.cloned()
    }

    /// Whether the type is an unpacked structure type, or a fixed-size array
    /// of them, as its semantic type in `table` tells (IEEE 1800-2023 7.2).
    pub(in crate::ast) fn is_unpacked_struct_in(&self, table: &semantic_types::TyTable) -> bool {
        if self.container().is_some() {
            return false;
        }
        unpacked_structs::is_struct(
            self.binding.get(table),
            table,
            self.unpacked_struct().is_some(),
        )
    }

    /// The declaration of an unpacked structure type, or of the elements of
    /// a fixed-size array of them, as its semantic type in `table` tells.
    pub(in crate::ast) fn unpacked_struct_in<'a>(
        &'a self,
        table: &'a semantic_types::TyTable,
    ) -> Option<&'a Arc<unpacked_structs::UnpackedStruct>> {
        if self.container().is_some() {
            return None;
        }
        unpacked_structs::declaration_of(self.binding.get(table), table, self.unpacked_struct())
    }

    /// What the type is of an enumeration, as its semantic type in `table`
    /// tells (see [`enums::Enumeration::of`]), or the enumerated type it
    /// keeps while it has none.
    pub(in crate::ast) fn enumeration_in(
        &self,
        table: &semantic_types::TyTable,
    ) -> enums::Enumeration {
        match (self.binding.get(table), self.enumeration.declaration()) {
            (None, Some(declaration)) => {
                enums::Enumeration::kept(declaration, self.packed_ranges.len())
            }
            (id, _) => enums::Enumeration::of(id, table),
        }
    }

    pub fn kind(&self) -> TypeKind {
        self.kind
    }

    pub fn is_signed(&self) -> bool {
        self.is_signed
    }

    pub fn packed_ranges(&self) -> &[PackedRange] {
        &self.packed_ranges
    }

    pub fn unpacked_ranges(&self) -> &[UnpackedRange] {
        &self.unpacked_ranges
    }

    /// How many leading packed dimensions select an element of a signed
    /// named type (IEEE 1800-2023 7.4.1).
    pub fn signed_element_depth(&self) -> Option<usize> {
        self.signed_element_depth
    }

    /// A type with constant `(left, right)` packed and unpacked bounds.
    pub fn resolved(
        kind: TypeKind,
        is_signed: bool,
        signed_element_depth: Option<usize>,
        packed: &[(i128, i128)],
        unpacked: &[(i128, i128)],
    ) -> Self {
        let literal = types::bound_literal;
        Self::from(TypeShape {
            is_signed,
            signed_element_depth,
            packed_ranges: packed
                .iter()
                .map(|&(left, right)| PackedRange::new(literal(left), literal(right)))
                .collect(),
            unpacked_ranges: unpacked
                .iter()
                .map(|&(left, right)| UnpackedRange::new(literal(left), literal(right)))
                .collect(),
            ..(*Self::new(kind).shape).clone()
        })
    }

    /// Whether the type is a `chandle`.
    pub(crate) fn is_chandle(&self) -> bool {
        self.kind == TypeKind::Chandle
    }

    /// Whether the type is that of an associative or dynamic array or of a
    /// queue: a heap handle with the type of the container it denotes.
    pub(crate) fn is_container(&self) -> bool {
        self.container().is_some()
    }

    /// This container type as a scope other than the one that declares it
    /// names it (IEEE 1800-2023 23.6): the bounds of its index and element
    /// types as `eval` gives them in the declaring scope. `None` if one has
    /// no value there.
    pub fn with_resolved_container_bounds(
        &self,
        eval: &dyn Fn(&crate::ir::ConstExpr) -> Option<i128>,
    ) -> Option<Self> {
        let literal = types::bound_literal;
        let mut resolved = self.clone();
        // The bounds take their values in the declaring scope, so the type
        // keeps its semantic type.
        let shape = resolved.shape_keeping_binding();
        for range in &mut shape.packed_ranges {
            let left = eval(range.left())?;
            let right = eval(range.right())?;
            *range = PackedRange::new(literal(left), literal(right));
        }
        for range in &mut shape.unpacked_ranges {
            let left = eval(range.left())?;
            let right = eval(range.right())?;
            *range = UnpackedRange::new(literal(left), literal(right));
        }
        if let Some(container) = self.container() {
            // The type keeps its container, with the bounds resolved.
            resolved.keep_container(Some(Arc::new(ContainerType {
                key: match &container.key {
                    Some(key) => Some(key.with_resolved_container_bounds(eval)?),
                    None => None,
                },
                layout: container.layout.clone(),
                element: container.element.with_resolved_container_bounds(eval)?,
                record: container.record.clone(),
                fixed: container.fixed,
                // The bounds take their values where the type is declared:
                // the container type stays the same.
                binding: container.binding.clone(),
            })));
        }
        Some(resolved)
    }

    /// The type, a `chandle` if `chandle` (see [`crate::ir::Type::is_chandle`]):
    /// the bits of a chandle are two-state.
    /// Whether the type is a packed structure or union, or a packed array of
    /// them.
    pub(crate) fn has_packed_members(&self) -> bool {
        !self.members.is_empty()
    }

    /// The type with the members of the packed structure or union `other`:
    /// a name of a variable of another scope, whose type is resolved there,
    /// selects them (IEEE 1800-2023 23.6).
    pub fn with_members_of(mut self, other: &Type) -> Self {
        self.members = other.members.clone();
        self
    }

    /// Whether the type is an enumeration or a packed array of them.
    pub(crate) fn has_enumeration(&self) -> bool {
        self.enumeration().is_some()
    }

    /// Declaration used to identify an enum across independently analyzed
    /// DPI signatures. A typedef alias keeps the original name and scope.
    pub(crate) fn enumeration_identity(&self) -> Option<(&str, Option<&str>)> {
        let declaration = self.enumeration()?;
        Some((declaration.name.as_deref()?, declaration.scope.as_deref()))
    }

    /// The type with the enumeration of `other`, its named values and its
    /// typedef name: a name of a variable or a subroutine of another scope,
    /// whose type is resolved there, has them (IEEE 1800-2023 6.19, 23.6).
    pub fn with_enumeration_of(mut self, other: &Type) -> Self {
        // The type is no longer the one it was bound to, and has the integer
        // type keyword of `other`.
        self.keyword = other.keyword;
        // The type keeps the enumerated type `other` keeps.
        self.keep_enumeration(other.enumeration.binding());
        self
    }

    /// Whether a type argument carries an enumeration from this exact
    /// specialization, including through a member, element or index.
    pub fn contains_enumeration_from(&self, scope: &str) -> bool {
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            if let Some(declaration) = ty.enumeration() {
                if declaration.scope.as_deref() == Some(scope) {
                    return true;
                }
            } else if let Some(container) = ty.container() {
                pending.push(&container.element);
                pending.extend(container.key.iter());
            } else if let Some(structure) = ty.unpacked_struct() {
                pending.extend(structure.members().iter().map(|member| &member.r#type));
            } else {
                pending.extend(
                    ty.shape
                        .members
                        .iter()
                        .map(packed_structs::PackedMember::r#type),
                );
            }
        }
        false
    }

    /// Resolve the instance of each locally declared enumeration (IEEE
    /// 1800-2023 6.22). The callback receives its declaring specialization
    /// scope and supplies no suffix for the local instance. Enumerations
    /// declared in a package or compilation unit retain their shared type.
    pub fn qualify_instance_enumerations(&mut self, instance: impl Fn(&str) -> Option<String>) {
        if self.enumeration().is_none()
            && self.members.is_empty()
            && !self.is_container()
            && self.unpacked_struct().is_none()
        {
            return;
        }
        let mut pending = vec![self];
        while let Some(ty) = pending.pop() {
            if let Some(declaration) = ty.enumeration() {
                let Some(scope) = &declaration.scope else {
                    continue;
                };
                let Some(suffix) = instance(scope) else {
                    continue;
                };
                let mut declaration = declaration.clone();
                declaration.scope = Some(format!("{scope}.{suffix}").into());
                ty.keep_enumeration(semantic_types::EnumBinding::new(declaration));
                ty.binding.forget();
                ty.element.forget();
            } else if let Some(container) = ty.kept_container.declaration_mut() {
                ty.binding.forget();
                ty.element.forget();
                container.binding.forget();
                pending.push(&mut container.element);
                pending.extend(container.key.iter_mut());
            } else if let Some(structure) = ty.structure.declaration_mut() {
                ty.binding.forget();
                ty.element.forget();
                pending.extend(structure.member_types_mut());
            } else if !ty.shape.members.is_empty() {
                // A nested member can already be interned in the declaring
                // module. Rebind the composite type with its new member.
                ty.binding.forget();
                ty.element.forget();
                pending.extend(
                    Arc::make_mut(&mut ty.shape)
                        .members
                        .iter_mut()
                        .map(packed_structs::PackedMember::type_mut),
                );
            }
        }
    }

    pub fn with_chandle(mut self, chandle: bool) -> Self {
        if chandle {
            self.kind = TypeKind::Chandle;
        } else if self.kind == TypeKind::Chandle {
            self.kind = TypeKind::Bit;
        }
        self
    }
}

impl PackedRange {
    pub(super) fn new(left: ConstExpr, right: ConstExpr) -> Self {
        Self { left, right }
    }

    pub fn left(&self) -> &ConstExpr {
        &self.left
    }

    pub fn right(&self) -> &ConstExpr {
        &self.right
    }
}

impl UnpackedRange {
    pub(super) fn new(left: ConstExpr, right: ConstExpr) -> Self {
        Self {
            left,
            right,
            size: None,
        }
    }

    pub(super) fn sized(size: ConstExpr) -> Self {
        Self {
            left: ConstExpr::Literal("0".to_string()),
            right: ConstExpr::Binary {
                left: Box::new(size.clone()),
                op: BinaryOp::Sub,
                right: Box::new(ConstExpr::Literal("1".to_string())),
            },
            size: Some(size),
        }
    }

    pub fn left(&self) -> &ConstExpr {
        &self.left
    }

    pub fn right(&self) -> &ConstExpr {
        &self.right
    }

    pub(super) fn size(&self) -> Option<&ConstExpr> {
        self.size.as_ref()
    }
}

/// An [`LValue::Object`] past the statement that assigns it: the body
/// builder lowers each place with its statement, into a load and a store of
/// the object (`BodyBuilder::place_assignment`), so no other pass sees it.
/// `env` with the declared width and signedness of each parameter of
/// `types`, by which the type table evaluates the ranges that name them
/// (IEEE 1800-2023 6.20.2): `~P` of a 4-bit `P` is 4 bits wide.
pub(crate) fn with_parameter_types<'a>(
    env: &ConstEnv,
    types: impl IntoIterator<Item = (&'a str, usize, bool)>,
) -> ConstEnv {
    let mut env = env.clone();
    for (name, width, signed) in types {
        env.insert(dimensions::parameter_width_marker(name), width as i128);
        env.insert(
            dimensions::parameter_signed_marker(name),
            i128::from(signed),
        );
    }
    env
}

/// The IR type of `ty`, whose ranges name constants of `env`, with the
/// bounds of its packed dimensions as the session's type table resolves
/// them (see [`crate::ir::Type::packed_bounds`]).
pub(crate) fn ir_type(
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    ty: Type,
    env: &ConstEnv,
) -> crate::ir::Type {
    let bounds = semantic_types::packed_bounds(&mut session.types, functions, &ty, env);
    ir_type_with_bounds(
        &mut session.types,
        functions,
        ty,
        env,
        bounds,
        semantic_types::of_type,
    )
}

/// [`ir_type`] for a type `env` may not name the way its declaring scope
/// does: a signal of a generate block published with the constants of its
/// module (see [`semantic_types::of_declared`]).
pub(crate) fn declared_ir_type(
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    ty: Type,
    env: &ConstEnv,
) -> crate::ir::Type {
    let bounds = semantic_types::declared_packed_bounds(&mut session.types, functions, &ty, env);
    ir_type_with_bounds(
        &mut session.types,
        functions,
        ty,
        env,
        bounds,
        semantic_types::of_declared,
    )
}

fn ir_type_with_bounds(
    table: &mut semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    ty: Type,
    env: &ConstEnv,
    bounds: Option<Vec<(i128, i128)>>,
    semantic: fn(
        &mut semantic_types::TyTable,
        &const_functions::ConstantFunctions,
        &Type,
        &ConstEnv,
    ) -> Option<semantic_types::TyId>,
) -> crate::ir::Type {
    crate::ir::Type::from_ast(
        ty,
        &const_functions::Environment {
            constants: env,
            functions,
        },
        &mut |ty| {
            let id = semantic(table, functions, ty, env);
            let class = ty.class_in(table).map(|class| class.to_string());
            (class, id)
        },
    )
    .with_packed_bounds(bounds)
}
