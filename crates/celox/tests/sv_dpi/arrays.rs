//! C layout and query functions for sized and open array arguments.
use super::*;

unsafe extern "C" fn transpose(x: *const i32, y: *mut u8) -> i32 {
    // SAFETY: the sized formals contain six ints and six bytes respectively.
    let x = unsafe { std::slice::from_raw_parts(x, 6) };
    let y = unsafe { std::slice::from_raw_parts_mut(y, 6) };
    for i in 0..2 {
        for j in 0..3 {
            y[2 * j + i] = x[3 * i + j] as u8;
        }
    }
    x[0].wrapping_sub(x[5])
}

extern "C" fn unexpected_rows(_: *mut std::ffi::c_void) -> i32 {
    record("unexpected_rows", 1);
    0
}

dpi_backends! {
    fn wrong_row_length_stops_before_c(sim) {
        // SAFETY: a single open-array handle, returning an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int unexpected_rows(input int a[][5:4]);
                    int x[][];
                    always_ff @(posedge clk) begin
                        x = new[2];
                        x[0] = new[2];
                        x[1] = new[1];
                        result = unexpected_rows(x);
                    end
                endmodule
            "#).dpi_function("unexpected_rows", unexpected_rows as *const ())
        };
        let error = sim.tick(sim.event("clk")).unwrap_err().to_string();
        assert!(error.contains("array size") || error.contains("differ in size"), "{error}");
        assert!(recorded("unexpected_rows").is_empty());
    }

    fn wrong_record_concatenation_length_stops_before_c(sim) {
        // SAFETY: one pointer to the fixed array, never dereferenced.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    typedef struct { int n; real scale; } item_t;
                    import "DPI-C" function int unexpected_rows(input item_t a[2]);
                    item_t q[$];
                    always_ff @(posedge clk) result = unexpected_rows({q, q});
                endmodule
            "#).dpi_function("unexpected_rows", unexpected_rows as *const ())
        };
        let error = sim.tick(sim.event("clk")).unwrap_err().to_string();
        assert!(error.contains("differ in size"), "{error}");
        assert!(recorded("unexpected_rows").is_empty());
    }

    fn fixed_multidimensional(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int transpose(
                        input int src[2:1][-1:1], output byte unsigned dst[3][2]);
                    int a[2:1][-1:1];
                    byte unsigned b[3][2];
                    always_ff @(posedge clk) begin
                        a[1][-1] = 20; a[1][0] = 3; a[1][1] = 5;
                        a[2][-1] = 6; a[2][0] = 7; a[2][1] = 8;
                        result = transpose(a,b);
                        result += 100*b[0][0] + 10*b[1][1] + b[2][0];
                    end
                endmodule
            "#).dpi_function("transpose", transpose as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(2087u32));
    }

    fn sized_multidimensional_with_variable_rows(sim) {
        // SAFETY: transpose reads six ints and writes six unsigned bytes.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int transpose(
                        input int src[2:1][-1:1], output byte unsigned dst[3][2]);
                    int a[][-1:1];
                    byte unsigned b[$][2];
                    always_ff @(posedge clk) begin
                        a = new[2];
                        a[1][-1] = 20; a[1][0] = 3; a[1][1] = 5;
                        a[0][-1] = 6; a[0][0] = 7; a[0][1] = 8;
                        result = transpose(a,b);
                        if (b.size() == 3)
                            result += 100*b[0][0] + 10*b[1][1] + b[2][0];
                    end
                endmodule
            "#).dpi_function("transpose", transpose as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(2087u32));
    }

    fn sized_array_selection_evaluates_its_output_index_once(sim) {
        // SAFETY: both selections cover exactly the six elements used by transpose.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int transpose(
                        input int src[2:1][-1:1], output byte unsigned dst[3][2]);
                    int a[2][2:1][-1:1], calls;
                    byte unsigned b[2][3][2];
                    function automatic int select_row();
                        calls++;
                        return 1;
                    endfunction
                    always_ff @(posedge clk) begin
                        a[0][1][-1] = 20;
                        a[0][2][1] = 8;
                        a[0][2][0] = 7;
                        result = transpose(a[0], b[select_row()]);
                        result += 100*b[1][0][0] + 10*b[1][1][1] + calls;
                    end
                endmodule
            "#).dpi_function("transpose", transpose as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(2083u32));
    }
}

#[cfg(target_os = "linux")]
fn array_library() -> std::path::PathBuf {
    use std::sync::LazyLock;
    static LIB: LazyLock<tempfile::TempDir> = LazyLock::new(|| {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("array.c");
        std::fs::write(
            &source,
            r#"
            #include "svdpi.h"
            #include <string.h>
            typedef struct { const char *name; int code; } label_t;
            int fill_labels(svOpenArrayHandle a) {
                if (svLeft(a,1)!=5 || svRight(a,1)!=3 ||
                    svSizeOfArray(a)!=3*sizeof(label_t)) return 0;
                label_t *data = svGetArrayPtr(a);
                if (!data || svGetArrElemPtr1(a,5)!=data+2) return 0;
                data[0] = (label_t){"low", 1};
                data[1] = (label_t){"middle", 2};
                data[2] = (label_t){"high", 39};
                return 1;
            }
            typedef struct { signed char tag; int n; } item_t;
            typedef struct { item_t items[2]; signed char tail; } batch_t;
            int edit_batches(svOpenArrayHandle a) {
                batch_t *b = svGetArrElemPtr1(a, 1);
                if (!b || svSizeOfArray(a) != 2 * sizeof(batch_t) ||
                    b->items[1].tag != 7 || b->items[0].n != 11 || b->tail != 3)
                    return 0;
                b->items[1].tag += 2;
                b->items[0].n += b->tail;
                ++b->tail;
                return 1;
            }
            int edit_rows(svOpenArrayHandle a) {
                if (svDimensions(a)!=2 || svLeft(a,2)!=5 || svRight(a,2)!=3 ||
                    svSize(a,2)!=3 || svIncrement(a,2)!=1) return 0;
                if (!svSize(a,1)) return !svGetArrayPtr(a) && !svSizeOfArray(a);
                int *p = svGetArrElemPtr2(a,1,3);
                int *q = svGetArrElemPtr(a,0,5);
                int *all = svGetArrayPtr(a);
                if (!p || !q || !all || svSizeOfArray(a)!=24 || p!=all+3 || q!=all+2 ||
                    *p!=41 || *q!=15) return 0;
                ++*p;
                ++*q;
                return 1;
            }
            int edit_queues(svOpenArrayHandle a) {
                if (svDimensions(a)!=2 || svLeft(a,1)!=4 || svRight(a,1)!=2 ||
                    svSize(a,0)!=37) return 0;
                if (svSizeOfArray(a)) {
                    svBitVecVal *p = svGetArrayPtr(a);
                    return p && svSizeOfArray(a)==24 && svSize(a,2)==1 &&
                        svGetArrElemPtr2(a,4,0)==p+4 && p[0]==7 && p[4]==9;
                }
                if (svGetArrayPtr(a) || svGetArrElemPtr2(a,2,1) ||
                    svGetArrElemPtr2(a,3,0) || svGetArrElemPtr2(a,4,-1) ||
                    svGetArrElemPtr2(a,4,2)) return 0;
                svBitVecVal words[2] = {0};
                svGetBitArrElem2VecVal(words,a,4,1);
                if (words[0]!=41 || words[1]!=17) return 0;
                ++words[0];
                svPutBitArrElemVecVal(a,words,4,1);
                return 1;
            }
            int packed_value(svOpenArrayHandle bits) {
                if (svDimensions(bits) || svLeft(bits,0)!=40 || svSizeOfArray(bits)!=8) return 0;
                svBitVecVal part;
                svGetPartselBit(&part,svGetArrayPtr(bits),28,12);
                return part;
            }
            int shape(svOpenArrayHandle bits, int count) {
                return svSize(bits,0)==39 && svSize(bits,1)==count &&
                    svIncrement(bits,1)==-1 && svLow(bits,1)==0 && svHigh(bits,1)==count-1 &&
                    svSizeOfArray(bits)==8*count;
            }
            int wide(svOpenArrayHandle bits, svOpenArrayHandle logic) {
                if (svSize(bits,0)!=257 || svSizeOfArray(bits)!=36 ||
                    svSize(logic,0)!=69 || svSizeOfArray(logic)!=24) return 0;
                svBitVecVal *b = svGetArrElemPtr1(bits,0);
                svLogicVecVal *v = svGetArrElemPtr1(logic,0);
                if (!b || !v || b[8]!=1 || b[1]!=67 || svGetBitselLogic(v,64)!=sv_x ||
                    svGetBitselLogic(v,51)!=sv_z || svGetBitselLogic(v,1)!=sv_1) return 0;
                b[8]=0;
                b[4]=17;
                svPutBitselLogic(v,64,sv_1);
                svPutBitselLogic(v,6,sv_x);
                return 1;
            }
            int fill(svOpenArrayHandle h, svOpenArrayHandle q) {
                int n = svSize(h,1);
                if (n != svSize(q,1)) return -1;
                if (svIncrement(q,1)!=-1 || svHigh(q,1)!=n-1 || svLow(q,1)!=0) return -4;
                if (!n) return svGetArrayPtr(h) || svSizeOfArray(q) ? -2 : 0;
                if (svSizeOfArray(h)!=n*4 || svLeft(q,1)!=0 || svRight(q,1)!=n-1) return -3;
                int *p = svGetArrayPtr(h);
                for (int i=0; i<n; ++i) {
                    p[i] += 3;
                    svPutLogicArrElem1(q, i ? sv_z : sv_x, i);
                }
                return n;
            }
            int inspect(svOpenArrayHandle a, svOpenArrayHandle b) {
                if (svDimensions(a)!=2 || svLeft(a,1)!=2 || svRight(a,1)!=1 ||
                    svLow(a,2)!=-2 || svHigh(a,2)!=0 || svIncrement(a,2)!=-1 ||
                    svSize(a,0)!=32 || svSize(a,2)!=3 || svSizeOfArray(a)!=24 ||
                    svGetArrElemPtr2(a,0,0) || svGetArrElemPtr1(a,1)) return 0;
                int *p = svGetArrElemPtr(a, 1, -1);
                if (!p || p != (int *)svGetArrayPtr(a)+1 || *p!=19) return 1;
                if (svDimensions(b)!=1 || svLeft(b,0)!=68 || svSizeOfArray(b)!=48) return 2;
                svLogicVecVal v[3];
                svGetLogicArrElem1VecVal(v,b,7);
                if (svGetBitselLogic(v,36)!=sv_z || svGetBitselLogic(v,33)!=sv_x) return 3;
                svLogicVecVal part;
                svGetPartselLogic(&part,v,29,8);
                if (part.aval!=16 || part.bval!=144) return 4;
                svPutPartselLogic(v, (svLogicVecVal){0xa3,0},29,8);
                svPutLogicArrElemVecVal(b,v,7);
                *p = 42;
                return 5;
            }
        "#,
        )
        .unwrap();
        let output = std::process::Command::new("cc")
            .args(["-std=c11", "-Wall", "-Werror", "-fPIC", "-shared", "-I"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/dpi/sources"))
            .arg(source)
            .arg("-o")
            .arg(dir.path().join("test.so"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        dir
    });
    LIB.path().join("test.so")
}

#[cfg(target_os = "linux")]
fn open_arrays(dynamic: bool) -> SimulatorBuilder<'static> {
    // SAFETY: inspect takes two svOpenArrayHandles and returns an int.
    unsafe {
        builder(if dynamic {
            r#"
            module Top(input bit clk, output int result);
                import "DPI-C" function int fill(inout int a[], inout logic b[]);
                import "DPI-C" function int shape(input bit [] bits[], input int count);
                import "DPI-C" function int wide(inout bit [] bits[], inout logic [68:0] data[]);
                int dyn[];
                logic q[$];
                bit [38:0] words[];
                bit [256:0] large_words[];
                logic [68:0] samples[$];
                always_ff @(posedge clk) begin
                    result = fill(dyn,q) + shape(words,0);
                    words = new[1];
                    result += shape(words,1);
                    large_words = new[1];
                    large_words[0] = {1'b1, 192'b0, 32'd67, 32'b0};
                    samples.push_back({4'b0,1'bx,12'b0,1'bz,51'd2});
                    result += wide(large_words, samples);
                    if (large_words[0] == {97'b0,32'd17,64'b0,32'd67,32'b0} &&
                        samples[0] === {4'b0,1'b1,12'b0,1'bz,44'b0,1'bx,6'd2})
                        result += 100;
                    dyn = new[2];
                    dyn[0] = 1;
                    dyn[1] = 9;
                    q.push_back(0);
                    q.push_back(1);
                    result += fill(dyn,q);
                    if (q[0] === 1'bx && q[1] === 1'bz)
                        result += dyn[0]*10 + dyn[1];
                end
            endmodule
        "#
        } else {
            r#"
            module Top(input bit clk, output int result);
                import "DPI-C" function int packed_value(input bit [] bits);
                import "DPI-C" function int inspect(inout int a[][], inout logic [] b[]);
                int x[2:1][-2:0];
                logic [68:0] y[7:8];
                always_ff @(posedge clk) begin
                    x[1][-1] = 19;
                    y[7] = 0;
                    y[7][36] = 1'bz;
                    y[7][33] = 1'bx;
                    result = inspect(x,y);
                    if (result == 5) result = x[1][-1] + y[7][36:29] +
                        packed_value({1'b0,12'habc,28'd0});
                end
            endmodule
        "#
        })
        .dpi_library(array_library())
        .four_state(true)
    }
}

#[cfg(target_os = "linux")]
dpi_backends! {
    fn open_array_access(sim) {
        @build open_arrays(false);
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(205u32 + 0xabc));
    }

    fn open_array_selected_rows_keep_their_bounds_and_capture_indices_once(sim) {
        // SAFETY: edit_rows accepts one open-array handle and returns an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int edit_rows(inout int data[][]);
                    int bank[2][2][5:3], calls;
                    function automatic int index();
                        calls++;
                        return 1;
                    endfunction
                    always_ff @(posedge clk) begin
                        bank[1][0][5] = 15;
                        bank[1][1][3] = 41;
                        result = edit_rows(bank[index()]);
                        result += bank[1][1][3] + 100 * bank[1][0][5] + 10000 * calls;
                    end
                endmodule
            "#).dpi_library(array_library())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(11643u32));
    }

    fn open_array_record_member_preserves_dimensions_and_copies(sim) {
        // SAFETY: edit_rows takes one open array handle and returns an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int edit_rows(inout int data[][]);
                    typedef struct { int tag; int data[2][5:3]; int tail; } block_t;
                    block_t rows[];
                    always_ff @(posedge clk) begin
                        rows = new[2];
                        rows[0].tag = 7;
                        rows[0].data[0][5] = 15;
                        rows[0].data[1][3] = 41;
                        rows[0].tail = 8;
                        rows[1] = rows[0];
                        result = edit_rows(rows[1].data);
                        result += rows[1].tag + rows[1].tail + rows[1].data[1][3]
                            + 100 * rows[1].data[0][5] + 10000 * rows[0].data[1][3];
                    end
                endmodule
            "#).dpi_library(array_library())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(411658u32));
    }

    fn open_array_selected_member_row_keeps_the_remaining_dimensions(sim) {
        // SAFETY: edit_rows accepts an open array handle and returns an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int edit_rows(inout int data[][]);
                    typedef struct { int tag; int data[-3:-2][2][5:3]; int tail; } block_t;
                    block_t rows[];
                    int calls;
                    function automatic int row();
                        calls++;
                        return -2;
                    endfunction
                    always_ff @(posedge clk) begin
                        rows = new[2];
                        rows[0].tag = 7;
                        rows[0].data[-2][0][5] = 15;
                        rows[0].data[-2][1][3] = 41;
                        rows[0].data[-3][1][3] = 99;
                        rows[0].tail = 8;
                        rows[1] = rows[0];
                        result = edit_rows(rows[1].data[row()]);
                        if (calls == 1 && rows[1].tag == 7 && rows[1].tail == 8 &&
                            rows[1].data[-3][1][3] == 99 && rows[0].data[-2][1][3] == 41 &&
                            rows[1].data[-2][1][3] == 42 && rows[1].data[-2][0][5] == 16)
                            result += 41;
                    end
                endmodule
            "#).dpi_library(array_library())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(42u32));
    }

    fn dynamic_array_access(sim) {
        @build open_arrays(true);
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(157u32));
    }

    fn sized_formal_with_variable_queues(sim) {
        // SAFETY: edit_queues takes one svOpenArrayHandle and returns an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int edit_queues(inout bit [] a[4:2][]);
                    bit [36:0] x[][$], saved[][$];
                    always_ff @(posedge clk) begin
                        x = new[3];
                        x[2].push_back(7);
                        x[1].push_back(8);
                        x[0].push_back(9);
                        result = edit_queues(x);
                        x[1].delete();
                        x[0].push_back(37'h11_0000_0029);
                        saved = x;
                        result += edit_queues(x);
                        if (x[0][1] == 37'h11_0000_002a && saved[0][1] == 37'h11_0000_0029 &&
                            x[2].size() == 1 && x[1].size() == 0 && x[0].size() == 2)
                            result += 40;
                    end
                endmodule
            "#).dpi_library(array_library())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(42u32));
    }

    fn output_open_array_keeps_fixed_record_bounds(sim) {
        // SAFETY: fill_labels accepts one open array of label_t and returns an int.
        @build unsafe {
            celox::Simulation::from_sv_sources(vec![(r#"
                module Top(output int result);
                    typedef struct { string name; int code; } label_t;
                    import "DPI-C" function int fill_labels(output label_t labels[]);
                    label_t data[5:3];
                    initial begin
                        result = fill_labels(data);
                        if (data[3].name == "low" && data[5].name == "high")
                            result += data[4].code + data[5].code;
                    end
                endmodule
            "#, Path::new("dpi-output.sv"))], "Top").dpi_library(array_library())
        };
        sim.run_until(0).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(42u32));
    }

    fn open_arrays_with_repeated_padded_records(sim) {
        // SAFETY: edit_batches takes one open array of batch_t and returns an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    typedef struct { byte tag; int n; } item_t;
                    typedef struct { item_t items[2:1]; byte tail; } batch_t;
                    import "DPI-C" function int edit_batches(inout batch_t a[]);
                    batch_t b[];
                    always_ff @(posedge clk) begin
                        b = new[2];
                        b[1].items[2].tag = 7;
                        b[1].items[1].n = 11;
                        b[1].tail = 3;
                        result = edit_batches(b);
                        if (b[1].items[2].tag == 9 && b[1].items[1].n == 14 &&
                            b[1].tail == 4 && b[0].items[2].tag == 0)
                            result += 41;
                    end
                endmodule
            "#).dpi_library(array_library())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(42u32));
    }

    fn dynamic_array_fixed_rows(sim) {
        // SAFETY: edit_rows takes one svOpenArrayHandle and returns an int.
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int edit_rows(inout int a[][]);
                    int x[][5:3], saved[][5:3];
                    always_ff @(posedge clk) begin
                        result = edit_rows(x);
                        x = new[2];
                        x[0][5] = 15;
                        x[1][3] = 41;
                        saved = x;
                        result += edit_rows(x);
                        if (x[1][3] == 42 && x[0][5] == 16 &&
                            saved[1][3] == 41 && saved[0][5] == 15)
                            result += 40;
                    end
                endmodule
            "#).dpi_library(array_library())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(42u32));
    }
}

unsafe extern "C" fn update_packed(values: *mut u32) {
    // SAFETY: two packed bit[68:0] elements each occupy three adjacent u32s.
    let values = unsafe { std::slice::from_raw_parts_mut(values, 6) };
    if values[0] == 1 && values[2] & 31 == 17 && values[3] == 2 && values[5] & 31 == 19 {
        values[2] = 9;
        values[3] = 123;
        values[4] = 456;
    }
}

dpi_backends! {
    fn unaligned_packed_elements(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function void update_packed(inout bit [68:0] x[2]);
                    bit [68:0] data[2];
                    always_ff @(posedge clk) begin
                        data[0] = {5'd17, 64'd1};
                        data[1] = {5'd19, 64'd2};
                        update_packed(data);
                        result = data[0][68:64] + data[1][31:0] + data[1][63:32] + data[1][68:64];
                    end
                endmodule
            "#).dpi_function("update_packed", update_packed as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(607u32));
    }
}

#[test]
fn mismatched_array_rank_is_rejected_before_calling_c() {
    let Err(error) = unsafe {
        builder(
            r#"
            module Top(input bit clk, output int result);
                import "DPI-C" function void update_packed(inout bit [68:0] arg[][]);
                bit [68:0] a[2];
                always_ff @(posedge clk) begin
                    update_packed(a);
                    result = a[1][31:0];
                end
            endmodule
        "#,
        )
        .dpi_function("update_packed", update_packed as *const ())
    }
    .build_interpreter() else {
        panic!("wrong array rank")
    };
    assert!(error.to_string().contains("array"), "{error}");
}

unsafe extern "C" fn swap_strings(values: *mut *const std::ffi::c_char) -> i32 {
    // SAFETY: the formal contains two valid NUL-terminated C strings.
    unsafe {
        let p = std::slice::from_raw_parts_mut(values, 2);
        let ok =
            std::ffi::CStr::from_ptr(p[0]) == c"green" && std::ffi::CStr::from_ptr(p[1]) == c"blue";
        p.swap(0, 1);
        i32::from(ok)
    }
}

dpi_backends! {
    fn string_elements(sim) {
        @build unsafe {
            builder(r#"
                module Top(input bit clk, output int result);
                    import "DPI-C" function int swap_strings(inout string values[2]);
                    string data[2];
                    always_ff @(posedge clk) begin
                        data[0] = "green";
                        data[1] = "blue";
                        result = swap_strings(data);
                        if (data[0] == "blue" && data[1] == "green") result += 2;
                    end
                endmodule
            "#).dpi_function("swap_strings", swap_strings as *const ())
        };
        sim.tick(sim.event("clk")).unwrap();
        assert_eq!(sim.get(sim.signal("result")), BigUint::from(3u32));
    }
}
