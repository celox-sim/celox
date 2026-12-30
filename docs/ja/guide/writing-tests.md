# テストの書き方

Celox は 2 つのシミュレーションモードを提供します: 手動クロック制御の**イベントベース**（`Simulator`）と、自動クロック生成の**タイムベース**（`Simulation`）です。

## イベントベースシミュレーション

`Simulator` はクロックティックを直接制御します。クロックエッジをステップごとに明示的に駆動したい場合に使います。

```typescript
import { describe, test, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Reg } from "../src/Reg.veryl";

describe("Reg", () => {
  test("クロックエッジで入力をキャプチャする", () => {
    const sim = Simulator.create(Reg);

    // 値をセットしてクロックを入れる
    sim.dut.d = 0xABn;
    sim.tick();
    expect(sim.dut.q).toBe(0xABn);

    // 入力を変えても次の tick までは出力が変わらない
    sim.dut.d = 0xCDn;
    expect(sim.dut.q).toBe(0xABn);
    sim.tick();
    expect(sim.dut.q).toBe(0xCDn);

    sim.dispose();
  });
});
```

`src/Reg.veryl`:

```veryl
module Reg (
    clk: input  clock,
    rst: input  reset,
    d:   input  logic<8>,
    q:   output logic<8>,
) {
    always_ff (clk, rst) {
        if_reset {
            q = 0;
        } else {
            q = d;
        }
    }
}
```

- `Simulator.create(Module)` は Veryl モジュール定義からシミュレータインスタンスを作成します。
- シグナル値は `sim.dut.<ポート名>` で読み書きします。
- `sim.tick()` でシミュレーションを 1 クロック周期進めます。クロックのアクティブエッジ、続いて非アクティブエッジで、どちらかに反応するドメインはすべて実行されます。tick と等価な SystemVerilog は[実行の意味論](./execution-semantics.md)を参照してください。
- `sim.dispose()` でネイティブリソースを解放します。

::: tip 組み合わせ回路の場合
`always_comb` だけのモジュールでは `tick()` は不要です。出力を読むと現在の入力で組み合わせロジックが自動的に評価されます。
:::

## タイムベースシミュレーション

時刻やクロック周期は global precision の tick 数です。Veryl は 1 tick = 1ps、
SystemVerilog は設計の global time precision（既定は 1ps）を使用します。
VCD のヘッダーと NULL ハンドルで問い合わせた VPI の時刻プロパティは、
この全体の精度を示します。モジュールや信号のハンドルを指定した VPI の問い合わせは、
そのモジュール自身の時間単位と精度を返します。
Veryl の既存 VCD 出力は数値のタイムスタンプを保ったまま、宣言を 1ns から
1ps に変更します。ネイティブイメージの形式も更新するため、既存イメージは
再コンパイルしてください。

`Simulation` はクロック生成を自動的に管理します。クロック付きフリップフロップを持つ順序回路に適しています。

```typescript
import { describe, test, expect } from "vitest";
import { Simulation } from "@celox-sim/celox";
import { Counter } from "../src/Counter.veryl";

describe("Counter", () => {
  test("counts up when enabled", () => {
    const sim = Simulation.create(Counter);

    sim.addClock("clk", { period: 10 });

    // リセットをアサート
    sim.dut.rst = 1n;
    sim.runUntil(20);

    // リセットを解除してカウントを有効化
    sim.dut.rst = 0n;
    sim.dut.en = 1n;
    sim.runUntil(100);

    expect(sim.dut.count).toBeGreaterThan(0n);
    expect(sim.time()).toBe(100);

    sim.dispose();
  });
});
```

- `sim.addClock("clk", { period: 10 })` は周期 10（5 時間単位ごとにトグル）のクロックを追加します。
- `sim.runUntil(t)` はシミュレーション時刻を `t` まで進めます。
- `sim.time()` は現在のシミュレーション時刻を返します。

## テストベンチヘルパー

`Simulation` クラスは、よくあるテストベンチパターン向けの便利メソッドを提供します。

### リセットヘルパー

アクティブレベルは Veryl のポート型（`reset`、`reset_async_high`、`reset_async_low` など）から自動的に判定されるため、極性を手動で指定する必要はありません。

```typescript
const sim = Simulation.create(Counter);
sim.addClock("clk", { period: 10 });

// rst を 2 サイクル（デフォルト）アサートしてから解除
sim.reset("rst");

// カスタム: 3 クロックサイクル間リセットを保持
sim.reset("rst_n", { activeCycles: 3 });
```

### 条件待ち

```typescript
// 条件が満たされるまで待つ (step() でポーリング)
const t = sim.waitUntil(() => sim.dut.done === 1n);

// 指定クロックサイクル数だけ待つ
const t = sim.waitForCycles("clk", 10);
```

どちらのメソッドもオプションの `{ maxSteps }` パラメータを受け取ります。デフォルトのステップ上限は 100,000 ですが、[`celox.toml` の `[simulation] max_steps`](./celox-toml.md#simulation) でプロジェクト全体に設定できます。ステップ上限を超えると `SimulationTimeoutError` がスローされます：

```typescript
import { SimulationTimeoutError } from "@celox-sim/celox";

try {
  sim.waitUntil(() => sim.dut.done === 1n, { maxSteps: 1000 });
} catch (e) {
  if (e instanceof SimulationTimeoutError) {
    console.log(`時刻 ${e.time} で ${e.steps} ステップ後にタイムアウト`);
  }
}
```

### runUntil のタイムアウトガード

`runUntil()` に `{ maxSteps }` を渡すとステップ数に上限を設けられます。どちらの形も Rust のスケジューラで実行されます：

```typescript
// 上限なし
sim.runUntil(10000);

// ガード付き: 上限を超えると SimulationTimeoutError をスロー
sim.runUntil(10000, { maxSteps: 500 });
```

### 実行時イベントと報告

`drainRuntimeEvents()` は、前回の呼び出し以降に設計が出したものを出した順に返します。
`$display` と `$write` の出力、重大度タスクと失敗したアサーションの `report` イベント、
`$finish`、`$stop` です。報告は `severity`（`"info"`、`"warning"`、`"error"`、`"fatal"`）、
`message` のバイト列、報告した `scope`、`file`、`line` を持ちます。

`setFailOn(severity)` を設定すると、その重大度以上の報告が最初に出たタイムステップの後で、
`runUntil()`、`step()`、各種の待ちが例外を投げます。設定中は、各報告が出た時刻を `time` に
保持します。イベントバッファがあふれて失われたイベント(`missed` イベント)は、失敗を
含んでいた可能性があるため失敗として扱います。次の呼び出しはシミュレーションを続けます。

```typescript
sim.setFailOn("error");
try {
  sim.runUntil(10000);
} catch (error) {
  // 最初の $error の時刻で "failOn: Error: ..."
}
for (const event of sim.drainRuntimeEvents()) {
  if (event.kind === "report") {
    console.log(event.severity, event.time, new TextDecoder().decode(event.message));
  }
}
```

### カバレッジ {#coverage}

`Simulation` と `Simulator` のどちらも、`coverage()` で covergroup のカバレッジ
（IEEE 1800-2023 19 節）を取得でき、`coverageDatabase()`、`saveCoverageDb(path)`、
`loadCoverageDb(path)`、`loadCoverageDatabase(db)` で永続カバレッジデータベース
（19.9 節）を扱えます（`Simulation` には `setCoverageDbName(path)` もあります）。
`coverage()` は最後に完了したステップ時点のレポートを返し、インスタンスを持つ
covergroup 型ごとにカバーポイントとクロス、そのビンとヒット数を、型全体と
インスタンスごとに含みます。レポートは `CoverageReport` のオブジェクトで、Rust の
`Simulation::coverage()` / `Simulator::coverage()` の JSON をパースしたものです。
呼び出すたびに作り直し、読んでも何も変わらず、時刻も進みません。covergroup のない
設計（Veryl の設計はすべて該当）は `{ coverage: 100, covergroups: [] }` を返します。
ヒット数とサンプル数は JavaScript の数値で、`Number.MAX_SAFE_INTEGER` まで正確です。

covergroup は SystemVerilog の機能です。モジュール定義に `.sv` のソースを指定します。
`illegal_bins` のビンへのヒットは `Simulation.drainRuntimeEvents()` が返す `"error"`
の報告になり、そのヒットはレポートにも含まれます。

```typescript
import {
  Simulation,
  coverageDatabaseToReport,
  diffCoverageDatabases,
  mergeCoverageDatabases,
} from "@celox-sim/celox";

const Top: ModuleDefinition<Record<string, never>> = {
  __celox_module: true,
  name: "Top",
  sources: [{ path: "Top.sv", content: source }], // covergroup を宣言してサンプルする
  ports: {},
  events: [],
};
const sim = Simulation.create(Top);
sim.runUntil(1000);
const report = sim.coverage();
console.log(`$get_coverage() = ${report.coverage}%`);
for (const group of report.covergroups) {
  for (const item of group.items) {
    for (const bin of item.bins) {
      console.log(`${group.name}.${item.name} ${bin.name}: ${bin.hits}`);
    }
  }
}

// 移植可能なカバレッジデータベースのエクスポート・保存・マージ・差分比較（19.9）:
const db = sim.coverageDatabase();
sim.saveCoverageDb("./run1.ccdb");
const merged = mergeCoverageDatabases([db, otherDb]);
const mergedReport = coverageDatabaseToReport(merged);
const diff = diffCoverageDatabases(db, merged);
```

`Simulator` はプロセスを実行しないため、宣言の初期化子（`cg c = new;`）や `initial`
ブロックで covergroup を構築する設計には引き続き `Simulation` が必要です。`Simulator`
ではクロック同期の手続き内で構築してください（`always @(posedge clk) if (c == null) c = new;`）。
なお、`Simulator` のハンドルは `illegal_bins` の実行時イベントを取り出しません。
ブラウザ（WASI）ビルドでは covergroup を使えません。

## シミュレータオプション

`Simulator` と `Simulation` の両方で以下のオプションが使えます：

```typescript
const sim = Simulator.fromSource(source, "Top", {
  fourState: true,      // 4 値 (X) シミュレーションを有効化
  vcd: "./dump.vcd",    // VCD 波形出力を書き出す（fst: "./dump.fst" も可）
  optLevel: "O1",       // "O0" | "O1" | "O2"
  passOverrides: ["-sir:reschedule"], // optLevel に対する個別上書き
  clockType: "posedge", // クロック極性 (デフォルト: "posedge")
  resetType: "async_low", // リセットタイプ (デフォルト: "async_low")
  deadStorePolicy: "preserveAllPorts", // デッドストア除去ポリシー
  parameters: [         // トップレベルパラメータのオーバーライド
    { name: "WIDTH", value: 16 },
  ],
  craneliftOptLevel: "speed", // "none" | "speed" | "speedAndSize"
  regallocAlgorithm: "backtracking", // "backtracking" | "singlePass"
  enableAliasAnalysis: true, // egraph パスでのエイリアス解析
  enableVerifier: true,      // Cranelift IR 検証器
});
```

SIR 最適化の設定には `optLevel` と `passOverrides` を組み合わせて使います：

- `optLevel: "O0"` -- SIR 最適化をほぼ無効化し、コンパイル時間を優先します。
- `optLevel: "O1"` -- 標準設定です。
- `optLevel: "O2"` -- `O1` に加えてデッドストア除去を有効にします。

### コンパイル速度の調整

コンパイル時間を優先する場合、まずは次の順で調整するのが現実的です：

- **`optLevel: "O0"`** -- Celox 側の SIR 最適化を大きく減らします。
- **`regallocAlgorithm: "singlePass"`** -- バックトラッキングレジスタアロケータからシングルパスアロケータに切り替え。コンパイルが大幅に速くなるが、レジスタスピルが増えるため実行は遅くなる。
- **`craneliftOptLevel: "none"`** -- egraph 最適化パスを完全にスキップ。
- **`enableVerifier: false`** -- IR 検証をスキップ。
- **`enableAliasAnalysis: false`** -- egraph パスでのエイリアス解析を無効化（`craneliftOptLevel` が `"none"` 以外の場合のみ有効）。

## 型安全なインポート

Vite プラグインが `.veryl` ファイルの TypeScript 型定義を自動生成します。以下のように書くと:

```typescript
import { Counter } from "../src/Counter.veryl";
```

すべてのポートが完全に型付けされ、ポート名の自動補完やコンパイル時チェックが利用できます。すべてのシグナルポート値は `bigint` を使用します。

## テストの実行

```bash
pnpm test
```

## ファクトリメソッドの使い分け

3 つのファクトリメソッドはすべて同等のシミュレータを生成します。違いはソースの取得元だけです。

**`Simulator.create(Module)` / `Simulation.create(Module)`** は Vite プラグインを使う場合の標準的な選択肢です。インポートした `Module` にプロジェクトパスが埋め込まれているため、`create` は内部で `fromProject` に委譲し、全ソースファイルと `Veryl.toml` の設定を自動的に読み込みます。ポートの型も生成済みです。

```typescript
import { Adder } from "../src/Adder.veryl"; // Vite プラグインが生成
const sim = Simulator.create(Adder);
```

**`fromProject(path, name)`** は `create` と同じ動作ですが、パスを明示的に指定します。Vite ビルド外の Node.js スクリプトなど、静的インポートなしにプロジェクトディレクトリを指定したい場合に使います。

```typescript
const sim = Simulator.fromProject("./my-project", "Adder");
```

**`fromSource(source, name)`** は `Veryl.toml` なしで Veryl ソース文字列を直接コンパイルします。クロックとリセットの設定はオプションで個別に指定する必要があります。完全に自己完結したテストや、設計をテストファイル内にインラインで書く場合に便利です。

```typescript
const SOURCE = `
module Adder ( ... ) { ... }
`;
const sim = Simulator.fromSource(SOURCE, "Adder", {
  clockType: "posedge",
  resetType: "async_low",
});
```

## 関連資料

- [4 値シミュレーション](./four-state.md) -- テストベンチでの X 値の使い方。
- [パラメータオーバーライド](./parameter-overrides.md) -- シミュレーション時にモジュールパラメータを上書きする方法。
- [デッドストア除去](./dead-store-elimination.md) -- DSE によるシミュレーションの高速化。
- [アーキテクチャ](/internals/architecture) -- シミュレーションパイプラインの詳細。
- [API リファレンス](/api/) -- TypeScript API の完全なドキュメント。

### HDL出力のバイト列

Rustの`RuntimeEvent::{Display, Write}`と`RuntimeEvent::Report`の`message`、詳細テスト結果の
assertionメッセージは`Vec<u8>`を返します。JavaScriptの`runTest`、
`runTestFromProject`、`runTestWithFrontendArtifact`では`Uint8Array`です。
`%s`と`%c`には非UTF-8やNULが含まれるため、暗黙のデコードは行いません。
`$display`と`$write`の転送もバイト列をそのまま書き込みます。

UTF-8のテキストを出す設計では、明示的にデコードしてください。

```ts
const text = new TextDecoder("utf-8", { fatal: true }).decode(
  result.assertions[0]?.message,
);
```

Rustでは`String::from_utf8(message)`で検証するか、バイト列のまま比較します。
シミュレータのエラーや失敗概要は診断用の文字列です。非UTF-8の出力は
エスケープして表示し、元のバイト列はイベントまたはassertion結果に保持します。
従来の文字列メッセージAPIからの変更に伴い、比較やデコードの利用箇所も更新してください。
