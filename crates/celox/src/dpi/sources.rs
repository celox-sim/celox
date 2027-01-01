//! Bind DPI-C context imports and tasks to native C sources. An import drives
//! a suspended C invocation and dispatches each callback as an ordinary SV
//! subroutine, so timing controls run in the scheduler and output arguments
//! copy back on return (IEEE 1800-2023 35.5.1.5, 35.7 and 35.8).
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    ops::Range,
    path::PathBuf,
    process::Command,
    sync::Arc,
};

use celox_sv_analyzer::{
    ast::{CallbackScope, CallbackScopes, CallbackType},
    ir::{DpiRecordArray, DpiType},
};
use celox_sv_syntax::{
    BodyItemId, BodyItemKind, DataTypeKind, Declarations, Dimension, Direction, DpiKind,
    DpiProperty, SourceItemKind, TokenRange, TypeId, UnitKind,
};

mod records;

const PRIVATE_NAMES: &str = "entries entry_count active current serial scopes simulation_unit
    set_vector get_vector set_array copy_strings get_array
    dpi_scope dpi_value dpi_buffer dpi_invocation dpi_signature dpi_user_data dpi_process
    dpi_find_scope dpi_lookup dpi_invoke dpi_scale dpi_handoff dpi_callback dpi_worker
    dpi_copy_string dpi_copy_buffer dpi_argument dpi_disable dpi_stride dpi_bounds_words
    dpi_row_table dpi_header_bytes dpi_payload_bytes dpi_payload";
// Private entry points used by the generated SV dispatcher and the
// simulation instance. The svdpi.h API always keeps its standard names.
const RUNTIME_FUNCTIONS: &str = "register begin step scope end get set
    get_logic set_logic get_string set_string get_chandle set_chandle
    cleanup has_calls set_process current_call disable_process";
const RUNTIME: &str = include_str!("sources/runtime.c");
const SV_HELPERS: &str = r#"
import "DPI-C" function int celox_dpi_register(int declaration, string path, int units, int prec, int global_prec);
import "DPI-C" function longint celox_dpi_begin(int entry, int inst, string file, int line);
import "DPI-C" function int celox_dpi_step(longint handle, longint ticks);
import "DPI-C" function int celox_dpi_scope(longint handle);
import "DPI-C" function longint celox_dpi_get(longint handle, int index);
import "DPI-C" function void celox_dpi_set(longint handle, int index, longint value);
import "DPI-C" function logic celox_dpi_get_logic(longint handle, int index);
import "DPI-C" function void celox_dpi_set_logic(longint handle, int index, logic value);
import "DPI-C" function string celox_dpi_get_string(longint handle, int index);
import "DPI-C" function void celox_dpi_set_string(longint handle, int index, string value);
import "DPI-C" function chandle celox_dpi_get_chandle(longint handle, int index);
import "DPI-C" function void celox_dpi_set_chandle(longint handle, int index, chandle value);
import "DPI-C" function void celox_dpi_end(longint handle);
"#;

#[derive(Default)]
struct DataType {
    // Unpacked structs require a C declaration in sv_dpi.h.
    record_position: Option<usize>,
    shape: Option<CallbackType>,
    record_arrays: Vec<Vec<DpiRecordArray>>,
    enumeration: bool,
    sv: String,
    c: String,
    // Packed vectors and unpacked arrays both travel by pointer.
    by_pointer: bool,
    dimensions: String,
    rank: usize,
    open: bool,
}

struct Port {
    name: String,
    ty: DataType,
    dir: Direction,
    default: String,
    inline_enum: bool,
}

// All the helper formals and the original exported subroutine must use
// the same anonymous record or enum declaration (IEEE 1800-2023 6.22.1).
struct AnonymousType {
    sv: String,
    site: usize,
    end: usize,
    exported: bool,
    formal_enum: bool,
    marker: Option<usize>,
}

// Check the final helper imports at link time even with explicit options:
// a builder can override a parameter differently from the compiled model.
type RecordLayouts = BTreeMap<String, u64>;

struct Subroutine {
    sv: String,
    c: String,
    // Original location of the deprecated specifier, before inserting
    // the dispatcher or replacing an import with its wrapper.
    legacy: Option<(PathBuf, usize, usize)>,
    scope: usize,
    generated: bool,
    context: bool,
    task: bool,
    result: Option<DataType>,
    ports: Vec<Port>,
}

struct Scope {
    name: String,
    package: bool,
    lexical_adapter: bool,
    implicit: bool,
    site: (usize, usize),
}

/// Declaration properties that must agree before comparing the C layouts.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Linkage {
    import: bool,
    kind: DpiKind,
    property: Option<DpiProperty>,
    legacy: bool,
}

#[derive(Default)]
struct Bindings {
    // Shared by all files and the generated callback dispatcher.
    sv_prefix: String,
    runtime_prefix: String,
    // Keyed by file and start of the type so ports inheriting an omitted
    // type share its typedef, including non-ANSI port declarations.
    anonymous: BTreeMap<(usize, usize), AnonymousType>,
    scopes: Vec<Scope>,
    specialized: BTreeSet<String>,
    linkage: BTreeMap<String, Linkage>,
    imports: Vec<Subroutine>,
    exports: Vec<Subroutine>,
    // The native declaration being replaced, in its preprocessed SV file.
    sites: Vec<(usize, Range<usize>)>,
    export_sites: Vec<(usize, usize)>,
    // Module-level adapters for exports declared in generate or interface scopes.
    receiver_sites: Vec<(usize, usize, usize)>,
    // Insert the dispatcher in the same time scope as the first bound unit.
    dispatcher_site: Option<(usize, usize, String)>,
    // An insertion point, or the item to enclose for a single-item body.
    unbound_sites: Vec<(usize, Range<usize>)>,
}

// Terminate an escaped SV identifier before any punctuation emitted
// by a wrapper, such as a comma or a parenthesis (IEEE 1800-2023 5.6.1).
fn sv_identifier(mut name: String) -> String {
    if name.starts_with('\\') {
        name.push(' ');
    }
    name
}

fn c_identifier(name: &str) -> Result<&str, String> {
    if name.is_empty()
        || !name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
    {
        return Err(format!("invalid DPI-C linkage name {name}"));
    }
    Ok(name)
}

struct Source<'a> {
    syntax: &'a Declarations,
    text: &'a str,
}

impl Source<'_> {
    fn range(&self, tokens: TokenRange) -> Range<usize> {
        self.syntax.tokens[tokens.start].origin.spelling.start
            ..self.syntax.tokens[tokens.end - 1].origin.spelling.end
    }

    fn anonymous_type(
        &self,
        data: &celox_sv_syntax::DataType,
        sv: String,
        site: usize,
        definition: Option<&celox_sv_syntax::Subroutine>,
        port: bool,
    ) -> AnonymousType {
        let formal_enum = port && matches!(data.kind, DataTypeKind::Enum { .. });
        // The exported definition keeps the original ports. Mark the
        // declaration that introduces the enumerators, once per group.
        let marker = definition.filter(|_| formal_enum).and_then(|sub| {
            let declares = |p: &celox_sv_syntax::SubroutinePort| {
                self.syntax.data_type(p.data_type).tokens == data.tokens
            };
            let tokens = sub
                .ports
                .iter()
                .flatten()
                .find(|p| declares(p))
                .map(|p| p.tokens)
                .or_else(|| {
                    sub.port_declarations
                        .iter()
                        .find(|g| g.ports.iter().any(declares))
                        .map(|g| g.tokens)
                })?;
            Some(self.range(tokens).start)
        });
        AnonymousType {
            sv,
            site,
            end: self.range(data.tokens).end,
            exported: definition.is_some(),
            formal_enum,
            marker,
        }
    }

    fn data_type(
        &self,
        scope: &mut CallbackScope,
        id: Option<TypeId>,
        dimensions: &[Dimension],
        port: Option<usize>,
        anonymous: Option<&AnonymousType>,
    ) -> Result<DataType, String> {
        let Some(id) = id else {
            return Ok(DataType {
                sv: "logic".into(),
                c: "svLogic".into(),
                shape: Some(CallbackType::implicit_logic()),
                ..Default::default()
            });
        };
        let ty = self.syntax.data_type(id);
        let sv = if let Some(alias) = anonymous {
            alias.sv.clone()
        } else if ty.tokens.start == ty.tokens.end {
            "logic".to_owned()
        } else {
            self.text[self.range(ty.tokens)].to_owned()
        };
        let layout = scope
            .resolve_layout(id, dimensions, port.is_none())
            .map_err(|e| e.to_string())?;
        let shape = layout.ty;
        let record_position = if shape.fields.is_empty() {
            None
        } else {
            Some(port.ok_or("DPI-C structure result")?)
        };
        let c = if record_position.is_some() {
            // Use the parsed name. An escaped name can contain separators.
            if let DataTypeKind::Named(path) = &ty.kind
                && let Some(segment) = path.last()
            {
                segment.name.spelling.clone()
            } else {
                String::new()
            }
        } else {
            c_type(shape.abi)?.into()
        };
        let open = shape.open_packed || shape.unpacked.iter().any(Option::is_none);
        Ok(DataType {
            enumeration: shape.enumeration,
            record_position,
            sv,
            c,
            by_pointer: shape.abi.is_vector() || !shape.unpacked.is_empty(),
            dimensions: dimensions
                .iter()
                .map(|d| &self.text[self.range(d.tokens)])
                .collect(),
            rank: shape.unpacked.len(),
            open,
            shape: Some(shape),
            record_arrays: layout.record_arrays,
        })
    }
}

fn c_type(ty: DpiType) -> Result<&'static str, String> {
    use DpiType::*;
    Ok(match ty {
        Bit => "svBit",
        Logic => "svLogic",
        Integer {
            width: 8,
            signed: true,
        } => "signed char",
        Integer {
            width: 8,
            signed: false,
        } => "unsigned char",
        Integer {
            width: 16,
            signed: true,
        } => "short",
        Integer {
            width: 16,
            signed: false,
        } => "unsigned short",
        Integer {
            width: 32,
            signed: true,
        } => "int",
        Integer {
            width: 32,
            signed: false,
        } => "unsigned int",
        Integer {
            width: 64,
            signed: true,
        } => "long long",
        Integer {
            width: 64,
            signed: false,
        } => "unsigned long long",
        Integer { width, .. } => return Err(format!("unsupported DPI-C integer width {width}")),
        BitVector { .. } => "svBitVecVal",
        LogicVector { .. } => "svLogicVecVal",
        String => "const char *",
        Chandle => "void *",
        Real => "double",
        Shortreal => "float",
    })
}

impl DataType {
    fn field(&self) -> &'static str {
        if self.by_pointer {
            return "pointer";
        }
        match self.c.as_str() {
            "const char *" => "string",
            "void *" | "svBitVecVal" | "svLogicVecVal" => "pointer",
            "double" => "real",
            "float" => "shortreal",
            _ => "bits",
        }
    }

    fn suffix(&self) -> &'static str {
        match self.c.as_str() {
            "const char *" => "_string",
            "void *" => "_chandle",
            // Keep a scalar bit one bit wide on its way to C. Widening
            // a set bit to signed longint can turn sv_1 into 0xff.
            "svBit" | "svLogic" => "_logic",
            _ => "",
        }
    }

    fn elements(&self, value: &str) -> String {
        if self.open {
            // An open array carries its size in the handle.
            return "0".into();
        }
        if self.record_position.is_some() && self.rank == 0 {
            return "1".into();
        }
        if self.rank == 0 {
            return format!("(($bits({value}) + 31) / 32)");
        }
        // String lengths can change and $bits(string) has no static value.
        let count = (1..=self.rank)
            .map(|d| format!("$size({value}, {d})"))
            .collect::<Vec<_>>()
            .join(" * ");
        if matches!(self.c.as_str(), "svLogicVecVal" | "svBitVecVal") {
            // $bits(value) includes unpacked dimensions, even those hidden
            // in a typedef. Each packed element is padded to whole C words.
            format!("{count} * (($bits({value}) / ({count}) + 31) / 32)")
        } else {
            count
        }
    }

    fn set(&self, sv: &mut String, h: &str, i: usize, value: &str, key: &str, bindings: &Bindings) {
        let prefix = &bindings.sv_prefix;
        let runtime = &bindings.runtime_prefix;
        if self.by_pointer {
            writeln!(
                sv,
                "{runtime}set_{key}_{i}({h}, {}, {value});",
                self.elements(value)
            )
            .unwrap();
            return;
        }
        let value = match self.c.as_str() {
            "float" => format!("$shortrealtobits({value})"),
            "double" => format!("$realtobits({value})"),
            _ => value.to_owned(),
        };
        writeln!(
            sv,
            "{prefix}dpi::{runtime}set{}({h}, {i}, {value});",
            self.suffix()
        )
        .unwrap();
    }

    fn get(&self, sv: &mut String, h: &str, i: usize, value: &str, key: &str, bindings: &Bindings) {
        let prefix = &bindings.sv_prefix;
        let runtime = &bindings.runtime_prefix;
        if self.by_pointer {
            writeln!(
                sv,
                "{runtime}get_{key}_{i}({h}, {}, {value});",
                self.elements(value)
            )
            .unwrap();
            return;
        }
        let expr = format!("{prefix}dpi::{runtime}get{}({h}, {i})", self.suffix());
        let expr = match self.c.as_str() {
            "float" => format!("$bitstoshortreal({expr})"),
            "double" => format!("$bitstoreal({expr})"),
            _ => expr,
        };
        if self.enumeration {
            writeln!(sv, "{value} = {} '({expr});", self.sv).unwrap();
        } else {
            writeln!(sv, "{value} = {expr};").unwrap();
        }
    }
}

impl Subroutine {
    fn count(&self) -> usize {
        self.ports.len() + usize::from(self.result.is_some())
    }

    fn signature(&self) -> String {
        let mut args = self
            .ports
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let ty = &p.ty;
                if ty.open {
                    return format!("const svOpenArrayHandle a{i}");
                }
                // SV3.1a passes a packed argument as an opaque reference
                // to its storage. The reference itself is a pointer (H.14).
                if self.legacy.is_some() {
                    match ty.c.as_str() {
                        "svBitVecVal" => return format!("svBitPackedArrRef a{i}"),
                        "svLogicVecVal" => return format!("svLogicPackedArrRef a{i}"),
                        _ => {}
                    }
                }
                let qualifier =
                    if ty.by_pointer && p.dir == Direction::Input && !ty.c.ends_with('*') {
                        "const "
                    } else {
                        ""
                    };
                let ptr = if ty.by_pointer || p.dir != Direction::Input {
                    "*"
                } else {
                    ""
                };
                format!("{qualifier}{} {ptr}a{i}", ty.c)
            })
            .collect::<Vec<_>>()
            .join(", ");
        if args.is_empty() {
            args.push_str("void");
        }
        let result = if self.task {
            "int"
        } else {
            self.result.as_ref().map_or("void", |t| t.c.as_str())
        };
        format!("{result} {}({args})", self.c)
    }

    // Each helper uses the original SV type and dimensions in the declaring scope.
    // The width is a run-time input so parameterized types remain valid.
    fn vector_helpers(
        &self,
        key: &str,
        mut layouts: Option<&mut RecordLayouts>,
        runtime: &str,
    ) -> (String, String) {
        let mut sv = String::new();
        let mut c = String::new();
        for (i, p) in self
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.ty.by_pointer)
        {
            let ty = &p.ty;
            // A loop can instantiate this helper with a different packed
            // width on each iteration. Use a single open packed prototype
            // and pass just its vector payload to the callback.
            let packed = match ty.c.as_str() {
                "svBitVecVal" => Some("bit []"),
                "svLogicVecVal" => Some("logic []"),
                _ => None,
            }
            .filter(|_| self.generated && !ty.open && ty.rank == 0);
            // An open array with a dynamic actual must retain its size
            // during copy-back (IEEE 1800-2023 7.7).
            let get_dir = if ty.open { "inout" } else { "output" };
            for (op, dir, qualifier) in [("get", get_dir, ""), ("set", "input", "const ")] {
                let name = format!("{runtime}{op}_{key}_{i}");
                if let Some(layouts) = layouts.as_deref_mut()
                    && let Some(shape) = &ty.shape
                    && let Some(record) = shape.structure.as_deref()
                {
                    layouts.insert(
                        name.clone(),
                        shape.abi.aggregate_layout_with_records(
                            &shape.unpacked,
                            Some(record),
                            &ty.record_arrays,
                        ),
                    );
                }
                writeln!(sv, "import \"DPI-C\" function void {name}(input longint h, input int count, {dir} {} data{});", packed.unwrap_or(&ty.sv),ty.dimensions).unwrap();
                let qualifier = if ty.c.ends_with('*') { "" } else { qualifier };
                let h = if ty.c == "h" { "h_" } else { "h" };
                let count = if ty.c == "count" { "count_" } else { "count" };
                let mut copy_strings = String::new();
                if op == "set" {
                    let open = u8::from(ty.open);
                    if ty.c == "const char *" {
                        write!(
                            copy_strings,
                            " copy_strings({h}, {i}, {count}, {open}, sizeof(const char *), 0, 1);"
                        )
                        .unwrap();
                    } else if let Some(shape) = &ty.shape
                        && let Some(record) = &shape.structure
                    {
                        writeln!(
                            c,
                            "_Static_assert(sizeof({}) == {}, \"DPI-C struct size mismatch\");",
                            ty.c, record.bytes
                        )
                        .unwrap();
                        records::copy_strings(
                            &mut copy_strings,
                            &ty.record_arrays,
                            record,
                            i,
                            open,
                            h,
                            count,
                        );
                    }
                }
                if packed.is_some() {
                    writeln!(c, "void {name}(long long {h}, int {count}, svOpenArrayHandle data) {{ (void){count}; {op}_vector({h}, {i}, svGetArrayPtr(data), svSizeOfArray(data)); }}").unwrap();
                } else if ty.open {
                    writeln!(c, "void {name}(long long {h}, int {count}, svOpenArrayHandle data) {{ (void){count}; {op}_array({h}, {i}, data);{copy_strings} }}").unwrap();
                } else {
                    writeln!(c, "void {name}(long long {h}, int {count}, {qualifier}{} *data) {{ {op}_vector({h}, {i}, data, {count}*sizeof(*data));{copy_strings} }}", ty.c).unwrap();
                }
            }
        }
        (sv, c)
    }
}

// A generate region is transparent. Each block inside it owns its own
// declarations, including any exports that share a name with a sibling.
#[derive(Default)]
struct DeclarationGroup {
    items: Vec<BodyItemId>,
    implicit: bool,
}

fn declaration_groups(syntax: &Declarations, items: &[BodyItemId]) -> Vec<DeclarationGroup> {
    let mut groups = vec![DeclarationGroup::default()];
    let mut queue: Vec<_> = items.iter().rev().map(|id| (0, *id, false)).collect();
    while let Some((group, id, body)) = queue.pop() {
        match &syntax.body_item(id).kind {
            BodyItemKind::Block { items, .. } => {
                let next = groups.len();
                groups.push(DeclarationGroup::default());
                queue.extend(items.iter().rev().map(|id| (next, *id, false)));
            }
            BodyItemKind::Region(items) => {
                queue.extend(items.iter().rev().map(|id| (group, *id, false)))
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                queue.extend(otherwise.iter().map(|id| (group, *id, true)));
                queue.push((group, *then_body, true));
            }
            BodyItemKind::Case { arms, .. } => {
                queue.extend(arms.iter().rev().map(|arm| (group, arm.body, true)))
            }
            BodyItemKind::Loop { body, .. } => queue.push((group, *body, true)),
            _ if body => groups.push(DeclarationGroup {
                items: vec![id],
                implicit: true,
            }),
            _ => groups[group].items.push(id),
        }
    }
    groups
}

impl Bindings {
    fn collect(
        &mut self,
        file: usize,
        scopes: &CallbackScopes,
        source: &str,
    ) -> Result<(), String> {
        let prefix = &self.sv_prefix;
        let syntax = scopes.declarations(file);
        let compilation: Vec<_> = syntax
            .source_items
            .iter()
            .filter_map(|item| match item.kind {
                SourceItemKind::Declaration(id) => Some(id),
                SourceItemKind::Unit(_) => None,
            })
            .collect();
        // Nested modules and programs have their own import and export
        // scopes, just like the source units enclosing them (23.4, 24.3).
        let units = scopes.registration_units(file).map_err(|e| e.to_string())?;
        for unit in std::iter::once(None).chain(units.map(Some)) {
            let unit_name = unit.map_or("$unit", |unit| unit.name.spelling.as_str());
            let items = unit.map_or(compilation.as_slice(), |unit| unit.items.as_slice());
            let src = Source {
                syntax,
                text: source,
            };
            for (group_index, group) in declaration_groups(syntax, items).into_iter().enumerate() {
                let DeclarationGroup {
                    items: group,
                    implicit,
                } = group;
                let scope = self.scopes.len();
                let mut types = None;
                let mut import_names = BTreeSet::new();
                for item in &group {
                    let BodyItemKind::Dpi(id) = syntax.body_item(*item).kind else {
                        continue;
                    };
                    let decl = syntax.dpi_declaration(id);
                    let task = decl.kind == DpiKind::Task;
                    let context = decl.property == Some(DpiProperty::Context);
                    let legacy = decl.specifier == "\"DPI\"";
                    let name = &decl.name.spelling;
                    // Check generate membership before recording any linkage or
                    // inserting a registration for this group.
                    let direct = !task && decl.import && !context;
                    if types.is_none()
                        && (group_index != 0
                            || !direct
                            || unit.is_some_and(|unit| scopes.needs_instance_check(file, unit)))
                    {
                        types = match unit {
                            Some(unit) => {
                                scopes.scope(file, unit, (group_index != 0).then_some(*item))
                            }
                            None => scopes.compilation_scope(file).map(Some),
                        }
                        .map_err(|e| e.to_string())?;
                        if types.is_none() {
                            break;
                        }
                    }
                    // A context wrapper replaces its import with an SV
                    // subroutine. Check names before that separates plain
                    // and context imports into different tables (35.5.4).
                    if decl.import && !import_names.insert(decl.name.value()) {
                        return Err(format!("duplicate DPI-C import `{name}` in the same scope"));
                    }
                    let c = c_identifier(decl.c_name.as_ref().unwrap_or(&decl.name).value())?
                        .to_owned();
                    let linkage = Linkage {
                        import: decl.import,
                        kind: decl.kind,
                        property: decl.property,
                        legacy,
                    };
                    if self
                        .linkage
                        .insert(c.clone(), linkage)
                        .is_some_and(|old| old != linkage)
                    {
                        return Err(format!("incompatible DPI-C signatures for {c}"));
                    }
                    // Plain functions and UVM builtins use ordinary imports.
                    if direct {
                        continue;
                    }
                    let types = types.as_mut().unwrap();
                    if types.is_builtin_import(id).map_err(|e| e.to_string())? {
                        continue;
                    }
                    if unit.is_some_and(|u| u.overridable_parameters().next().is_some()) {
                        self.specialized.insert(c.clone());
                    }
                    let range = src.range(decl.tokens);
                    if scope == self.scopes.len() {
                        self.scopes.push(Scope {
                            name: unit_name.to_owned(),
                            package: unit.is_none_or(|u| u.kind == UnitKind::Package),
                            implicit,
                            lexical_adapter: group_index != 0
                                || unit.is_some_and(|u| u.kind == UnitKind::Interface),
                            site: (file, range.start),
                        });
                    }
                    self.dispatcher_site.get_or_insert_with(|| {
                        let Some(unit) = unit else {
                            return (file, range.start, String::new());
                        };
                        // The helper is a package. Even if the first callback
                        // is nested, place it before the enclosing source unit
                        // and copy that unit's time declarations.
                        let owner = syntax
                            .units
                            .iter()
                            .find(|owner| {
                                owner.tokens.start <= unit.tokens.start
                                    && unit.tokens.end <= owner.tokens.end
                            })
                            .unwrap_or(unit);
                        let start = syntax.tokens[owner.tokens.start].origin.spelling.start;
                        let timing = owner
                            .time_declarations
                            .iter()
                            .map(|&id| &source[src.range(syntax.time_declaration(id).tokens)])
                            .collect::<Vec<_>>()
                            .join("\n");
                        (file, start, timing)
                    });
                    let mut ports = Vec::new();
                    let mut direction = Direction::Input;
                    let mut previous = None;
                    let mut type_position = 0;
                    let definition = if decl.import {
                        None
                    } else {
                        Some(
                            group
                                .iter()
                                .filter_map(|id| match syntax.body_item(*id).kind {
                                    BodyItemKind::Subroutine(id) => Some(syntax.subroutine(id)),
                                    _ => None,
                                })
                                .find(|sub| {
                                    sub.name.value() == decl.name.value()
                                        && sub.scope.is_empty()
                                        && !sub.prototype
                                })
                                .ok_or_else(|| format!("unknown DPI-C export {name}"))?,
                        )
                    };
                    let site = definition.map_or(range.start, |sub| {
                        range.start.min(src.range(sub.tokens).start)
                    });
                    // Repeating an inline enum declares a distinct type for
                    // every copy. Share a typedef across the definition,
                    // the wrapper and its temporaries, including the result.
                    let mut bind_type =
                        |types: &mut CallbackScope,
                         ty: Option<TypeId>,
                         dimensions: &[Dimension],
                         port: Option<usize>| {
                            let anonymous = if let Some(data) = ty.map(|id| syntax.data_type(id))
                                && matches!(
                                    data.kind,
                                    DataTypeKind::Enum { .. }
                                        | DataTypeKind::TypeOf(_)
                                        | DataTypeKind::Struct {
                                            packed: false,
                                            union: false,
                                            ..
                                        }
                                ) {
                                let ty_range = src.range(data.tokens);
                                let alias = self
                                    .anonymous
                                    .entry((file, ty_range.start))
                                    .or_insert_with(|| {
                                        let sv =
                                            format!("{prefix}dpi$type_{file}_{}", ty_range.start);
                                        src.anonymous_type(
                                            data,
                                            sv,
                                            site,
                                            definition,
                                            port.is_some(),
                                        )
                                    });
                                alias.site = alias.site.min(site);
                                Some(&*alias)
                            } else {
                                None
                            };
                            src.data_type(types, ty, dimensions, port, anonymous)
                        };
                    let mut add_port = |name: Option<&celox_sv_syntax::Name>,
                                        ty: TypeId,
                                        declared: Option<Direction>,
                                        dimensions: &[Dimension],
                                        constant: bool,
                                        default: Option<celox_sv_syntax::ExprId>|
                     -> Result<(), String> {
                        let data = syntax.data_type(ty);
                        let bare_name = decl.import
                            && name.is_none()
                            && matches!(data.kind, DataTypeKind::Named(_))
                            && types.is_port_name(ty).map_err(|e| e.to_string())?;
                        let omitted = bare_name
                            || matches!(data.kind, DataTypeKind::Implicit)
                                && data.signed.is_none()
                                && data.packed_dimensions.is_empty();
                        // A direction starts a new declaration. A bare port
                        // name has no type token, unlike an implicit type
                        // carrying a sign or dimensions.
                        let explicit = (!bare_name).then_some(ty);
                        let ty = if declared.is_none() && omitted {
                            previous.or(explicit)
                        } else {
                            type_position = ports.len();
                            explicit
                        };
                        direction = declared.unwrap_or(direction);
                        previous = ty;
                        let name = if bare_name {
                            source[src.range(data.tokens)].to_owned()
                        } else {
                            name.map_or_else(
                                || format!("{prefix}arg{}", ports.len()),
                                |n| n.spelling.clone(),
                            )
                        };
                        if constant || direction == Direction::Ref {
                            return Err(format!("unsupported DPI-C callback formal {name}"));
                        }
                        let ty = bind_type(types, ty, dimensions, Some(type_position))?;
                        if ty.open && !decl.import {
                            return Err(format!("unsupported DPI-C callback array {name}"));
                        }
                        ports.push(Port {
                            name: sv_identifier(name),
                            ty,
                            dir: direction,
                            inline_enum: type_position == ports.len()
                                && matches!(data.kind, DataTypeKind::Enum { .. }),
                            default: default.map_or_else(String::new, |id| {
                                let value = &source[src.range(syntax.expression(id).tokens)];
                                // A trailing escaped identifier needs whitespace before the separator.
                                format!(" = {value} ")
                            }),
                        });
                        Ok(())
                    };
                    let result = if let Some(sub) = definition {
                        for p in sub
                            .ports
                            .iter()
                            .flatten()
                            .chain(sub.port_declarations.iter().flat_map(|group| &group.ports))
                        {
                            add_port(
                                p.name.as_ref(),
                                p.data_type,
                                p.direction,
                                &p.dimensions,
                                p.constant,
                                None,
                            )?;
                        }
                        sub.return_type
                    } else {
                        if decl.property == Some(DpiProperty::Pure) {
                            return Err(format!("pure DPI-C task {name}"));
                        }
                        for p in &decl.ports {
                            add_port(
                                p.name.as_ref(),
                                p.data_type,
                                p.direction,
                                &p.dimensions,
                                p.constant,
                                p.default,
                            )?;
                        }
                        decl.return_type
                    };
                    let result = match result {
                        Some(id) if matches!(&syntax.data_type(id).kind, DataTypeKind::Builtin(name) if name == "void") => {
                            None
                        }
                        None if task => None,
                        id => Some(bind_type(types, id, &[], None)?),
                    };
                    if result.as_ref().is_some_and(|ty| ty.by_pointer) {
                        return Err(format!("DPI-C packed array result for {name}"));
                    }
                    let binding = Subroutine {
                        sv: sv_identifier(name.clone()),
                        c,
                        legacy: legacy.then(|| {
                            let token = syntax
                                .token_slice()
                                .range(decl.tokens.range())
                                .find(|t| t.text == "\"DPI\"")
                                .expect("a legacy declaration has a specifier");
                            let span = syntax.sources.invocation(token.origin);
                            let (path, line, byte_column) = syntax.sources.logical_location(span);
                            let text = &syntax.sources.file(span.file).text;
                            let column = text[span.start + 1 - byte_column..span.start]
                                .chars()
                                .count()
                                + 1;
                            (path.to_owned(), line, column)
                        }),
                        scope,
                        generated: group_index != 0,
                        context,
                        ports,
                        task,
                        result,
                    };
                    if decl.import {
                        self.sites.push((file, range));
                        self.imports.push(binding);
                    } else {
                        self.export_sites.push((file, range.end));
                        if self.scopes[scope].lexical_adapter
                            && let Some(unit) = unit
                        {
                            for (owner_file, owner) in scopes.module_owners(file, unit) {
                                let tokens = &scopes.declarations(owner_file).tokens;
                                let offset = tokens[owner.body.end].origin.spelling.start;
                                self.receiver_sites
                                    .push((owner_file, offset, self.exports.len()));
                            }
                        }
                        self.exports.push(binding);
                    }
                }
                let Some(unit) = unit else { continue };
                if scope != self.scopes.len() || unit.external || unit.kind == UnitKind::Package {
                    continue;
                }
                if group_index == 0 {
                    let end = syntax.tokens[unit.body.end].origin.spelling.start;
                    self.unbound_sites.push((file, end..end));
                } else if let Some(item) =
                    group.iter().map(|id| syntax.body_item(*id)).find(|item| {
                        matches!(
                            item.kind,
                            BodyItemKind::Subroutine(_) | BodyItemKind::Dpi(_)
                        )
                    })
                {
                    // H.9.3 also permits looking up the instance scope of an
                    // ordinary SV function. Elaborate the registration in its
                    // block so disabled branches create no scope handles.
                    let mut site = src.range(item.tokens);
                    if !implicit {
                        site.end = site.start;
                    }
                    self.unbound_sites.push((file, site));
                }
            }
        }
        Ok(())
    }

    // Keep a declaration for the frontend's linkage check. The C ABI can
    // agree for vectors with different SystemVerilog bounds.
    // Tasks use a void function here because this prototype is never called.
    fn specialized_prototype(&self, sub: &Subroutine, key: &str, sv: &mut String) {
        let prefix = &self.sv_prefix;
        // The generated C declarations also erase the identity of enum
        // arguments and results. Leave their SV type names in scope so
        // linkage can distinguish separate declarations from aliases.
        if !self.specialized.contains(&sub.c)
            && !sub
                .result
                .iter()
                .chain(sub.ports.iter().map(|port| &port.ty))
                .any(|ty| ty.enumeration)
        {
            return;
        }
        let args = sub
            .ports
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let dir = match p.dir {
                    Direction::Output => "output",
                    Direction::Inout => "inout",
                    _ => "input",
                };
                format!("{dir} {} a{i}{}", p.ty.sv, p.ty.dimensions)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let result = sub.result.as_ref().map_or("void", |ty| ty.sv.as_str());
        writeln!(
            sv,
            r#"import "DPI-C" {} = function {result} {prefix}prototype_{key}({args});"#,
            sub.c
        )
        .unwrap();
    }

    // An interface and its generate blocks can each have a DPI scope.
    // Keep their registration variables distinct when both are visible.
    fn scope_variable(&self, index: usize) -> String {
        format!("{}scope_{index}", self.sv_prefix)
    }

    fn wrapper(&self, index: usize) -> String {
        let runtime = &self.runtime_prefix;
        let prefix = &self.sv_prefix;
        let sub = &self.imports[index];
        let registration = self.scope_variable(sub.scope);
        let mut signature = sub
            .ports
            .iter()
            .map(|p| {
                let dir = match p.dir {
                    Direction::Output => "output",
                    Direction::Inout => "inout",
                    _ => "input",
                };
                // Forward arrays to the DPI get/set helpers. They check
                // fixed lengths before calling C and preserve open bounds.
                let attr = if p.ty.open {
                    "(* celox_dpi_open_array *) "
                } else if p.ty.rank != 0 {
                    "(* celox_dpi_sized_array *) "
                } else if !matches!(p.dir, Direction::Input) {
                    "(* celox_dpi_scalar_output *) "
                } else {
                    ""
                };
                let members = if p.inline_enum {
                    "(* celox_dpi_formal_enum *) "
                } else {
                    ""
                };
                format!(
                    "{attr}{members}{dir} {} {}{}{}",
                    p.ty.sv, p.name, p.ty.dimensions, p.default
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let local = |base: &str| format!("{prefix}{base}");
        let handle = local("handle");
        let request = local("request");
        let result = local("result");
        let caller = if sub.context {
            let file = local("file");
            let line = local("line");
            if !signature.is_empty() {
                signature.push_str(", ");
            }
            write!(
                signature,
                r#"input string {file} = "", (* celox_dpi_caller *) input int {line} = 0"#
            )
            .unwrap();
            format!("{file}, {line}")
        } else {
            r#""", 0"#.to_owned()
        };
        let key = format!("import_{index}");
        let (mut sv, _) = sub.vector_helpers(&key, None, runtime);
        self.specialized_prototype(sub, &key, &mut sv);
        if let Some((path, line, column)) = &sub.legacy {
            writeln!(sv, "\n`line {line} {:?} 0", path.to_string_lossy()).unwrap();
            write!(
                sv,
                "{:width$}(* celox_dpi_legacy *) ",
                "",
                width = column - 1
            )
            .unwrap();
        }
        let kind = if sub.task {
            "task automatic".to_owned()
        } else {
            format!(
                "function automatic {}",
                sub.result.as_ref().map_or("void", |t| t.sv.as_str())
            )
        };
        writeln!(
            sv,
            "{kind} {}({signature});\nlongint {handle}; int {request};",
            sub.sv
        )
        .unwrap();
        if let Some(ty) = &sub.result {
            writeln!(sv, "{} {result};", ty.sv).unwrap();
        }
        let mut setters = String::new();
        for (i, p) in sub.ports.iter().enumerate() {
            if p.dir == Direction::Output && p.ty.rank != 0 && !p.ty.open {
                // An output actual need not have the formal's initial size.
                // Give C a default-initialized array of the declared size.
                let name = format!("{prefix}default_{i}");
                writeln!(sv, "{} {name}{};", p.ty.sv, p.ty.dimensions).unwrap();
                p.ty.set(&mut setters, &handle, i, &name, &key, self);
            } else if p.dir != Direction::Output || p.ty.by_pointer {
                // An output vector needs an allocated C buffer as well.
                p.ty.set(&mut setters, &handle, i, &p.name, &key, self);
            }
        }
        writeln!(
            sv,
            "{handle} = {prefix}dpi::{runtime}begin({index}, {registration}, {caller});"
        )
        .unwrap();
        writeln!(
            sv,
            "if (!{handle}) $fatal(1, \"cannot start DPI-C import {}\");",
            sub.c
        )
        .unwrap();
        sv.push_str(&setters);
        let step = format!("{request} = {prefix}dpi::{runtime}step({handle}, $celox_dpi_ticks);");
        writeln!(sv, "{step}").unwrap();
        if sub.context && !self.exports.is_empty() {
            writeln!(sv, "while ({request} > 0) begin\ncase ({request})").unwrap();
            for (i, export) in self.exports.iter().enumerate() {
                let id = i + 1;
                if export.task && !sub.task {
                    continue;
                }
                let dispatcher = if export.task {
                    "dispatch_task"
                } else {
                    "dispatch_function"
                };
                writeln!(sv, "{id}: {prefix}dpi::{dispatcher}({request}, {handle});").unwrap();
            }
            writeln!(
                sv,
                "default: $fatal(1, \"invalid DPI-C callback scope\");\nendcase\n{step}\nend"
            )
            .unwrap();
        }
        writeln!(sv, "if ({request} < 0) begin\n{prefix}dpi::{runtime}end({handle});\n$fatal(1, \"DPI-C import {} failed\");\nend", sub.c).unwrap();
        for (i, p) in sub
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Input)
        {
            p.ty.get(&mut sv, &handle, i, &p.name, &key, self);
        }
        if let Some(ty) = &sub.result {
            ty.get(&mut sv, &handle, sub.ports.len(), &result, &key, self);
        }
        writeln!(sv, "{prefix}dpi::{runtime}end({handle});").unwrap();
        if sub.result.is_some() {
            writeln!(sv, "return {result};").unwrap();
        }
        sv.push_str(if sub.task { "endtask" } else { "endfunction" });
        sv
    }

    fn dispatcher(&self, timing: &str) -> String {
        let runtime = &self.runtime_prefix;
        let prefix = &self.sv_prefix;
        // Each adapter object carries its declaring instance. The C scope
        // and export number identify it even when svSetScope selects a
        // different instance or another export with the same C name.
        let helpers = SV_HELPERS.replace("celox_dpi_", runtime);
        let mut sv = format!("package {prefix}dpi;\n{timing}\n{helpers}\n");
        for task in [false, true] {
            if !self.exports.iter().any(|e| e.task == task) {
                continue;
            }
            let (kind, ret) = if task {
                ("task", "")
            } else {
                ("function", "void ")
            };
            writeln!(
                sv,
                r#"virtual class callback_{kind};
    pure virtual {kind} {ret}{prefix}invoke(longint {prefix}handle);
endclass
callback_{kind} targets_{kind}[longint];
{kind} automatic {ret}dispatch_{kind}(int request, longint handle);
    longint target = {{{runtime}scope(handle), request}};
    if (!targets_{kind}.exists(target)) $fatal(1, "invalid DPI-C callback scope");
    targets_{kind}[target].{prefix}invoke(handle);
end{kind}"#
            )
            .unwrap();
        }
        sv.push_str("endpackage\n");
        sv
    }

    // Keep the virtual method at module scope. The compiler connects the
    // two marked routines to the active instances in this specialization.
    fn receiver_adapter(&self, index: usize, owner: usize) -> String {
        let id = index + 1;
        let prefix = &self.sv_prefix;
        let (kind, ret) = if self.exports[index].task {
            ("task", "")
        } else {
            ("function", "void ")
        };
        format!(
            r#"
function automatic void {prefix}each$attach{id}((* celox_dpi_instances *) input {prefix}dpi::callback_{kind} receiver);
endfunction
{kind} automatic {ret}{prefix}each$invoke{id}((* celox_dpi_instances *) input longint {prefix}handle);
end{kind}
class {prefix}receiver{owner} extends {prefix}dpi::callback_{kind};
    function new();
        {prefix}each$attach{id}(this);
    endfunction
    virtual {kind} {ret}{prefix}invoke(longint {prefix}handle);
        {prefix}each$invoke{id}({prefix}handle);
    end{kind}
endclass
{prefix}receiver{owner} {prefix}receiver_object{owner} = new;
"#
        )
    }

    fn export_adapter(&self, index: usize) -> String {
        let runtime = &self.runtime_prefix;
        let prefix = &self.sv_prefix;
        // The declarations below can refer to user parameters in their
        // packed and unpacked bounds. Keep those names visible.
        let handle = format!("{prefix}handle");
        let result = format!("{prefix}result");
        let argument = |i: usize| format!("{prefix}value{i}");
        let sub = &self.exports[index];
        let scope = &self.scopes[sub.scope];
        let registration = self.scope_variable(sub.scope);
        let id = index + 1;
        let key = format!("export_{id}");
        let (helpers, _) = sub.vector_helpers(&key, None, runtime);
        let mut sv = format!("\n{helpers}");
        self.specialized_prototype(sub, &key, &mut sv);
        let (kind, ret) = if sub.task {
            ("task", "")
        } else {
            ("function", "void ")
        };
        // Bind local types, genvars and interface members at the declaration.
        // A single adapter can serve multiple instances in the same module.
        if scope.lexical_adapter {
            writeln!(
                sv,
                r#"function automatic void {prefix}attach{id}(input {prefix}dpi::callback_{kind} receiver);
    {prefix}dpi::targets_{kind}[{{{registration}, 32'd{id}}}] = receiver;
endfunction
{kind} automatic {ret}{prefix}invoke{id}(input longint {handle});"#
            )
            .unwrap();
        } else {
            writeln!(sv, "class {prefix}callback{id} extends {prefix}dpi::callback_{kind};\nfunction new(); {prefix}dpi::targets_{kind}[{{{registration}, 32'd{id}}}] = this; endfunction\nvirtual {kind} {ret}{prefix}invoke(longint {handle});").unwrap();
        }
        if let Some(ty) = &sub.result {
            writeln!(sv, "{} {result};", ty.sv).unwrap();
        }
        for (i, p) in sub.ports.iter().enumerate() {
            writeln!(sv, "{} {}{};", p.ty.sv, argument(i), p.ty.dimensions).unwrap();
        }
        if scope.lexical_adapter {
            writeln!(
                sv,
                "if ({prefix}dpi::{runtime}scope({handle}) != {registration}) return;"
            )
            .unwrap();
        }
        for (i, p) in sub
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Output)
        {
            p.ty.get(&mut sv, &handle, i, &argument(i), &key, self);
        }
        let args = (0..sub.ports.len())
            .map(argument)
            .collect::<Vec<_>>()
            .join(", ");
        if sub.result.is_some() {
            write!(sv, "{result} = ").unwrap();
        }
        if scope.package {
            write!(sv, "{}::", sv_identifier(scope.name.clone())).unwrap();
        }
        writeln!(sv, "{}({args});", sub.sv).unwrap();
        for (i, p) in sub
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Input)
        {
            p.ty.set(&mut sv, &handle, i, &argument(i), &key, self);
        }
        if let Some(ty) = &sub.result {
            ty.set(&mut sv, &handle, sub.ports.len(), &result, &key, self);
        }
        writeln!(sv, "end{kind}").unwrap();
        if !scope.lexical_adapter {
            writeln!(
                sv,
                "endclass\n{prefix}callback{id} {prefix}object{id} = new;"
            )
            .unwrap();
        }
        sv
    }

    // The user declarations and the adapter share a translation unit. Private
    // names must not turn an import into a reference to an adapter variable.
    fn private_prefix(&self, header: &str) -> String {
        let mut prefix = String::from("celox_dpi_local_");
        // The header also contains typedefs nested inside each formal.
        while header.contains(&prefix) || self.linkage.keys().any(|name| name.starts_with(&prefix))
        {
            prefix.push('_');
        }
        prefix
    }

    fn glue(&mut self, layouts: &mut RecordLayouts) -> Result<(String, String), String> {
        let mut header = String::from(
            "#pragma once\n#include \"svdpi.h\"\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n",
        );
        records::declare(self, &mut header)?;
        let local = self.private_prefix(&header);
        // Only rename private file-scope symbols that actually conflict.
        // The public declarations and entry points keep their linkage names.
        let mut c = String::from("#include \"sv_dpi.h\"\n");
        let mut restore = String::new();
        for name in PRIVATE_NAMES.split_ascii_whitespace() {
            if self.linkage.contains_key(name) {
                writeln!(c, "#define {name} {local}{name}").unwrap();
                writeln!(restore, "#undef {name}").unwrap();
            }
        }
        if self.runtime_prefix != "celox_dpi_" {
            for name in RUNTIME_FUNCTIONS.split_ascii_whitespace() {
                writeln!(c, "#define celox_dpi_{name} {}{name}", self.runtime_prefix).unwrap();
                writeln!(restore, "#undef celox_dpi_{name}").unwrap();
            }
        }
        c.push_str(RUNTIME);
        c.push_str("static const dpi_signature entries[] = {\n");
        for sub in &self.imports {
            writeln!(
                c,
                " {{ {}, {}, {}, {} }},",
                sub.scope,
                sub.count(),
                u8::from(sub.context),
                u8::from(sub.task)
            )
            .unwrap();
        }
        writeln!(
            c,
            "}};\nstatic const size_t entry_count = {};",
            self.imports.len()
        )
        .unwrap();
        let mut signatures = BTreeMap::new();
        for sub in self.imports.iter().chain(&self.exports) {
            let signature = sub.signature();
            let specialized = self.specialized.contains(&sub.c);
            let dirs: Vec<_> = sub
                .ports
                .iter()
                .map(|port| (port.dir, port.ty.shape.as_ref().filter(|_| !specialized)))
                .collect();
            let proto = (
                signature.clone(),
                dirs,
                sub.task,
                sub.context,
                sub.result.as_ref().and_then(|r| r.shape.as_ref()),
            );
            if signatures
                .insert(&sub.c, proto.clone())
                .is_some_and(|known| known != proto)
            {
                return Err(format!("incompatible DPI-C signatures for {}", sub.c));
            }
            writeln!(header, "{signature};").unwrap();
        }
        header.push_str("#ifdef __cplusplus\n}\n#endif\n");
        let mut exports = BTreeMap::<&str, Vec<(usize, &Subroutine)>>::new();
        for (i, sub) in self.exports.iter().enumerate() {
            exports.entry(&sub.c).or_default().push((i + 1, sub));
            c.push_str(
                &sub.vector_helpers(
                    &format!("export_{}", i + 1),
                    Some(layouts),
                    &self.runtime_prefix,
                )
                .1,
            );
        }
        for (id, sub) in self.imports.iter().enumerate() {
            c.push_str(
                &sub.vector_helpers(&format!("import_{id}"), Some(layouts), &self.runtime_prefix)
                    .1,
            );
        }
        c.push_str(&restore);
        let private = |name: &str| {
            if self.linkage.contains_key(name) {
                format!("{local}{name}")
            } else {
                name.to_owned()
            }
        };
        let scope = private("dpi_scope");
        let value = private("dpi_value");
        let callback = private("dpi_callback");
        let invoke = private("dpi_invoke");
        let invocation = private("dpi_invocation");
        let copy_string = private("dpi_copy_string");
        for variants in exports.into_values() {
            let sub = variants[0].1;
            writeln!(
                c,
                "{} {{\n int request = -1;\n {scope} *s = svGetScope();",
                sub.signature()
            )
            .unwrap();
            for (id, variant) in variants {
                writeln!(
                    c,
                    " if (s && s->declaration == {}) request = {id};",
                    variant.scope
                )
                .unwrap();
            }
            writeln!(c, " {value} values[{}] = {{0}};", sub.count().max(1)).unwrap();
            for (i, p) in sub.ports.iter().enumerate() {
                if p.ty.by_pointer {
                    writeln!(c, " values[{i}].pointer = (void *)a{i};").unwrap();
                } else if p.dir != Direction::Output {
                    let deref = if p.dir == Direction::Input { "" } else { "*" };
                    writeln!(c, " values[{i}].{} = {deref}a{i};", p.ty.field()).unwrap();
                }
            }
            let failed = if sub.task {
                " 1"
            } else if sub.result.is_some() {
                " 0"
            } else {
                ""
            };
            writeln!(
                c,
                " if ({callback}(request, {}, values, {})) return{failed};",
                u8::from(sub.task),
                sub.count()
            )
            .unwrap();
            for (i, p) in sub
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.dir != Direction::Input && !p.ty.by_pointer)
            {
                writeln!(c, " *a{i} = values[{i}].{};", p.ty.field()).unwrap();
            }
            if sub.task {
                c.push_str(" return 0;\n");
            }
            if let Some(ty) = &sub.result {
                writeln!(c, " return values[{}].{};", sub.ports.len(), ty.field()).unwrap();
            }
            c.push_str("}\n");
        }
        writeln!(
            c,
            "static int {invoke}({invocation} *{local}call) {{\n switch ({local}call->entry) {{"
        )
        .unwrap();
        for (id, sub) in self.imports.iter().enumerate() {
            writeln!(
                c,
                " case {id}: {{\n#pragma weak {}\n if (!{}) return -1;",
                sub.c, sub.c
            )
            .unwrap();
            for (i, p) in sub.ports.iter().enumerate() {
                let ptr = if p.ty.by_pointer && !p.ty.open {
                    "*"
                } else {
                    ""
                };
                let c_type = if p.ty.open {
                    "svOpenArrayHandle"
                } else {
                    p.ty.c.as_str()
                };
                writeln!(
                    c,
                    " {} {ptr}{local}a{i} = {local}call->arguments[{i}].{};",
                    c_type,
                    p.ty.field()
                )
                .unwrap();
            }
            let args = sub
                .ports
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let ptr = if p.dir == Direction::Input || p.ty.by_pointer {
                        ""
                    } else {
                        "&"
                    };
                    format!("{ptr}{local}a{i}")
                })
                .collect::<Vec<_>>()
                .join(", ");
            if sub.task {
                write!(c, " int {local}status = ").unwrap();
            }
            if let Some(ty) = &sub.result {
                write!(c, " {} {local}result = ", ty.c).unwrap();
            }
            writeln!(c, "{}({args});", sub.c).unwrap();
            let mut store = |i, ty: &DataType, expr: String| {
                let expr = if ty.field() == "string" {
                    format!("{copy_string}({local}call, {expr})")
                } else {
                    expr
                };
                writeln!(c, " {local}call->arguments[{i}].{} = {expr};", ty.field()).unwrap();
            };
            for (i, p) in sub
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.dir != Direction::Input && !p.ty.by_pointer)
            {
                store(i, &p.ty, format!("{local}a{i}"));
            }
            if let Some(ty) = &sub.result {
                store(sub.ports.len(), ty, format!("{local}result"));
            }
            if sub.task {
                writeln!(c, " return {local}status;").unwrap();
            } else {
                c.push_str(" return 0;\n");
            }
            c.push_str(" }\n");
        }
        c.push_str(" default: return -1;\n }\n}\n");
        Ok((header, c))
    }
}

fn run_compiler(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|err| {
        format!(
            "cannot run {}: {err}",
            command.get_program().to_string_lossy()
        )
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// Binary signature of the deprecated SV3.1a `svPutPartSelectLogic`
/// function. All models in one simulation must use the same signature.
/// A four-state word cannot reliably be distinguished from a pointer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
pub enum DpiLogicPartSelectAbi {
    /// Pass a pointer to the word, as in Verilator's `svdpi.h`.
    #[default]
    Pointer,
    /// Pass the word by value (IEEE 1800-2023 H.14.2 and Annex I).
    Value,
}

/// Settings used when generating DPI-C adapters. Match the top modules
/// and parameter values supplied to the simulation builder.
#[derive(Debug, Clone, Default)]
pub struct DpiSourceOptions {
    /// The ABI for the second argument of `svPutPartSelectLogic`.
    pub logic_part_select: DpiLogicPartSelectAbi,
    /// SystemVerilog top modules or one configuration (e.g. `Run:config`).
    /// An empty list includes all source roots.
    pub tops: Vec<String>,
    /// Overrides for a single top, using the SV literals accepted by
    /// [`crate::SimulatorBuilder::param_literal`].
    pub parameters: BTreeMap<String, String>,
}

/// Prepared DPI-C sources and callbacks for a SystemVerilog design.
/// Use [`crate::SimulatorBuilder::dpi_sources`] to link each simulation.
#[derive(Debug, Default)]
pub struct DpiSources {
    runtime_prefix: String,
    record_layouts: Arc<RecordLayouts>,
    dir: Option<tempfile::TempDir>,
    libraries: Vec<PathBuf>,
    logic_part_select: DpiLogicPartSelectAbi,
}

impl DpiSources {
    /// Generate wrappers in the supplied preprocessed SV sources and compile
    /// trusted C and C++ sources with the host compilers. C++ implementations
    /// must use C linkage for the DPI entry points. Pass the rewritten SV to
    /// [`crate::Simulation::from_sv_sources`]. Compilation needs POSIX threads.
    /// On Linux, precompiled shared libraries can also call exported SV code.
    pub fn prepare(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
        libraries: &[PathBuf],
    ) -> Result<Self, super::DpiError> {
        Self::prepare_with_logic_part_select_abi(
            sources,
            native,
            includes,
            libraries,
            DpiLogicPartSelectAbi::Pointer,
        )
    }

    /// Like [`Self::prepare`], with an explicit ABI for the second argument
    /// of `svPutPartSelectLogic`. Select [`DpiLogicPartSelectAbi::Value`] for
    /// a precompiled Linux model using the signature from IEEE 1800-2023.
    /// This also sets the declaration in the generated `svdpi.h` for C
    /// and C++ sources. The default ABI is [`DpiLogicPartSelectAbi::Pointer`].
    pub fn prepare_with_logic_part_select_abi(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
        libraries: &[PathBuf],
        logic_part_select: DpiLogicPartSelectAbi,
    ) -> Result<Self, super::DpiError> {
        Self::prepare_with_options(
            sources,
            native,
            includes,
            libraries,
            &DpiSourceOptions {
                logic_part_select,
                ..Default::default()
            },
        )
    }

    /// Like [`Self::prepare`], with explicit settings for the C ABI and
    /// the SystemVerilog instances that supply callback types and bounds.
    ///
    /// ```no_run
    /// # fn link(mut sources: Vec<(String, std::path::PathBuf)>, model_c: std::path::PathBuf)
    /// # -> Result<(), Box<dyn std::error::Error>> {
    /// let options = celox::DpiSourceOptions {
    ///     tops: vec!["Top".into()],
    ///     parameters: [("N".into(), "3".into())].into(),
    ///     ..Default::default()
    /// };
    /// let model = celox::DpiSources::prepare_with_options(
    ///     &mut sources, &[model_c], &[], &[], &options,
    /// )?;
    /// let files = sources.iter().map(|(sv, path)| (sv.as_str(), path.as_path())).collect();
    /// let builder = celox::Simulation::from_sv_sources(files, "Top").param_literal("N", "3");
    /// // SAFETY: the trusted model matches the declarations for this value of N.
    /// let mut sim = unsafe { builder.dpi_sources(&model)? }.build()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn prepare_with_options(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
        libraries: &[PathBuf],
        options: &DpiSourceOptions,
    ) -> Result<Self, super::DpiError> {
        let logic_part_select = options.logic_part_select;
        if logic_part_select == DpiLogicPartSelectAbi::Value
            && !libraries.is_empty()
            && !cfg!(target_os = "linux")
        {
            return Err(super::DpiError::Sources(
                "svPutPartSelectLogic by value in precompiled libraries requires Linux".into(),
            ));
        }
        // Runtime functions and vector helpers are imports too. Their
        // names must be free in both the SV and C namespaces, including
        // explicit linkage names and imports that need no wrapper.
        let mut runtime_prefix = String::from("celox_dpi_");
        let mut index = 0;
        while sources
            .iter()
            .any(|(text, _)| text.contains(&runtime_prefix))
        {
            runtime_prefix = format!("celox_dpi_{index}_");
            index += 1;
        }
        let mut layouts = RecordLayouts::new();
        let dir = Self::compile(
            sources,
            native,
            includes,
            libraries,
            options,
            &mut layouts,
            &runtime_prefix,
        )
        .map_err(super::DpiError::Sources)?;
        Ok(Self {
            runtime_prefix,
            record_layouts: Arc::new(layouts),
            dir,
            libraries: libraries.to_vec(),
            logic_part_select,
        })
    }

    pub(super) fn standalone_libraries(&self) -> &[PathBuf] {
        // A by-value library is always linked with its matching implementation.
        // Never reopen it in the process-wide pointer-ABI library cache.
        match self.logic_part_select {
            DpiLogicPartSelectAbi::Pointer => &self.libraries,
            DpiLogicPartSelectAbi::Value => &[],
        }
    }

    fn compile(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
        libraries: &[PathBuf],
        options: &DpiSourceOptions,
        layouts: &mut RecordLayouts,
        runtime: &str,
    ) -> Result<Option<tempfile::TempDir>, String> {
        let logic_part_select = options.logic_part_select;
        if native.is_empty() && (libraries.is_empty() || !cfg!(target_os = "linux")) {
            return Ok(None);
        }
        // Wrappers share a scope with user declarations. Their temporaries
        // must also avoid formals and the implicit function return variable.
        // Check the preprocessed text so escaped names count as well.
        let mut sv_prefix = String::from("celox$");
        while sources.iter().any(|(text, _)| text.contains(&sv_prefix)) {
            sv_prefix.insert(0, '_');
        }
        let mut bindings = Bindings {
            sv_prefix,
            runtime_prefix: runtime.to_owned(),
            ..Bindings::default()
        };
        let scopes = sources
            .iter()
            .any(|(text, _)| text.contains("\"DPI-C\"") || text.contains("\"DPI\""))
            .then(|| {
                let tops: Vec<_> = options.tops.iter().map(String::as_str).collect();
                let mut parameters = Vec::new();
                for (name, literal) in &options.parameters {
                    let value = celox_sv_analyzer::typecheck::parse_parameter_literal(literal)
                        .ok_or_else(|| format!("invalid SV parameter literal `{literal}`"))?;
                    parameters.push((name.clone(), value));
                }
                CallbackScopes::parse_for_design(sources, &tops, &parameters)
                    .map_err(|e| e.to_string())
            })
            .transpose()?;
        if let Some(scopes) = &scopes {
            for (file, (text, _)) in sources.iter().enumerate() {
                bindings.collect(file, scopes, text)?;
            }
        }
        // Ordinary imports normally need no wrappers. A by-value model
        // needs its own svdpi.c even when there are no SV callbacks.
        if native.is_empty()
            && bindings.imports.is_empty()
            && logic_part_select == DpiLogicPartSelectAbi::Pointer
        {
            return Ok(None);
        }
        let (header, c) = bindings.glue(layouts)?;
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let write = |name: &str, text: String| {
            std::fs::write(dir.path().join(name), text).map_err(|e| e.to_string())
        };
        write("svdpi.h", include_str!("sources/svdpi.h").to_owned())?;
        write(
            "svdpi_src.h",
            include_str!("sources/svdpi_src.h").to_owned(),
        )?;
        write(
            "celox_dpi_array.h",
            include_str!("sources/celox_dpi_array.h").to_owned(),
        )?;
        write("svdpi.c", include_str!("sources/svdpi.c").to_owned())?;
        write("sv_dpi.h", header)?;
        write("celox_dpi.c", c)?;
        let inputs = [dir.path().join("celox_dpi.c"), dir.path().join("svdpi.c")]
            .into_iter()
            .map(Ok)
            .chain(native.iter().map(std::fs::canonicalize))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| err.to_string())?;
        let cxx = inputs.iter().any(|path| {
            matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("cc" | "cpp" | "cxx" | "C")
            )
        });
        let compiler = |driver| {
            let mut command = Command::new(driver);
            command.args(["-fPIC", "-pthread", "-I"]).arg(dir.path());
            if logic_part_select == DpiLogicPartSelectAbi::Value {
                command.arg("-DCELOX_DPI_LOGIC_PART_SELECT_BY_VALUE");
            }
            for inc in includes {
                command.arg("-I").arg(inc);
            }
            command
        };
        // The C++ driver supplies the appropriate standard library. It
        // can also treat .c inputs as C++, so compile the C glue and any
        // user C files separately in a mixed-language build.
        let mut cc = compiler(if cxx { "c++" } else { "cc" });
        if !cxx {
            cc.arg("-std=gnu11");
        }
        cc.arg("-shared");
        // The process can already export an unrelated function with the
        // same C name (for example glibc's step). Calls from the model to
        // functions defined in this shared object must stay in this instance.
        if cfg!(target_os = "linux") {
            cc.arg("-Wl,-Bsymbolic-functions");
            // GCC can give template statics and inline locals GNU unique
            // linkage, which joins their storage across RTLD_LOCAL copies
            // of the model. Clang does not need or accept this option.
            if cxx
                && compiler("c++")
                    .args(["-fno-gnu-unique", "-x", "c++", "-fsyntax-only", "-"])
                    .output()
                    .is_ok_and(|probe| probe.status.success())
            {
                cc.arg("-fno-gnu-unique");
            }
        }
        for (index, path) in inputs.into_iter().enumerate() {
            if cxx && path.extension().is_some_and(|ext| ext == "c") {
                let object = dir.path().join(format!("source_{index}.o"));
                run_compiler(
                    compiler("cc")
                        .args(["-std=gnu11", "-c"])
                        .arg(path)
                        .arg("-o")
                        .arg(&object),
                )?;
                cc.arg(object);
            } else {
                cc.arg(path);
            }
        }
        // On ELF systems the model and generated exports must be in a
        // common loader group. Keep even weakly referenced task imports.
        if cfg!(target_os = "linux") && !libraries.is_empty() {
            cc.arg("-Wl,--no-as-needed");
            for library in libraries {
                let path = library.canonicalize().map_err(|err| {
                    format!("cannot load DPI-C library `{}`: {err}", library.display())
                })?;
                if let Some(parent) = path.parent() {
                    cc.arg("-Xlinker").arg("-rpath").arg("-Xlinker").arg(parent);
                }
                cc.arg(path);
            }
        }
        run_compiler(cc.arg("-o").arg(dir.path().join("dpi.so")))?;
        let prefix = &bindings.sv_prefix;
        let mut edits = Vec::new();
        for (id, (file, range)) in bindings.sites.iter().enumerate() {
            let mut wrapper = bindings.wrapper(id);
            if bindings.scopes[bindings.imports[id].scope].implicit {
                wrapper.push_str("\nend\n");
            }
            edits.push((*file, range.clone(), wrapper));
        }
        for (id, &(file, offset)) in bindings.export_sites.iter().enumerate() {
            edits.push((file, offset..offset, bindings.export_adapter(id)));
        }
        for (owner, &(file, offset, index)) in bindings.receiver_sites.iter().enumerate() {
            edits.push((
                file,
                offset..offset,
                bindings.receiver_adapter(index, owner),
            ));
        }
        // svGetScopeFromName can also select instances with no import
        // or export. They have no C entry or export dispatch number.
        if bindings.imports.iter().any(|s| s.context) {
            for (index, &(file, ref site)) in bindings.unbound_sites.iter().enumerate() {
                let offset = site.start;
                let begin = if site.is_empty() {
                    ""
                } else {
                    edits.push((file, site.end..site.end, "\nend\n".to_owned()));
                    "begin"
                };
                let registration = format!(
                    r#"{begin}
int {prefix}registered_{index} = {prefix}dpi::{runtime}register(-1, $sformatf("%m"), $timeunit(), $timeprecision(), $timeprecision($root));
"#
                );
                edits.push((file, offset..offset, registration));
            }
        }
        // For a compilation-unit declaration these insertions can share
        // an offset. Place the helper package before its first use.
        if let Some((file, offset, ref timing)) = bindings.dispatcher_site {
            edits.push((file, offset..offset, bindings.dispatcher(timing)));
        }
        let multiple_units = bindings
            .scopes
            .iter()
            .filter(|s| s.name == "$unit")
            .nth(1)
            .is_some();
        for (index, scope) in bindings.scopes.iter().enumerate() {
            let (file, offset) = scope.site;
            let name = if multiple_units && scope.name == "$unit" {
                format!(r#""$unit[{file}]""#)
            } else if scope.package {
                format!("{:?}", scope.name)
            } else {
                r#"$sformatf("%m")"#.to_owned()
            };
            // A single-item generate body must enclose the registration,
            // helper declarations and replacement wrapper together.
            let begin = if scope.implicit { "begin\n" } else { "" };
            let variable = bindings.scope_variable(index);
            let registration = format!(
                "{begin}int {variable} = {prefix}dpi::{runtime}register({index}, {name}, $timeunit(), $timeprecision(), $timeprecision($root));\n"
            );
            edits.push((file, offset..offset, registration));
        }
        for ((file, start), alias) in bindings.anonymous {
            let original = &sources[file].0[start..alias.end];
            let declaration = if alias.formal_enum {
                // Keep only the type visible to the adapters. Unrelated
                // subroutines may use the same names for their members.
                format!("typedef type({original}) {};\n", alias.sv)
            } else {
                format!("typedef {original} {};\n", alias.sv)
            };
            if let Some(at) = alias.marker {
                edits.push((file, at..at, "(* celox_dpi_formal_enum *) ".into()));
            }
            edits.push((file, alias.site..alias.site, declaration));
            if alias.exported {
                // The removed type may itself contain a line mapping. Restore
                // the logical location at the next token, as for other edits.
                edits.push((file, start..alias.end, alias.sv));
            }
        }
        if let Some(scopes) = &scopes {
            // Resume the original logical location after each insertion,
            // including edits inside a file remapped by a `line directive.
            for (file, range, replacement) in &mut edits {
                let syntax = scopes.declarations(*file);
                let mut after = syntax.tokens[0].origin.spelling;
                after.start = range.end;
                after.end = range.end;
                let (path, line, _) = syntax.sources.logical_location(after);
                writeln!(replacement, "\n`line {line} {:?} 0", path.to_string_lossy()).unwrap();
            }
        }
        edits.sort_by_key(|(file, range, _)| (*file, range.start, range.end));
        for (file, range, replacement) in edits.into_iter().rev() {
            sources[file].0.replace_range(range, &replacement);
        }
        Ok(Some(dir))
    }

    /// Use a separate shared object per instance, just as separate simulator
    /// processes give each test its own C globals and workers.
    pub(super) unsafe fn instance(&self) -> Result<Option<Instance>, super::DpiError> {
        let Some(compiled) = &self.dir else {
            return Ok(None);
        };
        let err = |e: std::io::Error| super::DpiError::Sources(e.to_string());
        let dir = tempfile::tempdir().map_err(err)?;
        let path = dir.path().join("dpi.so");
        std::fs::copy(compiled.path().join("dpi.so"), &path).map_err(err)?;
        // SAFETY: the caller trusts the supplied sources and libraries.
        let library = unsafe { self.load_instance(&path) }.map_err(super::DpiError::Sources)?;
        let symbol = |name: &str| format!("{}{name}", self.runtime_prefix);
        // SAFETY: runtime.c defines this function with this signature.
        let cleanup =
            *unsafe { library.get::<unsafe extern "C" fn()>(symbol("cleanup").as_bytes()) }
                .map_err(|e| super::DpiError::Sources(e.to_string()))?;
        // SAFETY: runtime.c defines the no-argument int query.
        let has_calls = *unsafe {
            library.get::<unsafe extern "C" fn() -> i32>(symbol("has_calls").as_bytes())
        }
        .map_err(|e| super::DpiError::Sources(e.to_string()))?;
        // SAFETY: the private runtime takes a size_t process ID.
        let set_process = *unsafe {
            library.get::<unsafe extern "C" fn(usize)>(symbol("set_process").as_bytes())
        }
        .map_err(|e| super::DpiError::Sources(e.to_string()))?;
        // SAFETY: runtime.c takes a size_t ID and returns a uint64_t token.
        let current_call = *unsafe {
            library.get::<unsafe extern "C" fn(usize) -> u64>(symbol("current_call").as_bytes())
        }
        .map_err(|e| super::DpiError::Sources(e.to_string()))?;
        // SAFETY: runtime.c takes a size_t ID, uint64_t token and tick count,
        // returning an int cancellation status.
        let disable_process = *unsafe {
            library.get::<unsafe extern "C" fn(usize, u64, u64) -> i32>(
                symbol("disable_process").as_bytes(),
            )
        }
        .map_err(|e| super::DpiError::Sources(e.to_string()))?;
        Ok(Some(Instance {
            has_calls,
            set_process,
            current_call,
            disable_process,
            record_layouts: self.record_layouts.clone(),
            library,
            _dir: dir,
            cleanup,
        }))
    }

    unsafe fn load_instance(&self, path: &std::path::Path) -> Result<libloading::Library, String> {
        // A private wrapper alone cannot isolate DT_NEEDED dependencies.
        // If the loader reuses a model, its callbacks still point at the
        // first wrapper. Put the whole group in a fresh namespace instead.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if !self.libraries.is_empty() {
            use std::ffi::{CStr, CString};
            use std::os::unix::ffi::OsStrExt;

            let path = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
            // SAFETY: the caller trusts the model and its initializers. The
            // NUL-terminated path remains alive throughout the call.
            let handle = unsafe {
                libc::dlmopen(
                    libc::LM_ID_NEWLM,
                    path.as_ptr(),
                    libc::RTLD_NOW | libc::RTLD_LOCAL,
                )
            };
            if handle.is_null() {
                // SAFETY: read this thread's loader error before any other
                // loader operation can invalidate the message.
                let error = unsafe { libc::dlerror() };
                if error.is_null() {
                    return Err("cannot create a private DPI-C loader namespace".into());
                }
                // SAFETY: a non-null dlerror result is NUL-terminated.
                return Err(unsafe { CStr::from_ptr(error) }
                    .to_string_lossy()
                    .into_owned());
            }
            // SAFETY: transfer the one owned dlmopen reference to libloading,
            // which releases it with dlclose after the instance is cleaned up.
            return Ok(unsafe { libloading::os::unix::Library::from_raw(handle) }.into());
        }
        // SAFETY: the caller trusts the supplied sources and libraries.
        unsafe { super::open_library(path) }.map_err(|e| e.to_string())
    }
}

#[derive(Debug)]
pub(crate) struct Instance {
    has_calls: unsafe extern "C" fn() -> i32,
    set_process: unsafe extern "C" fn(usize),
    current_call: unsafe extern "C" fn(usize) -> u64,
    disable_process: unsafe extern "C" fn(usize, u64, u64) -> i32,
    record_layouts: Arc<RecordLayouts>,
    library: libloading::Library,
    _dir: tempfile::TempDir,
    cleanup: unsafe extern "C" fn(),
}

impl Instance {
    pub(crate) fn has_calls(&self) -> bool {
        // SAFETY: the scheduler queries the instance on its owning thread.
        unsafe { (self.has_calls)() != 0 }
    }

    pub(crate) fn set_process(&self, process: Option<usize>) {
        // SAFETY: the hook belongs to this live runtime. SIZE_MAX marks
        // execution outside a process kernel.
        unsafe { (self.set_process)(process.unwrap_or(usize::MAX)) }
    }

    pub(crate) fn current_call(&self, process: usize) -> u64 {
        // SAFETY: the scheduler owns this runtime's active calls.
        unsafe { (self.current_call)(process) }
    }

    pub(crate) fn disable_process(
        &self,
        process: usize,
        keep: u64,
        now: u64,
    ) -> Result<(), &'static str> {
        // SAFETY: as above. Only the scheduler cancels suspended calls.
        match unsafe { (self.disable_process)(process, keep, now) } {
            0 => Ok(()),
            2 => Err("DPI-C import called an export after disable"),
            _ => Err("DPI-C import did not acknowledge disable"),
        }
    }

    pub(super) fn check_layout(
        &self,
        function: &celox_design::ExternFunction,
    ) -> Result<(), super::DpiError> {
        let Some(expected) = self.record_layouts.get(&function.name) else {
            return Ok(());
        };
        // Both set and get helpers take (handle, count, data). Their C
        // memcpy uses the prepared record stride; reject a different SV
        // layout before either helper can be called.
        if matches!(function.signature.arguments.get(2),
            Some(celox_design::ExternType::Aggregate { layout, .. }) if layout == expected
        ) {
            return Ok(());
        }
        Err(super::DpiError::Sources(format!(
            "DPI-C record layout changed after preparation for `{}`",
            function.name
        )))
    }

    pub(super) fn address(&self, name: &str) -> Option<usize> {
        // SAFETY: the symbol is only read as an address. The caller of
        // dpi_sources guarantees that its signature matches the import.
        let symbol = unsafe { self.library.get::<unsafe extern "C" fn()>(name.as_bytes()) };
        symbol.ok().map(|symbol| *symbol as usize)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the library remains loaded while this object is alive. The
        // simulation has stopped; release workers parked inside exported tasks.
        unsafe { (self.cleanup)() }
    }
}
