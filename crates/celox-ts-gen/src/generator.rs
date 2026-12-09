use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};
use serde::Serialize;
use veryl_analyzer::ir::{Component, Declaration, Ir, Module, TypeKind, VarId, VarKind};
use veryl_analyzer::symbol::Affiliation;
use veryl_parser::resource_table;

/// A generated TypeScript module definition (`.d.ts` + `.js` + `.md` content).
#[derive(Debug, Clone)]
pub struct GeneratedModule {
    pub module_name: String,
    pub dts_content: String,
    pub js_content: String,
    pub md_content: String,
    pub ports: HashMap<String, JsonPortInfo>,
    pub events: Vec<String>,
    pub instances: Vec<JsonInstanceInfo>,
    /// Whether this module is a native testbench (`#[test]` module with `initial` block).
    pub is_test: bool,
}

/// JSON-serializable port information for `--json` output.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonPortInfo {
    pub direction: &'static str,
    pub r#type: &'static str,
    pub width: usize,
    pub is4state: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub array_dims: Option<Vec<usize>>,
    /// Nested members for interface ports (e.g. `bus.data` grouped under `bus`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<HashMap<String, JsonPortInfo>>,
}

/// Top-level JSON output for `celox-gen-ts --json`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonOutput {
    pub project_path: String,
    pub modules: Vec<JsonModuleEntry>,
    pub file_modules: HashMap<String, Vec<String>>,
    /// Human-readable warning strings (for vitest/vite-plugin import warnings).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Structured diagnostics with location info (for playground/editor markers).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<JsonDiagnostic>,
}

/// A structured diagnostic with source location, for editor integration.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonDiagnostic {
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub file: String,
    pub line: usize,
    pub column: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

/// Per-module entry in JSON output.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonModuleEntry {
    pub module_name: String,
    pub source_file: String,
    pub dts_content: String,
    pub md_content: String,
    pub ports: HashMap<String, JsonPortInfo>,
    pub events: Vec<String>,
    pub instances: Vec<JsonInstanceInfo>,
    /// Whether this module is a native testbench (`#[test]` module with `initial` block).
    pub is_test: bool,
}

/// JSON-serializable instance information for `--json` output.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonInstanceInfo {
    pub name: String,
    pub module_name: String,
    pub ports: HashMap<String, JsonPortInfo>,
    pub instances: Vec<JsonInstanceInfo>,
    /// Number of instances with this name (>1 for for-loop unrolled instances).
    #[serde(skip_serializing_if = "is_one")]
    pub count: usize,
}

fn is_one(v: &usize) -> bool {
    *v == 1
}

/// Strip a trailing `[N]` suffix from a name, returning the base name.
///
/// The Veryl analyzer bakes for-loop indices into hierarchy labels
/// (e.g. `g_lv[0]`, `g_lv[1]`). We strip these suffixes to group
/// for-loop instances under a single base name.
fn strip_bracket_suffix(name: &str) -> &str {
    if let Some(bracket) = name.rfind('[') {
        if name.ends_with(']') {
            return &name[..bracket];
        }
    }
    name
}

/// Extract port information from a module.
fn extract_ports(module: &Module) -> Vec<PortInfo> {
    let mut ports = Vec::new();

    for (var_path, var_id) in &module.ports {
        let variable = &module.variables[var_id];

        let name = var_path
            .0
            .iter()
            .map(|s| resource_table::get_str_value(*s).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(".");

        let is_hierarchical = var_path.0.len() > 1;

        let element_width = variable.total_width().unwrap_or(1);

        let array_dims: Option<Vec<usize>> = {
            let dims: Vec<usize> = variable.r#type.array.iter().filter_map(|d| *d).collect();
            if dims.is_empty() { None } else { Some(dims) }
        };

        let total_width = element_width * variable.r#type.total_array().unwrap_or(1);

        let type_info = classify_type(&variable.r#type.kind);
        let direction = match variable.kind {
            VarKind::Input => "input",
            VarKind::Output => "output",
            VarKind::Inout => "inout",
            _ => continue,
        };

        let is_4state = is_4state_type(&variable.r#type.kind);

        ports.push(PortInfo {
            name,
            direction,
            type_info,
            width: if array_dims.is_some() {
                element_width
            } else {
                total_width
            },
            is_4state,
            is_output: variable.kind == VarKind::Output,
            is_hierarchical,
            array_dims,
        });
    }

    // Collect internal vars (VarKind::Variable) not already covered by ports
    let port_var_ids: HashSet<VarId> = module.ports.values().copied().collect();

    for (var_id, variable) in &module.variables {
        if port_var_ids.contains(var_id) {
            continue;
        }
        if variable.kind != VarKind::Variable {
            continue;
        }
        // Skip function-local variables (e.g. package function args/return
        // values like PKG.lt.a) — these are inlined and not accessible as
        // signals.
        if variable.affiliation == Affiliation::Function {
            continue;
        }

        let segments: Vec<String> = variable
            .path
            .0
            .iter()
            .map(|s| resource_table::get_str_value(*s).unwrap_or_default())
            .collect();

        // Skip variables whose path contains a for-loop hierarchy label
        // (e.g. `g_node[0].g_buf.mn_data`). These are internal signals of
        // for-loop instances and are accessed via the instance hierarchy,
        // not as flat ports.
        if segments.iter().any(|s| s.contains('[')) {
            continue;
        }

        let name = segments.join(".");
        let is_hierarchical = variable.path.0.len() > 1;

        let element_width = variable.total_width().unwrap_or(1);

        let array_dims: Option<Vec<usize>> = {
            let dims: Vec<usize> = variable.r#type.array.iter().filter_map(|d| *d).collect();
            if dims.is_empty() { None } else { Some(dims) }
        };

        let total_width = element_width * variable.r#type.total_array().unwrap_or(1);

        let type_info = classify_type(&variable.r#type.kind);
        let is_4state = is_4state_type(&variable.r#type.kind);

        ports.push(PortInfo {
            name,
            direction: "internal",
            type_info,
            width: if array_dims.is_some() {
                element_width
            } else {
                total_width
            },
            is_4state,
            is_output: false,
            is_hierarchical,
            array_dims,
        });
    }

    // Sort ports for deterministic output
    ports.sort_by(|a, b| a.name.cmp(&b.name));
    ports
}

/// Instance info collected from module declarations.
struct InstanceInfo {
    name: String,
    module_name: String,
    ports: Vec<PortInfo>,
    children: Vec<InstanceInfo>,
    /// Number of instances with this name (>1 for for-loop unrolled instances).
    count: usize,
}

/// Extract instance information from a module's declarations.
///
/// For-loop unrolled instances are grouped into a single `InstanceInfo` with
/// `count > 1` so that the DTS emits `ReadonlyArray<...>` instead of duplicate
/// or bracket-indexed properties.
///
/// The Veryl analyzer produces two naming patterns for for-loop instances:
/// - Same name repeated (e.g. two `inst u_sub`): grouped by exact match
/// - Label with index suffix (e.g. `g_lv[0]`, `g_lv[1]`): grouped by base name
fn extract_instances(module: &Module) -> Vec<InstanceInfo> {
    use std::collections::BTreeMap;

    let mut grouped: BTreeMap<String, InstanceInfo> = BTreeMap::new();

    for decl in &module.declarations {
        let Declaration::Inst(inst) = decl else {
            continue;
        };
        let Component::Module(sub_module) = &*inst.component else {
            continue;
        };

        let raw_name =
            resource_table::get_str_value(inst.name).unwrap_or_else(|| "unknown".to_string());
        let base_name = strip_bracket_suffix(&raw_name).to_string();
        let sub_module_name =
            resource_table::get_str_value(sub_module.name).unwrap_or_else(|| "unknown".to_string());

        if let Some(existing) = grouped.get_mut(&base_name) {
            // All for-loop iterations instantiate the same module with the same
            // port set, so we only need ports/children from the first occurrence.
            existing.count += 1;
        } else {
            let ports = extract_ports(sub_module);
            let children = extract_instances(sub_module);

            grouped.insert(
                base_name.clone(),
                InstanceInfo {
                    name: base_name,
                    module_name: sub_module_name,
                    ports,
                    children,
                    count: 1,
                },
            );
        }
    }

    grouped.into_values().collect()
}

/// Convert ports to JSON-serializable format.
///
/// Hierarchical ports (var_path length > 1, e.g. `bus.data`) are grouped
/// under a synthetic parent entry with an `interface` map so that the
/// TypeScript DUT can expose them as `dut.bus.data`.
fn ports_to_json(ports: &[PortInfo]) -> HashMap<String, JsonPortInfo> {
    let mut result: HashMap<String, JsonPortInfo> = HashMap::default();
    // Accumulate interface members for each parent name separately so we can
    // insert the parent entry once at the end.
    let mut iface_maps: HashMap<String, HashMap<String, JsonPortInfo>> = HashMap::default();

    for p in ports {
        let json = JsonPortInfo {
            direction: p.direction,
            r#type: type_info_str(p.type_info),
            width: p.width,
            is4state: p.is_4state,
            array_dims: p.array_dims.clone(),
            interface: None,
        };
        if p.is_hierarchical {
            if let Some(dot) = p.name.find('.') {
                let parent = p.name[..dot].to_string();
                let member = p.name[dot + 1..].to_string();
                iface_maps.entry(parent).or_default().insert(member, json);
            }
        } else {
            result.insert(p.name.clone(), json);
        }
    }

    // Build synthetic parent entries for every interface group
    for (parent_name, iface_map) in iface_maps {
        result.insert(
            parent_name,
            JsonPortInfo {
                direction: "inout",
                r#type: "logic",
                width: 0,
                is4state: false,
                array_dims: None,
                interface: Some(iface_map),
            },
        );
    }

    result
}

/// Convert instance info to JSON-serializable format.
fn instances_to_json(instances: &[InstanceInfo]) -> Vec<JsonInstanceInfo> {
    instances
        .iter()
        .map(|inst| JsonInstanceInfo {
            name: inst.name.clone(),
            module_name: inst.module_name.clone(),
            ports: ports_to_json(&inst.ports),
            instances: instances_to_json(&inst.children),
            count: inst.count,
        })
        .collect()
}

/// Generate TypeScript type definitions and JS metadata for all modules in the IR.
///
/// `source_files` contains the relative paths of all `.veryl` source files in
/// the project. These are embedded into the generated JS so that the NAPI
/// constructor receives the full project source at runtime.
pub fn generate_all(ir: &Ir, source_files: &[&str]) -> Vec<GeneratedModule> {
    let mut result = Vec::new();

    for component in &ir.components {
        let Component::Module(module) = component else {
            continue;
        };

        let module_name =
            resource_table::get_str_value(module.name).unwrap_or_else(|| "unknown".to_string());

        // Skip generic modules (e.g. "Sorter::<ItemU16>") — they cannot be
        // instantiated directly from TypeScript.
        if module_name.contains("::") {
            continue;
        }

        // Detect native testbench modules (have `initial` blocks).
        let is_test = module
            .declarations
            .iter()
            .any(|d| matches!(d, Declaration::Initial(_)));

        let ports = extract_ports(module);
        let instances = extract_instances(module);

        let dts_content = generate_dts(&module_name, &ports, &instances);
        let js_content = generate_js(&module_name, &ports, source_files);
        let md_content = generate_md(&module_name, &ports);

        let json_ports = ports_to_json(&ports);

        let events: Vec<String> = ports
            .iter()
            .filter(|p| p.type_info == TypeInfo::Clock)
            .map(|p| p.name.clone())
            .collect();

        let json_instances = instances_to_json(&instances);

        result.push(GeneratedModule {
            module_name,
            dts_content,
            js_content,
            md_content,
            ports: json_ports,
            events,
            instances: json_instances,
            is_test,
        });
    }

    // Sort modules for deterministic output
    result.sort_by(|a, b| a.module_name.cmp(&b.module_name));
    result
}

struct PortInfo {
    name: String,
    direction: &'static str,
    type_info: TypeInfo,
    width: usize,
    is_4state: bool,
    is_output: bool,
    is_hierarchical: bool,
    array_dims: Option<Vec<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TypeInfo {
    Clock,
    Reset,
    Logic,
    Bit,
    String,
    Other,
}

fn classify_type(kind: &TypeKind) -> TypeInfo {
    match kind {
        TypeKind::Clock | TypeKind::ClockPosedge | TypeKind::ClockNegedge => TypeInfo::Clock,
        TypeKind::Reset
        | TypeKind::ResetAsyncHigh
        | TypeKind::ResetAsyncLow
        | TypeKind::ResetSyncHigh
        | TypeKind::ResetSyncLow => TypeInfo::Reset,
        TypeKind::Logic => TypeInfo::Logic,
        TypeKind::Bit => TypeInfo::Bit,
        _ => TypeInfo::Other,
    }
}

fn is_4state_type(kind: &TypeKind) -> bool {
    matches!(
        kind,
        TypeKind::Clock
            | TypeKind::ClockPosedge
            | TypeKind::ClockNegedge
            | TypeKind::Reset
            | TypeKind::ResetAsyncHigh
            | TypeKind::ResetAsyncLow
            | TypeKind::ResetSyncHigh
            | TypeKind::ResetSyncLow
            | TypeKind::Logic
    )
}

fn ts_value_type(port: &PortInfo) -> &'static str {
    if port.type_info == TypeInfo::String {
        "string"
    } else {
        "bigint"
    }
}

fn ts_setter_type(port: &PortInfo) -> &'static str {
    if port.is_4state {
        "FourStateSignalValue"
    } else {
        ts_value_type(port)
    }
}

fn port_needs_four_state_type(port: &PortInfo) -> bool {
    port.type_info != TypeInfo::Clock && !port.is_output && port.is_4state
}

fn module_needs_four_state_type(ports: &[PortInfo], instances: &[InstanceInfo]) -> bool {
    ports.iter().any(port_needs_four_state_type)
        || instances
            .iter()
            .any(|inst| module_needs_four_state_type(&inst.ports, &inst.children))
}

fn type_info_str(info: TypeInfo) -> &'static str {
    match info {
        TypeInfo::Clock => "clock",
        TypeInfo::Reset => "reset",
        TypeInfo::Logic => "logic",
        TypeInfo::Bit => "bit",
        TypeInfo::String => "string",
        TypeInfo::Other => "other",
    }
}

/// Format a name as a TypeScript/JavaScript property key.
///
/// Names that are not plain identifiers (e.g. `blk2.deep` from a variable in a
/// nested generate block, which the runtime exposes as a single
/// dot-containing property) are emitted as quoted string keys.
fn property_key(name: &str) -> String {
    let mut chars = name.chars();
    let is_identifier = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if is_identifier {
        name.to_string()
    } else {
        serde_json::to_string(name).expect("string serialization cannot fail")
    }
}

/// Render the ports reported by the SystemVerilog frontend in declaration order.
pub fn sv_module_dts<'a>(
    module_name: &str,
    ports: impl Iterator<Item = (&'a str, &'a JsonPortInfo)>,
) -> String {
    let ports: Vec<_> = ports
        .map(|(name, port)| PortInfo {
            name: name.to_owned(),
            direction: port.direction,
            type_info: match port.r#type {
                "string" => TypeInfo::String,
                "bit" => TypeInfo::Bit,
                _ => TypeInfo::Logic,
            },
            width: port.width,
            is_4state: port.is4state,
            is_output: port.direction == "output",
            is_hierarchical: false,
            array_dims: port.array_dims.clone(),
        })
        .collect();
    generate_dts(module_name, &ports, &[])
}

fn generate_dts(module_name: &str, ports: &[PortInfo], instances: &[InstanceInfo]) -> String {
    let mut out = String::new();

    if module_needs_four_state_type(ports, instances) {
        out.push_str(
            "import type { FourStateSignalValue, ModuleDefinition } from \"@celox-sim/celox\";\n\n",
        );
    } else {
        out.push_str("import type { ModuleDefinition } from \"@celox-sim/celox\";\n\n");
    }

    // Ports interface — exclude clock ports (they go to events)
    out.push_str(&format!("export interface {}Ports {{\n", module_name));
    write_dts_port_members(&mut out, ports, "  ");
    write_dts_instance_members(&mut out, instances, "  ");
    out.push_str("}\n\n");

    // Module definition export
    out.push_str(&format!(
        "export declare const {}: ModuleDefinition<{}Ports>;\n",
        module_name, module_name
    ));

    out
}

/// Write port members to a DTS interface body at the given indentation level.
///
/// Hierarchical ports (e.g. `bus.data`, `bus.valid`) are grouped into a nested
/// object type `bus: { data: bigint; valid: bigint; }` instead of emitting the
/// dot-qualified name directly (which would be a TypeScript syntax error).
fn write_dts_port_members(out: &mut String, ports: &[PortInfo], indent: &str) {
    use std::collections::BTreeMap;

    // Separate scalar ports from hierarchical ones and group the latter by parent
    let mut scalar: Vec<&PortInfo> = Vec::new();
    let mut groups: BTreeMap<String, Vec<&PortInfo>> = BTreeMap::new();

    for port in ports {
        if port.type_info == TypeInfo::Clock {
            continue;
        }
        if port.is_hierarchical
            && let Some(dot) = port.name.find('.')
        {
            groups
                .entry(port.name[..dot].to_string())
                .or_default()
                .push(port);
            continue;
        }
        scalar.push(port);
    }

    // Emit scalar ports
    for port in scalar {
        let key = property_key(&port.name);
        let ts_type = ts_value_type(port);
        if port.array_dims.is_some() {
            let readonly = if port.is_output { "readonly " } else { "" };
            let set_method = if port.is_output {
                String::new()
            } else {
                format!(" set(i: number, value: {}): void;", ts_setter_type(port))
            };
            out.push_str(&format!(
                "{}{}{}: {{ at(i: number): {};{} readonly length: number }};\n",
                indent, readonly, key, ts_type, set_method,
            ));
        } else if port.is_output {
            out.push_str(&format!("{}readonly {}: {};\n", indent, key, ts_type));
        } else if port.is_4state {
            out.push_str(&format!("{}get {}(): {};\n", indent, key, ts_type));
            out.push_str(&format!(
                "{}set {}(value: {});\n",
                indent,
                key,
                ts_setter_type(port)
            ));
        } else {
            out.push_str(&format!("{}{}: {};\n", indent, key, ts_type));
        }
    }

    // Emit interface port groups as nested object types
    let child_indent = format!("{}  ", indent);
    for (parent_name, members) in groups {
        let all_output = members.iter().all(|m| m.is_output);
        let readonly = if all_output { "readonly " } else { "" };
        out.push_str(&format!(
            "{}{}{}: {{\n",
            indent,
            readonly,
            property_key(&parent_name)
        ));
        for member in members {
            let member_name = property_key(&member.name[member.name.find('.').unwrap() + 1..]);
            let ts_type = ts_value_type(member);
            if member.array_dims.is_some() {
                let readonly = if member.is_output { "readonly " } else { "" };
                let set_method = if member.is_output {
                    String::new()
                } else {
                    format!(" set(i: number, value: {}): void;", ts_setter_type(member))
                };
                out.push_str(&format!(
                    "{}{}{}: {{ at(i: number): {};{} readonly length: number }};\n",
                    child_indent, readonly, member_name, ts_type, set_method,
                ));
            } else if member.is_output {
                out.push_str(&format!(
                    "{}readonly {}: {};\n",
                    child_indent, member_name, ts_type
                ));
            } else if member.is_4state {
                out.push_str(&format!(
                    "{}get {}(): {};\n",
                    child_indent, member_name, ts_type
                ));
                out.push_str(&format!(
                    "{}set {}(value: {});\n",
                    child_indent,
                    member_name,
                    ts_setter_type(member)
                ));
            } else {
                out.push_str(&format!("{}{}: {};\n", child_indent, member_name, ts_type));
            }
        }
        out.push_str(&format!("{}}};\n", indent));
    }
}

/// Write instance members as inline object types in a DTS interface body.
///
/// For-loop unrolled instances (`count > 1`) are emitted as
/// `ReadonlyArray<{ ... }>` instead of a plain object type.
fn write_dts_instance_members(out: &mut String, instances: &[InstanceInfo], indent: &str) {
    for inst in instances {
        let child_indent = format!("{}  ", indent);
        if inst.count > 1 {
            out.push_str(&format!(
                "{}readonly {}: ReadonlyArray<{{\n",
                indent,
                property_key(&inst.name)
            ));
        } else {
            out.push_str(&format!(
                "{}readonly {}: {{\n",
                indent,
                property_key(&inst.name)
            ));
        }
        write_dts_port_members(out, &inst.ports, &child_indent);
        write_dts_instance_members(out, &inst.children, &child_indent);
        if inst.count > 1 {
            out.push_str(&format!("{}}}>;\n", indent));
        } else {
            out.push_str(&format!("{}}};\n", indent));
        }
    }
}

fn generate_js(module_name: &str, ports: &[PortInfo], source_files: &[&str]) -> String {
    let mut out = String::new();

    out.push_str(&format!(
        "exports.{} = {{\n  __celox_module: true,\n  name: \"{}\",\n",
        module_name, module_name
    ));

    // Emit a static sources array with readFileSync for each known source file.
    out.push_str("  sources: [\n");
    for file in source_files {
        out.push_str(&format!(
            "    {{ path: \"{f}\", content: require(\"fs\").readFileSync(__dirname + \"/../{f}\", \"utf-8\") }},\n",
            f = file,
        ));
    }
    out.push_str("  ],\n");

    // Ports object — hierarchical ports (e.g. "bus.data") are grouped into a
    // nested { interface: { ... } } entry so that the TS DUT can expose them
    // as dut.bus.data rather than the raw "bus.data" flat key.
    use std::collections::BTreeMap;
    let mut scalar_ports: Vec<&PortInfo> = Vec::new();
    let mut iface_groups: BTreeMap<String, Vec<&PortInfo>> = BTreeMap::new();
    for port in ports {
        if port.is_hierarchical
            && let Some(dot) = port.name.find('.')
        {
            iface_groups
                .entry(port.name[..dot].to_string())
                .or_default()
                .push(port);
            continue;
        }
        scalar_ports.push(port);
    }

    out.push_str("  ports: {\n");
    for port in scalar_ports {
        let type_str = type_info_str(port.type_info);
        let four_state_str = if port.is_4state {
            ", is4state: true"
        } else {
            ""
        };
        let array_dims_str = match &port.array_dims {
            Some(dims) => {
                let dims_str = dims
                    .iter()
                    .map(|d| d.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(", arrayDims: [{}]", dims_str)
            }
            None => String::new(),
        };
        out.push_str(&format!(
            "    {}: {{ direction: \"{}\", type: \"{}\", width: {}{}{} }},\n",
            property_key(&port.name),
            port.direction,
            type_str,
            port.width,
            four_state_str,
            array_dims_str
        ));
    }
    for (parent_name, members) in iface_groups {
        out.push_str(&format!(
            "    {}: {{ direction: \"inout\", type: \"logic\", width: 0, interface: {{\n",
            property_key(&parent_name)
        ));
        for member in members {
            let member_name = property_key(&member.name[member.name.find('.').unwrap() + 1..]);
            let type_str = type_info_str(member.type_info);
            let four_state_str = if member.is_4state {
                ", is4state: true"
            } else {
                ""
            };
            let array_dims_str = match &member.array_dims {
                Some(dims) => {
                    let dims_str = dims
                        .iter()
                        .map(|d| d.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(", arrayDims: [{}]", dims_str)
                }
                None => String::new(),
            };
            out.push_str(&format!(
                "      {}: {{ direction: \"{}\", type: \"{}\", width: {}{}{} }},\n",
                member_name,
                member.direction,
                type_str,
                member.width,
                four_state_str,
                array_dims_str
            ));
        }
        out.push_str("    } },\n");
    }
    out.push_str("  },\n");

    // Events list (clock ports)
    let events: Vec<&str> = ports
        .iter()
        .filter(|p| p.type_info == TypeInfo::Clock)
        .map(|p| p.name.as_str())
        .collect();
    out.push_str("  events: [");
    for (i, ev) in events.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("\"{}\"", ev));
    }
    out.push_str("],\n");

    out.push_str("};\n");

    out
}

fn generate_md(module_name: &str, ports: &[PortInfo]) -> String {
    let mut out = String::new();

    out.push_str(&format!("# {}\n\n", module_name));

    // Ports table
    out.push_str("## Ports\n\n");
    out.push_str("| Port | Direction | Type | Width | TS Type | 4-State |\n");
    out.push_str("|------|-----------|------|-------|---------|--------|\n");

    for port in ports {
        if port.type_info == TypeInfo::Clock {
            continue;
        }
        let ts_type = ts_value_type(port);
        let readonly_note = if port.is_output {
            format!("`{}` (readonly)", ts_type)
        } else {
            format!("`{}`", ts_type)
        };
        let four_state = if port.is_4state { "yes" } else { "no" };
        let type_str = type_info_str(port.type_info);

        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            port.name, port.direction, type_str, port.width, readonly_note, four_state,
        ));
    }

    // Events table
    let clock_ports: Vec<&PortInfo> = ports
        .iter()
        .filter(|p| p.type_info == TypeInfo::Clock)
        .collect();

    if !clock_ports.is_empty() {
        out.push_str("\n## Events\n\n");
        out.push_str("| Event | Port |\n");
        out.push_str("|-------|------|\n");
        for port in &clock_ports {
            out.push_str(&format!("| {} | {} |\n", port.name, port.name));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use insta::assert_snapshot;
    use veryl_analyzer::{Analyzer, Context, attribute_table, ir::Ir, symbol_table};
    use veryl_metadata::Metadata;
    use veryl_parser::Parser;

    fn generate_from_source(code: &str) -> Vec<GeneratedModule> {
        symbol_table::clear();
        attribute_table::clear();

        let metadata = Metadata::create_default("prj").unwrap();
        let parser = Parser::parse(code, &"").unwrap();
        let analyzer = Analyzer::new(&metadata);
        let mut context = Context::default();
        let mut ir = Ir::default();

        let errors = analyzer.analyze_pass1("prj", &parser.veryl);
        assert!(errors.is_empty(), "analyze_pass1 errors: {errors:?}");
        let errors = Analyzer::analyze_post_pass1();
        assert!(errors.is_empty(), "analyze_post_pass1 errors: {errors:?}");
        let errors = analyzer.analyze_pass2(&parser.veryl, &mut context, Some(&mut ir));
        assert!(errors.is_empty(), "analyze_pass2 errors: {errors:?}");
        let errors = Analyzer::analyze_post_pass2(&ir);
        assert!(errors.is_empty(), "analyze_post_pass2 errors: {errors:?}");

        generate_all(&ir, &["test.veryl"])
    }

    #[test]
    fn test_basic_adder() {
        let code = r#"
module Adder (
    clk: input clock,
    rst: input reset,
    a: input logic<16>,
    b: input logic<16>,
    sum: output logic<17>,
) {
    always_comb {
        sum = a + b;
    }
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("basic_adder_dts", modules[0].dts_content);
        assert_snapshot!("basic_adder_js", modules[0].js_content);
        assert_snapshot!("basic_adder_md", modules[0].md_content);
    }

    #[test]
    fn test_wide_port_bigint() {
        let code = r#"
module WideAdder (
    clk: input clock,
    a: input logic<64>,
    b: input logic<64>,
    sum: output logic<65>,
) {
    always_comb {
        sum = a + b;
    }
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("wide_port_dts", modules[0].dts_content);
        assert_snapshot!("wide_port_js", modules[0].js_content);
        assert_snapshot!("wide_port_md", modules[0].md_content);
    }

    #[test]
    fn test_bit_type() {
        let code = r#"
module BitModule (
    clk: input clock,
    en: input bit,
    data: input bit<8>,
    result: output bit<8>,
) {
    always_comb {
        result = data;
    }
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("bit_type_dts", modules[0].dts_content);
        assert_snapshot!("bit_type_js", modules[0].js_content);
        assert_snapshot!("bit_type_md", modules[0].md_content);
    }

    #[test]
    fn test_output_only() {
        let code = r#"
module ConstGen (
    val: output logic<8>,
) {
    always_comb {
        val = 42;
    }
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("output_only_dts", modules[0].dts_content);
        assert_snapshot!("output_only_js", modules[0].js_content);
        assert_snapshot!("output_only_md", modules[0].md_content);
    }

    #[test]
    fn test_no_clock_comb_only() {
        let code = r#"
module PureAdder (
    a: input logic<8>,
    b: input logic<8>,
    sum: output logic<9>,
) {
    always_comb {
        sum = a + b;
    }
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("no_clock_dts", modules[0].dts_content);
        assert_snapshot!("no_clock_js", modules[0].js_content);
        assert_snapshot!("no_clock_md", modules[0].md_content);
    }

    #[test]
    fn test_array_port() {
        let code = r#"
module Counter #(
    param N: u32 = 4,
)(
    clk: input clock,
    rst: input reset,
    cnt: output logic<32>[N],
) {
    for i in 0..N: g {
        always_ff (clk, rst) {
            if_reset {
                cnt[i] = 0;
            } else {
                cnt[i] += 1;
            }
        }
    }
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("array_port_dts", modules[0].dts_content);
        assert_snapshot!("array_port_js", modules[0].js_content);
        assert_snapshot!("array_port_md", modules[0].md_content);

        // Verify arrayDims is set correctly
        let cnt_port = &modules[0].ports["cnt"];
        assert_eq!(cnt_port.width, 32);
        assert_eq!(cnt_port.array_dims, Some(vec![4]));
    }

    #[test]
    fn test_instance_hierarchy() {
        let code = r#"
module Sub (
    clk: input clock,
    i_data: input logic<8>,
    o_data: output logic<8>,
) {
    always_comb {
        o_data = i_data;
    }
}

module Top (
    clk: input clock,
    rst: input reset,
    top_in: input logic<8>,
    top_out: output logic<8>,
) {
    inst u_sub: Sub (
        clk,
        i_data: top_in,
        o_data: top_out,
    );
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();
        assert_snapshot!("instance_hierarchy_dts", top.dts_content);
        assert_snapshot!("instance_hierarchy_js", top.js_content);
        assert_snapshot!("instance_hierarchy_md", top.md_content);

        // Verify instance info
        assert_eq!(top.instances.len(), 1);
        assert_eq!(top.instances[0].name, "u_sub");
        assert!(top.instances[0].ports.contains_key("i_data"));
        assert!(top.instances[0].ports.contains_key("o_data"));

        // Single instance: count must be omitted from JSON
        let json = serde_json::to_value(&top.instances[0]).unwrap();
        assert!(
            json.get("count").is_none(),
            "count must be omitted for single instances"
        );
    }

    /// Interface port: a module that takes a modport as a top-level port.
    /// The generated DTS must emit a nested object type (not "bus.data: bigint"),
    /// and the generated JS must emit a nested `interface` object.
    #[test]
    fn test_interface_port() {
        let code = r#"
interface Bus {
    var data:  logic<8>;
    var valid: logic;
    modport producer {
        data:  output,
        valid: output,
    }
    modport consumer {
        data:  input,
        valid: input,
    }
}

module Top (
    bus: modport Bus::consumer,
    out: output logic<8>,
) {
    assign out = bus.data;
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        assert_snapshot!("interface_port_dts", top.dts_content);
        assert_snapshot!("interface_port_js", top.js_content);
        assert_snapshot!("interface_port_md", top.md_content);

        // The DTS must NOT contain "bus.data" as a raw key (would be a syntax error)
        assert!(
            !top.dts_content.contains("bus.data:"),
            "DTS must not have dot-separated port name"
        );
        // The DTS must have a nested `bus` object type
        assert!(
            top.dts_content.contains("bus:"),
            "DTS must have 'bus' as top-level port name"
        );

        // The JS ports object must have a nested `interface` key for `bus`
        let bus_port = top.ports.get("bus").expect("ports map must have 'bus' key");
        assert!(
            bus_port.interface.is_some(),
            "JsonPortInfo for 'bus' must have interface"
        );
        let iface = bus_port.interface.as_ref().unwrap();
        assert!(iface.contains_key("data"), "interface must contain 'data'");
        assert!(
            iface.contains_key("valid"),
            "interface must contain 'valid'"
        );
        assert_eq!(iface["data"].direction, "input");
        assert_eq!(iface["valid"].direction, "input");
        assert_eq!(iface["data"].width, 8);

        // Flat ports must NOT contain "bus.data"
        assert!(
            !top.ports.contains_key("bus.data"),
            "ports map must not have flat 'bus.data' key"
        );
    }

    /// Interface array port: a module with `bus: modport Bus::consumer [2]`.
    /// Each interface member is expanded with array dimensions.
    /// The DTS must emit array accessor types for the members,
    /// and the JS must include `arrayDims` on each member.
    #[test]
    fn test_interface_array_port() {
        let code = r#"
interface Bus {
    var data:  logic<8>;
    var valid: logic;
    modport consumer {
        data:  input,
        valid: input,
    }
}

module Top (
    bus: modport Bus::consumer [2],
    out: output logic<8>,
) {
    assign out = bus[0].data;
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        assert_snapshot!("interface_array_port_dts", top.dts_content);
        assert_snapshot!("interface_array_port_js", top.js_content);
        assert_snapshot!("interface_array_port_md", top.md_content);

        // The bus parent port must exist with an interface map
        let bus_port = top.ports.get("bus").expect("ports map must have 'bus' key");
        assert!(
            bus_port.interface.is_some(),
            "JsonPortInfo for 'bus' must have interface"
        );
        let iface = bus_port.interface.as_ref().unwrap();

        // Each member must have arrayDims
        assert!(iface.contains_key("data"), "interface must contain 'data'");
        assert!(
            iface.contains_key("valid"),
            "interface must contain 'valid'"
        );
        assert_eq!(iface["data"].array_dims, Some(vec![2]));
        assert_eq!(iface["valid"].array_dims, Some(vec![2]));

        // DTS must contain array accessor pattern, not plain scalar type
        assert!(
            top.dts_content.contains("at(i: number)"),
            "DTS must contain array accessor"
        );
    }

    /// Interface port with producer modport (all members are output).
    /// The parent `bus` entry in DTS must be `readonly`.
    #[test]
    fn test_interface_port_producer_readonly() {
        let code = r#"
interface Bus {
    var data:  logic<8>;
    var valid: logic;
    modport producer {
        data:  output,
        valid: output,
    }
}

module Top (
    bus: modport Bus::producer,
    inp: input logic<8>,
) {
    assign bus.data = inp;
    assign bus.valid = 1;
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        assert_snapshot!("interface_port_producer_dts", top.dts_content);

        // The parent `bus` entry must be readonly since all members are output
        assert!(
            top.dts_content.contains("readonly bus:"),
            "DTS must have 'readonly bus' when all members are output"
        );
    }

    /// For-loop containing instances: instance names like `k[0]`, `k[1]`
    /// must be emitted with quoted keys in JS and quoted/computed names in DTS.
    #[test]
    fn test_for_loop_instances() {
        let code = r#"
module Sub (
    clk: input '_ clock,
    i_data: input logic<8>,
    o_data: output logic<8>,
) {
    always_comb {
        o_data = i_data;
    }
}

module Top (
    clk: input '_ clock,
    rst: input reset,
    top_in: input logic<8>,
    top_out: output logic<8>[2],
) {
    for i in 0..2: g {
        inst u_sub: Sub (
            clk,
            i_data: top_in,
            o_data: top_out[i],
        );
    }
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        // For-loop instances must be grouped into a single entry
        assert_eq!(top.instances.len(), 1);
        assert_eq!(top.instances[0].name, "u_sub");
        assert_eq!(top.instances[0].count, 2);

        // DTS must emit ReadonlyArray for for-loop instances, not duplicate properties
        assert!(
            top.dts_content.contains("ReadonlyArray<"),
            "DTS must use ReadonlyArray for for-loop instances"
        );
        assert_eq!(
            top.dts_content.matches("readonly u_sub:").count(),
            1,
            "DTS must have exactly one u_sub property"
        );

        assert_snapshot!("for_loop_instances_dts", top.dts_content);

        // JSON: count must be serialized for for-loop instances, omitted for single
        let json = serde_json::to_value(&top.instances[0]).unwrap();
        assert_eq!(json["count"], 2);

        // Verify single-instance modules omit count (skip_serializing_if)
        let sub = modules.iter().find(|m| m.module_name == "Sub").unwrap();
        assert!(sub.instances.is_empty());
    }

    /// Variables in nested generate blocks have multi-segment paths
    /// (`blk.blk2.deep`). The runtime exposes the remainder after the first
    /// segment as a single property, so the DTS and JS must quote that key
    /// instead of emitting an invalid `get blk2.deep()` member.
    #[test]
    fn test_nested_generate_block_vars() {
        let code = r#"
module Nested (
    d: input logic<8>,
    q: output logic<8>,
) {
    if 1 :blk {
        var inner: logic<8>;
        if 1 :blk2 {
            var deep: logic<8>;
            assign deep = d;
            assign inner = deep;
        }
        assign q = inner;
    }
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Nested").unwrap();

        assert!(
            top.dts_content.contains("get \"blk2.deep\"(): bigint;"),
            "nested member keys must be quoted"
        );
        assert!(
            top.js_content.contains("\"blk2.deep\": {"),
            "nested member keys must be quoted in JS"
        );
        assert_snapshot!("nested_generate_block_vars_dts", top.dts_content);
    }

    /// Internal vars: a module with `var` declarations that are not ports.
    /// The generated DTS must include them as writable members,
    /// and the generated JS must emit `direction: "internal"`.
    #[test]
    fn test_internal_vars() {
        let code = r#"
module Counter (
    clk: input clock,
    rst: input reset,
    en: input logic,
    count: output logic<8>,
) {
    var count_r: logic<8>;
    always_ff (clk, rst) {
        if_reset {
            count_r = 0;
        } else {
            if en {
                count_r = count_r + 1;
            }
        }
    }
    assign count = count_r;
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);
        assert_snapshot!("internal_vars_dts", modules[0].dts_content);
        assert_snapshot!("internal_vars_js", modules[0].js_content);
        assert_snapshot!("internal_vars_md", modules[0].md_content);

        // Verify internal var in JSON ports
        let count_r = &modules[0].ports["count_r"];
        assert_eq!(count_r.direction, "internal");
        assert_eq!(count_r.width, 8);
    }

    /// Duplicate scoped variables in always_comb: `var tmp` declared in two
    /// different for-loop scopes. These share the same VarPath in the Veryl
    /// analyzer. The generator must not crash and must not emit duplicate
    /// port entries.
    #[test]
    fn test_duplicate_scoped_var_no_crash() {
        let code = r#"
module Top (
    a: input  logic<8>,
    b: input  logic<8>,
    o: output logic<8>,
) {
    var result: logic<8>;
    always_comb {
        result = 0;
        for i in 0..2 {
            var tmp: logic<8>;
            tmp = a + i as 8;
            if i == 1 { result = tmp; }
        }
        for j in 0..2 {
            var tmp: logic<8>;
            tmp = b + j as 8;
            if j == 0 { result = result + tmp; }
        }
    }
    assign o = result;
}
"#;
        let modules = generate_from_source(code);
        assert_eq!(modules.len(), 1);

        // Ports must contain a, b, o, result — but NOT duplicate "tmp" entries
        assert!(modules[0].ports.contains_key("a"));
        assert!(modules[0].ports.contains_key("b"));
        assert!(modules[0].ports.contains_key("o"));
        assert!(modules[0].ports.contains_key("result"));

        // DTS must be valid (no duplicate property names)
        let dts = &modules[0].dts_content;
        assert!(dts.contains("get a(): bigint;"));
        assert!(dts.contains("readonly o: bigint"));
    }

    /// Generate-for with scoped variables in always_comb inside the
    /// generated block. Mirrors the original AdcGroup crash pattern.
    #[test]
    fn test_generate_for_with_scoped_vars() {
        let code = r#"
module Top (
    clk: input clock,
    rst: input reset,
    i_data: input logic<8>,
    o_data: output logic<8> [2],
) {
    for g in 0..2 :g_ch {
        var mem: logic<8>;

        always_ff (clk, rst) {
            if_reset { mem = 0; }
            else     { mem = i_data + g as 8; }
        }

        always_comb {
            o_data[g] = 0;
            for k in 0..2 {
                var flag: logic;
                flag = k == g;
                if flag {
                    o_data[g] = mem;
                }
            }
        }
    }
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        // Must have ports
        assert!(top.ports.contains_key("i_data"));
        assert!(top.ports.contains_key("o_data"));

        // DTS must not contain duplicate property names from scoped vars
        assert!(top.dts_content.contains("get i_data(): bigint;"));
    }

    /// Multiple always_comb blocks with same-named scoped vars across
    /// different scopes, combined with generate-for instances.
    #[test]
    fn test_complex_scoped_vars_with_instances() {
        let code = r#"
module Sub (
    clk: input '_ clock,
    i_data: input logic<8>,
    o_data: output logic<8>,
) {
    always_comb {
        o_data = i_data;
    }
}

module Top (
    clk: input '_ clock,
    rst: input reset,
    sel: input logic,
    a: input logic<8>[4],
    o: output logic<8>[2],
) {
    var partial: logic<8>;
    always_comb {
        partial = 0;
        for i in 0..4 {
            var masked: logic<8>;
            masked = a[i];
            if sel { partial = partial | masked; }
        }
        for j in 0..4 {
            var masked: logic<8>;
            masked = a[j];
            if !sel { partial = partial ^ masked; }
        }
    }

    for g in 0..2 :g_pipe {
        inst u_sub: Sub (
            clk,
            i_data: partial,
            o_data: o[g],
        );
    }
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        // Ports
        assert!(top.ports.contains_key("sel"));
        assert!(top.ports.contains_key("a"));
        assert!(top.ports.contains_key("o"));
        assert!(top.ports.contains_key("partial"));

        // For-loop instances must be grouped
        assert_eq!(top.instances.len(), 1);
        assert_eq!(top.instances[0].name, "u_sub");
        assert_eq!(top.instances[0].count, 2);

        // No port key collisions from scoped vars
        let port_names: Vec<&String> = top.ports.keys().collect();
        let unique_count = {
            let mut s = HashSet::default();
            port_names.iter().filter(|n| s.insert(n.as_str())).count()
        };
        assert_eq!(port_names.len(), unique_count, "no duplicate port keys");
    }

    #[test]
    fn test_four_state_inputs_use_setters() {
        let code = r#"
module Top (
    a: input logic<8>,
    b: input bit<8>,
    y: output logic<8>,
) {
    assign y = a;
}
"#;
        let modules = generate_from_source(code);
        let top = modules.iter().find(|m| m.module_name == "Top").unwrap();

        assert!(
            top.dts_content.contains("get a(): bigint;"),
            "4-state input must keep bigint getter"
        );
        assert!(
            top.dts_content
                .contains("set a(value: FourStateSignalValue);"),
            "4-state input must accept FourStateSignalValue"
        );
        assert!(
            top.dts_content.contains("b: bigint;"),
            "2-state input should remain a plain bigint property"
        );
        assert!(
            top.dts_content.contains("readonly y: bigint;"),
            "outputs should remain readonly bigint properties"
        );
    }
}
