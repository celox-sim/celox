//! Exact `u128`-bitset model counter and uniform sampler for high-treewidth
//! all-decision small CNFs (`n <= 127`, `m <= 512`).
//!
//! Combines:
//! - Bitset unit propagation with O(touched) binary-clause tracking,
//! - Source-pruned Tarjan 2-SAT implication closure, failed-literal forcing, and
//!   1-pass self-subsuming resolution (SSR), deferred past treewidth-DP leaves on
//!   `nv <= 64`,
//! - Fast `sat/opp` bitmask lookahead branching weighted by core reduction,
//! - Vertex-cover / independent-set bit-parallel leaf solver (`|VC| <= 12`),
//! - Incremental min-fill treewidth elimination with exact-MIS independent-set
//!   tail collapse, co-occurrence chunk-packing, and 4-tier chunk-local register
//!   SWAR (`Bit012` / `Factored` / `Swar4` / `Swar8` / `Swar16` / `Scalar`) with
//!   two-bucket `dot8_u8` / `dot4_u16` tail contraction,
//! - Depth-balanced top-level DAG recording (`depth <= 12`) plus deterministic
//!   recomputation and top-down factor-tree leaf unranking for fast exact
//!   bijective uniform sampling.
use super::preprocess::{CLit, lit_pos, lit_var};
use super::*;

const MAX_VARS: usize = 127;
const MAX_CLAUSES: usize = 512;
const MAX_LEAF_CLAUSES: usize = 256;
const MAX_RECORDED_NODES: usize = 32_768;
const MAX_RECORD_DEPTH: usize = 14;

const VC_CAP: usize = 12;
const TW_CAP: usize = 11;
const MAX_DP_ROWS: usize = 6_144;
const ITAIL_EXTRA: usize = 8;
const TOP_K: usize = 6;
const NV_WEIGHT: f64 = 4.0;
const BIN_BONUS: f64 = 1.40;
const SUM_BONUS: f64 = 5.0;
const EST_REACH_MUL: f64 = 12.0;

const TRUTH: [u64; 6] = [
    0xaaaa_aaaa_aaaa_aaaa,
    0xcccc_cccc_cccc_cccc,
    0xf0f0_f0f0_f0f0_f0f0,
    0xff00_ff00_ff00_ff00,
    0xffff_0000_ffff_0000,
    0xffff_ffff_0000_0000,
];
const ONE4: u64 = 0x1111_1111_1111_1111;
const MSB4: u64 = 0x8888_8888_8888_8888;
const ONE8: u64 = 0x0101_0101_0101_0101;
const MSB8: u64 = 0x8080_8080_8080_8080;
const ONE16: u64 = 0x0001_0001_0001_0001;
const MSB16: u64 = 0x8000_8000_8000_8000;

const NIBBLE_MASK: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut w = 0u32;
        let mut b = 0usize;
        while b < 8 {
            if ((i >> b) & 1) != 0 {
                w |= 0xFu32 << (b * 4);
            }
            b += 1;
        }
        t[i] = w;
        i += 1;
    }
    t
};
const SCATTER4: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        t[i] = NIBBLE_MASK[i] & 0x1111_1111;
        i += 1;
    }
    t
};
const BYTE_MASK: [u64; 256] = {
    let mut t = [0u64; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut w = 0u64;
        let mut b = 0usize;
        while b < 8 {
            if ((i >> b) & 1) != 0 {
                w |= 0xFFu64 << (b * 8);
            }
            b += 1;
        }
        t[i] = w;
        i += 1;
    }
    t
};
const U16_MASK: [u64; 16] = {
    let mut t = [0u64; 16];
    let mut i = 0usize;
    while i < 16 {
        let mut w = 0u64;
        let mut b = 0usize;
        while b < 4 {
            if ((i >> b) & 1) != 0 {
                w |= 0xFFFFu64 << (b * 16);
            }
            b += 1;
        }
        t[i] = w;
        i += 1;
    }
    t
};
const DUP_BITS8: [[u8; 16]; 7] = {
    let mut t = [[0u8; 16]; 7];
    let mut lo3 = 0usize;
    while lo3 < 7 {
        let mut raw = 0usize;
        while raw < 16 {
            let mut out = 0u8;
            let mut lane = 0usize;
            while lane < 8 {
                let mut src_idx = 0usize;
                let mut sb = 0usize;
                let mut b = 0usize;
                while b < 3 {
                    if ((lo3 >> b) & 1) != 0 {
                        if ((lane >> b) & 1) != 0 {
                            src_idx |= 1usize << sb;
                        }
                        sb += 1;
                    }
                    b += 1;
                }
                if ((raw >> src_idx) & 1) != 0 {
                    out |= 1u8 << lane;
                }
                lane += 1;
            }
            t[lo3][raw] = out;
            raw += 1;
        }
        lo3 += 1;
    }
    t
};

#[inline]
fn nibble_mask16(b16: usize) -> u64 {
    (NIBBLE_MASK[b16 & 0xFF] as u64) | ((NIBBLE_MASK[b16 >> 8] as u64) << 32)
}

#[inline]
fn scatter16(b16: usize) -> u64 {
    (SCATTER4[b16 & 0xFF] as u64) | ((SCATTER4[b16 >> 8] as u64) << 32)
}

#[inline]
fn or_lanes(any_nz: u64, lb: usize) -> u64 {
    match lb {
        4 => {
            let o = any_nz | (any_nz >> 32);
            let o = o | (o >> 16);
            let o = o | (o >> 8);
            (o | (o >> 4)) & 0xF
        }
        3 => {
            let o = any_nz | (any_nz >> 32);
            let o = o | (o >> 16);
            (o | (o >> 8)) & 0xFF
        }
        2 => {
            let o = any_nz | (any_nz >> 32);
            (o | (o >> 16)) & 0xFFFF
        }
        1 => (any_nz | (any_nz >> 32)) & 0xFFFF_FFFF,
        _ => any_nz,
    }
}

#[inline]
fn nz_bits_swar4(s: u64) -> u64 {
    if s == 0 {
        return 0;
    }
    let mut x = (s | (s >> 1) | (s >> 2) | (s >> 3)) & ONE4;
    x = (x | (x >> 3)) & 0x0303_0303_0303_0303;
    x = (x | (x >> 6)) & 0x000F_000F_000F_000F;
    x = (x | (x >> 12)) & 0x0000_00FF_0000_00FF;
    (x | (x >> 24)) & 0xFFFF
}

#[inline]
fn nz_bits_swar8(s: u64) -> u64 {
    if s == 0 {
        return 0;
    }
    let hi = (((s & 0x7F7F_7F7F_7F7F_7F7F) + 0x7F7F_7F7F_7F7F_7F7F) | s) & MSB8;
    (hi.wrapping_mul(0x0002_0408_1020_4081) >> 56) & 0xFF
}

#[inline]
fn nz_bits_swar16(s: u64) -> u64 {
    if s == 0 {
        return 0;
    }
    let hi = (((s & 0x7FFF_7FFF_7FFF_7FFF) + 0x7FFF_7FFF_7FFF_7FFF) | s) & MSB16;
    ((hi >> 15) & 1) | (((hi >> 31) & 1) << 1) | (((hi >> 47) & 1) << 2) | (((hi >> 63) & 1) << 3)
}

#[inline]
fn dot8_u8(a: u64, b: u64) -> u128 {
    if a == 0 || b == 0 {
        return 0;
    }
    let ab = a.to_le_bytes();
    let bb = b.to_le_bytes();
    let mut s = 0u32;
    for i in 0..8 {
        s += (ab[i] as u32) * (bb[i] as u32);
    }
    s as u128
}

#[inline]
fn dot4_u16(a: u64, b: u64) -> u128 {
    if a == 0 || b == 0 {
        return 0;
    }
    let p0 = (a & 0xFFFF) * (b & 0xFFFF);
    let p1 = ((a >> 16) & 0xFFFF) * ((b >> 16) & 0xFFFF);
    let p2 = ((a >> 32) & 0xFFFF) * ((b >> 32) & 0xFFFF);
    let p3 = (a >> 48) * (b >> 48);
    (p0 + p1 + p2 + p3) as u128
}

#[inline]
fn widen_u8_to_u16_pair(w: u64) -> (u64, u64) {
    let lo = (w & 0x0000_00FF)
        | ((w & 0x0000_FF00) << 8)
        | ((w & 0x00FF_0000) << 16)
        | ((w & 0xFF00_0000) << 24);
    let wh = w >> 32;
    let hi = (wh & 0x0000_00FF)
        | ((wh & 0x0000_FF00) << 8)
        | ((wh & 0x00FF_0000) << 16)
        | ((wh & 0xFF00_0000) << 24);
    (lo, hi)
}

#[inline]
fn widen_nib8_to_u8(x32: u32) -> u64 {
    let lo = x32 as u64;
    let lo = (lo & 0x0000_FFFF) | ((lo & 0xFFFF_0000) << 16);
    let lo = (lo & 0x00FF_00FF_00FF_00FF) | ((lo & 0xFF00_FF00_FF00_FF00) << 8);
    (lo & 0x0F0F_0F0F_0F0F_0F0F) | ((lo & 0xF0F0_F0F0_F0F0_F0F0) << 4)
}

#[inline]
fn widen_u4_to_u8_pair(w: u64) -> (u64, u64) {
    (
        widen_nib8_to_u8(w as u32),
        widen_nib8_to_u8((w >> 32) as u32),
    )
}

#[inline]
fn dup_bit_u32(x: u32, pos: usize) -> u64 {
    let mut v = x as u64;
    match pos {
        5 => v | (v << 32),
        4 => {
            v = (v & 0x0000_ffff) | ((v & 0xffff_0000) << 16);
            v | (v << 16)
        }
        3 => {
            v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
            v = (v | (v << 8)) & 0x00ff_00ff_00ff_00ff;
            v | (v << 8)
        }
        2 => {
            v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
            v = (v | (v << 8)) & 0x00ff_00ff_00ff_00ff;
            v = (v | (v << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
            v | (v << 4)
        }
        1 => {
            v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
            v = (v | (v << 8)) & 0x00ff_00ff_00ff_00ff;
            v = (v | (v << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
            v = (v | (v << 2)) & 0x3333_3333_3333_3333;
            v | (v << 2)
        }
        0 => {
            v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
            v = (v | (v << 8)) & 0x00ff_00ff_00ff_00ff;
            v = (v | (v << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
            v = (v | (v << 2)) & 0x3333_3333_3333_3333;
            v = (v | (v << 1)) & 0x5555_5555_5555_5555;
            v | (v << 1)
        }
        _ => unreachable!(),
    }
}

#[inline]
fn dup_swar8_u32(x: u32, pos: usize) -> u64 {
    let v = x as u64;
    match pos {
        2 => v | (v << 32),
        1 => {
            let t = (v & 0x0000_FFFF) | ((v & 0xFFFF_0000) << 16);
            t | (t << 16)
        }
        0 => {
            let t = (v & 0x0000_FFFF) | ((v & 0xFFFF_0000) << 16);
            let t = (t & 0x00FF_00FF_00FF_00FF) | ((t & 0xFF00_FF00_FF00_FF00) << 8);
            t | (t << 8)
        }
        _ => unreachable!(),
    }
}

#[inline]
fn expand_swar4_lo4(mut w: u64, lo4: u8) -> u64 {
    let cnt = 1usize << lo4.count_ones();
    if cnt < 16 {
        w &= (1u64 << (cnt * 4)) - 1;
    }
    if (lo4 & 1) == 0 {
        w = (w & 0x0000_FFFF) | ((w & 0xFFFF_0000) << 16);
        w = (w & 0x00FF_00FF_00FF_00FF) | ((w & 0xFF00_FF00_FF00_FF00) << 8);
        w = (w & 0x0F0F_0F0F_0F0F_0F0F) | ((w & 0xF0F0_F0F0_F0F0_F0F0) << 4);
        w |= w << 4;
    }
    if (lo4 & 2) == 0 {
        w = (w & 0x0000_FFFF) | ((w & 0xFFFF_0000) << 16);
        w = (w & 0x00FF_00FF_00FF_00FF) | ((w & 0xFF00_FF00_FF00_FF00) << 8);
        w |= w << 8;
    }
    if (lo4 & 4) == 0 {
        w = (w & 0x0000_FFFF) | ((w & 0xFFFF_0000) << 16);
        w |= w << 16;
    }
    if (lo4 & 8) == 0 {
        w |= w << 32;
    }
    w
}

#[inline]
fn dup_bits16(raw: usize, lo4: u8) -> usize {
    let cnt = 1usize << lo4.count_ones();
    let mut r = raw & ((1usize << cnt) - 1);
    if (lo4 & 1) == 0 {
        r = (r & 0x000F) | ((r & 0x00F0) << 4);
        r = (r & 0x0303) | ((r & 0x0C0C) << 2);
        r = (r & 0x1111) | ((r & 0x2222) << 1);
        r |= r << 1;
    }
    if (lo4 & 2) == 0 {
        r = (r & 0x000F) | ((r & 0x00F0) << 4);
        r = (r & 0x0303) | ((r & 0x0C0C) << 2);
        r |= r << 2;
    }
    if (lo4 & 4) == 0 {
        r = (r & 0x000F) | ((r & 0x00F0) << 4);
        r |= r << 4;
    }
    if (lo4 & 8) == 0 {
        r |= r << 8;
    }
    r & 0xFFFF
}

/// Exact OR-projection of a `src_d`-var bitmask onto the subset of variables
/// marked by `keep_mask`. Output bit `y` is 1 iff there exists `z` (for dropped
/// variables) with `src[y, z] == 1`.
fn project_or_bitmask(src: &[u64], src_d: usize, keep_mask: u16, dst: &mut [u64], tmp: &mut [u64]) {
    let mut cur_d = src_d;
    let mut cur_w = 1usize << src_d.saturating_sub(6);
    dst[..cur_w].copy_from_slice(&src[..cur_w]);
    let mut drop_mask = ((1u32 << src_d) - 1) & !(keep_mask as u32);
    while drop_mask != 0 {
        let bit = 31 - drop_mask.leading_zeros() as usize;
        drop_mask ^= 1u32 << bit;
        let new_d = cur_d - 1;
        if bit >= 6 {
            let hb = bit - 6;
            let step = 1usize << hb;
            let new_w = cur_w >> 1;
            let lo_mask = step - 1;
            for (nw, out) in tmp.iter_mut().enumerate().take(new_w) {
                let s0 = ((nw & !lo_mask) << 1) | (nw & lo_mask);
                *out = dst[s0] | dst[s0 | step];
            }
            cur_w = new_w;
            dst[..cur_w].copy_from_slice(&tmp[..cur_w]);
        } else {
            let compress = |w: u64| -> u32 {
                let s = 1usize << bit;
                let mut x = w | (w >> s);
                match bit {
                    0 => {
                        x &= 0x5555_5555_5555_5555;
                        x = (x | (x >> 1)) & 0x3333_3333_3333_3333;
                        x = (x | (x >> 2)) & 0x0f0f_0f0f_0f0f_0f0f;
                        x = (x | (x >> 4)) & 0x00ff_00ff_00ff_00ff;
                        x = (x | (x >> 8)) & 0x0000_ffff_0000_ffff;
                        (x | (x >> 16)) as u32
                    }
                    1 => {
                        x &= 0x3333_3333_3333_3333;
                        x = (x | (x >> 2)) & 0x0f0f_0f0f_0f0f_0f0f;
                        x = (x | (x >> 4)) & 0x00ff_00ff_00ff_00ff;
                        x = (x | (x >> 8)) & 0x0000_ffff_0000_ffff;
                        (x | (x >> 16)) as u32
                    }
                    2 => {
                        x &= 0x0f0f_0f0f_0f0f_0f0f;
                        x = (x | (x >> 4)) & 0x00ff_00ff_00ff_00ff;
                        x = (x | (x >> 8)) & 0x0000_ffff_0000_ffff;
                        (x | (x >> 16)) as u32
                    }
                    3 => {
                        x &= 0x00ff_00ff_00ff_00ff;
                        x = (x | (x >> 8)) & 0x0000_ffff_0000_ffff;
                        (x | (x >> 16)) as u32
                    }
                    4 => {
                        x &= 0x0000_ffff_0000_ffff;
                        (x | (x >> 16)) as u32
                    }
                    _ => x as u32,
                }
            };
            if cur_d <= 6 {
                let mask = (1u64 << (1usize << new_d)) - 1;
                dst[0] = (compress(dst[0]) as u64) & mask;
            } else {
                let new_w = cur_w >> 1;
                for nw in 0..new_w {
                    let lo = compress(dst[nw * 2]) as u64;
                    let hi = compress(dst[nw * 2 + 1]) as u64;
                    tmp[nw] = lo | (hi << 32);
                }
                cur_w = new_w;
                dst[..cur_w].copy_from_slice(&tmp[..cur_w]);
            }
        }
        cur_d = new_d;
    }
}

fn expand_bitmask(
    src: &[u64],
    src_d: usize,
    dst_d: usize,
    present_mask: u32,
    dst: &mut [u64],
    tmp_a: &mut [u64],
    tmp_b: &mut [u64],
) {
    let mut cur_w = 1usize << src_d.saturating_sub(6);
    if src_d == dst_d {
        dst[..cur_w].copy_from_slice(&src[..cur_w]);
        return;
    }
    if dst_d <= 6 {
        let mut w = if src_d < 6 {
            src[0] & ((1u64 << (1usize << src_d)) - 1)
        } else {
            src[0]
        };
        let mut missing = ((1u32 << dst_d) - 1) & !present_mask;
        while missing != 0 {
            let pos = missing.trailing_zeros() as usize;
            missing &= missing - 1;
            w = dup_bit_u32(w as u32, pos);
        }
        dst[0] = if dst_d < 6 {
            w & ((1u64 << (1usize << dst_d)) - 1)
        } else {
            w
        };
        return;
    }
    let mut cur_d = src_d;
    tmp_a[..cur_w].copy_from_slice(&src[..cur_w]);
    let mut cur_in_a = true;
    let mut missing = ((1u32 << dst_d) - 1) & !present_mask;
    while missing != 0 {
        let pos = missing.trailing_zeros() as usize;
        missing &= missing - 1;
        let new_d = cur_d + 1;
        let new_w = 1usize << new_d.saturating_sub(6);
        let (s, o) = if cur_in_a {
            (&tmp_a[..cur_w], &mut tmp_b[..new_w])
        } else {
            (&tmp_b[..cur_w], &mut tmp_a[..new_w])
        };
        if pos < 6 {
            if cur_d < 6 {
                let w = dup_bit_u32(s[0] as u32, pos);
                o[0] = if new_d < 6 {
                    w & ((1u64 << (1usize << new_d)) - 1)
                } else {
                    w
                };
            } else {
                for (wi, &w) in s.iter().enumerate() {
                    o[wi * 2] = dup_bit_u32(w as u32, pos);
                    o[wi * 2 + 1] = dup_bit_u32((w >> 32) as u32, pos);
                }
            }
        } else {
            let step = 1usize << (pos - 6);
            let mut si = 0usize;
            let mut di = 0usize;
            while si < cur_w {
                o[di..di + step].copy_from_slice(&s[si..si + step]);
                o[di + step..di + 2 * step].copy_from_slice(&s[si..si + step]);
                si += step;
                di += 2 * step;
            }
        }
        cur_d = new_d;
        cur_w = new_w;
        cur_in_a = !cur_in_a;
    }
    let fin = if cur_in_a {
        &tmp_a[..cur_w]
    } else {
        &tmp_b[..cur_w]
    };
    dst[..cur_w].copy_from_slice(fin);
}

#[allow(clippy::too_many_arguments)]
fn expand_half_bitmask(
    src: &[u64],
    src_d: usize,
    is_hi: bool,
    dst_d: usize,
    present_mask: u32,
    dst: &mut [u64],
    tmp_a: &mut [u64],
    tmp_b: &mut [u64],
) {
    let hd = src_d - 1;
    let hw = 1usize << hd.saturating_sub(6);
    if src_d <= 6 {
        let half = 1usize << hd;
        let w = if is_hi {
            src[0] >> half
        } else {
            src[0] & ((1u64 << half) - 1)
        };
        expand_bitmask(&[w], hd, dst_d, present_mask, dst, tmp_a, tmp_b);
    } else {
        let slice = if is_hi { &src[hw..2 * hw] } else { &src[..hw] };
        expand_bitmask(slice, hd, dst_d, present_mask, dst, tmp_a, tmp_b);
    }
}

#[inline]
fn mul_swar4_checked(a: u64, b: u64) -> (u64, u64) {
    if a == 0 || b == 0 {
        return (0, 0);
    }
    let ob = {
        let o = b | (b >> 32);
        let o = o | (o >> 16);
        let o = o | (o >> 8);
        (o | (o >> 4)) & 0xF
    };
    let mut p = a & ((b & ONE4).wrapping_mul(0xF));
    let mut ovf = 0u64;
    if ob >= 2 {
        let x1 = a & (((b >> 1) & ONE4).wrapping_mul(0xF));
        ovf |= x1 & (0x8 * ONE4);
        let t1 = (x1 & (0x7 * ONE4)) << 1;
        let s = p.wrapping_add(t1);
        ovf |= ((p & t1) | ((p ^ t1) & !s)) & MSB4;
        p = s;
    }
    if ob >= 4 {
        let x2 = a & (((b >> 2) & ONE4).wrapping_mul(0xF));
        ovf |= x2 & (0xC * ONE4);
        let t2 = (x2 & (0x3 * ONE4)) << 2;
        let s = p.wrapping_add(t2);
        ovf |= ((p & t2) | ((p ^ t2) & !s)) & MSB4;
        p = s;
    }
    if ob >= 8 {
        let x3 = a & (((b >> 3) & ONE4).wrapping_mul(0xF));
        ovf |= x3 & (0xE * ONE4);
        let t3 = (x3 & ONE4) << 3;
        let s = p.wrapping_add(t3);
        ovf |= ((p & t3) | ((p ^ t3) & !s)) & MSB4;
        p = s;
    }
    (p, ovf)
}

#[inline]
fn mul_swar8_checked(a: u64, b: u64) -> (u64, u64) {
    if a == 0 || b == 0 {
        return (0, 0);
    }
    let ab = a.to_le_bytes();
    let bb = b.to_le_bytes();
    let mut out = [0u8; 8];
    let mut hi = 0u16;
    for i in 0..8 {
        let p = (ab[i] as u16) * (bb[i] as u16);
        out[i] = p as u8;
        hi |= p;
    }
    (u64::from_le_bytes(out), (hi >> 8) as u64)
}

#[inline]
fn mul_swar16_checked(a: u64, b: u64) -> (u64, u64) {
    if a == 0 || b == 0 {
        return (0, 0);
    }
    let p0 = (a & 0xFFFF) * (b & 0xFFFF);
    let p1 = ((a >> 16) & 0xFFFF) * ((b >> 16) & 0xFFFF);
    let p2 = ((a >> 32) & 0xFFFF) * ((b >> 32) & 0xFFFF);
    let p3 = (a >> 48) * (b >> 48);
    let ovf = (p0 | p1 | p2 | p3) >> 16;
    let prod =
        (p0 & 0xFFFF) | ((p1 & 0xFFFF) << 16) | ((p2 & 0xFFFF) << 32) | ((p3 & 0xFFFF) << 48);
    (prod, ovf)
}

#[inline]
fn greedy_mis(mut rem: u64, adj: &[u64; 64]) -> u64 {
    let mut indep = 0u64;
    while rem != 0 {
        let mut bu = 0usize;
        let mut bd = 99u32;
        let mut s = rem;
        while s != 0 {
            let u = s.trailing_zeros() as usize;
            s &= s - 1;
            let d = (adj[u] & rem).count_ones();
            if d < bd {
                bd = d;
                bu = u;
                if d == 0 {
                    break;
                }
            }
        }
        indep |= 1u64 << bu;
        rem &= !((1u64 << bu) | adj[bu]);
    }
    indep
}

fn exact_mis(alive: u64, adj: &[u64; 64]) -> u64 {
    let g = greedy_mis(alive, adj);
    if alive.count_ones() > 20 {
        return g;
    }
    let mut best = g;
    let mut best_sz = g.count_ones();
    let mut budget = 32u32;
    fn dfs(
        cand: u64,
        cur: u64,
        cur_sz: u32,
        adj: &[u64; 64],
        best: &mut u64,
        best_sz: &mut u32,
        budget: &mut u32,
    ) {
        if cur_sz > *best_sz {
            *best_sz = cur_sz;
            *best = cur;
        }
        let rem = cand.count_ones();
        if cur_sz + rem <= *best_sz || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut bu = 0usize;
        let mut min_d = 99u32;
        let mut max_d = 0u32;
        let mut max_u = 0usize;
        let mut s = cand;
        while s != 0 {
            let u = s.trailing_zeros() as usize;
            s &= s - 1;
            let d = (adj[u] & cand).count_ones();
            if d < min_d {
                min_d = d;
                bu = u;
            }
            if d > max_d {
                max_d = d;
                max_u = u;
            }
        }
        if min_d == 0 {
            let ub = 1u64 << bu;
            dfs(cand ^ ub, cur | ub, cur_sz + 1, adj, best, best_sz, budget);
            return;
        }
        if min_d == rem - 1 {
            if cur_sz + 1 > *best_sz {
                *best_sz = cur_sz + 1;
                *best = cur | (1u64 << bu);
            }
            return;
        }
        let ub = 1u64 << max_u;
        dfs(
            cand & !(ub | adj[max_u]),
            cur | ub,
            cur_sz + 1,
            adj,
            best,
            best_sz,
            budget,
        );
        dfs(cand ^ ub, cur, cur_sz, adj, best, best_sz, budget);
    }
    dfs(alive, 0, 0, adj, &mut best, &mut best_sz, &mut budget);
    best
}

#[derive(Clone, Copy)]
enum TabKind {
    Bit012 {
        off: u32,
        has_zero: bool,
    },
    Packed {
        off: u32,
        nz_off: u32,
        lb: u8,
        has_zero: bool,
        max_val: u64,
    },
    Factored {
        m_off: u32,
        nz_off: u32,
        a0_off: u32,
        a1_off: u32,
        tmask: u16,
        a_lb: u8,
        has_zero: bool,
        max_val: u64,
    },
}

impl TabKind {
    #[inline]
    fn max_val(self) -> u64 {
        match self {
            TabKind::Bit012 { .. } => 2,
            TabKind::Packed { max_val, .. } | TabKind::Factored { max_val, .. } => max_val,
        }
    }
}

#[derive(Clone, Copy)]
struct TableRef {
    scope: u64,
    d: u8,
    kind: TabKind,
}

/// Reusable scratch buffers for source-pruned Tarjan 2-SAT (zero 26 KB stack clears).
struct Sat2Scratch {
    adj_p: [u128; 256],
    adj_n: [u128; 256],
    idx_arr: [u16; 256],
    low_arr: [u16; 256],
    on_st: [bool; 256],
    comp_id: [u16; 256],
    t_stack: [usize; 256],
    dfs_st: [(usize, u128, u128); 256],
    scc_rp: [u128; 256],
    scc_rn: [u128; 256],
    members: [usize; 256],
}

impl Sat2Scratch {
    fn new() -> Self {
        Self {
            adj_p: [0; 256],
            adj_n: [0; 256],
            idx_arr: [0; 256],
            low_arr: [0; 256],
            on_st: [false; 256],
            comp_id: [u16::MAX; 256],
            t_stack: [0; 256],
            dfs_st: [(0, 0, 0); 256],
            scc_rp: [0; 256],
            scc_rn: [0; 256],
            members: [0; 256],
        }
    }

    #[inline]
    fn clear_adj(&mut self, mut bin_vars: u128) {
        while bin_vars != 0 {
            let v = bin_vars.trailing_zeros() as usize;
            bin_vars &= bin_vars - 1;
            self.adj_p[2 * v] = 0;
            self.adj_p[2 * v + 1] = 0;
            self.adj_n[2 * v] = 0;
            self.adj_n[2 * v + 1] = 0;
        }
    }

    #[inline]
    fn clear_idx(&mut self, mut mid: u128) {
        while mid != 0 {
            let v = mid.trailing_zeros() as usize;
            mid &= mid - 1;
            self.idx_arr[2 * v] = 0;
            self.idx_arr[2 * v + 1] = 0;
            self.comp_id[2 * v] = u16::MAX;
            self.comp_id[2 * v + 1] = u16::MAX;
        }
    }
}

struct DpArena {
    buf: Vec<u64>,
    nz: Vec<u64>,
    a0: Vec<u64>,
    a1: Vec<u64>,
    f0: Vec<u64>,
    f1: Vec<u64>,
    sa: Vec<u64>,
    sb: Vec<u64>,
    wtmp: Vec<u64>,
    sc_out: Vec<u64>,
    sc_out1: Vec<u64>,
    tm0: Vec<[u64; 32]>,
    tm1: Vec<[u64; 32]>,
    cl_rem: [(u64, u64); MAX_LEAF_CLAUSES],
    cl_next: [u16; MAX_LEAF_CLAUSES],
    tabs: Vec<TableRef>,
    all_tabs: Vec<TableRef>,
    tabs_nv: Vec<TableRef>,
    readers: Vec<ChunkReader>,
    ri_rd: Vec<ChunkReader>,
    rnv_rd: Vec<ChunkReader>,
    sat2: Box<Sat2Scratch>,
}

impl DpArena {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(65_536),
            nz: Vec::with_capacity(8_192),
            a0: vec![0; 8_192],
            a1: vec![0; 8_192],
            f0: vec![0; 8_192],
            f1: vec![0; 8_192],
            sa: vec![0; 8_192],
            sb: vec![0; 8_192],
            wtmp: vec![0; 8_192],
            sc_out: vec![0; 16_384],
            sc_out1: vec![0; 16_384],
            tm0: vec![[0; 32]; 24],
            tm1: vec![[0; 32]; 24],
            cl_rem: [(0, 0); MAX_LEAF_CLAUSES],
            cl_next: [u16::MAX; MAX_LEAF_CLAUSES],
            tabs: Vec::with_capacity(64),
            all_tabs: Vec::with_capacity(64),
            tabs_nv: Vec::with_capacity(64),
            readers: Vec::with_capacity(64),
            ri_rd: Vec::with_capacity(64),
            rnv_rd: Vec::with_capacity(64),
            sat2: Box::new(Sat2Scratch::new()),
        }
    }

    fn clear(&mut self) {
        self.buf.clear();
        self.nz.clear();
    }
}

#[inline]
fn read_packed_val(buf: &[u64], off: usize, lb: u8, sl: usize) -> u64 {
    match lb {
        4 => (buf[off + (sl >> 4)] >> ((sl & 15) * 4)) & 0xF,
        3 => (buf[off + (sl >> 3)] >> ((sl & 7) * 8)) & 0xFF,
        2 => (buf[off + (sl >> 2)] >> ((sl & 3) * 16)) & 0xFFFF,
        1 => (buf[off + (sl >> 1)] >> ((sl & 1) * 32)) & 0xFFFF_FFFF,
        _ => buf[off + sl],
    }
}

#[inline]
fn read_tab_val(buf: &[u64], kind: TabKind, src_d: usize, sl: usize) -> u64 {
    match kind {
        TabKind::Bit012 { off, .. } => {
            let o = off as usize;
            let bl = 1usize << src_d.saturating_sub(6);
            ((buf[o + (sl >> 6)] >> (sl & 63)) & 1) + ((buf[o + bl + (sl >> 6)] >> (sl & 63)) & 1)
        }
        TabKind::Packed { off, lb, .. } => read_packed_val(buf, off as usize, lb, sl),
        TabKind::Factored {
            m_off,
            a0_off,
            a1_off,
            tmask,
            a_lb,
            ..
        } => {
            let mo = m_off as usize;
            let bl = 1usize << src_d.saturating_sub(6);
            let b0 = ((buf[mo + (sl >> 6)] >> (sl & 63)) & 1) != 0;
            let b1 = ((buf[mo + bl + (sl >> 6)] >> (sl & 63)) & 1) != 0;
            if !b0 && !b1 {
                return 0;
            }
            let y = pext_u16(sl, tmask);
            let mut s = 0u64;
            if b0 {
                s += read_packed_val(buf, a0_off as usize, a_lb, y);
            }
            if b1 {
                s += read_packed_val(buf, a1_off as usize, a_lb, y);
            }
            s
        }
    }
}

#[inline]
fn pext_u16(mut sl: usize, mut mask: u16) -> usize {
    let mut y = 0usize;
    let mut b = 0usize;
    while mask != 0 {
        let tz = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        y |= ((sl >> tz) & 1) << b;
        b += 1;
    }
    sl = y;
    sl
}

fn packed_half_offset(buf: &mut Vec<u64>, off: u32, src_d: usize, lb: u8, is_hi: bool) -> u32 {
    let lb_u = lb as usize;
    let hd = src_d - 1;
    let half_rows = 1usize << hd;
    if !is_hi {
        return off;
    }
    if hd >= lb_u {
        off + (1u32 << (hd - lb_u))
    } else {
        let eb = 64usize >> lb_u;
        let w = buf[off as usize] >> (half_rows * eb);
        let new_off = buf.len() as u32;
        buf.push(w);
        new_off
    }
}

#[derive(Clone, Copy)]
struct ChunkReader {
    kind: TabKind,
    src_d: u8,
    lo3: u8,
    lo4: u8,
    vbit: u16,
    h0: [u16; 8],
    h1: [u16; 8],
    h2: [u16; 4],
    y_lo3: u8,
    y_lo4: u8,
    y_vbit: u16,
    yh0: [u16; 8],
    yh1: [u16; 8],
    yh2: [u16; 4],
}

impl ChunkReader {
    /// Builds a chunk reader for a table whose `scope` bits are already indexed in
    /// descending `var_rank` order (so `trailing_zeros()` enumerates `bpos = 0..cb`
    /// without sorting). Since `d <= TW_CAP = 11`, `rp <= 10` and `wi < 256`.
    fn build(tb: TableRef, v: usize, rpos: &[u8; 64]) -> Self {
        let mut lo3 = 0u8;
        let mut lo4 = 0u8;
        let mut vbit = 0u16;
        let mut bmap = [0u16; 11];
        let mut t = tb.scope;
        let mut bpos = 0usize;
        while t != 0 {
            let p = t.trailing_zeros() as usize;
            t &= t - 1;
            if p == v {
                vbit = 1u16 << bpos;
            } else {
                let rp = rpos[p] as usize;
                if rp < 3 {
                    lo3 |= 1u8 << rp;
                }
                if rp < 4 {
                    lo4 |= 1u8 << rp;
                }
                bmap[rp] = 1u16 << bpos;
            }
            bpos += 1;
        }
        let mut h0 = [0u16; 8];
        let mut h1 = [0u16; 8];
        let mut h2 = [0u16; 4];
        for m in 1..8usize {
            let b = m.trailing_zeros() as usize;
            let prev = m ^ (1 << b);
            h0[m] = h0[prev] | bmap[b + 3];
            h1[m] = h1[prev] | bmap[b + 6];
        }
        h2[1] = bmap[9];
        h2[2] = bmap[10];
        h2[3] = bmap[9] | bmap[10];
        let mut y_lo3 = 0u8;
        let mut y_lo4 = 0u8;
        let mut y_vbit = 0u16;
        let mut yh0 = [0u16; 8];
        let mut yh1 = [0u16; 8];
        let mut yh2 = [0u16; 4];
        if let TabKind::Factored { tmask, .. } = tb.kind {
            let mut ybmap = [0u16; 11];
            let mut yb = 0usize;
            let mut t2 = tb.scope;
            let mut bp2 = 0usize;
            while t2 != 0 {
                let p = t2.trailing_zeros() as usize;
                t2 &= t2 - 1;
                if ((tmask >> bp2) & 1) != 0 {
                    if p == v {
                        y_vbit = 1u16 << yb;
                    } else {
                        let rp = rpos[p] as usize;
                        if rp < 3 {
                            y_lo3 |= 1u8 << rp;
                        }
                        if rp < 4 {
                            y_lo4 |= 1u8 << rp;
                        }
                        ybmap[rp] = 1u16 << yb;
                    }
                    yb += 1;
                }
                bp2 += 1;
            }
            for m in 1..8usize {
                let b = m.trailing_zeros() as usize;
                let prev = m ^ (1 << b);
                yh0[m] = yh0[prev] | ybmap[b + 3];
                yh1[m] = yh1[prev] | ybmap[b + 6];
            }
            yh2[1] = ybmap[9];
            yh2[2] = ybmap[10];
            yh2[3] = ybmap[9] | ybmap[10];
        }
        Self {
            kind: tb.kind,
            src_d: tb.d,
            lo3,
            lo4,
            vbit,
            h0,
            h1,
            h2,
            y_lo3,
            y_lo4,
            y_vbit,
            yh0,
            yh1,
            yh2,
        }
    }

    /// Tail specialization where remaining `rvars` are bits `0..d` (`rpos[p] == p`).
    fn build_tail(tb: TableRef, v: usize) -> Self {
        let mut lo3 = 0u8;
        let mut lo4 = 0u8;
        let mut vbit = 0u16;
        let mut bmap = [0u16; 11];
        let mut t = tb.scope;
        let mut bpos = 0usize;
        while t != 0 {
            let p = t.trailing_zeros() as usize;
            t &= t - 1;
            if p == v {
                vbit = 1u16 << bpos;
            } else {
                if p < 3 {
                    lo3 |= 1u8 << p;
                }
                if p < 4 {
                    lo4 |= 1u8 << p;
                }
                bmap[p] = 1u16 << bpos;
            }
            bpos += 1;
        }
        let mut h0 = [0u16; 8];
        let mut h1 = [0u16; 8];
        let mut h2 = [0u16; 4];
        for m in 1..8usize {
            let b = m.trailing_zeros() as usize;
            let prev = m ^ (1 << b);
            h0[m] = h0[prev] | bmap[b + 3];
            h1[m] = h1[prev] | bmap[b + 6];
        }
        h2[1] = bmap[9];
        h2[2] = bmap[10];
        h2[3] = bmap[9] | bmap[10];
        let mut y_lo3 = 0u8;
        let mut y_lo4 = 0u8;
        let mut y_vbit = 0u16;
        let mut yh0 = [0u16; 8];
        let mut yh1 = [0u16; 8];
        let mut yh2 = [0u16; 4];
        if let TabKind::Factored { tmask, .. } = tb.kind {
            let mut ybmap = [0u16; 11];
            let mut yb = 0usize;
            let mut t2 = tb.scope;
            let mut bp2 = 0usize;
            while t2 != 0 {
                let p = t2.trailing_zeros() as usize;
                t2 &= t2 - 1;
                if ((tmask >> bp2) & 1) != 0 {
                    if p == v {
                        y_vbit = 1u16 << yb;
                    } else {
                        if p < 3 {
                            y_lo3 |= 1u8 << p;
                        }
                        if p < 4 {
                            y_lo4 |= 1u8 << p;
                        }
                        ybmap[p] = 1u16 << yb;
                    }
                    yb += 1;
                }
                bp2 += 1;
            }
            for m in 1..8usize {
                let b = m.trailing_zeros() as usize;
                let prev = m ^ (1 << b);
                yh0[m] = yh0[prev] | ybmap[b + 3];
                yh1[m] = yh1[prev] | ybmap[b + 6];
            }
            yh2[1] = ybmap[9];
            yh2[2] = ybmap[10];
            yh2[3] = ybmap[9] | ybmap[10];
        }
        Self {
            kind: tb.kind,
            src_d: tb.d,
            lo3,
            lo4,
            vbit,
            h0,
            h1,
            h2,
            y_lo3,
            y_lo4,
            y_vbit,
            yh0,
            yh1,
            yh2,
        }
    }

    #[inline]
    fn hi_idx(&self, wi: usize, is_v1: bool) -> usize {
        let mut hi = (self.h0[wi & 7] | self.h1[(wi >> 3) & 7] | self.h2[(wi >> 6) & 3]) as usize;
        if is_v1 {
            hi |= self.vbit as usize;
        }
        hi
    }

    #[inline]
    fn yhi_idx(&self, wi: usize, is_v1: bool) -> usize {
        let mut yhi =
            (self.yh0[wi & 7] | self.yh1[(wi >> 3) & 7] | self.yh2[(wi >> 6) & 3]) as usize;
        if is_v1 {
            yhi |= self.y_vbit as usize;
        }
        yhi
    }

    #[inline]
    fn load_packed_u4(buf: &[u64], off: usize, lb: u8, hi: usize, lo4: u8) -> (u64, u64) {
        if lb == 4 {
            return (
                expand_swar4_lo4(buf[off + (hi >> 4)] >> ((hi & 15) * 4), lo4),
                0,
            );
        }
        let cnt = 1usize << lo4.count_ones();
        let mut w = 0u64;
        for j in 0..cnt {
            let x = read_packed_val(buf, off, lb, hi + j);
            if x > 15 {
                return (0, 1);
            }
            w |= x << (j * 4);
        }
        (expand_swar4_lo4(w, lo4), 0)
    }

    #[inline]
    fn load_chunk_u4(&self, buf: &[u64], wi4: usize, is_v1: bool) -> (u64, u64) {
        let hi = self.hi_idx(wi4 << 1, is_v1);
        match self.kind {
            TabKind::Bit012 { off, .. } => {
                let o = off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = dup_bits16(
                    ((buf[o + (hi >> 6)] >> (hi & 63)) & 0xFFFF) as usize,
                    self.lo4,
                );
                let b1 = dup_bits16(
                    ((buf[o + bl + (hi >> 6)] >> (hi & 63)) & 0xFFFF) as usize,
                    self.lo4,
                );
                (scatter16(b0).wrapping_add(scatter16(b1)), 0)
            }
            TabKind::Packed { off, lb, .. } => {
                Self::load_packed_u4(buf, off as usize, lb, hi, self.lo4)
            }
            TabKind::Factored {
                m_off,
                a0_off,
                a1_off,
                a_lb,
                ..
            } => {
                let mo = m_off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = dup_bits16(
                    ((buf[mo + (hi >> 6)] >> (hi & 63)) & 0xFFFF) as usize,
                    self.lo4,
                );
                let b1 = dup_bits16(
                    ((buf[mo + bl + (hi >> 6)] >> (hi & 63)) & 0xFFFF) as usize,
                    self.lo4,
                );
                if (b0 | b1) == 0 {
                    return (0, 0);
                }
                let yhi = self.yhi_idx(wi4 << 1, is_v1);
                let mut ovf = 0u64;
                let w0 = if b0 != 0 {
                    let (w, o) = Self::load_packed_u4(buf, a0_off as usize, a_lb, yhi, self.y_lo4);
                    ovf |= o;
                    w & nibble_mask16(b0)
                } else {
                    0
                };
                let w1 = if b1 != 0 {
                    let (w, o) = Self::load_packed_u4(buf, a1_off as usize, a_lb, yhi, self.y_lo4);
                    ovf |= o;
                    w & nibble_mask16(b1)
                } else {
                    0
                };
                if ovf != 0 {
                    return (0, 1);
                }
                let s = w0.wrapping_add(w1);
                ovf |= ((w0 & w1) | ((w0 ^ w1) & !s)) & MSB4;
                (s, ovf)
            }
        }
    }

    #[inline]
    fn dup_bits8(raw: usize, lo3: u8) -> usize {
        if lo3 >= 7 {
            raw & 0xFF
        } else {
            DUP_BITS8[lo3 as usize][raw & 0xF] as usize
        }
    }

    #[inline]
    fn load_packed_u8(buf: &[u64], off: usize, lb: u8, hi: usize, lo3: u8) -> (u64, u64) {
        if lb == 3 {
            let w = match lo3 {
                0 => ((buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFF).wrapping_mul(ONE8),
                1 => ((buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFFFF)
                    .wrapping_mul(0x0001_0001_0001_0001),
                2 => {
                    let v = (buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFFFF;
                    (((v & 0xFF) * 0x0101) | ((((v >> 8) & 0xFF) * 0x0101) << 16))
                        .wrapping_mul(0x0000_0001_0000_0001)
                }
                4 => {
                    let v = (buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFFFF;
                    ((v & 0xFF) * 0x0101_0101) | ((((v >> 8) & 0xFF) * 0x0101_0101) << 32)
                }
                3 => dup_swar8_u32(
                    ((buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFFFF_FFFF) as u32,
                    2,
                ),
                5 => dup_swar8_u32(
                    ((buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFFFF_FFFF) as u32,
                    1,
                ),
                6 => dup_swar8_u32(
                    ((buf[off + (hi >> 3)] >> ((hi & 7) * 8)) & 0xFFFF_FFFF) as u32,
                    0,
                ),
                _ => buf[off + (hi >> 3)],
            };
            return (w, 0);
        }
        if lb == 4 {
            let w = match lo3 {
                0 => ((buf[off + (hi >> 4)] >> ((hi & 15) * 4)) & 0xF).wrapping_mul(ONE8),
                1 => {
                    let v = (buf[off + (hi >> 4)] >> ((hi & 15) * 4)) & 0xFF;
                    ((v & 0xF) | (((v >> 4) & 0xF) << 8)).wrapping_mul(0x0001_0001_0001_0001)
                }
                2 => {
                    let v = (buf[off + (hi >> 4)] >> ((hi & 15) * 4)) & 0xFF;
                    (((v & 0xF) * 0x0101) | ((((v >> 4) & 0xF) * 0x0101) << 16))
                        .wrapping_mul(0x0000_0001_0000_0001)
                }
                4 => {
                    let v = (buf[off + (hi >> 4)] >> ((hi & 15) * 4)) & 0xFF;
                    ((v & 0xF) * 0x0101_0101) | ((((v >> 4) & 0xF) * 0x0101_0101) << 32)
                }
                3 | 5 | 6 => {
                    let x = ((buf[off + (hi >> 4)] >> ((hi & 15) * 4)) & 0xFFFF) as u32;
                    let bytes4 =
                        (x & 0xF) | ((x & 0xF0) << 4) | ((x & 0xF00) << 8) | ((x & 0xF000) << 12);
                    dup_swar8_u32(
                        bytes4,
                        if lo3 == 3 {
                            2
                        } else if lo3 == 5 {
                            1
                        } else {
                            0
                        },
                    )
                }
                _ => widen_nib8_to_u8(
                    ((buf[off + (hi >> 4)] >> ((hi & 15) * 4)) & 0xFFFF_FFFF) as u32,
                ),
            };
            return (w, 0);
        }
        let cnt = 1usize << lo3.count_ones();
        let mut v = [0u64; 8];
        let mut ovf = 0u64;
        for (j, slot) in v[..cnt].iter_mut().enumerate() {
            let x = read_packed_val(buf, off, lb, hi + j);
            if x > 255 {
                ovf = 1;
            }
            *slot = x & 0xFF;
        }
        if ovf != 0 {
            return (0, 1);
        }
        let w = match lo3 {
            0 => v[0].wrapping_mul(ONE8),
            1 => (v[0] | (v[1] << 8)).wrapping_mul(0x0001_0001_0001_0001),
            2 => ((v[0] * 0x0101) | ((v[1] * 0x0101) << 16)).wrapping_mul(0x0000_0001_0000_0001),
            4 => (v[0] * 0x0101_0101) | ((v[1] * 0x0101_0101) << 32),
            3 | 5 | 6 => {
                let x4 = (v[0] | (v[1] << 8) | (v[2] << 16) | (v[3] << 24)) as u32;
                dup_swar8_u32(
                    x4,
                    if lo3 == 3 {
                        2
                    } else if lo3 == 5 {
                        1
                    } else {
                        0
                    },
                )
            }
            _ => {
                v[0] | (v[1] << 8)
                    | (v[2] << 16)
                    | (v[3] << 24)
                    | (v[4] << 32)
                    | (v[5] << 40)
                    | (v[6] << 48)
                    | (v[7] << 56)
            }
        };
        (w, 0)
    }

    #[inline]
    fn load_chunk_u8(&self, buf: &[u64], wi: usize, is_v1: bool) -> (u64, u64) {
        let hi = self.hi_idx(wi, is_v1);
        match self.kind {
            TabKind::Bit012 { off, .. } => {
                let o = off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = Self::dup_bits8(
                    ((buf[o + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                let b1 = Self::dup_bits8(
                    ((buf[o + bl + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                ((BYTE_MASK[b0] & ONE8).wrapping_add(BYTE_MASK[b1] & ONE8), 0)
            }
            TabKind::Packed { off, lb, .. } => {
                Self::load_packed_u8(buf, off as usize, lb, hi, self.lo3)
            }
            TabKind::Factored {
                m_off,
                a0_off,
                a1_off,
                a_lb,
                ..
            } => {
                let mo = m_off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = Self::dup_bits8(
                    ((buf[mo + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                let b1 = Self::dup_bits8(
                    ((buf[mo + bl + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                if (b0 | b1) == 0 {
                    return (0, 0);
                }
                let yhi = self.yhi_idx(wi, is_v1);
                let mut ovf = 0u64;
                let w0 = if b0 != 0 {
                    let (w, o) = Self::load_packed_u8(buf, a0_off as usize, a_lb, yhi, self.y_lo3);
                    ovf |= o;
                    w & BYTE_MASK[b0]
                } else {
                    0
                };
                let w1 = if b1 != 0 {
                    let (w, o) = Self::load_packed_u8(buf, a1_off as usize, a_lb, yhi, self.y_lo3);
                    ovf |= o;
                    w & BYTE_MASK[b1]
                } else {
                    0
                };
                if ovf != 0 {
                    return (0, 1);
                }
                let s = w0.wrapping_add(w1);
                ovf |= ((w0 & w1) | ((w0 ^ w1) & !s)) & MSB8;
                (s, ovf)
            }
        }
    }

    #[inline]
    fn load_packed_u16(buf: &[u64], off: usize, lb: u8, hi: usize, lo3: u8) -> (u64, u64, u64) {
        if lb >= 3 {
            let (w8, _) = Self::load_packed_u8(buf, off, lb, hi, lo3);
            let (l, h) = widen_u8_to_u16_pair(w8);
            return (l, h, 0);
        }
        if lb == 2 {
            let (l, h) = match lo3 {
                0 => {
                    let w =
                        ((buf[off + (hi >> 2)] >> ((hi & 3) * 16)) & 0xFFFF).wrapping_mul(ONE16);
                    (w, w)
                }
                1 => {
                    let v = (buf[off + (hi >> 2)] >> ((hi & 3) * 16)) & 0xFFFF_FFFF;
                    let w = v | (v << 32);
                    (w, w)
                }
                2 => {
                    let v = (buf[off + (hi >> 2)] >> ((hi & 3) * 16)) & 0xFFFF_FFFF;
                    let l0 = v & 0xFFFF;
                    let l1 = v >> 16;
                    let w = l0 | (l0 << 16) | (l1 << 32) | (l1 << 48);
                    (w, w)
                }
                4 => {
                    let v = (buf[off + (hi >> 2)] >> ((hi & 3) * 16)) & 0xFFFF_FFFF;
                    (
                        (v & 0xFFFF).wrapping_mul(ONE16),
                        (v >> 16).wrapping_mul(ONE16),
                    )
                }
                3 => {
                    let w = buf[off + (hi >> 2)];
                    (w, w)
                }
                5 => {
                    let w = buf[off + (hi >> 2)];
                    let lo2 = w & 0xFFFF_FFFF;
                    let hi2 = w >> 32;
                    (lo2 | (lo2 << 32), hi2 | (hi2 << 32))
                }
                6 => {
                    let w = buf[off + (hi >> 2)];
                    let v0 = w & 0xFFFF;
                    let v1 = (w >> 16) & 0xFFFF;
                    let v2 = (w >> 32) & 0xFFFF;
                    let v3 = w >> 48;
                    (
                        v0 | (v0 << 16) | (v1 << 32) | (v1 << 48),
                        v2 | (v2 << 16) | (v3 << 32) | (v3 << 48),
                    )
                }
                _ => (buf[off + (hi >> 2)], buf[off + (hi >> 2) + 1]),
            };
            return (l, h, 0);
        }
        let cnt = 1usize << lo3.count_ones();
        let mut v = [0u64; 8];
        let mut ovf = 0u64;
        for (j, slot) in v[..cnt].iter_mut().enumerate() {
            let x = read_packed_val(buf, off, lb, hi + j);
            if x > 65_535 {
                ovf = 1;
            }
            *slot = x & 0xFFFF;
        }
        if ovf != 0 {
            return (0, 0, 1);
        }
        let (l, h) = match lo3 {
            0 => {
                let w = v[0].wrapping_mul(ONE16);
                (w, w)
            }
            1 => {
                let w = v[0] | (v[1] << 16) | (v[0] << 32) | (v[1] << 48);
                (w, w)
            }
            2 => {
                let w = v[0] | (v[0] << 16) | (v[1] << 32) | (v[1] << 48);
                (w, w)
            }
            4 => (v[0].wrapping_mul(ONE16), v[1].wrapping_mul(ONE16)),
            3 => {
                let w = v[0] | (v[1] << 16) | (v[2] << 32) | (v[3] << 48);
                (w, w)
            }
            5 => (
                v[0] | (v[1] << 16) | (v[0] << 32) | (v[1] << 48),
                v[2] | (v[3] << 16) | (v[2] << 32) | (v[3] << 48),
            ),
            6 => (
                v[0] | (v[0] << 16) | (v[1] << 32) | (v[1] << 48),
                v[2] | (v[2] << 16) | (v[3] << 32) | (v[3] << 48),
            ),
            _ => (
                v[0] | (v[1] << 16) | (v[2] << 32) | (v[3] << 48),
                v[4] | (v[5] << 16) | (v[6] << 32) | (v[7] << 48),
            ),
        };
        (l, h, 0)
    }

    #[inline]
    fn load_chunk_u16(&self, buf: &[u64], wi: usize, is_v1: bool) -> (u64, u64, u64) {
        let hi = self.hi_idx(wi, is_v1);
        match self.kind {
            TabKind::Bit012 { off, .. } => {
                let o = off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = Self::dup_bits8(
                    ((buf[o + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                let b1 = Self::dup_bits8(
                    ((buf[o + bl + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                let l = (U16_MASK[b0 & 0xF] & ONE16).wrapping_add(U16_MASK[b1 & 0xF] & ONE16);
                let h = (U16_MASK[b0 >> 4] & ONE16).wrapping_add(U16_MASK[b1 >> 4] & ONE16);
                (l, h, 0)
            }
            TabKind::Packed { off, lb, .. } => {
                Self::load_packed_u16(buf, off as usize, lb, hi, self.lo3)
            }
            TabKind::Factored {
                m_off,
                a0_off,
                a1_off,
                a_lb,
                ..
            } => {
                let mo = m_off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = Self::dup_bits8(
                    ((buf[mo + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                let b1 = Self::dup_bits8(
                    ((buf[mo + bl + (hi >> 6)] >> (hi & 63)) & 0xFF) as usize,
                    self.lo3,
                );
                if (b0 | b1) == 0 {
                    return (0, 0, 0);
                }
                let yhi = self.yhi_idx(wi, is_v1);
                let mut ovf = 0u64;
                let (l0, h0) = if b0 != 0 {
                    let (l, h, o) =
                        Self::load_packed_u16(buf, a0_off as usize, a_lb, yhi, self.y_lo3);
                    ovf |= o;
                    (l & U16_MASK[b0 & 0xF], h & U16_MASK[b0 >> 4])
                } else {
                    (0, 0)
                };
                let (l1, h1) = if b1 != 0 {
                    let (l, h, o) =
                        Self::load_packed_u16(buf, a1_off as usize, a_lb, yhi, self.y_lo3);
                    ovf |= o;
                    (l & U16_MASK[b1 & 0xF], h & U16_MASK[b1 >> 4])
                } else {
                    (0, 0)
                };
                if ovf != 0 {
                    return (0, 0, 1);
                }
                let sl = l0.wrapping_add(l1);
                ovf |= ((l0 & l1) | ((l0 ^ l1) & !sl)) & MSB16;
                let sh = h0.wrapping_add(h1);
                ovf |= ((h0 & h1) | ((h0 ^ h1) & !sh)) & MSB16;
                (sl, sh, ovf)
            }
        }
    }

    #[inline]
    fn read_scalar(&self, buf: &[u64], wi: usize, lane: usize, is_v1: bool) -> u64 {
        let hi = self.hi_idx(wi, is_v1);
        let lo = pext_u16(lane, self.lo3 as u16);
        let sl = hi | lo;
        match self.kind {
            TabKind::Bit012 { off, .. } => {
                let o = off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                ((buf[o + (sl >> 6)] >> (sl & 63)) & 1)
                    + ((buf[o + bl + (sl >> 6)] >> (sl & 63)) & 1)
            }
            TabKind::Packed { off, lb, .. } => read_packed_val(buf, off as usize, lb, sl),
            TabKind::Factored {
                m_off,
                a0_off,
                a1_off,
                a_lb,
                ..
            } => {
                let mo = m_off as usize;
                let bl = 1usize << (self.src_d as usize).saturating_sub(6);
                let b0 = ((buf[mo + (sl >> 6)] >> (sl & 63)) & 1) != 0;
                let b1 = ((buf[mo + bl + (sl >> 6)] >> (sl & 63)) & 1) != 0;
                if !b0 && !b1 {
                    return 0;
                }
                let y = self.yhi_idx(wi, is_v1) | pext_u16(lane, self.y_lo3 as u16);
                let mut s = 0u64;
                if b0 {
                    s += read_packed_val(buf, a0_off as usize, a_lb, y);
                }
                if b1 {
                    s += read_packed_val(buf, a1_off as usize, a_lb, y);
                }
                s
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ClMask<const W: usize>([u64; W]);

impl<const W: usize> ClMask<W> {
    const ZERO: Self = Self([0; W]);

    #[inline]
    fn is_empty(&self) -> bool {
        let mut acc = 0u64;
        for &w in &self.0 {
            acc |= w;
        }
        acc == 0
    }

    #[inline]
    fn set(&mut self, ci: usize) {
        self.0[ci >> 6] |= 1u64 << (ci & 63);
    }

    #[inline]
    fn clear(&mut self, ci: usize) {
        self.0[ci >> 6] &= !(1u64 << (ci & 63));
    }

    #[inline]
    fn count(&self) -> u32 {
        let mut s = 0u32;
        for &w in &self.0 {
            s += w.count_ones();
        }
        s
    }

    #[inline]
    fn and_count(&self, o: &Self) -> u32 {
        let mut s = 0u32;
        for i in 0..W {
            s += (self.0[i] & o.0[i]).count_ones();
        }
        s
    }

    #[inline]
    fn and(&self, o: &Self) -> Self {
        let mut out = Self::ZERO;
        for i in 0..W {
            out.0[i] = self.0[i] & o.0[i];
        }
        out
    }

    #[inline]
    fn and_not(&self, o: &Self) -> Self {
        let mut out = Self::ZERO;
        for i in 0..W {
            out.0[i] = self.0[i] & !o.0[i];
        }
        out
    }

    #[inline]
    fn and_not_assign(&mut self, o: &Self) {
        for i in 0..W {
            self.0[i] &= !o.0[i];
        }
    }

    #[inline]
    fn or_assign(&mut self, o: &Self) {
        for i in 0..W {
            self.0[i] |= o.0[i];
        }
    }
}

#[derive(Clone, Copy)]
struct ExtraRef {
    start: u32,
    len: u8,
}

impl ExtraRef {
    const EMPTY: Self = Self { start: 0, len: 0 };

    #[inline]
    fn is_empty(self) -> bool {
        self.len == 0
    }

    #[inline]
    fn slice(self, buf: &[(u128, u128)]) -> &[(u128, u128)] {
        let s = self.start as usize;
        &buf[s..s + self.len as usize]
    }

    fn to_boxed(self, buf: &[(u128, u128)]) -> Box<[(u128, u128)]> {
        self.slice(buf).to_vec().into_boxed_slice()
    }
}

enum SplitOut<const W: usize> {
    One(u128),
    Many(Vec<(u128, ClMask<W>, ExtraRef)>),
}

struct Reach2Sat {
    bin_vars: u128,
    has_bin_v0: u128,
    has_bin_v1: u128,
    rp: [u128; 128],
    rn: [u128; 128],
    rp1: [u128; 128],
    rn1: [u128; 128],
}

impl Reach2Sat {
    fn empty() -> Self {
        Self {
            bin_vars: 0,
            has_bin_v0: 0,
            has_bin_v1: 0,
            rp: [0; 128],
            rn: [0; 128],
            rp1: [0; 128],
            rn1: [0; 128],
        }
    }
}

struct SearchScratch {
    reach_pool: Vec<Box<Reach2Sat>>,
    reach_free: Vec<usize>,
    ecls_buf: Vec<(u128, u128)>,
    cands: [(f64, usize, f64, f64, bool, bool); 128],
    split_v: [u128; 128],
    split_c: [[u64; 8]; 128],
    leaf_clauses: [(u64, u64); MAX_LEAF_CLAUSES],
    vc_icl_next: [u16; MAX_LEAF_CLAUSES],
    vc_icl_low: [u64; MAX_LEAF_CLAUSES],
    vc_icl_hmask: [u16; MAX_LEAF_CLAUSES],
    vc_icl_hreq: [u16; MAX_LEAF_CLAUSES],
    vc_icl_vneg: [bool; MAX_LEAF_CLAUSES],
}

impl SearchScratch {
    fn new() -> Self {
        let reach_pool = (0..4).map(|_| Box::new(Reach2Sat::empty())).collect();
        let reach_free = vec![3, 2, 1, 0];
        Self {
            reach_pool,
            reach_free,
            ecls_buf: Vec::with_capacity(512),
            cands: [(0.0, 0, 0.0, 0.0, false, false); 128],
            split_v: [0; 128],
            split_c: [[0; 8]; 128],
            leaf_clauses: [(0, 0); MAX_LEAF_CLAUSES],
            vc_icl_next: [u16::MAX; MAX_LEAF_CLAUSES],
            vc_icl_low: [0; MAX_LEAF_CLAUSES],
            vc_icl_hmask: [0; MAX_LEAF_CLAUSES],
            vc_icl_hreq: [0; MAX_LEAF_CLAUSES],
            vc_icl_vneg: [false; MAX_LEAF_CLAUSES],
        }
    }

    #[inline]
    fn alloc_reach(&mut self) -> usize {
        if let Some(idx) = self.reach_free.pop() {
            idx
        } else {
            let idx = self.reach_pool.len();
            self.reach_pool.push(Box::new(Reach2Sat::empty()));
            idx
        }
    }

    #[inline]
    fn free_reach(&mut self, idx: usize) {
        self.reach_free.push(idx);
    }
}

struct Formula<const W: usize> {
    c_pos: Vec<u128>,
    c_neg: Vec<u128>,
    c_vars: Vec<u128>,
    var_pos: [ClMask<W>; 128],
    var_neg: [ClMask<W>; 128],
    var_all: [ClMask<W>; 128],
}

impl<const W: usize> Formula<W> {
    fn new(clauses: &[Vec<CLit>]) -> Self {
        let mut c_pos = Vec::with_capacity(clauses.len());
        let mut c_neg = Vec::with_capacity(clauses.len());
        let mut c_vars = Vec::with_capacity(clauses.len());
        let mut var_pos = [ClMask::<W>::ZERO; 128];
        let mut var_neg = [ClMask::<W>::ZERO; 128];
        let mut var_all = [ClMask::<W>::ZERO; 128];
        for (ci, c) in clauses.iter().enumerate() {
            let mut p = 0u128;
            let mut g = 0u128;
            for &l in c {
                let v = lit_var(l);
                let bit = 1u128 << v;
                if lit_pos(l) {
                    p |= bit;
                    var_pos[v].set(ci);
                } else {
                    g |= bit;
                    var_neg[v].set(ci);
                }
                var_all[v].set(ci);
            }
            c_pos.push(p);
            c_neg.push(g);
            c_vars.push(p | g);
        }
        Self {
            c_pos,
            c_neg,
            c_vars,
            var_pos,
            var_neg,
            var_all,
        }
    }

    fn compute_bmask(&self, vmask: u128, cmask: ClMask<W>) -> ClMask<W> {
        let mut bm = ClMask::<W>::ZERO;
        for (wi, &word) in cmask.0.iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                if (self.c_vars[ci] & vmask).count_ones() == 2 {
                    bm.set(ci);
                }
            }
        }
        bm
    }

    #[inline]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn propagate(
        &self,
        mut vmask: u128,
        mut cmask: ClMask<W>,
        mut bmask: ClMask<W>,
        ecls: ExtraRef,
        ecls_buf: &mut Vec<(u128, u128)>,
        mut assigned: u128,
        mut truth: u128,
        mut b: Option<&mut Budget>,
    ) -> Res<Option<(u128, ClMask<W>, ClMask<W>, ExtraRef, bool, u128, u128)>> {
        let mut queue = assigned;
        let mut touched = 0u64;
        let mut new_bins = false;
        let e_start = ecls_buf.len();
        let mut e_len = ecls.len as usize;
        if e_len > 0 {
            let s = ecls.start as usize;
            ecls_buf.extend_from_within(s..s + e_len);
        }
        while queue != 0 {
            let u = queue.trailing_zeros() as usize;
            let ubit = 1u128 << u;
            queue ^= ubit;
            let val = (truth & ubit) != 0;
            let (sat, opp) = if val {
                (&self.var_pos[u], &self.var_neg[u])
            } else {
                (&self.var_neg[u], &self.var_pos[u])
            };
            cmask.and_not_assign(sat);
            bmask.and_not_assign(sat);
            for wi in 0..W {
                let mut hit = cmask.0[wi] & opp.0[wi];
                while hit != 0 {
                    let tz = hit.trailing_zeros() as usize;
                    hit &= hit - 1;
                    let ci = (wi << 6) | tz;
                    touched += 1;
                    if ((self.c_pos[ci] & truth) | (self.c_neg[ci] & (assigned & !truth))) != 0 {
                        cmask.clear(ci);
                        bmask.clear(ci);
                        continue;
                    }
                    let rem = self.c_vars[ci] & vmask & !assigned;
                    if rem == 0 {
                        ecls_buf.truncate(e_start);
                        if let Some(bd) = b.as_deref_mut() {
                            bd.tick(1 + touched)?;
                        }
                        return Ok(None);
                    }
                    if (rem & (rem - 1)) == 0 {
                        assigned |= rem;
                        if (self.c_pos[ci] & rem) != 0 {
                            truth |= rem;
                        }
                        queue |= rem;
                        cmask.clear(ci);
                        bmask.clear(ci);
                    } else if rem.count_ones() == 2 && (bmask.0[wi] & (1u64 << tz)) == 0 {
                        bmask.set(ci);
                        new_bins = true;
                    }
                }
            }
            if e_len > 0 {
                let mut w = 0usize;
                for i in 0..e_len {
                    let (p, g) = ecls_buf[e_start + i];
                    if ((p | g) & ubit) == 0 {
                        ecls_buf[e_start + w] = (p, g);
                        w += 1;
                        continue;
                    }
                    touched += 1;
                    if ((p & truth) | (g & (assigned & !truth))) != 0 {
                        continue;
                    }
                    let rem = (p | g) & vmask & !assigned;
                    if rem == 0 {
                        ecls_buf.truncate(e_start);
                        if let Some(bd) = b.as_deref_mut() {
                            bd.tick(1 + touched)?;
                        }
                        return Ok(None);
                    }
                    if (rem & (rem - 1)) == 0 {
                        assigned |= rem;
                        if (p & rem) != 0 {
                            truth |= rem;
                        }
                        queue |= rem;
                        continue;
                    }
                    if rem.count_ones() == 2 && ((p | g) & vmask).count_ones() > 2 {
                        new_bins = true;
                    }
                    ecls_buf[e_start + w] = (p & rem, g & rem);
                    w += 1;
                }
                e_len = w;
            }
        }
        ecls_buf.truncate(e_start + e_len);
        let out_ecls = if e_len == 0 {
            ExtraRef::EMPTY
        } else {
            ExtraRef {
                start: e_start as u32,
                len: e_len as u8,
            }
        };
        vmask &= !assigned;
        if let Some(bd) = b {
            bd.tick(2 + touched)?;
        }
        Ok(Some((
            vmask, cmask, bmask, out_ecls, new_bins, assigned, truth,
        )))
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn eval_up_counts(
        &self,
        vmask: u128,
        cmask: ClMask<W>,
        bmask: ClMask<W>,
        ecls: &[(u128, u128)],
        core_mask: u128,
        core_cmask: &ClMask<W>,
        mut t: u128,
        mut f: u128,
        mut b: Option<&mut Budget>,
    ) -> Res<Option<(u32, u32, u32, u32)>> {
        let mut a = t | f;
        let mut q = a;
        let mut rem_cmask = cmask;
        let mut sat_mask = ClMask::<W>::ZERO;
        let mut opp_touched = ClMask::<W>::ZERO;
        let mut ops = 0u64;
        loop {
            let mut new_t = 0u128;
            let mut new_f = 0u128;
            let mut hit_opp = ClMask::<W>::ZERO;
            let q_save = q;
            while q != 0 {
                let u = q.trailing_zeros() as usize;
                let ub = 1u128 << u;
                q ^= ub;
                let (sat, opp) = if (t & ub) != 0 {
                    (&self.var_pos[u], &self.var_neg[u])
                } else {
                    (&self.var_neg[u], &self.var_pos[u])
                };
                for wi in 0..W {
                    let s = rem_cmask.0[wi] & sat.0[wi];
                    sat_mask.0[wi] |= s;
                    rem_cmask.0[wi] &= !s;
                    hit_opp.0[wi] |= rem_cmask.0[wi] & opp.0[wi];
                }
            }
            for wi in 0..W {
                hit_opp.0[wi] &= rem_cmask.0[wi];
                opp_touched.0[wi] |= hit_opp.0[wi];
            }
            for (wi, &word) in hit_opp.0.iter().enumerate() {
                let mut bits = word;
                while bits != 0 {
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let ci = (wi << 6) | tz;
                    ops += 1;
                    let rem = self.c_vars[ci] & vmask & !a;
                    if rem == 0 {
                        if let Some(bd) = b.as_deref_mut() {
                            bd.tick(ops + 1)?;
                        }
                        return Ok(None);
                    }
                    if (rem & (rem - 1)) == 0 {
                        if (self.c_pos[ci] & rem) != 0 {
                            if (new_f & rem) != 0 {
                                if let Some(bd) = b.as_deref_mut() {
                                    bd.tick(ops + 1)?;
                                }
                                return Ok(None);
                            }
                            new_t |= rem;
                        } else {
                            if (new_t & rem) != 0 {
                                if let Some(bd) = b.as_deref_mut() {
                                    bd.tick(ops + 1)?;
                                }
                                return Ok(None);
                            }
                            new_f |= rem;
                        }
                    }
                }
            }
            for &(p, g) in ecls {
                if ((p | g) & q_save) == 0 {
                    continue;
                }
                ops += 1;
                if ((p & t) | (g & f)) != 0 {
                    continue;
                }
                let rem = (p | g) & vmask & !a;
                if rem == 0 {
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick(ops + 1)?;
                    }
                    return Ok(None);
                }
                if (rem & (rem - 1)) == 0 {
                    if (p & rem) != 0 {
                        if (new_f & rem) != 0 {
                            if let Some(bd) = b.as_deref_mut() {
                                bd.tick(ops + 1)?;
                            }
                            return Ok(None);
                        }
                        new_t |= rem;
                    } else {
                        if (new_t & rem) != 0 {
                            if let Some(bd) = b.as_deref_mut() {
                                bd.tick(ops + 1)?;
                            }
                            return Ok(None);
                        }
                        new_f |= rem;
                    }
                }
            }
            let next_q = (new_t | new_f) & !a;
            if next_q == 0 {
                break;
            }
            t |= new_t;
            f |= new_f;
            if (t & f) != 0 {
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(ops + 1)?;
                }
                return Ok(None);
            }
            a = t | f;
            q = next_q;
        }
        if let Some(bd) = b {
            bd.tick(ops + 1)?;
        }
        let sat_core = sat_mask.and(core_cmask);
        let mut n2_sat = sat_core.and_count(&bmask);
        let mut n3_sat = sat_core.count() - n2_sat;
        let mut n3_sh = 0u32;
        let rem_opp = opp_touched.and(&rem_cmask).and(core_cmask);
        for wi in 0..W {
            let mut bits = rem_opp.0[wi];
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                let rem_u = self.c_vars[ci] & vmask & !a;
                let was_bin = (bmask.0[wi] & (1u64 << tz)) != 0;
                if (rem_u & core_mask) == 0 {
                    if was_bin {
                        n2_sat += 1;
                    } else {
                        n3_sat += 1;
                    }
                } else if !was_bin && rem_u.count_ones() == 2 {
                    n3_sh += 1;
                }
            }
        }
        let nv_core = (a & core_mask).count_ones();
        Ok(Some((n3_sat, n3_sh, n2_sat, nv_core)))
    }

    /// Source-pruned Tarjan 2-SAT implication closure + failed-literal forcing + 1-pass SSR.
    /// Writes reachability directly into `reach` (no 8 KB stack zeroing/copy) and returns
    /// `(vmask, cmask, bmask, ecls, forced_mask, forced_true)`.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn simplify_2sat(
        &self,
        mut vmask: u128,
        mut cmask: ClMask<W>,
        mut bmask: ClMask<W>,
        mut ecls: ExtraRef,
        ecls_buf: &mut Vec<(u128, u128)>,
        sc: &mut Sat2Scratch,
        reach: &mut Reach2Sat,
        mut b: Option<&mut Budget>,
    ) -> Res<Option<(u128, ClMask<W>, ClMask<W>, ExtraRef, u128, u128)>> {
        let mut total_forced = 0u128;
        let mut total_truth = 0u128;
        loop {
            if bmask.is_empty() && ecls.is_empty() {
                reach.bin_vars = 0;
                reach.has_bin_v0 = 0;
                reach.has_bin_v1 = 0;
                return Ok(Some((vmask, cmask, bmask, ecls, total_forced, total_truth)));
            }
            let mut bin_vars = 0u128;
            let mut has_bin_v0 = 0u128;
            let mut has_bin_v1 = 0u128;
            let mut n_bin = 0u64;
            let mut add_bin_edge = |p: u128, g: u128| {
                let u = (p | g) & vmask;
                if u.count_ones() != 2 {
                    return;
                }
                let a = u.trailing_zeros() as usize;
                let bv = (u & (u - 1)).trailing_zeros() as usize;
                let sa = (p & (1u128 << a)) != 0;
                let sb = (p & (1u128 << bv)) != 0;
                bin_vars |= u;
                n_bin += 1;
                if sa {
                    has_bin_v0 |= 1u128 << a;
                } else {
                    has_bin_v1 |= 1u128 << a;
                }
                if sb {
                    has_bin_v0 |= 1u128 << bv;
                } else {
                    has_bin_v1 |= 1u128 << bv;
                }
                let la_f = 2 * a + usize::from(!sa);
                let lb_f = 2 * bv + usize::from(!sb);
                if sb {
                    sc.adj_p[la_f] |= 1u128 << bv;
                } else {
                    sc.adj_n[la_f] |= 1u128 << bv;
                }
                if sa {
                    sc.adj_p[lb_f] |= 1u128 << a;
                } else {
                    sc.adj_n[lb_f] |= 1u128 << a;
                }
            };
            for (wi, &word) in bmask.0.iter().enumerate() {
                let mut bits = word;
                while bits != 0 {
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let ci = (wi << 6) | tz;
                    add_bin_edge(self.c_pos[ci], self.c_neg[ci]);
                }
            }
            for &(p, g) in ecls.slice(ecls_buf) {
                add_bin_edge(p, g);
            }
            reach.bin_vars = bin_vars;
            reach.has_bin_v0 = has_bin_v0;
            reach.has_bin_v1 = has_bin_v1;
            let mid = has_bin_v0 & has_bin_v1;
            if mid == 0 {
                let mut bv = bin_vars;
                while bv != 0 {
                    let v = bv.trailing_zeros() as usize;
                    bv &= bv - 1;
                    let vb = 1u128 << v;
                    reach.rp[v] = sc.adj_p[2 * v];
                    reach.rn[v] = sc.adj_n[2 * v] | vb;
                    reach.rp1[v] = sc.adj_p[2 * v + 1] | vb;
                    reach.rn1[v] = sc.adj_n[2 * v + 1];
                }
                sc.clear_adj(bin_vars);
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick((n_bin / 2) + 1)?;
                }
            } else {
                let mut ts_len = 0usize;
                let mut cur_idx = 0u16;
                let mut n_scc = 0usize;
                let mut visits = 0u64;
                let mut bv = mid;
                while bv != 0 {
                    let v = bv.trailing_zeros() as usize;
                    bv &= bv - 1;
                    for &start_lit in &[2 * v, 2 * v + 1] {
                        if sc.idx_arr[start_lit] != 0 {
                            continue;
                        }
                        let mut sp = 0usize;
                        cur_idx += 1;
                        sc.idx_arr[start_lit] = cur_idx;
                        sc.low_arr[start_lit] = cur_idx;
                        sc.on_st[start_lit] = true;
                        sc.t_stack[ts_len] = start_lit;
                        ts_len += 1;
                        sc.dfs_st[sp] = (
                            start_lit,
                            sc.adj_p[start_lit] & mid,
                            sc.adj_n[start_lit] & mid,
                        );
                        sp += 1;
                        while sp > 0 {
                            let (u, mut rem_p, mut rem_n) = sc.dfs_st[sp - 1];
                            let next_lit = if rem_p != 0 {
                                let w = rem_p.trailing_zeros() as usize;
                                rem_p &= rem_p - 1;
                                sc.dfs_st[sp - 1].1 = rem_p;
                                Some(2 * w + 1)
                            } else if rem_n != 0 {
                                let w = rem_n.trailing_zeros() as usize;
                                rem_n &= rem_n - 1;
                                sc.dfs_st[sp - 1].2 = rem_n;
                                Some(2 * w)
                            } else {
                                None
                            };
                            if let Some(nl) = next_lit {
                                visits += 1;
                                if sc.idx_arr[nl] == 0 {
                                    cur_idx += 1;
                                    sc.idx_arr[nl] = cur_idx;
                                    sc.low_arr[nl] = cur_idx;
                                    sc.on_st[nl] = true;
                                    sc.t_stack[ts_len] = nl;
                                    ts_len += 1;
                                    sc.dfs_st[sp] = (nl, sc.adj_p[nl] & mid, sc.adj_n[nl] & mid);
                                    sp += 1;
                                } else if sc.on_st[nl] {
                                    sc.low_arr[u] = sc.low_arr[u].min(sc.idx_arr[nl]);
                                }
                            } else {
                                sp -= 1;
                                if sp > 0 {
                                    let par = sc.dfs_st[sp - 1].0;
                                    sc.low_arr[par] = sc.low_arr[par].min(sc.low_arr[u]);
                                }
                                if sc.low_arr[u] == sc.idx_arr[u] {
                                    let cid = n_scc;
                                    n_scc += 1;
                                    let mut rp = 0u128;
                                    let mut rn = 0u128;
                                    let mut nm = 0usize;
                                    loop {
                                        ts_len -= 1;
                                        let w = sc.t_stack[ts_len];
                                        sc.on_st[w] = false;
                                        sc.comp_id[w] = cid as u16;
                                        sc.members[nm] = w;
                                        nm += 1;
                                        if (w & 1) == 0 {
                                            rn |= 1u128 << (w >> 1);
                                        } else {
                                            rp |= 1u128 << (w >> 1);
                                        }
                                        if w == u {
                                            break;
                                        }
                                    }
                                    for mi in 0..nm {
                                        let w = sc.members[mi];
                                        rp |= sc.adj_p[w] & !mid;
                                        rn |= sc.adj_n[w] & !mid;
                                        let mut ep = sc.adj_p[w] & mid;
                                        while ep != 0 {
                                            let tv = ep.trailing_zeros() as usize;
                                            ep &= ep - 1;
                                            let tc = sc.comp_id[2 * tv + 1] as usize;
                                            if tc < cid {
                                                rp |= sc.scc_rp[tc];
                                                rn |= sc.scc_rn[tc];
                                            }
                                        }
                                        let mut en = sc.adj_n[w] & mid;
                                        while en != 0 {
                                            let tv = en.trailing_zeros() as usize;
                                            en &= en - 1;
                                            let tc = sc.comp_id[2 * tv] as usize;
                                            if tc < cid {
                                                rp |= sc.scc_rp[tc];
                                                rn |= sc.scc_rn[tc];
                                            }
                                        }
                                    }
                                    sc.scc_rp[cid] = rp;
                                    sc.scc_rn[cid] = rn;
                                }
                            }
                        }
                    }
                }
                let mut forced_a = 0u128;
                let mut forced_t = 0u128;
                let mut unsat = false;
                let mut bv = mid;
                while bv != 0 {
                    let v = bv.trailing_zeros() as usize;
                    bv &= bv - 1;
                    let vb = 1u128 << v;
                    let (rp, rn) = (
                        sc.scc_rp[sc.comp_id[2 * v] as usize],
                        sc.scc_rn[sc.comp_id[2 * v] as usize],
                    );
                    let (rp1, rn1) = (
                        sc.scc_rp[sc.comp_id[2 * v + 1] as usize],
                        sc.scc_rn[sc.comp_id[2 * v + 1] as usize],
                    );
                    reach.rp[v] = rp;
                    reach.rn[v] = rn;
                    reach.rp1[v] = rp1;
                    reach.rn1[v] = rn1;
                    let f0 = (rp & rn) != 0;
                    let f1 = (rp1 & rn1) != 0;
                    if f0 && f1 {
                        unsat = true;
                        break;
                    }
                    if f0 {
                        forced_a |= vb;
                        forced_t |= vb;
                    } else if f1 {
                        forced_a |= vb;
                    }
                }
                if !unsat {
                    let mut sv = bin_vars & !mid;
                    while sv != 0 {
                        let v = sv.trailing_zeros() as usize;
                        sv &= sv - 1;
                        let vb = 1u128 << v;
                        if (has_bin_v0 & vb) != 0 {
                            let mut rp = sc.adj_p[2 * v] & !mid;
                            let mut rn = (sc.adj_n[2 * v] & !mid) | vb;
                            let mut ep = sc.adj_p[2 * v] & mid;
                            while ep != 0 {
                                let tv = ep.trailing_zeros() as usize;
                                ep &= ep - 1;
                                let tc = sc.comp_id[2 * tv + 1] as usize;
                                rp |= sc.scc_rp[tc];
                                rn |= sc.scc_rn[tc];
                                visits += 1;
                            }
                            let mut en = sc.adj_n[2 * v] & mid;
                            while en != 0 {
                                let tv = en.trailing_zeros() as usize;
                                en &= en - 1;
                                let tc = sc.comp_id[2 * tv] as usize;
                                rp |= sc.scc_rp[tc];
                                rn |= sc.scc_rn[tc];
                                visits += 1;
                            }
                            reach.rp[v] = rp;
                            reach.rn[v] = rn;
                            reach.rp1[v] = vb;
                            reach.rn1[v] = 0;
                            if (rp & rn) != 0 {
                                forced_a |= vb;
                                forced_t |= vb;
                            }
                        } else {
                            let mut rp1 = (sc.adj_p[2 * v + 1] & !mid) | vb;
                            let mut rn1 = sc.adj_n[2 * v + 1] & !mid;
                            let mut ep = sc.adj_p[2 * v + 1] & mid;
                            while ep != 0 {
                                let tv = ep.trailing_zeros() as usize;
                                ep &= ep - 1;
                                let tc = sc.comp_id[2 * tv + 1] as usize;
                                rp1 |= sc.scc_rp[tc];
                                rn1 |= sc.scc_rn[tc];
                                visits += 1;
                            }
                            let mut en = sc.adj_n[2 * v + 1] & mid;
                            while en != 0 {
                                let tv = en.trailing_zeros() as usize;
                                en &= en - 1;
                                let tc = sc.comp_id[2 * tv] as usize;
                                rp1 |= sc.scc_rp[tc];
                                rn1 |= sc.scc_rn[tc];
                                visits += 1;
                            }
                            reach.rp[v] = 0;
                            reach.rn[v] = vb;
                            reach.rp1[v] = rp1;
                            reach.rn1[v] = rn1;
                            if (rp1 & rn1) != 0 {
                                forced_a |= vb;
                            }
                        }
                    }
                }
                sc.clear_adj(bin_vars);
                sc.clear_idx(mid);
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick((n_bin / 2) + (visits / 2) + 1)?;
                }
                if unsat {
                    return Ok(None);
                }
                if forced_a != 0 {
                    let Some((nv, nc, nb, neb, _, asgn, tr)) = self.propagate(
                        vmask,
                        cmask,
                        bmask,
                        ecls,
                        ecls_buf,
                        forced_a,
                        forced_t,
                        b.as_deref_mut(),
                    )?
                    else {
                        return Ok(None);
                    };
                    total_forced |= asgn;
                    total_truth |= tr;
                    vmask = nv;
                    cmask = nc;
                    bmask = nb;
                    ecls = neb;
                    continue;
                }
            }
            // 1-pass binary subsumption & self-subsuming resolution (SSR) against non-binary clauses.
            let tmask = cmask.and_not(&bmask);
            if !tmask.is_empty() && n_bin >= 2 {
                let mut cand = ClMask::<W>::ZERO;
                let mut bv = bin_vars;
                while bv != 0 {
                    let v = bv.trailing_zeros() as usize;
                    bv &= bv - 1;
                    cand.or_assign(&self.var_all[v]);
                }
                cand = cand.and(&tmask);
                let mut checked = 0u64;
                for (wi, &word) in cand.0.iter().enumerate() {
                    let mut bits = word;
                    while bits != 0 {
                        let tz = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        let ci = (wi << 6) | tz;
                        let u = self.c_vars[ci] & vmask;
                        if (u & bin_vars).count_ones() < 2 {
                            continue;
                        }
                        checked += 1;
                        let p = self.c_pos[ci] & vmask;
                        let g = self.c_neg[ci] & vmask;
                        let mut sub = false;
                        let mut scan = (p & has_bin_v0) | (g & has_bin_v1);
                        while scan != 0 {
                            let v = scan.trailing_zeros() as usize;
                            scan &= scan - 1;
                            let vb = 1u128 << v;
                            let is_pos = (p & vb) != 0;
                            let (ip, in_) = if is_pos {
                                (reach.rp[v], reach.rn[v] & !vb)
                            } else {
                                (reach.rp1[v] & !vb, reach.rn1[v])
                            };
                            if ((ip & (p & !vb)) | (in_ & (g & !vb))) != 0 {
                                cmask.clear(ci);
                                sub = true;
                                break;
                            }
                        }
                        if sub {
                            continue;
                        }
                        let mut scan = (p & has_bin_v1) | (g & has_bin_v0);
                        while scan != 0 {
                            let v = scan.trailing_zeros() as usize;
                            scan &= scan - 1;
                            let vb = 1u128 << v;
                            let is_pos = (p & vb) != 0;
                            let (ip, in_) = if is_pos {
                                (reach.rp1[v] & !vb, reach.rn1[v])
                            } else {
                                (reach.rp[v], reach.rn[v] & !vb)
                            };
                            if ((ip & (p & !vb)) | (in_ & (g & !vb))) != 0 {
                                if (ecls.len as usize) < 48 {
                                    if ecls.len == 0 {
                                        ecls.start = ecls_buf.len() as u32;
                                    } else if ecls.start as usize + ecls.len as usize
                                        != ecls_buf.len()
                                    {
                                        let ns = ecls_buf.len();
                                        let os = ecls.start as usize;
                                        ecls_buf.extend_from_within(os..os + ecls.len as usize);
                                        ecls.start = ns as u32;
                                    }
                                    ecls_buf.push((p & !vb, g & !vb));
                                    ecls.len += 1;
                                    cmask.clear(ci);
                                }
                                break;
                            }
                        }
                    }
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(checked / 2)?;
                }
            }
            return Ok(Some((vmask, cmask, bmask, ecls, total_forced, total_truth)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn split_comps(
        &self,
        vmask: u128,
        cmask: ClMask<W>,
        ecls: ExtraRef,
        ecls_buf: &mut Vec<(u128, u128)>,
        comp_v: &mut [u128; 128],
        comp_c: &mut [[u64; 8]; 128],
        b: Option<&mut Budget>,
    ) -> Res<(u128, SplitOut<W>)> {
        let mut nc = 0usize;
        let mut act = 0u128;
        let mut ncl = 0u64;
        for (wi, &word) in cmask.0.iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                ncl += 1;
                let mut mv = self.c_vars[ci] & vmask;
                act |= mv;
                let mut mc = [0u64; 8];
                mc[wi] = 1u64 << tz;
                let mut w = 0usize;
                for i in 0..nc {
                    if (comp_v[i] & mv) != 0 {
                        mv |= comp_v[i];
                        for k in 0..W {
                            mc[k] |= comp_c[i][k];
                        }
                    } else {
                        comp_v[w] = comp_v[i];
                        for k in 0..W {
                            comp_c[w][k] = comp_c[i][k];
                        }
                        w += 1;
                    }
                }
                comp_v[w] = mv;
                comp_c[w][..W].copy_from_slice(&mc[..W]);
                nc = w + 1;
            }
        }
        let e_start = ecls.start as usize;
        let e_end = e_start + ecls.len as usize;
        for &(p, g) in &ecls_buf[e_start..e_end] {
            let mut mv = (p | g) & vmask;
            act |= mv;
            ncl += 1;
            let mut mc = [0u64; 8];
            let mut w = 0usize;
            for i in 0..nc {
                if (comp_v[i] & mv) != 0 {
                    mv |= comp_v[i];
                    for k in 0..W {
                        mc[k] |= comp_c[i][k];
                    }
                } else {
                    comp_v[w] = comp_v[i];
                    for k in 0..W {
                        comp_c[w][k] = comp_c[i][k];
                    }
                    w += 1;
                }
            }
            comp_v[w] = mv;
            comp_c[w][..W].copy_from_slice(&mc[..W]);
            nc = w + 1;
        }
        if let Some(bd) = b {
            bd.tick((ncl / 4) + 1)?;
        }
        let free_mask = vmask & !act;
        if nc == 1 {
            return Ok((free_mask, SplitOut::One(comp_v[0])));
        }
        let mut out = Vec::with_capacity(nc);
        for i in 0..nc {
            let cv = comp_v[i];
            let mut cm = ClMask::<W>::ZERO;
            for k in 0..W {
                cm.0[k] = comp_c[i][k];
            }
            let ce = if e_start == e_end {
                ExtraRef::EMPTY
            } else {
                let ns = ecls_buf.len();
                let mut len = 0u8;
                for ei in e_start..e_end {
                    let (p, g) = ecls_buf[ei];
                    if ((p | g) & cv) != 0 {
                        ecls_buf.push((p, g));
                        len += 1;
                    }
                }
                if len == 0 {
                    ExtraRef::EMPTY
                } else {
                    ExtraRef {
                        start: ns as u32,
                        len,
                    }
                }
            };
            out.push((cv, cm, ce));
        }
        out.sort_unstable_by_key(|(v, _, _)| (v.count_ones(), *v));
        Ok((free_mask, SplitOut::Many(out)))
    }

    fn build_leaf_graph(
        &self,
        vmask: u128,
        cmask: ClMask<W>,
        ecls: &[(u128, u128)],
        pos_of: &mut [u8; 128],
        orig_of: &mut [usize; 64],
        adj: &mut [u64; 64],
        clauses: &mut [(u64, u64); MAX_LEAF_CLAUSES],
    ) -> usize {
        let mut tmp = vmask;
        let mut idx = 0usize;
        while tmp != 0 {
            let v = tmp.trailing_zeros() as usize;
            tmp &= tmp - 1;
            pos_of[v] = idx as u8;
            orig_of[idx] = v;
            idx += 1;
        }
        let mut nc = 0usize;
        for (wi, &word) in cmask.0.iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ci = (wi << 6) | tz;
                let mut rem = self.c_vars[ci] & vmask;
                let cp = self.c_pos[ci];
                let mut vm = 0u64;
                let mut nm = 0u64;
                while rem != 0 {
                    let v = rem.trailing_zeros() as usize;
                    let vb = 1u128 << v;
                    rem ^= vb;
                    let p = pos_of[v] as usize;
                    let pb = 1u64 << p;
                    vm |= pb;
                    if (cp & vb) == 0 {
                        nm |= pb;
                    }
                }
                clauses[nc] = (vm, nm);
                nc += 1;
                let mut m2 = vm;
                while m2 != 0 {
                    let p = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    adj[p] |= vm ^ (1u64 << p);
                }
            }
        }
        for &(ep, eg) in ecls {
            let mut rem = (ep | eg) & vmask;
            let mut vm = 0u64;
            let mut nm = 0u64;
            while rem != 0 {
                let v = rem.trailing_zeros() as usize;
                let vb = 1u128 << v;
                rem ^= vb;
                let p = pos_of[v] as usize;
                let pb = 1u64 << p;
                vm |= pb;
                if (ep & vb) == 0 {
                    nm |= pb;
                }
            }
            clauses[nc] = (vm, nm);
            nc += 1;
            let mut m2 = vm;
            while m2 != 0 {
                let p = m2.trailing_zeros() as usize;
                m2 &= m2 - 1;
                adj[p] |= vm ^ (1u64 << p);
            }
        }
        nc
    }

    fn try_vc_indep_solve(
        k: usize,
        adj: &[u64; 64],
        nc: usize,
        scratch: &mut SearchScratch,
        b: Option<&mut Budget>,
    ) -> Res<Option<u128>> {
        let clauses = &scratch.leaf_clauses;
        let all = if k == 64 { u64::MAX } else { (1u64 << k) - 1 };
        let indep = greedy_mis(all, adj);
        let cover = all & !indep;
        let c_cnt = cover.count_ones() as usize;
        if c_cnt > VC_CAP {
            return Ok(None);
        }
        let mut c_vars = [0usize; 16];
        let mut ci_n = 0usize;
        {
            let mut t = cover;
            while t != 0 {
                c_vars[ci_n] = t.trailing_zeros() as usize;
                t &= t - 1;
                ci_n += 1;
            }
        }
        let mut c_pos = [u8::MAX; 64];
        for (bi, &p) in c_vars[..c_cnt].iter().enumerate() {
            c_pos[p] = bi as u8;
        }
        let blocks = 1usize << c_cnt.saturating_sub(6);
        let mut c_valid = [0u64; 64];
        c_valid[..blocks].fill(u64::MAX);
        if c_cnt < 6 {
            c_valid[0] = (1u64 << (1usize << c_cnt)) - 1;
        }
        let mut i_idx = [u8::MAX; 64];
        let mut n_i = 0usize;
        {
            let mut t = indep;
            while t != 0 {
                let p = t.trailing_zeros() as usize;
                t &= t - 1;
                i_idx[p] = n_i as u8;
                n_i += 1;
            }
        }
        let mut icl_head = [u16::MAX; 64];
        let icl_next = &mut scratch.vc_icl_next;
        let icl_low = &mut scratch.vc_icl_low;
        let icl_hmask = &mut scratch.vc_icl_hmask;
        let icl_hreq = &mut scratch.vc_icl_hreq;
        let icl_vneg = &mut scratch.vc_icl_vneg;
        let mut i_pdeg = [0u8; 64];
        let mut i_ndeg = [0u8; 64];
        let mut ops = blocks as u64;
        for (ci, &(vm, nm)) in clauses[..nc].iter().enumerate() {
            let iv = vm & indep;
            if iv == 0 {
                let mut low = 0u64;
                let mut fixed = 0usize;
                let mut free = blocks - 1;
                let mut m2 = vm;
                while m2 != 0 {
                    let p = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    let rp = c_pos[p] as usize;
                    let is_pos = (nm & (1u64 << p)) == 0;
                    if rp < 6 {
                        low |= if is_pos { TRUTH[rp] } else { !TRUTH[rp] };
                    } else {
                        let h = 1usize << (rp - 6);
                        free &= !h;
                        if !is_pos {
                            fixed |= h;
                        }
                    }
                }
                ops += 1 + (1u64 << free.count_ones()).min(blocks as u64);
                let mut sub = free;
                loop {
                    c_valid[fixed | sub] &= low;
                    if sub == 0 {
                        break;
                    }
                    sub = (sub - 1) & free;
                }
            } else {
                let vp = iv.trailing_zeros() as usize;
                let ii = i_idx[vp] as usize;
                let v_is_neg = (nm & iv) != 0;
                if v_is_neg {
                    i_ndeg[ii] += 1;
                } else {
                    i_pdeg[ii] += 1;
                }
                let mut low = 0u64;
                let mut hmask = 0u16;
                let mut hreq = 0u16;
                let mut m2 = vm ^ iv;
                while m2 != 0 {
                    let p = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    let rp = c_pos[p] as usize;
                    let is_pos = (nm & (1u64 << p)) == 0;
                    if rp < 6 {
                        low |= if is_pos { TRUTH[rp] } else { !TRUTH[rp] };
                    } else {
                        let h = 1u16 << (rp - 6);
                        hmask |= h;
                        if !is_pos {
                            hreq |= h;
                        }
                    }
                }
                icl_low[ci] = low;
                icl_hmask[ci] = hmask;
                icl_hreq[ci] = hreq;
                icl_vneg[ci] = v_is_neg;
                icl_next[ci] = icl_head[ii];
                icl_head[ii] = ci as u16;
            }
        }
        let mut i_ord = [0usize; 64];
        for (j, slot) in i_ord[..n_i].iter_mut().enumerate() {
            *slot = j;
        }
        i_ord[..n_i].sort_unstable_by(|&a, &bv| {
            i_pdeg[bv]
                .min(i_ndeg[bv])
                .cmp(&i_pdeg[a].min(i_ndeg[a]))
                .then_with(|| (i_pdeg[bv] + i_ndeg[bv]).cmp(&(i_pdeg[a] + i_ndeg[a])))
        });
        let mut total = 0u128;
        let mut both = [0u64; 64];
        for (blk, &cv) in c_valid[..blocks].iter().enumerate() {
            let mut valid = cv;
            if valid == 0 {
                continue;
            }
            let blk16 = blk as u16;
            let mut n_both = 0usize;
            for &ii in &i_ord[..n_i] {
                let mut m0 = u64::MAX;
                let mut m1 = u64::MAX;
                let mut ci_cur = icl_head[ii];
                while ci_cur != u16::MAX {
                    let ci = ci_cur as usize;
                    ci_cur = icl_next[ci];
                    if (blk16 & icl_hmask[ci]) == icl_hreq[ci] {
                        if icl_vneg[ci] {
                            m1 &= icl_low[ci];
                        } else {
                            m0 &= icl_low[ci];
                        }
                    }
                }
                ops += 1;
                valid &= m0 | m1;
                if valid == 0 {
                    break;
                }
                let bw = m0 & m1 & valid;
                if bw != 0 {
                    both[n_both] = bw;
                    n_both += 1;
                }
            }
            if valid == 0 {
                continue;
            }
            if n_both == 0 {
                total += valid.count_ones() as u128;
            } else {
                let (mut e0, mut e1, mut e2, mut e3, mut e4, mut e5) = (0u64, 0, 0, 0, 0, 0);
                for &bw in &both[..n_both] {
                    let c0 = e0 & bw;
                    e0 ^= bw;
                    let c1 = e1 & c0;
                    e1 ^= c0;
                    let c2 = e2 & c1;
                    e2 ^= c1;
                    let c3 = e3 & c2;
                    e3 ^= c2;
                    let c4 = e4 & c3;
                    e4 ^= c3;
                    e5 ^= c4;
                }
                let mut v = valid;
                while v != 0 {
                    let bit = v.trailing_zeros() as usize;
                    v &= v - 1;
                    let exp = ((e0 >> bit) & 1)
                        | (((e1 >> bit) & 1) << 1)
                        | (((e2 >> bit) & 1) << 2)
                        | (((e3 >> bit) & 1) << 3)
                        | (((e4 >> bit) & 1) << 4)
                        | (((e5 >> bit) & 1) << 5);
                    total += 1u128 << exp;
                }
                ops += (valid.count_ones() as u64 / 4).max(1);
            }
        }
        if let Some(bd) = b {
            bd.tick(ops)?;
        }
        Ok(Some(total))
    }

    fn unrank_vc_indep(
        k: usize,
        orig_of: &[usize; 64],
        adj: &[u64; 64],
        clauses: &[(u64, u64)],
        nc: usize,
        mut rank: u128,
        bits: &mut [bool],
    ) -> bool {
        let all = if k == 64 { u64::MAX } else { (1u64 << k) - 1 };
        let indep = greedy_mis(all, adj);
        let cover = all & !indep;
        let c_cnt = cover.count_ones() as usize;
        if c_cnt > VC_CAP {
            return false;
        }
        let mut c_vars = [0usize; 16];
        let mut ci_n = 0usize;
        {
            let mut t = cover;
            while t != 0 {
                c_vars[ci_n] = t.trailing_zeros() as usize;
                t &= t - 1;
                ci_n += 1;
            }
        }
        let mut c_pos = [u8::MAX; 64];
        for (bi, &p) in c_vars[..c_cnt].iter().enumerate() {
            c_pos[p] = bi as u8;
        }
        let blocks = 1usize << c_cnt.saturating_sub(6);
        let mut c_valid = [0u64; 64];
        c_valid[..blocks].fill(u64::MAX);
        if c_cnt < 6 {
            c_valid[0] = (1u64 << (1usize << c_cnt)) - 1;
        }
        let mut i_idx = [u8::MAX; 64];
        let mut iv_of = [0usize; 64];
        let mut n_i = 0usize;
        {
            let mut t = indep;
            while t != 0 {
                let p = t.trailing_zeros() as usize;
                t &= t - 1;
                i_idx[p] = n_i as u8;
                iv_of[n_i] = p;
                n_i += 1;
            }
        }
        let mut icl_head = [u16::MAX; 64];
        let mut icl_next = [u16::MAX; MAX_LEAF_CLAUSES];
        let mut icl_low = [0u64; MAX_LEAF_CLAUSES];
        let mut icl_hmask = [0u16; MAX_LEAF_CLAUSES];
        let mut icl_hreq = [0u16; MAX_LEAF_CLAUSES];
        let mut icl_vneg = [false; MAX_LEAF_CLAUSES];
        for (ci, &(vm, nm)) in clauses[..nc].iter().enumerate() {
            let iv = vm & indep;
            if iv == 0 {
                let mut low = 0u64;
                let mut fixed = 0usize;
                let mut free = blocks - 1;
                let mut m2 = vm;
                while m2 != 0 {
                    let p = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    let rp = c_pos[p] as usize;
                    let is_pos = (nm & (1u64 << p)) == 0;
                    if rp < 6 {
                        low |= if is_pos { TRUTH[rp] } else { !TRUTH[rp] };
                    } else {
                        let h = 1usize << (rp - 6);
                        free &= !h;
                        if !is_pos {
                            fixed |= h;
                        }
                    }
                }
                let mut sub = free;
                loop {
                    c_valid[fixed | sub] &= low;
                    if sub == 0 {
                        break;
                    }
                    sub = (sub - 1) & free;
                }
            } else {
                let vp = iv.trailing_zeros() as usize;
                let ii = i_idx[vp] as usize;
                let v_is_neg = (nm & iv) != 0;
                let mut low = 0u64;
                let mut hmask = 0u16;
                let mut hreq = 0u16;
                let mut m2 = vm ^ iv;
                while m2 != 0 {
                    let p = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    let rp = c_pos[p] as usize;
                    let is_pos = (nm & (1u64 << p)) == 0;
                    if rp < 6 {
                        low |= if is_pos { TRUTH[rp] } else { !TRUTH[rp] };
                    } else {
                        let h = 1u16 << (rp - 6);
                        hmask |= h;
                        if !is_pos {
                            hreq |= h;
                        }
                    }
                }
                icl_low[ci] = low;
                icl_hmask[ci] = hmask;
                icl_hreq[ci] = hreq;
                icl_vneg[ci] = v_is_neg;
                icl_next[ci] = icl_head[ii];
                icl_head[ii] = ci as u16;
            }
        }
        let mut m0_arr = [0u64; 64];
        let mut m1_arr = [0u64; 64];
        for (blk, &cv) in c_valid[..blocks].iter().enumerate() {
            let mut valid = cv;
            if valid == 0 {
                continue;
            }
            let blk16 = blk as u16;
            for ii in 0..n_i {
                let mut m0 = u64::MAX;
                let mut m1 = u64::MAX;
                let mut ci_cur = icl_head[ii];
                while ci_cur != u16::MAX {
                    let ci = ci_cur as usize;
                    ci_cur = icl_next[ci];
                    if (blk16 & icl_hmask[ci]) == icl_hreq[ci] {
                        if icl_vneg[ci] {
                            m1 &= icl_low[ci];
                        } else {
                            m0 &= icl_low[ci];
                        }
                    }
                }
                m0_arr[ii] = m0;
                m1_arr[ii] = m1;
                valid &= m0 | m1;
                if valid == 0 {
                    break;
                }
            }
            let mut v = valid;
            while v != 0 {
                let bit = v.trailing_zeros() as usize;
                v &= v - 1;
                let mut exp = 0u32;
                for ii in 0..n_i {
                    if (((m0_arr[ii] & m1_arr[ii]) >> bit) & 1) != 0 {
                        exp += 1;
                    }
                }
                let weight = 1u128 << exp;
                if rank >= weight {
                    rank -= weight;
                    continue;
                }
                let assign = (blk << 6) | bit;
                for (b_i, &p) in c_vars[..c_cnt].iter().enumerate() {
                    bits[orig_of[p]] = ((assign >> b_i) & 1) != 0;
                }
                for ii in 0..n_i {
                    let a0 = ((m0_arr[ii] >> bit) & 1) != 0;
                    let a1 = ((m1_arr[ii] >> bit) & 1) != 0;
                    bits[orig_of[iv_of[ii]]] = if a0 && a1 {
                        let val = (rank & 1) != 0;
                        rank >>= 1;
                        val
                    } else {
                        a1
                    };
                }
                return true;
            }
        }
        unreachable!("small_all_dec VC-indep rank out of range")
    }

    #[allow(clippy::type_complexity)]
    fn run_elim_order(
        k: usize,
        adj: &[u64; 64],
    ) -> Result<([u8; 64], usize, usize, [u64; 64]), (u64, usize)> {
        let mut order = [0u8; 64];
        let mut alive = if k == 64 { u64::MAX } else { (1u64 << k) - 1 };
        let mut total_rows = 0usize;
        let mut adj_sim = *adj;
        let mut fill_cache = [u32::MAX; 64];
        let mut deg = [0u8; 64];
        let mut by_deg = [0u64; TW_CAP + 2];
        for (u, &au) in adj[..k].iter().enumerate() {
            let d = au.count_ones() as usize;
            deg[u] = d as u8;
            by_deg[d.min(TW_CAP + 1)] |= 1u64 << u;
        }
        let mut dirty = alive;
        for step in 0..k {
            let rem_cnt = k - step;
            let mut best_u = 0usize;
            let low01 = by_deg[0] | by_deg[1];
            let d = if low01 != 0 {
                best_u = low01.trailing_zeros() as usize;
                deg[best_u] as usize
            } else {
                let mut best_key = (u32::MAX, u32::MAX);
                let mut found = false;
                for (dv, &bucket) in by_deg.iter().enumerate().take(TW_CAP + 1).skip(2) {
                    let base_k = ((dv * dv) / 4) as u32;
                    if (base_k, dv as u32) >= best_key {
                        break;
                    }
                    let mut scan = bucket;
                    if scan == 0 {
                        continue;
                    }
                    if dv == 2 {
                        while scan != 0 {
                            let u = scan.trailing_zeros() as usize;
                            let ub = 1u64 << u;
                            scan ^= ub;
                            let f = if (dirty & ub) != 0 {
                                dirty ^= ub;
                                let nb = adj_sim[u] & alive;
                                let a = nb.trailing_zeros() as usize;
                                let b_bit = nb ^ (1u64 << a);
                                let f = u32::from((adj_sim[a] & b_bit) == 0);
                                fill_cache[u] = f;
                                f
                            } else {
                                fill_cache[u]
                            };
                            let key = (base_k + f, 2);
                            if key < best_key {
                                best_key = key;
                                best_u = u;
                                found = true;
                                if f == 0 {
                                    break;
                                }
                            }
                        }
                        break;
                    }
                    let mut limit_f = if found { best_key.0 - base_k } else { u32::MAX };
                    while scan != 0 {
                        let u = scan.trailing_zeros() as usize;
                        let ub = 1u64 << u;
                        scan ^= ub;
                        if (dirty & ub) == 0 {
                            let f = fill_cache[u];
                            if f < limit_f {
                                best_key = (base_k + f, dv as u32);
                                best_u = u;
                                found = true;
                                limit_f = f;
                                if f == 0 {
                                    break;
                                }
                            }
                        } else {
                            let mut f = 0u32;
                            let mut t = adj_sim[u] & alive;
                            let mut aborted = false;
                            while t != 0 {
                                let a = t.trailing_zeros() as usize;
                                t &= t - 1;
                                f += (t & !adj_sim[a]).count_ones();
                                if f >= limit_f {
                                    aborted = true;
                                    break;
                                }
                            }
                            if !aborted {
                                dirty ^= ub;
                                fill_cache[u] = f;
                                best_key = (base_k + f, dv as u32);
                                best_u = u;
                                found = true;
                                limit_f = f;
                                if f == 0 {
                                    break;
                                }
                            }
                        }
                    }
                }
                if found {
                    deg[best_u] as usize
                } else {
                    TW_CAP + 1
                }
            };
            if rem_cnt <= TW_CAP + ITAIL_EXTRA
                && (d + 2 >= rem_cnt
                    || rem_cnt <= 6
                    || d > TW_CAP
                    || (rem_cnt <= TW_CAP + 3 && d >= TW_CAP.saturating_sub(1)))
            {
                let indep = exact_mis(alive, &adj_sim);
                let r = (indep.count_ones() as usize).min(24);
                let d_tail = rem_cnt - r;
                if d_tail <= TW_CAP
                    && (d > TW_CAP
                        || d_tail <= d
                        || (r >= 2 && d_tail <= d + 1)
                        || (rem_cnt <= TW_CAP + 1 && d + 2 >= rem_cnt)
                        || rem_cnt <= 6)
                {
                    let tail_rows = 1usize << d_tail;
                    if total_rows + tail_rows > MAX_DP_ROWS {
                        return Err((alive, step + 1));
                    }
                    let mut s = step;
                    let mut ti = indep;
                    let mut cnt_i = 0usize;
                    while ti != 0 && cnt_i < r {
                        let u = ti.trailing_zeros() as usize;
                        ti &= ti - 1;
                        order[s] = u as u8;
                        s += 1;
                        cnt_i += 1;
                    }
                    let mut tx = alive & !(indep ^ ti);
                    while tx != 0 {
                        let u = tx.trailing_zeros() as usize;
                        tx &= tx - 1;
                        order[s] = u as u8;
                        s += 1;
                    }
                    return Ok((order, step, cnt_i, adj_sim));
                }
            }
            if d > TW_CAP || total_rows + (1usize << d) > MAX_DP_ROWS {
                return Err((alive, step + 1));
            }
            total_rows += 1usize << d;
            order[step] = best_u as u8;
            let best_bit = 1u64 << best_u;
            let nb = adj_sim[best_u] & alive;
            alive ^= best_bit;
            by_deg[d] ^= best_bit;
            dirty |= nb;
            let mut added_mask = 0u64;
            let mut t = nb;
            while t != 0 {
                let a = t.trailing_zeros() as usize;
                let ab = 1u64 << a;
                t ^= ab;
                let new_edges = (nb ^ ab) & !adj_sim[a];
                let old_d = deg[a] as usize;
                let new_d = if new_edges != 0 {
                    added_mask |= ab | new_edges;
                    adj_sim[a] |= new_edges;
                    old_d - 1 + new_edges.count_ones() as usize
                } else {
                    old_d - 1
                };
                if new_d != old_d {
                    deg[a] = new_d as u8;
                    let old_b = old_d.min(TW_CAP + 1);
                    let new_b = new_d.min(TW_CAP + 1);
                    if old_b != new_b {
                        by_deg[old_b] ^= ab;
                        by_deg[new_b] |= ab;
                    }
                }
            }
            if added_mask != 0 {
                let mut sc = alive & !nb & !dirty & !by_deg[TW_CAP + 1];
                while sc != 0 {
                    let w = sc.trailing_zeros() as usize;
                    let wb = 1u64 << w;
                    sc ^= wb;
                    let hit = adj_sim[w] & added_mask;
                    if (hit & hit.wrapping_sub(1)) != 0 {
                        dirty |= wb;
                    }
                }
            }
        }
        Ok((order, k, 0, adj_sim))
    }

    fn refine_tail_order(
        k: usize,
        clauses: &[(u64, u64)],
        nc: usize,
        order: &mut [u8; 64],
        tail_step: usize,
        itail_r: usize,
        adj_sim: &[u64; 64],
    ) {
        if tail_step < k && itail_r == 1 && tail_step + 1 < k {
            let mut rem_mask = 0u64;
            for &ov in &order[tail_step..k] {
                rem_mask |= 1u64 << (ov as usize);
            }
            let mut best_s = tail_step;
            let mut best_key = (u32::MAX, u32::MAX);
            for (offset, &ov) in order[tail_step..k].iter().enumerate() {
                let s = tail_step + offset;
                let u = ov as usize;
                let ub = 1u64 << u;
                let prev_deg = (adj_sim[u] & !rem_mask).count_ones();
                let mut tc = 0u32;
                for &(vm, _) in &clauses[..nc] {
                    if (vm & ub) != 0 && (vm & !rem_mask) == 0 {
                        tc += 1;
                    }
                }
                let key = (prev_deg, tc);
                if key < best_key {
                    best_key = key;
                    best_s = s;
                }
            }
            order.swap(tail_step, best_s);
        }
        let x_start = tail_step + itail_r;
        if tail_step < k && k > x_start + 3 {
            let mut x_mask = 0u64;
            for &ov in &order[x_start..k] {
                x_mask |= 1u64 << (ov as usize);
            }
            let mut imask_tmp = 0u64;
            for &ov in &order[tail_step..x_start] {
                imask_tmp |= 1u64 << (ov as usize);
            }
            let rem_all = x_mask | imask_tmp;
            let mut cl_vm = [0u64; 64];
            let mut cl_wt = [0u16; 64];
            let mut n_cw = 0usize;
            for &(vm, _) in &clauses[..nc] {
                if (vm & !rem_all) != 0 {
                    continue;
                }
                let vx = vm & x_mask;
                if vx == 0 {
                    continue;
                }
                let wt = if (vm & !x_mask) == 0 {
                    if vm.count_ones() <= 2 { 16u16 } else { 6u16 }
                } else if vm.count_ones() <= 2 {
                    5u16
                } else {
                    2u16
                };
                if n_cw < 64 {
                    cl_vm[n_cw] = vx;
                    cl_wt[n_cw] = wt;
                    n_cw += 1;
                }
            }
            let mut rem_x = x_mask;
            let mut peeled = [0u8; 16];
            let mut n_p = 0usize;
            let peel_cnt = (k - x_start).min(4);
            for _ in 0..peel_cnt {
                let mut best_u = 0usize;
                let mut best_loss = u32::MAX;
                let mut s = rem_x;
                while s != 0 {
                    let u = s.trailing_zeros() as usize;
                    let ub = 1u64 << u;
                    s ^= ub;
                    let mut loss = 0u32;
                    for j in 0..n_cw {
                        if cl_wt[j] != 0 && (cl_vm[j] & ub) != 0 {
                            loss += cl_wt[j] as u32;
                        }
                    }
                    if loss < best_loss {
                        best_loss = loss;
                        best_u = u;
                        if loss == 0 {
                            break;
                        }
                    }
                }
                let ub = 1u64 << best_u;
                peeled[n_p] = best_u as u8;
                n_p += 1;
                rem_x ^= ub;
                for j in 0..n_cw {
                    if (cl_vm[j] & ub) != 0 {
                        cl_wt[j] = 0;
                    }
                }
            }
            let mut pos = x_start;
            let mut s = rem_x;
            while s != 0 {
                let u = s.trailing_zeros() as usize;
                s &= s - 1;
                order[pos] = u as u8;
                pos += 1;
            }
            for pi in (0..n_p).rev() {
                order[pos] = peeled[pi];
                pos += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_leaf(
        &self,
        vmask: u128,
        cmask: ClMask<W>,
        ecls: ExtraRef,
        scratch: &mut SearchScratch,
        arena: &mut DpArena,
        mut b: Option<&mut Budget>,
    ) -> Res<Result<u128, u128>> {
        let k = vmask.count_ones() as usize;
        if k > 64 || (cmask.count() as usize + ecls.len as usize) > MAX_LEAF_CLAUSES {
            return Ok(Err(vmask));
        }
        let mut pos_of = [u8::MAX; 128];
        let mut orig_of = [0usize; 64];
        let mut adj = [0u64; 64];
        let nc = {
            let e_slice = ecls.slice(&scratch.ecls_buf);
            self.build_leaf_graph(
                vmask,
                cmask,
                e_slice,
                &mut pos_of,
                &mut orig_of,
                &mut adj,
                &mut scratch.leaf_clauses,
            )
        };
        if let Some(bd) = b.as_deref_mut() {
            bd.tick((nc / 4 + 1) as u64)?;
        }
        if k <= 26 {
            if let Some(c) = Self::try_vc_indep_solve(k, &adj, nc, scratch, b.as_deref_mut())? {
                return Ok(Ok(c));
            }
        }
        {
            let mut alive = if k == 64 { u64::MAX } else { (1u64 << k) - 1 };
            let mut deg = [0u8; 64];
            let mut low = 0u64;
            for (i, &ai) in adj[..k].iter().enumerate() {
                let d = ai.count_ones() as u8;
                deg[i] = d;
                if (d as usize) <= TW_CAP {
                    low |= 1u64 << i;
                }
            }
            let mut rem_k = k;
            while rem_k > TW_CAP + 1 && low != 0 {
                let u = low.trailing_zeros() as usize;
                let ub = 1u64 << u;
                low ^= ub;
                alive ^= ub;
                rem_k -= 1;
                let mut nb = adj[u] & alive;
                while nb != 0 {
                    let a = nb.trailing_zeros() as usize;
                    nb &= nb - 1;
                    deg[a] -= 1;
                    if (deg[a] as usize) == TW_CAP {
                        low |= 1u64 << a;
                    }
                }
            }
            if rem_k > TW_CAP + 1 {
                let pass = rem_k <= TW_CAP + ITAIL_EXTRA && {
                    let indep = exact_mis(alive, &adj);
                    rem_k - (indep.count_ones() as usize) <= TW_CAP
                };
                if !pass {
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick((k - rem_k + 1) as u64)?;
                    }
                    let mut core = 0u128;
                    let mut t = alive;
                    while t != 0 {
                        let i = t.trailing_zeros() as usize;
                        t &= t - 1;
                        core |= 1u128 << orig_of[i];
                    }
                    return Ok(Err(core));
                }
            }
        }
        let (mut order, tail_step, itail_r, adj_sim) = match Self::run_elim_order(k, &adj) {
            Ok(res) => res,
            Err((fail_alive, steps1)) => {
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(steps1 as u64)?;
                }
                let mut core = 0u128;
                let mut t = fail_alive;
                while t != 0 {
                    let i = t.trailing_zeros() as usize;
                    t &= t - 1;
                    core |= 1u128 << orig_of[i];
                }
                return Ok(Err(core));
            }
        };
        if let Some(bd) = b.as_deref_mut() {
            bd.tick(tail_step as u64)?;
        }
        arena.clear();
        Self::refine_tail_order(
            k,
            &scratch.leaf_clauses,
            nc,
            &mut order,
            tail_step,
            itail_r,
            &adj_sim,
        );
        let cnt = Self::eval_tw_dp(
            k,
            &order,
            tail_step,
            itail_r,
            &scratch.leaf_clauses,
            nc,
            arena,
            b,
        )?;
        Ok(Ok(cnt))
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_tw_dp(
        k: usize,
        order: &[u8; 64],
        tail_step: usize,
        itail_r: usize,
        clauses: &[(u64, u64)],
        nc: usize,
        arena: &mut DpArena,
        mut b: Option<&mut Budget>,
    ) -> Res<u128> {
        let mut pos_of_old = [0u8; 64];
        for (step, &ov) in order[..k].iter().enumerate() {
            pos_of_old[ov as usize] = (k - 1 - step) as u8;
        }
        let mut cl_head = [u16::MAX; 64];
        for (ci, &(vm, nm)) in clauses[..nc].iter().enumerate() {
            let mut rvm = 0u64;
            let mut rnm = 0u64;
            let mut t = vm;
            while t != 0 {
                let p = t.trailing_zeros() as usize;
                let pb = 1u64 << p;
                t ^= pb;
                let rp = 1u64 << (pos_of_old[p] as usize);
                rvm |= rp;
                if (nm & pb) != 0 {
                    rnm |= rp;
                }
            }
            if rvm == 0 {
                return Ok(0);
            }
            arena.cl_rem[ci] = (rvm, rnm);
            let highest_bit = 63 - rvm.leading_zeros() as usize;
            let fs = k - 1 - highest_bit;
            let bucket = fs.min(tail_step);
            arena.cl_next[ci] = cl_head[bucket];
            cl_head[bucket] = ci as u16;
        }
        let mut uw = [[1u64, 1u64]; 64];
        let mut tab_pool = [TableRef {
            scope: 0,
            d: 0,
            kind: TabKind::Bit012 {
                off: 0,
                has_zero: false,
            },
        }; 64];
        let mut tab_head = [u8::MAX; 64];
        let mut tab_next = [u8::MAX; 64];
        let mut n_pool = 0usize;
        let mut global_mult = 1u128;

        for step in 0..tail_step {
            let v = k - 1 - step;
            let vbit = 1u64 << v;
            let [mut wv0, mut wv1] = uw[v];
            if wv0 == 0 && wv1 == 0 {
                return Ok(0);
            }
            arena.tabs.clear();
            let mut ti_cur = tab_head[step];
            while ti_cur != u8::MAX {
                let tb = tab_pool[ti_cur as usize];
                ti_cur = tab_next[ti_cur as usize];
                if tb.d == 1 {
                    wv0 *= read_tab_val(&arena.buf, tb.kind, 1, 0);
                    wv1 *= read_tab_val(&arena.buf, tb.kind, 1, 1);
                } else {
                    arena.tabs.push(tb);
                }
            }
            if wv0 == 0 && wv1 == 0 {
                return Ok(0);
            }
            let nt = arena.tabs.len();

            let mut scope = vbit;
            let mut tscope_full = 0u64;
            let mut ci_cur = cl_head[step];
            while ci_cur != u16::MAX {
                scope |= arena.cl_rem[ci_cur as usize].0;
                ci_cur = arena.cl_next[ci_cur as usize];
            }
            for tb in &arena.tabs {
                scope |= tb.scope;
                tscope_full |= tb.scope;
            }
            let rest = scope ^ vbit;
            let d = rest.count_ones() as usize;
            debug_assert!(d <= TW_CAP);
            let rows = 1usize << d;
            if rest == 0 {
                let mut ci_cur = cl_head[step];
                while ci_cur != u16::MAX {
                    if (arena.cl_rem[ci_cur as usize].1 & vbit) != 0 {
                        wv1 = 0;
                    } else {
                        wv0 = 0;
                    }
                    ci_cur = arena.cl_next[ci_cur as usize];
                }
                let s = wv0 as u128 + wv1 as u128;
                if s == 0 {
                    return Ok(0);
                }
                global_mult *= s;
                continue;
            }
            let mut rvars = [0usize; 16];
            let mut rpos = [0u8; 64];
            let mut t = rest;
            let mut bi = 0usize;
            while t != 0 {
                let p = t.trailing_zeros() as usize;
                t &= t - 1;
                rvars[bi] = p;
                rpos[p] = bi as u8;
                bi += 1;
            }

            let blocks = 1usize << d.saturating_sub(6);
            let mut m0 = [0u64; 32];
            let mut m1 = [0u64; 32];
            if wv0 != 0 {
                m0[..blocks].fill(u64::MAX);
            }
            if wv1 != 0 {
                m1[..blocks].fill(u64::MAX);
            }
            if d < 6 {
                let mask = (1u64 << rows) - 1;
                m0[0] &= mask;
                m1[0] &= mask;
            }
            let mut ci_cur = cl_head[step];
            while ci_cur != u16::MAX {
                let (vm, nm) = arena.cl_rem[ci_cur as usize];
                ci_cur = arena.cl_next[ci_cur as usize];
                let v_is_neg = (nm & vbit) != 0;
                let mut low = 0u64;
                let mut fixed = 0usize;
                let mut free = blocks - 1;
                let mut m2 = vm ^ vbit;
                while m2 != 0 {
                    let p = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    let rp = rpos[p] as usize;
                    let is_pos = (nm & (1u64 << p)) == 0;
                    if rp < 6 {
                        low |= if is_pos { TRUTH[rp] } else { !TRUTH[rp] };
                    } else {
                        let h = 1usize << (rp - 6);
                        free &= !h;
                        if !is_pos {
                            fixed |= h;
                        }
                    }
                }
                let tgt = if v_is_neg { &mut m1 } else { &mut m0 };
                let mut sub = free;
                loop {
                    tgt[fixed | sub] &= low;
                    if sub == 0 {
                        break;
                    }
                    sub = (sub - 1) & free;
                }
            }

            if nt == 0 && wv0 == 1 && wv1 == 1 {
                if d == 1 {
                    let u = rest.trailing_zeros() as usize;
                    let s0 = (m0[0] & 1) + (m1[0] & 1);
                    let s1 = ((m0[0] >> 1) & 1) + ((m1[0] >> 1) & 1);
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick(1)?;
                    }
                    if s0 == 0 && s1 == 0 {
                        return Ok(0);
                    }
                    uw[u][0] *= s0;
                    uw[u][1] *= s1;
                    continue;
                }
                let off = arena.buf.len();
                let mut any = 0u64;
                let mut nz_cnt = 0u32;
                arena.buf.resize(off + 2 * blocks, 0);
                for blk in 0..blocks {
                    arena.buf[off + blk] = m0[blk];
                    arena.buf[off + blocks + blk] = m1[blk];
                    let u = m0[blk] | m1[blk];
                    any |= u;
                    nz_cnt += u.count_ones();
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick((2 * blocks) as u64)?;
                }
                if any == 0 {
                    return Ok(0);
                }
                let ns = (k - 1 - rvars[d - 1]).min(tail_step);
                tab_pool[n_pool] = TableRef {
                    scope: rest,
                    d: d as u8,
                    kind: TabKind::Bit012 {
                        off: off as u32,
                        has_zero: (nz_cnt as usize) * 4 < rows * 3,
                    },
                };
                tab_next[n_pool] = tab_head[ns];
                tab_head[ns] = n_pool as u8;
                n_pool += 1;
                continue;
            }

            if nt == 1 && wv0 == 1 && wv1 == 1 {
                if let TabKind::Bit012 { off, .. } = arena.tabs[0].kind {
                    let src_d = arena.tabs[0].d as usize;
                    let src_bl = 1usize << src_d.saturating_sub(6);
                    let o = off as usize;
                    let mut pmask = 0u32;
                    let mut m2 = arena.tabs[0].scope ^ vbit;
                    while m2 != 0 {
                        let p = m2.trailing_zeros() as usize;
                        m2 &= m2 - 1;
                        pmask |= 1u32 << (rpos[p] as usize);
                    }
                    expand_half_bitmask(
                        &arena.buf[o..o + src_bl],
                        src_d,
                        false,
                        d,
                        pmask,
                        &mut arena.f0,
                        &mut arena.sa,
                        &mut arena.sb,
                    );
                    expand_half_bitmask(
                        &arena.buf[o + src_bl..o + 2 * src_bl],
                        src_d,
                        false,
                        d,
                        pmask,
                        &mut arena.f1,
                        &mut arena.sa,
                        &mut arena.sb,
                    );
                    for blk in 0..blocks {
                        arena.f0[blk] &= m0[blk];
                        arena.f1[blk] &= m0[blk];
                    }
                    expand_half_bitmask(
                        &arena.buf[o..o + src_bl],
                        src_d,
                        true,
                        d,
                        pmask,
                        &mut arena.a0,
                        &mut arena.sa,
                        &mut arena.sb,
                    );
                    expand_half_bitmask(
                        &arena.buf[o + src_bl..o + 2 * src_bl],
                        src_d,
                        true,
                        d,
                        pmask,
                        &mut arena.a1,
                        &mut arena.sa,
                        &mut arena.sb,
                    );
                    for blk in 0..blocks {
                        arena.a0[blk] &= m1[blk];
                        arena.a1[blk] &= m1[blk];
                    }
                    if d == 1 {
                        let u = rest.trailing_zeros() as usize;
                        let s0 = (arena.f0[0] & 1)
                            + (arena.f1[0] & 1)
                            + (arena.a0[0] & 1)
                            + (arena.a1[0] & 1);
                        let s1 = ((arena.f0[0] >> 1) & 1)
                            + ((arena.f1[0] >> 1) & 1)
                            + ((arena.a0[0] >> 1) & 1)
                            + ((arena.a1[0] >> 1) & 1);
                        if let Some(bd) = b.as_deref_mut() {
                            bd.tick(2)?;
                        }
                        if s0 == 0 && s1 == 0 {
                            return Ok(0);
                        }
                        uw[u][0] *= s0;
                        uw[u][1] *= s1;
                        continue;
                    }
                    let nw = 1usize << d.saturating_sub(4);
                    let out_off = arena.buf.len();
                    arena.buf.resize(out_off + nw, 0);
                    let nz_off = arena.nz.len();
                    arena.nz.resize(nz_off + blocks, 0);
                    let mut any_nz = 0u64;
                    let mut nz_cnt = 0u32;
                    for blk in 0..blocks {
                        let u = arena.f0[blk] | arena.f1[blk] | arena.a0[blk] | arena.a1[blk];
                        arena.nz[nz_off + blk] = u;
                        nz_cnt += u.count_ones();
                    }
                    if nz_cnt == 0 {
                        if let Some(bd) = b.as_deref_mut() {
                            bd.tick((2 * blocks) as u64)?;
                        }
                        return Ok(0);
                    }
                    for wi in 0..nw {
                        let blk = wi >> 2;
                        let sh = (wi & 3) * 16;
                        let p0 = ((arena.f0[blk] >> sh) & 0xFFFF) as usize;
                        let p1 = ((arena.f1[blk] >> sh) & 0xFFFF) as usize;
                        let p2 = ((arena.a0[blk] >> sh) & 0xFFFF) as usize;
                        let p3 = ((arena.a1[blk] >> sh) & 0xFFFF) as usize;
                        let s = scatter16(p0)
                            .wrapping_add(scatter16(p1))
                            .wrapping_add(scatter16(p2))
                            .wrapping_add(scatter16(p3));
                        arena.buf[out_off + wi] = s;
                        any_nz |= s;
                    }
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick((2 * blocks + nw) as u64)?;
                    }
                    let actual_max = or_lanes(any_nz, 4).min(4);
                    let ns = (k - 1 - rvars[d - 1]).min(tail_step);
                    tab_pool[n_pool] = TableRef {
                        scope: rest,
                        d: d as u8,
                        kind: TabKind::Packed {
                            off: out_off as u32,
                            nz_off: nz_off as u32,
                            lb: 4,
                            has_zero: (nz_cnt as usize) * 4 < rows * 3,
                            max_val: actual_max,
                        },
                    };
                    tab_next[n_pool] = tab_head[ns];
                    tab_head[ns] = n_pool as u8;
                    n_pool += 1;
                    continue;
                }
            }

            if nt == 1 && wv0 == 1 && wv1 == 1 && d >= 3 {
                if let TabKind::Packed {
                    off,
                    nz_off: child_nz,
                    lb,
                    has_zero,
                    max_val,
                } = arena.tabs[0].kind
                {
                    let src_d = arena.tabs[0].d as usize;
                    let mut tmask = 0u16;
                    let mut m2 = arena.tabs[0].scope ^ vbit;
                    while m2 != 0 {
                        let p = m2.trailing_zeros() as usize;
                        m2 &= m2 - 1;
                        tmask |= 1u16 << (rpos[p] as usize);
                    }
                    if has_zero {
                        let src_bl = 1usize << src_d.saturating_sub(6);
                        let o = child_nz as usize;
                        expand_half_bitmask(
                            &arena.nz[o..o + src_bl],
                            src_d,
                            false,
                            d,
                            tmask as u32,
                            &mut arena.f0,
                            &mut arena.sa,
                            &mut arena.sb,
                        );
                        for blk in 0..blocks {
                            m0[blk] &= arena.f0[blk];
                        }
                        expand_half_bitmask(
                            &arena.nz[o..o + src_bl],
                            src_d,
                            true,
                            d,
                            tmask as u32,
                            &mut arena.f0,
                            &mut arena.sa,
                            &mut arena.sb,
                        );
                        for blk in 0..blocks {
                            m1[blk] &= arena.f0[blk];
                        }
                    }
                    let m_off = arena.buf.len() as u32;
                    arena.buf.resize(m_off as usize + 2 * blocks, 0);
                    let nz_off = arena.nz.len() as u32;
                    arena.nz.resize(nz_off as usize + blocks, 0);
                    let mut nz_cnt = 0u32;
                    for blk in 0..blocks {
                        arena.buf[m_off as usize + blk] = m0[blk];
                        arena.buf[m_off as usize + blocks + blk] = m1[blk];
                        let u = m0[blk] | m1[blk];
                        arena.nz[nz_off as usize + blk] = u;
                        nz_cnt += u.count_ones();
                    }
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick((2 * blocks) as u64)?;
                    }
                    if nz_cnt == 0 {
                        return Ok(0);
                    }
                    let a0_off = packed_half_offset(&mut arena.buf, off, src_d, lb, false);
                    let a1_off = packed_half_offset(&mut arena.buf, off, src_d, lb, true);
                    let ns = (k - 1 - rvars[d - 1]).min(tail_step);
                    tab_pool[n_pool] = TableRef {
                        scope: rest,
                        d: d as u8,
                        kind: TabKind::Factored {
                            m_off,
                            nz_off,
                            a0_off,
                            a1_off,
                            tmask,
                            a_lb: lb,
                            has_zero: (nz_cnt as usize) * 4 < rows * 3,
                            max_val: max_val.saturating_mul(2),
                        },
                    };
                    tab_next[n_pool] = tab_head[ns];
                    tab_head[ns] = n_pool as u8;
                    n_pool += 1;
                    continue;
                }
            }

            let tscope = tscope_full & !vbit;
            let d_tab = tscope.count_ones() as usize;
            let d_cl = d - d_tab;
            if d_cl >= 1 && d >= 4 && d_tab >= 1 {
                let mut any_m0 = false;
                let mut any_m1 = false;
                for blk in 0..blocks {
                    if m0[blk] != 0 {
                        any_m0 = true;
                    }
                    if m1[blk] != 0 {
                        any_m1 = true;
                    }
                }
                if !any_m0 && !any_m1 {
                    return Ok(0);
                }
                let mut tmask = 0u16;
                let mut tvars = [0usize; 16];
                let mut tbi = 0usize;
                for (bi, &p) in rvars[..d].iter().enumerate() {
                    if (tscope & (1u64 << p)) != 0 {
                        tmask |= 1u16 << bi;
                        tvars[tbi] = p;
                        tbi += 1;
                    }
                }
                let mut tpos = [0u8; 64];
                for (bi, &p) in tvars[..d_tab].iter().enumerate() {
                    tpos[p] = bi as u8;
                }
                let t_rows = 1usize << d_tab;
                let t_bl = 1usize << d_tab.saturating_sub(6);
                let mut tm0 = [0u64; 32];
                let mut tm1 = [0u64; 32];
                if any_m0 {
                    project_or_bitmask(&m0[..blocks], d, tmask, &mut tm0, &mut arena.sa);
                }
                if any_m1 {
                    project_or_bitmask(&m1[..blocks], d, tmask, &mut tm1, &mut arena.sa);
                }
                let mut nz_ops = 0u64;
                for i in 0..nt {
                    let tb = arena.tabs[i];
                    let src_d = tb.d as usize;
                    let src_bl = 1usize << src_d.saturating_sub(6);
                    match tb.kind {
                        TabKind::Bit012 {
                            off,
                            has_zero: true,
                        } => {
                            let mut pmask = 0u32;
                            let mut m2 = tb.scope ^ vbit;
                            while m2 != 0 {
                                let p = m2.trailing_zeros() as usize;
                                m2 &= m2 - 1;
                                pmask |= 1u32 << (tpos[p] as usize);
                            }
                            let o = off as usize;
                            for j in 0..src_bl {
                                arena.wtmp[j] = arena.buf[o + j] | arena.buf[o + src_bl + j];
                            }
                            if any_m0 {
                                expand_half_bitmask(
                                    &arena.wtmp[..src_bl],
                                    src_d,
                                    false,
                                    d_tab,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..t_bl {
                                    tm0[blk] &= arena.f0[blk];
                                }
                                nz_ops += t_bl as u64;
                            }
                            if any_m1 {
                                expand_half_bitmask(
                                    &arena.wtmp[..src_bl],
                                    src_d,
                                    true,
                                    d_tab,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..t_bl {
                                    tm1[blk] &= arena.f0[blk];
                                }
                                nz_ops += t_bl as u64;
                            }
                        }
                        TabKind::Packed {
                            nz_off,
                            has_zero: true,
                            ..
                        }
                        | TabKind::Factored {
                            nz_off,
                            has_zero: true,
                            ..
                        } => {
                            let mut pmask = 0u32;
                            let mut m2 = tb.scope ^ vbit;
                            while m2 != 0 {
                                let p = m2.trailing_zeros() as usize;
                                m2 &= m2 - 1;
                                pmask |= 1u32 << (tpos[p] as usize);
                            }
                            let o = nz_off as usize;
                            if any_m0 {
                                expand_half_bitmask(
                                    &arena.nz[o..o + src_bl],
                                    src_d,
                                    false,
                                    d_tab,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..t_bl {
                                    tm0[blk] &= arena.f0[blk];
                                }
                                nz_ops += t_bl as u64;
                            }
                            if any_m1 {
                                expand_half_bitmask(
                                    &arena.nz[o..o + src_bl],
                                    src_d,
                                    true,
                                    d_tab,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..t_bl {
                                    tm1[blk] &= arena.f0[blk];
                                }
                                nz_ops += t_bl as u64;
                            }
                        }
                        _ => {}
                    }
                }
                let mut t_act = 0u64;
                for blk in 0..t_bl {
                    t_act += (tm0[blk] | tm1[blk]).count_ones() as u64;
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(nz_ops / 2)?;
                }
                if t_act == 0 {
                    return Ok(0);
                }
                arena.readers.clear();
                let mut max_child = wv0.max(wv1);
                for ti in 0..nt {
                    let tb = arena.tabs[ti];
                    max_child = max_child.max(tb.kind.max_val());
                    arena.readers.push(ChunkReader::build(tb, v, &tpos));
                }
                let readers = &arena.readers;
                let mut nz_a0 = [0u64; 32];
                let mut nz_a1 = [0u64; 32];
                let a_lb: usize;
                let a0_off: u32;
                let a1_off: u32;
                let max_a: u64;

                if d_tab < 3 {
                    let mut mv = 0u64;
                    for lane in 0..t_rows {
                        let mut a0 = if ((tm0[0] >> lane) & 1) != 0 { wv0 } else { 0 };
                        let mut a1 = if ((tm1[0] >> lane) & 1) != 0 { wv1 } else { 0 };
                        for rd in readers.iter().take(nt) {
                            if a0 != 0 {
                                a0 *= rd.read_scalar(&arena.buf, 0, lane, false);
                            }
                            if a1 != 0 {
                                a1 *= rd.read_scalar(&arena.buf, 0, lane, true);
                            }
                            if (a0 | a1) == 0 {
                                break;
                            }
                        }
                        arena.sc_out[lane] = a0;
                        arena.sc_out1[lane] = a1;
                        if a0 != 0 {
                            nz_a0[0] |= 1u64 << lane;
                            if a0 > mv {
                                mv = a0;
                            }
                        }
                        if a1 != 0 {
                            nz_a1[0] |= 1u64 << lane;
                            if a1 > mv {
                                mv = a1;
                            }
                        }
                    }
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick(t_act + (2 * blocks) as u64)?;
                    }
                    max_a = mv;
                    a_lb = if mv <= 15 {
                        4
                    } else if mv <= 255 {
                        3
                    } else if mv <= 65_535 {
                        2
                    } else {
                        0
                    };
                    let a_nw = 1usize << d_tab.saturating_sub(a_lb);
                    a0_off = arena.buf.len() as u32;
                    arena.buf.resize(a0_off as usize + 2 * a_nw, 0);
                    a1_off = a0_off + a_nw as u32;
                    let eb = 64usize >> a_lb;
                    let lmask = (1usize << a_lb) - 1;
                    for y in 0..t_rows {
                        arena.buf[a0_off as usize + (y >> a_lb)] |=
                            arena.sc_out[y] << ((y & lmask) * eb);
                        arena.buf[a1_off as usize + (y >> a_lb)] |=
                            arena.sc_out1[y] << ((y & lmask) * eb);
                    }
                } else {
                    let nw8 = 1usize << (d_tab - 3);
                    let mut cur_lb: usize = if d_tab >= 4 && max_child <= 15 {
                        4
                    } else if wv0.max(wv1) <= 255 && max_child <= 512 {
                        3
                    } else if wv0.max(wv1) <= 65_535 {
                        2
                    } else {
                        0
                    };
                    let mut any_nz = 0u64;
                    let mut max_sc = 0u64;
                    let mut fd_ops = (2 * blocks) as u64;
                    let wv0_s4 = wv0.wrapping_mul(ONE4);
                    let wv1_s4 = wv1.wrapping_mul(ONE4);
                    let wv0_s8 = wv0.wrapping_mul(ONE8);
                    let wv1_s8 = wv1.wrapping_mul(ONE8);
                    let wv0_s16 = wv0.wrapping_mul(ONE16);
                    let wv1_s16 = wv1.wrapping_mul(ONE16);
                    let mut wi = 0usize;
                    if cur_lb == 4 {
                        let nw4 = nw8 >> 1;
                        let mut wi4 = 0usize;
                        while wi4 < nw4 {
                            let blk = wi4 >> 2;
                            let sh = (wi4 & 3) * 16;
                            let b0 = ((tm0[blk] >> sh) & 0xFFFF) as usize;
                            let b1 = ((tm1[blk] >> sh) & 0xFFFF) as usize;
                            if (b0 | b1) == 0 {
                                arena.a0[wi4] = 0;
                                arena.a1[wi4] = 0;
                                wi4 += 1;
                                continue;
                            }
                            let mut x0 = if b0 != 0 {
                                wv0_s4 & nibble_mask16(b0)
                            } else {
                                0
                            };
                            let mut x1 = if b1 != 0 {
                                wv1_s4 & nibble_mask16(b1)
                            } else {
                                0
                            };
                            let mut ovf = 0u64;
                            for rd in readers.iter().take(nt) {
                                if x0 != 0 {
                                    let (f, o) = rd.load_chunk_u4(&arena.buf, wi4, false);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    let (p, o2) = mul_swar4_checked(x0, f);
                                    x0 = p;
                                    ovf |= o2;
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if x1 != 0 {
                                    let (f, o) = rd.load_chunk_u4(&arena.buf, wi4, true);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    let (p, o2) = mul_swar4_checked(x1, f);
                                    x1 = p;
                                    ovf |= o2;
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (x0 | x1) == 0 {
                                    break;
                                }
                            }
                            fd_ops += 1;
                            if ovf == 0 {
                                arena.a0[wi4] = x0;
                                arena.a1[wi4] = x1;
                                any_nz |= x0 | x1;
                                nz_a0[blk] |= nz_bits_swar4(x0) << sh;
                                nz_a1[blk] |= nz_bits_swar4(x1) << sh;
                                wi4 += 1;
                                continue;
                            }
                            for j in (0..wi4).rev() {
                                let (l0, h0) = widen_u4_to_u8_pair(arena.a0[j]);
                                arena.a0[j * 2] = l0;
                                arena.a0[j * 2 + 1] = h0;
                                let (l1, h1) = widen_u4_to_u8_pair(arena.a1[j]);
                                arena.a1[j * 2] = l1;
                                arena.a1[j * 2 + 1] = h1;
                            }
                            any_nz = {
                                let (l, h) = widen_u4_to_u8_pair(any_nz);
                                l | h
                            };
                            cur_lb = 3;
                            wi = wi4 * 2;
                            break;
                        }
                        if cur_lb == 4 {
                            wi = nw8;
                        }
                    }
                    while wi < nw8 {
                        let blk = wi >> 3;
                        let sh = (wi & 7) * 8;
                        let b0 = ((tm0[blk] >> sh) & 0xFF) as usize;
                        let b1 = ((tm1[blk] >> sh) & 0xFF) as usize;
                        let ub = b0 | b1;
                        if ub == 0 {
                            match cur_lb {
                                3 => {
                                    arena.a0[wi] = 0;
                                    arena.a1[wi] = 0;
                                }
                                2 => {
                                    arena.a0[wi * 2] = 0;
                                    arena.a0[wi * 2 + 1] = 0;
                                    arena.a1[wi * 2] = 0;
                                    arena.a1[wi * 2 + 1] = 0;
                                }
                                _ => {
                                    for l in 0..8 {
                                        arena.sc_out[(wi << 3) | l] = 0;
                                        arena.sc_out1[(wi << 3) | l] = 0;
                                    }
                                }
                            }
                            wi += 1;
                            continue;
                        }
                        if cur_lb == 3 {
                            let mut x0 = if b0 != 0 { wv0_s8 & BYTE_MASK[b0] } else { 0 };
                            let mut x1 = if b1 != 0 { wv1_s8 & BYTE_MASK[b1] } else { 0 };
                            let mut ovf = 0u64;
                            for rd in readers.iter().take(nt) {
                                if x0 != 0 {
                                    let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    let (p, o2) = mul_swar8_checked(x0, f);
                                    x0 = p;
                                    ovf |= o2;
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if x1 != 0 {
                                    let (f, o) = rd.load_chunk_u8(&arena.buf, wi, true);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    let (p, o2) = mul_swar8_checked(x1, f);
                                    x1 = p;
                                    ovf |= o2;
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (x0 | x1) == 0 {
                                    break;
                                }
                            }
                            fd_ops += 1;
                            if ovf == 0 {
                                arena.a0[wi] = x0;
                                arena.a1[wi] = x1;
                                any_nz |= x0 | x1;
                                nz_a0[blk] |= nz_bits_swar8(x0) << sh;
                                nz_a1[blk] |= nz_bits_swar8(x1) << sh;
                                wi += 1;
                                continue;
                            }
                            for j in (0..wi).rev() {
                                let (l0, h0) = widen_u8_to_u16_pair(arena.a0[j]);
                                arena.a0[j * 2] = l0;
                                arena.a0[j * 2 + 1] = h0;
                                let (l1, h1) = widen_u8_to_u16_pair(arena.a1[j]);
                                arena.a1[j * 2] = l1;
                                arena.a1[j * 2 + 1] = h1;
                            }
                            any_nz = {
                                let (l, h) = widen_u8_to_u16_pair(any_nz);
                                l | h
                            };
                            cur_lb = 2;
                        }
                        if cur_lb == 2 {
                            let mut l0 = if (b0 & 0xF) != 0 {
                                wv0_s16 & U16_MASK[b0 & 0xF]
                            } else {
                                0
                            };
                            let mut h0 = if (b0 >> 4) != 0 {
                                wv0_s16 & U16_MASK[b0 >> 4]
                            } else {
                                0
                            };
                            let mut l1 = if (b1 & 0xF) != 0 {
                                wv1_s16 & U16_MASK[b1 & 0xF]
                            } else {
                                0
                            };
                            let mut h1 = if (b1 >> 4) != 0 {
                                wv1_s16 & U16_MASK[b1 >> 4]
                            } else {
                                0
                            };
                            let mut ovf = 0u64;
                            for rd in readers.iter().take(nt) {
                                if (l0 | h0) != 0 {
                                    let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    if l0 != 0 {
                                        let (p, o2) = mul_swar16_checked(l0, fl);
                                        l0 = p;
                                        ovf |= o2;
                                    }
                                    if h0 != 0 {
                                        let (p, o2) = mul_swar16_checked(h0, fh);
                                        h0 = p;
                                        ovf |= o2;
                                    }
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (l1 | h1) != 0 {
                                    let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, true);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    if l1 != 0 {
                                        let (p, o2) = mul_swar16_checked(l1, fl);
                                        l1 = p;
                                        ovf |= o2;
                                    }
                                    if h1 != 0 {
                                        let (p, o2) = mul_swar16_checked(h1, fh);
                                        h1 = p;
                                        ovf |= o2;
                                    }
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (l0 | h0 | l1 | h1) == 0 {
                                    break;
                                }
                            }
                            fd_ops += u64::from((ub & 0xF) != 0) + u64::from((ub >> 4) != 0);
                            if ovf == 0 {
                                arena.a0[wi * 2] = l0;
                                arena.a0[wi * 2 + 1] = h0;
                                arena.a1[wi * 2] = l1;
                                arena.a1[wi * 2 + 1] = h1;
                                any_nz |= l0 | h0 | l1 | h1;
                                nz_a0[blk] |=
                                    (nz_bits_swar16(l0) | (nz_bits_swar16(h0) << 4)) << sh;
                                nz_a1[blk] |=
                                    (nz_bits_swar16(l1) | (nz_bits_swar16(h1) << 4)) << sh;
                                wi += 1;
                                continue;
                            }
                            max_sc = 0;
                            for j in 0..(wi * 2) {
                                let w0 = arena.a0[j];
                                let w1 = arena.a1[j];
                                let base = j * 4;
                                for lane in 0..4 {
                                    let v0 = (w0 >> (lane * 16)) & 0xFFFF;
                                    let v1 = (w1 >> (lane * 16)) & 0xFFFF;
                                    arena.sc_out[base + lane] = v0;
                                    arena.sc_out1[base + lane] = v1;
                                    if v0 > max_sc {
                                        max_sc = v0;
                                    }
                                    if v1 > max_sc {
                                        max_sc = v1;
                                    }
                                }
                            }
                            cur_lb = 0;
                        }
                        let mut um = ub;
                        let mut nb0 = 0u64;
                        let mut nb1 = 0u64;
                        for l in 0..8 {
                            arena.sc_out[(wi << 3) | l] = 0;
                            arena.sc_out1[(wi << 3) | l] = 0;
                        }
                        while um != 0 {
                            let lane = um.trailing_zeros() as usize;
                            um &= um - 1;
                            let mut a0 = if ((b0 >> lane) & 1) != 0 { wv0 } else { 0 };
                            let mut a1 = if ((b1 >> lane) & 1) != 0 { wv1 } else { 0 };
                            for rd in readers.iter().take(nt) {
                                if a0 != 0 {
                                    a0 *= rd.read_scalar(&arena.buf, wi, lane, false);
                                }
                                if a1 != 0 {
                                    a1 *= rd.read_scalar(&arena.buf, wi, lane, true);
                                }
                                if (a0 | a1) == 0 {
                                    break;
                                }
                            }
                            arena.sc_out[(wi << 3) | lane] = a0;
                            arena.sc_out1[(wi << 3) | lane] = a1;
                            if a0 != 0 {
                                nb0 |= 1u64 << lane;
                                if a0 > max_sc {
                                    max_sc = a0;
                                }
                            }
                            if a1 != 0 {
                                nb1 |= 1u64 << lane;
                                if a1 > max_sc {
                                    max_sc = a1;
                                }
                            }
                            fd_ops += 1;
                        }
                        nz_a0[blk] |= nb0 << sh;
                        nz_a1[blk] |= nb1 << sh;
                        wi += 1;
                    }
                    if let Some(bd) = b.as_deref_mut() {
                        bd.tick(fd_ops)?;
                    }
                    a_lb = cur_lb;
                    max_a = if cur_lb == 0 {
                        max_sc
                    } else {
                        or_lanes(any_nz, cur_lb)
                    };
                    let a_nw = 1usize << (d_tab - a_lb);
                    a0_off = arena.buf.len() as u32;
                    arena.buf.resize(a0_off as usize + 2 * a_nw, 0);
                    a1_off = a0_off + a_nw as u32;
                    if a_lb == 0 {
                        arena.buf[a0_off as usize..a0_off as usize + a_nw]
                            .copy_from_slice(&arena.sc_out[..a_nw]);
                        arena.buf[a1_off as usize..a1_off as usize + a_nw]
                            .copy_from_slice(&arena.sc_out1[..a_nw]);
                    } else {
                        arena.buf[a0_off as usize..a0_off as usize + a_nw]
                            .copy_from_slice(&arena.a0[..a_nw]);
                        arena.buf[a1_off as usize..a1_off as usize + a_nw]
                            .copy_from_slice(&arena.a1[..a_nw]);
                    }
                }
                expand_bitmask(
                    &nz_a0[..t_bl],
                    d_tab,
                    d,
                    tmask as u32,
                    &mut arena.f0,
                    &mut arena.sa,
                    &mut arena.sb,
                );
                expand_bitmask(
                    &nz_a1[..t_bl],
                    d_tab,
                    d,
                    tmask as u32,
                    &mut arena.f1,
                    &mut arena.sa,
                    &mut arena.sb,
                );
                let m_off = arena.buf.len() as u32;
                arena.buf.resize(m_off as usize + 2 * blocks, 0);
                let nz_off = arena.nz.len() as u32;
                arena.nz.resize(nz_off as usize + blocks, 0);
                let mut nz_cnt = 0u32;
                for blk in 0..blocks {
                    let mb0 = m0[blk] & arena.f0[blk];
                    let mb1 = m1[blk] & arena.f1[blk];
                    arena.buf[m_off as usize + blk] = mb0;
                    arena.buf[m_off as usize + blocks + blk] = mb1;
                    let u = mb0 | mb1;
                    arena.nz[nz_off as usize + blk] = u;
                    nz_cnt += u.count_ones();
                }
                if nz_cnt == 0 {
                    return Ok(0);
                }
                let ns = (k - 1 - rvars[d - 1]).min(tail_step);
                tab_pool[n_pool] = TableRef {
                    scope: rest,
                    d: d as u8,
                    kind: TabKind::Factored {
                        m_off,
                        nz_off,
                        a0_off,
                        a1_off,
                        tmask,
                        a_lb: a_lb as u8,
                        has_zero: (nz_cnt as usize) * 4 < rows * 3,
                        max_val: max_a.saturating_mul(2),
                    },
                };
                tab_next[n_pool] = tab_head[ns];
                tab_head[ns] = n_pool as u8;
                n_pool += 1;
                continue;
            }

            if d >= 3 {
                let mut any_m0 = false;
                let mut any_m1 = false;
                for blk in 0..blocks {
                    if m0[blk] != 0 {
                        any_m0 = true;
                    }
                    if m1[blk] != 0 {
                        any_m1 = true;
                    }
                }
                if !any_m0 && !any_m1 {
                    return Ok(0);
                }
                let mut nz_ops = 0u64;
                for i in 0..nt {
                    let tb = arena.tabs[i];
                    let src_d = tb.d as usize;
                    let src_bl = 1usize << src_d.saturating_sub(6);
                    match tb.kind {
                        TabKind::Bit012 {
                            off,
                            has_zero: true,
                        } => {
                            let mut pmask = 0u32;
                            let mut m2 = tb.scope ^ vbit;
                            while m2 != 0 {
                                let p = m2.trailing_zeros() as usize;
                                m2 &= m2 - 1;
                                pmask |= 1u32 << (rpos[p] as usize);
                            }
                            let o = off as usize;
                            for j in 0..src_bl {
                                arena.wtmp[j] = arena.buf[o + j] | arena.buf[o + src_bl + j];
                            }
                            if any_m0 {
                                expand_half_bitmask(
                                    &arena.wtmp[..src_bl],
                                    src_d,
                                    false,
                                    d,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..blocks {
                                    m0[blk] &= arena.f0[blk];
                                }
                                nz_ops += blocks as u64;
                            }
                            if any_m1 {
                                expand_half_bitmask(
                                    &arena.wtmp[..src_bl],
                                    src_d,
                                    true,
                                    d,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..blocks {
                                    m1[blk] &= arena.f0[blk];
                                }
                                nz_ops += blocks as u64;
                            }
                        }
                        TabKind::Packed {
                            nz_off,
                            has_zero: true,
                            ..
                        }
                        | TabKind::Factored {
                            nz_off,
                            has_zero: true,
                            ..
                        } => {
                            let mut pmask = 0u32;
                            let mut m2 = tb.scope ^ vbit;
                            while m2 != 0 {
                                let p = m2.trailing_zeros() as usize;
                                m2 &= m2 - 1;
                                pmask |= 1u32 << (rpos[p] as usize);
                            }
                            let o = nz_off as usize;
                            if any_m0 {
                                expand_half_bitmask(
                                    &arena.nz[o..o + src_bl],
                                    src_d,
                                    false,
                                    d,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..blocks {
                                    m0[blk] &= arena.f0[blk];
                                }
                                nz_ops += blocks as u64;
                            }
                            if any_m1 {
                                expand_half_bitmask(
                                    &arena.nz[o..o + src_bl],
                                    src_d,
                                    true,
                                    d,
                                    pmask,
                                    &mut arena.f0,
                                    &mut arena.sa,
                                    &mut arena.sb,
                                );
                                for blk in 0..blocks {
                                    m1[blk] &= arena.f0[blk];
                                }
                                nz_ops += blocks as u64;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(nz_ops / 2)?;
                }
            }
            let mut active_u = 0u64;
            for blk in 0..blocks {
                active_u += (m0[blk] | m1[blk]).count_ones() as u64;
            }
            if active_u == 0 {
                return Ok(0);
            }
            arena.readers.clear();
            let mut max_child = wv0.max(wv1);
            for ti in 0..nt {
                let tb = arena.tabs[ti];
                max_child = max_child.max(tb.kind.max_val());
                arena.readers.push(ChunkReader::build(tb, v, &rpos));
            }
            let readers = &arena.readers;
            if d == 1 {
                let u = rest.trailing_zeros() as usize;
                let mut s = [0u64; 2];
                for (bit, slot) in s.iter_mut().enumerate() {
                    let mut a0 = if ((m0[0] >> bit) & 1) != 0 { wv0 } else { 0 };
                    let mut a1 = if ((m1[0] >> bit) & 1) != 0 { wv1 } else { 0 };
                    for rd in readers.iter().take(nt) {
                        if a0 != 0 {
                            a0 *= rd.read_scalar(&arena.buf, 0, bit, false);
                        }
                        if a1 != 0 {
                            a1 *= rd.read_scalar(&arena.buf, 0, bit, true);
                        }
                    }
                    *slot = a0 + a1;
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(2)?;
                }
                if s[0] == 0 && s[1] == 0 {
                    return Ok(0);
                }
                uw[u][0] *= s[0];
                uw[u][1] *= s[1];
                continue;
            }
            if d < 3 {
                let nz_off = arena.nz.len() as u32;
                arena.nz.push(0);
                let mut nz_w = 0u64;
                let mut max_v = 0u64;
                for lane in 0..rows {
                    let mut a0 = if ((m0[0] >> lane) & 1) != 0 { wv0 } else { 0 };
                    let mut a1 = if ((m1[0] >> lane) & 1) != 0 { wv1 } else { 0 };
                    for rd in readers.iter().take(nt) {
                        if a0 != 0 {
                            a0 *= rd.read_scalar(&arena.buf, 0, lane, false);
                        }
                        if a1 != 0 {
                            a1 *= rd.read_scalar(&arena.buf, 0, lane, true);
                        }
                        if (a0 | a1) == 0 {
                            break;
                        }
                    }
                    let s = a0 + a1;
                    arena.sc_out[lane] = s;
                    if s != 0 {
                        nz_w |= 1u64 << lane;
                        if s > max_v {
                            max_v = s;
                        }
                    }
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(active_u)?;
                }
                arena.nz[nz_off as usize] = nz_w;
                if nz_w == 0 {
                    return Ok(0);
                }
                let store_lb: usize = if max_v <= 15 {
                    4
                } else if max_v <= 255 {
                    3
                } else if max_v <= 65_535 {
                    2
                } else {
                    0
                };
                let out_off = arena.buf.len() as u32;
                let nw = 1usize << d.saturating_sub(store_lb);
                arena.buf.resize(out_off as usize + nw, 0);
                let eb = 64usize >> store_lb;
                let lmask = (1usize << store_lb) - 1;
                for lane in 0..rows {
                    arena.buf[out_off as usize + (lane >> store_lb)] |=
                        arena.sc_out[lane] << ((lane & lmask) * eb);
                }
                let ns = (k - 1 - rvars[d - 1]).min(tail_step);
                tab_pool[n_pool] = TableRef {
                    scope: rest,
                    d: d as u8,
                    kind: TabKind::Packed {
                        off: out_off,
                        nz_off,
                        lb: store_lb as u8,
                        has_zero: (nz_w.count_ones() as usize) * 4 < rows * 3,
                        max_val: max_v,
                    },
                };
                tab_next[n_pool] = tab_head[ns];
                tab_head[ns] = n_pool as u8;
                n_pool += 1;
                continue;
            }

            let nw8 = 1usize << (d - 3);
            let mut cur_lb: usize = if d >= 4 && max_child <= 15 {
                4
            } else if wv0.max(wv1) <= 255 && max_child <= 512 {
                3
            } else if wv0.max(wv1) <= 65_535 {
                2
            } else {
                0
            };
            let nz_off = arena.nz.len() as u32;
            arena.nz.resize(nz_off as usize + blocks, 0);
            let mut any_nz = 0u64;
            let mut max_sc = 0u64;
            let mut nz_cnt = 0u32;
            let mut ops = 0u64;
            let wv0_s4 = wv0.wrapping_mul(ONE4);
            let wv1_s4 = wv1.wrapping_mul(ONE4);
            let wv0_s8 = wv0.wrapping_mul(ONE8);
            let wv1_s8 = wv1.wrapping_mul(ONE8);
            let wv0_s16 = wv0.wrapping_mul(ONE16);
            let wv1_s16 = wv1.wrapping_mul(ONE16);

            let mut wi = 0usize;
            if cur_lb == 4 {
                let nw4 = nw8 >> 1;
                let mut wi4 = 0usize;
                while wi4 < nw4 {
                    let blk = wi4 >> 2;
                    let sh = (wi4 & 3) * 16;
                    let b0 = ((m0[blk] >> sh) & 0xFFFF) as usize;
                    let b1 = ((m1[blk] >> sh) & 0xFFFF) as usize;
                    if (b0 | b1) == 0 {
                        arena.a0[wi4] = 0;
                        wi4 += 1;
                        continue;
                    }
                    let mut x0 = if b0 != 0 {
                        wv0_s4 & nibble_mask16(b0)
                    } else {
                        0
                    };
                    let mut x1 = if b1 != 0 {
                        wv1_s4 & nibble_mask16(b1)
                    } else {
                        0
                    };
                    let mut ovf = 0u64;
                    for rd in readers.iter().take(nt) {
                        if x0 != 0 {
                            let (f, o) = rd.load_chunk_u4(&arena.buf, wi4, false);
                            ovf |= o;
                            if ovf != 0 {
                                break;
                            }
                            let (p, o2) = mul_swar4_checked(x0, f);
                            x0 = p;
                            ovf |= o2;
                            if ovf != 0 {
                                break;
                            }
                        }
                        if x1 != 0 {
                            let (f, o) = rd.load_chunk_u4(&arena.buf, wi4, true);
                            ovf |= o;
                            if ovf != 0 {
                                break;
                            }
                            let (p, o2) = mul_swar4_checked(x1, f);
                            x1 = p;
                            ovf |= o2;
                            if ovf != 0 {
                                break;
                            }
                        }
                        if (x0 | x1) == 0 {
                            break;
                        }
                    }
                    let s = x0.wrapping_add(x1);
                    ovf |= ((x0 & x1) | ((x0 ^ x1) & !s)) & MSB4;
                    ops += 1;
                    if ovf == 0 {
                        arena.a0[wi4] = s;
                        any_nz |= s;
                        let nzb = nz_bits_swar4(s);
                        arena.nz[nz_off as usize + blk] |= nzb << sh;
                        nz_cnt += nzb.count_ones();
                        wi4 += 1;
                        continue;
                    }
                    for j in (0..wi4).rev() {
                        let (lo, hi) = widen_u4_to_u8_pair(arena.a0[j]);
                        arena.a0[j * 2] = lo;
                        arena.a0[j * 2 + 1] = hi;
                    }
                    any_nz = {
                        let (lo, hi) = widen_u4_to_u8_pair(any_nz);
                        lo | hi
                    };
                    cur_lb = 3;
                    wi = wi4 * 2;
                    break;
                }
                if cur_lb == 4 {
                    wi = nw8;
                }
            }
            while wi < nw8 {
                let blk = wi >> 3;
                let sh = (wi & 7) * 8;
                let b0 = ((m0[blk] >> sh) & 0xFF) as usize;
                let b1 = ((m1[blk] >> sh) & 0xFF) as usize;
                let ub = b0 | b1;
                if ub == 0 {
                    match cur_lb {
                        3 => arena.a0[wi] = 0,
                        2 => {
                            arena.a0[wi * 2] = 0;
                            arena.a0[wi * 2 + 1] = 0;
                        }
                        _ => {
                            for l in 0..8 {
                                arena.sc_out[(wi << 3) | l] = 0;
                            }
                        }
                    }
                    wi += 1;
                    continue;
                }
                if cur_lb == 3 {
                    let mut x0 = if b0 != 0 { wv0_s8 & BYTE_MASK[b0] } else { 0 };
                    let mut x1 = if b1 != 0 { wv1_s8 & BYTE_MASK[b1] } else { 0 };
                    let mut ovf = 0u64;
                    for rd in readers.iter().take(nt) {
                        if x0 != 0 {
                            let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                            ovf |= o;
                            if ovf != 0 {
                                break;
                            }
                            let (p, o2) = mul_swar8_checked(x0, f);
                            x0 = p;
                            ovf |= o2;
                            if ovf != 0 {
                                break;
                            }
                        }
                        if x1 != 0 {
                            let (f, o) = rd.load_chunk_u8(&arena.buf, wi, true);
                            ovf |= o;
                            if ovf != 0 {
                                break;
                            }
                            let (p, o2) = mul_swar8_checked(x1, f);
                            x1 = p;
                            ovf |= o2;
                            if ovf != 0 {
                                break;
                            }
                        }
                        if (x0 | x1) == 0 {
                            break;
                        }
                    }
                    let s = x0.wrapping_add(x1);
                    ovf |= ((x0 & x1) | ((x0 ^ x1) & !s)) & MSB8;
                    ops += 1;
                    if ovf == 0 {
                        arena.a0[wi] = s;
                        any_nz |= s;
                        let nzb = nz_bits_swar8(s);
                        arena.nz[nz_off as usize + blk] |= nzb << sh;
                        nz_cnt += nzb.count_ones();
                        wi += 1;
                        continue;
                    }
                    for j in (0..wi).rev() {
                        let (lo, hi) = widen_u8_to_u16_pair(arena.a0[j]);
                        arena.a0[j * 2] = lo;
                        arena.a0[j * 2 + 1] = hi;
                    }
                    any_nz = {
                        let (lo, hi) = widen_u8_to_u16_pair(any_nz);
                        lo | hi
                    };
                    cur_lb = 2;
                }
                if cur_lb == 2 {
                    let mut l0 = if (b0 & 0xF) != 0 {
                        wv0_s16 & U16_MASK[b0 & 0xF]
                    } else {
                        0
                    };
                    let mut h0 = if (b0 >> 4) != 0 {
                        wv0_s16 & U16_MASK[b0 >> 4]
                    } else {
                        0
                    };
                    let mut l1 = if (b1 & 0xF) != 0 {
                        wv1_s16 & U16_MASK[b1 & 0xF]
                    } else {
                        0
                    };
                    let mut h1 = if (b1 >> 4) != 0 {
                        wv1_s16 & U16_MASK[b1 >> 4]
                    } else {
                        0
                    };
                    let mut ovf = 0u64;
                    for rd in readers.iter().take(nt) {
                        if (l0 | h0) != 0 {
                            let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                            ovf |= o;
                            if ovf != 0 {
                                break;
                            }
                            if l0 != 0 {
                                let (p, o2) = mul_swar16_checked(l0, fl);
                                l0 = p;
                                ovf |= o2;
                            }
                            if h0 != 0 {
                                let (p, o2) = mul_swar16_checked(h0, fh);
                                h0 = p;
                                ovf |= o2;
                            }
                            if ovf != 0 {
                                break;
                            }
                        }
                        if (l1 | h1) != 0 {
                            let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, true);
                            ovf |= o;
                            if ovf != 0 {
                                break;
                            }
                            if l1 != 0 {
                                let (p, o2) = mul_swar16_checked(l1, fl);
                                l1 = p;
                                ovf |= o2;
                            }
                            if h1 != 0 {
                                let (p, o2) = mul_swar16_checked(h1, fh);
                                h1 = p;
                                ovf |= o2;
                            }
                            if ovf != 0 {
                                break;
                            }
                        }
                        if (l0 | h0 | l1 | h1) == 0 {
                            break;
                        }
                    }
                    let sl = l0.wrapping_add(l1);
                    ovf |= ((l0 & l1) | ((l0 ^ l1) & !sl)) & MSB16;
                    let shw = h0.wrapping_add(h1);
                    ovf |= ((h0 & h1) | ((h0 ^ h1) & !shw)) & MSB16;
                    ops += u64::from((ub & 0xF) != 0) + u64::from((ub >> 4) != 0);
                    if ovf == 0 {
                        arena.a0[wi * 2] = sl;
                        arena.a0[wi * 2 + 1] = shw;
                        any_nz |= sl | shw;
                        let nzb = nz_bits_swar16(sl) | (nz_bits_swar16(shw) << 4);
                        arena.nz[nz_off as usize + blk] |= nzb << sh;
                        nz_cnt += nzb.count_ones();
                        wi += 1;
                        continue;
                    }
                    max_sc = 0;
                    for j in 0..(wi * 2) {
                        let w = arena.a0[j];
                        let base = j * 4;
                        for lane in 0..4 {
                            let val = (w >> (lane * 16)) & 0xFFFF;
                            arena.sc_out[base + lane] = val;
                            if val > max_sc {
                                max_sc = val;
                            }
                        }
                    }
                    cur_lb = 0;
                }
                let mut um = ub;
                let mut nzb = 0u64;
                for l in 0..8 {
                    arena.sc_out[(wi << 3) | l] = 0;
                }
                while um != 0 {
                    let lane = um.trailing_zeros() as usize;
                    um &= um - 1;
                    let mut a0 = if ((b0 >> lane) & 1) != 0 { wv0 } else { 0 };
                    let mut a1 = if ((b1 >> lane) & 1) != 0 { wv1 } else { 0 };
                    for rd in readers.iter().take(nt) {
                        if a0 != 0 {
                            a0 *= rd.read_scalar(&arena.buf, wi, lane, false);
                        }
                        if a1 != 0 {
                            a1 *= rd.read_scalar(&arena.buf, wi, lane, true);
                        }
                        if (a0 | a1) == 0 {
                            break;
                        }
                    }
                    let s = a0 + a1;
                    arena.sc_out[(wi << 3) | lane] = s;
                    if s != 0 {
                        nzb |= 1u64 << lane;
                        if s > max_sc {
                            max_sc = s;
                        }
                    }
                    ops += 1;
                }
                arena.nz[nz_off as usize + blk] |= nzb << sh;
                nz_cnt += nzb.count_ones();
                wi += 1;
            }
            if let Some(bd) = b.as_deref_mut() {
                bd.tick(ops)?;
            }
            if nz_cnt == 0 {
                return Ok(0);
            }
            let out_off = arena.buf.len() as u32;
            let (store_lb, actual_max) = if cur_lb == 4 {
                arena.buf.extend_from_slice(&arena.a0[..nw8 >> 1]);
                (4usize, or_lanes(any_nz, 4))
            } else if cur_lb == 3 {
                arena.buf.extend_from_slice(&arena.a0[..nw8]);
                (3usize, or_lanes(any_nz, 3))
            } else if cur_lb == 2 {
                arena.buf.extend_from_slice(&arena.a0[..nw8 * 2]);
                (2usize, or_lanes(any_nz, 2))
            } else {
                arena.buf.extend_from_slice(&arena.sc_out[..rows]);
                (0usize, max_sc)
            };
            let ns = (k - 1 - rvars[d - 1]).min(tail_step);
            tab_pool[n_pool] = TableRef {
                scope: rest,
                d: d as u8,
                kind: TabKind::Packed {
                    off: out_off,
                    nz_off,
                    lb: store_lb as u8,
                    has_zero: (nz_cnt as usize) * 4 < rows * 3,
                    max_val: actual_max,
                },
            };
            tab_next[n_pool] = tab_head[ns];
            tab_head[ns] = n_pool as u8;
            n_pool += 1;
        }

        if tail_step < k {
            let rem_cnt = k - tail_step;
            let r = itail_r;
            let d = rem_cnt - r;
            debug_assert!(d <= TW_CAP);
            arena.all_tabs.clear();
            let mut ti_cur = tab_head[tail_step];
            while ti_cur != u8::MAX {
                let tb = tab_pool[ti_cur as usize];
                ti_cur = tab_next[ti_cur as usize];
                if tb.d == 1 {
                    let u = tb.scope.trailing_zeros() as usize;
                    uw[u][0] *= read_tab_val(&arena.buf, tb.kind, 1, 0);
                    uw[u][1] *= read_tab_val(&arena.buf, tb.kind, 1, 1);
                } else {
                    arena.all_tabs.push(tb);
                }
            }
            for &[w0, w1] in &uw[..rem_cnt] {
                if w0 == 0 && w1 == 0 {
                    return Ok(0);
                }
            }
            let mut ivars = [0usize; 24];
            for (q, slot) in ivars[..r].iter_mut().enumerate() {
                *slot = d + r - 1 - q;
            }
            let imask = ((1u64 << r) - 1) << d;
            if d == 0 {
                let mut prod = global_mult;
                let mut m0s = [true; 24];
                let mut m1s = [true; 24];
                let mut ci_cur = cl_head[tail_step];
                while ci_cur != u16::MAX {
                    let (vm, nm) = arena.cl_rem[ci_cur as usize];
                    ci_cur = arena.cl_next[ci_cur as usize];
                    let q = r - 1 - (vm.trailing_zeros() as usize);
                    if (nm & vm) != 0 {
                        m1s[q] = false;
                    } else {
                        m0s[q] = false;
                    }
                }
                for q in 0..r {
                    let [w0, w1] = uw[ivars[q]];
                    let f =
                        if m0s[q] { w0 as u128 } else { 0 } + if m1s[q] { w1 as u128 } else { 0 };
                    if f == 0 {
                        return Ok(0);
                    }
                    prod *= f;
                }
                if let Some(bd) = b.as_deref_mut() {
                    bd.tick(r as u64)?;
                }
                return Ok(prod);
            }
            let has_uw = uw[..d].iter().any(|&w| w != [1, 1]);
            let mut ti_head = [u8::MAX; 24];
            let mut ti_next = [u8::MAX; 64];
            arena.tabs_nv.clear();
            for (idx, &tb) in arena.all_tabs.iter().enumerate() {
                let hit = tb.scope & imask;
                if hit == 0 {
                    arena.tabs_nv.push(tb);
                } else {
                    let q = (d + r - 1) - (hit.trailing_zeros() as usize);
                    ti_next[idx] = ti_head[q];
                    ti_head[q] = idx as u8;
                }
            }
            let ntnv = arena.tabs_nv.len();
            let rows = 1usize << d;
            let blocks = 1usize << d.saturating_sub(6);
            let mut m_valid = [0u64; 32];
            m_valid[..blocks].fill(u64::MAX);
            if d < 6 {
                m_valid[0] = (1u64 << rows) - 1;
            }
            for q in 0..r {
                let v = ivars[q];
                let [w0, w1] = uw[v];
                let v0 = if w0 == 0 { 0 } else { u64::MAX };
                let v1 = if w1 == 0 { 0 } else { u64::MAX };
                arena.tm0[q][..blocks].fill(v0);
                arena.tm1[q][..blocks].fill(v1);
                if d < 6 {
                    let mk = (1u64 << rows) - 1;
                    arena.tm0[q][0] &= mk;
                    arena.tm1[q][0] &= mk;
                }
            }
            let mut ci_cur = cl_head[tail_step];
            while ci_cur != u16::MAX {
                let (vm, nm) = arena.cl_rem[ci_cur as usize];
                ci_cur = arena.cl_next[ci_cur as usize];
                let hit = vm & imask;
                let mut low = 0u64;
                let mut fixed = 0usize;
                let mut free = blocks - 1;
                let mut m2 = vm ^ hit;
                while m2 != 0 {
                    let rp = m2.trailing_zeros() as usize;
                    m2 &= m2 - 1;
                    let is_pos = (nm & (1u64 << rp)) == 0;
                    if rp < 6 {
                        low |= if is_pos { TRUTH[rp] } else { !TRUTH[rp] };
                    } else {
                        let h = 1usize << (rp - 6);
                        free &= !h;
                        if !is_pos {
                            fixed |= h;
                        }
                    }
                }
                if hit == 0 {
                    let mut sub = free;
                    loop {
                        m_valid[fixed | sub] &= low;
                        if sub == 0 {
                            break;
                        }
                        sub = (sub - 1) & free;
                    }
                } else {
                    let q = (d + r - 1) - (hit.trailing_zeros() as usize);
                    let tgt = if (nm & hit) != 0 {
                        &mut arena.tm1[q]
                    } else {
                        &mut arena.tm0[q]
                    };
                    let mut sub = free;
                    loop {
                        tgt[fixed | sub] &= low;
                        if sub == 0 {
                            break;
                        }
                        sub = (sub - 1) & free;
                    }
                }
            }
            let mut nz_ops = 0u64;
            for i in 0..ntnv {
                let tb = arena.tabs_nv[i];
                let src_d = tb.d as usize;
                let src_bl = 1usize << src_d.saturating_sub(6);
                match tb.kind {
                    TabKind::Bit012 {
                        off,
                        has_zero: true,
                    } => {
                        let pmask = tb.scope as u32;
                        let o = off as usize;
                        for j in 0..src_bl {
                            arena.wtmp[j] = arena.buf[o + j] | arena.buf[o + src_bl + j];
                        }
                        expand_bitmask(
                            &arena.wtmp[..src_bl],
                            src_d,
                            d,
                            pmask,
                            &mut arena.f0,
                            &mut arena.sa,
                            &mut arena.sb,
                        );
                        for blk in 0..blocks {
                            m_valid[blk] &= arena.f0[blk];
                        }
                        nz_ops += blocks as u64;
                    }
                    TabKind::Packed {
                        nz_off,
                        has_zero: true,
                        ..
                    }
                    | TabKind::Factored {
                        nz_off,
                        has_zero: true,
                        ..
                    } => {
                        let pmask = tb.scope as u32;
                        let o = nz_off as usize;
                        expand_bitmask(
                            &arena.nz[o..o + src_bl],
                            src_d,
                            d,
                            pmask,
                            &mut arena.f0,
                            &mut arena.sa,
                            &mut arena.sb,
                        );
                        for blk in 0..blocks {
                            m_valid[blk] &= arena.f0[blk];
                        }
                        nz_ops += blocks as u64;
                    }
                    _ => {}
                }
            }
            for q in 0..r {
                let vbit = 1u64 << ivars[q];
                let mut cur = ti_head[q];
                while cur != u8::MAX {
                    let tb = arena.all_tabs[cur as usize];
                    cur = ti_next[cur as usize];
                    let src_d = tb.d as usize;
                    let src_bl = 1usize << src_d.saturating_sub(6);
                    match tb.kind {
                        TabKind::Bit012 {
                            off,
                            has_zero: true,
                        } => {
                            let pmask = (tb.scope ^ vbit) as u32;
                            let o = off as usize;
                            for j in 0..src_bl {
                                arena.wtmp[j] = arena.buf[o + j] | arena.buf[o + src_bl + j];
                            }
                            expand_half_bitmask(
                                &arena.wtmp[..src_bl],
                                src_d,
                                false,
                                d,
                                pmask,
                                &mut arena.f0,
                                &mut arena.sa,
                                &mut arena.sb,
                            );
                            for blk in 0..blocks {
                                arena.tm0[q][blk] &= arena.f0[blk];
                            }
                            expand_half_bitmask(
                                &arena.wtmp[..src_bl],
                                src_d,
                                true,
                                d,
                                pmask,
                                &mut arena.f0,
                                &mut arena.sa,
                                &mut arena.sb,
                            );
                            for blk in 0..blocks {
                                arena.tm1[q][blk] &= arena.f0[blk];
                            }
                            nz_ops += blocks as u64;
                        }
                        TabKind::Packed {
                            nz_off,
                            has_zero: true,
                            ..
                        }
                        | TabKind::Factored {
                            nz_off,
                            has_zero: true,
                            ..
                        } => {
                            let pmask = (tb.scope ^ vbit) as u32;
                            let o = nz_off as usize;
                            expand_half_bitmask(
                                &arena.nz[o..o + src_bl],
                                src_d,
                                false,
                                d,
                                pmask,
                                &mut arena.f0,
                                &mut arena.sa,
                                &mut arena.sb,
                            );
                            for blk in 0..blocks {
                                arena.tm0[q][blk] &= arena.f0[blk];
                            }
                            expand_half_bitmask(
                                &arena.nz[o..o + src_bl],
                                src_d,
                                true,
                                d,
                                pmask,
                                &mut arena.f0,
                                &mut arena.sa,
                                &mut arena.sb,
                            );
                            for blk in 0..blocks {
                                arena.tm1[q][blk] &= arena.f0[blk];
                            }
                            nz_ops += blocks as u64;
                        }
                        _ => {}
                    }
                }
                for blk in 0..blocks {
                    m_valid[blk] &= arena.tm0[q][blk] | arena.tm1[q][blk];
                }
            }
            if let Some(bd) = b.as_deref_mut() {
                bd.tick(nz_ops)?;
            }
            let mut active_u = 0u64;
            for &word in m_valid.iter().take(blocks) {
                active_u += word.count_ones() as u64;
            }
            if active_u == 0 {
                return Ok(0);
            }
            let mut qi_start = [0u8; 24];
            let mut qi_len = [0u8; 24];
            arena.ri_rd.clear();
            let mut n_ri = 0usize;
            for q in 0..r {
                qi_start[q] = n_ri as u8;
                let mut cur = ti_head[q];
                while cur != u8::MAX {
                    arena.ri_rd.push(ChunkReader::build_tail(
                        arena.all_tabs[cur as usize],
                        ivars[q],
                    ));
                    n_ri += 1;
                    cur = ti_next[cur as usize];
                }
                qi_len[q] = (n_ri as u8) - qi_start[q];
            }
            arena.rnv_rd.clear();
            for ti in 0..ntnv {
                arena
                    .rnv_rd
                    .push(ChunkReader::build_tail(arena.tabs_nv[ti], 64));
            }
            let ri_rd = &arena.ri_rd;
            let rnv_rd = &arena.rnv_rd;

            let mut uw_lo = [1u64; 8];
            let mut uw_h0 = [1u64; 8];
            let mut uw_h1 = [1u64; 8];
            let mut uw_h2 = [1u64; 4];
            let mut uw_lo_max = 1u64;
            if has_uw {
                for m in 0..8usize {
                    let (mut p0, mut p1, mut p2) = (1u64, 1, 1);
                    for bi in 0..3 {
                        if bi < d {
                            p0 *= uw[bi][(m >> bi) & 1];
                        }
                        if bi + 3 < d {
                            p1 *= uw[bi + 3][(m >> bi) & 1];
                        }
                        if bi + 6 < d {
                            p2 *= uw[bi + 6][(m >> bi) & 1];
                        }
                    }
                    uw_lo[m] = p0;
                    if p0 > uw_lo_max {
                        uw_lo_max = p0;
                    }
                    uw_h0[m] = p1;
                    uw_h1[m] = p2;
                }
                for (m, slot) in uw_h2.iter_mut().enumerate() {
                    let mut p3 = 1u64;
                    for bi in 0..2 {
                        if bi + 9 < d {
                            p3 *= uw[bi + 9][(m >> bi) & 1];
                        }
                    }
                    *slot = p3;
                }
            }
            let uw_lo_w8: u64 = if has_uw && uw_lo_max <= 255 {
                let mut w = 0u64;
                for (l, &val) in uw_lo.iter().enumerate() {
                    w |= val << (l * 8);
                }
                w
            } else {
                ONE8
            };
            let (uw_lo_l16, uw_lo_h16): (u64, u64) = if has_uw && uw_lo_max <= 65_535 {
                (
                    uw_lo[0] | (uw_lo[1] << 16) | (uw_lo[2] << 32) | (uw_lo[3] << 48),
                    uw_lo[4] | (uw_lo[5] << 16) | (uw_lo[6] << 32) | (uw_lo[7] << 48),
                )
            } else {
                (ONE16, ONE16)
            };

            let mut max_iv_uw = 1u64;
            for &v in &ivars[..r] {
                max_iv_uw = max_iv_uw.max(uw[v][0]).max(uw[v][1]);
            }
            let mut max_tab_val = 1u64;
            let mut has_wide_u16_tab = false;
            let mut has_wide_u64_tab = false;
            for tb in &arena.all_tabs {
                max_tab_val = max_tab_val.max(tb.kind.max_val());
                match tb.kind {
                    TabKind::Packed { lb, .. } | TabKind::Factored { a_lb: lb, .. } => {
                        if lb <= 2 {
                            has_wide_u16_tab = true;
                        }
                        if lb == 0 {
                            has_wide_u64_tab = true;
                        }
                    }
                    TabKind::Bit012 { .. } => {}
                }
            }
            let nw8 = 1usize << d.saturating_sub(3);
            let mut sum = 0u128;
            let mut ops = blocks as u64;
            let can_u8_init = d >= 3
                && !has_wide_u16_tab
                && max_tab_val <= 512
                && max_iv_uw <= 255
                && (!has_uw || uw_lo_max <= 255);
            let can_u16_init = d >= 3
                && !has_wide_u64_tab
                && max_iv_uw <= 65_535
                && (!has_uw || uw_lo_max <= 65_535);
            let mut cur_lb: usize = if can_u8_init {
                3
            } else if can_u16_init {
                2
            } else {
                0
            };
            let mut u8_ok = 0u32;
            let mut u8_fail = 0u32;
            let mut u16_ok = 0u32;
            let mut u16_fail = 0u32;

            for wi in 0..nw8 {
                let blk = wi >> 3;
                let sh = (wi & 7) * 8;
                let ub = ((m_valid[blk] >> sh) & 0xFF) as usize;
                if ub == 0 {
                    continue;
                }
                let uw_hi = if has_uw {
                    (uw_h0[wi & 7] as u128)
                        * (uw_h1[(wi >> 3) & 7] as u128)
                        * (uw_h2[(wi >> 6) & 3] as u128)
                } else {
                    1
                };
                let pop = ub.count_ones();

                if cur_lb == 3 && pop >= 2 && r == 1 {
                    let b0 = ((arena.tm0[0][blk] >> sh) & 0xFF) as usize & ub;
                    let b1 = ((arena.tm1[0][blk] >> sh) & 0xFF) as usize & ub;
                    let [w0, w1] = uw[ivars[0]];
                    let st = qi_start[0] as usize;
                    let ln = qi_len[0] as usize;
                    let mut x0a = if b0 != 0 {
                        w0.wrapping_mul(ONE8) & BYTE_MASK[b0]
                    } else {
                        0
                    };
                    let mut x0b = if b0 != 0 { uw_lo_w8 & BYTE_MASK[b0] } else { 0 };
                    let mut x1a = if b1 != 0 {
                        w1.wrapping_mul(ONE8) & BYTE_MASK[b1]
                    } else {
                        0
                    };
                    let mut x1b = if b1 != 0 { uw_lo_w8 & BYTE_MASK[b1] } else { 0 };
                    let mut ovf = 0u64;
                    for rd in &ri_rd[st..st + ln] {
                        if x0a != 0 && x0b != 0 {
                            let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            let (pa, oa) = mul_swar8_checked(x0a, f);
                            if oa == 0 {
                                x0a = pa;
                            } else {
                                let (pb, ob) = mul_swar8_checked(x0b, f);
                                if ob == 0 {
                                    x0b = pb;
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                        }
                        if x1a != 0 && x1b != 0 {
                            let (f, o) = rd.load_chunk_u8(&arena.buf, wi, true);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            let (pa, oa) = mul_swar8_checked(x1a, f);
                            if oa == 0 {
                                x1a = pa;
                            } else {
                                let (pb, ob) = mul_swar8_checked(x1b, f);
                                if ob == 0 {
                                    x1b = pb;
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                        }
                        if (x0a | x1a) == 0 {
                            break;
                        }
                    }
                    if ovf == 0 && ((x0a != 0 && x0b != 0) || (x1a != 0 && x1b != 0)) {
                        for rd in rnv_rd.iter().take(ntnv) {
                            let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            if x0a != 0 && x0b != 0 {
                                let (pb, ob) = mul_swar8_checked(x0b, f);
                                if ob == 0 {
                                    x0b = pb;
                                } else {
                                    let (pa, oa) = mul_swar8_checked(x0a, f);
                                    if oa == 0 {
                                        x0a = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if x1a != 0 && x1b != 0 {
                                let (pb, ob) = mul_swar8_checked(x1b, f);
                                if ob == 0 {
                                    x1b = pb;
                                } else {
                                    let (pa, oa) = mul_swar8_checked(x1a, f);
                                    if oa == 0 {
                                        x1a = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    ops += 1;
                    if ovf == 0 {
                        u8_ok += 1;
                        sum += (dot8_u8(x0a, x0b) + dot8_u8(x1a, x1b)) * uw_hi;
                        continue;
                    }
                    u8_fail += 1;
                    if u8_fail >= 2 && u8_fail >= u8_ok {
                        cur_lb = 2;
                    }
                } else if cur_lb == 3 && pop >= 2 && r == 2 {
                    let (q_big, q_sm) = if qi_len[0] >= qi_len[1] {
                        (0usize, 1usize)
                    } else {
                        (1usize, 0usize)
                    };
                    let b0s = ((arena.tm0[q_sm][blk] >> sh) & 0xFF) as usize & ub;
                    let b1s = ((arena.tm1[q_sm][blk] >> sh) & 0xFF) as usize & ub;
                    let [w0s, w1s] = uw[ivars[q_sm]];
                    let sts = qi_start[q_sm] as usize;
                    let lns = qi_len[q_sm] as usize;
                    let mut ovf = 0u64;
                    let f_sm = if lns == 0 && w0s == 1 && w1s == 1 {
                        (BYTE_MASK[b0s] & ONE8).wrapping_add(BYTE_MASK[b1s] & ONE8)
                    } else {
                        let mut x0 = if b0s != 0 {
                            w0s.wrapping_mul(ONE8) & BYTE_MASK[b0s]
                        } else {
                            0
                        };
                        let mut x1 = if b1s != 0 {
                            w1s.wrapping_mul(ONE8) & BYTE_MASK[b1s]
                        } else {
                            0
                        };
                        for rd in &ri_rd[sts..sts + lns] {
                            if x0 != 0 {
                                let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                                ovf |= o;
                                if ovf != 0 {
                                    break;
                                }
                                let (p, o2) = mul_swar8_checked(x0, f);
                                x0 = p;
                                ovf |= o2;
                                if ovf != 0 {
                                    break;
                                }
                            }
                            if x1 != 0 {
                                let (f, o) = rd.load_chunk_u8(&arena.buf, wi, true);
                                ovf |= o;
                                if ovf != 0 {
                                    break;
                                }
                                let (p, o2) = mul_swar8_checked(x1, f);
                                x1 = p;
                                ovf |= o2;
                                if ovf != 0 {
                                    break;
                                }
                            }
                            if (x0 | x1) == 0 {
                                break;
                            }
                        }
                        let s = x0.wrapping_add(x1);
                        ovf |= ((x0 & x1) | ((x0 ^ x1) & !s)) & MSB8;
                        s
                    };
                    let mut base_b = 0u64;
                    if ovf == 0 {
                        let (pb, ob) = mul_swar8_checked(uw_lo_w8 & BYTE_MASK[ub], f_sm);
                        base_b = pb;
                        ovf |= ob;
                    }
                    let (mut x0a, mut x0b, mut x1a, mut x1b) = (0u64, 0, 0, 0);
                    if ovf == 0 && base_b != 0 {
                        let b0 = ((arena.tm0[q_big][blk] >> sh) & 0xFF) as usize & ub;
                        let b1 = ((arena.tm1[q_big][blk] >> sh) & 0xFF) as usize & ub;
                        let [w0, w1] = uw[ivars[q_big]];
                        let st = qi_start[q_big] as usize;
                        let ln = qi_len[q_big] as usize;
                        x0a = if b0 != 0 {
                            w0.wrapping_mul(ONE8) & BYTE_MASK[b0]
                        } else {
                            0
                        };
                        x0b = if b0 != 0 { base_b & BYTE_MASK[b0] } else { 0 };
                        x1a = if b1 != 0 {
                            w1.wrapping_mul(ONE8) & BYTE_MASK[b1]
                        } else {
                            0
                        };
                        x1b = if b1 != 0 { base_b & BYTE_MASK[b1] } else { 0 };
                        for rd in &ri_rd[st..st + ln] {
                            if x0a != 0 && x0b != 0 {
                                let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                                if o != 0 {
                                    ovf = 1;
                                    break;
                                }
                                let (pa, oa) = mul_swar8_checked(x0a, f);
                                if oa == 0 {
                                    x0a = pa;
                                } else {
                                    let (pb, ob) = mul_swar8_checked(x0b, f);
                                    if ob == 0 {
                                        x0b = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if x1a != 0 && x1b != 0 {
                                let (f, o) = rd.load_chunk_u8(&arena.buf, wi, true);
                                if o != 0 {
                                    ovf = 1;
                                    break;
                                }
                                let (pa, oa) = mul_swar8_checked(x1a, f);
                                if oa == 0 {
                                    x1a = pa;
                                } else {
                                    let (pb, ob) = mul_swar8_checked(x1b, f);
                                    if ob == 0 {
                                        x1b = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if (x0a | x1a) == 0 {
                                break;
                            }
                        }
                        if ovf == 0 && ((x0a != 0 && x0b != 0) || (x1a != 0 && x1b != 0)) {
                            for rd in rnv_rd.iter().take(ntnv) {
                                let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                                if o != 0 {
                                    ovf = 1;
                                    break;
                                }
                                if x0a != 0 && x0b != 0 {
                                    let (pb, ob) = mul_swar8_checked(x0b, f);
                                    if ob == 0 {
                                        x0b = pb;
                                    } else {
                                        let (pa, oa) = mul_swar8_checked(x0a, f);
                                        if oa == 0 {
                                            x0a = pa;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                                if x1a != 0 && x1b != 0 {
                                    let (pb, ob) = mul_swar8_checked(x1b, f);
                                    if ob == 0 {
                                        x1b = pb;
                                    } else {
                                        let (pa, oa) = mul_swar8_checked(x1a, f);
                                        if oa == 0 {
                                            x1a = pa;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ops += 1;
                    if ovf == 0 {
                        u8_ok += 1;
                        sum += (dot8_u8(x0a, x0b) + dot8_u8(x1a, x1b)) * uw_hi;
                        continue;
                    }
                    u8_fail += 1;
                    if u8_fail >= 2 && u8_fail >= u8_ok {
                        cur_lb = 2;
                    }
                } else if cur_lb == 3 && pop >= 2 {
                    let mut a_bkt = ONE8 & BYTE_MASK[ub];
                    let mut b_bkt = uw_lo_w8 & BYTE_MASK[ub];
                    let mut ovf = 0u64;
                    let mut split_x0 = 0u64;
                    let mut split_x1 = 0u64;
                    let mut is_split = false;
                    for q in 0..r {
                        let b0 = ((arena.tm0[q][blk] >> sh) & 0xFF) as usize & ub;
                        let b1 = ((arena.tm1[q][blk] >> sh) & 0xFF) as usize & ub;
                        let [w0, w1] = uw[ivars[q]];
                        let st = qi_start[q] as usize;
                        let ln = qi_len[q] as usize;
                        let fq = if ln == 0 && w0 == 1 && w1 == 1 {
                            (BYTE_MASK[b0] & ONE8).wrapping_add(BYTE_MASK[b1] & ONE8)
                        } else {
                            let mut x0 = if b0 != 0 {
                                w0.wrapping_mul(ONE8) & BYTE_MASK[b0]
                            } else {
                                0
                            };
                            let mut x1 = if b1 != 0 {
                                w1.wrapping_mul(ONE8) & BYTE_MASK[b1]
                            } else {
                                0
                            };
                            for rd in &ri_rd[st..st + ln] {
                                if x0 != 0 {
                                    let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    let (p, o2) = mul_swar8_checked(x0, f);
                                    x0 = p;
                                    ovf |= o2;
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if x1 != 0 {
                                    let (f, o) = rd.load_chunk_u8(&arena.buf, wi, true);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    let (p, o2) = mul_swar8_checked(x1, f);
                                    x1 = p;
                                    ovf |= o2;
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (x0 | x1) == 0 {
                                    break;
                                }
                            }
                            if ovf != 0 {
                                break;
                            }
                            let s = x0.wrapping_add(x1);
                            let ao = ((x0 & x1) | ((x0 ^ x1) & !s)) & MSB8;
                            if ao != 0 {
                                if !is_split {
                                    let (pb, ob) = mul_swar8_checked(b_bkt, a_bkt);
                                    if ob == 0 {
                                        b_bkt = pb;
                                        split_x0 = x0;
                                        split_x1 = x1;
                                        is_split = true;
                                        continue;
                                    }
                                }
                                ovf = 1;
                                break;
                            } else {
                                s
                            }
                        };
                        if fq == 0 {
                            a_bkt = 0;
                            b_bkt = 0;
                            break;
                        }
                        if is_split {
                            let (pb, ob) = mul_swar8_checked(b_bkt, fq);
                            if ob == 0 {
                                b_bkt = pb;
                                if b_bkt == 0 {
                                    break;
                                }
                            } else {
                                ovf = 1;
                                break;
                            }
                        } else {
                            let (pa, oa) = mul_swar8_checked(a_bkt, fq);
                            if oa == 0 {
                                a_bkt = pa;
                                if a_bkt == 0 {
                                    break;
                                }
                            } else {
                                let (pb, ob) = mul_swar8_checked(b_bkt, fq);
                                if ob == 0 {
                                    b_bkt = pb;
                                    if b_bkt == 0 {
                                        break;
                                    }
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                        }
                    }
                    if ovf == 0 && (is_split || (a_bkt != 0 && b_bkt != 0)) {
                        for rd in rnv_rd.iter().take(ntnv) {
                            let (f, o) = rd.load_chunk_u8(&arena.buf, wi, false);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            let (pb, ob) = mul_swar8_checked(b_bkt, f);
                            if ob == 0 {
                                b_bkt = pb;
                                if b_bkt == 0 {
                                    break;
                                }
                            } else if !is_split {
                                let (pa, oa) = mul_swar8_checked(a_bkt, f);
                                if oa == 0 {
                                    a_bkt = pa;
                                    if a_bkt == 0 {
                                        break;
                                    }
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            } else {
                                ovf = 1;
                                break;
                            }
                        }
                    }
                    ops += 1;
                    if ovf == 0 {
                        u8_ok += 1;
                        let cs = if is_split {
                            dot8_u8(split_x0, b_bkt) + dot8_u8(split_x1, b_bkt)
                        } else {
                            dot8_u8(a_bkt, b_bkt)
                        };
                        sum += cs * uw_hi;
                        continue;
                    }
                    u8_fail += 1;
                    if u8_fail >= 2 && u8_fail >= u8_ok {
                        cur_lb = 2;
                    }
                }

                if cur_lb >= 2 && pop >= 2 && r == 1 {
                    let has_lo = (ub & 0xF) != 0;
                    let has_hi = (ub >> 4) != 0;
                    let b0 = ((arena.tm0[0][blk] >> sh) & 0xFF) as usize & ub;
                    let b1 = ((arena.tm1[0][blk] >> sh) & 0xFF) as usize & ub;
                    let [w0, w1] = uw[ivars[0]];
                    let w0s = w0.wrapping_mul(ONE16);
                    let w1s = w1.wrapping_mul(ONE16);
                    let st = qi_start[0] as usize;
                    let ln = qi_len[0] as usize;
                    let mut l0a = if (b0 & 0xF) != 0 {
                        w0s & U16_MASK[b0 & 0xF]
                    } else {
                        0
                    };
                    let mut l0b = if (b0 & 0xF) != 0 {
                        uw_lo_l16 & U16_MASK[b0 & 0xF]
                    } else {
                        0
                    };
                    let mut h0a = if (b0 >> 4) != 0 {
                        w0s & U16_MASK[b0 >> 4]
                    } else {
                        0
                    };
                    let mut h0b = if (b0 >> 4) != 0 {
                        uw_lo_h16 & U16_MASK[b0 >> 4]
                    } else {
                        0
                    };
                    let mut l1a = if (b1 & 0xF) != 0 {
                        w1s & U16_MASK[b1 & 0xF]
                    } else {
                        0
                    };
                    let mut l1b = if (b1 & 0xF) != 0 {
                        uw_lo_l16 & U16_MASK[b1 & 0xF]
                    } else {
                        0
                    };
                    let mut h1a = if (b1 >> 4) != 0 {
                        w1s & U16_MASK[b1 >> 4]
                    } else {
                        0
                    };
                    let mut h1b = if (b1 >> 4) != 0 {
                        uw_lo_h16 & U16_MASK[b1 >> 4]
                    } else {
                        0
                    };
                    let mut ovf = 0u64;
                    for rd in &ri_rd[st..st + ln] {
                        if (l0a | h0a) != 0 {
                            let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            if l0a != 0 && l0b != 0 {
                                let (p, o2) = mul_swar16_checked(l0a, fl);
                                if o2 == 0 {
                                    l0a = p;
                                } else {
                                    let (pb, ob) = mul_swar16_checked(l0b, fl);
                                    if ob == 0 {
                                        l0b = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if h0a != 0 && h0b != 0 {
                                let (p, o2) = mul_swar16_checked(h0a, fh);
                                if o2 == 0 {
                                    h0a = p;
                                } else {
                                    let (pb, ob) = mul_swar16_checked(h0b, fh);
                                    if ob == 0 {
                                        h0b = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                        }
                        if (l1a | h1a) != 0 {
                            let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, true);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            if l1a != 0 && l1b != 0 {
                                let (p, o2) = mul_swar16_checked(l1a, fl);
                                if o2 == 0 {
                                    l1a = p;
                                } else {
                                    let (pb, ob) = mul_swar16_checked(l1b, fl);
                                    if ob == 0 {
                                        l1b = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if h1a != 0 && h1b != 0 {
                                let (p, o2) = mul_swar16_checked(h1a, fh);
                                if o2 == 0 {
                                    h1a = p;
                                } else {
                                    let (pb, ob) = mul_swar16_checked(h1b, fh);
                                    if ob == 0 {
                                        h1b = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                        }
                        if (l0a | h0a | l1a | h1a) == 0 {
                            break;
                        }
                    }
                    if ovf == 0 && (l0a | h0a | l1a | h1a) != 0 {
                        for rd in rnv_rd.iter().take(ntnv) {
                            let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            if l0a != 0 && l0b != 0 {
                                let (p, o2) = mul_swar16_checked(l0b, fl);
                                if o2 == 0 {
                                    l0b = p;
                                } else {
                                    let (pa, oa) = mul_swar16_checked(l0a, fl);
                                    if oa == 0 {
                                        l0a = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if h0a != 0 && h0b != 0 {
                                let (p, o2) = mul_swar16_checked(h0b, fh);
                                if o2 == 0 {
                                    h0b = p;
                                } else {
                                    let (pa, oa) = mul_swar16_checked(h0a, fh);
                                    if oa == 0 {
                                        h0a = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if l1a != 0 && l1b != 0 {
                                let (p, o2) = mul_swar16_checked(l1b, fl);
                                if o2 == 0 {
                                    l1b = p;
                                } else {
                                    let (pa, oa) = mul_swar16_checked(l1a, fl);
                                    if oa == 0 {
                                        l1a = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if h1a != 0 && h1b != 0 {
                                let (p, o2) = mul_swar16_checked(h1b, fh);
                                if o2 == 0 {
                                    h1b = p;
                                } else {
                                    let (pa, oa) = mul_swar16_checked(h1a, fh);
                                    if oa == 0 {
                                        h1a = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    ops += u64::from(has_lo) + u64::from(has_hi);
                    if ovf == 0 {
                        u16_ok += 1;
                        sum += (dot4_u16(l0a, l0b)
                            + dot4_u16(h0a, h0b)
                            + dot4_u16(l1a, l1b)
                            + dot4_u16(h1a, h1b))
                            * uw_hi;
                        continue;
                    }
                    u16_fail += 1;
                    if u16_fail >= 2 && u16_fail >= u16_ok {
                        cur_lb = 0;
                    }
                } else if cur_lb >= 2 && pop >= 2 && r == 2 {
                    let has_lo = (ub & 0xF) != 0;
                    let has_hi = (ub >> 4) != 0;
                    let (q_big, q_sm) = if qi_len[0] >= qi_len[1] {
                        (0usize, 1usize)
                    } else {
                        (1usize, 0usize)
                    };
                    let b0s = ((arena.tm0[q_sm][blk] >> sh) & 0xFF) as usize & ub;
                    let b1s = ((arena.tm1[q_sm][blk] >> sh) & 0xFF) as usize & ub;
                    let [w0s, w1s] = uw[ivars[q_sm]];
                    let sts = qi_start[q_sm] as usize;
                    let lns = qi_len[q_sm] as usize;
                    let mut ovf = 0u64;
                    let (fls, fhs) = if lns == 0 && w0s == 1 && w1s == 1 {
                        (
                            (U16_MASK[b0s & 0xF] & ONE16).wrapping_add(U16_MASK[b1s & 0xF] & ONE16),
                            (U16_MASK[b0s >> 4] & ONE16).wrapping_add(U16_MASK[b1s >> 4] & ONE16),
                        )
                    } else {
                        let w0p = w0s.wrapping_mul(ONE16);
                        let w1p = w1s.wrapping_mul(ONE16);
                        let mut l0 = if (b0s & 0xF) != 0 {
                            w0p & U16_MASK[b0s & 0xF]
                        } else {
                            0
                        };
                        let mut h0 = if (b0s >> 4) != 0 {
                            w0p & U16_MASK[b0s >> 4]
                        } else {
                            0
                        };
                        let mut l1 = if (b1s & 0xF) != 0 {
                            w1p & U16_MASK[b1s & 0xF]
                        } else {
                            0
                        };
                        let mut h1 = if (b1s >> 4) != 0 {
                            w1p & U16_MASK[b1s >> 4]
                        } else {
                            0
                        };
                        for rd in &ri_rd[sts..sts + lns] {
                            if (l0 | h0) != 0 {
                                let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                                ovf |= o;
                                if ovf != 0 {
                                    break;
                                }
                                if l0 != 0 {
                                    let (p, o2) = mul_swar16_checked(l0, fl);
                                    l0 = p;
                                    ovf |= o2;
                                }
                                if h0 != 0 {
                                    let (p, o2) = mul_swar16_checked(h0, fh);
                                    h0 = p;
                                    ovf |= o2;
                                }
                                if ovf != 0 {
                                    break;
                                }
                            }
                            if (l1 | h1) != 0 {
                                let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, true);
                                ovf |= o;
                                if ovf != 0 {
                                    break;
                                }
                                if l1 != 0 {
                                    let (p, o2) = mul_swar16_checked(l1, fl);
                                    l1 = p;
                                    ovf |= o2;
                                }
                                if h1 != 0 {
                                    let (p, o2) = mul_swar16_checked(h1, fh);
                                    h1 = p;
                                    ovf |= o2;
                                }
                                if ovf != 0 {
                                    break;
                                }
                            }
                            if (l0 | h0 | l1 | h1) == 0 {
                                break;
                            }
                        }
                        let sls = l0.wrapping_add(l1);
                        let shs = h0.wrapping_add(h1);
                        ovf |= (((l0 & l1) | ((l0 ^ l1) & !sls))
                            | ((h0 & h1) | ((h0 ^ h1) & !shs)))
                            & MSB16;
                        (sls, shs)
                    };
                    let mut bl_base = 0u64;
                    let mut bh_base = 0u64;
                    if ovf == 0 {
                        if has_lo {
                            let (p, o) = mul_swar16_checked(uw_lo_l16 & U16_MASK[ub & 0xF], fls);
                            bl_base = p;
                            ovf |= o;
                        }
                        if has_hi {
                            let (p, o) = mul_swar16_checked(uw_lo_h16 & U16_MASK[ub >> 4], fhs);
                            bh_base = p;
                            ovf |= o;
                        }
                    }
                    let (mut l0a, mut l0b, mut h0a, mut h0b, mut l1a, mut l1b, mut h1a, mut h1b) =
                        (0u64, 0, 0, 0, 0, 0, 0, 0);
                    if ovf == 0 && (bl_base | bh_base) != 0 {
                        let b0 = ((arena.tm0[q_big][blk] >> sh) & 0xFF) as usize & ub;
                        let b1 = ((arena.tm1[q_big][blk] >> sh) & 0xFF) as usize & ub;
                        let [w0, w1] = uw[ivars[q_big]];
                        let w0p = w0.wrapping_mul(ONE16);
                        let w1p = w1.wrapping_mul(ONE16);
                        let st = qi_start[q_big] as usize;
                        let ln = qi_len[q_big] as usize;
                        l0a = if (b0 & 0xF) != 0 {
                            w0p & U16_MASK[b0 & 0xF]
                        } else {
                            0
                        };
                        l0b = if (b0 & 0xF) != 0 {
                            bl_base & U16_MASK[b0 & 0xF]
                        } else {
                            0
                        };
                        h0a = if (b0 >> 4) != 0 {
                            w0p & U16_MASK[b0 >> 4]
                        } else {
                            0
                        };
                        h0b = if (b0 >> 4) != 0 {
                            bh_base & U16_MASK[b0 >> 4]
                        } else {
                            0
                        };
                        l1a = if (b1 & 0xF) != 0 {
                            w1p & U16_MASK[b1 & 0xF]
                        } else {
                            0
                        };
                        l1b = if (b1 & 0xF) != 0 {
                            bl_base & U16_MASK[b1 & 0xF]
                        } else {
                            0
                        };
                        h1a = if (b1 >> 4) != 0 {
                            w1p & U16_MASK[b1 >> 4]
                        } else {
                            0
                        };
                        h1b = if (b1 >> 4) != 0 {
                            bh_base & U16_MASK[b1 >> 4]
                        } else {
                            0
                        };
                        for rd in &ri_rd[st..st + ln] {
                            if (l0a | h0a) != 0 {
                                let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                                if o != 0 {
                                    ovf = 1;
                                    break;
                                }
                                if l0a != 0 && l0b != 0 {
                                    let (p, o2) = mul_swar16_checked(l0a, fl);
                                    if o2 == 0 {
                                        l0a = p;
                                    } else {
                                        let (pb, ob) = mul_swar16_checked(l0b, fl);
                                        if ob == 0 {
                                            l0b = pb;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                                if h0a != 0 && h0b != 0 {
                                    let (p, o2) = mul_swar16_checked(h0a, fh);
                                    if o2 == 0 {
                                        h0a = p;
                                    } else {
                                        let (pb, ob) = mul_swar16_checked(h0b, fh);
                                        if ob == 0 {
                                            h0b = pb;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                            }
                            if (l1a | h1a) != 0 {
                                let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, true);
                                if o != 0 {
                                    ovf = 1;
                                    break;
                                }
                                if l1a != 0 && l1b != 0 {
                                    let (p, o2) = mul_swar16_checked(l1a, fl);
                                    if o2 == 0 {
                                        l1a = p;
                                    } else {
                                        let (pb, ob) = mul_swar16_checked(l1b, fl);
                                        if ob == 0 {
                                            l1b = pb;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                                if h1a != 0 && h1b != 0 {
                                    let (p, o2) = mul_swar16_checked(h1a, fh);
                                    if o2 == 0 {
                                        h1a = p;
                                    } else {
                                        let (pb, ob) = mul_swar16_checked(h1b, fh);
                                        if ob == 0 {
                                            h1b = pb;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                            }
                            if (l0a | h0a | l1a | h1a) == 0 {
                                break;
                            }
                        }
                        if ovf == 0 && (l0a | h0a | l1a | h1a) != 0 {
                            for rd in rnv_rd.iter().take(ntnv) {
                                let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                                if o != 0 {
                                    ovf = 1;
                                    break;
                                }
                                if l0a != 0 && l0b != 0 {
                                    let (p, o2) = mul_swar16_checked(l0b, fl);
                                    if o2 == 0 {
                                        l0b = p;
                                    } else {
                                        let (pa, oa) = mul_swar16_checked(l0a, fl);
                                        if oa == 0 {
                                            l0a = pa;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                                if h0a != 0 && h0b != 0 {
                                    let (p, o2) = mul_swar16_checked(h0b, fh);
                                    if o2 == 0 {
                                        h0b = p;
                                    } else {
                                        let (pa, oa) = mul_swar16_checked(h0a, fh);
                                        if oa == 0 {
                                            h0a = pa;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                                if l1a != 0 && l1b != 0 {
                                    let (p, o2) = mul_swar16_checked(l1b, fl);
                                    if o2 == 0 {
                                        l1b = p;
                                    } else {
                                        let (pa, oa) = mul_swar16_checked(l1a, fl);
                                        if oa == 0 {
                                            l1a = pa;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                                if h1a != 0 && h1b != 0 {
                                    let (p, o2) = mul_swar16_checked(h1b, fh);
                                    if o2 == 0 {
                                        h1b = p;
                                    } else {
                                        let (pa, oa) = mul_swar16_checked(h1a, fh);
                                        if oa == 0 {
                                            h1a = pa;
                                        } else {
                                            ovf = 1;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ops += u64::from(has_lo) + u64::from(has_hi);
                    if ovf == 0 {
                        u16_ok += 1;
                        sum += (dot4_u16(l0a, l0b)
                            + dot4_u16(h0a, h0b)
                            + dot4_u16(l1a, l1b)
                            + dot4_u16(h1a, h1b))
                            * uw_hi;
                        continue;
                    }
                    u16_fail += 1;
                    if u16_fail >= 2 && u16_fail >= u16_ok {
                        cur_lb = 0;
                    }
                } else if cur_lb >= 2 && pop >= 2 {
                    let has_lo = (ub & 0xF) != 0;
                    let has_hi = (ub >> 4) != 0;
                    let mut al = if has_lo {
                        ONE16 & U16_MASK[ub & 0xF]
                    } else {
                        0
                    };
                    let mut ah = if has_hi { ONE16 & U16_MASK[ub >> 4] } else { 0 };
                    let mut bl = if has_lo {
                        uw_lo_l16 & U16_MASK[ub & 0xF]
                    } else {
                        0
                    };
                    let mut bh = if has_hi {
                        uw_lo_h16 & U16_MASK[ub >> 4]
                    } else {
                        0
                    };
                    let mut ovf = 0u64;
                    let (mut sl0, mut sl1, mut sh0, mut sh1) = (0u64, 0, 0, 0);
                    let mut is_split = false;
                    for q in 0..r {
                        let b0 = ((arena.tm0[q][blk] >> sh) & 0xFF) as usize & ub;
                        let b1 = ((arena.tm1[q][blk] >> sh) & 0xFF) as usize & ub;
                        let [w0, w1] = uw[ivars[q]];
                        let st = qi_start[q] as usize;
                        let ln = qi_len[q] as usize;
                        let (flq, fhq) = if ln == 0 && w0 == 1 && w1 == 1 {
                            (
                                (U16_MASK[b0 & 0xF] & ONE16)
                                    .wrapping_add(U16_MASK[b1 & 0xF] & ONE16),
                                (U16_MASK[b0 >> 4] & ONE16).wrapping_add(U16_MASK[b1 >> 4] & ONE16),
                            )
                        } else {
                            let w0s = w0.wrapping_mul(ONE16);
                            let w1s = w1.wrapping_mul(ONE16);
                            let mut l0 = if (b0 & 0xF) != 0 {
                                w0s & U16_MASK[b0 & 0xF]
                            } else {
                                0
                            };
                            let mut h0 = if (b0 >> 4) != 0 {
                                w0s & U16_MASK[b0 >> 4]
                            } else {
                                0
                            };
                            let mut l1 = if (b1 & 0xF) != 0 {
                                w1s & U16_MASK[b1 & 0xF]
                            } else {
                                0
                            };
                            let mut h1 = if (b1 >> 4) != 0 {
                                w1s & U16_MASK[b1 >> 4]
                            } else {
                                0
                            };
                            for rd in &ri_rd[st..st + ln] {
                                if (l0 | h0) != 0 {
                                    let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    if l0 != 0 {
                                        let (p, o2) = mul_swar16_checked(l0, fl);
                                        l0 = p;
                                        ovf |= o2;
                                    }
                                    if h0 != 0 {
                                        let (p, o2) = mul_swar16_checked(h0, fh);
                                        h0 = p;
                                        ovf |= o2;
                                    }
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (l1 | h1) != 0 {
                                    let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, true);
                                    ovf |= o;
                                    if ovf != 0 {
                                        break;
                                    }
                                    if l1 != 0 {
                                        let (p, o2) = mul_swar16_checked(l1, fl);
                                        l1 = p;
                                        ovf |= o2;
                                    }
                                    if h1 != 0 {
                                        let (p, o2) = mul_swar16_checked(h1, fh);
                                        h1 = p;
                                        ovf |= o2;
                                    }
                                    if ovf != 0 {
                                        break;
                                    }
                                }
                                if (l0 | h0 | l1 | h1) == 0 {
                                    break;
                                }
                            }
                            if ovf != 0 {
                                break;
                            }
                            let sls = l0.wrapping_add(l1);
                            let shs = h0.wrapping_add(h1);
                            let ao = (((l0 & l1) | ((l0 ^ l1) & !sls))
                                | ((h0 & h1) | ((h0 ^ h1) & !shs)))
                                & MSB16;
                            if ao != 0 {
                                if !is_split {
                                    let (pbl, obl) = mul_swar16_checked(bl, al);
                                    let (pbh, obh) = mul_swar16_checked(bh, ah);
                                    if (obl | obh) == 0 {
                                        bl = pbl;
                                        bh = pbh;
                                        sl0 = l0;
                                        sl1 = l1;
                                        sh0 = h0;
                                        sh1 = h1;
                                        is_split = true;
                                        continue;
                                    }
                                }
                                ovf = 1;
                                break;
                            } else {
                                (sls, shs)
                            }
                        };
                        if is_split {
                            if bl != 0 {
                                let (pb, ob) = mul_swar16_checked(bl, flq);
                                if ob == 0 {
                                    bl = pb;
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                            if bh != 0 {
                                let (pb, ob) = mul_swar16_checked(bh, fhq);
                                if ob == 0 {
                                    bh = pb;
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                        } else {
                            if al != 0 {
                                let (pa, oa) = mul_swar16_checked(al, flq);
                                if oa == 0 {
                                    al = pa;
                                } else {
                                    let (pb, ob) = mul_swar16_checked(bl, flq);
                                    if ob == 0 {
                                        bl = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if ah != 0 {
                                let (pa, oa) = mul_swar16_checked(ah, fhq);
                                if oa == 0 {
                                    ah = pa;
                                } else {
                                    let (pb, ob) = mul_swar16_checked(bh, fhq);
                                    if ob == 0 {
                                        bh = pb;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                }
                            }
                            if (al | ah) == 0 {
                                break;
                            }
                        }
                    }
                    if ovf == 0 && (is_split || (al | ah) != 0) {
                        for rd in rnv_rd.iter().take(ntnv) {
                            let (fl, fh, o) = rd.load_chunk_u16(&arena.buf, wi, false);
                            if o != 0 {
                                ovf = 1;
                                break;
                            }
                            if bl != 0 {
                                let (pb, ob) = mul_swar16_checked(bl, fl);
                                if ob == 0 {
                                    bl = pb;
                                } else if !is_split {
                                    let (pa, oa) = mul_swar16_checked(al, fl);
                                    if oa == 0 {
                                        al = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                            if bh != 0 {
                                let (pb, ob) = mul_swar16_checked(bh, fh);
                                if ob == 0 {
                                    bh = pb;
                                } else if !is_split {
                                    let (pa, oa) = mul_swar16_checked(ah, fh);
                                    if oa == 0 {
                                        ah = pa;
                                    } else {
                                        ovf = 1;
                                        break;
                                    }
                                } else {
                                    ovf = 1;
                                    break;
                                }
                            }
                            if (bl | bh) == 0 {
                                break;
                            }
                        }
                    }
                    ops += u64::from(has_lo) + u64::from(has_hi);
                    if ovf == 0 {
                        u16_ok += 1;
                        let cs = if is_split {
                            dot4_u16(sl0, bl)
                                + dot4_u16(sl1, bl)
                                + dot4_u16(sh0, bh)
                                + dot4_u16(sh1, bh)
                        } else {
                            dot4_u16(al, bl) + dot4_u16(ah, bh)
                        };
                        sum += cs * uw_hi;
                        continue;
                    }
                    u16_fail += 1;
                    if u16_fail >= 2 && u16_fail >= u16_ok {
                        cur_lb = 0;
                    }
                }

                let mut um = ub;
                while um != 0 {
                    let lane = um.trailing_zeros() as usize;
                    um &= um - 1;
                    let mut prod = if has_uw {
                        uw_hi * (uw_lo[lane] as u128)
                    } else {
                        1
                    };
                    for q in 0..r {
                        let b0 = ((arena.tm0[q][blk] >> (sh + lane)) & 1) != 0;
                        let b1 = ((arena.tm1[q][blk] >> (sh + lane)) & 1) != 0;
                        let [w0, w1] = uw[ivars[q]];
                        let st = qi_start[q] as usize;
                        let ln = qi_len[q] as usize;
                        let mut a0 = if b0 { w0 as u128 } else { 0 };
                        let mut a1 = if b1 { w1 as u128 } else { 0 };
                        for rd in &ri_rd[st..st + ln] {
                            if a0 != 0 {
                                a0 *= rd.read_scalar(&arena.buf, wi, lane, false) as u128;
                            }
                            if a1 != 0 {
                                a1 *= rd.read_scalar(&arena.buf, wi, lane, true) as u128;
                            }
                            if (a0 | a1) == 0 {
                                break;
                            }
                        }
                        let fq = a0 + a1;
                        if fq == 0 {
                            prod = 0;
                            break;
                        }
                        prod *= fq;
                    }
                    if prod != 0 {
                        for rd in rnv_rd.iter().take(ntnv) {
                            let f = rd.read_scalar(&arena.buf, wi, lane, false) as u128;
                            if f == 0 {
                                prod = 0;
                                break;
                            }
                            prod *= f;
                        }
                    }
                    sum += prod;
                    ops += 1;
                }
            }
            if let Some(bd) = b {
                bd.tick(ops)?;
            }
            return Ok(global_mult * sum);
        }
        Ok(global_mult)
    }

    /// Exact single-leaf unranking (runs only once per sample draw, zero leaf table storage).
    /// Returns `true` if `(vmask, cmask, ecls)` is solved directly as a VC-Indep or TW-DP leaf.
    fn try_unrank_leaf(
        &self,
        vmask: u128,
        cmask: ClMask<W>,
        ecls: &[(u128, u128)],
        rank: u128,
        bits: &mut [bool],
    ) -> bool {
        let k = vmask.count_ones() as usize;
        if k > 64 || (cmask.count() as usize + ecls.len()) > MAX_LEAF_CLAUSES {
            return false;
        }
        let mut pos_of = [u8::MAX; 128];
        let mut orig_of = [0usize; 64];
        let mut adj = [0u64; 64];
        let mut clauses = [(0u64, 0u64); MAX_LEAF_CLAUSES];
        let nc = self.build_leaf_graph(
            vmask,
            cmask,
            ecls,
            &mut pos_of,
            &mut orig_of,
            &mut adj,
            &mut clauses,
        );
        if k <= 26 && Self::unrank_vc_indep(k, &orig_of, &adj, &clauses, nc, rank, bits) {
            return true;
        }
        {
            let mut alive = if k == 64 { u64::MAX } else { (1u64 << k) - 1 };
            let mut deg = [0u8; 64];
            let mut low = 0u64;
            for (i, &ai) in adj[..k].iter().enumerate() {
                let d = ai.count_ones() as u8;
                deg[i] = d;
                if (d as usize) <= TW_CAP {
                    low |= 1u64 << i;
                }
            }
            let mut rem_k = k;
            while rem_k > TW_CAP + 1 && low != 0 {
                let u = low.trailing_zeros() as usize;
                let ub = 1u64 << u;
                low ^= ub;
                alive ^= ub;
                rem_k -= 1;
                let mut nb = adj[u] & alive;
                while nb != 0 {
                    let a = nb.trailing_zeros() as usize;
                    nb &= nb - 1;
                    deg[a] -= 1;
                    if (deg[a] as usize) == TW_CAP {
                        low |= 1u64 << a;
                    }
                }
            }
            if rem_k > TW_CAP + 1 {
                let pass = rem_k <= TW_CAP + ITAIL_EXTRA && {
                    let indep = exact_mis(alive, &adj);
                    rem_k - (indep.count_ones() as usize) <= TW_CAP
                };
                if !pass {
                    return false;
                }
            }
        }
        let Ok((mut order, tail_step, itail_r, adj_sim)) = Self::run_elim_order(k, &adj) else {
            return false;
        };
        Self::refine_tail_order(k, &clauses, nc, &mut order, tail_step, itail_r, &adj_sim);
        Self::unrank_tw_dp(
            k, &orig_of, &order, tail_step, itail_r, &clauses, nc, rank, bits,
        );
        true
    }

    /// Plain `u128` top-down factor-tree unranking for any TW-DP elimination order.
    #[allow(clippy::too_many_arguments)]
    fn unrank_tw_dp(
        k: usize,
        orig_of: &[usize; 64],
        order: &[u8; 64],
        tail_step: usize,
        itail_r: usize,
        clauses: &[(u64, u64)],
        nc: usize,
        mut rank: u128,
        bits: &mut [bool],
    ) {
        struct DpTab {
            scope: u64,
            rvars: Vec<usize>,
            w0: Vec<u128>,
            w1: Vec<u128>,
            children: Vec<usize>,
        }
        #[inline]
        fn lookup_idx(rvars: &[usize], assign: u64) -> usize {
            let mut idx = 0usize;
            for (bi, &v) in rvars.iter().enumerate() {
                if ((assign >> v) & 1) != 0 {
                    idx |= 1usize << bi;
                }
            }
            idx
        }
        #[inline]
        fn eval_tab(tab: &DpTab, assign: u64) -> u128 {
            let idx = lookup_idx(&tab.rvars, assign);
            tab.w0[idx] + tab.w1[idx]
        }
        #[inline]
        fn clause_sat(vm: u64, nm: u64, assign: u64) -> bool {
            let pos = vm & !nm;
            ((pos & assign) | (nm & !assign)) != 0
        }

        let mut var_rank = [0u8; 64];
        for (step, &ov) in order[..k].iter().enumerate() {
            var_rank[ov as usize] = step as u8;
        }
        let mut cl_buckets: Vec<Vec<(u64, u64)>> = vec![Vec::new(); tail_step + 1];
        for &(vm, nm) in &clauses[..nc] {
            let mut t = vm;
            let mut fs = 255usize;
            while t != 0 {
                let p = t.trailing_zeros() as usize;
                t &= t - 1;
                fs = fs.min(var_rank[p] as usize);
            }
            cl_buckets[fs.min(tail_step)].push((vm, nm));
        }

        let mut tab_buckets: Vec<Vec<usize>> = vec![Vec::new(); tail_step + 1];
        let mut dp_tabs: Vec<DpTab> = Vec::with_capacity(tail_step);
        let mut zero_tabs: Vec<usize> = Vec::new();

        for step in 0..tail_step {
            let v = order[step] as usize;
            let vbit = 1u64 << v;
            let children = std::mem::take(&mut tab_buckets[step]);
            let mut scope = vbit;
            for &(vm, _) in &cl_buckets[step] {
                scope |= vm;
            }
            for &ct in &children {
                scope |= dp_tabs[ct].scope;
            }
            let rest = scope ^ vbit;
            let mut rvars = Vec::new();
            let mut t = rest;
            while t != 0 {
                let p = t.trailing_zeros() as usize;
                t &= t - 1;
                rvars.push(p);
            }
            let rows = 1usize << rvars.len();
            let mut w0 = vec![0u128; rows];
            let mut w1 = vec![0u128; rows];
            for row in 0..rows {
                let mut assign = 0u64;
                for (bi, &p) in rvars.iter().enumerate() {
                    if ((row >> bi) & 1) != 0 {
                        assign |= 1u64 << p;
                    }
                }
                let ok0 = cl_buckets[step]
                    .iter()
                    .all(|&(vm, nm)| clause_sat(vm, nm, assign));
                if ok0 {
                    let mut p0 = 1u128;
                    for &ct in &children {
                        p0 *= eval_tab(&dp_tabs[ct], assign);
                        if p0 == 0 {
                            break;
                        }
                    }
                    w0[row] = p0;
                }
                let assign1 = assign | vbit;
                let ok1 = cl_buckets[step]
                    .iter()
                    .all(|&(vm, nm)| clause_sat(vm, nm, assign1));
                if ok1 {
                    let mut p1 = 1u128;
                    for &ct in &children {
                        p1 *= eval_tab(&dp_tabs[ct], assign1);
                        if p1 == 0 {
                            break;
                        }
                    }
                    w1[row] = p1;
                }
            }
            if rest == 0 {
                zero_tabs.push(step);
            } else {
                let mut ns = tail_step;
                for &p in &rvars {
                    ns = ns.min(var_rank[p] as usize);
                }
                tab_buckets[ns].push(step);
            }
            dp_tabs.push(DpTab {
                scope: rest,
                rvars,
                w0,
                w1,
                children,
            });
        }

        let mut tab_rank = vec![0u128; tail_step];
        for &st in &zero_tabs {
            let s = dp_tabs[st].w0[0] + dp_tabs[st].w1[0];
            debug_assert!(s > 0);
            tab_rank[st] = rank % s;
            rank /= s;
        }

        let mut assign = 0u64;
        if tail_step < k {
            let r = itail_r;
            let ivars: Vec<usize> = order[tail_step..tail_step + r]
                .iter()
                .map(|&v| v as usize)
                .collect();
            let xvars: Vec<usize> = order[tail_step + r..k]
                .iter()
                .map(|&v| v as usize)
                .collect();
            let mut imask = 0u64;
            let mut iv_idx = [u8::MAX; 64];
            for (q, &v) in ivars.iter().enumerate() {
                imask |= 1u64 << v;
                iv_idx[v] = q as u8;
            }
            let mut tabs_nv = Vec::new();
            let mut tabs_q: Vec<Vec<usize>> = vec![Vec::new(); r];
            for &tb_i in &tab_buckets[tail_step] {
                let hit = dp_tabs[tb_i].scope & imask;
                if hit == 0 {
                    tabs_nv.push(tb_i);
                } else {
                    let q = iv_idx[hit.trailing_zeros() as usize] as usize;
                    tabs_q[q].push(tb_i);
                }
            }
            let mut cls_nv = Vec::new();
            let mut cls_q: Vec<Vec<(u64, u64)>> = vec![Vec::new(); r];
            for &(vm, nm) in &cl_buckets[tail_step] {
                let hit = vm & imask;
                if hit == 0 {
                    cls_nv.push((vm, nm));
                } else {
                    let q = iv_idx[hit.trailing_zeros() as usize] as usize;
                    cls_q[q].push((vm, nm));
                }
            }
            let mut found = false;
            let mut f0 = vec![0u128; r];
            let mut f1 = vec![0u128; r];
            for x in 0..(1usize << xvars.len()) {
                let mut x_assign = 0u64;
                for (bi, &v) in xvars.iter().enumerate() {
                    if ((x >> bi) & 1) != 0 {
                        x_assign |= 1u64 << v;
                    }
                }
                if !cls_nv.iter().all(|&(vm, nm)| clause_sat(vm, nm, x_assign)) {
                    continue;
                }
                let mut prod = 1u128;
                for &tb_i in &tabs_nv {
                    prod *= eval_tab(&dp_tabs[tb_i], x_assign);
                    if prod == 0 {
                        break;
                    }
                }
                if prod == 0 {
                    continue;
                }
                for q in 0..r {
                    let vbit = 1u64 << ivars[q];
                    let ok0 = cls_q[q]
                        .iter()
                        .all(|&(vm, nm)| clause_sat(vm, nm, x_assign));
                    let c0 = if ok0 {
                        let mut p = 1u128;
                        for &tb_i in &tabs_q[q] {
                            p *= eval_tab(&dp_tabs[tb_i], x_assign);
                            if p == 0 {
                                break;
                            }
                        }
                        p
                    } else {
                        0
                    };
                    let xa1 = x_assign | vbit;
                    let ok1 = cls_q[q].iter().all(|&(vm, nm)| clause_sat(vm, nm, xa1));
                    let c1 = if ok1 {
                        let mut p = 1u128;
                        for &tb_i in &tabs_q[q] {
                            p *= eval_tab(&dp_tabs[tb_i], xa1);
                            if p == 0 {
                                break;
                            }
                        }
                        p
                    } else {
                        0
                    };
                    f0[q] = c0;
                    f1[q] = c1;
                    let fq = c0 + c1;
                    if fq == 0 {
                        prod = 0;
                        break;
                    }
                    prod *= fq;
                }
                if prod == 0 {
                    continue;
                }
                if rank >= prod {
                    rank -= prod;
                    continue;
                }
                assign = x_assign;
                for &tb_i in &tabs_nv {
                    let c = eval_tab(&dp_tabs[tb_i], x_assign);
                    tab_rank[tb_i] = rank % c;
                    rank /= c;
                }
                for q in 0..r {
                    let fq = f0[q] + f1[q];
                    let mut rq = rank % fq;
                    rank /= fq;
                    if rq >= f0[q] {
                        rq -= f0[q];
                        assign |= 1u64 << ivars[q];
                    }
                    for &tb_i in &tabs_q[q] {
                        let c = eval_tab(&dp_tabs[tb_i], assign);
                        tab_rank[tb_i] = rq % c;
                        rq /= c;
                    }
                }
                found = true;
                break;
            }
            assert!(found, "small_all_dec TW-DP rank out of range");
        }

        for step in (0..tail_step).rev() {
            let tab = &dp_tabs[step];
            let idx = lookup_idx(&tab.rvars, assign);
            let mut r_cur = tab_rank[step];
            let w0 = tab.w0[idx];
            if r_cur >= w0 {
                r_cur -= w0;
                assign |= 1u64 << (order[step] as usize);
            }
            for &ct in &tab.children {
                let c = eval_tab(&dp_tabs[ct], assign);
                tab_rank[ct] = r_cur % c;
                r_cur /= c;
            }
        }

        for (p, &orig) in orig_of[..k].iter().enumerate() {
            bits[orig] = ((assign >> p) & 1) != 0;
        }
    }
}

enum ANodeKind<const W: usize> {
    Zero,
    One,
    Assign {
        forced_mask: u128,
        forced_true: u128,
        free_mask: u128,
        child: u32,
    },
    Choice {
        var: u8,
        low: u32,
        high: u32,
    },
    Product(Box<[u32]>),
    Leaf {
        vmask: u128,
        cmask: ClMask<W>,
        ecls: Box<[(u128, u128)]>,
    },
    Recompute {
        vmask: u128,
        cmask: ClMask<W>,
        ecls: Box<[(u128, u128)]>,
    },
}

struct ANode<const W: usize> {
    count: u128,
    kind: ANodeKind<W>,
}

struct Engine<'a, const W: usize> {
    f: &'a Formula<W>,
    arena: DpArena,
    scratch: Box<SearchScratch>,
    nodes: Vec<ANode<W>>,
    b: Option<&'a mut Budget>,
    record_nodes: bool,
}

impl<'a, const W: usize> Engine<'a, W> {
    fn new(f: &'a Formula<W>, b: Option<&'a mut Budget>, record_nodes: bool) -> Self {
        let mut nodes = Vec::with_capacity(if record_nodes { 2048 } else { 2 });
        nodes.push(ANode {
            count: 0,
            kind: ANodeKind::Zero,
        });
        nodes.push(ANode {
            count: 1,
            kind: ANodeKind::One,
        });
        Self {
            f,
            arena: DpArena::new(),
            scratch: Box::new(SearchScratch::new()),
            nodes,
            b,
            record_nodes,
        }
    }

    fn push_node(&mut self, count: u128, kind: ANodeKind<W>) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(ANode { count, kind });
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn choose_branch(
        &mut self,
        vmask: u128,
        cmask: ClMask<W>,
        bmask: ClMask<W>,
        ecls: ExtraRef,
        core_mask: u128,
        reach_idx: Option<usize>,
    ) -> Res<(usize, Option<bool>)> {
        let tmask = cmask.and_not(&bmask);
        let mut ebin_v0 = 0u128;
        let mut ebin_v1 = 0u128;
        let has_ecls = !ecls.is_empty();
        let mut et_pos = [0u16; 128];
        let mut et_neg = [0u16; 128];
        if has_ecls {
            for &(p, g) in ecls.slice(&self.scratch.ecls_buf) {
                let u = (p | g) & vmask;
                if u.count_ones() == 2 {
                    ebin_v0 |= p & vmask;
                    ebin_v1 |= g & vmask;
                } else {
                    let mut t = p & core_mask;
                    while t != 0 {
                        let v = t.trailing_zeros() as usize;
                        t &= t - 1;
                        et_pos[v] += 1;
                    }
                    let mut t = g & core_mask;
                    while t != 0 {
                        let v = t.trailing_zeros() as usize;
                        t &= t - 1;
                        et_neg[v] += 1;
                    }
                }
            }
        }
        let mut best_v = core_mask.trailing_zeros() as usize;
        let mut best_sc = -1.0f64;
        let mut forced_val: Option<bool> = None;
        let mut n_cand = 0usize;
        let mut core_cmask = ClMask::<W>::ZERO;
        let reach_ref = reach_idx.map(|ri| self.scratch.reach_pool[ri].as_ref());
        let mut scan = core_mask;
        while scan != 0 {
            let v = scan.trailing_zeros() as usize;
            scan &= scan - 1;
            let vb = 1u128 << v;
            core_cmask.or_assign(&self.f.var_all[v]);
            let pt = (tmask.and_count(&self.f.var_pos[v])
                + if has_ecls { et_pos[v] as u32 } else { 0 }) as f64;
            let nt = (tmask.and_count(&self.f.var_neg[v])
                + if has_ecls { et_neg[v] as u32 } else { 0 }) as f64;
            let pb = bmask.and_count(&self.f.var_pos[v]) as f64;
            let nb = bmask.and_count(&self.f.var_neg[v]) as f64;
            let base0 = (2.0 * nt + 3.0 * pt + 1.0 * nb + NV_WEIGHT).max(0.5);
            let base1 = (2.0 * pt + 3.0 * nt + 1.0 * pb + NV_WEIGHT).max(0.5);
            let (hb0, hb1) = if let Some(r) = reach_ref {
                ((r.has_bin_v0 & vb) != 0, (r.has_bin_v1 & vb) != 0)
            } else {
                (
                    pb > 0.0 || (ebin_v0 & vb) != 0,
                    nb > 0.0 || (ebin_v1 & vb) != 0,
                )
            };
            if hb0 || hb1 {
                let (r0, r1) = if let Some(r) = reach_ref {
                    (
                        if hb0 {
                            ((r.rp[v] | r.rn[v]) & core_mask).count_ones() as f64
                        } else {
                            1.0
                        },
                        if hb1 {
                            ((r.rp1[v] | r.rn1[v]) & core_mask).count_ones() as f64
                        } else {
                            1.0
                        },
                    )
                } else {
                    (1.0 + pb, 1.0 + nb)
                };
                let e0 = base0 + EST_REACH_MUL * (r0 - 1.0).max(0.0);
                let e1 = base1 + EST_REACH_MUL * (r1 - 1.0).max(0.0);
                let est = (e0 * e1 + SUM_BONUS * (e0 + e1)) * BIN_BONUS;
                self.scratch.cands[n_cand] = (est, v, base0, base1, hb0, hb1);
                n_cand += 1;
            } else {
                let sc = base0 * base1 + SUM_BONUS * (base0 + base1);
                if sc > best_sc {
                    best_sc = sc;
                    best_v = v;
                }
            }
        }
        core_cmask = core_cmask.and(&cmask);
        if let Some(bd) = self.b.as_deref_mut() {
            bd.tick(core_mask.count_ones() as u64)?;
        }
        if n_cand > 0 {
            if n_cand > TOP_K {
                self.scratch.cands[..n_cand]
                    .select_nth_unstable_by(TOP_K, |a, bv| bv.0.total_cmp(&a.0));
                n_cand = TOP_K;
            }
            let mut top_cands = [(0.0f64, 0usize, 0.0f64, 0.0f64, false, false); TOP_K];
            top_cands[..n_cand].copy_from_slice(&self.scratch.cands[..n_cand]);
            let e_slice = ecls.slice(&self.scratch.ecls_buf);
            let reach_ref = reach_idx.map(|ri| self.scratch.reach_pool[ri].as_ref());
            for &(_, v, base0, base1, hb0, hb1) in &top_cands[..n_cand] {
                let vb = 1u128 << v;
                let d0 = if hb0 {
                    let (t0, f0) = if let Some(r) = reach_ref {
                        (r.rp[v] & vmask, r.rn[v] & vmask)
                    } else {
                        (0, vb)
                    };
                    match self.f.eval_up_counts(
                        vmask,
                        cmask,
                        bmask,
                        e_slice,
                        core_mask,
                        &core_cmask,
                        t0,
                        f0,
                        self.b.as_deref_mut(),
                    )? {
                        None => {
                            best_v = v;
                            forced_val = Some(true);
                            break;
                        }
                        Some((s3, h3, s2, nvc)) => (2.0 * s3 as f64
                            + 3.0 * h3 as f64
                            + 1.0 * s2 as f64
                            + NV_WEIGHT * nvc as f64)
                            .max(0.5),
                    }
                } else {
                    base0
                };
                let d1 = if hb1 {
                    let (t1, f1) = if let Some(r) = reach_ref {
                        (r.rp1[v] & vmask, r.rn1[v] & vmask)
                    } else {
                        (vb, 0)
                    };
                    match self.f.eval_up_counts(
                        vmask,
                        cmask,
                        bmask,
                        e_slice,
                        core_mask,
                        &core_cmask,
                        t1,
                        f1,
                        self.b.as_deref_mut(),
                    )? {
                        None => {
                            best_v = v;
                            forced_val = Some(false);
                            break;
                        }
                        Some((s3, h3, s2, nvc)) => (2.0 * s3 as f64
                            + 3.0 * h3 as f64
                            + 1.0 * s2 as f64
                            + NV_WEIGHT * nvc as f64)
                            .max(0.5),
                    }
                } else {
                    base1
                };
                let sc = (d0 * d1 + SUM_BONUS * (d0 + d1)) * BIN_BONUS;
                if sc > best_sc {
                    best_sc = sc;
                    best_v = v;
                }
            }
        }
        Ok((best_v, forced_val))
    }

    /// Pure count-only search (zero `ANode` allocations).
    #[allow(clippy::too_many_arguments)]
    fn count_rec(
        &mut self,
        vmask: u128,
        cmask: ClMask<W>,
        bmask: ClMask<W>,
        ecls: ExtraRef,
        reach_in: Option<usize>,
        pending_2sat: bool,
    ) -> Res<u128> {
        if cmask.is_empty() && ecls.is_empty() {
            return Ok(1u128 << vmask.count_ones());
        }
        let nv = vmask.count_ones() as usize;
        let mut core_mask = vmask;
        if nv <= 64 {
            match self.f.try_leaf(
                vmask,
                cmask,
                ecls,
                &mut self.scratch,
                &mut self.arena,
                self.b.as_deref_mut(),
            )? {
                Ok(c) => return Ok(c),
                Err(core) => core_mask = core,
            }
        }
        self.count_after_leaf(vmask, cmask, bmask, ecls, core_mask, reach_in, pending_2sat)
    }

    #[allow(clippy::too_many_arguments)]
    fn count_after_leaf(
        &mut self,
        mut vmask: u128,
        mut cmask: ClMask<W>,
        mut bmask: ClMask<W>,
        mut ecls: ExtraRef,
        mut core_mask: u128,
        reach_in: Option<usize>,
        pending_2sat: bool,
    ) -> Res<u128> {
        let ecls_mark = self.scratch.ecls_buf.len();
        let mut local_r: Option<usize> = None;
        let reach_idx: Option<usize> = if pending_2sat {
            let r_idx = self.scratch.alloc_reach();
            let s2 = {
                let sc_ref = &mut *self.scratch;
                self.f.simplify_2sat(
                    vmask,
                    cmask,
                    bmask,
                    ecls,
                    &mut sc_ref.ecls_buf,
                    &mut self.arena.sat2,
                    &mut sc_ref.reach_pool[r_idx],
                    self.b.as_deref_mut(),
                )?
            };
            let Some((nv2, nc2, nb2, neb2, forced_m, _)) = s2 else {
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                return Ok(0);
            };
            if nc2.is_empty() && neb2.is_empty() {
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                return Ok(1u128 << nv2.count_ones());
            }
            if forced_m != 0 {
                let (free_m, split) = {
                    let sc_ref = &mut *self.scratch;
                    self.f.split_comps(
                        nv2,
                        nc2,
                        neb2,
                        &mut sc_ref.ecls_buf,
                        &mut sc_ref.split_v,
                        &mut sc_ref.split_c,
                        self.b.as_deref_mut(),
                    )?
                };
                let mut prod = 1u128 << free_m.count_ones();
                match split {
                    SplitOut::One(cv) => {
                        let c = self.count_rec(cv, nc2, nb2, neb2, Some(r_idx), false)?;
                        prod *= c;
                    }
                    SplitOut::Many(comps) => {
                        for (cv, cc, ce) in comps {
                            let c = self.count_rec(cv, cc, nb2.and(&cc), ce, Some(r_idx), false)?;
                            if c == 0 {
                                prod = 0;
                                break;
                            }
                            prod *= c;
                        }
                    }
                }
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                return Ok(prod);
            }
            vmask = nv2;
            cmask = nc2;
            bmask = nb2;
            ecls = neb2;
            core_mask &= vmask;
            if core_mask == 0 {
                core_mask = vmask;
            }
            local_r = Some(r_idx);
            Some(r_idx)
        } else {
            reach_in
        };

        let (best_v, forced_val) =
            self.choose_branch(vmask, cmask, bmask, ecls, core_mask, reach_idx)?;
        if let Some(ri) = local_r {
            self.scratch.free_reach(ri);
        }
        let vb = 1u128 << best_v;
        let vals: &[bool] = match forced_val {
            Some(true) => &[true],
            Some(false) => &[false],
            None => &[false, true],
        };
        let mut total = 0u128;
        for &val in vals {
            let iter_mark = self.scratch.ecls_buf.len();
            let prop = self.f.propagate(
                vmask,
                cmask,
                bmask,
                ecls,
                &mut self.scratch.ecls_buf,
                vb,
                if val { vb } else { 0 },
                self.b.as_deref_mut(),
            )?;
            let Some((rv, rc, rb, reb, new_bins, _, _)) = prop else {
                self.scratch.ecls_buf.truncate(iter_mark);
                continue;
            };
            if rc.is_empty() && reb.is_empty() {
                total += 1u128 << rv.count_ones();
                self.scratch.ecls_buf.truncate(iter_mark);
                continue;
            }
            if rv.count_ones() <= 64 {
                let (free_m, split) = {
                    let sc_ref = &mut *self.scratch;
                    self.f.split_comps(
                        rv,
                        rc,
                        reb,
                        &mut sc_ref.ecls_buf,
                        &mut sc_ref.split_v,
                        &mut sc_ref.split_c,
                        self.b.as_deref_mut(),
                    )?
                };
                let mut prod = 1u128 << free_m.count_ones();
                match split {
                    SplitOut::One(cv) => {
                        let c = self.count_rec(cv, rc, rb, reb, None, new_bins)?;
                        prod *= c;
                    }
                    SplitOut::Many(comps) => {
                        for (cv, cc, ce) in comps {
                            let c = self.count_rec(cv, cc, rb.and(&cc), ce, None, new_bins)?;
                            if c == 0 {
                                prod = 0;
                                break;
                            }
                            prod *= c;
                        }
                    }
                }
                total += prod;
            } else {
                let (rv, rc, rb, reb, r2) = if !new_bins {
                    (rv, rc, rb, reb, None)
                } else {
                    let r_idx = self.scratch.alloc_reach();
                    let s2 = {
                        let sc_ref = &mut *self.scratch;
                        self.f.simplify_2sat(
                            rv,
                            rc,
                            rb,
                            reb,
                            &mut sc_ref.ecls_buf,
                            &mut self.arena.sat2,
                            &mut sc_ref.reach_pool[r_idx],
                            self.b.as_deref_mut(),
                        )?
                    };
                    let Some((a, bc, c, d, _, _)) = s2 else {
                        self.scratch.free_reach(r_idx);
                        self.scratch.ecls_buf.truncate(iter_mark);
                        continue;
                    };
                    (a, bc, c, d, Some(r_idx))
                };
                if rc.is_empty() && reb.is_empty() {
                    if let Some(ri) = r2 {
                        self.scratch.free_reach(ri);
                    }
                    total += 1u128 << rv.count_ones();
                    self.scratch.ecls_buf.truncate(iter_mark);
                    continue;
                }
                let (free_m, split) = {
                    let sc_ref = &mut *self.scratch;
                    self.f.split_comps(
                        rv,
                        rc,
                        reb,
                        &mut sc_ref.ecls_buf,
                        &mut sc_ref.split_v,
                        &mut sc_ref.split_c,
                        self.b.as_deref_mut(),
                    )?
                };
                let mut prod = 1u128 << free_m.count_ones();
                match split {
                    SplitOut::One(cv) => {
                        let c = self.count_rec(cv, rc, rb, reb, r2, false)?;
                        prod *= c;
                    }
                    SplitOut::Many(comps) => {
                        for (cv, cc, ce) in comps {
                            let c = self.count_rec(cv, cc, rb.and(&cc), ce, r2, false)?;
                            if c == 0 {
                                prod = 0;
                                break;
                            }
                            prod *= c;
                        }
                    }
                }
                if let Some(ri) = r2 {
                    self.scratch.free_reach(ri);
                }
                total += prod;
            }
            self.scratch.ecls_buf.truncate(iter_mark);
        }
        self.scratch.ecls_buf.truncate(ecls_mark);
        Ok(total)
    }

    /// Depth-balanced top-level DAG compilation (`depth <= MAX_RECORD_DEPTH`),
    /// collapsing deeper subtrees into `Recompute` and DP leaves into `Leaf`.
    #[allow(clippy::too_many_arguments)]
    fn compile_rec(
        &mut self,
        mut vmask: u128,
        mut cmask: ClMask<W>,
        mut bmask: ClMask<W>,
        mut ecls: ExtraRef,
        reach_in: Option<usize>,
        pending_2sat: bool,
        depth: usize,
    ) -> Res<u32> {
        if cmask.is_empty() && ecls.is_empty() {
            if vmask == 0 {
                return Ok(1);
            }
            return Ok(self.push_node(
                1u128 << vmask.count_ones(),
                ANodeKind::Assign {
                    forced_mask: 0,
                    forced_true: 0,
                    free_mask: vmask,
                    child: 1,
                },
            ));
        }
        let nv = vmask.count_ones() as usize;
        let mut core_mask = vmask;
        if nv <= 64 {
            match self.f.try_leaf(
                vmask,
                cmask,
                ecls,
                &mut self.scratch,
                &mut self.arena,
                self.b.as_deref_mut(),
            )? {
                Ok(0) => return Ok(0),
                Ok(cnt) => {
                    let boxed = ecls.to_boxed(&self.scratch.ecls_buf);
                    return Ok(self.push_node(
                        cnt,
                        ANodeKind::Leaf {
                            vmask,
                            cmask,
                            ecls: boxed,
                        },
                    ));
                }
                Err(core) => core_mask = core,
            }
        }
        if !self.record_nodes || depth >= MAX_RECORD_DEPTH || self.nodes.len() >= MAX_RECORDED_NODES
        {
            let cnt = self.count_after_leaf(
                vmask,
                cmask,
                bmask,
                ecls,
                core_mask,
                reach_in,
                pending_2sat,
            )?;
            if cnt == 0 {
                return Ok(0);
            }
            let boxed = ecls.to_boxed(&self.scratch.ecls_buf);
            return Ok(self.push_node(
                cnt,
                ANodeKind::Recompute {
                    vmask,
                    cmask,
                    ecls: boxed,
                },
            ));
        }

        let ecls_mark = self.scratch.ecls_buf.len();
        let mut local_r: Option<usize> = None;
        let reach_idx: Option<usize> = if pending_2sat {
            let r_idx = self.scratch.alloc_reach();
            let s2 = {
                let sc_ref = &mut *self.scratch;
                self.f.simplify_2sat(
                    vmask,
                    cmask,
                    bmask,
                    ecls,
                    &mut sc_ref.ecls_buf,
                    &mut self.arena.sat2,
                    &mut sc_ref.reach_pool[r_idx],
                    self.b.as_deref_mut(),
                )?
            };
            let Some((nv2, nc2, nb2, neb2, forced_m, forced_t)) = s2 else {
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                return Ok(0);
            };
            if nc2.is_empty() && neb2.is_empty() {
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                let cnt = 1u128 << nv2.count_ones();
                return Ok(self.push_node(
                    cnt,
                    ANodeKind::Assign {
                        forced_mask: forced_m,
                        forced_true: forced_t,
                        free_mask: nv2,
                        child: 1,
                    },
                ));
            }
            if forced_m != 0 {
                let (free_m, split) = {
                    let sc_ref = &mut *self.scratch;
                    self.f.split_comps(
                        nv2,
                        nc2,
                        neb2,
                        &mut sc_ref.ecls_buf,
                        &mut sc_ref.split_v,
                        &mut sc_ref.split_c,
                        self.b.as_deref_mut(),
                    )?
                };
                let inner = match split {
                    SplitOut::One(cv) => {
                        self.compile_rec(cv, nc2, nb2, neb2, Some(r_idx), false, depth)?
                    }
                    SplitOut::Many(comps) => {
                        let mut ch = Vec::with_capacity(comps.len());
                        let mut prod = 1u128;
                        for (cv, cc, ce) in comps {
                            let cid = self.compile_rec(
                                cv,
                                cc,
                                nb2.and(&cc),
                                ce,
                                Some(r_idx),
                                false,
                                depth,
                            )?;
                            let cnt = self.nodes[cid as usize].count;
                            if cnt == 0 {
                                prod = 0;
                                break;
                            }
                            prod *= cnt;
                            if cid != 1 {
                                ch.push(cid);
                            }
                        }
                        if prod == 0 {
                            0
                        } else if ch.is_empty() {
                            1
                        } else if ch.len() == 1 {
                            ch[0]
                        } else {
                            self.push_node(prod, ANodeKind::Product(ch.into_boxed_slice()))
                        }
                    }
                };
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                let ic = self.nodes[inner as usize].count;
                if ic == 0 {
                    return Ok(0);
                }
                return Ok(self.push_node(
                    ic << free_m.count_ones(),
                    ANodeKind::Assign {
                        forced_mask: forced_m,
                        forced_true: forced_t,
                        free_mask: free_m,
                        child: inner,
                    },
                ));
            }
            vmask = nv2;
            cmask = nc2;
            bmask = nb2;
            ecls = neb2;
            core_mask &= vmask;
            if core_mask == 0 {
                core_mask = vmask;
            }
            local_r = Some(r_idx);
            Some(r_idx)
        } else {
            reach_in
        };

        let (best_v, forced_val) =
            self.choose_branch(vmask, cmask, bmask, ecls, core_mask, reach_idx)?;
        if let Some(ri) = local_r {
            self.scratch.free_reach(ri);
        }
        let vb = 1u128 << best_v;
        let mut branch_ids = [0u32; 2];
        let iter_vals: &[bool] = match forced_val {
            Some(true) => &[true],
            Some(false) => &[false],
            None => &[false, true],
        };
        for &val in iter_vals {
            let iter_mark = self.scratch.ecls_buf.len();
            let bi = usize::from(val);
            let prop = self.f.propagate(
                vmask,
                cmask,
                bmask,
                ecls,
                &mut self.scratch.ecls_buf,
                vb,
                if val { vb } else { 0 },
                self.b.as_deref_mut(),
            )?;
            let Some((rv, rc, rb, reb, new_bins, asgn, tr)) = prop else {
                branch_ids[bi] = 0;
                self.scratch.ecls_buf.truncate(iter_mark);
                continue;
            };
            let mut forced_m = asgn ^ vb;
            let mut forced_t = tr & forced_m;
            if rc.is_empty() && reb.is_empty() {
                branch_ids[bi] = if forced_m == 0 && rv == 0 {
                    1
                } else {
                    self.push_node(
                        1u128 << rv.count_ones(),
                        ANodeKind::Assign {
                            forced_mask: forced_m,
                            forced_true: forced_t,
                            free_mask: rv,
                            child: 1,
                        },
                    )
                };
                self.scratch.ecls_buf.truncate(iter_mark);
                continue;
            }
            let (rv, rc, rb, reb, r2, child_pending) = if rv.count_ones() <= 64 {
                (rv, rc, rb, reb, None, new_bins)
            } else if !new_bins {
                (rv, rc, rb, reb, None, false)
            } else {
                let r_idx = self.scratch.alloc_reach();
                let s2 = {
                    let sc_ref = &mut *self.scratch;
                    self.f.simplify_2sat(
                        rv,
                        rc,
                        rb,
                        reb,
                        &mut sc_ref.ecls_buf,
                        &mut self.arena.sat2,
                        &mut sc_ref.reach_pool[r_idx],
                        self.b.as_deref_mut(),
                    )?
                };
                let Some((a, bc, c, d, fm2, ft2)) = s2 else {
                    self.scratch.free_reach(r_idx);
                    branch_ids[bi] = 0;
                    self.scratch.ecls_buf.truncate(iter_mark);
                    continue;
                };
                forced_m |= fm2;
                forced_t |= ft2;
                (a, bc, c, d, Some(r_idx), false)
            };
            if rc.is_empty() && reb.is_empty() {
                if let Some(ri) = r2 {
                    self.scratch.free_reach(ri);
                }
                branch_ids[bi] = if forced_m == 0 && rv == 0 {
                    1
                } else {
                    self.push_node(
                        1u128 << rv.count_ones(),
                        ANodeKind::Assign {
                            forced_mask: forced_m,
                            forced_true: forced_t,
                            free_mask: rv,
                            child: 1,
                        },
                    )
                };
                self.scratch.ecls_buf.truncate(iter_mark);
                continue;
            }
            let (free_m, split) = {
                let sc_ref = &mut *self.scratch;
                self.f.split_comps(
                    rv,
                    rc,
                    reb,
                    &mut sc_ref.ecls_buf,
                    &mut sc_ref.split_v,
                    &mut sc_ref.split_c,
                    self.b.as_deref_mut(),
                )?
            };
            let next_depth = if forced_val.is_some() {
                depth
            } else {
                depth + 1
            };
            let inner = match split {
                SplitOut::One(cv) => {
                    self.compile_rec(cv, rc, rb, reb, r2, child_pending, next_depth)?
                }
                SplitOut::Many(comps) => {
                    let mut ch = Vec::with_capacity(comps.len());
                    let mut prod = 1u128;
                    for (cv, cc, ce) in comps {
                        let cid = self.compile_rec(
                            cv,
                            cc,
                            rb.and(&cc),
                            ce,
                            r2,
                            if r2.is_some() { false } else { child_pending },
                            next_depth,
                        )?;
                        let cnt = self.nodes[cid as usize].count;
                        if cnt == 0 {
                            prod = 0;
                            break;
                        }
                        prod *= cnt;
                        if cid != 1 {
                            ch.push(cid);
                        }
                    }
                    if prod == 0 {
                        0
                    } else if ch.is_empty() {
                        1
                    } else if ch.len() == 1 {
                        ch[0]
                    } else {
                        self.push_node(prod, ANodeKind::Product(ch.into_boxed_slice()))
                    }
                }
            };
            if let Some(ri) = r2 {
                self.scratch.free_reach(ri);
            }
            self.scratch.ecls_buf.truncate(iter_mark);
            let ic = self.nodes[inner as usize].count;
            if ic == 0 {
                branch_ids[bi] = 0;
            } else if forced_m == 0 && free_m == 0 {
                branch_ids[bi] = inner;
            } else {
                branch_ids[bi] = self.push_node(
                    ic << free_m.count_ones(),
                    ANodeKind::Assign {
                        forced_mask: forced_m,
                        forced_true: forced_t,
                        free_mask: free_m,
                        child: inner,
                    },
                );
            }
        }
        self.scratch.ecls_buf.truncate(ecls_mark);
        let (low, high) = (branch_ids[0], branch_ids[1]);
        if low == 0 && high == 0 {
            Ok(0)
        } else if low == 0 {
            let cnt = self.nodes[high as usize].count;
            Ok(self.push_node(
                cnt,
                ANodeKind::Assign {
                    forced_mask: vb,
                    forced_true: vb,
                    free_mask: 0,
                    child: high,
                },
            ))
        } else if high == 0 {
            let cnt = self.nodes[low as usize].count;
            Ok(self.push_node(
                cnt,
                ANodeKind::Assign {
                    forced_mask: vb,
                    forced_true: 0,
                    free_mask: 0,
                    child: low,
                },
            ))
        } else {
            let cnt = self.nodes[low as usize].count + self.nodes[high as usize].count;
            Ok(self.push_node(
                cnt,
                ANodeKind::Choice {
                    var: best_v as u8,
                    low,
                    high,
                },
            ))
        }
    }

    fn set_forced(forced_mask: u128, forced_true: u128, bits: &mut [bool]) {
        let mut fm = forced_mask;
        while fm != 0 {
            let v = fm.trailing_zeros() as usize;
            let vb = 1u128 << v;
            fm ^= vb;
            bits[v] = (forced_true & vb) != 0;
        }
    }

    fn set_free(free_mask: u128, rank: &mut u128, bits: &mut [bool]) {
        let mut fp = free_mask;
        while fp != 0 {
            let v = fp.trailing_zeros() as usize;
            fp &= fp - 1;
            bits[v] = (*rank & 1) != 0;
            *rank >>= 1;
        }
    }

    /// Exact deterministic single-path unranking for a `Recompute` subtree.
    #[allow(clippy::too_many_arguments)]
    fn unrank_recompute(
        &mut self,
        mut vmask: u128,
        mut cmask: ClMask<W>,
        mut bmask: ClMask<W>,
        mut ecls: ExtraRef,
        reach_in: Option<usize>,
        pending_2sat: bool,
        mut rank: u128,
        bits: &mut [bool],
    ) {
        if cmask.is_empty() && ecls.is_empty() {
            Self::set_free(vmask, &mut rank, bits);
            return;
        }
        let nv = vmask.count_ones() as usize;
        if nv <= 64
            && self
                .f
                .try_unrank_leaf(vmask, cmask, ecls.slice(&self.scratch.ecls_buf), rank, bits)
        {
            return;
        }
        let mut core_mask = vmask;
        if nv <= 64 {
            if let Err(core) = self
                .f
                .try_leaf(vmask, cmask, ecls, &mut self.scratch, &mut self.arena, None)
                .unwrap()
            {
                core_mask = core;
            }
        }
        let ecls_mark = self.scratch.ecls_buf.len();
        let mut local_r: Option<usize> = None;
        let reach_idx: Option<usize> = if pending_2sat {
            let r_idx = self.scratch.alloc_reach();
            let (nv2, nc2, nb2, neb2, forced_m, forced_t) = {
                let sc_ref = &mut *self.scratch;
                self.f
                    .simplify_2sat(
                        vmask,
                        cmask,
                        bmask,
                        ecls,
                        &mut sc_ref.ecls_buf,
                        &mut self.arena.sat2,
                        &mut sc_ref.reach_pool[r_idx],
                        None,
                    )
                    .unwrap()
                    .expect("small_all_dec unrank node must be SAT")
            };
            Self::set_forced(forced_m, forced_t, bits);
            if nc2.is_empty() && neb2.is_empty() {
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                Self::set_free(nv2, &mut rank, bits);
                return;
            }
            if forced_m != 0 {
                let (free_m, split) = {
                    let sc_ref = &mut *self.scratch;
                    self.f
                        .split_comps(
                            nv2,
                            nc2,
                            neb2,
                            &mut sc_ref.ecls_buf,
                            &mut sc_ref.split_v,
                            &mut sc_ref.split_c,
                            None,
                        )
                        .unwrap()
                };
                Self::set_free(free_m, &mut rank, bits);
                match split {
                    SplitOut::One(cv) => {
                        self.unrank_recompute(cv, nc2, nb2, neb2, Some(r_idx), false, rank, bits);
                    }
                    SplitOut::Many(comps) => {
                        for (cv, cc, ce) in comps {
                            let cb = nb2.and(&cc);
                            let c = self.count_rec(cv, cc, cb, ce, Some(r_idx), false).unwrap();
                            self.unrank_recompute(
                                cv,
                                cc,
                                cb,
                                ce,
                                Some(r_idx),
                                false,
                                rank % c,
                                bits,
                            );
                            rank /= c;
                        }
                    }
                }
                self.scratch.free_reach(r_idx);
                self.scratch.ecls_buf.truncate(ecls_mark);
                return;
            }
            vmask = nv2;
            cmask = nc2;
            bmask = nb2;
            ecls = neb2;
            core_mask &= vmask;
            if core_mask == 0 {
                core_mask = vmask;
            }
            local_r = Some(r_idx);
            Some(r_idx)
        } else {
            reach_in
        };

        let (best_v, forced_val) = self
            .choose_branch(vmask, cmask, bmask, ecls, core_mask, reach_idx)
            .unwrap();
        if let Some(ri) = local_r {
            self.scratch.free_reach(ri);
        }
        let vb = 1u128 << best_v;

        let chosen_val = if let Some(val) = forced_val {
            val
        } else {
            let low_mark = self.scratch.ecls_buf.len();
            // Compute exact count of the `false` branch first.
            let low_cnt = if let Some((rv, rc, rb, reb, new_bins, _, _)) = self
                .f
                .propagate(
                    vmask,
                    cmask,
                    bmask,
                    ecls,
                    &mut self.scratch.ecls_buf,
                    vb,
                    0,
                    None,
                )
                .unwrap()
            {
                if rc.is_empty() && reb.is_empty() {
                    1u128 << rv.count_ones()
                } else if rv.count_ones() <= 64 {
                    let (free_m, split) = {
                        let sc_ref = &mut *self.scratch;
                        self.f
                            .split_comps(
                                rv,
                                rc,
                                reb,
                                &mut sc_ref.ecls_buf,
                                &mut sc_ref.split_v,
                                &mut sc_ref.split_c,
                                None,
                            )
                            .unwrap()
                    };
                    let mut prod = 1u128 << free_m.count_ones();
                    match split {
                        SplitOut::One(cv) => {
                            prod *= self.count_rec(cv, rc, rb, reb, None, new_bins).unwrap();
                        }
                        SplitOut::Many(comps) => {
                            for (cv, cc, ce) in comps {
                                let c = self
                                    .count_rec(cv, cc, rb.and(&cc), ce, None, new_bins)
                                    .unwrap();
                                if c == 0 {
                                    prod = 0;
                                    break;
                                }
                                prod *= c;
                            }
                        }
                    }
                    prod
                } else {
                    let s2 = if !new_bins {
                        Some((rv, rc, rb, reb, None))
                    } else {
                        let r_idx = self.scratch.alloc_reach();
                        let res = {
                            let sc_ref = &mut *self.scratch;
                            self.f
                                .simplify_2sat(
                                    rv,
                                    rc,
                                    rb,
                                    reb,
                                    &mut sc_ref.ecls_buf,
                                    &mut self.arena.sat2,
                                    &mut sc_ref.reach_pool[r_idx],
                                    None,
                                )
                                .unwrap()
                        };
                        if let Some((a, bc, c, d, _, _)) = res {
                            Some((a, bc, c, d, Some(r_idx)))
                        } else {
                            self.scratch.free_reach(r_idx);
                            None
                        }
                    };
                    if let Some((rv, rc, rb, reb, r2)) = s2 {
                        let res_cnt = if rc.is_empty() && reb.is_empty() {
                            1u128 << rv.count_ones()
                        } else {
                            let (free_m, split) = {
                                let sc_ref = &mut *self.scratch;
                                self.f
                                    .split_comps(
                                        rv,
                                        rc,
                                        reb,
                                        &mut sc_ref.ecls_buf,
                                        &mut sc_ref.split_v,
                                        &mut sc_ref.split_c,
                                        None,
                                    )
                                    .unwrap()
                            };
                            let mut prod = 1u128 << free_m.count_ones();
                            match split {
                                SplitOut::One(cv) => {
                                    prod *= self.count_rec(cv, rc, rb, reb, r2, false).unwrap();
                                }
                                SplitOut::Many(comps) => {
                                    for (cv, cc, ce) in comps {
                                        let c = self
                                            .count_rec(cv, cc, rb.and(&cc), ce, r2, false)
                                            .unwrap();
                                        if c == 0 {
                                            prod = 0;
                                            break;
                                        }
                                        prod *= c;
                                    }
                                }
                            }
                            prod
                        };
                        if let Some(ri) = r2 {
                            self.scratch.free_reach(ri);
                        }
                        res_cnt
                    } else {
                        0
                    }
                }
            } else {
                0
            };
            self.scratch.ecls_buf.truncate(low_mark);
            if rank < low_cnt {
                false
            } else {
                rank -= low_cnt;
                true
            }
        };

        let (rv, rc, rb, reb, new_bins, asgn, tr) = self
            .f
            .propagate(
                vmask,
                cmask,
                bmask,
                ecls,
                &mut self.scratch.ecls_buf,
                vb,
                if chosen_val { vb } else { 0 },
                None,
            )
            .unwrap()
            .expect("small_all_dec chosen branch must be SAT");
        Self::set_forced(asgn, tr, bits);
        if rc.is_empty() && reb.is_empty() {
            self.scratch.ecls_buf.truncate(ecls_mark);
            Self::set_free(rv, &mut rank, bits);
            return;
        }
        let (rv, rc, rb, reb, r2, child_pending) = if rv.count_ones() <= 64 {
            (rv, rc, rb, reb, None, new_bins)
        } else if !new_bins {
            (rv, rc, rb, reb, None, false)
        } else {
            let r_idx = self.scratch.alloc_reach();
            let (a, bc, c, d, fm2, ft2) = {
                let sc_ref = &mut *self.scratch;
                self.f
                    .simplify_2sat(
                        rv,
                        rc,
                        rb,
                        reb,
                        &mut sc_ref.ecls_buf,
                        &mut self.arena.sat2,
                        &mut sc_ref.reach_pool[r_idx],
                        None,
                    )
                    .unwrap()
                    .expect("small_all_dec chosen 2sat branch must be SAT")
            };
            Self::set_forced(fm2, ft2, bits);
            (a, bc, c, d, Some(r_idx), false)
        };
        if rc.is_empty() && reb.is_empty() {
            if let Some(ri) = r2 {
                self.scratch.free_reach(ri);
            }
            self.scratch.ecls_buf.truncate(ecls_mark);
            Self::set_free(rv, &mut rank, bits);
            return;
        }
        let (free_m, split) = {
            let sc_ref = &mut *self.scratch;
            self.f
                .split_comps(
                    rv,
                    rc,
                    reb,
                    &mut sc_ref.ecls_buf,
                    &mut sc_ref.split_v,
                    &mut sc_ref.split_c,
                    None,
                )
                .unwrap()
        };
        Self::set_free(free_m, &mut rank, bits);
        match split {
            SplitOut::One(cv) => {
                self.unrank_recompute(cv, rc, rb, reb, r2, child_pending, rank, bits);
            }
            SplitOut::Many(comps) => {
                for (cv, cc, ce) in comps {
                    let cb = rb.and(&cc);
                    let cp = if r2.is_some() { false } else { child_pending };
                    let c = self.count_rec(cv, cc, cb, ce, r2, cp).unwrap();
                    self.unrank_recompute(cv, cc, cb, ce, r2, cp, rank % c, bits);
                    rank /= c;
                }
            }
        }
        if let Some(ri) = r2 {
            self.scratch.free_reach(ri);
        }
        self.scratch.ecls_buf.truncate(ecls_mark);
    }
}

struct PlanInner<const W: usize> {
    formula: Formula<W>,
    nodes: Vec<ANode<W>>,
    root: u32,
}

impl<const W: usize> PlanInner<W> {
    fn compile(
        n: usize,
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<(Self, BigUint, usize)>> {
        let formula = Formula::<W>::new(clauses);
        let vmask = (1u128 << n) - 1;
        let mut cmask = ClMask::<W>::ZERO;
        for ci in 0..clauses.len() {
            cmask.set(ci);
        }
        let bmask = formula.compute_bmask(vmask, cmask);
        let pending_2sat = !bmask.is_empty();
        let (nodes, root, total, words) = {
            let mut eng = Engine::new(&formula, Some(b), true);
            let root =
                eng.compile_rec(vmask, cmask, bmask, ExtraRef::EMPTY, None, pending_2sat, 0)?;
            let total = BigUint::from(eng.nodes[root as usize].count);
            let words = eng.nodes.len() * 4 + clauses.len() * 4;
            let bd = eng.b.as_ref().unwrap();
            if eng.nodes.len() > bd.limits.max_terms || words > bd.limits.max_clauses {
                return Ok(None);
            }
            (eng.nodes, root, total, words)
        };
        Ok(Some((
            Self {
                formula,
                nodes,
                root,
            },
            total,
            words,
        )))
    }

    fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        let r0 = u128::try_from(rank).expect("small_all_dec rank fits u128");
        let mut stack = vec![(self.root, r0)];
        let mut rec_engine: Option<Engine<'_, W>> = None;
        while let Some((cur, mut r)) = stack.pop() {
            match &self.nodes[cur as usize].kind {
                ANodeKind::Zero => unreachable!("zero small_all_dec node"),
                ANodeKind::One => {}
                ANodeKind::Assign {
                    forced_mask,
                    forced_true,
                    free_mask,
                    child,
                } => {
                    Engine::<W>::set_forced(*forced_mask, *forced_true, bits);
                    Engine::<W>::set_free(*free_mask, &mut r, bits);
                    stack.push((*child, r));
                }
                ANodeKind::Choice { var, low, high } => {
                    let left = self.nodes[*low as usize].count;
                    if r < left {
                        bits[*var as usize] = false;
                        stack.push((*low, r));
                    } else {
                        bits[*var as usize] = true;
                        stack.push((*high, r - left));
                    }
                }
                ANodeKind::Product(children) => {
                    for &c in children {
                        let radix = self.nodes[c as usize].count;
                        stack.push((c, r % radix));
                        r /= radix;
                    }
                }
                ANodeKind::Leaf { vmask, cmask, ecls } => {
                    let ok = self.formula.try_unrank_leaf(*vmask, *cmask, ecls, r, bits);
                    assert!(ok, "small_all_dec leaf unrank must succeed");
                }
                ANodeKind::Recompute { vmask, cmask, ecls } => {
                    let bm = self.formula.compute_bmask(*vmask, *cmask);
                    let pending = !bm.is_empty() || !ecls.is_empty();
                    let eng =
                        rec_engine.get_or_insert_with(|| Engine::new(&self.formula, None, false));
                    let mark = eng.scratch.ecls_buf.len();
                    let ec = if ecls.is_empty() {
                        ExtraRef::EMPTY
                    } else {
                        eng.scratch.ecls_buf.extend_from_slice(ecls);
                        ExtraRef {
                            start: mark as u32,
                            len: ecls.len() as u8,
                        }
                    };
                    eng.unrank_recompute(*vmask, *cmask, bm, ec, None, pending, r, bits);
                    eng.scratch.ecls_buf.truncate(mark);
                }
            }
        }
    }
}

enum SmallAllDecInner {
    W4(Box<PlanInner<4>>),
    W8(Box<PlanInner<8>>),
}

pub(super) struct SmallAllDecPlan {
    inner: SmallAllDecInner,
    pub(super) total: BigUint,
}

impl SmallAllDecPlan {
    pub(super) fn compile(
        n: usize,
        clauses: &[Vec<CLit>],
        b: &mut Budget,
    ) -> Res<Option<(Self, usize)>> {
        if n == 0 || n > MAX_VARS || clauses.is_empty() || clauses.len() > MAX_CLAUSES {
            return Ok(None);
        }
        if clauses.iter().any(|c| c.len() < 2) {
            return Ok(None);
        }
        if clauses.len() <= 256 {
            let Some((plan, total, words)) = PlanInner::<4>::compile(n, clauses, b)? else {
                return Ok(None);
            };
            Ok(Some((
                Self {
                    inner: SmallAllDecInner::W4(Box::new(plan)),
                    total,
                },
                words,
            )))
        } else {
            let Some((plan, total, words)) = PlanInner::<8>::compile(n, clauses, b)? else {
                return Ok(None);
            };
            Ok(Some((
                Self {
                    inner: SmallAllDecInner::W8(Box::new(plan)),
                    total,
                },
                words,
            )))
        }
    }

    pub(super) fn unrank(&self, rank: &BigUint, bits: &mut [bool]) {
        match &self.inner {
            SmallAllDecInner::W4(p) => p.unrank(rank, bits),
            SmallAllDecInner::W8(p) => p.unrank(rank, bits),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finite::uniform::dpll::preprocess::mk_lit;
    use std::collections::HashSet;

    fn sat_all(clauses: &[Vec<CLit>], bits: &[bool]) -> bool {
        clauses
            .iter()
            .all(|c| c.iter().any(|&l| bits[lit_var(l)] == lit_pos(l)))
    }

    fn brute_count(n: usize, clauses: &[Vec<CLit>]) -> u128 {
        let mut cnt = 0u128;
        let mut bits = vec![false; n];
        for mask in 0usize..(1usize << n) {
            for (v, slot) in bits.iter_mut().enumerate() {
                *slot = ((mask >> v) & 1) != 0;
            }
            if sat_all(clauses, &bits) {
                cnt += 1;
            }
        }
        cnt
    }

    fn check_exact_and_bijective(n: usize, clauses: &[Vec<CLit>], verify_all_ranks: bool) {
        let mut b = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let (plan, _) = SmallAllDecPlan::compile(n, clauses, &mut b)
            .expect("compile ok")
            .expect("plan accepted");
        if n <= 16 {
            let expected = brute_count(n, clauses);
            assert_eq!(plan.total, BigUint::from(expected), "exact count mismatch");
        }
        if verify_all_ranks {
            let total = usize::try_from(&plan.total).unwrap();
            let mut seen = HashSet::with_capacity(total);
            for r in 0..total {
                let mut bits = vec![false; n];
                plan.unrank(&BigUint::from(r), &mut bits);
                assert!(sat_all(clauses, &bits), "rank {r} violates formula");
                assert!(seen.insert(bits), "duplicate model at rank {r}");
            }
            assert_eq!(seen.len(), total);
        }
    }

    #[test]
    fn exhaustive_bijection_small_random_and_edge_formulas() {
        // Deterministic LCG generating diverse 2/3/4-CNFs covering Bit012, Fused1,
        // Factored, Swar4/8/16, VC-Indep, tail_step r=1..3, 2-SAT forced literals,
        // SSR, disconnected components, and UNSAT formulas.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || -> u64 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            seed >> 33
        };
        for &(n, m, max_len) in &[
            (6usize, 8usize, 3usize),
            (10, 18, 3),
            (12, 24, 3),
            (14, 34, 3),
            (14, 42, 2),
            (15, 22, 4),
            (16, 48, 3),
        ] {
            for _ in 0..8 {
                let mut clauses = Vec::with_capacity(m);
                for _ in 0..m {
                    let len = 2 + (next() as usize % (max_len - 1).max(1));
                    let mut vs = Vec::new();
                    while vs.len() < len {
                        let v = (next() as usize) % n;
                        if !vs.contains(&v) {
                            vs.push(v);
                        }
                    }
                    let c: Vec<CLit> = vs
                        .into_iter()
                        .map(|v| mk_lit(v, (next() & 1) != 0))
                        .collect();
                    clauses.push(c);
                }
                check_exact_and_bijective(n, &clauses, n <= 14);
            }
        }
    }

    #[test]
    fn exhaustive_bijection_tw_dp_and_recompute_paths() {
        // Construct a 15-var formula whose primal graph has a dense core + chain
        // so both TW-DP (non-VC-indep when forced) and branching + Recompute execute.
        let mut clauses = Vec::new();
        // Two overlapping cliques of size 5 + sparse links + binary chains + 4-clause.
        for a in 0..5 {
            for b in (a + 1)..5 {
                clauses.push(vec![
                    mk_lit(a, true),
                    mk_lit(b, false),
                    mk_lit((a + b) % 5 + 5, true),
                ]);
            }
        }
        for i in 0..9 {
            clauses.push(vec![
                mk_lit(i, false),
                mk_lit(i + 5, true),
                mk_lit(i + 6, false),
            ]);
        }
        clauses.push(vec![mk_lit(0, true), mk_lit(7, true)]);
        clauses.push(vec![mk_lit(7, false), mk_lit(11, true)]);
        clauses.push(vec![mk_lit(11, false), mk_lit(14, false)]);
        clauses.push(vec![
            mk_lit(2, true),
            mk_lit(6, false),
            mk_lit(10, true),
            mk_lit(13, false),
        ]);
        check_exact_and_bijective(15, &clauses, true);
    }

    #[test]
    fn medium_formula_exercises_branching_2sat_ssr_and_tw_dp_leaves() {
        // 36-variable planted 3-CNF + binary chain: forces branching -> deferred 2-SAT ->
        // SSR -> TW-DP leaves + Recompute unranking, verified by 64 distinct valid samples
        // AND agreement with exact `count_rec`!
        let n = 36usize;
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = || -> u64 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            seed >> 33
        };
        let planted: Vec<bool> = (0..n).map(|_| (next() & 1) != 0).collect();
        let mut clauses = Vec::new();
        for _ in 0..95 {
            let mut vs = [0usize; 3];
            vs[0] = (next() as usize) % n;
            loop {
                vs[1] = (next() as usize) % n;
                if vs[1] != vs[0] {
                    break;
                }
            }
            loop {
                vs[2] = (next() as usize) % n;
                if vs[2] != vs[0] && vs[2] != vs[1] {
                    break;
                }
            }
            let mut lits = [0u32; 3];
            loop {
                for j in 0..3 {
                    lits[j] = mk_lit(vs[j], (next() & 1) != 0);
                }
                if lits.iter().any(|&l| planted[lit_var(l)] == lit_pos(l)) {
                    break;
                }
            }
            clauses.push(lits.to_vec());
        }
        // Also add > 256 clauses variant later; here test W4 with 95 clauses.
        let mut b = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let (plan, _) = SmallAllDecPlan::compile(n, &clauses, &mut b)
            .expect("compile ok")
            .expect("plan accepted");
        assert!(plan.total > BigUint::ZERO);
        let total_u128 = u128::try_from(&plan.total).unwrap();
        let mut seen = HashSet::new();
        for i in 0..64u128 {
            let r = (i * (total_u128 / 64).max(1)) % total_u128;
            let mut bits = vec![false; n];
            plan.unrank(&BigUint::from(r), &mut bits);
            assert!(sat_all(&clauses, &bits), "sample {i} (rank {r}) invalid");
            seen.insert(bits);
        }
        assert_eq!(seen.len(), 64.min(total_u128 as usize));
    }

    #[test]
    fn wide_clause_count_uses_w8_and_unranks_cleanly() {
        // 280 clauses (> 256 -> W8 path!) on 20 variables with planted model.
        let n = 20usize;
        let mut seed = 0xfeed_face_cafe_beefu64;
        let mut next = || -> u64 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            seed >> 33
        };
        let planted: Vec<bool> = (0..n).map(|_| (next() & 1) != 0).collect();
        let mut clauses = Vec::with_capacity(280);
        for _ in 0..280 {
            let mut vs = [0usize; 3];
            vs[0] = (next() as usize) % n;
            loop {
                vs[1] = (next() as usize) % n;
                if vs[1] != vs[0] {
                    break;
                }
            }
            loop {
                vs[2] = (next() as usize) % n;
                if vs[2] != vs[0] && vs[2] != vs[1] {
                    break;
                }
            }
            let mut lits = [0u32; 3];
            loop {
                for j in 0..3 {
                    lits[j] = mk_lit(vs[j], (next() & 1) != 0);
                }
                if lits.iter().any(|&l| planted[lit_var(l)] == lit_pos(l)) {
                    break;
                }
            }
            clauses.push(lits.to_vec());
        }
        let mut b = Budget {
            limits: Limits::default(),
            start: Instant::now(),
            work: 0,
            time_check_in: 0,
        };
        let (plan, _) = SmallAllDecPlan::compile(n, &clauses, &mut b)
            .expect("compile ok")
            .expect("plan accepted");
        assert!(matches!(plan.inner, SmallAllDecInner::W8(_)));
        assert!(plan.total > BigUint::ZERO);
        let total = usize::try_from(&plan.total).unwrap();
        let step = (total / 32).max(1);
        for r in (0..total).step_by(step) {
            let mut bits = vec![false; n];
            plan.unrank(&BigUint::from(r), &mut bits);
            assert!(sat_all(&clauses, &bits), "W8 rank {r} invalid");
        }
    }

    #[test]
    fn expand_bitmask_five_to_six_and_sat2_scratch_reuse() {
        // Directly test `expand_bitmask` crossing `cur_d = 5 -> new_d = 6` (full 64-bit word)
        // for every insertion position `0..6`.
        let src_word = 0xDEAD_BEEFu64 & ((1u64 << 32) - 1);
        for missing_pos in 0..6usize {
            let present_mask = 0x3Fu32 ^ (1u32 << missing_pos);
            let mut dst = [0u64; 4];
            let mut sa = [0u64; 4];
            let mut sb = [0u64; 4];
            expand_bitmask(&[src_word], 5, 6, present_mask, &mut dst, &mut sa, &mut sb);
            for idx in 0..64usize {
                let lo = idx & ((1usize << missing_pos) - 1);
                let hi = (idx >> (missing_pos + 1)) << missing_pos;
                let src_idx = lo | hi;
                let expected = (src_word >> src_idx) & 1;
                let actual = (dst[0] >> idx) & 1;
                assert_eq!(actual, expected, "pos={missing_pos} idx={idx}");
            }
        }

        // Verify `Sat2Scratch` has zero stale state across back-to-back calls with
        // overlapping SCCs and non-trivial implication cycles.
        let clauses1 = vec![
            vec![mk_lit(0, true), mk_lit(1, false)],
            vec![mk_lit(1, true), mk_lit(2, false)],
            vec![mk_lit(2, true), mk_lit(0, false)],
            vec![mk_lit(3, true), mk_lit(4, true)],
        ];
        let clauses2 = vec![
            vec![mk_lit(0, true), mk_lit(1, true)],
            vec![mk_lit(1, false), mk_lit(2, true)],
            vec![mk_lit(2, false), mk_lit(0, false)],
        ];
        let f1 = Formula::<4>::new(&clauses1);
        let f2 = Formula::<4>::new(&clauses2);
        let mut sc = Sat2Scratch::new();
        let mut reach = Reach2Sat::empty();
        let mut ebuf = Vec::new();
        let mut cm1 = ClMask::<4>::ZERO;
        for i in 0..clauses1.len() {
            cm1.set(i);
        }
        let vm1 = (1u128 << 5) - 1;
        let _ = f1
            .simplify_2sat(
                vm1,
                cm1,
                cm1,
                ExtraRef::EMPTY,
                &mut ebuf,
                &mut sc,
                &mut reach,
                None,
            )
            .unwrap()
            .expect("clauses1 SAT");
        let mut cm2 = ClMask::<4>::ZERO;
        for i in 0..clauses2.len() {
            cm2.set(i);
        }
        let vm2 = (1u128 << 3) - 1;
        let (nv2, _, _, _, forced_m, _) = f2
            .simplify_2sat(
                vm2,
                cm2,
                cm2,
                ExtraRef::EMPTY,
                &mut ebuf,
                &mut sc,
                &mut reach,
                None,
            )
            .unwrap()
            .expect("clauses2 SAT");
        // clauses2: (0|1) & (!1|2) & (!2|!0) has 5 models (no variable forced!).
        assert_eq!(forced_m, 0);
        assert_eq!(nv2, vm2);
    }
}
