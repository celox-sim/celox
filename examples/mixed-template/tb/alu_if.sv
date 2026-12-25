`timescale 1ns/1ps

interface alu_if (input logic clk);
    logic        rst_n;
    logic        valid;
    logic [1:0]  op;
    logic [15:0] a;
    logic [15:0] b;
    logic        out_v;
    logic [15:0] y;
endinterface
