// Compile together with adversarial.sv. Each invocation runs one case,
// so the host can time out a single randomize() without losing the suite.
module routing_probe #(int N = 4);
    initial begin
        string test_name;
        int draws, ok;
        bit active;
        crossbar #(N) x;
        banks #(N, 0) tight;
        banks #(N, 1) over;
        if (!$value$plusargs("DRAWS=%d", draws)) draws = 1;
        if ($value$plusargs("CASE=%s", test_name)) begin
            active = test_name == $sformatf("sv_crossbar_active_%0d", N);
            if (active || test_name == $sformatf("sv_crossbar_joint_%0d", N)) begin
                x = new;
                repeat (draws) begin
                    if (active) ok = x.randomize() with { enable == 1; };
                    else ok = x.randomize();
                    $write("SV_DRAW %0d %0d", ok, x.enable);
                    foreach (x.dst[i]) $write(" %0d", x.dst[i]);
                    $display("");
                end
            end
            if (test_name == $sformatf("sv_banks_tight_%0d", N)) begin
                tight = new;
                repeat (draws) begin
                    ok = tight.randomize();
                    $write("SV_DRAW %0d 0", ok);
                    foreach (tight.dst[i]) $write(" %0d", tight.dst[i]);
                    $display("");
                end
            end
            if (test_name == $sformatf("sv_banks_over_%0d", N)) begin
                over = new;
                $display("SV_DRAW %0d 0", over.randomize());
            end
        end
    end
endmodule

module grants_probe #(int N = 4);
    initial begin
        string test_name;
        int draws, ok;
        grants #(N, 0) balanced;
        grants #(N, 1) over;
        if (!$value$plusargs("DRAWS=%d", draws)) draws = 1;
        if ($value$plusargs("CASE=%s", test_name)) begin
            if (test_name == $sformatf("sv_grants_balanced_%0d", N)) begin
                balanced = new;
                repeat (draws) begin
                    ok = balanced.randomize();
                    $write("SV_DRAW %0d 0", ok);
                    foreach (balanced.grant[i]) $write(" %0d", balanced.grant[i]);
                    $display("");
                end
            end
            if (test_name == $sformatf("sv_grants_over_%0d", N)) begin
                over = new;
                $display("SV_DRAW %0d 0", over.randomize());
            end
        end
    end
endmodule

module sv_probe;
    routing_probe #(4) r4();
    routing_probe #(8) r8();
    routing_probe #(16) r16();
    grants_probe #(4) g4();
    grants_probe #(6) g6();
    grants_probe #(8) g8();
endmodule
