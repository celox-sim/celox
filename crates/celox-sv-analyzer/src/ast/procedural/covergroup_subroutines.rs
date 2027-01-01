//! The subroutines the analysis gives each covergroup type (IEEE 1800-2023
//! clause 19), which the uses of the type call (see `ast::covergroups`):
//!
//! - `N::$type()` registers the descriptor of the type with the heap once
//!   and returns its key. Every operation on the type takes its call as the
//!   key, so the type is registered whatever uses it first: a `new`, or a
//!   `get_coverage` before any instance exists (19.8).
//! - `N::$new([this,] formals...)` constructs an instance and returns its
//!   handle.
//! - `N::$sample(this | handle, sample formals...)` samples an instance.
//! - `N::$spawn([this,] handle)`, of a type with a clocking event, starts
//!   the process that samples an instance at the event and returns the
//!   handle (see `spawn`).
//!
//! An embedded covergroup's take the object that holds it: its type is
//! anonymous (19.4), and its expressions read the members of the class.
//! Each makes coverage operations only, which touch no simulation state,
//! beside what the expressions of the covergroup do and the reads of the
//! string and class handle arguments an instance keeps.
//!
//! The items of the covergroup are compiled as the subroutines are made:
//! `sample` binds the coverpoint expressions and their guards, which a
//! sample evaluates, and finds the types of the coverpoints; `construct`
//! binds the option values and the bins, which a construction evaluates,
//! and makes the descriptor of the type, which `N::$type` registers.

use super::*;
use crate::ast::covergroups::{self, Covergroup, Formal, HANDLE};
use crate::system_functions::{CoverageOp, ObjectField};
use celox_heap::coverage as heap;
use celox_sv_syntax::{
    Bins, BinsKind, BinsValue, CoverageRange, CoverageRangeKind, CovergroupDeclaration, CrossItem,
    ExprId, ExprKind,
};
use num_bigint::BigUint;

mod construct;
mod sample;
mod spawn;

/// The IR type of formal or result `ty`, as `subroutines::interface_type`
/// binds one.
fn ir(
    session: &mut Session,
    tree: &AnalysisContext<'_>,
    ty: Type,
    declaration_env: &ConstEnv,
    item: &generate::Item,
) -> crate::ir::Type {
    let mut ty = scoped_type(ty, declaration_env);
    semantic_types::bind_declared(&mut session.types, &tree.functions, &mut ty, &item.env);
    super::super::ir_type(session, &tree.functions, ty, &item.env)
}

fn coverage(op: CoverageOp, args: Vec<Expr>) -> Expr {
    classes::object_call(ObjectOp::Coverage(op), args)
}

fn invalid(text: impl Into<String>) -> AnalyzerError {
    AnalyzerError::InvalidCovergroup(text.into())
}

fn assign(local: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(local.to_owned()),
        rhs,
        nonblocking: false,
    }
}

/// A packed vector of `width` bits, of 4-state bits if `four_state`.
fn packed_type(width: u32, signed: bool, four_state: bool) -> Type {
    let mut ty = Type::new(if four_state {
        TypeKind::Logic
    } else {
        TypeKind::Bit
    });
    ty.is_signed = signed;
    if width > 1 {
        ty.packed_ranges = vec![PackedRange::new(
            ConstExpr::Literal((width - 1).to_string()),
            ConstExpr::Literal("0".into()),
        )];
    }
    ty
}

/// What one subroutine of a covergroup is made of.
struct Parts {
    name: String,
    /// The first formal: the object or the handle.
    first: Option<(&'static str, Type)>,
    formals: Vec<Formal>,
    result: Option<Type>,
}

/// Outer enclosing scope tables captured before entering a derived class's
/// specialization, so inherited `covergroup extends` items can resolve their
/// declaring base class's lexical scope (IEEE 1800-2023 19.4.1).
#[derive(Clone, Copy)]
pub(super) struct OuterScope<'x> {
    pub declaration_env: &'x ConstEnv,
    pub type_aliases: &'x TypeAliases,
    pub item_dimensions: &'x PackedDimensions,
    pub literals: &'x HashMap<String, Expr>,
}

/// Where the subroutines of a covergroup type are made: the scope that
/// declares it.
struct Site<'x> {
    model: &'x Covergroup,
    tree: &'x AnalysisContext<'x>,
    declaration_env: &'x ConstEnv,
    item_dimensions: &'x PackedDimensions,
    literals: &'x HashMap<String, Expr>,
    outer: OuterScope<'x>,
    item: &'x generate::Item,
    /// The class of an embedded covergroup.
    class: Option<&'x classes::Class>,
}

impl Site<'_> {
    fn declaration(&self) -> &CovergroupDeclaration {
        self.model.declaration(self.tree.declarations())
    }

    /// The declaring class of item `item_idx` in `self.declaration().items`,
    /// when this is an extended embedded covergroup (`covergroup extends`).
    fn item_owner(&self, item_idx: usize) -> Option<&str> {
        self.model.item_owners.get(item_idx).map(String::as_str)
    }

    /// Run `f` with `builder` and `Site` switched to the lexical class scope
    /// of `owner` when `owner` differs from `self.class`. Restores `builder`'s
    /// scope tables unconditionally on exit.
    fn with_owner_scope<R>(
        &self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        owner: Option<&str>,
        f: impl FnOnce(&Site<'_>, &mut BodyBuilder<'_, '_, '_>) -> Converted<R>,
    ) -> Converted<R> {
        let Some(owner_name) = owner else {
            return f(self, builder);
        };
        let Some(current) = self.class else {
            return f(self, builder);
        };
        if current.name == owner_name {
            return f(self, builder);
        }
        let (owner_env, owner_aliases) = classes::specializations::scope(
            builder.session,
            owner_name,
            self.outer.declaration_env,
            self.outer.type_aliases,
        );
        let (owner_dims, owner_literals) = classes::specializations::body_scope(
            builder.session,
            owner_name,
            self.outer.item_dimensions,
            self.outer.literals,
        );
        let owner_class = classes::class(
            self.tree,
            builder.session,
            owner_name,
            &owner_env,
            &owner_aliases,
        )?;
        let this_unique = builder.names.lookup(classes::THIS).map(str::to_owned);
        let locator_locals = builder.dims.locator_locals.take();
        let mut saved_dims = std::mem::replace(&mut builder.dims, owner_dims.clone());
        builder.dims.locator_locals = locator_locals;
        let saved_type_aliases = std::mem::replace(
            &mut builder.type_aliases,
            (*owner_dims.type_aliases).clone(),
        );
        let saved_names = std::mem::replace(
            &mut builder.names,
            Names {
                scopes: vec![Scope {
                    entries: Vec::new(),
                    shadowed_types: Vec::new(),
                }],
                local_constants: HashMap::default(),
            },
        );
        builder.push_scope();
        builder.enter_class_scope(&owner_class);
        if let Some(this_unique) = this_unique {
            let owner_handle = classes::handle(&mut builder.session.types, owner_name);
            builder.bind_as(classes::THIS, &owner_handle, &this_unique);
        }
        for scope in saved_names.scopes.iter().skip(2) {
            builder.push_scope();
            for entry in &scope.entries {
                if let Some(unique) = &entry.unique {
                    let packed = saved_dims
                        .get(&entry.source)
                        .map_or(0, |shape| shape.packed.len());
                    let new_entry =
                        builder.take_binding(&entry.source, Some(unique.clone()), packed);
                    if let Some(shape) = saved_dims.get(&entry.source).cloned() {
                        builder.dims.insert(entry.source.clone(), shape);
                    }
                    if let Some(&signed) = saved_dims.expression_signedness.get(&entry.source) {
                        builder
                            .dims
                            .expression_signedness
                            .insert(entry.source.clone(), signed);
                    }
                    builder
                        .names
                        .scopes
                        .last_mut()
                        .expect("a body always has a scope")
                        .entries
                        .push(new_entry);
                }
            }
        }
        let owner_site = Site {
            declaration_env: &owner_env,
            item_dimensions: &owner_dims,
            literals: &owner_literals,
            class: Some(&owner_class),
            ..*self
        };
        let result = f(&owner_site, builder);
        saved_dims.locator_locals = builder.dims.locator_locals.take();
        builder.dims = saved_dims;
        builder.type_aliases = saved_type_aliases;
        builder.names = saved_names;
        result
    }

    /// Substitute class-scoped constants in statements generated inside an
    /// extended covergroup item before returning to the derived class scope.
    fn substitute_owner_stmts(&self, builder: &mut BodyBuilder<'_, '_, '_>, stmts: &mut [Stmt]) {
        if self.model.item_owners.is_empty() {
            return;
        }
        for stmt in stmts {
            substitute_stmt_constants(
                self.tree,
                builder.session,
                stmt,
                self.declaration_env,
                self.literals,
            );
        }
    }

    /// Subroutine `parts` of the type: `body` makes its statements from its
    /// first formal, in the scope of its formals, and returns the variable
    /// of its result, if it has one, and what it found.
    fn subroutine<R>(
        &self,
        session: &mut Session,
        state: &mut BodyState<'_>,
        parts: Parts,
        body: impl FnOnce(
            &mut BodyBuilder<'_, '_, '_>,
            Option<String>,
        ) -> Converted<(Option<String>, Vec<Stmt>, R)>,
    ) -> Converted<(Subroutine, R)> {
        let Self {
            tree,
            declaration_env,
            item,
            literals,
            ..
        } = *self;
        let mut builder = BodyBuilder::new(
            tree,
            session,
            self.item_dimensions,
            state,
            system_functions::Body::Subroutine,
        );
        builder.automatic = true;
        builder.set_owner(parts.name.clone());
        let first_local = builder.state.locals.len();
        builder.push_scope();
        if let Some(class) = self.class {
            builder.enter_class_scope(class);
        }
        let mut params = Vec::new();
        let first = parts.first.map(|(source, ty)| {
            let name = builder.declare(source, ty.clone());
            params.push(SubroutineParam {
                name: name.clone(),
                source_name: source.to_owned(),
                direction: ParamDirection::Input,
                r#type: ir(builder.session, tree, ty, declaration_env, item),
                default: None,
                leaves: Vec::new(),
            });
            name
        });
        // A default is bound before the formals, which could hide the
        // names it reads (IEEE 1800-2023 13.5.3).
        let defaults = self.with_owner_scope(
            &mut builder,
            self.model.header_owner.as_deref(),
            |scoped, builder| {
                parts
                    .formals
                    .iter()
                    .map(|formal| {
                        formal
                            .default
                            .map(|root| {
                                let mut value = expression_binding::bind_value(
                                    root,
                                    tree.declarations(),
                                    tree,
                                    builder.session,
                                    &builder.dims,
                                    None,
                                )?;
                                builder.names.rename_expr(&mut value);
                                if !scoped.model.item_owners.is_empty() {
                                    value = substitute_expr_constants_with_parameter_literals(
                                        tree,
                                        builder.session,
                                        value,
                                        scoped.declaration_env,
                                        scoped.literals,
                                    );
                                }
                                Ok(value)
                            })
                            .transpose()
                    })
                    .collect::<Converted<Vec<_>>>()
            },
        )?;
        builder.push_scope();
        for (formal, default) in parts.formals.into_iter().zip(defaults) {
            let name = builder.declare(&formal.name, formal.r#type.clone());
            params.push(SubroutineParam {
                name,
                source_name: formal.name,
                direction: formal.direction,
                r#type: ir(builder.session, tree, formal.r#type, declaration_env, item),
                default,
                leaves: Vec::new(),
            });
        }
        let (return_var, body, found) = body(&mut builder, first)?;
        builder.pop_scope();
        builder.pop_scope();
        builder.flush_locator_locals();
        let mut subroutine = Subroutine {
            name: parts.name,
            is_task: false,
            automatic: true,
            automatic_locals: builder.state.locals[first_local..]
                .iter()
                .map(|local| local.name.clone())
                .collect(),
            result_leaves: Vec::new(),
            persistent_locals: Vec::new(),
            return_type: parts
                .result
                .map(|ty| ir(builder.session, tree, ty, declaration_env, item)),
            params,
            return_var,
            body,
            sensitivity_body: Vec::new(),
            class_member: false,
        };
        let (post_env, post_literals) = if self.model.item_owners.is_empty() {
            (declaration_env, literals)
        } else {
            (self.outer.declaration_env, self.outer.literals)
        };
        for stmt in &mut subroutine.body {
            qualify_stmt(item, stmt);
            substitute_stmt_constants(tree, builder.session, stmt, post_env, post_literals);
        }
        for param in &mut subroutine.params {
            if let Some(default) = &mut param.default {
                item.expr(default);
                *default = substitute_expr_constants_with_parameter_literals(
                    tree,
                    builder.session,
                    default.clone(),
                    &item.env,
                    post_literals,
                );
            }
        }
        drop(builder);
        Ok((subroutine, found))
    }
}

/// How an instance keeps an argument of the covergroup that its samples
/// read (IEEE 1800-2023 19.3).
enum Stored {
    /// An integral value, in the record of the instance: reading it is a
    /// coverage operation.
    Slot { slot: u32, width: u32, signed: bool },
    /// A field of the instance, also visible to the sampler that waits
    /// for its event. The collector follows strings and object handles.
    Field(ObjectField),
}

/// The predicate bits of a bin declaration among those of its coverpoint,
/// which a sample hands over (IEEE 1800-2023 19.5.1, 19.5.1.1).
#[derive(Clone, Copy, Default)]
struct BinBits {
    /// The bit of the guard of the declaration.
    iff: Option<u32>,
    /// The bit of its `with` filter, where a sample evaluates it for the
    /// sampled value: a construction is not asked about its values then.
    filter: Option<u32>,
}

/// What making `N::$sample` found of the type.
struct Sampled {
    /// The arguments of the covergroup that a sample reads, by their index
    /// among its formals.
    stored: Vec<(usize, Stored)>,
    /// The coverpoints, without their bins.
    points: Vec<heap::PointDescriptor>,
    /// The type of the variable that holds the value of each coverpoint,
    /// which `item` has in a `with` expression of its bins (19.5.1.1).
    items: Vec<Type>,
    /// The predicate bits of the bin declarations of each coverpoint, in
    /// declaration order.
    bins: Vec<Vec<BinBits>>,
    /// The predicate bits of each cross.
    crosses: Vec<CrossBits>,
}

/// The predicate bits of a cross, which a sample hands over for it: its
/// guard and those of its bin declarations (19.6), in that order.
#[derive(Clone, Default)]
struct CrossBits {
    iff: Option<u32>,
    /// The bit of each bin declaration, in declaration order.
    bins: Vec<Option<u32>>,
    count: u32,
}

impl CrossBits {
    fn of(cross: &celox_sv_syntax::Cross) -> Self {
        let mut count = 0;
        let mut bit = || {
            count += 1;
            count - 1
        };
        let iff = cross.iff.map(|_| bit());
        let bins = cross
            .body_items
            .iter()
            .filter_map(|item| match item {
                CrossItem::Bins(bins) => Some(bins.iff.map(|_| bit())),
                _ => None,
            })
            .collect();
        Self { iff, bins, count }
    }
}

/// How many values the `with` filter of a bin is asked about (19.5.1.1),
/// as far as the analysis knows.
enum Candidates {
    /// A value or bound of the bin is known only when an instance is
    /// constructed.
    Unknown,
    /// This many, each value as often as the bin lists it.
    Listed(BigUint),
    /// A wildcard value of the bin is matched as a pattern: its values are
    /// not listed (see `heap::MAX_WILDCARD_EXPANSION`).
    Pattern,
}

impl Candidates {
    /// Whether a construction can be asked about every value: there are
    /// no more than `heap::MAX_FILTER_CANDIDATES`, or only a construction
    /// knows how many there are.
    fn enumerable(&self) -> bool {
        match self {
            Self::Unknown => true,
            Self::Listed(count) => *count <= BigUint::from(heap::MAX_FILTER_CANDIDATES),
            Self::Pattern => false,
        }
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// Native expression `id` as a value, with the names of the body, bound
    /// as the value of a place of `target` if one is given.
    fn covergroup_value(&mut self, id: ExprId, target: Option<&Type>) -> Converted<Expr> {
        let shape = target.map(|ty| {
            bound_dimensions_from_type(
                ty,
                &self.tree.functions,
                &mut self.session.types,
                &self.dims.const_env,
            )
        });
        let value = expression_binding::bind_value(
            id,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
            shape.as_ref(),
        )?;
        Ok(
            if shape
                .as_ref()
                .is_some_and(|shape| shape.string && shape.unpacked.is_empty())
            {
                expression_binding::string_operand(value, &self.dims)
            } else {
                value
            },
        )
    }

    /// Check that native expression `id` may be assigned to a place of type
    /// `target` (IEEE 1800-2023 6.22.3), which `context` names.
    fn covergroup_assignable(
        &mut self,
        id: ExprId,
        target: &Type,
        context: impl Fn() -> String,
    ) -> Converted<()> {
        let Some(target) = semantic_types::of_type(
            &mut self.session.types,
            &self.tree.functions,
            target,
            &self.dims.const_env,
        ) else {
            return Ok(());
        };
        assignments::check_assign(
            &self.tree,
            self.session,
            id,
            self.syntax().declarations(),
            &self.dims,
            target,
            context,
        )
    }

    /// `value`, bound in the body, as the constant it folds to.
    fn covergroup_constant(&mut self, value: &Expr) -> Option<crate::typecheck::IntegralLiteral> {
        match fold_const_integral_expr_preserving_mask(
            &self.tree,
            self.session,
            value.clone(),
            &self.dims.const_env,
        ) {
            Expr::Literal(text) => crate::typecheck::parse_integral_literal(&text),
            _ => None,
        }
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// The type of operand `root` of a bin, which is integral or real (19.5.1).
    fn covergroup_operand_type(&mut self, root: ExprId) -> Converted<heap::ValueType> {
        let native = self.syntax().declarations();
        let ty = expression_types::type_of(&self.tree, self.session, root, native, &self.dims)?;
        let packed = match self.session.types.data(ty) {
            semantic_types::TyData::Packed(packed) => packed.clone(),
            semantic_types::TyData::Real => return Ok(heap::ValueType::real()),
            semantic_types::TyData::Shortreal => return Ok(heap::ValueType::shortreal()),
            _ => {
                return Err(unsupported(
                    "covergroup bin value that is not integral or real (IEEE 1800-2023 19.5.1)",
                ));
            }
        };
        Ok(heap::ValueType::integral(
            u32::try_from(packed.bits())
                .ok()
                .filter(|width| *width != 0)
                .ok_or_else(|| unsupported("covergroup bin value of this many bits"))?,
            packed.signed,
        ))
    }

    /// Whether `root` or any subexpression of it has type `shortreal`.
    fn expr_has_shortreal(&mut self, root: ExprId) -> bool {
        let native = self.syntax().declarations();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if let Ok(ty) =
                expression_types::type_of(&self.tree, self.session, id, native, &self.dims)
                && matches!(
                    self.session.types.data(ty),
                    semantic_types::TyData::Shortreal
                )
            {
                return true;
            }
            let kind = native.expression(id).kind.clone();
            if let ExprKind::Cast { expression, .. } = kind {
                pending.push(expression);
            } else {
                kind.map_expressions(|child| {
                    pending.push(child);
                    child
                });
            }
        }
        false
    }

    /// Evaluate constant expression `id` with `f32` precision on `shortreal`
    /// subexpressions and `f64` precision on `real` subexpressions.
    fn eval_covergroup_real_node(&mut self, id: ExprId) -> Option<f64> {
        if !self.expr_has_shortreal(id) {
            let bound = constant_binding::bind(id, &self.tree, self.session, &self.dims).ok()??;
            return crate::typecheck::eval_const_real_expr(&bound, &*self.dims.const_env);
        }
        let native = self.syntax().declarations();
        let ty =
            expression_types::type_of(&self.tree, self.session, id, native, &self.dims).ok()?;
        let is_short = matches!(
            self.session.types.data(ty),
            semantic_types::TyData::Shortreal
        );
        let is_real = matches!(self.session.types.data(ty), semantic_types::TyData::Real);
        let kind = native.expression(id).kind.clone();
        match kind {
            ExprKind::Group(inner) => self.eval_covergroup_real_node(inner),
            ExprKind::Cast { expression, .. } => {
                let v = self.eval_covergroup_real_node(expression)?;
                if is_short {
                    Some(f64::from(v as f32))
                } else if is_real {
                    Some(v)
                } else {
                    None
                }
            }
            ExprKind::Unary {
                operator,
                expression,
                postfix: false,
            } => {
                let v = self.eval_covergroup_real_node(expression)?;
                match operator.as_str() {
                    "+" => Some(if is_short { f64::from(v as f32) } else { v }),
                    "-" => Some(if is_short { f64::from(-(v as f32)) } else { -v }),
                    "!" => Some(f64::from(u8::from(v == 0.0))),
                    _ => None,
                }
            }
            ExprKind::Binary {
                left,
                operator,
                right,
            } => match operator.as_str() {
                "+" | "-" | "*" | "/" | "**" => {
                    let l = self.eval_covergroup_real_node(left)?;
                    let r = self.eval_covergroup_real_node(right)?;
                    if is_short {
                        let (lf, rf) = (l as f32, r as f32);
                        let res = match operator.as_str() {
                            "+" => lf + rf,
                            "-" => lf - rf,
                            "*" => lf * rf,
                            "/" => lf / rf,
                            "**" => f32::from_bits(celox_design::eval_float_binary(
                                celox_design::FloatBinaryOp::Pow,
                                celox_design::FloatPrecision::F32,
                                u64::from(lf.to_bits()),
                                u64::from(rf.to_bits()),
                            ) as u32),
                            _ => unreachable!(),
                        };
                        Some(f64::from(res))
                    } else if is_real {
                        let res = match operator.as_str() {
                            "+" => l + r,
                            "-" => l - r,
                            "*" => l * r,
                            "/" => l / r,
                            "**" => f64::from_bits(celox_design::eval_float_binary(
                                celox_design::FloatBinaryOp::Pow,
                                celox_design::FloatPrecision::F64,
                                l.to_bits(),
                                r.to_bits(),
                            )),
                            _ => unreachable!(),
                        };
                        Some(res)
                    } else {
                        None
                    }
                }
                "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" => {
                    let l = self.eval_covergroup_real_node(left)?;
                    if operator == "&&" && l == 0.0 {
                        return Some(0.0);
                    }
                    if operator == "||" && l != 0.0 {
                        return Some(1.0);
                    }
                    let r = self.eval_covergroup_real_node(right)?;
                    let native = self.syntax().declarations();
                    let lty = expression_types::type_of(
                        &self.tree,
                        self.session,
                        left,
                        native,
                        &self.dims,
                    )
                    .ok()?;
                    let rty = expression_types::type_of(
                        &self.tree,
                        self.session,
                        right,
                        native,
                        &self.dims,
                    )
                    .ok()?;
                    let cmp_short = matches!(
                        (self.session.types.data(lty), self.session.types.data(rty)),
                        (
                            semantic_types::TyData::Shortreal,
                            semantic_types::TyData::Shortreal
                        ) | (
                            semantic_types::TyData::Shortreal,
                            semantic_types::TyData::Packed(_)
                        ) | (
                            semantic_types::TyData::Packed(_),
                            semantic_types::TyData::Shortreal
                        )
                    );
                    let (lv, rv) = if cmp_short {
                        (f64::from(l as f32), f64::from(r as f32))
                    } else {
                        (l, r)
                    };
                    let b = match operator.as_str() {
                        "==" => lv == rv,
                        "!=" => lv != rv,
                        "<" => lv < rv,
                        "<=" => lv <= rv,
                        ">" => lv > rv,
                        ">=" => lv >= rv,
                        "&&" => lv != 0.0 && rv != 0.0,
                        "||" => lv != 0.0 || rv != 0.0,
                        _ => unreachable!(),
                    };
                    Some(f64::from(u8::from(b)))
                }
                _ => None,
            },
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                let cond = self.eval_covergroup_real_node(condition)?;
                let branch = if cond != 0.0 {
                    then_expression
                } else {
                    else_expression
                };
                let v = self.eval_covergroup_real_node(branch)?;
                Some(if is_short { f64::from(v as f32) } else { v })
            }
            ExprKind::Call {
                expression,
                arguments,
            } => {
                let native = self.syntax().declarations();
                if let ExprKind::Name(name) = &native.expression(expression).kind
                    && let Some(sys) = crate::ir::SystemFunction::from_name(&name.spelling)
                {
                    if sys.is_real_math() {
                        if arguments
                            .iter()
                            .any(|a| a.name.is_some() || a.value.is_none())
                        {
                            return None;
                        }
                        let mut args = Vec::with_capacity(arguments.len());
                        for a in &arguments {
                            args.push(self.eval_covergroup_real_node(a.value?)?);
                        }
                        return sys.eval_real_math(&args);
                    }
                    if sys == crate::ir::SystemFunction::Bitstoshortreal
                        && arguments.len() == 1
                        && arguments[0].name.is_none()
                    {
                        let arg = arguments[0].value?;
                        if !self.expr_has_shortreal(arg) {
                            let bound =
                                constant_binding::bind(id, &self.tree, self.session, &self.dims)
                                    .ok()??;
                            return crate::typecheck::eval_const_real_expr(
                                &bound,
                                &*self.dims.const_env,
                            )
                            .map(|v| f64::from(v as f32));
                        }
                    }
                    if sys == crate::ir::SystemFunction::Shortrealtobits
                        && arguments.len() == 1
                        && arguments[0].name.is_none()
                    {
                        let v = self.eval_covergroup_real_node(arguments[0].value?)?;
                        return Some(f64::from((v as f32).to_bits()));
                    }
                }
                None
            }
            ExprKind::Name(_) | ExprKind::Member { .. } | ExprKind::Literal(_) => {
                let bound =
                    constant_binding::bind(id, &self.tree, self.session, &self.dims).ok()??;
                let v = crate::typecheck::eval_const_real_expr(&bound, &*self.dims.const_env)?;
                Some(if is_short { f64::from(v as f32) } else { v })
            }
            _ => None,
        }
    }

    /// Native expression `root` evaluated as a constant `f64` while preserving
    /// `shortreal` (`f32`) subexpression precision, or `None` when it depends on
    /// a covergroup formal/local, is not constant, or requires runtime
    /// `shortreal` evaluation.
    fn covergroup_real_constant(&mut self, root: ExprId) -> Option<f64> {
        let native = self.syntax().declarations();
        let names = covergroups::variable_names(native, root);
        if names
            .iter()
            .any(|(name, _)| self.names.lookup(name).is_some())
        {
            return None;
        }
        self.eval_covergroup_real_node(root)
    }

    /// Whether native expression `root` is a constant real expression, including
    /// constant expressions left to runtime `shortreal` construction.
    fn covergroup_is_real_constant(&mut self, root: ExprId) -> bool {
        let native = self.syntax().declarations();
        let names = covergroups::variable_names(native, root);
        if names
            .iter()
            .any(|(name, _)| self.names.lookup(name).is_some())
        {
            return false;
        }
        if self.eval_covergroup_real_node(root).is_some() {
            return true;
        }
        let Ok(Some(bound)) = constant_binding::bind(root, &self.tree, self.session, &self.dims)
        else {
            return false;
        };
        crate::typecheck::eval_const_real_expr(&bound, &*self.dims.const_env).is_some()
    }

    /// Operand `root` of a bin as a constant of its type, where the body
    /// binds it to one.
    fn covergroup_operand_constant(&mut self, root: ExprId) -> Option<heap::Constant> {
        let ty = self.covergroup_operand_type(root).ok()?;
        if let Some(kind) = ty.real {
            let v = self.covergroup_real_constant(root)?;
            return Some(real_constant_value(kind, v));
        }
        let value = self.covergroup_value(root, None).ok()?;
        let literal = self.covergroup_constant(&value)?;
        Some(constant(literal, Some(ty)))
    }

    /// The bounds of the tolerance range `[center +/- tolerance]`, or
    /// `[center +%- tolerance]` if `relative` (11.4.13), where both fold
    /// to constants: of the type of `center`, the lower first.
    fn covergroup_tolerance_constants(
        &mut self,
        center: ExprId,
        tolerance: ExprId,
        relative: bool,
    ) -> Option<(heap::Constant, heap::Constant)> {
        let ty = self.covergroup_operand_type(center).ok()?;
        let tolerance_type = self.covergroup_operand_type(tolerance).ok()?;
        if let Some(kind) = ty.real {
            let c = self.covergroup_real_constant(center)?;
            let t = if tolerance_type.real.is_some() {
                self.covergroup_real_constant(tolerance)?
            } else {
                let expr = self.covergroup_value(tolerance, None).ok()?;
                let lit = self.covergroup_constant(&expr)?;
                if lit.mask.bits() != 0 {
                    return None;
                }
                bigint_to_f64(&integral_constant_bigint(&constant(
                    lit,
                    Some(tolerance_type),
                )))
            };
            let (below, above) = match kind {
                heap::RealKind::Real => {
                    let delta = if relative { c * t / 100.0 } else { t };
                    (c - delta, c + delta)
                }
                heap::RealKind::Shortreal => {
                    let cf = c as f32;
                    let tf = if relative {
                        (f64::from(cf) * t / 100.0) as f32
                    } else {
                        t as f32
                    };
                    (f64::from(cf - tf), f64::from(cf + tf))
                }
            };
            if below.is_nan() || above.is_nan() {
                let nan = real_constant_value(kind, f64::NAN);
                return Some((nan.clone(), nan));
            }
            let (lo, hi) = if below <= above {
                (below, above)
            } else {
                (above, below)
            };
            return Some((real_constant_value(kind, lo), real_constant_value(kind, hi)));
        }
        if tolerance_type.real.is_some() {
            let center_expr = self.covergroup_value(center, None).ok()?;
            let center_lit = self.covergroup_constant(&center_expr)?;
            let t = self.covergroup_real_constant(tolerance)?;
            if center_lit.mask.bits() != 0 {
                let c = constant(center_lit, Some(ty));
                return Some((c.clone(), c));
            }
            let center_const = constant(center_lit, Some(ty));
            let c_big = integral_constant_bigint(&center_const);
            let delta_f = if relative {
                bigint_to_f64(&c_big) * t / 100.0
            } else {
                t
            };
            let Some(delta_big) = f64_trunc_to_bigint(delta_f) else {
                let nan = real_constant_value(heap::RealKind::Real, f64::NAN);
                return Some((nan.clone(), nan));
            };
            let wrap = |value: num_bigint::BigInt| -> num_bigint::BigInt {
                let modulus = num_bigint::BigInt::from(1u8) << ty.width;
                let mut wrapped = ((value % &modulus) + &modulus) % &modulus;
                if ty.signed && ty.width != 0 {
                    let sign = num_bigint::BigInt::from(1u8) << (ty.width - 1);
                    if wrapped >= sign {
                        wrapped -= modulus;
                    }
                }
                wrapped
            };
            let below = wrap(&c_big - &delta_big);
            let above = wrap(&c_big + &delta_big);
            let (lo, hi) = if below <= above {
                (below, above)
            } else {
                (above, below)
            };
            let to_const = |value: num_bigint::BigInt| -> heap::Constant {
                let modulus = num_bigint::BigInt::from(1u8) << ty.width;
                let bits = ((value % &modulus) + &modulus) % &modulus;
                heap::Constant {
                    ty,
                    value: bits.magnitude().clone(),
                    mask: BigUint::ZERO,
                }
            };
            return Some((to_const(lo), to_const(hi)));
        }
        let center = self.covergroup_value(center, None).ok()?;
        let tolerance = self.covergroup_value(tolerance, None).ok()?;
        let tolerance = tolerance_value(&center, ty, tolerance, tolerance_type, relative);
        let (low, high) = tolerance_bounds(&center, &tolerance, ty);
        let low = self.covergroup_constant(&low)?;
        let high = self.covergroup_constant(&high)?;
        Some((constant(low, Some(ty)), constant(high, Some(ty))))
    }

    /// Element `range` of the range list of a bin with its operands as
    /// constants, where the body binds every one of them to one.
    fn covergroup_constant_range(
        &mut self,
        range: &CoverageRange,
    ) -> Option<heap::RangeDescriptor> {
        let operand = heap::Operand::Constant;
        Some(match &range.kind {
            CoverageRangeKind::Value(value) => {
                heap::RangeDescriptor::Value(operand(self.covergroup_operand_constant(*value)?))
            }
            CoverageRangeKind::Range { low, high } => {
                let mut bound = |bound: &Option<ExprId>| {
                    Some(match bound {
                        Some(bound) => {
                            heap::Bound::Operand(operand(self.covergroup_operand_constant(*bound)?))
                        }
                        None => heap::Bound::Open,
                    })
                };
                heap::RangeDescriptor::Range {
                    low: bound(low)?,
                    high: bound(high)?,
                }
            }
            CoverageRangeKind::Tolerance {
                center,
                tolerance,
                relative,
            } => {
                let (low, high) =
                    self.covergroup_tolerance_constants(*center, *tolerance, *relative)?;
                heap::RangeDescriptor::Range {
                    low: heap::Bound::Operand(operand(low)),
                    high: heap::Bound::Operand(operand(high)),
                }
            }
        })
    }
}

/// The SV variable type corresponding to a [`heap::ValueType`].
fn value_local_type(ty: heap::ValueType) -> Type {
    match ty.real {
        Some(heap::RealKind::Real) => {
            type_binding::builtin_type("real", None).expect("builtin real type")
        }
        Some(heap::RealKind::Shortreal) => {
            type_binding::builtin_type("shortreal", None).expect("builtin shortreal type")
        }
        None => packed_type(ty.width, ty.signed, true),
    }
}

/// Encode `value` into a [`heap::Constant`] of floating-point precision `kind`.
fn real_constant_value(kind: heap::RealKind, value: f64) -> heap::Constant {
    let bits = match kind {
        heap::RealKind::Real => {
            let v = if value == 0.0 { 0.0 } else { value };
            v.to_bits()
        }
        heap::RealKind::Shortreal => {
            let f = value as f32;
            let f = if f == 0.0 { 0.0 } else { f };
            u64::from(f.to_bits())
        }
    };
    heap::Constant {
        ty: match kind {
            heap::RealKind::Real => heap::ValueType::real(),
            heap::RealKind::Shortreal => heap::ValueType::shortreal(),
        },
        value: BigUint::from(bits),
        mask: BigUint::ZERO,
    }
}

/// Signed numeric value of a 2-state integral [`heap::Constant`].
fn integral_constant_bigint(constant: &heap::Constant) -> num_bigint::BigInt {
    let width = u64::from(constant.ty.width);
    let value = num_bigint::BigInt::from(constant.value.clone());
    if constant.ty.signed && width != 0 && constant.value.bit(width - 1) {
        value - (num_bigint::BigInt::from(1u8) << width)
    } else {
        value
    }
}

/// Convert an arbitrary-width `BigInt` to its nearest IEEE-754 `f64`.
fn bigint_to_f64(value: &num_bigint::BigInt) -> f64 {
    if let Ok(n) = i64::try_from(value) {
        return n as f64;
    }
    if let Ok(n) = u64::try_from(value) {
        return n as f64;
    }
    value
        .to_string()
        .parse::<f64>()
        .unwrap_or(if value.sign() == num_bigint::Sign::Minus {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        })
}

/// Convert the truncated integer part of a finite `f64` to its exact `BigInt`.
fn f64_trunc_to_bigint(v: f64) -> Option<num_bigint::BigInt> {
    if !v.is_finite() {
        return None;
    }
    let v = v.trunc();
    if v == 0.0 {
        return Some(num_bigint::BigInt::ZERO);
    }
    let bits = v.to_bits();
    let neg = bits >> 63 != 0;
    let exp = ((bits >> 52) & 0x7FF) as i32 - 1023;
    let mantissa = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let mag = if exp >= 52 {
        BigUint::from(mantissa) << (exp - 52) as usize
    } else if exp >= 0 {
        BigUint::from(mantissa >> (52 - exp))
    } else {
        BigUint::ZERO
    };
    let signed = num_bigint::BigInt::from(mag);
    Some(if neg { -signed } else { signed })
}

/// `value` of type `from` as a value of type `to`: extended by its own
/// signedness, or cut, to the width of `to`, as a cast to that type does
/// (6.24.1).
fn cast(value: Expr, from: heap::ValueType, to: heap::ValueType) -> Expr {
    let resize = |expr: Expr, signed: bool| Expr::Resize {
        expr: Box::new(expr),
        width: to.width as usize,
        signed,
    };
    let sized = resize(value, from.signed);
    if from.signed == to.signed {
        sized
    } else {
        resize(sized, to.signed)
    }
}

/// The tolerance of a tolerance range of constants as a value of the type
/// `ty` of its center (11.4.13): `type(A)'(B)` of `[A +/- B]`, and `type(A)'(A*B/100.0)`
/// of `[A +%- B]`, where the conversion truncates. The operands are
/// integral and keep their own signedness: each is extended by it to a
/// signed type that holds the product, which is divided as integers are,
/// towards zero.
fn tolerance_value(
    center: &Expr,
    ty: heap::ValueType,
    tolerance: Expr,
    tolerance_type: heap::ValueType,
    relative: bool,
) -> Expr {
    if !relative {
        return cast(tolerance, tolerance_type, ty);
    }
    let wide = heap::ValueType::integral((ty.width + tolerance_type.width + 2).max(16), true);
    let binary = |left: Expr, op: BinaryOp, right: Expr| Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    cast(
        binary(
            binary(
                cast(center.clone(), ty, wide),
                BinaryOp::Mul,
                cast(tolerance, tolerance_type, wide),
            ),
            BinaryOp::Div,
            Expr::Literal(format!("{}'sd100", wide.width)),
        ),
        wide,
        ty,
    )
}

/// The bounds of the tolerance range of the constants `center` and
/// `tolerance`, both of type `ty` (11.4.13): `center - tolerance` and `center + tolerance` in
/// that type, the lower of the two first.
fn tolerance_bounds(center: &Expr, tolerance: &Expr, ty: heap::ValueType) -> (Expr, Expr) {
    let bound = |op: BinaryOp| Expr::Resize {
        expr: Box::new(Expr::Binary {
            left: Box::new(center.clone()),
            op,
            right: Box::new(tolerance.clone()),
        }),
        width: ty.width as usize,
        signed: ty.signed,
    };
    let (below, above) = (bound(BinaryOp::Sub), bound(BinaryOp::Add));
    let ordered = Expr::Binary {
        left: Box::new(below.clone()),
        op: BinaryOp::Le,
        right: Box::new(above.clone()),
    };
    let choose = |then_expr: &Expr, else_expr: &Expr| Expr::Mux {
        condition: Box::new(ordered.clone()),
        then_expr: Box::new(then_expr.clone()),
        else_expr: Box::new(else_expr.clone()),
    };
    (choose(&below, &above), choose(&above, &below))
}

/// The element `range` of a range list whose operands are constants as
/// the heap resolves one.
fn range_value(range: &heap::RangeDescriptor) -> Option<heap::RangeValue<'_>> {
    fn constant(operand: &heap::Operand) -> Option<&heap::Constant> {
        match operand {
            heap::Operand::Constant(constant) => Some(constant),
            heap::Operand::Input(_) => None,
        }
    }
    fn bound(bound: &heap::Bound) -> Option<Option<&heap::Constant>> {
        match bound {
            heap::Bound::Open => Some(None),
            heap::Bound::Operand(value) => constant(value).map(Some),
        }
    }
    Some(match range {
        heap::RangeDescriptor::Value(value) => heap::RangeValue::Value(constant(value)?),
        heap::RangeDescriptor::Range { low, high } => heap::RangeValue::Range {
            low: bound(low)?,
            high: bound(high)?,
        },
    })
}

/// How many values the `with` filter of bin declaration `bins` of a
/// coverpoint of type `ty` is asked about, as the body of `builder` binds
/// the operands of the bin. An operand that names an argument of the
/// covergroup is known only to a construction, whatever the body binds the
/// name to.
fn candidates(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    bins: &Bins,
    ty: &heap::PointType,
) -> Candidates {
    let native = site.tree.declarations();
    let ranges = match &bins.value {
        // Every value of the coverpoint: of an enumeration its named
        // values.
        BinsValue::CoverpointWith { .. } => {
            return Candidates::Listed(if ty.members.is_empty() {
                BigUint::from(1u8) << ty.width
            } else {
                BigUint::from(ty.members.len())
            });
        }
        BinsValue::Ranges { ranges, .. } => ranges,
        _ => return Candidates::Unknown,
    };
    let formal = |root: ExprId| {
        covergroups::variable_names(native, root)
            .into_iter()
            .any(|(name, _)| {
                site.model
                    .new_formals
                    .iter()
                    .any(|formal| formal.name == name)
            })
    };
    let mut total = BigUint::ZERO;
    for range in ranges {
        let operands: Vec<ExprId> = match &range.kind {
            CoverageRangeKind::Value(value) => vec![*value],
            CoverageRangeKind::Range { low, high } => low.iter().chain(high).copied().collect(),
            CoverageRangeKind::Tolerance {
                center, tolerance, ..
            } => vec![*center, *tolerance],
        };
        if operands.into_iter().any(formal) {
            return Candidates::Unknown;
        }
        let Some(range) = builder.covergroup_constant_range(range) else {
            return Candidates::Unknown;
        };
        let Some(value) = range_value(&range) else {
            return Candidates::Unknown;
        };
        match heap::value_count(ty, bins.wildcard, value) {
            Some(count) => total += count,
            None => return Candidates::Pattern,
        }
    }
    Candidates::Listed(total)
}

/// Whether a sample, not a construction, evaluates the `with` filter of
/// bin declaration `bins` of a coverpoint of type `ty` (19.5.1.1): the bin
/// is one `bins` bin and its values are known to be more than a
/// construction is asked about. The bin then has every value of its range
/// list, and a sample whose value the filter does not keep is none of it.
fn filtered_at_each_sample(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    bins: &Bins,
    ty: &heap::PointType,
) -> bool {
    ty.real.is_none()
        && covergroups::filter(bins).is_some()
        && bins.kind == BinsKind::Bins
        && bins.array.is_none()
        && !candidates(site, builder, bins, ty).enumerable()
}

/// The statements that run coverage operation `op` of instance `cg`, which
/// returns how many messages the heap has for it, and report those with
/// severity `severity`: the warnings of a construction, or the illegal bins
/// a sample hit. `count` names the variable of the number.
fn reported(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    cg: &Expr,
    op: CoverageOp,
    severity: system_functions::Severity,
    count: &str,
) -> Vec<Stmt> {
    let count = builder.declare(count, classes::unsigned_type(32));
    vec![
        assign(&count, coverage(op, vec![cg.clone()])),
        Stmt::If {
            condition: Expr::Binary {
                left: Box::new(Expr::Ident(count)),
                op: BinaryOp::Ne,
                right: Box::new(Expr::Literal("32'd0".into())),
            },
            then_body: vec![Stmt::SystemTask {
                task: SystemTask::Severity(severity),
                args: vec![
                    SystemTaskArg::Str("%s".into()),
                    SystemTaskArg::Expr(coverage(CoverageOp::Message, vec![cg.clone()])),
                ],
                site: source_span(site.declaration().header, site.tree),
                assertion: None,
                home: None,
            }],
            else_body: Vec::new(),
        },
    ]
}

/// `literal` as a constant of a descriptor, of type `ty` if one is given:
/// its bits are then extended by the sign of the literal or cut to the
/// width of the type.
fn constant(
    literal: crate::typecheck::IntegralLiteral,
    ty: Option<heap::ValueType>,
) -> heap::Constant {
    let own = heap::ValueType::integral(literal.width as u32, literal.signed);
    let ty = ty.unwrap_or(own);
    let ones = |width: u32| (BigUint::from(1u8) << width) - 1u8;
    let resize = |plane: &BigUint| {
        let mut plane = plane & ones(own.width);
        if ty.width > own.width
            && own.signed
            && own.width > 0
            && plane.bit(u64::from(own.width) - 1)
        {
            plane |= ones(ty.width) ^ ones(own.width);
        }
        plane & ones(ty.width)
    };
    heap::Constant {
        ty,
        value: resize(&literal.value),
        mask: resize(&literal.mask),
    }
}

/// `N::$counts` of an instance if `instance`, else `N::$type_counts` of the
/// type of `site` (IEEE 1800-2023 19.8): they assign the covered bins and
/// the bins of the item to their `ref int` formals and return its coverage,
/// as `get_inst_coverage` and `get_coverage` with two arguments do. The
/// latter does not read a handle, so a `null` one is no error.
fn counts(
    site: &Site<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    handle: &Type,
    instance: bool,
) -> Converted<Subroutine> {
    let model = site.model;
    let key = Expr::Call {
        callee: Callee::Subroutine(model.type_subroutine()),
        args: Vec::new(),
        arg_order: Vec::new(),
    };
    let real = crate::ast::type_binding::builtin_type("real", None).expect("`real` is a type");
    let (subroutine, ()) = site.subroutine(
        session,
        state,
        Parts {
            name: if instance {
                model.counts_subroutine()
            } else {
                model.type_counts_subroutine()
            },
            first: instance.then(|| (HANDLE, handle.clone())),
            formals: covergroups::count_formals(),
            result: Some(real.clone()),
        },
        |builder, first| {
            let target = match first {
                Some(first) => Expr::Ident(first),
                None => key.clone(),
            };
            let mut item = Expr::Ident(covergroups::ITEM_FORMAL.to_owned());
            builder.rename_expr(&mut item);
            let query = |what: system_functions::CoverageQuery| {
                coverage(
                    if instance {
                        CoverageOp::InstCoverage { what }
                    } else {
                        CoverageOp::TypeCoverage { what }
                    },
                    vec![target.clone(), item.clone()],
                )
            };
            let result = builder.declare("$coverage", real);
            let mut body = Vec::new();
            for (formal, what) in [
                ("covered", system_functions::CoverageQuery::Covered),
                ("total", system_functions::CoverageQuery::Total),
            ] {
                let mut lhs = LValue::Ident(formal.to_owned());
                builder.rename_lvalue(&mut lhs);
                body.push(Stmt::Assign {
                    lhs,
                    rhs: query(what),
                    nonblocking: false,
                });
            }
            body.push(assign(
                &result,
                query(system_functions::CoverageQuery::Real),
            ));
            Ok((Some(result), body, ()))
        },
    )?;
    Ok(subroutine)
}

/// Cross-local types (`CrossValType`, `CrossQueueType`) and cross-body function
/// metadata (IEEE 1800-2023 19.6.1.3, 19.6.1.4).
pub(super) struct CrossEnv {
    pub val_type: Type,
    pub queue_type: Type,
    pub functions: HashMap<String, CrossFunction>,
}

/// Metadata for a function declared inside a cross body.
pub(super) struct CrossFunction {
    pub mangled: String,
    pub return_meta: FunctionReturnMetadata,
    pub param_shapes: Arc<Vec<VariableDimensions>>,
    pub directions: Vec<ParamDirection>,
    pub param_names: Vec<String>,
}

/// Rewrite calls to cross-body functions inside `expr` to their mangled
/// subroutine names and prepend `hidden_args` (`this` if embedded, plus
/// non-ref covergroup formals).
pub(super) fn rewrite_cross_calls_expr(
    expr: &mut Expr,
    functions: &HashMap<String, CrossFunction>,
    hidden_args: &[Expr],
) {
    if functions.is_empty() {
        return;
    }
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => {}
        Expr::Select { expr: inner, .. }
        | Expr::Resize { expr: inner, .. }
        | Expr::Unary { expr: inner, .. } => {
            rewrite_cross_calls_expr(inner, functions, hidden_args);
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            for part in parts {
                rewrite_cross_calls_expr(part, functions, hidden_args);
            }
        }
        Expr::Binary { left, right, .. } => {
            rewrite_cross_calls_expr(left, functions, hidden_args);
            rewrite_cross_calls_expr(right, functions, hidden_args);
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            rewrite_cross_calls_expr(condition, functions, hidden_args);
            rewrite_cross_calls_expr(then_expr, functions, hidden_args);
            rewrite_cross_calls_expr(else_expr, functions, hidden_args);
        }
        Expr::Inside { expr: inner, items } => {
            rewrite_cross_calls_expr(inner, functions, hidden_args);
            for item in items {
                match item {
                    InsideItem::Value(e) => rewrite_cross_calls_expr(e, functions, hidden_args),
                    InsideItem::Range { low, high } => {
                        rewrite_cross_calls_expr(low, functions, hidden_args);
                        rewrite_cross_calls_expr(high, functions, hidden_args);
                    }
                }
            }
        }
        Expr::Call {
            callee,
            args,
            arg_order,
        } => {
            for arg in args.iter_mut().flatten() {
                rewrite_cross_calls_expr(arg, functions, hidden_args);
            }
            if let Callee::Subroutine(name) = callee
                && let Some(info) = functions.get(name.as_str())
            {
                *name = info.mangled.clone();
                if !hidden_args.is_empty() {
                    let shift = hidden_args.len();
                    let mut prefixed: Vec<Option<Expr>> =
                        hidden_args.iter().cloned().map(Some).collect();
                    prefixed.append(args);
                    *args = prefixed;
                    if !arg_order.is_empty() {
                        let mut new_order: Vec<usize> = (0..shift).collect();
                        new_order.extend(arg_order.iter().map(|&idx| idx + shift));
                        *arg_order = new_order;
                    }
                }
            }
        }
    }
}

/// Rewrite calls to cross-body functions inside `stmt`.
pub(super) fn rewrite_cross_calls_stmt(
    stmt: &mut Stmt,
    functions: &HashMap<String, CrossFunction>,
    hidden_args: &[Expr],
) {
    if functions.is_empty() {
        return;
    }
    stmt.visit_mut(
        &mut |expr| rewrite_cross_calls_expr(expr, functions, hidden_args),
        &mut |_| {},
        &mut |_| {},
    );
    rewrite_stmt_calls(stmt, functions, hidden_args);
}

fn rewrite_stmt_calls(
    stmt: &mut Stmt,
    functions: &HashMap<String, CrossFunction>,
    hidden_args: &[Expr],
) {
    match stmt {
        Stmt::Call {
            name,
            args,
            arg_order,
            ..
        } => {
            if let Some(info) = functions.get(name.as_str()) {
                *name = info.mangled.clone();
                if !hidden_args.is_empty() {
                    let shift = hidden_args.len();
                    let mut prefixed: Vec<Option<Expr>> =
                        hidden_args.iter().cloned().map(Some).collect();
                    prefixed.append(args);
                    *args = prefixed;
                    if !arg_order.is_empty() {
                        let mut new_order: Vec<usize> = (0..shift).collect();
                        new_order.extend(arg_order.iter().map(|&idx| idx + shift));
                        *arg_order = new_order;
                    }
                }
            }
        }
        Stmt::DelayedNonblocking {
            control,
            assignment,
            ..
        } => {
            rewrite_stmt_calls(control, functions, hidden_args);
            rewrite_stmt_calls(assignment, functions, hidden_args);
        }
        Stmt::If {
            then_body,
            else_body,
            ..
        } => {
            for s in then_body.iter_mut().chain(else_body.iter_mut()) {
                rewrite_stmt_calls(s, functions, hidden_args);
            }
        }
        Stmt::Case { items, default, .. } => {
            for item in items {
                for s in &mut item.body {
                    rewrite_stmt_calls(s, functions, hidden_args);
                }
            }
            if let Some(default_body) = default {
                for s in default_body {
                    rewrite_stmt_calls(s, functions, hidden_args);
                }
            }
        }
        Stmt::Loop {
            init, step, body, ..
        } => {
            for s in init
                .iter_mut()
                .chain(step.iter_mut())
                .chain(body.iter_mut())
            {
                rewrite_stmt_calls(s, functions, hidden_args);
            }
        }
        Stmt::Block { body, .. } | Stmt::Postponed(body) => {
            for s in body {
                rewrite_stmt_calls(s, functions, hidden_args);
            }
        }
        Stmt::WaitImplicit { reads, .. } => {
            for s in reads {
                rewrite_stmt_calls(s, functions, hidden_args);
            }
        }
        Stmt::Fork { branches, .. } => {
            for branch in branches {
                for s in branch {
                    rewrite_stmt_calls(s, functions, hidden_args);
                }
            }
        }
        _ => {}
    }
}

/// Synthesize `CrossValType`/`CrossQueueType` and lower every `CrossItem::Function`
/// of every cross in `site` (IEEE 1800-2023 19.6.1.3, 19.6.1.4).
fn prepare_crosses(
    site: &Site<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    sampled: &Sampled,
    object: &Option<Type>,
) -> Converted<(Vec<CrossEnv>, Vec<Subroutine>)> {
    let native = site.tree.declarations();
    let layout = covergroups::Layout::of_with_hidden(
        native,
        site.declaration(),
        &site.model.hidden_points,
        &site.model.cross_bindings,
    );
    let mut envs = Vec::new();
    let mut lowered = Vec::new();
    let mut cross_index = 0usize;
    for (item_idx, item) in site.declaration().items.iter().enumerate() {
        let celox_sv_syntax::CoverageItem::Cross(cross) = item else {
            continue;
        };
        let cross_points = &layout.crosses[cross_index].1;
        let owner = site.item_owner(item_idx);
        let (env, subs) = match (owner, site.class) {
            (Some(owner_name), Some(current)) if current.name != owner_name => {
                let (owner_env, owner_aliases) = classes::specializations::scope(
                    session,
                    owner_name,
                    site.outer.declaration_env,
                    site.outer.type_aliases,
                );
                let (owner_dims, owner_literals) = classes::specializations::body_scope(
                    session,
                    owner_name,
                    site.outer.item_dimensions,
                    site.outer.literals,
                );
                let owner_class =
                    classes::class(site.tree, session, owner_name, &owner_env, &owner_aliases)?;
                let owner_object = Some(classes::handle(&mut session.types, owner_name));
                let owner_site = Site {
                    declaration_env: &owner_env,
                    item_dimensions: &owner_dims,
                    literals: &owner_literals,
                    class: Some(&owner_class),
                    ..*site
                };
                prepare_one_cross(
                    &owner_site,
                    session,
                    state,
                    sampled,
                    &owner_object,
                    cross,
                    cross_index,
                    cross_points,
                )?
            }
            _ => prepare_one_cross(
                site,
                session,
                state,
                sampled,
                object,
                cross,
                cross_index,
                cross_points,
            )?,
        };
        envs.push(env);
        lowered.extend(subs);
        cross_index += 1;
    }
    Ok((envs, lowered))
}

#[allow(clippy::too_many_arguments)]
fn prepare_one_cross(
    site: &Site<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    sampled: &Sampled,
    object: &Option<Type>,
    cross: &celox_sv_syntax::Cross,
    cross_index: usize,
    cross_points: &[u32],
) -> Converted<(CrossEnv, Vec<Subroutine>)> {
    let native = site.tree.declarations();
    let mut lowered = Vec::new();
    let mut used_names = HashSet::default();
    let fields: Vec<(String, Type, Option<Expr>)> = cross_points
        .iter()
        .enumerate()
        .map(|(pos, &pt)| {
            let base = sampled.points[pt as usize].name.clone();
            let field_name = if used_names.insert(base.clone()) {
                base
            } else {
                format!("${pos}")
            };
            (field_name, sampled.items[pt as usize].clone(), None)
        })
        .collect();
    let owner: Arc<str> = format!("{}::$cross{cross_index}::CrossValType", site.model.name).into();
    let mut val_type = unpacked_structs::native_type(
        &site.tree.functions,
        owner,
        None,
        fields,
        site.declaration_env,
    )
    .ok_or_else(|| {
        unsupported("covergroup CrossValType for these coverpoint types (IEEE 1800-2023 19.6.1.3)")
    })?;
    semantic_types::bind_declared(
        &mut session.types,
        &site.tree.functions,
        &mut val_type,
        site.declaration_env,
    );
    let queue_type =
        containers::queue_of(val_type.clone(), site.tree, session, site.item_dimensions)?;

    let mut cross_aliases = site.item_dimensions.type_aliases.clone();
    cross_aliases.insert("CrossValType".to_owned(), val_type.clone());
    cross_aliases.insert("CrossQueueType".to_owned(), queue_type.clone());

    let mut functions: HashMap<String, CrossFunction> = HashMap::default();
    let mut parsed: Vec<(
        &celox_sv_syntax::Subroutine,
        String,
        String,
        Vec<(String, ParamDirection, Type, Option<ExprId>)>,
        Option<Type>,
    )> = Vec::new();
    for body_item in &cross.body_items {
        let CrossItem::Function(func) = body_item else {
            continue;
        };
        let fn_name = instances::normalize_identifier(&func.name.spelling);
        let mangled = format!("{}::$cross{cross_index}::{fn_name}", site.model.name);
        let params = subroutines::subroutine_param_declarations(
            func,
            site.tree,
            session,
            &site.item_dimensions.const_env,
            &cross_aliases,
        )?;
        let mut formal_names = HashSet::default();
        if let Some((dup, ..)) = params
            .iter()
            .find(|(n, ..)| !formal_names.insert(n.as_str()))
        {
            return Err(unsupported(format!("duplicate function argument `{dup}`")));
        }
        let return_type = match func.return_type {
            Some(id)
                if matches!(
                    native.data_type(id).kind,
                    celox_sv_syntax::DataTypeKind::Implicit
                ) =>
            {
                Some(type_binding::implicit_subroutine_type(
                    id,
                    site.tree,
                    session,
                    &site.item_dimensions.const_env,
                    &cross_aliases,
                )?)
            }
            Some(id) => type_binding::procedural_type(
                id,
                native,
                site.tree,
                session,
                &site.item_dimensions.const_env,
                &cross_aliases,
            )?,
            None => None,
        };
        let cross_ctx = PackedDimensions::new(
            HashMap::default(),
            &site.item_dimensions.const_env,
            &cross_aliases,
        );
        let return_type = return_type
            .map(|ty| {
                unpacked_structs::record_array_storage(ty, site.tree, &session.types, &cross_ctx)
            })
            .transpose()?;
        let arguments = params
            .iter()
            .map(|(n, direction, _, default)| FunctionArgumentMetadata {
                name: n.clone(),
                direction: *direction,
                has_default: default.is_some(),
            })
            .collect();
        let return_meta = FunctionReturnMetadata::from_type(
            site.tree,
            session,
            return_type.as_ref(),
            arguments,
            &cross_ctx,
        );
        let param_shapes = Arc::new(
            params
                .iter()
                .map(|(_, _, ty, _)| dimensions_from_type(ty))
                .collect::<Vec<_>>(),
        );
        let directions = params.iter().map(|(_, dir, _, _)| *dir).collect::<Vec<_>>();
        let param_names = params
            .iter()
            .map(|(n, _, _, _)| n.clone())
            .collect::<Vec<_>>();
        functions.insert(
            fn_name.clone(),
            CrossFunction {
                mangled: mangled.clone(),
                return_meta,
                param_shapes,
                directions,
                param_names,
            },
        );
        parsed.push((func, fn_name, mangled, params, return_type));
    }

    if !parsed.is_empty() {
        let mut cross_dims = site.item_dimensions.clone();
        cross_dims.type_aliases = cross_aliases.clone();
        for (fn_name, info) in &functions {
            cross_dims
                .function_return_types
                .insert(fn_name.clone(), info.return_meta.clone());
            Arc::make_mut(&mut cross_dims.subroutine_param_shapes)
                .insert(fn_name.clone(), Arc::clone(&info.param_shapes));
            Arc::make_mut(&mut cross_dims.subroutine_directions)
                .insert(fn_name.clone(), info.directions.clone());
            Arc::make_mut(&mut cross_dims.subroutine_param_names)
                .insert(fn_name.clone(), info.param_names.clone());
        }
        for (func, fn_name, mangled, params, return_type) in parsed {
            let sub = lower_cross_function(
                site,
                session,
                state,
                &cross_dims,
                &functions,
                object,
                func,
                &fn_name,
                &mangled,
                params,
                return_type,
            )?;
            lowered.push(sub);
        }
    }

    Ok((
        CrossEnv {
            val_type,
            queue_type,
            functions,
        },
        lowered,
    ))
}

#[allow(clippy::too_many_arguments)]
fn lower_cross_function(
    site: &Site<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    cross_dims: &PackedDimensions,
    functions: &HashMap<String, CrossFunction>,
    object: &Option<Type>,
    func: &celox_sv_syntax::Subroutine,
    fn_name: &str,
    mangled: &str,
    params: Vec<(String, ParamDirection, Type, Option<ExprId>)>,
    return_type: Option<Type>,
) -> Converted<Subroutine> {
    let Site {
        model,
        tree,
        declaration_env,
        item,
        literals,
        class,
        ..
    } = *site;
    let mut builder = BodyBuilder::new(
        tree,
        session,
        cross_dims,
        state,
        system_functions::Body::Subroutine,
    );
    builder.automatic = true;
    builder.set_owner(mangled.to_owned());
    let first_local = builder.state.locals.len();
    builder.push_scope();
    if let Some(class) = class {
        builder.enter_class_scope(class);
    }
    let mut lowered_params = Vec::new();
    let mut hidden_args = Vec::new();
    if let Some(obj_ty) = object {
        let this_local = builder.declare(classes::THIS, obj_ty.clone());
        hidden_args.push(Expr::Ident(this_local.clone()));
        lowered_params.push(SubroutineParam {
            name: this_local,
            source_name: classes::THIS.to_owned(),
            direction: ParamDirection::Input,
            r#type: ir(builder.session, tree, obj_ty.clone(), declaration_env, item),
            default: None,
            leaves: Vec::new(),
        });
    }
    for formal in &model.new_formals {
        if formal.direction.is_reference() {
            continue;
        }
        let local = builder.declare(&formal.name, formal.r#type.clone());
        hidden_args.push(Expr::Ident(local.clone()));
        lowered_params.push(SubroutineParam {
            name: local,
            source_name: formal.name.clone(),
            direction: ParamDirection::Input,
            r#type: ir(
                builder.session,
                tree,
                formal.r#type.clone(),
                declaration_env,
                item,
            ),
            default: None,
            leaves: Vec::new(),
        });
    }
    // Bind defaults before declaring the function's own formals.
    let defaults = params
        .iter()
        .map(|(_, _, ty, default)| {
            default
                .map(|root| {
                    let shape = (!ty.unpacked_ranges.is_empty()
                        || ty.is_unpacked_struct_in(&builder.session.types)
                        || ty.container().is_some())
                    .then(|| dimensions_from_type(ty));
                    let mut value = expression_binding::bind_value(
                        root,
                        tree.declarations(),
                        tree,
                        builder.session,
                        &builder.dims,
                        shape.as_ref(),
                    )?;
                    builder.names.rename_expr(&mut value);
                    rewrite_cross_calls_expr(&mut value, functions, &hidden_args);
                    Ok(value)
                })
                .transpose()
        })
        .collect::<Converted<Vec<_>>>()?;

    builder.push_scope();
    let mut aggregate_formals = Vec::new();
    let mut formal_types: HashMap<String, Type> = HashMap::default();
    for ((source, direction, r#type, _), default) in params.into_iter().zip(defaults) {
        let local = builder.declare(&source, r#type.clone());
        if direction.is_reference() {
            builder.reference_formals.insert(local.clone());
        }
        if r#type.unpacked_ranges.is_empty() && r#type.is_unpacked_struct_in(&builder.session.types)
        {
            aggregate_formals.push((lowered_params.len(), r#type.clone()));
        }
        formal_types.insert(local.clone(), scoped_type(r#type.clone(), declaration_env));
        lowered_params.push(SubroutineParam {
            name: local,
            source_name: source,
            direction,
            r#type: ir(builder.session, tree, r#type, declaration_env, item),
            default,
            leaves: Vec::new(),
        });
    }
    let return_var = return_type
        .as_ref()
        .map(|ty| builder.declare(fn_name, ty.clone()));
    if let (Some(name), Some(ty)) = (&return_var, &return_type) {
        formal_types.insert(name.clone(), scoped_type(ty.clone(), declaration_env));
    }
    builder.return_shape = return_type.as_ref().map(dimensions_from_type);
    let mut body = Vec::new();
    // Initialize fixed-size container outputs/results.
    for name in lowered_params
        .iter()
        .filter(|p| p.direction == ParamDirection::Output)
        .map(|p| &p.name)
        .chain(return_var.iter())
    {
        if let Some(storage) = formal_types
            .get(name)
            .and_then(|ty| ty.container())
            .filter(|s| s.fixed.is_some())
        {
            body.push(assign(name, containers::fixed_default(storage)));
        }
    }
    let mut result_leaves = None;
    if let (Some(result), Some(ty)) = (&return_var, &return_type)
        && ty.is_unpacked_struct_in(&builder.session.types)
    {
        let leaves = builder
            .declare_aggregate(fn_name, ty, None)?
            .into_iter()
            .map(|(leaf, _)| leaf)
            .collect::<Vec<_>>();
        let record = ty
            .unpacked_struct_in(&builder.session.types)
            .expect("unpacked struct result");
        for (leaf_name, leaf) in leaves.iter().zip(record.leaves()) {
            body.push(Stmt::Local {
                name: leaf_name.clone(),
                init: leaf.default,
            });
        }
        result_leaves = Some((result.clone(), leaves));
    }
    let mut aggregate_epilogue = Vec::new();
    for (idx, ty) in &aggregate_formals {
        let param = &lowered_params[*idx];
        let (local, source, direction) = (
            param.name.clone(),
            param.source_name.clone(),
            param.direction,
        );
        let leaves = builder
            .declare_aggregate(&source, ty, None)?
            .into_iter()
            .map(|(leaf, _)| leaf)
            .collect::<Vec<_>>();
        lowered_params[*idx].leaves = leaves.clone();
        if direction.is_reference() {
            continue;
        }
        if direction.is_read() {
            body.push(Stmt::AssignConcat {
                parts: leaves.iter().cloned().map(LValue::Ident).collect(),
                rhs: Expr::Ident(local.clone()),
                nonblocking: false,
            });
        }
        if direction.is_written() {
            aggregate_epilogue.push(assign(
                &local,
                Expr::Concat(leaves.into_iter().map(Expr::Ident).collect()),
            ));
        }
    }
    let statements = builder.native_body(&func.items, &func.authored_statements)?;
    body.extend(statements);
    if !aggregate_epilogue.is_empty() {
        subroutines::before_returns(&mut body, &aggregate_epilogue, return_var.as_deref());
    }
    let mut result_members = Vec::new();
    if let Some((result, leaves)) = result_leaves {
        body.push(assign(
            &result,
            Expr::Concat(leaves.iter().cloned().map(Expr::Ident).collect()),
        ));
        result_members = leaves;
    }
    body.extend(aggregate_epilogue);
    builder.pop_scope();
    builder.pop_scope();
    builder.flush_locator_locals();
    let mut subroutine = Subroutine {
        name: mangled.to_owned(),
        is_task: false,
        automatic: true,
        automatic_locals: builder.state.locals[first_local..]
            .iter()
            .map(|local| local.name.clone())
            .collect(),
        result_leaves: result_members,
        persistent_locals: Vec::new(),
        return_type: return_type.map(|ty| ir(builder.session, tree, ty, declaration_env, item)),
        params: lowered_params,
        return_var,
        body,
        sensitivity_body: Vec::new(),
        class_member: false,
    };
    for stmt in &mut subroutine.body {
        rewrite_cross_calls_stmt(stmt, functions, &hidden_args);
        qualify_stmt(item, stmt);
        substitute_stmt_constants(tree, builder.session, stmt, declaration_env, literals);
    }
    for param in &mut subroutine.params {
        if let Some(default) = &mut param.default {
            item.expr(default);
            *default = substitute_expr_constants_with_parameter_literals(
                tree,
                builder.session,
                default.clone(),
                &item.env,
                literals,
            );
        }
    }
    drop(builder);
    Ok(subroutine)
}

/// The subroutines of covergroup type `model`, which `item` declares, in
/// class `class` when it is embedded, with `N::$counts` and
/// `N::$type_counts` if `counts`, and `N::$spawn` if `spawn` and the type
/// has a clocking event. Nothing is made for a type that cannot be used:
/// its uses report why.
#[allow(clippy::too_many_arguments)]
pub(super) fn lower(
    model: &Covergroup,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    declaration_env: &ConstEnv,
    item_dimensions: &PackedDimensions,
    literals: &HashMap<String, Expr>,
    outer: Option<OuterScope<'_>>,
    state: &mut BodyState<'_>,
    item: &generate::Item,
    class: Option<&classes::Class>,
    counts: bool,
    spawn: bool,
) -> Converted<Vec<Subroutine>> {
    if model.rejection.is_some() {
        return Ok(Vec::new());
    }
    covergroups::name_subroutines(session, model);
    let outer = outer.unwrap_or(OuterScope {
        declaration_env,
        type_aliases: &item_dimensions.type_aliases,
        item_dimensions,
        literals,
    });
    let site = Site {
        model,
        tree,
        declaration_env,
        item_dimensions,
        literals,
        outer,
        item,
        class,
    };
    let handle = classes::handle(&mut session.types, &model.name);
    let object = class.map(|class| classes::handle(&mut session.types, &class.name));
    let key = Expr::Literal(format!("64'd{}", model.key()));
    // `N::$sample` first: it finds the types of the coverpoints and the
    // arguments an instance keeps, which `N::$new` and the descriptor need.
    let (mut sample, sampled) = site.subroutine(
        session,
        state,
        Parts {
            name: model.sample_subroutine(),
            first: Some(match &object {
                Some(object) => (classes::THIS, object.clone()),
                None => (HANDLE, handle.clone()),
            }),
            // The `ref` formals of `new` are read where they are at each
            // sample (19.3): the caller passes the variables a declaration
            // of an instance names (see `procedural::covergroup_sites`).
            formals: model
                .references()
                .map(|(_, formal)| formal.clone())
                .chain(model.sample_formals.iter().cloned())
                .collect(),
            result: None,
        },
        |builder, first| {
            let first = first.expect("the object or the handle");
            let (body, sampled) = sample::body(&site, builder, first, &handle)?;
            Ok((None, body, sampled))
        },
    )?;
    let (cross_envs, cross_subroutines) =
        prepare_crosses(&site, session, state, &sampled, &object)?;
    let (mut new, descriptor) = site.subroutine(
        session,
        state,
        Parts {
            name: model.new_subroutine(),
            first: object.clone().map(|object| (classes::THIS, object)),
            formals: model.new_formals.clone(),
            result: Some(handle.clone()),
        },
        |builder, _| {
            let (instance, body, descriptor) =
                construct::body(&site, builder, &handle, sampled, &cross_envs)?;
            Ok((Some(instance), body, descriptor))
        },
    )?;
    let (register, ()) = site.subroutine(
        session,
        state,
        Parts {
            name: model.type_subroutine(),
            first: None,
            formals: Vec::new(),
            result: Some(classes::unsigned_type(64)),
        },
        |builder, _| {
            Ok((
                Some(builder.declare("$type", classes::unsigned_type(64))),
                vec![
                    Stmt::If {
                        condition: coverage(CoverageOp::Registered, vec![key.clone()]),
                        then_body: Vec::new(),
                        else_body: vec![Stmt::Eval(coverage(
                            CoverageOp::Register(Arc::new(descriptor)),
                            vec![key.clone()],
                        ))],
                    },
                    Stmt::Return(Some(key.clone())),
                ],
                (),
            ))
        },
    )?;
    // Virtual dispatch for `covergroup extends` (IEEE 1800-2023 19.4.1):
    // when a concrete derived class extends this embedded covergroup, calls to
    // base `$new`, `$sample`, and `$spawn` dispatch on the runtime class ID of
    // `this` so `super.new()` and polymorphic `b.cg.sample()` hit the derived
    // covergroup.
    let derived_extenders: Vec<(u32, Arc<Covergroup>)> = if let Some(class) = class {
        classes::concrete_derived(
            tree,
            session,
            &class.name,
            declaration_env,
            &item_dimensions.type_aliases,
        )
        .into_iter()
        .filter_map(|(_, derived)| {
            let ext = derived.covergroups.iter().rev().find(|cg| {
                cg.identifier == model.identifier
                    && cg.name != model.name
                    && cg.rejection.is_none()
                    && !session
                        .covergroups
                        .get(&cg.name)
                        .is_some_and(|m| m.rejection.is_some())
            })?;
            Some((derived.id, ext.clone()))
        })
        .collect()
    } else {
        Vec::new()
    };
    let prepend_dispatch = |subroutine: &mut Subroutine,
                            returns_value: bool,
                            target_fn: &dyn Fn(&Covergroup) -> String| {
        if derived_extenders.is_empty() || subroutine.params.is_empty() {
            return;
        }
        let this_name = subroutine.params[0].name.clone();
        let forward_args: Vec<Option<Expr>> = subroutine
            .params
            .iter()
            .map(|p| Some(Expr::Ident(p.name.clone())))
            .collect();
        let items = derived_extenders
            .iter()
            .map(|(class_id, ext)| {
                let target = target_fn(ext);
                let arm_body = if returns_value {
                    vec![Stmt::Return(Some(Expr::Call {
                        callee: Callee::Subroutine(target),
                        args: forward_args.clone(),
                        arg_order: Vec::new(),
                    }))]
                } else {
                    vec![
                        Stmt::Call {
                            name: target,
                            args: forward_args.clone(),
                            arg_order: Vec::new(),
                        },
                        Stmt::Return(None),
                    ]
                };
                CaseItemBase {
                    labels: vec![CaseLabel::Value(Expr::Literal(format!("32'd{class_id}")))],
                    body: arm_body,
                }
            })
            .collect();
        subroutine.body.insert(
            0,
            Stmt::Case {
                kind: CaseKind::Exact,
                selector: classes::object_call(ObjectOp::ClassOf, vec![Expr::Ident(this_name)]),
                items,
                default: None,
            },
        );
    };
    prepend_dispatch(&mut new, true, &Covergroup::new_subroutine);
    prepend_dispatch(&mut sample, false, &Covergroup::sample_subroutine);

    let mut subroutines = vec![register, new, sample];
    subroutines.extend(cross_subroutines);
    if counts {
        for instance in [true, false] {
            subroutines.push(self::counts(&site, session, state, &handle, instance)?);
        }
    }
    if spawn
        && model.spawns()
        && let Some(event) = model.event
    {
        // The instances of a type of a module or a program go to the list
        // its sampler walks; those of an embedded type, and of a type of a
        // package or the compilation unit, each get a process.
        let list = class
            .is_none()
            .then(|| session.covergroup_instance_lists.get(&model.name).cloned())
            .flatten();
        let (mut spawned, ()) = site.subroutine(
            session,
            state,
            Parts {
                name: model.spawn_subroutine(),
                first: object.map(|object| (classes::THIS, object)),
                formals: vec![Formal {
                    name: HANDLE.to_owned(),
                    direction: ParamDirection::Input,
                    r#type: handle.clone(),
                    default: None,
                }],
                result: Some(handle.clone()),
            },
            |builder, first| {
                let (result, body) = match &list {
                    Some(list) => spawn::listed(builder, list, &handle),
                    None => spawn::body(&site, builder, first, &handle, event)?,
                };
                Ok((Some(result), body, ()))
            },
        )?;
        prepend_dispatch(&mut spawned, true, &Covergroup::spawn_subroutine);
        subroutines.push(spawned);
    }
    Ok(subroutines)
}

/// The subroutines of the scope-level covergroup types the scope being
/// analyzed declares. A package and a compilation unit make those of every
/// type, as another scope may use it; a module or a program makes those of
/// the types it has bound a `new` or a method of, so that a type nothing
/// uses has none.
pub(in crate::ast) fn scope_subroutines(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    packed_dimensions: &PackedDimensions,
    parameter_literals: &HashMap<String, Expr>,
    state: &mut BodyState<'_>,
    every: bool,
) -> Converted<Vec<Subroutine>> {
    if session.covergroups.is_empty() || !(every || !session.covergroup_requests.is_empty()) {
        return Ok(Vec::new());
    }
    let native = tree.declarations();
    let active =
        generate::subroutine_items(tree, session, const_env, &packed_dimensions.type_aliases)?;
    let mut views = generate::ScopeViews::with_literals(packed_dimensions, parameter_literals);
    let mut subroutines = Vec::new();
    for item in active.iter() {
        let celox_sv_syntax::BodyItemKind::Covergroup(id) = native.body_item(item.id).kind else {
            continue;
        };
        if covergroups::place(tree, id) != covergroups::Place::Scope {
            continue;
        }
        let name = covergroups::scope_names(tree, session, id, Some(item.scope_name())).class;
        let Some(model) = session.covergroups.get(&name).cloned() else {
            continue;
        };
        if !every && !session.covergroup_requests.contains(&name) {
            continue;
        }
        let tree = &item.scoped(tree);
        let (item_dimensions, literals) = views.get(item);
        let tree = &item.enter(tree);
        let locals = state.locals.len();
        match lower(
            &model,
            tree,
            session,
            &item.env,
            item_dimensions,
            literals,
            None,
            state,
            item,
            None,
            every || session.covergroup_count_requests.contains(&name),
            every || session.covergroup_spawn_requests.contains(&name),
        ) {
            Ok(lowered) => subroutines.extend(lowered),
            // What the analysis does not support in a type that nothing of
            // the scope uses is rejected where another scope uses the type:
            // the type has no subroutines, and its model says why.
            Err(error)
                if error.is_unsupported() && !session.covergroup_requests.contains(&name) =>
            {
                // The variables of the subroutines that are not made.
                state.locals.truncate(locals);
                let mut model = (*model).clone();
                model.rejection = Some(covergroups::rejected(error));
                session.covergroups.insert(name, Arc::new(model));
            }
            Err(error) => return Err(covergroups::rejected(error)),
        }
    }
    Ok(subroutines)
}
