<script setup lang="ts">
import { ref, computed, onBeforeUnmount, onMounted } from "vue";
import { Line } from "vue-chartjs";
import { withBase } from "vitepress";
import {
  Chart as ChartJS,
  CategoryScale,
  LinearScale,
  PointElement,
  LineElement,
  Title,
  Tooltip,
  Legend,
} from "chart.js";

ChartJS.register(
  CategoryScale,
  LinearScale,
  PointElement,
  LineElement,
  Title,
  Tooltip,
  Legend,
);

// --- Types ---

interface RtlmeterStatus {
  case: string;
  run: string;
  versions: Record<string, string>;
  contract?: string;
  results: {
    engine: string;
    stateModel: string;
    status: string;
    reason?: string;
    experimental: boolean;
    samples?: { scheduler?: { status: string } }[];
  }[];
}

interface BenchEntry {
  rtlmeter?: RtlmeterStatus;
  commit: { id: string; message: string; timestamp: string; url: string };
  date: number;
  cpu?: string;
  tool: string;
  benches: {
    name: string;
    value: number;
    unit: string;
    range?: string;
    extra?: string;
  }[];
}

interface BenchData {
  entries: Record<string, BenchEntry[]>;
}

interface SeriesPoint {
  date: number;
  commit: string;
  commitUrl: string;
  value: number;
}

interface Series {
  key: string;
  benchName: string;
  runtime:
    | "collection-celox-veryl-native"
    | "collection-celox-tiered"
    | "collection-veryl-tiered"
    | "rtlmeter-celox"
    | "rtlmeter-celox-auto"
    | "rtlmeter-celox-native"
    | "rtlmeter-verilator"
    | "rtlmeter-xezim"
    | "taxi-celox"
    | "taxi-verilator"
    | "rust"
    | "rust-dse"
    | "native-tb"
    | "ts"
    | "verilator"
    | "heliodor-native-x86_64-jit"
    | "heliodor-native-x86_64"
    | "heliodor-native-parallel-x86_64"
    | "heliodor-tiered-x86_64"
    | "heliodor-veryl-tiered-x86_64"
    | "heliodor-veryl-x86_64"
    | "heliodor-native-aarch64"
    | "heliodor-native-parallel-aarch64"
    | "heliodor-tiered-aarch64"
    | "heliodor-veryl-tiered-aarch64"
    | "heliodor-veryl-aarch64";
  cpu: string;
  points: SeriesPoint[];
}

interface ChartCard {
  benchName: string;
  title: string;
  series: Series[];
}

interface TabSection {
  label: string;
  cards: ChartCard[];
}

// --- Tab definitions ---

interface TabDef {
  key: string;
  label: string;
  match: (name: string) => boolean;
  sections: (cards: ChartCard[]) => TabSection[];
}

const props = withDefaults(defineProps<{ mode?: "overview" | "diagnostic" }>(), {
  mode: "overview",
});

const PRIMARY_COUNTER_BENCHES = new Set([
  "simulation_build_top_n1000",
  "simulation_tick_top_n1000_x1000000",
  "testbench_tick_top_n1000_x1000000",
]);

const PRIMARY_STDLIB_BENCHES = new Set([
  "simulation_eval_linear_sec_p6_x1000000",
  "simulation_eval_countones_w64_x1000000",
  "simulation_eval_onehot_w64_x1000000",
  "simulation_tick_std_counter_w32_x1000000",
  "simulation_tick_fifo_w8_d16_x1000000",
]);

function stdlibSections(cards: ChartCard[]): TabSection[] {
  const groups: Record<string, ChartCard[]> = {
    "General Comb: countones": [],
    "Comb + Liveness: onehot": [],
    "Structured Datapath: linear_sec": [],
    "Sequential Runtime: std::counter": [],
    "Sequential Runtime: std::fifo": [],
  };

  for (const card of cards) {
    if (card.benchName.includes("linear_sec")) {
      groups["Structured Datapath: linear_sec"].push(card);
    } else if (card.benchName.includes("countones")) {
      groups["General Comb: countones"].push(card);
    } else if (card.benchName.includes("std_counter")) {
      groups["Sequential Runtime: std::counter"].push(card);
    } else if (card.benchName.includes("fifo")) {
      groups["Sequential Runtime: std::fifo"].push(card);
    } else if (card.benchName.includes("onehot")) {
      groups["Comb + Liveness: onehot"].push(card);
    }
  }

  return Object.entries(groups)
    .filter(([, c]) => c.length > 0)
    .map(([label, c]) => ({ label, cards: c }));
}

function singleSection(cards: ChartCard[]): TabSection[] {
  return cards.length > 0 ? [{ label: "", cards }] : [];
}

function heliodorSections(cards: ChartCard[]): TabSection[] {
  const architectures = [
    {
      label: "x86-64 host",
      runtimes: new Set<Series["runtime"]>([
        // JIT-only samples omit the host testbench. Keep them in the raw
        // history for Celox regressions, outside cross-simulator comparisons.
        "heliodor-native-x86_64",
        "heliodor-native-parallel-x86_64",
        "heliodor-tiered-x86_64",
        "heliodor-veryl-tiered-x86_64",
        "heliodor-veryl-x86_64",
      ]),
    },
    {
      label: "AArch64 host",
      runtimes: new Set<Series["runtime"]>([
        "heliodor-native-aarch64",
        "heliodor-native-parallel-aarch64",
        "heliodor-tiered-aarch64",
        "heliodor-veryl-tiered-aarch64",
        "heliodor-veryl-aarch64",
      ]),
    },
  ];

  return architectures
    .map(({ label, runtimes }) => ({
      label,
      cards: cards
        .map((card) => ({
          ...card,
          series: card.series.filter((series) => runtimes.has(series.runtime)),
        }))
        .filter((card) => card.series.length > 0),
    }))
    .filter((section) => section.cards.length > 0);
}

const microbenchmarkTabs: TabDef[] = [
  { key: "counter", label: "Counter", match: (n) => n.includes("top_n1000"), sections: singleSection },
  { key: "stdlib", label: "Std Library", match: (n) => /linear_sec|countones|std_counter|fifo|onehot/.test(n), sections: stdlibSections },
];

function rtlmeterSections(cards: ChartCard[]): TabSection[] {
  return ["two-state", "four-state"].map(state => ({
    label: state === "two-state" ? "2-state" : "4-state",
    cards: cards.filter(card => card.benchName.includes(`_${state}_`)),
  })).filter(section => section.cards.length > 0);
}

const overviewTabs: TabDef[] = [
  { key: "rtlmeter", label: "RTLMeter", match: n => n.startsWith("rtlmeter_"), sections: rtlmeterSections },
  { key: "taxi", label: "Taxi / cocotb", match: (n) => n.startsWith("taxi_"), sections: singleSection },
  {
    key: "heliodor",
    label: "Heliodor Linux",
    match: (n) => n.startsWith("heliodor_linux_boot_") || n.startsWith("heliodor_suite_"),
    sections: heliodorSections,
  },
  { key: "rica", label: "rica", match: (n) => n.startsWith("collection_rica_"), sections: singleSection },
  {
    key: "circuits",
    label: "Representative Circuits",
    match: (n) => n.startsWith("collection_") && !n.startsWith("collection_rica_"),
    sections: singleSection,
  },
];

function apiSections(cards: ChartCard[]): TabSection[] {
  const groups: Record<string, ChartCard[]> = {
    Overhead: [],
    "Time-based Simulation": [],
    "Testbench Helpers": [],
  };

  for (const card of cards) {
    if (/^simulator_tick_|^simulation_step_/.test(card.benchName)) {
      groups["Overhead"].push(card);
    } else if (/^simulation_time_|^runUntil/.test(card.benchName)) {
      groups["Time-based Simulation"].push(card);
    } else {
      groups["Testbench Helpers"].push(card);
    }
  }

  return Object.entries(groups)
    .filter(([, c]) => c.length > 0)
    .map(([label, c]) => ({ label, cards: c }));
}

const diagnosticTabs: TabDef[] = [
  ...overviewTabs,
  ...microbenchmarkTabs,
  {
    key: "api",
    label: "API",
    match: (n) =>
      /^simulator_tick_|^simulation_step_|^simulation_time_|^waitForCycles|^manual_step|^runUntil/.test(n),
    sections: apiSections,
  },
  {
    key: "optimize",
    label: "Optimize",
    match: (n) => n.includes("optimize"),
    sections: singleSection,
  },
];

const tabs = computed(() => (props.mode === "diagnostic" ? diagnosticTabs : overviewTabs));

function classifySeries(benchName: string): string {
  for (const tab of [...tabs.value].reverse()) {
    if (tab.match(benchName)) return tab.key;
  }
  return "hidden";
}

// --- Color palette ---

const RUNTIME_COLORS: Record<string, string> = {
  "rtlmeter-celox": "#64748b",
  "rtlmeter-celox-auto": "#2563eb",
  "rtlmeter-celox-native": "#2563eb",
  "rtlmeter-verilator": "#f97316",
  "rtlmeter-xezim": "#16a34a",
  "taxi-celox": "#2563eb",
  "taxi-verilator": "#f97316",
  "collection-celox-veryl-native": "#2563eb",
  "collection-celox-tiered": "#2563eb",
  "collection-veryl-tiered": "#e87924",
  rust: "#3b82f6",
  "rust-dse": "#a855f7",
  "native-tb": "#f43f5e",
  ts: "#22c55e",
  verilator: "#f97316",
  "heliodor-native-x86_64-jit": "#06b6d4",
  "heliodor-native-x86_64": "#2563eb",
  "heliodor-native-parallel-x86_64": "#0f766e",
  "heliodor-tiered-x86_64": "#8b5cf6",
  "heliodor-veryl-tiered-x86_64": "#f97316",
  "heliodor-veryl-x86_64": "#f97316",
  "heliodor-native-aarch64": "#16a34a",
  "heliodor-native-parallel-aarch64": "#0f766e",
  "heliodor-tiered-aarch64": "#8b5cf6",
  "heliodor-veryl-tiered-aarch64": "#f97316",
  "heliodor-veryl-aarch64": "#f97316",
};

const RUNTIME_LABELS: Record<string, string> = {
  "rtlmeter-celox": "Celox (earlier settings)",
  "rtlmeter-celox-auto": "Celox tiered (auto JIT) O2",
  "rtlmeter-celox-native": "Celox native O2",
  "rtlmeter-verilator": "Verilator (4-state experimental)",
  "rtlmeter-xezim": "xezim release VM",
  "taxi-celox": "Celox native O1 · SV / cocotb",
  "taxi-verilator": "Verilator · SV / cocotb",
  "collection-celox-veryl-native": "Celox native · Veryl frontend / Veryl TB",
  "collection-celox-tiered": "Celox tiered · Veryl TB",
  "collection-veryl-tiered": "Veryl simulator tiered · Veryl TB",
  rust: "Celox (rust)",
  "rust-dse": "Celox (rust-dse)",
  "native-tb": "Celox (native-tb)",
  ts: "Celox (ts)",
  verilator: "Verilator",
  "heliodor-native-x86_64-jit": "Native x86-64 (JIT code only)",
  "heliodor-native-x86_64": "Native x86-64",
  "heliodor-native-parallel-x86_64": "Native x86-64, multi-threaded",
  "heliodor-tiered-x86_64": "Celox tiered JIT x86-64",
  "heliodor-veryl-tiered-x86_64": "Veryl-CC tiered x86-64",
  "heliodor-veryl-x86_64": "Veryl-CC synchronous x86-64",
  "heliodor-native-aarch64": "Native AArch64",
  "heliodor-native-parallel-aarch64": "Native AArch64, multi-threaded",
  "heliodor-tiered-aarch64": "Celox tiered JIT AArch64",
  "heliodor-veryl-tiered-aarch64": "Veryl-CC tiered AArch64",
  "heliodor-veryl-aarch64": "Veryl-CC synchronous AArch64",
};

// --- State ---

const loading = ref(true);
const error = ref("");
const rawData = ref<BenchData | null>(null);
const activeTab = ref("heliodor");

// --- Helpers ---

function stripPrefix(name: string): string {
  return name.replace(
    /^(rtlmeter-celox-native|rtlmeter-celox-auto|rtlmeter-celox|rtlmeter-verilator|rtlmeter-xezim|taxi-celox|taxi-verilator|collection-celox-tiered|collection-veryl-tiered|collection-celox-veryl-native|rust-dse|rust|ts|verilator|heliodor-celox-jit|heliodor-celox-total|heliodor-celox-compile|heliodor-celox-tiered|heliodor-celox-tiered-aarch64|heliodor-veryl-tiered-x86_64|heliodor-veryl-tiered-aarch64|heliodor-veryl|heliodor-veryl-compile|heliodor-native-x86_64|heliodor-native-parallel-x86_64|heliodor-veryl-cc-x86_64|heliodor-native-aarch64|heliodor-native-parallel-aarch64|heliodor-veryl-cc-aarch64)\//,
    "",
  );
}

function isRetiredBenchmark(name: string): boolean {
  return /\/heliodor_linux_boot_/.test(name)
    || name.startsWith("heliodor-cranelift-x86_64/")
    || name.startsWith("heliodor-cranelift-aarch64/");
}

/** Normalize variant-specific benchmark names so they merge into the same chart cards */
function normalizeBenchName(benchName: string): string {
  if (benchName.startsWith("native_tb_")) {
    return benchName
      .replace(/^native_tb_build_/, "simulation_build_")
      .replace(/^native_tb_raw_tick_/, "simulation_tick_")
      .replace(/_counter_n(\d+)/, "_top_n$1");
  }

  if (benchName.startsWith("dse_")) {
    return benchName
      .replace(/^dse_build_/, "simulation_build_")
      .replace(/^dse_eval_/, "simulation_eval_")
      .replace(/^dse_tick_/, "simulation_tick_")
      .replace(/^dse_testbench_eval_/, "testbench_eval_")
      .replace(/^dse_testbench_tick_/, "testbench_tick_");
  }

  return benchName;
}

function runtime(name: string): Series["runtime"] | null {
  if (name.startsWith("rtlmeter-celox-native/")) return "rtlmeter-celox-native";
  if (name.startsWith("rtlmeter-celox-auto/")) return "rtlmeter-celox-auto";
  if (name.startsWith("rtlmeter-celox/")) return "rtlmeter-celox";
  if (name.startsWith("rtlmeter-verilator/")) return "rtlmeter-verilator";
  if (name.startsWith("rtlmeter-xezim/")) return "rtlmeter-xezim";
  if (name.startsWith("taxi-celox/")) return "taxi-celox";
  if (name.startsWith("taxi-verilator/")) return "taxi-verilator";
  if (name.startsWith("collection-celox-tiered/")) return "collection-celox-tiered";
  if (name.startsWith("collection-veryl-tiered/")) return "collection-veryl-tiered";
  if (name.startsWith("collection-celox-veryl-native/")) return "collection-celox-veryl-native";
  if (name.startsWith("heliodor-celox-jit/")) return "heliodor-native-x86_64-jit";
  if (name.startsWith("heliodor-celox-total/")) return "heliodor-native-x86_64";
  if (name.startsWith("heliodor-celox-compile/")) return "heliodor-native-x86_64";
  if (name.startsWith("heliodor-celox-tiered/")) return "heliodor-tiered-x86_64";
  if (name.startsWith("heliodor-celox-tiered-aarch64/")) return "heliodor-tiered-aarch64";
  if (name.startsWith("heliodor-veryl-tiered-x86_64/")) return "heliodor-veryl-tiered-x86_64";
  if (name.startsWith("heliodor-veryl-tiered-aarch64/")) return "heliodor-veryl-tiered-aarch64";
  if (name.startsWith("heliodor-veryl-compile/")) return "heliodor-veryl-x86_64";
  if (name.startsWith("heliodor-veryl/")) return "heliodor-veryl-x86_64";
  if (name.startsWith("heliodor-native-x86_64/")) return "heliodor-native-x86_64";
  if (name.startsWith("heliodor-native-parallel-x86_64/")) return "heliodor-native-parallel-x86_64";
  if (name.startsWith("heliodor-veryl-cc-x86_64/")) return "heliodor-veryl-x86_64";
  if (name.startsWith("heliodor-native-aarch64/")) return "heliodor-native-aarch64";
  if (name.startsWith("heliodor-native-parallel-aarch64/")) return "heliodor-native-parallel-aarch64";
  if (name.startsWith("heliodor-veryl-cc-aarch64/")) return "heliodor-veryl-aarch64";
  if (name.startsWith("rust-dse/")) return "rust-dse";
  if (name.startsWith("rust/") && stripPrefix(name).startsWith("native_tb_")) return "native-tb";
  if (name.startsWith("rust/")) return "rust";
  if (name.startsWith("ts/")) return "ts";
  if (name.startsWith("verilator/")) return "verilator";
  return null;
}

function toMicroseconds(value: number, unit: string): number {
  const u = unit.toLowerCase().trim();
  if (u === "ns/iter" || u === "ns") return value / 1000;
  if (u === "ms") return value * 1000;
  return value;
}

function formatUs(us: number): string {
  if (us < 1) return `${(us * 1000).toFixed(1)} ns`;
  if (us < 1000) return `${us.toFixed(2)} µs`;
  if (us < 1_000_000) return `${(us / 1000).toFixed(2)} ms`;
  return `${(us / 1_000_000).toFixed(2)} s`;
}

function shortDate(epoch: number): string {
  const d = new Date(epoch);
  return `${d.getMonth() + 1}/${d.getDate()}`;
}

function rtlmeterDesignName(name: string): string {
  return name === "e203" ? "HummingbirdV2-E203" : `XuanTie-${name.toUpperCase()}`;
}

/** Format chart title from benchName */
function formatChartTitle(benchName: string): string {
  const rtlmeter = benchName.match(/^rtlmeter_(e902|e906|e203)_hello_v1_x64_(two-state|four-state)_total$/);
  if (rtlmeter) return `${rtlmeterDesignName(rtlmeter[1])} hello · cold source-to-finish`;
  const rtlmeterCmark = benchName.match(/^rtlmeter_(e902|e906|e203)_cmark_v1_x64_(two-state|four-state)_sim$/);
  if (rtlmeterCmark) return `${rtlmeterDesignName(rtlmeterCmark[1])} CoreMark · steady-state simulation`;
  const rtlmeterSteady = benchName.match(/^rtlmeter_(e902|e906|e203)_([a-z0-9]+)_v1_x64_(two-state|four-state)_sim$/);
  if (rtlmeterSteady) return `${rtlmeterDesignName(rtlmeterSteady[1])} ${rtlmeterSteady[2]} · steady-state simulation`;
  let s = benchName;
  const rica = s.match(/^collection_rica_(kernel-[a-z-]+)_([a-f0-9]+)_(x64|arm64)_total$/);
  if (rica) return `rica ${rica[1]} · total · ${rica[3]} · workload ${rica[2]}`;
  const taxi = s.match(/^taxi_(lfsr64|phy64|rx16|rx8|rx32)_v1_x64_(body|process|compilation)$/);
  if (taxi) {
    const phases: Record<string, string> = {
      body: "test body (median of 3)", process: "whole process (median of 3)",
      compilation: "HDL compilation (single cold build)",
    };
    return `Taxi ${taxi[1]} · ${phases[taxi[2]]} · x86-64 · v1`;
  }

  // Strip module identifiers for stdlib
  s = s.replace(/^linear_sec_p6_/, "");
  s = s.replace(/^countones_w64_/, "");
  s = s.replace(/^std_counter_w32_/, "");
  s = s.replace(/^std_gray_counter_w32_/, "");
  s = s.replace(/^fifo_w8_d16_/, "");
  s = s.replace(/^gray_codec_w32_/, "");
  s = s.replace(/^edge_detector_w32_/, "");
  s = s.replace(/^onehot_w64_/, "");
  s = s.replace(/^lfsr_w32_/, "");
  // Strip counter workload identifiers
  s = s.replace(/_top_n1000/, "");
  // Strip optimize prefix patterns
  s = s.replace(/^optimize_/, "");
  s = s.replace(
    /^collection_(sha256|fft|lz77)_([a-f0-9]+)_(x64|arm64)_(compilation|execution|total)$/,
    (_match, circuit, contract, arch, phase) => `${circuit.toUpperCase()} · ${phase} · ${arch} · workload ${contract}`,
  );
  s = s.replace(
    /^heliodor_suite_(?:(66|71|71v)_)?(smp_)?linux_boot(?:_([248])hart)?_(.+)$/,
    (_match, version, _smp, harts, metric) => {
      const kernels: Record<string, string> = {
        "66": "6.6",
        "71": "7.1",
        "71v": "7.1 (vector)",
      };
      const labels: Record<string, string> = {
        compilation: "compilation (synchronous)",
        execution: "execution (after compilation)",
        startup: "tiered startup",
        end_to_end: "tiered end to end",
        tiered_execution: "tiered execution (includes background compilation)",
      };
      return `Linux ${kernels[version] ?? "5.15"} / ${harts ?? "1"} hart / ${labels[metric] ?? metric}`;
    },
  );
  s = s.replace(/^heliodor_linux_boot_execution$/, "Linux boot execution (after compilation)");
  s = s.replace(/^heliodor_linux_boot_compilation$/, "Linux boot compilation (synchronous)");
  s = s.replace(/^heliodor_linux_boot_startup$/, "Tiered startup until simulation begins");
  s = s.replace(/^heliodor_linux_boot_end_to_end$/, "Tiered Linux boot (end to end)");
  s = s.replace(/^heliodor_linux_boot_tiered_execution$/, "Tiered execution (includes background compilation)");

  // Replace operation names (longer prefixes first to avoid partial matches)
  s = s.replace(/^native_tb_run/, "Native TB run");
  s = s.replace(/^native_tb_exec/, "Native TB exec");
  s = s.replace(/^simulation_time_build/, "Time build");
  s = s.replace(/^simulation_time_tick/, "Time tick");
  s = s.replace(/^simulation_build/, "Build");
  s = s.replace(/^simulation_eval/, "Eval");
  s = s.replace(/^simulation_tick/, "Tick");
  s = s.replace(/^simulation_step/, "Step");
  s = s.replace(/^simulator_tick/, "Simulator tick");
  s = s.replace(/^testbench_array_tick/, "Testbench (array) tick");
  s = s.replace(/^testbench_eval/, "Testbench eval");
  s = s.replace(/^testbench_tick/, "Testbench tick");
  s = s.replace(/^manual_step/, "Manual step");
  s = s.replace(/^waitForCycles/, "waitForCycles");
  s = s.replace(/^runUntil/, "runUntil");

  // Format iteration counts: _x1000000 → ×1M, _x1000 → ×1K, _x1 → ×1
  s = s.replace(/_x(\d+)$/, (_, n) => {
    const num = parseInt(n, 10);
    if (num >= 1_000_000) return ` ×${num / 1_000_000}M`;
    if (num >= 1_000) return ` ×${num / 1_000}K`;
    return ` ×${num}`;
  });

  // Clean up remaining underscores
  s = s.replace(/_/g, " ");

  // Capitalize first letter
  s = s.charAt(0).toUpperCase() + s.slice(1);

  return s;
}

// --- Computed: all series ---

const allSeries = computed<Series[]>(() => {
  if (!rawData.value) return [];

  const seriesByKey = new Map<
    string,
    Omit<Series, "points"> & { pointsByDate: Map<number, SeriesPoint> }
  >();

  for (const [, entries] of Object.entries(rawData.value.entries)) {
    for (const entry of entries) {
      for (const b of entry.benches) {
        if (isRetiredBenchmark(b.name)) continue;
        const seriesRuntime = runtime(b.name);
        if (!seriesRuntime) continue;
        const benchName = normalizeBenchName(stripPrefix(b.name));
        // Keep historical phase samples in the archive, but compare tiered
        // implementations only by complete workload time.
        if (seriesRuntime.includes("tiered") &&
            !benchName.endsWith("_total") && !benchName.endsWith("_end_to_end")) continue;
        // Hosted runners hand out different CPU models between runs, so one
        // backend is one series per CPU. Merging them would read as a
        // regression whenever the runner happens to change model.
        const cpu = entry.cpu ?? "";
        const key = `${seriesRuntime}/${benchName}/${cpu}`;
        let series = seriesByKey.get(key);
        if (!series) {
          series = {
            key,
            benchName,
            runtime: seriesRuntime,
            cpu,
            pointsByDate: new Map(),
          };
          seriesByKey.set(key, series);
        }
        series.pointsByDate.set(entry.date, {
          date: entry.date,
          commit: entry.commit.id.slice(0, 7),
          commitUrl: entry.commit.url,
          value: toMicroseconds(b.value, b.unit),
        });
      }
    }
  }

  return [...seriesByKey.values()].map(({ pointsByDate, ...series }) => ({
    ...series,
    points: [...pointsByDate.values()].sort((a, b) => a.date - b.date),
  }));
});

// --- CPU series styles ---

// Line style, not color, separates the CPUs of one backend: color stays
// reserved for the backend comparison. The most frequent CPU keeps the plain
// solid line, and results published before CPU recording share the last slot.
const CPU_DASHES: number[][] = [[], [6, 3], [2, 3], [12, 3, 2, 3], [4, 4]];
const CPU_UNRECORDED = "";

const cpuStyles = computed(() => {
  const counts = new Map<string, number>();
  for (const s of allSeries.value) {
    counts.set(s.cpu, (counts.get(s.cpu) ?? 0) + s.points.length);
  }
  const cpus = [...counts.keys()]
    .filter((cpu) => cpu !== CPU_UNRECORDED)
    .sort((a, b) => (counts.get(b) ?? 0) - (counts.get(a) ?? 0) || a.localeCompare(b));
  return new Map([...cpus, CPU_UNRECORDED].map((cpu, index) => [cpu, index]));
});

function cpuRank(cpu: string): number {
  return cpuStyles.value.get(cpu) ?? 0;
}

function cpuDash(cpu: string): number[] {
  return CPU_DASHES[cpuRank(cpu) % CPU_DASHES.length];
}

function seriesLabel(series: Series): string {
  const runtime = RUNTIME_LABELS[series.runtime] ?? series.runtime;
  return series.cpu ? `${runtime} · ${series.cpu}` : `${runtime} · CPU not recorded`;
}

function isPrimaryBench(benchName: string): boolean {
  return PRIMARY_COUNTER_BENCHES.has(benchName)
    || PRIMARY_STDLIB_BENCHES.has(benchName)
    || benchName.startsWith("heliodor_linux_boot_")
    || benchName.startsWith("heliodor_suite_")
    || benchName.startsWith("collection_")
    || benchName.startsWith("taxi_")
    || benchName.startsWith("rtlmeter_");
}

// --- Computed: tabs with chart cards ---

const tabData = computed(() => {
  const seriesList =
    props.mode === "diagnostic"
      ? allSeries.value
      : allSeries.value.filter((s) => isPrimaryBench(s.benchName));
  if (seriesList.length === 0) return new Map<string, TabSection[]>();

  // Group all series by tab
  const tabSeries = new Map<string, Series[]>();
  for (const tab of tabs.value) {
    tabSeries.set(tab.key, []);
  }

  for (const s of seriesList) {
    const tabKey = classifySeries(s.benchName);
    if (tabKey === "hidden") continue;
    tabSeries.get(tabKey)?.push(s);
  }

  // Within each tab, group series by benchName into chart cards
  const result = new Map<string, TabSection[]>();

  for (const tab of tabs.value) {
    const tabSeriesList = tabSeries.get(tab.key) ?? [];

    // Group by benchName
    const byBenchName = new Map<string, Series[]>();
    for (const s of tabSeriesList) {
      if (!byBenchName.has(s.benchName)) byBenchName.set(s.benchName, []);
      byBenchName.get(s.benchName)!.push(s);
    }

    // Lead circuit comparisons with cold-process total time.
    const cards: ChartCard[] = [...byBenchName.entries()]
      .sort(([a], [b]) => {
        const rank = (name: string) => name.startsWith("collection_")
          ? (name.endsWith("_total") ? 0 : 1) : 0;
        return rank(a) - rank(b) || a.localeCompare(b);
      })
      .map(([benchName, series]) => ({
        benchName,
        title: formatChartTitle(benchName),
        series: series.sort(
          (a, b) =>
            a.runtime.localeCompare(b.runtime) || cpuRank(a.cpu) - cpuRank(b.cpu),
        ),
      }));

    result.set(tab.key, tab.sections(cards));
  }

  return result;
});

function rtlmeterRunName(entry: BenchEntry): string {
  const run = entry.rtlmeter!;
  const steady = run.contract === "rtlmeter-steady-state-v1" ||
    (!run.contract && entry.benches.some(bench => bench.name.endsWith("_sim")));
  return `${rtlmeterDesignName(run.case)} · ${steady ? "CoreMark" : "hello"}`;
}

function rtlmeterDetails(row: RtlmeterStatus["results"][number]): string {
  if (row.reason) return row.reason;
  if (row.status !== "passed") return row.status;
  const samples = row.samples?.filter(sample => sample.scheduler);
  if (!samples?.length) return "Success output and clock count verified";
  const switched = samples.filter(sample => sample.scheduler!.status === "Promoted").length;
  return `Output and clock count verified. Switched to the native scheduler in ${switched} of ${samples.length} runs.`;
}

const rtlmeterStatuses = computed(() => {
  const latest = new Map<string, BenchEntry>();
  for (const entries of Object.values(rawData.value?.entries ?? {})) {
    for (const entry of entries) {
      if (!entry.rtlmeter) continue;
      const key = rtlmeterRunName(entry);
      if (!latest.has(key) || latest.get(key)!.date < entry.date) latest.set(key, entry);
    }
  }
  return [...latest.values()].sort((a, b) => rtlmeterRunName(a).localeCompare(rtlmeterRunName(b)));
});

/** Which tabs actually have data */
const availableTabs = computed(() =>
  tabs.value.filter((t) => {
    const sections = tabData.value.get(t.key);
    return (t.key === "rtlmeter" && rtlmeterStatuses.value.length > 0) || (sections && sections.some((s) => s.cards.length > 0));
  }),
);

/** Active tab's sections */
const activeSections = computed(() =>
  tabData.value.get(activeTab.value) ?? [],
);

// Share the legend across cards so CPU names never consume plot space.
const activeSeries = computed(() =>
  activeSections.value.flatMap((section) => section.cards.flatMap((card) => card.series)),
);
const legendRuntimes = computed(() =>
  [...new Set(activeSeries.value.map((series) => series.runtime))].sort(),
);
const legendCpus = computed(() =>
  [...new Set(activeSeries.value.map((series) => series.cpu))]
    .sort((a, b) => cpuRank(a) - cpuRank(b)),
);
const hiddenRuntimes = ref(new Set<string>());
const hiddenCpus = ref(new Set<string>());

function toggleLegend(hidden: Set<string>, key: string) {
  if (hidden.has(key)) hidden.delete(key);
  else hidden.add(key);
}

// --- Chart data builder per card ---

function buildChartData(card: ChartCard) {
  const dateSet = new Set<number>();
  for (const s of card.series) {
    for (const p of s.points) dateSet.add(p.date);
  }
  const dates = [...dateSet].sort((a, b) => a - b);
  const labels = dates.map((d) => shortDate(d));

  const datasets = card.series.map((s) => {
    const color = RUNTIME_COLORS[s.runtime];
    const dateToValue = new Map(s.points.map((p) => [p.date, p.value]));
    return {
      label: seriesLabel(s),
      hidden: hiddenRuntimes.value.has(s.runtime) || hiddenCpus.value.has(s.cpu),
      data: dates.map((d) => dateToValue.get(d) ?? null),
      borderColor: color,
      backgroundColor: color + "1a",
      borderDash: cpuDash(s.cpu),
      tension: 0.3,
      pointRadius: 2,
    };
  });

  return { labels, datasets };
}

function makeChartOptions() {
  return {
    responsive: true,
    maintainAspectRatio: false,
    interaction: {
      mode: "index" as const,
      intersect: false,
    },
    plugins: {
      legend: {
        display: false,
      },
      tooltip: {
        callbacks: {
          label: (ctx: any) =>
            `${ctx.dataset.label}: ${formatUs(ctx.parsed.y)}`,
        },
      },
    },
    scales: {
      x: {
        ticks: { color: "#9ca3af", font: { size: 10 } },
        grid: { color: "rgba(255,255,255,0.06)" },
      },
      y: {
        min: 0,
        ticks: {
          color: "#9ca3af",
          font: { size: 10 },
          callback: (v: number) => formatUs(v),
        },
        grid: { color: "rgba(255,255,255,0.06)" },
      },
    },
    spanGaps: true,
  };
}

const chartOptions = makeChartOptions();

// --- URL synchronization ---

const TAB_QUERY_PARAM = "tab";
let dashboardPathname = "";

function activateTabFromUrl(): boolean {
  const requestedTab = new URL(window.location.href).searchParams.get(
    TAB_QUERY_PARAM,
  );
  if (!requestedTab || !availableTabs.value.some((tab) => tab.key === requestedTab)) {
    return false;
  }

  activeTab.value = requestedTab;
  return true;
}

function updateTabInUrl(tab: string, replace = false) {
  const url = new URL(window.location.href);
  if (url.searchParams.get(TAB_QUERY_PARAM) === tab) return;

  url.searchParams.set(TAB_QUERY_PARAM, tab);
  const method = replace ? "replaceState" : "pushState";
  window.history[method](window.history.state, "", url);
}

function selectTab(tab: string) {
  activeTab.value = tab;
  updateTabInUrl(tab);
}

function handlePopState() {
  if (window.location.pathname !== dashboardPathname) return;

  if (!activateTabFromUrl() && availableTabs.value.length > 0) {
    activeTab.value = availableTabs.value[0].key;
    updateTabInUrl(activeTab.value, true);
  }
}

// --- Fetch data ---

onMounted(async () => {
  dashboardPathname = window.location.pathname;
  window.addEventListener("popstate", handlePopState);

  try {
    const res = await fetch("/celox/dev/bench/data.js");
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const text = await res.text();
    const jsonStr = text
      .replace(/^window\.BENCHMARK_DATA\s*=\s*/, "")
      .replace(/;\s*$/, "");
    rawData.value = JSON.parse(jsonStr);
  } catch (e: any) {
    error.value = e.message || "Failed to load benchmark data";
  } finally {
    loading.value = false;
  }

  // Restore a linked tab, or default to the first tab that has data.
  if (!activateTabFromUrl() && availableTabs.value.length > 0) {
    activeTab.value = availableTabs.value[0].key;
    updateTabInUrl(activeTab.value, true);
  }
});

onBeforeUnmount(() => {
  window.removeEventListener("popstate", handlePopState);
});
</script>

<template>
  <div class="bench-dashboard">
    <!-- Loading / Error -->
    <div v-if="loading" class="bench-status">Loading benchmark data...</div>
    <div v-else-if="error" class="bench-status bench-error">
      <p>Could not load benchmark data: {{ error }}</p>
      <p>
        Data is published by CI to
        <a href="https://celox-sim.github.io/celox/dev/bench/"
          >the external dashboard</a
        >. It may not be available in local dev mode.
      </p>
    </div>

    <template v-else>
      <!-- Tab bar -->
      <div class="bench-tabs">
        <button
          v-for="tab in availableTabs"
          :key="tab.key"
          :class="['bench-tab', { active: activeTab === tab.key }]"
          @click="selectTab(tab.key)"
        >
          {{ tab.label }}
        </button>
      </div>

      <p v-if="activeTab === 'heliodor'" class="bench-methodology">
        Synchronous runs finish compilation before simulation begins. Tiered runs
        start on the interpreter (Celox) or Cranelift (Veryl-CC), then switch to
        compiled code when it is ready. Tiered charts show the complete interval
        from before design analysis through Linux boot completion, including
        compilation while simulation is running. Each Veryl-CC run uses an empty C compilation
        cache. Building the benchmark executables is excluded.
        Execution time includes the testbench for both simulators.
      </p>

      <template v-if="activeTab === 'rtlmeter'">
        <p class="bench-methodology">
          E902, E906 and E203 hello results include HDL compilation and execution
          from a cold start. Celox uses its default tiered JIT. Verilator builds
          C++ in a fresh directory for each run. CoreMark charts show simulation
          time with Celox native. Each point is the median of three runs on one logical CPU.
          2-state and 4-state results have separate charts. xezim has no global
          2-state mode. Verilator 4-state is experimental and must pass an X/Z probe.
          <a :href="withBase('/benchmarks/rtlmeter.html')">Measurement details</a>.
        </p>
        <div v-for="entry in rtlmeterStatuses" :key="rtlmeterRunName(entry)" class="bench-methodology">
          <h3>{{ rtlmeterRunName(entry) }} · latest qualification</h3>
          <p><a :href="entry.rtlmeter!.run">Raw logs and versions</a> · {{ entry.cpu }} · {{ new Date(entry.date).toLocaleDateString() }}</p>
          <table>
            <thead><tr><th>Simulator</th><th>State</th><th>Status</th><th>Details</th></tr></thead>
            <tbody>
              <tr v-for="row in entry.rtlmeter!.results" :key="row.engine + row.stateModel">
                <td>{{ entry.rtlmeter!.versions[row.engine]?.split('\n')[0] ?? row.engine }}{{ row.experimental ? ' (experimental)' : '' }}</td>
                <td>{{ row.stateModel }}</td><td>{{ row.status }}</td><td>{{ rtlmeterDetails(row) }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </template>

      <p v-if="activeTab === 'taxi'" class="bench-methodology">
        Unmodified pinned Taxi tests, paired on one VM and CPU with the same seed.
        Each runtime point is the median of three fresh processes in alternating
        simulator order. Test body includes Python stimulus and assertions; whole
        process includes startup. HDL compilation is a separate single cold build.
        Celox uses native O1, two-state; Verilator uses the standard cocotb VPI
        adapter and default C++ -Os. Failed, skipped or incomplete tests are excluded
        from publication. <a :href="withBase('/benchmarks/taxi.html')">Measurement details</a>.
      </p>

      <p v-if="activeTab === 'circuits' || activeTab === 'rica'" class="bench-methodology">
        Fixed self-checking workloads, compared by total process time including
        compilation, resets, stimulus and assertions. Each point is the median
        of three fresh processes. Different workload
        contracts and host architectures have separate charts. No SV frontend
        comparison is implied by the Veryl results.
      </p>

      <div v-if="activeSeries.length" class="bench-legend">
        <p class="bench-legend-help">Click a runtime or CPU to show / hide its results.</p>
        <div class="bench-legend-group" role="group" aria-label="Runtimes">
          <span class="bench-legend-label">Runtime · color</span>
          <div class="bench-legend-items">
            <button
              v-for="runtime in legendRuntimes"
              :key="runtime"
              class="bench-legend-item"
              :aria-pressed="!hiddenRuntimes.has(runtime)"
              @click="toggleLegend(hiddenRuntimes, runtime)"
            >
              <span class="bench-legend-color" :style="{ background: RUNTIME_COLORS[runtime] }" />
              <span>{{ RUNTIME_LABELS[runtime] ?? runtime }}</span>
            </button>
          </div>
        </div>
        <div class="bench-legend-group" role="group" aria-label="CPUs">
          <span class="bench-legend-label">CPU · line style</span>
          <div class="bench-legend-items">
            <button
              v-for="cpu in legendCpus"
              :key="cpu"
              class="bench-legend-item"
              :aria-pressed="!hiddenCpus.has(cpu)"
              @click="toggleLegend(hiddenCpus, cpu)"
            >
              <svg width="36" height="12" viewBox="0 0 36 12" aria-hidden="true">
                <line x1="0" y1="6" x2="36" y2="6" stroke="currentColor" stroke-width="2" :stroke-dasharray="cpuDash(cpu).join(' ')" />
              </svg>
              <span>{{ cpu || 'CPU not recorded' }}</span>
            </button>
          </div>
        </div>
      </div>

      <!-- Tab content: sections with chart card grids -->
      <div
        v-if="activeSections.length > 0"
        :class="['bench-sections', { 'bench-sections-columns': activeTab === 'stdlib' }]"
      >
        <div
          v-for="section in activeSections"
          :key="section.label"
          :class="['bench-section', { 'bench-section-column': activeTab === 'stdlib' }]"
        >
          <h3 v-if="section.label" class="bench-section-title">
            {{ section.label }}
          </h3>
          <div
            :class="[
              activeTab === 'stdlib' ? 'bench-column-cards' : 'bench-grid',
            ]"
          >
            <div
              v-for="card in section.cards"
              :key="card.benchName"
              class="bench-card"
            >
              <div class="bench-card-title">{{ card.title }}</div>
              <div class="bench-card-chart">
                <Line
                  :data="buildChartData(card)"
                  :options="(chartOptions as any)"
                />
              </div>
            </div>
          </div>
        </div>
      </div>
      <div v-else class="bench-status">
        No benchmark data for this category.
      </div>
    </template>
  </div>
</template>

<style scoped>
.bench-dashboard {
  margin-top: 1rem;
}

.bench-status {
  padding: 2rem;
  text-align: center;
  color: var(--vp-c-text-2);
}

.bench-methodology {
  color: var(--vp-c-text-2);
  font-size: 0.9rem;
}

.bench-error {
  color: var(--vp-c-danger-1);
}

/* --- Tab bar --- */

.bench-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 0;
  border-bottom: 2px solid var(--vp-c-divider);
  margin-bottom: 1.25rem;
}

.bench-tab {
  padding: 0.5rem 1.25rem;
  border: none;
  background: transparent;
  color: var(--vp-c-text-2);
  cursor: pointer;
  font-size: 0.9rem;
  font-weight: 500;
  border-bottom: 2px solid transparent;
  margin-bottom: -2px;
  transition: color 0.15s, border-color 0.15s;
}

.bench-tab:hover {
  color: var(--vp-c-brand-1);
}

.bench-tab.active {
  color: var(--vp-c-brand-1);
  border-bottom-color: var(--vp-c-brand-1);
}

/* --- Sections --- */

.bench-legend {
  margin-bottom: 1.25rem;
  padding: 0.75rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 8px;
}

.bench-legend-help {
  margin: 0 0 0.5rem;
  font-size: 0.8rem;
  color: var(--vp-c-text-2);
}

.bench-legend-group + .bench-legend-group {
  margin-top: 0.75rem;
}

.bench-legend-label {
  display: block;
  margin-bottom: 0.35rem;
  font-size: 0.75rem;
  font-weight: 600;
  color: var(--vp-c-text-2);
}

.bench-legend-items {
  display: flex;
  flex-wrap: wrap;
  gap: 0.35rem 0.5rem;
}

.bench-legend-item {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  max-width: 100%;
  padding: 0.3rem 0.5rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 4px;
  color: var(--vp-c-text-1);
  background: var(--vp-c-bg-soft);
  font-size: 0.75rem;
  line-height: 1.5;
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.bench-legend-item:hover {
  border-color: var(--vp-c-brand-1);
}

.bench-legend-item:focus-visible {
  outline: 2px solid var(--vp-c-brand-1);
  outline-offset: 2px;
}

.bench-legend-item[aria-pressed="false"] {
  opacity: 0.5;
  text-decoration: line-through;
}

.bench-legend-color {
  width: 10px;
  height: 10px;
  border-radius: 50%;
}

.bench-legend-color,
.bench-legend-item svg {
  flex-shrink: 0;
}

.bench-sections {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
}

.bench-sections-columns {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr));
  gap: 1rem;
  align-items: start;
}

.bench-section-column {
  min-width: 0;
}

.bench-section-title {
  font-size: 0.95rem;
  font-weight: 600;
  color: var(--vp-c-text-1);
  margin: 0 0 0.75rem 0;
  padding-bottom: 0.35rem;
  border-bottom: 1px solid var(--vp-c-divider);
}

.bench-column-cards {
  display: flex;
  flex-direction: column;
  gap: 1rem;
}

/* --- Card grid --- */

.bench-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 380px), 1fr));
  gap: 1rem;
}

.bench-card {
  min-width: 0;
  border: 1px solid var(--vp-c-divider);
  border-radius: 8px;
  padding: 0.75rem;
  background: var(--vp-c-bg-soft);
}

.bench-card-title {
  font-size: 0.85rem;
  font-weight: 600;
  color: var(--vp-c-text-1);
  margin-bottom: 0.5rem;
}

.bench-card-chart {
  position: relative;
  height: 220px;
}
</style>
