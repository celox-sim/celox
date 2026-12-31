//! DPI-C imports and exports (IEEE 1800-2023 clause 35).
//!
//! The analyzer binds function imports to the C ABI and validates exports.
//! On the native source path, the CLI also generates SV adapters for context
//! calls and tasks before analysis. Such adapters call the C runtime through
//! ordinary imports.
//!
//! The functions of UVM's C library (UVM `src/dpi`) are provided by Celox
//! instead: an import with one of their C names and UVM's prototype binds to
//! a [`DpiBuiltin`], so UVM runs without `UVM_NO_DPI` or a C library.

use super::*;
pub(super) mod callbacks;
use crate::ir::{
    DpiArgument, DpiBuiltin, DpiDirection, DpiField, DpiImport, DpiRecordArray, DpiStructure,
    DpiType,
};

/// Tags on the leading attributes of a generated adapter's port.
pub(super) fn marked(
    port: &celox_sv_syntax::SubroutinePort,
    syntax: &celox_sv_syntax::Declarations,
    attribute: &str,
) -> bool {
    marked_range(port.tokens, syntax, attribute)
}

fn marked_range(
    range: celox_sv_syntax::TokenRange,
    syntax: &celox_sv_syntax::Declarations,
    attribute: &str,
) -> bool {
    if !syntax
        .token_slice()
        .get(range.start)
        .is_some_and(|t| t.text == "(*")
    {
        return false;
    }
    let mut tokens = syntax
        .token_slice()
        .range(range.range())
        .filter(|token| !token.is_trivia())
        .map(|token| token.text);
    while tokens.next() == Some("(*") {
        let name = tokens.next();
        if tokens.next() != Some("*)") {
            break;
        }
        if name == Some(attribute) {
            return true;
        }
    }
    false
}

/// The generated typedef shares the formal type with the adapters, but
/// only the original formal declares its members (6.19, 13.5.3). Recover
/// the original enum from its unique typedef type(enum ...) declaration.
pub(super) fn formal_enum(
    syntax: &celox_sv_syntax::Declarations,
    range: celox_sv_syntax::TokenRange,
    ty: celox_sv_syntax::TypeId,
) -> Option<celox_sv_syntax::TypeId> {
    use celox_sv_syntax::{DataTypeKind, ExprKind, TypeAliasTarget};
    if !marked_range(range, syntax, "celox_dpi_formal_enum") {
        return None;
    }
    let DataTypeKind::Named(path) = &syntax.data_type(ty).kind else {
        return None;
    };
    let [segment] = path.as_slice() else {
        return None;
    };
    let alias = syntax
        .type_aliases
        .iter()
        .find(|a| a.name.value() == segment.name.value())?;
    let TypeAliasTarget::DataType(alias) = alias.target else {
        return None;
    };
    let DataTypeKind::TypeOf(expr) = syntax.data_type(alias).kind else {
        return None;
    };
    let ExprKind::Type(id) = syntax.expression(expr).kind else {
        return None;
    };
    Some(id)
}

/// A module owns the adapter object for exports in its generate blocks and
/// interface instances. Only elaboration knows which of those scopes exist
/// in this specialization. Connect the adapter to their lexical helpers now,
/// before the reachability pass can discard otherwise uncalled exports.
pub(super) fn connect_receivers(
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
    declaration: &celox_sv_syntax::Subroutine,
    sub: &mut Subroutine,
) {
    // The generator prepends underscores when user names occupy the
    // default prefix. The receiver and its targets use the same prefix.
    let Some((prefix, helper)) = sub.name.split_once("celox$each$") else {
        return;
    };
    if !prefix.bytes().all(|b| b == b'_') {
        return;
    }
    let (Some([port]), [param]) = (declaration.ports.as_deref(), sub.params.as_slice()) else {
        return;
    };
    let syntax = tree.declarations();
    let id = if !sub.is_task && param.r#type.kind() == crate::ir::TypeKind::Object {
        helper.strip_prefix("attach")
    } else if matches!(&syntax.data_type(port.data_type).kind,
        celox_sv_syntax::DataTypeKind::Builtin(ty) if ty == "longint")
    {
        helper.strip_prefix("invoke")
    } else {
        None
    };
    if !id.is_some_and(|id| id.parse::<usize>().is_ok())
        || !sub.automatic
        || sub.return_type.is_some()
        || !declaration.items.is_empty()
        || port.direction != Some(celox_sv_syntax::Direction::Input)
        || !port.dimensions.is_empty()
        || port.default.is_some()
        || !marked(port, syntax, "celox_dpi_instances")
    {
        return;
    }
    let helper = format!("{prefix}celox${helper}");
    let mut targets = dims.generated_subroutines.names(&helper).to_vec();
    for (path, bound) in &tree.imported.interface_members {
        if path
            .rsplit_once('.')
            .is_some_and(|(_, member)| member == helper)
            && tree.imported.instance_items.contains(bound)
        {
            targets.push(bound.clone());
        }
    }
    targets.sort_unstable();
    targets.dedup();
    sub.body.extend(targets.into_iter().map(|name| Stmt::Call {
        name,
        args: vec![Some(Expr::Ident(param.name.clone()))],
        arg_order: Vec::new(),
    }));
}

/// The SystemVerilog type of an argument or result of C type `r#type`.
pub(super) fn argument_type(session: &mut Session, r#type: DpiType) -> Option<Type> {
    match r#type {
        DpiType::Bit => type_binding::builtin_type("bit", None),
        DpiType::Logic => type_binding::builtin_type("logic", None),
        DpiType::Real => type_binding::builtin_type("real", None),
        DpiType::Shortreal => type_binding::builtin_type("shortreal", None),
        DpiType::String => type_binding::builtin_type("string", None),
        DpiType::Chandle => {
            session.types.declare_chandle();
            type_binding::builtin_type("chandle", None)
        }
        DpiType::BitVector { width, signed } | DpiType::LogicVector { width, signed } => {
            Some(Type::resolved(
                if r#type.is_4state() {
                    TypeKind::Logic
                } else {
                    TypeKind::Bit
                },
                signed,
                None,
                &[(width as i128 - 1, 0)],
                &[],
            ))
        }
        DpiType::Integer { width, signed } => type_binding::builtin_type(
            match width {
                8 => "byte",
                16 => "shortint",
                32 => "int",
                _ => "longint",
            },
            Some(signed),
        ),
    }
}

/// The type used by SV assignment and copy-out checks. Keep enum and
/// aggregate identity even when the C representation is a flat vector.
pub(super) fn formal_type(session: &mut Session, argument: &DpiArgument) -> Option<Type> {
    let mut ty = argument
        .element
        .as_deref()
        .cloned()
        .or_else(|| argument_type(session, argument.r#type()))?;
    if argument.is_array() && !argument.is_open() {
        for &(left, right) in argument.dimensions().iter().flatten() {
            ty.unpacked_ranges_mut().push(UnpackedRange::new(
                types::bound_literal(i128::from(left)),
                types::bound_literal(i128::from(right)),
            ));
        }
    }
    Some(ty)
}

/// The lowered property load knows its byte offset and handle kind. Keep
/// the declared sequence layout for DPI, including any fixed bounds.
pub(super) fn properties<'a>(
    imports: &[DpiImport],
    hierarchical: &[HierarchicalSubroutine],
    classes: impl Iterator<Item = &'a classes::Class>,
) -> crate::ir::DpiProperties {
    // A wrapper called across an instance boundary can take a
    // property of this module, even if the import lives in the callee.
    if !imports
        .iter()
        .any(|import| import.arguments().iter().any(DpiArgument::is_array))
        && !hierarchical
            .iter()
            .flat_map(|subroutine| &subroutine.formals)
            .any(|formal| formal.dpi.sized || formal.dpi.open.is_some())
    {
        return Default::default();
    }
    let mut layouts = HashMap::<_, Type>::default();
    let mut ambiguous = HashSet::default();
    for property in classes.flat_map(|class| &class.properties) {
        // An associative array cannot be passed as a sequence, but
        // indexing one can expose a fixed row with declared bounds.
        if let Some(storage) = property
            .array_storage()
            .or_else(|| property.r#type.container())
        {
            let ty = layouts
                .entry(property.field)
                .or_insert_with(|| containers::of((**storage).clone()));
            // A property key is a change counter hash, not a type id.
            // Never select a layout by class iteration order on collision.
            if ty.container() != Some(storage) {
                ambiguous.insert(property.field);
            }
        } else if !property.r#type.unpacked_ranges().is_empty() {
            // Array members of a class record can occupy a single flat
            // field. Its width alone cannot recover the declared bounds.
            let ty = layouts
                .entry(property.field)
                .or_insert_with(|| property.r#type.clone());
            if ty != &property.r#type {
                ambiguous.insert(property.field);
            }
        }
    }
    for field in ambiguous {
        layouts.remove(&field);
    }
    Arc::new(layouts)
}

/// The open dimensions are not part of the formal's element type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OpenArray {
    pub(super) rank: usize,
    pub(super) open_packed: bool,
    output_only: bool,
}

impl OpenArray {
    pub(super) fn new(argument: &DpiArgument) -> Option<Self> {
        argument.is_open().then_some(Self {
            rank: argument.dimensions().len(),
            open_packed: argument.open_packed(),
            output_only: !argument.is_input(),
        })
    }

    /// The native-source bridge forwards an open array to its get/set
    /// imports. An ordinary SV [] argument would be a dynamic array whose
    /// left bound is zero, losing the actual's dimensions (35.5.6.1).
    pub(super) fn forwarded(
        port: &celox_sv_syntax::SubroutinePort,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        context: &PackedDimensions,
    ) -> Converted<Option<(Self, Type)>> {
        use celox_sv_syntax::{DimensionKind, Direction};
        if matches!(port.direction, None | Some(Direction::Ref))
            || !marked(port, tree.declarations(), "celox_dpi_open_array")
        {
            return Ok(None);
        }
        let ty = native_dpi_type(port.data_type, tree, session, context, "argument")?;
        if !ty.open_packed
            && !ty.dimensions.iter().any(Option::is_none)
            && !port
                .dimensions
                .iter()
                .any(|dim| matches!(dim.kind, DimensionKind::Unsized))
        {
            return Ok(None);
        }
        // The declaration can hide fixed inner dimensions in a typedef.
        // Count them in the reference rank, leaving only the scalar or
        // record element for the helper imports to type-check.
        let open = Self {
            rank: port.dimensions.len() + ty.dimensions.len(),
            open_packed: ty.open_packed,
            output_only: port.direction == Some(Direction::Output),
        };
        let element = ty
            .element
            .map(|ty| *ty)
            .or_else(|| argument_type(session, ty.abi))
            .ok_or_else(|| unsupported("DPI-C forwarded array element type"))?;
        Ok(Some((open, element)))
    }

    /// Only the open ranges vary (IEEE 1800-2023 35.5.6.1, 7.7). Lowering
    /// checks the extents of the remaining fixed dimensions.
    pub(super) fn check(
        self,
        formal: &VariableDimensions,
        id: celox_sv_syntax::ExprId,
        native: &celox_sv_syntax::Declarations,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dims: &PackedDimensions,
    ) -> Converted<()> {
        use semantic_types::{ArrayKind, TyData};
        let mismatch = || {
            let name = native.token_text(native.expression(id).tokens);
            unsupported(format!(
                "DPI-C open array shape mismatch for `{}`",
                name.trim()
            ))
        };
        let mut ty =
            expression_types::type_of(tree, session, id, native, dims).map_err(|_| mismatch())?;
        // A generated wrapper's formal already has its element type. The
        // caller supplies its dimensions and the underlying storage.
        let rank = if let Some(name) = expression_binding::native_name(tree, id, native)
            && let Some(actual) = dims.get(&name).and_then(|shape| shape.dpi.open)
        {
            if actual.rank != self.rank || actual.open_packed != self.open_packed {
                return Err(mismatch());
            }
            0
        } else {
            self.rank
        };
        for _ in 0..rank {
            let TyData::Array { kind, element } = session.types.data(ty) else {
                return Err(mismatch());
            };
            match kind {
                ArrayKind::Fixed(_) => {}
                ArrayKind::Associative { .. } => return Err(mismatch()),
                ArrayKind::Dynamic | ArrayKind::Queue { .. } => {
                    if self.output_only {
                        return Err(unsupported(
                            "dynamic array or queue passed to an output DPI-C open array",
                        ));
                    }
                    // The leaf type is checked after all dimensions are
                    // bound. Each inner dimension has its own storage.
                    let simple = matches!(
                        session.types.data(*element),
                        TyData::Packed(_)
                            | TyData::String
                            | TyData::Chandle
                            | TyData::Real
                            | TyData::Shortreal
                            | TyData::Array { .. }
                    );
                    if !(simple || session.types.is_unpacked_struct(*element)) {
                        return Err(mismatch());
                    }
                }
            }
            ty = *element;
        }
        let matched = if self.open_packed {
            matches!(session.types.data(ty), TyData::Packed(_))
        } else {
            formal
                .type_id(&mut session.types, &tree.functions, &dims.const_env)
                .is_some_and(|element| session.types.equivalent(element, ty))
        };
        matched.then_some(()).ok_or_else(mismatch)
    }
}

/// A linkage name, whether explicit or the SV subroutine's own name, must
/// be a C identifier (35.5.4).
fn linkage(declaration: &celox_sv_syntax::DpiDeclaration) -> Result<String, AnalyzerError> {
    let name = declaration
        .c_name
        .as_ref()
        .unwrap_or(&declaration.name)
        .value();
    if name.is_empty()
        || !name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || i != 0 && b.is_ascii_digit())
    {
        return Err(unsupported(format!("invalid DPI-C linkage name `{name}`")));
    }
    Ok(name.to_owned())
}

/// Install an import's prototype for argument binding, including calls
/// through an interface that executes in a nested instance.
pub(super) fn bind_signatures(
    imports: &[DpiImport],
    session: &mut Session,
    params: &mut HashMap<String, Vec<String>>,
    shapes: &mut HashMap<String, Arc<Vec<VariableDimensions>>>,
    directions: &mut lifetimes::Directions,
) {
    for import in imports {
        // Shapes check the actuals as assignments to the formals.
        shapes.insert(
            import.name().to_string(),
            Arc::new(
                import
                    .arguments()
                    .iter()
                    .filter_map(|argument| {
                        let ty = formal_type(session, argument)?;
                        let mut shape = procedural::dimensions_from_type(&ty);
                        shape.dpi.open = OpenArray::new(argument);
                        shape.dpi.sized = argument.is_array() && !argument.is_open();
                        shape.dpi.scalar_output = argument.is_output() && !argument.is_array();
                        Some(shape)
                    })
                    .collect(),
            ),
        );
        params.insert(
            import.name().to_string(),
            import
                .arguments()
                .iter()
                .map(|arg| arg.name().to_string())
                .collect(),
        );
        let formal_directions = import
            .arguments()
            .iter()
            .map(|argument| dpi_direction(argument.direction()))
            .collect::<Vec<_>>();
        // A wrapper forwards open arrays. Keep the hidden callee's
        // directions visible to the const-ref write check.
        if let Some(hidden) = procedural::dpi_reports::wrapper_target(import, session) {
            directions.insert(hidden, formal_directions.clone());
        }
        directions.insert(import.name().to_string(), formal_directions);
    }
}

/// Every DPI-C import of the already elaborated native body items. Scope
/// selection is shared with the other collectors, not rediscovered from a CST.
pub(super) fn imports(
    items: &[generate::Item],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Result<Vec<DpiImport>, AnalyzerError> {
    let syntax = tree.declarations();
    let mut imports = Vec::new();
    let mut names = HashSet::default();
    let mut exports = HashMap::<(String, String), String>::default();
    for item in items {
        let tree = &item.scoped(tree);
        if let celox_sv_syntax::BodyItemKind::Dpi(id) = syntax.body_item(item.id).kind {
            let declaration = syntax.dpi_declaration(id);
            if declaration.import {
                // Keep the task declaration visible to explicit and qualified
                // package imports. Its function adapter is generated only after
                // declaration-only analysis has supplied the callback types.
                if session.declarations_only && declaration.kind == celox_sv_syntax::DpiKind::Task {
                    continue;
                }
                // A type reference such as type(READY) needs the declarations
                // of constants and variables as well as their values (6.23).
                // Generate items also bind their local types here.
                let context = item.dimensions(dimensions);
                let import = import(id, tree, session, &context)?;
                if !names.insert((item.scope_name(), import.name().to_owned())) {
                    return Err(unsupported(format!(
                        "duplicate DPI-C import `{}` in the same scope",
                        import.name()
                    )));
                }
                // The generated path qualifies the SV name only (35.5.4).
                imports.push(if item.scope_name().is_empty() {
                    import
                } else {
                    import.renamed(item.name(import.name()))
                });
            } else {
                export(
                    declaration,
                    item,
                    items,
                    tree,
                    session,
                    dimensions,
                    &mut exports,
                )?;
            }
        }
    }
    Ok(imports)
}

/// Check the export declaration of `item` against the subroutine it names in
/// the same elaborated scope (IEEE 1800-2023 35.7). `exports` maps the scopes
/// and C names exported so far to their subroutines.
fn export(
    declaration: &celox_sv_syntax::DpiDeclaration,
    item: &generate::Item,
    items: &[generate::Item],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    exports: &mut HashMap<(String, String), String>,
) -> Result<(), AnalyzerError> {
    let syntax = tree.declarations();
    use celox_sv_syntax::{BodyItemKind, Direction, DpiKind, SubroutineKind};
    let c_name = linkage(declaration)?;
    let name = instances::normalize_identifier(&declaration.name.spelling);
    let invalid = |detail: String| AnalyzerError::InvalidDpiExport {
        name: name.clone(),
        detail,
    };
    let scope = item.scope_name();
    let subroutine = items
        .iter()
        .filter(|candidate| candidate.scope_name() == scope)
        .find_map(|candidate| match syntax.body_item(candidate.id).kind {
            BodyItemKind::Subroutine(id) => {
                let subroutine = syntax.subroutine(id);
                (subroutine.scope.is_empty()
                    && !subroutine.prototype
                    && instances::normalize_identifier(&subroutine.name.spelling) == name)
                    .then_some(subroutine)
            }
            _ => None,
        })
        .ok_or_else(|| {
            invalid("an export names a subroutine defined in its own scope".to_owned())
        })?;
    let task = subroutine.kind == SubroutineKind::Task;
    if task != (declaration.kind == DpiKind::Task) {
        return Err(invalid(format!(
            "`{name}` is a {}",
            if task { "task" } else { "function" }
        )));
    }
    // Exports have the type restrictions of imports, and no open arrays
    // (35.7, 35.5.6). Bind types in the subroutine's scope.
    let context = item.dimensions(dimensions);
    let ports = subroutine.ports.iter().flatten().chain(
        subroutine
            .port_declarations
            .iter()
            .flat_map(|group| &group.ports),
    );
    for port in ports {
        if port.direction == Some(Direction::Ref) {
            return Err(invalid("a `ref` formal cannot be exported".to_owned()));
        }
        let ty = port.data_type;
        if port
            .dimensions
            .iter()
            .chain(&syntax.data_type(ty).packed_dimensions)
            .any(|dim| {
                !matches!(
                    dim.kind,
                    celox_sv_syntax::DimensionKind::Index(_)
                        | celox_sv_syntax::DimensionKind::Range { .. }
                )
            })
        {
            return Err(invalid(
                "an exported array must have fixed dimensions".to_owned(),
            ));
        }
        if let Some(ty) = type_binding::bind(ty, tree, session, &context)? {
            if ty.class_in(&session.types).is_some() {
                return Err(invalid(
                    "a class handle formal cannot be exported".to_owned(),
                ));
            }
            if ty.container().is_some() {
                return Err(invalid(
                    "an exported array must have fixed dimensions".to_owned(),
                ));
            }
            if ty.is_unpacked_union() || basic_type(&ty, 1).is_none() {
                return Err(invalid("invalid DPI-C formal type".to_owned()));
            }
        }
    }
    if let Some(id) = subroutine.return_type
        && let Some(ty) = type_binding::bind(id, tree, session, &context)?
    {
        if ty.class_in(&session.types).is_some() {
            return Err(invalid(
                "a class handle result cannot be exported".to_owned(),
            ));
        }
        if ty.container().is_some()
            || !ty.unpacked_ranges.is_empty()
            || ty.unpacked_struct().is_some()
            || ty.is_unpacked_union()
            || basic_type(&ty, 1).is_none_or(|abi| abi.is_vector())
        {
            return Err(invalid("invalid DPI-C result type".to_owned()));
        }
    }
    if exports
        .iter()
        .any(|((exported_scope, _), exported)| exported_scope == scope && *exported == name)
    {
        return Err(invalid("a subroutine is exported once".to_owned()));
    }
    if let Some(exported) = exports.insert((scope.to_owned(), c_name.clone()), name.clone()) {
        return Err(invalid(format!(
            "`{exported}` is already exported as `{c_name}`"
        )));
    }
    Ok(())
}

/// A type in the prototype of a UVM DPI-C function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    String,
    Chandle,
    Bit,
    Int,
    /// `uvm_hdl_data_t`, a `logic` vector.
    HdlData,
}

/// The UVM DPI-C functions Celox provides: C name, function, result (`None`
/// for `void`), and arguments with whether they are written.
const BUILTINS: &[(&str, DpiBuiltin, Option<Kind>, &[(Kind, bool)])] = {
    use DpiBuiltin::*;
    use Kind::{Bit, Chandle, HdlData, Int, String};
    &[
        (
            "uvm_re_comp",
            ReComp,
            Some(Chandle),
            &[(String, false), (Bit, false)],
        ),
        (
            "uvm_re_exec",
            ReExec,
            Some(Int),
            &[(Chandle, false), (String, false)],
        ),
        ("uvm_re_free", ReFree, None, &[(Chandle, false)]),
        (
            "uvm_re_compexec",
            ReCompExec,
            Some(Chandle),
            &[(String, false), (String, false), (Bit, false), (Int, true)],
        ),
        (
            "uvm_re_compexecfree",
            ReCompExecFree,
            Some(Bit),
            &[(String, false), (String, false), (Bit, false), (Int, true)],
        ),
        ("uvm_re_buffer", ReBuffer, Some(String), &[]),
        (
            "uvm_re_deglobbed",
            ReDeglobbed,
            Some(String),
            &[(String, false), (Bit, false)],
        ),
        (
            "uvm_dpi_get_next_arg_c",
            NextArg,
            Some(String),
            &[(Int, false)],
        ),
        ("uvm_dpi_get_tool_name_c", ToolName, Some(String), &[]),
        // UVM 1.2's regular expressions (`src/dpi/uvm_regex.cc`).
        (
            "uvm_re_match",
            ReMatch,
            Some(Int),
            &[(String, false), (String, false)],
        ),
        ("uvm_glob_to_re", GlobToRe, Some(String), &[(String, false)]),
        ("uvm_dump_re_cache", DumpReCache, None, &[]),
        // UVM 1.2's command-line regular expressions
        // (`src/dpi/uvm_svcmd_dpi.c`).
        (
            "uvm_dpi_regcomp",
            RegComp,
            Some(Chandle),
            &[(String, false)],
        ),
        (
            "uvm_dpi_regexec",
            ReExec,
            Some(Int),
            &[(Chandle, false), (String, false)],
        ),
        ("uvm_dpi_regfree", ReFree, None, &[(Chandle, false)]),
        ("uvm_dpi_get_tool_version_c", ToolVersion, Some(String), &[]),
        ("uvm_hdl_check_path", HdlRead, Some(Int), &[(String, false)]),
        (
            "uvm_hdl_deposit",
            Unavailable,
            Some(Int),
            &[(String, false), (HdlData, false)],
        ),
        (
            "uvm_hdl_force",
            Unavailable,
            Some(Int),
            &[(String, false), (HdlData, false)],
        ),
        (
            "uvm_hdl_read",
            HdlRead,
            Some(Int),
            &[(String, false), (HdlData, true)],
        ),
        (
            "uvm_hdl_release",
            Unavailable,
            Some(Int),
            &[(String, false)],
        ),
        (
            "uvm_hdl_release_and_read",
            Unavailable,
            Some(Int),
            &[(String, false), (HdlData, true)],
        ),
        (
            "uvm_hdl_signal_size",
            HdlRead,
            Some(Int),
            &[(String, false)],
        ),
        (
            "uvm_polling_create",
            Unavailable,
            Some(Chandle),
            &[(String, false), (Int, false)],
        ),
        (
            "uvm_polling_get_callback_enable",
            Unavailable,
            Some(Int),
            &[(Chandle, false)],
        ),
        (
            "uvm_polling_setup_notifier",
            Unavailable,
            Some(Int),
            &[(String, false)],
        ),
        ("uvm_polling_process_changelist", Unavailable, None, &[]),
        (
            "uvm_polling_set_enable_callback",
            Unavailable,
            None,
            &[(Chandle, false), (Int, false)],
        ),
        ("uvm_polling_free_mem_structures", Unavailable, None, &[]),
    ]
};

/// The kind of a prototype type, as UVM writes it.
fn kind(id: celox_sv_syntax::TypeId, syntax: &celox_sv_syntax::Declarations) -> Option<Kind> {
    use celox_sv_syntax::DataTypeKind;
    let data = syntax.data_type(id);
    match &data.kind {
        DataTypeKind::Builtin(name) if data.packed_dimensions.is_empty() => match name.as_str() {
            "string" => Some(Kind::String),
            "chandle" => Some(Kind::Chandle),
            "bit" if data.signed.is_none() => Some(Kind::Bit),
            "int" if data.signed.is_none() => Some(Kind::Int),
            _ => None,
        },
        DataTypeKind::Builtin(name) if name == "logic" => Some(Kind::HdlData),
        DataTypeKind::Named(path)
            if path
                .last()
                .is_some_and(|part| part.name.spelling == "uvm_hdl_data_t") =>
        {
            Some(Kind::HdlData)
        }
        _ => None,
    }
}

/// Match UVM's prototypes after normal import binding so builtin and native
/// declarations retain the same type information for linkage checks.
fn builtin(
    declaration: &celox_sv_syntax::DpiDeclaration,
    syntax: &celox_sv_syntax::Declarations,
    import: &DpiImport,
) -> Option<DpiBuiltin> {
    let &(_, builtin, result, arguments) = BUILTINS
        .iter()
        .find(|(name, ..)| *name == import.c_name())?;
    let declared_result = match import.return_type() {
        Some(_) => Some(kind(declaration.return_type?, syntax)?),
        None => None,
    };
    if declared_result != result || import.arguments().len() != arguments.len() {
        return None;
    }
    for ((port, argument), &(expected, output)) in declaration
        .ports
        .iter()
        .zip(import.arguments())
        .zip(arguments)
    {
        if argument.is_output() != output
            || argument.is_array()
            || (expected == Kind::HdlData
                && (!matches!(argument.r#type(), DpiType::LogicVector { .. })
                    || argument.structure().is_some()))
            || argument.has_default
            || port.name.is_none()
            || kind(port.data_type, syntax) != Some(expected)
        {
            return None;
        }
    }
    Some(builtin)
}

/// The import that declaration `id` of `tree` makes, with the packed
/// dimensions of its argument types evaluated in `context`.
pub(super) fn import(
    id: celox_sv_syntax::DpiId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Result<DpiImport, AnalyzerError> {
    let syntax = tree.declarations();
    let declaration = syntax.dpi_declaration(id);
    use celox_sv_syntax::{DataTypeKind, Direction, DpiKind, DpiProperty};
    if !declaration.import {
        return Err(unsupported("DPI-C export"));
    }
    if declaration.kind == DpiKind::Task {
        return Err(unsupported("DPI-C task import"));
    }
    let c_name = linkage(declaration)?;
    let name = instances::normalize_identifier(&declaration.name.spelling);
    let pure = declaration.property == Some(DpiProperty::Pure);
    let result = declaration
        .return_type
        .ok_or_else(|| unsupported("DPI-C import without a result type"))?;
    let return_type = if matches!(&syntax.data_type(result).kind,DataTypeKind::Builtin(name) if name=="void")
    {
        if pure {
            return Err(unsupported("DPI-C pure import with void result"));
        }
        None
    } else {
        let r#type = native_dpi_type(result, tree, session, context, "result")?;
        // Results are small values (IEEE 1800-2023 35.5.5).
        if r#type.abi.is_vector() {
            return Err(unsupported("DPI-C packed array result"));
        }
        Some(r#type)
    };
    let mut direction = DpiDirection::Input;
    let mut arguments = Vec::new();
    let mut previous = NativeType::new(DpiType::Logic);
    let mut formal_names = HashSet::default();
    for port in &declaration.ports {
        if port.constant {
            return Err(unsupported("DPI-C const ref argument"));
        }
        match port.direction {
            Some(Direction::Input) => direction = DpiDirection::Input,
            Some(Direction::Output) => direction = DpiDirection::Output,
            Some(Direction::Inout) => direction = DpiDirection::Inout,
            // 35.5.4: an imported subroutine has no `ref` formals.
            Some(_) => return Err(unsupported("DPI-C ref argument")),
            None => {}
        }
        // A bare identifier is an unnamed type if that type is visible,
        // otherwise a name with the preceding formal's type (13.3, 35.5.4).
        let renamed = port
            .name
            .is_none()
            .then(|| classes::prototype_type_as_name(port.data_type, tree, session, context))
            .flatten();
        let data = syntax.data_type(port.data_type);
        let omitted = renamed.is_some()
            || matches!(data.kind, DataTypeKind::Implicit)
                && data.signed.is_none()
                && data.packed_dimensions.is_empty();
        let name = port
            .name
            .as_ref()
            .map(|name| instances::normalize_identifier(&name.spelling))
            .or(renamed)
            .unwrap_or_default();
        if !name.is_empty() && !formal_names.insert(name.clone()) {
            return Err(unsupported(format!("duplicate DPI-C formal `{name}`")));
        }
        let mut dimensions = dpi_dimensions(&port.dimensions, tree, session, context)?;
        if !omitted {
            previous = native_dpi_type(port.data_type, tree, session, context, "argument")?;
        } else if port.direction.is_some() {
            previous = NativeType::new(DpiType::Logic);
        }
        dimensions.extend_from_slice(&previous.dimensions);
        // A pure function has only input arguments (35.5.2).
        if pure && direction != DpiDirection::Input {
            return Err(unsupported(
                "DPI-C pure import with an output or inout argument",
            ));
        }
        let mut argument = DpiArgument::with_direction(name, previous.abi, direction)
            .with_dimensions(dimensions, previous.open_packed);
        if let Some(ty) = previous.element.as_deref() {
            argument.packed_bounds = packed_bounds(ty, tree, context)?;
            if !argument.is_output()
                && matches!(argument.dimensions(), [None])
                && let Some(record) = ty.unpacked_struct()
            {
                argument.sequence_record = unpacked_structs::container_record(
                    &tree.functions,
                    record,
                    &context.const_env,
                )?
                .map(Arc::new);
            }
        }
        argument.element = previous.element.clone();
        argument.structure = previous.structure.clone();
        argument.record_arrays = previous.record_arrays.clone();
        argument.has_default = port.default.is_some();
        arguments.push(argument);
    }
    let mut import = DpiImport::new(
        name,
        c_name,
        pure,
        return_type.as_ref().map(|ty| ty.abi),
        arguments,
    )
    .with_legacy_specifier(declaration.specifier == "\"DPI\"")
    .with_context(declaration.property == Some(DpiProperty::Context));
    import.declared_result = return_type.and_then(|ty| ty.element.map(Arc::from));
    Ok(match builtin(declaration, syntax, &import) {
        Some(builtin) => import.with_builtin(builtin),
        None => import,
    })
}

fn packed_bounds(
    ty: &Type,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
) -> Converted<Vec<(i128, i128)>> {
    let bound = |expr| {
        eval_ast_const_expr(&tree.functions, expr, &context.const_env)
            .ok_or_else(|| unsupported("DPI-C packed bound"))
    };
    ty.packed_ranges
        .iter()
        .map(|range| Ok((bound(range.left())?, bound(range.right())?)))
        .collect()
}

fn dpi_dimensions(
    dimensions: &[celox_sv_syntax::Dimension],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Result<Vec<Option<(i32, i32)>>, AnalyzerError> {
    use celox_sv_syntax::DimensionKind;
    let mut bound = |id| {
        constant_binding::expression(
            id,
            tree.declarations(),
            tree,
            session,
            &context.const_env,
            &context.type_aliases,
        )?
        .and_then(|expr| eval_ast_const_expr(&tree.functions, &expr, &context.const_env))
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| unsupported("DPI-C array bound"))
    };
    dimensions
        .iter()
        .map(|dim| match dim.kind {
            DimensionKind::Range { left, right } => Ok(Some((bound(left)?, bound(right)?))),
            DimensionKind::Index(id) => {
                let n = bound(id)?;
                if n <= 0 {
                    return Err(unsupported("nonpositive DPI-C array size"));
                }
                Ok(Some((0, n - 1)))
            }
            DimensionKind::Unsized => Ok(None),
            _ => Err(unsupported("DPI-C array dimension")),
        })
        .collect()
}

/// The type shared by consecutive formals whose type is implicit. Only
/// unpacked dimensions from the type itself (a typedef) are inherited.
struct NativeType {
    abi: DpiType,
    element: Option<Box<Type>>,
    structure: Option<Arc<DpiStructure>>,
    record_arrays: Vec<Vec<DpiRecordArray>>,
    dimensions: Vec<Option<(i32, i32)>>,
    open_packed: bool,
}

impl NativeType {
    fn new(abi: DpiType) -> Self {
        Self {
            abi,
            element: None,
            structure: None,
            record_arrays: Vec::new(),
            dimensions: Vec::new(),
            open_packed: false,
        }
    }
}

fn native_dpi_type(
    id: celox_sv_syntax::TypeId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
    role: &str,
) -> Result<NativeType, AnalyzerError> {
    use celox_sv_syntax::DataTypeKind;
    let syntax = tree.declarations();
    let data_type = syntax.data_type(id);
    let invalid = || {
        unsupported(format!(
            "DPI-C {role} of type `{}`",
            syntax.token_text(data_type.tokens).trim()
        ))
    };
    // The actual determines the width of an unsized packed formal.
    if role == "argument"
        && matches!(
            data_type.packed_dimensions.as_slice(),
            [celox_sv_syntax::Dimension {
                kind: celox_sv_syntax::DimensionKind::Unsized,
                ..
            }]
        )
    {
        let signed = data_type.signed.unwrap_or(false);
        let abi = match &data_type.kind {
            DataTypeKind::Builtin(name) if name == "bit" => {
                Ok(DpiType::BitVector { width: 1, signed })
            }
            DataTypeKind::Builtin(name) if matches!(name.as_str(), "logic" | "reg") => {
                Ok(DpiType::LogicVector { width: 1, signed })
            }
            DataTypeKind::Implicit => Ok(DpiType::LogicVector { width: 1, signed }),
            DataTypeKind::Named(_) => {
                let element =
                    type_binding::binding::dpi_packed_element(id, tree, session, context)?
                        .ok_or_else(invalid)?;
                // An alias cannot hide another packed dimension (35.5.6.1).
                if element.container().is_some()
                    || !element.unpacked_ranges.is_empty()
                    || !element.members.is_empty()
                    || element.unpacked_struct().is_some()
                    || element.is_unpacked_union()
                {
                    return Err(invalid());
                }
                match basic_type(&element, 1) {
                    Some(DpiType::Bit) => Ok(DpiType::BitVector { width: 1, signed }),
                    Some(DpiType::Logic) => Ok(DpiType::LogicVector { width: 1, signed }),
                    _ => Err(invalid()),
                }
            }
            _ => Err(invalid()),
        }?;
        return Ok(NativeType {
            open_packed: true,
            ..NativeType::new(abi)
        });
    }
    // Classify the bound type, including typedefs and enum base types.
    // A byte is passed as a C char while a bit[7:0] is passed through a
    // pointer. Keep the original integer keyword to tell these apart (H.7.4).
    let mut ty = type_binding::bind(id, tree, session, context)?.ok_or_else(invalid)?;
    let mut dimensions = Vec::new();
    // The unsized dimension in a typedef is an open dimension of an
    // imported formal (35.5.6.1). The bound type stores fixed dimensions
    // next to dynamic ones as nested containers, in declaration order.
    while let Some(container) = ty.container() {
        if role == "result"
            || !matches!(
                container.layout.kind,
                system_functions::ContainerKind::Dynamic
            )
        {
            return Err(invalid());
        }
        let range = match container.fixed {
            Some((left, right)) => Some((
                i32::try_from(left).map_err(|_| invalid())?,
                i32::try_from(right).map_err(|_| invalid())?,
            )),
            None => None,
        };
        dimensions.push(range);
        ty = container.element.clone();
    }
    if role == "result" && !ty.unpacked_ranges.is_empty()
        || ty.is_unpacked_union()
        || virtual_interfaces::holds_virtual_interface(
            &procedural::dimensions_from_type(&ty),
            tree,
            session,
            context,
        )
    {
        return Err(invalid());
    }
    if !ty.unpacked_ranges.is_empty() {
        let bound = |expr: &ConstExpr| {
            eval_ast_const_expr(&tree.functions, expr, &context.const_env)
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(invalid)
        };
        for range in ty.unpacked_ranges_mut().drain(..) {
            dimensions.push(Some((bound(range.left())?, bound(range.right())?)));
        }
    }
    let mut record_arrays = Vec::new();
    let (abi, structure) = if let Some(record) = ty.unpacked_struct() {
        if role == "result" {
            return Err(invalid());
        }
        let (layout, members) = structure_layout(record, tree, context).ok_or_else(invalid)?;
        let fields: Vec<_> = if members.iter().any(|member| !member.arrays.is_empty()) {
            let (fields, arrays) = members.into_iter().map(|m| (m.field, m.arrays)).unzip();
            record_arrays = arrays;
            fields
        } else {
            members.into_iter().map(|m| m.field).collect()
        };
        let width = record.width();
        // The SV value remains a concatenation of ordinary leaf variables.
        let flat = if fields.iter().any(|f| f.ty.is_4state()) {
            DpiType::LogicVector {
                width,
                signed: false,
            }
        } else {
            DpiType::BitVector {
                width,
                signed: false,
            }
        };
        (
            flat,
            Some(Arc::new(DpiStructure {
                bytes: layout.size(),
                fields,
            })),
        )
    } else {
        let width = expr_type_from_type(&tree.functions, &ty, &context.const_env)
            .ok_or_else(invalid)?
            .width;
        (basic_type(&ty, width).ok_or_else(invalid)?, None)
    };
    Ok(NativeType {
        abi,
        element: Some(Box::new(procedural::scoped_type(ty, &context.const_env))),
        structure,
        record_arrays,
        dimensions,
        open_packed: false,
    })
}

fn basic_type(ty: &Type, width: usize) -> Option<DpiType> {
    let signed = ty.is_signed();
    match ty.kind() {
        TypeKind::Chandle => Some(DpiType::Chandle),
        TypeKind::String => Some(DpiType::String),
        TypeKind::Real => Some(DpiType::Real),
        TypeKind::Shortreal => Some(DpiType::Shortreal),
        TypeKind::Bit if ty.packed_ranges.is_empty() => Some(DpiType::Bit),
        TypeKind::Bit
            if ty.packed_ranges.len() == 1
                && matches!(
                    ty.keyword.get(),
                    Some("byte" | "shortint" | "int" | "longint")
                ) =>
        {
            Some(DpiType::Integer { width, signed })
        }
        TypeKind::Bit => Some(DpiType::BitVector { width, signed }),
        TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit => {
            if ty.packed_ranges.is_empty() {
                Some(DpiType::Logic)
            } else {
                Some(DpiType::LogicVector { width, signed })
            }
        }
        TypeKind::Object | TypeKind::Process | TypeKind::Event => None,
    }
}

struct StructureMember {
    field: DpiField,
    arrays: Vec<DpiRecordArray>,
}

/// Compute the C offsets once per declaration. Nested structures use their
/// own alignment and tail padding. In Celox's flat SV value the first member
/// occupies the most significant bits (see unpacked_structs::UnpackedStruct).
fn structure_layout(
    record: &unpacked_structs::UnpackedStruct,
    tree: &AnalysisContext<'_>,
    context: &PackedDimensions,
) -> Option<(std::alloc::Layout, Vec<StructureMember>)> {
    use std::alloc::Layout;
    let mut layout = Layout::new::<()>();
    let mut fields = Vec::new();
    let mut bit_offset = record.width();
    for member in record.members() {
        bit_offset -= member.width;
        let ty = &member.r#type;
        if ty.container().is_some() || ty.is_unpacked_union() {
            return None;
        }
        let mut bounds = Vec::new();
        let mut count = 1usize;
        let bound = |expr| {
            i32::try_from(eval_ast_const_expr(
                &tree.functions,
                expr,
                &context.const_env,
            )?)
            .ok()
        };
        for range in ty.unpacked_ranges() {
            let (l, r) = (bound(range.left())?, bound(range.right())?);
            bounds.push((l, r));
            count = count.checked_mul(l.abs_diff(r) as usize + 1)?;
        }
        let start = fields.len();
        let field = if let Some(nested) = ty.unpacked_struct() {
            let (inner, mut children) = structure_layout(nested, tree, context)?;
            if !bounds.is_empty() {
                // The array occupies one SV leaf. Save its internal strides
                // without allocating a descriptor per record at binding.
                for child in &mut children {
                    child.arrays.push(DpiRecordArray {
                        rank: bounds.len(),
                        member_bit: std::mem::take(&mut child.field.bit_offset),
                        bits: nested.width(),
                        bytes: inner.size(),
                    });
                    child.field.bounds.splice(..0, bounds.iter().copied());
                }
            }
            fields.extend(children);
            Layout::from_size_align(inner.size().checked_mul(count)?, inner.align()).ok()?
        } else {
            let ty = basic_type(ty, member.width / count)?;
            let align = if ty.is_vector() { 4 } else { ty.c_bytes() };
            let field = Layout::from_size_align(ty.c_bytes().checked_mul(count)?, align).ok()?;
            fields.push(StructureMember {
                field: DpiField {
                    bit_offset: 0,
                    byte_offset: 0,
                    ty,
                    bounds,
                },
                arrays: Vec::new(),
            });
            field
        };
        let (next, byte_offset) = layout.extend(field).ok()?;
        for leaf in &mut fields[start..] {
            leaf.field.bit_offset += bit_offset;
            leaf.field.byte_offset += byte_offset;
        }
        layout = next;
    }
    Some((layout.pad_to_align(), fields))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_dpi_argument_types_belong_to_each_generate_iteration() {
        // IEEE 1800-2023 27.4 and 6.22.1 c. A shared packed representation
        // does not make two anonymous declarations the same SV type.
        let code = r#"module Top;
            typedef struct packed {logic [7:0] a;} shared_t;
            for (genvar i=0; i<2; ++i) begin : g
                import "DPI-C" function int f(input struct packed {logic [7:0] a;} x,
                                               input shared_t y);
            end
        endmodule"#;
        let source = crate::analyze_source(code, Path::new("generated_dpi.sv")).unwrap();
        let [first, second] = source.modules()[0].dpi_imports() else {
            panic!("expected both generated imports");
        };
        let mut session = Session::default();
        let mut element = |argument: &DpiArgument| {
            let ty = formal_type(&mut session, argument).unwrap();
            semantic_types::of_type(
                &mut session.types,
                &Default::default(),
                &ty,
                &ConstEnv::default(),
            )
            .unwrap()
        };
        let x = [first, second].map(|f| element(&f.arguments()[0]));
        let y = [first, second].map(|f| element(&f.arguments()[1]));
        assert!(!session.types.matches(x[0], x[1]));
        assert!(session.types.equivalent(x[0], x[1]));
        assert!(session.types.matches(y[0], y[1]));
    }

    #[test]
    fn uvm_prototypes_bind_to_builtins_by_c_name() {
        let code = "module M;
            import \"DPI-C\" function chandle uvm_re_comp(string re, bit deglob);
            import \"DPI-C\" function bit uvm_re_compexecfree(string re, string str, bit deglob, output int exec_ret);
            import \"DPI-C\" context function int uvm_hdl_read(string path, output logic [1:1024] value);
            import \"DPI-C\" mine = function void uvm_re_free(chandle rexp);
            import \"DPI-C\" function int uvm_re_exec(int other);
        endmodule";
        let source = crate::analyze_source(code, Path::new("uvm_dpi.sv")).unwrap();
        let imports = source.modules()[0].dpi_imports();
        assert_eq!(imports[0].builtin(), Some(DpiBuiltin::ReComp));
        assert_eq!(imports[1].builtin(), Some(DpiBuiltin::ReCompExecFree));
        assert!(imports[1].arguments()[3].is_output());
        assert_eq!(imports[2].builtin(), Some(DpiBuiltin::HdlRead));
        assert_eq!(imports[2].arguments()[1].r#type().width(), 1024);
        assert_eq!(imports[2].arguments()[1].packed_bounds, [(1, 1024)]);
        // Another C name, or another prototype, is an ordinary import.
        assert_eq!(imports[3].builtin(), None);
        assert_eq!(imports[4].builtin(), None);
    }

    #[test]
    fn native_body_prototypes_bind_linkage_signedness_and_empty_argument_lists() {
        let code = "`define ARG input byte unsigned value\nmodule M; import \"DPI-C\" pure c_add = function shortint add(`ARG, input logic flag); import \"DPI-C\" function void tick(); endmodule";
        let source = crate::analyze_source(code, Path::new("native_dpi.sv")).unwrap();
        let imports = source.modules()[0].dpi_imports();
        assert_eq!(imports[0].c_name(), "c_add");
        assert!(imports[0].is_pure());
        assert_eq!(
            imports[0].return_type(),
            Some(DpiType::Integer {
                width: 16,
                signed: true
            })
        );
        assert_eq!(
            imports[0].arguments()[0].r#type(),
            DpiType::Integer {
                width: 8,
                signed: false
            }
        );
        assert_eq!(imports[0].arguments()[1].r#type(), DpiType::Logic);
        assert_eq!(imports[1].return_type(), None);
        assert!(imports[1].arguments().is_empty());
    }

    #[test]
    fn prototypes_bind_strings_directions_and_packed_arrays() {
        let code = "module M #(parameter int W = 512);
            localparam int HALF = W / 2;
            typedef logic [3:0] nibble;
            import \"DPI-C\" function string upper(input string s);
            import \"DPI-C\" function void access(
                input bit rw, input bit [W-1:0] wdata, output bit [HALF-1:0][1:0] rdata,
                inout logic signed [70:1] state, output string text, inout int count,
                integer i, output time t);
        endmodule";
        let source = crate::analyze_source(code, Path::new("dpi_types.sv")).unwrap();
        let imports = source.modules()[0].dpi_imports();
        assert_eq!(imports[0].return_type(), Some(DpiType::String));
        assert_eq!(imports[0].arguments()[0].r#type(), DpiType::String);
        let arguments = imports[1].arguments();
        let shapes: Vec<_> = arguments
            .iter()
            .map(|argument| (argument.direction(), argument.r#type()))
            .collect();
        use DpiDirection::{Inout, Input, Output};
        assert_eq!(
            shapes,
            [
                (Input, DpiType::Bit),
                (
                    Input,
                    DpiType::BitVector {
                        width: 512,
                        signed: false
                    }
                ),
                (
                    Output,
                    DpiType::BitVector {
                        width: 512,
                        signed: false
                    }
                ),
                (
                    Inout,
                    DpiType::LogicVector {
                        width: 70,
                        signed: true
                    }
                ),
                (Output, DpiType::String),
                (
                    Inout,
                    DpiType::Integer {
                        width: 32,
                        signed: true
                    }
                ),
                // A formal without a direction has the previous one (13.3).
                (
                    Inout,
                    DpiType::LogicVector {
                        width: 32,
                        signed: true
                    }
                ),
                (
                    Output,
                    DpiType::LogicVector {
                        width: 64,
                        signed: false
                    }
                ),
            ]
        );
        assert!(arguments[3].is_input() && arguments[3].is_output());
        assert!(!arguments[2].is_input());
    }

    #[test]
    fn legacy_dpi_warns_on_declarations_and_participates_in_linkage() {
        let source = crate::analyze_source(
            r#"
            module m;
                import /* before */ "DPI" c_f = function int f(int x);
                import "DPI-C" c_f = function int modern(int x);
                export "DPI" function echo;
                function int echo(int x); return x; endfunction
                string unrelated = "DPI";
            endmodule
        "#,
            Path::new("legacy.sv"),
        )
        .unwrap();
        assert_eq!(
            source
                .warnings()
                .iter()
                .filter(|w| matches!(w, crate::ir::AnalyzerWarning::LegacyDpi { site: Some(_) }))
                .count(),
            2
        );
        let [old, modern] = source.modules()[0].dpi_imports() else {
            panic!()
        };
        assert!(!old.same_prototype(modern));
    }

    #[test]
    fn open_packed_typedefs_keep_the_scalar_element_type() {
        let source = crate::analyze_source(
            r#"package pkg; typedef bit cell_t; endpackage
            module m;
                typedef logic scalar_t;
                typedef scalar_t sample_t;
                import "DPI-C" read_bits = function int first(input pkg::cell_t [] a, input sample_t [] b[]);
                import "DPI-C" read_bits = function int second(input bit [] a, input logic [] b[]);
            endmodule"#, Path::new("open_packed_typedef.sv"),
        ).unwrap();
        let [first, second] = source.modules()[0].dpi_imports() else {
            panic!("expected two imports");
        };
        assert!(first.same_prototype(second));
        assert!(first.arguments().iter().all(|a| a.open_packed()));
        for alias in [
            "logic [0:0] cell_t",
            "int cell_t",
            "bit cell_t[1]",
            "bit cell_t[]",
            "real cell_t",
            "struct packed { bit b; } cell_t",
        ] {
            let code = format!(
                r#"module m;
                typedef {alias};
                import "DPI-C" function int read_bits(input cell_t [] a);
            endmodule"#
            );
            let err =
                crate::analyze_source(&code, Path::new("invalid_open_packed.sv")).unwrap_err();
            assert!(
                err.to_string().contains("DPI-C argument of type"),
                "{alias}: {err}"
            );
        }
    }

    #[test]
    fn typedefs_contribute_open_dimensions_to_the_import_prototype() {
        let source = crate::analyze_source(
            r#"module m;
                typedef int row_t[5:3];
                typedef row_t rows_t[];
                import "DPI-C" sum = function int first(input rows_t data[4:2]);
                import "DPI-C" sum = function int second(input int a[4:2][][5:3]);
            endmodule"#,
            Path::new("open_typedef.sv"),
        )
        .unwrap();
        let [first, second] = source.modules()[0].dpi_imports() else {
            panic!("expected two imports");
        };
        assert!(first.same_prototype(second));
        assert_eq!(
            first.arguments()[0].dimensions(),
            &[Some((4, 2)), None, Some((5, 3))]
        );
    }

    #[test]
    fn dpi_array_output_pattern_needs_positional_elements_of_the_same_width() {
        for range in ["[]", "[5:3]"] {
            for (pattern, want) in [
                (
                    "5:x,4:y,3:z",
                    "DPI-C array output pattern must be positional",
                ),
                ("x,b,z", "DPI-C array output pattern element width"),
            ] {
                let code = format!(
                    r#"module Top;
                    typedef int row_t[5:3];
                    int x,y,z;
                    byte b;
                    import "DPI-C" function void fill(output int data{range});
                    initial fill(row_t'{{{pattern}}});
                endmodule"#
                );
                let (error, location, _) =
                    crate::analyze_source(&code, Path::new("dpi_pattern.sv"))
                        .unwrap_err()
                        .into_parts();
                assert_eq!(error, AnalyzerError::Unsupported(want.into()));
                assert!(location.is_some());
            }
        }
    }

    #[test]
    fn native_prototypes_preserve_existing_unsupported_diagnostics() {
        for (declaration, want) in [
            (
                r#"typedef int queue_t[$]; import "DPI-C" function int f(input queue_t a);"#,
                "DPI-C argument of type `queue_t`",
            ),
            (
                r#"typedef int map_t[int]; import "DPI-C" function int f(input map_t a);"#,
                "DPI-C argument of type `map_t`",
            ),
            (
                r#"typedef int data_t[]; import "DPI-C" function data_t f();"#,
                "DPI-C result of type `data_t`",
            ),
            ("import \"DPI-C\" task f();", "DPI-C task import"),
            (
                "import \"DPI-C\" function int f(); import \"DPI-C\" function int f();",
                "duplicate DPI-C import `f` in the same scope",
            ),
            (
                "import \"DPI-C\" function int f(input int a, input int a);",
                "duplicate DPI-C formal `a`",
            ),
            (
                "import \"DPI-C\" function int f$bad();",
                "invalid DPI-C linkage name `f$bad`",
            ),
            (
                "import \"DPI-C\" pure function void f(input int x);",
                "DPI-C pure import with void result",
            ),
            (
                "import \"DPI-C\" function int f(ref int x);",
                "DPI-C ref argument",
            ),
            (
                "import \"DPI-C\" pure function int f(output int x);",
                "DPI-C pure import with an output or inout argument",
            ),
            (
                "import \"DPI-C\" function logic[3:0] f();",
                "DPI-C packed array result",
            ),
        ] {
            let code = format!("module M; {declaration} endmodule");
            assert_eq!(
                crate::analyze_source(&code, Path::new("unsupported_dpi.sv")).unwrap_err(),
                AnalyzerError::Unsupported(want.into())
            );
        }
    }

    #[test]
    fn exports_leave_their_subroutines_unchanged() {
        let code = "module M(output int y);
            export \"DPI-C\" function f;
            export \"DPI-C\" c_t = task t;
            function int f(input int a, string s); return a + s.len(); endfunction
            task t(output int o); o = 3; endtask
            initial begin int o; t(o); y = f(o, \"ab\"); end
        endmodule";
        let source = crate::analyze_source(code, Path::new("dpi_exports.sv")).unwrap();
        assert!(source.modules()[0].dpi_imports().is_empty());
    }

    #[test]
    fn exports_bind_formal_types_in_their_scope() {
        // A class elsewhere that a local typedef hides does not make the
        // formal a class handle.
        let code = "package p; class C; endclass endpackage
        module M(output int y);
            typedef int C;
            export \"DPI-C\" function f;
            function int f(C a); return a + 1; endfunction
            initial y = f(2);
        endmodule";
        let source = crate::analyze_source(code, Path::new("dpi_export_scopes.sv")).unwrap();
        assert!(source.modules()[0].dpi_imports().is_empty());
    }

    #[test]
    fn exports_that_35_7_forbids_are_rejected() {
        for (items, want) in [
            (
                "export \"DPI-C\" function f;",
                "an export names a subroutine defined in its own scope",
            ),
            (
                "export \"DPI-C\" function f; task f(); endtask",
                "`f` is a task",
            ),
            (
                "export \"DPI-C\" task f; function int f(); return 1; endfunction",
                "`f` is a function",
            ),
            (
                "export \"DPI-C\" function f; export \"DPI-C\" g = function f; \
                 function int f(); return 1; endfunction",
                "a subroutine is exported once",
            ),
            (
                "export \"DPI-C\" f = function f; export \"DPI-C\" f = function g; \
                 function int f(); return 1; endfunction function int g(); return 2; endfunction",
                "`f` is already exported as `f`",
            ),
            (
                "export \"DPI-C\" function f; function int f(ref int a); return a; endfunction",
                "a `ref` formal cannot be exported",
            ),
            (
                "export \"DPI-C\" function f; function int f(int a[]); return 1; endfunction",
                "an exported array must have fixed dimensions",
            ),
            (
                "export \"DPI-C\" function f; function bit [7:0] f(); return 1; endfunction",
                "invalid DPI-C result type",
            ),
            (
                r#"typedef int data_t[]; export "DPI-C" function f;
                   function int f(input data_t a); return 1; endfunction"#,
                "an exported array must have fixed dimensions",
            ),
            (
                "class C; endclass export \"DPI-C\" function f; \
                 function int f(C c); return 1; endfunction",
                "a class handle formal cannot be exported",
            ),
        ] {
            let code = format!("module M; {items} endmodule");
            let error =
                crate::analyze_source(&code, Path::new("invalid_dpi_export.sv")).unwrap_err();
            assert!(
                matches!(&error, AnalyzerError::InvalidDpiExport { detail, .. } if detail == want),
                "{items}: {error:?}"
            );
        }
    }
}
