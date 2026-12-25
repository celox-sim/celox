// SystemVerilog counterparts of Verald's constrained-random solver patterns
// (derived from https://github.com/taichi-ishitani/verald, MIT license,
// crates/random/tests/patterns/mod.rs, tests/distribution.rs, tests/random.rs).
//
// Verald uses non-wrapping arithmetic for `+`, `-`, `*`; these classes widen
// operands explicitly to match IEEE 1800-2023 width rules.

class verald_alone;
    rand int unsigned len;
    constraint c { len >= 1; len <= 32; }
endclass

class verald_narrow;
    rand int unsigned len, beats;
    constraint c {
        len >= 1;
        len <= 32;
        beats == (33'(len) + 33'd3) / 4;
    }
endclass

class verald_div;
    rand int unsigned x, y, q;
    constraint c {
        x < 4096;
        y >= 1;
        y <= 16;
        q == x / y;
    }
endclass

class verald_sum;
    rand int unsigned addr, size;
    int unsigned limit = 32'h1000;
    constraint c {
        33'(addr) + 33'(size) == 33'(limit);
        size >= 1;
        size <= 256;
    }
endclass

class verald_sum_tied;
    rand bit [7:0] b, c;
    constraint tie {
        9'(b) + 9'(c) == 9'd100;
        b < c;
    }
endclass

class verald_pair;
    rand bit [7:0] x, y;
    constraint c { x <= 7; y <= 7; x < y; }
endclass

class verald_ordered;
    rand bit [7:0] a, b, c, d;
    constraint order { a < b; c >= b; c < d; d <= 9; b != 4; }
endclass

class verald_spaced;
    rand bit [7:0] a, b, c, d;
    constraint order {
        int'(b) >= int'(a) + 2;
        int'(c) > int'(b) + 1;
        int'(d) >= int'(c) - 3;
        d <= 12;
        c <= 12;
    }
endclass

class verald_poset;
    rand bit [15:0] a, b, c, d;
    constraint order { a < b; c < b; c < d; b < 1000; d < 1000; }
endclass

class verald_grid;
    rand bit [15:0] x[9];
    constraint order {
        x[8] < 1000;
        x[0] < x[1]; x[1] < x[2];
        x[3] < x[4]; x[4] < x[5];
        x[6] < x[7]; x[7] < x[8];
        x[0] < x[3]; x[3] < x[6];
        x[1] < x[4]; x[4] < x[7];
        x[2] < x[5]; x[5] < x[8];
    }
endclass

class verald_near;
    rand bit [7:0] x, y, z;
    constraint order {
        int'(x) <= int'(y) + 2;
        int'(y) <= int'(x) + 2;
        z > y;
        z <= 9;
        x <= 9;
    }
endclass

class verald_sorted;
    rand bit [7:0] list[];
    constraint c {
        list.size() == 4;
        foreach (list[i]) {
            list[i] < 8;
            if (i + 1 < list.size()) list[i] <= list[i + 1];
        }
    }
endclass

class verald_array #(int N = 16);
    rand bit [15:0] list[];
    constraint sz { list.size() == N; }
    constraint inc {
        foreach (list[i]) {
            list[i] < 1000;
            if (i + 1 < list.size()) list[i] < list[i + 1];
        }
    }
endclass

class verald_span;
    rand bit [7:0] lo, hi;
endclass

class verald_spans;
    rand verald_span spans[4];
    function new();
        foreach (spans[i]) spans[i] = new;
    endfunction
    constraint order {
        foreach (spans[i]) {
            spans[i].lo < spans[i].hi;
            spans[i].hi < 8;
        }
    }
endclass

class verald_wide_tied;
    rand bit [511:0] a, b, c;
    constraint tie {
        a < b;
        c == (a ^ b);
    }
endclass

class verald_wide_mask;
    rand bit [511:0] mask;
    rand bit [511:0] data[4];
    constraint c {
        mask != 0;
        foreach (data[i]) (data[i] & mask) == data[i];
    }
endclass

class verald_mod_const;
    rand bit [63:0] addr;
    constraint c {
        (addr >> 32) == 0;
        (addr % 4096) == 0;
    }
endclass

class verald_mod_odd;
    rand bit [15:0] a;
    constraint c {
        (a % 3) == 1;
        a >= 100;
    }
endclass

class verald_mask_fixed;
    rand bit [31:0] a;
    constraint c {
        (a & 32'h00f0_0f0f) == 32'h0050_0101;
        (a | 32'h8000_0000) == a;
    }
endclass

class verald_mask_tied;
    rand bit [31:0] addr;
    rand bit [7:0] len;
    constraint c {
        (addr & 32'hfff) == 0;
        len >= 1;
        len <= 16;
        33'(addr) + 33'(len) * 33'd256 <= 33'h10000;
    }
endclass

class verald_aligned;
    rand bit [7:0] size;
    rand bit [63:0] addr;
    constraint c {
        size <= 7;
        (addr >> 32) == 0;
        (addr & ((64'd1 << size) - 64'd1)) == 0;
    }
endclass

class verald_bus_req;
    typedef enum bit [1:0] { Read, Write, Atomic, Message } op_e;
    rand op_e op;
    rand int unsigned length, beats, atomic_op, code;
    constraint c {
        if (op == Message) {
            length == 0;
        } else {
            length >= 1;
            length <= 16;
        }
        beats <= 16;
        if (op == Message) {
            beats == 0;
        } else if (op == Atomic) {
            beats == (33'(length) + 33'd3) / 4;
        } else {
            beats == (33'(length) + 33'd1) / 2;
        }
        if (op == Atomic) (atomic_op >> 4) == 0;
        else atomic_op == 0;
        if (op == Message) (code >> 8) == 0;
        else code == 0;
    }
endclass

class verald_req;
    typedef enum bit [3:0] {
        Null, Read, Write, WriteNp, Broadcast, Atomic, AtomicNp, Message, MessageNp
    } cmd_e;
    rand cmd_e cmd;
    rand int unsigned id, len, beats;
    rand bit [63:0] addr;
    constraint c {
        cmd != Null;
        (id >> 4) == 0;
        (addr >> 32) == 0;
        len >= 1;
        len <= 32;
        beats == (33'(len) + 33'(addr[3:2]) + 33'd3) / 4;
        beats <= 32;
    }
endclass

class verald_axi4_4kb;
    rand bit [11:0] addr_lo;
    rand bit [8:0] burst_length;
    rand bit [5:0] burst_size;
    constraint c_valid_burst_length { burst_length inside {[1:256]}; }
    constraint c_valid_burst_size { burst_size inside {1, 2, 4, 8, 16, 32}; }
    constraint c_boundary_4kb {
        (15'(addr_lo) & (15'h1000 - 15'(burst_size)))
            + 15'(burst_length) * 15'(burst_size) <= 15'd4096;
    }
endclass

class verald_skewed;
    rand bit [7:0] x;
    rand bit [15:0] y;
    constraint c {
        x < 4;
        if (x == 0) y == 1234;
        else y < 2000;
    }
endclass

class verald_holes;
    rand bit [7:0] x, z;
    rand bit [15:0] y;
    constraint c {
        x < 4;
        z < 4;
        (y % 1000) == 7;
        if (x == 1) { y < 10; y > 20; }
        if (9'(x) + 9'(z) == 5) { y < 10; y > 20; }
    }
endclass

class verald_op_len;
    rand bit [7:0] op, length, beats;
    constraint c {
        op < 4;
        if (op == 0) length == 0;
        else { length >= 1; length <= 16; }
        beats == (9'(length) + 9'd1) / 2;
    }
endclass

class verald_delay;
    rand bit [7:0] min, max;
    constraint order { min <= max; max < 20; }
endclass

class verald_packet;
    rand verald_delay delay;
    rand verald_delay beats[3];
    verald_delay cfg;
    rand bit [7:0] len;
    function new();
        delay = new;
        cfg = new;
        cfg.max = 2;
        foreach (beats[i]) beats[i] = new;
    endfunction
    constraint shape {
        delay.min > 5;
        len inside {[1:3]};
        len <= cfg.max;
        foreach (beats[i]) beats[i].max == delay.max;
    }
endclass
