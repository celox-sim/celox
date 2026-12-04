//! Independent Verilator adapter; requires Verilator, make, C++, and GNU timeout.
use crate::frontend::{Staged, stage};
use crate::process::{ProcessBackend, write_if_changed};
use crate::{Backend, BigUint, Design, Result, SignalPath};
use crate::{Frontend, TestCase};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
pub struct Verilator(ProcessBackend);

impl Verilator {
    /// Build a fresh model. Four-state cases must be classified as unsupported
    /// by the runner; Verilator's two-state execution cannot validate them.
    pub fn build(frontend: &dyn Frontend, design: &Design, directory: &Path) -> Result<Self> {
        Self::build_inner(frontend, design, directory, None)
    }

    /// Build a script case as a generated testbench; run it with
    /// `run_testbench`. A failed assertion prints an `@suite assert` line to
    /// `protocol.log`.
    pub fn build_script(
        frontend: &dyn Frontend,
        case: &TestCase,
        directory: &Path,
    ) -> Result<Self> {
        Self::build_inner(frontend, &case.design(), directory, Some(case.script()))
    }

    fn build_inner(
        frontend: &dyn Frontend,
        design: &Design,
        directory: &Path,
        script: Option<&crate::script::ScriptCase>,
    ) -> Result<Self> {
        if design.four_state {
            return Err("Verilator cannot validate four-state expectations".into());
        }
        let Staged {
            directory,
            paths,
            top,
            testbench,
            edges,
        } = stage(
            frontend,
            design,
            directory,
            script,
            // Predefined by Verilator, and by `--timing`.
            &["VERILATOR", "VERILATOR_TIMING"],
        )?;
        write_if_changed(
            &directory.join("vpi_bits.hpp"),
            include_bytes!("vpi_bits.hpp"),
        )?;
        let harness = directory.join("harness.cpp");
        write_if_changed(&harness, include_bytes!("verilator.cpp"))?;
        let build_log = File::create(directory.join("build.log"))?;
        let status = Command::new("timeout")
            .args([
                "120s",
                "verilator",
                "--cc",
                "--exe",
                "--build",
                "-j",
                "1",
                "--vpi",
                "--public-flat-rw",
                "--timing",
                "--assert",
                // Immediate cover pass actions are disabled without user
                // coverage, even when assertions are enabled.
                "--coverage-user",
                "-Wno-fatal",
                "--x-initial",
                "0",
                "--x-assign",
                "0",
                "--prefix",
                "Vdut",
                "--top-module",
            ])
            .arg(&top)
            .arg("--Mdir")
            .arg(directory.join("obj"))
            .arg("-CFLAGS")
            .arg("-O0")
            .arg("-MAKEFLAGS")
            .arg("OPT_FAST=-O0 OPT_SLOW=-O0")
            .args(&paths)
            .arg(&harness)
            .stdout(Stdio::from(build_log.try_clone()?))
            .stderr(Stdio::from(build_log))
            .status()?;
        if !status.success() {
            let message = format!(
                "Verilator build {status}; see {}",
                directory.join("build.log").display()
            );
            let log = fs::read_to_string(directory.join("build.log")).unwrap_or_default();
            return Err(if is_source_rejection(status.code(), &log, &paths) {
                Box::new(crate::CompilationRejected(message))
            } else {
                message.into()
            });
        }

        let mut command = Command::new("timeout");
        command.arg("30s").arg(directory.join("obj/Vdut"));
        if testbench {
            command.arg("+suite_testbench");
        }
        let spawn = if testbench {
            ProcessBackend::spawn_testbench
        } else {
            ProcessBackend::spawn
        };
        Ok(Self(spawn(
            command,
            &directory,
            format!("TOP.{top}"),
            edges,
        )?))
    }
}

// A %Error prefix also covers internal failures, unsupported constructs and
// build infrastructure. Accept only reviewed source diagnostics, checking the
// whole log so a real language error cannot hide a second tool failure.
/// Whether a failed build's log shows only reviewed source diagnostics,
/// that is, a language rejection rather than a tool failure.
pub fn is_source_rejection(code: Option<i32>, log: &str, sources: &[PathBuf]) -> bool {
    if code != Some(1) {
        return false;
    }
    let mut rejected = false;
    let mut source_context = false;
    for line in log.lines().filter(|line| !line.trim().is_empty()) {
        if line
            .strip_prefix("%Error: Exiting due to ")
            .and_then(|s| s.strip_suffix(" error(s)"))
            .is_some_and(|count| count.parse::<usize>().is_ok_and(|n| n > 0))
        {
            source_context = false;
        } else if let Some(error) = line.strip_prefix("%Error-PROCASSWIRE: ") {
            // Table 10-1: a procedural assignment requires a variable.
            if !source_diagnostic(error, sources).is_some_and(|diagnostic| {
                diagnostic.starts_with(
                    "Procedural assignment to wire, perhaps intended var (IEEE 1800-2023 6.5): '",
                ) && diagnostic.ends_with('\'')
            }) {
                return false;
            }
            rejected = true;
            source_context = true;
        } else if let Some(error) = line.strip_prefix("%Error: ") {
            let reviewed = source_diagnostic(error, sources).is_some_and(|diagnostic| {
                diagnostic
                    == "Illegal assignment: types are not assignment compatible (IEEE 1800-2023 7.6)"
                    // IEEE 1800-2023 6.22.2 and 7.6: unpacked arrays of
                    // nonequivalent element types or different sizes.
                    || diagnostic
                        == "Illegal assignment: Array element types are not equivalent (IEEE 1800-2023 6.22.2)"
                    || diagnostic
                        == "Assignment between 2-state and 4-state types requires equivalent element types (IEEE 1800-2023 6.22.2, 7.6)"
                    || diagnostic.starts_with("Illegal assignment: Unmatched array sizes in dimension ")
                    || diagnostic == "Illegal assignment: Unmatched array sizes (IEEE 1800-2023 7.6)"
                    // IEEE 1800-2023 10.9.1: a replication or positional
                    // pattern of another element count, and 7.6: an unpacked
                    // array port connected to a non-array.
                    || diagnostic.starts_with("Assignment pattern missed initializing elements: ")
                    || (diagnostic.starts_with("Illegal input port connection '")
                        && diagnostic.ends_with(
                            "', mismatch between port which is an array, and expression which is not an array. (IEEE 1800-2023 7.6)",
                        ))
                    // IEEE 1800-2023 28.3.6: too many or too few bits for the
                    // terminals of a gate instance array.
                    || (diagnostic.starts_with("Gate primitive connection expects ")
                        && diagnostic.ends_with("(IEEE 1800-2023 28.3.6)"))
                    // IEEE 1800-2023 11.5.1: constant part-select bounds and a
                    // constant indexed part-select width.
                    || diagnostic.starts_with("Expecting expression to be constant, but variable isn't const: '")
                    || diagnostic == "Width of :+ or :- bit slice range isn't a constant"
                    || diagnostic == "First value of [a:b] isn't a constant, maybe you want +: or -:"
                    // IEEE 1800-2023 6.19: enumerator identifiers must be unique.
                    || diagnostic.starts_with("Duplicate declaration of enum value: ")
                    // IEEE 1800-2023 23.3.3.5: an instance array connection width.
                    || (diagnostic.starts_with("Input port connection '")
                        && diagnostic.contains("' as part of a module instance array requires "))
                    // IEEE 1800-2023 6.20.1: a body parameter of a module with a
                    // parameter port list is a localparam.
                    || (diagnostic.starts_with("Instance attempts to override '")
                        && diagnostic.ends_with("' as a parameter, but it is a local parameter"))
                    // IEEE 1800-2023 25.9: a virtual interface of another
                    // interface, or one with a modport assigned to one
                    // without it.
                    || (diagnostic.starts_with("Operator ASSIGN expected '")
                        && diagnostic.contains("' interface on Assign RHS but '")
                        && diagnostic.contains("' is a different interface ('"))
                    || (diagnostic.starts_with(
                        "Operator ASSIGN expected no interface modport on Assign RHS but got '",
                    ) && diagnostic.ends_with("' modport."))
                    // IEEE 1800-2023 11.4.11: the operands of a conditional
                    // that are neither integral nor class types, such as an
                    // integer and `null`, must be equivalent.
                    || diagnostic.starts_with("Incompatible types of operands of condition operator: ")
                    // IEEE 1800-2023 25.9: a value that is not a virtual
                    // interface, such as an integer function result.
                    || (diagnostic.starts_with("Operator ASSIGN expected '")
                        && diagnostic.contains("' interface on Assign RHS but '")
                        && diagnostic.ends_with("' is not an interface."))
                    // IEEE 1800-2023 25.9: an actual of a virtual interface
                    // formal that is not a compatible virtual interface.
                    // IEEE 1800-2023 13.5.2, 6.22.2: a virtual interface
                    // actual of an integral ref formal.
                    || (diagnostic.starts_with("Ref argument requires matching types; port '")
                        && (diagnostic.ends_with("' but connection is 'IFACEREFDTYPE'.")
                            || diagnostic.contains("' but connection is 'virtual interface ")
                                && diagnostic.ends_with("'.")))
                    || (diagnostic.starts_with("Operator TASKREF '")
                        && diagnostic.contains("' expected non-interface on Function Argument but '")
                        && diagnostic.ends_with("' is an interface."))
                    || (diagnostic.starts_with("Virtual interface argument '")
                        && diagnostic.ends_with(
                            "' requires a compatible interface type, parameters, and modport.",
                        ))
            });
            if !reviewed {
                return false;
            }
            rejected = true;
            source_context = true;
        } else if let Some(warning) = line.strip_prefix("%Warning-WIDTHEXPAND: ") {
            if !source_diagnostic(warning, sources).is_some_and(|text| {
                text.starts_with("Operator ASSIGN expects ")
                    || text.starts_with("Operator AND expects ")
                    || text.starts_with("Input port connection '")
            }) {
                return false;
            }
            source_context = true;
        } else if !(source_context
            && (is_diagnostic_context(line)
                || source_diagnostic(line.trim_start(), sources)
                    == Some("... Location of original declaration")))
        {
            return false;
        }
    }
    rejected
}

fn source_diagnostic<'a>(line: &'a str, sources: &[PathBuf]) -> Option<&'a str> {
    sources.iter().find_map(|source| {
        let tail = line.strip_prefix(source.to_str()?)?.strip_prefix(':')?;
        let (number, tail) = tail.split_once(':')?;
        let (column, diagnostic) = tail.split_once(':')?;
        for position in [number, column] {
            position.parse::<usize>().ok().filter(|n| *n > 0)?;
        }
        Some(diagnostic.trim_start())
    })
}

fn is_diagnostic_context(line: &str) -> bool {
    let line = line.trim_start();
    if let Some((number, excerpt)) = line.split_once('|') {
        return number.trim().parse::<usize>().is_ok_and(|n| n > 0)
            || (number.trim().is_empty() && excerpt.chars().all(|c| matches!(c, ' ' | '^' | '~')));
    }
    [
        ": ... note: In instance '",
        ": ... Left-hand data type: '",
        ": ... Right-hand data type: '",
        ": ... Left-hand type: '",
        ": ... Right-hand type: '",
        ": ... Pin data type: '",
        ": ... Expression data type: '",
        "... See the manual at https://verilator.org/verilator_doc.html?",
        "... For warning description see https://verilator.org/warn/WIDTHEXPAND?",
        "... For error description see https://verilator.org/warn/PROCASSWIRE?",
        "... Use \"/* verilator lint_off WIDTHEXPAND */\" and lint_on around source to disable this message.",
    ].iter().any(|prefix| line.starts_with(prefix))
}

impl Backend for Verilator {
    fn run_testbench(&mut self) -> Result<()> {
        self.0.run_testbench()
    }
    fn write(&mut self, signal: &SignalPath, payload: BigUint, mask: BigUint) -> Result<()> {
        if mask != BigUint::default() {
            return Err("Verilator cannot drive X/Z".into());
        }
        self.0.write(signal, payload, mask)
    }
    fn read(&mut self, signal: &SignalPath) -> Result<(BigUint, BigUint)> {
        self.0.read(signal)
    }
    fn eval_comb(&mut self) -> Result<()> {
        self.0.eval_comb()
    }
    fn tick(&mut self, event: &str) -> Result<()> {
        self.0.tick(event)
    }
}
