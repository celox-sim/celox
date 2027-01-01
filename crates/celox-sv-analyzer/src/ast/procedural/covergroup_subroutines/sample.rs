//! `N::$sample` of a covergroup type (IEEE 1800-2023 19.5, 19.8).
//!
//! In declaration order it evaluates the guard and then the value of each
//! coverpoint into a variable, and with the value the guards of its bins
//! and the `with` filters that a sample evaluates (19.5.1, 19.5.1.1). Only
//! then it hands the values to the heap, in calls that nothing of the
//! design runs between, so that a function of a coverpoint expression may
//! sample too (19.5). A sample that hits an illegal bin is reported as an
//! error (19.5.6).

use super::*;
use celox_sv_syntax::{CoverpointItem, CrossItem, TypeId};

/// The names of the formals `formals` that the coverpoint expressions, the
/// guards of the coverpoints and of their bins, and the coverpoint types
/// of `bound` use.
fn names_read(site: &Site<'_>, bound: &covergroups::Bound, formals: &[Formal]) -> HashSet<String> {
    let native = site.tree.declarations();
    let mut read = HashSet::default();
    if formals.is_empty() {
        return read;
    }
    let mut note = |name: String| {
        if formals.iter().any(|formal| formal.name == name) {
            read.insert(name);
        }
    };
    for root in &bound.sampled {
        for (name, _) in covergroups::variable_names(native, *root) {
            note(name);
        }
    }
    // The type of a coverpoint may name one too, as in
    // `bit [$bits(v)-1:0]`.
    for ty in &bound.types {
        let tokens = native.data_type(*ty).tokens;
        for id in site.tree.spans().covergroup_bound.0.within(&[tokens]) {
            let expression = native.expression(id);
            if (tokens.start..tokens.end).contains(&expression.tokens.start)
                && let ExprKind::Name(name) = &expression.kind
            {
                note(instances::normalize_identifier(&name.spelling));
            }
        }
    }
    read
}

/// The variable of the handle of the instance: `first` itself, or for an
/// embedded covergroup the property of object `first` that holds it
/// (19.4), which `body` reads.
fn instance(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    first: String,
    handle: &Type,
    body: &mut Vec<Stmt>,
) -> Converted<String> {
    let model = site.model;
    let Some(class) = site.class else {
        return Ok(first);
    };
    let property = class
        .properties
        .iter()
        .rev()
        .find(|property| {
            Some(&property.owner) == model.owner.as_ref() && property.name == model.identifier
        })
        .ok_or_else(|| {
            unsupported(format!(
                "covergroup `{}` has no property in its class",
                model.display
            ))
        })?;
    let instance = builder.declare(HANDLE, handle.clone());
    body.push(assign(
        &instance,
        expression_binding::objects::load(property, Expr::Ident(first)),
    ));
    Ok(instance)
}

/// The input arguments of the covergroup that an instance keeps for its
/// samples (19.3), as `N::$sample` reads them back.
#[derive(Default)]
struct Kept {
    stored: Vec<(usize, Stored)>,
    /// The next slot of the record of the instance and the next offset in
    /// its object.
    slot: u32,
    offset: u32,
}

/// A slot stores either an integral value or all the bits of a fixed
/// numeric array. Array assignment between different bounds has already
/// put the elements in the formal's declaration order (7.6).
fn slot_shape(builder: &BodyBuilder<'_, '_, '_>, formal: &Formal) -> Option<(u32, bool)> {
    let ty = &formal.r#type;
    let (bits, signed) = if ty.unpacked_ranges.is_empty() {
        let shape =
            casts::expr_type_from_type(&builder.tree.functions, ty, &builder.dims.const_env)?;
        (shape.width, shape.signed)
    } else {
        let array = array_compatibility::unpacked_array_sizes(
            &builder.tree.functions,
            builder.dims.get(&formal.name)?,
            &builder.dims,
        )?;
        let element = match ty.kind() {
            TypeKind::Real => 64,
            TypeKind::Shortreal => 32,
            _ => array.element_width,
        };
        let bits = array
            .dims
            .into_iter()
            .try_fold(element, usize::checked_mul)?;
        (bits, false)
    };
    let width = u32::try_from(bits).ok().filter(|&n| n > 0)?;
    Some((width, signed))
}

/// Keep the arguments of the covergroup named in `read` that `kept` has not
/// yet: instance `cg` keeps them at its construction (19.3), and `loads`
/// reads them back into variables of their names. These are declared with
/// the arguments of `sample`, so that a name finds them before the members
/// of the class and the names of the scope (19.8.1).
fn stored_formals(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    cg: &Expr,
    read: &HashSet<String>,
    kept: &mut Kept,
    loads: &mut Vec<Stmt>,
) -> Converted<()> {
    let model = site.model;
    for (index, formal) in model.new_formals.iter().enumerate() {
        // A `ref` formal is one of `N::$sample` itself, which reads the
        // variable at each sample (19.3).
        if formal.direction.is_reference()
            || !read.contains(&formal.name)
            || kept.stored.iter().any(|(stored, _)| *stored == index)
        {
            continue;
        }
        let ty = &formal.r#type;
        let local = builder.declare(&formal.name, ty.clone());
        let stored = match ty.kind() {
            TypeKind::String | TypeKind::Object | TypeKind::Real | TypeKind::Shortreal
                if ty.unpacked_ranges.is_empty() =>
            {
                let field = classes::field(
                    &builder.tree.functions,
                    ty,
                    &builder.dims.const_env,
                    kept.offset,
                )?;
                kept.offset = field.offset + field.bytes().next_multiple_of(8);
                loads.push(assign(
                    &local,
                    classes::object_call(ObjectOp::Load(field), vec![cg.clone()]),
                ));
                Stored::Field(field)
            }
            TypeKind::Bit
            | TypeKind::Logic
            | TypeKind::Reg
            | TypeKind::Implicit
            | TypeKind::Real
            | TypeKind::Shortreal => {
                let (width, signed) = slot_shape(builder, formal)
                    .ok_or_else(|| unsupported("covergroup argument type"))?;
                let four_state = !matches!(
                    ty.kind(),
                    TypeKind::Bit | TypeKind::Real | TypeKind::Shortreal
                );
                let slot = kept.slot;
                kept.slot += 1;
                loads.push(assign(
                    &local,
                    coverage(
                        CoverageOp::Formal {
                            slot,
                            width,
                            signed,
                            four_state,
                        },
                        vec![cg.clone()],
                    ),
                ));
                Stored::Slot {
                    slot,
                    width,
                    signed,
                }
            }
            _ => {
                return Err(unsupported(format!(
                    "covergroup argument `{}` of a type that is not integral, a string or a class, read at a sample (IEEE 1800-2023 19.3)",
                    formal.name
                )));
            }
        };
        kept.stored.push((index, stored));
    }
    Ok(())
}

/// A coverpoint in `N::$sample`: the variable of its value, the variable
/// that tells whether its guard held, if it has one, its type, and the
/// variables of its predicate bits, the lowest first.
struct Point {
    value: String,
    guard: Option<String>,
    width: u32,
    signed: bool,
    float: Option<heap::RealKind>,
    predicates: Vec<String>,
}

/// The type of the coverpoint of expression `expression` named `name`: the
/// type `data_type` it declares, which its expression is then assigned to,
/// else the type of its expression (19.5).
fn point_type(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    expression: ExprId,
    data_type: Option<TypeId>,
    name: &str,
) -> Converted<(heap::PointType, Option<Type>)> {
    let model = site.model;
    let native = site.tree.declarations();
    let declared = match data_type {
        Some(data_type) => {
            let ty = type_binding::bind(data_type, &builder.tree, builder.session, &builder.dims)?
                .ok_or_else(|| unsupported("covergroup coverpoint type"))?;
            builder.covergroup_assignable(expression, &ty, || format!("coverpoint `{name}`"))?;
            Some(ty)
        }
        None => None,
    };
    let ty = match &declared {
        Some(ty) => semantic_types::of_type(
            &mut builder.session.types,
            &builder.tree.functions,
            ty,
            &builder.dims.const_env,
        )
        .ok_or_else(|| unsupported("covergroup coverpoint type"))?,
        None => match expression_types::type_of(
            &builder.tree,
            builder.session,
            expression,
            native,
            &builder.dims,
        ) {
            Ok(ty) => ty,
            // A hierarchical name that the body of an interface does not
            // declare is resolved by the scope that binds the instance
            // (IEEE 1800-2023 23.8). Prefer a diagnostic from binding the
            // value there when resolution fails.
            Err(error) => match builder.covergroup_value(expression, None) {
                Err(found) => return Err(found),
                Ok(_) => return Err(error),
            },
        },
    };
    let packed = match builder.session.types.data(ty) {
        semantic_types::TyData::Packed(packed) => packed.clone(),
        semantic_types::TyData::Real => {
            return Ok((
                heap::PointType {
                    width: 64,
                    signed: false,
                    four_state: false,
                    members: Vec::new(),
                    real: Some(heap::RealKind::Real),
                },
                declared,
            ));
        }
        semantic_types::TyData::Shortreal => {
            return Ok((
                heap::PointType {
                    width: 32,
                    signed: false,
                    four_state: false,
                    members: Vec::new(),
                    real: Some(heap::RealKind::Shortreal),
                },
                declared,
            ));
        }
        _ => {
            return Err(invalid(format!(
                "coverpoint `{name}` of covergroup `{}` is not of an integral type (IEEE 1800-2023 19.5)",
                model.display
            )));
        }
    };
    let width = u32::try_from(packed.bits())
        .ok()
        .filter(|width| *width != 0)
        .ok_or_else(|| unsupported("covergroup coverpoint of this many bits"))?;
    let value_type = heap::ValueType::integral(width, packed.signed);
    // Keep both planes. Automatic bins exclude X/Z (19.5.3) and must
    // not count the value bits of such a member as another enumerator.
    let members = match &packed.element {
        semantic_types::PackedElement::Enum {
            decl,
            array_dims: 0,
        } => {
            let types = &builder.session.types;
            if let Some(domain) = types.enum_domain(ty) {
                domain
                    .members
                    .iter()
                    .map(|member| {
                        (
                            member.name.clone(),
                            constant(
                                crate::typecheck::IntegralLiteral {
                                    width: 128,
                                    signed: true,
                                    value: num_bigint::BigUint::from(member.value as u128),
                                    mask: num_bigint::BigUint::from(member.mask),
                                },
                                Some(value_type),
                            ),
                        )
                    })
                    .collect()
            } else if let Some(exact) = types.exact_enum(decl) {
                exact
                    .members
                    .iter()
                    .map(|(name, index)| {
                        let word = &exact.words[*index];
                        (
                            name.clone(),
                            heap::Constant {
                                ty: value_type,
                                value: word.value.clone(),
                                mask: word.mask.clone(),
                            },
                        )
                    })
                    .collect()
            } else {
                return Err(unsupported(
                    "covergroup coverpoint of an enumeration whose members have no known values (IEEE 1800-2023 19.5.3)",
                ));
            }
        }
        _ => Vec::new(),
    };
    Ok((
        heap::PointType {
            width,
            signed: packed.signed,
            four_state: packed.four_state,
            members,
            real: None,
        },
        declared,
    ))
}

/// What `N::$sample` knows of a coverpoint before it evaluates it.
struct Typed<'x> {
    expression: ExprId,
    /// The guard of the coverpoint.
    iff: Option<ExprId>,
    /// The bin declarations and options: none for the coverpoint of a
    /// variable that a cross crosses (19.6).
    items: &'x [CoverpointItem],
    descriptor: heap::PointDescriptor,
    /// The type the coverpoint declares.
    declared: Option<Type>,
    /// The predicate bits of its bin declarations.
    bits: Vec<BinBits>,
}

impl Typed<'_> {
    /// The type of the variable of the value.
    fn local(&self) -> Type {
        let ty = &self.descriptor.ty;
        self.declared.clone().unwrap_or_else(|| match ty.real {
            Some(heap::RealKind::Real) => {
                type_binding::builtin_type("real", None).expect("builtin real type")
            }
            Some(heap::RealKind::Shortreal) => {
                type_binding::builtin_type("shortreal", None).expect("builtin shortreal type")
            }
            None => packed_type(ty.width, ty.signed, ty.four_state),
        })
    }

    fn bins(&self) -> impl Iterator<Item = &Bins> {
        self.items.iter().filter_map(|item| match item {
            CoverpointItem::Bins(bins) => Some(bins),
            CoverpointItem::Option(_) => None,
        })
    }
}

/// Coverpoint `coverpoint`, item `item` of the type, with its name, its
/// type and the predicate bits of its bins: a bit for each guard of a bin
/// (19.5.1) and for each `with` filter that a sample evaluates (19.5.1.1),
/// in declaration order.
fn typed<'x>(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    coverpoint: &'x celox_sv_syntax::Coverpoint,
    item: usize,
) -> Converted<Typed<'x>> {
    let native = site.tree.declarations();
    let (name, generated) = covergroups::point_name(native, coverpoint, item);
    let (ty, declared) = point_type(
        site,
        builder,
        coverpoint.expression,
        coverpoint.data_type,
        &name,
    )?;
    let mut descriptor = heap::PointDescriptor::new(name, ty);
    descriptor.generated_name = generated;
    let mut point = Typed {
        expression: coverpoint.expression,
        iff: coverpoint.iff,
        items: &coverpoint.items,
        descriptor,
        declared,
        bits: Vec::new(),
    };
    let mut next = 0;
    let mut bit = || {
        next += 1;
        next - 1
    };
    let bits = point
        .bins()
        .map(|bins| BinBits {
            iff: bins.iff.map(|_| bit()),
            filter: filtered_at_each_sample(site, builder, bins, &point.descriptor.ty)
                .then(&mut bit),
        })
        .collect();
    point.bits = bits;
    point.descriptor.predicates = next;
    Ok(point)
}

/// The coverpoint of variable `name`, item `item` of the type, that a cross
/// crosses, written as the cross item `expression` (19.6): "as if it had
/// been created by the statement `coverpoint V;`". The cross item is the
/// identifier of a variable, "only for integral variables, not for real
/// variables"; a constant is none.
fn implicit<'x>(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    name: &str,
    expression: ExprId,
) -> Converted<Typed<'x>> {
    let model = site.model;
    let native = site.tree.declarations();
    let not_a_variable = || {
        invalid(format!(
            "a cross of covergroup `{}` crosses `{name}`, which is neither a coverpoint nor a variable (IEEE 1800-2023 19.6)",
            model.display
        ))
    };
    // Whether the name binds to nothing a sample may read: no argument or
    // local, no member of the class of an embedded covergroup, nothing of
    // the scope, such as the label of a coverpoint of another covergroup
    // (19.6: "Attempts to cross items from different coverage groups shall
    // result in a compiler error"). A name that is declared but that the
    // analysis cannot type stays a rejection of what it does not support.
    let undeclared = |builder: &BodyBuilder<'_, '_, '_>| {
        builder.names.lookup(name).is_none()
            && builder.dims.get(name).is_none()
            && !super::construct::declared_constant(&builder.dims, name)
            && !builder.dims.class_static_members.contains(name)
            && site.class.is_none_or(|class| {
                class.property(name).is_none()
                    && class.aggregate(name).is_none()
                    && class.method(name).is_none()
            })
    };
    // The name of a function, which may be called without parentheses, is
    // no value of its own.
    let value = match builder.covergroup_value(expression, None) {
        Ok(value) => value,
        Err(_) if builder.dims.subroutine_directions.contains_key(name) || undeclared(builder) => {
            return Err(not_a_variable());
        }
        Err(error) => return Err(error),
    };
    // A constant, or a function called without parentheses.
    if matches!(
        value,
        Expr::Literal(_)
            | Expr::Call {
                callee: Callee::Subroutine(_),
                ..
            }
    ) || builder.covergroup_constant(&value).is_some()
        || builder.covergroup_is_real_constant(expression)
    {
        return Err(not_a_variable());
    }
    let ty = match expression_types::type_of(
        &builder.tree,
        builder.session,
        expression,
        native,
        &builder.dims,
    ) {
        Ok(ty) => ty,
        Err(_) if builder.dims.subroutine_directions.contains_key(name) || undeclared(builder) => {
            return Err(not_a_variable());
        }
        Err(error) => return Err(error),
    };
    match builder.session.types.data(ty) {
        semantic_types::TyData::Packed(_) => {}
        semantic_types::TyData::Real | semantic_types::TyData::Shortreal => {
            return Err(invalid(format!(
                "a cross of covergroup `{}` crosses the real variable `{name}`: a cross shall not directly include a real variable (IEEE 1800-2023 19.6)",
                model.display
            )));
        }
        _ => {
            return Err(invalid(format!(
                "a cross of covergroup `{}` crosses `{name}`, which is not of an integral type: a cross item is a variable only of an integral one (IEEE 1800-2023 19.6)",
                model.display
            )));
        }
    }
    let (ty, declared) = point_type(site, builder, expression, None, name)?;
    Ok(Typed {
        expression,
        iff: None,
        items: &[],
        descriptor: heap::PointDescriptor::new(name, ty),
        declared,
        bits: Vec::new(),
    })
}

/// Whether `condition` holds, in the variable `predicate`: an x or z is
/// not true (12.4).
fn holds(predicate: &str, condition: Expr) -> Stmt {
    Stmt::If {
        condition,
        then_body: vec![assign(predicate, Expr::Literal("1'b1".into()))],
        else_body: vec![assign(predicate, Expr::Literal("1'b0".into()))],
    }
}

/// Coverpoint `typed`, item `item` of the type: `sampling` evaluates its
/// guard and, where that holds, its expression and with it the predicates
/// of its bins. Nothing of a coverpoint whose guard is false is evaluated.
fn point(
    builder: &mut BodyBuilder<'_, '_, '_>,
    typed: &Typed<'_>,
    item: usize,
    sampling: &mut Vec<Stmt>,
) -> Converted<Point> {
    let ty = &typed.descriptor.ty;
    let guard = typed.iff.map(|iff| builder.native_value(iff)).transpose()?;
    let mut value = builder.covergroup_value(typed.expression, typed.declared.as_ref())?;
    builder.rename_expr(&mut value);
    let local = builder.declare(&format!("$point{item}"), typed.local());
    let mut evaluate = vec![assign(&local, value)];
    let mut predicates = Vec::new();
    let mut predicate =
        |builder: &mut BodyBuilder<'_, '_, '_>, evaluate: &mut Vec<Stmt>, condition: Expr| {
            let predicate = builder.declare(
                &format!("$predicate{item}_{}", predicates.len()),
                packed_type(1, false, false),
            );
            evaluate.push(holds(&predicate, condition));
            predicates.push(predicate);
        };
    for (bins, bits) in typed.bins().zip(&typed.bits) {
        if let Some(iff) = bins.iff {
            let condition = builder.native_value(iff)?;
            predicate(builder, &mut evaluate, condition);
        }
        if bits.filter.is_some()
            && let Some(with) = covergroups::filter(bins)
        {
            // `item` is the sampled value in the expression (19.5.1.1),
            // and names nothing outside it.
            builder.push_scope();
            let named = builder.declare(covergroups::ITEM, typed.local());
            let condition = builder.native_value(with);
            builder.pop_scope();
            evaluate.push(assign(&named, Expr::Ident(local.clone())));
            predicate(builder, &mut evaluate, condition?);
        }
    }
    let guard = match guard {
        Some(condition) => {
            let guard = builder.declare(&format!("$guard{item}"), packed_type(1, false, false));
            sampling.push(assign(&guard, Expr::Literal("1'b0".into())));
            let mut then_body = vec![assign(&guard, Expr::Literal("1'b1".into()))];
            then_body.extend(evaluate);
            sampling.push(Stmt::If {
                condition,
                then_body,
                else_body: Vec::new(),
            });
            Some(guard)
        }
        None => {
            sampling.extend(evaluate);
            None
        }
    };
    Ok(Point {
        value: local,
        guard,
        width: ty.width,
        signed: ty.signed,
        float: ty.real,
        predicates,
    })
}

/// The calls that hand the values of `points` of instance `cg` to the
/// heap. Coverpoints that follow each other share a call while their values
/// fit 64 bits, with a bit for each that tells whether its guard held where
/// one of them has a guard; a coverpoint of more than 64 bits or of a real
/// type has a call of its own. The predicate bits of a coverpoint follow in
/// a call of its own, which a coverpoint whose guard is false does not make.
fn hand_over(points: &[Point], cg: &Expr) -> Vec<Stmt> {
    // A concatenation lists the highest bits first.
    let concat = |mut parts: Vec<Expr>| {
        if parts.len() == 1 {
            parts.remove(0)
        } else {
            parts.reverse();
            Expr::Concat(parts)
        }
    };
    let mut calls = Vec::new();
    let mut next = 0;
    while next < points.len() {
        let point = &points[next];
        if point.width > 64 || point.float.is_some() {
            let call = Stmt::Eval(coverage(
                CoverageOp::Point {
                    item: next as u32 + 1,
                    width: point.width,
                    signed: point.signed,
                    float: point.float,
                },
                vec![cg.clone(), Expr::Ident(point.value.clone())],
            ));
            calls.push(match &point.guard {
                Some(guard) => Stmt::If {
                    condition: Expr::Ident(guard.clone()),
                    then_body: vec![call],
                    else_body: Vec::new(),
                },
                None => call,
            });
            next += 1;
            continue;
        }
        let first = next;
        let mut width = 0;
        while next < points.len()
            && points[next].float.is_none()
            && points[next].width <= 64 - width
        {
            width += points[next].width;
            next += 1;
        }
        let pack = &points[first..next];
        let mut args = vec![
            cg.clone(),
            concat(
                pack.iter()
                    .map(|point| Expr::Ident(point.value.clone()))
                    .collect(),
            ),
        ];
        if pack.iter().any(|point| point.guard.is_some()) {
            args.push(concat(
                pack.iter()
                    .map(|point| match &point.guard {
                        Some(guard) => Expr::Ident(guard.clone()),
                        None => Expr::Literal("1'b1".into()),
                    })
                    .collect(),
            ));
        }
        calls.push(Stmt::Eval(coverage(
            CoverageOp::Points {
                first: first as u32 + 1,
                count: (next - first) as u32,
                width,
            },
            args,
        )));
    }
    for (index, point) in points.iter().enumerate() {
        if point.predicates.is_empty() {
            continue;
        }
        let call = Stmt::Eval(coverage(
            CoverageOp::Predicates {
                item: index as u32 + 1,
                count: point.predicates.len() as u32,
            },
            vec![
                cg.clone(),
                concat(
                    point
                        .predicates
                        .iter()
                        .map(|predicate| Expr::Ident(predicate.clone()))
                        .collect(),
                ),
            ],
        ));
        calls.push(match &point.guard {
            Some(guard) => Stmt::If {
                condition: Expr::Ident(guard.clone()),
                then_body: vec![call],
                else_body: Vec::new(),
            },
            None => call,
        });
    }
    calls
}

/// The body of `N::$sample` of the type of `site`, from `first`, the
/// object or the handle, and what it found of the type.
pub(super) fn body(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    first: String,
    handle: &Type,
) -> Converted<(Vec<Stmt>, Sampled)> {
    let model = site.model;
    let native = site.tree.declarations();
    let mut body = Vec::new();
    let cg = Expr::Ident(instance(site, builder, first, handle, &mut body)?);
    // What runs when the instance samples: it reads the arguments it kept,
    // evaluates the coverpoints and hands their values over.
    let mut loads = Vec::new();
    let mut kept = Kept {
        offset: if site.class.is_some() { 8 } else { 0 },
        ..Kept::default()
    };
    // Event inputs live at fixed offsets so a sampler can take its
    // snapshot without binding the coverpoint expressions again.
    for &(index, field) in &model.event_inputs {
        kept.offset = field.offset + field.storage().next_multiple_of(8);
        kept.stored.push((index, Stored::Field(field)));
        let formal = &model.new_formals[index];
        let local = builder.declare(&formal.name, formal.r#type.clone());
        loads.push(assign(
            &local,
            classes::object_call(ObjectOp::Load(field), vec![cg.clone()]),
        ));
    }
    let bound = covergroups::Bound::of(native, site.declaration());
    let read = names_read(site, &bound, &model.new_formals);
    stored_formals(site, builder, &cg, &read, &mut kept, &mut loads)?;
    let layout = covergroups::Layout::of_with_hidden(
        native,
        site.declaration(),
        &model.hidden_points,
        &model.cross_bindings,
    );
    let mut typed_points = Vec::new();
    let mut point_owners: Vec<Option<&str>> = Vec::new();
    for (index, coverpoint) in layout.declared.iter().enumerate() {
        let owner = site.item_owner(layout.declared_item_indices[index]);
        point_owners.push(owner);
        typed_points.push(site.with_owner_scope(builder, owner, |scoped, builder| {
            typed(scoped, builder, coverpoint, index + 1)
        })?);
    }
    for (imp_idx, (name, expression)) in layout.implicit.iter().enumerate() {
        let owner = site.item_owner(layout.implicit_item_indices[imp_idx]);
        point_owners.push(owner);
        typed_points.push(site.with_owner_scope(builder, owner, |scoped, builder| {
            implicit(scoped, builder, name, *expression)
        })?);
    }
    // A `with` filter that a sample evaluates reads the arguments too.
    let mut read = HashSet::default();
    for point in &typed_points {
        for (bins, bits) in point.bins().zip(&point.bits) {
            if bits.filter.is_some()
                && let Some(with) = covergroups::filter(bins)
            {
                read.extend(
                    covergroups::variable_names(native, with)
                        .into_iter()
                        .map(|(name, _)| name)
                        .filter(|name| name != covergroups::ITEM),
                );
            }
        }
    }
    stored_formals(site, builder, &cg, &read, &mut kept, &mut loads)?;
    let mut sampling = loads;
    let mut points = Vec::new();
    for (index, (typed, &owner)) in typed_points.iter().zip(&point_owners).enumerate() {
        points.push(site.with_owner_scope(builder, owner, |scoped, builder| {
            let start = sampling.len();
            let pt = point(builder, typed, index + 1, &mut sampling)?;
            scoped.substitute_owner_stmts(builder, &mut sampling[start..]);
            Ok(pt)
        })?);
    }
    // The guards of the crosses and of their bins, after the coverpoints
    // (19.6). Those of the bins are evaluated where that of the cross
    // holds: a sample that fails it is none of the cross.
    let mut crosses = Vec::new();
    let mut cross_calls = Vec::new();
    for (index, (cross, _)) in layout.crosses.iter().enumerate() {
        let bits = CrossBits::of(cross);
        if bits.count != 0 {
            let item = points.len() + 1 + index;
            let predicates = (0..bits.count)
                .map(|bit| {
                    let predicate = builder.declare(
                        &format!("$predicate{item}_{bit}"),
                        packed_type(1, false, false),
                    );
                    sampling.push(assign(&predicate, Expr::Literal("1'b0".into())));
                    predicate
                })
                .collect::<Vec<_>>();
            let cross_owner = site.item_owner(layout.cross_item_indices[index]);
            site.with_owner_scope(builder, cross_owner, |scoped, builder| {
                let start = sampling.len();
                let mut guarded = Vec::new();
                let declared_bins = cross.body_items.iter().filter_map(|item| match item {
                    CrossItem::Bins(bins) => Some(bins),
                    _ => None,
                });
                for (bins, bit) in declared_bins.zip(&bits.bins) {
                    if let (Some(iff), Some(bit)) = (bins.iff, bit) {
                        let condition = builder.native_value(iff)?;
                        guarded.push(holds(&predicates[*bit as usize], condition));
                    }
                }
                match (cross.iff, bits.iff) {
                    (Some(iff), Some(bit)) => {
                        let condition = builder.native_value(iff)?;
                        let mut then_body = vec![assign(
                            &predicates[bit as usize],
                            Expr::Literal("1'b1".into()),
                        )];
                        then_body.extend(guarded);
                        sampling.push(Stmt::If {
                            condition,
                            then_body,
                            else_body: Vec::new(),
                        });
                    }
                    _ => sampling.extend(guarded),
                }
                scoped.substitute_owner_stmts(builder, &mut sampling[start..]);
                Ok(())
            })?;
            let mut parts = predicates
                .iter()
                .map(|predicate| Expr::Ident(predicate.clone()))
                .collect::<Vec<_>>();
            // A concatenation lists the highest bits first.
            parts.reverse();
            cross_calls.push(Stmt::Eval(coverage(
                CoverageOp::Predicates {
                    item: item as u32,
                    count: bits.count,
                },
                vec![
                    cg.clone(),
                    if parts.len() == 1 {
                        parts.remove(0)
                    } else {
                        Expr::Concat(parts)
                    },
                ],
            )));
        }
        crosses.push(bits);
    }
    sampling.extend(hand_over(&points, &cg));
    sampling.extend(cross_calls);
    // A sample of an illegal value is an error (19.5.6), and one of an
    // illegal cross product (19.6.3): the heap tells how many illegal bins
    // the sample hit and has a line for each. Only a type with such a bin
    // has the code.
    let illegal = typed_points
        .iter()
        .flat_map(Typed::bins)
        .any(|bins| bins.kind == BinsKind::IllegalBins)
        || layout.crosses.iter().any(|(cross, _)| {
            cross.body_items.iter().any(
                |item| matches!(item, CrossItem::Bins(bins) if bins.kind == BinsKind::IllegalBins),
            )
        });
    if illegal {
        sampling.extend(reported(
            site,
            builder,
            &cg,
            CoverageOp::SampleEnd,
            system_functions::Severity::Error,
            "$illegal",
        ));
    } else {
        sampling.push(Stmt::Eval(coverage(
            CoverageOp::SampleEnd,
            vec![cg.clone()],
        )));
    }
    // An instance that is not built or was stopped, and a `null` handle,
    // sample nothing and evaluate nothing (19.4, 19.8).
    body.push(Stmt::If {
        condition: coverage(CoverageOp::Sampling, vec![cg]),
        then_body: sampling,
        else_body: Vec::new(),
    });
    let mut sampled = Sampled {
        stored: kept.stored,
        points: Vec::new(),
        items: Vec::new(),
        bins: Vec::new(),
        crosses,
    };
    for typed in typed_points {
        sampled.items.push(typed.local());
        sampled.bins.push(typed.bits);
        sampled.points.push(typed.descriptor);
    }
    Ok((body, sampled))
}
