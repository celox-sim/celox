#![cfg(any(
    all(target_arch = "x86_64", not(feature = "arm64-codegen")),
    target_arch = "aarch64"
))]

use std::sync::Arc;

use celox::native_backend::NativeImageContainerError;
use celox::{
    NativeBackend, NativeProgramInstance, NativeProgramLoadError, SharedNativeCode,
    SignalDirection, SimBackend, Simulator,
};

fn trusted_instance(image: celox::NativeProgramImage) -> NativeProgramInstance {
    // Safety: tests execute only images produced in-process by the Celox compiler.
    unsafe { NativeProgramInstance::from_image(image) }.unwrap()
}

fn trusted_attached_instance(bytes: &[u8]) -> NativeProgramInstance {
    // Safety: callers pass containers created in-process by these tests.
    unsafe { NativeProgramInstance::from_attached_bytes(bytes) }.unwrap()
}

const ADDER: &str = r#"
    module Top (
        a: input logic<8>,
        b: input logic<8>,
        sum: output logic<8>,
    ) {
        assign sum = a + b;
    }
"#;

const NATIVE_IMAGE_TRAILER_SIZE: usize = 32;
const NATIVE_IMAGE_VERSION_OFFSET: usize = 8;

const FF: &str = r#"
    module Top (
        i_clk: input  clock,
        i_rst: input  reset,
        d:     input  logic<8>,
        q:     output logic<8>,
    ) {
        always_ff (i_clk, i_rst) {
            if_reset {
                q = 0;
            } else {
                q = d;
            }
        }
    }
"#;

const HIERARCHICAL: &str = r#"
    module Child (
        i: input signed logic<8>,
        o: output logic<8>,
    ) {
        var state: logic<8>;
        always_comb {
            state = i;
            o = state;
        }
    }

    module Top (
        a: input signed logic<8>,
        y: output logic<8>,
    ) {
        inst u_child: Child (
            i: a,
            o: y,
        );
    }
"#;

const INDEXED_HIERARCHY: &str = r#"
    module Leaf {}

    module Top {
        inst one: Leaf [1];
    }
"#;

#[cfg(target_arch = "x86_64")]
type CopiedNativeFunc = unsafe extern "sysv64" fn(*mut u8) -> i64;
#[cfg(target_arch = "aarch64")]
type CopiedNativeFunc = unsafe extern "C" fn(*mut u8) -> i64;

#[test]
fn shared_code_packs_every_function_into_one_image() {
    let sim = Simulator::builder(FF, "Top").build().unwrap();
    let shared = sim.shared_code();
    let entries = shared.code_entries();
    let image = shared.code_image();

    assert!(entries.len() > 1, "FF design should emit multiple entries");
    assert_eq!(entries[0].name, "eval_comb");
    for (index, entry) in entries.iter().enumerate() {
        assert_eq!(entry.offset % 16, 0, "unaligned entry {entry:?}");
        assert!(entry.size > 0, "empty entry {entry:?}");
        assert!(entry.offset + entry.size <= image.len());
        if let Some(next) = entries.get(index + 1) {
            assert!(entry.offset + entry.size <= next.offset);
        }
    }
}

#[test]
fn ordinary_images_do_not_duplicate_combinational_entries_for_force_support() {
    let ordinary = Simulator::builder(ADDER, "Top")
        .opt_level(celox::OptLevel::O0)
        .build()
        .unwrap();
    assert!(
        ordinary
            .shared_code()
            .code_entries()
            .iter()
            .all(|entry| !entry.name.starts_with("eval_comb_unit["))
    );

    let force_capable = Simulator::builder(ADDER, "Top")
        .opt_level(celox::OptLevel::O0)
        .native_force_support(true)
        .build()
        .unwrap();
    assert!(
        force_capable
            .shared_code()
            .code_entries()
            .iter()
            .any(|entry| entry.name.starts_with("eval_comb_unit["))
    );
}

#[test]
fn copied_native_image_executes_from_recorded_entry_offset() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let shared = sim.shared_code();
    let eval_comb = shared
        .code_entries()
        .iter()
        .find(|entry| entry.name == "eval_comb")
        .unwrap();
    let copied = celox::native_backend::jit_mem::JitCode::new(shared.code_image()).unwrap();
    let entry_ptr = copied.entry_ptr(eval_comb.offset).unwrap();
    // Safety: the entry metadata and image were produced together, and this
    // test preserves the complete image while resolving the copied base.
    let eval_comb = unsafe { std::mem::transmute::<*const u8, CopiedNativeFunc>(entry_ptr) };

    let a = sim.signal_layout(sim.signal("a"));
    let b = sim.signal_layout(sim.signal("b"));
    let sum = sim.signal_layout(sim.signal("sum"));
    let mut backend = NativeBackend::from_shared(shared);
    backend.set(a, 19u8);
    backend.set(b, 23u8);
    let (state, _) = backend.memory_as_mut_ptr();
    assert_eq!(unsafe { eval_comb(state) }, 0);
    assert_eq!(backend.get_as::<u8>(sum), 42);
}

#[test]
fn precompiled_runtime_reattaches_pointer_free_program_image() {
    let sim = Simulator::builder(FF, "Top").build().unwrap();
    let image = sim.shared_code().program_image().clone();
    // Safety: the image was produced in-process above.
    let reloaded = Arc::new(unsafe { SharedNativeCode::from_image(image) }.unwrap());
    let mut backend = NativeBackend::from_shared(reloaded);
    let clock = backend.id_to_event_slice()[0];
    let reset = sim.signal_layout(sim.signal("i_rst"));
    let data = sim.signal_layout(sim.signal("d"));
    let output = sim.signal_layout(sim.signal("q"));

    backend.set(reset, 1u8);
    backend.set(data, 77u8);
    backend.eval_comb().unwrap();
    backend.eval_apply_ff_at(clock).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(output), 77);
}

#[test]
fn native_program_image_round_trips_through_appended_runtime() {
    const RUNTIME_PREFIX: &[u8] = b"\x7fELFprecompiled-celox-runtime";

    let sim = Simulator::builder(FF, "Top").build().unwrap();
    let encoded = sim
        .shared_code()
        .program_image()
        .append_to_runtime(RUNTIME_PREFIX)
        .unwrap();
    assert_eq!(&encoded[..RUNTIME_PREFIX.len()], RUNTIME_PREFIX);

    let appended = celox::NativeProgramImage::discover_appended(&encoded)
        .unwrap()
        .unwrap();
    assert_eq!(appended.runtime_len, RUNTIME_PREFIX.len());
    assert_eq!(appended.image.code_image(), sim.shared_code().code_image());
    assert_eq!(
        appended.image.code_entries(),
        sim.shared_code().code_entries()
    );
    assert_eq!(
        appended.image.reflection(),
        sim.shared_code().program_image().reflection()
    );

    // Safety: the attached image was produced in-process above.
    let reloaded = Arc::new(unsafe { SharedNativeCode::from_image(appended.image) }.unwrap());
    let mut backend = NativeBackend::from_shared(reloaded);
    let clock = backend.id_to_event_slice()[0];
    let reset = sim.signal_layout(sim.signal("i_rst"));
    let data = sim.signal_layout(sim.signal("d"));
    let output = sim.signal_layout(sim.signal("q"));
    backend.set(reset, 1u8);
    backend.set(data, 91u8);
    backend.eval_comb().unwrap();
    backend.eval_apply_ff_at(clock).unwrap();
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(output), 91);
}

#[test]
fn native_program_image_carries_source_independent_design_reflection() {
    let sim = Simulator::builder(HIERARCHICAL, "Top").build().unwrap();
    let compiled = sim.shared_code();
    let image = compiled.program_image();
    let reflection = image.reflection();

    let (_, root) = reflection.scope_by_name("Top").unwrap();
    assert_eq!(root.name, "Top");
    assert_eq!(root.module_name, "Top");
    assert!(root.parent.is_none());
    let (_, child) = reflection.scope_by_name("Top.u_child").unwrap();
    assert_eq!(child.name, "u_child");
    assert_eq!(child.module_name, "Child");
    assert_eq!(
        child.parent.unwrap(),
        reflection.scope_by_name("Top").unwrap().0
    );

    let (_, input) = reflection.signal_by_name("Top.a").unwrap();
    assert_eq!(input.direction, SignalDirection::Input);
    assert!(input.signed);
    assert_eq!(input.signal.width, 8);
    let (_, child_input) = reflection.signal_by_name("Top.u_child.i").unwrap();
    assert_eq!(child_input.direction, SignalDirection::Input);
    assert!(child_input.signed);
    let (_, child_state) = reflection.signal_by_name("Top.u_child.state").unwrap();
    assert_eq!(child_state.direction, SignalDirection::Internal);

    let input = input.signal;
    let output = reflection.signal_by_name("Top.y").unwrap().1.signal;
    // Safety: the image was produced in-process above.
    let shared = Arc::new(unsafe { SharedNativeCode::from_image(image.clone()) }.unwrap());
    let mut backend = NativeBackend::from_shared(shared);
    backend.set(input, 0xa5u8);
    backend.eval_comb().unwrap();
    assert_eq!(backend.get_as::<u8>(output), 0xa5);
}

#[test]
fn native_program_reflection_only_indexes_declared_instance_arrays() {
    let sim = Simulator::builder(INDEXED_HIERARCHY, "Top")
        .build()
        .unwrap();
    let compiled = sim.shared_code();
    let image = compiled.program_image();
    let reflection = image.reflection();

    assert!(reflection.scope_by_name("Top.one[0]").is_some());
    assert!(reflection.scope_by_name("Top.one").is_none());
}

#[test]
fn precompiled_runtime_instance_loads_and_runs_attached_bytes_without_source() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let attached = sim
        .shared_code()
        .program_image()
        .append_to_runtime(b"precompiled runtime")
        .unwrap();
    drop(sim);

    let mut runtime = trusted_attached_instance(&attached);
    let a = runtime.signal_ref("Top.a").unwrap();
    let b = runtime.signal_ref("Top.b").unwrap();
    let sum = runtime.signal_ref("Top.sum").unwrap();
    runtime.backend_mut().set(a, 100u8);
    runtime.backend_mut().set(b, 27u8);
    runtime.eval_comb().unwrap();
    assert_eq!(runtime.backend().get_as::<u8>(sum), 127);

    assert!(matches!(
        // Safety: no image is present, so no machine code can be executed.
        unsafe { NativeProgramInstance::from_attached_bytes(b"plain runtime") },
        Err(NativeProgramLoadError::MissingImage)
    ));
}

#[test]
fn precompiled_runtime_restores_initial_state_and_settles_outputs() {
    let directory = tempfile::tempdir().unwrap();
    let memory_path = directory.path().join("initial.hex");
    std::fs::write(&memory_path, "2a\n00\n").unwrap();
    let source = format!(
        r#"
            module Top (out: output logic<8>) {{
                #[allow(initial_assign)]
                var mem: logic<8>[2];
                initial {{
                    $readmemh("{}", mem);
                }}
                assign out = mem[0] + 8'd1;
            }}
        "#,
        memory_path.to_string_lossy().replace('\\', "/")
    );
    let sim = Simulator::builder(&source, "Top").build().unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let runtime = trusted_instance(image);
    let output = runtime.signal_ref("Top.out").unwrap();
    assert_eq!(runtime.backend().get_as::<u8>(output), 0x2b);
}

#[test]
fn precompiled_runtime_preserves_comb_runtime_events() {
    let sim = Simulator::builder(
        r#"
            module Top (a: input logic<8>, y: output logic<8>) {
                always_comb {
                    y = a + 8'd1;
                    $display("y=%0d", y);
                }
            }
        "#,
        "Top",
    )
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    assert_eq!(
        bare(runtime.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"y=1".to_vec(),
        }]
    );

    let input = runtime.signal_ref("Top.a").unwrap();
    runtime.backend_mut().set(input, 6u8);
    runtime.settle_active_edges(&[]).unwrap();
    assert_eq!(
        bare(runtime.drain_runtime_events()),
        vec![celox::RuntimeEvent::Display {
            message: b"y=7".to_vec(),
        }]
    );
}

#[test]
fn ordinary_precompiled_runtime_rejects_force_operations() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    let input = runtime.reflection().signal_by_name("Top.a").unwrap().0;
    assert!(!runtime.force_signal(input, 7u8.into(), 0u8.into()));
}

#[test]
fn force_support_preserves_store_boundaries_at_the_default_opt_level() {
    let sim = Simulator::builder(
        r#"
            module Top (
                a: input logic<8>,
                x: output logic<8>,
                y: output logic<8>,
            ) {
                assign x = a;
                assign y = x;
            }
        "#,
        "Top",
    )
    .native_force_support(true)
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    let input = runtime.signal_ref("Top.a").unwrap();
    let forced = runtime.reflection().signal_by_name("Top.x").unwrap().0;
    let output = runtime.signal_ref("Top.y").unwrap();
    assert!(runtime.force_signal(forced, 99u8.into(), 0u8.into()));
    runtime.backend_mut().set(input, 7u8);
    runtime.eval_comb().unwrap();
    assert_eq!(runtime.backend().get_as::<u8>(output), 99);
}

#[test]
fn precompiled_runtime_formats_events_with_the_host_time() {
    let sim = Simulator::builder(
        r#"
            module Top () {
                always_comb {
                    $display("time=%t");
                }
            }
        "#,
        "Top",
    )
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    assert_eq!(
        bare(
            runtime.drain_runtime_events_with_context(celox::RuntimeFormatContext {
                tb_time: Some(37),
                scope: None,
            })
        ),
        vec![celox::RuntimeEvent::Display {
            message: b"time=37".to_vec(),
        }]
    );
}

#[test]
fn precompiled_runtime_rejects_overwritten_runtime_events() {
    let sim = Simulator::builder(
        r#"
            module Top () {
                always_comb {
                    for i in 0..1025 {
                        $display("event=%0d", i);
                    }
                }
            }
        "#,
        "Top",
    )
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    // Safety: the image was produced in-process above.
    let error = match unsafe { NativeProgramInstance::from_image(image) } {
        Ok(_) => panic!("overflowed runtime events must reject the image instance"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("missed 1 runtime events"));
}

#[test]
fn forced_comb_runtime_events_preserve_procedural_order() {
    let sim = Simulator::builder(
        r#"
            module Top (a: input logic<8>, x: output logic<8>) {
                always_comb {
                    $display("before=%0d", x);
                    x = a;
                    $display("after=%0d", x);
                }
            }
        "#,
        "Top",
    )
    .opt_level(celox::OptLevel::O0)
    .native_force_support(true)
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    bare(runtime.drain_runtime_events());
    let input = runtime.reflection().signal_by_name("Top.a").unwrap().0;
    assert!(runtime.force_signal(input, 7u8.into(), 0u8.into()));
    runtime.eval_comb().unwrap();
    assert_eq!(
        bare(runtime.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Display {
                message: b"before=0".to_vec(),
            },
            celox::RuntimeEvent::Display {
                message: b"after=7".to_vec(),
            },
        ]
    );
    let output = runtime.signal_ref("Top.x").unwrap();
    assert_eq!(runtime.backend().get_as::<u8>(output), 7);
}

#[test]
fn forced_store_does_not_replace_a_shared_rhs_for_other_destinations() {
    let sim = Simulator::builder(
        r#"
            module Top (
                a: input logic<8>,
                x: output logic<8>,
                y: output logic<8>,
            ) {
                always_comb {
                    x = a;
                    y = a;
                }
            }
        "#,
        "Top",
    )
    .opt_level(celox::OptLevel::O0)
    .native_force_support(true)
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    let input = runtime.reflection().signal_by_name("Top.a").unwrap().0;
    let input = runtime.reflection().signal(input).unwrap().signal;
    let forced = runtime.reflection().signal_by_name("Top.x").unwrap().0;
    let output = runtime.signal_ref("Top.y").unwrap();
    assert!(runtime.force_signal(forced, 99u8.into(), 0u8.into()));
    runtime.backend_mut().set(input, 7u8);
    runtime.eval_comb().unwrap();

    assert_eq!(runtime.backend().get_as::<u8>(output), 7);
}

#[test]
fn precompiled_runtime_distinguishes_write_from_display() {
    let sim = Simulator::builder(
        r#"
            module Top (a: input logic) {
                always_comb {
                    $write("a");
                    $display("b");
                }
            }
        "#,
        "Top",
    )
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    assert_eq!(
        bare(runtime.drain_runtime_events()),
        vec![
            celox::RuntimeEvent::Write {
                message: b"a".to_vec(),
            },
            celox::RuntimeEvent::Display {
                message: b"b".to_vec(),
            },
        ]
    );
}

#[test]
fn precompiled_runtime_reports_fatal_assertions() {
    let sim = Simulator::builder(
        r#"
            module Top (a: input logic<8>) {
                always_comb {
                    $assert(a != 8'd1, "fatal a=%0d", a);
                }
            }
        "#,
        "Top",
    )
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    bare(runtime.drain_runtime_events());
    let input = runtime.signal_ref("Top.a").unwrap();
    runtime.backend_mut().set(input, 1u8);
    let error = runtime.settle_active_edges(&[]).unwrap_err();
    assert!(error.to_string().contains("fatal a=1"));
    assert_eq!(
        bare(runtime.drain_runtime_events()),
        vec![celox::RuntimeEvent::Report(celox::Report::new(
            celox::Severity::Fatal,
            b"fatal a=1".to_vec()
        ))]
    );
}

#[test]
fn precompiled_runtime_reports_sequential_fatal_assertions() {
    let sim = Simulator::builder(
        r#"
            module Top (clk: input clock) {
                always_ff (clk) {
                    $assert(1'b0, "ff fatal");
                }
            }
        "#,
        "Top",
    )
    .build()
    .unwrap();
    let image = sim.shared_code().program_image().clone();
    drop(sim);

    let mut runtime = trusted_instance(image);
    bare(runtime.drain_runtime_events());
    let clock = runtime.signal("Top.clk").unwrap().clone();
    runtime.backend_mut().set(clock.signal, 1u8);
    let error = runtime
        .settle_active_edges(&[clock.state_address])
        .unwrap_err();
    assert!(error.to_string().contains("ff fatal"));
    assert_eq!(
        bare(runtime.drain_runtime_events()),
        vec![celox::RuntimeEvent::Report(celox::Report::new(
            celox::Severity::Fatal,
            b"ff fatal".to_vec()
        ))]
    );
}

#[test]
fn native_program_image_rejects_corrupt_appended_payload() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .append_to_runtime(b"runtime")
        .unwrap();
    encoded["runtime".len()] ^= 0x80;

    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::ChecksumMismatch)
    ));
    assert!(
        celox::NativeProgramImage::discover_appended(b"ordinary runtime")
            .unwrap()
            .is_none()
    );
}

/// Earlier runtimes use different scheduler, heap or constraint program formats.
#[test]
fn native_program_image_rejects_older_runtime_schemas() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE + NATIVE_IMAGE_VERSION_OFFSET;
    for version in [77u16, 78, 79, 82, 83, 84, 85, 86, 87, 88, 89] {
        encoded[start..start + 2].copy_from_slice(&version.to_le_bytes());
        assert!(matches!(
            celox::NativeProgramImage::discover_appended(&encoded),
            Err(NativeImageContainerError::UnsupportedVersion(old)) if old == version
        ));
    }
}

/// Version 20 requires the runtime-resolved floating-point helper table prefix.
#[test]
fn native_program_image_rejects_v19_before_loading_float_helper_abi() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&19u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(19))
    ));
}

/// Version 39 replaces the initializer flag with a process phase.
#[test]
fn native_program_image_rejects_v38_before_decoding_process_kinds() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&38u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(38))
    ));
}

/// Version 38 adds host operand value kinds to the runtime metadata.
#[test]
fn native_program_image_rejects_v37_before_decoding_host_operand_value_kinds() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&37u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(37))
    ));
}

/// Version 17 adds synchronous host requests to the runtime metadata.
#[test]
fn native_program_image_rejects_v16_before_decoding_host_request_schema() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&16u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(16))
    ));
}

/// Version 21 retains declared unpacked bounds in runtime and VPI metadata.
#[test]
fn native_program_image_rejects_v20_before_decoding_unpacked_bound_schema() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&20u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(20))
    ));
}

/// Version 60 changes the private scheduler layout: old generated code and
/// counter snapshots cannot share the new runtime's storage contract.
#[test]
fn native_program_image_rejects_v59_before_using_old_scheduler_storage() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&59u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(59))
    ));
}

/// Version 23 adds latch declaration-startup metadata to the version 22 image.
#[test]
fn native_program_image_rejects_v22_before_decoding_latch_startup_schema() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&22u16.to_le_bytes());
    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(22))
    ));
}

#[test]
fn native_program_image_rejects_v3_before_decoding_changed_schema() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&3u16.to_le_bytes());

    assert!(matches!(
        celox::NativeProgramImage::discover_appended(&encoded),
        Err(NativeImageContainerError::UnsupportedVersion(3))
    ));
}

/// Version 14 added the domains that commit their blocking results with
/// their evaluation; a version 13 image lacks them and is rejected.
#[test]
fn native_program_image_rejects_v13_before_decoding_changed_schema() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let mut encoded = sim
        .shared_code()
        .program_image()
        .to_container_bytes()
        .unwrap();
    let trailer_start = encoded.len() - NATIVE_IMAGE_TRAILER_SIZE;
    encoded[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&13u16.to_le_bytes());

    let Err(error) = celox::NativeProgramImage::discover_appended(&encoded) else {
        panic!("a version 13 image must be rejected");
    };
    assert!(
        matches!(error, NativeImageContainerError::UnsupportedVersion(13)),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "native image container version 13 is unsupported"
    );
}

#[test]
fn native_program_image_writes_an_executable_runtime_file() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let shared = sim.shared_code();
    let image = shared.program_image();
    let directory = tempfile::tempdir().unwrap();
    let runtime_path = directory.path().join("celox-runtime");
    let output_path = directory.path().join("compiled-design");
    std::fs::write(&runtime_path, b"precompiled runtime").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&runtime_path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&runtime_path, permissions).unwrap();
    }

    image
        .write_attached_runtime(&runtime_path, &output_path)
        .unwrap();
    // Replacing an existing attached image must strip the old trailer rather
    // than nesting containers indefinitely.
    image
        .write_attached_runtime(&output_path, &output_path)
        .unwrap();
    // Replacing an older schema must use only the version-independent trailer
    // framing to strip it, without attempting to decode the v3 payload.
    let mut old_version = std::fs::read(&output_path).unwrap();
    let trailer_start = old_version.len() - NATIVE_IMAGE_TRAILER_SIZE;
    old_version[trailer_start + NATIVE_IMAGE_VERSION_OFFSET
        ..trailer_start + NATIVE_IMAGE_VERSION_OFFSET + 2]
        .copy_from_slice(&3u16.to_le_bytes());
    std::fs::write(&output_path, old_version).unwrap();
    image
        .write_attached_runtime(&output_path, &output_path)
        .unwrap();

    let output = std::fs::read(&output_path).unwrap();
    let appended = celox::NativeProgramImage::discover_appended(&output)
        .unwrap()
        .unwrap();
    let prefix = b"precompiled runtime";
    assert_eq!(&output[..prefix.len()], prefix);
    assert!(appended.runtime_len >= prefix.len());
    let payload = &output[appended.runtime_len..output.len() - NATIVE_IMAGE_TRAILER_SIZE];
    let (code, remaining) = postcard::take_from_bytes::<&[u8]>(payload).unwrap();
    let code_start = output.len() - NATIVE_IMAGE_TRAILER_SIZE - remaining.len() - code.len();
    let alignment = if code.len() >= 2 * 1024 * 1024 {
        2 * 1024 * 1024
    } else {
        4096
    };
    assert!(code_start.is_multiple_of(alignment));
    assert_eq!(code, image.code_image());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            std::fs::metadata(&output_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
}

/// Two backends from the same SharedNativeCode produce correct, independent results.
#[test]
fn shared_code_produces_independent_instances() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let shared = sim.shared_code();

    let a = sim.signal_layout(sim.signal("a"));
    let b = sim.signal_layout(sim.signal("b"));
    let sum = sim.signal_layout(sim.signal("sum"));

    let mut b1 = NativeBackend::from_shared(Arc::clone(&shared));
    let mut b2 = NativeBackend::from_shared(shared);

    b1.set(a, 10u8);
    b1.set(b, 20u8);
    b1.eval_comb().unwrap();
    assert_eq!(b1.get_as::<u8>(sum), 30);

    b2.set(a, 100u8);
    b2.set(b, 55u8);
    b2.eval_comb().unwrap();
    assert_eq!(b2.get_as::<u8>(sum), 155);

    // b1 is unaffected by b2.
    assert_eq!(b1.get_as::<u8>(sum), 30);
}

/// Sequential (FF) logic: EventRef from one Simulator works on a
/// from_shared backend (both share the same compiled function pointers).
#[test]
fn shared_code_sequential_logic() {
    let mut sim1 = Simulator::builder(FF, "Top").build().unwrap();
    let shared = sim1.shared_code();

    let d = sim1.signal("d");
    let q = sim1.signal("q");
    let clk_event = sim1.event("i_clk");

    // Drive sim1: reset → d=42 → tick
    sim1.set(sim1.signal("i_rst"), 0u8);
    sim1.tick(clk_event).unwrap();
    assert_eq!(sim1.get(q), 0u32.into());
    sim1.set(sim1.signal("i_rst"), 1u8);
    sim1.set(d, 42u8);
    sim1.tick(clk_event).unwrap();
    assert_eq!(sim1.get(q), 42u32.into());

    // Build a second Simulator from the SAME source
    let mut sim2 = Simulator::builder(FF, "Top").build().unwrap();
    sim2.set(sim2.signal("i_rst"), 0u8);
    sim2.tick(sim2.event("i_clk")).unwrap();
    sim2.set(sim2.signal("i_rst"), 1u8);
    sim2.set(d, 99u8);
    sim2.tick(sim2.event("i_clk")).unwrap();
    assert_eq!(sim2.get(q), 99u32.into());

    // sim1 is still 42.
    assert_eq!(sim1.get(q), 42u32.into());

    // Verify layouts are identical between shared codes.
    let shared2 = sim2.shared_code();
    assert_eq!(shared.layout().total_size, shared2.layout().total_size);
    assert_eq!(
        shared.layout().merged_total_size,
        shared2.layout().merged_total_size
    );
}

/// Memory isolation: writing to one backend does not affect another.
#[test]
fn shared_code_memory_isolation() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let shared = sim.shared_code();
    let a = sim.signal_layout(sim.signal("a"));

    let mut b1 = NativeBackend::from_shared(Arc::clone(&shared));
    let mut b2 = NativeBackend::from_shared(shared);

    b1.set(a, 0xAAu8);
    b2.set(a, 0x55u8);

    assert_eq!(b1.get_as::<u8>(a), 0xAA);
    assert_eq!(b2.get_as::<u8>(a), 0x55);
}

/// from_shared produces a backend with the same layout sizes as the original.
#[test]
fn shared_code_layout_consistency() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let shared = sim.shared_code();

    let original_stable = sim.stable_region_size();
    let (_, original_total) = sim.memory_as_ptr();

    let backend = NativeBackend::from_shared(shared);
    assert_eq!(backend.stable_region_size(), original_stable);
    let (_, new_total) = backend.memory_as_ptr();
    assert_eq!(new_total, original_total);
}

/// Concurrent threads sharing one SharedNativeCode produce correct, independent results.
#[test]
fn shared_code_concurrent_comb() {
    let sim = Simulator::builder(ADDER, "Top").build().unwrap();
    let shared = sim.shared_code();
    let a = sim.signal_layout(sim.signal("a"));
    let b = sim.signal_layout(sim.signal("b"));
    let sum = sim.signal_layout(sim.signal("sum"));

    let threads: Vec<_> = (0..8)
        .map(|i| {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                let mut backend = NativeBackend::from_shared(shared);
                let va = (i * 10) as u8;
                let vb = (i * 3) as u8;
                backend.set(a, va);
                backend.set(b, vb);
                backend.eval_comb().unwrap();
                let result: u8 = backend.get_as(sum);
                assert_eq!(result, va.wrapping_add(vb), "thread {i}");
            })
        })
        .collect();

    for t in threads {
        t.join().unwrap();
    }
}

/// Concurrent threads running sequential (FF) logic on shared code.
#[test]
fn shared_code_concurrent_ff() {
    let sim = Simulator::builder(FF, "Top").build().unwrap();
    let shared = sim.shared_code();
    let d = sim.signal_layout(sim.signal("d"));
    let q = sim.signal_layout(sim.signal("q"));
    let rst = sim.signal_layout(sim.signal("i_rst"));
    let clk_event = sim.event("i_clk");

    let threads: Vec<_> = (0..8)
        .map(|i| {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                let mut backend = NativeBackend::from_shared(shared);
                // Reset (AsyncLow: active at 0)
                backend.set(rst, 0u8);
                backend.eval_comb().unwrap();
                backend.eval_apply_ff_at(clk_event).unwrap();
                backend.eval_comb().unwrap();
                assert_eq!(backend.get_as::<u8>(q), 0, "thread {i} after reset");
                // Deactivate reset, drive data
                backend.set(rst, 1u8);
                let val = (i * 17 + 3) as u8;
                backend.set(d, val);
                backend.eval_comb().unwrap();
                backend.eval_apply_ff_at(clk_event).unwrap();
                backend.eval_comb().unwrap();
                assert_eq!(backend.get_as::<u8>(q), val, "thread {i} after tick");
            })
        })
        .collect();

    for t in threads {
        t.join().unwrap();
    }
}

/// Stress test: many threads repeatedly ticking shared FF code.
#[test]
fn shared_code_concurrent_stress() {
    let sim = Simulator::builder(FF, "Top").build().unwrap();
    let shared = sim.shared_code();
    let d = sim.signal_layout(sim.signal("d"));
    let q = sim.signal_layout(sim.signal("q"));
    let rst = sim.signal_layout(sim.signal("i_rst"));
    let clk_event = sim.event("i_clk");

    let threads: Vec<_> = (0..4)
        .map(|i| {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                let mut backend = NativeBackend::from_shared(shared);
                // Reset
                backend.set(rst, 0u8);
                backend.eval_comb().unwrap();
                backend.eval_apply_ff_at(clk_event).unwrap();
                backend.eval_comb().unwrap();
                backend.set(rst, 1u8);
                // Tick 100 times
                for cycle in 0u8..100 {
                    let val = cycle.wrapping_add(i as u8 * 50);
                    backend.set(d, val);
                    backend.eval_comb().unwrap();
                    backend.eval_apply_ff_at(clk_event).unwrap();
                    backend.eval_comb().unwrap();
                    assert_eq!(backend.get_as::<u8>(q), val, "thread {i} cycle {cycle}");
                }
            })
        })
        .collect();

    for t in threads {
        t.join().unwrap();
    }
}

/// The drained events without the time, scope, location and assertion of
/// their reports, which these tests do not check.
fn bare(events: Vec<celox::RuntimeEvent>) -> Vec<celox::RuntimeEvent> {
    events
        .into_iter()
        .map(|event| match event {
            celox::RuntimeEvent::Report(report) => {
                celox::RuntimeEvent::Report(celox::Report::new(report.severity, report.message))
            }
            event => event,
        })
        .collect()
}
