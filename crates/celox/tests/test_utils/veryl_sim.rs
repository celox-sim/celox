//! Adapter that wraps `veryl_simulator::Simulator` with an API compatible
//! with Celox's `Simulator<B>`, so that the same test body produced by
//! `all_backends!` compiles for the Veryl reference backend.
#![allow(dead_code)]

use celox::{AddrLookupError, RuntimeErrorCode};
use num_bigint::BigUint;
use std::path::Path;
use veryl_analyzer::ir as air;
use veryl_analyzer::value::{Value, ValueBigUint, ValueU64};
use veryl_analyzer::{Analyzer, Context, attribute_table, symbol_table};
use veryl_metadata::Metadata;
use veryl_parser::Parser;
use veryl_simulator::Simulator as VerylSim;
use veryl_simulator::ir::{
    Config, Event, Variable, build_ir, read_native_value, write_native_value,
};
use veryl_simulator::sim_status::SimStatus;

// ---------------------------------------------------------------------------
// Handle types (Copy, like Celox's SignalRef / EventRef)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct VerylSignalRef(usize);

#[derive(Clone, Copy, Debug)]
pub struct VerylEventRef(usize);

// ---------------------------------------------------------------------------
// IO context (for `modify(|io| io.set(...))`)
// ---------------------------------------------------------------------------

pub struct VerylIOContext<'a> {
    sim: &'a mut VerylSim,
    names: &'a [String],
    input_written: &'a mut bool,
}

impl VerylIOContext<'_> {
    fn note_input_write(&mut self) {
        *self.input_written = true;
    }

    pub fn set<T: Copy>(&mut self, signal: VerylSignalRef, val: T) {
        self.note_input_write();
        let name = &self.names[signal.0];
        set_port(self.sim, name, t_to_value(val));
    }

    pub fn set_wide(&mut self, signal: VerylSignalRef, val: BigUint) {
        self.note_input_write();
        let name = &self.names[signal.0];
        let width = val.bits() as usize;
        set_port(self.sim, name, Value::new_biguint(val, width.max(1), false));
    }

    pub fn set_four_state(&mut self, signal: VerylSignalRef, val: BigUint, mask: BigUint) {
        self.note_input_write();
        let name = &self.names[signal.0];
        let width = port_width(self.sim, name);
        set_port(self.sim, name, four_state_value(val, mask, width));
    }
}

// ---------------------------------------------------------------------------
// Value conversion helpers
// ---------------------------------------------------------------------------

fn t_to_value<T: Copy>(val: T) -> Value {
    let size = std::mem::size_of::<T>();
    let width = size * 8;
    let mut bytes = vec![0u8; size];
    unsafe {
        std::ptr::copy_nonoverlapping(&val as *const T as *const u8, bytes.as_mut_ptr(), size);
    }
    Value::new_biguint(BigUint::from_bytes_le(&bytes), width, false)
}

fn value_to_biguint(v: Value) -> BigUint {
    v.payload().into_owned()
}

fn four_state_value(payload: BigUint, mask: BigUint, width: usize) -> Value {
    // Celox encodes X as (1, 1) and Z as (0, 1), while Veryl uses the
    // opposite payload bit for masked values. Translate at the adapter boundary.
    native_value(payload ^ &mask, mask, width)
}

fn native_value(payload: BigUint, mask: BigUint, width: usize) -> Value {
    if width <= 64 {
        let payload = payload.to_u64_digits().first().copied().unwrap_or(0);
        let mask_xz = mask.to_u64_digits().first().copied().unwrap_or(0);
        Value::U64(ValueU64 {
            payload,
            mask_xz,
            width: width as u32,
            signed: false,
        })
    } else {
        Value::BigUint(ValueBigUint {
            payload: Box::new(payload),
            mask_xz: Box::new(mask),
            width: width as u32,
            signed: false,
        })
    }
}

// Simulator::get and ::set address only element zero. The shared suite
// flattens unpacked ports with element zero in the least significant bits.
fn port<'a>(sim: &'a VerylSim, name: &str) -> Option<&'a Variable> {
    use std::str::FromStr;
    let path = air::VarPath::from_str(name).ok()?;
    sim.ir.variable(sim.ir.ports.get(&path)?)
}

fn port_width(sim: &VerylSim, name: &str) -> usize {
    let x = port(sim, name).unwrap_or_else(|| panic!("port '{name}' not found in veryl-simulator"));
    x.width * x.current_values.len()
}

fn set_port(sim: &mut VerylSim, name: &str, val: Value) {
    let Some(x) = port(sim, name).filter(|x| x.current_values.len() > 1) else {
        return sim.set(name, val);
    };
    let mask = (BigUint::from(1u8) << x.width) - 1u8;
    let payload = val.payload();
    let xz = val.mask_xz();
    for (i, &ptr) in x.current_values.iter().enumerate() {
        let offset = i * x.width;
        let part = native_value(
            (payload.as_ref() >> offset) & &mask,
            (xz.as_ref() >> offset) & &mask,
            x.width,
        );
        // SAFETY: the exclusively borrowed simulator owns each port element's
        // native storage, including its mask when four-state mode is active.
        unsafe {
            write_native_value(ptr, x.native_bytes, sim.ir.use_4state, &part);
        }
    }
    sim.mark_ff_written();
}

fn read_signal(sim: &mut VerylSim, name: &str) -> Value {
    let value = sim
        .get(name)
        .or_else(|| sim.get_var(name))
        .unwrap_or_else(|| panic!("signal '{name}' not found in veryl-simulator"));
    let Some(x) = port(sim, name).filter(|x| x.current_values.len() > 1) else {
        return value;
    };
    let mut payload = value.payload().into_owned();
    let mut mask = value.mask_xz().into_owned();
    for (i, &ptr) in x.current_values.iter().enumerate().skip(1) {
        // SAFETY: get settled the design. Each pointer is owned by the live
        // simulator and uses the same storage layout as element zero.
        let part = unsafe {
            read_native_value(
                ptr,
                x.native_bytes,
                sim.ir.use_4state,
                x.width as u32,
                false,
            )
        };
        payload |= part.payload().as_ref() << (i * x.width);
        mask |= part.mask_xz().as_ref() << (i * x.width);
    }
    native_value(payload, mask, x.width * x.current_values.len())
}

fn is_non_progressing_loop_diagnostic(message: &str) -> bool {
    let Some(rest) =
        message.strip_prefix("for-loop step does not advance the loop variable (stuck at ")
    else {
        return false;
    };
    let Some((stuck_at, location)) = rest.split_once(") at ") else {
        return false;
    };
    if stuck_at.parse::<u64>().is_err() {
        return false;
    }

    let mut location = location.rsplitn(3, ':');
    let Some(column) = location.next() else {
        return false;
    };
    let Some(line) = location.next() else {
        return false;
    };
    let Some(_source) = location.next() else {
        return false;
    };
    line.parse::<u32>().is_ok() && column.parse::<u32>().is_ok()
}

fn take_runtime_error(status: &mut SimStatus) -> Result<(), RuntimeErrorCode> {
    if !status.has_fatal() {
        // `$assert_continue` reports are not execution errors for this adapter,
        // but must not leak into the next comparison test.
        let _ = status.take_failure();
        return Ok(());
    }

    let Some(message) = status.take_failure() else {
        return Ok(());
    };
    if is_non_progressing_loop_diagnostic(&message) {
        Err(RuntimeErrorCode::DetectedTrueLoop)
    } else {
        Err(RuntimeErrorCode::Fatal {
            message,
            signals: Vec::new(),
        })
    }
}

// ---------------------------------------------------------------------------
// Adapter
// ---------------------------------------------------------------------------

pub struct VerylSimAdapter {
    sim: VerylSim,
    /// Evaluation is deferred until the first observation or explicit settle.
    /// Keep initial diagnostics until the caller observes them or drives input.
    initial_diagnostics_pending: bool,
    /// Signal name table: VerylSignalRef(i) → names[i]
    names: Vec<String>,
    /// Event table: VerylEventRef(i) → events[i]
    events: Vec<Event>,
}

impl VerylSimAdapter {
    fn discard_initial_diagnostics(&mut self) {
        if self.initial_diagnostics_pending {
            self.sim.status.reset();
            self.initial_diagnostics_pending = false;
        }
    }

    fn finish_runtime_operation(&mut self) -> Result<(), RuntimeErrorCode> {
        self.initial_diagnostics_pending = false;
        take_runtime_error(&mut self.sim.status)
    }

    pub fn signal(&mut self, name: &str) -> VerylSignalRef {
        // Reuse existing entry if present
        if let Some(idx) = self.names.iter().position(|n| n == name) {
            return VerylSignalRef(idx);
        }
        let idx = self.names.len();
        self.names.push(name.to_string());
        VerylSignalRef(idx)
    }

    pub fn event(&mut self, port: &str) -> VerylEventRef {
        self.try_event(port)
            .unwrap_or_else(|_| panic!("event '{port}' not found in veryl-simulator"))
    }

    pub fn modify<F>(&mut self, f: F) -> Result<(), RuntimeErrorCode>
    where
        F: FnOnce(&mut VerylIOContext<'_>),
    {
        let mut input_written = false;
        {
            let mut ctx = VerylIOContext {
                sim: &mut self.sim,
                names: &self.names,
                input_written: &mut input_written,
            };
            f(&mut ctx);
        }
        if input_written && self.initial_diagnostics_pending {
            // A previous read may have settled provisional input values.
            // Replace those diagnostics with a settle after the first write;
            // constant processes must run again even though they do not depend
            // on the input that changed.
            self.sim.status.reset();
            self.initial_diagnostics_pending = false;
            self.sim.mark_comb_dirty();
        }
        self.sim.ensure_comb_updated();
        self.finish_runtime_operation()
    }

    pub fn get(&mut self, signal: VerylSignalRef) -> BigUint {
        let name = &self.names[signal.0];
        value_to_biguint(read_signal(&mut self.sim, name))
    }

    pub fn get_as<T: Default + Copy>(&mut self, signal: VerylSignalRef) -> T {
        let biguint = self.get(signal);
        let mut result = T::default();
        let bytes = biguint.to_bytes_le();
        let size = std::mem::size_of::<T>();
        let copy_len = bytes.len().min(size);
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                &mut result as *mut T as *mut u8,
                copy_len,
            );
        }
        result
    }

    pub fn get_four_state(&mut self, signal: VerylSignalRef) -> (BigUint, BigUint) {
        let name = &self.names[signal.0];
        let value = read_signal(&mut self.sim, name);
        let mask = value.mask_xz().into_owned();
        (value.payload().into_owned() ^ &mask, mask)
    }

    pub fn tick(&mut self, event: VerylEventRef) -> Result<(), RuntimeErrorCode> {
        self.sim.step(&self.events[event.0]);
        self.finish_runtime_operation()
    }

    pub fn set<T: Copy>(&mut self, signal: VerylSignalRef, val: T) {
        self.discard_initial_diagnostics();
        let name = &self.names[signal.0];
        set_port(&mut self.sim, name, t_to_value(val));
        self.sim.mark_comb_dirty();
    }

    pub fn set_wide(&mut self, signal: VerylSignalRef, val: BigUint) {
        self.discard_initial_diagnostics();
        let name = &self.names[signal.0];
        let width = val.bits() as usize;
        set_port(
            &mut self.sim,
            name,
            Value::new_biguint(val, width.max(1), false),
        );
        self.sim.mark_comb_dirty();
    }

    pub fn set_four_state(&mut self, signal: VerylSignalRef, val: BigUint, mask: BigUint) {
        self.discard_initial_diagnostics();
        let name = &self.names[signal.0];
        let width = port_width(&self.sim, name);
        set_port(&mut self.sim, name, four_state_value(val, mask, width));
        self.sim.mark_comb_dirty();
    }

    pub fn child_signal(&mut self, instance_path: &[(&str, usize)], var: &str) -> VerylSignalRef {
        let mut parts = Vec::new();
        for (name, _idx) in instance_path {
            parts.push(*name);
        }
        parts.push(var);
        let joined = parts.join(".");
        self.signal(&joined)
    }

    pub fn try_signal(&mut self, name: &str) -> Result<VerylSignalRef, AddrLookupError> {
        Ok(self.signal(name))
    }

    pub fn eval_comb(&mut self) -> Result<(), RuntimeErrorCode> {
        self.sim.ensure_comb_updated();
        self.finish_runtime_operation()
    }

    pub fn try_event(&mut self, port: &str) -> Result<VerylEventRef, AddrLookupError> {
        // A reset port is a reset event: stepping it as a clock event never
        // runs the `if_reset` branches.
        self.sim
            .get_reset(port)
            .or_else(|| self.sim.get_clock(port))
            .map(|ev| {
                let idx = self.events.len();
                self.events.push(ev);
                VerylEventRef(idx)
            })
            .ok_or_else(|| AddrLookupError::VariableNotFound {
                path: port.to_string(),
            })
    }
}

// ---------------------------------------------------------------------------
// Builder
// ---------------------------------------------------------------------------

fn check_analyzer_errors(
    phase: &str,
    errors: Vec<veryl_analyzer::AnalyzerError>,
) -> Result<(), String> {
    let errors: Vec<_> = errors
        .into_iter()
        .filter(veryl_analyzer::AnalyzerError::is_error)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("Veryl {phase} errors: {errors:?}"))
    }
}

fn clear_function_argument_values(component: &mut air::Component) {
    let (variables, functions) = match component {
        air::Component::Module(module) => (&mut module.variables, &module.functions),
        air::Component::Interface(interface) => (&mut interface.variables, &interface.functions),
        air::Component::SystemVerilog(_) => return,
    };
    for function in functions.values() {
        for body in &function.functions {
            for id in body.arg_map.values() {
                if let Some(variable) = variables.get_mut(id)
                    && matches!(variable.kind, air::VarKind::Input | air::VarKind::Inout)
                {
                    // Veryl 0.22.1's function-loop lowering evaluates bounds
                    // using values left by constant evaluation of other calls.
                    // A formal argument has no value until this call executes.
                    // Clearing that analysis scratch keeps runtime bounds from
                    // being unrolled while retaining literal/parameter loops.
                    variable.value.clear();
                }
            }
        }
    }
    if let air::Component::Module(module) = component {
        for declaration in &mut module.declarations {
            if let air::Declaration::Inst(instance) = declaration {
                clear_function_argument_values(std::sync::Arc::make_mut(&mut instance.component));
            }
        }
    }
}

pub fn build_veryl_adapter(
    sources: &[(&str, &Path)],
    top: &str,
    use_4state: bool,
) -> VerylSimAdapter {
    try_build_veryl_adapter(sources, top, use_4state).unwrap_or_else(|error| panic!("{error}"))
}

/// Only analyzer diagnostics are language rejections. Keep simulator IR
/// failures distinct so unsupported designs cannot pass a negative case.
pub fn try_build_veryl_adapter(
    sources: &[(&str, &Path)],
    top: &str,
    use_4state: bool,
) -> Result<VerylSimAdapter, String> {
    // Clear global tables (same as Celox does)
    symbol_table::clear();
    attribute_table::clear();

    let metadata = Metadata::create_default("prj").unwrap();
    let analyzer = Analyzer::new(&metadata);

    let mut parsers = Vec::new();
    for (code, path) in sources {
        let parsed = Parser::parse(code, path).unwrap();
        check_analyzer_errors(
            "analyze_pass1",
            analyzer.analyze_pass1("prj", &parsed.veryl),
        )?;
        parsers.push(parsed);
    }

    check_analyzer_errors("analyze_post_pass1", Analyzer::analyze_post_pass1())?;

    let mut context = Context::default();
    let mut ir = air::Ir::default();
    for parsed in &parsers {
        check_analyzer_errors(
            "analyze_pass2",
            analyzer.analyze_pass2(&parsed.veryl, &mut context, Some(&mut ir)),
        )?;
    }
    check_analyzer_errors("analyze_pass2 context", context.drain_errors())?;
    check_analyzer_errors("analyze_post_pass2", Analyzer::analyze_post_pass2(&ir))?;

    for component in &mut ir.components {
        clear_function_argument_values(component);
    }

    let top_id = veryl_parser::resource_table::insert_str(top);
    let config = Config {
        use_4state,
        use_jit: false,
        ..Default::default()
    };

    let sim_ir = build_ir(&ir, top_id, &config).unwrap_or_else(|e| {
        panic!("veryl-simulator build_ir failed: {e:?}");
    });

    // Do not execute the design with provisional zero inputs. In particular,
    // an unsigned reverse loop may not terminate before its bounds are driven.
    // Veryl's get/get_var already settle lazily; modify/eval_comb do so explicitly.
    let sim = VerylSim::new(sim_ir, None);

    Ok(VerylSimAdapter {
        sim,
        initial_diagnostics_pending: true,
        names: Vec::new(),
        events: Vec::new(),
    })
}
