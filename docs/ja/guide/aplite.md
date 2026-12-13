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
下の抽選対象を **gate のみ** に切り替えて、確率の変化を確認してみてください。

<ApliteProjection />

抽選対象の変数だけを取り出す操作を**射影**と呼びます。対象外の変数も
制約を満たす必要がありますが、その変数に何通りの値を割り当てられても、
抽選対象が同じ組なら 1 通りと数えます。SystemVerilog の `solve before`、
`dist`、`randc` を使うと分布が変わることがあります。
[乱数の扱い](./systemverilog-reference#random-numbers)も参照してください。

## Rust で試す

Celox のチェックアウトと同じ親ディレクトリにある Rust プロジェクトで
`cargo add aplite --path ../celox/crates/aplite` を実行します。
次の例では、上のパケットと同じ制約で両方の解数を確認し、`gate` だけを抽選します。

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

    // この例では入力を固定します。実際の抽選では独立な一様乱数を u64 で渡します。
    let draw = flags.sample_with(|| 0);
    assert_eq!(draw.verdict, Verdict::Sat);
    assert!(draw.original_formula_validated);
    println!("{:?}", draw.context_values);
}
```

制約式と抽選対象が同じ間はサンプラーを再利用できます。Aplite は異なる組に
一つずつ整数の順位を付け、範囲外の乱数を引いたら引き直します。
復元した値は毎回、元の式で検証します。独立な一様乱数を与えると、
抽選に成功したときの各組の確率は等しくなります。シードを固定すると
疑似乱数列を再現できます。

## API の選び方

| 目的 | Rust API | 結果 |
| --- | --- | --- |
| 制約を満たす値を探す | `solve_seeded` | 検証済みの解、`Unsat`、または `Unknown`。探索順による偏りがあります。 |
| 抽選対象の組を数える | `UniformSampler::new` の後に `count()` | 正確な整数の解数。0 は解なしを意味します。 |
| テスト入力を生成する | `sample_with` | 復元抽選。対象外の変数にも制約を満たす値を割り当てます。 |
| 特定の解を確認する | `model_at` | 0 から始まる順位に対応する組。順位と組の対応はバージョンによって変わります。 |

Aplite は上下限付きの合計、固定幅の乗算、値の重複を禁じる制約に専用の解法を使います。
ブール変数の論理節を独立した部分問題に分けたとき、各部分問題の変数が
1,024 個以下なら **#DPLL** を使えます。確定した値を伝播させ、残った制約を独立な部分に分けて
解数をキャッシュします。汎用の解法には二分決定図を使います。

解の数え上げに必要な時間やメモリは、問題によっては指数関数的に増えます。
スカラーの抽選ではブール値と 64 ビットまでのビットベクトルを扱えます。
資源の上限に達すると準備がエラーになることがあります。抽選時に範囲外の順位が
128 回続くと `Unknown` を返します。どちらも解なしとは判定できません。
Celox のクラスの制約付き乱数生成でソルバーの上限に達すると実行時エラーになります。

## ベンチマーク {#benchmarks}

同梱の 64 件には OpenTitan と RISC-V DV 由来の制約や
[研究用 CNF](https://zenodo.org/records/4514919) が含まれます。
別途、[SATLIB](https://www.cs.ubc.ca/~hoos/SATLIB/benchm.html) の
ランダム 3-SAT を 3 系列から番号順に各 10 件使いました。
既定の上限で同梱の 64 件と SATLIB の 30 件がすべて完了しました。
#DPLL 導入前は 50 変数の 20 件すべてが決定図のノード上限に達していました。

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

Celox のワークスペース直下で実行します。2 番目のコマンドを使うには
SATLIB の `uf20-91.tar.gz`、`uf50-218.tar.gz`、`uuf50-218.tar.gz` を
元のディレクトリ構成のまま `work/satlib` に展開してください。

```sh
cargo bench --locked -p aplite --bench constrained_random -- --survey --uniform --samples=32
cargo bench --locked -p aplite --bench constrained_random -- --satlib="$PWD/work/satlib" --uniform --samples=32
```

CSV には準備時間と個々の抽選時間を分けて記録します。`first_ns` は準備時間を含みます。
`limit` は上限に達して完了しなかったケースです。`--uniform` を外すと、
単一解の探索でシード付きハイブリッド方式と CDCL を比較できます。

### Model Counting Competition

[MC 2024](https://doi.org/10.5281/zenodo.14249068) の通常計数と射影計数から、
開発用に各 10 問を選びました。例えば射影計数の問題 131 は、全変数の解が 48 通り、
指定された 6 ビットの組が 34 通りです。抽選ではこの 34 通りに一つずつ順位を付けます。

| 既定の上限での完了数 | 通常計数 | 射影計数 |
| --- | ---: | ---: |
| 解を一つ探す | 10/10 | 10/10 |
| 解数を求めて 32 回抽選する | 6/10 | 9/10 |

通常計数の問題 079〜083 は、論理節の組から XOR の条件を復元し、
GF(2) 上のガウス消去で解けました。問題 183 では、値の確定後に残った
2 リテラルの節を分割し、部分問題をつなぐ変数が同じ値なら解数を再利用します。
射影計数の問題 115 と 138 では、抽選対象外の変数を消去し、抽選後に復元します。
抽選対象の変数は、残りの抽選対象から値が一意に決まると証明できた場合に限り消去します。

射影計数の問題 039 と 054 は、抽選対象外のビットごとに、そのビットを含む制約だけを
結合して消去すると解けました。抽選後は消去前の条件を逆順にたどって値を復元します。
問題 050 は引き続き決定図の上限を超えています。

既定の上限では、残り 5 問が決定図のノード上限に達しました。
このうち通常計数の 4 問（028〜031）は、`--large-count` で解数の記録に
最大 1 GiB を割り当てられるようにし、計算量と時間の上限も引き上げて再測定しました。
変数を消去する順序を探索して表を小さくすることで、4 問とも参照解数と一致し、
各 32 回の抽選結果が元の制約を満たすことを確認しました。

[開発用の問題と測定手順](https://github.com/celox-sim/celox/blob/master/crates/aplite/benches/survey/competitions.md)
には別のソルバーで求めた解数を添えています。大会で評価される計数に加え、
Aplite では抽選と元の制約式での検証も行っています。
