import importlib.util
import tempfile
import unittest
from pathlib import Path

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


if __name__ == '__main__':
    unittest.main()
