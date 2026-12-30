# celox CLIでcocotbを使う

CeloxはVerylまたはSystemVerilogの設計を、VPI経由で通常の
[cocotb](https://www.cocotb.org/) テストを実行できるネイティブ実行ファイルへ
コンパイルできます。生成物にはコンパイル済み設計とCeloxランタイムが含まれるため、
実行時にHDLソースは不要です。

## CLIをインストールする

Linux・macOS（x86-64 / AArch64）向けのビルド済み `celox` と `veryl-celox` をインストールします。

```sh
curl -fsSL https://raw.githubusercontent.com/celox-sim/celox/master/scripts/install.sh | sh
```

Cargo からもインストールできます。

```sh
cargo binstall celox          # GitHub Releases からビルド済みバイナリを取得
cargo install celox --locked  # ソースからビルド
```

ビルド済みバイナリは各[GitHub Release](https://github.com/celox-sim/celox/releases)に
Linux、macOS、Windows 向けの `celox-<target>` アーカイブと `celox-sha256sums.txt` として
添付されています（x86-64・AArch64 対応）。GitHub Actions では
[`celox-sim/install-celox@v1`](https://github.com/celox-sim/install-celox) を利用できます。
Celox のソースツリーにあるコマンドを使う場合は、
`cargo build --release -p celox --bin celox` でビルドすると `target/release/celox` ができます。

インストールすると`veryl-celox`も入るため、Veryl 0.20.3以降ではVerylのサブコマンドとして
実行できます。`veryl celox run ...`は`celox run ...`と同じで、`veryl --list`にも`celox`が表示されます。

後述の`run`コマンドにはPythonは不要です。VPIテストを使う場合は、利用するPython環境へcocotbをインストールします。

```sh
python3 -m pip install cocotb
```

リポジトリのdevcontainerにはcocotb 2.0.1とVerilatorがあらかじめ入っています。

## HDLテストベンチを直接実行する

SystemVerilogのテストベンチとVerylのnative `#[test]`モジュールを、同じコマンドで実行できます。

```sh
celox run src/types.sv src/Dut.sv test/Top.sv
celox run test/Top.veryl
```

`--top`を省略した場合（かつ`celox.toml`にも`top`が未設定の場合）、未インスタンス化の
トップレベルモジュールが1つだけなら自動的に推論します。複数のトップモジュールがある設計や、
特定のモジュール・SystemVerilog構成を指定したい場合は`--top Top`を明示してください。

SVは`.sv`または`.v`をコンパイル順に指定します。既定では2値シミュレーションを使い、
`$finish`または実行待ちイベントがなくなるまで実行します。
X/Zを保持する場合は`--four-state`または`celox.toml`の`four_state = true`を指定します。
Verylはプロジェクト内の1ファイルを指定すると、`Veryl.toml`から
ソースと依存関係を収集します。単独のVerylファイルも使用でき、Verylも既定は2値です。
既存のnative testbench実行器を使うため、initialブロックの末尾への到達でも完了します。

実行できる構文は既存フロントエンドの対応範囲に従い、未対応構文にはコンパイル診断を返します。
`-O O0`、`-O O1`、`-O O2`で既存コンパイラの最適化レベルを選択できます。
両言語の既定値は不要なストアの削除を含むO2で、HDL testbenchが読む信号は自動的に保持します。
`-O`を明示すると、その指定を優先します。

正常終了は終了コード0、コンパイル・実行エラー、アサーション失敗、`$error`、
`$fatal`、実行時イベントの欠落、実行上限による打ち切りは1、引数エラーは2です。
SVの`$stop`も、対話デバッガーを持たないため終了コード1になります。
SVの`$display`/`$write`は標準出力、VerylのHDL出力は既存実行器に従って標準エラー出力に送ります。

`--max-steps N`で正の実行上限を指定できます（既定値1000000）。
SVではスケジューラのステップ数、Verylではtestbenchのtick数です。
Verylでは完了前にtick上限に達すると失敗します。
コンパイルや1ステップ・tick内の処理時間は制限しないため、実時間の制限が必要な場合は
外部のタイムアウト機能を使ってください。1回の実行で言語を混在させることはできません。

SVのtestbenchでは、`+`で始まる位置引数（または繰り返し指定できる`--plusarg +ARG`）はソースではなくplusargです。
`$test$plusargs`と`$value$plusargs`はコマンドラインの順に参照します（全バックエンド対応）。

```sh
celox run tb.v --top tb +iterations=9 --plusarg +trace
```

DPI-C で C 関数を import する SystemVerilog 設計では、関数を提供する共有ライブラリを
`--dpi-lib PATH`（繰り返し可）、または`celox.toml`のルートかターゲットの
`dpi_libs = ["lib/model.so"]`で指定します。import はその C 名を定義する最初の
ライブラリにリンクします。順序はルート、ターゲット、コマンドラインです。
C ソースからのライブラリのビルドはプロジェクト側で行います（`svdpi.h`は Celox に
含まれません）。対応する引数型は
[DPI-C imports](./systemverilog-reference#dpi-c-imports)を参照してください。

```sh
cc -shared -fPIC -o model.so model.c
celox run tb.sv --top tb --dpi-lib model.so
```

`--coverage-report FILE` は、SystemVerilog の実行が終わったとき、その出力の後で、
設計の covergroup のカバレッジ（IEEE 1800-2023 19 節）を JSON として `FILE` に
書き出します。内容は `Simulation::coverage()` のレポートで、フィールド名は camelCase です
（[カバレッジ](./systemverilog-reference#coverage)を参照）。開始した実行は、終わり方に
かかわらず書き出します。完了や `$finish`、illegal ビンへのヒットや `$error`、`$fatal`、
`--max-steps`、CDSP のクライアントの切断のいずれでもです。開始しなかった実行は
書き出しません。不正な引数（ステータス 2）、コンパイルエラー、`--restore-checkpoint` で
復元できないチェックポイント、存在しない `--save-state-on` の信号、開けない `--cdsp` の
ポートの場合です。コマンドはファイルを削除しないため、そのような失敗の後も既存の `FILE` は
そのまま残ります。それは以前の実行のレポートで、0 以外の終了ステータスがこの実行では
書き出さなかったことを示します。`FILE` には、実行がほかに読み書きするファイル（コマンドライン、
ファイルリスト、プロジェクトのいずれかによる設計のソース、`--project` で指定したか見つかった
プロジェクトのマニフェスト、`-f`、プロジェクト、ほかのファイルリストのいずれかによるファイル
リスト、`--dpi-lib` のライブラリ、`--restore-checkpoint`、`--save-state-dir`、`--vcd`、`--fst`、
`--settle-profile`、`--activation-profile`、`--dump-settle-plan`）を指定できません。コマンドは
コンパイルの前にそれを拒否します。covergroup のない設計は `{"coverage": 100.0, "covergroups": []}` を
書き出します。ファイルを書けないとコマンドはステータス 1 で失敗します。何も表示しないので、
標準出力は設計の出力だけです。Veryl の実行はこのオプションを受け付けません。

```sh
celox run tb.sv --top tb --coverage-report coverage.json
```

`--coverage-db FILE` は、SystemVerilog の実行が終わったときに移植可能な JSON カバレッジ
データベース（IEEE 1800-2023 19.9）を `FILE` に書き出します。衝突チェックや開始前失敗時の
振る舞いは `--coverage-report` と同じです。`--load-coverage-db FILE`（複数指定可）は、
実行開始前に保存済みデータベースを読み込み、型単位のカバレッジを `$get_coverage()`、
`cg::get_coverage()`、および実行終了時に書き出すデータベースへマージします。どちらも
Veryl の実行では拒否されます。

保存したカバレッジデータベースは `celox coverage` サブコマンドでオフライン処理できます。

- `celox coverage merge FILE... -o OUT` — 複数のデータベースを 1 つにマージして `OUT` に保存します。
- `celox coverage report FILE... [--json] [--details] [--filter PATTERN] [--min-coverage PERCENT] [-o OUT]` — テキストまたは JSON で集計結果を表示し（複数ファイルはマージ）、全体カバレッジが `--min-coverage` 未満なら非ゼロで終了します。
- `celox coverage diff BASE HEAD [--json] [-o OUT]` — 2 つのデータベース間の全体・covergroup 別・ビン別のカバレッジ差分を表示します。

```sh
celox run tb.sv --top tb --coverage-db run1.ccdb
celox run tb.sv --top tb --load-coverage-db run1.ccdb --coverage-db run2.ccdb
celox coverage merge run1.ccdb run2.ccdb -o merged.ccdb
celox coverage report merged.ccdb --details --min-coverage 80
celox coverage diff run1.ccdb merged.ccdb
```

両言語とも `--backend native|tiered|interpreter|cranelift|wasm` で実行方式を選べます。
既定は `tiered` です。`--compile-only`、ネイティブイメージ、ビルドキャッシュ、IR ダンプを
指定した場合は `native` が既定になります。

既定の `--jit auto` では、x86-64 と AArch64 の対象となるシングルスレッド実行で、
フロントエンドの実行計画を直接解釈します。短いテストはこの段階で完了することがあります。
SystemVerilog や Veryl の単独実行が続くと、CLI は設計とスケジューラー全体を
バックグラウンドでネイティブコードにコンパイルします。タイムスロットの終了時に
信号値、中断中のプロセス、保留中のイベントを引き継ぎ、同じシミュレーション時刻から再開します。

直接実行の計画を構築できない場合はエラーを返します。混合言語のリンク、外部 DPI、
ネイティブの強制駆動、プロファイリング、並列実行などの設定では、最初からコンパイラーを使います。

`--report` で、実際にどのコードが動いたかを確認できます。

- 時刻付き SystemVerilog では、`CELOX_SCHEDULER_JIT` の `status=Promoted` が
  移行完了を示します。`after_slots=128` なら、128 タイムスロットを終えた時点で
  ネイティブ実行に移っています。短いテストでは切り替え前に実行が終わり、
  `status=Pending` のまま完走することがあります。`status=Failed` の場合は
  `reason_json` を確認してください。最終 `CELOX_SCHEDULER` の `compiled_slots` は
  コンパイル済みのスケジューラーループで処理したスロット数です。UVM の動的プロセスを
  ランタイムがスケジュールする場合、ネイティブ実行に移行しても 0 のままになることがあります。
  [上流 UVM のテスト](https://github.com/celox-sim/celox/tree/master/conformance/upstream-uvm) では
  AXI の転送内容や UVM のレポートも検証します。
- Veryl では、`CELOX_TIERED_STATS` の `tier=compiled promotion=promoted` が
  移行完了を示します。`CELOX_TIERED_TIMELINE` の `promoted_tick` が切り替え時点です。
- `CELOX_HOTSPOT_STATS` の `compiled_calls` は、移行前に個別にコンパイルした
  カーネルを呼び出した場合にも増えます。

`--jit direct` は直接実行時のメモリ配置を維持したまま、頻繁に使う処理をコンパイルします。
Rust の `build_tiered()` で取得した信号ハンドルは有効なままです。
単独実行では CLI が全ハンドルを所有するため、メモリ配置も切り替えられます。
`--jit whole-image` は単一のメモリ配置で設計全体をコンパイルします。
Rust では `direct_jit(true)` と `direct_jit(false)` に対応します。

両言語とも `--threads N`（1〜64、既定 1）でシミュレーションの並列度を指定します。
シミュレーションが 1 レーンでも、コンパイルには複数のコアを使えます。
Celox はプロセスが利用できる CPU 数に応じてコンパイルの並列度を決めます。
上限を設定する場合は `--compile-threads N` を指定してください。

`--unlimited` で実行ステップ数や tick 数の上限を解除します。

```sh
celox run test/Top.sv --top Top --backend tiered --threads 4
celox run --project /path/to/veryl-project --top smoke --backend tiered --threads 4
celox run test/Top.veryl --top Top --four-state
celox run --project /path/to/veryl-project --top smoke --report --unlimited
```

### 0.17.0 への更新

待機中のタスクとイベント制御の保存形式が変わりました。0.16.1 から更新するときは、
ネイティブイメージをソースから再生成し、チェックポイントを作り直してください。
保存済みの実行を再開するには、保存時と同じ Celox、ソース、オプションを使います。

### 状態ファイルの保存

SystemVerilog のテストベンチでは、実行中に[状態ファイル](checkpoints.md#状態ファイル)を保存できます。
全バックエンドで `celox state dump` と `celox state diff` を使って、実行ごとの違いやシミュレーター間の差を確認できます。

`--save-state-on SIGNAL`で数える信号（`tb.clk`のような階層パス、トップモジュール名は省略可）を指定し、
`--save-state-at N[,M...]`で保存するサイクル（1から数える）を指定します。
サイクルは、終了時に信号が1で、直前のタイムステップの終了時には1でなかったタイムステップです。
ファイル`<SIGNAL>-<N>.state`はそのタイムステップの全リージョンが終わった直後に書くので、ノンブロッキング代入の更新も含みます。
`--save-state-at-time T[,U...]`は時刻T以前の処理をすべて終え、Tを越えて進む前の状態を`time-<T>.state`に保存します（単位はデザインのグローバル時間精度）。
`--save-state-dir DIR`で出力先を指定します（既定はカレントディレクトリ）。
実行が指定のサイクルに達しなかった場合はエラーです。

```sh
celox run c906.v --top tb --save-state-on tb.clk --save-state-at 1000,2000 --save-state-dir states
```

Veryl用の`--report`は設定・コンパイル時間・実行時間・tiered昇格統計・結果を
機械可読な`CELOX_*`レコードとして標準出力に出します。通常実行では出しません。
Heliodorベンチも専用Celoxバイナリではなく、このCLIを呼びます。
`--report --backend tiered --require-compiled`では生成コードの実行を必須にできます。
通常の短いtiered実行はインタープリターのまま終了しても成功です。

`--project`は`celox.toml`のほか、Verylプロジェクトディレクトリや`Veryl.toml`を受け取ります。
`--source-file PATH`はプロジェクトからの相対パスでVerylソースを選択します（複数指定可）。
native用の`--build-cache-dir DIR`（または環境変数`CELOX_BUILD_CACHE_DIR`）はSystemVerilog・Veryl（`Veryl.toml`）・`celox vpi build`のコンパイルをキャッシュします。
`--no-build-cache`で環境変数経由のキャッシュを無効化でき、`--build-cache-max-size SIZE`（または`CELOX_BUILD_CACHE_MAX_SIZE`、例: `512M`、`2G`、`0`で無制限）でLRUによるサイズ上限を設定できます。
`--target-cpu native|portable|x86-64-v3`（または`CELOX_TARGET_CPU`）でx86-64ネイティブコードのISAプロファイルを選択でき、異なるCPUのCIランナー間でもキャッシュとネイティブイメージを共有できます。
`--compile-only --native-image-output FILE`でネイティブイメージを書き出し、
`--native-image-input FILE`でSystemVerilog・VerylともにHDLソースなしに実行できます。
`--dump-ir-dir DIR`でIRを保存し、`--dump-ir-and-run`でそのまま実行できます（Veryl testbench向け）。


## 複数ファイルのプロジェクトを管理する

共通の入力と名前付きターゲットを`celox.toml`に保存できます。

```toml
sources = ["rtl/pkg.sv"]
filelists = ["rtl/design.f"]
include_dirs = ["include"]
default_target = "smoke"

[defines]
SIMULATION = "1"

[diagnostics]
mixed_timescale = "warn"

[targets.smoke]
sources = ["test/Tb.sv"]
top = "Tb"
opt_level = "O1"
max_steps = 1000000

[targets.dut]
top = "Dut"
```

`run`と`vpi build`は同じソース一覧、includeディレクトリ、マクロ、topを読みます。

```sh
celox run --target smoke
celox vpi build --target dut -o build/dut-sim
celox run --project /path/to/celox.toml --target smoke
```

ソースや`-f`を指定しない場合、または`--target`を指定した場合は、現在のディレクトリから
親方向へ`celox.toml`を探索します。`--project FILE`で直接指定することもできます。
TOML内の相対パスは、ターゲット内も含めてTOMLのあるディレクトリを基準にします。
ソースや`-f`だけを指定した場合は、近くのTOMLを自動では読みません。

ターゲットはルート設定を継承します。ソースの順序は、ルートの`sources`、
ルートの`filelists`、ターゲットの`sources`、ターゲットの`filelists`、
CLIのソースと`-f`（引数に指定した順）の順です。各一覧内の順序を保持します。
includeディレクトリも同じ階層順で追加します。マクロは実行全体に適用し、
後の定義が優先されます。CLIの`-D`は最後に適用します。TOMLのマクロ値は文字列です。
設定されたマクロは各ソースに適用し、HDL内のマクロ定義は既存のファイル単位のスコープに従います。
`--top`は選択されたtopを上書きし、`run`の`-O`と`--max-steps`はターゲット・ルートの
実行設定を上書きします。VPIビルドは既存のforce対応コンパイル設定を使用します。

`--target`を省略すると、`default_target`、ルートの`top`、唯一のターゲットの順に選びます。
複数ターゲットがあり既定値もない場合は`--target`が必要です。
単独の`.veryl`エントリーファイルをプロジェクトに指定することもでき、
Veryl側のソース探索には引き続き`Veryl.toml`を使います。

コンパイル時の診断レベルは `[diagnostics]` で設定でき、`[targets.NAME.diagnostics]`、両コマンドの `--diagnostic CODE=allow|warn|error` の順に上書きできます。CLI オプションは繰り返し指定できます。緩和時の動作と使用例は [診断設定](./celox-toml.md#diagnostics) を参照してください。

### ファイル一覧を直接使う

```sh
celox run -f test/all.f --top Tb
celox vpi build -f rtl/design.f --top Dut -o build/dut-sim
```

`.f`には空白区切りのソースパスを記述し、別の一覧やプリプロセッサ設定も指定できます。

```text
# 相対パスはこのファイルの場所を基準にします。
../rtl/pkg.sv
-f ../rtl/design.f
+incdir+../include
+define+SIMULATION=1
"../test/with spaces/Tb.sv"
```

対応するオプションは`-f FILE`、`-I DIR`/`-IDIR`、
`-D NAME[=VALUE]`/`-DNAME[=VALUE]`、`+incdir+DIR[+DIR...]`、
`+define+NAME[=VALUE][+NAME[=VALUE]...]`です。値のないマクロは`1`になります。
パスには引用符やバックスラッシュのエスケープを使えます。
トークンの先頭にある`#`・`//`による行コメントと、`/* ... */`コメントに対応します。
ネストした一覧の相対パスは、それぞれの一覧があるディレクトリを基準にします。
環境変数・ワイルドカード・シェルの展開は行いません。
未対応オプション、未知のTOMLフィールド、一覧の循環参照はエラーにします。
CLIからも`-I`/`--include-dir`と`-D`/`--define`を直接指定できます。
include・マクロ指定にはSV入力が必要です。

## 設計をコンパイルする

Verylプロジェクト内のソースを1つ指定し、トップレベルモジュール名を渡します。

```sh
celox vpi build src/Top.veryl --top Top -o build/top-sim
```

Celoxはソースの位置から`Veryl.toml`を探し、プロジェクトのソースと依存関係を
まとめてコンパイルします。Verylプロジェクト外の単独ソースを指定した場合は、
そのファイルだけをコンパイルします。`-o`を省略した出力先は`celox.out`です。

SystemVerilogでは1つ以上の`.sv`ファイルをコンパイル順に指定します。

```sh
celox vpi build src/types.sv src/Child.sv src/Top.sv --top Top -o build/top-sim
```

Celoxが対応するSystemVerilogの範囲で、指定したファイルをコンパイルします。
package定義は利用側より先に指定してください。`Veryl.toml`や追加のSystemVerilog
ソースは自動探索しません。複数指定時はすべて`.sv`ファイルにする必要があります。
Verylではプロジェクトの入口となるファイルを1つ指定します。

### プロセスを含む設計

遅延やシステムタスクを含む`initial`ブロック、遅延やイベント制御を含む`always`
ブロック、`always #5 clk = ~clk`のようなクロック生成など、プロセスを含む
SystemVerilog設計は時間付きシミュレーションとしてコンパイルされます。生成した
実行ファイルはそのプロセスをcocotbと歩調を合わせて実行します。cocotbのタイマーと
設計の遅延は同じ時間軸を共有し、設計の`$display`/`$write`出力と`$finish`は
`celox run`と同様に動作します。プロセスを含まない設計は従来どおりコンパイル
されます。

1つのタイムステップの中で、cocotbが待つVPIコールバックは次の時点で実行されます。

| cocotbのトリガー(VPIコールバック) | 実行される時点 |
|---|---|
| `Timer`(`cbAfterDelay`)、`NextTimeStep`(`cbNextSimTime`) | タイムステップの開始時、設計のプロセスより前 |
| `RisingEdge`、`FallingEdge`、`Edge`(`cbValueChange`) | 値を変えた更新の直後。プロセスの実行、cocotbまたは設計が駆動するクロックのエッジ、フリップフロップの確定、ノンブロッキング更新、それらを読む組み合わせ回路の評価 |
| `ReadWrite`(`cbReadWriteSynch`) | タイムステップが落ち着いた後。ここでの書き込みは同じ時刻に再び落ち着かせます |
| `ReadOnly`(`cbReadOnlySynch`) | タイムステップの終わり。ここでの書き込みは拒否されます |

値の変化のコールバックは、変化のたびに、シミュレーションが先へ進む前に実行されます
(IEEE 1800-2023 38.36.1、4.10)。したがって、クロックやリセットのエッジは、cocotbと
設計のどちらが駆動しても、それが起動するフリップフロップの確定より前に通知されます。
レジスタの変化は、それを読む組み合わせ回路が追従する前に通知され、追従した変化も
続けて通知されます。変化は、それで起こされるプロセスが実行される前に通知されます。
パルスは、その更新が分かれていれば2つの変化として通知されます。別のプロセスでの
更新、遅延や`#0`をまたぐ更新、ノンブロッキング領域をまたぐ更新がそれにあたります。

ここではプロセスの1回の実行が1つの更新です。`x = 1; x = 0;`のように、プロセスが
中断するまでに続けて行う代入は、その実行が残した値で1回だけ通知されます。

cocotbからの書き込みは現在時刻のブロッキング代入です。タイムステップの領域の外、
たとえば`Timer`コールバックの中での読み出しは格納された値を返します。同じコール
バックでの書き込みから組み合わせ回路が導く値は、タイムステップが落ち着くまで
以前の値のままです。

実行ファイルには対話モードがないため、`$stop`は`vpiStop`と同様に実行を終了します。
一時停止への対応は[#1886](https://github.com/celox-sim/celox/issues/1886)で
扱っています。

## SystemVerilogのコンパイル単位

既定では、指定順のソース群を一つのコンパイル単位として処理します。
単位内のソース一覧に同じパスが複数回現れた場合は、最初の位置で一度だけ読み込みます。
`` `include `` は指定するたびにその位置で展開します。
ソースやヘッダーのマクロ定義、`undef、コンパイラ指令、コンパイル単位の宣言が
後続ファイルに引き継がれます。`--separate-units`、または `celox.toml` の
ルート・ターゲットに `single_unit = false` を指定すると、ファイルごとに分離します。
`--single-unit` はプロジェクトの分離設定を上書きします。
両方式は IEEE 1800-2023 3.12.1 に従いますが、仕様は既定方式を定めていません。
この設定は `run` と `vpi build` で使えます。Rust のソース一覧 API はファイル単位の
スコープを維持し、`celox_sv_analyzer::syntax::preprocess_sources` で単一単位の
前処理を明示できます。

SystemVerilog ソースと include ヘッダーでは、コメント中の非 UTF-8 バイトを
デフォルトで許容します。不正なバイトは空白に置き換え、正しい UTF-8 とソースの
バイト位置は保持します。文字列とコードには引き続き UTF-8 が必要です。
`--strict-source-encoding`、または `celox.toml` のルート・ターゲットに
`strict_source_encoding = true` を指定すると、ファイル全体に UTF-8 を要求します。

```sh
celox run -f rtlmeter.f --top tb --four-state
```

## cocotbを実行する

たとえば`test/test_top.py`にcocotbテストがある場合、そのモジュールをimportできる
状態で生成物を起動します。

```sh
PYTHONPATH=test build/top-sim --test-module test_top
```

生成された実行ファイルは自動的に次を行います。

- `python3`からcocotbのVPIアダプターとlibpythonを検出する
- コンパイル済みのトップレベル名をcocotbへ渡す
- `results.xml`を出力し、テスト失敗時は非ゼロで終了する

別のPython環境や結果ファイルを使う場合は明示できます。

```sh
build/top-sim \
  --test-module test_top \
  --python .venv/bin/python \
  --results-file build/results.xml
```

`--test-filter REGEX`で一致するテストに絞れます。cocotbの従来形式向けに
`--testcase NAME`も利用できます。`--vpi PATH`を指定するとVPIアダプターの自動検出を
上書きします。既存の自動化向けに、`PYGPI_PYTHON_BIN`、`LIBPYTHON_LOC`、
`CELOX_COCOTB_VPI`、`COCOTB_TEST_MODULES`、`COCOTB_TEST_FILTER`、
`COCOTB_RESULTS_FILE`も引き続き利用できます。

## 現在の互換範囲

cocotb 2.0 / 2.1 のモジュール・信号の探索、拡張識別子、スカラー・ベクター値、
packed bit handle、unpacked array の要素、real 値、string のバイト列に対応しています。
immediate deposit とゼロ遅延 inertial 更新を利用できます。packed 変数ではベクター全体の
force/release と、force 中のビットへの deposit に対応しています。string の force/release と
遅延 VPI 書き込みは未対応です。Start、ReadWrite、ReadOnly、NextTimeStep、Timer、
ValueChange、End の各コールバック領域に対応しています。

[upstream 回帰テストの実行手順](https://github.com/celox-sim/celox/tree/master/conformance/cocotb)から、
固定したバージョンの未改変 cocotb テストを生成バイナリで実行できます。
デフォルトの23構成で534件成功、upstream のスキップ5件を確認しています。
bridge スレッドからの時刻取得、force/release、2種類の inertial-write 設定を含みます。
残りの upstream グループと未対応項目は実行手順の一覧で追跡しています。
