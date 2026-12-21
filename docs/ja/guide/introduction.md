# はじめに

Celox は [Veryl](https://veryl-lang.org/) と
[SystemVerilog](./systemverilog.md) の RTL をシミュレーションします。
既存の HDL テストベンチは [CLI](./cocotb.md) から実行できます。
Veryl のモジュールは Vitest に直接読み込んで、TypeScript から入力を操作し、
出力を検証することもできます。

::: tip ブラウザで試す
[Celox Playground](https://celox-sim.github.io/celox/playground/) では、ローカルに
ツールチェーンを入れずに Veryl 設計を実行できます。
:::

## できること

- Veryl モジュールを、生成されたポート型付きで TypeScript から import する。
- 組み合わせ回路と順序回路を、手動クロックまたはスケジュールクロックでテストする。
- 必要に応じて子インスタンスのポートへアクセスする。
- 4 値モードを有効にして `X` と `Z` を扱う。
- GTKWave や Surfer で確認できる VCD・FST 波形を出力する。
- 値パラメータを上書きし、テスト専用の Veryl ソースを読み込む。

## テストベンチをソースから実行する

```sh
celox run test/Top.sv --top Top --report
```

x86-64 と AArch64 では、対応するシングルスレッドのテストをインタプリタで
直接実行します。長いテストでネイティブコードに切り替わると、
レポートから切り替え時点を確認できます。
[サイクル数の比較](../benchmarks/clock-progress.md) では、最初のクロックまでの時間、
後半の実行速度、メモリ使用量を確認できます。

TypeScript API はシミュレータの作成時に設計をコンパイルします。
x86-64 と AArch64 では独自のネイティブバックエンド、それ以外の対応ターゲット
では Cranelift を使います。Playground は WebAssembly で実行します。

## シミュレーション方法を選ぶ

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

[はじめる](./getting-started.md)でプロジェクトをセットアップし、
[テストの書き方](./writing-tests.md)でテストベンチ API を確認してください。
[API リファレンス](/api/)には TypeScript のクラスとオプションを掲載しています。

コンパイラとランタイムの設計は、ユーザーガイドとは分けて
[シミュレータアーキテクチャ](/internals/architecture)にまとめています。
