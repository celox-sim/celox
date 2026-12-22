// The original monitor checks responses. Also count data beats so two
// random streams with the same burst count cannot look like equal traffic.
module tvip_bench;
  timeunit 1ns;
  timeprecision 1ps;

  tvip_axi_monitor sample_tb();
  int unsigned aw, ar, w, r, last_w, expected_w, expected_r, completed;
  bit progress;
  initial progress = $test$plusargs("progress");

  function void complete_burst();
    completed++;
    if (progress && (completed == 1 || completed % 5 == 0)) begin
      $display("UVM_BENCH_CHECKED %0d", completed);
      $fflush();
    end
  endfunction

  always @(posedge sample_tb.dut.aclk) begin
    if (sample_tb.dut.areset_n) begin
      if (sample_tb.dut.axi_if[0].awvalid && sample_tb.dut.axi_if[0].awready) begin
        aw++;
        expected_w += 1 + int'(sample_tb.dut.axi_if[0].awlen);
      end
      if (sample_tb.dut.axi_if[0].arvalid && sample_tb.dut.axi_if[0].arready) begin
        ar++;
        expected_r += 1 + int'(sample_tb.dut.axi_if[0].arlen);
      end
      if (sample_tb.dut.axi_if[0].wvalid && sample_tb.dut.axi_if[0].wready) begin
        w++;
        if (sample_tb.dut.axi_if[0].wlast) last_w++;
      end
      if (sample_tb.dut.axi_if[0].bvalid && sample_tb.dut.axi_if[0].bready)
        complete_burst();
      if (sample_tb.dut.axi_if[0].rvalid && sample_tb.dut.axi_if[0].rready) begin
        r++;
        if (sample_tb.dut.axi_if[0].rlast) complete_burst();
      end
    end
  end

  final $display("AXI_BEATS aw=%0d ar=%0d wlast=%0d w=%0d/%0d r=%0d/%0d completed=%0d",
                 aw, ar, last_w, w, expected_w, r, expected_r, completed);
endmodule
