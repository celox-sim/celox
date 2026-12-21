# 起動から完走までのサイクル数

テストベンチを書き換えて何度も実行するときは、最初のクロックまでの時間が効きます。
長時間動かすときは、グラフの傾きから実行中の速度を読み取れます。
ここでは Ryzen 7 9800X3D 上の Celox 0.17.0 を測定しました。

[測定データ](https://github.com/celox-sim/celox/tree/master/benchmarks/clock-progress/v0.17.0) ・ [グラフの再現方法](#reproduce)

## E906 で CoreMark を実行

RISC-V コア XuanTie E906 で、二値モードの CoreMark を 100 回反復しました。
両ツールとも同じ SystemVerilog ソースから開始しています。
30,773,579 サイクルの完走までにかかった時間は Celox が **13.2% 短く**、
後半の 1 秒あたりのサイクル数は **10.6% 多く**なりました。

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/long/e906-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/long/e906.svg" alt="XuanTie E906 の二値シミュレーション。起動からと初回クロックからの累積サイクル数" />
</picture>

最初のグラフはプロセス起動からの経過時間を示します。
次のグラフは各試行で最初のクロックが完了した時刻をゼロにそろえました。
線が上にあるほど、その時点で多くのサイクルを処理しています。
各点は到達時刻の中央値です。グラフは最後の立ち下がりまで、総時間は終了処理までを含みます。

| E906・二値 | Celox 0.17.0 | Verilator 5.054 |
| --- | ---: | ---: |
| 初回クロック | 0.54 秒 | 15.06 秒 |
| 総時間 | 155.74 秒 | 179.33 秒 |
| 総時間の範囲 | 153.25〜165.11 秒 | 176.04〜182.75 秒 |
| 後半のサイクル数/秒 | 205,867 | 186,184 |
| 実行時のピーク RSS | 895 MiB | 24 MiB |
| 個別ビルド時のピーク RSS | — | 396 MiB |

各ツールで進捗記録あり・なしを 4 回ずつ測定しました。範囲以外は中央値です。
総時間とメモリは進捗を記録しない試行から求めました。
Celox は実行中にコンパイルします。Verilator は毎回新たに実行ファイルを作成し、
ビルドにかかった時間（中央値 15.24 秒）も総時間に含めています。
ピーク RSS は各段階で Linux の `wait4` が返す単一プロセスの最大値です。
並列ビルドのメモリ使用量の合計はこれを上回ることがあります。

### 計測区間と結果の検証

- 1、500、1,000、2,000、5,000 サイクル目、以降 100,000 サイクルごとと
  最後のクロックの立ち下がりを記録しました。単調時計で測った時刻には、
  各計測点の出力、フラッシュ、受信の時間も含みます。
- 後半は各試行で 15,300,000 から 30,700,000 サイクルまでの時間を測り、
  15,400,000 サイクルをその秒数で割りました。表は 4 試行の速度の中央値です。
- ファームウェアの成功、反復回数、1 回あたりのサイクル数、5 つのチェックサムを毎回検証しました。
  最後の立ち上がりでの加算と `$finish` が同じ時刻に起きるため、
  RTLMeter の終了カウンタは 30,773,579 または 30,773,580 を許容しました。
  進捗を記録した全試行で立ち下がりの各計測点が一致し、
  シミュレーション時刻 307,735,795 ns で終了しました。

## 四値での短時間テスト

5 設計で RTL とファームウェアの組み合わせを 10 通り測定しました。
最初の 1 サイクルで止める場合も完走する場合も、10 件すべてで
Celox 0.17.0 の所要時間が xezim 0.11.8 を下回りました。
各値はプロセスを毎回起動し直した 8 試行の中央値です。時間の単位はミリ秒です。

| ワークロード | サイクル数 | Celox 1 周期 | xezim 1 周期 | Celox 完走 | xezim 完走 |
| --- | ---: | ---: | ---: | ---: | ---: |
| E902 | 5,392 | 198.77 | 496.10 | 326.65 | 704.97 |
| E906 | 9,816 | 527.58 | 1,309.23 | 915.27 | 1,959.78 |
| Servant | 53,737 | 22.62 | 24.03 | 169.00 | 310.34 |
| C906 | 3,325 | 957.65 | 2,132.79 | 1,112.98 | 2,313.30 |
| E203 | 5,080 | 446.55 | 662.65 | 800.92 | 1,147.30 |
| E902 memcpy | 24,099 | 202.22 | 484.36 | 772.79 | 1,570.56 |
| E902 memcpy-32 | 52,340 | 200.28 | 482.62 | 1,501.29 | 2,977.06 |
| E906 memcpy | 32,169 | 524.59 | 1,333.40 | 1,900.00 | 3,859.49 |
| C906 memcpy | 19,221 | 890.36 | 2,031.90 | 1,917.79 | 3,336.05 |
| E203 dhry | 31,827 | 442.54 | 675.45 | 6,405.50 | 18,406.96 |

1 サイクルの計測は `+max_cycles=1` で止め、終了処理まで含めました。
上の初回クロックとは計測範囲が異なります。
完走時は期待する成功出力とサイクル数を検証しました。xezim の両キャッシュを無効にし、
Servant では xezim に `--relax-use-before-decl` を指定しました。

[全 640 試行](https://github.com/celox-sim/celox/blob/master/benchmarks/clock-progress/v0.17.0/short-runs.json) には、0.17.0 のインタプリタと 0.16.1 の既定 JIT も含みます。
4 方式が各実行順に 2 回ずつ現れるようにしました。
今回の短時間テストでは 10 件すべてで、既定 JIT の方針が異なる旧版 0.16.1 のほうが
0.17.0 より早く完走し、メモリ使用量も少なくなりました。長時間の実行速度は別に測定しています。

[ワークロードの定義](https://github.com/celox-sim/celox/blob/master/scripts/bench-runtime.py) と CoreMark で使った RTLMeter のリビジョンは同じです。
`rtl_command` の四値用コマンドから `--report` を外し、完走時は既定の
`+max_cycles`、起動時は 1 を指定しました。
下記のツール用作業ツリーで [xezim の固定版](https://github.com/celox-sim/celox/blob/master/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch) を使うと 0.11.8 を選択できます。

## 計測環境

WSL2 上の Linux で 8 コア・16 論理 CPU すべてを利用可能にしました。
各試行を新しいディレクトリとプロセスで一つずつ実行し、CoreMark はツールの順序を交互に入れ替えました。
ホストの負荷、CPU の割り当て、OS のファイルキャッシュで結果は変わります。

- Celox は `--backend tiered --threads 1 -O O2` と既定の JIT を使いました。
  コンパイルの並列数は自動です。0.17.0 の native コード生成は独立した単位を最大 4 並列で処理します。
  フロントエンドの解析や最適化ではそれ以上のスレッドを使えます。
- Verilator は `--binary --timing --assert -j 16 -O3` と GCC 15.3.0 を使い、
  `-CFLAGS -O3` と `OPT_FAST=-O3` を指定しました。ccache は無効にしました。
- 計測前に X と Z の扱いを調べました。二値で比較した両ツールはどちらもゼロを返し、
  四値で比較した両ツールは X と Z を保持しました。

## グラフの再現方法 {#reproduce}

PyYAML を導入した Python 3.11 以降を使います。リポジトリ直下に
[Linux x86-64 版 CLI](https://github.com/celox-sim/celox/releases/tag/v0.17.0) を `./celox` として置きます。
別の作業ツリーで測定時のツールを固定しています。
[計測スクリプト](https://github.com/celox-sim/celox/blob/master/scripts/bench-clock-progress.py) はプロセスが利用可能な CPU を使います。
[描画スクリプト](https://github.com/celox-sim/celox/blob/master/scripts/plot-clock-progress.py) は公開した[二値の測定値](https://github.com/celox-sim/celox/blob/master/benchmarks/clock-progress/v0.17.0/two-state-long.json) からもグラフを生成できます。

```sh
PYTHON=/usr/bin/python3
"$PYTHON" -c 'import yaml'
git clone https://github.com/verilator/rtlmeter.git
git -C rtlmeter checkout 4fdd6c3fd154e9b99d3a9d713cf3f4977e284f94
git worktree add --detach ../clock-tools 9f146012e6eabc618a009815e415c4344f61ce3e
git -C ../clock-tools apply "$PWD/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch"
nix develop ../clock-tools --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 100 --progress 4 --plain 4 \
  --designs e906 --state two-state --output work/clock-e906
"$PYTHON" scripts/plot-clock-progress.py work/clock-e906/measurements.json work/figures
```

[RTLMeter の日次計測](./index.md?tab=rtlmeter) は対象と設定が異なるため、同じ実験内で比較してください。
