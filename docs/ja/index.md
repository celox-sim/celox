---
layout: home

hero:
  name: Celox
  text: SystemVerilog と Veryl の高速 RTL シミュレータ
  tagline: XuanTie E906 で最初のクロックまで 0.54 秒。実行中にネイティブコードへ移行し、2値・4値・UVM・cocotb・Surfer ライブ波形に対応します。
  actions:
    - theme: brand
      text: はじめる
      link: /ja/guide/getting-started
    - theme: alt
      text: ブラウザで試す
      link: https://celox-sim.github.io/celox/playground/
    - theme: alt
      text: ベンチマーク
      link: /ja/benchmarks/clock-progress
    - theme: alt
      text: 検証結果
      link: /ja/verification/

features:
  - title: SystemVerilog・Veryl をソースから即座に実行
    details: 2値・4値モードでテストベンチをそのまま実行。単一トップモジュールの自動推論と、実行中ネイティブ JIT 移行を備えます。
    link: /ja/guide/cocotb
    linkText: CLI の使い方
  - title: UVM・cocotb・ライブデバッグ対応
    details: 上流 UVM（TVIP-AXI・uvm-examples）や cocotb 2.0/2.1 で継続検証。Surfer ライブ波形（--cdsp）、FST/VCD、covergroup JSON、SIGUSR1 チェックポイントに対応します。
    link: /ja/guide/vcd
    linkText: 波形出力とデバッグ
  - title: TypeScript / Vitest での型安全な検証
    details: Veryl モジュールを Vitest に直接読み込み、生成された型でポート・階層を検査。共有可能なブラウザ Playground は SystemVerilog と Veryl の両方に対応します。
    link: /ja/guide/writing-tests
    linkText: テストの書き方
  - title: 自前 x86-64・AArch64・並列 JIT
    details: 直接インタプリタで待機なしに開始し、レジスタ値や待機プロセスを引き継いでネイティブ実行へ移行。--threads N による並列シミュレーションも利用できます。
    link: /internals/architecture
    linkText: 内部の仕組み（英語）
---

## 1 コマンドでインストール

Linux・macOS（x86-64 / AArch64）向けのビルド済みバイナリ（`celox` と `veryl-celox`）をインストールできます。

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

ほかにも `cargo binstall celox`、`cargo install celox --locked`、[GitHub Releases](https://github.com/celox-sim/celox/releases/latest) のアーカイブ（Windows 含む）、GitHub Actions 向けの [`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox) を利用できます。

## RISC-V コアを起動してから 3,077 万サイクルまで

XuanTie E906 で CoreMark を 100 回反復しました。Celox 0.17.0 は最初のクロックまで
**0.54 秒**、完走まで **155.74 秒**。Verilator 5.054 ではそれぞれ
15.06 秒と 179.33 秒でした。両ツールとも SystemVerilog ソースから開始し、
Verilator は毎回新たにビルドしました。

<picture>
  <source media="(max-width: 700px)" srcset="../benchmarks/images/coremark-v0.17.0/long/e906-stacked.svg" />
  <img src="../benchmarks/images/coremark-v0.17.0/long/e906.svg" alt="XuanTie E906 の二値シミュレーション。起動からと初回クロックからの累積サイクル数" />
</picture>

Ryzen 7 9800X3D 上で、二値モードの各 4 試行の中央値を示します。
最初のグラフは起動から、次のグラフは最初のクロックをそろえた比較です。
完走時間は進捗を記録しない別の試行で測りました。

[後半の速度、メモリ使用量、四値での xezim との比較を見る](./benchmarks/clock-progress.md) · [並列実行ベンチマークを見る](./benchmarks/parallel.md) · [検証ダッシュボードを見る](./verification/index.md)
