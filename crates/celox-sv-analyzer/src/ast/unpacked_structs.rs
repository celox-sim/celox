//! Unpacked structures (IEEE 1800-2023 7.2).
//!
//! A scalar unpacked structure is not storage of its own. A variable of such a type
//! is a set of *leaf* variables, one for each member that is not itself an
//! unpacked structure, named by its member path (`s.a.b`). Each leaf keeps the
//! type of its member, so a `string` or class handle member is an ordinary
//! string or handle variable.
//!
//! A value of the whole structure is the concatenation of its leaves, the
//! first declared member in the most significant bits. Such a flat value only
//! lives inside one evaluation, so the handles it carries need no root of
//! their own.
//!
//! Fixed arrays of uniform-state integral structures instead use one flat
//! storage cell per element. Their member offsets reuse selection lowering,
//! while their unpacked nominal identity remains available to semantic checks.
//! Defaulted and non-integral members require distinct element storage and
//! invalid-index defaults. Arrays containing strings use managed records whose
//! string fields are traced for the lifetime of the array.

use super::*;
use celox_sv_syntax::{ExprId, ExprKind};

/// The members of an unpacked structure type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::ast) struct UnpackedStruct {
    /// Nominal identity (IEEE 1800-2023 6.22.1): the declaration.
    owner: Arc<str>,
    members: Vec<Member>,
    /// Source tag names, including void variants, when the leaves store a tagged union.
    pub(in crate::ast) variants: Vec<String>,
    /// The typedef that names the type and the scope that declares it,
    /// which do not tell types apart.
    naming: type_names::Naming,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::ast) struct Member {
    pub(in crate::ast) name: String,
    pub(in crate::ast) r#type: Type,
    /// A constant initial value captured in the declaration scope (7.2.2).
    pub(in crate::ast) default: Option<Expr>,
    /// Bits of the member in a flat value.
    pub(in crate::ast) width: usize,
}

/// A member that is not an unpacked structure, with its place in a flat value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) struct Leaf {
    /// Member names from the structure down to the leaf.
    pub(in crate::ast) path: Vec<String>,
    pub(in crate::ast) r#type: Type,
    pub(in crate::ast) default: Option<Expr>,
    /// Least significant bit in a flat value.
    pub(in crate::ast) offset: usize,
    pub(in crate::ast) width: usize,
}

/// Lay out a structure leaf in a class or a boxed record. The element
/// determines the state planes and handle type for an array. The first
/// declared index starts at bit 0. Only an element can be signed or real.
pub(in crate::ast) fn flat_field(
    functions: &const_functions::ConstantFunctions,
    ty: &Type,
    env: &ConstEnv,
    offset: u32,
    width: usize,
) -> Converted<crate::system_functions::ObjectField> {
    if ty.unpacked_ranges.is_empty() {
        return classes::field(functions, ty, env, offset);
    }
    let mut element = ty.clone();
    element.unpacked_ranges_mut().clear();
    // A record with any four-state member uses two planes for the cell.
    element.forget_structure();
    let mut field = classes::field(functions, &element, env, offset)?;
    field.width =
        u32::try_from(width).map_err(|_| unsupported("array member too large for a record"))?;
    field.signed = false;
    field.real = false;
    Ok(field)
}

impl Leaf {
    /// The name of this leaf of the variable `base`.
    pub(in crate::ast) fn name(&self, base: &str) -> String {
        leaf_name(base, &self.path)
    }

    /// The flat array has one state representation. Give each member its
    /// own default before the array is read or copied as a whole (6.8).
    /// Keep this separate from a user-specified member initializer.
    pub(in crate::ast) fn storage_default(&self) -> Option<Expr> {
        let record = self.r#type.unpacked_struct()?;
        if self.default.is_some()
            || self.r#type.kind() != TypeKind::Logic
            || !record.separate_fields()
        {
            return None;
        }
        fn bits(record: &UnpackedStruct, width: usize) -> Expr {
            let parts = record
                .members()
                .iter()
                .map(|field| {
                    if let Some(inner) = field.r#type.unpacked_struct() {
                        return bits(inner, field.width);
                    }
                    let digit = match field.r#type.kind() {
                        TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit => 'x',
                        _ => '0',
                    };
                    Expr::Literal(format!("{}'b{digit}", field.width))
                })
                .collect();
            Expr::RepeatConcat {
                count: ConstExpr::Literal((width / record.width()).to_string()),
                parts,
            }
        }
        Some(bits(record, self.width))
    }

    pub(in crate::ast) fn real_precision(&self) -> Option<TypeKind> {
        match self.r#type.kind {
            kind @ (TypeKind::Real | TypeKind::Shortreal) if self.r#type.container().is_none() => {
                Some(kind)
            }
            _ => None,
        }
    }

    /// The typed leaf value represented by a part of a flat structure value.
    pub(in crate::ast) fn typed_value(&self, bits: Expr) -> Expr {
        // Variables and object properties carry their leaf type, including real precision.
        if !self.r#type.unpacked_ranges.is_empty()
            || matches!(&bits, Expr::Ident(_))
            || matches!(&bits, Expr::Call { callee: Callee::Object(op), .. }
                if matches!(op.as_ref(), ObjectOp::Load(field) if field.real))
        {
            return bits;
        }
        real_from_bits(self.real_precision(), bits)
    }
}

pub(in crate::ast) fn real_from_bits(kind: Option<TypeKind>, bits: Expr) -> Expr {
    let function = match kind {
        Some(TypeKind::Real) => SystemFunction::Bitstoreal,
        Some(TypeKind::Shortreal) => SystemFunction::Bitstoshortreal,
        _ => return bits,
    };
    Expr::Call {
        callee: Callee::System(function),
        args: vec![Some(bits)],
        arg_order: Vec::new(),
    }
}

/// The leaf or member variable `path` of `base`.
pub(in crate::ast) fn leaf_name(base: &str, path: &[String]) -> String {
    let mut name = base.to_owned();
    for part in path {
        name.push('.');
        name.push_str(part);
    }
    name
}

impl Type {
    /// Element width and initial bits for the missing entries of a
    /// fixed record array with member initializers (7.4.5, Table 7-1).
    pub fn record_element_default(&self) -> Option<(usize, String)> {
        let record = self.unpacked_struct()?;
        if !record.has_member_defaults() {
            return None;
        }
        let width = record.width();
        let literal = record.default_literal(
            width,
            &const_functions::ConstantFunctions::default(),
            &ConstEnv::default(),
        )?;
        Some((width, literal))
    }
}

impl UnpackedStruct {
    /// The nominal identity of the type: its declaration.
    pub(in crate::ast) fn identity(&self) -> &str {
        &self.owner
    }

    /// The typedef that names the type and the scope that declares it.
    pub(in crate::ast) fn naming(&self) -> &type_names::Naming {
        &self.naming
    }

    /// The type named `naming`.
    pub(in crate::ast) fn named(&self, naming: type_names::Naming) -> Self {
        Self {
            naming,
            ..self.clone()
        }
    }

    pub(in crate::ast) fn same_type(&self, other: &Self) -> bool {
        self.owner == other.owner
    }

    /// Whether `other` declares the same members, defaults and layout.
    pub(in crate::ast) fn same_layout(&self, other: &Self) -> bool {
        self.owner == other.owner
            && self.variants == other.variants
            && self.members.len() == other.members.len()
            && self
                .members
                .iter()
                .zip(&other.members)
                .all(|(a, b)| a.name == b.name && a.width == b.width && a.default == b.default)
    }

    pub(in crate::ast) fn members(&self) -> &[Member] {
        &self.members
    }

    /// Rebind field types without changing the structure layout.
    pub(in crate::ast) fn member_types_mut(&mut self) -> impl Iterator<Item = &mut Type> {
        self.members.iter_mut().map(|member| &mut member.r#type)
    }

    pub(in crate::ast) fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|member| member.name == name)
    }

    /// Whether a member, at any depth, is a dynamic array, queue or
    /// associative array (7.2.1), which the structure holds by its handle.
    pub(in crate::ast) fn holds_container(&self) -> bool {
        self.leaves()
            .iter()
            .any(|leaf| leaf.r#type.container().is_some())
    }

    pub(in crate::ast) fn has_array_members(&self) -> bool {
        self.leaves()
            .iter()
            .any(|leaf| !leaf.r#type.unpacked_ranges.is_empty())
    }

    /// Arrays are stored as raw bits, even when their elements are reals.
    pub(in crate::ast) fn has_real_members(&self) -> bool {
        self.members.iter().any(|member| {
            matches!(member.r#type.kind, TypeKind::Real | TypeKind::Shortreal)
                || member
                    .r#type
                    .unpacked_struct()
                    .is_some_and(|ty| ty.has_real_members())
        })
    }

    /// Integral fields with a common state representation can share the
    /// same planes. Mixed fields, real numbers and handles keep their
    /// own representation inside an array of records.
    fn separate_fields(&self) -> bool {
        let mut state = None;
        let mut pending = vec![self];
        while let Some(record) = pending.pop() {
            for field in record.members() {
                let ty = &field.r#type;
                if let Some(inner) = ty.unpacked_struct() {
                    pending.push(inner);
                    continue;
                }
                let two_state = match ty.kind() {
                    TypeKind::Bit => true,
                    TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit => false,
                    _ => return true,
                };
                if state
                    .replace(two_state)
                    .is_some_and(|prior| prior != two_state)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Field order used when boxing an aggregate. An array is a single
    /// SV member, even when each element needs multiple heap fields.
    pub(super) fn stored_members(&self) -> Converted<Vec<&Member>> {
        let mut fields = Vec::new();
        let mut pending: Vec<_> = self.members().iter().rev().collect();
        while let Some(member) = pending.pop() {
            if let Some(inner) = member.r#type.unpacked_struct()
                && (member.r#type.unpacked_ranges.is_empty() || inner.separate_fields())
            {
                let count = member
                    .width
                    .checked_div(inner.width())
                    .ok_or_else(|| unsupported("empty unpacked structure field"))?;
                if count
                    .checked_mul(inner.members().len())
                    .and_then(|n| n.checked_add(pending.len() + fields.len()))
                    .is_none_or(|n| n as u128 > containers::MAX_FIXED_PROPERTY_ELEMENTS)
                {
                    return Err(unsupported("too many fields in a record array member"));
                }
                for _ in 0..count {
                    pending.extend(inner.members().iter().rev());
                }
            } else {
                fields.push(member);
            }
        }
        Ok(fields)
    }

    /// Bits of a flat value.
    pub(in crate::ast) fn width(&self) -> usize {
        self.members.iter().map(|member| member.width).sum()
    }

    pub(super) fn has_member_defaults(&self) -> bool {
        self.leaves().iter().any(|leaf| leaf.default.is_some())
    }

    /// Initial bits of a record, repeated in declaration order when a
    /// fixed array of these records is one field of another (7.2.2).
    pub(super) fn default_literal(
        &self,
        width: usize,
        functions: &const_functions::ConstantFunctions,
        env: &ConstEnv,
    ) -> Option<String> {
        if width > MAX_CONSTANT_VALUE_BITS {
            return None;
        }
        let (value, mask) = packed_structs::record_default(self, width, functions, env)?;
        Some(typecheck::format_integral_literal_binary(
            &typecheck::IntegralLiteral {
                width,
                value,
                mask,
                signed: false,
            },
        ))
    }

    /// The leaves in declaration order.
    pub(in crate::ast) fn leaves(&self) -> Vec<Leaf> {
        let mut leaves = Vec::new();
        let mut offset = self.width();
        // Depth-first in declaration order: members are pushed in reverse.
        fn push<'m>(
            stack: &mut Vec<(Vec<String>, &'m Member)>,
            path: &[String],
            members: &'m [Member],
        ) {
            for member in members.iter().rev() {
                let mut member_path = path.to_vec();
                member_path.push(member.name.clone());
                stack.push((member_path, member));
            }
        }
        let mut stack = Vec::new();
        push(&mut stack, &[], &self.members);
        while let Some((path, member)) = stack.pop() {
            // An array of records is a single leaf with a flat value
            // at each index. Only a scalar record splits into leaves.
            if member.r#type.unpacked_ranges.is_empty()
                && let Some(inner) = member.r#type.unpacked_struct()
            {
                push(&mut stack, &path, &inner.members);
                continue;
            }
            offset -= member.width;
            leaves.push(Leaf {
                path,
                r#type: member.r#type.clone(),
                default: member.default.clone(),
                offset,
                width: member.width,
            });
        }
        leaves
    }
}

/// Capture a numeric member's constant initializer at the declared precision.
/// A later use of a typedef must not resolve its names in the use-site scope.
pub(in crate::ast) fn member_default(
    root: ExprId,
    ty: &Type,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    if matches!(ty.kind, TypeKind::Real | TypeKind::Shortreal) && ty.unpacked_ranges.is_empty() {
        let constant = constant_binding::bind(root, tree, session, dims)?;
        return Ok(constant.and_then(|value| {
            parameters::real_literal(
                &value,
                ty.kind,
                &tree.functions,
                &dims.const_env,
                &dims.parameter_values,
            )
        }));
    }
    // A member's type is read while its structure is bound, before the
    // member has a semantic type of its own.
    if ty.enumeration().is_some()
        || ty.is_unpacked_struct_in(&session.types)
        || ty.class_in(&session.types).is_some()
        || ty.is_chandle()
        || !matches!(
            ty.kind(),
            TypeKind::Bit
                | TypeKind::Chandle
                | TypeKind::Logic
                | TypeKind::Reg
                | TypeKind::Implicit
        )
    {
        return Err(unsupported(
            "unsupported unpacked structure member initial value type",
        ));
    }
    let shape = procedural::dimensions_from_type(ty);
    let value = expression_binding::bind_value(root, native, tree, session, dims, Some(&shape))?;
    let value = constants::substitute_expr_constants_with_parameter_literals(
        tree,
        session,
        value,
        &dims.const_env,
        &dims.parameter_values,
    );
    let shape = casts::expr_type_from_type(&tree.functions, ty, &dims.const_env)
        .ok_or_else(|| unsupported("unpacked structure member initial value type"))?;
    let types = parameter_types_from_const_env(&dims.const_env)
        .into_iter()
        .map(|(name, ty)| (name, (ty.width, ty.signed)))
        .collect();
    let Some(constant) = constant_folding::constant_with_folded_selections(
        tree,
        session,
        &value,
        &dims.const_env,
        &types,
    ) else {
        return Ok(None);
    };
    let Some(literal) = typecheck::eval_const_assignment_in_env(
        &constant,
        &*dims.const_env,
        &|name| {
            dimensions::parameter_type_from_const_env(&dims.const_env, name)
                .map(|ty| (ty.width, ty.signed))
        },
        shape.width,
    ) else {
        return Ok(None);
    };
    Ok(Some(Expr::Literal(resize_integral_literal_for_cast(
        literal,
        shape.width,
        shape.signed,
    ))))
}

/// The type of an unpacked structure with `fields`, or `None` when a member
/// type has no supported unpacked-structure representation.
pub(in crate::ast) fn native_type(
    functions: &const_functions::ConstantFunctions,
    owner: Arc<str>,
    scope: Option<Arc<str>>,
    fields: Vec<(String, Type, Option<Expr>)>,
    env: &ConstEnv,
) -> Option<Type> {
    storage_type(functions, owner, scope, fields, Vec::new(), env)
}

fn storage_type(
    functions: &const_functions::ConstantFunctions,
    owner: Arc<str>,
    scope: Option<Arc<str>>,
    fields: Vec<(String, Type, Option<Expr>)>,
    variants: Vec<String>,
    env: &ConstEnv,
) -> Option<Type> {
    let members = fields
        .into_iter()
        .map(|(name, ty, default)| {
            // A dynamic array, queue or associative array member is held by
            // its handle (7.2.1, 7.4).
            if ty.container().is_some() {
                return Some(Member {
                    name,
                    r#type: ty,
                    default,
                    width: classes::HANDLE_WIDTH,
                })
                .filter(|member| member.default.is_none());
            }
            if matches!(ty.kind, TypeKind::Real | TypeKind::Shortreal)
                && ty.unpacked_ranges.is_empty()
            {
                return Some(Member {
                    width: if ty.kind == TypeKind::Real { 64 } else { 32 },
                    name,
                    r#type: ty,
                    default,
                });
            }
            // A chandle is no packed array element (IEEE 1800-2023 6.14).
            if (ty.is_chandle() && ty.packed_ranges.len() > 1)
                // Each event member would need its own synchronization
                // object (IEEE 1800-2023 15.5).
                || ty.is_unpacked_union() && variants.is_empty() || ty.kind == TypeKind::Event
            {
                return None;
            }
            let (ty, width) = if ty.unpacked_ranges.is_empty() {
                let ty = match ty.unpacked_struct() {
                    Some(_) => ty,
                    None => packed_structs::capture_member_type(functions, ty, env)?,
                };
                let width = match ty.unpacked_struct() {
                    Some(inner) => inner.width(),
                    None => casts::expr_type_from_type(functions, &ty, env)?.width,
                };
                (ty, width)
            } else {
                // A packed tagged union stores the tag with its payload.
                // Keep that element type for checked member accesses.
                if !matches!(
                    ty.kind,
                    TypeKind::Bit
                        | TypeKind::Chandle
                        | TypeKind::Logic
                        | TypeKind::Reg
                        | TypeKind::Real
                        | TypeKind::Shortreal
                        | TypeKind::String
                        | TypeKind::Implicit
                ) || default.is_some()
                {
                    return None;
                }
                types::validate_unpacked_dimension_sizes(functions, &ty.unpacked_ranges, env)
                    .ok()?;
                let ty = ty.pattern_target(&const_functions::Environment {
                    constants: env,
                    functions,
                })?;
                let ty = if let Some(aggregate) = ty.unpacked_struct() {
                    // Each record occupies one cell of the member. Keep
                    // the declared type of each subfield for conversion
                    // at its own precision and state count.
                    if aggregate.leaves().iter().any(|leaf| {
                        leaf.r#type.container().is_some()
                            || !matches!(
                                leaf.r#type.kind,
                                TypeKind::Bit
                                    | TypeKind::Chandle
                                    | TypeKind::Logic
                                    | TypeKind::Reg
                                    | TypeKind::Implicit
                                    | TypeKind::Real
                                    | TypeKind::Shortreal
                                    | TypeKind::String
                            )
                    }) {
                        return None;
                    }
                    flat_structure_storage(ty)
                } else {
                    ty
                };
                let mut element = ty.clone();
                element.unpacked_ranges_mut().clear();
                let width = ty.unpacked_ranges.iter().try_fold(
                    casts::expr_type_from_type(functions, &element, env)?.width,
                    |width, range| {
                        let left = eval_ast_const_expr(functions, range.left(), env)?;
                        let right = eval_ast_const_expr(functions, range.right(), env)?;
                        width.checked_mul(
                            usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?,
                        )
                    },
                )?;
                (ty, width)
            };
            // An array is a single leaf. Carry the defaults of its
            // individual records with that leaf, including unknown bits.
            let default = if !ty.unpacked_ranges.is_empty()
                && let Some(record) = ty.unpacked_struct()
                && record.has_member_defaults()
            {
                Some(Expr::Literal(
                    record.default_literal(width, functions, env)?,
                ))
            } else {
                default
            };
            Some(Member {
                name,
                r#type: ty,
                default,
                width,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let width = members
        .iter()
        .try_fold(0usize, |width, member| width.checked_add(member.width))?;
    let aggregate = UnpackedStruct {
        owner,
        variants,
        members,
        naming: type_names::Naming::declared_in(scope),
    };
    let four_state = aggregate.leaves().iter().any(|leaf| {
        matches!(
            leaf.r#type.kind,
            TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
        )
    });
    let mut r#type = Type::new(if four_state {
        TypeKind::Logic
    } else {
        TypeKind::Bit
    });
    r#type.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal(width.checked_sub(1)?.to_string()),
        ConstExpr::Literal("0".into()),
    ));
    r#type.keep_structure(Some(Arc::new(aggregate)));
    Some(r#type)
}

/// Dynamic array handles live in ordinary traced leaf variables. The tag is
/// first in the flat value. Each constructor clears every inactive leaf so
/// switching variants also releases the previous array at the next collection.
const DISCRIMINANT: &str = " tagged discriminant";
pub(in crate::ast) fn tagged_storage(
    functions: &const_functions::ConstantFunctions,
    owner: Arc<str>,
    scope: Option<Arc<str>>,
    fields: Vec<(String, Type, bool)>,
    env: &ConstEnv,
) -> Option<Type> {
    let width = (usize::BITS - fields.len().checked_sub(1)?.leading_zeros()).max(1);
    let mut tag = Type::new(TypeKind::Logic);
    tag.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal((width - 1).to_string()),
        ConstExpr::Literal("0".into()),
    ));
    let variants = fields.iter().map(|(name, _, _)| name.clone()).collect();
    let storage = std::iter::once((DISCRIMINANT.to_owned(), tag, None))
        .chain(
            fields
                .into_iter()
                .filter(|(_, _, void)| !void)
                .map(|(name, ty, _)| (name, ty, None)),
        )
        .collect();
    storage_type(functions, owner, scope, storage, variants, env)
}

/// The discriminants checked when addressing a leaf stored separately from its tag.
pub(in crate::ast) fn member_tag_checks(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    dims: &PackedDimensions,
) -> Vec<Expr> {
    // A separately stored discriminant precedes the first subscript.
    // In u.Payload.rows[i].field it guards u.Payload.rows. Fields
    // below the subscript use the selected element's own layout.
    let Some(parts) = member_path_to_leaf(id, native, true) else {
        return Vec::new();
    };
    let mut path = parts[0].clone();
    let mut checks = Vec::new();
    for member in &parts[1..] {
        if let Some(aggregate) = dims
            .get(&path)
            .and_then(VariableDimensions::structure_declaration)
            && let Some(index) = aggregate.variants.iter().position(|name| name == member)
        {
            checks.push(Expr::Binary {
                left: Box::new(Expr::Ident(format!("{path}.{DISCRIMINANT}"))),
                op: BinaryOp::EqCase,
                right: Box::new(Expr::Literal(format!(
                    "{}'d{index}",
                    aggregate.members[0].width
                ))),
            });
        }
        path.push('.');
        path.push_str(member);
    }
    checks
}

/// One bit vector per element only works when all members share a
/// state representation. Keep other records in typed fields, just
/// like the elements of a dynamic array. This also keeps strings live.
pub(in crate::ast) fn record_array_storage(
    ty: Type,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
) -> Converted<Type> {
    let Some(aggregate) = ty
        .unpacked_struct()
        .filter(|_| !ty.unpacked_ranges.is_empty())
    else {
        return Ok(ty);
    };
    let leaves = aggregate.leaves();
    if flat_array_two_state(&leaves).is_some() {
        return Ok(ty);
    }
    let strings = leaves
        .iter()
        .any(|leaf| leaf.r#type.kind() == TypeKind::String);
    let basic = leaves.iter().all(|leaf| {
        leaf.r#type.container().is_none()
            && !matches!(
                leaf.r#type.kind(),
                TypeKind::Object | TypeKind::Process | TypeKind::Event
            )
    });
    if !strings && !basic {
        return Ok(ty);
    }
    let mut storage =
        (*containers::fixed_storage(&ty, table, tree, dims, "structure array")?).clone();
    storage.binding = ty.binding.clone();
    Ok(containers::of(storage))
}

/// Uniform integral records occupy a flat cell per element.
pub(in crate::ast) fn array_storage(
    ty: Type,
    tree: &AnalysisContext<'_>,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
) -> Converted<Type> {
    let aggregate = ty.unpacked_struct().expect("an unpacked structure");
    if flat_array_two_state(&aggregate.leaves()).is_some() {
        return Ok(flat_structure_storage(ty));
    }
    let ty = record_array_storage(ty, tree, table, dims)?;
    if ty.container().is_none() {
        return Err(unsupported(
            "array of unpacked structures with unsupported handles",
        ));
    }
    Ok(ty)
}

/// The common state representation of members that can share a flat
/// array element. All such members also have the same default bit.
pub(in crate::ast) fn flat_array_two_state(leaves: &[Leaf]) -> Option<bool> {
    let two_state = leaves
        .first()
        .is_some_and(|leaf| matches!(leaf.r#type.kind, TypeKind::Bit | TypeKind::Chandle));
    if leaves.iter().any(|leaf| {
        leaf.default.is_some()
            || !matches!(
                leaf.r#type.kind,
                TypeKind::Bit
                    | TypeKind::Chandle
                    | TypeKind::Logic
                    | TypeKind::Reg
                    | TypeKind::Implicit
            )
            || leaf.r#type.is_chandle()
            || leaf
                .r#type
                .unpacked_struct()
                .is_some_and(|s| s.separate_fields())
            || (matches!(leaf.r#type.kind, TypeKind::Bit | TypeKind::Chandle)) != two_state
    }) {
        return None;
    }
    Some(two_state)
}

/// The merge layout for a flat unpacked structure or a row of them.
/// Each member supplies its own default, but a mismatch defaults the
/// entire element (IEEE 1800-2023 11.4.11, Table 7-1).
pub(in crate::ast) fn conditional_record(
    record: &UnpackedStruct,
    leaves: &[Leaf],
    width: usize,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Option<crate::ir::ConditionalElement> {
    use celox_design::{ConditionalElement, ConditionalRecord, FloatPrecision};
    if !record.variants.is_empty() || width > MAX_CONSTANT_VALUE_BITS {
        return None;
    }
    let (default_value, default_mask) =
        packed_structs::record_default(record, width, &tree.functions, &dims.const_env)?;
    let mut floats = Vec::new();
    let mut four_state = false;
    for leaf in leaves {
        let ty = &leaf.r#type;
        if ty.container().is_some()
            || ty.unpacked_struct().is_some()
            || ty.plain_union_identity().is_some()
        {
            return None;
        }
        let precision = match ty.kind() {
            TypeKind::Real => FloatPrecision::F64,
            TypeKind::Shortreal => FloatPrecision::F32,
            TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit => {
                four_state = true;
                continue;
            }
            _ => continue,
        };
        if !leaf.width.is_multiple_of(precision.width()) {
            return None;
        }
        for base in (0..width).step_by(record.width()) {
            for bit in (0..leaf.width).step_by(precision.width()) {
                floats.push((base + leaf.offset + bit, precision));
            }
        }
    }
    floats.sort_unstable_by_key(|&(offset, _)| offset);
    Some(ConditionalElement::Record(Arc::new(ConditionalRecord {
        default_value,
        default_mask,
        four_state,
        floats,
    })))
}

/// Describe each field as a selection of the same flat structure value.
pub(in crate::ast) fn flat_structure_storage(ty: Type) -> Type {
    enum Job {
        Enter(Type),
        Finish(Type),
    }
    let mut jobs = vec![Job::Enter(ty)];
    let mut values = Vec::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Enter(ty) => {
                if let Some(aggregate) = ty.unpacked_struct().cloned() {
                    jobs.push(Job::Finish(ty));
                    jobs.extend(
                        aggregate
                            .members()
                            .iter()
                            .rev()
                            .map(|m| Job::Enter(m.r#type.clone())),
                    );
                } else {
                    values.push(ty);
                }
            }
            Job::Finish(mut ty) => {
                let aggregate = ty.unpacked_struct().expect("a structure");
                let count = aggregate.members().len();
                let children = values.split_off(values.len() - count);
                let mut offset = aggregate.width();
                // The storage is named as the structure is.
                let declaration = Arc::new(
                    packed_structs::AggregateDeclaration::new(aggregate.owner.clone(), None, None)
                        .named(aggregate.naming.clone()),
                );
                let members = aggregate
                    .members()
                    .iter()
                    .zip(children)
                    .map(|(member, child)| {
                        offset -= member.width;
                        packed_structs::PackedMember::storage_member(
                            declaration.clone(),
                            member.name.clone(),
                            offset,
                            child,
                        )
                    })
                    .collect();
                // The storage is of the structure type still.
                ty.reshape_keeping_declarations(|shape| shape.members = members);
                values.push(ty);
            }
        }
    }
    values.pop().expect("one structure storage type")
}

/// Convert a numeric pattern element to the IEEE encoding of its declared
/// precision for transport alongside the other structure members (6.12).
pub(in crate::ast) fn real_bits(short: bool, value: Expr) -> Expr {
    Expr::Call {
        callee: Callee::System(if short {
            SystemFunction::Shortrealtobits
        } else {
            SystemFunction::Realtobits
        }),
        args: vec![Some(value)],
        arg_order: Vec::new(),
    }
}

/// The flat value of the variable or member `name` of unpacked structure
/// type: the concatenation of its leaf variables.
/// A hierarchical array can keep the structure type of its elements.
/// Its container handle denotes the whole array (23.6, 7.4.2).
pub(in crate::ast) fn whole(name: &str, dims: &PackedDimensions) -> Option<Expr> {
    let shape = dims.get(name)?;
    if !shape.unpacked.is_empty() || shape.dpi.open.is_some() || shape.container().is_some() {
        return None;
    }
    let aggregate = shape.structure_declaration()?.clone();
    Some(Expr::Concat(
        aggregate
            .leaves()
            .iter()
            .map(|leaf| Expr::Ident(leaf.name(name)))
            .collect(),
    ))
}

/// The leaf variables that an assignment to the whole variable or member
/// `name` of unpacked structure type writes, first declared first.
pub(in crate::ast) fn targets(name: &str, dims: &PackedDimensions) -> Option<Vec<LValue>> {
    let shape = dims.get(name)?;
    if !shape.unpacked.is_empty() || shape.dpi.open.is_some() || shape.container().is_some() {
        return None;
    }
    let aggregate = shape.structure_declaration()?.clone();
    Some(
        aggregate
            .leaves()
            .iter()
            .map(|leaf| LValue::Ident(leaf.name(name)))
            .collect(),
    )
}

/// Join the leading names of a member path that select within a variable of
/// unpacked structure type: they name one of its member variables.
pub(in crate::ast) fn collapse(
    parts: &mut Vec<String>,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
) {
    if parts.len() < 2
        || !dims
            .get(&parts[0])
            .is_some_and(|shape| shape.is_unpacked_struct_in(table))
    {
        return;
    }
    let mut name = parts[0].clone();
    let mut used = 1;
    for part in &parts[1..] {
        let candidate = format!("{name}.{part}");
        if dims.get(&candidate).is_none() {
            break;
        }
        name = candidate;
        used += 1;
    }
    parts.splice(..used, [name]);
}

/// Every variable and member of unpacked structure type in a variable
/// `base` of type `aggregate`, outermost first, with its type.
pub(in crate::ast) fn aggregates(base: &str, r#type: &Type) -> Vec<(String, Type)> {
    let mut found = Vec::new();
    let mut jobs = vec![(base.to_owned(), r#type.clone())];
    while let Some((name, ty)) = jobs.pop() {
        if let Some(aggregate) = ty.unpacked_struct() {
            for member in aggregate.members.iter().rev() {
                // Array-valued members already have their own storage
                // in leaves(), including arrays of unpacked records.
                if !member.r#type.unpacked_ranges.is_empty() {
                    continue;
                }
                jobs.push((format!("{name}.{}", member.name), member.r#type.clone()));
            }
            found.push((name, ty));
        }
    }
    found
}

/// The unpacked structure type of native expression `id`, judged before it
/// is bound, or `None` when it is not a value of such a type.
pub(in crate::ast) fn native_struct(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Arc<UnpackedStruct>>> {
    let id = expression_binding::ungroup(id, native);
    if let Some((container, _)) = locators::record_iterator(id, native, dims) {
        return Ok(container.element_struct(&session.types).cloned());
    }
    let mut base = id;
    let mut indices = 0;
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(base).kind
    {
        if !matches!(dimension.kind, celox_sv_syntax::DimensionKind::Index(_)) {
            break;
        }
        indices += 1;
        base = expression_binding::ungroup(*expression, native);
    }
    if indices > 0
        && let Some(name) = expression_binding::native_name(tree, base, native)
        && let Some(shape) = dims.get(&name)
        && indices == shape.unpacked.len()
        && !shape.unpacked.is_empty()
    {
        return Ok(shape.unpacked_struct_in(&session.types).cloned());
    }
    if let Some(element) = expression_binding::fixed_array_member(id, native, tree, session, dims)
        // An array that is a member of a packed structure has packed elements.
        && element.prefix.is_empty() && element.nested.is_empty()
        && let Ok((_, ty)) = packed_structs::element_member(&element.name, &element.first.members, dims)
    {
        return Ok(ty.unpacked_struct_in(&session.types).cloned());
    }
    Ok(match &native.expression(id).kind {
        ExprKind::Name(_) | ExprKind::Member { .. } => match member_path(id, native)
            .map(|mut parts| {
                collapse(&mut parts, &session.types, dims);
                parts
            })
            .filter(|parts| parts.len() == 1)
            .and_then(|parts| {
                let shape = dims.get(&parts[0])?;
                shape
                    .unpacked
                    .is_empty()
                    .then(|| shape.unpacked_struct_in(&session.types).cloned())
                    .flatten()
            }) {
            Some(aggregate) => Some(aggregate),
            None if let Some((ty, _)) =
                containers::element_member(id, native, tree, session, dims)? =>
            {
                ty.unpacked_struct_in(&session.types).cloned()
            }
            // A class property of unpacked structure type.
            None if let Some((aggregate, _, _)) =
                expression_binding::object_aggregate_property(tree, session, id, native, dims)? =>
            {
                aggregate.r#type.unpacked_struct_in(&session.types).cloned()
            }
            // A class method called without parentheses (13.5.5).
            None if matches!(native.expression(id).kind, ExprKind::Member { .. })
                && let Some(ty) =
                    expression_binding::object_method_result(tree, session, id, native, dims)? =>
            {
                ty.unpacked_struct_in(&session.types).cloned()
            }
            // An element popped by `q.pop_front` without parentheses.
            None => containers::native_struct_element(id, native, tree, session, dims)?,
        },
        ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } => {
            let then_type = native_struct(*then_expression, native, tree, session, dims)?;
            let else_type = native_struct(*else_expression, native, tree, session, dims)?;
            then_type.filter(|then_type| {
                else_type
                    .as_ref()
                    .is_some_and(|else_type| then_type.same_type(else_type))
            })
        }
        // A typed assignment pattern, `T'{...}`.
        ExprKind::Pattern {
            target: Some(_), ..
        } if std::ptr::eq(native, tree.declarations()) => patterns::typed_shape(id, tree, dims)?
            .filter(|shape| shape.unpacked.is_empty())
            .and_then(|shape| shape.unpacked_struct_in(&session.types).cloned()),
        _ if containers::native_struct_element(id, native, tree, session, dims)?.is_some() => {
            containers::native_struct_element(id, native, tree, session, dims)?
        }
        // A method of the scope class hides a module function of its name,
        // as call binding resolves it.
        ExprKind::Call { expression, .. } => {
            match expression_binding::object_method_result(tree, session, id, native, dims)? {
                Some(ty) => ty.unpacked_struct_in(&session.types).cloned(),
                None => expression_binding::callable_name(tree, *expression, native)
                    .and_then(|name| dims.functions.get(&name))
                    .and_then(|function| function.return_type.as_ref())
                    .and_then(|ty| ty.unpacked_struct_in(&session.types).cloned()),
            }
        }
        _ => None,
    })
}

/// The unpacked structure type of native expression `id`, as its type
/// tells, or `None` when it is not a value of such a type or its type is
/// not known.
pub(in crate::ast) fn value_struct(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<semantic_types::TyId> {
    // Binary operators cannot produce an unpacked struct. Each operand
    // is checked when entered. Asking for the result type here would
    // retype every prefix of a long arithmetic expression.
    if matches!(
        native
            .expression(expression_binding::ungroup(id, native))
            .kind,
        ExprKind::Binary { .. }
    ) {
        return None;
    }
    expression_types::type_of(tree, session, id, native, dims)
        .ok()
        .filter(|ty| session.types.is_unpacked_struct(*ty))
}

/// The names of a native `a.b.c` path, or `None` for another expression.
fn member_path(id: ExprId, native: &celox_sv_syntax::Declarations) -> Option<Vec<String>> {
    member_path_to_leaf(id, native, false)
}

fn member_path_to_leaf(
    mut id: ExprId,
    native: &celox_sv_syntax::Declarations,
    before_index: bool,
) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    loop {
        match &native.expression(id).kind {
            ExprKind::Name(_) if before_index && parts.is_empty() => return None,
            ExprKind::Name(name) => {
                parts.push(instances::normalize_identifier(&name.spelling));
                break;
            }
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                parts.push(instances::normalize_identifier(&name.spelling));
                id = *expression;
            }
            ExprKind::Select { expression, .. } if before_index => {
                parts.clear();
                id = *expression;
            }
            ExprKind::Group(inner) => id = *inner,
            _ => return None,
        }
    }
    parts.reverse();
    Some(parts)
}

/// The variable that native member path `id` names when it selects within a
/// variable of unpacked structure type.
pub(in crate::ast) fn native_member(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    table: &semantic_types::TyTable,
    dims: &PackedDimensions,
) -> Option<String> {
    let mut parts = member_path(id, native)?;
    if parts.len() < 2 {
        return None;
    }
    collapse(&mut parts, table, dims);
    (parts.len() == 1).then(|| parts.pop().expect("one part"))
}

/// Check that `right` may be assigned to the variable or member `name` of
/// unpacked structure type: an assignment pattern or a value of the same
/// type (IEEE 1800-2023 6.22.3).
pub(in crate::ast) fn check_assignment(
    name: &str,
    right: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let shape = dims
        .get(name)
        .filter(|shape| shape.unpacked.is_empty())
        .ok_or_else(|| unsupported("unpacked structure target"))?;
    let target = shape_struct(shape, tree, session, dims)?
        .ok_or_else(|| unsupported("unpacked structure target"))?;
    check_value(target, right, tree.declarations(), tree, session, dims)
}

/// The unpacked structure type declared shape `shape` holds: its own type,
/// or the element type of a fixed-size array of structures (7.2, 7.4), as
/// the shape's type tells. A structure whose type cannot be formed with the
/// constants of `dims` is unsupported here.
pub(in crate::ast) fn shape_struct(
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<semantic_types::TyId>> {
    struct_of(shape, &mut session.types, &tree.functions, &dims.const_env)
}

/// [`shape_struct`] with the constants of `env`.
fn struct_of(
    shape: &VariableDimensions,
    table: &mut semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
) -> Converted<Option<semantic_types::TyId>> {
    // Every shape keeps its structure metadata until declarations bind
    // their types.
    if shape.container().is_some() {
        return Ok(None);
    }
    let metadata = shape.structure_declaration().is_some();
    let Some(mut ty) = shape.type_id(table, functions, env) else {
        return match metadata {
            true => Err(unsupported(
                "unpacked structure whose type is not formed in this scope",
            )),
            false => Ok(None),
        };
    };
    while let semantic_types::TyData::Array {
        kind: semantic_types::ArrayKind::Fixed(_),
        element,
    } = table.data(ty)
    {
        ty = *element;
    }
    let found = (table.is_unpacked_struct(ty) || table.unpacked_struct(ty).is_some()).then_some(ty);
    debug_assert_eq!(
        found.is_some(),
        metadata,
        "the type and the structure metadata of a shape disagree"
    );
    Ok(found)
}

/// Whether declared shape `shape` holds unpacked structures, as
/// [`shape_struct`] tells, or, when their type cannot be formed, as its
/// metadata does.
pub(in crate::ast) fn holds_struct(
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> bool {
    !matches!(shape_struct(shape, tree, session, dims), Ok(None))
}

/// The semantic type of a place of unpacked structure type `ty`.
pub(in crate::ast) fn type_id(
    ty: &Type,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<semantic_types::TyId> {
    semantic_types::of_type(&mut session.types, &tree.functions, ty, &dims.const_env)
        .ok_or_else(|| unsupported("unpacked structure target"))
}

/// Check that `value` is an assignment pattern or a value assignment
/// compatible with `target`, an unpacked structure type (6.22.3), by
/// [`assignments::check_assign`]. An untyped pattern takes the target's
/// type; a value whose type is not resolved is not one of the structure's.
pub(in crate::ast) fn check_value(
    target: semantic_types::TyId,
    value: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        let value = expression_binding::ungroup(value, native);
        match &native.expression(value).kind {
            ExprKind::Tagged { .. }
                if session
                    .types
                    .unpacked_struct(target)
                    .is_some_and(|s| !s.variants.is_empty()) => {}
            ExprKind::Pattern { target: None, .. } => {
                if session
                    .types
                    .unpacked_struct(target)
                    .is_some_and(|s| !s.variants.is_empty())
                {
                    return Err(AnalyzerError::UnionAssignmentPattern);
                }
            }
            ExprKind::Conditional {
                then_expression,
                else_expression,
                ..
            } => pending.extend([*else_expression, *then_expression]),
            _ if !dims.effect_values.contains_key(&value)
                && expression_types::type_of(tree, session, value, native, dims).is_err() =>
            {
                return Err(unsupported(
                    "assignment to an unpacked structure of a value that is not of its type",
                ));
            }
            _ => {}
        }
    }
    assignments::check_assign(tree, session, value, native, dims, target, || {
        "assignment to an unpacked structure".into()
    })
}

/// The nominal union type retained for an element of this shape.
pub(in crate::ast) fn union_element(
    shape: &VariableDimensions,
    table: &semantic_types::TyTable,
) -> Option<semantic_types::TyId> {
    shape
        .element_type(table)
        .filter(|&id| matches!(table.data(id), semantic_types::TyData::UnpackedUnion(_)))
}
/// The values one binding of an expression may read as whole unpacked
/// unions. An unpacked union is not integral (IEEE 1800-2023 7.3): a whole
/// value of one is assigned to a destination of its type (a variable, a
/// formal, a result), compared for equality with another value of its type
/// and chosen by a conditional. The binder checks every value it reads
/// against this list, as it does a chandle, so any other context, a
/// condition, an index, a count, an argument of a system subroutine, a
/// member of a pattern, rejects one without a check of its own.
#[derive(Default)]
pub(in crate::ast) struct UnionPermits {
    /// The native expressions that may be whole unions.
    granted: HashSet<ExprId>,
}

impl UnionPermits {
    /// Let `id` be a whole union if `granted`.
    pub(in crate::ast) fn grant_if(&mut self, granted: bool, id: ExprId) {
        if granted {
            self.granted.insert(id);
        }
    }

    /// Check value `id`, which the binder reads for a destination of shape
    /// `target`, returning whether it may be a whole union.
    #[inline(never)]
    pub(in crate::ast) fn check(
        &mut self,
        session: &mut Session,
        id: ExprId,
        target: Option<&VariableDimensions>,
        tree: &AnalysisContext<'_>,
        native: &celox_sv_syntax::Declarations,
        dims: &PackedDimensions,
    ) -> Converted<bool> {
        // A type query reads no value (20.6).
        let permitted = self.granted.contains(&id)
            || target.is_some_and(|shape| shape.is_unpacked_union() && shape.unpacked.is_empty())
            || dims.type_query;
        if !permitted
            && matches!(
                native.expression(id).kind,
                ExprKind::Name(_)
                    | ExprKind::Select { .. }
                    | ExprKind::Member { .. }
                    | ExprKind::Call { .. }
            )
            && native_union(id, native, tree, session, dims)?.is_some()
        {
            return Err(unsupported(format!(
                "unpacked union value `{}` used as a value of another type",
                native.token_text(native.expression(id).tokens).trim()
            )));
        }
        Ok(permitted)
    }

    /// Grant the operands of an equality operator, which compares two
    /// values of one union type ([`check_operands`] rejects any other).
    pub(in crate::ast) fn binary(&mut self, operator: &str, left: ExprId, right: ExprId) {
        if matches!(operator, "==" | "!=" | "===" | "!==") {
            self.granted.extend([left, right]);
        }
    }
}

/// The identity of the unpacked union type of native expression `id`,
/// judged before it is bound, or `None` when it is not a whole value of
/// such a type. A member read is an integral value, not a whole union.
/// Only dimension and type lookups are used, never binding: this runs for
/// every bound expression, including on specialization paths where the
/// fallbacks of [`native_struct`] would re-enter analysis.
pub(in crate::ast) fn native_union(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<semantic_types::TyId>> {
    if !session.types.has_unpacked_union {
        return Ok(None);
    }
    let id = expression_binding::ungroup(id, native);
    // Each fixed-array index removes one unpacked dimension. A whole
    // variable or selected element is a union once all dimensions are gone.
    let mut base = id;
    let mut indices = 0;
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(base).kind
    {
        if !matches!(dimension.kind, celox_sv_syntax::DimensionKind::Index(_)) {
            return Ok(None);
        }
        indices += 1;
        base = expression_binding::ungroup(*expression, native);
    }
    Ok(match &native.expression(base).kind {
        ExprKind::Name(_) | ExprKind::Member { .. } => {
            expression_binding::scoped_name(tree, base, native)
                .or_else(|| expression_binding::path_signal(tree, session, base, native, dims))
                .or_else(|| native_member(base, native, &session.types, dims))
                .and_then(|name| dims.get(&name))
                .filter(|shape| indices == shape.unpacked.len())
                .and_then(|shape| union_element(shape, &session.types))
                .or_else(|| {
                    // A nested member of a tagged union has a declared type
                    // in the aggregate, even when it has no signal of its own.
                    if !matches!(native.expression(base).kind, ExprKind::Member { .. }) {
                        return None;
                    }
                    let ty = expression_types::type_of(tree, session, id, native, dims).ok()?;
                    matches!(
                        session.types.data(ty),
                        semantic_types::TyData::UnpackedUnion(_)
                    )
                    .then_some(ty)
                })
        }
        ExprKind::Call { expression, .. } => {
            expression_binding::callable_name(tree, *expression, native)
                .and_then(|name| dims.functions.get(&name))
                .and_then(|function| function.return_type.as_ref())
                .and_then(|ty| ty.binding.get(&session.types))
                .and_then(|ty| session.types.unpacked_element(ty, indices))
                .filter(|&ty| {
                    matches!(
                        session.types.data(ty),
                        semantic_types::TyData::UnpackedUnion(_)
                    )
                })
        }
        _ if indices != 0 => None,
        ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } => {
            let then_owner = native_union(*then_expression, native, tree, session, dims)?;
            let else_owner = native_union(*else_expression, native, tree, session, dims)?;
            if then_owner != else_owner {
                return Err(unsupported(
                    "unpacked union in conditional operands of different types",
                ));
            }
            then_owner
        }
        ExprKind::Pattern {
            target: Some(_), ..
        } if std::ptr::eq(native, tree.declarations()) => patterns::typed_shape(id, tree, dims)?
            .filter(|shape| shape.unpacked.is_empty())
            .and_then(|shape| union_element(&shape, &session.types)),
        _ => None,
    })
}

/// Check that `value` is a value of the unpacked union type `owner`, as
/// [`check_value`] does for a structure.
pub(in crate::ast) fn check_union_value(
    owner: &semantic_types::TyId,
    value: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let value = expression_binding::ungroup(value, native);
    // Patterns and tagged constructors take their type from the destination.
    // Their binders check the target and the member payload.
    if matches!(
        native.expression(value).kind,
        ExprKind::Pattern { target: None, .. } | ExprKind::Tagged { .. }
    ) {
        return Ok(());
    }
    if let ExprKind::Conditional {
        then_expression,
        else_expression,
        ..
    } = &native.expression(value).kind
    {
        check_union_value(owner, *then_expression, native, tree, session, dims)?;
        return check_union_value(owner, *else_expression, native, tree, session, dims);
    }
    match native_union(value, native, tree, session, dims)? {
        Some(actual) if actual == *owner => Ok(()),
        _ => Err(unsupported(
            "assignment to an unpacked union of a value that is not of its type",
        )),
    }
}

/// Reject an operator applied to a whole unpacked structure or union value: only the
/// equality operators, the conditional operator and assignment take one
/// (IEEE 1800-2023 7.2, 7.3, 11.2.2).
pub(in crate::ast) fn check_operands(
    id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let operands: Vec<ExprId> = match &native.expression(id).kind {
        ExprKind::Unary { expression, .. } => vec![*expression],
        ExprKind::Binary {
            left,
            operator,
            right,
        } => {
            if matches!(operator.as_str(), "==" | "!=" | "===" | "!==") {
                let left_union = native_union(*left, native, tree, session, dims)?;
                let right_union = native_union(*right, native, tree, session, dims)?;
                if left_union.is_some() || right_union.is_some() {
                    return match (left_union, right_union) {
                        (Some(left), Some(right)) if left == right => Ok(()),
                        _ => Err(unsupported(format!(
                            "operator `{operator}` comparing an unpacked union with a value of another type"
                        ))),
                    };
                }
                let left_type = value_struct(*left, native, tree, session, dims);
                let right_type = value_struct(*right, native, tree, session, dims);
                return match (left_type, right_type) {
                    (None, None) => Ok(()),
                    (Some(left), Some(right)) if session.types.matches(left, right) => Ok(()),
                    _ => Err(unsupported(format!(
                        "operator `{operator}` comparing an unpacked structure with a value of another type"
                    ))),
                };
            }
            vec![*left, *right]
        }
        ExprKind::Concatenation(items) => items.clone(),
        ExprKind::Replication { expressions, .. } => expressions.clone(),
        ExprKind::Cast { expression, .. } => vec![*expression],
        ExprKind::Select { expression, .. } => vec![*expression],
        _ => return Ok(()),
    };
    for operand in operands {
        if let Some(source) = value_struct(operand, native, tree, session, dims) {
            // Casting an unpacked structure to its own declared type copies
            // its value, including when either name is an alias (6.24.1).
            if let ExprKind::Cast { target, .. } = native.expression(id).kind
                && let Some(cast) = expression_types::cast_type(tree, session, target, native, dims)
                && session.types.matches(source, cast)
            {
                return Ok(());
            }
            return Err(unsupported(
                "operator, select or cast applied to an unpacked structure",
            ));
        }
        if native_union(operand, native, tree, session, dims)?.is_some() {
            return Err(unsupported(
                "operator, select or cast applied to an unpacked union",
            ));
        }
    }
    Ok(())
}

/// The leaf values of a flat value `value` of type `aggregate` when it is
/// made of one part per member (a pattern or a whole variable), with nested
/// structure members split in turn; `None` otherwise.
pub(in crate::ast) fn leaf_parts(aggregate: &UnpackedStruct, value: &Expr) -> Option<Vec<Expr>> {
    let parts = flat_leaf_parts(aggregate, value)?;
    Some(
        aggregate
            .leaves()
            .iter()
            .zip(parts)
            .map(|(leaf, bits)| leaf.typed_value(bits))
            .collect(),
    )
}

fn flat_leaf_parts(aggregate: &UnpackedStruct, value: &Expr) -> Option<Vec<Expr>> {
    let Expr::Concat(parts) = value else {
        return None;
    };
    // A pattern has one part per member; descend into the parts of nested
    // structure members, so a string leaf gets its string value.
    if parts.len() == aggregate.members.len() {
        let mut leaves = Vec::new();
        for (member, part) in aggregate.members.iter().zip(parts) {
            match member
                .r#type
                .unpacked_struct()
                .filter(|_| member.r#type.unpacked_ranges.is_empty())
            {
                Some(inner) => match flat_leaf_parts(inner, part) {
                    Some(inner_parts) => leaves.extend(inner_parts),
                    // A whole variable member with one leaf is that leaf.
                    None if inner.leaves().len() == 1 => leaves.push(part.clone()),
                    None => return None,
                },
                None => leaves.push(part.clone()),
            }
        }
        return Some(leaves);
    }
    // A whole variable is one part per leaf.
    (parts.len() == aggregate.leaves().len()).then(|| parts.clone())
}

/// The record that holds a container element of type `aggregate`, or `None`
/// when the element is kept as its flat value: at most 64 bits, with no
/// handle member and members that are all 2-state or all 4-state, so the
/// container's default element is the structure's default.
pub(in crate::ast) fn record(
    functions: &const_functions::ConstantFunctions,
    aggregate: &UnpackedStruct,
    env: &ConstEnv,
) -> Converted<Option<crate::system_functions::Record>> {
    // A mailbox has no container layout to supply a missing record.
    if aggregate.has_member_defaults() {
        return Err(unsupported(
            "dynamic container of an unpacked structure with member initial values",
        ));
    }
    container_record(functions, aggregate, env)
}

pub(super) fn container_record(
    functions: &const_functions::ConstantFunctions,
    aggregate: &UnpackedStruct,
    env: &ConstEnv,
) -> Converted<Option<crate::system_functions::Record>> {
    let leaves = aggregate.stored_members()?;
    let two_state = |leaf: &&Member| {
        matches!(
            leaf.r#type.kind,
            TypeKind::Bit
                | TypeKind::Chandle
                | TypeKind::String
                | TypeKind::Object
                | TypeKind::Process
        )
    };
    let handles = leaves.iter().any(|leaf| {
        leaf.r#type.container().is_some()
            || matches!(
                leaf.r#type.kind,
                TypeKind::String | TypeKind::Object | TypeKind::Process
            )
    });
    let uniform = leaves.iter().all(two_state) || !leaves.iter().any(two_state);
    // Keep real-valued leaves in typed fields even when the structure
    // fits one word. A plain integral element would lose its precision.
    let floating = leaves
        .iter()
        .any(|leaf| matches!(leaf.r#type.kind, TypeKind::Real | TypeKind::Shortreal));
    if aggregate.width() <= 64
        && !handles
        && !floating
        && uniform
        && leaves.iter().all(|leaf| leaf.default.is_none())
    {
        return Ok(None);
    }
    let mut size = 0;
    let mut fields = Vec::new();
    for leaf in &leaves {
        let mut field = flat_field(functions, &leaf.r#type, env, size, leaf.width)?;
        field.nullable = true;
        size = field.offset + field.storage();
        fields.push(field);
    }
    Ok(Some(crate::system_functions::Record {
        size: size.max(1),
        fields,
    }))
}

/// The member at `path` of `aggregate`, with its type and the leaves it
/// covers.
pub(in crate::ast) fn member_leaves(
    aggregate: &UnpackedStruct,
    path: &[String],
) -> Option<(Type, Vec<Leaf>)> {
    let mut ty = None::<&Type>;
    let mut current = aggregate;
    for (index, name) in path.iter().enumerate() {
        let member = current.member(name)?;
        ty = Some(&member.r#type);
        if index + 1 < path.len() {
            if !member.r#type.unpacked_ranges.is_empty() {
                return None;
            }
            current = member.r#type.unpacked_struct()?;
        }
    }
    let ty = ty?.clone();
    let leaves = aggregate
        .leaves()
        .into_iter()
        .filter(|leaf| leaf.path.starts_with(path))
        .collect();
    Some((ty, leaves))
}

/// Whether a type whose semantic type in `table` is `id`, and whose
/// conversion input field tells `field`, is an unpacked structure type or
/// a fixed-size unpacked array of them (7.2, 7.4.2). Without a semantic
/// type, as the field tells.
pub(super) fn is_struct(
    id: Option<semantic_types::TyId>,
    table: &semantic_types::TyTable,
    field: bool,
) -> bool {
    // A type that cannot be formed in its scope has no semantic type; its
    // metadata tells (see `struct_of`).
    let Some(id) = id else {
        return field;
    };
    let is_struct =
        table.is_unpacked_struct(table.fixed_element(id)) || table.unpacked_struct(id).is_some();
    debug_assert_eq!(
        is_struct, field,
        "the semantic type of an unpacked structure type"
    );
    is_struct
}

/// The declaration of the unpacked structure type, or of the elements of a
/// fixed-size unpacked array of them (7.2, 7.4.2), of a type whose semantic
/// type in `table` is `id` and whose conversion input field holds `field`.
/// Without a semantic type, as the field tells (see [`is_struct`]).
pub(super) fn declaration_of<'a>(
    id: Option<semantic_types::TyId>,
    table: &'a semantic_types::TyTable,
    field: Option<&'a Arc<UnpackedStruct>>,
) -> Option<&'a Arc<UnpackedStruct>> {
    let Some(id) = id else {
        return field;
    };
    let aggregate = table.unpacked_struct(id);
    debug_assert_eq!(
        aggregate.map(|aggregate| aggregate.identity()),
        field.map(|aggregate| aggregate.identity()),
        "the declaration of an unpacked structure type"
    );
    aggregate
}

#[cfg(test)]
mod shape_struct_tests {
    use super::*;

    #[test]
    fn a_record_array_member_must_be_indexed_before_a_field_select() {
        for statement in [
            "q[0].items.tag = 5;",
            "result = q[0].items.tag;",
            "q[0].items[0].rows.tag = 5;",
            "result = q[0].items[0].rows.tag;",
        ] {
            let source = format!(
                "module Top; typedef struct {{ byte tag; int n; }} row_t;
                 typedef struct {{ byte tag; row_t rows[2]; }} item_t;
                 typedef struct {{ item_t items[2]; }} batch_t;
                 batch_t q[$]; int result; initial {statement} endmodule"
            );
            let error =
                crate::analyze_source(&source, std::path::Path::new("records.sv")).unwrap_err();
            assert!(
                matches!(error.source_error(), AnalyzerError::Unsupported(reason) if reason.contains("array")),
                "{error}"
            );
        }
    }

    #[test]
    fn array_member_elements_retain_their_assignment_rules() {
        for (target, reason) in [
            ("items[0].state[1] = 3;", "enum Top::kind_t"),
            ("items[0].ptr[1] = 42;", "chandle"),
            ("items[0].words.tag = 5;", "unindexed array"),
        ] {
            let source = format!(
                "module Top;
                 typedef enum int {{ IDLE, ACTIVE }} kind_t;
                 typedef struct packed {{ bit [2:0] tag; }} word_t;
                 typedef struct {{ kind_t state[2]; chandle ptr[2]; word_t words[2]; }} item_t;
                 item_t items[]; initial {target} endmodule"
            );
            let error =
                crate::analyze_source(&source, std::path::Path::new("fields.sv")).unwrap_err();
            assert!(error.to_string().contains(reason), "{error}");
        }
    }

    #[test]
    fn real_structure_comparisons_require_numeric_semantics() {
        let source = "module Top; typedef struct {real value;} sample;
                    sample a, b; wire equal = a == b; endmodule";
        crate::analyze_source(source, std::path::Path::new("real.sv")).unwrap();
        let source = "module Top; typedef struct {real value;} sample;
                    sample q[$], r[$]; bit equal; initial equal = q === r; endmodule";
        crate::analyze_source(source, std::path::Path::new("real.sv")).unwrap();
    }

    /// Structure `S` of one bit member `a` with initial value `default`.
    fn one_bit(default: Option<Expr>) -> Arc<UnpackedStruct> {
        Arc::new(UnpackedStruct {
            owner: "S".into(),
            variants: Vec::new(),
            naming: type_names::Naming::default(),
            members: vec![Member {
                name: "a".into(),
                r#type: Type::new(TypeKind::Bit),
                default,
                width: 1,
            }],
        })
    }

    #[test]
    fn declarations_of_other_structures_or_enumerations_are_other_declarations() {
        // Two structure or enumeration declarations of the same members are
        // types of their own (IEEE 1800-2023 6.22.1), so a shape that keeps
        // the other one is another declaration, which signature publication
        // must publish, though the shapes are alike.
        let mut ty = Type::new(TypeKind::Bit);
        ty.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("0".into()),
            ConstExpr::Literal("0".into()),
        ));
        let bits = procedural::dimensions_from_type(&ty).clone_shape();
        let structure = |owner: &str| {
            let mut shape = VariableDimensions::new(bits.clone());
            shape.keep_structure(Some(Arc::new(UnpackedStruct {
                owner: owner.into(),
                ..(*one_bit(None)).clone()
            })));
            shape
        };
        assert!(structure("S").same_declaration(&structure("S")));
        assert!(!structure("S").same_declaration(&structure("T")));
        let enumeration = |name: &str| {
            VariableDimensions::new(bits.clone()).with_enumeration(
                semantic_types::EnumBinding::new(semantic_types::EnumDeclaration {
                    exact: None,
                    name: Some(name.into()),
                    named: true,
                    scope: None,
                    typename: None,
                    domain: None,
                    dims: 1,
                }),
            )
        };
        assert!(enumeration("e_t").same_declaration(&enumeration("e_t")));
        assert!(!enumeration("e_t").same_declaration(&enumeration("f_t")));
    }

    #[test]
    fn shapes_of_a_structure_are_not_those_of_its_bits() {
        // A shape that keeps an unpacked structure type (IEEE 1800-2023 7.2)
        // is not of a bit vector of its width (6.22.2): the closed-shape
        // cache, which keys on the shape, does not give it the type of a bit
        // vector typed before it.
        let mut ty = Type::new(TypeKind::Bit);
        ty.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("0".into()),
            ConstExpr::Literal("0".into()),
        ));
        let bits = VariableDimensions::new(VariableShape {
            declared: type_names::Declared::default(),
            ..procedural::dimensions_from_type(&ty).clone_shape()
        });
        let mut structure = VariableDimensions::new(bits.clone_shape());
        structure.keep_structure(Some(one_bit(None)));
        let mut table = semantic_types::TyTable::default();
        let functions = const_functions::ConstantFunctions::default();
        let env = ConstEnv::default();
        let bits = bits.type_id(&mut table, &functions, &env).unwrap();
        let structure = structure.type_id(&mut table, &functions, &env).unwrap();
        assert_ne!(bits, structure);
        assert!(table.is_unpacked_struct(structure));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "one declaration of unpacked structure type")]
    fn one_structure_type_with_two_layouts_is_caught() {
        let mut table = semantic_types::TyTable::default();
        let bit = table.intern(semantic_types::TyData::Packed(semantic_types::Packed {
            element: semantic_types::PackedElement::Bits,
            four_state: false,
            signed: false,
            signed_element_depth: None,
            dims: Box::new([]),
            keyword: None,
        }));
        let decl = table.declare("S", None);
        let id = table.intern(semantic_types::TyData::UnpackedStruct(
            semantic_types::Decl::Aggregate {
                decl,
                members: Arc::new([("a".into(), bit)]),
            },
        ));
        table.record_struct(id, &one_bit(None));
        table.record_struct(id, &one_bit(Some(Expr::Literal("1'b1".into()))));
    }

    /// `[N-1:0]`, a range that names `N`.
    fn symbolic_range() -> UnpackedRange {
        UnpackedRange::new(
            ConstExpr::Binary {
                left: Box::new(ConstExpr::Ident("N".into())),
                op: BinaryOp::Sub,
                right: Box::new(ConstExpr::Literal("1".into())),
            },
            ConstExpr::Literal("0".into()),
        )
    }

    #[test]
    fn structures_whose_type_is_not_formed_are_unsupported() {
        // `S items[N]` where the scope has no `N`: a structure, but no
        // type to check a value against.
        let mut ty = Type::new(TypeKind::Bit);
        ty.unpacked_ranges_mut().push(symbolic_range());
        ty.keep_structure(Some(Arc::new(UnpackedStruct {
            owner: "S".into(),
            variants: Vec::new(),
            naming: type_names::Naming::default(),
            members: vec![Member {
                name: "a".into(),
                r#type: Type::new(TypeKind::Bit),
                default: None,
                width: 1,
            }],
        })));
        let shape = procedural::dimensions_from_type(&ty);
        let functions = const_functions::ConstantFunctions::default();
        let mut table = semantic_types::TyTable::default();
        assert!(
            shape
                .type_id(&mut table, &functions, &ConstEnv::default())
                .is_none()
        );
        let error = struct_of(&shape, &mut table, &functions, &ConstEnv::default())
            .unwrap_err()
            .to_string();
        assert!(error.contains("not formed in this scope"), "{error}");
        let env = ConstEnv::from_iter([("N".into(), 2)]);
        assert!(
            struct_of(&shape, &mut table, &functions, &env)
                .unwrap()
                .is_some()
        );
        // A vector is no structure, formed or not.
        let mut vector = Type::new(TypeKind::Bit);
        vector.unpacked_ranges.push(symbolic_range());
        let vector = procedural::dimensions_from_type(&vector);
        assert!(
            struct_of(&vector, &mut table, &functions, &ConstEnv::default())
                .unwrap()
                .is_none()
        );
    }
}
