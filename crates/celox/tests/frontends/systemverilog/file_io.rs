use super::*;

sv_backends! {
    @direct
    fn readmem_matches_wide_and_four_state_enum_members(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("wide.hex");
            std::fs::write(&file, "100000000000000000000000000000001 2 100000000000000000000000000000000").unwrap();
            let source = format!(r#"package p;
                typedef enum bit [255:0] {{ ZERO=0, HI=256'h100000000000000000000000000000000, NEXT }} wide_t;
                typedef enum logic [79:0] {{ CLEAR=0, CROSS=80'h000x_z000_0000_0000_0000 }} cross_t;
                typedef enum logic [3:0] {{ ONE=1, X=4'b10x1, Z=4'b10z1 }} masked_t;
            endpackage
            module Top(output bit ok);
                timeunit 1ps; timeprecision 1ps;
                import p::*;
                wide_t wide_words[3];
                cross_t mixed[2];
                masked_t codes[4], by_key[int], queue[$];
                initial $readmemh("{file}", wide_words);
                initial begin
                    #1;
                    foreach(codes[i]) codes[i]=ONE;
                    $sreadmemb(codes,3,0,"10z1 10x1 01x1 10z1");
                    queue.push_back(ONE); queue.push_back(ONE);
                    $sreadmemb(queue,0,1,"10x1 1111");
                    $sreadmemb(by_key,3,4,"10z1 01z1");
                    mixed[1]=CLEAR;
                    $sreadmemh(mixed,0,1,"000xz000000000000000 000zx000000000000000");
                    ok = mixed[0]===CROSS && mixed[1]===CLEAR && queue[0]===X && queue[1]===ONE && by_key[3]===Z && !by_key.exists(4) &&
                         wide_words[0]===NEXT && wide_words[1]===ZERO && wide_words[2]===ZERO &&
                         codes[3]===Z && codes[2]===X && codes[1]===ONE && codes[0]===ONE;
                end
            endmodule"#, file=file.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("wide_enum.sv"))], "Top").four_state(true);
        sim.run_until(2).unwrap();
        let events = sim.drain_runtime_events();
        let errors: Vec<_> = events.iter().filter_map(|event| match event {
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error => Some(String::from_utf8_lossy(&report.message)),
            _ => None,
        }).collect();
        assert_eq!(errors.len(), 5, "{events:?}");
        assert!(errors.iter().all(|msg| msg.contains("not a member of the enum element type")), "{errors:?}");
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    fn readmem_checks_fixed_enum_words_and_retains_earlier_writes(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("enum.hex");
            std::fs::write(&file, "e 2 f").unwrap();
            let source = format!(r#"module Top(output bit ok);
                timeunit 1ps; timeprecision 1ps;
                typedef enum logic signed [3:0] {{ N=-2, P=1 }} code_t;
                typedef enum bit [127:0] {{ LOW=0, HIGH=128'h80000000000000000000000000000000 }} wide_t;
                code_t fixed_words[5:3], runtime_words[2];
                wide_t wide_words[2];
                code_t [1:0] packed_pairs[1];
                initial $readmemh("{file}", fixed_words);
                initial begin
                    #1;
                    runtime_words[0]=P; runtime_words[1]=P;
                    $sreadmemb(runtime_words,1,0,"1110 1x10");
                    $sreadmemh(wide_words,0,1,"80000000000000000000000000000000 1");
                    $sreadmemh(packed_pairs,0,0,"fe");
                    ok = fixed_words[3] === N && fixed_words[4] === 4'hx &&
                         fixed_words[5] === 4'hx && runtime_words[1] === N &&
                         runtime_words[0] === P && wide_words[0] === HIGH &&
                         wide_words[1] === LOW && packed_pairs[0] === 8'hfe;
                end
            endmodule"#, file=file.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("enum_words.sv"))], "Top").four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
        let errors: Vec<_> = sim.drain_runtime_events().into_iter().filter_map(|event| match event {
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Error =>
                Some(String::from_utf8(report.message).unwrap()),
            _ => None,
        }).collect();
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors.iter().all(|message| message.contains("not a member of the enum element type")), "{errors:?}");
    }

    fn readmem_updates_existing_dynamic_queue_and_property_elements(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let input = dir.path().join("words.hex");
            std::fs::write(&input, "3x @1 z5").unwrap();
            let source = format!(r#"module Top(output bit ok);
                timeunit 1ps; timeprecision 1ps;
                class Store;
                    logic [7:0] fixed_words[5:3];
                    logic [7:0] q[$];
                endclass
                Store h;
                logic [7:0] words[];
                function automatic int grow();
                    h.q.push_back(8'h77); return 0;
                endfunction
                initial begin
                    h=new; h.q.push_back(8'h01);
                    words=new[4];
                    foreach(words[i]) words[i]=8'hee;
                    #1;
                    $readmemh("{}", words, 3, 1);
                    ok = words.size()==4 && words[3]===8'h3x && words[2]==8'hee && words[1]===8'hz5 && words[0]==8'hee;
                    $sreadmemb(h.q, grow(), 1, "11 10");
                    ok &= h.q.size()==2 && h.q[0]==3 && h.q[1]==2;
                    $sreadmemh(h.fixed_words, 4, 5, "aa 55");
                    ok &= h.fixed_words[3]===8'hxx && h.fixed_words[4]==8'haa && h.fixed_words[5]==8'h55;
                end
            endmodule"#,input.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("load_sequence.sv"))], "Top").four_state(true);
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    fn readmem_captures_property_owner_after_evaluating_bounds(sim) {
        @setup {
            let source = r#"module Top(output bit ok);
                class Store;
                    byte unsigned words[0:1];
                endclass
                Store first, second, selected;
                function automatic int select_second();
                    selected=second;
                    return 0;
                endfunction
                initial begin
                    first=new; second=new; selected=first;
                    $sreadmemh(selected.words, select_second(), 1, "1a 2b");
                    ok = (first.words[0]==0 && second.words[0]=='h1a && second.words[1]=='h2b);
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("load_owner.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    fn clocked_readmem_uses_the_property_owner_selected_by_the_bounds(sim) {
        @setup {
            let source = r#"module Top(input logic clk, output bit ok);
                class Store;
                    byte unsigned words[0:1];
                endclass
                Store first, second, selected;
                int calls;
                function automatic int select_second();
                    calls++;
                    selected=second;
                    return 0;
                endfunction
                always_ff @(posedge clk) begin
                    first=new; second=new; selected=first;
                    $sreadmemh(selected.words, select_second(), 1, "1a 2b");
                    ok <= calls==1 && first.words[0]==0 && second.words[0]=='h1a && second.words[1]=='h2b;
                end
            endmodule"#;
        }
        @build celox::Simulator::from_sv_sources(vec![(source, Path::new("clocked_owner.sv"))], "Top");
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    fn writemem_class_properties_keep_their_declared_bounds(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let up = dir.path().join("ascending.hex");
            let down = dir.path().join("descending.hex");
            let partial = dir.path().join("partial.hex");
            let source = format!(r#"module Top;
                class Store;
                    logic [7:0] up[4:5];
                    bit [7:0] down[7:5];
                endclass
                Store store;
                initial begin
                    store = new;
                    store.up[5] = 8'h55;
                    store.down[7] = 8'h11; store.down[6] = 8'h22; store.down[5] = 8'h33;
                    $writememh("{}", store.up, 4, 5);
                    $writememh("{}", store.down);
                    $writememh("{}", store.down, 7, 6);
                end
            endmodule"#, up.display(), down.display(), partial.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("fixed_dump.sv"))], "Top").four_state(true);
        sim.run_until(0).unwrap();
        assert_eq!(std::fs::read_to_string(&up).unwrap(), "xx\n55\n");
        assert_eq!(std::fs::read_to_string(&down).unwrap(), "33\n22\n11\n");
        assert_eq!(std::fs::read_to_string(&partial).unwrap(), "11\n22\n");
    }

    fn writemem_dumps_dynamic_queues_and_sparse_associative_arrays(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let sequence = dir.path().join("dynamic.hex");
            let queue = dir.path().join("queue.bin");
            let sparse = dir.path().join("sparse.hex");
            let empty = dir.path().join("empty.hex");
            let wide = dir.path().join("wide.bin");
            std::fs::write(&empty, "old content").unwrap();
            let source = format!(r#"module Top(output bit ok);
                logic [7:0] data[];
                logic [3:0] q[$];
                logic [7:0] assoc[byte], loaded[byte], missing[];
                class Store;
                    bit [3:0] words[longint unsigned];
                endclass
                Store store;
                function automatic int start_index();
                    q[1] = 4'bx01z; return 1;
                endfunction
                initial begin
                    data = new[3]; data[0] = 8'ha5; data[1] = 8'h3x; data[2] = 8'hz4;
                    $writememh("{}", data, 2, 1);
                    q.push_back(4'b0110); q.push_back(0);
                    $writememb("{}", q, start_index(), 0);
                    assoc[-3] = 8'h24; assoc[-1] = 8'ha5; assoc[4] = 8'hcc;
                    assoc[9] = 8'h11;
                    $writememh("{}", assoc, 4, -3);
                    $readmemh("{}", loaded);
                    $writememh("{}", missing);
                    store = new;
                    store.words[64'hffff_ffff_ffff_ffff] = 4'b1100;
                    store.words[0] = 4'b0110;
                    $writememb("{}", store.words);
                    ok = loaded.num() == 3 && loaded[-3] == 8'h24 && loaded[-1] == 8'ha5 && loaded[4] == 8'hcc;
                end
            endmodule"#, sequence.display(), queue.display(), sparse.display(), sparse.display(), empty.display(), wide.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("dump_containers.sv"))], "Top").four_state(true);
        sim.run_until(0).unwrap();
        assert_eq!(std::fs::read_to_string(&sequence).unwrap(), "z4\n3x\n");
        assert_eq!(std::fs::read_to_string(&queue).unwrap(), "x01z\n0110\n");
        assert_eq!(std::fs::read_to_string(&sparse).unwrap(), "@4\ncc\n@ff\na5\n@fd\n24\n");
        assert!(std::fs::read(&empty).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(&wide).unwrap(), "@0\n0110\n@ffffffffffffffff\n1100\n");
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    }

    fn memory_file_literals_select_their_address_range(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let input = dir.path().join("input.hex");
            let output = dir.path().join("output.bin");
            std::fs::write(&input, b"12 34").unwrap();
            let source = format!(r#"module Top(output bit ok);
                timeunit 1ps; timeprecision 1ps;
                bit [7:0] mem[64:67];
                initial begin
                    foreach (mem[i]) mem[i] = 8'hee;
                    #1;
                    $readmemh("""{}""", mem, "B", "\x41");
                    ok = mem[64] == 'hee && mem[65] == 'h34
                        && mem[66] == 'h12 && mem[67] == 'hee;
                    $writememb("""{}""", mem, "A", "B");
                end
            endmodule"#, input.display(), output.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("packed_address.sv"))], "Top");
        sim.run_until(2).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
        assert_eq!(std::fs::read(&output).unwrap(), b"00110100\n00010010\n");
    }

    fn closing_standard_streams_twice_is_a_runtime_error(sim) {
        @setup {
            let source = r#"module Top(output bit done);
                initial begin
                    $fclose(32'h8000_0001);
                    $fclose(32'h8000_0001);
                    done = 1;
                end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("repeat_standard_close.sv"))], "Top");
        assert!(sim.run_until(0).unwrap_err().to_string().contains("invalid or closed"));
        let done = sim.signal("done");
        assert_eq!(sim.get(done), BigUint::from(0u8));
    }

    fn scheduled_resets_keep_their_associated_clock_in_reflection(sim) {
        @setup {
            let source = r#"module Top(input bit clk, rst_n, rst, reference_rst_n,
                                      output bit low, high, reference);
                always_ff @(posedge clk or negedge rst_n) begin
                    $fwrite(1, "");
                    if (!rst_n) low <= 0; else low <= 1;
                end
                always_ff @(posedge clk or posedge rst) begin
                    $fwrite(1, "");
                    if (rst) high <= 0; else high <= 1;
                end
                always_ff @(posedge clk or negedge reference_rst_n)
                    if (!reference_rst_n) reference <= 0; else reference <= 1;
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("scheduled_reset_reflection.sv"))], "Top");
        let signals = sim.named_signals();
        for name in ["rst_n", "rst", "reference_rst_n"] {
            let signal = signals.iter().find(|signal| signal.name == name).unwrap();
            assert_eq!(signal.associated_clock.as_deref(), Some("clk"), "{name}");
        }
        assert!(signals.iter().find(|signal| signal.name == "clk").unwrap().associated_clock.is_none());
    }

    fn memory_snapshots_preserve_non_byte_element_layout(sim) {
        @setup {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("narrow_memory");
            let source = format!(r#"
                module Top;
                    logic [4:0] memory [3:1];
                    initial begin
                        memory[3] = 5'b10101;
                        memory[2] = 5'bxz101;
                        memory[1] = 5'b00111;
                        $writememb("{}", memory, 3, 1);
                    end
                endmodule
            "#, path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("narrow_memory.sv"))], "Top").four_state(true);
        sim.run_until(0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"10101\nxz101\n00111\n");
    }
    fn file_output_formats_each_instance_scope(sim) {
        @setup { let source = r#"module Child; initial $fdisplay(1, "%m"); endmodule module Top; Child first(); Child second(); endmodule"#; }
        @build celox::Simulation::from_sv_sources(vec![(source, Path::new("file_scope.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.drain_runtime_events(), vec![
            celox::RuntimeEvent::Display { message: b"Top.first".to_vec() },
            celox::RuntimeEvent::Display { message: b"Top.second".to_vec() },
        ]);
    }
    // A string variable or formal names a file by its text, and prints its
    // text, not its handle, to a file and to standard output (IEEE
    // 1800-2023 21.3.1, 21.3.2, 21.2.1.7).
    fn file_output_prints_string_variables(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("strings");
            let source = format!(r#"
                package p;
                    function automatic void report(int fd, string m);
                        $fdisplay(fd, "[%s]", m);
                    endfunction
                endpackage
                module Top;
                    string s = "abc";
                    string path = "{}";
                    string mode = "w";
                    int fd;
                    initial begin
                        fd = $fopen(path, mode);
                        $fdisplay(fd, "[%s]", s);
                        $fwrite(fd, "<%s>%0d\n", s, s.len());
                        p::report(fd, {{s, "def"}});
                        $fclose(fd);
                        $fdisplay(1, "[%s]", s);
                        p::report(1, "lit");
                    end
                endmodule
            "#, path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("file_strings.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"[abc]\n<abc>3\n[abcdef]\n");
        assert_eq!(sim.drain_runtime_events(), vec![
            celox::RuntimeEvent::Display { message: b"[abc]".to_vec() },
            celox::RuntimeEvent::Display { message: b"[lit]".to_vec() },
        ]);
    }
    fn binary_file_and_display_words_preserve_width_and_unknowns(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("words.bin");
            let source = format!(r#"
                module Top(output bit folded);
                    logic [35:0] mixed = 36'hz_123400x5;
                    localparam logic [63:0] C = $sformatf("%Z", 32'hxxxxzzzz);
                    int fd;
                    initial begin
                        folded = C == 64'h0000_ffff_ffff_ffff;
                        fd = $fopen("{}", "wb");
                        $fwrite(fd, "%U%z", mixed, mixed);
                        $fclose(fd);
                        $write("%z", mixed);
                    end
                endmodule"#, path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("words.sv"))], "Top")
            .four_state(true);
        sim.run_until(0).unwrap();
        // Native order inside each word, including the partial high word.
        let words = |data: &[u32]| data.iter().flat_map(|word| word.to_ne_bytes()).collect::<Vec<_>>();
        let z = words(&[0x1234_00f5, 0xf0, 0, 0xf]);
        let mut file = words(&[0x1234_0005, 0]);
        file.extend(&z);
        assert_eq!(std::fs::read(&path).unwrap(), file);
        assert_eq!(sim.drain_runtime_events(), [celox::RuntimeEvent::Write { message: z }]);
        assert_eq!(sim.get(sim.signal("folded")), 1u8.into());
    }

    fn descriptors_distinguish_fd_mcd_and_reuse_channels(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let a = dir.path().join("mcd_a");
            let b = dir.path().join("mcd_b");
            let c = dir.path().join("mcd_c");
            let fd = dir.path().join("fd");
            let source = format!(r#"
                module Top(output bit ok);
                  int a, b, c, fd;
                  initial begin
                    a = $fopen("{}");
                    b = $fopen("{}");
                    fd = $fopen("{}", "wb");
                    ok = a != 0 && b != 0 && (a & b) == 0 && !a[31] && !b[31] && fd[31];
                    $fdisplay(a | b, "shared:%0d", 37);
                    $fwrite(fd, "fd");
                    $fclose(a);
                    c = $fopen("{}");
                    ok = ok && a == c;
                    $fclose(b | c);
                    $fclose(fd);
                  end
                endmodule
            "#, a.display(), b.display(), fd.display(), c.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("file_descriptors.sv"))], "Top");
        sim.run_until(0).unwrap();
        let ok = sim.signal("ok");
        assert_eq!(sim.get(ok), BigUint::from(1u8));
        assert_eq!(std::fs::read(&a).unwrap(), b"shared:37\n");
        assert_eq!(std::fs::read(&b).unwrap(), b"shared:37\n");
        assert_eq!(std::fs::read(&fd).unwrap(), b"fd");
        assert!(std::fs::read(&c).unwrap().is_empty());
    }

    fn repeated_mcd_close_warns_and_still_closes_open_channels(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let a = dir.path().join("a");
            let b = dir.path().join("b");
            let c = dir.path().join("c");
            let source = format!(r#"module Top(output bit ok);
                int first, second, reused;
                initial begin
                    first = $fopen("{}");
                    second = $fopen("{}");
                    $fclose(first);
                    reused = $fopen("{}");
                    $fwrite(reused, "new file");
                    $fclose(first);
                    $fclose(reused | second);
                    $fclose(second);
                    ok = first != 0 && second != 0 && first == reused;
                end
            endmodule"#, a.display(), b.display(), c.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("repeat_mcd_close.sv"))], "Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
        assert_eq!(std::fs::read(c).unwrap(), b"new file");
        let events = sim.drain_runtime_events();
        let warnings: Vec<_> = events.iter().filter_map(|event| match event {
            celox::RuntimeEvent::Report(report) if report.severity == celox::Severity::Warning => Some(String::from_utf8_lossy(&report.message)),
            _ => None,
        }).collect();
        assert_eq!(warnings.len(), 2, "{events:?}");
        assert!(warnings[0].contains("0x00000002"), "{events:?}");
        assert!(warnings[1].contains("0x00000004"), "{events:?}");
    }

    fn files_and_memory_are_written_at_runtime(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let output = dir.path().join("output");
            let hex = dir.path().join("hex");
            let bin = dir.path().join("bin");
            let source = format!(r#"
                module Top(output bit done);
                  timeunit 1ps; timeprecision 1ps;
                  int fd;
                  logic [7:0] mem [5:3];
                  initial begin
                    mem[5] = 8'h12; mem[4] = 8'h34; mem[3] = 8'h56;
                    #1;
                    fd = $fopen("{}", "w");
                    $fdisplay(fd, "value=%h", mem[5]);
                    $fclose(fd);
                    fd = $fopen("{}", "a");
                    $fwrite(fd, "tail");
                    $fclose(fd);
                    $writememh("{}", mem, 5, 3);
                    mem[4] = 8'bxz010101;
                    $writememb("{}", mem, 4, 3);
                    done = 1;
                  end
                endmodule
            "#, output.display(), output.display(), hex.display(), bin.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source, Path::new("runtime_files.sv"))], "Top").four_state(true);
        assert!(!output.exists());
        sim.run_until(0).unwrap();
        assert!(!output.exists());
        sim.run_until(1).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"value=12\ntail");
        assert_eq!(std::fs::read(&hex).unwrap(), b"12\n34\n56\n");
        assert_eq!(std::fs::read(&bin).unwrap(), b"xz010101\n01010110\n");
    }
}

#[test]
fn edge_host_requests_require_the_timed_api() {
    let source = r#"module Top(input bit clk, output bit assigned);
      always_ff @(posedge clk) begin
        $fwrite(1, "edge");
        assigned = 1;
      end
    endmodule"#;
    let build = || Simulator::from_sv_sources(vec![(source, Path::new("edge_request.sv"))], "Top");
    let results = [
        build().build_interpreter().map(|_| ()),
        build().build_cranelift().map(|_| ()),
        build().build_wasm().map(|_| ()),
    ];
    for result in results {
        let error = result.unwrap_err();
        assert!(
            matches!(
                error.kind(),
                celox::SimulatorErrorKind::ProcessRequiresSimulation(_)
            ),
            "{error}"
        );
    }
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let error = build().build_native().map(|_| ()).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                celox::SimulatorErrorKind::ProcessRequiresSimulation(_)
            ),
            "{error}"
        );
    }
}

#[test]
fn invalid_file_descriptors_report_runtime_errors() {
    let source = r#"module Top; initial $fwrite(32'h8000ffff, "bad"); endmodule"#;
    let mut sim =
        celox::Simulation::from_sv_sources(vec![(source, Path::new("invalid_fd.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    assert!(
        sim.step()
            .unwrap_err()
            .to_string()
            .contains("invalid or closed")
    );
}

#[test]
fn writemem_requires_integral_container_words_and_keys() {
    for (declaration, operand, expected) in [
        ("int memory[string];", "memory", "without integral indices"),
        ("string memory[];", "memory", "elements are not integral"),
        (
            "typedef int words[$]; function words make(); return {}; endfunction",
            "make()",
            "not a variable",
        ),
    ] {
        let source = format!(
            r#"module Top; {declaration} initial $writememh("unused.hex", {operand}); endmodule"#
        );
        let error =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("dump_types.sv"))], "Top")
                .build_interpreter()
                .expect_err("illegal memory dump operand");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn writemem_checks_container_ranges_before_overwriting_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("existing.hex");
    std::fs::write(&output, "previous").unwrap();
    for (setup, bounds, wanted) in [
        ("", "0, 0", "outside array bounds"),
        ("values.push_back(12);", "0, 1", "outside array bounds"),
        ("values.push_back(12);", "0, 'x", "X or Z"),
    ] {
        let source = format!(
            r#"module Top;
            int values[$];
            initial begin {setup} $writememh("{}", values, {bounds}); end
        endmodule"#,
            output.display()
        );
        let mut sim =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("range.sv"))], "Top")
                .four_state(true)
                .build_interpreter()
                .unwrap();
        let error = sim.run_until(0).unwrap_err();
        assert!(error.to_string().contains(wanted), "{error}");
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "previous");
    }
}

#[test]
fn readmem_sequence_ranges_report_errors_without_resizing() {
    let dir = tempfile::tempdir().unwrap();
    let source_file = dir.path().join("words.hex");
    std::fs::write(&source_file, "a @3 f").unwrap();
    let plain = dir.path().join("plain.hex");
    std::fs::write(&plain, "5").unwrap();
    let source = format!(
        r#"module Top;
        typedef enum logic [3:0] {{ A=1, B=3 }} code_t;
        code_t codes[];
        bit [3:0] words[$], empty[];
        initial begin
            words.push_back(0); words.push_back(2);
            $readmemh("{}",words);
            $sreadmemh(words,1,2,"b c");
            codes=new[3]; codes[0]=A; codes[1]=A; codes[2]=A;
            $sreadmemh(codes,0,2,"3 7 3");
            $sreadmemb(codes,0,2,"00x1 0011 0011");
            $readmemh("{}",empty);
            $readmemh("{}",empty);
            $sreadmemh(empty,0,0,"1");
            $display("%0d %h %h %0d %h %h %h",words.size(),words[0],words[1],empty.size(),codes[0],codes[1],codes[2]);
        end
    endmodule"#,
        source_file.display(),
        source_file.display(),
        plain.display()
    );
    let mut sim = celox::Simulation::from_sv_sources(vec![(&source, Path::new("range.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    sim.run_until(0).unwrap();
    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let mut lines = Vec::new();
    for event in sim.drain_runtime_events() {
        match event {
            celox::RuntimeEvent::Report(r) if r.severity == celox::Severity::Warning => {
                warnings.push(String::from_utf8_lossy(&r.message).into_owned())
            }
            celox::RuntimeEvent::Report(r) if r.severity == celox::Severity::Error => {
                errors.push(String::from_utf8_lossy(&r.message).into_owned())
            }
            celox::RuntimeEvent::Display { message } => {
                lines.push(String::from_utf8_lossy(&message).into_owned())
            }
            _ => {}
        }
    }
    assert_eq!(lines, ["2 a 2 0 3 1 1"]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("1 words for empty destination (0 words)"));
    assert_eq!(errors.len(), 6, "{errors:?}");
    for (message, expected) in errors.iter().zip([
        "address 3",
        "outside the destination range",
        "not a member of the enum",
        "not a member of the enum",
        "address 3",
        "empty destination",
    ]) {
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn readmem_rejects_const_sequence_storage() {
    for (source, diagnostic) in [
        (
            r#"module Top; int q[$]; task automatic read_it(const ref int data[$]); $readmemh("words",data); endtask initial read_it(q); endmodule"#,
            "const ref",
        ),
        (
            r#"module Top; class C; const int q[2] = '{1,2}; endclass C obj; initial begin obj=new; $readmemh("words",obj.q); end endmodule"#,
            "assignment to const class property",
        ),
    ] {
        let error =
            celox::Simulation::from_sv_sources(vec![(source, Path::new("access.sv"))], "Top")
                .build_interpreter()
                .expect_err("immutable destination");
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn readmem_enum_members_survive_native_image_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("later.hex");
    let source = format!(
        r#"module Top(output bit ok);
        typedef enum logic [79:0] {{ A=0, B=80'h000x_z000_0000_0000_0000 }} T;
        T mem[2];
        initial $readmemh("{}", mem);
        assign ok = mem[0] === B && mem[1] === 80'hxxxxxxxxxxxxxxxxxxxx;
    endmodule"#,
        file.display()
    );
    let image =
        celox::Simulation::from_sv_sources(vec![(&source, Path::new("enum_image.sv"))], "Top")
            .four_state(true)
            .compile_native()
            .unwrap()
            .into_program_image();
    let bytes = image.to_container_bytes().unwrap();
    let restored = celox::NativeProgramImage::from_container_bytes(&bytes).unwrap();
    std::fs::write(file, "000xz000000000000000 7").unwrap();
    let mut sim = celox::Simulation::from_sv_sources(Vec::new(), "Top")
        .four_state(true)
        .build_native_from_image(restored)
        .unwrap();
    sim.run_until(0).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), BigUint::from(1u8));
    assert!(sim.drain_runtime_events().iter().any(|event| {
        matches!(event, celox::RuntimeEvent::Report(r) if r.severity == celox::Severity::Error && String::from_utf8_lossy(&r.message).contains("not a member"))
    }));
}
