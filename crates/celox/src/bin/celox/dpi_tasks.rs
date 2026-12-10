//! Bind package DPI-C tasks to native C sources. An imported task drives a
//! suspended C invocation and dispatches each callback as an ordinary SV task,
//! so timing controls run in the scheduler and output arguments copy back on
//! return (IEEE 1800-2023 35.5.1.5 and 35.8).
use std::{collections::BTreeMap, fmt::Write as _, ops::Range, path::PathBuf, process::Command};

use celox_sv_syntax::{
    BodyItemKind, DataTypeKind, Declarations, Direction, DpiKind, DpiProperty, UnitKind,
};

const RUNTIME: &str = include_str!("dpi_tasks/runtime.c");
const SV_HELPERS: &str = r#"
import "DPI-C" function longint celox_dpi_begin(int entry);
import "DPI-C" function int celox_dpi_step(longint handle);
import "DPI-C" function longint celox_dpi_get(longint handle, int index);
import "DPI-C" function void celox_dpi_set(longint handle, int index, longint value);
import "DPI-C" function void celox_dpi_end(longint handle);
"#;

#[derive(PartialEq, Eq, Clone)]
struct Port {
    name: String,
    sv: String,
    c: String,
    dir: Direction,
}

struct Task {
    sv: String,
    c: String,
    scope: usize,
    context: bool,
    ports: Vec<Port>,
}

#[derive(Default)]
struct Bindings {
    scopes: Vec<String>,
    imports: Vec<Task>,
    exports: Vec<Task>,
    // The native declaration being replaced, in its preprocessed SV file.
    sites: Vec<(usize, Range<usize>)>,
    export_sites: Vec<(usize, usize)>,
    // Insert the dispatcher in the same time scope as the first bound package.
    dispatcher_site: Option<(usize, usize, String)>,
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

fn port(
    syntax: &Declarations,
    name: Option<&celox_sv_syntax::Name>,
    ty: celox_sv_syntax::TypeId,
    dir: Direction,
    scalar: bool,
) -> Result<Port, String> {
    let ty = syntax.data_type(ty);
    let name = name.ok_or("unnamed DPI task formal")?.spelling.clone();
    if !scalar || !ty.packed_dimensions.is_empty() || dir == Direction::Ref {
        return Err(format!("unsupported DPI-C task formal {name}"));
    }
    let DataTypeKind::Builtin(kind) = &ty.kind else {
        return Err(format!("unsupported DPI-C task type for {name}"));
    };
    let c = match kind.as_str() {
        "byte" => "char",
        "shortint" => "short",
        "int" => "int",
        "longint" => "long long",
        _ => return Err(format!("unsupported DPI-C task type {kind} for {name}")),
    };
    let unsigned = ty.signed == Some(false);
    Ok(Port {
        name,
        dir,
        sv: format!("{kind}{}", if unsigned { " unsigned" } else { "" }),
        c: format!(
            "{}{c}",
            if unsigned {
                "unsigned "
            } else if kind == "byte" {
                "signed "
            } else {
                ""
            }
        ),
    })
}

impl Bindings {
    fn collect(&mut self, file: usize, syntax: &Declarations, source: &str) -> Result<(), String> {
        for unit in &syntax.units {
            if unit.kind != UnitKind::Package || unit.dpi_declarations.is_empty() {
                continue;
            }
            let scope = self.scopes.len();
            self.scopes.push(unit.name.spelling.clone());
            for item in &unit.items {
                let BodyItemKind::Dpi(id) = syntax.body_item(*item).kind else {
                    continue;
                };
                let decl = syntax.dpi_declaration(id);
                if decl.specifier != "\"DPI-C\"" || decl.kind != DpiKind::Task {
                    continue;
                }
                self.dispatcher_site.get_or_insert_with(|| {
                    let start = syntax.tokens[unit.tokens.start].origin.spelling.start;
                    let timing = unit
                        .time_declarations
                        .iter()
                        .map(|&id| {
                            let tokens = &syntax.tokens[syntax.time_declaration(id).tokens.range()];
                            &source[tokens[0].origin.spelling.start
                                ..tokens.last().unwrap().origin.spelling.end]
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    (file, start, timing)
                });
                let mut ports = Vec::new();
                let mut direction = Direction::Input;
                let mut previous = None;
                let mut add_port = |name: Option<&celox_sv_syntax::Name>,
                                    ty: celox_sv_syntax::TypeId,
                                    declared: Option<Direction>,
                                    scalar|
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
                    ports.push(port(syntax, name, ty, direction, scalar)?);
                    Ok(())
                };
                let name = &decl.name.spelling;
                if decl.import {
                    if decl.property == Some(DpiProperty::Pure) {
                        return Err(format!("pure DPI-C task {name}"));
                    }
                    for p in &decl.ports {
                        add_port(
                            p.name.as_ref(),
                            p.data_type,
                            p.direction,
                            p.dimensions.is_empty() && !p.constant && p.default.is_none(),
                        )?;
                    }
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
                            p.dimensions.is_empty() && !p.constant,
                        )?;
                    }
                }
                let task = Task {
                    sv: name.clone(),
                    c: c_identifier(decl.c_name.as_ref().map_or(name.as_str(), |n| &n.spelling))?
                        .to_owned(),
                    scope,
                    context: decl.property == Some(DpiProperty::Context),
                    ports,
                };
                if decl.import {
                    let tokens = &syntax.tokens[decl.tokens.range()];
                    self.sites.push((
                        file,
                        tokens[0].origin.spelling.start..tokens.last().unwrap().origin.spelling.end,
                    ));
                    self.imports.push(task);
                } else {
                    self.export_sites
                        .push((file, syntax.tokens[decl.tokens.end - 1].origin.spelling.end));
                    self.exports.push(task);
                }
            }
        }
        Ok(())
    }

    fn wrapper(&self, index: usize) -> String {
        let task = &self.imports[index];
        let signature = task
            .ports
            .iter()
            .map(|p| {
                format!(
                    "{} {} {}",
                    match p.dir {
                        Direction::Output => "output",
                        Direction::Inout => "inout",
                        _ => "input",
                    },
                    p.sv,
                    p.name
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let local = |base: &str| {
            let mut name = base.to_owned();
            while task.ports.iter().any(|p| p.name == name) {
                name.push('_');
            }
            name
        };
        let handle = local("handle");
        let request = local("request");
        let mut sv = format!(
            "task automatic {}({signature});\nlongint {handle}; int {request};\n",
            task.sv
        );
        writeln!(sv, "{handle} = celox$dpi::celox_dpi_begin({index});").unwrap();
        writeln!(sv, "if (!{handle}) $fatal(1, \"cannot start DPI-C task\");").unwrap();
        for (i, p) in task
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Output)
        {
            writeln!(sv, "celox$dpi::celox_dpi_set({handle}, {i}, {});", p.name).unwrap();
        }
        writeln!(sv, "{request} = celox$dpi::celox_dpi_step({handle});").unwrap();
        writeln!(sv, "while ({request} > 0) begin").unwrap();
        writeln!(sv, "celox$dpi::dispatch({request}, {handle});").unwrap();
        writeln!(sv, "{request} = celox$dpi::celox_dpi_step({handle});").unwrap();
        sv.push_str("end\n");
        for (i, p) in task
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Input)
        {
            writeln!(sv, "{} = celox$dpi::celox_dpi_get({handle}, {i});", p.name).unwrap();
        }
        writeln!(sv,"celox$dpi::celox_dpi_end({handle});\nif ({request} < 0) $fatal(1, \"DPI-C task {} failed\");\nendtask",task.c).unwrap();
        sv
    }

    fn dispatcher(timing: &str) -> String {
        // Each adapter is defined beside its exported task. Indirect dispatch
        // keeps calls across packages from introducing circular dependencies.
        format!(
            r#"package celox$dpi;
{timing}
{SV_HELPERS}
virtual class callback;
    pure virtual task run(longint handle);
endclass
callback targets[int];
task automatic dispatch(int request, longint handle);
    if (!targets.exists(request)) $fatal(1, "invalid DPI-C callback scope");
    targets[request].run(handle);
endtask
endpackage
"#
        )
    }

    fn export_adapter(&self, index: usize) -> String {
        let export = &self.exports[index];
        let id = index + 1;
        let mut sv = format!(
            "\nclass celox$callback{id} extends celox$dpi::callback;\nfunction new(); celox$dpi::targets[{id}] = this; endfunction\nvirtual task run(longint handle);\n"
        );
        for (i, p) in export.ports.iter().enumerate() {
            writeln!(sv, "{} a{i};", p.sv).unwrap();
        }
        for (i, _) in export
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Output)
        {
            writeln!(sv, "a{i} = celox$dpi::celox_dpi_get(handle, {i});").unwrap();
        }
        let args = (0..export.ports.len())
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(sv, "{}::{}({args});", self.scopes[export.scope], export.sv).unwrap();
        for (i, _) in export
            .ports
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dir != Direction::Input)
        {
            writeln!(sv, "celox$dpi::celox_dpi_set(handle, {i}, a{i});").unwrap();
        }
        writeln!(
            sv,
            "endtask endclass\ncelox$callback{id} celox$object{id} = new;"
        )
        .unwrap();
        sv
    }

    fn glue(&self) -> Result<(String, String), String> {
        let mut header = String::from(
            "#pragma once\ntypedef const void *svScope;\nsvScope svGetScope(void);\nsvScope svSetScope(svScope);\nsvScope svGetScopeFromName(const char *);\n",
        );
        let mut c = String::from(RUNTIME);
        writeln!(c,"static const char *const scope_names[] = {{ {} }};\nstatic const size_t scope_count = {};",self.scopes.iter().map(|s|format!("{s:?}")).collect::<Vec<_>>().join(", "),self.scopes.len()).unwrap();
        c.push_str("static const signature entries[] = {\n");
        for task in &self.imports {
            writeln!(
                c,
                " {{ {}, {}, {} }},",
                task.scope,
                task.ports.len(),
                u8::from(task.context)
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
        let mut directions = BTreeMap::new();
        for task in self.imports.iter().chain(&self.exports) {
            let args = task
                .ports
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    format!(
                        "{} {}a{i}",
                        p.c,
                        if p.dir == Direction::Input { "" } else { "*" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let sig = format!(
                "int {}({})",
                task.c,
                if args.is_empty() { "void" } else { &args }
            );
            let dirs: Vec<_> = task.ports.iter().map(|port| port.dir).collect();
            if directions
                .insert(&task.c, dirs.clone())
                .is_some_and(|known| known != dirs)
                || signatures
                    .insert(&task.c, sig.clone())
                    .is_some_and(|known| known != sig)
            {
                return Err(format!("incompatible DPI-C signatures for {}", task.c));
            }
            writeln!(header, "{sig};").unwrap();
        }
        let mut exports = BTreeMap::<&str, Vec<(usize, &Task)>>::new();
        for (id, task) in self.exports.iter().enumerate() {
            exports.entry(&task.c).or_default().push((id + 1, task));
        }
        for variants in exports.into_values() {
            let task = variants[0].1;
            writeln!(c, "{} {{\n int request = -1;", signatures[&task.c]).unwrap();
            for (id, variant) in variants {
                writeln!(
                    c,
                    " if (svGetScope() == &scope_names[{}]) request = {id};",
                    variant.scope
                )
                .unwrap();
            }
            writeln!(c, " int64_t values[{}] = {{0}};", task.ports.len().max(1)).unwrap();
            for (i, p) in task
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.dir != Direction::Output)
            {
                writeln!(
                    c,
                    " values[{i}] = {}a{i};",
                    if p.dir == Direction::Input { "" } else { "*" }
                )
                .unwrap();
            }
            // A bad scope goes back through the SV process's diagnostic path.
            writeln!(
                c,
                " if (callback(request > 0 ? request : {}, values, {})) return 1;",
                self.exports.len() + 1,
                task.ports.len()
            )
            .unwrap();
            for (i, _) in task
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.dir != Direction::Input)
            {
                writeln!(c, " *a{i} = values[{i}];").unwrap();
            }
            c.push_str(" return 0;\n}\n");
        }
        c.push_str("static int invoke(invocation *call) {\n switch (call->entry) {\n");
        for (id, task) in self.imports.iter().enumerate() {
            writeln!(
                c,
                " case {id}: {{\n#pragma weak {}\n if (!{}) return -1;",
                task.c, task.c
            )
            .unwrap();
            for (i, p) in task.ports.iter().enumerate() {
                writeln!(c, " {} a{i} = call->arguments[{i}];", p.c).unwrap();
            }
            let args = task
                .ports
                .iter()
                .enumerate()
                .map(|(i, p)| format!("{}a{i}", if p.dir == Direction::Input { "" } else { "&" }))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(c, " int result = {}({args});", task.c).unwrap();
            for (i, _) in task
                .ports
                .iter()
                .enumerate()
                .filter(|(_, p)| p.dir != Direction::Input)
            {
                writeln!(c, " call->arguments[{i}] = a{i};").unwrap();
            }
            c.push_str(" return result;\n }\n");
        }
        c.push_str(" default: return -1;\n }\n}\n");
        Ok((header, c))
    }
}

/// A native library compiled from the design's C inputs and DPI declarations.
pub struct NativeSources {
    dir: tempfile::TempDir,
}

impl NativeSources {
    /// Prepare preprocessed SV units and compile the C inputs against their
    /// exported task prototypes. The caller supplies trusted native sources.
    pub fn build(
        sources: &mut [(String, PathBuf)],
        native: &[PathBuf],
        includes: &[PathBuf],
    ) -> Result<Self, String> {
        let mut bindings = Bindings::default();
        for (file, (text, path)) in sources.iter().enumerate() {
            if text.contains("\"DPI-C\"") {
                let syntax = Declarations::parse(text, path).map_err(|e| e.to_string())?;
                bindings.collect(file, &syntax, text)?;
            }
        }
        let (header, c) = bindings.glue()?;
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let write = |name: &str, text: String| {
            std::fs::write(dir.path().join(name), text).map_err(|e| e.to_string())
        };
        write("sv_dpi.h", header)?;
        write("celox_dpi.c", c)?;
        let mut cc = Command::new("cc");
        cc.args(["-std=gnu11", "-shared", "-fPIC", "-pthread", "-I"])
            .arg(dir.path());
        for inc in includes {
            cc.arg("-I").arg(inc);
        }
        let output = cc
            .arg(dir.path().join("celox_dpi.c"))
            .args(
                native
                    .iter()
                    .map(std::fs::canonicalize)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| err.to_string())?,
            )
            .arg("-o")
            .arg(dir.path().join("dpi.so"))
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        let mut edits = Vec::new();
        for (id, (file, range)) in bindings.sites.iter().enumerate() {
            let wrapper = bindings.wrapper(id);
            edits.push((*file, range.clone(), wrapper));
        }
        for (id, &(file, offset)) in bindings.export_sites.iter().enumerate() {
            edits.push((file, offset..offset, bindings.export_adapter(id)));
        }
        if let Some((file, offset, timing)) = bindings.dispatcher_site {
            edits.push((file, offset..offset, Bindings::dispatcher(&timing)));
        }
        edits.sort_by_key(|(file, range, _)| (*file, range.start, range.end));
        for (file, range, replacement) in edits.into_iter().rev() {
            sources[file].0.replace_range(range, &replacement);
        }
        Ok(Self { dir })
    }

    /// Use a separate shared object per instance, just as separate simulator
    /// processes give each test its own C globals and workers.
    pub fn instance(&self) -> Result<Instance, String> {
        let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
        let path = dir.path().join("dpi.so");
        std::fs::copy(self.dir.path().join("dpi.so"), &path).map_err(|error| error.to_string())?;
        // SAFETY: these command-line tools accept trusted native source, just as
        // --dpi-lib accepts a native library and runs its initializers.
        let library =
            unsafe { libloading::Library::new(&path) }.map_err(|error| error.to_string())?;
        // SAFETY: runtime.c defines this function, with this signature.
        let cleanup = *unsafe { library.get::<unsafe extern "C" fn()>(b"celox_dpi_cleanup") }
            .map_err(|error| error.to_string())?;
        Ok(Instance {
            _dir: dir,
            _library: library,
            path,
            cleanup,
        })
    }
}

pub struct Instance {
    _dir: tempfile::TempDir,
    _library: libloading::Library,
    path: PathBuf,
    cleanup: unsafe extern "C" fn(),
}

impl Instance {
    pub fn link<'a>(
        instance: Option<&Self>,
        builder: celox::SimulatorBuilder<'a, celox::Simulation>,
    ) -> celox::SimulatorBuilder<'a, celox::Simulation> {
        match instance {
            // SAFETY: the supplied C sources implement the design's declared ABI.
            Some(instance) => unsafe { builder.dpi_library(&instance.path) },
            None => builder,
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the library remains loaded while this object is alive. The
        // simulation has stopped; release workers parked inside exported tasks.
        unsafe { (self.cleanup)() }
    }
}
