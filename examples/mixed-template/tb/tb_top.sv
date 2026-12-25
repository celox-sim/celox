`timescale 1ns/1ps

module tb_top;
    import uvm_pkg::*;
    import alu_uvm_pkg::*;

    logic clk = 1'b0;
    always #5 clk = ~clk;

    alu_if vif (.clk(clk));

    mixed_template_Alu dut (
        .clk  (clk),
        .rst  (vif.rst_n),
        .valid(vif.valid),
        .op   (vif.op),
        .a    (vif.a),
        .b    (vif.b),
        .out_v(vif.out_v),
        .y    (vif.y)
    );

    initial begin
        vif.rst_n = 1'b0;
        #20;
        vif.rst_n = 1'b1;
    end

    initial begin
        uvm_config_db#(virtual alu_if)::set(null, "*", "vif", vif);
        run_test("alu_test");
    end
endmodule
