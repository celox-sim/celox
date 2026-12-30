//! `N::$new` of a covergroup type (IEEE 1800-2023 19.3, 19.5, 19.7), and
//! with it the descriptor of the type.
//!
//! It evaluates what the definition reads when an instance is constructed,
//! the values of its options, the operands of its bins that are no
//! constants and the arrays that are the values of bins, makes the
//! instance, hands it the arguments its samples read and what it evaluated,
//! answers the `with` filters of its bins for each of their values, and
//! builds its bins.

use super::*;
use crate::ast::covergroups::{ITEM, Layout, Level, Member, OptionType, SelectTree};
use celox_sv_syntax::{
    BinsArray, CoverageItem, CoverageOption, CoverpointItem, CrossBins, MatchCount, SelectKind,
    TransitionRepeatKind, TransitionSet,
};
use num_bigint::BigInt;
use system_functions::{ContainerKind, ContainerOp};

/// What `N::$new` evaluates and hands to the heap before it builds the
/// instance, as the options and bins of the definition are compiled.
struct Construction<'x> {
    site: &'x Site<'x>,
    /// The variable of the handle of the instance.
    instance: String,
    inputs: Vec<heap::InputDescriptor>,
    /// The evaluation of the inputs into variables, in authored order.
    evaluate: Vec<Stmt>,
    /// The calls that hand the variables over.
    hand_over: Vec<Stmt>,
    options: Vec<heap::OptionInit>,
    /// The element types of the arrays that are the values of bins
    /// (19.5.1.2), by set index.
    sets: Vec<heap::ValueType>,
    /// The `with` filters a construction answers (19.5.1.1), by filter
    /// index, and the loops that answer them, which follow every call of
    /// `hand_over`: the heap takes what was handed over as what the bins
    /// of the instance depend on when the first filter is asked.
    filters: Vec<heap::FilterDescriptor>,
    answer: Vec<Stmt>,
    /// Cross `with` filter loops (19.6.1.2), emitted after all coverpoint
    /// filter loops so coverpoints can be built before cross filters run.
    cross_answer: Vec<Stmt>,
    /// What the `with` expressions read that is no constant, which is
    /// handed over as an input: an instance whose inputs are those of an
    /// earlier one takes its bins without asking its filters again.
    keyed: Vec<Expr>,
    /// Whether building an instance may warn of what the analysis could
    /// not warn of: a bin operand, an element of an array or
    /// `option.auto_bin_max` that is known only then (19.5.7), or a
    /// wildcard value that is matched as a pattern (19.5.4), and a type
    /// that assigns `option.detect_overlap`.
    warns: bool,
    /// The `type_option` assignments of the definition, by item (19.7.1).
    type_options: Vec<(u32, heap::TypeOptionId, TypeValue)>,
    /// Active declaring class override while binding an inherited `covergroup extends` item.
    active_class: Option<classes::Class>,
    /// Active parameter literals override while binding an inherited `covergroup extends` item.
    active_literals: Option<HashMap<String, Expr>>,
}

/// The constant value of a `type_option` member (19.7.1).
enum TypeValue {
    Int(i32),
    Bit(bool),
    Real(u64),
    Text(String),
}

/// The low 32 bits of `literal` as an `int` variable holds it once it is
/// assigned: extended by its sign where it is narrower, and with 0 for an x
/// or z bit (IEEE 1800-2023 6.11.2).
fn int_value(literal: &crate::typecheck::IntegralLiteral) -> i32 {
    let width = literal.width as u32;
    let ones = (BigUint::from(1u8) << width) - 1u8;
    let known = &literal.value & (&ones ^ (&literal.mask & &ones));
    let mut word = known.iter_u32_digits().next().unwrap_or(0);
    if literal.signed && (1..32).contains(&width) && word >> (width - 1) & 1 != 0 {
        word |= u32::MAX << width;
    }
    word as i32
}

/// A bin declaration as `N::$new` compiles it.
struct Declared<'x> {
    /// The coverpoint of the bin, with the bins declared before it.
    point: &'x heap::PointDescriptor,
    /// The type of the variable of the coverpoint, which `item` has in a
    /// `with` expression (19.5.1.1).
    item: &'x Type,
    bits: BinBits,
    name: String,
    /// What messages call the bin.
    place: String,
}

impl Construction<'_> {
    fn scope_class(&self) -> Option<&classes::Class> {
        self.active_class.as_ref().or(self.site.class)
    }

    fn scope_literals(&self) -> &HashMap<String, Expr> {
        self.active_literals.as_ref().unwrap_or(self.site.literals)
    }

    fn cg(&self) -> Expr {
        Expr::Ident(self.instance.clone())
    }

    /// Integral or real input `value` of `ty`, evaluated into a variable of `local`.
    fn integral_input(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        mut value: Expr,
        ty: heap::ValueType,
        local: Type,
    ) -> u32 {
        builder.rename_expr(&mut value);
        self.renamed_input(builder, value, ty, local)
    }

    /// [`Self::integral_input`] of a value that names the variables of the
    /// body as the body names them.
    fn renamed_input(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        value: Expr,
        ty: heap::ValueType,
        local: Type,
    ) -> u32 {
        let index = self.inputs.len() as u32;
        self.inputs.push(heap::InputDescriptor::Integral(ty));
        let local = builder.declare(&format!("$input{index}"), local);
        self.evaluate.push(assign(&local, value));
        self.hand_over.push(Stmt::Eval(coverage(
            CoverageOp::Input {
                index,
                width: ty.width,
                signed: ty.signed,
                float: ty.real,
            },
            vec![self.cg(), Expr::Ident(local)],
        )));
        index
    }

    /// Evaluate `value` as a constant string expression (string literal,
    /// string parameter, concatenation, replication, `$sformatf`, or packed
    /// constant bytes; IEEE 1800-2023 6.16, 19.7.1).
    fn constant_text(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        value: ExprId,
    ) -> Converted<Option<String>> {
        let native = self.site.tree.declarations();
        if let ExprKind::Literal(text) = &native
            .expression(expression_binding::ungroup(value, native))
            .kind
            && let Some(bytes) = expression_binding::string_literal_bytes(text)
            && let Ok(text) = String::from_utf8(bytes)
        {
            return Ok(Some(text));
        }
        let ty = randomization::string_type();
        let bound = builder.covergroup_value(value, Some(&ty))?;
        let substituted = substitute_expr_constants_with_parameter_literals(
            &builder.tree,
            builder.session,
            bound,
            &builder.dims.const_env,
            self.scope_literals(),
        );
        let Some(literal) = builder.covergroup_constant(&substituted) else {
            return Ok(None);
        };
        if literal.mask.bits() != 0 {
            return Ok(None);
        }
        let raw = literal.value.to_bytes_be();
        let width = literal.width.div_ceil(8);
        let mut padded = vec![0u8; width.saturating_sub(raw.len())];
        padded.extend(&raw[raw.len().saturating_sub(width)..]);
        padded.retain(|&byte| byte != 0);
        Ok(String::from_utf8(padded).ok())
    }

    /// The value of the string option that `value` assigns: its text where
    /// it is a constant string expression, else a string input.
    fn text(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        value: ExprId,
    ) -> Converted<heap::OptionValue> {
        if let Some(text) = self.constant_text(builder, value)? {
            return Ok(heap::OptionValue::String(text));
        }
        let ty = randomization::string_type();
        let value = builder.covergroup_value(value, Some(&ty))?;
        Ok(heap::OptionValue::StringInput(
            self.string_input(builder, value),
        ))
    }

    /// String input `value`, evaluated into a variable.
    fn string_input(&mut self, builder: &mut BodyBuilder<'_, '_, '_>, mut value: Expr) -> u32 {
        builder.rename_expr(&mut value);
        let index = self.inputs.len() as u32;
        self.inputs.push(heap::InputDescriptor::String);
        let local = builder.declare(&format!("$input{index}"), randomization::string_type());
        self.evaluate.push(assign(&local, value));
        self.hand_over.push(Stmt::Eval(coverage(
            CoverageOp::InputString { index },
            vec![self.cg(), Expr::Ident(local)],
        )));
        index
    }

    /// `type_option.member = value` of item `item` of the definition
    /// (19.7.1): a constant expression, which is part of the descriptor of
    /// the type.
    fn type_option(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        item: u32,
        option: &CoverageOption,
        member: Member,
        kind: OptionType,
    ) -> Converted<()> {
        let model = self.site.model;
        let name = instances::normalize_identifier(&option.member.spelling);
        let place = || format!("`type_option.{name}` of covergroup `{}`", model.display);
        let not_constant = || {
            invalid(format!(
                "{} is assigned a value that is not a constant expression (IEEE 1800-2023 19.7.1)",
                place()
            ))
        };
        let value = match kind {
            OptionType::Text => {
                let native = self.site.tree.declarations();
                if let Ok(ty) = expression_types::type_of(
                    &builder.tree,
                    builder.session,
                    option.value,
                    native,
                    &builder.dims,
                ) && !matches!(
                    builder.session.types.data(ty),
                    semantic_types::TyData::String | semantic_types::TyData::Packed(_)
                ) {
                    return Err(invalid(format!(
                        "{} is assigned a value that is not assignment compatible with `string` (IEEE 1800-2023 19.7.1)",
                        place()
                    )));
                }
                let text = self
                    .constant_text(builder, option.value)?
                    .ok_or_else(not_constant)?;
                TypeValue::Text(text)
            }
            OptionType::Int | OptionType::Bit => {
                let ty = if kind == OptionType::Int {
                    int_type()
                } else {
                    packed_type(1, false, false)
                };
                builder.covergroup_assignable(option.value, &ty, place)?;
                let value = builder.covergroup_value(option.value, Some(&ty))?;
                let bits = match builder.covergroup_constant(&value) {
                    Some(literal) => int_value(&literal),
                    // A `real` constant, which an `int` or `bit` variable
                    // takes rounded (6.12.1).
                    None => self
                        .real_constant(builder, option.value)
                        .ok_or_else(not_constant)?,
                };
                if kind == OptionType::Bit {
                    TypeValue::Bit(bits & 1 != 0)
                } else {
                    // "The specified weight shall be a non-negative integral
                    // value" (Table 19-3).
                    if member == Member::Type(heap::TypeOptionId::Weight) && bits < 0 {
                        return Err(invalid(format!(
                            "{} is assigned the negative weight {bits} (IEEE 1800-2023 19.7.1)",
                            place()
                        )));
                    }
                    TypeValue::Int(bits)
                }
            }
            OptionType::Real => {
                let ty = type_binding::builtin_type("real", None).expect("builtin real type");
                builder.covergroup_assignable(option.value, &ty, place)?;
                let real = match builder.covergroup_real_constant(option.value) {
                    Some(real) => real,
                    None => {
                        let value = builder.covergroup_value(option.value, Some(&ty))?;
                        let literal = builder
                            .covergroup_constant(&value)
                            .ok_or_else(not_constant)?;
                        if literal.mask.bits() != 0 {
                            return Err(invalid(format!(
                                "{} must be a positive finite real value (IEEE 1800-2023 19.7.1)",
                                place()
                            )));
                        }
                        bigint_to_f64(&integral_constant_bigint(&constant(literal, None)))
                    }
                };
                if !real.is_finite() || real <= 0.0 {
                    return Err(invalid(format!(
                        "{} must be a positive finite real value (IEEE 1800-2023 19.7.1)",
                        place()
                    )));
                }
                TypeValue::Real(real.to_bits())
            }
        };
        if let Member::Type(option) = member {
            self.type_options.push((item, option, value));
        }
        Ok(())
    }

    /// Native expression `value` as a `real` constant converted to an `int`
    /// as an assignment converts it (6.12.1, 6.24.1): rounded, ties away
    /// from zero, and the low 32 bits of the result. None for a value that
    /// is no `real` constant.
    fn real_constant(&self, builder: &mut BodyBuilder<'_, '_, '_>, value: ExprId) -> Option<i32> {
        let constant =
            constant_binding::bind(value, &builder.tree, builder.session, &builder.dims).ok()??;
        let real = crate::typecheck::eval_const_real_expr(&constant, &*builder.dims.const_env)?;
        if !real.is_finite() {
            return Some(0);
        }
        Some(real.round().rem_euclid(4_294_967_296.0) as u32 as i32)
    }

    /// `option.member = value` of item `item` of the definition (19.7): an
    /// ordinary expression of the scope of `new`, assigned to a variable of
    /// the type of the member (19.10) as a declaration assigns its
    /// initializer. `type_option.member = value` is [`Self::type_option`].
    fn option(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        item: u32,
        option: &CoverageOption,
        level: Level,
    ) -> Converted<()> {
        let model = self.site.model;
        let (member, kind) = covergroups::option_member(option, level, &model.display)??;
        let id = match member {
            Member::Option(id) => id,
            Member::Type(_) | Member::Strobe => {
                return self.type_option(builder, item, option, member, kind);
            }
        };
        // The heap warns of the bins of a coverpoint that overlap.
        if id == heap::OptionId::DetectOverlap {
            self.warns = true;
        }
        let value = match kind {
            OptionType::Text => self.text(builder, option.value)?,
            OptionType::Real => unreachable!("`real_interval` is a `type_option`"),
            OptionType::Int | OptionType::Bit => {
                let (ty, value_type) = if kind == OptionType::Int {
                    (int_type(), heap::ValueType::integral(32, true))
                } else {
                    (
                        packed_type(1, false, false),
                        heap::ValueType::integral(1, false),
                    )
                };
                let value = builder.covergroup_value(option.value, Some(&ty))?;
                let folded = builder.covergroup_constant(&value);
                // The heap warns where it makes one automatic bin for a
                // maximum below 1.
                if id == heap::OptionId::AutoBinMax
                    && folded.as_ref().is_none_or(|literal| {
                        crate::typecheck::integral_literal_as_i128(literal, literal.signed)
                            .is_none_or(|value| value <= 0)
                    })
                {
                    self.warns = true;
                }
                heap::OptionValue::Operand(match folded {
                    Some(literal) => heap::Operand::Constant(constant(literal, None)),
                    None => {
                        heap::Operand::Input(self.integral_input(builder, value, value_type, ty))
                    }
                })
            }
        };
        self.options.push(heap::OptionInit {
            item,
            option: id,
            value,
        });
        Ok(())
    }

    /// Check what operand `root` of a bin names (19.5): as variables only
    /// constants, arguments of the covergroup and, in an embedded
    /// covergroup, constants of its class; of system functions only those
    /// whose call is a constant. In a `with` expression, which `item`
    /// tells, `item` is the value the filter is asked about (19.5.1.1).
    /// `place` names the bin. The result is what the operand reads: the
    /// names that are not constants of the scope, each with the members
    /// selected of it.
    fn check_operand(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        root: ExprId,
        place: &str,
        item: bool,
    ) -> Converted<Vec<ExprId>> {
        if item {
            self.check_operand_with(builder, root, place, &[ITEM])
        } else {
            self.check_operand_with(builder, root, place, &[])
        }
    }

    fn check_operand_with(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        root: ExprId,
        place: &str,
        extra_locals: &[&str],
    ) -> Converted<Vec<ExprId>> {
        let model = self.site.model;
        let native = self.site.tree.declarations();
        // The system function calls that are constants: what they are
        // called with is not looked at, as a variable in `$bits(v)` is not
        // read.
        let mut constant_calls = Vec::new();
        // What the calls call, which names no variable, and the member
        // selects that are read: the walk of the names below does not see
        // the member of one.
        let mut callees = Vec::new();
        let mut members = Vec::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            let kind = &native.expression(id).kind;
            // A system function, called with or without parentheses.
            let system = match kind {
                ExprKind::Call { expression, .. } => match &native.expression(*expression).kind {
                    ExprKind::Name(name) => Some(name),
                    _ => None,
                },
                ExprKind::Name(name) => Some(name),
                _ => None,
            }
            .filter(|name| name.spelling.starts_with('$'));
            if let Some(name) = system {
                let folds = builder
                    .covergroup_value(id, None)
                    .ok()
                    .is_some_and(|value| {
                        matches!(value, Expr::Literal(_))
                            || builder.covergroup_constant(&value).is_some()
                    })
                    || builder.covergroup_is_real_constant(id);
                if !folds {
                    return Err(invalid(format!(
                        "the call of `{}` in {place} is not a constant system function call (IEEE 1800-2023 19.5)",
                        name.spelling
                    )));
                }
                constant_calls.push(native.expression(id).tokens);
                continue;
            }
            match kind {
                ExprKind::Call { expression, .. } => callees.push(*expression),
                ExprKind::Member { .. } if !callees.contains(&id) => members.push(id),
                _ => {}
            }
            kind.map_expressions(|child| {
                pending.push(child);
                child
            });
        }
        for id in &members {
            self.check_member(builder, *id, place)?;
        }
        // `id` with the members that are selected of it and read.
        let selected = |mut whole: ExprId| {
            while let Some(select) = members.iter().copied().find(|select| {
                matches!(
                    &native.expression(*select).kind,
                    ExprKind::Member { expression, separator, .. }
                        if separator == "."
                            && expression_binding::ungroup(*expression, native) == whole
                )
            }) {
                whole = select;
            }
            whole
        };
        let mut reads = Vec::new();
        for (name, id) in covergroups::variable_names(native, root) {
            let at = native.expression(id).tokens;
            if constant_calls
                .iter()
                .any(|call| call.start <= at.start && at.end <= call.end)
                || extra_locals.contains(&name.as_str())
            {
                continue;
            }
            // "Only constant expressions (see 11.2.1), global and instance
            // constants ..., or non-ref arguments to the covergroup are
            // allowed to be used as variables in a covergroup_expression"
            // (19.5): a bin value, a `with` filter, a set expression, an
            // `intersect` list.
            if model
                .new_formals
                .iter()
                .any(|formal| formal.name == name && formal.direction.is_reference())
            {
                return Err(invalid(format!(
                    "`{name}` in {place} is a ref argument of the covergroup, which a covergroup_expression cannot read (IEEE 1800-2023 19.5)"
                )));
            }
            if matches!(name.as_str(), "this" | "super")
                || model.new_formals.iter().any(|formal| formal.name == name)
            {
                reads.push(selected(id));
                continue;
            }
            // A constant of the class of an embedded covergroup (19.4,
            // 8.19), or a static member of it. A member of unpacked
            // structure type is not told apart from a constant either:
            // its members are properties of their own.
            if let Some(class) = self.scope_class()
                && (builder.dims.class_static_members.contains(&name)
                    || builder.dims.get(&name).is_none()
                        && (class
                            .property(&name)
                            .is_some_and(|property| property.constant)
                            || class.aggregate(&name).is_some()))
            {
                reads.push(selected(id));
                continue;
            }
            if declared_constant(&builder.dims, &name) {
                continue;
            }
            // Whatever else names a constant binds to its value. A name
            // that is no value by itself, such as that of an instance, is
            // read with the members selected of it (`u.v`). What does not
            // bind as a value at all, such as the name of a type, is no
            // variable.
            let mut whole = id;
            let mut value = builder.covergroup_value(whole, None);
            while value.is_err()
                && let Some(select) = members.iter().copied().find(|select| {
                    matches!(
                        &native.expression(*select).kind,
                        ExprKind::Member { expression, separator, .. }
                            if separator == "."
                                && expression_binding::ungroup(*expression, native) == whole
                    )
                })
            {
                whole = select;
                value = builder.covergroup_value(whole, None);
            }
            let Ok(value) = value else {
                continue;
            };
            if matches!(value, Expr::Literal(_))
                || builder.covergroup_constant(&value).is_some()
                || builder.covergroup_is_real_constant(whole)
            {
                continue;
            }
            return Err(invalid(format!(
                "`{name}` in {place} is neither a constant nor an argument of the covergroup (IEEE 1800-2023 19.5)"
            )));
        }
        Ok(reads)
    }

    /// Check the functions that `value` of a bin calls: one only reads
    /// its arguments (19.5). `place` names the bin.
    fn check_calls(
        &self,
        builder: &BodyBuilder<'_, '_, '_>,
        value: &Expr,
        place: &str,
    ) -> Converted<()> {
        let mut calls = Vec::new();
        subroutine_calls(value, &mut calls);
        let writes = |callee: &String| {
            builder
                .dims
                .subroutine_directions
                .get(callee)
                .is_some_and(|directions| {
                    directions.iter().any(|direction| {
                        matches!(
                            direction,
                            ParamDirection::Output | ParamDirection::Inout | ParamDirection::Ref
                        )
                    })
                })
        };
        if calls.iter().any(writes) {
            return Err(invalid(format!(
                "the function called in {place} has an output, inout or ref argument (IEEE 1800-2023 19.5)"
            )));
        }
        Ok(())
    }

    /// Check member select `id` in an operand of a bin, which no call
    /// calls (19.5): `scope::name` names a constant, and a member of the
    /// object of an embedded covergroup, `this.name` or `super.name`, a
    /// constant of its class. A static property of a class is not told
    /// apart from a constant. The member of anything else is read through
    /// a name, which is checked as the names of the operand are. `place`
    /// names the bin.
    fn check_member(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        id: ExprId,
        place: &str,
    ) -> Converted<()> {
        let native = self.site.tree.declarations();
        let ExprKind::Member {
            expression,
            separator,
            name,
        } = &native.expression(id).kind
        else {
            return Ok(());
        };
        if expression_binding::objects::static_property(
            &builder.tree,
            builder.session,
            id,
            native,
            &builder.dims,
        )?
        .is_some()
        {
            return Ok(());
        }
        let member = instances::normalize_identifier(&name.spelling);
        let scope = match &native
            .expression(expression_binding::ungroup(*expression, native))
            .kind
        {
            ExprKind::Name(scope) => Some(scope.spelling.as_str()),
            _ => None,
        };
        let variable = match (separator.as_str(), scope) {
            // A constant of a package, as the name of one of the scope is.
            ("::", Some(scope))
                if declared_constant(
                    &builder.dims,
                    &scope::qualified_name(
                        &builder.tree,
                        &instances::normalize_identifier(scope),
                        &member,
                    ),
                ) =>
            {
                false
            }
            // A function may be called without parentheses.
            ("::", _) => builder
                .covergroup_value(id, None)
                .ok()
                .is_some_and(|value| {
                    !matches!(
                        value,
                        Expr::Literal(_)
                            | Expr::Call {
                                callee: Callee::Subroutine(_),
                                ..
                            }
                    ) && builder.covergroup_constant(&value).is_none()
                        && !builder.covergroup_is_real_constant(id)
                }),
            (".", Some("this" | "super")) => self.scope_class().is_some_and(|class| {
                class
                    .property(&member)
                    .is_some_and(|property| !property.constant)
            }),
            _ => false,
        };
        if !variable {
            return Ok(());
        }
        let scope = scope.map_or_else(String::new, |scope| format!("{scope}{separator}"));
        Err(invalid(format!(
            "`{scope}{member}` in {place} is neither a constant nor an argument of the covergroup (IEEE 1800-2023 19.5)"
        )))
    }

    /// Operand `root` of a bin of a coverpoint (19.5.1): a constant where
    /// it folds, else an input that `new` evaluates, a call of a function
    /// among it. `place` names the bin.
    fn operand(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        root: ExprId,
        place: &str,
    ) -> Converted<heap::Operand> {
        self.check_operand(builder, root, place, false)?;
        let ty = builder.covergroup_operand_type(root)?;
        let value = builder.covergroup_value(root, None)?;
        self.check_calls(builder, &value, place)?;
        if let Some(kind) = ty.real {
            return Ok(match builder.covergroup_real_constant(root) {
                Some(real) => heap::Operand::Constant(real_constant_value(kind, real)),
                None => heap::Operand::Input(self.integral_input(
                    builder,
                    value,
                    ty,
                    value_local_type(ty),
                )),
            });
        }
        Ok(match builder.covergroup_constant(&value) {
            Some(literal) => heap::Operand::Constant(constant(literal, Some(ty))),
            None => {
                heap::Operand::Input(self.integral_input(builder, value, ty, value_local_type(ty)))
            }
        })
    }

    /// The bounds of a tolerance range of a bin, `[center +/- tolerance]`
    /// or `[center +%- tolerance]` if `relative` (11.4.13): constants where
    /// both operands fold, else inputs that `new` computes. `place` names
    /// the bin.
    fn tolerance(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        center: ExprId,
        tolerance: ExprId,
        relative: bool,
        place: &str,
    ) -> Converted<(heap::Operand, heap::Operand)> {
        self.check_operand(builder, center, place, false)?;
        self.check_operand(builder, tolerance, place, false)?;
        let ty = builder.covergroup_operand_type(center)?;
        let tolerance_type = builder.covergroup_operand_type(tolerance)?;
        let mut center_value = builder.covergroup_value(center, None)?;
        let mut amount = builder.covergroup_value(tolerance, None)?;
        self.check_calls(builder, &center_value, place)?;
        self.check_calls(builder, &amount, place)?;
        if let Some((low, high)) =
            builder.covergroup_tolerance_constants(center, tolerance, relative)
        {
            return Ok((heap::Operand::Constant(low), heap::Operand::Constant(high)));
        }
        // `new` computes the bounds in variables, whose types say how
        // each step extends and compares: the center and the tolerance in
        // the type of the center, which the bounds are of (11.4.13).
        builder.rename_expr(&mut center_value);
        builder.rename_expr(&mut amount);
        let local = value_local_type(ty);
        let index = self.inputs.len();
        let mut variable = |this: &mut Self, name: &str, ty: Type, value: Expr| {
            let variable = builder.declare(&format!("${name}{index}"), ty);
            this.evaluate.push(assign(&variable, value));
            Expr::Ident(variable)
        };
        let binary = |left: &Expr, op: BinaryOp, right: &Expr| Expr::Binary {
            left: Box::new(left.clone()),
            op,
            right: Box::new(right.clone()),
        };
        let center_value = variable(self, "center", local.clone(), center_value);
        let amount = if ty.real.is_some() {
            if relative {
                let real_ty = type_binding::builtin_type("real", None).expect("builtin real type");
                let r_center = variable(self, "real_center", real_ty.clone(), center_value.clone());
                let r_tol = variable(self, "real_tolerance", real_ty.clone(), amount);
                let r_hundred =
                    variable(self, "real_hundred", real_ty, Expr::Literal("100.0".into()));
                binary(
                    &binary(&r_center, BinaryOp::Mul, &r_tol),
                    BinaryOp::Div,
                    &r_hundred,
                )
            } else {
                amount
            }
        } else if tolerance_type.real.is_some() {
            // Integral center with real tolerance: convert tolerance (or
            // `A * B / 100.0`) to `type(A)` truncating towards zero (11.4.13).
            let real_ty = type_binding::builtin_type("real", None).expect("builtin real type");
            let r_delta = if relative {
                let r_center = variable(self, "real_center", real_ty.clone(), center_value.clone());
                let r_tol = variable(self, "real_tolerance", real_ty.clone(), amount);
                let r_hundred = variable(
                    self,
                    "real_hundred",
                    real_ty.clone(),
                    Expr::Literal("100.0".into()),
                );
                variable(
                    self,
                    "real_delta",
                    real_ty,
                    binary(
                        &binary(&r_center, BinaryOp::Mul, &r_tol),
                        BinaryOp::Div,
                        &r_hundred,
                    ),
                )
            } else {
                variable(self, "real_delta", real_ty, amount)
            };
            Expr::Mux {
                condition: Box::new(binary(&r_delta, BinaryOp::Ge, &Expr::Literal("0.0".into()))),
                then_expr: Box::new(Expr::Call {
                    callee: Callee::System(SystemFunction::Floor),
                    args: vec![Some(r_delta.clone())],
                    arg_order: Vec::new(),
                }),
                else_expr: Box::new(Expr::Call {
                    callee: Callee::System(SystemFunction::Ceil),
                    args: vec![Some(r_delta)],
                    arg_order: Vec::new(),
                }),
            }
        } else if relative {
            // `A * B / 100.0` cut to an integer: each operand, extended by
            // its own signedness as an assignment extends it, in a signed
            // type that holds the product, which is divided towards zero.
            let wide = packed_type((ty.width + tolerance_type.width + 2).max(16), true, true);
            let center_value = variable(self, "wide_center", wide.clone(), center_value.clone());
            let amount = variable(self, "wide_tolerance", wide.clone(), amount);
            let hundred = variable(self, "hundred", wide, Expr::Literal("100".into()));
            binary(
                &binary(&center_value, BinaryOp::Mul, &amount),
                BinaryOp::Div,
                &hundred,
            )
        } else {
            amount
        };
        let amount = variable(self, "tolerance", local.clone(), amount);
        let below = variable(
            self,
            "below",
            local.clone(),
            binary(&center_value, BinaryOp::Sub, &amount),
        );
        let above = variable(
            self,
            "above",
            local.clone(),
            binary(&center_value, BinaryOp::Add, &amount),
        );
        // "the bounds are always considered as [low_bound:high_bound],
        // swapping the two resulting values as necessary".
        let ordered = binary(&below, BinaryOp::Le, &above);
        let choose = |then_expr: &Expr, else_expr: &Expr| Expr::Mux {
            condition: Box::new(ordered.clone()),
            then_expr: Box::new(then_expr.clone()),
            else_expr: Box::new(else_expr.clone()),
        };
        self.warns = true;
        let low = self.renamed_input(builder, choose(&below, &above), ty, local.clone());
        let high = self.renamed_input(builder, choose(&above, &below), ty, local);
        Ok((heap::Operand::Input(low), heap::Operand::Input(high)))
    }

    /// Element `range` of the range list of a bin (19.5.1). `place` names
    /// the bin.
    fn range(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        range: &CoverageRange,
        place: &str,
    ) -> Converted<heap::RangeDescriptor> {
        // The construction resolves a value it alone knows, and warns of
        // one that takes no part (19.5.7).
        let mut operand = |this: &mut Self, root: ExprId| {
            let operand = this.operand(builder, root, place)?;
            this.warns |= matches!(operand, heap::Operand::Input(_));
            Ok::<_, AnalyzerError>(operand)
        };
        Ok(match &range.kind {
            CoverageRangeKind::Value(value) => heap::RangeDescriptor::Value(operand(self, *value)?),
            CoverageRangeKind::Range { low, high } => {
                let mut bound = |bound: &Option<ExprId>| {
                    Ok::<_, AnalyzerError>(match bound {
                        Some(bound) => heap::Bound::Operand(operand(self, *bound)?),
                        // `$`.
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
                let (low, high) = self.tolerance(builder, *center, *tolerance, *relative, place)?;
                heap::RangeDescriptor::Range {
                    low: heap::Bound::Operand(low),
                    high: heap::Bound::Operand(high),
                }
            }
        })
    }

    /// Add element `value` of the values of bin `name` of `point`, written
    /// at `tokens`, to `values`. What the standard has a tool warn of
    /// (19.5.7) is known here for constants: the value, or a part of the
    /// range, takes no part in the bin. The text of it joins `details`.
    /// `wildcard` is whether the declaration of the bin is `wildcard`.
    fn resolved(
        &mut self,
        point: &heap::PointDescriptor,
        wildcard: bool,
        value: heap::RangeDescriptor,
        values: &mut Vec<heap::RangeDescriptor>,
        details: &mut Vec<String>,
    ) {
        let Some(constants) = range_value(&value) else {
            values.push(value);
            return;
        };
        let warnings = heap::resolve_warnings(&point.ty, wildcard, constants);
        if warnings.is_empty() {
            values.push(value);
            return;
        }
        details.extend(warnings);
        // An x or z bit of a value of a wildcard bin stands for 0 and for
        // 1 (19.5.4): the value stays as it is written, and a construction
        // that warns of what only it knows warns of it again.
        let unknown = |operand: &heap::Operand| matches!(operand, heap::Operand::Constant(constant) if constant.mask.bits() != 0);
        let patterned = wildcard
            && match &value {
                heap::RangeDescriptor::Value(value) => unknown(value),
                heap::RangeDescriptor::Range { low, high } => [low, high].into_iter().any(
                    |bound| matches!(bound, heap::Bound::Operand(operand) if unknown(operand)),
                ),
            };
        if patterned {
            values.push(value);
            return;
        }
        // The descriptor has the values that take part in place of the
        // element: a construction, which warns of what only it knows, does
        // not warn of the element again.
        values.extend(
            heap::resolve(&point.ty, constants)
                .items
                .into_iter()
                .map(|item| taking_part(&point.ty, item)),
        );
    }

    /// Warn of what `details` say of the values of bin `name` of item
    /// `item`, written at `tokens`, that take no part in it (19.5.7).
    fn warn(
        &self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        item: &str,
        name: &str,
        details: Vec<String>,
        tokens: celox_sv_syntax::TokenRange,
    ) {
        if details.is_empty() {
            return;
        }
        warnings::append(
            &mut builder.session.diagnostics,
            [warnings::AnalyzerWarning::CovergroupBinValue {
                covergroup: self.site.model.display.clone(),
                item: item.to_owned(),
                bin: name.to_owned(),
                detail: details.join("; "),
                site: source_span(tokens, self.site.tree),
            }],
        );
    }

    /// The size of bin array `name[size]` (19.5.1): a positive number,
    /// which a construction checks where only it knows the value. `place`
    /// names the bin.
    fn size(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        size: ExprId,
        place: &str,
    ) -> Converted<heap::Operand> {
        // "a single positive integral expression".
        let native = self.site.tree.declarations();
        let integral =
            expression_types::type_of(&builder.tree, builder.session, size, native, &builder.dims)
                .is_ok_and(|ty| {
                    matches!(
                        builder.session.types.data(ty),
                        semantic_types::TyData::Packed(_)
                    )
                });
        if !integral {
            return Err(invalid(format!(
                "the number of bins of {place} is not an integral expression (IEEE 1800-2023 19.5.1)"
            )));
        }
        let operand = self.operand(builder, size, place)?;
        if let heap::Operand::Constant(constant) = &operand {
            let positive = constant.mask.bits() == 0
                && constant.value.bits() != 0
                && !(constant.ty.signed
                    && constant.ty.width != 0
                    && constant.value.bit(u64::from(constant.ty.width) - 1));
            if !positive {
                return Err(invalid(format!(
                    "the number of bins of {place} is not positive (IEEE 1800-2023 19.5.1)"
                )));
            }
        }
        Ok(operand)
    }

    /// The `with` expression `with` of a bin of `point` (19.5.1.1), bound
    /// with `item` as a variable of type `item_type`: the variable, the
    /// condition that keeps a value, and whether the values a construction
    /// hands over decide what the filter keeps. `place` names the bin.
    /// With `keyed`, what the expression reads beside `item` and constants
    /// is handed to the construction as inputs for that.
    fn with_expression(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        with: ExprId,
        item_type: &Type,
        place: &str,
        keyed: bool,
    ) -> Converted<(String, Expr, bool)> {
        let native = self.site.tree.declarations();
        builder.push_scope();
        let item = builder.declare(ITEM, item_type.clone());
        let bound = (|| {
            let reads = self.check_operand(builder, with, place, true)?;
            // The result is "assignment compatible with an integral type"
            // (A.2.11, footnote 31).
            let ty = expression_types::type_of(
                &builder.tree,
                builder.session,
                with,
                native,
                &builder.dims,
            )?;
            if !matches!(
                builder.session.types.data(ty),
                semantic_types::TyData::Packed(_)
                    | semantic_types::TyData::Real
                    | semantic_types::TyData::Shortreal
            ) {
                return Err(invalid(format!(
                    "the `with` expression of {place} is not of a type that is assignment compatible with an integral type (IEEE 1800-2023 19.5.1.1)"
                )));
            }
            let mut condition = builder.covergroup_value(with, None)?;
            self.check_calls(builder, &condition, place)?;
            builder.rename_expr(&mut condition);
            // What an object holds is not handed over: a filter that reads
            // one, as a method of it does, is asked by every construction.
            let mut shared = !self.reads_an_object(builder, with);
            if keyed && shared {
                for read in reads {
                    shared &= self.key(builder, read)?;
                }
            }
            Ok((condition, shared))
        })();
        builder.pop_scope();
        let (condition, shared) = bound?;
        Ok((item, condition, shared))
    }

    /// Whether `with` expression `root` reads an object, whose state the
    /// values a construction hands over do not tell: it has a handle among
    /// its operands, such as the object a method is called of or an
    /// argument of a call, or it calls a method of the class of an
    /// embedded covergroup that is not static, which reads the object
    /// that holds the covergroup (19.5 lets a function of a bin read
    /// "global and instance constants").
    fn reads_an_object(&self, builder: &mut BodyBuilder<'_, '_, '_>, root: ExprId) -> bool {
        let native = self.site.tree.declarations();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            let kind = &native.expression(id).kind;
            if let ExprKind::Name(name) = kind
                && let Some(class) = self.scope_class()
                && class
                    .method(&instances::normalize_identifier(&name.spelling))
                    .is_some_and(|method| !method.qualifiers.is_static)
            {
                return true;
            }
            let handle = expression_types::type_of(
                &builder.tree,
                builder.session,
                id,
                native,
                &builder.dims,
            )
            .is_ok_and(|ty| {
                matches!(
                    builder.session.types.data(ty),
                    semantic_types::TyData::Class(_)
                        | semantic_types::TyData::Chandle
                        | semantic_types::TyData::VirtualInterface { .. }
                )
            });
            if handle {
                return true;
            }
            kind.map_expressions(|child| {
                pending.push(child);
                child
            });
        }
        false
    }

    /// Hand the value of `read`, which a `with` expression reads, to the
    /// construction as an input, unless it is a constant or handed over
    /// already: what the filter keeps depends on it. The result is whether
    /// the value is one a construction hands over, an integral value or a
    /// string.
    fn key(&mut self, builder: &mut BodyBuilder<'_, '_, '_>, read: ExprId) -> Converted<bool> {
        let native = self.site.tree.declarations();
        let Ok(value) = builder.covergroup_value(read, None) else {
            return Ok(true);
        };
        if matches!(value, Expr::Literal(_)) || builder.covergroup_constant(&value).is_some() {
            return Ok(true);
        }
        let mut renamed = value.clone();
        builder.rename_expr(&mut renamed);
        if self.keyed.contains(&renamed) {
            return Ok(true);
        }
        let ty =
            expression_types::type_of(&builder.tree, builder.session, read, native, &builder.dims)?;
        match builder.session.types.data(ty) {
            semantic_types::TyData::Packed(_)
            | semantic_types::TyData::Real
            | semantic_types::TyData::Shortreal => {
                let ty = builder.covergroup_operand_type(read)?;
                self.integral_input(builder, value, ty, value_local_type(ty));
            }
            semantic_types::TyData::String => {
                let value = expression_binding::string_operand(value, &builder.dims);
                self.string_input(builder, value);
            }
            _ => return Ok(false),
        }
        self.keyed.push(renamed);
        Ok(true)
    }

    /// The `with` filter `with` of bin declaration `bins`, `declared`
    /// (19.5.1.1). A construction asks it about each value of the bin; for
    /// a bin whose sample evaluates it instead, which its predicate bits
    /// tell, the expression is only checked here.
    fn filter(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        bins: &Bins,
        with: ExprId,
        declared: &Declared<'_>,
    ) -> Converted<heap::BinFilter> {
        let Declared {
            point,
            item: item_type,
            place,
            ..
        } = declared;
        if let Some(bit) = declared.bits.filter {
            self.with_expression(builder, with, item_type, place, false)?;
            return Ok(heap::BinFilter::Predicate(bit));
        }
        // A sample evaluates the filter of one `bins` bin of more values
        // than a construction is asked about; no other bin has that many.
        if !candidates(self.site, builder, bins, &point.ty).enumerable() {
            return Err(unsupported(format!(
                "covergroup with filter over more than {} candidate values on a bin array, `ignore_bins` or `illegal_bins`, or over a wildcard value of more than {} ranges of values (IEEE 1800-2023 19.5.1.1)",
                heap::MAX_FILTER_CANDIDATES,
                heap::MAX_WILDCARD_EXPANSION
            )));
        }
        let (item, condition, shared) =
            self.with_expression(builder, with, item_type, place, true)?;
        let filter = self.filters.len() as u32;
        let mut descriptor = heap::FilterDescriptor::new(vec![point.ty.value_type()]);
        descriptor.shared = shared;
        self.filters.push(descriptor);
        let bit = packed_type(1, false, false);
        let more = builder.declare(&format!("$more{filter}"), bit.clone());
        let keep = builder.declare(&format!("$keep{filter}"), bit);
        let next = |keep: Expr| coverage(CoverageOp::FilterNext { filter }, vec![self.cg(), keep]);
        self.answer.extend([
            assign(&more, next(Expr::Literal("1'b0".into()))),
            Stmt::Loop {
                kind: LoopKind::While,
                init: Vec::new(),
                condition: Some(Expr::Ident(more.clone())),
                step: Vec::new(),
                body: vec![
                    assign(
                        &item,
                        coverage(
                            CoverageOp::FilterItem {
                                filter,
                                component: 0,
                                width: point.ty.width,
                                signed: point.ty.signed,
                                four_state: point.ty.four_state,
                                float: point.ty.real,
                            },
                            vec![self.cg()],
                        ),
                    ),
                    // "for which the expression evaluates to true, as
                    // described in 12.4": an x or z keeps no value.
                    Stmt::If {
                        condition,
                        then_body: vec![assign(&keep, Expr::Literal("1'b1".into()))],
                        else_body: vec![assign(&keep, Expr::Literal("1'b0".into()))],
                    },
                    assign(&more, next(Expr::Ident(keep.clone()))),
                ],
            },
        ]);
        Ok(heap::BinFilter::Enumerate(filter))
    }

    /// Flatten the positional elements of assignment pattern `pattern`
    /// (`'{e1, e2}` or `'{N{e1, e2}}`). Keyed items return `None`.
    fn pattern_elements(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        pattern: ExprId,
        items: &[celox_sv_syntax::PatternItem],
        place: &str,
    ) -> Converted<Option<Vec<ExprId>>> {
        let native = self.site.tree.declarations();
        let pattern_start = native.expression(pattern).tokens.start;
        let mut elements = Vec::new();
        for item in items {
            if item.key.is_some() {
                return Ok(None);
            }
            if let ExprKind::Replication { count, expressions } =
                &native.expression(item.value).kind
                && native.expression(item.value).tokens.start == pattern_start
            {
                let count_val = builder.covergroup_value(*count, None)?;
                self.check_calls(builder, &count_val, place)?;
                let Some(literal) = builder.covergroup_constant(&count_val) else {
                    return Ok(None);
                };
                let Some(times) = known_number(&constant(literal, None))
                    .and_then(|value| usize::try_from(value).ok())
                else {
                    return Err(invalid(format!(
                        "assignment pattern replication count of {place} is not a non-negative constant integer (IEEE 1800-2023 10.9.1)"
                    )));
                };
                let added = times.saturating_mul(expressions.len());
                if elements.len().saturating_add(added) > heap::MAX_BINS_PER_ITEM {
                    return Err(unsupported(format!(
                        "covergroup set expression with more than {} elements (IEEE 1800-2023 19.5.1.2)",
                        heap::MAX_BINS_PER_ITEM
                    )));
                }
                for _ in 0..times {
                    elements.extend(expressions.iter().copied());
                }
            } else {
                elements.push(item.value);
            }
        }
        Ok(Some(elements))
    }

    /// Element [`heap::ValueType`] declared by a typed array assignment pattern
    /// (e.g. `vals_t'{0.1}` where `typedef shortreal vals_t[1]`).
    fn pattern_declared_element_type(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        set: ExprId,
    ) -> Option<heap::ValueType> {
        let native = self.site.tree.declarations();
        let ty =
            expression_types::type_of(&builder.tree, builder.session, set, native, &builder.dims)
                .ok()?;
        let semantic_types::TyData::Array { element, .. } = builder.session.types.data(ty).clone()
        else {
            return None;
        };
        match builder.session.types.data(element) {
            semantic_types::TyData::Real => Some(heap::ValueType::real()),
            semantic_types::TyData::Shortreal => Some(heap::ValueType::shortreal()),
            semantic_types::TyData::Packed(packed) => {
                let width = u32::try_from(packed.bits()).ok().filter(|w| *w != 0)?;
                Some(heap::ValueType::integral(width, packed.signed))
            }
            _ => None,
        }
    }

    /// Infer the element [`heap::ValueType`] of set expression `set`, if
    /// known, for dynamic runtime set construction (e.g. conditional set
    /// expressions).
    fn set_element_type(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        set: ExprId,
    ) -> Option<heap::ValueType> {
        let native = self.site.tree.declarations();
        let set = expression_binding::ungroup(set, native);
        match &native.expression(set).kind {
            ExprKind::Conditional {
                then_expression,
                else_expression,
                ..
            } => {
                let left = self.set_element_type(builder, *then_expression);
                let right = self.set_element_type(builder, *else_expression);
                match (left, right) {
                    (Some(a), Some(b)) => {
                        if a.real.is_some() || b.real.is_some() {
                            Some(
                                if a.real == Some(heap::RealKind::Shortreal)
                                    && b.real == Some(heap::RealKind::Shortreal)
                                {
                                    heap::ValueType::shortreal()
                                } else {
                                    heap::ValueType::real()
                                },
                            )
                        } else {
                            Some(heap::ValueType::integral(
                                a.width.max(b.width),
                                a.signed && b.signed,
                            ))
                        }
                    }
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                }
            }
            ExprKind::Pattern { target, items } => {
                if target.is_some()
                    && let Some(elem_ty) = self.pattern_declared_element_type(builder, set)
                {
                    return Some(elem_ty);
                }
                let mut width = 0u32;
                let mut all_signed = true;
                let mut has_integral = false;
                let mut has_real = false;
                let mut has_shortreal = false;
                for item in items {
                    if item.key.is_some() {
                        return None;
                    }
                    let exprs: Vec<ExprId> = match &native.expression(item.value).kind {
                        ExprKind::Replication { expressions, .. }
                            if native.expression(item.value).tokens.start
                                == native.expression(set).tokens.start =>
                        {
                            expressions.clone()
                        }
                        _ => vec![item.value],
                    };
                    for expr in exprs {
                        if let Ok(ty) = builder.covergroup_operand_type(expr) {
                            match ty.real {
                                Some(heap::RealKind::Real) => has_real = true,
                                Some(heap::RealKind::Shortreal) => has_shortreal = true,
                                None => {
                                    width = width.max(ty.width);
                                    all_signed &= ty.signed;
                                    has_integral = true;
                                }
                            }
                        }
                    }
                }
                if has_real || (has_shortreal && has_integral) {
                    Some(heap::ValueType::real())
                } else if has_shortreal {
                    Some(heap::ValueType::shortreal())
                } else if has_integral {
                    Some(heap::ValueType::integral(width.max(1), all_signed))
                } else {
                    None
                }
            }
            _ => {
                if let Ok(Some(container)) = containers::native_type(
                    set,
                    native,
                    &builder.tree,
                    builder.session,
                    &builder.dims,
                ) {
                    let layout = &container.layout;
                    return match &container.record {
                        Some(record)
                            if !container.element_is_unpacked_struct(&builder.session.types) =>
                        {
                            let field = record.fields[0];
                            Some(if field.real {
                                if field.width == 32 {
                                    heap::ValueType::shortreal()
                                } else {
                                    heap::ValueType::real()
                                }
                            } else {
                                heap::ValueType::integral(field.width, field.signed)
                            })
                        }
                        None if layout.handle.is_none()
                            && container.element.container().is_none() =>
                        {
                            Some(if layout.real {
                                if layout.width == 32 {
                                    heap::ValueType::shortreal()
                                } else {
                                    heap::ValueType::real()
                                }
                            } else {
                                heap::ValueType::integral(layout.width, layout.signed)
                            })
                        }
                        _ => None,
                    };
                }
                let array = expression_binding::native_name(&builder.tree, set, native)?;
                let shape = builder.dims.get(&array)?;
                if shape.unpacked.len() != 1
                    || shape.string
                    || shape.chandle
                    || shape.container().is_some()
                    || shape.structure_declaration().is_some()
                    || shape.class_in(&builder.session.types).is_some()
                {
                    return None;
                }
                if shape.real {
                    return Some(if shape.shortreal {
                        heap::ValueType::shortreal()
                    } else {
                        heap::ValueType::real()
                    });
                }
                let width = shape.packed.iter().try_fold(1usize, |width, dimension| {
                    let dim = eval_ast_const_expr(
                        &builder.tree.functions,
                        &dimension.width,
                        &builder.dims.const_env,
                    )
                    .and_then(|value| usize::try_from(value).ok())?;
                    width.checked_mul(dim)
                })?;
                (width != 0).then(|| {
                    heap::ValueType::integral(u32::try_from(width).unwrap_or(32), shape.signed)
                })
            }
        }
    }

    /// Emit statements into `out` that push every element of set expression
    /// `set` into dynamic set `index` of element type `ty`.
    fn emit_set_pushes(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        set: ExprId,
        index: u32,
        ty: heap::ValueType,
        place: &str,
        out: &mut Vec<Stmt>,
    ) -> Converted<()> {
        let native = self.site.tree.declarations();
        let set = expression_binding::ungroup(set, native);
        let not_supported = || {
            unsupported(
                "covergroup bins of a set expression that is neither a dynamic array, a queue, a fixed-size unpacked array, an assignment pattern, a conditional array expression nor an array parameter with integral or real elements (IEEE 1800-2023 19.5.1.2)",
            )
        };
        let push_stmt = |this: &Self, elem: Expr| {
            Stmt::Eval(coverage(
                CoverageOp::SetPush {
                    set: index,
                    width: ty.width,
                    signed: ty.signed,
                    float: ty.real,
                },
                vec![this.cg(), elem],
            ))
        };
        match &native.expression(set).kind {
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                let mut cond = builder.covergroup_value(*condition, None)?;
                self.check_calls(builder, &cond, place)?;
                if let Some(literal) = builder.covergroup_constant(&cond) {
                    let branch = if matches!(
                        crate::typecheck::integral_literal_truth(&literal),
                        Some(true)
                    ) {
                        *then_expression
                    } else {
                        *else_expression
                    };
                    return self.emit_set_pushes(builder, branch, index, ty, place, out);
                }
                builder.rename_expr(&mut cond);
                let mut then_body = Vec::new();
                let mut else_body = Vec::new();
                self.emit_set_pushes(builder, *then_expression, index, ty, place, &mut then_body)?;
                self.emit_set_pushes(builder, *else_expression, index, ty, place, &mut else_body)?;
                out.push(Stmt::If {
                    condition: cond,
                    then_body,
                    else_body,
                });
                return Ok(());
            }
            ExprKind::Pattern { target, items } => {
                if target.is_some()
                    && expression_types::type_of(
                        &builder.tree,
                        builder.session,
                        set,
                        native,
                        &builder.dims,
                    )
                    .is_ok_and(|ty| {
                        !matches!(
                            builder.session.types.data(ty),
                            semantic_types::TyData::Array { .. }
                        )
                    })
                {
                    return Err(invalid(format!(
                        "the values of {place} are no array (IEEE 1800-2023 19.5.1.2)"
                    )));
                }
                let pattern_elem_ty = target
                    .is_some()
                    .then(|| self.pattern_declared_element_type(builder, set))
                    .flatten();
                let elements = self
                    .pattern_elements(builder, set, items, place)?
                    .ok_or_else(not_supported)?;
                let target_type = value_local_type(ty);
                for elem in elements {
                    self.check_operand(builder, elem, place, false)?;
                    let mut cur_ty = builder.covergroup_operand_type(elem)?;
                    let mut val = builder.covergroup_value(elem, None)?;
                    self.check_calls(builder, &val, place)?;
                    builder.rename_expr(&mut val);
                    if let Some(pat_ty) = pattern_elem_ty
                        && cur_ty != pat_ty
                    {
                        let tmp = builder.declare(
                            &format!("$set_pat{}_{}", index, out.len()),
                            value_local_type(pat_ty),
                        );
                        out.push(assign(&tmp, val));
                        val = Expr::Ident(tmp);
                        cur_ty = pat_ty;
                    }
                    if cur_ty != ty {
                        let tmp = builder.declare(
                            &format!("$set_elem{}_{}", index, out.len()),
                            target_type.clone(),
                        );
                        out.push(assign(&tmp, val));
                        val = Expr::Ident(tmp);
                    }
                    out.push(push_stmt(self, val));
                }
                return Ok(());
            }
            _ => {}
        }
        if expression_types::type_of(&builder.tree, builder.session, set, native, &builder.dims)
            .is_ok_and(|ty| {
                !matches!(
                    builder.session.types.data(ty),
                    semantic_types::TyData::Array { .. }
                )
            })
        {
            return Err(invalid(format!(
                "the values of {place} are no array (IEEE 1800-2023 19.5.1.2)"
            )));
        }
        if let Some(container) =
            containers::native_type(set, native, &builder.tree, builder.session, &builder.dims)?
        {
            if matches!(container.layout.kind, ContainerKind::Associative { .. }) {
                return Err(invalid(format!(
                    "the values of {place} are an associative array (IEEE 1800-2023 19.5.1.2)"
                )));
            }
            let layout = container.layout.clone();
            let elem_ty = match &container.record {
                Some(record) if !container.element_is_unpacked_struct(&builder.session.types) => {
                    let field = record.fields[0];
                    if field.real {
                        if field.width == 32 {
                            heap::ValueType::shortreal()
                        } else {
                            heap::ValueType::real()
                        }
                    } else {
                        heap::ValueType::integral(field.width, field.signed)
                    }
                }
                None if layout.handle.is_none() && container.element.container().is_none() => {
                    if layout.real {
                        if layout.width == 32 {
                            heap::ValueType::shortreal()
                        } else {
                            heap::ValueType::real()
                        }
                    } else {
                        heap::ValueType::integral(layout.width, layout.signed)
                    }
                }
                _ => return Err(not_supported()),
            };
            let mut value = builder.covergroup_value(set, None)?;
            self.check_calls(builder, &value, place)?;
            builder.rename_expr(&mut value);
            let serial = out.len();
            let array = builder.declare(
                &format!("$set{index}_{serial}"),
                containers::of((*container).clone()),
            );
            let at = builder.declare(&format!("$element{index}_{serial}"), int_type());
            out.push(assign(&array, value));
            let binary = |left: Expr, op: BinaryOp, right: Expr| Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
            let mut read = containers::element_read(
                &container,
                &builder.session.types,
                containers::call(
                    ContainerOp::Get,
                    layout.clone(),
                    vec![Expr::Ident(array.clone()), Expr::Ident(at.clone())],
                ),
            );
            let mut body = Vec::new();
            if elem_ty != ty {
                let tmp = builder.declare(&format!("$cast{index}_{serial}"), value_local_type(ty));
                body.push(assign(&tmp, read));
                read = Expr::Ident(tmp);
            }
            body.push(push_stmt(self, read));
            out.push(Stmt::Loop {
                kind: LoopKind::For,
                init: vec![assign(&at, Expr::Literal("0".into()))],
                condition: Some(binary(
                    Expr::Ident(at.clone()),
                    BinaryOp::Lt,
                    containers::call(ContainerOp::Size, layout, vec![Expr::Ident(array)]),
                )),
                step: vec![assign(
                    &at,
                    binary(
                        Expr::Ident(at.clone()),
                        BinaryOp::Add,
                        Expr::Literal("1".into()),
                    ),
                )],
                body,
            });
            return Ok(());
        }
        let array = expression_binding::native_name(&builder.tree, set, native)
            .ok_or_else(not_supported)?;
        let shape = builder
            .dims
            .get(&array)
            .cloned()
            .ok_or_else(not_supported)?;
        if shape.unpacked.len() != 1
            || shape.string
            || shape.chandle
            || shape.container().is_some()
            || shape.structure_declaration().is_some()
            || shape.class_in(&builder.session.types).is_some()
        {
            return Err(not_supported());
        }
        let size = |bound: &ConstExpr| {
            eval_ast_const_expr(&builder.tree.functions, bound, &builder.dims.const_env)
                .and_then(|value| usize::try_from(value).ok())
        };
        let width = if shape.real {
            if shape.shortreal { 32 } else { 64 }
        } else {
            shape
                .packed
                .iter()
                .try_fold(1usize, |width, dimension| {
                    width.checked_mul(size(&dimension.width)?)
                })
                .filter(|width| *width != 0)
                .ok_or_else(not_supported)?
        };
        let count = size(&shape.unpacked[0].width).ok_or_else(not_supported)?;
        let real_kind = shape.real.then_some(if shape.shortreal {
            TypeKind::Shortreal
        } else {
            TypeKind::Real
        });
        let elem_ty = if shape.real {
            if shape.shortreal {
                heap::ValueType::shortreal()
            } else {
                heap::ValueType::real()
            }
        } else {
            heap::ValueType::integral(
                u32::try_from(width).map_err(|_| not_supported())?,
                shape.signed,
            )
        };
        if let Some(whole) = builder
            .dims
            .array_parameter_values
            .get(&array)
            .cloned()
            .and_then(|value| builder.covergroup_constant(&value))
            .filter(|literal| literal.width == count * width)
        {
            let window = (BigUint::from(1u8) << width) - 1u8;
            let target_type = value_local_type(ty);
            for position in 0..count {
                let value = (&whole.value >> (position * width)) & &window;
                let mask = (&whole.mask >> (position * width)) & &window;
                let digits: String = (0..width as u64)
                    .rev()
                    .map(|bit| match (mask.bit(bit), value.bit(bit)) {
                        (false, false) => '0',
                        (false, true) => '1',
                        (true, true) => 'x',
                        (true, false) => 'z',
                    })
                    .collect();
                let sign = if shape.signed && !shape.real { "s" } else { "" };
                let mut val = unpacked_structs::real_from_bits(
                    real_kind,
                    Expr::Literal(format!("{width}'{sign}b{digits}")),
                );
                if elem_ty != ty {
                    let tmp =
                        builder.declare(&format!("$ap{index}_{position}"), target_type.clone());
                    out.push(assign(&tmp, val));
                    val = Expr::Ident(tmp);
                }
                out.push(push_stmt(self, val));
            }
            return Ok(());
        }
        // Fixed-size unpacked array variable: slice each element from its flat storage.
        if count > heap::MAX_BINS_PER_ITEM {
            return Err(unsupported(format!(
                "covergroup set expression of a fixed-size unpacked array with more than {} elements (IEEE 1800-2023 19.5.1.2)",
                heap::MAX_BINS_PER_ITEM
            )));
        }
        let mut arr_ident = Expr::Ident(array);
        builder.rename_expr(&mut arr_ident);
        let target_type = value_local_type(ty);
        for position in 0..count {
            let lsb = position * width;
            let msb = lsb + width - 1;
            let mut val = unpacked_structs::real_from_bits(
                real_kind,
                Expr::Select {
                    expr: Box::new(arr_ident.clone()),
                    msb: ConstExpr::Literal(msb.to_string()),
                    lsb: ConstExpr::Literal(lsb.to_string()),
                    signed: shape.signed && !shape.real,
                },
            );
            if elem_ty != ty {
                let tmp = builder.declare(&format!("$ua{index}_{position}"), target_type.clone());
                out.push(assign(&tmp, val));
                val = Expr::Ident(tmp);
            }
            out.push(push_stmt(self, val));
        }
        Ok(())
    }

    /// The array `set` that is the values of bin declaration `bins`,
    /// `declared` (19.5.1.2): a dynamic array, a queue, an array of an
    /// object, a fixed-size unpacked array, an assignment pattern, a
    /// conditional array expression, or an array parameter.
    fn set(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        bins: &Bins,
        set: ExprId,
        declared: &Declared<'_>,
    ) -> Converted<heap::BinValues> {
        let Declared {
            point, name, place, ..
        } = declared;
        let native = self.site.tree.declarations();
        let not_supported = || {
            unsupported(
                "covergroup bins of a set expression that is neither a dynamic array, a queue, a fixed-size unpacked array, an assignment pattern, a conditional array expression nor an array parameter with integral elements (IEEE 1800-2023 19.5.1.2)",
            )
        };
        let set = expression_binding::ungroup(set, native);
        self.check_operand(builder, set, place, false)?;
        match &native.expression(set).kind {
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                let cond_val = builder.covergroup_value(*condition, None)?;
                self.check_calls(builder, &cond_val, place)?;
                if let Some(literal) = builder.covergroup_constant(&cond_val) {
                    let branch = if matches!(
                        crate::typecheck::integral_literal_truth(&literal),
                        Some(true)
                    ) {
                        *then_expression
                    } else {
                        *else_expression
                    };
                    return self.set(builder, bins, branch, declared);
                }
                let ty = self
                    .set_element_type(builder, set)
                    .unwrap_or_else(|| point.ty.value_type());
                let index = self.sets.len() as u32;
                self.sets.push(ty);
                let mut pushes = Vec::new();
                self.emit_set_pushes(builder, set, index, ty, place, &mut pushes)?;
                self.hand_over.extend(pushes);
                self.warns = true;
                return Ok(heap::BinValues::Set(index));
            }
            ExprKind::Pattern { target, items } => {
                if target.is_some()
                    && expression_types::type_of(
                        &builder.tree,
                        builder.session,
                        set,
                        native,
                        &builder.dims,
                    )
                    .is_ok_and(|ty| {
                        !matches!(
                            builder.session.types.data(ty),
                            semantic_types::TyData::Array { .. }
                        )
                    })
                {
                    return Err(invalid(format!(
                        "the values of {place} are no array (IEEE 1800-2023 19.5.1.2)"
                    )));
                }
                let pattern_elem_ty = target
                    .is_some()
                    .then(|| self.pattern_declared_element_type(builder, set))
                    .flatten();
                let elements = self
                    .pattern_elements(builder, set, items, place)?
                    .ok_or_else(not_supported)?;
                let mut values = Vec::new();
                let mut details = Vec::new();
                for elem in elements {
                    let op = if let Some(pat_ty) = pattern_elem_ty
                        && builder.covergroup_operand_type(elem).ok() != Some(pat_ty)
                    {
                        self.check_operand(builder, elem, place, false)?;
                        let orig_ty = builder.covergroup_operand_type(elem)?;
                        let value = builder.covergroup_value(elem, None)?;
                        self.check_calls(builder, &value, place)?;
                        if let Some(kind) = pat_ty.real {
                            let folded = if orig_ty.real.is_some() {
                                builder.covergroup_real_constant(elem)
                            } else {
                                builder
                                    .covergroup_constant(&value)
                                    .filter(|lit| lit.mask.bits() == 0)
                                    .map(|lit| {
                                        bigint_to_f64(&integral_constant_bigint(&constant(
                                            lit,
                                            Some(orig_ty),
                                        )))
                                    })
                            };
                            match folded {
                                Some(real) => {
                                    heap::Operand::Constant(real_constant_value(kind, real))
                                }
                                None => heap::Operand::Input(self.integral_input(
                                    builder,
                                    value,
                                    pat_ty,
                                    value_local_type(pat_ty),
                                )),
                            }
                        } else {
                            let folded = if orig_ty.real.is_some() {
                                builder.covergroup_real_constant(elem).map(|real| {
                                    let bits = if !real.is_finite() {
                                        BigUint::ZERO
                                    } else if let Some(int_val) = f64_trunc_to_bigint(real.round())
                                    {
                                        let modulus = num_bigint::BigInt::from(1u8) << pat_ty.width;
                                        (((int_val % &modulus) + &modulus) % &modulus)
                                            .magnitude()
                                            .clone()
                                    } else {
                                        BigUint::ZERO
                                    };
                                    heap::Constant {
                                        ty: pat_ty,
                                        value: bits,
                                        mask: BigUint::ZERO,
                                    }
                                })
                            } else {
                                builder
                                    .covergroup_constant(&value)
                                    .map(|lit| constant(lit, Some(pat_ty)))
                            };
                            match folded {
                                Some(c) => heap::Operand::Constant(c),
                                None => heap::Operand::Input(self.integral_input(
                                    builder,
                                    value,
                                    pat_ty,
                                    value_local_type(pat_ty),
                                )),
                            }
                        }
                    } else {
                        self.operand(builder, elem, place)?
                    };
                    self.warns |= matches!(op, heap::Operand::Input(_));
                    let mut found = Vec::new();
                    self.resolved(
                        point,
                        bins.wildcard,
                        heap::RangeDescriptor::Value(op),
                        &mut values,
                        &mut found,
                    );
                    if details.is_empty() {
                        details.extend(found);
                    } else if !found.is_empty() {
                        details.truncate(1);
                        details.push("so do other elements of the array".into());
                    }
                }
                self.warn(
                    builder,
                    &point.name,
                    name,
                    details,
                    native.expression(set).tokens,
                );
                return Ok(heap::BinValues::ranges(values));
            }
            _ => {}
        }
        // "an expression yielding an array of values".
        if expression_types::type_of(&builder.tree, builder.session, set, native, &builder.dims)
            .is_ok_and(|ty| {
                !matches!(
                    builder.session.types.data(ty),
                    semantic_types::TyData::Array { .. }
                )
            })
        {
            return Err(invalid(format!(
                "the values of {place} are no array (IEEE 1800-2023 19.5.1.2)"
            )));
        }
        if let Some(container) =
            containers::native_type(set, native, &builder.tree, builder.session, &builder.dims)?
        {
            if matches!(container.layout.kind, ContainerKind::Associative { .. }) {
                return Err(invalid(format!(
                    "the values of {place} are an associative array (IEEE 1800-2023 19.5.1.2)"
                )));
            }
            let layout = container.layout.clone();
            let ty = match &container.record {
                // Wide integrals are stored as a record containing a single field.
                Some(record) if !container.element_is_unpacked_struct(&builder.session.types) => {
                    let field = record.fields[0];
                    if field.real {
                        if field.width == 32 {
                            heap::ValueType::shortreal()
                        } else {
                            heap::ValueType::real()
                        }
                    } else {
                        heap::ValueType::integral(field.width, field.signed)
                    }
                }
                None if layout.handle.is_none() && container.element.container().is_none() => {
                    if layout.real {
                        if layout.width == 32 {
                            heap::ValueType::shortreal()
                        } else {
                            heap::ValueType::real()
                        }
                    } else {
                        heap::ValueType::integral(layout.width, layout.signed)
                    }
                }
                _ => return Err(not_supported()),
            };
            let mut value = builder.covergroup_value(set, None)?;
            self.check_calls(builder, &value, place)?;
            builder.rename_expr(&mut value);
            let index = self.sets.len() as u32;
            self.sets.push(ty);
            let array = builder.declare(
                &format!("$set{index}"),
                containers::of((*container).clone()),
            );
            let at = builder.declare(&format!("$element{index}"), int_type());
            self.evaluate.push(assign(&array, value));
            let binary = |left: Expr, op: BinaryOp, right: Expr| Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
            self.hand_over.push(Stmt::Loop {
                kind: LoopKind::For,
                init: vec![assign(&at, Expr::Literal("0".into()))],
                condition: Some(binary(
                    Expr::Ident(at.clone()),
                    BinaryOp::Lt,
                    containers::call(
                        ContainerOp::Size,
                        layout.clone(),
                        vec![Expr::Ident(array.clone())],
                    ),
                )),
                step: vec![assign(
                    &at,
                    binary(
                        Expr::Ident(at.clone()),
                        BinaryOp::Add,
                        Expr::Literal("1".into()),
                    ),
                )],
                body: vec![Stmt::Eval(coverage(
                    CoverageOp::SetPush {
                        set: index,
                        width: ty.width,
                        signed: ty.signed,
                        float: ty.real,
                    },
                    vec![
                        self.cg(),
                        containers::element_read(
                            &container,
                            &builder.session.types,
                            containers::call(
                                ContainerOp::Get,
                                layout,
                                vec![Expr::Ident(array), Expr::Ident(at.clone())],
                            ),
                        ),
                    ],
                ))],
            });
            // The construction resolves the elements, and warns of those
            // that take no part (19.5.7).
            self.warns = true;
            return Ok(heap::BinValues::Set(index));
        }
        // The value of an array parameter is known here: its elements,
        // which follow each other in it from the left one, are the values
        // of the bin as if it listed them. A non-constant 1D fixed-size
        // unpacked array variable hands its elements over at construction.
        let array = expression_binding::native_name(&builder.tree, set, native)
            .ok_or_else(not_supported)?;
        let shape = builder
            .dims
            .get(&array)
            .cloned()
            .ok_or_else(not_supported)?;
        if shape.unpacked.len() != 1
            || shape.string
            || shape.chandle
            || shape.container().is_some()
            || shape.structure_declaration().is_some()
            || shape.class_in(&builder.session.types).is_some()
        {
            return Err(not_supported());
        }
        let size = |bound: &ConstExpr| {
            eval_ast_const_expr(&builder.tree.functions, bound, &builder.dims.const_env)
                .and_then(|value| usize::try_from(value).ok())
        };
        let width = if shape.real {
            if shape.shortreal { 32 } else { 64 }
        } else {
            shape
                .packed
                .iter()
                .try_fold(1usize, |width, dimension| {
                    width.checked_mul(size(&dimension.width)?)
                })
                .filter(|width| *width != 0)
                .ok_or_else(not_supported)?
        };
        let count = size(&shape.unpacked[0].width).ok_or_else(not_supported)?;
        let ty = if shape.real {
            if shape.shortreal {
                heap::ValueType::shortreal()
            } else {
                heap::ValueType::real()
            }
        } else {
            heap::ValueType::integral(
                u32::try_from(width).map_err(|_| not_supported())?,
                shape.signed,
            )
        };
        if let Some(whole) = builder
            .dims
            .array_parameter_values
            .get(&array)
            .cloned()
            .and_then(|value| builder.covergroup_constant(&value))
            .filter(|literal| literal.width == count * width)
        {
            let window = (BigUint::from(1u8) << width) - 1u8;
            let mut values = Vec::new();
            let mut details = Vec::new();
            for position in 0..count {
                let const_val = if shape.real {
                    heap::Constant {
                        ty,
                        value: (&whole.value >> (position * width)) & &window,
                        mask: BigUint::ZERO,
                    }
                } else {
                    let element = crate::typecheck::IntegralLiteral {
                        width,
                        signed: shape.signed,
                        value: (&whole.value >> (position * width)) & &window,
                        mask: (&whole.mask >> (position * width)) & &window,
                    };
                    constant(element, Some(ty))
                };
                let value = heap::RangeDescriptor::Value(heap::Operand::Constant(const_val));
                let mut found = Vec::new();
                self.resolved(point, bins.wildcard, value, &mut values, &mut found);
                // Many elements may take no part for one reason.
                if details.is_empty() {
                    details.extend(found);
                } else if !found.is_empty() {
                    details.truncate(1);
                    details.push("so do other elements of the array".into());
                }
            }
            self.warn(
                builder,
                &point.name,
                name,
                details,
                native.expression(set).tokens,
            );
            return Ok(heap::BinValues::ranges(values));
        }
        // Fixed-size unpacked array variable: push its elements at construction.
        let index = self.sets.len() as u32;
        self.sets.push(ty);
        let mut pushes = Vec::new();
        self.emit_set_pushes(builder, set, index, ty, place, &mut pushes)?;
        self.hand_over.extend(pushes);
        self.warns = true;
        Ok(heap::BinValues::Set(index))
    }

    /// Whether native expression `value` is known to be a single value: of
    /// an integral, a real or a string type. Any other, and one whose type
    /// the analysis cannot tell, may be an array (19.5.1.2).
    fn is_single_value(&self, builder: &mut BodyBuilder<'_, '_, '_>, value: ExprId) -> bool {
        let native = self.site.tree.declarations();
        expression_types::type_of(&builder.tree, builder.session, value, native, &builder.dims)
            .is_ok_and(|ty| {
                matches!(
                    builder.session.types.data(ty),
                    semantic_types::TyData::Packed(_)
                        | semantic_types::TyData::Real
                        | semantic_types::TyData::Shortreal
                        | semantic_types::TyData::String
                )
            })
    }

    /// Repetition count `count` of a step of a transition of a bin
    /// (19.5.2): a constant where it folds, which is a non-negative number,
    /// or an input that `new` evaluates and the construction checks. The
    /// value of a constant comes with it. `place` names the bin.
    fn count(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        count: ExprId,
        place: &str,
    ) -> Converted<(heap::Operand, Option<BigInt>)> {
        let native = self.site.tree.declarations();
        let integral =
            expression_types::type_of(&builder.tree, builder.session, count, native, &builder.dims)
                .is_ok_and(|ty| {
                    matches!(
                        builder.session.types.data(ty),
                        semantic_types::TyData::Packed(_)
                    )
                });
        if !integral {
            return Err(invalid(format!(
                "a repetition count of {place} is not an integral expression (IEEE 1800-2023 19.5.2)"
            )));
        }
        let operand = self.operand(builder, count, place)?;
        let value = match &operand {
            heap::Operand::Constant(constant) => {
                // "a non-negative integer constant expression" (16.9.2).
                let Some(value) = known_number(constant).filter(|value| *value >= BigInt::ZERO)
                else {
                    return Err(invalid(format!(
                        "a repetition count of {place} is not a non-negative integer (IEEE 1800-2023 16.9.2, 19.5.2)"
                    )));
                };
                // A step of more samples has more states than the
                // transitions of a coverpoint may have.
                if value >= BigInt::from(heap::MAX_TRANSITION_STATES) {
                    return Err(unsupported(format!(
                        "covergroup transition repetition count above {}, beyond the {} states the transitions of a coverpoint may have (IEEE 1800-2023 19.5.2)",
                        heap::MAX_TRANSITION_STATES - 1,
                        heap::MAX_TRANSITION_STATES
                    )));
                }
                Some(value)
            }
            heap::Operand::Input(_) => None,
        };
        Ok((operand, value))
    }

    /// The transitions `sets` of bin declaration `bins`, `declared`
    /// (19.5.2): the values of each step, which are resolved and warned of
    /// as those of a range list (19.5.7), and the counts of its repetition.
    /// A transition whose minimum sample count is at most 1 is of length 0.
    fn transitions(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        bins: &Bins,
        sets: &[TransitionSet],
        declared: &Declared<'_>,
    ) -> Converted<heap::BinValues> {
        let Declared {
            point, name, place, ..
        } = declared;
        let length_0 = || {
            invalid(format!(
                "{place} has a transition of length 0 (IEEE 1800-2023 19.5.2)"
            ))
        };
        let mut sequences = Vec::with_capacity(sets.len());
        for set in sets {
            let single = set.steps.len() == 1;
            let mut steps = Vec::with_capacity(set.steps.len());
            let mut step_lows: Vec<Option<BigInt>> = Vec::with_capacity(set.steps.len());
            let mut impossible = false;
            for step in &set.steps {
                if single && step.repeat.is_none() {
                    return Err(length_0());
                }
                let mut values = Vec::new();
                for range in &step.ranges {
                    let value = self.range(builder, range, place)?;
                    let mut details = Vec::new();
                    self.resolved(point, bins.wildcard, value, &mut values, &mut details);
                    self.warn(builder, &point.name, name, details, range.tokens);
                }
                // The values of a wildcard value matched as a pattern are
                // not listed, so no bin of an array can be made of them
                // (19.5.4).
                if bins.array.is_some() && patterned(&point.ty, bins.wildcard, &values) {
                    return Err(unsupported(format!(
                        "covergroup wildcard value of more than {} ranges of values in a bin array or a bin with a filter (IEEE 1800-2023 19.5.4)",
                        heap::MAX_WILDCARD_EXPANSION
                    )));
                }
                let (repeat, low_value) = match &step.repeat {
                    None => (heap::Repeat::Once, Some(BigInt::from(1))),
                    Some(repeat) => {
                        let (low, low_value) = self.count(builder, repeat.low, place)?;
                        let (high, high_value) = match repeat.high {
                            Some(high) => self.count(builder, high, place)?,
                            None => (low.clone(), low_value.clone()),
                        };
                        if let (Some(low), Some(high)) = (&low_value, &high_value)
                            && high < low
                        {
                            return Err(invalid(format!(
                                "the repetition range {low}:{high} of {place} has a maximum below its minimum (IEEE 1800-2023 16.9.2)"
                            )));
                        }
                        let kind = match repeat.kind {
                            TransitionRepeatKind::Consecutive => {
                                heap::Repeat::Consecutive(low, high)
                            }
                            TransitionRepeatKind::Goto => heap::Repeat::Goto(low, high),
                            TransitionRepeatKind::NonConsecutive => {
                                heap::Repeat::NonConsecutive(low, high)
                            }
                        };
                        (kind, low_value)
                    }
                };
                step_lows.push(low_value.clone());
                if values.is_empty() {
                    // A step whose values never take part (19.5.7) can only
                    // be skipped if its minimum repetition count is 0.
                    if low_value == Some(BigInt::ZERO) {
                        continue;
                    }
                    impossible = true;
                } else {
                    steps.push(heap::TransitionStep { values, repeat });
                }
            }
            // "Transition bin specifications of length 0 shall be illegal":
            // any transition whose minimum number of samples is at most 1
            // includes an empty or single-sample sequence.
            let min_samples: Option<BigInt> = step_lows
                .iter()
                .try_fold(BigInt::ZERO, |acc, low| low.as_ref().map(|v| acc + v));
            if min_samples.is_some_and(|sum| sum <= BigInt::from(1)) {
                return Err(length_0());
            }
            if !impossible && !steps.is_empty() {
                sequences.push(steps);
            }
        }
        // A bin left with no transition has no sequence: it is empty and
        // takes no part in coverage, and an ignored or illegal one takes
        // nothing from other bins (19.5.5, 19.5.6, 19.11), as an empty bin
        // of values does.
        if sequences.is_empty() {
            return Ok(heap::BinValues::ranges(Vec::new()));
        }
        Ok(heap::BinValues::Transitions(sequences))
    }

    /// Bin declaration `bins` of coverpoint `point` (19.5.1 to 19.5.6),
    /// whose predicate bits are `bits` and whose values are of the type
    /// `item_type` of the variable of the coverpoint.
    fn bins(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        bins: &Bins,
        point: &heap::PointDescriptor,
        item_type: &Type,
        bits: BinBits,
    ) -> Converted<heap::BinDescriptor> {
        let model = self.site.model;
        let name = instances::normalize_identifier(&bins.name.spelling);
        let place = format!(
            "bin `{name}` of coverpoint `{}` of covergroup `{}`",
            point.name, model.display
        );
        let declared = Declared {
            point,
            item: item_type,
            bits,
            name: name.clone(),
            place: place.clone(),
        };
        if point.ty.real.is_some() {
            if bins.wildcard {
                return Err(invalid(format!(
                    "{place} is a wildcard bin on a real coverpoint (IEEE 1800-2023 19.5.4)"
                )));
            }
            match &bins.value {
                BinsValue::Ranges { with: Some(_), .. } | BinsValue::CoverpointWith { .. } => {
                    return Err(invalid(format!(
                        "{place} uses a `with` expression on a real coverpoint (IEEE 1800-2023 19.5.1.1)"
                    )));
                }
                BinsValue::Default if bins.array.is_some() => {
                    return Err(invalid(format!(
                        "{place} is a default bin array on a real coverpoint (IEEE 1800-2023 19.5.1)"
                    )));
                }
                BinsValue::DefaultSequence => {
                    return Err(invalid(format!(
                        "{place} is a `default sequence` bin on a real coverpoint (IEEE 1800-2023 19.5.2)"
                    )));
                }
                _ => {}
            }
        }
        let array = match &bins.array {
            None => heap::BinArray::Scalar,
            Some(BinsArray::Unsized) => heap::BinArray::Open,
            Some(BinsArray::Sized(size)) => {
                heap::BinArray::Fixed(self.size(builder, *size, &place)?)
            }
        };
        let values = match &bins.value {
            BinsValue::Ranges { ranges, with } => {
                let mut values = Vec::new();
                for range in ranges {
                    let value = self.range(builder, range, &place)?;
                    // One warning for an element of the list: the warnings
                    // of a source position are told apart by their kind
                    // alone.
                    let mut details = Vec::new();
                    self.resolved(point, bins.wildcard, value, &mut values, &mut details);
                    self.warn(builder, &point.name, &name, details, range.tokens);
                }
                let filter = with
                    .map(|with| self.filter(builder, bins, with, &declared))
                    .transpose()?;
                self.patterns(bins, point, &values, filter)?;
                heap::BinValues::Ranges {
                    ranges: values,
                    filter,
                }
            }
            // "all values of the coverpoint" (19.5.1.1): of an enumeration
            // its named values, as its automatic bins are (19.5.3), in the
            // order of their declaration; else every value of the type.
            BinsValue::CoverpointWith { with, .. } => heap::BinValues::Ranges {
                ranges: if point.ty.members.is_empty() {
                    vec![heap::RangeDescriptor::Range {
                        low: heap::Bound::Open,
                        high: heap::Bound::Open,
                    }]
                } else {
                    point
                        .ty
                        .members
                        .iter()
                        .map(|(_, value)| {
                            heap::RangeDescriptor::Value(heap::Operand::Constant(value.clone()))
                        })
                        .collect()
                },
                filter: Some(self.filter(builder, bins, *with, &declared)?),
            },
            BinsValue::Set(set) => self.set(builder, bins, *set, &declared)?,
            BinsValue::Default => heap::BinValues::Default,
            BinsValue::Transitions(sets) => match covergroups::one_value_transition(sets) {
                // `(e)` is a parenthesized set expression unless `e` is known
                // to be a single value, which makes a transition of length 0.
                Some(value) if !self.is_single_value(builder, value) => {
                    self.set(builder, bins, value, &declared)?
                }
                _ if point.ty.real.is_some() => {
                    return Err(invalid(format!(
                        "{place} is a transition bin on a real coverpoint (IEEE 1800-2023 19.5.2)"
                    )));
                }
                _ => self.transitions(builder, bins, sets, &declared)?,
            },
            BinsValue::DefaultSequence => heap::BinValues::DefaultSequence,
        };
        let mut bin = heap::BinDescriptor::new(name, values);
        bin.kind = match bins.kind {
            BinsKind::Bins => heap::BinKind::Bins,
            BinsKind::IgnoreBins => heap::BinKind::Ignore,
            BinsKind::IllegalBins => heap::BinKind::Illegal,
        };
        bin.array = array;
        bin.wildcard = bins.wildcard;
        bin.iff = bits.iff;
        Ok(bin)
    }

    /// Bin declaration `bins` of cross `cross` (19.6.1 to 19.6.3), whose
    /// guard is predicate bit `iff` of the cross and which `layout` places
    /// among the coverpoints `points` of the type.
    fn cross_bins(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        bins: &CrossBins,
        cross: &Crossing<'_>,
        iff: Option<u32>,
    ) -> Converted<heap::CrossBinDescriptor> {
        let native = self.site.tree.declarations();
        let name = instances::normalize_identifier(&bins.name.spelling);
        let place = format!(
            "bin `{name}` of cross `{}` of covergroup `{}`",
            cross.name, self.site.model.display
        );
        let tree = covergroups::select_tree(native, bins.select)?;
        let select = self.select(builder, &tree, cross, &name, &place)?;
        let mut bin = heap::CrossBinDescriptor::new(name, select);
        bin.kind = match bins.kind {
            BinsKind::Bins => heap::BinKind::Bins,
            BinsKind::IgnoreBins => heap::BinKind::Ignore,
            BinsKind::IllegalBins => heap::BinKind::Illegal,
        };
        bin.iff = iff;
        Ok(bin)
    }

    /// Select expression `tree` of bin `name` of `cross`, which `place`
    /// names (19.6.1): its `binsof` conditions by the position of their
    /// coverpoint in the cross, `!(...)`, `with`/`matches`, and cross set
    /// expressions (19.6.1.1 to 19.6.1.4).
    fn select(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        tree: &SelectTree<'_>,
        cross: &Crossing<'_>,
        name: &str,
        place: &str,
    ) -> Converted<heap::Select> {
        let parts =
            |this: &mut Self, builder: &mut BodyBuilder<'_, '_, '_>, parts: &[SelectTree<'_>]| {
                parts
                    .iter()
                    .map(|part| this.select(builder, part, cross, name, place))
                    .collect::<Converted<Vec<_>>>()
            };
        let kind = match tree {
            SelectTree::And(and) => return Ok(heap::Select::And(parts(self, builder, and)?)),
            SelectTree::Or(or) => return Ok(heap::Select::Or(parts(self, builder, or)?)),
            SelectTree::Not(inner) => {
                return Ok(heap::Select::Not(Box::new(
                    self.select(builder, inner, cross, name, place)?,
                )));
            }
            SelectTree::With {
                select,
                with,
                matches,
            } => {
                // Lower inner selection first so any nested `with` filter runs
                // before this outer `with` filter.
                let inner = self.select(builder, select, cross, name, place)?;
                let matches = self.cross_matches(builder, *matches, place)?;
                let filter = self.cross_with_filter(builder, *with, cross, place)?;
                self.warns = true;
                return Ok(heap::Select::With {
                    select: Box::new(inner),
                    filter: Some(filter),
                    matches,
                });
            }
            SelectTree::Leaf(kind) => kind,
        };
        match kind {
            SelectKind::Binsof {
                negated,
                target,
                bin,
                intersect,
            } => {
                let target = instances::normalize_identifier(&target.spelling);
                let unknown = || unsupported(format!("covergroup cross selection of `{target}`"));
                let point = cross
                    .layout
                    .point_for_cross(&target, cross.index)
                    .ok_or_else(unknown)?;
                let declaration = match bin {
                    Some(bin) => {
                        let bin = instances::normalize_identifier(&bin.spelling);
                        Some(
                            cross
                                .layout
                                .declared
                                .get(point)
                                .and_then(|coverpoint| {
                                    coverpoint
                                        .items
                                        .iter()
                                        .filter_map(|item| match item {
                                            CoverpointItem::Bins(bins) => Some(bins),
                                            CoverpointItem::Option(_) => None,
                                        })
                                        .position(|declared| {
                                            instances::normalize_identifier(&declared.name.spelling)
                                                == bin
                                        })
                                })
                                .ok_or_else(unknown)? as u32,
                        )
                    }
                    None => None,
                };
                let intersect = match intersect {
                    Some(ranges) => {
                        let point = &cross.points_of[point];
                        let mut values = Vec::new();
                        for range in ranges {
                            let value = self.range(builder, range, place)?;
                            let mut details = Vec::new();
                            self.resolved(point, false, value, &mut values, &mut details);
                            let details = details
                                .into_iter()
                                .map(|detail| {
                                    format!("`intersect` of coverpoint `{}`: {detail}", point.name)
                                })
                                .collect();
                            self.warn(builder, &cross.name, name, details, range.tokens);
                        }
                        Some(values)
                    }
                    None => None,
                };
                let positions: Vec<u32> = cross
                    .points
                    .iter()
                    .enumerate()
                    .filter_map(|(pos, &crossed)| (crossed as usize == point).then_some(pos as u32))
                    .collect();
                match positions.as_slice() {
                    // Coverpoint is not crossed by this cross (19.6.1): `binsof(z)`
                    // selects no cross tuples; `!binsof(z)` selects all.
                    [] => Ok(heap::Select::Const(*negated)),
                    [position] => Ok(heap::Select::BinsOf {
                        position: *position,
                        bin: declaration,
                        intersect,
                        negate: *negated,
                    }),
                    // Coverpoint appears multiple times in the cross (`cross x, x`):
                    // every occurrence must satisfy the `binsof` condition.
                    many => {
                        let terms = many
                            .iter()
                            .map(|&position| heap::Select::BinsOf {
                                position,
                                bin: declaration,
                                intersect: intersect.clone(),
                                negate: false,
                            })
                            .collect();
                        let both = heap::Select::And(terms);
                        Ok(if *negated {
                            heap::Select::Not(Box::new(both))
                        } else {
                            both
                        })
                    }
                }
            }
            SelectKind::Expression { value, matches } => {
                let native = self.site.tree.declarations();
                let is_own_cross = matches!(
                    &native.expression(*value).kind,
                    ExprKind::Name(ident)
                        if cross.label.as_deref()
                            == Some(instances::normalize_identifier(&ident.spelling).as_str())
                );
                if is_own_cross {
                    return match matches {
                        None => Ok(heap::Select::Const(true)),
                        Some(m) => Ok(heap::Select::With {
                            select: Box::new(heap::Select::Const(true)),
                            filter: None,
                            matches: self.cross_matches(builder, Some(m), place)?,
                        }),
                    };
                }
                self.cross_set(builder, *value, matches.as_ref(), cross, place)
            }
            _ => unreachable!("handled by SelectTree"),
        }
    }

    /// Lower an optional `matches` count of a cross `with` or cross set selection
    /// (IEEE 1800-2023 19.6.1.2, 19.6.1.4). Omitted `matches` defaults to `1`.
    fn cross_matches(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        matches: Option<&MatchCount>,
        place: &str,
    ) -> Converted<heap::CrossMatches> {
        let Some(matches) = matches else {
            return Ok(heap::CrossMatches::AtLeast(heap::Operand::Constant(
                heap::Constant {
                    ty: heap::ValueType::integral(32, true),
                    value: BigUint::from(1u8),
                    mask: BigUint::ZERO,
                },
            )));
        };
        match matches {
            MatchCount::All => Ok(heap::CrossMatches::All),
            MatchCount::Value(expr) => {
                let native = self.site.tree.declarations();
                let integral = expression_types::type_of(
                    &builder.tree,
                    builder.session,
                    *expr,
                    native,
                    &builder.dims,
                )
                .is_ok_and(|ty| {
                    matches!(
                        builder.session.types.data(ty),
                        semantic_types::TyData::Packed(_)
                    )
                });
                if !integral {
                    return Err(invalid(format!(
                        "the `matches` count of {place} is not an integral expression (IEEE 1800-2023 19.6.1.2)"
                    )));
                }
                let operand = self.operand(builder, *expr, place)?;
                if let heap::Operand::Constant(constant) = &operand {
                    let positive = constant.mask.bits() == 0
                        && constant.value.bits() != 0
                        && !(constant.ty.signed
                            && constant.ty.width != 0
                            && constant.value.bit(u64::from(constant.ty.width) - 1));
                    if !positive {
                        return Err(invalid(format!(
                            "the `matches` count of {place} is not a positive integer (IEEE 1800-2023 19.6.1.2)"
                        )));
                    }
                }
                Ok(heap::CrossMatches::AtLeast(operand))
            }
        }
    }

    /// Compile a cross `with (expr)` filter (IEEE 1800-2023 19.6.1.2), binding
    /// every crossed coverpoint name to a local variable populated from
    /// `CoverageOp::FilterItem` per component.
    fn cross_with_filter(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        with: ExprId,
        cross: &Crossing<'_>,
        place: &str,
    ) -> Converted<u32> {
        let native = self.site.tree.declarations();
        builder.push_scope();
        let mut dim_vars: Vec<(u32, String, heap::PointType)> =
            Vec::with_capacity(cross.points.len());
        let mut bound_names: Vec<String> = Vec::with_capacity(cross.points.len());
        for (dim_idx, &pt) in cross.points.iter().enumerate() {
            let pt_desc = &cross.points_of[pt as usize];
            let source_name = if bound_names.contains(&pt_desc.name) {
                format!("$cross_dim{dim_idx}")
            } else {
                bound_names.push(pt_desc.name.clone());
                pt_desc.name.clone()
            };
            let local = builder.declare(&source_name, cross.items[pt as usize].clone());
            dim_vars.push((dim_idx as u32, local, pt_desc.ty.clone()));
        }
        let extra_refs: Vec<&str> = bound_names.iter().map(String::as_str).collect();
        let bound = (|| {
            let reads = self.check_operand_with(builder, with, place, &extra_refs)?;
            let ty = expression_types::type_of(
                &builder.tree,
                builder.session,
                with,
                native,
                &builder.dims,
            )?;
            if !matches!(
                builder.session.types.data(ty),
                semantic_types::TyData::Packed(_)
                    | semantic_types::TyData::Real
                    | semantic_types::TyData::Shortreal
            ) {
                return Err(invalid(format!(
                    "the `with` expression of {place} is not of a type that is assignment compatible with an integral type (IEEE 1800-2023 19.6.1.2)"
                )));
            }
            let mut condition = builder.covergroup_value(with, None)?;
            self.check_calls(builder, &condition, place)?;
            builder.rename_expr(&mut condition);
            let mut shared = !self.reads_an_object(builder, with);
            if shared {
                for read in reads {
                    shared &= self.key(builder, read)?;
                }
            }
            Ok((condition, shared))
        })();
        builder.pop_scope();
        let (condition, shared) = bound?;

        let filter = self.filters.len() as u32;
        let components = dim_vars.iter().map(|(_, _, ty)| ty.value_type()).collect();
        let mut descriptor = heap::FilterDescriptor::new(components);
        descriptor.shared = shared;
        self.filters.push(descriptor);

        let bit = packed_type(1, false, false);
        let more = builder.declare(&format!("$more{filter}"), bit.clone());
        let keep = builder.declare(&format!("$keep{filter}"), bit);
        let next = |keep: Expr| coverage(CoverageOp::FilterNext { filter }, vec![self.cg(), keep]);
        let mut loop_body = Vec::with_capacity(dim_vars.len() + 2);
        for (component, var_name, pt_ty) in dim_vars {
            loop_body.push(assign(
                &var_name,
                coverage(
                    CoverageOp::FilterItem {
                        filter,
                        component,
                        width: pt_ty.width,
                        signed: pt_ty.signed,
                        four_state: pt_ty.four_state,
                        float: pt_ty.real,
                    },
                    vec![self.cg()],
                ),
            ));
        }
        loop_body.push(Stmt::If {
            condition,
            then_body: vec![assign(&keep, Expr::Literal("1'b1".into()))],
            else_body: vec![assign(&keep, Expr::Literal("1'b0".into()))],
        });
        loop_body.push(assign(&more, next(Expr::Ident(keep.clone()))));
        self.cross_answer.extend([
            assign(&more, next(Expr::Literal("1'b0".into()))),
            Stmt::Loop {
                kind: LoopKind::While,
                init: Vec::new(),
                condition: Some(Expr::Ident(more)),
                step: Vec::new(),
                body: loop_body,
            },
        ]);
        Ok(filter)
    }

    /// Infer the per-component [`heap::ValueType`] of a cross set expression
    /// (preserving element signedness/width/real kind for 19.5.7 resolution warnings).
    fn cross_set_field_types(
        &self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        root: ExprId,
        cross: &Crossing<'_>,
    ) -> Converted<Vec<heap::ValueType>> {
        let native = self.site.tree.declarations();
        let default_types = || {
            cross
                .points
                .iter()
                .map(|&pt| cross.points_of[pt as usize].ty.value_type())
                .collect::<Vec<_>>()
        };
        let mut expr = expression_binding::ungroup(root, native);
        if let ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } = &native.expression(expr).kind
        {
            let then_inner = expression_binding::ungroup(*then_expression, native);
            let else_inner = expression_binding::ungroup(*else_expression, native);
            expr = if matches!(
                native.expression(then_inner).kind,
                ExprKind::Pattern { target: None, .. }
            ) {
                else_inner
            } else {
                then_inner
            };
        }
        let struct_types =
            |record: &unpacked_structs::UnpackedStruct| -> Option<Vec<heap::ValueType>> {
                let leaves = record.leaves();
                if leaves.len() != cross.points.len() {
                    return None;
                }
                let mut out = Vec::with_capacity(leaves.len());
                for leaf in &leaves {
                    if !leaf.r#type.unpacked_ranges.is_empty()
                        || leaf.r#type.container().is_some()
                        || leaf.r#type.unpacked_struct().is_some()
                        || leaf.r#type.is_chandle()
                        || matches!(leaf.r#type.kind, TypeKind::String | TypeKind::Event)
                    {
                        return None;
                    }
                    let ty = match leaf.r#type.kind {
                        TypeKind::Real => heap::ValueType::real(),
                        TypeKind::Shortreal => heap::ValueType::shortreal(),
                        _ => {
                            let width = u32::try_from(leaf.width).ok().filter(|&w| w != 0)?;
                            heap::ValueType::integral(width, leaf.r#type.is_signed)
                        }
                    };
                    out.push(ty);
                }
                Some(out)
            };
        if let Some(container) =
            containers::native_type(expr, native, &builder.tree, builder.session, &builder.dims)?
            && let Some(record) = container.element_struct(&builder.session.types)
            && let Some(types) = struct_types(record)
        {
            return Ok(types);
        }
        if let Some(name) = expression_binding::native_name(&builder.tree, expr, native)
            && let Some(shape) = builder.dims.get(&name).cloned()
            && shape.unpacked.len() == 1
            && let Some(record) = shape.unpacked_struct_in(&builder.session.types)
            && let Some(types) = struct_types(record)
        {
            return Ok(types);
        }
        Ok(default_types())
    }

    /// Lower a cross set expression (IEEE 1800-2023 19.6.1.3, 19.6.1.4) into
    /// `k` parallel `self.sets` slots pushed in lockstep at construction time.
    fn cross_set(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        root: ExprId,
        matches: Option<&MatchCount>,
        cross: &Crossing<'_>,
        place: &str,
    ) -> Converted<heap::Select> {
        let matches = self.cross_matches(builder, matches, place)?;
        let set_types = self.cross_set_field_types(builder, root, cross)?;
        let mut sets = Vec::with_capacity(set_types.len());
        for &ty in &set_types {
            let idx = self.sets.len() as u32;
            self.sets.push(ty);
            sets.push(idx);
        }
        let mut pushes = Vec::new();
        self.emit_cross_set_pushes(builder, root, &sets, &set_types, cross, place, &mut pushes)?;
        self.hand_over.extend(pushes);
        self.warns = true;
        Ok(heap::Select::CrossSet { sets, matches })
    }

    /// Emit statements pushing every tuple of cross set expression `root` into
    /// the parallel `sets` (with element types `set_types`).
    #[allow(clippy::too_many_arguments)]
    fn emit_cross_set_pushes(
        &mut self,
        builder: &mut BodyBuilder<'_, '_, '_>,
        root: ExprId,
        sets: &[u32],
        set_types: &[heap::ValueType],
        cross: &Crossing<'_>,
        place: &str,
        out: &mut Vec<Stmt>,
    ) -> Converted<()> {
        let native = self.site.tree.declarations();
        let expr = expression_binding::ungroup(root, native);
        let not_compatible = || {
            invalid(format!(
                "the cross set expression of {place} is not assignment compatible with CrossQueueType (IEEE 1800-2023 19.6.1.4)"
            ))
        };
        let leaf_value_type = |leaf: &unpacked_structs::Leaf| match leaf.r#type.kind {
            TypeKind::Real => heap::ValueType::real(),
            TypeKind::Shortreal => heap::ValueType::shortreal(),
            _ => heap::ValueType::integral(leaf.width as u32, leaf.r#type.is_signed),
        };
        let push_component = |this: &Self,
                              builder: &mut BodyBuilder<'_, '_, '_>,
                              dim: usize,
                              mut val: Expr,
                              src_ty: Option<heap::ValueType>,
                              out: &mut Vec<Stmt>| {
            let dst = set_types[dim];
            if src_ty.is_some_and(|src| src != dst) {
                let tmp = builder.declare(
                    &format!("$ccast{}_{}", sets[dim], out.len()),
                    value_local_type(dst),
                );
                out.push(assign(&tmp, val));
                val = Expr::Ident(tmp);
            }
            out.push(Stmt::Eval(coverage(
                CoverageOp::SetPush {
                    set: sets[dim],
                    width: dst.width,
                    signed: dst.signed,
                    float: dst.real,
                },
                vec![this.cg(), val],
            )));
        };
        let validate_struct =
            |record: &unpacked_structs::UnpackedStruct| -> Converted<Vec<unpacked_structs::Leaf>> {
                let leaves = record.leaves();
                if leaves.len() != cross.points.len() {
                    return Err(not_compatible());
                }
                for leaf in &leaves {
                    if !leaf.r#type.unpacked_ranges.is_empty()
                        || leaf.r#type.container().is_some()
                        || leaf.r#type.unpacked_struct().is_some()
                        || leaf.r#type.is_chandle()
                        || matches!(leaf.r#type.kind, TypeKind::String | TypeKind::Event)
                    {
                        return Err(not_compatible());
                    }
                }
                Ok(leaves)
            };
        match &native.expression(expr).kind {
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => {
                self.check_operand(builder, *condition, place, false)?;
                let mut cond = builder.covergroup_value(*condition, None)?;
                self.check_calls(builder, &cond, place)?;
                if let Some(lit) = builder.covergroup_constant(&cond) {
                    let branch =
                        if matches!(crate::typecheck::integral_literal_truth(&lit), Some(true)) {
                            *then_expression
                        } else {
                            *else_expression
                        };
                    return self.emit_cross_set_pushes(
                        builder, branch, sets, set_types, cross, place, out,
                    );
                }
                builder.rename_expr(&mut cond);
                let mut then_body = Vec::new();
                let mut else_body = Vec::new();
                self.emit_cross_set_pushes(
                    builder,
                    *then_expression,
                    sets,
                    set_types,
                    cross,
                    place,
                    &mut then_body,
                )?;
                self.emit_cross_set_pushes(
                    builder,
                    *else_expression,
                    sets,
                    set_types,
                    cross,
                    place,
                    &mut else_body,
                )?;
                out.push(Stmt::If {
                    condition: cond,
                    then_body,
                    else_body,
                });
                return Ok(());
            }
            ExprKind::Pattern { items, .. } => {
                let elements = self
                    .pattern_elements(builder, expr, items, place)?
                    .ok_or_else(not_compatible)?;
                let cross_val_struct = cross
                    .env
                    .val_type
                    .unpacked_struct()
                    .expect("CrossValType is unpacked struct");
                for elem in elements {
                    let elem = expression_binding::ungroup(elem, native);
                    if let ExprKind::Pattern {
                        items: tuple_items, ..
                    } = &native.expression(elem).kind
                    {
                        let comps: Vec<ExprId> = if let Some(pos) =
                            self.pattern_elements(builder, elem, tuple_items, place)?
                        {
                            if pos.len() != cross.points.len() {
                                return Err(not_compatible());
                            }
                            pos
                        } else {
                            // Keyed struct pattern `'{a: 1, b: 2}` or `'{default: 0}`.
                            let members = cross_val_struct.members();
                            let mut by_member: Vec<Option<ExprId>> = vec![None; members.len()];
                            let mut default_expr: Option<ExprId> = None;
                            for item in tuple_items {
                                let Some(key) = item.key else {
                                    return Err(not_compatible());
                                };
                                let ExprKind::Name(key_name) = &native.expression(key).kind else {
                                    return Err(not_compatible());
                                };
                                let key_str = instances::normalize_identifier(&key_name.spelling);
                                if key_str == "default" {
                                    default_expr = Some(item.value);
                                } else if let Some(idx) =
                                    members.iter().position(|m| m.name == key_str)
                                {
                                    by_member[idx] = Some(item.value);
                                } else {
                                    return Err(not_compatible());
                                }
                            }
                            let mut resolved = Vec::with_capacity(members.len());
                            for slot in by_member {
                                resolved.push(slot.or(default_expr).ok_or_else(not_compatible)?);
                            }
                            resolved
                        };
                        for (d, comp_id) in comps.into_iter().enumerate() {
                            self.check_operand(builder, comp_id, place, false)?;
                            let target_ty = &cross.items[cross.points[d] as usize];
                            let mut val = builder.covergroup_value(comp_id, Some(target_ty))?;
                            self.check_calls(builder, &val, place)?;
                            builder.rename_expr(&mut val);
                            let pt_ty = &cross.points_of[cross.points[d] as usize].ty;
                            push_component(self, builder, d, val, Some(pt_ty.value_type()), out);
                        }
                    } else {
                        // A scalar `CrossValType` (or compatible unpacked struct) expression.
                        self.check_operand(builder, elem, place, false)?;
                        let elem_sem = expression_types::type_of(
                            &builder.tree,
                            builder.session,
                            elem,
                            native,
                            &builder.dims,
                        )
                        .map_err(|_| not_compatible())?;
                        let record = builder
                            .session
                            .types
                            .unpacked_struct(elem_sem)
                            .cloned()
                            .ok_or_else(not_compatible)?;
                        let leaves = validate_struct(&record)?;
                        let mut val = builder.covergroup_value(elem, Some(&cross.env.val_type))?;
                        self.check_calls(builder, &val, place)?;
                        builder.rename_expr(&mut val);
                        let flat = builder.declare(
                            &format!("$cval{}_{}", sets[0], out.len()),
                            packed_type(record.width() as u32, false, true),
                        );
                        out.push(assign(&flat, val));
                        for (d, leaf) in leaves.iter().enumerate() {
                            let sliced = unpacked_structs::real_from_bits(
                                leaf.real_precision(),
                                Expr::Select {
                                    expr: Box::new(Expr::Ident(flat.clone())),
                                    msb: ConstExpr::Literal(
                                        (leaf.offset + leaf.width - 1).to_string(),
                                    ),
                                    lsb: ConstExpr::Literal(leaf.offset.to_string()),
                                    signed: leaf.r#type.is_signed,
                                },
                            );
                            push_component(
                                self,
                                builder,
                                d,
                                sliced,
                                Some(leaf_value_type(leaf)),
                                out,
                            );
                        }
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        // Container (queue / dynamic array / function returning CrossQueueType).
        if let Some(container) =
            containers::native_type(expr, native, &builder.tree, builder.session, &builder.dims)?
        {
            if matches!(container.layout.kind, ContainerKind::Associative { .. }) {
                return Err(invalid(format!(
                    "the cross set expression of {place} is an associative array (IEEE 1800-2023 19.6.1.4)"
                )));
            }
            let record_struct = container
                .element_struct(&builder.session.types)
                .cloned()
                .ok_or_else(not_compatible)?;
            let leaves = validate_struct(&record_struct)?;
            self.check_operand(builder, expr, place, false)?;
            let mut value = builder.covergroup_value(expr, None)?;
            self.check_calls(builder, &value, place)?;
            builder.rename_expr(&mut value);
            let serial = out.len();
            let array = builder.declare(
                &format!("$cset{}_{serial}", sets[0]),
                containers::of((*container).clone()),
            );
            let at = builder.declare(&format!("$celem{}_{serial}", sets[0]), int_type());
            out.push(assign(&array, value));
            let layout = container.layout.clone();
            let binary = |left: Expr, op: BinaryOp, right: Expr| Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
            let mut loop_body = Vec::new();
            if let Some(record) = &container.record {
                for (d, field) in record.fields.iter().take(cross.points.len()).enumerate() {
                    let elem = containers::call(
                        ContainerOp::Get,
                        layout.clone(),
                        vec![Expr::Ident(array.clone()), Expr::Ident(at.clone())],
                    );
                    let field_val = classes::object_call(ObjectOp::Load(*field), vec![elem]);
                    let field_ty = if field.real {
                        if field.width == 32 {
                            heap::ValueType::shortreal()
                        } else {
                            heap::ValueType::real()
                        }
                    } else {
                        heap::ValueType::integral(field.width, field.signed)
                    };
                    push_component(self, builder, d, field_val, Some(field_ty), &mut loop_body);
                }
            } else {
                let flat_expr = containers::element_read(
                    &container,
                    &builder.session.types,
                    containers::call(
                        ContainerOp::Get,
                        layout.clone(),
                        vec![Expr::Ident(array.clone()), Expr::Ident(at.clone())],
                    ),
                );
                let flat_local = builder.declare(
                    &format!("$cflat{}_{serial}", sets[0]),
                    packed_type(record_struct.width() as u32, false, true),
                );
                loop_body.push(assign(&flat_local, flat_expr));
                for (d, leaf) in leaves.iter().enumerate() {
                    let sliced = unpacked_structs::real_from_bits(
                        leaf.real_precision(),
                        Expr::Select {
                            expr: Box::new(Expr::Ident(flat_local.clone())),
                            msb: ConstExpr::Literal((leaf.offset + leaf.width - 1).to_string()),
                            lsb: ConstExpr::Literal(leaf.offset.to_string()),
                            signed: leaf.r#type.is_signed,
                        },
                    );
                    push_component(
                        self,
                        builder,
                        d,
                        sliced,
                        Some(leaf_value_type(leaf)),
                        &mut loop_body,
                    );
                }
            }
            out.push(Stmt::Loop {
                kind: LoopKind::For,
                init: vec![assign(&at, Expr::Literal("0".into()))],
                condition: Some(binary(
                    Expr::Ident(at.clone()),
                    BinaryOp::Lt,
                    containers::call(ContainerOp::Size, layout, vec![Expr::Ident(array)]),
                )),
                step: vec![assign(
                    &at,
                    binary(
                        Expr::Ident(at.clone()),
                        BinaryOp::Add,
                        Expr::Literal("1".into()),
                    ),
                )],
                body: loop_body,
            });
            return Ok(());
        }
        // 1D fixed-size unpacked array of unpacked struct.
        let array = expression_binding::native_name(&builder.tree, expr, native)
            .ok_or_else(not_compatible)?;
        let shape = builder
            .dims
            .get(&array)
            .cloned()
            .ok_or_else(not_compatible)?;
        if shape.unpacked.len() != 1 || shape.container().is_some() {
            return Err(not_compatible());
        }
        let record_struct = shape
            .unpacked_struct_in(&builder.session.types)
            .cloned()
            .ok_or_else(not_compatible)?;
        let leaves = validate_struct(&record_struct)?;
        self.check_operand(builder, expr, place, false)?;
        let count = eval_ast_const_expr(
            &builder.tree.functions,
            &shape.unpacked[0].width,
            &builder.dims.const_env,
        )
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(not_compatible)?;
        if count > heap::MAX_BINS_PER_ITEM {
            return Err(unsupported(format!(
                "covergroup cross set expression of a fixed-size unpacked array with more than {} elements (IEEE 1800-2023 19.6.1.4)",
                heap::MAX_BINS_PER_ITEM
            )));
        }
        let stride = record_struct.width();
        let mut arr_ident = Expr::Ident(array);
        builder.rename_expr(&mut arr_ident);
        for position in 0..count {
            let base = position * stride;
            for (d, leaf) in leaves.iter().enumerate() {
                let lsb = base + leaf.offset;
                let msb = lsb + leaf.width - 1;
                let sliced = unpacked_structs::real_from_bits(
                    leaf.real_precision(),
                    Expr::Select {
                        expr: Box::new(arr_ident.clone()),
                        msb: ConstExpr::Literal(msb.to_string()),
                        lsb: ConstExpr::Literal(lsb.to_string()),
                        signed: leaf.r#type.is_signed,
                    },
                );
                push_component(self, builder, d, sliced, Some(leaf_value_type(leaf)), out);
            }
        }
        Ok(())
    }

    /// What the wildcard values of `values` of bin declaration `bins` of
    /// `point` that are matched as patterns mean for it (19.5.4, see
    /// `heap::MAX_WILDCARD_EXPANSION`): only one bin without a filter that
    /// a construction answers may have one, and a construction warns
    /// where its values, which are not listed, would be taken from other
    /// bins or leave them.
    fn patterns(
        &mut self,
        bins: &Bins,
        point: &heap::PointDescriptor,
        values: &[heap::RangeDescriptor],
        filter: Option<heap::BinFilter>,
    ) -> Converted<()> {
        if !bins.wildcard {
            return Ok(());
        }
        let pattern = values.iter().any(|value| {
            range_value(value)
                .is_some_and(|value| heap::value_count(&point.ty, true, value).is_none())
        });
        if !pattern {
            return Ok(());
        }
        if bins.array.is_some() || matches!(filter, Some(heap::BinFilter::Enumerate(_))) {
            return Err(unsupported(format!(
                "covergroup wildcard value of more than {} ranges of values in a bin array or a bin with a filter (IEEE 1800-2023 19.5.4)",
                heap::MAX_WILDCARD_EXPANSION
            )));
        }
        self.warns = true;
        Ok(())
    }
}

/// A cross as `N::$new` compiles its bins: its name, optional label, what it
/// crosses, by index among the coverpoints of the type, which `layout`
/// numbers, those coverpoints, their SV types, and the cross's synthesized
/// types/functions.
struct Crossing<'x> {
    index: usize,
    name: String,
    label: Option<String>,
    points: &'x [u32],
    layout: &'x Layout<'x>,
    points_of: &'x [heap::PointDescriptor],
    items: &'x [Type],
    env: &'x CrossEnv,
}

/// Whether `name` is declared as a constant in the scope of `dims`: a
/// parameter, also one of an unpacked array type, or a constant of a type
/// that does not fold to a number.
pub(super) fn declared_constant(dims: &PackedDimensions, name: &str) -> bool {
    dims.const_env.contains_key(name)
        || dims.parameter_values.contains_key(name)
        || dims.constant_types.contains_key(name)
        || dims.array_parameter_values.contains_key(name)
}

/// The values `item` of a coverpoint of type `ty` as an element of a range
/// list: constants of the type of the coverpoint, which resolve to these
/// values with no warning (19.5.7).
fn taking_part(ty: &heap::PointType, item: heap::ResolvedItem) -> heap::RangeDescriptor {
    use num_bigint::{BigInt, BigUint};
    let constant = |value: BigUint, mask: BigUint| {
        heap::Operand::Constant(heap::Constant {
            ty: ty.value_type(),
            value,
            mask,
        })
    };
    // The bits of a value of the type: its two's complement.
    let bits = |value: BigInt| {
        let modulus = BigInt::from(1) << ty.width;
        ((value % &modulus + &modulus) % &modulus)
            .magnitude()
            .clone()
    };
    match item {
        heap::ResolvedItem::Range { low, high } => heap::RangeDescriptor::Range {
            low: heap::Bound::Operand(constant(bits(low), BigUint::ZERO)),
            high: heap::Bound::Operand(constant(bits(high), BigUint::ZERO)),
        },
        heap::ResolvedItem::Exact { value, mask } => {
            heap::RangeDescriptor::Value(constant(value, mask))
        }
        heap::ResolvedItem::RealRange { low, high } => {
            let kind = ty.real.expect("real range on real coverpoint");
            let lo = heap::real_key_to_bits(kind, low);
            let hi = heap::real_key_to_bits(kind, high);
            if low == high {
                heap::RangeDescriptor::Value(constant(BigUint::from(lo), BigUint::ZERO))
            } else {
                heap::RangeDescriptor::Range {
                    low: heap::Bound::Operand(constant(BigUint::from(lo), BigUint::ZERO)),
                    high: heap::Bound::Operand(constant(BigUint::from(hi), BigUint::ZERO)),
                }
            }
        }
    }
}

/// The number `constant` stands for, by the signedness of its type, or
/// `None` where it has an x or z bit.
fn known_number(constant: &heap::Constant) -> Option<BigInt> {
    if constant.mask.bits() != 0 {
        return None;
    }
    let width = u64::from(constant.ty.width);
    let value = BigInt::from(constant.value.clone());
    Some(
        if constant.ty.signed && width != 0 && constant.value.bit(width - 1) {
            value - (BigInt::from(1) << width)
        } else {
            value
        },
    )
}

/// Whether one of the values `values` of a bin of a coverpoint of type
/// `ty`, `wildcard` if the declaration is, is matched as a pattern: a
/// wildcard constant of more ranges of values than are listed (19.5.4, see
/// `heap::MAX_WILDCARD_EXPANSION`).
fn patterned(ty: &heap::PointType, wildcard: bool, values: &[heap::RangeDescriptor]) -> bool {
    wildcard
        && values.iter().any(|value| {
            range_value(value).is_some_and(|value| heap::value_count(ty, true, value).is_none())
        })
}

/// Whether coverpoint `point` has an ignored or illegal transition beside
/// a wildcard transition value that is matched as a pattern, whose values a
/// construction cannot list to find what the transition removes (19.5.4,
/// 19.5.5, 19.5.6).
fn removal_beside_patterns(point: &heap::PointDescriptor) -> bool {
    let transitions = || {
        point.bins.iter().filter_map(|bin| match &bin.values {
            heap::BinValues::Transitions(sequences) => Some((bin, sequences)),
            _ => None,
        })
    };
    transitions().any(|(bin, _)| bin.kind != heap::BinKind::Bins)
        && transitions().any(|(bin, sequences)| {
            sequences
                .iter()
                .flatten()
                .any(|step| patterned(&point.ty, bin.wildcard, &step.values))
        })
}

/// The subroutines `value` calls.
fn subroutine_calls(value: &Expr, calls: &mut Vec<String>) {
    match value {
        Expr::Ident(_) | Expr::Literal(_) => {}
        Expr::Select { expr, .. } | Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => {
            subroutine_calls(expr, calls);
        }
        Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
            for part in parts {
                subroutine_calls(part, calls);
            }
        }
        Expr::Binary { left, right, .. } => {
            subroutine_calls(left, calls);
            subroutine_calls(right, calls);
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            subroutine_calls(condition, calls);
            subroutine_calls(then_expr, calls);
            subroutine_calls(else_expr, calls);
        }
        Expr::Call { callee, args, .. } => {
            if let Callee::Subroutine(name) = callee {
                calls.push(name.clone());
            }
            for arg in args.iter().flatten() {
                subroutine_calls(arg, calls);
            }
        }
        Expr::Inside { expr, items } => {
            subroutine_calls(expr, calls);
            for item in items {
                for operand in item.exprs() {
                    subroutine_calls(operand, calls);
                }
            }
        }
    }
}

/// The statements that hand instance `cg` the arguments of the covergroup
/// that its samples read, `stored` (19.3), with the types of those the
/// record of the instance keeps, by slot.
fn keep_formals(
    site: &Site<'_>,
    builder: &BodyBuilder<'_, '_, '_>,
    stored: &[(usize, Stored)],
    cg: &Expr,
) -> Converted<(Vec<Stmt>, Vec<heap::ValueType>)> {
    let mut body = Vec::new();
    let mut formals = Vec::new();
    for (index, stored) in stored {
        let formal = &site.model.new_formals[*index];
        let argument = Expr::Ident(
            builder
                .names
                .lookup(&formal.name)
                .ok_or_else(|| unsupported("covergroup argument"))?
                .to_owned(),
        );
        body.push(Stmt::Eval(match stored {
            Stored::Slot {
                slot,
                width,
                signed,
            } => {
                formals.push(heap::ValueType::integral(*width, *signed));
                coverage(
                    CoverageOp::FormalSet {
                        slot: *slot,
                        width: *width,
                        signed: *signed,
                    },
                    vec![cg.clone(), argument],
                )
            }
            Stored::Handle(field) => {
                classes::object_call(ObjectOp::Store(*field), vec![cg.clone(), argument])
            }
        }));
    }
    Ok((body, formals))
}

/// The statements that build the bins of instance `cg`. Where the
/// construction may know of a value that takes no part in its bin only now
/// (19.5.7), they issue the warnings of the heap as a `$warning`.
fn build(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    cg: &Expr,
    warns: bool,
) -> Vec<Stmt> {
    if !warns {
        return vec![Stmt::Eval(coverage(CoverageOp::Build, vec![cg.clone()]))];
    }
    reported(
        site,
        builder,
        cg,
        CoverageOp::Build,
        system_functions::Severity::Warning,
        "$warnings",
    )
}

/// The body of `N::$new` of the type of `site`, the variable of its
/// result, and the descriptor of the type, whose coverpoints and stored
/// arguments `sampled` found.
pub(super) fn body(
    site: &Site<'_>,
    builder: &mut BodyBuilder<'_, '_, '_>,
    handle: &Type,
    sampled: Sampled,
    cross_envs: &[CrossEnv],
) -> Converted<(String, Vec<Stmt>, heap::TypeDescriptor)> {
    let model = site.model;
    let Sampled {
        stored,
        mut points,
        items,
        bins: bits,
        crosses: cross_bits,
    } = sampled;
    let instance = builder.declare(HANDLE, handle.clone());
    let mut construction = Construction {
        site,
        instance: instance.clone(),
        inputs: Vec::new(),
        evaluate: Vec::new(),
        hand_over: Vec::new(),
        options: Vec::new(),
        sets: Vec::new(),
        filters: Vec::new(),
        answer: Vec::new(),
        cross_answer: Vec::new(),
        keyed: Vec::new(),
        warns: false,
        type_options: Vec::new(),
        active_class: None,
        active_literals: None,
    };
    let mut hidden_args = Vec::new();
    if site.class.is_some() {
        let mut this_expr = Expr::Ident(classes::THIS.to_owned());
        builder.rename_expr(&mut this_expr);
        hidden_args.push(this_expr);
    }
    for formal in &model.new_formals {
        if formal.direction.is_reference() {
            continue;
        }
        let mut formal_expr = Expr::Ident(formal.name.clone());
        builder.rename_expr(&mut formal_expr);
        hidden_args.push(formal_expr);
    }
    let native = site.tree.declarations();
    let layout = Layout::of_with_hidden(
        native,
        site.declaration(),
        &model.hidden_points,
        &model.cross_bindings,
    );
    let mut crosses = Vec::new();
    let mut point = 0;
    for (item_idx, item) in site.declaration().items.iter().enumerate() {
        let owner = site.item_owner(item_idx);
        site.with_owner_scope(builder, owner, |scoped, builder| {
            let switched = scoped.class.map(|c| c.name.as_str())
                != site.class.map(|c| c.name.as_str());
            if switched {
                construction.active_class = scoped.class.cloned();
                construction.active_literals = Some(scoped.literals.clone());
            }
            let eval_item_start = construction.evaluate.len();
            let hand_item_start = construction.hand_over.len();
            let ans_item_start = construction.answer.len();
            let cross_ans_item_start = construction.cross_answer.len();
            let item_result: Converted<()> = match item {
                CoverageItem::Option(option) => {
                    construction.option(builder, 0, option, Level::Covergroup)
                }
                CoverageItem::Coverpoint(coverpoint) => {
                    let mut declaration = 0;
                    let res = (|| -> Converted<()> {
                        for item in &coverpoint.items {
                            match item {
                                CoverpointItem::Option(option) => {
                                    construction.option(
                                        builder,
                                        point as u32 + 1,
                                        option,
                                        Level::Coverpoint,
                                    )?;
                                }
                                CoverpointItem::Bins(bins) => {
                                    let bin = construction.bins(
                                        builder,
                                        bins,
                                        &points[point],
                                        &items[point],
                                        bits[point][declaration],
                                    )?;
                                    points[point].bins.push(bin);
                                    declaration += 1;
                                }
                            }
                        }
                        if points[point].ty.real.is_some() && points[point].automatic() {
                            return Err(invalid(format!(
                                "real coverpoint `{}` of covergroup `{}` must specify at least one explicit `bins` (IEEE 1800-2023 19.5, 19.5.3)",
                                points[point].name, model.display
                            )));
                        }
                        if removal_beside_patterns(&points[point]) {
                            return Err(unsupported(format!(
                                "covergroup ignored or illegal transition beside a wildcard transition value of more than {} ranges of values (IEEE 1800-2023 19.5.4, 19.5.5, 19.5.6)",
                                heap::MAX_WILDCARD_EXPANSION
                            )));
                        }
                        Ok(())
                    })();
                    point += 1;
                    res
                }
                CoverageItem::Cross(cross) => {
                    let index = crosses.len();
                    let item = (points.len() + 1 + index) as u32;
                    let bits = &cross_bits[index];
                    let env = &cross_envs[index];
                    let crossing = Crossing {
                        index,
                        name: covergroups::cross_name(cross, index + 1),
                        label: cross
                            .label
                            .as_ref()
                            .map(|label| instances::normalize_identifier(&label.spelling)),
                        points: &layout.crosses[index].1,
                        layout: &layout,
                        points_of: &points,
                        items: &items,
                        env,
                    };
                    // Expose `CrossValType`, `CrossQueueType`, and cross-body
                    // functions for this cross only, restoring outer tables after.
                    let saved_aliases = builder.dims.type_aliases.clone();
                    let saved_builder_aliases = builder.type_aliases.clone();
                    let saved_returns = builder.dims.function_return_types.clone();
                    let saved_shapes = builder.dims.subroutine_param_shapes.clone();
                    let saved_dirs = builder.dims.subroutine_directions.clone();
                    let saved_names = builder.dims.subroutine_param_names.clone();
                    builder
                        .dims
                        .type_aliases
                        .insert("CrossValType".to_owned(), env.val_type.clone());
                    builder
                        .dims
                        .type_aliases
                        .insert("CrossQueueType".to_owned(), env.queue_type.clone());
                    builder
                        .type_aliases
                        .insert("CrossValType".to_owned(), env.val_type.clone());
                    builder
                        .type_aliases
                        .insert("CrossQueueType".to_owned(), env.queue_type.clone());
                    for (fn_name, info) in &env.functions {
                        builder
                            .dims
                            .function_return_types
                            .insert(fn_name.clone(), info.return_meta.clone());
                        Arc::make_mut(&mut builder.dims.subroutine_param_shapes)
                            .insert(fn_name.clone(), Arc::clone(&info.param_shapes));
                        Arc::make_mut(&mut builder.dims.subroutine_directions)
                            .insert(fn_name.clone(), info.directions.clone());
                        Arc::make_mut(&mut builder.dims.subroutine_param_names)
                            .insert(fn_name.clone(), info.param_names.clone());
                    }
                    let eval_start = construction.evaluate.len();
                    let hand_start = construction.hand_over.len();
                    let ans_start = construction.cross_answer.len();
                    let mut descriptor =
                        heap::CrossDescriptor::new(crossing.name.clone(), crossing.points.to_vec());
                    descriptor.iff = bits.iff;
                    descriptor.predicates = bits.count;
                    let mut declaration = 0;
                    let cross_result = (|| -> Converted<()> {
                        for item_of in &cross.body_items {
                            match item_of {
                                celox_sv_syntax::CrossItem::Option(option) => {
                                    construction.option(builder, item, option, Level::Cross)?;
                                }
                                celox_sv_syntax::CrossItem::Bins(bins) => {
                                    let bin = construction.cross_bins(
                                        builder,
                                        bins,
                                        &crossing,
                                        bits.bins[declaration],
                                    )?;
                                    descriptor.bins.push(bin);
                                    declaration += 1;
                                }
                                celox_sv_syntax::CrossItem::Function(_) => {}
                            }
                        }
                        Ok(())
                    })();
                    builder.dims.type_aliases = saved_aliases;
                    builder.type_aliases = saved_builder_aliases;
                    builder.dims.function_return_types = saved_returns;
                    builder.dims.subroutine_param_shapes = saved_shapes;
                    builder.dims.subroutine_directions = saved_dirs;
                    builder.dims.subroutine_param_names = saved_names;
                    cross_result.map(|()| {
                        for stmt in &mut construction.evaluate[eval_start..] {
                            rewrite_cross_calls_stmt(stmt, &env.functions, &hidden_args);
                        }
                        for stmt in &mut construction.hand_over[hand_start..] {
                            rewrite_cross_calls_stmt(stmt, &env.functions, &hidden_args);
                        }
                        for stmt in &mut construction.cross_answer[ans_start..] {
                            rewrite_cross_calls_stmt(stmt, &env.functions, &hidden_args);
                        }
                        crosses.push(descriptor);
                    })
                }
            };
            if switched {
                construction.active_class = None;
                construction.active_literals = None;
            }
            item_result?;
            scoped.substitute_owner_stmts(builder, &mut construction.evaluate[eval_item_start..]);
            scoped.substitute_owner_stmts(builder, &mut construction.hand_over[hand_item_start..]);
            scoped.substitute_owner_stmts(builder, &mut construction.answer[ans_item_start..]);
            scoped.substitute_owner_stmts(
                builder,
                &mut construction.cross_answer[cross_ans_item_start..],
            );
            Ok(())
        })?;
    }
    let Construction {
        inputs,
        evaluate,
        hand_over,
        mut options,
        sets,
        filters,
        answer,
        cross_answer,
        warns,
        type_options,
        ..
    } = construction;
    // Hidden overridden base coverpoints retained for surviving base crosses
    // must not contribute to coverage (IEEE 1800-2023 19.4.1): force weight=0.
    for &hidden in &model.hidden_points {
        options.push(heap::OptionInit {
            item: hidden as u32 + 1,
            option: heap::OptionId::Weight,
            value: heap::OptionValue::Operand(heap::Operand::Constant(heap::Constant {
                ty: heap::ValueType::integral(32, true),
                value: BigUint::ZERO,
                mask: BigUint::ZERO,
            })),
        });
    }
    let cg = Expr::Ident(instance.clone());
    // The string, real, and class handle arguments are properties of the object.
    // An embedded covergroup also stores its owning object handle at offset 0 so
    // methods invoked on arbitrary expressions can retrieve `this` (19.4).
    let mut handles = Vec::new();
    if site.class.is_some() {
        handles.push((0, crate::system_functions::HandleProperty::Object));
    }
    handles.extend(stored.iter().filter_map(|(_, stored)| match stored {
        Stored::Handle(field) => Some((field.offset, field.handle?)),
        Stored::Slot { .. } => None,
    }));
    let size = stored
        .iter()
        .filter_map(|(_, stored)| match stored {
            Stored::Handle(field) => Some(field.offset + field.bytes().next_multiple_of(8)),
            Stored::Slot { .. } => None,
        })
        .max()
        .unwrap_or(0)
        .max(if site.class.is_some() { 8 } else { 0 });
    let mut body = evaluate;
    body.push(assign(
        &instance,
        coverage(
            CoverageOp::New {
                class: model.class(),
                size,
                handles,
            },
            vec![Expr::Call {
                callee: Callee::Subroutine(model.type_subroutine()),
                args: Vec::new(),
                arg_order: Vec::new(),
            }],
        ),
    ));
    if site.class.is_some() {
        let mut this_expr = Expr::Ident(classes::THIS.to_owned());
        builder.rename_expr(&mut this_expr);
        body.push(Stmt::Eval(classes::object_call(
            ObjectOp::Store(covergroups::owner_field()),
            vec![cg.clone(), this_expr],
        )));
    }
    let (keep, formals) = keep_formals(site, builder, &stored, &cg)?;
    body.extend(keep);
    body.extend(hand_over);
    body.extend(answer);
    body.extend(cross_answer);
    body.extend(build(site, builder, &cg, warns));
    let mut descriptor = heap::TypeDescriptor::new(&model.display);
    descriptor.embedded = model.owner.is_some();
    descriptor.inputs = inputs;
    descriptor.formals = formals;
    descriptor.points = points;
    descriptor.options = options;
    descriptor.sets = sets;
    descriptor.filters = filters;
    descriptor.crosses = crosses;
    for (item, option, value) in type_options {
        type_option(&mut descriptor, item, option, value);
    }
    for &hidden in &model.hidden_points {
        if let Some(point) = descriptor.points.get_mut(hidden) {
            point.type_options.weight = 0;
        }
    }
    Ok((instance, body, descriptor))
}

/// Assign `value` to member `option` of `type_option` of item `item` of
/// `descriptor` (19.7.1): item 0 is the covergroup, then the coverpoints,
/// then the crosses. The levels are those `covergroups::option_member`
/// allows.
fn type_option(
    descriptor: &mut heap::TypeDescriptor,
    item: u32,
    option: heap::TypeOptionId,
    value: TypeValue,
) {
    use heap::TypeOptionId as Id;
    let points = descriptor.points.len();
    let item = item as usize;
    if item == 0 {
        let options = &mut descriptor.type_options;
        match (option, value) {
            (Id::Weight, TypeValue::Int(value)) => options.weight = value,
            (Id::Goal, TypeValue::Int(value)) => options.goal = value,
            (Id::Comment, TypeValue::Text(value)) => options.comment = value,
            (Id::MergeInstances, TypeValue::Bit(value)) => options.merge_instances = value,
            (Id::DistributeFirst, TypeValue::Bit(value)) => options.distribute_first = value,
            (Id::RealInterval, TypeValue::Real(value)) => options.real_interval = value,
            _ => unreachable!("a member of the type options of a covergroup"),
        }
        return;
    }
    let options = if item <= points {
        &mut descriptor.points[item - 1].type_options
    } else {
        &mut descriptor.crosses[item - 1 - points].type_options
    };
    match (option, value) {
        (Id::Weight, TypeValue::Int(value)) => options.weight = value,
        (Id::Goal, TypeValue::Int(value)) => options.goal = value,
        (Id::Comment, TypeValue::Text(value)) => options.comment = value,
        (Id::RealInterval, TypeValue::Real(value)) if item <= points => {
            options.real_interval = Some(value);
        }
        _ => unreachable!("a member of the type options of a coverpoint or cross"),
    }
}
