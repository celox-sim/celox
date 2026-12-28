// One million rising edges and a deterministic signature.
module test;
    bit clk;
    bit [19:0] count;
    bit [31:0] state = 32'd1;
    always #1 clk = !clk;
    always @(posedge clk) begin
        state <= {state[30:0], state[31] ^ state[21] ^ state[1] ^ state[0]};
        count <= count + 1;
        if (&count) begin
            $display("signature %h", state);
            $finish;
        end
    end
endmodule
