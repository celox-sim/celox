# 起動から完走までのサイクル数

テストベンチを書き換えて何度も実行するときは、最初のクロックまでの時間が効きます。
長時間動かすときは、グラフの傾きから実行中の速度を読み取れます。
ここでは Ryzen 7 9800X3D 上の Celox 0.17.0 を測定しました。

[測定データ](https://github.com/celox-sim/celox/tree/master/benchmarks/clock-progress/v0.17.0) ・ [グラフの再現方法](#reproduce)

## 3 つの RISC-V コアで CoreMark を実行

コアごとに両ツールで同じ [RTLMeter のファームウェア](https://github.com/verilator/rtlmeter/tree/4fdd6c3fd154e9b99d3a9d713cf3f4977e284f94) を使い、CoreMark を 10 回反復しました。
実線が [Celox 0.17.0](https://github.com/celox-sim/celox/releases/tag/v0.17.0) です。1 枚目は二値で Verilator 5.054、
2 枚目は四値で xezim 0.11.8 と比較しています。それぞれ時間軸の目盛りが異なります。

同じ時点で線が上にあるほど、完了したサイクル数が多いことを示します。
傾きが急な区間ほど実行速度が速くなります。各表の下を開くと、初回のクロックを
時刻ゼロにそろえて、シミュレーション中のコンパイルの影響も確認できます。

ソースから完走までの時間は、3 コアすべてで Celox が最短でした。
二値では Verilator より **26.2〜36.2%**、四値では xezim より **41.5〜75.3%** 短くなりました。
四値での Celox のピーク常駐メモリは xezim の 3.0〜3.7 倍でした。

表の値は中央値です。**初回** は起動から最初のクロックまでの時間、
**後半** は後半のサイクル数を経過秒数で割った値です。いずれも進捗を記録した 6 回から求めています。
**総時間** は進捗を記録しない別の 4 回で、起動からプロセスが終了するまでを計測しました。
Verilator は毎回のビルド時間を含みます。**実行** と **ビルド** はこの 4 回の
ピーク常駐メモリです。Celox と xezim は実行中にコンパイルします。

## XuanTie C906

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/c906-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/c906.svg" alt="XuanTie C906 で起動からの経過時間と累積サイクル数。二値は Celox と Verilator、四値は Celox と xezim を比較" />
</picture>

| 状態 | シミュレータ | 初回 | 後半 (cy/s) | 総時間 | 実行 (MiB) | ビルド (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 二値 | Celox | 0.918 s | 101,239 | 40.0 s | 1,229 | — |
| 二値 | Verilator | 25.9 s | 100,430 | 54.3 s | 38 | 762 |
| 四値 | Celox | 0.867 s | 12,955 | 223.2 s | 1,865 | — |
| 四値 | xezim | 2.196 s | 7,486 | 381.3 s | 507 | — |

::: details 最初のクロックを時刻ゼロにそろえて比較する

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/c906-active-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/c906-active.svg" alt="XuanTie C906 で最初のクロックからの経過時間と累積サイクル数。二値は Celox と Verilator、四値は Celox と xezim を比較" />
</picture>

:::

## XuanTie E906

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/e906-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/e906.svg" alt="XuanTie E906 で起動からの経過時間と累積サイクル数。二値は Celox と Verilator、四値は Celox と xezim を比較" />
</picture>

| 状態 | シミュレータ | 初回 | 後半 (cy/s) | 総時間 | 実行 (MiB) | ビルド (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 二値 | Celox | 0.511 s | 210,617 | 22.0 s | 920 | — |
| 二値 | Verilator | 14.4 s | 192,839 | 30.5 s | 25 | 396 |
| 四値 | Celox | 0.502 s | 22,981 | 138.3 s | 1,272 | — |
| 四値 | xezim | 1.439 s | 11,087 | 280.8 s | 350 | — |

::: details 最初のクロックを時刻ゼロにそろえて比較する

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/e906-active-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/e906-active.svg" alt="XuanTie E906 で最初のクロックからの経過時間と累積サイクル数。二値は Celox と Verilator、四値は Celox と xezim を比較" />
</picture>

:::

## XuanTie E902

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/e902-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/e902.svg" alt="XuanTie E902 で起動からの経過時間と累積サイクル数。二値は Celox と Verilator、四値は Celox と xezim を比較" />
</picture>

| 状態 | シミュレータ | 初回 | 後半 (cy/s) | 総時間 | 実行 (MiB) | ビルド (MiB) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 二値 | Celox | 0.223 s | 525,896 | 10.8 s | 458 | — |
| 二値 | Verilator | 6.459 s | 452,002 | 16.9 s | 29 | 373 |
| 四値 | Celox | 0.183 s | 106,797 | 46.3 s | 629 | — |
| 四値 | xezim | 0.553 s | 24,875 | 187.1 s | 208 | — |

::: details 最初のクロックを時刻ゼロにそろえて比較する

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/e902-active-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/e902-active.svg" alt="XuanTie E902 で最初のクロックからの経過時間と累積サイクル数。二値は Celox と Verilator、四値は Celox と xezim を比較" />
</picture>

:::

## 二値での長時間実行

各コアの CoreMark を 10 回から 100 回に増やし、起動時間の占める割合が小さくなる条件で
比較しました。各コアとツールで、総時間とメモリは進捗を記録しない 4 試行、
後半の速度は進捗を記録する 4 試行の中央値です。

各図の 1 枚目は起動から、2 枚目は最初のクロックからの経過時間を示します。
同じ試行の時刻の基準を変えています。Verilator は毎回ビルドしました。

ソースから完走までの時間は、Celox が Verilator より E902 で 18.5%、E906 で 13.2%、
C906 で 6.1% 短くなりました。後半の速度は Celox が E902 で 15.8%、E906 で 10.6% 上回り、
C906 では 1.9% 下回りました。

| コア | サイクル数 | Celox 総時間 | Verilator 総時間 | Celox 後半 (cy/s) | Verilator 後半 (cy/s) | Celox 実行 (MiB) | Verilator 実行 (MiB) | Verilator ビルド (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| C906 | 27,837,345 | 304.6 s | 324.3 s | 96,136 | 98,031 | 1,239 | 38 | 762 |
| E906 | 30,773,579 | 155.7 s | 179.3 s | 205,867 | 186,184 | 895 | 24 | 396 |
| E902 | 46,252,428 | 89.4 s | 109.7 s | 525,588 | 453,875 | 469 | 27 | 382 |

::: details XuanTie C906 · 27,837,345 サイクル

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/long/c906-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/long/c906.svg" alt="XuanTie C906 の二値実行。起動からの時間と最初のクロックからの時間で比較" />
</picture>

:::

::: details E906 の計測結果を詳しく見る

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

:::

::: details XuanTie E902 · 46,252,428 サイクル

<picture>
  <source media="(max-width: 700px)" srcset="../../benchmarks/images/coremark-v0.17.0/long/e902-stacked.svg" />
  <img src="../../benchmarks/images/coremark-v0.17.0/long/e902.svg" alt="XuanTie E902 の二値実行。起動からの時間と最初のクロックからの時間で比較" />
</picture>

:::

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

## 測定方法

- Ryzen 7 9800X3D の WSL2 上の Linux で、各ツールが全 8 コア（16 論理 CPU）を使える状態で計測しました。
  1 回ずつ順番に実行し、反復ごとに先に走らせるツールを入れ替えました。
  OS のファイルキャッシュやホストの負荷は測定値に影響します。
- Celox は `--backend tiered`、既定の JIT 設定、シミュレーション 1 スレッド、`-O O2` です。
  コンパイルの並列数は Celox が自動で決めます。
  0.17.0 ではネイティブコードの生成に最大 4 ワーカーを使います。
  フロントエンドの解析と最適化では、それ以上のスレッドを使えます。
  Verilator は `--binary --timing --assert -j 16 -O3` に GCC 15.3.0、
  `-CFLAGS -O3`、`OPT_FAST=-O3` を使用しました。ccache と xezim の両キャッシュは無効にし、
  毎回新しいディレクトリでプロセスを起動しました。
- 計測に先立ち、二値では X と Z がともに 0、四値では X と Z が保持されることを確認しました。
  xezim に全体を二値にするモードはありません。この環境では Verilator 5.054 に
  `--fourstate` を指定しても X と Z を保持できませんでした。
- 立ち下がりエッジの 1、500、1,000、2,000、5,000 サイクル目、以降の一定間隔のエッジと
  最後のエッジで累積サイクル数を出力し、フラッシュします。受信時刻を単調時計で記録し、
  各点の中央値を線で結びました。記録間隔は 10 回反復で 10,000 サイクル、100 回反復で
  100,000 サイクルです。計測時間には出力や通信の遅延が含まれます。
- 後半の実行速度は、中間点と終点をそれぞれ記録間隔の倍数に切り下げ、
  その区間のサイクル数と所要時間から各実行の速度を求めて中央値を取りました。
- 最初のクロックまでの時間はプロセス起動、解析、実行前のコンパイルを含みます。
  ピーク常駐メモリは各段階の Linux `wait4` が返す単一プロセスの最大値です。
  同時に動いたコンパイラのメモリは合算していません。
- CoreMark では毎回、テストベンチの成功、反復回数、1 回あたりのサイクル数、
  5 つのチェックサムを検証しました。
  グラフは立ち下がりでの計測値を使います。最後の立ち下がりが N サイクル目のとき、
  RTLMeter の終了カウンタは N または N + 1 を許容しました。
  最後の立ち上がりでの加算と `$finish` が同じ時刻に実行されるためです。
  進捗を記録した実行では、すべての計測点と `$finish` のシミュレーション時刻の一致を確認しました。

## グラフの再現方法 {#reproduce}

[測定データとツールの固定版](https://github.com/celox-sim/celox/tree/master/benchmarks/clock-progress/v0.17.0) · [計測スクリプト](https://github.com/celox-sim/celox/blob/master/scripts/bench-clock-progress.py) · [描画スクリプト](https://github.com/celox-sim/celox/blob/master/scripts/plot-clock-progress.py)

Celox のリポジトリ直下で [Linux x86-64 版の CLI](https://github.com/celox-sim/celox/releases/tag/v0.17.0) を `./celox` に置きます。
Python 3.11 以降と PyYAML を使用します。計測時の Nix 環境は別の作業ツリーに再現するため、テストスイートの依存版は変わりません。
利用可能な CPU は実行環境から引き継ぎます。Verilator のビルド並列数は利用可能な論理 CPU 数と同じです。
出力先には未使用のパスを指定してください。

```sh
PYTHON=/usr/bin/python3
"$PYTHON" -c 'import yaml'
git clone https://github.com/verilator/rtlmeter.git
git -C rtlmeter checkout 4fdd6c3fd154e9b99d3a9d713cf3f4977e284f94
git worktree add --detach ../clock-tools 9f146012e6eabc618a009815e415c4344f61ce3e
git -C ../clock-tools apply "$PWD/benchmarks/clock-progress/v0.17.0/xezim-0.11.8.patch"

nix develop ../clock-tools#xezim --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 10 \
  --designs e906 c906 e902 --state four-state --output work/clock-four
nix develop ../clock-tools --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 10 \
  --designs e906 c906 e902 --state two-state --output work/clock-two
"$PYTHON" scripts/plot-clock-progress.py work/clock-two/measurements.json \
  work/clock-four/measurements.json work/figures
nix develop ../clock-tools --command "$PYTHON" scripts/bench-clock-progress.py \
  --rtlmeter rtlmeter --celox ./celox --iterations 100 \
  --progress 4 --plain 4 --designs e906 c906 e902 --state two-state --output work/clock-long
"$PYTHON" scripts/plot-clock-progress.py work/clock-long/measurements.json work/long-figures
```

短時間テストには [Celox 0.16.1](https://github.com/celox-sim/celox/releases/tag/v0.16.1) の CLI も `./celox-0.16.1` に置きます。
上と同じ環境で [計測スクリプト](https://github.com/celox-sim/celox/blob/master/scripts/bench-rtl-short.py) を実行すると、起動から終了までの時間、
ピーク常駐メモリ、サイクル数と各中央値を `work/clock-short/short-runs.json` に記録します。
まず 1 件試す場合は `--cases e902 --trials 4` を指定します。

```sh
nix develop ../clock-tools#xezim --command "$PYTHON" scripts/bench-rtl-short.py \
  --rtlmeter rtlmeter --previous ./celox-0.16.1 --celox ./celox --output work/clock-short
```

グラフだけを再生成する場合は、描画スクリプトに `benchmarks/clock-progress/v0.17.0/two-state.json`、
`benchmarks/clock-progress/v0.17.0/four-state.json`、未使用の出力先を順に指定します。
100 回反復のグラフには `benchmarks/clock-progress/v0.17.0/two-state-long.json` と未使用の出力先を指定します。

[RTLMeter の日次計測](./index.md?tab=rtlmeter) とはワークロードの構成が異なります。
