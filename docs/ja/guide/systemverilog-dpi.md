---
outline: [2, 3]
---

# DPI-C のインポートとコールバック

ホスト環境の要件と状態の保存については [DPI-C の制限](./systemverilog-reference#dpi-c-imports) を参照してください。

## C コードのリンク {#linking}

`import "DPI-C"` で宣言した C 関数を呼べます。`celox run` は
`--dpi-lib PATH`（繰り返し可）と `celox.toml` の `dpi_libs` で指定した
共有ライブラリをリンクします。Rust API では、DPI-C 登録はビルダーのホスト API です。

```rust
extern "C" fn c_add(x: i32, y: i32) -> i32 { x.wrapping_add(y) }

// SAFETY: `c_add` and the functions of libmodel.so have the signatures
// their imports declare.
let mut sim = unsafe {
    Simulator::from_sv_sources(vec![(source, Path::new("top.sv"))], "Top")
        .dpi_function("c_add", c_add as *const ())
        .dpi_library("libmodel.so")
}
.build()?;
```

各 import は構築時に C 名でリンクします。`dpi_function` 登録を最初に探し、
次に `dpi_library` のライブラリを順に探します。解決できない名前は `Dpi` エラーで
構築に失敗します。C 関数と import の一致を Celox は検証できないため、両方とも
`unsafe` です。`allow_unlinked_dpi_for_elaboration()` は、実行しない elaboration のために
（他のツールと同様に C コードをリンクしない sv-tests ランナーの elaboration モード）、
未解決の import があっても設計を構築します。そうした import の呼び出しは、import 名と
C 本体なしで elaboration されたことを示す実行時エラーになります。
明示的に要求しない限り無効で、シミュレーションや他の構築ではエラーのままです。

POSIX 環境では、ソースファイルごとに `--dpi-source FILE` を指定できます。
たとえば `celox run top.sv --dpi-source model.c --dpi-source driver.cpp`
では C のコンパイルに `cc` を使い、C++ のコンパイルと最終リンクに
`c++` を使います。C++ の拡張子は `.cc`、`.cpp`、`.cxx`、`.C` に対応しています。
Celox は標準の型と API 用に `svdpi.h`、設計固有のコールバック宣言用に
`sv_dpi.h` を用意します。生成したヘッダーに宣言がない DPI 関数を
C++ で定義する場合は `extern "C"` を付けてください。

## 旧 DPI とバイナリ互換性 {#legacy}

SV3.1a 用の `import "DPI"` と `export "DPI"` では、旧形式の packed 配列の
受け渡しを利用できます（IEEE 1800-2023 H.14）。非推奨のため、宣言ごとに
警告が出ます。ハンドル `svBitPackedArrRef` と `svLogicPackedArrRef` と
その操作関数は `svdpi.h` にあります。配列の宣言に `SV_BIT_PACKED_ARRAY`
や `SV_LOGIC_PACKED_ARRAY` も使う場合は `svdpi_src.h` を取り込んでください。
同じ C シンボルの宣言には同じ形式を使ってください。`"DPI-C"` への移行時には
C コードの修正が必要になることがあります。

Linux の `celox run` では
`--dpi-lib` で指定した共有ライブラリもコールバックを利用できます。
glibc を使う Linux では、シミュレーションごとにコールバック用の共有ライブラリと
その依存先を別々のローダー名前空間に読み込みます。ほかの Linux 環境では、
同じコールバック用ライブラリを使うシミュレーションを別プロセスで実行してください。

SV3.1a の非推奨関数 `svPutPartSelectLogic` には 2 種類の ABI があります。
既定では Verilator の `svdpi.h` と同じく、第 2 引数に
`const svLogicVec32 *` を取ります。C11 と C++ では Celox のヘッダーを
使ってコンパイルすると、値を渡す呼び出しもこの ABI に変換されます。

IEEE 1800-2023 H.14.2 に従い第 2 引数を値で渡すコンパイル済みの
Linux モデルには、
`celox run top.sv --dpi-lib model.so --dpi-logic-part-select value`
を使います。Rust では `DpiSources::prepare_with_logic_part_select_abi` に
`DpiLogicPartSelectAbi::Value` を渡します。この指定は `--dpi-source` の
関数宣言にも反映されます。ABI が異なるとプロセスが異常終了する場合が
あるため、同じシミュレーション内のすべての呼び出し元で ABI を統一してください。
`svPutPartSelectBit` の第 2 引数は常に値渡しです。

## 型と呼び出し位置 {#signatures}

| 観点 | 対応範囲 |
| --- | --- |
| 宣言と呼び出し位置 | モジュール・interface・program・generate ブロック・package・`$unit` 内の関数 import。手続き文、継続代入、`always_comb`、サブルーチンからの呼び出し。位置指定・名前付き引数とデフォルト値 |
| interface 経由の呼び出し | インスタンス、interface ポート、virtual interface を通して import した関数を呼び出せます。modport を経由する場合は、その関数を modport の `import` に含めます |
| 関数の型 | `bit`、`logic`、整数型、`real`、`shortreal`、`chandle`、`string`、packed 配列、typedef、列挙型、packed 構造体・共用体、固定レイアウトの unpacked 構造体。戻り値は 35.5.5 の小さい型または `void` |
| 配列引数 | 固定長の unpacked 配列と open array（35.5.6.1）。入力には多次元配列から選んだ行や関数の戻り値などの配列式も渡せます。動的配列やキューでは 64 ビットを超える packed ベクターも扱えます |
| 非修飾名での呼び出し | モジュールやプログラムから上位インスタンスの DPI import を名前だけで呼び出せます。呼び出し元のローカル宣言とコンパイル単位のサブルーチンが優先されます（23.8.1）。`context` import は宣言先のインスタンスで実行されます |
| interface への書き込み | モジュールで export した関数・task は、modport を指定しないポート経由で interface のメンバに書き込めます。modport を指定した場合はその方向に従います |
| コールバック | `context` import から export された関数・task を呼び出せます。関数からの呼び出し先は関数に限ります。task は SV 側で時間の経過を待って C に戻れます |

## コールバックのスコープとタスク {#callbacks}

Rust の `dpi_library` はライブラリを直接ロードします。タスクや export した
SV コードの呼び出し、`svGetScope` などのスコープ操作を使う場合は、
プリプロセス済みの SV ソースを `DpiSources::prepare` に渡します。
このメソッドは SV ソースにラッパーを追加し、ネイティブコードをコンパイルします。
Linux では第 4 引数にコンパイル済みの共有ライブラリも指定できます。
変換後の SV ソースでビルダーを作り、`dpi_sources` で準備済みのモデルを渡します。

SystemVerilog の設計に対して `celox run --top Top -GN=3` を実行すると、
`N` を 3 に設定した `Top` 配下のインスタンスを使って C ヘッダーを生成します。
`--top` を繰り返すと複数のモジュールを選択できます。`--top Run:config` を指定すると、
構成で選択したトップとそのパラメータ値を使ってヘッダーを生成します。
トップが 1 つの場合は、`-G` で指定した値が優先されます。同じ C 関数を使う
インスタンス間では、シグネチャが一致している必要があります。

Rust では `DpiSources::prepare_with_options` とシミュレーションのビルダーに
同じトップ名とパラメータのリテラルを渡します。`tops` を空にすると
`DpiSources::prepare` と同様にすべてのトップが対象になります。

```rust
let options = celox::DpiSourceOptions {
    tops: vec!["Top".into()],
    parameters: [("N".into(), "3".into())].into(),
    ..Default::default()
};
let model = celox::DpiSources::prepare_with_options(
    &mut sources, &[model_c], &[], &[], &options,
)?;
let files = sources.iter().map(|(sv, path)| (sv.as_str(), path.as_path())).collect();
let builder = celox::Simulation::from_sv_sources(files, "Top").param_literal("N", "3");
// SAFETY: model_c は変換対象の SV 宣言と一致する信頼済みの C ソースです。
let mut sim = unsafe { builder.dpi_sources(&model)? }.build()?;
```

ビルダーごとにコールバック用のスコープを作成します。ファイル直下で宣言したタスク、
context import、export では、そのコンパイル単位の型と定数を使えます。
`svGetScopeFromName` で、登録済みの `$unit`、パッケージ、モジュール、
program、interface、generate ブロックを検索できます。通常の SystemVerilog 関数を
宣言した generate ブロックは、DPI の export がなくても、展開されたものを検索できます。
複数のファイルでコンパイル単位のスコープを登録した場合、入力ファイルの
0 始まりの番号 `i` を使って `$unit[i]` で検索します。
`svPutUserData` と `svGetUserData` で
スコープごとにデータを保存できます。

入れ子のモジュールで宣言したコールバックでは、親モジュールの定数と typedef を
使えます。Celox はインスタンスごとに型と値を解決します。たとえば、親が
`typedef bit [W-1:0] word_t;` と宣言した場合、子にも同名の `W` が
あっても、`word_t` の幅は親の `W` で決まります。同じ C 名を使う
インスタンス間では、コールバックのデータ配置が一致する必要があります。

interface 内の program からは、親の interface で import した関数やタスクを
名前で呼び出せます。別のモジュールや program からは階層名でインスタンスを
指定できます。たとえば `channel` が interface の配列で、
`$root.top.channel[1].query(17, result)` と呼び出すと、`context` タスク
`query` は `top.channel[1]` のスコープで実行されます。この間、
`svGetScope()` はその要素のハンドルを返すため、C からスコープを
切り替えずにこの要素の export を呼び出せます。

ポートのない入れ子のモジュールを明示的にインスタンス化していない場合、
宣言名がインスタンス名になります。たとえば `top.u` の中で宣言した `worker` の
スコープは `svGetScopeFromName("top.u.worker")` で取得できます。

エクスポートしたタスクから `disable top.worker` を実行すると、インポートを
呼び出した名前付きブロックを終了できます。C がエクスポート先からの復帰を
待つ間に、名前付きブロックの無効化、`disable fork`、`p.kill()` のいずれかで
呼び出し元が終了すると、待機中のインポートは内側の呼び出しから順に再開します。
エクスポート先から戻った時点で `svIsDisabledState()` を確認してください。
無効化された C タスクは 1 を返します。無効化された C 関数は戻る前に
`svAckDisabledState()` を呼びます。無効化後に別のエクスポートを呼んだり、
無効化を確認せずに戻ったりすると、シミュレーションはエラーで終了します（35.9）。

C に戻るときの値は `disable` の対象によって決まります。インポートしたタスクや
その呼び出し元が対象の場合、エクスポートしたタスクと `svIsDisabledState()` は
どちらも 1 を返します。エクスポートしたタスク自体が対象の場合は、どちらも
0 を返し、C 側から再び呼び出せます。`disable` は指定したインスタンスで
実行中の対象タスクのすべての呼び出しに作用します。C を経由する再帰呼び出しも
含みます。これらの呼び出しが `fork` で開始したプロセスは `join_none` の後でも
終了します。呼び出し元がタスクに入る前に開始したプロセスは実行を続けます。

正確な 64 ビットのティック数を取得するには、`t.type = sv_sim_time` に設定し、
`svGetTime(NULL, &t)` を呼び出して `t.high` と `t.low` を符号なしで連結します。
スコープを指定した場合はその時間単位に丸めた値が返ります。小数部を含む時刻は
`sv_scaled_real_time` を指定して `t.real` から取得できます。

## コールバックの引数と open array {#arguments}

コールバックではローカルやパッケージの typedef、列挙型、packed 構造体・共用体、
固定長配列を使えます。unpacked 構造体の typedef 名がエスケープなしで C と C++ の
両方で使え、他の宣言と衝突しない場合は、その名前を使います。無名の型、エスケープ付きの名前、
予約語、他の宣言と衝突する名前には C 名を生成します。
例えば C 名が `total` のコールバックの先頭引数で無名の unpacked 構造体を宣言すると、
C の型名は `celox_dpi_total_0_t` になります。番号は型を宣言した引数の位置を 0 から数えたものです。
SV の名前をそのまま使えないメンバーには、構造体の先頭から 0 始まりで数えた位置を
`N` として `celox_dpi_field_N` を使います。生成名が既存の名前と重なる場合は末尾に `_` を追加します。
`sv_dpi.h` に生成される C の型は、入れ子の構造体、文字列、packed ベクター、
固定長配列メンバに対応します。
例えば `item_t items[5:4]` の場合、SV の `items[4]` は C の `items[0]`、
SV の `items[5]` は C の `items[1]` に対応します。
各要素のサイズはパディングを含む `sizeof(item_t)` です。
同じ C 名の宣言では、型、引数の方向、配列の境界を一致させてください。

open array は import で使えます。`input` と `inout` には動的配列とキューを渡せます。
`int data[][5:3]` のように各行の長さが固定の多次元配列にも対応します。
`typedef int rows_t[][5:3];` と定義し、import の仮引数を `input rows_t data`
と書くこともできます。外側の次元には実引数の範囲を使い、各行には `[5:3]` を使います。

packed 次元の幅を省略するときは、スカラー型の別名も使えます。
たとえば `typedef logic sample_t;` と定義すると、import の仮引数
`inout sample_t [] a[]` に `logic [40:0] data[3:2]` を渡せます。
C 側で `svSize(a, 0)` は 41、`svSize(a, 1)` は 2 を返します。
別名の定義に別の packed 次元を含めることはできません。

整数、文字列、`real`、`shortreal` をメンバに持つ unpacked 構造体も要素にできます。
固定長配列メンバの要素には、整数、列挙型、packed 構造体、タグの有無を問わず packed 共用体、
`real`、`shortreal`、`string`、`chandle` を使えます。構造体を要素にする場合は、2 状態と 4 状態の整数、
`real`、`shortreal`、`chandle`、`string` を 1 つの構造体に混在させられます。
例えば、上記の `items[5:4]` の各要素に `string words[5:4]` がある場合、
SV の `items[5].words[4]` は C の `items[1].words[0]` に対応します。
コールバックでシミュレーション時刻が進んでも文字列は保持され、呼び出しから戻ったときに
更新したフィールドが書き戻されます。

クラスの unpacked 構造体型プロパティに含まれる固定長配列もインポート先で更新できます。
例えば、`logic [8:0] flags[-1:0]` と宣言したメンバ `h.item.flags` を
`inout logic [8:0] flags[]` に渡すと、C 側で取得できる範囲は −1 から 0 です。
コールバックで `h.item` の別のメンバを書き換えても、`flags` の書き戻し時にその変更は保持されます。


内側の次元の長さも動的に変更できます。
行ごとに長さが異なる場合、`svGetArrayPtr` は null、`svSizeOfArray` は 0 を返します。
`svGetArrElemPtr2` などに添字を渡して各要素にアクセスしてください。
指定した行の範囲外の添字には null を返します。

## 登録、スレッド、チェックポイント {#lifetime}

export はスコープ登録後に、例えば `initial` ブロックから呼び出します。
`svSetScope` でコールバック先のインスタンスを選択できます。例えばモジュールの
`context` import から、interface が export したタスクや generate ループの
特定の反復で export した関数を呼び出せます。`top.bank[1].bus` のように
展開後の階層名で検索し、呼び出し後は元のスコープに戻してください。
export 内では選択したインスタンスの変数を読み書きします。
`context` import 内で `svGetCallerInfo(&file, &line)` を呼ぶと 1 が返り、
SV の呼び出し元のファイル名と行番号を取得できます。`` `line `` 指令を反映し、
入れ子になった呼び出しではそれぞれの位置を返します。位置を取得できない場合は
両方の出力を変更せずに 0 を返します。

C タスクの中断中は同じホストスレッドでシミュレーションを実行・終了してください。
インポートがエクスポート先のタスクの完了を待つ間は、チェックポイントや
状態ファイルの保存と復元が `CheckpointError::ExternalSystemTasks` で失敗します。
インポートから戻った後は、メモリ上のチェックポイントに SV の状態を保存できます。
C のグローバル変数は保存されません。状態ファイルには、DPI コールバックの
呼び出しに使うオブジェクトを含め、有効なクラスハンドルを保存できません。
ネイティブの DPI-C インスタンスを組み込むと、`Differential` と `DifferentialRuns`
では本体のシミュレーションだけが動作します。比較用のシミュレーションでは C の
グローバル変数や中断中のコールバックを復元できないためです。比較を省略した理由は
`scheduler_stats().unchecked` で確認できます。

## C の呼び出し規約と配列の配置 {#array-layout}

浮動小数点や 17 個以上の引数を使う関数の呼び出しでは、シミュレータの構築時に
ホストの C コンパイラ（MSVC では `cl`、その他では `cc`）を使います。
Linux の共有ライブラリが標準の配列操作 API を参照する場合も `cc` が必要です。

固定長の unpacked 配列は各次元の添字が小さい順に C 配列に並びます。
固定長配列の要素には、2 状態と 4 状態の整数、浮動小数点数、文字列、`chandle` が
混在する unpacked 構造体も使えます。
要素型が等価なら、固定長の仮引数に動的配列やキューを渡せます。
`input` と `inout` では呼び出し時の要素数が仮引数の長さと一致する必要があります。
`output` は復帰時に配列全体を置き換えます。キューの上限を超える場合は
先頭から上限までの要素を残し、警告を出します。

open array は方向にかかわらず `svOpenArrayHandle` で渡します。
`svLeft`、`svRight`、`svSize` などの次元番号は、packed 部分が 0、
最も外側の unpacked 次元が 1 です。例えば `int a[3:1]` を
`input int a[]` に渡すと、`svLeft(a, 1)` は 3、`svRight(a, 1)` は 1 です。
`svGetArrElemPtr1(a, 1)` は先頭の要素を指します。

`int bank[2][5:3]` の `bank[i]` を渡すと、行の範囲 `[5:3]` を保持します。
`bank[i][5:4]` のようなスライスを渡すと、範囲は `[0:1]` になります。
書き戻しを伴う呼び出しでは添字を一度だけ評価し、呼び出しから戻るときに
その位置に結果を書き込みます。

unpacked 構造体の固定長配列にも同じ規則が適用されます。例えば
`item_t data[4:2]` のスライス `data[5 -: 3]` を `inout` のオープン配列に渡すと、
C 側の添字は 0、1、2 です。添字 0 は範囲外の `data[5]` に対応するため、
各メンバはデフォルト値になります。添字 1 と 2 の要素だけを、それぞれ
`data[4]` と `data[3]` に書き戻します。

固定長配列プロパティのスライスも渡せます。例えばクラスで `int data[2][6:3]`
と宣言した場合、`obj.data[row][start -: 2]` はオープン配列に 2 要素を渡します。
import したタスクは C の呼び出し前にオブジェクトと 2 つの添字を確定します。
タスクの中断中にコールバックがほかの要素を変更しても、スライスへの書き戻しで
その変更は失われません。

## 動的配列、キュー、スライス {#containers}

動的配列、キュー、連想配列に格納された固定長の行からもスライスを渡せます。
たとえば `int rows[][3:0]` の `rows[i][2:1]` を `inout int a[]` に渡すと、
C 側の添字 0 と 1 は選択した行の要素 2 と 1 にそれぞれ対応します。
`int rows[string][3:0]` の `rows[key][2:1]` も同様です。
コールバック中に添字やキーが変わっても元の行に書き戻します。

動的配列のスライスの要素数は一定です。たとえば `a[i +: 3]` は `i` が
負の場合も 3 要素を渡します。無効な添字からは要素型の既定値を読み取り、
書き戻すのは有効な添字の要素だけです。`a[3:1]` のように両端を定数で
指定すると、添字 3、2、1 の順に C 側に渡します。

`inout` 引数には `q[first:last]`、`q[base +: width]`、`q[base -: width]`
の形でキューの範囲を指定できます。`base` は一度だけ評価され、`width` には正の定数が必要です。
`+:` と `-:` のどちらでも、要素は添字の小さい順に C 側に渡されます。
たとえば `rows[i++][$-1:$]` では `i++` を一度だけ評価します。
2 つの `$` はどちらも、呼び出し前に選んだ同じキューの末尾の添字を表します。
範囲はキュー内に収まるように切り詰められます。開始位置が終了位置より大きい場合や、
境界の値に X または Z が含まれる場合は、C 側に空の配列を渡します。
復帰時には元の範囲に書き戻し、コールバック中に変更したほかの要素の値は保持します。
固定長の `output` の要素数は、上限のあるキューでもスライスの要素数と一致する必要があります。

スカラーの `output`・`inout` 引数はその C 型へのポインタ（`string` では
`const char *` へのポインタ）です。
関数に渡した string と packed 配列は関数が戻るまで有効で、関数が返す、または `output` に書く string は戻った時点でコピーします。
2値シミュレーションでは、関数が `logic` 引数に書いた不定ビットは 0 として読みます。
import を呼ぶ `always @*` ブロックは読み取り対象の変化時にのみ実行し（9.4.2.2）、
SystemVerilog 側の引数が変わらなければ C 関数の結果が変わっても再呼び出しされません。

## UVM 関数 {#uvm}

どのスコープでも、C 名とプロトタイプが UVM の関数に一致するインポートは、
ユーザーの C 実装よりも Celox の組み込み実装が優先されます。
`uvm_pkg` を含む同じスコープ内で、ほかの `context` インポートや
エクスポートにネイティブコードを使えます。
`uvm_re_*` は Rust の `regex` クレートを使うため、まれな構文で POSIX 拡張正規表現と異なります。
`uvm_dpi_get_next_arg_c` は `celox` と plusargs を返し、`uvm_dpi_get_tool_name_c` は `Celox` を返します。
`uvm_hdl_read` は階層名で整数信号を読み出せます。packed 配列のビット選択・部分選択にも対応します。
固定長の非パック配列では、たとえば `top.bank[6][0][7:4]` で
メモリの 1 要素から 4 ビットを読み出せます。
`uvm_hdl_check_path` はパスの有効性を確認し、
`uvm_hdl_signal_size` は選択した部分のビット幅を返します。
配列全体や部分配列を指定すると、残った最初の次元の要素数を返します。
パスが見つからなければ、どちらも 0 を返します。
その他の `uvm_hdl_*` と `uvm_polling_*` は利用不可を返します。
UVM 1.2 の `uvm_re_match`・`uvm_glob_to_re`・`uvm_dump_re_cache`・`uvm_dpi_regcomp`・`uvm_dpi_regexec`・`uvm_dpi_regfree` も提供します。
これらのレポート（`UVM/DPI/REGEX_INV`・`UVM/DPI/REGEX_MAX`・`UVM/DPI/REGCOMP` とキャッシュメッセージ）は
UVM の C ライブラリと同じく UVM パッケージがエクスポートする `m__uvm_report_dpi` を通して出すため UVM のレポートとして数えられ、
`invalid glob or regular expression` の後の理由は `regerror` ではなく `regex` クレートのものです。
