# 並列実行ベンチマーク

Celox はマルチスレッド実行（`--threads N`）を階層型 JIT・コンパイル済みスケジューラ・
アクティビティ認識 settle と直接統合しています：

- **Direct JIT 起動**: `--backend tiered --threads N`（既定の `--jit auto`）は
  並列イメージ全体の事前ビルドでブロックせず、Direct インタプリタで即座に開始しつつ
  バックグラウンドでネイティブコードをコンパイルします。
- **Tier 3 オンライン PGO 並列 JIT**: シミュレーションスレッド上でホットカーネルの
  実行時間を実測し、1 呼び出しあたり約 1.5 µs 未満の高速カーネルは並列コンパイルを
  スキップ（Cold-Skip）します。十分に重いカーネルだけを実効レーン数 `L <= N` と
  ライブ settle プロファイル重みを用いてバックグラウンドで非同期コンパイルします。
- **コンパイル済みスケジューラ連携とマルチサイクルバッチ**: SystemVerilog の時間付き
  テストベンチでは外部トランポリン経由で並列カーネルを呼び出し、Veryl の
  `clk.next(n)` や `tick_deferred_comb_many` は `LanePool::run_many` でサイクルごとの
  スレッド起床コストを省いた永続バッチ実行を行います。

## 計測環境と条件

以下の数値は **AMD Ryzen 7 9800X3D**（8 物理コア / 16 論理スレッド、Linux）上で計測しました：

- **Celox**: `--release` ビルド（LTO 有効、`codegen-units = 1`）、`-O O2 --two-state`。
- **Verilator 5.054**: `--binary --timing --assert -O3 -CFLAGS -O3 --no-fourstate --x-initial 0 --x-assign 0 -Wno-fatal`
  （GCC 15.3.0、合成デザイン `-j 4`、大型 RTLMeter SoC `-j 2`）。
- **`+vpgo`**: Verilator MTask PGO（`--prof-pgo` → プロファイル実行 → `profile.vlt` による再ビルド）。
- **`+vpgo+cpgo`**: Verilator `--prof-pgo` に加え GCC C++ PGO
  （`-fprofile-generate -fprofile-update=atomic` → プロファイル実行 → 同一 `--Mdir` で
  `-fprofile-use -fprofile-correction` 再ビルド）。ビルド総時間には計測用ビルド・実行・
  最適化再ビルドを含み、**実行（Sim）** は最終バイナリ単体の定常実行時間中央値です。
- 合成デザインはすべて Celox / Verilator 全構成間で `FINAL_CHECKSUM` のビット完全一致を
  検証しています。合成デザインと Verilator 実行は 3 回中央値、大型 RTLMeter の Celox
  ビルドは 2 回中央値です。

## マルチコア・データ並列デザイン

### Veryl 16 コアデータパス（`clk.next(500,000)`、Fused + `LanePool::run_many`）

| 構成 | コンパイル (ms) | 実行 (ms) | 総時間 (ms) | `t=1` 比 実行高速化 |
| --- | ---: | ---: | ---: | ---: |
| Celox `native t=1` | 1,464 | 2,647 | 4,205 | 1.00x |
| Celox `native t=2` | 1,908 | 1,215 | 3,142 | 2.18x |
| Celox `native t=4` | 1,816 | 705 | 2,556 | 3.76x |
| Celox `native t=8` | 1,776 | **595** | 2,388 | **4.45x** |
| Celox `tiered t=1` (`direct`) | 306 | 3,149 | 3,491 | — |
| Celox `tiered t=4` (`direct`) | 298 | 1,934 | 2,282 | — |
| Celox `tiered t=8` (`direct`) | **299** | 1,819 | **2,166** | — |

8 スレッドの永続バッチ実行では **595 ms**（`1.19 µs/cycle`、`native t=1` 比 **4.45x**）に
到達し、`tiered t=8` は **299 ms** で起動して総時間 **2.17 秒** で完走します。

### SystemVerilog 多アーキテクチャ比較（vs Verilator 5.054）

| デザイン | 構成 | ビルド (ms) | 実行 (ms) | 総時間 (ms) |
| --- | --- | ---: | ---: | ---: |
| **16 コア独立データパス**<br>（256 段/コア、500k サイクル） | Celox `native t=1` | 944 | 2,135 | 3,107 |
| | Celox `native t=4` | 632 | **636** | **1,272** |
| | Celox `native t=8` | 633 | 694 | 1,360 |
| | Celox `tiered t=4` (`direct`) | **96** | 1,334 | 1,456 |
| | Verilator `t=1` / `t=1 +cpgo` | 5,538 / 13,481 | 953 / 935 | 6,491 / 14,416 |
| | Verilator `t=4` / `+vpgo+cpgo` | 5,588 / 19,014 | **508 / 506** | 6,096 / 19,520 |
| | Verilator `t=8` / `+vpgo+cpgo` | 5,535 / 20,172 | 629 / 697 | 6,163 / 20,869 |
| **16 コア共有プリデコード＋リング**<br>（192 段/コア、300k サイクル） | Celox `native t=1` | 351 | 890 | 1,248 |
| | Celox `native t=4` | 431 | **476** | **914** |
| | Celox `native t=8` | 429 | 483 | 927 |
| | Celox `tiered t=4` (`direct`) | **77** | 880 | 983 |
| | Verilator `t=1` / `t=1 +cpgo` | 5,332 / 12,245 | 716 / 514 | 6,048 / 12,759 |
| | Verilator `t=2` | 5,371 | **381** | 5,752 |
| | Verilator `t=4` / `+vpgo+cpgo` | 5,321 / 18,080 | 505 / 494 | 5,826 / 18,574 |
| | Verilator `t=8` / `+vpgo+cpgo` | 5,473 / 18,857 | 928 / 946 | 6,402 / 19,802 |
| **8 チャネル AES 風暗号**<br>（S-Box / MixColumns、10 ラウンド、200k サイクル） | Celox `native t=1` | 569 | 669 | 1,253 |
| | Celox `native t=4` | 627 | 435 | 1,071 |
| | Celox `native t=8` | 616 | **408** | **1,038** |
| | Celox `tiered t=4` (`direct`) | **11** | 1,208 | 1,238 |
| | Verilator `t=1` / `t=1 +cpgo` | 8,687 / 20,393 | 738 / 1,208 | 9,425 / 21,601 |
| | Verilator `t=4` / `+vpgo+cpgo` | 8,534 / 28,478 | **305** / 464 | 8,840 / 28,942 |
| | Verilator `t=8` / `+vpgo+cpgo` | 9,469 / 36,076 | 721 / 863 | 10,190 / 36,939 |
| **64 レーン SIMD ベクトル ALU**<br>（64 段/レーン＋シャッフル、300k サイクル） | Celox `native t=1` / `t=4` | 380 / 452 | 911 / **553** | 1,297 / **1,033** |
| | Celox `tiered t=4` (`direct`) | **91** | 1,020 | 1,137 |
| | Verilator `t=1` / `t=4` / `+vpgo+cpgo` | 5,548 / 5,669 / 18,591 | 535 / **267** / 270 | 6,084 / 5,936 / 18,861 |
| **小規模カウンタ / FSM**<br>（200k サイクル） | Celox `native t=1` / `t=4` | 13 / **12** | **3.9 / 4.0** | 20.4 / **19.7** |
| | Celox `tiered t=4` (`direct`) | **1.6** | 14.6 | 20.7 |
| | Verilator `t=1` / `+cpgo` / `t=4` | 4,919 / 10,822 / 5,041 | 24.3 / 18.7 / 30.2 | 4,943 / 10,841 / 5,071 |

所見：

- **16 コア独立**では Celox `native t=4` が Tier 3 の非同期コンパイル時間込みで `t=1` 比
  **3.36x** に高速化し、総時間では Verilator `t=4` より **4.8x**（`+vpgo+cpgo` 比 **15.3x**）高速です。
- **16 コア共有プリデコード＋リング**では `t=4`・`t=8` ともに Verilator `t=4 +vpgo+cpgo` を
  実行時間で上回り、`t=8` では Verilator より **1.96x** 高速です（Verilator は静的 MTask 分割が
  8 スレッドで `t=1` 以下へ悪化）。
- **8 チャネル AES**では Celox が `t=1`・`t=8` ともに Verilator を上回ります（`408 ms` vs `721 ms`）。
  一方、オフラインの GCC C++ PGO は展開済み評価関数で Verilator を 1.5〜1.6x 悪化させました。
- **64 レーン SIMD**では 32-bit スカラ実行速度で Verilator（GCC `-O3`）が約 2.1x 優勢ですが、
  ソースから完了までの総時間では Celox が **5.7x〜18.3x** 高速です。

## 単コア RISC-V SoC（RTLMeter）での振る舞い

密結合の単コア CPU ではスレッド間同期より **アクティビティ認識パーティション settle** が
支配的です。Celox は待ち密度の高い comb 分割を lowering 前に却下し、高速カーネルを
Tier 3 で Cold-Skip するため、`--threads 4` を指定しても単スレッド時と同等のビルド時間・
実行速度を維持します：

| ワークロード | 構成 | ビルド (ms) | 実行 (ms) | 総時間 (ms) |
| --- | --- | ---: | ---: | ---: |
| **XuanTie-E902 CoreMark**<br>（定常実行） | Celox `native t=1` / `t=4` | 1,982 / 2,139 | **968 / 1,064** | **3,006 / 3,270** |
| | Celox `tiered t=4` (`direct`) | **161** | 3,167 | 3,412 |
| | Verilator `t=1` / `t=1 +cpgo` | 13,222 / 31,208 | 1,179 / 1,093 | 14,401 / 32,301 |
| | Verilator `t=4` / `+vpgo+cpgo` | 12,418 / 45,972 | 1,188 / 1,162 | 13,606 / 47,133 |
| **XuanTie-E906 CoreMark**<br>（定常実行） | Celox `native t=1` / `t=4` | 7,703 / 7,960 | **1,716** / 1,927 | **9,514** / 9,997 |
| | Celox `tiered t=4` (`direct`) | **469** | 9,122 | 9,724 |
| | Verilator `t=1` / `t=1 +cpgo` | 30,409 / 105,191 | 2,194 / 1,719 | 32,603 / 106,909 |
| | Verilator `t=4` / `+vpgo+cpgo` | 25,611 / 83,483 | 1,307 / **1,235** | 26,917 / 84,718 |
| **XuanTie-E902 hello**（5,392 cyc） | Celox `tiered t=1` / `t=4` | **158 / 157** | 675 / 697 | **919 / 939** |
| | Verilator `t=1` / `t=4` | 9,180 / 8,897 | 20.4 / 22.2 | 9,201 / 8,919 |
| **XuanTie-E906 hello**（9,816 cyc） | Celox `tiered t=1` / `t=4` | **451 / 454** | 3,352 / 3,351 | **3,959 / 3,961** |
| | Verilator `t=1` / `t=4` | 30,747 / 25,082 | 61.7 / 40.9 | 30,809 / 25,123 |
| **HummingbirdV2-E203 hello**（5,080 cyc） | Celox `tiered t=1` / `t=4` | **356 / 364** | 368 / 355 | 863 / **840** |
| | Celox `native t=1` / `t=4` | 16,610 / 16,739 | 13.4 / **13.0** | 16,748 / 16,856 |
| | Verilator `t=1` / `t=4 +vpgo+cpgo` | 33,839 / 114,788 | 28.4 / 31.6 | 33,867 / 114,819 |
| **Servant hello**（53,737 cyc） | Celox `native t=1` / `t=4` | **107 / 123** | **11.9 / 20.3** | **127 / 162** |
| | Verilator `t=1` / `t=4 +vpgo+cpgo` | 5,024 / 16,157 | 14.1 / 25.3 | 5,038 / 16,182 |
| **XuanTie-C906 hello**（3,325 cyc） | Celox `tiered t=1` / `t=4` | **795 / 804** | 5,342 / 5,327 | 6,372 / **6,353** |
| | Celox `native t=1` / `t=4` | 12,945 / 15,592 | 61.8 / **28.2** | 13,249 / 15,813 |
| | Verilator `t=1` / `t=4` | 63,021 / 40,668 | 47.1 / 33.9 | 63,068 / 40,702 |

E902 CoreMark では Celox `native t=1`（`968 ms`）・`native t=4`（`1,064 ms`）がいずれも
Verilator 全構成（`+vpgo+cpgo` 含む `1,162 ms`）を上回ります。E906 CoreMark でも
Celox `native t=1`（`1,716 ms`）がオフライン PGO に 105 秒を要する Verilator `t=1 +cpgo`
（`1,719 ms`）と同等の実行速度を示し、総時間では Verilator `t=4` / `+vpgo+cpgo` より
**2.7x〜8.5x** 高速です。

## 自身の設計を計測する

`celox run --report --threads N` でコンパイル時間・実行時間を確認できるほか、
`parallel-report` でレーン単位のタイムラインを可視化できます：

```sh
cargo run --locked --release -p celox-bench --bin parallel-report -- \
  --source design.veryl --top Top --clock clk --threads 4 --output work/parallel-report
```

詳細は [並列シミュレーションガイド](../guide/parallel-simulation.md) および
[並列実行の内部設計](../../internals/parallel-simulation.md) を参照してください。
