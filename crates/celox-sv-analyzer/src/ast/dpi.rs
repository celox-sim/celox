//! DPI-C imports and exports (IEEE 1800-2023 clause 35).
//!
//! An imported function is called through the C ABI, its arguments and
//! result as the C types of IEEE 1800-2023 35.5.6 and H.7.4; other argument
//! types and tasks are rejected.
//!
//! A `context` import is called as any other (35.5.3): what sets it apart is
//! what its C code may do, namely query and set the calling scope and call
//! exported subroutines, which Celox does not provide to C code. A library
//! that uses them does not load. An export only lets foreign code in a DPI
//! call chain call the subroutine and does not change it (35.7), so an
//! accepted export is checked and has no further effect.
//!
//! The functions of UVM's C library (UVM `src/dpi`) are provided by Celox
//! instead: an import with one of their C names and UVM's prototype binds to
//! a [`DpiBuiltin`], so UVM runs without `UVM_NO_DPI` or a C library.

use super::*;
use crate::ir::{DpiArgument, DpiBuiltin, DpiDirection, DpiImport, DpiType};

/// The SystemVerilog type of an argument or result of C type `r#type`.
pub(super) fn argument_type(session: &mut Session, r#type: DpiType) -> Option<Type> {
    match r#type {
        DpiType::Bit => type_binding::builtin_type("bit", None),
        DpiType::Logic => type_binding::builtin_type("logic", None),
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

/// The largest number of arguments an imported function may take; the
/// limit of `celox_sir::MAX_EXTERN_CALL_ARGUMENTS`.
const MAX_DPI_ARGUMENTS: usize = 16;

/// Every DPI-C import of the already elaborated native body items. Scope
/// selection is shared with the other collectors, not rediscovered from a CST.
pub(super) fn imports(
    items: &[generate::Item],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    type_aliases: &TypeAliases,
) -> Result<Vec<DpiImport>, AnalyzerError> {
    let syntax = tree.declarations();
    let mut imports = Vec::new();
    let mut exports = HashMap::<(String, String), String>::default();
    for item in items {
        let tree = &item.scoped(tree);
        if let celox_sv_syntax::BodyItemKind::Dpi(id) = syntax.body_item(item.id).kind {
            let declaration = syntax.dpi_declaration(id);
            if declaration.import {
                // Types are bound in the scope of the declaration.
                let aliases = item.type_aliases(type_aliases);
                let context = PackedDimensions::new(HashMap::default(), &item.env, &*aliases);
                imports.push(import(id, tree, session, &context)?);
            } else {
                export(
                    declaration,
                    item,
                    items,
                    tree,
                    session,
                    type_aliases,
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
    type_aliases: &TypeAliases,
    exports: &mut HashMap<(String, String), String>,
) -> Result<(), AnalyzerError> {
    let syntax = tree.declarations();
    use celox_sv_syntax::{BodyItemKind, Direction, DpiKind, SubroutineKind};
    if declaration.specifier == "\"DPI\"" {
        return Err(unsupported("\"DPI\" export (only \"DPI-C\" is supported)"));
    }
    let name = instances::normalize_identifier(&declaration.name.spelling);
    let invalid = |detail: String| AnalyzerError::InvalidDpiExport {
        name: name.clone(),
        detail,
    };
    let scope = item.scope_name();
    let subroutine = items
        .iter()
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
    // An exported subroutine takes the argument types of an import (35.7):
    // no class handles and no `ref` formals (35.5.6). Types are bound in the
    // scope of the export, as its subroutine's are.
    let aliases = item.type_aliases(type_aliases);
    let context = PackedDimensions::new(HashMap::default(), &item.env, &*aliases);
    let mut class_handle = |id| -> Result<bool, AnalyzerError> {
        Ok(type_binding::bind(id, tree, session, &context)?
            .is_some_and(|ty| ty.class_in(&session.types).is_some()))
    };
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
        if class_handle(port.data_type)? {
            return Err(invalid(
                "a class handle formal cannot be exported".to_owned(),
            ));
        }
    }
    if let Some(ty) = subroutine.return_type
        && class_handle(ty)?
    {
        return Err(invalid(
            "a class handle result cannot be exported".to_owned(),
        ));
    }
    let c_name = declaration.c_name.as_ref().map_or_else(
        || declaration.name.spelling.clone(),
        |name| name.spelling.clone(),
    );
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

/// The import that declaration `id` of `tree` makes, with the packed
/// dimensions of its argument types evaluated in `context`.
pub(super) fn import(
    id: celox_sv_syntax::DpiId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Result<DpiImport, AnalyzerError> {
    let syntax = tree.declarations();
    lower_native_dpi(syntax.dpi_declaration(id), syntax, &mut |id| {
        let bound = type_binding::bind(id, tree, session, context).ok()??;
        Some(expr_type_from_type(&tree.functions, &bound, &context.const_env)?.width)
    })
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
        (
            "uvm_hdl_check_path",
            Unavailable,
            Some(Int),
            &[(String, false)],
        ),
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
            Unavailable,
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

fn builtin_type(kind: Kind) -> DpiType {
    match kind {
        Kind::String => DpiType::String,
        Kind::Chandle => DpiType::Chandle,
        Kind::Bit => DpiType::Bit,
        Kind::Int => DpiType::Integer {
            width: 32,
            signed: true,
        },
        Kind::HdlData => unreachable!("the declaration supplies the HDL data width"),
    }
}

/// The builtin that a UVM import with C name `c_name` binds to, when it
/// declares UVM's prototype.
fn builtin(
    declaration: &celox_sv_syntax::DpiDeclaration,
    c_name: &str,
    syntax: &celox_sv_syntax::Declarations,
    width: &mut dyn FnMut(celox_sv_syntax::TypeId) -> Option<usize>,
) -> Option<DpiImport> {
    use celox_sv_syntax::{DataTypeKind, Direction, DpiKind};
    let &(_, builtin, result, arguments) = BUILTINS.iter().find(|(name, ..)| *name == c_name)?;
    if !declaration.import || declaration.kind != DpiKind::Function {
        return None;
    }
    let declared_result = declaration.return_type?;
    let declared_result = match &syntax.data_type(declared_result).kind {
        DataTypeKind::Builtin(name) if name == "void" => None,
        _ => Some(kind(declared_result, syntax)?),
    };
    if declared_result != result || declaration.ports.len() != arguments.len() {
        return None;
    }
    let mut written = false;
    let mut lowered = Vec::with_capacity(arguments.len());
    for (port, &(expected, output)) in declaration.ports.iter().zip(arguments) {
        if let Some(direction) = port.direction {
            written = direction != Direction::Input;
        }
        if written != output
            || port.constant
            || !port.dimensions.is_empty()
            || port.default.is_some()
            || kind(port.data_type, syntax) != Some(expected)
        {
            return None;
        }
        let name = port.name.as_ref()?.spelling.clone();
        let ty = if expected == Kind::HdlData {
            DpiType::LogicVector {
                width: width(port.data_type)?,
                signed: false,
            }
        } else {
            builtin_type(expected)
        };
        lowered.push(if output {
            DpiArgument::output(name, ty)
        } else {
            DpiArgument::new(name, ty)
        });
    }
    Some(
        DpiImport::new(
            declaration.name.spelling.clone(),
            c_name.to_owned(),
            false,
            result.map(builtin_type),
            lowered,
        )
        .with_builtin(builtin),
    )
}

/// Bind an owned native body declaration to the C ABI/IR contract. `width`
/// gives the number of bits of a packed type.
fn lower_native_dpi(
    declaration: &celox_sv_syntax::DpiDeclaration,
    syntax: &celox_sv_syntax::Declarations,
    width: &mut dyn FnMut(celox_sv_syntax::TypeId) -> Option<usize>,
) -> Result<DpiImport, AnalyzerError> {
    use celox_sv_syntax::{DataTypeKind, Direction, DpiKind, DpiProperty};
    {
        let name = &declaration.name.spelling;
        let c_name = declaration
            .c_name
            .as_ref()
            .map_or(name, |name| &name.spelling);
        if let Some(import) = builtin(declaration, c_name, syntax, width) {
            return Ok(import);
        }
    }
    if !declaration.import {
        return Err(unsupported("DPI-C export"));
    }
    if declaration.kind == DpiKind::Task {
        return Err(unsupported("DPI-C task import"));
    }
    if declaration.specifier == "\"DPI\"" {
        return Err(unsupported("\"DPI\" import (only \"DPI-C\" is supported)"));
    }
    let pure = match declaration.property {
        // A context import has side effects through the scope it is called
        // from (35.5.3), as a non-pure import may.
        Some(DpiProperty::Context) | None => false,
        Some(DpiProperty::Pure) => true,
    };
    let name = declaration.name.spelling.clone();
    let c_name = declaration
        .c_name
        .as_ref()
        .map_or_else(|| name.clone(), |name| name.spelling.clone());
    let result = declaration
        .return_type
        .ok_or_else(|| unsupported("DPI-C import without a result type"))?;
    let return_type = if matches!(&syntax.data_type(result).kind,DataTypeKind::Builtin(name) if name=="void")
    {
        None
    } else {
        let r#type = native_dpi_type(result, syntax, "result", width)?;
        // Results are small values (IEEE 1800-2023 35.5.5).
        if r#type.is_vector() {
            return Err(unsupported("DPI-C packed array result"));
        }
        Some(r#type)
    };
    let mut direction = DpiDirection::Input;
    let mut arguments = Vec::new();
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
        let name = port
            .name
            .as_ref()
            .ok_or_else(|| unsupported("DPI-C argument without a name"))?;
        if !port.dimensions.is_empty() {
            return Err(unsupported("DPI-C unpacked array argument"));
        }
        if port.default.is_some() {
            return Err(unsupported("DPI-C argument default value"));
        }
        let r#type = native_dpi_type(port.data_type, syntax, "argument", width)?;
        // A pure function has only input arguments (35.5.2).
        if pure && direction != DpiDirection::Input {
            return Err(unsupported(
                "DPI-C pure import with an output or inout argument",
            ));
        }
        arguments.push(DpiArgument::with_direction(
            name.spelling.clone(),
            r#type,
            direction,
        ));
    }
    if arguments.len() > MAX_DPI_ARGUMENTS {
        return Err(unsupported(format!(
            "DPI-C import with more than {MAX_DPI_ARGUMENTS} arguments"
        )));
    }
    Ok(DpiImport::new(name, c_name, pure, return_type, arguments)
        .with_context(declaration.property == Some(DpiProperty::Context)))
}

fn native_dpi_type(
    id: celox_sv_syntax::TypeId,
    syntax: &celox_sv_syntax::Declarations,
    role: &str,
    width: &mut dyn FnMut(celox_sv_syntax::TypeId) -> Option<usize>,
) -> Result<DpiType, AnalyzerError> {
    use celox_sv_syntax::DataTypeKind;
    let data_type = syntax.data_type(id);
    // A packed array is passed in its canonical representation, as one
    // dimension of all its bits (IEEE 1800-2023 35.5.6, H.7.7).
    let mut vector = |four_state: bool| -> Result<DpiType, AnalyzerError> {
        let width = width(id)
            .filter(|width| *width > 0)
            .ok_or_else(|| unsupported(format!("DPI-C packed array {role} of unknown size")))?;
        let signed = data_type.signed.unwrap_or(false);
        Ok(if four_state {
            DpiType::LogicVector { width, signed }
        } else {
            DpiType::BitVector { width, signed }
        })
    };
    match &data_type.kind {
        DataTypeKind::Builtin(name)
            if matches!(name.as_str(), "byte" | "shortint" | "int" | "longint") =>
        {
            let width = match name.as_str() {
                "byte" => 8,
                "shortint" => 16,
                "int" => 32,
                _ => 64,
            };
            Ok(DpiType::Integer {
                width,
                signed: data_type.signed.unwrap_or(true),
            })
        }
        // A C pointer (`void *`), a 64-bit integer on the supported hosts
        // (IEEE 1800-2023 6.14, H.7.4).
        DataTypeKind::Builtin(name) if name == "chandle" => Ok(DpiType::Chandle),
        DataTypeKind::Builtin(name) if name == "string" => Ok(DpiType::String),
        // Four-state vectors of 32 and 64 bits (6.11, H.7.4).
        DataTypeKind::Builtin(name) if matches!(name.as_str(), "integer" | "time") => {
            Ok(DpiType::LogicVector {
                width: if name == "integer" { 32 } else { 64 },
                signed: data_type.signed.unwrap_or(name == "integer"),
            })
        }
        DataTypeKind::Implicit => {
            if !data_type.packed_dimensions.is_empty() {
                return vector(true);
            }
            Ok(DpiType::Logic)
        }
        DataTypeKind::Builtin(name) if matches!(name.as_str(), "bit" | "logic" | "reg") => {
            if !data_type.packed_dimensions.is_empty() {
                return vector(name != "bit");
            }
            Ok(if name == "bit" {
                DpiType::Bit
            } else {
                DpiType::Logic
            })
        }
        _ => Err(unsupported(format!(
            "DPI-C {role} of type `{}`",
            syntax.token_text(data_type.tokens).trim()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uvm_prototypes_bind_to_builtins_by_c_name() {
        let code = "module M;
            import \"DPI-C\" function chandle uvm_re_comp(string re, bit deglob);
            import \"DPI-C\" function bit uvm_re_compexecfree(string re, string str, bit deglob, output int exec_ret);
            import \"DPI-C\" context function int uvm_hdl_read(string path, output logic [1023:0] value);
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
    fn native_prototypes_preserve_existing_unsupported_diagnostics() {
        for (declaration, want) in [
            ("import \"DPI-C\" task f();", "DPI-C task import"),
            (
                "export \"DPI\" function f; function int f(); return 1; endfunction",
                "\"DPI\" export (only \"DPI-C\" is supported)",
            ),
            (
                "import \"DPI-C\" function int f(input int);",
                "DPI-C argument without a name",
            ),
            (
                "import \"DPI-C\" function int f(input value);",
                "DPI-C argument without a name",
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
                "import \"DPI-C\" function int f(input real x);",
                "DPI-C argument of type `real`",
            ),
            (
                "import \"DPI-C\" function int f(input int x[]);",
                "DPI-C unpacked array argument",
            ),
            (
                "import \"DPI-C\" function int f(input int x=1);",
                "DPI-C argument default value",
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
