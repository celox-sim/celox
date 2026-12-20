// The upstream test compares data but has no positive completion message.
// Each of its three scenarios performs 20 writes and 20 reads.
module tvip_axi_monitor;
  timeunit 1ns;
  timeprecision 1ps;

  top dut();
  int unsigned writes, reads;

  always @(posedge dut.aclk) begin
    if (dut.areset_n) begin
      if (dut.axi_if[0].bvalid && dut.axi_if[0].bready)
        writes++;
      if (dut.axi_if[0].rvalid && dut.axi_if[0].rready && dut.axi_if[0].rlast)
        reads++;
    end
  end

  final $display("TVIP-AXI completed writes=%0d reads=%0d", writes, reads);
endmodule
