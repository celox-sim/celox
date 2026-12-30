# はじめに

Celox は [SystemVerilog](./systemverilog.md)（IEEE 1800-2023）と
[Veryl](https://veryl-lang.org/) の RTL をシミュレーションします。
HDL テストベンチ・UVM・cocotb は [CLI](./cocotb.md) から実行でき、Rust API
での組み込み実行や、Veryl モジュールを Vitest に直接読み込んで TypeScript から
検証するワークフローも利用できます。

::: tip ブラウザで試す
[Celox Playground](https://celox-sim.github.io/celox/playground/) では、ローカルに
ツールチェーンを入れずに **Veryl** と **SystemVerilog** の両方を WebAssembly で
実行でき、VCD 波形ビューアと共有 URL 機能を備えています。
:::

## できること

- `celox run`（または `veryl celox`）で SystemVerilog・Veryl テストベンチをソースから直接実行する（単一トップモジュールの自動推論対応）。
- `--four-state` で `X` と `Z` を扱う 4 値シミュレーション、既定の高速 2 値シミュレーションを使い分ける。
- Rust 製制約ソルバー（[Aplite](./aplite.md)）、DPI-C、covergroup JSON レポート（`--coverage-report`）を備え、UVM テストベンチを実行する。
- GTKWave や [Surfer](https://surfer-project.org/) 向けの VCD・FST 波形を出力し、`--cdsp` で Surfer へライブ波形をストリーミングする。
- `SIGUSR1` によるチェックポイント保存（`--restore-checkpoint`）や `celox state diff` での状態比較を行う。
- [cocotb](./cocotb.md) 向けのネイティブ VPI 実行ファイルをビルドする。
- Veryl モジュールを生成されたポート・階層型付きで TypeScript から import し、手動クロック（`Simulator`）またはスケジュールクロック（`Simulation`）でテストする。

## テストベンチをソースから実行する

```sh
celox run test/Top.sv --report
```

x86-64 と AArch64 では、対応するシングルスレッドのテストをインタプリタで
直接実行します。長いテストでネイティブコードに切り替わると、
レポートから切り替え時点を確認できます。
[サイクル数の比較](../benchmarks/clock-progress.md) では、最初のクロックまでの時間、
後半の実行速度、メモリ使用量を確認できます。

TypeScript API はシミュレータの作成時に設計をコンパイルします。
x86-64 と AArch64 では独自のネイティブバックエンド、それ以外の対応ターゲット
では Cranelift を使います。Playground は WebAssembly で実行します。

## TypeScript でのシミュレーション方法を選ぶ

イベントをテスト側で明示的に制御する場合は `Simulator` を使います。サイクル単位の
ユニットテストに向いています。

```typescript
const sim = Simulator.create(Counter);
sim.dut.enable = 1n;
sim.tick();
expect(sim.dut.count).toBe(1n);
sim.dispose();
```

クロックのスケジュールやシミュレーション時刻が必要な場合は `Simulation` を使います。
マルチクロックや時間ベースのテストに向いています。

## 次に読むページ

[はじめる](./getting-started.md)で CLI の導入または TypeScript プロジェクトのセットアップを行い、
[celox CLI と cocotb](./cocotb.md)・[SystemVerilog サポート](./systemverilog.md)・[テストの書き方](./writing-tests.md)を確認してください。
[API リファレンス](/api/)には TypeScript のクラスとオプションを掲載しています。

コンパイラとランタイムの設計は、ユーザーガイドとは分けて
[シミュレータアーキテクチャ](/internals/architecture)にまとめています。
