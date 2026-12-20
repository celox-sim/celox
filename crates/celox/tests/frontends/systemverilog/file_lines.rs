use super::*;

sv_backends! {
    fn fgets_line_boundaries_eof_and_aliases(sim) {
        @setup {
            let directory=tempfile::tempdir().unwrap();
            let path=directory.path().join("lines.txt");
            std::fs::write(&path,b"one\n\nlast").unwrap();
            let source=format!(r#"module Top(output bit ok);
                int fd,n; string line="initial",saved;
                logic [127:0] wide;
                initial begin
                    fd=$fopen("{}","rb");
                    n=$fgets(line,fd);
                    ok=n==4 && line=="one\n" && $ftell(fd)==4;
                    ok &= $bits($fgets(line,fd))==32;
                    saved=line;
                    wide={{96'hx,fd}};
                    n=$fgets(line,wide);
                    ok &= n==1 && line=="\n" && saved=="one\n" && $ftell(fd)==5;
                    n=$fgets(line,fd);
                    ok &= n==4 && line=="last" && $feof(fd)!=0;
                    n=$fgets(line,fd);
                    ok &= n==0 && line=="last";
                    ok &= $rewind(fd)==0;
                    $fgets(line,fd);
                    ok &= line=="one\n";
                    $fclose(fd);
                    line="keep"; n=$fgets(line,fd);
                    ok &= n==0 && line=="keep";
                end
            endmodule"#,path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_lines.sv"))],"Top").four_state(true);
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }

    fn fgets_packed_buffers_stop_at_whole_byte_capacity(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("packed.bin");
            std::fs::write(&path, b"AB\x00C\nD").unwrap();
            let source = format!(r#"module Top(output bit ok);
                int fd, n, idx;
                logic [6:0] partial_byte;
                logic [27:0] words[2];
                logic [95:0] wide;
                initial begin
                    fd = $fopen("{}", "rb");
                    partial_byte = '1;
                    n = $fgets(partial_byte, fd);
                    ok = n == 0 && partial_byte === '1 && $ftell(fd) == 0;
                    words[0] = '1;
                    words[1] = '1;
                    idx = 0;
                    n = $fgets(words[idx++], fd);
                    ok &= n == 3 && words[0] === 28'h0414200 && words[1] === '1 &&
                         idx == 1 && $ftell(fd) == 3 && !$feof(fd);
                    n = $fgets(wide, fd);
                    ok &= n == 2 && wide === 96'h430a && $ftell(fd) == 5;
                    n = $fgets(words[1][12:0], fd);
                    ok &= n == 1 && words[1][12:0] === 13'h44 &&
                          words[1][27:13] === '1 && !$feof(fd);
                    n = $fgets(wide, fd);
                    ok &= n == 0 && wide === 96'h430a && $feof(fd);
                    $fclose(fd);
                end
            endmodule"#, path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_packed.sv"))],"Top").four_state(true);
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }

    fn file_text_outputs_capture_properties_and_container_elements(sim) {
        @setup {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("places.bin");
            std::fs::write(&path, b"A\nB\x00CD\n").unwrap();
            let source=format!(r#"module Top(output bit ok);
                class Box;
                  string line;
                  string words[$];
                  bit [15:0] chunks[];
                endclass
                Box a, b, target;
                string nested[int][string];
                string typed[byte unsigned][byte signed];
                string key; int row;
                int fd, count, calls, index;
                function automatic int change_key();
                    row=3; key="new"; return fd;
                endfunction
                function automatic int swap_receiver();
                    calls++; target=b; return fd;
                endfunction
                initial begin
                    a=new; b=new;
                    a.words.push_back("old"); b.words.push_back("keep");
                    b.chunks=new[1];
                    fd=$fopen("{}","rb"); target=a;
                    count=$fgets(target.line,swap_receiver());
                    ok=count==2 && a.line=="A\n" && b.line=="" && calls==1;
                    count=$fgets(target.chunks[index++],fd);
                    ok &= count==2 && b.chunks[0]==16'h4200 && index==1;
                    target=a; index=0;
                    count=$fgets(target.words[index++],swap_receiver());
                    ok &= count==3 && a.words[0]=="CD\n" && b.words[0]=="keep" && calls==2 && index==1;
                    count=$fgets(b.words[0],fd);
                    ok &= count==0 && b.words[0]=="keep";
                    target=a; b.line="clear"; count=$ferror(swap_receiver(),target.line);
                    ok &= count==0 && b.line=="" && a.line=="A\n" && calls==3;
                    row=2; key="old"; nested[row][key]="clear"; nested[3]["new"]="keep";
                    ok &= $rewind(fd)==0;
                    count=$fgets(nested[row++][key],change_key());
                    ok &= count==2 && nested[2]["old"]=="A\n" && nested[3]["new"]=="keep" && row==3;
                    typed[255][-1]="clear"; typed[1][1]="keep";
                    ok &= $rewind(fd)==0;
                    count=$fgets(typed['1]['1],fd);
                    ok &= count==2 && typed[255][-1]=="A\n" && typed[1][1]=="keep";
                    $fclose(fd);
                end
            endmodule"#,path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("file_places.sv"))],"Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }
}

sv_backends! {
    @direct
    fn fgets_captures_selected_string_once_before_descriptor_effects(sim) {
        @setup {
            let directory=tempfile::tempdir().unwrap();
            let path=directory.path().join("bytes.bin");
            std::fs::write(&path,[b'0',255,0,13,10,b'T',b'A',b'I',b'L']).unwrap();
            let source=format!(r#"module Top(output bit ok);
                int fd,n,index,selected,descriptors; string words[2];
                function automatic int next_word(); selected++; return index++; endfunction
                function automatic int descriptor(); descriptors++; index=0; return fd; endfunction
                initial begin
                    fd=$fopen("{}","rb");
                    words[0]="old"; words[1]="keep";
                    ok=$fgetc(fd)==48 && $ungetc(65,fd)==0;
                    n=$fgets(words[index++],fd);
                    ok &= n==5 && index==1 && words[1]=="keep";
                    ok &= words[0].len()==4 && words[0].getc(0)==65 && words[0].getc(1)==8'hff;
                    ok &= words[0].getc(2)==13 && words[0].getc(3)==10;
                    n=$fgets(words[next_word()],descriptor());
                    ok &= n==4 && words[1]=="TAIL" && selected==1 && descriptors==1 && index==0;
                    $fclose(fd);
                end
            endmodule"#,path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_selected.sv"))],"Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }

    fn fgets_invalid_string_array_indices_consume_without_writing(sim) {
        @setup {
            let directory=tempfile::tempdir().unwrap();
            let path=directory.path().join("invalid-indices.txt");
            std::fs::write(&path,b"first\nsecond\nlast").unwrap();
            let source=format!(r#"module Top(output bit ok);
                int fd,n,index=2; string words[2];
                initial begin
                    fd=$fopen("{}","rb");
                    words[0]="keep0"; words[1]="keep1";
                    n=$fgets(words[2],fd);
                    ok=n==6 && words[0]=="keep0" && words[1]=="keep1";
                    n=$fgets(words[index++],fd);
                    ok &= n==7 && index==3 && words[0]=="keep0" && words[1]=="keep1";
                    n=$fgets(words[0],fd);
                    ok &= n==4 && words[0]=="last" && words[1]=="keep1";
                    $fclose(fd);
                end
            endmodule"#,path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_invalid_indices.sv"))],"Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }

    fn fgets_long_line_and_automatic_ref_argument(sim) {
        @setup {
            let directory=tempfile::tempdir().unwrap();
            let path=directory.path().join("long.txt");
            let mut bytes=vec![b'x';8192]; bytes.extend_from_slice(b"\ntail");
            std::fs::write(&path,bytes).unwrap();
            let source=format!(r#"module Top(output bit ok);
                int fd,n; string line,saved;
                task automatic next(input int fd, ref string result, output int count);
                    count=$fgets(result,fd);
                endtask
                initial begin
                    fd=$fopen("{}","rb");
                    next(fd,line,n); saved=line;
                    ok=n==8193 && line.len()==8193 && line.getc(8192)==10;
                    next(fd,line,n);
                    ok &= n==4 && line=="tail" && saved.len()==8193;
                    next(fd,line,n);
                    ok &= n==0 && line=="tail";
                    $fclose(fd);
                end
            endmodule"#,path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_long.sv"))],"Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }

    fn fgets_write_only_and_empty_files_preserve_destination(sim) {
        @setup {
            let directory=tempfile::tempdir().unwrap();
            let path=directory.path().join("empty.txt");
            let source=format!(r#"module Top(output bit ok);
                int fd,n; string line="keep";
                initial begin
                    fd=$fopen("{}","w"); n=$fgets(line,fd);
                    ok=n==0 && line=="keep";
                    $fclose(fd);
                    fd=$fopen("{}","r"); n=$fgets(line,fd);
                    ok &= n==0 && line=="keep" && $feof(fd)!=0;
                    $fclose(fd);
                end
            endmodule"#,path.display(),path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_empty.sv"))],"Top");
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
    }

}

#[test]
fn fgets_rejects_unwritable_and_unsupported_destinations() {
    for body in [
        "string s; int n; initial n=$fgets(s);",
        "int n; initial n=$fgets(\"literal\",0);",
        "real buffer; int n; initial n=$fgets(buffer,0);",
        "string s; initial $fgets(,0);",
        "string s; int n; always_comb n=$fgets(s,0);",
    ] {
        let source = format!("module Top; {body} endmodule");
        let Err(error) = celox::Simulation::from_sv_sources(
            vec![(&source, Path::new("fgets_unsupported.sv"))],
            "Top",
        )
        .build_cranelift() else {
            panic!("invalid fgets accepted: {body}");
        };
        assert!(error.to_string().contains("fgets"), "{body}: {error}");
    }
}

sv_backends! {
    fn fgets_unknown_descriptor_reports_runtime_error(sim) {
        @setup {
            let source=r#"module Top(output bit done);
                logic [31:0] fd='x;
                string line="keep";
                int n;
                initial begin n=$fgets(line,fd); done=1; end
            endmodule"#;
        }
        @build celox::Simulation::from_sv_sources(vec![(source,Path::new("fgets_unknown.sv"))],"Top").four_state(true);
        let error=sim.run_until(0).unwrap_err().to_string();
        assert!(error.contains("fgets") && error.contains("X or Z"),"{error}");
        assert_eq!(sim.get(sim.signal("done")),BigUint::from(0u8));
    }
}

#[test]
fn fgets_cannot_write_through_const_ref() {
    for source in [
        "module Top; string line; task automatic read_line(const ref string target); int n; n=$fgets(target,0); endtask initial read_line(line); endmodule",
        "module Top; string lines[2]; task automatic read_line(const ref string targets[2]); int n; n=$fgets(targets[0],0); endtask initial read_line(lines); endmodule",
    ] {
        let Err(error) = celox::Simulation::from_sv_sources(
            vec![(source, Path::new("fgets_const_ref.sv"))],
            "Top",
        )
        .build_cranelift() else {
            panic!("const ref destination accepted: {source}");
        };
        assert!(error.to_string().contains("const ref"), "{source}: {error}");
    }
}

#[test]
fn file_text_outputs_reject_const_properties() {
    for call in ["$fgets(holder.text, 0)", "$ferror(0, holder.text)"] {
        let source = format!(
            r#"
            module Top;
                class Holder;
                    const string text = "fixed";
                endclass
                Holder holder;
                int n;
                initial begin holder = new; n = {call}; end
            endmodule"#
        );
        let error =
            celox::Simulation::from_sv_sources(vec![(&source, Path::new("file_output.sv"))], "Top")
                .build_cranelift()
                .expect_err("writing a const string property");
        assert!(
            error
                .to_string()
                .contains("assignment to const class property `Holder::text`"),
            "{error}"
        );
    }
}

sv_backends! {
    fn fgets_from_edge_processes_resumes_after_host_read(sim) {
        @setup {
            let directory=tempfile::tempdir().unwrap();
            let path=directory.path().join("edge.txt");
            std::fs::write(&path,b"x\ny\n").unwrap();
            let source=format!(r#"module Top(output bit ok, output int count);
                timeunit 1ps; timeprecision 1ps;
                bit clk; int fd,n; string line;
                initial begin
                    fd=$fopen("{}","r");
                    #1 clk=1; #1 clk=0; #1 clk=1; #1 $fclose(fd);
                end
                always_ff @(posedge clk) begin
                    n=$fgets(line,fd); count++;
                    if (count==1) ok=n==2 && line=="x\n";
                    else ok &= n==2 && line=="y\n";
                end
            endmodule"#,path.display());
        }
        @build celox::Simulation::from_sv_sources(vec![(&source,Path::new("fgets_edge.sv"))],"Top");
        sim.run_until(4).unwrap();
        assert_eq!(sim.get(sim.signal("ok")),BigUint::from(1u8));
        assert_eq!(sim.get(sim.signal("count")),BigUint::from(2u8));
    }
}
