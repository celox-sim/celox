import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import test from "node:test";
import { rtlmeterMetrics } from "./publish-rtlmeter-bench.mjs";

const manifest = JSON.parse(readFileSync(new URL("../benchmarks/rtlmeter/manifest.json", import.meta.url)));
const locked = JSON.parse(readFileSync(new URL("../flake.lock", import.meta.url))).nodes.xezim;
const commit = 'a'.repeat(40);
function report(name = "e902") {
  const spec = manifest.cases[name];
  const inputSha256 = Object.fromEntries([
    ...Array.from({ length: 110 }, (_, i) => `designs/${spec.design}/src/${i}.v`),
    `designs/${spec.design}/descriptor.yaml`,
    ...(spec.inputFiles ?? ["tests/hello/case.pat"]).map(file => `designs/${spec.design}/${file}`),
    'rtl/__rtlmeter_utils.sv', 'rtl/__rtlmeter_top_include.vh',
  ].sort().map(path => [path, 'b'.repeat(64)]));
  return { schemaVersion: 1, contract: manifest.contract, case: name, caseSpec: spec, status: 'completed',
    rtlmeterRevision: manifest.revision, celoxCommit: commit, dirty: false,
    requestedSamples: 3, maxCycles: spec.maxCycles, host: { architecture: 'x86_64', cpu: 'test CPU', affinityCpu: 0 },
    xezimRelease: locked.original.ref, xezimRevision: locked.locked.rev,
    versions: { celox: 'celox 0.12.0', verilator: 'Verilator 5.054', xezim: `xezim version ${locked.original.ref.replace(/^v/, '')}\ngit unknown` },
    binarySha256: { celox: 'a'.repeat(64), verilator: 'b'.repeat(64), xezim: 'c'.repeat(64) },
    configuration: { celox: 'tiered auto JIT O2; threads=1; cold source-to-finish',
      verilator: '--binary --timing --assert; -O3; C++ -O3; -j1; fresh Mdir',
      xezim: 'release default VM; persistent caches disabled; full four-state' },
    inputSha256, sourceSha256: createHash('sha256').update(JSON.stringify(inputSha256)).digest('hex'),
    results: ['two-state', 'four-state'].flatMap(stateModel => ['celox', 'verilator', 'xezim'].map(engine => ({
      engine, stateModel, experimental: engine === 'verilator' && stateModel === 'four-state',
      ...(engine === 'xezim' && stateModel === 'two-state' ? {
        status: 'unsupported', reason: 'No global two-state mode', samples: [],
      } : { status: 'passed', probe: 'passed', negativeControl: 'passed',
        samples: [3e9, 1e9, 2e9].map((processNs, i) => ({
          status: 'passed', processNs, cycles: 5392,
          ...(engine === 'celox' && { scheduler: i === 0
            ? { status: 'Promoted', afterSlots: 3000, totalSlots: 13482, compiledSlots: 10482, referenceSteps: 3000 }
            : { status: 'Pending', afterSlots: 0, totalSlots: 13482, compiledSlots: 0, referenceSteps: 13482 } }),
        })) }),
    }))),
  };
}

test('RTLMeter uses median cold totals with separate state identities', () => {
  const metrics = rtlmeterMetrics(report(), commit);
  assert.equal(metrics.length, 5);
  assert.ok(metrics.every(metric => metric.value === 2e6 && metric.unit === 'us'));
  assert.equal(metrics.filter(metric => metric.name.startsWith('rtlmeter-celox-auto/')).length, 2);
  assert.ok(metrics.some(metric => metric.name.includes('_two-state_')));
  assert.ok(metrics.some(metric => metric.name.includes('_four-state_')));
  assert.ok(!metrics.some(metric => metric.name.startsWith('rtlmeter-xezim/') && metric.name.includes('_two-state_')));
});

test('unavailable configurations never become zero or partial performance samples', () => {
  const r = report();
  r.results[0].status = 'failed'; r.results[0].reason = 'TEST FAILED';
  r.results[0].samples = r.results[0].samples.slice(0, 1);
  assert.equal(rtlmeterMetrics(r, commit).length, 4);
});

test('publisher rejects stale, incomplete, warm, unqualified or inconsistent comparisons', () => {
  for (const mutate of [
    r => { r.celoxCommit = 'wrong'; }, r => { r.dirty = true; },
    r => { r.rtlmeterRevision = 'wrong'; }, r => { r.xezimRevision = 'wrong'; },
    r => { r.results.pop(); }, r => { r.results[1] = r.results[0]; },
    r => { r.results[0].samples.pop(); }, r => { r.results[0].probe = 'failed'; },
    r => { r.results[0].negativeControl = 'failed'; },
    r => { r.results[0].samples[0].processNs = 0; },
    r => { r.results[0].samples.forEach(s => { s.cycles += 10; }); },
    r => { r.configuration.verilator = 'prebuilt'; },
    r => { r.contract = 'rtlmeter-cold-process-v1'; },
    r => { r.configuration.celox = 'tiered hotspot JIT O2; threads=1; cold source-to-finish'; },
    r => { delete r.results[0].samples[0].scheduler; },
    r => { r.results[0].samples[0].scheduler.status = 'Disabled'; },
    r => { r.results[0].samples[0].scheduler.compiledSlots--; },
    r => { r.results[0].samples[0].scheduler.afterSlots--; },
    r => { r.results[0].samples[1].scheduler.afterSlots = 1; },
    r => { r.maxCycles = 1; },
    r => { delete r.inputSha256['rtl/__rtlmeter_utils.sv']; },
  ]) {
    const r = report(); mutate(r);
    assert.throws(() => rtlmeterMetrics(r, commit));
  }
});

test('RTLMeter runs daily/manual with locked tools, raw failures and master-only publication', () => {
  const workflow = readFileSync(new URL('../.github/workflows/rtlmeter-bench.yml', import.meta.url), 'utf8');
  assert.match(workflow, /schedule:[\s\S]+workflow_dispatch:/);
  assert.doesNotMatch(workflow, /^\s+(pull_request|push|merge_group):/m);
  assert.match(workflow, /cancel-in-progress: false/);
  assert.match(workflow, /fail-fast: false/);
  assert.match(workflow, /case: \[e902, e906, e203\]/);
  assert.match(workflow, /nix build --no-update-lock-file \.#xezim/);
  assert.match(workflow, /revision: bbb60a403932a9f695cb6ff001ceb73de6ad9234/);
  assert.match(workflow, /needs: comparison\n    if: github.ref == 'refs\/heads\/master'/);
  assert.doesNotMatch(workflow, /continue-on-error|--no-verify/);
  assert.match(workflow, /if: always\(\)[\s\S]+retention-days: 30/);
  assert.ok(workflow.indexOf('--validate-only') < workflow.lastIndexOf('node scripts/publish-rtlmeter-bench.mjs'));
});

test('E203 publishes the default hello workload and rejects altered options or image identities', () => {
  const r = report('e203');
  assert.ok(rtlmeterMetrics(r, commit).every(metric => metric.name.includes('rtlmeter_e203_hello_v1_')));
  const wrongOptions = structuredClone(r);
  wrongOptions.caseSpec.configuration = 'nodelay';
  assert.throws(() => rtlmeterMetrics(wrongOptions, commit));
  delete r.inputSha256['designs/HummingbirdV2-E203/tests/hello/program.hex'];
  r.sourceSha256 = createHash('sha256').update(JSON.stringify(r.inputSha256)).digest('hex');
  assert.throws(() => rtlmeterMetrics(r, commit), /Missing input identity:.*program\.hex/);
});

const steadyManifest = JSON.parse(readFileSync(new URL("../benchmarks/rtlmeter/steady_manifest.json", import.meta.url)));

function steadyReport(name = "e902") {
  const spec = steadyManifest.cases[name];
  const inputSha256 = Object.fromEntries([
    ...Array.from({ length: 110 }, (_, i) => `designs/${spec.design}/src/${i}.v`),
    `designs/${spec.design}/descriptor.yaml`,
    ...(spec.inputFiles ?? ["tests/cmark/case.pat"]).map(file => `designs/${spec.design}/${file}`),
    'rtl/__rtlmeter_utils.sv', 'rtl/__rtlmeter_top_include.vh',
  ].sort().map(path => [path, 'b'.repeat(64)]));
  return { schemaVersion: 1, contract: steadyManifest.contract, case: name, caseSpec: spec, status: 'completed',
    rtlmeterRevision: steadyManifest.revision, celoxCommit: commit, dirty: false,
    requestedSamples: 3, maxCycles: spec.maxCycles, host: { architecture: 'x86_64', cpu: 'test CPU', affinityCpu: 0 },
    xezimRelease: locked.original.ref, xezimRevision: locked.locked.rev,
    versions: { celox: 'celox 0.12.0', verilator: 'Verilator 5.054', xezim: `xezim version ${locked.original.ref.replace(/^v/, '')}\ngit unknown` },
    binarySha256: { celox: 'a'.repeat(64), verilator: 'b'.repeat(64), xezim: 'c'.repeat(64) },
    configuration: { celox: 'native O2; threads=1; steady-state simulation',
      verilator: '--binary --timing --assert; -O3; C++ -O3; -j1; steady-state simulation',
      xezim: 'release default VM; persistent caches disabled; full four-state; --verbose; --max-time 60s' },
    inputSha256, sourceSha256: createHash('sha256').update(JSON.stringify(inputSha256)).digest('hex'),
    results: ['two-state', 'four-state'].flatMap(stateModel => ['celox', 'verilator', 'xezim'].map(engine => ({
      engine, stateModel, experimental: engine === 'verilator' && stateModel === 'four-state',
      ...(engine === 'xezim' && stateModel === 'two-state' ? {
        status: 'unsupported', reason: 'No global two-state mode', samples: [],
      } : { status: 'passed', probe: 'passed', negativeControl: 'passed',
        samples: [3e9, 1e9, 2e9].map((processNs, i) => {
          const simNs = [1.5e9, 1.2e9, 1.3e9][i];
          const cycles = 500000;
          return { status: 'passed', processNs, simNs, cycles,
            cyclesPerSec: Math.round(cycles / (simNs / 1e9) * 100) / 100,
            throughputKhz: Math.round((cycles / (simNs / 1e9) / 1000) * 100) / 100 };
        }) }),
    }))),
  };
}

test('RTLMeter steady-state benchmark publishes simulation time and throughput', () => {
  const metrics = rtlmeterMetrics(steadyReport(), commit);
  assert.equal(metrics.length, 5);
  assert.ok(metrics.some(metric => metric.name.startsWith('rtlmeter-celox-native/')));
  assert.ok(metrics.every(metric => metric.name.includes('_cmark_v1_') && metric.name.endsWith('_sim')));
  assert.ok(metrics.every(metric => metric.value === 1.3e6 && metric.unit === 'us'));
  for (const metric of metrics) {
    const extra = JSON.parse(metric.extra);
    assert.equal(extra.contract, 'rtlmeter-steady-state-v1');
    assert.ok(extra.throughputKhz > 0);
    assert.ok(extra.cyclesPerSec > 0);
    assert.equal(extra.simSamples.length, 3);
  }
});

test('RTLMeter steady workflow runs periodically with steady manifest and master-only publication', () => {
  const workflow = readFileSync(new URL('../.github/workflows/rtlmeter-steady-bench.yml', import.meta.url), 'utf8');
  assert.match(workflow, /schedule:[\s\S]+workflow_dispatch:/);
  assert.doesNotMatch(workflow, /^\s+(pull_request|push|merge_group):/m);
  assert.match(workflow, /group: rtlmeter-steady-benchmark-/);
  assert.match(workflow, /case: \[e902, e906\]/);
  assert.match(workflow, /--manifest benchmarks\/rtlmeter\/steady_manifest\.json/);
  assert.match(workflow, /needs: comparison\n    if: github.ref == 'refs\/heads\/master'/);
  assert.ok(workflow.indexOf('--validate-only') < workflow.lastIndexOf('node scripts/publish-rtlmeter-bench.mjs'));
});

