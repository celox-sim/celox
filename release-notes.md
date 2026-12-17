:robot: I have created a release *beep* *boop*
---


## 0.16.0 (2026-12-17)

## What's Changed
* chore(deps): update dependency @playwright/test to v1.65.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4483
* chore(deps): update pnpm to v12.21.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4488
* chore(deps): update rust crate regex to v1.13.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4487
* chore(deps): update dependency pyyaml to v6.0.4 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4484
* perf(sv): lower synchronous RAM and mixed clock updates in the state graph by @tignear in https://github.com/celox-sim/celox/pull/4492
* perf(sim): schedule settle work by event and publish changed register banks by @tignear in https://github.com/celox-sim/celox/pull/4493
* refactor(frontend)!: schedule instance ports and clocked updates by destination by @tignear in https://github.com/celox-sim/celox/pull/4494
* perf(sim): pack independent state reads and batch RAM publications by @tignear in https://github.com/celox-sim/celox/pull/4495
* chore(deps): update rust crate parol to v5.0.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4499
* perf(sim): propagate changes directly at combinational fanout boundaries by @tignear in https://github.com/celox-sim/celox/pull/4496
* perf(slt): sample transition expressions on clock edges and share staged selectors by @tignear in https://github.com/celox-sim/celox/pull/4497
* feat(sv): write empty display arguments as spaces and formats after values by @tignear in https://github.com/celox-sim/celox/pull/4142
* chore(deps): update rust crate rand_pcg to v0.10.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4503
* perf(sv): schedule decoders with exact sensitivity lists in the graph by @tignear in https://github.com/celox-sim/celox/pull/4506
* perf(sv): lower exact one-hot decoders to a shift by @tignear in https://github.com/celox-sim/celox/pull/4507
* perf(scheduler): narrow settle notifications for register and memory writes by @tignear in https://github.com/celox-sim/celox/pull/4508
* perf(slt): share reset and enable guards across staged register writes by @tignear in https://github.com/celox-sim/celox/pull/4509
* perf(slt): merge nested conditions across scheduled writes by @tignear in https://github.com/celox-sim/celox/pull/4510
* perf(slt): simplify repeated rows of two-state selector decodes by @tignear in https://github.com/celox-sim/celox/pull/4513
* perf(slt): tabulate dense two-state register transitions by @tignear in https://github.com/celox-sim/celox/pull/4514
* perf(x86): avoid redundant masks and reads in state stores by @tignear in https://github.com/celox-sim/celox/pull/4516
* perf(scheduler): preserve partition dirty marks after NBA publication by @tignear in https://github.com/celox-sim/celox/pull/4517
* fix(ci): restore ARM64 builds and UVM conformance by @tignear in https://github.com/celox-sim/celox/pull/4520
* feat(sv): resolve drivers of different strengths by @tignear in https://github.com/celox-sim/celox/pull/4204
* fix(sv): count for loops over real variables in real values by @tignear in https://github.com/celox-sim/celox/pull/4184
* chore(deps): update dependency @biomejs/biome to v2.6.8 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4524
* perf(slt): compact multi-label case predicates by selector prefix by @tignear in https://github.com/celox-sim/celox/pull/4525
* perf(scheduler): align packed groups with their triggering events by @tignear in https://github.com/celox-sim/celox/pull/4526
* perf(sir): fold private concatenations after native scheduling by @tignear in https://github.com/celox-sim/celox/pull/4527
* perf(sir): remove overwritten working stores before publication by @tignear in https://github.com/celox-sim/celox/pull/4528
* perf(scheduler): share calculations across observations and clocked updates by @tignear in https://github.com/celox-sim/celox/pull/4529
* refactor(sir)!: schedule state updates by event by @tignear in https://github.com/celox-sim/celox/pull/4530
* chore(deps): update rust crate clap to v4.6.9 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4534
* perf(slt): align settle partitions with shared input fanout by @tignear in https://github.com/celox-sim/celox/pull/4539
* perf(settle): skip notifications for readers already pending by @tignear in https://github.com/celox-sim/celox/pull/4540
* perf(settle): publish register changes on equality transitions by @tignear in https://github.com/celox-sim/celox/pull/4541
* perf(schedule): pack guarded data at its sampling edges by @tignear in https://github.com/celox-sim/celox/pull/4542
* perf(scheduler): use narrow stores for partial register publication by @tignear in https://github.com/celox-sim/celox/pull/4543
* perf(scheduler): share sampled write enables across register banks by @tignear in https://github.com/celox-sim/celox/pull/4544
* perf(settle): skip reader notifications when all watched outputs are unchanged by @tignear in https://github.com/celox-sim/celox/pull/4545
* perf(slt): tabulate shallow state transitions with small lookup tables by @tignear in https://github.com/celox-sim/celox/pull/4548
* perf(slt): elide proven two-state array bounds checks by @tignear in https://github.com/celox-sim/celox/pull/4549
* perf(x86): lay out the unchanged path across reader notifications by @tignear in https://github.com/celox-sim/celox/pull/4550
* chore(deps): update dependency @tybys/wasm-util to v0.10.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4554
* perf(slt): reuse proven index bounds in RAM write enables by @tignear in https://github.com/celox-sim/celox/pull/4553
* perf(slt): share the write enable with write-through RAM outputs by @tignear in https://github.com/celox-sim/celox/pull/4557
* ci(deps): Bump Mergifyio/setup-cli from 1.5.0 to 1.6.0 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4537
* fix(deps): update url to 2.5.9 for RUSTSEC-2026-0592 by @tignear in https://github.com/celox-sim/celox/pull/4560
* perf(settle): group register commit notifications by reader mask by @tignear in https://github.com/celox-sim/celox/pull/4563
* perf(slt): fold expressions exposed by net substitution by @tignear in https://github.com/celox-sim/celox/pull/4565
* perf(settle): group readers of the same published value by @tignear in https://github.com/celox-sim/celox/pull/4566
* perf(slt): select dense register banks by address bits by @tignear in https://github.com/celox-sim/celox/pull/4567
* ci(deps): Bump updatecli/updatecli-action from 3.10.0 to 3.11.0 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4536
* perf(slt): load only the selected input of a dense register bank by @tignear in https://github.com/celox-sim/celox/pull/4570
* perf(x86): share physical offset tables for register bank loads by @tignear in https://github.com/celox-sim/celox/pull/4571
* fix(sv): give queries of container elements the element type by @tignear in https://github.com/celox-sim/celox/pull/3562
* fix(sv): take enumeration members of header imports in port ranges by @tignear in https://github.com/celox-sim/celox/pull/3665
* fix(deps): update cranelift crates to 0.138.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4580
* chore(deps): update rust crate codspeed-criterion-compat to v6.1.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4585
* perf(x86): use scaled loads for regularly spaced register banks by @tignear in https://github.com/celox-sim/celox/pull/4573
* perf(layout): place shared scalar read banks in selector order by @tignear in https://github.com/celox-sim/celox/pull/4574
* perf(slt): recognize two-state scalar reads behind bank arm conversions by @tignear in https://github.com/celox-sim/celox/pull/4578
* perf(sir): fold redundant guarded selects in settle by @tignear in https://github.com/celox-sim/celox/pull/4582
* perf(x86): reuse zero flags for register predicates by @tignear in https://github.com/celox-sim/celox/pull/4583
* perf(x86): materialize shared one-bit inequalities with xor by @tignear in https://github.com/celox-sim/celox/pull/4584
* perf(x86): carry differing bits through branch-only OR trees by @tignear in https://github.com/celox-sim/celox/pull/4586
* chore(deps): update rust crate wasmtime to v50.0.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4588
* feat(sv-syntax): parse ANSI and non-ANSI ref and const ref ports by @tignear in https://github.com/celox-sim/celox/pull/4592
* feat(frontend)!: add ref port bindings to symbolic module assembly by @tignear in https://github.com/celox-sim/celox/pull/4593
* chore(deps): update dependency packaging to v26.4 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4598
* perf(veryl): fold unobserved wires into scheduled clock updates by @tignear in https://github.com/celox-sim/celox/pull/4601
* perf(veryl): eliminate unreachable exits in bounded clock loops by @tignear in https://github.com/celox-sim/celox/pull/4602
* perf(scheduler): share native clock kernels with compiled testbenches by @tignear in https://github.com/celox-sim/celox/pull/4603
* chore(deps): update rust crate toml to v1.2.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4604
* perf(scheduler): skip empty words when scanning timed kernels by @tignear in https://github.com/celox-sim/celox/pull/4608
* perf(scheduler): dispatch ready kernels one word at a time by @tignear in https://github.com/celox-sim/celox/pull/4610
* test(frontend): initialize testbench_variables in package_bindings helper by @tignear in https://github.com/celox-sim/celox/pull/4609
* ci(deps): Bump postcss from 8.5.16 to 8.5.33 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4605
* chore(deps): update rust crate postcard to v1.2.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4617
* perf(scheduler): omit time wakeups for processes that cannot delay by @tignear in https://github.com/celox-sim/celox/pull/4612
* perf(scheduler): sample only edges that ordered publication can drive by @tignear in https://github.com/celox-sim/celox/pull/4613
* perf(scheduler): track inactive continuations in a ready mask by @tignear in https://github.com/celox-sim/celox/pull/4616
* perf(settle): preserve clock-cone evaluation while profiling by @tignear in https://github.com/celox-sim/celox/pull/4618
* perf(slt): skip masked word reads when their shared enable is low by @tignear in https://github.com/celox-sim/celox/pull/4620
* chore(deps): update pnpm to v12.22.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4625
* perf(slt): schedule shared selects with their mux readers by @tignear in https://github.com/celox-sim/celox/pull/4627
* perf(sv): remove vacuous monitors before allocating process slots by @tignear in https://github.com/celox-sim/celox/pull/4628
* perf(frontend): share repeated clock expressions across instance ports by @tignear in https://github.com/celox-sim/celox/pull/4629
* perf(scheduler): specialize kernel suspension and slot budget checks by @tignear in https://github.com/celox-sim/celox/pull/4630
* perf(scheduler): use edge masks for native ordered evaluation and publication by @tignear in https://github.com/celox-sim/celox/pull/4631
* feat(sv)!: keep covergroup coverage in the simulator heap by @tignear in https://github.com/celox-sim/celox/pull/4634
* chore(deps): update vitest monorepo to v5.1.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4638
* fix(sv): name interface instances in %m by @tignear in https://github.com/celox-sim/celox/pull/4637
* refactor(sv): keep the container type a type is as its declaration by @tignear in https://github.com/celox-sim/celox/pull/4636
* refactor(sv): read the container type of a type from its declaration by @tignear in https://github.com/celox-sim/celox/pull/4641
* fix(sv): dispatch virtual calls to the classes of every package by @tignear in https://github.com/celox-sim/celox/pull/4648
* fix(sv): keep the functions that procedures beside next-state graphs call by @tignear in https://github.com/celox-sim/celox/pull/4647
* fix(sv): compare the items of case statements on real values as reals by @tignear in https://github.com/celox-sim/celox/pull/4186
* feat(sim)!: classify covergroup heap calls as host calls that touch no simulation state by @tignear in https://github.com/celox-sim/celox/pull/4649
* fix(sv): keep the wildcard candidate an earlier reference imported by @tignear in https://github.com/celox-sim/celox/pull/4650
* feat(cli): profile what the compiled scheduler runs per RTL clock by @tignear in https://github.com/celox-sim/celox/pull/4644
* fix(sv): name the home instance of copied subroutines in %m by @tignear in https://github.com/celox-sim/celox/pull/4645
* feat(sv)!: analyze ref and const ref ports and semantic type equivalence by @tignear in https://github.com/celox-sim/celox/pull/4594
* refactor(sv): tell container types by their declarations alone by @tignear in https://github.com/celox-sim/celox/pull/4657
* test(sv): pin overrides across base layouts and an initializer before a later import by @tignear in https://github.com/celox-sim/celox/pull/4652
* fix(sv): order fixed-size arrays named through their package by @tignear in https://github.com/celox-sim/celox/pull/4659
* fix(sv): constrain selects of elements of multi-dimensional packed properties by @tignear in https://github.com/celox-sim/celox/pull/4660
* chore(deps): update rust to v1.100.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/3734
* fix(sv): give a module class the base of each specialization of its module by @tignear in https://github.com/celox-sim/celox/pull/4656
* feat(sv)!: construct and sample covergroups by @tignear in https://github.com/celox-sim/celox/pull/4666
* fix(sv): name the instance of member-less ports and of override arms in %m by @tignear in https://github.com/celox-sim/celox/pull/4668
* refactor(sv): keep the typedef that names an aggregate in its declaration by @tignear in https://github.com/celox-sim/celox/pull/4672
* fix(sv): reuse ended processes once no process handle names them by @tignear in https://github.com/celox-sim/celox/pull/4671
* chore(deps): update rust toolchain to 67021b2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4062
* ci(sv-tests): skip the no-module check for cases not generated in a checkout by @tignear in https://github.com/celox-sim/celox/pull/4679
* perf(sv): prove a static local of a subroutine from its own locals only by @tignear in https://github.com/celox-sim/celox/pull/4680
* feat(sv)!: coverpoints with value bins and automatic bins by @tignear in https://github.com/celox-sim/celox/pull/4681
* fix(sv): attach the function units of modules under a Veryl top by @tignear in https://github.com/celox-sim/celox/pull/4682
* perf(sv): lower class members out of line above four statements by @tignear in https://github.com/celox-sim/celox/pull/4683
* perf(native): compile function units at their first call by @tignear in https://github.com/celox-sim/celox/pull/4684
* perf(sv): enter a class's scope once for all of its methods by @tignear in https://github.com/celox-sim/celox/pull/4690
* feat(sv)!: array, default, ignore, illegal and wildcard bins in the heap by @tignear in https://github.com/celox-sim/celox/pull/4689
* fix(tiered): run outlined scheduler callees in the interpreter by @tignear in https://github.com/celox-sim/celox/pull/4692
* fix(sv): type the elements and members of named aggregates as their typedef by @tignear in https://github.com/celox-sim/celox/pull/4691
* feat(sv): disable named blocks from other processes by @tignear in https://github.com/celox-sim/celox/pull/4177
* perf(sv): find the classes randomize dispatches to among the concrete classes by @tignear in https://github.com/celox-sim/celox/pull/4697
* feat(sv): lower SystemVerilog ref and const ref ports by @tignear in https://github.com/celox-sim/celox/pull/4595
* fix(sv): reject three compatibility extensions in strict mode by @tignear in https://github.com/celox-sim/celox/pull/4700
* perf(native): compile lazy function units on one long-lived thread by @tignear in https://github.com/celox-sim/celox/pull/4701
* perf(native): compile the callees of a called function unit before their call by @tignear in https://github.com/celox-sim/celox/pull/4702
* refactor(sv): tell the typedef of a type by its declaration alone by @tignear in https://github.com/celox-sim/celox/pull/4703
* fix(sv): declare the anonymous types of each generate block instance apart by @tignear in https://github.com/celox-sim/celox/pull/4713
* fix(sv): name class specializations by the declarations of their type arguments by @tignear in https://github.com/celox-sim/celox/pull/4715
* chore(deps): update rust crate globset to v0.4.22 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4717
* feat(sv): connect members of interface ports to interface instances by @tignear in https://github.com/celox-sim/celox/pull/4708
* feat(sv): qualify class members through inherited type parameters by @tignear in https://github.com/celox-sim/celox/pull/4720
* feat(sv): accept semicolons after an `include filename with a warning by @tignear in https://github.com/celox-sim/celox/pull/4705
* feat(sv): lower three-state gates by @tignear in https://github.com/celox-sim/celox/pull/4207
* feat(sv)!: array, default, ignore, illegal and wildcard bins of coverpoints by @tignear in https://github.com/celox-sim/celox/pull/4721
* perf(sv): analyze a package once for the specializations a scope requests by @tignear in https://github.com/celox-sim/celox/pull/4723
* perf(sv): copy less in the analyses of a package for its specializations by @tignear in https://github.com/celox-sim/celox/pull/4724
* feat(sv)!: cross coverage in the heap by @tignear in https://github.com/celox-sim/celox/pull/4731
* refactor(sv): assembly resolves functions a module imports from another module's instance by @tignear in https://github.com/celox-sim/celox/pull/4729
* perf(sv): package state modules call the root's function units by @tignear in https://github.com/celox-sim/celox/pull/4730
* feat(sv): take container elements holding handles as output actuals by @tignear in https://github.com/celox-sim/celox/pull/4732
* feat(sv)!: cross coverage with binsof and intersect selections by @tignear in https://github.com/celox-sim/celox/pull/4736
* chore(deps): update rust toolchain to 8771c4a by @renovate[bot] in https://github.com/celox-sim/celox/pull/4740
* perf(sv): root units that report keep each caller's scope by @tignear in https://github.com/celox-sim/celox/pull/4752
* feat(sv): compare dynamic containers of elements wider than 64 bits by @tignear in https://github.com/celox-sim/celox/pull/4741
* feat(sv): randomize dynamic arrays and queues of elements wider than 64 bits by @tignear in https://github.com/celox-sim/celox/pull/4742
* feat(sv): dynamic containers of fixed-size unpacked arrays by @tignear in https://github.com/celox-sim/celox/pull/4750
* feat(sv): take structures shared with forks as output actuals out of line by @tignear in https://github.com/celox-sim/celox/pull/4754
* feat(sv)!: covergroup options and predefined methods by @tignear in https://github.com/celox-sim/celox/pull/4753
* feat(sv)!: write the structure members of static subroutines out of line by @tignear in https://github.com/celox-sim/celox/pull/4758
* feat(sv): call subroutines with unpacked structure formals out of line by @tignear in https://github.com/celox-sim/celox/pull/4747
* feat(sv): reach string variables of interfaces through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/4734
* chore(deps): update dependency vue-chartjs to v5.3.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4764
* test(sv): count the unit of a static task with a structure formal by @tignear in https://github.com/celox-sim/celox/pull/4770
* feat(sv): sample declared covergroup instances at their clocking events by @tignear in https://github.com/celox-sim/celox/pull/4776
* fix(sv): reach the subroutines of other packages from package states by @tignear in https://github.com/celox-sim/celox/pull/4777
* feat(sv): until properties of Boolean operands by @tignear in https://github.com/celox-sim/celox/pull/4763
* fix(sv): reports of interface instances name the instance's scope by @tignear in https://github.com/celox-sim/celox/pull/4775
* fix(sv): %m in the actions of a labeled assertion names the assertion by @tignear in https://github.com/celox-sim/celox/pull/4778
* chore(deps): update dependency vue-chartjs to v5.3.6 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4785
* fix(sv): virtual interface members sized by imported constants by @tignear in https://github.com/celox-sim/celox/pull/4780
* fix(sv): give a package no state for the static locals of other packages by @tignear in https://github.com/celox-sim/celox/pull/4766
* fix(sv): waits on ports that share a written variable's storage by @tignear in https://github.com/celox-sim/celox/pull/4779
* chore(deps): keep vue-chartjs at 5.3.5 by @tignear in https://github.com/celox-sim/celox/pull/4792
* feat(sv): reach unpacked array variables of interfaces through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/4738
* feat(sv)!: sample constructed covergroup instances at their clocking events by @tignear in https://github.com/celox-sim/celox/pull/4794
* feat(sv): bit-vector system functions in constraints by @tignear in https://github.com/celox-sim/celox/pull/4767
* feat(sv): arrays in the sets of constraint inside expressions by @tignear in https://github.com/celox-sim/celox/pull/4768
* feat(sv): powers and element positions in constraints by @tignear in https://github.com/celox-sim/celox/pull/4769
* fix(sv): guards of bit-vector functions and state positions in solve before by @tignear in https://github.com/celox-sim/celox/pull/4801
* feat(sv): pass ref arguments to covergroups declared with an initializer by @tignear in https://github.com/celox-sim/celox/pull/4800
* feat(sv): clocking block declarations, events and sampled inputs by @tignear in https://github.com/celox-sim/celox/pull/4743
* feat(sv): synchronous drives of clocking block outputs by @tignear in https://github.com/celox-sim/celox/pull/4744
* feat(sv): clocking blocks in interfaces and through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/4745
* fix(sv): reject unpacked arrays in inside sets outside constraints by @tignear in https://github.com/celox-sim/celox/pull/4789
* fix(sv): imported package items in interface subroutines called through virtual interfaces by @tignear in https://github.com/celox-sim/celox/pull/4790
* perf(sv): collect the foreign specializations of packages in rounds by @tignear in https://github.com/celox-sim/celox/pull/4803
* feat(sv): concurrent assertion actions that call functions which may fork by @tignear in https://github.com/celox-sim/celox/pull/4798
* feat(sv)!: transition bins in the heap by @tignear in https://github.com/celox-sim/celox/pull/4809
* fix(sv): share covergroup types between module instances with the same parameter values by @tignear in https://github.com/celox-sim/celox/pull/4807
* fix(sv): keep caller subroutine variables with package specializations by @tignear in https://github.com/celox-sim/celox/pull/4811
* feat(sv): bind directives into every instance of a module or interface by @tignear in https://github.com/celox-sim/celox/pull/4781
* chore(deps): update dependency vue-chartjs to v5.3.7 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4818
* feat(sv): transition bins by @tignear in https://github.com/celox-sim/celox/pull/4821
* fix(sv): keep the state of interface instances nested in interfaces by @tignear in https://github.com/celox-sim/celox/pull/4822
* perf: allocate testbench slots without scanning every state object by @tignear in https://github.com/celox-sim/celox/pull/4823
* perf: declare hidden watch slots without scanning every variable by @tignear in https://github.com/celox-sim/celox/pull/4824
* perf(sv): share the symbols and state modules of the foreign registry by @tignear in https://github.com/celox-sim/celox/pull/4825
* perf(sv): read the package state modules without copying them by @tignear in https://github.com/celox-sim/celox/pull/4826
* feat(napi): report covergroup coverage to JavaScript by @tignear in https://github.com/celox-sim/celox/pull/4831
* fix(x86): recognize register allocation cancellation across codegen units by @tignear in https://github.com/celox-sim/celox/pull/4834
* perf(scheduler): bypass the shared settle when a clean request has no observer by @tignear in https://github.com/celox-sim/celox/pull/4835
* perf(scheduler): sample clock levels together when resuming a slot by @tignear in https://github.com/celox-sim/celox/pull/4836
* perf(x86): coalesce mixed-width state copies in address order by @tignear in https://github.com/celox-sim/celox/pull/4837
* perf(sv): share the argument shapes of subroutines between scopes by @tignear in https://github.com/celox-sim/celox/pull/4827
* feat(cli): write a covergroup coverage report from celox run by @tignear in https://github.com/celox-sim/celox/pull/4838
* feat(sv): covergroups declared in interfaces by @tignear in https://github.com/celox-sim/celox/pull/4828
* chore(deps): update rust crate clap to v4.6.10 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4845
* chore(deps): update rust crate toml to v1.2.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4846
* perf(scheduler): consume notified wait flags a word at a time by @tignear in https://github.com/celox-sim/celox/pull/4849
* perf(frontend): lower edge counters and notify only matching waiters by @tignear in https://github.com/celox-sim/celox/pull/4850
* chore(deps): update rust toolchain to f88aa8d by @renovate[bot] in https://github.com/celox-sim/celox/pull/4852
* refactor(sv): lower the package state modules as self-contained tasks by @tignear in https://github.com/celox-sim/celox/pull/4856
* perf(sv): lower the state modules of packages in parallel by @tignear in https://github.com/celox-sim/celox/pull/4857
* perf(sv): lower the specialized modules in parallel by @tignear in https://github.com/celox-sim/celox/pull/4858
* feat(sv): selects and assignment operators on container elements wider than 64 bits by @tignear in https://github.com/celox-sim/celox/pull/4853
* fix(sv): run subroutines with delayed nonblocking assignments out of line by @tignear in https://github.com/celox-sim/celox/pull/4854
* perf: optimize independent units on the compile threads by @tignear in https://github.com/celox-sim/celox/pull/4861
* chore(deps): update rust crate sha2 to v0.11.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4863
* perf: project the function units in parallel by @tignear in https://github.com/celox-sim/celox/pull/4865
* perf(sv): keep the facts of imported subroutine bodies for classifying processes by @tignear in https://github.com/celox-sim/celox/pull/4869
* perf(sv): share the locals of imported subroutines between scopes by @tignear in https://github.com/celox-sim/celox/pull/4870
* refactor(sv): Arc instead of Rc in the analyzer's shared state by @tignear in https://github.com/celox-sim/celox/pull/4873
* perf(scheduler)!: update only the edge counters a wait observes by @tignear in https://github.com/celox-sim/celox/pull/4864
* test(sv): static members of a class specialization initialize before procedures by @tignear in https://github.com/celox-sim/celox/pull/4867
* perf(cli): finish the outputs of a run and leave its memory to the end of the process by @tignear in https://github.com/celox-sim/celox/pull/4877
* perf(sim): build the state tables on demand and time the start of a simulation by @tignear in https://github.com/celox-sim/celox/pull/4871
* perf(sv): run the function units of a native image in the interpreter, on the image by @tignear in https://github.com/celox-sim/celox/pull/4883
* perf(sv): run a native function unit in the interpreter until its code is ready by @tignear in https://github.com/celox-sim/celox/pull/4886
* fix(deps): update dependency vscode-languageclient to v11.0.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4889
* fix(sim): move the interpreter's frames with the image when compiled code is adopted by @tignear in https://github.com/celox-sim/celox/pull/4888
* perf(sv): the tiered backend's native images leave function units to compile at their first call by @tignear in https://github.com/celox-sim/celox/pull/4892
* perf(sv): the tiered backend's stage copies leave out the function unit bodies by @tignear in https://github.com/celox-sim/celox/pull/4895
* perf(sv): the tiered backend's interpreter runs the program's function units, not a copy by @tignear in https://github.com/celox-sim/celox/pull/4900
* refactor(sv): take the argument directions of package subroutines from their declarations by @tignear in https://github.com/celox-sim/celox/pull/4896
* perf(sv): the tiered backend's baseline stage compiles the program itself when it changes nothing by @tignear in https://github.com/celox-sim/celox/pull/4903
* perf(sv): complete the dispatchers of imported classes instead of lowering them again by @tignear in https://github.com/celox-sim/celox/pull/4904
* perf(sv): the simulator reads the runtime program its backend keeps instead of a copy by @tignear in https://github.com/celox-sim/celox/pull/4907
* fix(sv): lower the classes of a package again after a specialization they name waited by @tignear in https://github.com/celox-sim/celox/pull/4909
* perf(sv): the copies of a state layout share its object tables by @tignear in https://github.com/celox-sim/celox/pull/4910
* perf(sv): share the subroutines a scope takes from the packages instead of copying them by @tignear in https://github.com/celox-sim/celox/pull/4913
* perf(settle): guard counter updates with the event that increments them by @tignear in https://github.com/celox-sim/celox/pull/4893
* perf(x86): merge consecutive update blocks with the same register predicate by @tignear in https://github.com/celox-sim/celox/pull/4898
* chore(deps): update rust toolchain to 2218bb2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4915
* perf(settle): mark only the partitions reading or writing the bits a store changes by @tignear in https://github.com/celox-sim/celox/pull/4918
* chore(deps): update pnpm to v12.23.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4922
* perf(slt): group adjacent input-free settle assignments by @tignear in https://github.com/celox-sim/celox/pull/4919
* perf(slt): propagate constant elements through statically indexed arrays by @tignear in https://github.com/celox-sim/celox/pull/4921
* perf(scheduler): the flagged NBA sites of a publication share one wait check by @tignear in https://github.com/celox-sim/celox/pull/4925
* perf(sv): link the state of the packages the rounds analyzed instead of analyzing them again by @tignear in https://github.com/celox-sim/celox/pull/4928
* perf(sv): schedule without the lowered modules while a level list is left to demote by @tignear in https://github.com/celox-sim/celox/pull/4927
* chore(deps): update rust crate blake3 to v1.8.8 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4931
* fix(sv): randomize objects of classes other packages derive through base handles by @tignear in https://github.com/celox-sim/celox/pull/4933
* perf(scheduler): compile a large scan of the waits once, as a callee by @tignear in https://github.com/celox-sim/celox/pull/4935
* perf(native): bind the compiled scheduler's calls in the copy its compile makes by @tignear in https://github.com/celox-sim/celox/pull/4936
* perf(sir): form a join's correlated facts once per change of the join by @tignear in https://github.com/celox-sim/celox/pull/4938
* perf(sv): a package's state module carries only what its initializers reach by @tignear in https://github.com/celox-sim/celox/pull/4944
* perf(scheduler): observe a large wait once, as a callee by @tignear in https://github.com/celox-sim/celox/pull/4946
* perf(sv): make the declarations of a requested package specialization at once by @tignear in https://github.com/celox-sim/celox/pull/4948
* chore(deps): update rust toolchain to b444040 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4950
* ci(deps): Bump github/codeql-action/analyze from 4.39.3 to 4.39.5 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4941
* ci(deps): Bump cachix/install-nix-action from 31.11.5 to 32.1.0 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4942
* chore(deps): update dependency monaco-editor to ^0.58.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4957
* perf(native): compile an FF task too large for one function as chunks run in order by @tignear in https://github.com/celox-sim/celox/pull/4960
* perf(sv): a package's state module carries only the locals its code names by @tignear in https://github.com/celox-sim/celox/pull/4964
* chore(deps): update dependency chart.js to v4.6.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4966
* chore(deps): update rust toolchain to v1.100.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4967
* fix(frontend-core): share a clock domain through two-state port conversions by @tignear in https://github.com/celox-sim/celox/pull/4969
* fix(frontend-core): count package initializer processes in scheduler slots by @tignear in https://github.com/celox-sim/celox/pull/4970
* fix(sv-analyzer): reject a class declared in an interface however it is elaborated by @tignear in https://github.com/celox-sim/celox/pull/4971
* perf(sv): analyze each package once, with the specializations it asks for declared at once by @tignear in https://github.com/celox-sim/celox/pull/4959
* test(native): check that native images are the same for every build and compile thread count by @tignear in https://github.com/celox-sim/celox/pull/5009
* fix(sv): report the errors of subroutines that nothing calls by @tignear in https://github.com/celox-sim/celox/pull/4979
* perf(x86): build the spill plan's live-in and spilled sets without decoding and re-sorting them by @tignear in https://github.com/celox-sim/celox/pull/4982
* perf(x86): build the spill plan's live-in and spilled sets without decoding and re-sorting them by @tignear in https://github.com/celox-sim/celox/pull/5002
* fix(sv): start hidden event copies at the initialized value by @tignear in https://github.com/celox-sim/celox/pull/4972
* perf(x86): keep the spill plan's spilled sets as small deltas of the next-use rows' shared keys by @tignear in https://github.com/celox-sim/celox/pull/5003
* fix(sv): follow a retargeted virtual interface in class property waits by @tignear in https://github.com/celox-sim/celox/pull/4973
* perf(sv): modules carry only the code they reach by @tignear in https://github.com/celox-sim/celox/pull/5017
* fix(scheduler): run processes an NBA update wakes before its domains by @tignear in https://github.com/celox-sim/celox/pull/4974
* perf(scheduler): replay host writes after a host service in one callee when the replay is large by @tignear in https://github.com/celox-sim/celox/pull/5023
* refactor(native): let a scheduler callee call other callees by @tignear in https://github.com/celox-sim/celox/pull/5025
* perf(sv): specializations of package class templates are made from the package's facts by @tignear in https://github.com/celox-sim/celox/pull/5027
* chore(deps): update dependency @biomejs/biome to v2.6.9 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5034
* ci: keep the Mergify CLI installs from failing on GitHub release downloads by @tignear in https://github.com/celox-sim/celox/pull/5012
* perf(scheduler): run a large kernel run in a callee of its own by @tignear in https://github.com/celox-sim/celox/pull/5033
* perf(x86): compute the reload snapshots' phi equations when they are read by @tignear in https://github.com/celox-sim/celox/pull/5040
* chore(deps): update dependency @types/node to v26.6.7 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5046
* chore(deps): update rust toolchain to 5543c39 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5045
* ci(deps): Bump minimatch and vscode-languageclient in /lydite/editor/vscode by @dependabot[bot] in https://github.com/celox-sim/celox/pull/5048
* fix(slt): preserve unevaluated constant drivers across module ports by @tignear in https://github.com/celox-sim/celox/pull/5051
* fix(sv): validate ranged enumerator names and bounds by @tignear in https://github.com/celox-sim/celox/pull/5055
* feat(sv): support compound genvar updates by @tignear in https://github.com/celox-sim/celox/pull/5058
* fix(optimizer): preserve working stores read by whole-array copies by @tignear in https://github.com/celox-sim/celox/pull/5052
* feat(sv): resolve procedural disable targets in named blocks by @tignear in https://github.com/celox-sim/celox/pull/5064
* feat(sv): elaborate UDP instance arrays and output drive strengths by @tignear in https://github.com/celox-sim/celox/pull/5075
* feat(sv): simulate pull sources and MOS switch primitives by @tignear in https://github.com/celox-sim/celox/pull/5076
* feat(sv): resolve local bidirectional switch networks by @tignear in https://github.com/celox-sim/celox/pull/5077
* feat(sv): execute ordered named-event waits by @tignear in https://github.com/celox-sim/celox/pull/5071
* feat(sv): capture variable nonblocking assignment delays by @tignear in https://github.com/celox-sim/celox/pull/5072
* fix(sv): preserve module-qualified names under local shadowing by @tignear in https://github.com/celox-sim/celox/pull/5079
* fix(test-suite): retain generated C++ errors from Verilator builds by @tignear in https://github.com/celox-sim/celox/pull/5070
* chore(deps): update dependency lefthook to v2.2.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5099
* chore(deps): update dependency @types/node to v26.6.10 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5095
* feat(sv): parse SystemVerilog design configurations by @tignear in https://github.com/celox-sim/celox/pull/5053
* test(sim): control native promotion in the suspended-call test by @tignear in https://github.com/celox-sim/celox/pull/5105
* feat(sv): format strings into fixed-size unpacked byte arrays by @tignear in https://github.com/celox-sim/celox/pull/5103
* feat(sv): write formatted text to byte queues and dynamic arrays by @tignear in https://github.com/celox-sim/celox/pull/5106
* feat(sv): read format strings from unpacked byte arrays by @tignear in https://github.com/celox-sim/celox/pull/5107
* feat(sv): scan formatted input from unpacked byte sequences by @tignear in https://github.com/celox-sim/celox/pull/5108
* feat(sv): read string fields with sscanf and fscanf by @tignear in https://github.com/celox-sim/celox/pull/5109
* feat(sv): scan unformatted binary words with %u and %z by @tignear in https://github.com/celox-sim/celox/pull/5111
* feat(sv): support enum methods on packed array elements by @tignear in https://github.com/celox-sim/celox/pull/5056
* feat(sv): accept runtime suffixes in $timeformat by @tignear in https://github.com/celox-sim/celox/pull/5121
* chore(deps): update vitest monorepo to v5.1.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5139
* test(sv): recognize retained scan and enum comparison results by @tignear in https://github.com/celox-sim/celox/pull/5145
* feat(sv): elaborate static checker assertions by @tignear in https://github.com/celox-sim/celox/pull/5054
* perf(sv): lower only the constant functions constant expressions call by @tignear in https://github.com/celox-sim/celox/pull/5039
* feat(sv): read the covergroup strobe type option by @tignear in https://github.com/celox-sim/celox/pull/5122
* fix(sv): evaluate assignment-operator target indices once, and run the system tasks of runtime calls by @tignear in https://github.com/celox-sim/celox/pull/5133
* feat(sv): evaluate reductions in parameter expressions by @tignear in https://github.com/celox-sim/celox/pull/5063
* fix(sv): preserve callee array storage across suspended calls by @tignear in https://github.com/celox-sim/celox/pull/5199
* feat(sv): sample fixed arrays across clock ticks by @tignear in https://github.com/celox-sim/celox/pull/5200
* chore(deps): update dependency @types/node to v26.6.11 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5204
* chore(deps): update dependency lefthook to v2.2.4 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5209
* test(sv): recognize retained strobe and parameter reduction results by @tignear in https://github.com/celox-sim/celox/pull/5169
* test(sv): list the retained strobe-option and real-reduction failures by @tignear in https://github.com/celox-sim/celox/pull/5212
* fix(sv): reject calls of methods of objects in constant operands of selects, replications and streams by @tignear in https://github.com/celox-sim/celox/pull/5175
* chore(deps): update rust crate sha2 to v0.11.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5210
* feat(sv): implement stochastic queue tasks and statistics by @tignear in https://github.com/celox-sim/celox/pull/5146
* chore(deps): update dependency vite to v8.4.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5219
* chore(deps): update pnpm to v12.24.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5220
* fix(sv): count declared dimensions of unpacked structures by @tignear in https://github.com/celox-sim/celox/pull/5170
* feat(sv): query fixed inner dimensions of dynamic containers by @tignear in https://github.com/celox-sim/celox/pull/5171
* fix(sv): diagnose array queries on dynamic array type names by @tignear in https://github.com/celox-sim/celox/pull/5172
* fix(sv): scan constant calls in later indices of multidimensional interface arrays by @tignear in https://github.com/celox-sim/celox/pull/5226
* perf(heap): store an element into a container nothing else shares in place by @tignear in https://github.com/celox-sim/celox/pull/5211
* fix(sv): preserve NUL bytes in formatted integral and byte-array outputs by @tignear in https://github.com/celox-sim/celox/pull/5112
* feat(sv): write packed binary words with %u and %z by @tignear in https://github.com/celox-sim/celox/pull/5113
* feat(sv): scan word fields into fixed byte arrays by @tignear in https://github.com/celox-sim/celox/pull/5114
* fix(sv): accept enum methods of method results and type operators in constant operands by @tignear in https://github.com/celox-sim/celox/pull/5225
* ci(deps): Bump minimatch and @google-automations/git-file-utils in /scripts/release-please by @dependabot[bot] in https://github.com/celox-sim/celox/pull/5216
* test(sv): retain external results for strength and switch cases by @tignear in https://github.com/celox-sim/celox/pull/5097
* feat(sv): preserve four-state values in hierarchical parameter reads by @tignear in https://github.com/celox-sim/celox/pull/5080
* ci(deps): Bump github/codeql-action/init from 4.39.3 to 4.39.5 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4943
* feat(sv): select typical values in min:typ:max expressions by @tignear in https://github.com/celox-sim/celox/pull/5087
* test(veryl): retain the Veryl suite's results of Verilator 5.054 and xezim 0.11.4 by @tignear in https://github.com/celox-sim/celox/pull/5224
* chore(deps): update rust toolchain to 65e6dc6 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5198
* fix(deps): update napi-rs and emnapi compatibility by @renovate[bot] in https://github.com/celox-sim/celox/pull/2851
* fix(deps): update rust crate wasmtime to v51 by @renovate[bot] in https://github.com/celox-sim/celox/pull/4477
* ci(deps): Bump mergifyio/gha-mergify-ci from 27 to 31 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/4538
* feat(sv): accept runtime strings in plusargs queries by @tignear in https://github.com/celox-sim/celox/pull/5148
* chore(deps): update rust crate blake3 to v1.8.9 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5256
* fix(sv): preserve the full value of wildcard associative array keys by @tignear in https://github.com/celox-sim/celox/pull/5186
* feat(sv): support unbounded endpoints in inside ranges by @tignear in https://github.com/celox-sim/celox/pull/5065
* perf(sv): run delayed continuous assignments in the compiled scheduler by @tignear in https://github.com/celox-sim/celox/pull/5250
* feat(sv): order arrays by full-width keys and iterator indices by @tignear in https://github.com/celox-sim/celox/pull/5078
* feat(sv): scan word fields into byte queues and dynamic arrays by @tignear in https://github.com/celox-sim/celox/pull/5115
* test(sv): assert continuous_delay_last_pending_change after the first propagation by @tignear in https://github.com/celox-sim/celox/pull/5266
* chore(deps): update rust toolchain to 1928353 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5265
* fix(sv): evaluate runtime dimension selectors in $size by @tignear in https://github.com/celox-sim/celox/pull/5173
* feat(sv): load memory words from string literals by @tignear in https://github.com/celox-sim/celox/pull/5126
* feat(sv): support real value plusargs conversions by @tignear in https://github.com/celox-sim/celox/pull/5149
* feat(sv): scan scalar net strengths with %v by @tignear in https://github.com/celox-sim/celox/pull/5116
* fix(sv): bind quoted memory addresses as packed integers by @tignear in https://github.com/celox-sim/celox/pull/5127
* feat(sv): query the bounds of integral associative arrays by @tignear in https://github.com/celox-sim/celox/pull/5174
* feat(sv): scan time fields with the active time format by @tignear in https://github.com/celox-sim/celox/pull/5150
* fix(sv): query the current character bounds of strings by @tignear in https://github.com/celox-sim/celox/pull/5176
* feat(sv): scan the current hierarchical path with %m by @tignear in https://github.com/celox-sim/celox/pull/5117
* chore(deps): update napi-rs and emnapi compatibility to v2.0.0-beta.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5277
* fix(sv): count string dimensions in dynamic containers by @tignear in https://github.com/celox-sim/celox/pull/5177
* feat(sv): resolve let declarations in procedural scopes by @tignear in https://github.com/celox-sim/celox/pull/5088
* fix(sv): write scanned words through selected byte rows by @tignear in https://github.com/celox-sim/celox/pull/5151
* feat(sv): monitor string variables with $fmonitor by @tignear in https://github.com/celox-sim/celox/pull/5283
* fix(sv): measure the current bit-stream size of strings by @tignear in https://github.com/celox-sim/celox/pull/5282
* fix(sv): query declared dimensions of real array operands by @tignear in https://github.com/celox-sim/celox/pull/5188
* feat(sv): select dynamic container dimensions at runtime by @tignear in https://github.com/celox-sim/celox/pull/5182
* feat(sv): resolve let declarations in generate scopes by @tignear in https://github.com/celox-sim/celox/pull/5061
* ci(bench): measure scheduler scaling and RTLMeter designs on CodSpeed by @tignear in https://github.com/celox-sim/celox/pull/4380
* feat(sv): select design roots and bind cells from configurations by @tignear in https://github.com/celox-sim/celox/pull/5069
* feat(sv): schedule controlled nonblocking named-event triggers by @tignear in https://github.com/celox-sim/celox/pull/5073
* feat(sv): compare string ranges in inside expressions and statements by @tignear in https://github.com/celox-sim/celox/pull/5089
* feat(sv): write dynamic and associative memories to files by @tignear in https://github.com/celox-sim/celox/pull/5128
* fix(sv): bind packed union elements in assignment patterns by @tignear in https://github.com/celox-sim/celox/pull/5081
* feat(sv): measure dynamic container bit-stream sizes at runtime by @tignear in https://github.com/celox-sim/celox/pull/5152
* feat(sv): read file lines into packed integral buffers by @tignear in https://github.com/celox-sim/celox/pull/5123
* fix(sv): preserve unknown associative bounds in conditions by @tignear in https://github.com/celox-sim/celox/pull/5190
* fix(sv): reject dimension queries on string type identifiers by @tignear in https://github.com/celox-sim/celox/pull/5193
* fix(sv): query declared dimensions of class handle arrays by @tignear in https://github.com/celox-sim/celox/pull/5194
* fix(sv): query the declared dimensions of fixed string arrays by @tignear in https://github.com/celox-sim/celox/pull/5195
* chore(deps): update rust toolchain to 3c1261f by @renovate[bot] in https://github.com/celox-sim/celox/pull/5298
* chore(deps): update mbx to 2.0.0 by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/5300
* feat(sv): retain module bindings captured by let expressions by @tignear in https://github.com/celox-sim/celox/pull/5096
* feat(sv): read scaled time fields with %t by @tignear in https://github.com/celox-sim/celox/pull/5118
* feat(sv): search fixed unpacked arrays in inside expressions by @tignear in https://github.com/celox-sim/celox/pull/5098
* feat(sv): support fixed-size unpacked arrays of chandles by @tignear in https://github.com/celox-sim/celox/pull/5062
* feat(sv): bind individual module instances from configurations by @tignear in https://github.com/celox-sim/celox/pull/5090
* feat(sv): write file text results to properties and container elements by @tignear in https://github.com/celox-sim/celox/pull/5125
* fix(sv): preserve signed bounds of fixed array properties by @tignear in https://github.com/celox-sim/celox/pull/5159
* feat(sv): load memory data into dynamic arrays and queues by @tignear in https://github.com/celox-sim/celox/pull/5130
* fix(sv): check enum words in fixed-array memory loads by @tignear in https://github.com/celox-sim/celox/pull/5131
* fix(sv): validate wide and four-state enum memory words by @tignear in https://github.com/celox-sim/celox/pull/5132
* fix(sv): validate associative memory addresses as they are read by @tignear in https://github.com/celox-sim/celox/pull/5136
* feat(sv): support multidimensional fixed array class properties by @tignear in https://github.com/celox-sim/celox/pull/5161
* feat(sv): support real members of unpacked structures by @tignear in https://github.com/celox-sim/celox/pull/5068
* feat(sv): read parameters through elaborated generate scopes by @tignear in https://github.com/celox-sim/celox/pull/5091
* feat(sv): select hierarchical parameters in their declared packed dimensions by @tignear in https://github.com/celox-sim/celox/pull/5094
* feat(sv): read real parameters through instance and generate paths by @tignear in https://github.com/celox-sim/celox/pull/5100
* feat(sv): schedule rise, fall and turn-off delays on continuous drivers by @tignear in https://github.com/celox-sim/celox/pull/5082
* feat(sv): elaborate module and specify-block timing constants by @tignear in https://github.com/celox-sim/celox/pull/5083
* feat(sv): simulate scalar specify module paths by @tignear in https://github.com/celox-sim/celox/pull/5084
* feat(sv): select scalar module path delays by condition by @tignear in https://github.com/celox-sim/celox/pull/5185
* fix(sv): iterate declared fixed row bounds in container foreach loops by @tignear in https://github.com/celox-sim/celox/pull/5164
* feat(sv): allow multidimensional fixed rows in dynamic containers by @tignear in https://github.com/celox-sim/celox/pull/5165
* feat(sv): copy multidimensional arrays across fixed array storage by @tignear in https://github.com/celox-sim/celox/pull/5166
* fix(sv): measure bit-stream sizes of fixed string arrays by @tignear in https://github.com/celox-sim/celox/pull/5155
* fix(sv): measure bit-stream sizes of dynamically sized structures by @tignear in https://github.com/celox-sim/celox/pull/5158
* fix(sv): measure arrays of dynamically sized records by @tignear in https://github.com/celox-sim/celox/pull/5160
* feat(sv): support fixed arrays of records with string members by @tignear in https://github.com/celox-sim/celox/pull/5167
* feat(sv): copy stored fixed arrays into dynamic arrays and queues by @tignear in https://github.com/celox-sim/celox/pull/5168
* feat(sv): copy dynamic arrays and queues into fixed record arrays by @tignear in https://github.com/celox-sim/celox/pull/5181
* feat(sv): schedule event-controlled updates and mixed event waits by @tignear in https://github.com/celox-sim/celox/pull/5074
* feat(sv): support real counts in repeated event controls by @tignear in https://github.com/celox-sim/celox/pull/5196
* feat(sv): apply configuration parameter assignments during elaboration by @tignear in https://github.com/celox-sim/celox/pull/5093
* feat(sv): select qualified parent parameters in configurations by @tignear in https://github.com/celox-sim/celox/pull/5101
* feat(sv): bind individual instances with work library search rules by @tignear in https://github.com/celox-sim/celox/pull/5102
* chore(deps): update rust toolchain to 3634862 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5317
* feat(sv): support fixed arrays of dynamic arrays and queues by @tignear in https://github.com/celox-sim/celox/pull/5189
* chore(deps): update pnpm to v12.25.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5322
* ci(deps): Bump updatecli/updatecli-action from 3.11.0 to 3.13.0 by @dependabot[bot] in https://github.com/celox-sim/celox/pull/5324
* docs(sv): omit fully supported rows from partial support tables by @tignear in https://github.com/celox-sim/celox/pull/5327
* test(xezim): verify with the 0.11.7 release by @tignear in https://github.com/celox-sim/celox/pull/5329
* fix(test-suite): preserve Z bits in xezim stimulus by @tignear in https://github.com/celox-sim/celox/pull/5331
* fix(test-suite): recognize source-located xezim constant-expression diagnostics by @tignear in https://github.com/celox-sim/celox/pull/5332
* fix(test-suite): settle initial xezim inputs before two-state stimulus by @tignear in https://github.com/celox-sim/celox/pull/5333
* test(test-suite): validate external comparison evidence against xezim 0.11.7 by @tignear in https://github.com/celox-sim/celox/pull/5334
* chore(deps): update rust toolchain to d1fd660 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5337
* feat(sv): support fixed arrays of associative arrays by @tignear in https://github.com/celox-sim/celox/pull/5338
* feat(sv): support guarded and multi-edge always_ff procedures by @tignear in https://github.com/celox-sim/celox/pull/5336
* feat(sv): support multiple fixed dimensions around variable-size arrays by @tignear in https://github.com/celox-sim/celox/pull/5343
* feat(sv): support real constant clocking skews by @tignear in https://github.com/celox-sim/celox/pull/5345
* docs(sv): correct verified string support and union pattern scope by @tignear in https://github.com/celox-sim/celox/pull/5348
* feat(sv): accept fixed arrays as sequence operands by @tignear in https://github.com/celox-sim/celox/pull/5347
* feat(sv): reduce wide integral array elements by @tignear in https://github.com/celox-sim/celox/pull/5349
* feat(sv): execute code after randsequence rule weights by @tignear in https://github.com/celox-sim/celox/pull/5351
* feat(sv): return wide associative indices from array locators by @tignear in https://github.com/celox-sim/celox/pull/5354
* feat(sv): support selects and replication in module path guards by @tignear in https://github.com/celox-sim/celox/pull/5355
* feat(sv): evaluate discarded array locator calls by @tignear in https://github.com/celox-sim/celox/pull/5358
* feat(sv): lift the fixed instance array size limit by @tignear in https://github.com/celox-sim/celox/pull/5359
* fix(sv): allow constant selects of large array parameters by @tignear in https://github.com/celox-sim/celox/pull/5362
* feat(sv): support integral specparams in module path guards by @tignear in https://github.com/celox-sim/celox/pull/5363
* feat(sv): allow local signals in module path conditions by @tignear in https://github.com/celox-sim/celox/pull/5366
* feat(sv): preserve wide four-state struct member constants by @tignear in https://github.com/celox-sim/celox/pull/5367
* fix(sv): honor coverage bin counts beyond 4096 by @tignear in https://github.com/celox-sim/celox/pull/5370
* docs(sv): correct wide array ordering support by @tignear in https://github.com/celox-sim/celox/pull/5375
* chore(deps): update rust toolchain to 00937ce by @renovate[bot] in https://github.com/celox-sim/celox/pull/5372
* feat(sv): support wide integral covergroup bin sets by @tignear in https://github.com/celox-sim/celox/pull/5374
* feat(sv): preserve wide unpacked array parameter elements by @tignear in https://github.com/celox-sim/celox/pull/5373
* feat(sv): unpacked unions of integral members by @tignear in https://github.com/celox-sim/celox/pull/3365
* chore(deps): update mbx to 2.0.1 by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/5380
* fix(sv): initialize unpacked unions from their first member by @tignear in https://github.com/celox-sim/celox/pull/5383
* chore(deps): update dependency @playwright/test to v1.65.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5386
* feat(sv): support chandle and unpacked union payloads in tagged unions by @tignear in https://github.com/celox-sim/celox/pull/5384
* feat(sv): support real and dynamic array members in unpacked tagged unions by @tignear in https://github.com/celox-sim/celox/pull/5389
* feat(sv): support real and shortreal elements in dynamic arrays by @tignear in https://github.com/celox-sim/celox/pull/5391
* feat(sv): pass and return fixed arrays of strings in subroutines by @tignear in https://github.com/celox-sim/celox/pull/5392
* ci: update the sv-tests revision from upstream dashboard builds by @tignear in https://github.com/celox-sim/celox/pull/5394
* chore(deps): update pnpm to v12.26.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5399
* feat(waveform): trace SystemVerilog string values in VCD and FST by @tignear in https://github.com/celox-sim/celox/pull/5395
* chore(deps): update the sv-tests revision by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/5401
* fix(sv): preserve string values in fixed-array locator methods by @tignear in https://github.com/celox-sim/celox/pull/5396
* docs: list only restrictions in the SystemVerilog partial support reference by @tignear in https://github.com/celox-sim/celox/pull/5406
* feat(api): expose SystemVerilog strings in TypeScript by @tignear in https://github.com/celox-sim/celox/pull/5404
* chore(deps): update dependency vite to v8.4.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5413
* feat(sv): support projected reductions on unpacked arrays by @tignear in https://github.com/celox-sim/celox/pull/5409
* fix(wasm): retain spill bits in wide dynamic loads by @tignear in https://github.com/celox-sim/celox/pull/5411
* feat(sv): preserve wide array locator values and comparison keys by @tignear in https://github.com/celox-sim/celox/pull/5412
* feat(sv): support locators on multidimensional fixed arrays by @tignear in https://github.com/celox-sim/celox/pull/5416
* feat(sv)!: schedule nonblocking string character writes by @tignear in https://github.com/celox-sim/celox/pull/5418
* chore(deps): update rust toolchain to 0e754f1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5422
* feat(sv): support fixed-size untagged unpacked union values by @tignear in https://github.com/celox-sim/celox/pull/5420
* feat(sv)!: stream untagged unpacked union members by @tignear in https://github.com/celox-sim/celox/pull/5421
* chore(deps): update rust crate serde_json to v1.0.157 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5423
* fix(sv-tests): refresh extended corpus counts with the upstream pin by @tignear in https://github.com/celox-sim/celox/pull/5429
* fix(sv): clip packed part-selects at array element boundaries by @tignear in https://github.com/celox-sim/celox/pull/5430
* feat(sv)!: sample past values on the global assertion clock by @tignear in https://github.com/celox-sim/celox/pull/5432
* fix(sv): reject undeclared names in compilation-unit typedef bounds by @tignear in https://github.com/celox-sim/celox/pull/5434
* feat(sv)!: diagnose literal operands of $isunbounded by @tignear in https://github.com/celox-sim/celox/pull/5436
* docs(sv-tests): record upstream fixture failures and proposed repairs by @tignear in https://github.com/celox-sim/celox/pull/5440
* feat(sv): wake procedural waiters at named sequence endpoints by @tignear in https://github.com/celox-sim/celox/pull/5441
* feat(sv)!: evaluate future samples on the next global clock tick by @tignear in https://github.com/celox-sim/celox/pull/5439
* feat(sv)!: randomize independent wide fields during constraint solving by @tignear in https://github.com/celox-sim/celox/pull/5446
* feat(sv)!: retain the charge on local trireg nets by @tignear in https://github.com/celox-sim/celox/pull/5442
* feat(sv)!: evaluate Boolean sequence repetitions by @tignear in https://github.com/celox-sim/celox/pull/5443
* feat(sv): remove fixed sequence delay and match count caps by @tignear in https://github.com/celox-sim/celox/pull/5448
* fix(sv): evaluate delay windows across sequence alternatives by @tignear in https://github.com/celox-sim/celox/pull/5454
* chore(deps): update dependency @biomejs/biome to v2.6.10 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5455
* feat(sv): resolve chained object members in constraints by @tignear in https://github.com/celox-sim/celox/pull/5456
* fix(sv): iterate the declared packed bounds of class properties by @tignear in https://github.com/celox-sim/celox/pull/5464
* feat(sv)!: record module port changes in extended VCD by @tignear in https://github.com/celox-sim/celox/pull/5459
* feat(sv): resolve bind targets across compilation units by @tignear in https://github.com/celox-sim/celox/pull/5463
* fix(sv)!: discover class specializations without a design-wide cutoff by @tignear in https://github.com/celox-sim/celox/pull/5460
* fix(sv): keep static locals of specialized methods in their owning package by @tignear in https://github.com/celox-sim/celox/pull/5461
* feat(sv)!: resolve continuous net drivers across instance boundaries by @tignear in https://github.com/celox-sim/celox/pull/5468
* test(sv-tests): record passing UVM subsystem simulations by @tignear in https://github.com/celox-sim/celox/pull/5473
* feat(sv)!: preserve references to queue elements across updates by @tignear in https://github.com/celox-sim/celox/pull/5462
* chore(deps): update rust toolchain to 33323a2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5479
* chore(deps): update rust crate parol to v5.0.6 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5480
* feat(dpi): run C stimulus with timed package task callbacks by @tignear in https://github.com/celox-sim/celox/pull/5478
* fix(deps): update dependency release-please to v17.12.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5486
* fix(sv-tests): preserve compilation units in extended file lists by @tignear in https://github.com/celox-sim/celox/pull/5489
* feat(uvm)!: read packed DUT signals through the register backdoor by @tignear in https://github.com/celox-sim/celox/pull/5481
* fix(sv): preserve scalar enum types when indexing packed arrays by @tignear in https://github.com/celox-sim/celox/pull/5490
* fix(sv): bind nested indexed members of structure arrays by @tignear in https://github.com/celox-sim/celox/pull/5494
* fix(sv): preserve division and remainder in runtime selects by @tignear in https://github.com/celox-sim/celox/pull/5495
* fix(sv): lower runtime selects with negative packed coordinates by @tignear in https://github.com/celox-sim/celox/pull/5496
* fix(sv): normalize runtime selects on packed parameters by @tignear in https://github.com/celox-sim/celox/pull/5497
* fix(sv): read packed subarrays from dynamically selected memory rows by @tignear in https://github.com/celox-sim/celox/pull/5498
* fix(slt): split unaligned reads across unpacked elements by @tignear in https://github.com/celox-sim/celox/pull/5499
* fix(opt): drop unused values when specializing mux regions by @tignear in https://github.com/celox-sim/celox/pull/5500
* feat(sv): resolve typedefs through interface ports by @tignear in https://github.com/celox-sim/celox/pull/5508
* fix(sv): preserve real values in constant function calls by @tignear in https://github.com/celox-sim/celox/pull/5507
* fix(x86): preserve high mask words at wide phi joins by @tignear in https://github.com/celox-sim/celox/pull/5510
* perf(layout): scan observer stores once when filtering state aliases by @tignear in https://github.com/celox-sim/celox/pull/5513
* feat(sv): bind typed interface ports on interface instances by @tignear in https://github.com/celox-sim/celox/pull/5515
* fix(sv): fold out-of-range reads of unpacked array elements by @tignear in https://github.com/celox-sim/celox/pull/5517
* fix(sv): elaborate interface types and generated function calls in TNOC by @tignear in https://github.com/celox-sim/celox/pull/5518
* perf(sv): reuse type-only interface views during elaboration by @tignear in https://github.com/celox-sim/celox/pull/5519
* chore(deps): update rust crate object to v0.41.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5520
* fix(sv-tests): stage ivtest runtime data in each simulation directory by @tignear in https://github.com/celox-sim/celox/pull/5524
* feat(sv): resolve default clocks for module assertions by @tignear in https://github.com/celox-sim/celox/pull/5522
* feat(sv)!: support open-ended sequence delay windows by @tignear in https://github.com/celox-sim/celox/pull/5523
* fix(x86): preserve the register operand when folding two immediates by @tignear in https://github.com/celox-sim/celox/pull/5526
* fix(sv)!: require bindings for module parameters without defaults by @tignear in https://github.com/celox-sim/celox/pull/5527
* chore(deps): update pnpm to v12.27.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5533
* fix(sv-tests): elaborate restricted Ibex and VeeR core targets by @tignear in https://github.com/celox-sim/celox/pull/5532
* fix(sv): bind container typedef widths in their declaring scope by @tignear in https://github.com/celox-sim/celox/pull/5536
* fix(sv): parse parenthesized property implications by @tignear in https://github.com/celox-sim/celox/pull/5537
* fix(sv): preserve constant operand widths in array dimensions by @tignear in https://github.com/celox-sim/celox/pull/5538
* fix(sv): separate bare decimal delays from based assignment literals by @tignear in https://github.com/celox-sim/celox/pull/5541
* fix(sv): parse attributes on subroutine calls by @tignear in https://github.com/celox-sim/celox/pull/5542
* fix(sv): honor defaults for empty named parameter assignments by @tignear in https://github.com/celox-sim/celox/pull/5545
* chore(deps): update rust toolchain to 50e7fb5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5547
* chore(deps): update dependency lefthook to v2.3.1 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5550
* chore(deps): update rust crate serde to v1.0.230 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5549
* fix(sv): hide imported package variables from hierarchical lookup by @tignear in https://github.com/celox-sim/celox/pull/5553
* fix(sv): reject nested design unit declarations in generate items by @tignear in https://github.com/celox-sim/celox/pull/5554
* fix(sv): bind hierarchical named events to their synchronization objects by @tignear in https://github.com/celox-sim/celox/pull/5555
* feat(aplite)!: construct seeded scalar models before CDCL by @tignear in https://github.com/celox-sim/celox/pull/5559
* fix(sv): report continuously driven signals in monitor output by @tignear in https://github.com/celox-sim/celox/pull/5565
* chore(deps): update rust crate rand to v0.10.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5570
* feat(aplite)!: sample projected scalar models uniformly by exact counts by @tignear in https://github.com/celox-sim/celox/pull/5560
* fix(sir): preserve truncation and four-state values in bit rewrites by @tignear in https://github.com/celox-sim/celox/pull/5563
* test(mir): validate x86-64 and AArch64 optimizer equivalence with Z3 by @tignear in https://github.com/celox-sim/celox/pull/5564
* feat(sv): bind virtual method helpers to their module instances by @tignear in https://github.com/celox-sim/celox/pull/5573
* feat(dpi): support typed function imports and open arrays by @tignear in https://github.com/celox-sim/celox/pull/5574
* chore(deps): update rust toolchain to 4e81a34 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5576
* test(optimizer): prove SIR and MIR rewrites over arbitrary programs in Lean by @tignear in https://github.com/celox-sim/celox/pull/5566
* test(optimizer): generate Lean obligations from type-checked Rust MIR by @tignear in https://github.com/celox-sim/celox/pull/5577
* fix(veryl)!: upgrade to Veryl 0.23.0 by @tignear in https://github.com/celox-sim/celox/pull/5562
* fix(veryl): update veryl crates to v0.23.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5293
* feat(sv)!: sample constrained values uniformly by default by @tignear in https://github.com/celox-sim/celox/pull/5561
* test(sir): define observable behavior for sequential execution in Lean by @tignear in https://github.com/celox-sim/celox/pull/5578
* test(sir): prove observational equivalence for the three projected rewrites by @tignear in https://github.com/celox-sim/celox/pull/5579
* test(sv): prove SIR value and operator correspondence against IEEE 1800-2023 by @tignear in https://github.com/celox-sim/celox/pull/5584
* feat(dpi): run context imports and timed callbacks from Rust and the CLI by @tignear in https://github.com/celox-sim/celox/pull/5575
* test(sv): prove one NBA batch through optimized SIR by @tignear in https://github.com/celox-sim/celox/pull/5585
* test(aplite): expand constrained random benchmarks with counted workloads by @tignear in https://github.com/celox-sim/celox/pull/5588
* perf(aplite): eliminate dependent words before exact sampling by @tignear in https://github.com/celox-sim/celox/pull/5591
* perf(aplite): factor independent constraints for exact sampling by @tignear in https://github.com/celox-sim/celox/pull/5592
* perf(aplite): rank modular products without a decision diagram by @tignear in https://github.com/celox-sim/celox/pull/5595
* perf(aplite): sample distinct words with nested exclusions by @tignear in https://github.com/celox-sim/celox/pull/5596
* perf(aplite): recover Boolean gate definitions for exact sampling by @tignear in https://github.com/celox-sim/celox/pull/5597
* fix(sv): resolve relative references to nested generate blocks by @tignear in https://github.com/celox-sim/celox/pull/5598
* fix(sv): bind super and this.super to the current object by @tignear in https://github.com/celox-sim/celox/pull/5599
* feat(sv): sample variable propagation delays on driver transitions by @tignear in https://github.com/celox-sim/celox/pull/5600
* fix(sv): scale negative real delays before unsigned time conversion by @tignear in https://github.com/celox-sim/celox/pull/5603
* feat(sv): stop active module task calls with disable by @tignear in https://github.com/celox-sim/celox/pull/5604
* fix(sv): merge shared Z bits to X in ambiguous integral conditionals by @tignear in https://github.com/celox-sim/celox/pull/5586
* test(aplite): stress exact sampling with larger instruction budgets by @tignear in https://github.com/celox-sim/celox/pull/5610
* perf(aplite): rank bounded word sums with cumulative counts by @tignear in https://github.com/celox-sim/celox/pull/5611
* test(aplite): add an opt-in SATLIB sampling survey by @tignear in https://github.com/celox-sim/celox/pull/5613
* perf(aplite): count projected Boolean clauses with cached DPLL by @tignear in https://github.com/celox-sim/celox/pull/5614
* docs(aplite): add English and Japanese solver guides to the Celox site by @tignear in https://github.com/celox-sim/celox/pull/5615
* fix(sv): resolve released wire drivers before two-state conversion by @tignear in https://github.com/celox-sim/celox/pull/5624
* feat(sv): resolve three-state logic gates with other wire drivers by @tignear in https://github.com/celox-sim/celox/pull/5627
* feat(sv): share equivalent conditional paths across module inputs by @tignear in https://github.com/celox-sim/celox/pull/5628
* feat(sv): terminate named forks and enclosing blocks on disable by @tignear in https://github.com/celox-sim/celox/pull/5629
* feat(sv): propagate defparams to descendant instances and array elements by @tignear in https://github.com/celox-sim/celox/pull/5630
* perf(aplite): reuse the original Boolean expression across uniform draws by @tignear in https://github.com/celox-sim/celox/pull/5616
* perf(aplite): count Boolean components with up to 1024 inputs by @tignear in https://github.com/celox-sim/celox/pull/5617
* test(aplite): benchmark ordinary and projected MC 2024 instances by @tignear in https://github.com/celox-sim/celox/pull/5618
* perf(aplite): rank complete parity encodings with Gaussian elimination by @tignear in https://github.com/celox-sim/celox/pull/5619
* perf(aplite): reduce projected CNFs and reconstruct eliminated bits by @tignear in https://github.com/celox-sim/celox/pull/5622
* perf(aplite): count binary clauses with separator tables by @tignear in https://github.com/celox-sim/celox/pull/5623
* test(aplite): exercise guard feasibility for Veryl combinational loops by @tignear in https://github.com/celox-sim/celox/pull/5625
* perf(aplite): count sparse ternary clauses with separator tables by @tignear in https://github.com/celox-sim/celox/pull/5626
* test(aplite): compare fresh and reused guard queries by @tignear in https://github.com/celox-sim/celox/pull/5631
* perf(aplite): eliminate hidden bits with local decision diagrams by @tignear in https://github.com/celox-sim/celox/pull/5632
* perf(aplite): narrow separator counts and release intermediate tables by @tignear in https://github.com/celox-sim/celox/pull/5633
* test(aplite): compare shared-bit span with dense table costs by @tignear in https://github.com/celox-sim/celox/pull/5634
* test(aplite): add 20 competition and 24 aggregate sampling cases by @tignear in https://github.com/celox-sim/celox/pull/5636
* perf(aplite): rank bounded sum intervals across modular wraps by @tignear in https://github.com/celox-sim/celox/pull/5637
* perf(aplite): rank large Boolean components using local separator indices by @tignear in https://github.com/celox-sim/celox/pull/5638
* perf(aplite): enumerate small projected sets with scoped SAT blockers by @tignear in https://github.com/celox-sim/celox/pull/5639
* perf(aplite): index factors and prioritize short clauses for projection by @tignear in https://github.com/celox-sim/celox/pull/5640
* docs(aplite): show how to choose and sample packet fields by @tignear in https://github.com/celox-sim/celox/pull/5641
* perf(aplite): propagate circuit inputs and sift projected diagrams by @tignear in https://github.com/celox-sim/celox/pull/5642
* perf(aplite): track candidate pivots by separator degree by @tignear in https://github.com/celox-sim/celox/pull/5655
* perf(aplite): try SAT first for tightly constrained projections by @tignear in https://github.com/celox-sim/celox/pull/5656
* test(aplite): compare MC 2024 counts with Ganak and d4 by @tignear in https://github.com/celox-sim/celox/pull/5657
* feat(sv)!: display resolved net strengths with %v and %V by @tignear in https://github.com/celox-sim/celox/pull/5649
* feat(sv): resolve MOS outputs and pass input strength through switches by @tignear in https://github.com/celox-sim/celox/pull/5653
* perf(aplite): prove full projections with local gate tables by @tignear in https://github.com/celox-sim/celox/pull/5663
* perf(aplite): retain SAT decisions when blocking projected tuples by @tignear in https://github.com/celox-sim/celox/pull/5664
* perf(aplite): group constraints by index and compare leaves directly by @tignear in https://github.com/celox-sim/celox/pull/5665
* perf(aplite): propagate paired implications in projected circuits by @tignear in https://github.com/celox-sim/celox/pull/5666
* docs(aplite): explain when to retry projected counts with more memory by @tignear in https://github.com/celox-sim/celox/pull/5667
* perf(aplite): compact diagram caches and resume Shannon expansions directly by @tignear in https://github.com/celox-sim/celox/pull/5676
* perf(aplite): enumerate narrow projections beyond 2048 Boolean inputs by @tignear in https://github.com/celox-sim/celox/pull/5677
* test(aplite): cover 150 SATLIB and 61 MC 2024 instances by @tignear in https://github.com/celox-sim/celox/pull/5678
* chore(deps): update dependency lefthook to v2.3.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5686
* chore(deps): update dependency chart.js to v4.6.3 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5685
* chore(deps): update rust toolchain to 4740c1e by @renovate[bot] in https://github.com/celox-sim/celox/pull/5662
* chore(deps): update pnpm to v12.28.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5688
* chore(deps): update dependency pyyaml to v6.0.5 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5691
* feat(sv): resolve shared wire and tri ports across instances by @tignear in https://github.com/celox-sim/celox/pull/5674
* fix(sv): preserve wide integer conversions to and from real values by @tignear in https://github.com/celox-sim/celox/pull/5679
* fix(sv): retain inherited class constants across package specialization by @tignear in https://github.com/celox-sim/celox/pull/5683
* fix(sv): compare non-ANSI port ranges after expanding typedefs by @tignear in https://github.com/celox-sim/celox/pull/5675
* fix(sv): schedule string formatting in implicit sensitivity processes by @tignear in https://github.com/celox-sim/celox/pull/5693
* fix(sv): convert scalar primitive inputs through implicit nets by @tignear in https://github.com/celox-sim/celox/pull/5694
* fix(sv): resolve hierarchical references to module enumerators by @tignear in https://github.com/celox-sim/celox/pull/5698
* feat(sv)!: resolve sequence delay expressions per instance by @tignear in https://github.com/celox-sim/celox/pull/5695
* feat(sv)!: negate single-clock sequence properties by @tignear in https://github.com/celox-sim/celox/pull/5696
* fix(sv): schedule named event triggers in implicit sensitivity blocks by @tignear in https://github.com/celox-sim/celox/pull/5700
* fix(sv): reject event handles passed as integral arguments by @tignear in https://github.com/celox-sim/celox/pull/5702
* fix(sv): preserve parameter literals in input port defaults by @tignear in https://github.com/celox-sim/celox/pull/5701
* chore(deps): update dependency vite to v8.4.2 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5721
* refactor(frontend): define direct execution plans and signal bindings by @tignear in https://github.com/celox-sim/celox/pull/5680
* refactor(frontend): bind Veryl and SystemVerilog execution plans by @tignear in https://github.com/celox-sim/celox/pull/5681
* perf(jit): run frontend plans directly and compile hot entries and schedulers by @tignear in https://github.com/celox-sim/celox/pull/5682
* perf(jit): run the native time loop between direct runtime requests by @tignear in https://github.com/celox-sim/celox/pull/5707
* chore(deps): update dependency @tybys/wasm-util to ^0.11.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5724
* perf(runtime): narrow wakeups and compile split clock updates by @tignear in https://github.com/celox-sim/celox/pull/5708
* perf(interp): load packed arrays and evaluate narrow four-state operations in place by @tignear in https://github.com/celox-sim/celox/pull/5709
* perf(interp): propagate word changes through direct combinational drivers by @tignear in https://github.com/celox-sim/celox/pull/5710
* chore(deps): update rust crate cc to v1.14.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5728
* perf(jit): stage large schedulers and cache stable feedback groups by @tignear in https://github.com/celox-sim/celox/pull/5711
* perf(runtime): narrow array writes and rearm waits between clock updates by @tignear in https://github.com/celox-sim/celox/pull/5712
* perf(sv): share generate walks and specialize array bounds during startup by @tignear in https://github.com/celox-sim/celox/pull/5713
* perf(interp): share bounded array reads and private clock observations by @tignear in https://github.com/celox-sim/celox/pull/5714
* perf(interp): track selected bits and reuse direct memory addresses by @tignear in https://github.com/celox-sim/celox/pull/5715
* perf(tiered): compile large batched schedulers after sustained activity by @tignear in https://github.com/celox-sim/celox/pull/5716
* test(bench): compare runtime costs on CPU firmware and steady workloads by @tignear in https://github.com/celox-sim/celox/pull/5717
* perf(runtime): skip edge rescans for disjoint queued NBA writes by @tignear in https://github.com/celox-sim/celox/pull/5718
* perf(jit): compile hot assignments within sparse combinational passes by @tignear in https://github.com/celox-sim/celox/pull/5720
* perf(sv): reuse expanded parser tokens for implicit net rules by @tignear in https://github.com/celox-sim/celox/pull/5730
* perf(sv): avoid repeated binding and allocation for integral literals by @tignear in https://github.com/celox-sim/celox/pull/5731
* perf(sv): form flat offsets for constant array part selects by @tignear in https://github.com/celox-sim/celox/pull/5732
* perf(sv): specialize array addresses after sizing the index by @tignear in https://github.com/celox-sim/celox/pull/5733
* perf(runtime): reuse signal views for clock edges and narrow four-state updates by @tignear in https://github.com/celox-sim/celox/pull/5734
* perf(jit): load a bit array element with one checked access by @tignear in https://github.com/celox-sim/celox/pull/5736
* perf(interp): initialize contiguous zeroed RAM ranges in a single pass by @tignear in https://github.com/celox-sim/celox/pull/5737
* perf(jit): compile signed array element accesses in the scheduler by @tignear in https://github.com/celox-sim/celox/pull/5738
* perf(interp): fold parallel scalar logic into packed operations by @tignear in https://github.com/celox-sim/celox/pull/5739
* perf(sv): avoid moving token streams for plain and line-mapped sources by @tignear in https://github.com/celox-sim/celox/pull/5741
* perf(runtime): bind wait terms to their storage and active writers by @tignear in https://github.com/celox-sim/celox/pull/5742
* perf(runtime): skip unused activation state on process wakeup by @tignear in https://github.com/celox-sim/celox/pull/5744
* perf(tiered): plan live entries before compiling dense schedulers by @tignear in https://github.com/celox-sim/celox/pull/5745
* perf(tiered): cache published processes and split edge pairs by ordinal by @tignear in https://github.com/celox-sim/celox/pull/5747
* perf(interp): reconcile only watched words reached by direct writes by @tignear in https://github.com/celox-sim/celox/pull/5748
* perf(sv): simplify array bounds from specialized generate parameters by @tignear in https://github.com/celox-sim/celox/pull/5749
* perf(runtime): rearm static single-wait processes at their known site by @tignear in https://github.com/celox-sim/celox/pull/5750
* perf(interp): index event waiters by direct write ranges by @tignear in https://github.com/celox-sim/celox/pull/5755
* perf(x86): emit four-state scalar driver expressions in one pass by @tignear in https://github.com/celox-sim/celox/pull/5756
* perf(jit): compile hot scalar drivers directly from the execution plan by @tignear in https://github.com/celox-sim/celox/pull/5757
* perf(jit): emit four-state comparisons and variable shifts directly by @tignear in https://github.com/celox-sim/celox/pull/5762
* perf(jit): emit counted four-state assignments in sparse drivers by @tignear in https://github.com/celox-sim/celox/pull/5766
* perf(x86): compile ordered sparse scheduling and change propagation by @tignear in https://github.com/celox-sim/celox/pull/5767
* fix(tiered): request only the clock transition being executed by @tignear in https://github.com/celox-sim/celox/pull/5768
* perf(tiered): schedule active continuous assignments in native batches by @tignear in https://github.com/celox-sim/celox/pull/5769
* perf(jit): compile four-state wildcard comparisons directly by @tignear in https://github.com/celox-sim/celox/pull/5772
* perf(x86): resolve local JIT branches in one encoding pass by @tignear in https://github.com/celox-sim/celox/pull/5773
* perf(tiered): publish only newly active sparse drivers by @tignear in https://github.com/celox-sim/celox/pull/5775
* perf(x86): compile four-state assignments and branches as a block by @tignear in https://github.com/celox-sim/celox/pull/5776
* perf(tiered): compile event-controlled scalar processes on demand by @tignear in https://github.com/celox-sim/celox/pull/5777
* perf(tiered): compile constant part writes in event-controlled processes by @tignear in https://github.com/celox-sim/celox/pull/5782
* perf(interp): batch strided RAM transfers in initialization loops by @tignear in https://github.com/celox-sim/celox/pull/5783
* perf(sv): share macro recursion guards and filter operator prefixes by @tignear in https://github.com/celox-sim/celox/pull/5784
* perf(tiered): compile scalar clocked bodies as sample and publish pairs by @tignear in https://github.com/celox-sim/celox/pull/5785
* perf(x86): separate sparse page assembly from scheduler publication by @tignear in https://github.com/celox-sim/celox/pull/5787
* perf(tiered): compile active sparse drivers together on the JIT worker by @tignear in https://github.com/celox-sim/celox/pull/5788
* perf(interp): track clock writes separately at sampling and publication by @tignear in https://github.com/celox-sim/celox/pull/5789
* perf(interp): share private clock broadcasts within a sampling budget by @tignear in https://github.com/celox-sim/celox/pull/5791
* perf(x86): propagate packed assignments directly from the result register by @tignear in https://github.com/celox-sim/celox/pull/5793
* perf(tiered): reconcile only the assigned bytes of packed drivers by @tignear in https://github.com/celox-sim/celox/pull/5794
* perf(x86): test two-state scalar guards in memory by @tignear in https://github.com/celox-sim/celox/pull/5795
* fix(interp): gate JIT frame resizing on the host runtime by @tignear in https://github.com/celox-sim/celox/pull/5798
* perf(tiered): skip unchanged groups in native clocked pairs by @tignear in https://github.com/celox-sim/celox/pull/5799
* perf(x86): emit bounded scalar stores to separate value and mask planes by @tignear in https://github.com/celox-sim/celox/pull/5801
* perf(tiered): compile wide nonblocking transfers in scalar clocked pairs by @tignear in https://github.com/celox-sim/celox/pull/5802
* perf(x86): emit checked indexed transfers in scalar blocks by @tignear in https://github.com/celox-sim/celox/pull/5805
* perf(tiered): sample indexed memory ports in native clocked pairs by @tignear in https://github.com/celox-sim/celox/pull/5806
* perf(interp): keep host suspensions from invalidating every waiter by @tignear in https://github.com/celox-sim/celox/pull/5807
* perf(x86): emit parity and variable bit operations for four-state words by @tignear in https://github.com/celox-sim/celox/pull/5809
* perf(tiered): lower reductions and indexed bit writes in native clocked logic by @tignear in https://github.com/celox-sim/celox/pull/5810
* perf(tiered): split large clocked pairs at complete mask words by @tignear in https://github.com/celox-sim/celox/pull/5811
* perf(x86): publish wide samples with a single change count by @tignear in https://github.com/celox-sim/celox/pull/5812
* perf(tiered): publish complete four-state samples without merging lanes by @tignear in https://github.com/celox-sim/celox/pull/5814
* perf(tiered): sample wide indexed transfers from packed rows by @tignear in https://github.com/celox-sim/celox/pull/5815
* perf(interp): reuse clock samples across mutually exclusive writes by @tignear in https://github.com/celox-sim/celox/pull/5816
* perf(interp): reuse samples of exclusive clocked memory ports by @tignear in https://github.com/celox-sim/celox/pull/5818
* perf(interp): index wait terms before allocating event counters by @tignear in https://github.com/celox-sim/celox/pull/5819
* perf(interp): pack wide parallel slices into a single store by @tignear in https://github.com/celox-sim/celox/pull/5820
* perf(runtime): sample event levels into a byte per event by @tignear in https://github.com/celox-sim/celox/pull/5823
* chore(deps): update rust toolchain to e26da0b by @renovate[bot] in https://github.com/celox-sim/celox/pull/5821
* perf(tiered): dispatch bound process code at the scheduler safe point by @tignear in https://github.com/celox-sim/celox/pull/5824
* perf(runtime): copy only event descriptors when creating a drain by @tignear in https://github.com/celox-sim/celox/pull/5825
* perf(interp): reuse interval searches for repeated scheduler writes by @tignear in https://github.com/celox-sim/celox/pull/5827
* perf(tiered): promote recurring sparse drivers earlier by @tignear in https://github.com/celox-sim/celox/pull/5828
* perf(runtime): avoid rescanning a waiter on rearm under write tracking by @tignear in https://github.com/celox-sim/celox/pull/5829
* perf(interp): track individual terms of static event waits by @tignear in https://github.com/celox-sim/celox/pull/5830
* perf(tiered): compile recurring parallel assignments in sparse passes by @tignear in https://github.com/celox-sim/celox/pull/5833
* perf(tiered): stage nonblocking event loops in one native call by @tignear in https://github.com/celox-sim/celox/pull/5834
* perf(interp): retire unchanged input gates and coalesce bit subscriptions by @tignear in https://github.com/celox-sim/celox/pull/5839
* perf(sv): keep initialized memories on their clocked ports by @tignear in https://github.com/celox-sim/celox/pull/5840
* perf(interp): evaluate four-state scalar assignments in word pairs by @tignear in https://github.com/celox-sim/celox/pull/5842
* perf(tiered): prepare clocked pairs during sparse simulator startup by @tignear in https://github.com/celox-sim/celox/pull/5843
* perf(tiered): compile sampled checks across assertion regions by @tignear in https://github.com/celox-sim/celox/pull/5846
* perf(runtime): use ordered bitmaps for runnable processes by @tignear in https://github.com/celox-sim/celox/pull/5847
* perf(runtime): skip unchanged sample copies and inline small snapshots by @tignear in https://github.com/celox-sim/celox/pull/5849
* perf(tiered): execute independent ready processes in ordered groups by @tignear in https://github.com/celox-sim/celox/pull/5852
* perf(tiered): compile one-bit four-state conversions in scalar drivers by @tignear in https://github.com/celox-sim/celox/pull/5854
* perf(runtime): skip unchanged queued slices at nonblocking publication by @tignear in https://github.com/celox-sim/celox/pull/5857
* perf(tiered): reuse native event loops across nonblocking suspensions by @tignear in https://github.com/celox-sim/celox/pull/5858
* perf(sv): reuse expression storage when binding operands by @tignear in https://github.com/celox-sim/celox/pull/5860
* perf(sv): analyze independent sibling modules in parallel by @tignear in https://github.com/celox-sim/celox/pull/5863
* perf(sv): classify preprocessing directives while lexing parser input by @tignear in https://github.com/celox-sim/celox/pull/5865
* perf(interp): forward private copies of packed buses in driver order by @tignear in https://github.com/celox-sim/celox/pull/5867
* perf(sv): bound generate views and reuse structural assignment checks by @tignear in https://github.com/celox-sim/celox/pull/5868
* perf(sv): release syntax before binding fully analyzed direct hierarchies by @tignear in https://github.com/celox-sim/celox/pull/5869
* perf(sv): reuse the initial X state of direct four-state variables by @tignear in https://github.com/celox-sim/celox/pull/5872
* perf(interp): share clock triggers across larger masked register banks by @tignear in https://github.com/celox-sim/celox/pull/5876
* perf(tiered): prepare static event processes on the sparse JIT worker by @tignear in https://github.com/celox-sim/celox/pull/5877
* perf(x86): reuse instruction encodings within large scalar JIT pages by @tignear in https://github.com/celox-sim/celox/pull/5878
* perf(interp): track sampled wait terms by their source signals by @tignear in https://github.com/celox-sim/celox/pull/5879
* perf(sv): share generated items and prepare genvar bindings once per loop by @tignear in https://github.com/celox-sim/celox/pull/5881
* perf(sv): bind repeated constant selects in generated assignments directly by @tignear in https://github.com/celox-sim/celox/pull/5884
* perf(x86): keep narrow four-state copies and guards packed in JIT code by @tignear in https://github.com/celox-sim/celox/pull/5885
* perf(sv): reuse module validation for ordinary leaf items by @tignear in https://github.com/celox-sim/celox/pull/5886
* perf(sv): reuse local plans for repeated leaf specializations by @tignear in https://github.com/celox-sim/celox/pull/5887
* perf(runtime): stage independent event processes in ordered JIT groups by @tignear in https://github.com/celox-sim/celox/pull/5888
* perf(sv): avoid redundant token walks during parsing and module discovery by @tignear in https://github.com/celox-sim/celox/pull/5891
* perf(sv): borrow item bindings and scan adjacent scope ranges in order by @tignear in https://github.com/celox-sim/celox/pull/5896
* perf(sv): reuse expression parser buffers and skip empty attributes by @tignear in https://github.com/celox-sim/celox/pull/5897
* perf(sv): limit constant call nesting checks to possible callees by @tignear in https://github.com/celox-sim/celox/pull/5898
* perf(sv): schedule loop-heavy siblings first during parallel discovery by @tignear in https://github.com/celox-sim/celox/pull/5899
* perf(sv): reuse genvar bindings between loop iterations by @tignear in https://github.com/celox-sim/celox/pull/5900
* perf(sv): reuse array bounds in generated bit copies by @tignear in https://github.com/celox-sim/celox/pull/5901
* perf(sv): bind signed genvar comparisons and updates once per loop by @tignear in https://github.com/celox-sim/celox/pull/5903
* perf(tiered): reserve direct JIT scratch when allocating the state image by @tignear in https://github.com/celox-sim/celox/pull/5905
* perf(tiered): start sparse JIT preparation while initializing the simulator by @tignear in https://github.com/celox-sim/celox/pull/5906
* perf(tiered): warm up short event loops with repeated nonblocking writes by @tignear in https://github.com/celox-sim/celox/pull/5910
* perf(runtime): reuse settled event levels when judging derived clocks by @tignear in https://github.com/celox-sim/celox/pull/5911
* perf(interp): cache disjoint constant slice writes in sequential blocks by @tignear in https://github.com/celox-sim/celox/pull/5912
* perf(tiered): stage fixed-delay nonblocking updates in event groups by @tignear in https://github.com/celox-sim/celox/pull/5913
* perf(runtime): sample adjacent four-state clocks in event order by @tignear in https://github.com/celox-sim/celox/pull/5914
* perf(x86): skip empty stretches of the sparse driver schedule by @tignear in https://github.com/celox-sim/celox/pull/5915
* perf(interp): combine independent sequential stores to a packed signal by @tignear in https://github.com/celox-sim/celox/pull/5916
* perf(sv): share the original statement tree with the assignment view by @tignear in https://github.com/celox-sim/celox/pull/5919
* perf(tiered): skip idle clock sample and publication calls by @tignear in https://github.com/celox-sim/celox/pull/5922
* perf(tiered): promote frequently selected wide assignments earlier by @tignear in https://github.com/celox-sim/celox/pull/5927
* perf(tiered): compile hot combinational feedback loops as one unit by @tignear in https://github.com/celox-sim/celox/pull/5928
* perf(interp): keep narrow four-state samples in two words by @tignear in https://github.com/celox-sim/celox/pull/5929
* perf(tiered): batch independent waits and assertions between NBA producers by @tignear in https://github.com/celox-sim/celox/pull/5930
* perf(runtime): skip empty wait scans and specialize scalar edges by @tignear in https://github.com/celox-sim/celox/pull/5931
* perf(tiered): bind compiled clock pairs directly to their domains by @tignear in https://github.com/celox-sim/celox/pull/5935
* perf(tiered): skip mask stores and dispatch on idle edges by @tignear in https://github.com/celox-sim/celox/pull/5936
* perf(runtime): reuse domain and publication lists between rounds by @tignear in https://github.com/celox-sim/celox/pull/5937
* perf(runtime): index shared waits in smaller process sets by @tignear in https://github.com/celox-sim/celox/pull/5938
* perf(runtime): compare adjacent domain counters on quiet rounds by @tignear in https://github.com/celox-sim/celox/pull/5939
* perf(interp): scan past idle feedback components in one pass by @tignear in https://github.com/celox-sim/celox/pull/5940
* perf(x86): allocate mask registers at their definitions by @tignear in https://github.com/celox-sim/celox/pull/5941
* perf(interp): track shared waits within one process word by @tignear in https://github.com/celox-sim/celox/pull/5943
* perf(jit): avoid compiling direct bodies twice during scheduler handoff by @tignear in https://github.com/celox-sim/celox/pull/5944
* perf(x86): compact state insertion metadata for each virtual register by @tignear in https://github.com/celox-sim/celox/pull/5945
* perf(interp): share private clock selects and whole-bus broadcasts by @tignear in https://github.com/celox-sim/celox/pull/5950
* perf(sv): share identical parameter environments through declaration binding by @tignear in https://github.com/celox-sim/celox/pull/5951
* perf(sv): stop retrying unresolved operands through nested casts by @tignear in https://github.com/celox-sim/celox/pull/5952
* perf(interp): reuse settled private wires for full-width event samples by @tignear in https://github.com/celox-sim/celox/pull/5953
* perf(sv): retain trivia in source spans for single execution inputs by @tignear in https://github.com/celox-sim/celox/pull/5954
* perf(sv): keep literal net directives on the single-file token path by @tignear in https://github.com/celox-sim/celox/pull/5957
* chore(deps): update rust toolchain to 5c68049 by @renovate[bot] in https://github.com/celox-sim/celox/pull/5960
* fix(jit): link nested scheduler calls with the correct state base by @tignear in https://github.com/celox-sim/celox/pull/5962
* perf(interp): share clock lanes fed by identical private bus drivers by @tignear in https://github.com/celox-sim/celox/pull/5963
* perf(x86): count four-state operands without allocating use-site lists by @tignear in https://github.com/celox-sim/celox/pull/5964
* perf(jit): share host input replay across scheduler entry and observers by @tignear in https://github.com/celox-sim/celox/pull/5965
* perf(jit): stage large scheduler loops with shared combinational code by @tignear in https://github.com/celox-sim/celox/pull/5975
* perf(x86): propagate known zero masks through scalar operations by @tignear in https://github.com/celox-sim/celox/pull/5967
* perf(sv): fold constant quotients when binding dynamic array offsets by @tignear in https://github.com/celox-sim/celox/pull/5968
* perf(jit): sample conditional array reads and fixed byte lanes in clock pairs by @tignear in https://github.com/celox-sim/celox/pull/5969
* perf(jit): lower long clocked case chains iteratively by @tignear in https://github.com/celox-sim/celox/pull/5970
* perf(jit): publish native clock pairs before preparing the complete scheduler by @tignear in https://github.com/celox-sim/celox/pull/5971
* perf(jit): prepare a driver page alongside early clock pairs by @tignear in https://github.com/celox-sim/celox/pull/5972
* perf(frontend): let the caller run one worker in parallel compile batches by @tignear in https://github.com/celox-sim/celox/pull/5976
* perf(x86): group sparse clock tests ahead of their guarded bodies by @tignear in https://github.com/celox-sim/celox/pull/5979
* refactor(sv): borrow spelling and origin when inspecting syntax tokens by @tignear in https://github.com/celox-sim/celox/pull/5982
* perf(sv): index token spellings in contiguous execution sources by @tignear in https://github.com/celox-sim/celox/pull/5983
* perf(jit): share fixed assertion yields across sparse process groups by @tignear in https://github.com/celox-sim/celox/pull/5984
* perf(cli): drain output on the host until a scheduler can batch slots by @tignear in https://github.com/celox-sim/celox/pull/5985
* perf(interpreter): publish watched word updates without big integers by @tignear in https://github.com/celox-sim/celox/pull/5986
* perf(interpreter): resolve small combinational expressions once by @tignear in https://github.com/celox-sim/celox/pull/5988
* perf(interpreter): bind ordered slice stores in sparse drivers by @tignear in https://github.com/celox-sim/celox/pull/5991
* perf(interpreter): evaluate wide bitwise drivers in word-sized lanes by @tignear in https://github.com/celox-sim/celox/pull/5995
* perf(jit): keep clock samples across unrelated runtime writes by @tignear in https://github.com/celox-sim/celox/pull/5996
* perf(interpreter): retain clocked assignments across idle edges by @tignear in https://github.com/celox-sim/celox/pull/5997
* perf(interpreter): evaluate four-state guards in words by @tignear in https://github.com/celox-sim/celox/pull/5998
* fix(scheduler): sample coincident derived edges before NBA updates by @tignear in https://github.com/celox-sim/celox/pull/5999
* fix(interpreter): preserve level events across the first settle by @tignear in https://github.com/celox-sim/celox/pull/6000
* perf(jit): reuse bound clock samples outside compiler dispatch by @tignear in https://github.com/celox-sim/celox/pull/6003
* perf(jit): run bound assignments directly during sparse warmup by @tignear in https://github.com/celox-sim/celox/pull/6004
* perf(interpreter): fuse single-bit reads with four-state operations by @tignear in https://github.com/celox-sim/celox/pull/6005
* fix(scheduler): sample edges raised by host writes before domains commit by @tignear in https://github.com/celox-sim/celox/pull/6010
* fix(deps): update rust crate itertools to 0.16.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/6008
* perf(scheduler): reuse the pending edge scan for the first domain wave by @tignear in https://github.com/celox-sim/celox/pull/6011
* perf(interpreter): bind four-state destinations and write slices by word by @tignear in https://github.com/celox-sim/celox/pull/6012
* perf(jit): avoid compiling individual assignments while a page is pending by @tignear in https://github.com/celox-sim/celox/pull/6015
* perf(interpreter): propagate single-word assignments in the bound evaluator by @tignear in https://github.com/celox-sim/celox/pull/6020
* perf(jit): wait for reuse before preparing large sparse processes by @tignear in https://github.com/celox-sim/celox/pull/6021
* perf(jit): keep the current sparse pending word in a register by @tignear in https://github.com/celox-sim/celox/pull/6022
* perf(jit): share sparse listener tests across pending blocks by @tignear in https://github.com/celox-sim/celox/pull/6026
* perf(jit): prepare short staged NBA bodies during sparse warmup by @tignear in https://github.com/celox-sim/celox/pull/6027
* perf(interpreter): bind wide reductions and concatenated bitwise operands by @tignear in https://github.com/celox-sim/celox/pull/6028
* chore(deps): update pnpm to v12.29.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/6033
* perf(runtime): skip diagnostic event scans when no site can be fatal by @tignear in https://github.com/celox-sim/celox/pull/6032
* fix(interpreter): preserve private nets selected by source waveform tasks by @tignear in https://github.com/celox-sim/celox/pull/6034
* perf(interpreter): prune unused private combinational assignments by @tignear in https://github.com/celox-sim/celox/pull/6036
* perf(interpreter): skip idle clock groups writing disjoint packed lanes by @tignear in https://github.com/celox-sim/celox/pull/6039
* perf(jit): dispatch sparse driver gaps at the producing instruction by @tignear in https://github.com/celox-sim/celox/pull/6040
* perf(jit): share a sampled one-bit guard between adjacent clocked statements by @tignear in https://github.com/celox-sim/celox/pull/6041
* perf(jit): sample exhaustive clock assignments into one value slot by @tignear in https://github.com/celox-sim/celox/pull/6042
* perf(interpreter): transpose four-state bit arrays in 8 by 8 tiles by @tignear in https://github.com/celox-sim/celox/pull/6047
* perf(interpreter): reuse child buffers when linking direct plans by @tignear in https://github.com/celox-sim/celox/pull/6048
* perf(interpreter): count changes in the bound four-state lane by @tignear in https://github.com/celox-sim/celox/pull/6051
* perf(interpreter): skip empty groups of pending drivers by @tignear in https://github.com/celox-sim/celox/pull/6052
* perf(interpreter): group listeners by mask on high-fanout words by @tignear in https://github.com/celox-sim/celox/pull/6054
* perf(interpreter): bind four-state logical shifts with independent counts by @tignear in https://github.com/celox-sim/celox/pull/6057
* perf(x86): compare packed four-state assignments for change counters by @tignear in https://github.com/celox-sim/celox/pull/6058
* perf(jit): emit clock literals at publication without copying each sample by @tignear in https://github.com/celox-sim/celox/pull/6059
* perf(interpreter): bind long binary chains in source order by @tignear in https://github.com/celox-sim/celox/pull/6062
* perf(jit): prepare sparse process bodies in reverse order by @tignear in https://github.com/celox-sim/celox/pull/6065
* perf(x86): specialize sparse JIT passes for a fixed end by @tignear in https://github.com/celox-sim/celox/pull/6066
* perf(sv): reuse map comparisons for generate cache lookups by @tignear in https://github.com/celox-sim/celox/pull/6069
* chore(deps): update rust toolchain to d7247da by @renovate[bot] in https://github.com/celox-sim/celox/pull/6070
* perf(interpreter): reuse clock domain writes for full publication by @tignear in https://github.com/celox-sim/celox/pull/6073
* perf(sv): share empty parameter maps after shadowing by @tignear in https://github.com/celox-sim/celox/pull/6074
* perf(interpreter): share private bit-edge waits across adjacent NBA processes by @tignear in https://github.com/celox-sim/celox/pull/6075
* perf(interpreter): inline single-use private four-state expressions by @tignear in https://github.com/celox-sim/celox/pull/6078
* perf(sv): validate ordered scope members in one bounds walk by @tignear in https://github.com/celox-sim/celox/pull/6081
* perf(jit): stage independent blocking stores with fixed nonblocking updates by @tignear in https://github.com/celox-sim/celox/pull/6082
* chore(deps): update dependency @types/node to v26.6.12 by @renovate[bot] in https://github.com/celox-sim/celox/pull/6086
* perf(sv): bind short indexed NBA loops to ordered fixed sites by @tignear in https://github.com/celox-sim/celox/pull/6084
* perf(interpreter): track nonblocking writes at publication by @tignear in https://github.com/celox-sim/celox/pull/6088
* build(deps): Bump semver in /scripts/release-please by @dependabot[bot] in https://github.com/celox-sim/celox/pull/6017
* fix(release): update the workspace dependency and lockfile for Aplite by @tignear in https://github.com/celox-sim/celox/pull/6093
* perf(sv): skip projection keys for fresh names in small scopes by @tignear in https://github.com/celox-sim/celox/pull/6092
* fix(backend): build native scheduler helpers only on their supported targets by @tignear in https://github.com/celox-sim/celox/pull/6094
* fix(release): search far enough to include breaking changes in both release trains by @tignear in https://github.com/celox-sim/celox/pull/6095
* chore(deps): update dependency @playwright/test to v1.66.0 by @renovate[bot] in https://github.com/celox-sim/celox/pull/6101
* chore(master): release aplite 0.2.0 by @celox-bot[bot] in https://github.com/celox-sim/celox/pull/5569


**Full Changelog**: https://github.com/celox-sim/celox/compare/v0.15.0...v0.16.0

---
This PR was generated with [Release Please](https://github.com/googleapis/release-please). See [documentation](https://github.com/googleapis/release-please#release-please).