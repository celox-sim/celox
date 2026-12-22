// Check the same traffic at the interface even if a tool ignores a constraint.
module tvip_fixed;
  timeunit 1ns;
  timeprecision 1ps;

  tvip_bench bench();
  int unsigned errors, writes[20], reads[20];
  logic [63:0] wsum = 0, rsum = 0;
  `define TVIP_BUS bench.sample_tb.dut.axi_if[0]

  always @(posedge bench.sample_tb.dut.aclk) begin
    if (bench.sample_tb.dut.areset_n) begin
      if (`TVIP_BUS.awvalid && `TVIP_BUS.awready) begin
        if (`TVIP_BUS.awlen !== 127 || `TVIP_BUS.awsize !== 3 || `TVIP_BUS.awburst !== 1 ||
            `TVIP_BUS.awaddr[47:0] !== 0 || `TVIP_BUS.awid !== `TVIP_BUS.awaddr[63:48] ||
            !(`TVIP_BUS.awid < 20))
          errors++;
        else
          writes[`TVIP_BUS.awid]++;
      end
      if (`TVIP_BUS.arvalid && `TVIP_BUS.arready) begin
        if (`TVIP_BUS.arlen !== 127 || `TVIP_BUS.arsize !== 3 || `TVIP_BUS.arburst !== 1 ||
            `TVIP_BUS.araddr[47:0] !== 0 || `TVIP_BUS.arid !== `TVIP_BUS.araddr[63:48] ||
            !(`TVIP_BUS.arid < 20))
          errors++;
        else
          reads[`TVIP_BUS.arid]++;
      end
      if (`TVIP_BUS.wvalid && `TVIP_BUS.wready) begin
        if (`TVIP_BUS.wstrb !== 'hff) errors++;
        wsum += `TVIP_BUS.wdata[63:0];
      end
      if (`TVIP_BUS.rvalid && `TVIP_BUS.rready)
        rsum += `TVIP_BUS.rdata[63:0];
    end
  end
  `undef TVIP_BUS

  final begin
    foreach (writes[i]) begin
      if (writes[i] != 3 || reads[i] != 3) errors++;
    end
    $display("AXI_FIXED errors=%0d wsum=%016x rsum=%016x", errors, wsum, rsum);
  end
endmodule
