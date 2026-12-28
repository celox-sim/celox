"""Opt-in differential tests. Run with the two binaries from one Cargo profile."""

import argparse
import subprocess
import tempfile
from pathlib import Path


def lanes(width):
    return f"""
module test;
    bit tick;
    always #3 tick = !tick;
    bit [{width - 1}:0] flags, set_bit, clear_bit;
    bit [{width.bit_length() - 1}:0] head, tail;
    bit [15:0] count;
    for (genvar i=0; i<{width}; i++) begin
        always_comb set_bit[i] = head == i;
        always_comb clear_bit[i] = tail == i;
        always @(posedge tick)
            flags[i] <= (flags[i] && !clear_bit[i]) || set_bit[i];
    end
    always @(posedge tick) begin
        count <= count+1;
        head <= head+3;
        tail <= tail+5;
        $display("flags %0d %h", count, flags);
        if (count==511) $finish;
    end
endmodule
"""


CASES = {
    "counter": Path(__file__).with_name("counter.sv").read_text(),
    "field-widths": """
module test;
    bit clk;
    bit [7:0] ch = 8'h41;
    bit signed [7:0] n = -8'sd2;
    always #1 clk = !clk;
    always @(posedge clk) begin
        $write("char [%4c] width [%04c] %% ", ch, ch);
        $display("hex [%5h] [%0h] [%h] dec [%04d] [%d]",ch,ch,ch,n,n);
        ch <= ch + 1;
        n <= n + 1;
        if (ch == 8'h44) $finish;
    end
endmodule
""",
    "wide": """
module test;
    bit clk=0;
    bit [6:0] step;
    bit [96:0] x=97'h1abcd98760123456789abcdef;
    always #1 clk=~clk;
    always @(posedge clk) begin
        x <= {x[95:0],x[96]^x[64]} + 97'd3;
        step<=step+1;
        $display("wide %h %h",x[96:64], x[63:0]);
        if(step==74) $finish;
    end
endmodule
""",
    "fatal-guard": """
module test;
    bit clk;
    bit [4:0] count;
    always #3 clk=~clk;
    always @(posedge clk) begin
        count<=count+1;
        if (count==17) $fatal(1, "unexpected %h",count);
        if (count==10) begin $display("ok %0d",count); $finish; end
    end
endmodule
""",
    "flags9": lanes(9),
    "flags17": lanes(17),
    "falling-edge": """
module test;
    bit clk;
    bit [7:0] step=2;
    bit [15:0] ff=1;
    always #7 clk=~clk;
    always @(negedge clk) step<=step+2;
    always @(posedge clk) begin
        ff<={ff[14:0],ff[15]^ff[13]};
        $display("x=%h",ff);
        if(step==200) $finish;
    end
endmodule
""",
    "memory": """
module test;
    bit clk;
    bit [7:0] ram [0:15];
    bit [3:0] index;
    bit [7:0] step;
    always #1 clk=~clk;
    initial $readmemh("data.hex",ram);
    always @(posedge clk) begin
        $display("word %0d %h",index,ram[index]);
        if(index[0]) ram[index][3:0] <= step[3:0]+1;
        else ram[index] <= ram[index] ^ step;
        index <= index+1;
        step <= step+1;
        if(step==63) $finish;
    end
endmodule
""",
    "shifts": """
module test;
    bit clk;
    bit [6:0] amount;
    bit signed [12:0] value = -13'sd471;
    always #2 clk=~clk;
    always @(posedge clk) begin
        $display("shifts %h %h %h", value >>> amount, value >> amount, value << amount);
        amount <= amount+1;
        if(amount==65) $finish;
    end
endmodule
""",
}

REJECT = {
    "binary-memory": CASES["memory"].replace("$readmemh", "$readmemb"),
    "no-finish": CASES["wide"].replace("if(step==74) $finish;", ""),
    "two-clocks": """
module test;
    bit a,b;
    bit [7:0] x,y;
    always #3 a=~a;
    always #5 b=~b;
    always @(posedge a) x<=x+1;
    always @(posedge b) begin y<=y+x; if(x>20) $finish; end
endmodule
""",
    "timed-stimulus": """
module test;
    bit clk, flag;
    always #3 clk=~clk;
    initial begin #9 flag=1; #5 flag=0; end
    always @(posedge clk) if(flag) $finish;
endmodule
""",
    "time-observation": """
module test;
    bit clk;
    always #3 clk=~clk;
    always @(posedge clk) begin $display("%0t",$time); $finish; end
endmodule
""",
}

DIAGNOSTICS = {
    "binary-memory": b"hex memory",
    "no-finish": b"self-terminating",
    "two-clocks": b"one periodic clock",
    "timed-stimulus": b"one periodic clock",
    "time-observation": b"simulation time",
}


def run(directory, *args, check=True):
    result = subprocess.run(
        args, check=False, cwd=directory, capture_output=True, timeout=60
    )
    if check and result.returncode:
        raise RuntimeError(f"{args} failed: {result.stderr.decode()}")
    return result


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("emitter", type=Path)
    cli.add_argument("celox", type=Path)
    args = cli.parse_args()
    emitter = args.emitter.resolve()
    native = args.celox.resolve()
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp)
        (directory / "data.hex").write_text(
            "".join(f"{i * 13:02x}\n" for i in range(16))
        )
        source = directory / "test.sv"
        for name, code in CASES.items():
            source.write_text(code)
            reference = run(
                directory,
                native,
                "run",
                source,
                "--top",
                "test",
                "--two-state",
                "--backend",
                "native",
                "-O",
                "O2",
                "--threads",
                "1",
                "--no-build-cache",
                "--unlimited",
            ).stdout
            for options in [[], ["--scalar"]]:
                generated = run(directory, emitter, "--top", "test", *options, source)
                if name.startswith("flags") and (b"merged " in generated.stderr) != (
                    not options
                ):
                    raise AssertionError((name, options, generated.stderr))
                (directory / "model.c").write_bytes(generated.stdout)
                run(directory, "clang", "-std=c2x", "-O3", "model.c", "-o", "model")
                observed = run(directory, "./model").stdout
                if not observed or observed != reference:
                    raise AssertionError(
                        (name, options, observed[:120], reference[:120])
                    )
            if name == "memory":
                data = directory / "data.hex"
                data.unlink()
                if run(directory, "./model", check=False).returncode != 5:
                    raise AssertionError("missing memory file")
                data.write_text("not_hex")
                if run(directory, "./model", check=False).returncode != 5:
                    raise AssertionError("malformed memory file")
            print(f"{name}: packed and scalar agree with native")
        for name, code in REJECT.items():
            source.write_text(code)
            generated = run(directory, emitter, "--top", "test", source, check=False)
            if (
                generated.returncode == 0
                or DIAGNOSTICS[name] not in generated.stderr
                or generated.stdout
                or b"Traceback" in generated.stderr
            ):
                raise AssertionError((name, generated.returncode, generated.stderr))
            print(f"{name}: rejected")


if __name__ == "__main__":
    main()
