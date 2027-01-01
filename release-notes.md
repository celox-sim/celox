:robot: I have created a release *beep* *boop*
---


## 0.20.0 (2027-01-01)

## What's Changed
* chore(aplite): support extracting and benchmarking full MC archives and CNF directories by @tignear in https://github.com/celox-sim/celox/pull/6962
* refactor(runtime)!: make SignalRef an indirect SignalTable handle by @tignear in https://github.com/celox-sim/celox/pull/6949
* perf(native): add speculative per-object two-state tiered JIT for four-state simulation by @tignear in https://github.com/celox-sim/celox/pull/6950
* fix(aplite): preserve derived definitions across UniformCache hits by @tignear in https://github.com/celox-sim/celox/pull/6973
* test(aplite): add Verald-derived SV constraint survey benchmarks by @tignear in https://github.com/celox-sim/celox/pull/6974
* fix(deps): update dependency release-please to v17.13.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/6977
* perf(scheduler): guard terminating domains with a pre-NBA check for eval_apply by @tignear in https://github.com/celox-sim/celox/pull/6979
* ci: scope workflow lockfile verification and avoid API install rate limits by @tignear in https://github.com/celox-sim/celox/pull/6984
* perf(aplite): split small-domain projected bit-vector factors in UniformSampler by @tignear in https://github.com/celox-sim/celox/pull/6980
* perf(aplite): add order-ideal exact sampler for partial-order constraints by @tignear in https://github.com/celox-sim/celox/pull/6981
* perf(aplite): propagate unsigned bit-vector intervals before diagram construction by @tignear in https://github.com/celox-sim/celox/pull/6982
* perf(aplite): cluster coupled bit-vector inputs by word-level atoms by @tignear in https://github.com/celox-sim/celox/pull/6983
* perf(scheduler): vectorize four-state gated clock edge judging by @tignear in https://github.com/celox-sim/celox/pull/6989
* perf(x86): track known-zero masks lazily and enable mixed four-state ISel planners by @tignear in https://github.com/celox-sim/celox/pull/6990
* perf(sir-opt): unlock mixed four-state two-state passes and Tier 2 SIR pipeline by @tignear in https://github.com/celox-sim/celox/pull/6991
* perf(native): parallelize speculative two-state Tier 2 compilation and specialize post-merge IR by @tignear in https://github.com/celox-sim/celox/pull/6992
* chore(deps): update rust to v1.101.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/6915
* fix(sv): use package array bounds in foreach loops by @tignear in https://github.com/celox-sim/celox/pull/6995
* fix(sv): resolve bind actuals using port types and visible instances by @tignear in https://github.com/celox-sim/celox/pull/6996
* feat(dpi): resolve callback types and marshal nested structures by @tignear in https://github.com/celox-sim/celox/pull/5669
* feat(aplite): add bit-vector division/remainder and align SV uniform fast paths by @tignear in https://github.com/celox-sim/celox/pull/6997
* feat(sv): expose clocking blocks through virtual interface modports by @tignear in https://github.com/celox-sim/celox/pull/7006
* feat(dpi): pass arrays and queues of structures to open array imports by @tignear in https://github.com/celox-sim/celox/pull/5670
* feat(dpi): bind callbacks to interface and generate scopes by @tignear in https://github.com/celox-sim/celox/pull/5671
* feat(dpi): preserve floating-point fields in open arrays of records by @tignear in https://github.com/celox-sim/celox/pull/7001
* test(sv): check DPI argument type identity in generated scopes by @tignear in https://github.com/celox-sim/celox/pull/7002
* feat(sv): keep compilation-unit variables independent across files by @tignear in https://github.com/celox-sim/celox/pull/7007
* feat(dpi): bind tasks and callbacks in compilation units by @tignear in https://github.com/celox-sim/celox/pull/7003
* fix(dpi): bind Linux model calls to their own exported functions by @tignear in https://github.com/celox-sim/celox/pull/7010
* fix(dpi): preserve every simulation tick in svGetTime by @tignear in https://github.com/celox-sim/celox/pull/7011
* feat(dpi): route callbacks to selected interface and generate instances by @tignear in https://github.com/celox-sim/celox/pull/7012
* feat(sv): support untyped mailboxes with runtime message type checks by @tignear in https://github.com/celox-sim/celox/pull/7014
* feat(sv): carry wide packed values through typed mailboxes by @tignear in https://github.com/celox-sim/celox/pull/7035
* fix(dpi): find generated scopes with ordinary SV functions by @tignear in https://github.com/celox-sim/celox/pull/7013
* fix(sv): keep process temporaries out of tiered waveforms by @tignear in https://github.com/celox-sim/celox/pull/7005
* feat(sv): bind clockvars through interface ports and instances by @tignear in https://github.com/celox-sim/celox/pull/7009
* feat(sv): use clocking blocks in imported interface tasks by @tignear in https://github.com/celox-sim/celox/pull/7017
* fix(sv): resolve generated interface values in their declaring scopes by @tignear in https://github.com/celox-sim/celox/pull/7028
* feat(sv): assign explicit modport selections to virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/7032
* fix(sv): check virtual interface keys and dynamic indices by @tignear in https://github.com/celox-sim/celox/pull/7038
* feat(sv): support fixed array members in containers of structures by @tignear in https://github.com/celox-sim/celox/pull/7015
* feat(dpi): copy fixed array fields of records through open arrays by @tignear in https://github.com/celox-sim/celox/pull/7016
* feat(dpi): report the SystemVerilog call site in svGetCallerInfo by @tignear in https://github.com/celox-sim/celox/pull/7018
* fix(dpi): keep include and macro call locations through source rewriting by @tignear in https://github.com/celox-sim/celox/pull/7019
* fix(dpi): report bounds of empty and singleton dynamic arrays by @tignear in https://github.com/celox-sim/celox/pull/7022
* feat(dpi): pass dynamic arrays and queues of fixed rows to C by @tignear in https://github.com/celox-sim/celox/pull/7023
* feat(sv): select interface modports at port connections by @tignear in https://github.com/celox-sim/celox/pull/7027
* feat(sv): wait for cycles of the default clocking block by @tignear in https://github.com/celox-sim/celox/pull/7033
* feat(sv): schedule clocking drives with cycle delays by @tignear in https://github.com/celox-sim/celox/pull/7034
* fix(sv): observe virtual interface selections at blocking writes by @tignear in https://github.com/celox-sim/celox/pull/7041
* feat(dpi): support variable-length rows in multidimensional open arrays by @tignear in https://github.com/celox-sim/celox/pull/7024
* fix(dpi): keep inout array values across suspended imports by @tignear in https://github.com/celox-sim/celox/pull/7025
* fix(sv): keep module array types in virtual methods and DPI callbacks by @tignear in https://github.com/celox-sim/celox/pull/7026
* feat(dpi): accept dynamic arrays and queues for sized array formals by @tignear in https://github.com/celox-sim/celox/pull/7029
* feat(dpi): pass array expressions and selected rows to sized imports by @tignear in https://github.com/celox-sim/celox/pull/7030
* chore(deps): update rust crate thiserror to v2.0.22 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7045
* test(sv): drive serial frames through mailbox and clocking modport handles by @tignear in https://github.com/celox-sim/celox/pull/7052
* fix(sv): publish watched writes made inside function calls by @tignear in https://github.com/celox-sim/celox/pull/7042
* fix(sv): evaluate calls in procedural selects once per site by @tignear in https://github.com/celox-sim/celox/pull/7043
* feat(sv): support real, shortreal and chandle typed mailboxes by @tignear in https://github.com/celox-sim/celox/pull/7036
* fix(sv): check virtual interface types at mailbox calls by @tignear in https://github.com/celox-sim/celox/pull/7039
* fix(sv): wake level waits when mailbox contents change by @tignear in https://github.com/celox-sim/celox/pull/7047
* fix(sv): resolve time literals in type queries and constant expressions by @tignear in https://github.com/celox-sim/celox/pull/7053
* fix(sv): observe mailbox counts and process status through class properties by @tignear in https://github.com/celox-sim/celox/pull/7056
* fix(sv): observe event triggers throughout a wait predicate by @tignear in https://github.com/celox-sim/celox/pull/7059
* fix(sv): accept line directives inside expressions by @tignear in https://github.com/celox-sim/celox/pull/7067
* feat(dpi): share anonymous unpacked record types across callback adapters by @tignear in https://github.com/celox-sim/celox/pull/7068
* fix(dpi): keep scalar bit values canonical across C callbacks by @tignear in https://github.com/celox-sim/celox/pull/7069
* fix(dpi): resolve inherited types in task and context prototypes by @tignear in https://github.com/celox-sim/celox/pull/7070
* fix(dpi): preserve escaped identifiers in callback wrappers by @tignear in https://github.com/celox-sim/celox/pull/7071
* fix(sv): extend container values and indices using the source type by @tignear in https://github.com/celox-sim/celox/pull/7097
* fix(sv): keep mailbox destinations across scheduler promotion by @tignear in https://github.com/celox-sim/celox/pull/7098
* fix(sv): preserve element references when promoting suspended tasks by @tignear in https://github.com/celox-sim/celox/pull/7102
* fix(sv): wake level waits on aliased elements in direct execution by @tignear in https://github.com/celox-sim/celox/pull/7103
* docs: update derived_tick and FfEventVars docs after #6942 by @ds54e in https://github.com/celox-sim/celox/pull/7020
* chore(deps): update rust toolchain to 88bc42d by @renovate[bot] in https://github.com/celox-sim/celox/pull/7117
* chore(deps): update rust crate thiserror to v2.0.24 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7096
* feat(sv): support associative array elements as reference arguments by @tignear in https://github.com/celox-sim/celox/pull/7104
* fix(sv): bind mailbox receives to the original array element by @tignear in https://github.com/celox-sim/celox/pull/7105
* fix(sv): replace wide packed elements on mailbox receives by @tignear in https://github.com/celox-sim/celox/pull/7107
* feat(sv): receive mailbox messages into virtual interface variables by @tignear in https://github.com/celox-sim/celox/pull/7112
* fix(sv): resolve typeless mailboxes as type arguments by @tignear in https://github.com/celox-sim/celox/pull/7113
* fix(sv): preserve mailbox select indices across scheduler promotion by @tignear in https://github.com/celox-sim/celox/pull/7114
* feat(sv): receive mailbox messages into virtual array elements by @tignear in https://github.com/celox-sim/celox/pull/7115
* feat(sv): support fixed arrays of records in unpacked structs by @tignear in https://github.com/celox-sim/celox/pull/7072
* feat(sv): select fixed record arrays in dynamic arrays and queues by @tignear in https://github.com/celox-sim/celox/pull/7073
* feat(dpi): marshal fixed arrays of nested records with C padding by @tignear in https://github.com/celox-sim/celox/pull/7074
* fix(dpi): retain declared bounds for heap-backed fixed arrays by @tignear in https://github.com/celox-sim/celox/pull/7075
* feat(sv): preserve typed fields in fixed arrays of unpacked records by @tignear in https://github.com/celox-sim/celox/pull/7076
* feat(dpi): bind selected rows and computed values to open arrays by @tignear in https://github.com/celox-sim/celox/pull/7077
* feat(sv): support enum and packed aggregate arrays in unpacked records by @tignear in https://github.com/celox-sim/celox/pull/7078
* fix(dpi): capture writable array selections once for sized imports by @tignear in https://github.com/celox-sim/celox/pull/7079
* fix(sv): preserve row stride for dynamically selected unpacked slices by @tignear in https://github.com/celox-sim/celox/pull/7080
* fix(sv): keep real array payloads when passing arguments by value by @tignear in https://github.com/celox-sim/celox/pull/7082
* feat(sv): capture dynamic selects on clocking block drives by @tignear in https://github.com/celox-sim/celox/pull/7063
* fix(sv): resolve clocking outputs in their declaration scope by @tignear in https://github.com/celox-sim/celox/pull/7095
* feat(sv): connect clockvars to signals with different names by @tignear in https://github.com/celox-sim/celox/pull/7099
* fix(sv): preserve clockvar bounds in unevaluated queries by @tignear in https://github.com/celox-sim/celox/pull/7101
* feat(sv): sample clocking input expressions in their declaration scope by @tignear in https://github.com/celox-sim/celox/pull/7108
* fix(sv): separate clockvar names containing dollar signs by @tignear in https://github.com/celox-sim/celox/pull/7109
* fix(sv): resolve nested interface signals in clocking inputs by @tignear in https://github.com/celox-sim/celox/pull/7110
* fix(sv): preserve packed fields through virtual clocking modports by @tignear in https://github.com/celox-sim/celox/pull/7111
* feat(sv): drive clocking outputs on a specified clock edge by @tignear in https://github.com/celox-sim/celox/pull/7116
* feat(sv): sample clocking inputs at a preceding clock edge by @tignear in https://github.com/celox-sim/celox/pull/7118
* feat(sv): resolve clocking outputs on nets by @tignear in https://github.com/celox-sim/celox/pull/7119
* feat(sv): drive clocking outputs connected to slices and concatenations by @tignear in https://github.com/celox-sim/celox/pull/7125
* perf(x86): reuse comparison flags across byte stores and conditional moves by @adachi6k in https://github.com/celox-sim/celox/pull/7122
* perf(sir): evaluate repeated Boolean functions with word operations by @adachi6k in https://github.com/celox-sim/celox/pull/7123
* perf(sir): pack adjacent one-bit writes in native transitions by @adachi6k in https://github.com/celox-sim/celox/pull/7124
* feat(sv): keep floating-point arrays in unpacked record fields by @tignear in https://github.com/celox-sim/celox/pull/7081
* feat(dpi): bind array members of selected records to imports by @tignear in https://github.com/celox-sim/celox/pull/7083
* feat(dpi): preserve string array fields in unpacked records by @tignear in https://github.com/celox-sim/celox/pull/7084
* test(dpi): cover scalar and vector accessors at each array rank by @tignear in https://github.com/celox-sim/celox/pull/7085
* fix(sv): preserve high impedance when selecting bits at run time by @tignear in https://github.com/celox-sim/celox/pull/7086
* fix(sv): preserve array rows when selecting and copying record fields by @tignear in https://github.com/celox-sim/celox/pull/7087
* fix(sv): preserve signed bounds when resolving array types by @tignear in https://github.com/celox-sim/celox/pull/7088
* feat(dpi): pass selected rows and slices of array fields to imports by @tignear in https://github.com/celox-sim/celox/pull/7089
* fix(dpi): unwind suspended imports when their SV process is disabled by @tignear in https://github.com/celox-sim/celox/pull/7090
* feat(dpi): compile C++ models alongside C sources by @tignear in https://github.com/celox-sim/celox/pull/7091
* fix(sv): bind process handles and handle arrays in module overrides by @tignear in https://github.com/celox-sim/celox/pull/7092
* fix(sv): allow subroutines to disable named blocks in their module by @tignear in https://github.com/celox-sim/celox/pull/7093
* fix(dpi): preserve caller locations after anonymous export formals by @tignear in https://github.com/celox-sim/celox/pull/7094
* refactor(x86): make predicate widths explicit and verify emitted selects by @tignear in https://github.com/celox-sim/celox/pull/7149
* refactor(x86): track physical register and flag facts during emission by @tignear in https://github.com/celox-sim/celox/pull/7150
* feat(sv): drive net slices through clocking outputs and modports by @tignear in https://github.com/celox-sim/celox/pull/7155
* fix(sv): bind anonymous enum members in procedural scopes by @tignear in https://github.com/celox-sim/celox/pull/7159
* perf(x86): reuse ZF across independent moves and conditional selects by @adachi6k in https://github.com/celox-sim/celox/pull/7133
* fix(sv): preserve unpacked array slice bounds in dimension queries by @tignear in https://github.com/celox-sim/celox/pull/7193
* fix(sv): preserve negative bounds on packed clocking expressions by @tignear in https://github.com/celox-sim/celox/pull/7158
* fix(sv): keep declared ranges on selects of known values by @tignear in https://github.com/celox-sim/celox/pull/7195
* feat(sv): bind type references in typedef declarations by @tignear in https://github.com/celox-sim/celox/pull/7194
* fix(sv): preserve real and string values in synchronous drives by @tignear in https://github.com/celox-sim/celox/pull/7196
* fix(sv): keep object handles live in pending clocking drives by @tignear in https://github.com/celox-sim/celox/pull/7197
* fix(sv): sample strings and class handles at the start of a time slot by @tignear in https://github.com/celox-sim/celox/pull/7198
* fix(sv): retain past strings and class handles across clock ticks by @tignear in https://github.com/celox-sim/celox/pull/7199
* fix(sv): resolve string methods and byte selects on clocking inputs by @tignear in https://github.com/celox-sim/celox/pull/7200
* fix(sv): drive nested interface variables through clocking modports by @tignear in https://github.com/celox-sim/celox/pull/7209
* feat(sv): resolve clocking outputs on hierarchical nets by @tignear in https://github.com/celox-sim/celox/pull/7210
* fix(sv): sample clockvars at their clocking block event by @tignear in https://github.com/celox-sim/celox/pull/7211
* fix(sv): replace mailbox destination fields without changing record copies by @tignear in https://github.com/celox-sim/celox/pull/7214
* feat(sv): construct interface members during static initialization by @tignear in https://github.com/celox-sim/celox/pull/7215
* perf(x86): omit MOVZX after SETcc when the upper bits are already zero by @adachi6k in https://github.com/celox-sim/celox/pull/7132
* chore(deps): update rust toolchain to 571aca6 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7223
* feat(sv)!: disable all active invocations from inside a task by @tignear in https://github.com/celox-sim/celox/pull/7161
* feat(sv)!: evaluate a tagged record receiver once by @tignear in https://github.com/celox-sim/celox/pull/7162
* fix(sv): keep the declared width of a popped record in type queries by @tignear in https://github.com/celox-sim/celox/pull/7163
* fix(dpi): capture scalar output selections once across callbacks by @tignear in https://github.com/celox-sim/celox/pull/7164
* fix(runtime)!: preserve pending block disables in saved activations by @tignear in https://github.com/celox-sim/celox/pull/7165
* fix(dpi): protect suspended imports across checkpoint operations by @tignear in https://github.com/celox-sim/celox/pull/7166
* fix(dpi): disable all active task imports from SV subroutines by @tignear in https://github.com/celox-sim/celox/pull/7167
* fix(dpi): let C continue after an exported task is disabled by @tignear in https://github.com/celox-sim/celox/pull/7168
* fix(dpi): honor the selected export instance when disabling tasks by @tignear in https://github.com/celox-sim/celox/pull/7169
* fix(dpi): unwind reentrant task calls and their forked descendants by @tignear in https://github.com/celox-sim/celox/pull/7170
* feat(dpi): sample pure imports in concurrent assertions by @tignear in https://github.com/celox-sim/celox/pull/7171
* feat(dpi): provide the SV3.1a packed array accessors by @tignear in https://github.com/celox-sim/celox/pull/7172
* feat(sv)!: accept legacy DPI declarations with a deprecation warning by @tignear in https://github.com/celox-sim/celox/pull/7173
* fix(dpi): keep UVM builtins and user callbacks in the same scope by @tignear in https://github.com/celox-sim/celox/pull/7174
* feat(dpi): implement UVM HDL path and signal size queries by @tignear in https://github.com/celox-sim/celox/pull/7175
* fix(sv): preserve a short-circuit condition across operand calls by @tignear in https://github.com/celox-sim/celox/pull/7176
* feat(dpi): read unpacked memory elements through UVM HDL paths by @tignear in https://github.com/celox-sim/celox/pull/7177
* fix(sv): track writes through conditional calls in always_comb by @tignear in https://github.com/celox-sim/celox/pull/7178
* fix(dpi): match escaped and plain subroutine names in callback scopes by @tignear in https://github.com/celox-sim/celox/pull/7179
* fix(dpi): include typedef dimensions in forwarded open arrays by @tignear in https://github.com/celox-sim/celox/pull/7180
* feat(dpi): bind open dimensions declared through array typedefs by @tignear in https://github.com/celox-sim/celox/pull/7181
* feat(sv): compare real fields in unpacked structures by numeric value by @tignear in https://github.com/celox-sim/celox/pull/7182
* feat(sv): compare real and four-state members of record arrays and queues by @tignear in https://github.com/celox-sim/celox/pull/7183
* perf(wasm): generate wide logical shifts in logarithmic stages by @tignear in https://github.com/celox-sim/celox/pull/7184
* fix(wasm): preserve unaligned fields on dynamic stores by @tignear in https://github.com/celox-sim/celox/pull/7185
* feat(dpi): preserve typed fields in nested arrays of unpacked records by @tignear in https://github.com/celox-sim/celox/pull/7186
* fix(dpi): disambiguate record and member names in generated headers by @tignear in https://github.com/celox-sim/celox/pull/7187
* fix(dpi): keep public callback names distinct from adapter internals by @tignear in https://github.com/celox-sim/celox/pull/7188
* refactor(runtime): locate heap roots at bit offsets by @tignear in https://github.com/celox-sim/celox/pull/7189
* feat(runtime)!: track embedded string handles in state and suspended calls by @tignear in https://github.com/celox-sim/celox/pull/7190
* feat(dpi): pass string members through nested record arrays and callbacks by @tignear in https://github.com/celox-sim/celox/pull/7191
* fix(dpi): copy whole record elements back to selected array properties by @tignear in https://github.com/celox-sim/celox/pull/7202
* fix(dpi): capture a record property's receiver across callbacks by @tignear in https://github.com/celox-sim/celox/pull/7203
* fix(dpi): retain each string in array fields of class records by @tignear in https://github.com/celox-sim/celox/pull/7204
* fix(dpi): write selected string properties back after callbacks by @tignear in https://github.com/celox-sim/celox/pull/7205
* fix(sv): preserve record member types and evaluate output receivers once by @tignear in https://github.com/celox-sim/celox/pull/7206
* fix(dpi): copy nested arrays of records through class properties by @tignear in https://github.com/celox-sim/celox/pull/7207
* fix(dpi): pass fixed integer array fields from class records by @tignear in https://github.com/celox-sim/celox/pull/7208
* fix(dpi): write array slices back to fields of class records by @tignear in https://github.com/celox-sim/celox/pull/7212
* fix(dpi): allow open arrays of chandles through direct and context imports by @tignear in https://github.com/celox-sim/celox/pull/7213
* feat(sv): support variable-position slices of fixed unpacked arrays by @tignear in https://github.com/celox-sim/celox/pull/7216
* fix(sv): read interface variables through input modports by reference by @tignear in https://github.com/celox-sim/celox/pull/7234
* chore(deps): update mbx to 2.6.0 by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/7243
* feat(dpi): pass fixed array property slices through subroutine calls by @tignear in https://github.com/celox-sim/celox/pull/7250
* fix(sv): retain types used by virtual interface subroutines by @tignear in https://github.com/celox-sim/celox/pull/7251
* fix(dpi): copy reversed unpacked array slices in element order by @tignear in https://github.com/celox-sim/celox/pull/7252
* feat(sv): sample and drive fixed arrays through clocking blocks by @tignear in https://github.com/celox-sim/celox/pull/7258
* fix(x86): resolve copy chains independently of MIR block order by @tignear in https://github.com/celox-sim/celox/pull/7255
* fix(x86): avoid underflow when folding a guarded bit scan on zero by @tignear in https://github.com/celox-sim/celox/pull/7256
* fix(x86): skip MIR rewrites when no helper register is available by @tignear in https://github.com/celox-sim/celox/pull/7257
* feat(dpi): pass slices of fixed rows selected from containers by @tignear in https://github.com/celox-sim/celox/pull/7262
* chore(deps): update rust toolchain to v1.101.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7263
* feat(dpi): write queue slice results back to the selected range by @tignear in https://github.com/celox-sim/celox/pull/7264
* fix(sv): preserve unpacked array slices in type and clocking expressions by @tignear in https://github.com/celox-sim/celox/pull/7265
* fix(sir): resolve each four-state operand before logical AND by @tignear in https://github.com/celox-sim/celox/pull/7268
* fix(sir): bound register storage by the number of declarations by @tignear in https://github.com/celox-sim/celox/pull/7269
* fix(sir-opt): preserve observations when scheduling and coalescing stores by @tignear in https://github.com/celox-sim/celox/pull/7270
* fix(sv): keep sampled history stable across ticks in one time step by @tignear in https://github.com/celox-sim/celox/pull/7275
* fix(sir-opt): preserve value and mask planes in load forwarding by @tignear in https://github.com/celox-sim/celox/pull/7278
* fix(sir): track implicit reads by triggers and captures by @tignear in https://github.com/celox-sim/celox/pull/7279
* fix(sir-opt): require coverage before redirecting working stores by @tignear in https://github.com/celox-sim/celox/pull/7280
* feat(dpi)!: pass indexed queue slices through imported calls by @tignear in https://github.com/celox-sim/celox/pull/7273
* feat(dpi)!: pass fixed-width slices of dynamic arrays to imports by @tignear in https://github.com/celox-sim/celox/pull/7276
* fix(sv): infer sampled history on clocking blocks and named events by @tignear in https://github.com/celox-sim/celox/pull/7285
* fix(dpi): preserve packed vectors with nonzero lower bounds by @tignear in https://github.com/celox-sim/celox/pull/7286
* fix(sv): resolve queue end indices in output arguments and type queries by @tignear in https://github.com/celox-sim/celox/pull/7287
* fix(sv): infer history clocks before lowering procedural assertions by @tignear in https://github.com/celox-sim/celox/pull/7289
* feat(dpi): support precompiled by-value logic part selects by @tignear in https://github.com/celox-sim/celox/pull/7292
* fix(sv): infer history from a virtual clocking modport by @tignear in https://github.com/celox-sim/celox/pull/7293
* fix(sv): load packages referenced by class member types by @tignear in https://github.com/celox-sim/celox/pull/7295
* feat(dpi): allow scalar typedefs on open packed arguments by @tignear in https://github.com/celox-sim/celox/pull/7296
* fix(sv): sample history on the clock of each subsequence by @tignear in https://github.com/celox-sim/celox/pull/7298
* feat(dpi)!: preserve computed array ranges on open inputs by @tignear in https://github.com/celox-sim/celox/pull/7301
* feat(dpi): copy out positional array patterns through imports by @tignear in https://github.com/celox-sim/celox/pull/7302
* fix(sv): follow clocking modports and named events across subsequences by @tignear in https://github.com/celox-sim/celox/pull/7305
* feat(dpi): copy out array patterns through properties and container elements by @tignear in https://github.com/celox-sim/celox/pull/7306
* fix(sv): share static subroutine storage across interface ports by @tignear in https://github.com/celox-sim/celox/pull/7309
* feat(sv)!: reuse the selected queue for $ in slice bounds by @tignear in https://github.com/celox-sim/celox/pull/7310
* feat(sv)!: evaluate a queue receiver once for a last-element index by @tignear in https://github.com/celox-sim/celox/pull/7311
* fix(sv): bind virtual interface calls to the instance's static storage by @tignear in https://github.com/celox-sim/celox/pull/7314
* feat(sv): allow operators on the last queue index by @tignear in https://github.com/celox-sim/celox/pull/7315
* fix(sv): keep package locals and callback targets in hierarchical calls by @tignear in https://github.com/celox-sim/celox/pull/7318
* fix(sv): bind method input patterns to their formal types by @tignear in https://github.com/celox-sim/celox/pull/7317
* feat(sv)!: resolve DPI imports through module and interface instances by @tignear in https://github.com/celox-sim/celox/pull/7319
* fix(sv): keep interface calls in their declaring compilation unit by @tignear in https://github.com/celox-sim/celox/pull/7323
* fix(sv)!: merge ambiguous fixed array choices by element by @tignear in https://github.com/celox-sim/celox/pull/7324
* fix(dpi): preserve open array bounds through conditional arguments by @tignear in https://github.com/celox-sim/celox/pull/7325
* chore(deps): update dependency vite to v8.4.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7327
* fix(sv): resolve interface argument directions in generate scopes by @tignear in https://github.com/celox-sim/celox/pull/7328
* fix(sv): bind DPI imports in their generate block by @tignear in https://github.com/celox-sim/celox/pull/7331
* fix(dpi): distinguish escaped instance names from array indices by @tignear in https://github.com/celox-sim/celox/pull/7332
* chore(deps): update rust toolchain to 59def1d by @renovate[bot] in https://github.com/celox-sim/celox/pull/7333
* fix(sv)!: retain DPI wrapper arguments across instance boundaries by @tignear in https://github.com/celox-sim/celox/pull/7339
* fix(sv): infer a history clock alongside an asynchronous reset by @tignear in https://github.com/celox-sim/celox/pull/7337
* fix(sv): resolve calls to generated subroutines in another instance by @tignear in https://github.com/celox-sim/celox/pull/7340
* fix(sv): keep the history clock when lowering edges to a wait by @tignear in https://github.com/celox-sim/celox/pull/7344
* feat(sv): call DPI imports through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/7345
* chore(deps): update rust crate cc to v1.16.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7343
* fix(sv): preserve virtual interface identity through memberless ports by @tignear in https://github.com/celox-sim/celox/pull/7346
* fix(sv): retain virtual interface identity across array ports by @tignear in https://github.com/celox-sim/celox/pull/7352
* chore(deps): update the sv-tests revision by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/7349
* feat(sv): bind enum and unpacked array typedefs in interfaces by @tignear in https://github.com/celox-sim/celox/pull/7354
* test(bench): add an opt-in SIR-to-C reference for single-clock benchmarks by @adachi6k in https://github.com/celox-sim/celox/pull/7277
* fix(sv): distinguish clock references from other member accesses by @tignear in https://github.com/celox-sim/celox/pull/7353
* fix(dpi): write output arguments through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/7359
* fix(dpi): bind interface members in exported subroutines by @tignear in https://github.com/celox-sim/celox/pull/7360
* fix(sv): infer sampled history clocks from packed selections by @tignear in https://github.com/celox-sim/celox/pull/7363
* fix(sv): bind virtual interface function queries in packages by @tignear in https://github.com/celox-sim/celox/pull/7364
* fix(sv): use function result declarations for $typename by @tignear in https://github.com/celox-sim/celox/pull/7365
* fix(sv): resolve unqualified calls in enclosing instances by @tignear in https://github.com/celox-sim/celox/pull/7370
* fix(sv): preserve initialized interface variables across port views by @tignear in https://github.com/celox-sim/celox/pull/7369
* fix(sv): keep nested module ports out of the parent header by @tignear in https://github.com/celox-sim/celox/pull/7371
* fix(dpi): avoid user identifiers in generated SV wrappers by @tignear in https://github.com/celox-sim/celox/pull/7374
* fix(sv): specialize upward calls by their enclosing instance by @tignear in https://github.com/celox-sim/celox/pull/7375
* fix(sv): resolve upward calls in enclosing generate blocks by @tignear in https://github.com/celox-sim/celox/pull/7378
* fix(sv): distinguish indexed clock terms in procedural history by @tignear in https://github.com/celox-sim/celox/pull/7376
* fix(sv): bind calls in interfaces to their enclosing instances by @tignear in https://github.com/celox-sim/celox/pull/7379
* chore(deps): update rust crate prettyplease to v0.3.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7380
* fix(sv): preserve structure members across interface port bindings by @tignear in https://github.com/celox-sim/celox/pull/7384
* chore(deps): update rust crate proc-macro2 to v1.0.108 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7389
* fix(dpi): avoid linkage collisions with private runtime functions by @tignear in https://github.com/celox-sim/celox/pull/7386
* fix(dpi): preserve enum results and resolve generated enum members by @tignear in https://github.com/celox-sim/celox/pull/7387
* fix(sv): reject writes to const variables and mailbox destinations by @tignear in https://github.com/celox-sim/celox/pull/7392
* docs(sv): distinguish partial language support from missing features by @tignear in https://github.com/celox-sim/celox/pull/7396
* fix(sv): compare case inside selectors with collection elements by @tignear in https://github.com/celox-sim/celox/pull/7398
* fix(dpi): share inline enum types with callback adapters by @tignear in https://github.com/celox-sim/celox/pull/7393
* fix(dpi): check enum declarations when comparing linkage signatures by @tignear in https://github.com/celox-sim/celox/pull/7394
* feat(sv): check hold, recovery and removal timing windows by @tignear in https://github.com/celox-sim/celox/pull/7402
* fix(dpi): resolve type references in the declaring scope by @tignear in https://github.com/celox-sim/celox/pull/7403
* feat(sv): read enum constants through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/7404
* docs(sv): show clocking modport and mailbox behavior by @tignear in https://github.com/celox-sim/celox/pull/7407
* fix(sv): declare enumerators from inline function results by @tignear in https://github.com/celox-sim/celox/pull/7409
* fix(sv): bind hierarchical calls within a shared specialization by @tignear in https://github.com/celox-sim/celox/pull/7410
* feat(sv): honor single module path pulse limits by @tignear in https://github.com/celox-sim/celox/pull/7411
* fix(sv): preserve const on hierarchical references by @tignear in https://github.com/celox-sim/celox/pull/7416
* feat(sv): support negative module instance indices in DPI scopes by @tignear in https://github.com/celox-sim/celox/pull/7414
* fix(sv): infer writes made through instance-qualified callback helpers by @tignear in https://github.com/celox-sim/celox/pull/7415
* fix(sv): bind rooted names on their first use as update targets by @tignear in https://github.com/celox-sim/celox/pull/7418
* chore(deps): update rust crate proc-macro2 to v1.0.109 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7419
* fix(sv): bind hierarchical mailbox arguments before checking types by @tignear in https://github.com/celox-sim/celox/pull/7424
* fix(sv): compare inside operands at their SystemVerilog types by @tignear in https://github.com/celox-sim/celox/pull/7427
* fix(dpi): distinguish escaped scope names from instance indices by @tignear in https://github.com/celox-sim/celox/pull/7422
* fix(sv): resolve sibling calls from the enclosing generate block by @tignear in https://github.com/celox-sim/celox/pull/7423
* fix(sv): preserve unpacked structures through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/7432
* fix(sv): compare complete records in ambiguous conditionals by @tignear in https://github.com/celox-sim/celox/pull/7430
* fix(sv): initialize structure members on subroutine interfaces by @tignear in https://github.com/celox-sim/celox/pull/7431
* chore(deps): update rust toolchain to 1f26bb4 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7435
* chore(deps): update dependency @tybys/wasm-util to v0.11.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7439
* fix(sv)!: compare mixed structure values in ambiguous conditionals by @tignear in https://github.com/celox-sim/celox/pull/7437
* fix(dpi): bind array parameters before specializing callbacks by @tignear in https://github.com/celox-sim/celox/pull/7438
* perf(sir): pack guarded dynamic bit selects with unsigned bounds checks by @adachi6k in https://github.com/celox-sim/celox/pull/7401
* fix(sv): bind virtual interface fields as mailbox destinations by @tignear in https://github.com/celox-sim/celox/pull/7436
* fix(sv): update string characters through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/7445
* fix(sv): preserve array parameter shapes and values during elaboration by @tignear in https://github.com/celox-sim/celox/pull/7446
* fix(dpi): register callbacks in nested modules and programs by @tignear in https://github.com/celox-sim/celox/pull/7447
* docs(sv): separate monitoring, display and optional system tasks by @tignear in https://github.com/celox-sim/celox/pull/7450
* fix(sv): fold ambiguous array parameters by element by @tignear in https://github.com/celox-sim/celox/pull/7452
* fix(sv): specialize nested modules with their enclosing constants and types by @tignear in https://github.com/celox-sim/celox/pull/7453
* feat(sv): alias variables through interface ref ports by @tignear in https://github.com/celox-sim/celox/pull/7454
* docs(sv): separate language errors from implementation limits by @tignear in https://github.com/celox-sim/celox/pull/7459
* fix(dpi): resolve nested callbacks in their enclosing specializations by @tignear in https://github.com/celox-sim/celox/pull/7456
* fix(sv): distinguish same-named modules in different lexical parents by @tignear in https://github.com/celox-sim/celox/pull/7457
* fix(sv): preserve fixed array casts in DPI calls and parameters by @tignear in https://github.com/celox-sim/celox/pull/7463
* fix(sv)!: initialize record members in arrays and queues by @tignear in https://github.com/celox-sim/celox/pull/7464
* feat(sv)!: warn on const ref module and program ports by @tignear in https://github.com/celox-sim/celox/pull/7462
* fix(sv): retain packed tagged unions in fixed array fields by @tignear in https://github.com/celox-sim/celox/pull/7468
* fix(sv): connect fixed arrays of records through module ports by @tignear in https://github.com/celox-sim/celox/pull/7469
* feat(sv)!: expand constrained randomization expressions, wide fields, and scope enum solving by @tignear in https://github.com/celox-sim/celox/pull/6998
* docs(sv): update SystemVerilog randomization reference by @tignear in https://github.com/celox-sim/celox/pull/6999
* docs(sv): distinguish process and type rules from implementation limits by @tignear in https://github.com/celox-sim/celox/pull/7476
* fix(dpi): preserve records in slices of fixed unpacked arrays by @tignear in https://github.com/celox-sim/celox/pull/7473
* fix(sv): clip constant unpacked slices to the selected row by @tignear in https://github.com/celox-sim/celox/pull/7474
* chore(deps): update rust crate proc-macro2 to v1.0.112 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7470
* feat(sv): share variables through ref modports by @tignear in https://github.com/celox-sim/celox/pull/7478
* perf(scheduler): reuse eager settles on simple single-clock schedules by @adachi6k in https://github.com/celox-sim/celox/pull/7466
* chore(deps): update dependency @biomejs/biome to v2.6.12 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7485
* fix(sv): distribute unpacked rows across module instances by @tignear in https://github.com/celox-sim/celox/pull/7480
* fix(sv): connect stored rows of record arrays to module ports by @tignear in https://github.com/celox-sim/celox/pull/7481
* fix(sv): preserve handle types in virtual interface structures by @tignear in https://github.com/celox-sim/celox/pull/7487
* fix(sv): resolve record array elements inside generate blocks by @tignear in https://github.com/celox-sim/celox/pull/7490
* fix(dpi): preserve record defaults in fixed array members by @tignear in https://github.com/celox-sim/celox/pull/7491
* feat(sv): sample unpacked structures in clocking inputs by @tignear in https://github.com/celox-sim/celox/pull/7492
* fix(native): tighten native packing soundness guards by @tignear in https://github.com/celox-sim/celox/pull/7495
* perf(native): enable native bit-pack and word-pack by default by @tignear in https://github.com/celox-sim/celox/pull/7496
* perf(scheduler): omit redundant eager settles on settle-before-write schedules by @tignear in https://github.com/celox-sim/celox/pull/7497
* perf(native): reuse word-pack bits and run fixed-point compaction by @tignear in https://github.com/celox-sim/celox/pull/7498
* feat(cli): add checksum-verified CLI install script by @tignear in https://github.com/celox-sim/celox/pull/7506
* feat(playground): add URL sharing and example deep links by @tignear in https://github.com/celox-sim/celox/pull/7507
* feat(cli): infer sole top-level module when --top is omitted by @tignear in https://github.com/celox-sim/celox/pull/7505
* chore(pkg): improve crates.io and npm metadata and package READMEs by @tignear in https://github.com/celox-sim/celox/pull/7508
* docs: refresh README and EN/JA onboarding guides by @tignear in https://github.com/celox-sim/celox/pull/7509
* feat(sv): support constant functions, packed selects, and generate names by @tignear in https://github.com/celox-sim/celox/pull/7517
* chore(deps): update rust toolchain to dc0ed2f by @renovate[bot] in https://github.com/celox-sim/celox/pull/7525
* perf(heap): use paged integer associative maps and inline lookup slots by @tignear in https://github.com/celox-sim/celox/pull/7499
* perf(x86): add OrStore folding, extend known-byte facts, and fold shifts by @tignear in https://github.com/celox-sim/celox/pull/7500
* perf(x86): fold non-adjacent and chained OrStore and propagate load/concat known bits by @tignear in https://github.com/celox-sim/celox/pull/7503
* perf(settle): if-convert small settle flag marks into branchless OR-stores by @tignear in https://github.com/celox-sim/celox/pull/7504
* perf(native): deduplicate serial FF scheduler callees and strip shadow commits by @tignear in https://github.com/celox-sim/celox/pull/7510
* perf(x86): copy whole non-power-of-two packed scalar commits without RMW by @tignear in https://github.com/celox-sim/celox/pull/7511
* perf(settle): tighten dirty-mark branchless threshold and partition cap by @tignear in https://github.com/celox-sim/celox/pull/7512
* perf(settle): generalize register predicates to wide-counter order tests by @tignear in https://github.com/celox-sim/celox/pull/7513
* perf(frontend): bank cross-instance write enables and factor reset/clken by @tignear in https://github.com/celox-sim/celox/pull/7518
* perf(scheduler): mark settle dirty at opaque call sites instead of unit exit by @tignear in https://github.com/celox-sim/celox/pull/7519
* perf(heap): fast-path no-op stores, superseded reads, and superseded equality by @tignear in https://github.com/celox-sim/celox/pull/7521
* perf(x86): add XorImm/XorImm32 and fold 1-bit bitwise and compare idioms by @tignear in https://github.com/celox-sim/celox/pull/7522
* perf(frontend): lower wide multi-dimensional packed arrays via indexed accesses and element stores by @tignear in https://github.com/celox-sim/celox/pull/7524
* perf(sir-opt): intern PathFactKey and precompute edge facts in pass_branchify_mux by @tignear in https://github.com/celox-sim/celox/pull/7526
* perf(frontend): lower two-state constant case/casez/casex to Switch decision trees by @tignear in https://github.com/celox-sim/celox/pull/7527
* perf(x86): add BitTest and TestImm branch predicates by @tignear in https://github.com/celox-sim/celox/pull/7529
* perf(heap): index IntMap pages by persistent HAMT with ordered index by @tignear in https://github.com/celox-sim/celox/pull/7531
* perf(x86): fold 32-bit loads, shift-mask-shift idioms, inverted bit branches, compact encodings, and 256 KiB JIT huge pages by @tignear in https://github.com/celox-sim/celox/pull/7532
* perf(frontend): stream direct clock transitions and expand write-enable banking by @tignear in https://github.com/celox-sim/celox/pull/7539
* perf(slt): lower one-hot masked OR-muxes to Switch jump tables by @tignear in https://github.com/celox-sim/celox/pull/7542
* feat(sv): implement coverage database and remaining covergroup constructs by @tignear in https://github.com/celox-sim/celox/pull/7530
* fix(sv): invert reductions before widening their results by @ds54e in https://github.com/celox-sim/celox/pull/7536
* fix(mixed): export only concrete Veryl signatures to SV by @ds54e in https://github.com/celox-sim/celox/pull/7538
* chore(deps): update rust crate syn to v3.0.11 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7557
* perf(slt): add fixpoint constant propagation and algebraic simplification by @tignear in https://github.com/celox-sim/celox/pull/7545
* perf(x86): emit dual host/region entry points for scheduler-called kernels by @tignear in https://github.com/celox-sim/celox/pull/7548
* perf(x86): fold SWAR stride-pack sequences to BMI2 PEXT and track PEXT/PDEP known bits by @tignear in https://github.com/celox-sim/celox/pull/7550
* perf(slt): branch-guard replicated-mask ANDs around decoded InputBank trees by @tignear in https://github.com/celox-sim/celox/pull/7552
* perf(heap): eliminate dead two-state GET_MASK calls and fuse two-state SET_KNOWN by @tignear in https://github.com/celox-sim/celox/pull/7553
* perf(scheduler): add fast inner loop for single-delay-clock designs by @tignear in https://github.com/celox-sim/celox/pull/7555
* fix(sv): preserve unsigned extension in interpreted $itor by @ds54e in https://github.com/celox-sim/celox/pull/7534
* perf(slt): compact mixed slice disjunctions and factor wide masked-OR guards by @tignear in https://github.com/celox-sim/celox/pull/7558
* perf(frontend-sv): emit direct shifts for bounded unsigned dynamic bit selects by @tignear in https://github.com/celox-sim/celox/pull/7559
* perf(x86): value-number 32-bit MIR ops, fold 1-bit bit-scatters, and simplify matched shifts by @tignear in https://github.com/celox-sim/celox/pull/7561
* perf(frontend-core): relocate single-enable feedback FF cones into clocked evaluation by @tignear in https://github.com/celox-sim/celox/pull/7562
* perf(slt): fold tautological bounds and coalesce contiguous slice equalities by @tignear in https://github.com/celox-sim/celox/pull/7564
* perf(x86): propagate load width bit facts and fold shift-mask-shift and bit-scatter chains by @tignear in https://github.com/celox-sim/celox/pull/7565
* feat(playground): run timed SystemVerilog testbenches in WASM by @tignear in https://github.com/celox-sim/celox/pull/4145
* chore(deps): update rust crate proc-macro2 to v1.0.113 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7574
* perf(x86): expose BMI1 andn pairs and propagate load bit widths into mask passes by @tignear in https://github.com/celox-sim/celox/pull/7569
* perf(slt): fold 4-bit LUT-synthesized popcount concats to UnaryOp::PopCount by @tignear in https://github.com/celox-sim/celox/pull/7570
* perf(sir-opt): prune superseded memory accesses in block scheduler by @tignear in https://github.com/celox-sim/celox/pull/7571
* perf(slt): propagate clock domains across same-domain multi-slice settle lanes by @tignear in https://github.com/celox-sim/celox/pull/7630
* feat(sv): preserve imported X-bit types, enforce package scope, and support 4-state class actuals by @tignear in https://github.com/celox-sim/celox/pull/7568
* feat(sv): support real coverpoints, type_option.real_interval, and real tolerances by @tignear in https://github.com/celox-sim/celox/pull/7560
* perf(x86): cache simulation state base in RBP for direct memory operands by @tignear in https://github.com/celox-sim/celox/pull/7635
* feat(playground): support VCD waveforms for timed SV testbenches by @tignear in https://github.com/celox-sim/celox/pull/7637
* chore(deps): update rust crate syn to v3.0.12 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7640
* chore(deps): update rust crate thiserror to v2.0.26 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7641
* chore(deps): update rust crate prettyplease to v0.3.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7646
* fix(runtime): fix scheduler deferred settles, IPC FIFO queues, and program implicit $exit by @tignear in https://github.com/celox-sim/celox/pull/7647
* fix(sv-syntax): fix macro pasting, parameterized class lvalues, and external constraint scoping by @tignear in https://github.com/celox-sim/celox/pull/7648
* fix(sir-opt): preserve publication boundaries in commit rewrites by @tignear in https://github.com/celox-sim/celox/pull/7651
* fix(sir-opt): keep operand types and caller masks in SCCP by @tignear in https://github.com/celox-sim/celox/pull/7652
* fix(sir-opt): respect operand extension when numbering expressions by @tignear in https://github.com/celox-sim/celox/pull/7653
* chore(deps): update dependency vite to v8.4.6 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7663
* chore(deps): update rust crate thiserror to v2.0.27 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7657
* fix(sir-opt): require mask evidence for branch and phi conversion by @tignear in https://github.com/celox-sim/celox/pull/7660
* fix(sir-opt): invalidate stale path facts when branchifying muxes by @tignear in https://github.com/celox-sim/celox/pull/7661
* fix(sir-opt): preserve caller arguments and widths during packing by @tignear in https://github.com/celox-sim/celox/pull/7662
* fix(sv): fix constant evaluation, literals, assignment patterns, let keys, and enums by @tignear in https://github.com/celox-sim/celox/pull/7656
* fix(sir-opt): keep repeated unknown bits in folded parity by @tignear in https://github.com/celox-sim/celox/pull/7668
* fix(sir-opt): preserve field widths and load masks in packing by @tignear in https://github.com/celox-sim/celox/pull/7669
* fix(sir-opt): avoid wrapping temporary and range allocation by @tignear in https://github.com/celox-sim/celox/pull/7670
* fix(sv): fix OOP constructors, fork locals, disable, foreach, qualifiers, UDP, and specify init by @tignear in https://github.com/celox-sim/celox/pull/7658
* fix(sir-opt): check selector masks and signed keys for indexed stores by @tignear in https://github.com/celox-sim/celox/pull/7674
* fix(sir-opt): preserve unknown bits when recovering packed stores by @tignear in https://github.com/celox-sim/celox/pull/7675
* fix(sir-opt): keep mux merging for masked sparse case selectors by @tignear in https://github.com/celox-sim/celox/pull/7676
* chore(deps): update rust toolchain to a1f0647 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7680
* fix(sir-opt): respect masks and result types when sinking guarded regions by @tignear in https://github.com/celox-sim/celox/pull/7682
* fix(sir-opt): justify termination before bypassing guarded scans by @tignear in https://github.com/celox-sim/celox/pull/7683
* fix(sir-opt): require a known selector before replacing packed scans by @tignear in https://github.com/celox-sim/celox/pull/7684
* fix(sv): fix expression lowering, casez, always_comb startup, floats, strings, and $past by @tignear in https://github.com/celox-sim/celox/pull/7671
* fix(sir-opt): preserve bit weights when recovering loop idioms by @tignear in https://github.com/celox-sim/celox/pull/7687
* fix(sir-opt): preserve masked-array reduction widths and masks by @tignear in https://github.com/celox-sim/celox/pull/7688
* fix(sir-opt): validate the inputs and recurrences of packed scans by @tignear in https://github.com/celox-sim/celox/pull/7689
* chore(deps): update dependency chart.js to v4.6.4 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7696
* test(formal): relate SIR execution through silent control flow by @tignear in https://github.com/celox-sim/celox/pull/7693
* test(formal): prove SIR liveness and four-state truth rules by @tignear in https://github.com/celox-sim/celox/pull/7694
* test(formal): verify typed SIR constant evaluation by @tignear in https://github.com/celox-sim/celox/pull/7695
* fix(sv): fix port defaults, implicit port checks, unconnected_drive, and pull/supply/trireg nets by @tignear in https://github.com/celox-sim/celox/pull/7692
* fix(x86): preserve tap multiplicity and width in bit reductions by @tignear in https://github.com/celox-sim/celox/pull/7700
* fix(x86): guard bit spread and permutation tree rewrites by @tignear in https://github.com/celox-sim/celox/pull/7701
* fix(x86): compute unsigned bounds without recursion by @tignear in https://github.com/celox-sim/celox/pull/7702
* fix(x86): commit selected load offsets only after a complete plan by @tignear in https://github.com/celox-sim/celox/pull/7706
* fix(x86): bound reconstruction even when shared terms vanish by @tignear in https://github.com/celox-sim/celox/pull/7707
* fix(x86): decline relocated bit copies when helpers run out by @tignear in https://github.com/celox-sim/celox/pull/7708
* chore(deps): bump js-yaml from 4.3.2 to 4.3.3 in /scripts/release-please by @dependabot[bot] in https://github.com/celox-sim/celox/pull/7644
* chore(deps): bump @isaacs/nonrecursive-glob-match from 1.1.0 to 1.1.14 in /scripts/release-please by @dependabot[bot] in https://github.com/celox-sim/celox/pull/7645
* perf(x86): add online JIT-PGO backend passes and x86 emission support by @tignear in https://github.com/celox-sim/celox/pull/7649
* perf(native): wire online JIT-PGO controller into NativeBackend by @tignear in https://github.com/celox-sim/celox/pull/7650
* fix(x86): check the memory version before forwarding an inserted field by @tignear in https://github.com/celox-sim/celox/pull/7712
* fix(x86): retain partial loads when the shift helper cannot be allocated by @tignear in https://github.com/celox-sim/celox/pull/7713
* fix(x86): allocate partial store overlays atomically by @tignear in https://github.com/celox-sim/celox/pull/7714
* ci: run the full optimizer checker for proof-only diffs by @tignear in https://github.com/celox-sim/celox/pull/7718
* docs(sv): correct SystemVerilog limitations and mailbox extensions by @tignear in https://github.com/celox-sim/celox/pull/7723
* fix(x86): reserve offset table helpers before rewriting a dispatch by @tignear in https://github.com/celox-sim/celox/pull/7720
* fix(x86): stage boolean helper registers with their edits by @tignear in https://github.com/celox-sim/celox/pull/7721
* fix(x86): roll back an incomplete balanced bitwise tree by @tignear in https://github.com/celox-sim/celox/pull/7722
* feat(sv): check combined setuphold and recrem timing windows by @tignear in https://github.com/celox-sim/celox/pull/7726
* fix(x86): retain flag writes and their conditions through MIR cleanup by @tignear in https://github.com/celox-sim/celox/pull/7727
* fix(x86): validate flag conditions and folded memory ranges by @tignear in https://github.com/celox-sim/celox/pull/7728
* fix(x86): keep stores read by a folded flag predicate by @tignear in https://github.com/celox-sim/celox/pull/7729
* feat(sv)!: model pulse error limits and path pulse styles by @tignear in https://github.com/celox-sim/celox/pull/7733
* fix(x86): keep the frame base when folding indexed load offsets by @tignear in https://github.com/celox-sim/celox/pull/7734
* fix(x86): keep selected loads in one address space by @tignear in https://github.com/celox-sim/celox/pull/7735
* fix(x86): preserve the address base when folding constant indexes by @tignear in https://github.com/celox-sim/celox/pull/7736
* docs(sv): trim coverage notes and give DPI-C its own guide by @tignear in https://github.com/celox-sim/celox/pull/7740
* docs(sv): focus the language reference on Celox-specific behavior by @tignear in https://github.com/celox-sim/celox/pull/7745
* fix(x86): bound table and selected loads to one address space by @tignear in https://github.com/celox-sim/celox/pull/7741
* fix(x86): keep widened load packs within one frame or state range by @tignear in https://github.com/celox-sim/celox/pull/7742
* fix(x86): keep grouped scalar copies addressable by @tignear in https://github.com/celox-sim/celox/pull/7743
* feat(sv): display cancelled pulses on module path outputs by @tignear in https://github.com/celox-sim/celox/pull/7747
* fix(x86): reserve enough registers for a circular scan by @tignear in https://github.com/celox-sim/celox/pull/7749
* fix(x86): check register capacity before building a bitmap worklist by @tignear in https://github.com/celox-sim/celox/pull/7750
* fix(x86): preflight mask allocation in exclusive loops by @tignear in https://github.com/celox-sim/celox/pull/7751
* chore(deps): update rust crate data-encoding to v2.12.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7752
* test(formal): verify SIR scheduling and store coalescing by @tignear in https://github.com/celox-sim/celox/pull/7758
* test(formal): prove SIR load forwarding over partial stores by @tignear in https://github.com/celox-sim/celox/pull/7759
* test(formal): compose SIR memory rewrites with commit lowering by @tignear in https://github.com/celox-sim/celox/pull/7760
* test(formal): verify SIR dead stores and publication coverage by @tignear in https://github.com/celox-sim/celox/pull/7763
* test(formal): prove SIR program phases preserve exposed state by @tignear in https://github.com/celox-sim/celox/pull/7764
* test(formal): prove sparse conditional constant propagation on SIR by @tignear in https://github.com/celox-sim/celox/pull/7765
* test(formal): check all indexed rustc MIR declarations independently by @tignear in https://github.com/celox-sim/celox/pull/7768
* test(formal): limit Lean mutation dependencies by namespace by @tignear in https://github.com/celox-sim/celox/pull/7769
* feat(sv)!: simulate synchronous and asynchronous PLA tasks by @tignear in https://github.com/celox-sim/celox/pull/7757
* test(formal): verify SIR value numbering and predicate rewrites by @tignear in https://github.com/celox-sim/celox/pull/7774
* test(formal): verify SIR jump bypass and speculative selection by @tignear in https://github.com/celox-sim/celox/pull/7775
* test(formal): derive SIR facts at joins from reachable edges by @tignear in https://github.com/celox-sim/celox/pull/7776
* fix(dpi): pass record arrays stored in structure fields by @tignear in https://github.com/celox-sim/celox/pull/7770
* fix(dpi): specialize callbacks for the active design by @tignear in https://github.com/celox-sim/celox/pull/7771
* test(formal): prove SIR motion and if conversion on diamonds by @tignear in https://github.com/celox-sim/celox/pull/7782
* test(formal): prove SIR concat and slice packing by @tignear in https://github.com/celox-sim/celox/pull/7783
* test(formal): verify local SIR Mux expansion by @tignear in https://github.com/celox-sim/celox/pull/7784
* fix(sv): reuse interface port specializations for imported enums by @tignear in https://github.com/celox-sim/celox/pull/7781
* test(formal): compress Boolean SIR phi values with edge tags by @tignear in https://github.com/celox-sim/celox/pull/7797
* test(formal): prove common SIR load hoisting at joins by @tignear in https://github.com/celox-sim/celox/pull/7798
* test(formal): compose typed SIR passes over every input trace by @tignear in https://github.com/celox-sim/celox/pull/7799
* chore(deps): update pnpm to v12.31.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7800
* fix(dpi): bind configured instances before generating callbacks by @tignear in https://github.com/celox-sim/celox/pull/7791
* fix(dpi): apply descendant defparams to callback array layouts by @tignear in https://github.com/celox-sim/celox/pull/7792
* fix(scheduler): create guard fault blocks only for charged runs by @tignear in https://github.com/celox-sim/celox/pull/7787
* fix(sv): address wide packed row writes by dynamic bit offset by @tignear in https://github.com/celox-sim/celox/pull/7788
* test(formal): run optimizer mutation checks in isolated workers by @tignear in https://github.com/celox-sim/celox/pull/7805
* test(formal): verify block-local SIR memory scans and store splitting by @tignear in https://github.com/celox-sim/celox/pull/7806
* test(formal): verify indexed stores and SIR dispatch rewrites by @tignear in https://github.com/celox-sim/celox/pull/7807
* feat(sv)!: check skew, period and pulse width in specify blocks by @tignear in https://github.com/celox-sim/celox/pull/7801
* fix(native): preserve pending four-state masks in sparse NBA writes by @tignear in https://github.com/celox-sim/celox/pull/7789
* fix(sv): resolve hierarchical packed parameter members by @tignear in https://github.com/celox-sim/celox/pull/7790
* chore(master): release aplite 0.3.0 by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/6970
* test(formal): verify SIR search loops and same-predicate regions by @tignear in https://github.com/celox-sim/celox/pull/7817
* test(formal): prove SIR circular priority selection by @tignear in https://github.com/celox-sim/celox/pull/7818
* test(formal): connect four-state nonblocking batches to SIR optimization by @tignear in https://github.com/celox-sim/celox/pull/7819
* docs(sv): focus the reference on Celox limits and compatibility by @tignear in https://github.com/celox-sim/celox/pull/7820
* fix(dpi): concatenate record values and arrays for sized inputs by @tignear in https://github.com/celox-sim/celox/pull/7810
* fix(dpi): cast records and dynamic record arrays in input arguments by @tignear in https://github.com/celox-sim/celox/pull/7811
* test(formal): verify MIR operand uses and branch cleanup by @tignear in https://github.com/celox-sim/celox/pull/7836
* test(formal): verify scalar MIR copy chains and comparisons by @tignear in https://github.com/celox-sim/celox/pull/7837
* test(formal): prove MIR arithmetic and immediate selection by @tignear in https://github.com/celox-sim/celox/pull/7838
* fix(dpi): bind typed dynamic array patterns for open array inputs by @tignear in https://github.com/celox-sim/celox/pull/7839
* fix(dpi)!: convert array operands of open array casts element by element by @tignear in https://github.com/celox-sim/celox/pull/7840
* feat(sv): resolve covergroup names in $typename by @tignear in https://github.com/celox-sim/celox/pull/7842
* fix(sir): preserve publication order across fallible parallel units by @tignear in https://github.com/celox-sim/celox/pull/7843
* fix(sv): keep automatic callee storage out of event dependencies by @tignear in https://github.com/celox-sim/celox/pull/7844
* fix(sv): allow recursive drivers to write virtual interface aliases by @tignear in https://github.com/celox-sim/celox/pull/7845
* fix(sv): reuse predicates in nested randomization constraints by @tignear in https://github.com/celox-sim/celox/pull/7846
* fix(native): build online PGO state only on supported targets by @tignear in https://github.com/celox-sim/celox/pull/7847
* test(formal): verify MIR upper bounds and expression reuse by @tignear in https://github.com/celox-sim/celox/pull/7856
* test(formal): verify MIR memory rewrites on AArch64 and x86 by @tignear in https://github.com/celox-sim/celox/pull/7857
* feat(sv): postpone event samples of dynamically spawned covergroups by @tignear in https://github.com/celox-sim/celox/pull/7853
* fix(dpi)!: check bit-stream casts and preserve wide array elements by @tignear in https://github.com/celox-sim/celox/pull/7850
* fix(dpi)!: convert wide numeric array items in concatenated arguments by @tignear in https://github.com/celox-sim/celox/pull/7851
* docs(sv): keep the interface reference focused on Celox limitations by @tignear in https://github.com/celox-sim/celox/pull/7863
* test(formal): verify named MIR control and literal motion by @tignear in https://github.com/celox-sim/celox/pull/7858
* fix(native): check the PGO invariant for x86 cross-codegen by @tignear in https://github.com/celox-sim/celox/pull/7867
* fix(dpi): expand computed fixed arrays in open array concatenations by @tignear in https://github.com/celox-sim/celox/pull/7864
* fix(sv): fold array items in fixed-size concatenation casts by @tignear in https://github.com/celox-sim/celox/pull/7865
* fix(sv): format real arguments of run-time %p without rounding to integers by @tignear in https://github.com/celox-sim/celox/pull/7868
* fix(sir): keep sparse updates staged across parallel pairs by @tignear in https://github.com/celox-sim/celox/pull/7869
* test(formal): reuse unchanged rustc projections within mutation checks by @tignear in https://github.com/celox-sim/celox/pull/7876
* fix(dpi): select and extend structure results in input arguments by @tignear in https://github.com/celox-sim/celox/pull/7872
* fix(sv): initialize four-state automatic variables to X by @tignear in https://github.com/celox-sim/celox/pull/7873
* test(formal): compose MIR compaction and native scalar rewrites by @tignear in https://github.com/celox-sim/celox/pull/7880
* test(formal): prove native MIR mask and component rewrites by @tignear in https://github.com/celox-sim/celox/pull/7881
* test(formal): verify native MIR known bits through cycles by @tignear in https://github.com/celox-sim/celox/pull/7882
* fix(sv): preserve X and Z in coverpoint enumerators by @tignear in https://github.com/celox-sim/celox/pull/7875
* fix(deps): require Wasmtime 52.0.1 for the RustSec fixes by @tignear in https://github.com/celox-sim/celox/pull/7883
* feat(sv): elaborate covergroups declared inside generate loops by @tignear in https://github.com/celox-sim/celox/pull/7889
* chore(deps): update rust toolchain to 102d365 by @renovate[bot] in https://github.com/celox-sim/celox/pull/7888
* fix(dpi): pass arrays and slices selected from function results by @tignear in https://github.com/celox-sim/celox/pull/7886
* fix(dpi): preserve record arrays returned by functions and methods by @tignear in https://github.com/celox-sim/celox/pull/7887
* fix(sir): validate identity copies at every source load by @tignear in https://github.com/celox-sim/celox/pull/7890
* ci(release): bound the tracker preview to the GitHub issue limit by @tignear in https://github.com/celox-sim/celox/pull/7894

## New Contributors
* @ds54e made their first contribution in https://github.com/celox-sim/celox/pull/7020
* @adachi6k made their first contribution in https://github.com/celox-sim/celox/pull/7122

**Full Changelog**: https://github.com/celox-sim/celox/compare/v0.19.0...v0.20.0

---
This PR was generated with [Release Please](https://github.com/googleapis/release-please). See [documentation](https://github.com/googleapis/release-please#release-please).