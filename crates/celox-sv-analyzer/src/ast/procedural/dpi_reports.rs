//! DPI imports that need a SystemVerilog wrapper: those with argument
//! defaults, those called through a virtual interface and those that
//! report through UVM.
//!
//! Reports of UVM's C library functions that Celox provides (UVM 1.2's
//! `src/dpi`). Where the C code reports an error or a message, it calls
//! `m_uvm_report_dpi`, which calls the function the UVM package exports for
//! it, `m__uvm_report_dpi` (UVM `base/uvm_globals.svh`): the report counts
//! as any other UVM report, its errors in the test's verdict. A function
//! that Celox provides records its report on the heap instead (see
//! `celox_heap::uvm_dpi`), and the scope that declares both the import and
//! `m__uvm_report_dpi` calls the import through a subroutine of the
//! import's name that passes the recorded report on:
//!
//! ```text
//! function T f(args); f = f%celox(args);
//!     if (report_int(0)) m__uvm_report_dpi(report_int(1), report_string(2),
//!         report_string(3), report_int(4), report_string(5), report_int(6));
//! endfunction
//! ```

use super::*;
use crate::ir::{DpiArgument, DpiBuiltin, DpiImport, DpiType};

/// The function the UVM package exports for the reports of its C library.
const REPORT_FUNCTION: &str = "m__uvm_report_dpi";
/// The hidden imports that read the fields of the recorded report.
const REPORT_INT: &str = "celox%uvm_report_int";
const REPORT_STRING: &str = "celox%uvm_report_string";

/// Whether the C function of `builtin` may report.
fn reports(builtin: DpiBuiltin) -> bool {
    matches!(
        builtin,
        DpiBuiltin::ReMatch | DpiBuiltin::GlobToRe | DpiBuiltin::DumpReCache | DpiBuiltin::RegComp
    )
}

use super::super::dpi::argument_type;

/// A virtual interface calls a method on the selected instance
/// (25.9). Give its import a method body even without defaults.
pub(in crate::ast) fn wrapper_target(import: &DpiImport, session: &Session) -> Option<String> {
    (session.binds_virtual_methods || import.arguments().iter().any(|arg| arg.has_default))
        .then(|| format!("{}%celox", import.name()))
}

/// Bind defaults in the import's scope. An ordinary SV function with the
/// same signature calls the C symbol with explicit actuals, so the regular
/// argument machinery evaluates a default only on calls that omit it and
/// handles output/inout copyback (IEEE 1800-2023 13.5.3, 35.5.4).
pub(in crate::ast) fn wrap_imports(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    dimensions: &PackedDimensions,
    items: &[generate::Item],
    imports: &mut [DpiImport],
    subroutines: &mut Vec<Subroutine>,
) -> Converted<()> {
    if imports.is_empty() {
        return Ok(());
    }
    let syntax = tree.declarations();
    let declarations = items.iter().filter_map(|item| {
        let celox_sv_syntax::BodyItemKind::Dpi(id) = syntax.body_item(item.id).kind else {
            return None;
        };
        let declaration = syntax.dpi_declaration(id);
        declaration.import.then_some((item, declaration))
    });
    for (import, (item, declaration)) in imports.iter_mut().zip(declarations) {
        let Some(hidden) = wrapper_target(import, session) else {
            continue;
        };
        let tree = &item.scoped(tree);
        let dimensions = &item.dimensions(dimensions);
        let subroutine = wrapper(
            tree,
            session,
            state,
            dimensions,
            import,
            &hidden,
            Some((item, declaration)),
        )?;
        subroutines.push(subroutine);
        *import = import.renamed(hidden);
    }
    Ok(())
}

/// Call the imports of `imports` whose functions report through the UVM
/// package's `m__uvm_report_dpi` when `subroutines` has it (see the module
/// documentation): each is renamed, and `subroutines` gains one of its
/// name that calls it and passes its report on.
pub(in crate::ast) fn report_through_uvm(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    dimensions: &PackedDimensions,
    imports: &mut Vec<DpiImport>,
    subroutines: &mut Vec<Subroutine>,
) -> Converted<()> {
    let Some(report) = subroutines
        .iter()
        .find(|subroutine| subroutine.name == REPORT_FUNCTION && subroutine.params.len() == 6)
        .map(|subroutine| subroutine.name.clone())
    else {
        return Ok(());
    };
    let reporting = imports
        .iter()
        .filter(|import| import.builtin().is_some_and(reports))
        .cloned()
        .collect::<Vec<_>>();
    if reporting.is_empty() {
        return Ok(());
    }
    let int = DpiType::Integer {
        width: 32,
        signed: true,
    };
    for (name, builtin, result) in [
        (REPORT_INT, DpiBuiltin::ReportInt, int),
        (REPORT_STRING, DpiBuiltin::ReportString, DpiType::String),
    ] {
        if !imports.iter().any(|import| import.name() == name) {
            imports.push(
                DpiImport::new(
                    name.to_owned(),
                    name.replace('%', "_"),
                    false,
                    Some(result),
                    vec![DpiArgument::new("field".into(), int)],
                )
                .with_builtin(builtin),
            );
        }
    }
    for import in reporting {
        let hidden = format!("{}%celox", import.name());
        for known in imports.iter_mut() {
            if known.name() == import.name() {
                *known = known.renamed(hidden.clone());
            }
        }
        let mut subroutine = wrapper(tree, session, state, dimensions, &import, &hidden, None)?;
        subroutine.body.push(pass_report(&report));
        subroutines.push(subroutine);
    }
    Ok(())
}

/// The subroutine named as `import` that calls it as `hidden`.
fn wrapper(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    state: &mut BodyState<'_>,
    dimensions: &PackedDimensions,
    import: &DpiImport,
    hidden: &str,
    source: Option<(&generate::Item, &celox_sv_syntax::DpiDeclaration)>,
) -> Converted<Subroutine> {
    let mut types = Vec::new();
    for argument in import.arguments() {
        let r#type = dpi::formal_type(session, argument)
            .ok_or_else(|| unsupported("argument type of a DPI-C function"))?;
        types.push(r#type);
    }
    let result = match import.return_type() {
        Some(r#type) => Some(
            argument_type(session, r#type)
                .ok_or_else(|| unsupported("result type of a DPI-C function"))?,
        ),
        None => None,
    };
    let ir = |session: &mut Session, r#type: Type| {
        super::super::ir_type(session, &tree.functions, r#type, &dimensions.const_env)
    };
    let mut builder = BodyBuilder::new(
        tree,
        session,
        dimensions,
        state,
        system_functions::Body::Subroutine,
    );
    builder.automatic = true;
    builder.set_owner(import.name().to_owned());
    let first_local = builder.state.locals.len();
    builder.push_scope();
    let mut defaults = vec![None; types.len()];
    if let Some((item, declaration)) = source {
        let syntax = tree.declarations();
        for (position, ((default, port), ty)) in defaults
            .iter_mut()
            .zip(&declaration.ports)
            .zip(&types)
            .enumerate()
        {
            if matches!(
                syntax.data_type(port.data_type).kind,
                celox_sv_syntax::DataTypeKind::Enum { .. }
            ) {
                builder.bind_enum_members(port.data_type, ty)?;
            }
            if let Some(root) = port.default {
                let shape = builder
                    .dims
                    .subroutine_param_shapes
                    .get(import.name())
                    .and_then(|shapes| shapes.get(position))
                    .filter(|shape| shape.dpi.open.is_none());
                let mut value = expression_binding::bind_value(
                    root,
                    syntax,
                    tree,
                    builder.session,
                    &builder.dims,
                    shape,
                )?;
                builder.names.rename_expr(&mut value);
                item.expr(&mut value);
                // As for a user-written subroutine, resolve genvars and
                // localparams in this instance before the call is inlined.
                *default = Some(substitute_expr_constants_with_parameter_literals(
                    tree,
                    builder.session,
                    value,
                    &item.env,
                    &dimensions.parameter_values,
                ));
            }
        }
    }
    let formals = import
        .arguments()
        .iter()
        .zip(&types)
        .map(|(argument, r#type)| builder.declare(argument.name(), r#type.clone()))
        .collect::<Vec<_>>();
    let return_var = result
        .as_ref()
        .map(|r#type| builder.declare(import.name(), r#type.clone()));
    builder.pop_scope();
    let automatic_locals = builder.state.locals[first_local..]
        .iter()
        .map(|local| local.name.clone())
        .collect();
    drop(builder);
    let params = import
        .arguments()
        .iter()
        .zip(types)
        .zip(&formals)
        .zip(defaults)
        .map(|(((argument, r#type), name), default)| SubroutineParam {
            name: name.clone(),
            source_name: argument.name().to_owned(),
            // No fixed formal can hold an open array. Pass the actual
            // through to the hidden import, which performs the copy.
            direction: if argument.is_open() {
                if argument.is_output() {
                    ParamDirection::Ref
                } else {
                    ParamDirection::ConstRef
                }
            } else {
                dpi_direction(argument.direction())
            },
            r#type: ir(session, r#type).with_dpi_formal(DpiFormal {
                sized: argument.is_array() && !argument.is_open(),
                open: dpi::OpenArray::new(argument),
                ..DpiFormal::default()
            }),
            default,
            leaves: Vec::new(),
        })
        .collect();
    let actuals = formals
        .iter()
        .map(|name| Some(Expr::Ident(name.clone())))
        .collect::<Vec<_>>();
    let call = match &return_var {
        Some(name) => Stmt::Assign {
            lhs: LValue::Ident(name.clone()),
            rhs: Expr::Call {
                callee: Callee::Subroutine(hidden.to_owned()),
                args: actuals,
                arg_order: Vec::new(),
            },
            nonblocking: false,
        },
        None => Stmt::Call {
            name: hidden.to_owned(),
            args: actuals,
            arg_order: Vec::new(),
        },
    };
    Ok(Subroutine {
        name: import.name().to_owned(),
        is_task: false,
        automatic: true,
        automatic_locals,
        result_leaves: Vec::new(),
        persistent_locals: Vec::new(),
        return_type: result.map(|r#type| ir(session, r#type)),
        params,
        return_var,
        body: vec![call],
        sensitivity_body: Vec::new(),
        class_member: false,
    })
}

fn pass_report(report: &str) -> Stmt {
    let field = |name: &str, field: u32| Expr::Call {
        callee: Callee::Subroutine(name.to_owned()),
        args: vec![Some(Expr::Literal(format!("32'sd{field}")))],
        arg_order: Vec::new(),
    };
    Stmt::If {
        condition: Expr::Binary {
            left: Box::new(field(REPORT_INT, 0)),
            op: BinaryOp::Ne,
            right: Box::new(Expr::Literal("32'sd0".into())),
        },
        then_body: vec![Stmt::Call {
            name: report.to_owned(),
            args: vec![
                Some(field(REPORT_INT, 1)),
                Some(field(REPORT_STRING, 2)),
                Some(field(REPORT_STRING, 3)),
                Some(field(REPORT_INT, 4)),
                Some(field(REPORT_STRING, 5)),
                Some(field(REPORT_INT, 6)),
            ],
            arg_order: Vec::new(),
        }],
        else_body: Vec::new(),
    }
}
