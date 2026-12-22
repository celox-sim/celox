// Compile after the two files of uvm_use_models_bidir_get_put.
// Reuse the upstream sequencer, driver, BFM, slave and readback verdict.
// Each block writes all eight registers and reads them in reverse order.
package gpio_bench_pkg;
  import uvm_pkg::*;
  import bidirect_bus_pkg::*;
  `include "uvm_macros.svh"

  class gpio_sequence extends bus_seq;
    function new(string name);
      super.new(name);
    endfunction

    virtual task body();
      int items;
      bit progress;
      bit [31:0] checksum;
      if (!$value$plusargs("items=%d", items) || items < 16 || items % 16 != 0)
        `uvm_fatal("COUNT", "Provide +items with a positive multiple of 16")
      progress = $test$plusargs("progress");
      req = bus_seq_item::type_id::create("req");
      for (int i = 0; i < items; i++) begin
        bit read_op = i[3];
        int unsigned index = read_op ? 7 - (i % 8) : i % 8;
        logic [31:0] address = 32'h0100_0000 + 4 * index;
        start_item(req);
        req.addr = address;
        req.read_not_write = read_op;
        req.delay = 2 + (i % 8);
        req.write_data = (32'h9e37_79b9 * i) ^ 32'hc001_c0de;
        finish_item(req);
        get_response(rsp);
        if (rsp.error || rsp.addr !== address || rsp.read_not_write !== read_op)
          `uvm_fatal("RESPONSE", $sformatf("Wrong response at item %0d", i + 1))
        if (read_op) begin
          if (rsp.read_data !== mem[address])
            `uvm_fatal("DATA", $sformatf("Readback failed at item %0d", i + 1))
          checksum += rsp.read_data;
        end else begin
          mem[address] = req.write_data;
        end
        if (progress && (i == 0 || i == 63 || i == 255 || (i + 1) % (items / 16) == 0)) begin
          $display("UVM_BENCH_CHECKED %0d", i + 1);
          $fflush();
        end
      end
      $display("UVM_BENCH_DONE items=%0d sum=%08x", items, checksum);
    endtask
  endclass

  class gpio_test extends bidirect_bus_test;
    `uvm_component_utils(gpio_test)
    function new(string name, uvm_component parent);
      super.new(name, parent);
    endfunction

    virtual task run_phase(uvm_phase phase);
      gpio_sequence seq = new("test_seq");
      test_seq = seq;
      phase.raise_objection(this);
      seq.start(m_sequencer);
      phase.drop_objection(this);
    endtask
  endclass
endpackage
