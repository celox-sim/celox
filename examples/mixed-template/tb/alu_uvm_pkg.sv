`timescale 1ns/1ps

package alu_uvm_pkg;
    import uvm_pkg::*;
    `include "uvm_macros.svh"

    class alu_seq_item extends uvm_sequence_item;
        rand bit [1:0]  op;
        rand bit [15:0] a;
        rand bit [15:0] b;
        logic    [15:0] y;

        `uvm_object_utils_begin(alu_seq_item)
            `uvm_field_int(op, UVM_ALL_ON)
            `uvm_field_int(a,  UVM_ALL_ON)
            `uvm_field_int(b,  UVM_ALL_ON)
            `uvm_field_int(y,  UVM_ALL_ON)
        `uvm_object_utils_end

        function new(string name = "alu_seq_item");
            super.new(name);
        endfunction

        function bit [15:0] expected_y();
            case (op)
                2'd0:    return a + b;
                2'd1:    return a - b;
                2'd2:    return a ^ b;
                default: return a & b;
            endcase
        endfunction
    endclass

    class alu_sequence extends uvm_sequence #(alu_seq_item);
        `uvm_object_utils(alu_sequence)

        int unsigned num_items = 32;

        function new(string name = "alu_sequence");
            super.new(name);
        endfunction

        virtual task body();
            alu_seq_item req;
            for (int unsigned i = 0; i < num_items; i++) begin
                req = alu_seq_item::type_id::create($sformatf("req_%0d", i));
                start_item(req);
                if (!req.randomize()) begin
                    `uvm_fatal("RAND", "Failed to randomize alu_seq_item")
                end
                finish_item(req);
            end
        endtask
    endclass

    class alu_driver extends uvm_driver #(alu_seq_item);
        `uvm_component_utils(alu_driver)

        virtual alu_if vif;

        function new(string name, uvm_component parent);
            super.new(name, parent);
        endfunction

        virtual function void build_phase(uvm_phase phase);
            super.build_phase(phase);
            if (!uvm_config_db#(virtual alu_if)::get(this, "", "vif", vif)) begin
                `uvm_fatal("NOVIF", "virtual alu_if not set for alu_driver")
            end
        endfunction

        virtual task run_phase(uvm_phase phase);
            alu_seq_item req;
            vif.valid <= 1'b0;
            vif.op    <= 2'd0;
            vif.a     <= 16'd0;
            vif.b     <= 16'd0;
            @(posedge vif.rst_n);
            @(posedge vif.clk);

            forever begin
                seq_item_port.get_next_item(req);
                vif.valid <= 1'b1;
                vif.op    <= req.op;
                vif.a     <= req.a;
                vif.b     <= req.b;
                @(posedge vif.clk);
                vif.valid <= 1'b0;
                @(posedge vif.clk);
                seq_item_port.item_done();
            end
        endtask
    endclass

    class alu_monitor extends uvm_monitor;
        `uvm_component_utils(alu_monitor)

        virtual alu_if vif;
        uvm_analysis_port #(alu_seq_item) ap;

        function new(string name, uvm_component parent);
            super.new(name, parent);
        endfunction

        virtual function void build_phase(uvm_phase phase);
            super.build_phase(phase);
            ap = new("ap", this);
            if (!uvm_config_db#(virtual alu_if)::get(this, "", "vif", vif)) begin
                `uvm_fatal("NOVIF", "virtual alu_if not set for alu_monitor")
            end
        endfunction

        virtual task run_phase(uvm_phase phase);
            bit        pending = 1'b0;
            bit [1:0]  latched_op;
            bit [15:0] latched_a;
            bit [15:0] latched_b;

            @(posedge vif.rst_n);
            forever begin
                @(posedge vif.clk);
                #1;
                if (pending) begin
                    alu_seq_item item = alu_seq_item::type_id::create("obs");
                    item.op = latched_op;
                    item.a  = latched_a;
                    item.b  = latched_b;
                    item.y  = vif.y;
                    if (vif.out_v !== 1'b1) begin
                        `uvm_error("MON", "Expected out_v == 1 one cycle after valid")
                    end
                    ap.write(item);
                end
                pending = (vif.valid === 1'b1);
                if (pending) begin
                    latched_op = vif.op;
                    latched_a  = vif.a;
                    latched_b  = vif.b;
                end
            end
        endtask
    endclass

    class alu_scoreboard extends uvm_scoreboard;
        `uvm_component_utils(alu_scoreboard)

        uvm_analysis_imp #(alu_seq_item, alu_scoreboard) analysis_export;
        int unsigned checked = 0;
        int unsigned expected_count = 32;

        function new(string name, uvm_component parent);
            super.new(name, parent);
        endfunction

        virtual function void build_phase(uvm_phase phase);
            super.build_phase(phase);
            analysis_export = new("analysis_export", this);
        endfunction

        virtual function void write(alu_seq_item item);
            bit [15:0] exp = item.expected_y();
            checked++;
            if (item.y !== exp) begin
                `uvm_error("SCB", $sformatf(
                    "Mismatch op=%0d a=0x%04h b=0x%04h: got=0x%04h expected=0x%04h",
                    item.op, item.a, item.b, item.y, exp
                ))
            end
        endfunction

        virtual function void check_phase(uvm_phase phase);
            super.check_phase(phase);
            if (checked != expected_count) begin
                `uvm_error("SCB", $sformatf(
                    "Expected %0d checked transactions, saw %0d",
                    expected_count, checked
                ))
            end else begin
                `uvm_info("SCB", $sformatf("Mixed Veryl+UVM ALU test passed (%0d transactions)", checked), UVM_LOW)
            end
        endfunction
    endclass

    class alu_agent extends uvm_agent;
        `uvm_component_utils(alu_agent)

        uvm_sequencer #(alu_seq_item) sequencer;
        alu_driver                    driver;
        alu_monitor                   monitor;

        function new(string name, uvm_component parent);
            super.new(name, parent);
        endfunction

        virtual function void build_phase(uvm_phase phase);
            super.build_phase(phase);
            sequencer = uvm_sequencer#(alu_seq_item)::type_id::create("sequencer", this);
            driver    = alu_driver::type_id::create("driver", this);
            monitor   = alu_monitor::type_id::create("monitor", this);
        endfunction

        virtual function void connect_phase(uvm_phase phase);
            super.connect_phase(phase);
            driver.seq_item_port.connect(sequencer.seq_item_export);
        endfunction
    endclass

    class alu_env extends uvm_env;
        `uvm_component_utils(alu_env)

        alu_agent      agent;
        alu_scoreboard scoreboard;

        function new(string name, uvm_component parent);
            super.new(name, parent);
        endfunction

        virtual function void build_phase(uvm_phase phase);
            super.build_phase(phase);
            agent      = alu_agent::type_id::create("agent", this);
            scoreboard = alu_scoreboard::type_id::create("scoreboard", this);
        endfunction

        virtual function void connect_phase(uvm_phase phase);
            super.connect_phase(phase);
            agent.monitor.ap.connect(scoreboard.analysis_export);
        endfunction
    endclass

    class alu_test extends uvm_test;
        `uvm_component_utils(alu_test)

        alu_env env;

        function new(string name, uvm_component parent);
            super.new(name, parent);
        endfunction

        virtual function void build_phase(uvm_phase phase);
            super.build_phase(phase);
            env = alu_env::type_id::create("env", this);
        endfunction

        virtual task run_phase(uvm_phase phase);
            alu_sequence seq;
            phase.raise_objection(this);
            seq = alu_sequence::type_id::create("seq");
            seq.start(env.agent.sequencer);
            #40;
            phase.drop_objection(this);
        endtask
    endclass
endpackage
