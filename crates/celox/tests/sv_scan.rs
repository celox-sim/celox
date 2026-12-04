use celox::{SimBackend, Simulation};
use std::path::Path;
fn exercise<B: SimBackend>(mut simulation: Simulation<B>) {
    simulation.run_until(1).unwrap();
    for (name, expected) in [
        ("count", 3u32),
        ("a", 12),
        ("b", 255),
        ("c", b'Q' as u32),
        ("index", 2),
        ("order", 1233),
        ("first", 7),
        ("second", 8),
        ("aliased", 9),
        ("alias_count", 1),
        ("eof", u32::MAX),
        ("failure", 0),
        ("partial", 1),
        ("keep", 77),
        ("two_state", 0),
    ] {
        let signal = simulation.signal(name);
        assert_eq!(simulation.get(signal), expected.into(), "{name}");
    }
    let wide = simulation.signal("wide");
    assert_eq!(
        simulation.get(wide),
        (num_bigint::BigUint::from(1u8) << 68) - num_bigint::BigUint::from(1u8)
    );
    let unknown = simulation.signal("unknown");
    assert_eq!(
        simulation.get_four_state(unknown),
        (16u8.into(), 15u8.into())
    );
}
const SOURCE: &str = r#"module Top(output int count,a,b,c,index,order,first,second,aliased,alias_count,eof,failure,partial,keep,
    output logic [67:0] wide,output logic [7:0] unknown,output bit [7:0] two_state);
    int values[0:1];
    string source = " 12,99 ffQ";
    function automatic [31:0] scan_source(); order=order*10+1; scan_source="7 8"; endfunction
    function automatic [31:0] scan_format(); order=order*10+2; scan_format="%d%d"; endfunction
    function automatic int next_index(); order=order*10+3; next_index=index; index+=1; endfunction
    initial begin
        count=$sscanf(source,"%2d,%*d %h%c",a,b,c);
        index=0; order=0; count=count+$sscanf(scan_source(),scan_format(),values[next_index()],values[next_index()])-2;
        first=values[0];second=values[1];
        aliased=1;alias_count=$sscanf("9","%d",aliased,aliased);
        count=count+$sscanf("fffffffffffffffff","%h",wide)-1;
        count=count+$sscanf("1z","%h",unknown)-1;
        count=count+$sscanf("z","%h",two_state)-1;
        keep=77;eof=$sscanf("","%d",keep);failure=$sscanf("bad","%d",keep);
        partial=$sscanf("5bad","%d%d",a,keep);
        a=12;
    end endmodule"#;
macro_rules! backend {
    ($name:ident,$build:ident) => {
        #[test]
        fn $name() {
            exercise(
                Simulation::from_sv_sources(vec![(SOURCE, Path::new("scan.sv"))], "Top")
                    .four_state(true)
                    .$build()
                    .unwrap(),
            );
        }
    };
}
backend!(interpreter, build_interpreter);
backend!(cranelift, build_cranelift);
backend!(wasm, build_wasm);
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
backend!(native, build_native);

#[test]
fn fscanf_preserves_mismatch_lookahead_and_allows_checkpoint() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("input.txt");
    std::fs::write(&path, b"12 34Q 7").unwrap();
    let source = format!(
        r#"module Top(output int n,a,b,c,fail,last,eof);int fd;string fmt="%d";
        initial begin fd=$fopen("{}","r");n=$fscanf({{32'h12345678,fd}},fmt,a);
        n=n+$fscanf({{96'h123456789abcdef123456789,fd}},"%d",b);
        fail=$fscanf(fd,"%d",b);n=n+$fscanf(fd,"%c%d",c,last);
        eof=$fscanf(fd,"%d",b);end endmodule"#,
        path.display()
    );
    fn check<B: SimBackend>(mut simulation: Simulation<B>) {
        simulation.run_until(1).unwrap();
        for (name, value) in [
            ("n", 4u32),
            ("b", 34),
            ("a", 12),
            ("c", 81),
            ("last", 7),
            ("fail", 0),
            ("eof", u32::MAX),
        ] {
            let signal = simulation.signal(name);
            assert_eq!(simulation.get(signal), value.into(), "{name}");
        }
        simulation.checkpoint().unwrap();
        simulation.save_state().unwrap();
    }
    let build = || Simulation::from_sv_sources(vec![(&source, Path::new("scan.sv"))], "Top");
    check(build().build_interpreter().unwrap());
    check(build().build_cranelift().unwrap());
    check(build().build_wasm().unwrap());
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    check(build().build_native().unwrap());
}
#[test]
fn fscanf_word_widths_delimiters_and_string_outputs() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("words.bin");
    std::fs::write(&path, b"  abcd \xff\0Z").unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        int fd,n,ch; string text; logic [23:0] bytes_read;
        initial begin
            fd=$fopen("{}","rb"); text="keep";
            n=$fscanf(fd,"%2s%c",text,ch);
            ok=n==2 && text=="ab" && ch==8'h63;
            n=$fscanf(fd,"%*s%c%s",ch,bytes_read);
            ok &= n==2 && ch==32 && bytes_read==24'hff005a;
            n=$fscanf(fd,"%s",text); ok &= n==-1 && text=="ab";
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("scan.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn fscanf_reads_word_bytes_in_declaration_order_including_file_nuls() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("words.bin");
    std::fs::write(&path, b"\0A\xff! ABCDE ?").unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        int fd, n, ch; byte data[2:-1];
        initial begin
            fd=$fopen("{}", "rb");
            n=$fscanf(fd,"%s",data);
            ok=n==1 && {{data[2],data[1],data[0],data[-1]}}==32'h0041ff21;
            n=$fscanf(fd,"%s %c",data,ch);
            ok &= n==2 && {{data[2],data[1],data[0],data[-1]}}=="ABCD" && ch==63;
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("file_words.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn fscanf_resizes_byte_sequences_without_losing_file_nuls() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("sequence.bin");
    std::fs::write(&path, b"\0A\0\xff B\0 \0").unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        int fd,n; byte bytes[], queue_bytes[$];
        initial begin
            fd=$fopen("{}", "rb");
            n=$fscanf(fd,"%s %s",bytes,queue_bytes);
            ok=n==2 && bytes.size()==4 && {{bytes[0],bytes[1],bytes[2],bytes[3]}}==32'h004100ff
                    && queue_bytes.size()==2 && {{queue_bytes[0],queue_bytes[1]}}==16'h4200;
            n=$fscanf(fd,"%s",bytes);
            ok &= n==1 && bytes.size()==1 && bytes[0]==0;
            n=$fscanf(fd,"%s",bytes);
            ok &= n==-1 && bytes.size()==1 && bytes[0]==0;
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("sequence.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn fscanf_assigns_the_scope_at_eof_and_leaves_the_file_position_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scope.txt");
    std::fs::write(&path, b" !").unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        int fd,n,ch; string path;
        initial begin : read_file
            fd=$fopen("{}", "r");
            n=$fscanf(fd,"%m",path); ch=$fgetc(fd);
            ok=n==1 && path=="Top.read_file" && ch==32;
            n=$fscanf(fd,"%*m%c",ch); ok &= n==1 && ch==33;
            n=$fscanf(fd,"%m%c",path,ch);
            ok &= n==1 && path=="Top.read_file" && ch==33;
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("scope.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn fscanf_reads_strengths_and_preserves_the_mismatching_byte() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("strengths.txt");
    std::fs::write(&path, b"  St1 HiZ!Sm?").unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        int fd,n,ch; logic a,b;
        initial begin
            fd=$fopen("{}", "r"); n=$fscanf(fd,"%v %v%c",a,b,ch);
            ok=n==3 && a===1'b1 && b===1'bz && ch==33;
            n=$fscanf(fd,"%v",a); ch=$fgetc(fd);
            ok &= n==0 && a===1'b1 && ch==63;
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("strengths.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn fscanf_reads_native_binary_words_and_interleaved_vpi_masks() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("records.bin");
    let mut bytes: Vec<u8> = [0x1234_0020u32, 0x0000_000b, 0x4321_0005, 0x0000_0003]
        .into_iter()
        .flat_map(u32::to_ne_bytes)
        .collect();
    bytes.extend_from_slice(b"!xy");
    std::fs::write(&path, &bytes).unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        int fd,n,ch; logic [35:0] wide; logic [15:0] mixed;
        initial begin
            fd=$fopen("{}","rb"); n=$fscanf(fd,"%U%Z%c",wide,mixed,ch);
            ok=n==3 && wide==36'hb_12340020 && mixed===16'b0000_0000_0000_01zx && ch==33;
            n=$fscanf(fd,"%u",wide); ok &= n==-1 && wide==36'hb_12340020;
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("binary.sv"))], "Top")
        .four_state(true)
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}

#[test]
fn pure_sscanf_allows_checkpoint_and_untimed_build_is_rejected() {
    let source =
        "module Top(output int result);int a;initial result=$sscanf(\"12\",\"%d\",a);endmodule";
    let mut simulation = Simulation::from_sv_sources(vec![(source, Path::new("scan.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    simulation.run_until(1).unwrap();
    assert!(simulation.checkpoint().is_ok());
    assert!(simulation.save_state().is_ok());
    let error = celox::Simulator::from_sv_sources(vec![(source, Path::new("scan.sv"))], "Top")
        .build_interpreter()
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            celox::SimulatorErrorKind::ProcessRequiresSimulation(_)
        ),
        "{error}"
    );
}
#[test]
fn rejected_formats_are_explicit() {
    for (format, declaration, expected) in [
        ("%t", "string", "scan string destination requires %s"),
        ("%q", "int", "unsupported scan conversion"),
        ("%d", "string", "scan string destination requires %s"),
        ("%s", "real", "integral destination"),
    ] {
        let source = format!(
            r#"module Top; {declaration} a; int n; initial n=$sscanf("1","{format}",a); endmodule"#
        );
        let mut simulation =
            Simulation::from_sv_sources(vec![(&source, Path::new("scan.sv"))], "Top")
                .build_interpreter()
                .unwrap();
        assert!(format!("{:?}", simulation.run_until(1).unwrap_err()).contains(expected));
    }
}

#[test]
fn fscanf_on_standard_input_allows_snapshots_before_execution() {
    let source = r#"module Top; int n, value;
        initial begin #1; n = $fscanf(32'h80000000, "%d", value); end
    endmodule"#;
    let mut simulation =
        Simulation::from_sv_sources(vec![(source, Path::new("scan_stdin.sv"))], "Top")
            .build_interpreter()
            .unwrap();
    simulation.checkpoint().unwrap();
    simulation.save_state().unwrap();
}

#[test]
fn fscanf_preserves_nul_bytes_in_selected_rows() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bytes.bin");
    std::fs::write(&path, b"\0Z\0 AB").unwrap();
    let rtl = format!(
        r#"module Top(output bit ok);
        byte words[][], rows[][3], filled[], empty[];
        int fd, n;
        string fmt = "%S %s";
        initial begin
            words = new[2]; rows = new[2];
            fd = $fopen("{}","rb");
            n = $fscanf(fd, fmt, words[0], rows[1]);
            filled = words[0]; empty = words[1];
            ok = n == 2 && filled.size() == 3 && filled[0] == 0
                 && filled[1] == 90 && filled[2] == 0 && empty.size() == 0
                 && rows[1][0] == 65 && rows[1][1] == 66 && rows[1][2] == 0;
            $fclose(fd);
        end endmodule"#,
        path.display()
    );
    let mut sim = Simulation::from_sv_sources(vec![(&rtl, Path::new("rows.sv"))], "Top")
        .build_interpreter()
        .unwrap();
    sim.run_until(1).unwrap();
    assert_eq!(sim.get(sim.signal("ok")), 1u8.into());
}
