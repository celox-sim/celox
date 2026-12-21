import importlib.util
import itertools
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('rtlmeter', Path(__file__).parents[1] / 'run-rtlmeter-bench.py')
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)

PENDING_REPORT = (
    'CELOX_JIT_CONFIG mode=direct reason_json=null\n'
    'CELOX_SCHEDULER phase=finished mode=Compiled total_slots=17 compiled_slots=0 '
    'compiled_runs=0 reference_steps=17 native_service_calls=0\n'
    'CELOX_SCHEDULER_JIT test=tb status=Pending after_slots=0 compile_ns=0 transfer_ns=0 reason_json=null\n'
)


class RtlmeterTests(unittest.TestCase):
    def test_success_requires_program_output_and_clock_count(self):
        outcome = {'exitCode': 0, 'timedOut': False}
        text = 'Hello Friend!\nTEST PASSED\n'
        self.assertEqual(bench.accept(text, '5392\n', outcome, 'Hello Friend!'), 5392)
        cmark_text = 'CoreMark 1.0 : 0.000000 / GCC / STACK\nTEST PASSED\n'
        self.assertEqual(bench.accept(cmark_text, '461974\n', outcome, 'CoreMark 1.0'), 461974)
        for output, count, result in [
            ('TEST PASSED\n', '5392', outcome),
            (text + 'TEST PASSED\n', '5392', outcome),
            (text + 'TEST FAILED\n', '5392', outcome),
            (text + '%Error: failed assertion\n', '5392', outcome),
            (text, '0', outcome), (text, '', outcome),
            (text, '5392', {'exitCode': 1, 'timedOut': False}),
            (text, '5392', {'exitCode': 124, 'timedOut': True}),
        ]:
            with self.subTest(output=output, count=count, outcome=result), self.assertRaises(ValueError):
                bench.accept(output, count, result, 'Hello Friend!')

    def test_verilator_times_build_and_run_in_both_modes(self):
        spec = {'top': 'tb', 'includes': [Path('/source/rtl')], 'defines': {'CLOCK': 'tb.clk'}}
        binaries = {engine: engine for engine in bench.ENGINES}
        for state in bench.STATES:
            commands = bench.commands('verilator', state, spec, Path('/source/files.f'), Path('/build'), binaries, ['+limit=1'])
            self.assertEqual(len(commands), 2)
            self.assertIn('--fourstate' if state == 'four-state' else '--no-fourstate', commands[0])
            self.assertEqual(commands[1], [Path('/build/sim'), '+limit=1'])
            self.assertIn('-DCLOCK=tb.clk', commands[0])
        with self.assertRaisesRegex(ValueError, 'no global two-state'):
            bench.commands('xezim', 'two-state', spec, Path('/source/files.f'), Path('/build'), binaries, [])

    def test_celox_commands_pass_case_diagnostics(self):
        spec = {'top': 'tb', 'includes': [], 'defines': {},
                'diagnostics': ['mixed_timescale=allow']}
        binaries = {engine: engine for engine in bench.ENGINES}
        for contract in ('rtlmeter-cold-process-v2', 'rtlmeter-steady-state-v1'):
            command = bench.commands('celox', 'two-state', spec, Path('/files.f'),
                                     Path('/build'), binaries, [], contract)[0]
            index = command.index('--diagnostic')
            self.assertEqual(command[index + 1], 'mixed_timescale=allow')
        plain = {'top': 'tb', 'includes': [], 'defines': {}}
        command = bench.commands('celox', 'two-state', plain, Path('/files.f'),
                                 Path('/build'), binaries, [])[0]
        self.assertNotIn('--diagnostic', command)
        self.assertNotIn('--jit', command)
        self.assertIn('--report', command)
        self.assertEqual(command[command.index('--backend') + 1], 'tiered')

    def test_default_scheduler_records_short_and_promoted_runs(self):
        pending = PENDING_REPORT
        self.assertEqual(bench.scheduler_sample(pending), {
            'status': 'Pending', 'afterSlots': 0, 'totalSlots': 17, 'compiledSlots': 0, 'referenceSteps': 17,
        })
        promoted = pending.replace('Pending after_slots=0', 'Promoted after_slots=5').replace(
            'compiled_slots=0 compiled_runs=0 reference_steps=17', 'compiled_slots=12 compiled_runs=1 reference_steps=5')
        self.assertEqual(bench.scheduler_sample(promoted), {
            'status': 'Promoted', 'afterSlots': 5, 'totalSlots': 17, 'compiledSlots': 12, 'referenceSteps': 5,
        })
        for invalid in (
            '', pending + pending, pending.replace('mode=direct', 'mode=hotspot'),
            pending.replace('reason_json=null', 'reason_json="fallback"'),
            pending.replace('Pending', 'Failed'), pending.replace('Pending', 'Disabled'),
            pending.replace('after_slots=0', 'after_slots=1'),
            promoted.replace('reference_steps=5', 'reference_steps=6'),
            promoted.replace('compiled_slots=12', 'compiled_slots=-1'),
            promoted.replace('total_slots=17', 'total_slots=17 total_slots=18'),
            promoted.replace('after_slots=5', 'after_slots=4'),
            promoted.replace('after_slots=5', 'after_slots=17'),
        ):
            with self.subTest(log=invalid), self.assertRaises(ValueError):
                bench.scheduler_sample(invalid)

    def test_e203_uses_its_own_success_and_failure_markers(self):
        outcome = {'exitCode': 0, 'timedOut': False}
        text = 'Hello World from HummingbirdV2 E203\nTEST_PASSED\n'
        payload = bench.MANIFEST['cases']['e203']['payload']
        self.assertEqual(bench.accept(text, '3000', outcome, payload, 'TEST_PASSED'), 3000)
        for output in [text.replace('TEST_PASSED', 'TEST PASSED'),
                       text + 'TEST_FAILED\n', text + 'Time Out !!!\n',
                       text + 'TEST_PASSED\n', text.replace(payload, '')]:
            with self.subTest(output=output), self.assertRaises(ValueError):
                bench.accept(output, '3000', outcome, payload, 'TEST_PASSED')

    def test_descriptor_default_defines_reach_every_simulator(self):
        # Like E203, this descriptor supplies FF delays via its default
        # configuration. Keep the source unmodified and assertions enabled.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            design = root / 'designs/HummingbirdV2-E203'
            (design / 'src').mkdir(parents=True)
            (design / 'tests/hello').mkdir(parents=True)
            (root / 'rtl').mkdir()
            for path in ['src/tb.v', 'tests/hello/program.hex']:
                (design / path).write_text('test fixture')
            for path in ['__rtlmeter_utils.sv', '__rtlmeter_top_include.vh']:
                (root / 'rtl' / path).write_text('test fixture')
            (design / 'descriptor.yaml').write_text("""
compile:
  verilogSourceFiles: [src/tb.v]
  topModule: tb
  mainClock: tb.clk
execute:
  tests:
    hello:
      files: [tests/hello/program.hex]
configurations:
  default:
    compile:
      verilogDefines:
        RTLMETER_FF_DELAY: '#1'
  nodelay:
    compile:
      verilogDefines:
        RTLMETER_FF_DELAY: ''
""")
            spec = bench.specification('e203', root)
            self.assertEqual(spec['defines'], {'RTLMETER_FF_DELAY': '#1', '__RTLMETER_MAIN_CLOCK': 'tb.clk'})
            self.assertEqual(spec['files'], [design / 'tests/hello/program.hex'])
            binaries = {engine: engine for engine in bench.ENGINES}
            for engine in bench.ENGINES:
                command = bench.commands(engine, 'four-state', spec, root / 'files.f', root / 'build', binaries, [])[0]
                self.assertIn('-DRTLMETER_FF_DELAY=#1', command)
                self.assertFalse(any('DISABLE_SV_ASSERTION' in arg or 'shared_always_temporary' in arg for arg in command if isinstance(arg, str)))

    def test_cold_build_directory_cannot_be_reused(self):
        with tempfile.TemporaryDirectory() as directory:
            with bench.build_directory(Path(directory), 'sample') as first:
                (Path(first) / 'stale.o').write_text('previous artifact')
                with bench.build_directory(Path(directory), 'sample') as second:
                    self.assertNotEqual(first, second)
                    self.assertEqual(list(Path(second).iterdir()), [])
            self.assertFalse(Path(first).exists())
            self.assertFalse(Path(second).exists())

    def test_external_build_cleanup_also_runs_on_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(RuntimeError):
                with bench.build_directory(Path(directory), 'failed') as build:
                    (Path(build) / 'partial.o').write_text('incomplete')
                    raise RuntimeError('compiler failed')
            self.assertFalse(Path(build).exists())

    def test_no_inherited_simulator_settings_or_persistent_cache(self):
        from unittest.mock import patch
        with patch.dict('os.environ', {'XEZIM_INIT_ZERO': '1', 'CELOX_THREADS': '32', 'VERILATOR_ROOT': '/wrong'}):
            env = bench.environment()
        self.assertNotIn('XEZIM_INIT_ZERO', env)
        self.assertNotIn('CELOX_THREADS', env)
        self.assertNotIn('VERILATOR_ROOT', env)
        self.assertEqual(env['XEZIM_NO_CACHE'], '1')
        self.assertEqual(env['XEZIM_NO_NATIVE_CACHE'], '1')

    def test_timeout_and_failed_build_never_run_model(self):
        from unittest.mock import patch
        with patch.object(bench, 'execute', return_value={'exitCode': 124, 'timedOut': True, 'elapsedNs': 100}) as execute:
            result = bench.run_commands([['compiler'], ['model']], Path('/cwd'), Path('/logs'), 1, 0)
        self.assertTrue(result['timedOut'])
        self.assertEqual(execute.call_count, 1)

    def test_steady_state_commands_use_native_backend_for_celox_and_verbose_for_xezim(self):
        spec = {'top': 'tb', 'includes': [Path('/source/rtl')], 'defines': {'CLOCK': 'tb.clk'}}
        binaries = {engine: engine for engine in bench.ENGINES}
        cmd_celox = bench.commands('celox', 'two-state', spec, Path('/files.f'), Path('/build'), binaries, [],
                                   contract='rtlmeter-steady-state-v1')[0]
        self.assertIn('--backend', cmd_celox)
        self.assertEqual(cmd_celox[cmd_celox.index('--backend') + 1], 'native')
        self.assertIn('-O', cmd_celox)
        self.assertEqual(cmd_celox[cmd_celox.index('-O') + 1], 'O2')
        self.assertIn('--report', cmd_celox)

        cmd_xezim = bench.commands('xezim', 'four-state', spec, Path('/files.f'), Path('/build'), binaries, [],
                                   contract='rtlmeter-steady-state-v1')[0]
        self.assertIn('--verbose', cmd_xezim)
        self.assertIn('--max-time', cmd_xezim)
        self.assertEqual(cmd_xezim[cmd_xezim.index('--max-time') + 1], '60s')

        cmd_xezim_cold = bench.commands('xezim', 'four-state', spec, Path('/files.f'), Path('/build'), binaries, [],
                                        contract='rtlmeter-cold-process-v2')[0]
        self.assertNotIn('--verbose', cmd_xezim_cold)
        self.assertIn('--max-time', cmd_xezim_cold)
        self.assertEqual(cmd_xezim_cold[cmd_xezim_cold.index('--max-time') + 1], '1s')

    def test_extract_sim_ns_parses_simulator_output_correctly(self):
        outcome = {'elapsedNs': 5000000000, 'commands': [{'elapsedNs': 3000000000}, {'elapsedNs': 2000000000}]}
        celox_stdout = 'CELOX_TEST_TIMING test=tb compile_ns=3000000000 execute_ns=1234567890 jit_execute_ns=NA\n'
        self.assertEqual(bench.extract_sim_ns('celox', celox_stdout, outcome), 1234567890)

        self.assertEqual(bench.extract_sim_ns('verilator', '', outcome), 2000000000)

        xezim_stdout = '[PHASE] compilation: 100.0ms\n[PHASE] simulation: 85.5ms\n[PHASE] total: 185.5ms\n'
        self.assertEqual(bench.extract_sim_ns('xezim', xezim_stdout, outcome), 85500000)

    def test_steady_manifest_specifies_coremark_cases(self):
        import json
        steady_manifest = json.loads((Path(bench.ROOT) / 'benchmarks/rtlmeter/steady_manifest.json').read_text())
        self.assertEqual(steady_manifest['contract'], 'rtlmeter-steady-state-v1')
        self.assertIn('e902', steady_manifest['cases'])
        self.assertIn('e906', steady_manifest['cases'])
        self.assertNotIn('e203', steady_manifest['cases'])
        self.assertEqual(steady_manifest['cases']['e902']['test'], 'cmark')
        self.assertEqual(steady_manifest['cases']['e906']['test'], 'cmark')
        self.assertEqual(steady_manifest['cases']['e902']['payload'], 'CoreMark 1.0')
        self.assertEqual(steady_manifest['cases']['e906']['payload'], 'CoreMark 1.0')

    def test_codspeed_manifest_pins_the_revision_and_windows(self):
        import json
        manifest = json.loads(bench.CODSPEED_MANIFEST_PATH.read_text())
        self.assertEqual(manifest['revision'], bench.MANIFEST['revision'])
        self.assertEqual(manifest['repository'], bench.MANIFEST['repository'])
        self.assertEqual(set(manifest['cases']),
                         {'veer-el2-cmark', 'veer-eh1-cmark', 'e906-cmark', 'blackparrot-1x1-cmark'})
        for name, case in manifest['cases'].items():
            with self.subTest(case=name):
                self.assertEqual(case['test'], 'cmark')
                self.assertGreater(case['window'], 0)
                self.assertGreaterEqual(case['rounds'], 2)
        self.assertEqual([n for n, c in manifest['cases'].items() if c.get('optional')], ['blackparrot-1x1-cmark'])

    def test_codspeed_layout_merges_configuration_and_execute_levels(self):
        import json
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            design = root / 'designs/Core'
            for path in ['src/tb.sv', 'src/default/defines.vh', 'src/other/defines.vh',
                         'src/inc/pkg.vh', 'tests/cmark/prog.mem']:
                (design / path).parent.mkdir(parents=True, exist_ok=True)
                (design / path).write_text('test fixture')
            (root / 'rtl').mkdir()
            (root / 'rtl/__rtlmeter_utils.sv').write_text('test fixture')
            (design / 'descriptor.yaml').write_text("""
compile:
  verilogSourceFiles: [src/tb.sv]
  verilogIncludeFiles: [src/inc/pkg.vh]
  verilogDefines: {A: 1}
  topModule: tb
  mainClock: tb.clk
  verilatorArgs: [--autoflush, -Gdepth_p=4, -Wno-WIDTH]
execute:
  common:
    args: [+init_mem=prog.mem]
  tests:
    hello: {}
configurations:
  default:
    compile:
      verilogIncludeFiles: [src/default/defines.vh]
  one:
    compile:
      verilogIncludeFiles: [src/other/defines.vh]
      verilogDefines: {CFG: one}
    execute:
      tests:
        cmark:
          args: [+iterations=8]
          files: [tests/cmark/prog.mem]
""")
            manifest = {'revision': 'pinned', 'cases': {
                'core': {'design': 'Core', 'configuration': 'one', 'test': 'cmark', 'window': 500, 'rounds': 2,
                         'diagnostics': ['inferred_latch=warn']},
                'missing': {'design': 'Core', 'test': 'dhry', 'window': 1, 'rounds': 1},
            }}
            output = root / 'layout'
            with patch.object(bench, 'verify_source'):
                bench.codspeed_layout(root, output, manifest, ['core'])
                with self.assertRaisesRegex(ValueError, 'no test dhry'):
                    bench.codspeed_layout(root, root / 'other', manifest, ['missing'])
                manifest['cases']['once'] = {**manifest['cases']['core'], 'rounds': 1}
                with self.assertRaisesRegex(ValueError, 'at least 2 rounds'):
                    bench.codspeed_layout(root, root / 'third', manifest, ['once'])
            case = json.loads((output / 'core/case.json').read_text())
            self.assertEqual((case['window'], case['rounds'], case['rtlmeterRevision']), (500, 2, 'pinned'))
            args = case['args']
            self.assertEqual(args[:2], ['run', '-f'])
            for flag in ['--backend', 'native', '--two-state', '--threads', '1', 'O2', '--report', '-Gdepth_p=4',
                         '-DA=1', '-DCFG=one', '-D__RTLMETER_MAIN_CLOCK=tb.clk', 'inferred_latch=warn']:
                self.assertIn(flag, args)
            self.assertNotIn('-Wno-WIDTH', args)
            self.assertEqual(args[-3:], ['+init_mem=prog.mem', '+iterations=8', '+max_cycles=500'])
            includes = [arg for arg in args if arg.startswith('-I')]
            self.assertEqual(includes[0], f'-I{output / "core/include"}')
            # The configuration's header, not the default one, under its plain name.
            self.assertEqual((output / 'core/include/defines.vh').resolve(), design / 'src/other/defines.vh')
            self.assertTrue((output / 'core/include/pkg.vh').is_symlink())
            self.assertEqual((output / 'core/run/prog.mem').read_text(), 'test fixture')
            sources = [json.loads(line) for line in (output / 'core/sources.f').read_text().splitlines()]
            self.assertEqual(sources, [str(design / 'src/tb.sv'), str(root / 'rtl/__rtlmeter_utils.sv')])

    def test_steady_configuration_includes_verbose_and_max_time_for_xezim(self):
        self.assertIn('--verbose', bench.STEADY_CONFIGURATION['xezim'])
        self.assertIn('--max-time 60s', bench.STEADY_CONFIGURATION['xezim'])

    def test_check_case_validates_cycles_and_payload(self):
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            design = root / 'designs/XuanTie-E906'
            (design / 'src').mkdir(parents=True)
            (root / 'rtl').mkdir()
            (design / 'src/tb.v').write_text('test fixture')
            for path in ['__rtlmeter_utils.sv', '__rtlmeter_top_include.vh']:
                (root / 'rtl' / path).write_text('test fixture')
            (design / 'descriptor.yaml').write_text("""
compile:
  verilogSourceFiles: [src/tb.v]
  topModule: tb
  mainClock: tb.clk
execute:
  tests:
    hello: {}
""")
            with patch.object(bench, 'verify_source'), patch('shutil.which', return_value='/bin/celox'):
                def fake_run(cmds, work_dir, logs, timeout, cpu):
                    logs.mkdir(parents=True, exist_ok=True)
                    (logs / '0.log').write_text('Hello Friend!\nTEST PASSED\n' + PENDING_REPORT)
                    (work_dir / '_rtlmeter_cycles.txt').write_text('9816\n')
                    return {'exitCode': 0, 'timedOut': False, 'elapsedNs': 1000}
                with patch.object(bench, 'run_commands', side_effect=fake_run):
                    results = bench.check_case('e906', root, '/bin/celox', states=['two-state'])
                    self.assertEqual(len(results), 1)
                    self.assertEqual(results[0]['cycles'], 9816)
                    self.assertEqual(results[0]['scheduler']['status'], 'Pending')

                def fake_mismatch(cmds, work_dir, logs, timeout, cpu):
                    logs.mkdir(parents=True, exist_ok=True)
                    (logs / '0.log').write_text('Hello Friend!\nTEST PASSED\n' + PENDING_REPORT)
                    (work_dir / '_rtlmeter_cycles.txt').write_text('9846\n')
                    return {'exitCode': 0, 'timedOut': False, 'elapsedNs': 1000}
                with patch.object(bench, 'run_commands', side_effect=fake_mismatch):
                    with self.assertRaisesRegex(ValueError, 'cycle mismatch: expected 9816, got 9846'):
                        bench.check_case('e906', root, '/bin/celox', states=['two-state'])

                with patch.dict(bench.MANIFEST['cases']['e906'], {'expectedCycles': {'two-state': 9816, 'four-state': 9817}}):
                    with patch.object(bench, 'run_commands', side_effect=fake_run):
                        results = bench.check_case('e906', root, '/bin/celox', states=['two-state'])
                        self.assertEqual(results[0]['cycles'], 9816)


class ClockProgressTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = Path(__file__).parents[1] / 'bench-clock-progress.py'
        module = importlib.util.spec_from_file_location('clock_progress', path)
        cls.clock = importlib.util.module_from_spec(module)
        module.loader.exec_module(cls.clock)

    def test_environment_keeps_caches_disabled_without_limiting_workers(self):
        from unittest.mock import patch
        with patch.dict('os.environ', {'RAYON_NUM_THREADS': '1', 'MIMALLOC_VERBOSE': '1'}):
            env = self.clock.environment()
        self.assertNotIn('RAYON_NUM_THREADS', env)
        self.assertNotIn('MIMALLOC_VERBOSE', env)
        for key in ('CCACHE_DISABLE', 'XEZIM_NO_CACHE', 'XEZIM_NO_NATIVE_CACHE'):
            self.assertEqual(env[key], '1')

    def test_available_cpus_include_smt_siblings(self):
        from unittest.mock import patch
        with patch.object(self.clock.os, 'sched_getaffinity', return_value={7, 4, 6}, create=True), \
                patch.object(Path, 'read_text', side_effect=['0', '2', '0', '3', '0', '3']):
            cpus, cores = self.clock.cpu_topology()
        self.assertEqual(cpus, [4, 6, 7])
        self.assertEqual(cores, [(0, 2), (0, 3), (0, 3)])

    def test_state_models_and_balanced_orders(self):
        four = self.clock.ENGINES['four-state']
        two = self.clock.ENGINES['two-state']
        self.assertEqual(two, ('celox', 'verilator'))
        self.assertEqual(four, ('celox', 'xezim'))
        for engines in (two, four):
            orders = list(self.clock.orders(engines, 6))
            self.assertEqual(len(set(orders)), 2)
            for slot in zip(*orders):
                self.assertEqual({slot.count(e) for e in engines}, {6 // len(engines)})

    def test_commands_preserve_state_and_build_settings(self):
        spec = {'top': 'tb', 'sources': [], 'files': [], 'includes': [], 'defines': {},
                'args': ['+iterations=1'], 'maxCycles': 600000}
        with tempfile.TemporaryDirectory() as tmp:
            for state, engines in self.clock.ENGINES.items():
                for engine in engines:
                    build, cmd = self.clock.commands(spec, Path(tmp), engine, engine, Path(tmp), state, 16)
                    self.assertIn('+iterations=1', cmd)
                    self.assertNotIn('--report', cmd)
                    self.assertNotIn('--jit', cmd)
                    if engine == 'verilator':
                        self.assertIn('--fourstate' if state == 'four-state' else '--no-fourstate', build)
                        self.assertEqual(build[build.index('-j') + 1], '16')
                        self.assertIn('OPT_FAST=-O3', build)
                    else:
                        self.assertFalse(build)
                        if engine == 'celox':
                            self.assertIn('--' + state, cmd)
                            self.assertEqual(cmd[cmd.index('--backend') + 1], 'tiered')

    def test_last_falling_edge_is_independent_of_final_counter_order(self):
        # A marker can interrupt a UART line. Only strip the marker, not the UART text.
        raw = (b'Iterations: 1\nseedcrc : 0xe9f5\n[0]crcCELOX_BENCH_CLOCK 1\nlist : 0xe714\n'
               b'[0]crcmatrix : 0x1fd7\n[0]crcstate : 0x8e3a\n[0]crcfinal : 0xe714\n'
               b'Correct operation validated.\n'
               b'CoreMark has been run 1 times, one times cost 309849 cycles !\n'
               b'CELOX_BENCH_FINISH 3564235\nTEST PASSED\n')
        cycles = [1, 500, 1000, 2000, 5000, *range(10000, 356423, 10000), 356423]
        times = [(n, n * 100) for n in cycles]
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            counter = folder / '_rtlmeter_cycles.txt'
            for final in (356423, 356424):
                counter.write_text(str(final))
                row = self.clock.validate('e906', raw, times, folder, True)
                self.assertEqual(row['finish_ns'], 3564235)
                self.assertEqual(row['firmware_cycles'], 309849)
            for bad, points in [(raw, times[:-1]), (raw, times[::-1]),
                                (raw.replace(b'3564235', b'3564245'), times),
                                (raw.replace(b'0xe714', b'0xe715'), times),
                                (raw.replace(b'309849', b'309850'), times),
                                (raw.replace(b'PASSED', b'FAILED'), times)]:
                with self.assertRaises(ValueError):
                    self.clock.validate('e906', bad, points, folder, True)
            counter.write_text('356425')
            with self.assertRaises(ValueError):
                self.clock.validate('e906', raw, times, folder, True)

    def test_hundred_iteration_results_are_distinct_from_shorter_runs(self):
        raw = (b'Iterations: 100\nseedcrc : 0xe9f5\n[0]crclist : 0xe714\n'
               b'[0]crcmatrix : 0x1fd7\n[0]crcstate : 0x8e3a\n[0]crcfinal : 0x988c\n'
               b'Correct operation validated.\n'
               b'CoreMark has been run 100 times, one times cost 277745 cycles !\n'
               b'TEST PASSED\n')
        points = self.clock.milestones(27837345, 100)
        self.assertEqual(points[4:7], [5000, 100000, 200000])
        self.assertEqual(points[-2:], [27800000, 27837345])
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / '_rtlmeter_cycles.txt').write_text('27837346')
            row = self.clock.validate('c906', raw, [], folder, False, 100)
            self.assertEqual(row['firmware_cycles'], 277745)
            self.assertEqual(row['crc']['crcfinal'], '0x988c')
            for short in (b'0xfcaf', b'0xe714'):
                with self.assertRaises(ValueError):
                    self.clock.validate('c906', raw.replace(b'0x988c', short), [], folder, False, 100)
            with self.assertRaises(ValueError):
                self.clock.validate('c906', raw.replace(b'277745', b'279330'), [], folder, False, 100)
            with self.assertRaises(ValueError):
                self.clock.validate('e902', raw, [], folder, False, 100)

    def test_ten_iterations_check_the_whole_run(self):
        raw = (b'Iterations: 10\nseedcrc : 0xe9f5\n[0]crclist : 0xe714\n'
               b'[0]crcmatrix : 0x1fd7\n[0]crcstate : 0x8e3a\n[0]crcfinal : 0xfcaf\n'
               b'Correct operation validated.\n'
               b'CoreMark has been run 10 times, one times cost 307392 cycles !\n'
               b'CELOX_BENCH_FINISH 31207745\nTEST PASSED\n')
        clocks = [1, 500, 1000, 2000, 5000, *range(10000, 3120774, 10000), 3120774]
        points = [(n, n * 100) for n in clocks]
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / '_rtlmeter_cycles.txt').write_text('3120775')
            row = self.clock.validate('e906', raw, points, folder, True, 10)
            self.assertEqual(row['finish_ns'], 31207745)
            self.assertEqual(row['firmware_cycles'], 307392)
            for key, wrong in [(b'Iterations: 10', b'Iterations: 1'), (b'0xfcaf', b'0xe714'),
                               (b'10 times', b'1 times'), (b'307392', b'307393')]:
                with self.assertRaises(ValueError):
                    self.clock.validate('e906', raw.replace(key, wrong), points, folder, True, 10)
            for n in (1, 3):
                with self.assertRaises(ValueError):
                    self.clock.validate('e906', raw, points, folder, True, n)

    @unittest.skipUnless(sys.platform.startswith('linux'), 'requires wait4')
    def test_capture_accounts_for_build_and_run_separately(self):
        import subprocess

        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            quiet = [sys.executable, '-c', 'pass']
            mark = [sys.executable, '-c', "print('CELOX_BENCH_CLOCK 5')"]
            for build in ([], quiet):
                raw, times, before, elapsed, peak = self.clock.capture(folder, build, mark, None)
                self.assertEqual(raw, b'CELOX_BENCH_CLOCK 5\n')
                self.assertEqual(len(times), 1)
                self.assertEqual(times[0][0], 5)
                self.assertLess(before, times[0][1])
                self.assertLess(times[0][1], elapsed)
                self.assertEqual(before > 0, bool(build))
                self.assertEqual(set(peak), {'build', 'run'} if build else {'run'})
                self.assertTrue(all(value > 0 for value in peak.values()))
            fail = [sys.executable, '-c', 'raise SystemExit(9)']
            for build, cmd in [(fail, quiet), ([], fail)]:
                with self.assertRaises(subprocess.CalledProcessError) as error:
                    self.clock.capture(folder, build, cmd, None)
                self.assertEqual(error.exception.returncode, 9)


class ShortBenchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = Path(__file__).parents[1] / "bench-rtl-short.py"
        module = importlib.util.spec_from_file_location("short", path)
        cls.short = importlib.util.module_from_spec(module)
        module.loader.exec_module(cls.short)

    def test_order_balances_position_and_previous_engine(self):
        orders = [self.short.order(trial) for trial in range(8)]
        names = set(self.short.MODES)
        self.assertEqual(len(names), 4)
        for order in orders:
            self.assertEqual(set(order), names)
        for column in zip(*orders):
            self.assertEqual(Counter(column), {key: 2 for key in names})
        pairs = Counter(pair for order in orders for pair in itertools.pairwise(order))
        self.assertEqual(pairs, {pair: 2 for pair in itertools.permutations(names, 2)})

    def test_uses_four_state_input_and_disables_reporting(self):
        source = Path("source with spaces.sv")
        spec = dict(top="tb", sources=[source], files=[], args=[], includes=[], defines={}, maxCycles=1)
        with tempfile.TemporaryDirectory() as tmp:
            for engine, mode in self.short.MODES.items():
                cmd = self.short.command("servant", spec, Path(tmp), "binary", engine)
                self.assertNotIn("--report", cmd)
                self.assertNotIn("--jit", cmd)
                self.assertEqual(cmd[-1], "+max_cycles=1")
                if engine == "xezim":
                    self.assertIn(str(source), cmd)
                    self.assertIn("--relax-use-before-decl", cmd)
                    self.assertIn("--error-exit", cmd)
                else:
                    self.assertIn("--four-state", cmd)
                    self.assertEqual(cmd[cmd.index("--backend") + 1], mode)

    def test_one_cycle_requires_limit_without_success(self):
        first = "RTLMeter: +max_cycles reached, exiting\n"
        validate = self.short.validate
        self.assertEqual(validate({}, "first", first, "1\n"), 1)
        for output, count in [(first, "2"), ("", "1"), (first + "TEST PASSED", "1"), (first + "$fatal", "1")]:
            with self.subTest(output=output, count=count), self.assertRaises(ValueError):
                validate({}, "first", output, count)

    def test_full_run_checks_firmware_and_mode_specific_cycles(self):
        spec = dict(
            expectedCycles={"two-state": 4, "four-state": 6}, payload="ok", successMarker="done", iterations=32
        )
        text = "ok\ndone\nIterations: 32\n"
        validate = self.short.validate
        self.assertEqual(validate(spec, "full", text, "6"), 6)
        for output, count in [
            (text, "4"), (text, "0"), (text[3:], "6"), (text + "done", "6"),
            (text.replace("32", "1"), "6"), (text + "TEST FAILED", "6"),
        ]:
            with self.subTest(output=output, count=count), self.assertRaises(ValueError):
                validate(spec, "full", output, count)

    def test_reject_failure_and_preserve_diagnostics(self):
        def fail(folder, build, cmd, env):
            (folder / "warnings.log").write_text("failed")
            raise TimeoutError()

        with tempfile.TemporaryDirectory() as tmp, patch.dict(self.short.CLOCK, capture=fail):
            dest = Path(tmp) / "sample"
            spec = dict(top="tb", sources=[], files=[], args=[], includes=[], defines={}, maxCycles=1)
            with self.assertRaises(TimeoutError):
                self.short.measure(dest, "servant", spec, "first", "tiered", "celox", {})
            self.assertEqual((dest / "warnings.log").read_text(), "failed")
            self.assertFalse((dest / "result.json").exists())

    def test_summary_separates_phases_and_engines(self):
        full = dict(case="test", engine="tiered", phase="full", cycles=5, rss=2048, ns=5_000_000)
        rows = [
            full, dict(full, ns=1_000_000), dict(full, phase="first", cycles=1),
            dict(full, engine="xezim", ns=10_000_000),
        ]
        summary = self.short.summarize(rows)["test"]
        self.assertEqual(summary["tiered"]["full_ms"], 3.0)
        self.assertEqual(summary["tiered"]["first_cycles"], 1)
        self.assertEqual(summary["tiered"]["full_mib"], 2.0)
        self.assertEqual(summary["xezim"]["full_ms"], 10.0)
        with self.assertRaises(ValueError):
            self.short.summarize([*rows, dict(full, cycles=4)])


if __name__ == '__main__':
    unittest.main()
