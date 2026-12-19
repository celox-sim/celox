// Standalone hard constraints for the --sv-adversarial solver workloads.
// Use N = 4, 8 or 16 for the routing classes, 4, 6 or 8 for grants.
class crossbar #(int N = 4);
    rand bit enable;
    rand bit [$clog2(N)-1:0] dst[N];

    // For the active-only case use randomize() with { enable == 1; }.
    constraint route {
        if (enable) {
            unique {dst};
            foreach (dst[i]) int'(dst[i]) != i;
        } else {
            foreach (dst[i]) int'(dst[i]) == i;
        }
    }
endclass

class banks #(int N = 4, bit OVER = 0);
    rand bit [$clog2(N)-1:0] dst[N];

    constraint assignment {
        unique {dst};
        foreach (dst[i]) (i < N/2 + OVER) -> (dst[i][0] == 0);
    }
endclass

class grants #(int N = 4, bit OVER = 0);
    rand bit [N-1:0] grant[N];

    constraint quotas {
        foreach (grant[i]) {
            $countones(grant[i]) == N/2;
            grant.sum() with (int'(item[i])) == N/2 + (OVER && i == N-1);
        }
    }
endclass

class byte_swap;
    rand bit [7:0][7:0] x, y;
    constraint route {
        foreach (x[i]) y[7-i] == x[i];
    }
endclass

class credits;
    rand bit [15:0] q[32];
    constraint pairs {
        foreach (q[i]) int'(q[i]) + int'(q[(i+1)%32]) <= 65535;
    }
endclass
