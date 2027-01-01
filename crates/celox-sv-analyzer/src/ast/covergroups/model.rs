//! What the analysis knows of a covergroup type where it is used.

use super::*;
use crate::procedural::ParamDirection;
use crate::system_functions::ObjectField;
use celox_sv_syntax::{CoverageEvent, CovergroupKind, SubroutinePort, TimingControlId};

/// A formal of `new` or of `sample` of a covergroup (IEEE 1800-2023 19.3,
/// 19.8.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) struct Formal {
    pub name: String,
    pub direction: ParamDirection,
    pub r#type: Type,
    /// The default a call that omits the actual takes (13.5.3): an
    /// expression of the file that declares the covergroup, which the scope
    /// that declares it binds in the subroutine. Another scope reads only
    /// whether there is one.
    pub default: Option<celox_sv_syntax::ExprId>,
}

/// A coverpoint or cross of a covergroup type, as a use of the type names it
/// (IEEE 1800-2023 19.5, 19.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) struct Item {
    /// The name the language can use: the label, or the variable of an
    /// unlabelled coverpoint of one; `None` for a name only reports show.
    pub name: Option<String>,
    pub cross: bool,
}

/// A covergroup type, as the scope that declares it bound its header. It is
/// what travels to the scopes that use the type: a scope-level one with the
/// symbols of its scope, an embedded one with its class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) struct Covergroup {
    /// The reserved class name, which identifies the type in the design.
    pub name: String,
    /// The name reports and messages show, such as `Top.cg` or `p::cg`.
    pub display: String,
    /// The identifier of the declaration, which names the property of an
    /// embedded covergroup.
    pub identifier: String,
    /// The declaration, in the file of the scope that declares the type:
    /// that scope makes the subroutines of the type from it.
    pub declaration: CovergroupId,
    /// The class an embedded covergroup is declared in (19.4): its
    /// subroutines take an object of the class, whose property the handle
    /// is, where those of another covergroup take the handle.
    pub owner: Option<String>,
    /// The formals of `new` (19.3).
    pub new_formals: Vec<Formal>,
    /// The formals of `sample`: none unless the covergroup is declared `with
    /// function sample` (19.8.1).
    pub sample_formals: Vec<Formal>,
    /// The coverpoints, then the crosses, in the order the heap numbers
    /// them from item 1: the declared coverpoints, those of the variables
    /// the crosses cross, then the crosses (see `compile::Layout`).
    pub items: Vec<Item>,
    /// The clocking event of the type, at which each of its instances is
    /// sampled (19.3): the instance of a declaration of a module or a
    /// program with an initializer by a sampler of the scope (see
    /// `procedural::covergroup_sites`), any other by the process that
    /// [`Self::spawn_subroutine`] starts. An event in the file of
    /// [`Self::declaration`], bound in the scope that declares the type, or
    /// in the class of an embedded one.
    pub event: Option<TimingControlId>,
    /// Constructor inputs read by the clocking event, indexed by formal.
    /// Each instance keeps their values, including any default arguments.
    pub event_inputs: Vec<(usize, ObjectField)>,
    /// The definition-only bit option of this specialization (19.7.1).
    pub strobe: bool,
    /// Whether an interface declares the type (19.3, 25.3). Each instance of
    /// the interface, and each view of one through a port, holds the
    /// subroutines of the type under names of its own, as they read its
    /// members (see [`instance_subroutine`]); only the interface's own body
    /// uses the type.
    pub interface: bool,
    /// For `covergroup extends` (IEEE 1800-2023 19.4.1), the effective merged
    /// declaration combining inherited and derived items. `None` for non-extended
    /// covergroups, which read `declaration` directly.
    pub merged: Option<Arc<celox_sv_syntax::CovergroupDeclaration>>,
    /// Indices of overridden base coverpoints retained solely because a
    /// surviving base cross references them (IEEE 1800-2023 19.4.1).
    pub hidden_points: Vec<usize>,
    /// Per-cross coverpoint bindings inherited from earlier declarations in a
    /// `covergroup extends` chain (IEEE 1800-2023 19.4.1).
    pub cross_bindings: Vec<std::collections::BTreeMap<String, usize>>,
    /// Declaring class name for each item in `merged.items` (1-to-1 parallel),
    /// so inherited expressions bind in their declaring class's lexical scope
    /// (IEEE 1800-2023 19.4.1). Empty for non-extended covergroups.
    pub item_owners: Vec<String>,
    /// Declaring class of the root covergroup header (`new` formals, `sample`
    /// formals, and clocking event) when extended via `covergroup extends`.
    pub header_owner: Option<String>,
    /// Pointer identity of the `Declarations` arena that `declaration`/`merged`
    /// index, used to guard cross-file `covergroup extends`.
    pub arena_id: usize,
    /// Why the type cannot be constructed or sampled: something it declares
    /// is not supported, or its header does not bind. The declaration
    /// itself is accepted, so that a covergroup nothing uses keeps a design
    /// building; a `new` or a method call of the type reports this, and the
    /// type has no subroutines.
    pub rejection: Option<AnalyzerError>,
}

impl Covergroup {
    /// The effective declaration of this covergroup: the merged declaration for
    /// an extended covergroup (19.4.1), or the parsed declaration directly.
    pub fn declaration<'a>(
        &'a self,
        native: &'a Declarations,
    ) -> &'a celox_sv_syntax::CovergroupDeclaration {
        self.merged
            .as_deref()
            .unwrap_or_else(|| native.covergroup(self.declaration))
    }

    /// The key of the type in the heap.
    pub fn key(&self) -> u64 {
        celox_heap::coverage::type_key(&self.name)
    }

    /// The class of the objects of the instances.
    pub fn class(&self) -> u32 {
        classes::class_id(&self.name)
    }

    /// The subroutine that registers the type and returns its key.
    pub fn type_subroutine(&self) -> String {
        format!("{}::$type", self.name)
    }

    /// The subroutine that constructs an instance.
    pub fn new_subroutine(&self) -> String {
        format!("{}::$new", self.name)
    }

    /// The subroutine that samples an instance.
    pub fn sample_subroutine(&self) -> String {
        format!("{}::$sample", self.name)
    }

    /// The subroutine that starts sampling an instance at the clocking
    /// event of the type and returns its handle, which a `new` of a type
    /// with one calls with the instance it constructs, unless a declaration
    /// of a module or a program constructs it (19.3; see
    /// `procedural::covergroup_subroutines`).
    pub fn spawn_subroutine(&self) -> String {
        format!("{}::$spawn", self.name)
    }

    /// The subroutine of `get_inst_coverage(ref int, ref int)` of an
    /// instance (19.8).
    pub fn counts_subroutine(&self) -> String {
        format!("{}::$counts", self.name)
    }

    /// The subroutine of `get_coverage(ref int, ref int)` of the type
    /// (19.8).
    pub fn type_counts_subroutine(&self) -> String {
        format!("{}::$type_counts", self.name)
    }

    /// The item named `name`, its number among the items of the heap from
    /// 1, and whether it is a cross.
    pub fn item(&self, name: &str) -> Option<(u32, bool)> {
        self.items
            .iter()
            .position(|item| item.name.as_deref() == Some(name))
            .map(|index| (index as u32 + 1, self.items[index].cross))
    }

    /// The `ref` and `const ref` formals of `new`, by their index among
    /// [`Self::new_formals`] (19.3): `N::$sample` takes them after the
    /// handle, before the formals of `sample`.
    pub fn references(&self) -> impl Iterator<Item = (usize, &Formal)> {
        self.new_formals
            .iter()
            .enumerate()
            .filter(|(_, formal)| formal.direction.is_reference())
    }

    /// Whether `new` of the type has a `ref` or `const ref` formal: only a
    /// declaration of a module or a program with an initializer constructs
    /// an instance then (see `procedural::covergroup_sites`).
    pub fn has_references(&self) -> bool {
        self.references().next().is_some()
    }

    /// Whether the type has [`Self::spawn_subroutine`]: a clocking event,
    /// and no `ref` formal, whose instances only a declaration constructs.
    pub fn spawns(&self) -> bool {
        self.event.is_some() && !self.has_references()
    }

    /// The type, when it can be constructed and sampled.
    pub fn usable(&self) -> Converted<&Self> {
        match &self.rejection {
            Some(rejection) => Err(rejection.clone()),
            None => Ok(self),
        }
    }
}

/// The formals of `N::$counts` after the handle of the instance, which are
/// those of `N::$type_counts`: the number of the item, then the two `int`
/// formals that `get_coverage` and `get_inst_coverage` take by reference
/// (IEEE 1800-2023 19.8).
pub(in crate::ast) fn count_formals() -> Vec<Formal> {
    let formal = |name: &str, direction, r#type| Formal {
        name: name.to_owned(),
        direction,
        r#type,
        default: None,
    };
    vec![
        formal(
            ITEM_FORMAL,
            ParamDirection::Input,
            classes::unsigned_type(32),
        ),
        formal(
            "covered",
            ParamDirection::Ref,
            crate::ast::procedural::int_type(),
        ),
        formal(
            "total",
            ParamDirection::Ref,
            crate::ast::procedural::int_type(),
        ),
    ]
}

/// The source name of the formal of `N::$counts` and `N::$type_counts` that
/// numbers the item, which no identifier of a source spells.
pub(in crate::ast) const ITEM_FORMAL: &str = "$item";

/// Whether subroutine `name` samples an instance of a covergroup.
pub(in crate::ast) fn is_sampler(name: &str) -> bool {
    is_class(name) && name.ends_with("::$sample")
}

/// Whether subroutine `name` starts the sampler of an instance of a
/// covergroup with a clocking event (see [`Covergroup::spawn_subroutine`]).
pub(in crate::ast) fn is_spawner(name: &str) -> bool {
    is_class(name) && name.ends_with("::$spawn")
}

/// Whether subroutine `name` constructs an instance of a covergroup.
pub(crate) fn is_constructor(name: &str) -> bool {
    is_class(name) && name.ends_with("::$new")
}

/// The name subroutine `name` of a covergroup type has in the instance of an
/// interface, or the view of one through a port, whose members are bound
/// with `prefix`, when `name` is a subroutine of a covergroup type of the
/// interface, one of `models`, or one of an interface instance its body
/// binds: `$covergroup@prefix::N::$sample` for `$covergroup::N::$sample`,
/// `$covergroup@prefix$inner::N::$sample` for `$covergroup@inner::N::$sample`,
/// as the members of a nested instance are named. The subroutines read the
/// members of the instance, so two instances of the interface in one scope
/// have their own; the type, its class and its key stay those of the
/// interface (IEEE 1800-2023 19.3). The name keeps the suffix of its role,
/// which tells what the subroutine does, and starts with
/// [`INSTANCE_PREFIX`], which no other name of the design starts with: every
/// other covergroup name starts with [`PREFIX`].
pub(in crate::ast) fn instance_subroutine(
    name: &str,
    models: &[Arc<Covergroup>],
    prefix: &str,
) -> Option<String> {
    if let Some(rest) = name.strip_prefix(INSTANCE_PREFIX) {
        let (inner, rest) = rest.split_once("::")?;
        return Some(format!("{INSTANCE_PREFIX}{prefix}${inner}::{rest}"));
    }
    let (base, _) = name.split_at(name.rfind("::$")?);
    let rest = name.strip_prefix(PREFIX)?;
    models
        .iter()
        .any(|model| model.interface && model.owner.is_none() && model.name == base)
        .then(|| format!("{INSTANCE_PREFIX}{prefix}::{rest}"))
}

/// Whether subroutine `name` is a subroutine of a covergroup type of an
/// interface in an instance or a port view of it (see
/// [`instance_subroutine`]).
pub(in crate::ast) fn is_instance_subroutine(name: &str) -> bool {
    name.starts_with(INSTANCE_PREFIX)
}

fn invalid(text: impl Into<String>) -> AnalyzerError {
    AnalyzerError::InvalidCovergroup(text.into())
}

/// What messages name subroutine `N::$new` or `N::$sample` of a covergroup
/// type by: its method and the type, whose `ref` formals of `new` are
/// those of `references`.
#[derive(Debug, Clone)]
pub(in crate::ast) struct Named {
    display: String,
    method: &'static str,
    references: Vec<String>,
}

impl Named {
    /// The name of the method in messages that name a subroutine.
    fn method(&self) -> String {
        // The message quotes the subroutine: "`new` of covergroup `Top.cg`".
        format!("{}` of covergroup `{}", self.method, self.display)
    }
}

/// Record what messages name the subroutines `new` and `sample` of `model`
/// by (see [`in_covergroup_terms`]).
pub(in crate::ast) fn name_subroutines(session: &mut Session, model: &Covergroup) {
    if session
        .covergroup_names
        .contains_key(&model.sample_subroutine())
    {
        return;
    }
    let references = model
        .references()
        .map(|(_, formal)| formal.name.clone())
        .collect::<Vec<_>>();
    for (subroutine, method) in [
        (model.new_subroutine(), "new"),
        (model.sample_subroutine(), "sample"),
    ] {
        session.covergroup_names.insert(
            subroutine,
            Named {
                display: model.display.clone(),
                method,
                references: references.clone(),
            },
        );
    }
}

/// `error` of a call or of the body of subroutine `N::$new` or
/// `N::$sample` of a covergroup type that `names` names, in the terms of the
/// covergroup: its method and its name instead of the subroutine, which no
/// source spells. A `ref` argument of `new` that an expression of the
/// covergroup writes is an error of the covergroup: "a covergroup cannot
/// modify any argument to the new operator, a ref argument will be treated
/// the same as a read-only const ref argument" (19.3); a `ref` argument of
/// `sample`, which the analysis treats as a `const ref` one as well, is not
/// supported written.
pub(in crate::ast) fn in_covergroup_terms(
    error: AnalyzerError,
    names: &HashMap<String, Named>,
) -> AnalyzerError {
    error.map_source(|error| match error {
        AnalyzerError::InvalidCallArguments { subroutine, detail }
            if let Some(named) = names.get(&subroutine) =>
        {
            AnalyzerError::InvalidCallArguments {
                subroutine: named.method(),
                detail,
            }
        }
        AnalyzerError::InvalidRefArgument {
            subroutine,
            argument,
            detail,
        } if let Some(named) = names.get(&subroutine) => {
            if !detail.starts_with("a const ref argument cannot be written") {
                return AnalyzerError::InvalidRefArgument {
                    subroutine: named.method(),
                    argument,
                    detail,
                };
            }
            if named.references.contains(&argument) {
                invalid(format!(
                    "ref argument `{argument}` of covergroup `{}` is written by an expression of the covergroup, which cannot modify an argument of `new`: a ref argument is read-only, as a const ref argument is (IEEE 1800-2023 19.3)",
                    named.display
                ))
            } else {
                unsupported(format!(
                    "covergroup ref argument `{argument}` of the sample method of `{}` written by an expression of the covergroup (IEEE 1800-2023 19.8.1)",
                    named.display
                ))
            }
        }
        error => error,
    })
}

/// The rejection of a `new` of a covergroup with a `ref` formal that is not
/// the initializer of a declaration of a module or a program (19.3).
pub(in crate::ast) fn outside_a_site() -> AnalyzerError {
    unsupported(
        "covergroup ref argument outside a declaration with an initializer (IEEE 1800-2023 19.3)",
    )
}

/// A rejection of something the analysis does not support in a covergroup:
/// every one starts with `covergroup `, which the tracking issues key on.
fn deferred(error: AnalyzerError) -> AnalyzerError {
    error.map_source(|error| match error {
        AnalyzerError::Unsupported(text) if !text.starts_with("covergroup ") => {
            unsupported(format!("covergroup argument ({text})"))
        }
        error => error,
    })
}

/// The error of making the subroutines of a covergroup type. What the
/// analysis does not support of the expressions of its items starts with
/// `covergroup `, as every rejection of a covergroup does.
pub(in crate::ast) fn rejected(error: AnalyzerError) -> AnalyzerError {
    error.map_source(|error| match error {
        AnalyzerError::Unsupported(text) if !text.starts_with("covergroup ") => {
            unsupported(format!("covergroup expression ({text})"))
        }
        error => error,
    })
}

/// The formals `ports` of `what` of the covergroup, bound in `context`.
fn formals(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    ports: &[SubroutinePort],
    context: &PackedDimensions,
) -> Converted<Vec<Formal>> {
    Ok(
        type_binding::port_formals(ports, "covergroup", tree, session, context)?
            .into_iter()
            .map(|(name, direction, r#type, default)| Formal {
                name,
                direction,
                r#type,
                default,
            })
            .collect(),
    )
}

/// The model of covergroup `id` of the file of `tree`, of `names`, embedded
/// in class `owner` if it is, with its header bound in `context`, the
/// scope that declares it. What the standard makes illegal is an error; what
/// the analysis does not support, or cannot bind, is kept in the model for
/// the uses of the type (see [`Covergroup::rejection`]).
pub(in crate::ast) fn build(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: CovergroupId,
    names: Names,
    owner: Option<String>,
    context: &PackedDimensions,
) -> Converted<Covergroup> {
    let declaration = tree.declarations().covergroup(id);
    let arena_id = std::ptr::from_ref(tree.declarations()) as usize;
    let mut model = Covergroup {
        name: names.class,
        display: names.display,
        identifier: identifier(tree.declarations(), id),
        declaration: id,
        owner,
        new_formals: Vec::new(),
        sample_formals: Vec::new(),
        items: Vec::new(),
        event: None,
        event_inputs: Vec::new(),
        strobe: strobes(tree, session, declaration, context),
        interface: classes::enclosing_unit(tree.declarations(), declaration.tokens)
            .is_some_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface),
        merged: None,
        hidden_points: Vec::new(),
        cross_bindings: Vec::new(),
        item_owners: Vec::new(),
        header_owner: None,
        arena_id,
        rejection: None,
    };
    fn reject(model: &mut Covergroup, error: AnalyzerError) {
        model.rejection.get_or_insert(deferred(error));
    }
    // A class of an interface reads the members of the first instance of
    // the interface in every instance (a limitation of classes declared in
    // interfaces): what a covergroup embedded in one samples would be wrong.
    if model.interface && model.owner.is_some() {
        reject(
            &mut model,
            unsupported(
                "covergroup embedded in a class declared in an interface (IEEE 1800-2023 19.4, 25.3)",
            ),
        );
    }
    let CovergroupKind::Declared { ports, event } = &declaration.kind else {
        reject(
            &mut model,
            unsupported("covergroup extends (IEEE 1800-2023 19.4.1)"),
        );
        return Ok(model);
    };
    let layout = compile::Layout::of(tree.declarations(), declaration);
    model.items = layout
        .names
        .iter()
        .map(|name| Item {
            name: name.clone(),
            cross: false,
        })
        .chain(layout.crosses.iter().map(|(cross, _)| {
            Item {
                name: cross
                    .label
                    .as_ref()
                    .map(|label| instances::normalize_identifier(&label.spelling)),
                cross: true,
            }
        }))
        .collect();
    match formals(tree, session, ports.as_deref().unwrap_or_default(), context) {
        Ok(formals) => model.new_formals = formals,
        Err(error) => reject(&mut model, error),
    }
    let mut rejection = None;
    for formal in &mut model.new_formals {
        let ty = &formal.r#type;
        match formal.direction {
            ParamDirection::Input => {
                // A numeric array has fixed storage with no heap references.
                let fixed = ty.container().is_none() && !ty.is_unpacked_struct_in(&session.types);
                let numeric = matches!(
                    ty.kind(),
                    TypeKind::Bit
                        | TypeKind::Logic
                        | TypeKind::Reg
                        | TypeKind::Implicit
                        | TypeKind::Real
                        | TypeKind::Shortreal
                );
                if !fixed || (!ty.unpacked_ranges.is_empty() && !numeric) {
                    rejection.get_or_insert_with(|| {
                        unsupported("covergroup input of a dynamic container, unpacked structure or nonnumeric array type (IEEE 1800-2023 19.3)")
                    });
                }
            }
            ParamDirection::Output | ParamDirection::Inout => {
                return Err(invalid(format!(
                    "argument `{}` of covergroup `{}` is an output or inout argument (IEEE 1800-2023 19.3)",
                    formal.name, model.display
                )));
            }
            // "A ref argument will be treated the same as a read-only const
            // ref argument" (19.3). The instance reads the variable its
            // declaration names (see `procedural::covergroup_sites`); an
            // embedded covergroup is constructed by `new` of its class
            // alone, which is no such declaration.
            ParamDirection::Ref | ParamDirection::ConstRef => {
                formal.direction = ParamDirection::ConstRef;
                if model.owner.is_some() {
                    rejection.get_or_insert_with(outside_a_site);
                }
                // Each sample passes the original variable to a const ref
                // formal. A whole unpacked record would need the separate
                // arguments for its members as well.
                if ty.is_unpacked_struct_in(&session.types) {
                    rejection.get_or_insert_with(|| {
                        unsupported(
                            "covergroup ref argument of unpacked structure type (IEEE 1800-2023 19.3)",
                        )
                    });
                }
            }
        }
    }
    if let Some(rejection) = rejection {
        model.rejection.get_or_insert(rejection);
    }
    match event {
        None => {}
        Some(CoverageEvent::Clocking(id)) => {
            model.event = Some(*id);
            match event_inputs(tree, &model, *id, context) {
                Ok(inputs) => model.event_inputs = inputs,
                Err(error) => reject(&mut model, error),
            }
        }
        Some(CoverageEvent::Block(_)) => reject(
            &mut model,
            unsupported("covergroup block event (IEEE 1800-2023 19.3)"),
        ),
        Some(CoverageEvent::Sample(ports)) => {
            match formals(tree, session, ports, context) {
                Ok(formals) => model.sample_formals = formals,
                Err(error) => reject(&mut model, error),
            }
            for formal in &mut model.sample_formals {
                if formal.direction == ParamDirection::Output {
                    return Err(invalid(format!(
                        "argument `{}` of the sample method of covergroup `{}` is an output argument (IEEE 1800-2023 19.8.1)",
                        formal.name, model.display
                    )));
                }
                if model
                    .new_formals
                    .iter()
                    .any(|other| other.name == formal.name)
                {
                    return Err(invalid(format!(
                        "`{}` is an argument of covergroup `{}` and of its sample method (IEEE 1800-2023 19.8.1)",
                        formal.name, model.display
                    )));
                }
                // The covergroup reads a formal of `sample` in the sample
                // alone, and writes none: a `ref` one is a `const ref` one,
                // which the call passes as any subroutine call does.
                if formal.direction == ParamDirection::Ref {
                    formal.direction = ParamDirection::ConstRef;
                }
            }
        }
    }
    // The items: what is illegal is an error here, and what is not
    // supported is rejected where the type is used.
    let sample_formals = model
        .sample_formals
        .iter()
        .map(|formal| formal.name.clone())
        .collect::<Vec<_>>();
    if let Some(error) = compile::check(
        tree.declarations(),
        declaration,
        &model.display,
        &sample_formals,
    )? {
        reject(&mut model, error);
    }
    Ok(model)
}

/// Build an extended embedded covergroup (`covergroup extends cg;`, IEEE
/// 1800-2023 19.4.1) in derived class `owner`, inheriting formals and event
/// from `base` and merging items per 19.4.1.
pub(in crate::ast) fn build_extended(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: CovergroupId,
    base: &Covergroup,
    names: Names,
    owner: String,
    context: &PackedDimensions,
) -> Converted<Covergroup> {
    let native = tree.declarations();
    let ext = native.covergroup(id);
    let arena_id = std::ptr::from_ref(native) as usize;
    let interface = classes::enclosing_unit(native, ext.tokens)
        .is_some_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface);
    let header_owner = base.header_owner.clone().or_else(|| base.owner.clone());
    let mut model = Covergroup {
        name: names.class,
        display: names.display,
        identifier: identifier(native, id),
        declaration: base.declaration,
        owner: Some(owner.clone()),
        new_formals: base.new_formals.clone(),
        sample_formals: base.sample_formals.clone(),
        items: Vec::new(),
        event: base.event,
        event_inputs: base.event_inputs.clone(),
        strobe: base.strobe,
        interface,
        merged: None,
        hidden_points: Vec::new(),
        cross_bindings: Vec::new(),
        item_owners: Vec::new(),
        header_owner,
        arena_id,
        rejection: base.rejection.clone(),
    };
    if model.interface {
        model.rejection.get_or_insert(unsupported(
            "covergroup embedded in a class declared in an interface (IEEE 1800-2023 19.4, 25.3)",
        ));
    }
    if base.arena_id != arena_id {
        model.rejection.get_or_insert(unsupported(
            "covergroup extends of a base covergroup from another compilation unit (IEEE 1800-2023 19.4.1)",
        ));
        return Ok(model);
    }
    let base_decl = base.declaration(native);
    let base_owner = base.owner.as_deref().unwrap_or(&owner);
    let (merged, hidden_points, cross_bindings, item_owners) = compile::merge_extended(
        native,
        base_decl,
        &base.hidden_points,
        &base.cross_bindings,
        base_owner,
        &base.item_owners,
        ext,
        &owner,
        &model.display,
    )?;
    let ext_sets_strobe = ext.items.iter().any(|item| {
        matches!(
            item,
            celox_sv_syntax::CoverageItem::Option(option)
                if option.type_option
                    && instances::normalize_identifier(&option.member.spelling) == "strobe"
        )
    });
    model.strobe = if ext_sets_strobe {
        strobes(tree, session, ext, context)
    } else {
        base.strobe
    };
    let layout = compile::Layout::of_with_hidden(native, &merged, &hidden_points, &cross_bindings);
    model.items = layout
        .names
        .iter()
        .enumerate()
        .map(|(idx, name)| Item {
            name: if hidden_points.contains(&idx) {
                None
            } else {
                name.clone()
            },
            cross: false,
        })
        .chain(layout.crosses.iter().map(|(cross, _)| {
            Item {
                name: cross
                    .label
                    .as_ref()
                    .map(|label| instances::normalize_identifier(&label.spelling)),
                cross: true,
            }
        }))
        .collect();
    let sample_formals: Vec<String> = model
        .sample_formals
        .iter()
        .map(|formal| formal.name.clone())
        .collect();
    if let Some(error) = compile::check_with_hidden(
        native,
        &merged,
        &model.display,
        &sample_formals,
        &hidden_points,
        &cross_bindings,
    )? {
        model.rejection.get_or_insert(deferred(error));
    }
    model.merged = Some(Arc::new(merged));
    model.hidden_points = hidden_points;
    model.cross_bindings = cross_bindings;
    model.item_owners = item_owners;
    Ok(model)
}

/// A clocking event may refer to arguments of the group (19.3).
/// Each declaration site binds its own references. For an input the
/// sampler needs the value passed at construction, even when no
/// coverpoint reads it.
fn event_inputs(
    tree: &AnalysisContext<'_>,
    model: &Covergroup,
    event: TimingControlId,
    context: &PackedDimensions,
) -> Converted<Vec<(usize, ObjectField)>> {
    if model.new_formals.is_empty() {
        return Ok(Vec::new());
    }
    let native = tree.declarations();
    let tokens = native.timing_control(event).tokens;
    let names = native
        .expression_nodes()
        .filter_map(|(_, expression)| {
            if tokens.start <= expression.tokens.start
                && expression.tokens.end <= tokens.end
                && let celox_sv_syntax::ExprKind::Name(name) = &expression.kind
            {
                return Some(instances::normalize_identifier(&name.spelling));
            }
            None
        })
        .collect::<fxhash::FxHashSet<_>>();
    let mut inputs = Vec::new();
    let mut offset = if model.owner.is_some() { 8 } else { 0 };
    for (index, formal) in model.new_formals.iter().enumerate() {
        if formal.direction.is_reference() || !names.contains(&formal.name) {
            continue;
        }
        let ty = &formal.r#type;
        let mut element = ty.clone();
        element.unpacked_ranges_mut().clear();
        let mut field = classes::field(&tree.functions, &element, &context.const_env, offset)?;
        if !ty.unpacked_ranges.is_empty() {
            // A fixed numeric array occupies one field in declaration
            // order. Its event expression selects elements as usual.
            field.signed = false;
            field.real = false;
            field.width = unpacked_dimension_widths(&ty.unpacked_ranges)
                .into_iter()
                .try_fold(field.width, |width, dimension| {
                    let size =
                        eval_ast_const_expr(&tree.functions, &dimension.width, &context.const_env)?;
                    width.checked_mul(u32::try_from(size).ok()?)
                })
                .ok_or_else(|| unsupported("covergroup clocking event array input width"))?;
        }
        field.key = crate::system_functions::ChangeKey::Property(classes::property_key(
            &model.name,
            &formal.name,
        ));
        offset = field
            .offset
            .checked_add(field.storage().next_multiple_of(8))
            .ok_or_else(|| unsupported("covergroup clocking event input size"))?;
        inputs.push((index, field));
    }
    Ok(inputs)
}

/// Whether covergroup `declaration` assigns `type_option.strobe` a value
/// that the declaring scope `context` converts to a set bit
/// (IEEE 1800-2023 19.7.1).
fn strobes(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    declaration: &celox_sv_syntax::CovergroupDeclaration,
    context: &PackedDimensions,
) -> bool {
    let native = tree.declarations();
    let Some(option) = declaration.items.iter().find_map(|item| {
        let celox_sv_syntax::CoverageItem::Option(option) = item else {
            return None;
        };
        (option.type_option && instances::normalize_identifier(&option.member.spelling) == "strobe")
            .then_some(option)
    }) else {
        return false;
    };
    let value = expression_binding::bind_value(option.value, native, tree, session, context, None);
    if let Ok(value) = value
        && let Expr::Literal(text) =
            fold_const_integral_expr_preserving_mask(tree, session, value, &context.const_env)
        && let Some(literal) = crate::typecheck::parse_integral_literal(&text)
    {
        // Assignment to a two-state bit takes only the low bit (6.11.2).
        return literal.value.bit(0) && !literal.mask.bit(0);
    }
    // A real rounds to the nearest integer before assignment to bit (6.12.1).
    constant_binding::bind(option.value, tree, session, context)
        .ok()
        .flatten()
        .and_then(|v| crate::typecheck::eval_const_real_expr(&v, &*context.const_env))
        .is_some_and(|v| v.round().rem_euclid(2.0) == 1.0)
}

/// Declares scope-level covergroup `id` of the scope being analyzed, in
/// elaborated generate scope `generate_scope` when it is in one: its model,
/// which the uses of the type in the scope and in the scopes that import it
/// find by its name.
pub(in crate::ast) fn declare(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: CovergroupId,
    generate_scope: Option<&str>,
    context: &PackedDimensions,
) -> Converted<Arc<Covergroup>> {
    let names = scope_names(tree, session, id, generate_scope);
    let model = Arc::new(build(tree, session, id, names, None, context)?);
    session
        .covergroups
        .insert(model.name.clone(), model.clone());
    Ok(model)
}
