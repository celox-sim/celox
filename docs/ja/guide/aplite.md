---
description: Celox の制約付きランダム生成を支える Rust ソルバー Aplite の使い方と、一様抽選の仕組みを紹介します。
---

<script setup>
import ApliteProjection from '../../.vitepress/components/ApliteProjection.vue'
</script>

# Aplite

Aplite は Celox が SystemVerilog のクラスで制約付き `randomize()` を
実行するときに使う Rust 製のソルバーです。シミュレータのプロセス内で動作します。
[単独のクレート](https://github.com/celox-sim/celox/tree/master/crates/aplite)
としても利用でき、制約を満たす値の探索、解の数え上げ、繰り返し抽選ができます。

**解が一つ欲しいとき**は `solve_seeded` で制約を満たす値を探せます。
**すべての組を等確率で選びたいとき**は `UniformSampler` を使います。
最初に決めるのは、どの変数の組を 1 通りと数えるかです。

## 何を等確率で選ぶか

1 ビットの `gate` と 3 ビットの `data` を持つパケットを考えます。
制約は、`gate` が 1 のときに `data` を 0 にすることです。

```system-verilog
class Packet;
  rand bit gate;
  rand bit [2:0] data;
  constraint valid { gate -> (data == 0); }
endclass
```

制約を満たす組は 9 通りです。`gate = 0` が 8 通り、`gate = 1` が 1 通りです。
`gate` と `data` の組を一様に選ぶと、`gate = 1` の確率は **1/9** です。
抽選対象を **gate のみ** に切り替えると、この確率は **1/2** になります。

<ApliteProjection />

抽選対象の変数だけを取り出す操作を**射影**と呼びます。対象外の変数も
制約を満たす必要がありますが、その変数に何通りの値を割り当てられても、
抽選対象が同じ組なら 1 通りと数えます。SystemVerilog の `solve before`、
`dist`、`randc` を使うと分布が変わることがあります。
[乱数の扱い](./systemverilog-reference#random-numbers)も参照してください。

## Rust でパケットを生成する

Celox のチェックアウトと同じ親ディレクトリにある Rust プロジェクトで実行します。

```sh
cargo add aplite --path ../celox/crates/aplite
cargo add rand@0.10
```

次のコードを `src/main.rs` に保存して `cargo run` を実行してください。
解数が 9 通りと 2 通りになることを確認し、`gate` を 10 回抽選します。
パケット全体を一様に選ぶには、ループ内の `flags` を `pairs` に変えます。

```rust
use aplite::{Env, Limits, Sort, UniformSampler, Verdict, bv, eq, node, var};

fn main() {
    let gate = var("gate".into(), Sort::Bool);
    let data = var("data".into(), Sort::Bv(3));
    let valid = node(Sort::Bool, "=>", vec![gate.clone(), eq(data.clone(), bv(3, 0))]);
    let both = Env::from([("gate".into(), gate.clone()), ("data".into(), data)]);
    let gate_only = Env::from([("gate".into(), gate)]);

    let pairs = UniformSampler::new(&valid, &both, Limits::default()).unwrap();
    let flags = UniformSampler::new(&valid, &gate_only, Limits::default()).unwrap();
    assert_eq!(pairs.count(), &9u8.into());
    assert_eq!(flags.count(), &2u8.into());

    for _ in 0..10 {
        let draw = flags.sample_with(rand::random);
        assert_eq!(draw.verdict, Verdict::Sat);
        assert!(draw.original_formula_validated);
        println!("{:?}", draw.context_values);
    }
}
```

`context_values` には抽選対象の値、`assignments` には制約を満たす全変数の値が入ります。
同じ制約と抽選対象を使う間は、ループの外でサンプラーを一度だけ作れば、
解数の計算結果を再利用できます。

## API の選び方

| 目的 | Rust API | 結果 |
| --- | --- | --- |
| 制約を満たす値を探す | `solve_seeded` | 検証済みの解、`Unsat`、または `Unknown`。探索順による偏りがあります。 |
| 抽選対象の組を数える | `UniformSampler::new` の後に `count()` | 正確な整数の解数。0 は解なしを意味します。 |
| テスト入力を生成する | `sample_with` | 復元抽選。対象外の変数にも制約を満たす値を割り当てます。 |
| 特定の解を確認する | `model_at` | 0 から始まる順位に対応する組。順位と組の対応はバージョンによって変わります。 |

Aplite は各組に一つずつ整数の順位を付け、範囲外の乱数を引いたら引き直します。
独立な一様乱数を `u64` で与えると、抽選成功時に各組が選ばれる確率は等しくなります。
復元した値は毎回、元の制約式で検証します。

### 解が得られないとき

- `count() == 0` または `Unsat` は、制約を満たす組がないことを示します。
- `UniformSampler::new` が失敗したら、返された理由を確認してください。
  抽選対象に指定できるのは異なるブール変数と 64 ビットまでのビットベクトル変数です。
  解数の計算に必要な時間やメモリが `Limits` の上限を超えることもあります。
- `Unknown` では解の有無を判定できません。抽選時に範囲外の順位を 128 回続けて
  引くことも原因の一つです。Celox のクラスの制約付き乱数生成でソルバーの上限に
  達すると実行時エラーになります。

## ベンチマーク {#benchmarks}

一つの解を探すコストと、全解を数えて一様に抽選するコストは異なります。
[2020〜2026 年の Model Counting Competition](https://mccompetition.org/past_iterations)
から選んだ 185 問では、既定の上限で全問の解を一つずつ見つけ、128 問で厳密計数と
一様抽選まで完了しました。比較的小規模な問題を中心に選んだ結果です。

| 問題の種類 | 何を確かめるか | 完了数 |
| --- | --- | ---: |
| 同梱の制約 | OpenTitan、RISC-V DV 由来の制約や[研究用 CNF](https://zenodo.org/records/4514919) | 64/64 |
| SV のトランザクションと命令列 | SPI、I²C、JTAG、AXI バースト、DMA 転送、RISC-V 命令列 | 34/34 |
| SV の難問 | 経路の割り当て、行と列の割当数、マスク付きビット反転、重み付き合計 | 33/33 |
| 合計値の制約 | 4〜16 個の値の合計、符号付き範囲、桁あふれ | 24/24 |
| Veryl の組み合わせループを模した条件 | 同じ経路上の分岐条件が同時に成立するか | 13/13 |
| [SATLIB](https://www.cs.ubc.ca/~hoos/SATLIB/benchm.html) | ランダムな 3-SAT と解なしの判定 | 150/150 |
| MC 2020〜2026 通常計数 | 全変数の組を数える | 65/97 |
| MC 2022〜2026 射影計数 | 指定した変数の組だけを数える | 63/88 |

DMA の問題は [OpenTitan のバッファ配置制約](https://github.com/lowRISC/opentitan/blob/b40178a90b2d36a46e62ee21d3e4729b7ee06b67/hw/ip/dma/dv/env/dma_seq_item.sv#L142-L331) をモデル化しています。
`sv_dma_soc` では、送信元と送信先にそれぞれ 4 GiB の領域を割り当て、領域の先頭からの
相対位置でバッファが重ならないようにします。Aplite は各領域の基準値と 32 ビットの差分を
一緒に抽選し、64 ビットの絶対アドレスを復元できます。
`sv_dma_soc_sizes` では、配置の選択肢が何通りあっても、転送長とチャンク長の組
130,560 通りを同じ確率で抽選します。どちらもハード制約を対象とし、元のシーケンスの
`solve before` による抽選順序は含めていません。

SV の難問には、同じ制約で抽選対象だけを変えた問題があります。
たとえば、32 ビットのデータのビット順を逆にしてマスクを掛けると、
データとマスクと出力の組は 2 の 64 乗通り、出力だけなら 2 の 32 乗通りです。
出力だけを一様に抽選するときは、同じ出力を作る入力が何通りあっても一度だけ数えます。

参照解数との一致を確認し、解がある場合は 32 回の抽選結果を元の式で検証します。
まず標準設定で試し、`limit` になった問題だけ `--large-count` で再実行してください。
拡大設定では MC 2025 の 27 問中 26 問と、
[MC 2026 の公開問題](https://mccompetition.org/2026/mc_description)から選んだ 26 問すべてが完了しました。
MC 2024 では **61 問中 55 問** が完了しました。`--mc2024` と
`--mc2024-extra` は計 40 問すべてが完了し、`--mc2024-wide` の 21 問では
標準設定で 11 問、拡大設定で 15 問が完了しました。拡大設定の制限時間は
1 問あたり 120 秒で、`--mc2024-wide` のピークメモリ使用量は 4.2 GiB でした。
[大会問題の選定基準と実行手順](https://github.com/celox-sim/celox/blob/master/crates/aplite/benches/survey/competitions.md)
を参照してください。これらはソルバー単体の測定で、シミュレータの実行時間は含みません。

### 繰り返し抽選のコスト

合計値の制約 24 問では、準備に **98 µs**、準備後の抽選に **1 回あたり 15 µs** かかりました。
Ryzen 7 9800X3D 上の WSL Linux で各問題を 1 回ずつ測定し、準備時間と
32 回の抽選時間の中央値について、それぞれ 24 問の中央値を取りました。

### SATLIB での比較

各系列の先頭 10 問を使いました。

| SATLIB 系列 | 測定対象 | Aplite | [SPUR](https://github.com/ZaydH/spur) |
| --- | --- | ---: | ---: |
| UF20-91 | 準備と 32 回の抽選 | 0.25 ms | 1.63 ms |
| UF50-218 | 準備と 32 回の抽選 | 0.93 ms | 1.95 ms |
| UUF50-218 | 解なしの判定 | 0.66 ms | 1.63 ms |

Ryzen 7 9800X3D 上の WSL Linux で、同じマシンを使って別々に計測した結果です。
各問題で初回を除く 7 回の中央値を取り、さらに 10 問の中央値を示しています。
Aplite はリリースビルドで構築済みの式を使い、全変数の値を復元して検証しました。
[SPUR](https://github.com/ZaydH/spur/tree/58bebca5f4a2c074843d2988fa4707f836c13669)
は内部計測時間を使い、値が自由なビットを未指定のまま出力できます。
どちらもシミュレータの処理時間を含みません。全 30 件の解数が SPUR および
[Ganak](https://github.com/meelgroup/ganak) と一致しました。

### 手元で測定する

Celox のワークスペース直下で実行します。最初の 5 コマンドはオフラインで実行できます。
最後のコマンドには SATLIB の `uf20-91.tar.gz`、`uf50-218.tar.gz`、`uuf50-218.tar.gz`
を元のディレクトリ構成のまま `work/satlib` に展開してください。

```sh
cargo bench --locked -p aplite --bench constrained_random -- --survey --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --sv-transactions --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --sv-adversarial --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --ranges --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --guards --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --satlib="$PWD/work/satlib" --uniform --samples=32
```

最初の結果が必要になるまでの時間は CSV の `first_ns`、準備だけの時間は
`preparation_ns`、準備後の抽選時間の中央値は `p50_ns` で確認できます。
`limit` は上限による未完了を表します。`--uniform` を外すと、解を一つ探す時間を測れます。
