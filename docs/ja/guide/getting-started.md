# はじめる

プロジェクトに合わせて 2 つのワークフローから選べます。

- **CLI（SystemVerilog / Veryl）** — HDL テストベンチをソースから直接実行し、波形記録や cocotb 連携を行います（Node.js 不要）。
- **TypeScript & Vitest（Veryl）** — `.veryl` モジュールを型付きオブジェクトとして Vitest からテストします。

::: tip インストールせずに試す
[Celox Playground](https://celox-sim.github.io/celox/playground/) はブラウザ上で **Veryl** と **SystemVerilog** の両方を実行でき、VCD 波形ビューアと URL 共有機能を備えています（例：[SV: Counter (Waveform)](https://celox-sim.github.io/celox/playground/?example=sv_counter_vcd)）。
:::

## 方法 1: CLI クイックスタート（SystemVerilog & Veryl）

### `celox` をインストールする

Linux・macOS（x86-64 / AArch64）向けのビルド済みバイナリをインストールします。

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

その他のインストール方法：

- **Cargo（ビルド済みバイナリ）**: `cargo binstall celox`
- **ソースからビルド**: `cargo install celox --locked`
- **Windows / 手動ダウンロード**: [GitHub Releases](https://github.com/celox-sim/celox/releases/latest) のアーカイブ
- **GitHub Actions**: [`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox)

`celox` と同時に `veryl-celox` も入るため、Veryl 0.20.3 以降では `veryl celox run ...` も利用できます。

### 最初の SystemVerilog テストベンチを実行する

以下を `counter.sv` として保存します。

```systemverilog
module Counter;
  bit clk;
  int unsigned cycles;
  always #1 clk = !clk;
  always @(posedge clk) begin
    cycles++;
    if (cycles == 1_000_000) begin
      $display("Completed %0d cycles", cycles);
      $finish;
    end
  end
endmodule
```

ソースからそのまま実行できます。未インスタンス化のトップモジュールが 1 つだけの場合、`--top` は自動的に推論されます。

```sh
celox run counter.sv --unlimited --report
```

よく使うオプション：

```sh
celox run counter.sv --unlimited --four-state      # X / Z を保持する 4 値実行
celox run counter.sv --unlimited --fst waves.fst   # 圧縮された FST 波形を記録
celox run counter.sv --unlimited --cdsp 12345      # Surfer へライブ波形をストリーミング
celox run dut.sv tb.sv                             # 複数ファイル（Tb を自動推論）
celox run test/Top.veryl                           # Veryl の #[test] モジュールを実行
```

複数ファイルの `celox.toml`、`-f` ファイルリスト、DPI-C、チェックポイント、cocotb 向け VPI ビルドについては [celox CLI と cocotb](./cocotb.md) を参照してください。

---

## 方法 2: TypeScript & Vitest（Veryl）

### 前提条件

- [Node.js](https://nodejs.org/)（v18 以上）
- パッケージマネージャ（[npm](https://docs.npmjs.com/)、[pnpm](https://pnpm.io/)、[yarn](https://yarnpkg.com/) など）
- [Rust](https://www.rust-lang.org/tools/install) ツールチェーン -- プラットフォーム向けのプリビルドネイティブアドオンがない場合にのみ必要

### プロジェクトのセットアップ

新しいプロジェクトディレクトリを作成して初期化します：

```bash
mkdir my-celox-project && cd my-celox-project
npm init -y
npm pkg set type=module
```

Celox と Vitest をインストールします：

```bash
npm add -D @celox-sim/celox @celox-sim/vite-plugin vitest
```

`.gitignore` に生成物ディレクトリも追加しておくと運用しやすくなります。

```bash
printf ".celox/\n" >> .gitignore
```

以下の手順を完了すると、プロジェクト構成は次のようになります：

```
my-celox-project/
├── .celox/               # 生成される型定義キャッシュ（git 管理しない）
├── Veryl.toml            # Veryl プロジェクト設定
├── vitest.config.ts      # Vitest + Celox プラグイン
├── tsconfig.json
├── package.json
├── src/
│   └── Adder.veryl       # Veryl 設計ファイル
└── test/
    └── adder.test.ts     # TypeScript テストベンチ
```

#### Veryl.toml

プロジェクトルートに `Veryl.toml` を作成します：

```toml
[project]
name    = "my_project"
version = "0.1.0"

[build]
clock_type = "posedge"
reset_type = "async_low"
sources    = ["src"]
```

#### vitest.config.ts

```typescript
import { defineConfig } from "vitest/config";
import celox from "@celox-sim/vite-plugin";

export default defineConfig({
  plugins: [celox()],
});
```

#### tsconfig.json

```json
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ES2022",
    "moduleResolution": "bundler",
    "strict": true,
    "esModuleInterop": true,
    "skipLibCheck": true,
    "allowArbitraryExtensions": true,
    "rootDirs": ["src", ".celox/src"]
  },
  "include": ["test", "src", ".celox/src"]
}
```

### Veryl モジュールを書く

`src/Adder.veryl` を作成します：

```veryl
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
```

### テストを書く

`test/adder.test.ts` を作成します：

```typescript
import { describe, test, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Adder } from "../src/Adder.veryl";

describe("Adder", () => {
  test("adds two numbers", () => {
    const sim = Simulator.create(Adder);
    try {
      sim.dut.a = 100n;
      sim.dut.b = 200n;
      sim.tick();
      expect(sim.dut.sum).toBe(300n);
    } finally {
      sim.dispose();
    }
  });
});
```

Vite プラグインが `.veryl` ファイルを自動的に解析して TypeScript の型定義を `.celox/` に生成するため、`import { Adder } from "../src/Adder.veryl"` のインポートは完全に型付けされます。ポート値は `bigint` で扱うのが基本です。

### テストを実行する

`package.json` にテストスクリプトを追加します：

```json
{
  "scripts": {
    "test": "vitest run",
    "test:watch": "vitest"
  }
}
```

実行します：

```bash
npm test
```

## 次のステップ

- [celox CLI と cocotb](./cocotb.md) -- CLI 実行、`celox.toml`、DPI-C、チェックポイント、cocotb VPI ビルド。
- [SystemVerilog サポート](./systemverilog.md) -- IEEE 1800-2023 準拠状況、Rust API、Veryl/SV 混在階層。
- [テストの書き方](./writing-tests.md) -- イベントベースとタイムベースの TypeScript テストベンチ。
- [波形出力（VCD と FST）](./vcd.md) -- 波形ファイル出力と Surfer ライブ連携（`--cdsp`）。
- [Playground](https://celox-sim.github.io/celox/playground/) -- ブラウザ上で Veryl と SystemVerilog を試す。
