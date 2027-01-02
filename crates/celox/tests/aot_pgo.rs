#![cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]

use std::{fs, path::Path, process::Command, sync::Arc};

use celox::{NativePgoProfile, OptLevel, Simulation, Simulator};

fn make_branchy_sv() -> String {
    let mut sv = String::from(
        "module top;\n\
         reg clk = 0;\n\
         reg [31:0] mode;\n\
         reg [31:0] acc = 0;\n\
         reg [31:0] cycle = 0;\n\
         reg [31:0] iters = 0;\n\
         wire [31:0] next_val;\n\
         reg [31:0] comb_out;\n\
         always @(*) begin\n\
             case (mode[4:0])\n",
    );
    for i in 0..30u32 {
        sv.push_str(&format!(
            "                 5'd{i}: comb_out = (acc ^ 32'h{:08x}) + (cycle * 32'd{});\n",
            0x1357_2468u32.wrapping_mul(i + 1),
            i + 3
        ));
    }
    sv.push_str(
        "                 default: comb_out = acc + cycle + 32'd1;\n\
             endcase\n\
         end\n\
         assign next_val = comb_out;\n\
         initial begin\n\
             if (!$value$plusargs(\"mode=%d\", mode)) mode = 3;\n\
             if (!$value$plusargs(\"iters=%d\", iters)) iters = 200;\n\
         end\n\
         always #5 clk = ~clk;\n\
         always @(posedge clk) begin\n\
             acc <= next_val;\n\
             cycle <= cycle + 1;\n\
             if (cycle + 1 >= iters) begin\n\
                 $display(\"RESULT mode=%0d acc=%08x\", mode, next_val);\n\
                 $finish;\n\
             end\n\
         end\n\
         endmodule\n",
    );
    sv
}

const VERYL_TB: &str = r#"
module Alu (
    clk: input clock,
    rst: input reset,
    sel: input logic<4>,
    q: output logic<32>,
) {
    var acc: logic<32>;
    always_comb {
        case sel {
            4'd0: q = acc + 32'd3;
            4'd1: q = acc ^ 32'h5a5a_1234;
            4'd2: q = (acc << 1) + 32'd7;
            4'd3: q = acc + 32'h0001_0001;
            4'd4: q = acc ^ 32'hdead_beef;
            4'd5: q = acc + 32'd19;
            default: q = acc + 32'd1;
        }
    }
    always_ff {
        if_reset {
            acc = 32'd1;
        } else {
            acc = q;
        }
    }
}

#[test(t)]
module t {
    inst clk: $tb::clock_gen;
    inst rst: $tb::reset_gen (clk);
    var sel: logic<4>;
    var q: logic<32>;
    inst dut: Alu (clk, rst, sel, q);
    initial {
        sel = 4'd2;
        rst.assert(2);
        clk.next(100);
        let hot_q: logic<32> = q;
        sel = 4'd4;
        clk.next(10);
        $assert(hot_q != 32'd0);
        $assert(q != hot_q);
        $finish();
    }
}
"#;

#[allow(clippy::disallowed_methods)]
fn run_celox(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_celox"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("CELOX_") {
            cmd.env_remove(name);
        }
    }
    cmd.envs(env.iter().copied())
        .current_dir(dir)
        .args(args)
        .output()
        .expect("spawn celox")
}

#[test]
fn api_aot_pgo_roundtrip_and_stale_profile_fallback() {
    let sv = make_branchy_sv();
    let path = Path::new("branchy.sv");

    // 1. Reference unprofiled run (mode=3 hot, mode=17 cold).
    let run_once = |mode: u32,
                    pgo_mode: celox::NativePgoMode|
     -> (u64, Option<NativePgoProfile>, bool, bool) {
        let compiled = Simulation::from_sv_sources(vec![(sv.as_str(), path)], "top")
            .opt_level(OptLevel::O2)
            .four_state(false)
            .plusargs([format!("+mode={mode}"), "+iters=150".into()])
            .native_pgo_mode(pgo_mode)
            .compile_native()
            .expect("compile native simulation");
        let has_online = compiled.program_image().has_online_pgo_archive();
        let has_aot_inst = compiled.program_image().has_aot_pgo_instrumentation();
        let mut sim = compiled.initialize().expect("initialize native simulation");
        sim.eval_comb().expect("initial eval_comb");
        sim.run_slots(10_000, || false).expect("run simulation");
        let acc_sig = sim.signal("acc");
        let acc_val: u64 = sim.get(acc_sig).try_into().unwrap();
        let profile = sim.pgo_profile();
        (acc_val, profile, has_online, has_aot_inst)
    };

    let (ref_hot, ref_prof, ref_online, ref_inst) = run_once(3, celox::NativePgoMode::Auto);
    assert!(ref_prof.is_none());
    assert!(!ref_inst);
    let _ = ref_online;
    let (ref_cold, _, _, _) = run_once(17, celox::NativePgoMode::Auto);
    assert_ne!(ref_hot, ref_cold);

    // 2. Generate offline profile on mode=3.
    let (gen_out, gen_profile, gen_online, gen_inst) = run_once(3, celox::NativePgoMode::Generate);
    assert_eq!(gen_out, ref_hot);
    assert!(!gen_online, "generate mode must omit online PGO archive");
    assert!(
        gen_inst,
        "generate mode must attach AOT instrumentation meta"
    );
    let profile = Arc::new(gen_profile.expect("expected generated PGO profile"));
    assert!(
        profile.functions.iter().any(|f| f.peak_count() >= 100),
        "expected >= 100 recorded block executions, got {:?}",
        profile
            .functions
            .iter()
            .map(|f| (&f.name, f.entry_count(), f.peak_count()))
            .collect::<Vec<_>>()
    );

    // 3. Compile with `--pgo-profile-use` and verify both hot (mode=3) and
    //    unseen cold (mode=17) paths match bit-exact, with zero online archive.
    let (opt_hot, opt_prof, opt_online, opt_inst) =
        run_once(3, celox::NativePgoMode::Use(Arc::clone(&profile)));
    assert_eq!(opt_hot, ref_hot);
    assert!(opt_prof.is_none());
    assert!(
        !opt_online,
        "AOT PGO image must not embed online PGO archive"
    );
    assert!(!opt_inst);

    let (opt_cold, _, _, _) = run_once(17, celox::NativePgoMode::Use(Arc::clone(&profile)));
    assert_eq!(opt_cold, ref_cold);

    // 4. Stale / mismatched CFG hash profile safely falls back without error.
    let mut stale = (*profile).clone();
    for f in &mut stale.functions {
        f.pre_ra_cfg_hash ^= 0xDEAD_BEEF_CAFE_BABE;
    }
    let (stale_out, _, stale_online, _) = run_once(3, celox::NativePgoMode::Use(Arc::new(stale)));
    assert_eq!(stale_out, ref_hot);
    assert!(!stale_online);
}

#[test]
fn cli_sv_aot_pgo_generate_image_use_and_build_cache() {
    let dir = tempfile::tempdir().unwrap();
    let sv_path = dir.path().join("branchy.sv");
    fs::write(&sv_path, make_branchy_sv()).unwrap();
    let prof_hot = dir.path().join("hot.pgo");
    let prof_alt = dir.path().join("alt.pgo");
    let normal_img = dir.path().join("normal.celox-img");
    let pgo_img = dir.path().join("pgo.celox-img");
    let cache_dir = dir.path().join("cache");

    // 1. Generate training profile (mode=3).
    let out = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--opt-level",
            "O2",
            "--pgo-profile-generate",
            prof_hot.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
            "+mode=3",
            "+iters=120",
        ],
        &[],
    );
    assert!(
        out.status.success(),
        "generate failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let expected_hot = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(expected_hot.contains("RESULT mode=3"));
    let loaded = NativePgoProfile::read_from_path(&prof_hot).expect("read generated profile");
    assert!(!loaded.functions.is_empty());

    // Generate a second distinct profile (mode=7, different iteration count).
    let out2 = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--opt-level",
            "O2",
            "--pgo-profile-generate",
            prof_alt.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
            "+mode=7",
            "+iters=60",
        ],
        &[],
    );
    assert!(out2.status.success());

    // 2. Compile standalone normal vs AOT-PGO native images.
    let out_norm = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--opt-level",
            "O2",
            "--compile-only",
            "--native-image-output",
            normal_img.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
        ],
        &[],
    );
    assert!(out_norm.status.success());

    let out_pgo = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--opt-level",
            "O2",
            "--compile-only",
            "--native-image-output",
            pgo_img.to_str().unwrap(),
            "--pgo-profile-use",
            prof_hot.to_str().unwrap(),
            "--pgo-profile-use",
            prof_alt.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
        ],
        &[("CELOX_PGO_REPORT", "1")],
    );
    assert!(
        out_pgo.status.success(),
        "pgo compile-only failed:\nstderr={}",
        String::from_utf8_lossy(&out_pgo.stderr)
    );
    let stderr_pgo = String::from_utf8_lossy(&out_pgo.stderr);
    assert!(
        stderr_pgo.contains("CELOX_AOT_PGO_REPORT"),
        "expected CELOX_AOT_PGO_REPORT in stderr, got:\n{stderr_pgo}"
    );
    let norm_len = fs::metadata(&normal_img).unwrap().len();
    let pgo_len = fs::metadata(&pgo_img).unwrap().len();
    assert!(
        pgo_len < norm_len,
        "AOT PGO image ({pgo_len} B) should be smaller than online-PGO archive image ({norm_len} B)"
    );

    // 3. Execute precompiled AOT PGO image on BOTH trained (mode=3) and unseen
    //    cold (mode=21) inputs and compare against unprofiled normal image.
    for mode in [3u32, 21u32] {
        let mode_arg = format!("+mode={mode}");
        let run_norm = run_celox(
            dir.path(),
            &[
                "run",
                "--backend",
                "native",
                "--native-image-input",
                normal_img.to_str().unwrap(),
                &mode_arg,
                "+iters=120",
            ],
            &[],
        );
        let run_pgo = run_celox(
            dir.path(),
            &[
                "run",
                "--backend",
                "native",
                "--native-image-input",
                pgo_img.to_str().unwrap(),
                &mode_arg,
                "+iters=120",
            ],
            &[],
        );
        assert!(run_norm.status.success());
        assert!(run_pgo.status.success());
        assert_eq!(run_norm.stdout, run_pgo.stdout, "mismatch for mode={mode}");
    }

    // 4. Build cache isolation: Auto vs Generate vs Use(prof_hot) vs Use(prof_alt).
    let cache_run = |extra: &[&str]| -> String {
        let mut args = vec![
            "run",
            "--report",
            "--backend",
            "native",
            "--opt-level",
            "O2",
            "--build-cache-dir",
            cache_dir.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
            "+mode=3",
            "+iters=20",
        ];
        args.extend_from_slice(extra);
        let out = run_celox(dir.path(), &args, &[]);
        assert!(
            out.status.success(),
            "cache run failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let use_hot_1 = cache_run(&["--pgo-profile-use", prof_hot.to_str().unwrap()]);
    assert!(use_hot_1.contains("status=miss"), "{use_hot_1}");
    let use_hot_2 = cache_run(&["--pgo-profile-use", prof_hot.to_str().unwrap()]);
    assert!(use_hot_2.contains("status=hit"), "{use_hot_2}");
    let use_alt_1 = cache_run(&["--pgo-profile-use", prof_alt.to_str().unwrap()]);
    assert!(
        use_alt_1.contains("status=miss"),
        "different profile must miss cache:\n{use_alt_1}"
    );
    let auto_1 = cache_run(&[]);
    assert!(
        auto_1.contains("status=miss"),
        "auto mode must not collide with pgo-use cache:\n{auto_1}"
    );

    // 5. `celox vpi build --pgo-profile-use` produces a standalone executable.
    let vpi_out = dir.path().join("vpi_pgo.out");
    let vpi_res = run_celox(
        dir.path(),
        &[
            "vpi",
            "build",
            "--top",
            "top",
            "--pgo-profile-use",
            prof_hot.to_str().unwrap(),
            "-o",
            vpi_out.to_str().unwrap(),
            sv_path.to_str().unwrap(),
        ],
        &[],
    );
    assert!(
        vpi_res.status.success(),
        "vpi build --pgo-profile-use failed:\n{}",
        String::from_utf8_lossy(&vpi_res.stderr)
    );
    assert!(vpi_out.exists());

    // 6. CLI validation errors.
    let bad_img_use = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--native-image-input",
            pgo_img.to_str().unwrap(),
            "--pgo-profile-use",
            prof_hot.to_str().unwrap(),
        ],
        &[],
    );
    assert!(!bad_img_use.status.success());

    let bad_backend = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "tiered",
            "--pgo-profile-use",
            prof_hot.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
        ],
        &[],
    );
    assert!(!bad_backend.status.success());

    let bad_threads = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--threads",
            "2",
            "--pgo-profile-generate",
            prof_hot.to_str().unwrap(),
            "--top",
            "top",
            sv_path.to_str().unwrap(),
        ],
        &[],
    );
    assert!(!bad_threads.status.success());
}

#[test]
fn cli_veryl_aot_pgo_generate_and_use_tick_loop() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Veryl.toml"),
        "[project]\nname = \"pgo_veryl\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/test.veryl"), VERYL_TB).unwrap();
    let prof_path = dir.path().join("veryl.pgo");

    let gen_res = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--project",
            dir.path().to_str().unwrap(),
            "--top",
            "t",
            "--source-file",
            "src/test.veryl",
            "--pgo-profile-generate",
            prof_path.to_str().unwrap(),
        ],
        &[],
    );
    assert!(
        gen_res.status.success(),
        "veryl generate failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&gen_res.stdout),
        String::from_utf8_lossy(&gen_res.stderr)
    );
    let profile = NativePgoProfile::read_from_path(&prof_path).expect("read veryl profile");
    assert!(
        profile.functions.iter().any(|f| f.peak_count() >= 100),
        "expected >= 100 recorded loop executions in Veryl profile, got {:?}",
        profile
            .functions
            .iter()
            .map(|f| (&f.name, f.entry_count(), f.peak_count()))
            .collect::<Vec<_>>()
    );

    let used = run_celox(
        dir.path(),
        &[
            "run",
            "--backend",
            "native",
            "--project",
            dir.path().to_str().unwrap(),
            "--top",
            "t",
            "--source-file",
            "src/test.veryl",
            "--pgo-profile-use",
            prof_path.to_str().unwrap(),
        ],
        &[("CELOX_PGO_REPORT", "1")],
    );
    assert!(
        used.status.success(),
        "veryl pgo-use failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&used.stdout),
        String::from_utf8_lossy(&used.stderr)
    );
    assert!(
        String::from_utf8_lossy(&used.stderr).contains("CELOX_AOT_PGO_REPORT"),
        "expected CELOX_AOT_PGO_REPORT on Veryl pgo-use"
    );

    // Also verify Simulator Rust API works on Veryl sources directly.
    let mut sim = Simulator::builder(VERYL_TB, "Alu")
        .opt_level(OptLevel::O2)
        .pgo_profile_generate(true)
        .build()
        .expect("build veryl simulator");
    sim.eval_comb().unwrap();
    let api_prof = sim.pgo_profile().expect("api profile");
    assert!(api_prof.entry_count("eval_comb") >= 1);
}

#[test]
fn tiered_and_four_state_dual_path_kernels_participate_in_aot_pgo() {
    // 1. Tiered backend promotion + optimizing upgrade with AOT PGO generate:
    //    ensure counter-tail reservation, sizing, and zeroing yield valid
    //    non-zero counts once promoted.
    let mut tiered = Simulator::builder(VERYL_TB, "Alu")
        .opt_level(OptLevel::O2)
        .direct_jit(false)
        .tier_promotion(celox::TierPromotion::Always)
        .pgo_profile_generate(true)
        .build_tiered()
        .expect("build tiered simulator");
    let clk = tiered.event("clk");
    let rst = tiered.signal("rst");
    let sel = tiered.signal("sel");
    tiered.set(rst, 1u8);
    tiered.set(sel, 2u8);
    let mut promoted = false;
    for _ in 0..2000 {
        tiered.tick(clk).unwrap();
        if tiered.tiered_execution_stats().tier == celox::TieredExecutionTier::Compiled {
            promoted = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        promoted,
        "tiered simulator failed to promote: {:?}",
        tiered.promotion_error()
    );
    // Continue ticking so any two-stage baseline -> optimizing upgrade lands
    // and executes instrumented code.
    let mut got_profile = None;
    for _ in 0..500 {
        tiered.tick(clk).unwrap();
        if let Some(prof) = tiered.pgo_profile()
            && prof.functions.iter().any(|f| f.peak_count() >= 5)
        {
            got_profile = Some(prof);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let tiered_prof = got_profile.expect("expected non-zero AOT PGO counts after tiered promotion");
    assert!(
        tiered_prof.functions.iter().any(|f| f.peak_count() >= 5),
        "expected >= 5 recorded executions from tiered AOT PGO"
    );

    // 2. Four-state kernel eligible for `four_state_fast_path::analyze_dual_path`:
    //    offline AOT PGO must instrument and optimize it rather than silently
    //    bypassing it into the dual-path emitter.
    let four_state_sv = r#"
module FourStateBranch (
    input  logic        clk,
    input  logic [1:0]  sel,
    input  logic [31:0] a,
    input  logic [31:0] b,
    output logic [31:0] y,
    output logic [31:0] q
);
    always_comb begin
        case (sel)
            2'd0:    y = (a + b) ^ 32'h1357_2468;
            2'd1:    y = (a - b) + 32'h2468_1357;
            2'd2:    y = (a ^ b) | 32'h0000_00ff;
            default: y = (a & b) + 32'hdead_beef;
        endcase
    end
    always_ff @(posedge clk) begin
        q <= y;
    end
endmodule
"#;
    let build_4s = |mode: celox::NativePgoMode| {
        Simulator::from_sv_sources(
            vec![(four_state_sv, Path::new("four_state.sv"))],
            "FourStateBranch",
        )
        .four_state(true)
        .opt_level(OptLevel::O2)
        .native_pgo_mode(mode)
        .build_native()
        .expect("build 4-state native simulator")
    };

    let mut gen_sim = build_4s(celox::NativePgoMode::Generate);
    let clk = gen_sim.event("clk");
    let sel = gen_sim.signal("sel");
    let a = gen_sim.signal("a");
    let b = gen_sim.signal("b");
    let y = gen_sim.signal("y");
    let q = gen_sim.signal("q");
    for i in 0..40u32 {
        gen_sim.set(sel, 0u8);
        gen_sim.set(a, i.wrapping_mul(3) + 1);
        gen_sim.set(b, i.wrapping_mul(5) + 2);
        gen_sim.eval_comb().unwrap();
        gen_sim.tick(clk).unwrap();
    }
    let prof_4s = Arc::new(
        gen_sim
            .pgo_profile()
            .expect("expected 4-state AOT PGO profile"),
    );
    assert!(
        prof_4s.entry_count("eval_comb") >= 40,
        "expected four-state eval_comb to be instrumented under AOT PGO, got {:?}",
        prof_4s
            .functions
            .iter()
            .map(|f| (&f.name, f.entry_count()))
            .collect::<Vec<_>>()
    );

    let mut ref_sim = build_4s(celox::NativePgoMode::Auto);
    let mut opt_sim = build_4s(celox::NativePgoMode::Use(prof_4s));
    let (r_clk, r_sel, r_a, r_b, r_y, r_q) = (
        ref_sim.event("clk"),
        ref_sim.signal("sel"),
        ref_sim.signal("a"),
        ref_sim.signal("b"),
        ref_sim.signal("y"),
        ref_sim.signal("q"),
    );
    let (o_clk, o_sel, o_a, o_b, o_y, o_q) = (
        opt_sim.event("clk"),
        opt_sim.signal("sel"),
        opt_sim.signal("a"),
        opt_sim.signal("b"),
        opt_sim.signal("y"),
        opt_sim.signal("q"),
    );

    // Check both trained 2-state (sel=0), untrained cold (sel=3), and X-mask inputs.
    for (s_val, s_mask, av, am, bv, bm) in [
        (0u8, 0u8, 100u32, 0u32, 23u32, 0u32),
        (3u8, 0u8, 0x1234_5678, 0, 0x0f0f_f0f0, 0),
        (0u8, 0u8, 0x00ff_00ff, 0x0000_000f, 0x1111_2222, 0),
        (1u8, 1u8, 55u32, 0u32, 77u32, 0u32),
    ] {
        ref_sim.set_four_state(r_sel, s_val.into(), s_mask.into());
        ref_sim.set_four_state(r_a, av.into(), am.into());
        ref_sim.set_four_state(r_b, bv.into(), bm.into());
        ref_sim.eval_comb().unwrap();
        ref_sim.tick(r_clk).unwrap();

        opt_sim.set_four_state(o_sel, s_val.into(), s_mask.into());
        opt_sim.set_four_state(o_a, av.into(), am.into());
        opt_sim.set_four_state(o_b, bv.into(), bm.into());
        opt_sim.eval_comb().unwrap();
        opt_sim.tick(o_clk).unwrap();

        assert_eq!(ref_sim.get_four_state(r_y), opt_sim.get_four_state(o_y));
        assert_eq!(ref_sim.get_four_state(r_q), opt_sim.get_four_state(o_q));
    }
    let _ = (y, q);
}
