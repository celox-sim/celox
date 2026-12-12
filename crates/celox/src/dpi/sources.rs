//! Bind DPI-C context imports and tasks to native C sources. An import drives
//! a suspended C invocation and dispatches each callback as an ordinary SV
//! subroutine, so timing controls run in the scheduler and output arguments
//! copy back on return (IEEE 1800-2023 35.5.1.5, 35.7 and 35.8).
use std::{collections::BTreeMap, fmt::Write as _, ops::Range, path::PathBuf, process::Command};

use celox_sv_syntax::{
    BodyItemKind, DataTypeKind, Declarations, Dimension, DimensionKind, Direction, DpiKind,
    DpiProperty, TokenRange, TypeAliasTarget, TypeId, Unit, UnitKind,
};

const RUNTIME: &str = include_str!("sources/runtime.c");
const SV_HELPERS: &str = r#"
import "DPI-C" function int celox_dpi_register(int declaration, string path, int units, int prec, int global_prec);
import "DPI-C" function longint celox_dpi_begin(int entry, int inst);
import "DPI-C" function int celox_dpi_step(longint handle, longint now, int units);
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

// A disable of the importing process skips the remainder of the SV wrapper.
// Observe it from a separate process so the suspended C worker can unwind
// and acknowledge the disable (IEEE 1800-2023 35.9).
const SV_MONITOR: &str = r#"
import "DPI-C" function int celox_dpi_disable(longint handle);
class invocation;
    process owner;
    longint handle;
    bit done;
    function new(process p, longint h);
        owner = p;
        handle = h;
    endfunction
    task observe();
        process p = owner;
        fork p.await(); wait (done); join_any
        disable fork;
        if (!done && celox_dpi_disable(handle) != 0)
            $fatal(1, "DPI-C import did not acknowledge disable");
    endtask
endclass
mailbox #(invocation) active = new();
bit monitoring;
task automatic monitor();
    if (monitoring) return;
    monitoring = 1;
    forever begin
        invocation w;
        active.get(w);
        fork
            automatic invocation copy = w;
            copy.observe();
        join_none
    end
endtask
"#;

#[derive(Default)]
struct DataType {
    // Named unpacked structs require a C declaration in sv_dpi.h.
    record: Option<String>,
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
}

struct Subroutine {
    sv: String,
    c: String,
    scope: usize,
    context: bool,
    task: bool,
    result: Option<DataType>,
    ports: Vec<Port>,
}

struct Scope {
    name: String,
    package: bool,
    site: (usize, usize),
}

#[derive(Default)]
struct Bindings {
    scopes: Vec<Scope>,
    imports: Vec<Subroutine>,
    exports: Vec<Subroutine>,
    // The native declaration being replaced, in its preprocessed SV file.
    sites: Vec<(usize, Range<usize>)>,
    export_sites: Vec<(usize, usize)>,
    // Insert the dispatcher in the same time scope as the first bound unit.
    dispatcher_site: Option<(usize, usize, String)>,
    monitor_sites: Vec<(usize, usize)>,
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
    unit: &'a Unit,
    text: &'a str,
}

impl Source<'_> {
    fn range(&self, tokens: TokenRange) -> Range<usize> {
        self.syntax.tokens[tokens.start].origin.spelling.start
            ..self.syntax.tokens[tokens.end - 1].origin.spelling.end
    }

    fn data_type(&self, id: TypeId) -> Result<DataType, String> {
        self.resolve(id, &mut Vec::new())
    }

    fn resolve(&self, id: TypeId, stack: &mut Vec<TypeId>) -> Result<DataType, String> {
        if stack.contains(&id) {
            return Err("recursive DPI-C callback type".into());
        }
        stack.push(id);
        let ty = self.syntax.data_type(id);
        let sv = if ty.tokens.start == ty.tokens.end {
            "logic".to_owned()
        } else {
            self.text[self.range(ty.tokens)].to_owned()
        };
        let mut base = ty;
        let mut packed = false;
        let mut open = false;
        // Follow simple typedefs declared in this scope. Keep the authored
        // type in SV for the width, but any link in the chain can turn a
        // scalar into a vector in the C ABI. Include the final type too.
        for _ in 0..=self.unit.type_aliases.len() {
            packed |= !base.packed_dimensions.is_empty();
            open |= base
                .packed_dimensions
                .iter()
                .any(|d| matches!(d.kind, DimensionKind::Unsized));
            let DataTypeKind::Named(parts) = &base.kind else {
                break;
            };
            let [part] = parts.as_slice() else { break };
            let Some(alias) = self
                .unit
                .type_aliases
                .iter()
                .map(|&id| self.syntax.type_alias(id))
                .find(|alias| {
                    alias.name.spelling == part.name.spelling && alias.dimensions.is_empty()
                })
            else {
                break;
            };
            let TypeAliasTarget::DataType(id) = alias.target else {
                break;
            };
            base = self.syntax.data_type(id);
        }
        let mut enumeration = false;
        let kind = match &base.kind {
            DataTypeKind::Enum { base: repr, .. } => {
                enumeration = true;
                if let Some(repr) = repr {
                    let mut underlying = self.resolve(*repr, stack)?;
                    if !packed {
                        underlying.sv = sv;
                        underlying.enumeration = true;
                        stack.pop();
                        return Ok(underlying);
                    }
                    // The base determines the state space of each element,
                    // but the outer packed array always uses a vector ABI.
                    if underlying.is_four_state() {
                        "logic"
                    } else {
                        "bit"
                    }
                } else if packed {
                    // An enum without an explicit base has type int.
                    "bit"
                } else {
                    "int"
                }
            }
            DataTypeKind::Struct {
                fields,
                packed: is_packed,
                union,
                tagged: false,
                ..
            } => {
                let mut four_state = false;
                let mut body = String::new();
                for field in fields {
                    let member = self.resolve(field.data_type, stack)?;
                    four_state |= member.is_four_state();
                    if !is_packed {
                        // Only inline, fixed-size scalar members can be
                        // copied without a secondary buffer or a bound.
                        if *union
                            || member.by_pointer
                            || !field.dimensions.is_empty()
                            || member.c == "const char *"
                        {
                            return Err(format!("unsupported DPI-C callback field in {sv}"));
                        }
                        writeln!(
                            body,
                            "    {} {};",
                            member.c,
                            c_identifier(field.name.value())?
                        )
                        .unwrap();
                    }
                }
                if !is_packed {
                    let c = c_identifier(sv.trim())?.to_owned();
                    stack.pop();
                    return Ok(DataType {
                        record: Some(format!("typedef struct {{\n{body}}} {c};\n")),
                        sv,
                        c,
                        by_pointer: true,
                        ..Default::default()
                    });
                }
                packed = true;
                if four_state { "logic" } else { "bit" }
            }
            DataTypeKind::Builtin(kind) => kind.as_str(),
            DataTypeKind::Implicit => "logic",
            _ => return Err(format!("unsupported DPI-C callback type {sv}")),
        };
        stack.pop();
        let c = match kind {
            "byte" | "shortint" | "int" | "longint" if !packed => {
                let c = match kind {
                    "byte" => "char",
                    "shortint" => "short",
                    "int" => "int",
                    _ => "long long",
                };
                let sign = if base.signed == Some(false) {
                    "unsigned "
                } else if kind == "byte" {
                    "signed "
                } else {
                    ""
                };
                format!("{sign}{c}")
            }
            "bit" if packed => "svBitVecVal".into(),
            "logic" | "reg" if packed => "svLogicVecVal".into(),
            "integer" | "time" => "svLogicVecVal".into(),
            "bit" => "svBit".into(),
            "logic" | "reg" => "svLogic".into(),
            "string" => "const char *".into(),
            "chandle" => "void *".into(),
            "real" | "realtime" => "double".into(),
            "shortreal" => "float".into(),
            _ => return Err(format!("unsupported DPI-C callback type {sv}")),
        };
        Ok(DataType {
            enumeration,
            record: None,
            sv,
            c,
            by_pointer: packed || matches!(kind, "time" | "integer"),
            dimensions: String::new(),
            rank: 0,
            open,
        })
    }
}

impl DataType {
    fn is_four_state(&self) -> bool {
        matches!(self.c.as_str(), "svLogic" | "svLogicVecVal")
    }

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
            "svLogic" => "_logic",
            _ => "",
        }
    }

    fn elements(&self, value: &str) -> String {
        if self.open {
            // An open array carries its size in the handle.
            return "0".into();
        }
        if self.record.is_some() && self.dimensions.is_empty() {
            return "1".into();
        }
        if self.dimensions.is_empty() {
            return format!("(($bits({value}) + 31) / 32)");
        }
        // String lengths can change and $bits(string) has no static value.
        let count = (1..=self.rank)
            .map(|d| format!("$size({value}, {d})"))
            .collect::<Vec<_>>()
            .join(" * ");
        if matches!(self.c.as_str(), "svLogicVecVal" | "svBitVecVal") {
            format!("{count} * (($bits({}) + 31) / 32)", self.sv)
        } else {
            count
        }
    }

    fn set(&self, sv: &mut String, h: &str, i: usize, value: &str, key: &str) {
        if self.by_pointer {
            writeln!(
                sv,
                "celox_dpi_set_{key}_{i}({h}, {}, {value});",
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
            "celox$dpi::celox_dpi_set{}({h}, {i}, {value});",
            self.suffix()
        )
        .unwrap();
    }

    fn get(&self, sv: &mut String, h: &str, i: usize, value: &str, key: &str) {
        if self.by_pointer {
            writeln!(
                sv,
                "celox_dpi_get_{key}_{i}({h}, {}, {value});",
                self.elements(value)
            )
            .unwrap();
            return;
        }
        let expr = format!("celox$dpi::celox_dpi_get{}({h}, {i})", self.suffix());
        let expr = match self.c.as_str() {
            "float" => format!("$bitstoshortreal({expr})"),
            "double" => format!("$bitstoreal({expr})"),
            _ => expr,
        };
        if self.enumeration {
            writeln!(sv, "{value} = {}'({expr});", self.sv).unwrap();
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
    fn vector_helpers(&self, key: &str) -> (String, String) {
        let mut sv = String::new();
        let mut c = String::new();
        for (i, p) in self
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.ty.by_pointer)
        {
            let ty = &p.ty;
            // An open array with a dynamic actual must retain its size
            // during copy-back (IEEE 1800-2023 7.7).
            let get_dir = if ty.open { "inout" } else { "output" };
            for (op, dir, qualifier) in [("get", get_dir, ""), ("set", "input", "const ")] {
                let name = format!("celox_dpi_{op}_{key}_{i}");
                writeln!(sv, "import \"DPI-C\" function void {name}(input longint h, input int count, {dir} {} data{});", ty.sv,ty.dimensions).unwrap();
                let qualifier = if ty.c.ends_with('*') { "" } else { qualifier };
                let copy_strings = if ty.c == "const char *" && op == "set" {
                    format!(" copy_strings(h, {i}, count, {});", u8::from(ty.open))
                } else {
                    String::new()
                };
                if ty.open {
                    writeln!(c, "void {name}(long long h, int count, svOpenArrayHandle data) {{ (void)count; {op}_array(h, {i}, data);{copy_strings} }}").unwrap();
                } else {
                    writeln!(c, "void {name}(long long h, int count, {qualifier}{} *data) {{ {op}_vector(h, {i}, data, count*sizeof(*data));{copy_strings} }}", ty.c).unwrap();
                }
            }
        }
        (sv, c)
    }
}

impl Bindings {
    fn monitors_tasks(&self) -> bool {
        self.imports.iter().any(|s| s.task && s.context) && self.exports.iter().any(|s| s.task)
    }

    fn collect(&mut self, file: usize, syntax: &Declarations, source: &str) -> Result<(), String> {
        for unit in &syntax.units {
            if unit.kind.is_module_like() && !unit.external {
                self.monitor_sites
                    .push((file, syntax.tokens[unit.body.end].origin.spelling.start));
            }
            let src = Source {
                syntax,
                unit,
                text: source,
            };
            let scope = self.scopes.len();
            for item in &unit.items {
                let BodyItemKind::Dpi(id) = syntax.body_item(*item).kind else {
                    continue;
                };
                let decl = syntax.dpi_declaration(id);
                let task = decl.kind == DpiKind::Task;
                let context = decl.property == Some(DpiProperty::Context);
                let name = &decl.name.spelling;
                // Plain functions use the core's direct C ABI. UVM package
                // functions are builtins even when native sources are linked.
                if decl.specifier != "\"DPI-C\""
                    || (!task && ((decl.import && !context) || unit.name.spelling == "uvm_pkg"))
                {
                    continue;
                }
                let c = c_identifier(decl.c_name.as_ref().map_or(name.as_str(), |n| n.value()))?
                    .to_owned();
                let range = src.range(decl.tokens);
                if scope == self.scopes.len() {
                    self.scopes.push(Scope {
                        name: unit.name.spelling.clone(),
                        package: unit.kind == UnitKind::Package,
                        site: (file, range.start),
                    });
                }
                self.dispatcher_site.get_or_insert_with(|| {
                    let start = syntax.tokens[unit.tokens.start].origin.spelling.start;
                    let timing = unit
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
                let mut add_port = |name: Option<&celox_sv_syntax::Name>,
                                    ty: TypeId,
                                    declared: Option<Direction>,
                                    dimensions: &[Dimension],
                                    constant: bool,
                                    default: Option<celox_sv_syntax::ExprId>|
                 -> Result<(), String> {
                    let data = syntax.data_type(ty);
                    let omitted = matches!(data.kind, DataTypeKind::Implicit)
                        && data.signed.is_none()
                        && data.packed_dimensions.is_empty();
                    let ty = if declared.is_none() && omitted {
                        previous.unwrap_or(ty)
                    } else {
                        ty
                    };
                    direction = declared.unwrap_or(direction);
                    previous = Some(ty);
                    let name = name.map_or_else(
                        || format!("celox$arg{}", ports.len()),
                        |n| n.spelling.clone(),
                    );
                    if constant || direction == Direction::Ref {
                        return Err(format!("unsupported DPI-C callback formal {name}"));
                    }
                    let mut ty = src.data_type(ty)?;
                    ty.open |= dimensions
                        .iter()
                        .any(|d| matches!(d.kind, DimensionKind::Unsized));
                    if ty.open && !decl.import {
                        return Err(format!("unsupported DPI-C callback array {name}"));
                    }
                    if !dimensions.is_empty() {
                        ty.by_pointer = true;
                        ty.rank = dimensions.len();
                        for dim in dimensions {
                            ty.dimensions.push_str(&source[src.range(dim.tokens)]);
                        }
                    }
                    ports.push(Port {
                        name,
                        ty,
                        dir: direction,
                        default: default.map_or_else(String::new, |id| {
                            let value = &source[src.range(syntax.expression(id).tokens)];
                            format!(" = {value}")
                        }),
                    });
                    Ok(())
                };
                let result = if decl.import {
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
                } else {
                    let sub = unit
                        .subroutines
                        .iter()
                        .map(|id| syntax.subroutine(*id))
                        .find(|sub| {
                            sub.name.spelling == *name && sub.scope.is_empty() && !sub.prototype
                        })
                        .ok_or_else(|| format!("unknown DPI-C export {name}"))?;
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
                };
                let result = match result {
                    Some(id) if matches!(&syntax.data_type(id).kind, DataTypeKind::Builtin(name) if name == "void") => {
                        None
                    }
                    Some(id) => Some(src.data_type(id)?),
                    None if task => None,
                    None => Some(DataType {
                        sv: "logic".into(),
                        c: "svLogic".into(),
                        ..Default::default()
                    }),
                };
                if result.as_ref().is_some_and(|ty| ty.by_pointer) {
                    return Err(format!("DPI-C packed array result for {name}"));
                }
                let binding = Subroutine {
                    sv: name.clone(),
                    c,
                    scope,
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
                    self.exports.push(binding);
                }
            }
        }
        Ok(())
    }

    fn wrapper(&self, index: usize) -> String {
        let sub = &self.imports[index];
        let signature = sub
            .ports
            .iter()
            .map(|p| {
                let dir = match p.dir {
                    Direction::Output => "output",
                    Direction::Inout => "inout",
                    _ => "input",
                };
                // An ordinary SV [] formal would make a dynamic array copy
                // indexed from zero. Forward the original bounds to the
                // DPI get/set helpers, which perform the actual copy.
                let attr = if p.ty.open {
                    "(* celox_dpi_open_array *) "
                } else {
                    ""
                };
                format!(
                    "{attr}{dir} {} {}{}{}",
                    p.ty.sv, p.name, p.ty.dimensions, p.default
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let local = |base: &str| {
            let mut name = base.to_owned();
            while sub.ports.iter().any(|p| p.name == name) {
                name.push('_');
            }
            name
        };
        let handle = local("handle");
        let request = local("request");
        let result = local("celox$result");
        let watch = local("celox$watch");
        let monitor = sub.task && sub.context && self.monitors_tasks();
        let key = format!("import_{index}");
        let (mut sv, _) = sub.vector_helpers(&key);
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
        if monitor {
            writeln!(sv, "celox$dpi::invocation {watch};").unwrap();
        }
        writeln!(
            sv,
            "{handle} = celox$dpi::celox_dpi_begin({index}, celox$scope);"
        )
        .unwrap();
        writeln!(
            sv,
            "if (!{handle}) $fatal(1, \"cannot start DPI-C import {}\");",
            sub.c
        )
        .unwrap();
        for (i, p) in sub.ports.iter().enumerate() {
            // An output vector needs an allocated C buffer as well.
            if p.dir != Direction::Output || p.ty.by_pointer {
                p.ty.set(&mut sv, &handle, i, &p.name, &key);
            }
        }
        let step = format!(
            "{request} = celox$dpi::celox_dpi_step({handle}, $realtobits($realtime), $timeunit());"
        );
        writeln!(sv, "{step}").unwrap();
        if monitor {
            writeln!(sv, "if ({request} > 0) begin\n{watch} = new(process::self(), {handle});\ncelox$dpi::active.put({watch});\nend").unwrap();
        }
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
                writeln!(sv, "{id}: celox$dpi::{dispatcher}({request}, {handle});").unwrap();
            }
            writeln!(
                sv,
                "default: $fatal(1, \"invalid DPI-C callback scope\");\nendcase\n{step}\nend"
            )
            .unwrap();
        }
        if monitor {
            writeln!(sv, "if ({watch} != null) {watch}.done = 1;").unwrap();
        }
        writeln!(sv, "if ({request} < 0) begin\ncelox$dpi::celox_dpi_end({handle});\n$fatal(1, \"DPI-C import {} failed\");\nend", sub.c).unwrap();
        for (i, p) in sub
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Input)
        {
            p.ty.get(&mut sv, &handle, i, &p.name, &key);
        }
        if let Some(ty) = &sub.result {
            ty.get(&mut sv, &handle, sub.ports.len(), &result, &key);
        }
        writeln!(sv, "celox$dpi::celox_dpi_end({handle});").unwrap();
        if sub.result.is_some() {
            writeln!(sv, "return {result};").unwrap();
        }
        sv.push_str(if sub.task { "endtask" } else { "endfunction" });
        sv
    }

    fn dispatcher(&self, timing: &str) -> String {
        // Each adapter object carries its declaring instance. The C scope
        // and export number identify it even when svSetScope selects a
        // different instance or another export with the same C name.
        let mut sv = format!("package celox$dpi;\n{timing}\n{SV_HELPERS}\n");
        if self.monitors_tasks() {
            sv.push_str(SV_MONITOR);
        }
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
    pure virtual {kind} {ret}celox$invoke(longint handle);
endclass
callback_{kind} targets_{kind}[longint];
{kind} automatic {ret}dispatch_{kind}(int request, longint handle);
    longint target = {{celox_dpi_scope(handle), request}};
    if (!targets_{kind}.exists(target)) $fatal(1, "invalid DPI-C callback scope");
    targets_{kind}[target].celox$invoke(handle);
end{kind}"#
            )
            .unwrap();
        }
        sv.push_str("endpackage\n");
        sv
    }

    fn export_adapter(&self, index: usize) -> String {
        let sub = &self.exports[index];
        let scope = &self.scopes[sub.scope];
        let id = index + 1;
        let key = format!("export_{id}");
        let (helpers, _) = sub.vector_helpers(&key);
        let mut sv = format!("\n{helpers}");
        let (kind, ret) = if sub.task {
            ("task", "")
        } else {
            ("function", "void ")
        };
        writeln!(sv, "class celox$callback{id} extends celox$dpi::callback_{kind};\nfunction new(); celox$dpi::targets_{kind}[{{celox$scope, 32'd{id}}}] = this; endfunction\nvirtual {kind} {ret}celox$invoke(longint handle);").unwrap();
        if let Some(ty) = &sub.result {
            writeln!(sv, "{} result;", ty.sv).unwrap();
        }
        for (i, p) in sub.ports.iter().enumerate() {
            writeln!(sv, "{} a{i}{};", p.ty.sv, p.ty.dimensions).unwrap();
        }
        for (i, p) in sub
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Output)
        {
            p.ty.get(&mut sv, "handle", i, &format!("a{i}"), &key);
        }
        let args = (0..sub.ports.len())
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        if sub.result.is_some() {
            sv.push_str("result = ");
        }
        if scope.package {
            write!(sv, "{}::", scope.name).unwrap();
        }
        writeln!(sv, "{}({args});", sub.sv).unwrap();
        for (i, p) in sub
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Input)
        {
            p.ty.set(&mut sv, "handle", i, &format!("a{i}"), &key);
        }
        if let Some(ty) = &sub.result {
            ty.set(&mut sv, "handle", sub.ports.len(), "result", &key);
        }
        writeln!(sv, "end{kind}").unwrap();
        writeln!(sv, "endclass\ncelox$callback{id} celox$object{id} = new;").unwrap();
        sv
    }

    fn glue(&self) -> Result<(String, String), String> {
        let mut header = String::from(
            "#pragma once\n#include \"svdpi.h\"\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n",
        );
        let mut c = String::from(RUNTIME);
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
        let mut records = BTreeMap::new();
        for sub in self.imports.iter().chain(&self.exports) {
            for ty in sub.ports.iter().map(|port| &port.ty) {
                if let Some(record) = &ty.record
                    && records
                        .insert(&ty.c, record)
                        .is_some_and(|old| old != record)
                {
                    return Err(format!("incompatible DPI-C callback types named {}", ty.c));
                }
            }
        }
        for declaration in records.into_values() {
            header.push_str(declaration);
        }
        let mut signatures = BTreeMap::new();
        for sub in self.imports.iter().chain(&self.exports) {
            let signature = sub.signature();
            let dirs: Vec<_> = sub.ports.iter().map(|port| port.dir).collect();
            let proto = (signature.clone(), dirs, sub.task);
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
            c.push_str(&sub.vector_helpers(&format!("export_{}", i + 1)).1);
        }
        for variants in exports.into_values() {
            let sub = variants[0].1;
            writeln!(
                c,
                "{} {{\n int request = -1;\n dpi_scope *s = svGetScope();",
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
            writeln!(c, " dpi_value values[{}] = {{0}};", sub.count().max(1)).unwrap();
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
                " if (dpi_callback(request, {}, values, {})) return{failed};",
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
        for (id, sub) in self.imports.iter().enumerate() {
            c.push_str(&sub.vector_helpers(&format!("import_{id}")).1);
        }
        c.push_str("static int dpi_invoke(dpi_invocation *call) {\n switch (call->entry) {\n");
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
                    " {} {ptr}a{i} = call->arguments[{i}].{};",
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
                    format!("{ptr}a{i}")
                })
                .collect::<Vec<_>>()
                .join(", ");
            if sub.task {
                c.push_str(" int status = ");
            }
            if let Some(ty) = &sub.result {
                write!(c, " {} result = ", ty.c).unwrap();
            }
            writeln!(c, "{}({args});", sub.c).unwrap();
            let mut store = |i, ty: &DataType, expr: String| {
                let expr = if ty.field() == "string" {
                    format!("dpi_copy_string(call, {expr})")
                } else {
                    expr
                };
                writeln!(c, " call->arguments[{i}].{} = {expr};", ty.field()).unwrap();
            };
            for (i, p) in sub
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.dir != Direction::Input && !p.ty.by_pointer)
            {
                store(i, &p.ty, format!("a{i}"));
            }
            if let Some(ty) = &sub.result {
                store(sub.ports.len(), ty, "result".into());
            }
            c.push_str(if sub.task {
                " return status;\n }\n"
            } else {
                " return 0;\n }\n"
            });
        }
        c.push_str(" default: return -1;\n }\n}\n");
        Ok((header, c))
    }
}

/// Prepared DPI-C sources and callbacks for a SystemVerilog design.
/// Use [`crate::SimulatorBuilder::dpi_sources`] to link each simulation.
#[derive(Debug, Default)]
pub struct DpiSources {
    dir: Option<tempfile::TempDir>,
    pub(super) libraries: Vec<PathBuf>,
}

impl DpiSources {
    /// Generate wrappers in the supplied preprocessed SV sources and compile
    /// trusted C sources with the host C compiler. Pass the rewritten SV to
    /// [`crate::Simulation::from_sv_sources`]. Compilation needs POSIX threads.
    /// On Linux, precompiled shared libraries can also call exported SV code.
    pub fn prepare(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
        libraries: &[PathBuf],
    ) -> Result<Self, super::DpiError> {
        let dir = Self::compile(sources, native, includes, libraries)
            .map_err(super::DpiError::Sources)?;
        Ok(Self {
            dir,
            libraries: libraries.to_vec(),
        })
    }

    fn compile(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
        libraries: &[PathBuf],
    ) -> Result<Option<tempfile::TempDir>, String> {
        if native.is_empty() && (libraries.is_empty() || !cfg!(target_os = "linux")) {
            return Ok(None);
        }
        let mut bindings = Bindings::default();
        for (file, (text, path)) in sources.iter().enumerate() {
            if text.contains("\"DPI-C\"") || text.contains("module") || text.contains("program") {
                let syntax = Declarations::parse(text, path).map_err(|e| e.to_string())?;
                bindings.collect(file, &syntax, text)?;
            }
        }
        // Ordinary imports need neither source rewriting nor a host compiler.
        if native.is_empty() && bindings.imports.is_empty() {
            return Ok(None);
        }
        let (header, c) = bindings.glue()?;
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let write = |name: &str, text: String| {
            std::fs::write(dir.path().join(name), text).map_err(|e| e.to_string())
        };
        write("svdpi.h", include_str!("sources/svdpi.h").to_owned())?;
        write("svdpi.c", include_str!("sources/svdpi.c").to_owned())?;
        write("sv_dpi.h", header)?;
        write("celox_dpi.c", c)?;
        let mut cc = Command::new("cc");
        cc.args(["-std=gnu11", "-shared", "-fPIC", "-pthread", "-I"])
            .arg(dir.path());
        for inc in includes {
            cc.arg("-I").arg(inc);
        }
        cc.arg(dir.path().join("celox_dpi.c"))
            .arg(dir.path().join("svdpi.c"))
            .args(
                native
                    .iter()
                    .map(std::fs::canonicalize)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| err.to_string())?,
            );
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
        let output = cc
            .arg("-o")
            .arg(dir.path().join("dpi.so"))
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        let mut edits = Vec::new();
        if bindings.monitors_tasks() {
            for &(file, offset) in &bindings.monitor_sites {
                edits.push((
                    file,
                    offset..offset,
                    "\ninitial celox$dpi::monitor();\n".to_owned(),
                ));
            }
        }
        for (id, (file, range)) in bindings.sites.iter().enumerate() {
            let wrapper = bindings.wrapper(id);
            edits.push((*file, range.clone(), wrapper));
        }
        for (id, &(file, offset)) in bindings.export_sites.iter().enumerate() {
            edits.push((file, offset..offset, bindings.export_adapter(id)));
        }
        for (index, scope) in bindings.scopes.iter().enumerate() {
            let (file, offset) = scope.site;
            let name = if scope.package {
                format!("{:?}", scope.name)
            } else {
                r#"$sformatf("%m")"#.to_owned()
            };
            let registration = format!(
                "int celox$scope = celox$dpi::celox_dpi_register({index}, {name}, $timeunit(), $timeprecision(), $timeprecision($root));\n"
            );
            edits.push((file, offset..offset, registration));
        }
        if let Some((file, offset, ref timing)) = bindings.dispatcher_site {
            edits.push((file, offset..offset, bindings.dispatcher(timing)));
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
        // SAFETY: runtime.c defines this function with this signature.
        let cleanup = *unsafe { library.get::<unsafe extern "C" fn()>(b"celox_dpi_cleanup") }
            .map_err(|e| super::DpiError::Sources(e.to_string()))?;
        Ok(Some(Instance {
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
pub(super) struct Instance {
    library: libloading::Library,
    _dir: tempfile::TempDir,
    cleanup: unsafe extern "C" fn(),
}

impl Instance {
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
