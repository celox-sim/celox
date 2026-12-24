---
layout: home

hero:
  name: Celox
  text: Veryl と SystemVerilog の RTL シミュレータ
  tagline: E906 の実測で、ソースから最初のクロックまで 0.54 秒。実行中にネイティブコードへ移行します。
  actions:
    - theme: brand
      text: はじめる
      link: /ja/guide/getting-started
    - theme: alt
      text: 経過時間とサイクル数を比較
      link: /ja/benchmarks/clock-progress
    - theme: alt
      text: ブラウザで試す
      link: https://celox-sim.github.io/celox/playground/

features:
  - title: コマンドラインから RTL を実行
    details: Veryl と SystemVerilog のテストベンチを二値・四値で実行し、波形を確認できます。
    link: /ja/guide/cocotb
    linkText: CLI の使い方
  - title: TypeScript で検証
    details: Veryl モジュールを Vitest に読み込むと、生成された型でポート名、信号の値、階層をチェックできます。
    link: /ja/guide/introduction
    linkText: テストの書き方
  - title: 実行中にネイティブコードへ移行
    details: x86-64 と AArch64 では、レジスタの値や待機中のプロセスを引き継いで同じシミュレーション時刻から実行を続けます。
    link: /internals/architecture
    linkText: 内部の仕組み（英語）
---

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

[後半の速度、メモリ使用量、四値での xezim との比較を見る](./benchmarks/clock-progress.md) · [並列実行ベンチマークを見る](./benchmarks/parallel.md)
