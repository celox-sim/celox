//! Unit tests for real/shortreal coverpoints, `type_option.real_interval`,
//! real operands on integral coverpoints, crosses with real coverpoints,
//! and CoverageDatabase persistence (IEEE 1800-2023 Clause 19).

use super::super::value::{
    decode_real_bits, encode_real_bits, float_key, float_of_key, real_key, real_of_key,
    shortreal_key, shortreal_of_key,
};
use super::*;

fn real_point_type(kind: RealKind) -> PointType {
    PointType {
        width: kind.width(),
        signed: false,
        four_state: false,
        members: Vec::new(),
        real: Some(kind),
    }
}

fn real_const(v: f64) -> Constant {
    let v = if v == 0.0 { 0.0 } else { v };
    Constant {
        ty: ValueType::real(),
        value: BigUint::from(v.to_bits()),
        mask: BigUint::ZERO,
    }
}

fn shortreal_const(v: f32) -> Constant {
    let v = if v == 0.0 { 0.0 } else { v };
    Constant {
        ty: ValueType::shortreal(),
        value: BigUint::from(v.to_bits()),
        mask: BigUint::ZERO,
    }
}

fn open_bins(name: &str, ranges: Vec<RangeDescriptor>) -> BinDescriptor {
    let mut b = bins(name, ranges);
    b.array = BinArray::Open;
    b
}

fn fixed_bins(name: &str, count: i64, ranges: Vec<RangeDescriptor>) -> BinDescriptor {
    let mut b = bins(name, ranges);
    b.array = BinArray::Fixed(Operand::Constant(int(count)));
    b
}

fn bin_names_and_hits(heap: &Heap, group_idx: usize, item_idx: usize) -> Vec<(String, u64)> {
    let report = heap.coverage_report();
    report.covergroups[group_idx].instances[0].items[item_idx]
        .bins
        .iter()
        .map(|b| (b.name.clone(), b.hits))
        .collect()
}

#[test]
fn real_key_bijection_is_strictly_order_preserving_without_zero_gap() {
    // IEEE-754 order-preserving key: -0.0 and +0.0 map to the same key,
    // and there is no gap between the largest negative subnormal and +0.0.
    assert_eq!(real_key(-0.0), real_key(0.0));
    assert_eq!(shortreal_key(-0.0), shortreal_key(0.0));
    assert_eq!(real_key(f64::NAN), None);
    assert_eq!(shortreal_key(f32::NAN), None);

    let min_neg_sub = f64::from_bits(0x8000_0000_0000_0001);
    let min_pos_sub = f64::from_bits(0x0000_0000_0000_0001);
    let k_neg = real_key(min_neg_sub).unwrap();
    let k_zero = real_key(0.0).unwrap();
    let k_pos = real_key(min_pos_sub).unwrap();
    assert_eq!(k_neg + 1, k_zero);
    assert_eq!(k_zero + 1, k_pos);

    let f32_neg_sub = f32::from_bits(0x8000_0001);
    let f32_pos_sub = f32::from_bits(0x0000_0001);
    assert_eq!(
        shortreal_key(f32_neg_sub).unwrap() + 1,
        shortreal_key(0.0).unwrap()
    );
    assert_eq!(
        shortreal_key(0.0).unwrap() + 1,
        shortreal_key(f32_pos_sub).unwrap()
    );

    let samples = [
        f64::NEG_INFINITY,
        -f64::MAX,
        -100.0,
        -1.5,
        -1.0,
        min_neg_sub,
        0.0,
        min_pos_sub,
        0.75,
        0.85,
        1.0,
        1.5,
        100.0,
        f64::MAX,
        f64::INFINITY,
    ];
    for pair in samples.windows(2) {
        let a = real_key(pair[0]).unwrap();
        let b = real_key(pair[1]).unwrap();
        assert!(a < b, "expected key({}) < key({})", pair[0], pair[1]);
        assert_eq!(real_of_key(a), pair[0]);
        assert_eq!(real_of_key(b), pair[1]);
        assert_eq!(real_key_to_bits(RealKind::Real, a), pair[0].to_bits());
    }

    let f32_samples = [
        f32::NEG_INFINITY,
        -f32::MAX,
        -2.5_f32,
        f32_neg_sub,
        0.0_f32,
        f32_pos_sub,
        0.5_f32,
        f32::MAX,
        f32::INFINITY,
    ];
    for pair in f32_samples.windows(2) {
        let a = shortreal_key(pair[0]).unwrap();
        let b = shortreal_key(pair[1]).unwrap();
        assert!(a < b);
        assert_eq!(shortreal_of_key(a), pair[0]);
        assert_eq!(shortreal_of_key(b), pair[1]);
        assert_eq!(
            real_key_to_bits(RealKind::Shortreal, u64::from(a)),
            u64::from(pair[0].to_bits())
        );
    }

    assert_eq!(
        float_of_key(RealKind::Real, float_key(RealKind::Real, 0.75).unwrap()),
        0.75
    );
    assert_eq!(
        decode_real_bits(
            RealKind::Shortreal,
            encode_real_bits(RealKind::Shortreal, 1.25)
        ),
        1.25
    );
}

#[test]
fn lrm_19_5_1_real_interval_open_arrays_and_boundaries() {
    let mut heap = Heap::new();
    // IEEE 1800-2023 19.5.1 cvp_a (default real_interval = 1.0) and cvp_b (real_interval = 0.01):
    // a1[] = {[0.75:0.85]} -> 1 bin ([0.75:0.85])
    // a3[] = {[1.0:5.0]}   -> 4 bins ([1:2), [2:3), [3:4), [4:5])
    // b1[] = {[0.75:0.85]} -> 10 bins ([0.75:0.76), ..., [0.84:0.85])
    // b2[] = {[0.902:0.935]} -> 4 bins ([0.902:0.912), [0.912:0.922), [0.922:0.932), [0.932:0.935])
    // b3[] = {0.902, 0.935}  -> 2 single-point bins
    let mut cvp_a = point(
        "cvp_a",
        real_point_type(RealKind::Real),
        vec![
            open_bins("a1", vec![range(real_const(0.75), real_const(0.85))]),
            open_bins("a3", vec![range(real_const(1.0), real_const(5.0))]),
        ],
    );
    // Uses default covergroup type_option.real_interval = 1.0.
    cvp_a.type_options.real_interval = None;

    let mut cvp_b = point(
        "cvp_b",
        real_point_type(RealKind::Real),
        vec![
            open_bins("b1", vec![range(real_const(0.75), real_const(0.85))]),
            open_bins("b2", vec![range(real_const(0.902), real_const(0.935))]),
            open_bins(
                "b3",
                vec![value(real_const(0.902)), value(real_const(0.935))],
            ),
        ],
    );
    cvp_b.type_options.real_interval = Some(0.01_f64.to_bits());

    let descriptor = group("cg_real", vec![cvp_a, cvp_b]);
    let key = register(&mut heap, descriptor);
    let obj = construct(&mut heap, key, &[]);

    // Check type_option.real_interval readback:
    // covergroup (item 0) = 1.0, cvp_a (item 1, inherited) = 1.0, cvp_b (item 2, overridden) = 0.01.
    let ri0 = f64::from_bits(call(
        &mut heap,
        op::GET_TYPE_OPTION,
        0,
        u64::from(TypeOptionId::RealInterval.code()),
        [key, 0, 0],
    ));
    let ri1 = f64::from_bits(call(
        &mut heap,
        op::GET_TYPE_OPTION,
        1,
        u64::from(TypeOptionId::RealInterval.code()),
        [key, 0, 0],
    ));
    let ri2 = f64::from_bits(call(
        &mut heap,
        op::GET_TYPE_OPTION,
        2,
        u64::from(TypeOptionId::RealInterval.code()),
        [key, 0, 0],
    ));
    assert_eq!(ri0, 1.0);
    assert_eq!(ri1, 1.0);
    assert_eq!(ri2, 0.01);

    // Verify exact bin counts: cvp_a has 1 + 4 = 5 bins; cvp_b has 10 + 4 + 2 = 16 bins.
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 5));
    assert_eq!(inst_counts(&mut heap, obj, 2), (0, 16));

    // Boundary check on b1:
    // 0.75 hits b1[0] ([0.75:0.76))
    // 0.76 hits b1[1] ([0.76:0.77)), NOT b1[0]
    // 0.85 hits b1[9] ([0.84:0.85])
    sample(&mut heap, obj, &[0.75_f64.to_bits(), 0.75_f64.to_bits()]);
    sample(&mut heap, obj, &[2.0_f64.to_bits(), 0.76_f64.to_bits()]);
    sample(&mut heap, obj, &[5.0_f64.to_bits(), 0.85_f64.to_bits()]);
    // 0.902 hits both b2[0] and b3[0] (two different bin declarations).
    sample(&mut heap, obj, &[1.0_f64.to_bits(), 0.902_f64.to_bits()]);

    let a_bins = bin_names_and_hits(&heap, 0, 0);
    assert_eq!(a_bins.len(), 5);
    assert_eq!(a_bins[0].1, 1); // a1[0.75:0.85]
    assert_eq!(a_bins[1].1, 1); // a3[1:2) hit by 1.0
    assert_eq!(a_bins[2].1, 1); // a3[2:3) hit by 2.0 (NOT a3[1:2))
    assert_eq!(a_bins[3].1, 0); // a3[3:4)
    assert_eq!(a_bins[4].1, 1); // a3[4:5] hit by 5.0

    let b_bins = bin_names_and_hits(&heap, 0, 1);
    assert_eq!(b_bins.len(), 16);
    assert_eq!(b_bins[0].1, 1); // b1[0.75:0.76)
    assert_eq!(b_bins[1].1, 1); // b1[0.76:0.77)
    for bin in &b_bins[2..9] {
        assert_eq!(bin.1, 0, "unexpected hit on {}", bin.0);
    }
    assert_eq!(b_bins[9].1, 1); // b1[0.84:0.85]
    assert_eq!(b_bins[10].1, 1); // b2[0.902:0.912)
    assert_eq!(b_bins[14].1, 1); // b3[0.902]
    assert_eq!(b_bins[15].1, 0); // b3[0.935]
}

#[test]
fn fixed_real_bin_arrays_partition_continuous_and_discrete_items() {
    let mut heap = Heap::new();
    let cp = point(
        "r",
        real_point_type(RealKind::Real),
        vec![
            // Continuous span [0.0:10.0] split into 4 equal bins:
            // [0:2.5), [2.5:5), [5:7.5), [7.5:10]
            fixed_bins("cont", 4, vec![range(real_const(0.0), real_const(10.0))]),
            // 5 discrete values distributed across 2 bins: {1,2} and {3,4,5}.
            fixed_bins(
                "disc",
                2,
                vec![
                    value(real_const(1.0)),
                    value(real_const(2.0)),
                    value(real_const(3.0)),
                    value(real_const(4.0)),
                    value(real_const(5.0)),
                ],
            ),
        ],
    );
    let key = register(&mut heap, group("g_fixed", vec![cp]));
    let obj = construct(&mut heap, key, &[]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 6));

    sample(&mut heap, obj, &[0.0_f64.to_bits()]); // cont[0]
    sample(&mut heap, obj, &[2.5_f64.to_bits()]); // cont[1] (NOT cont[0])
    sample(&mut heap, obj, &[7.5_f64.to_bits()]); // cont[3]
    sample(&mut heap, obj, &[10.0_f64.to_bits()]); // cont[3] again
    sample(&mut heap, obj, &[2.0_f64.to_bits()]); // cont[0] + disc[0]
    sample(&mut heap, obj, &[5.0_f64.to_bits()]); // cont[2] + disc[1]

    let bins = bin_names_and_hits(&heap, 0, 0);
    assert_eq!(
        bins.iter().map(|(_, h)| *h).collect::<Vec<_>>(),
        vec![2, 1, 1, 2, 1, 1]
    );
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn shortreal_nan_negative_zero_ignore_illegal_and_overlap() {
    let mut heap = Heap::new();
    let mut ign = bins(
        "ign",
        vec![range(shortreal_const(0.25), shortreal_const(0.75))],
    );
    ign.kind = BinKind::Ignore;
    let mut ill = bins("ill", vec![value(shortreal_const(-5.0))]);
    ill.kind = BinKind::Illegal;
    let def = BinDescriptor::new("other", BinValues::Default);

    let cp = point(
        "sr",
        real_point_type(RealKind::Shortreal),
        vec![
            bins("zero", vec![value(shortreal_const(0.0))]),
            bins(
                "unit",
                vec![range(shortreal_const(0.0), shortreal_const(1.0))],
            ),
            ign,
            ill,
            def,
        ],
    );
    let mut desc = group("g_sr", vec![cp]);
    desc.options.push(option(1, OptionId::DetectOverlap, 1));
    let key = register(&mut heap, desc);
    let (obj, warnings) = construct_with_warnings(&mut heap, key, &[]);
    // `zero` and `unit` overlap at 0.0 -> detect_overlap warning.
    assert!(warnings > 0, "expected overlap warning");

    // -0.0 must match +0.0 (both `zero` and `unit`).
    sample(&mut heap, obj, &[u64::from((-0.0_f32).to_bits())]);
    // 0.5 falls inside ignore_bins [0.25:0.75], so must NOT hit `unit` or `other`.
    sample(&mut heap, obj, &[u64::from(0.5_f32.to_bits())]);
    // 0.8 hits `unit` (outside ignore range).
    sample(&mut heap, obj, &[u64::from(0.8_f32.to_bits())]);
    // NaN matches no explicit bin, falls into scalar `default` bin `other`.
    sample(&mut heap, obj, &[u64::from(f32::NAN.to_bits())]);

    let bins = bin_names_and_hits(&heap, 0, 0);
    assert_eq!(bins[0], ("zero".to_string(), 1));
    assert_eq!(bins[1], ("unit".to_string(), 2));
    // `other` is default bin (hits == 1 from NaN)
    let other_hits = bins.iter().find(|(n, _)| n == "other").unwrap().1;
    assert_eq!(other_hits, 1);

    // Sampling -5.0 triggers illegal bin error.
    assert_eq!(call(&mut heap, op::SAMPLING, 0, 0, [obj.into(), 0, 0]), 1);
    call(
        &mut heap,
        op::POINT,
        1,
        0,
        [obj.into(), u64::from((-5.0_f32).to_bits()), 0],
    );
    let illegal = call(&mut heap, op::SAMPLE_END, 0, 0, [obj.into(), 0, 0]);
    assert_eq!(illegal, 1);
}

#[test]
fn real_operands_on_integral_coverpoint_warn_and_clip_per_19_5_7() {
    let mut heap = Heap::new();
    let cp = point(
        "x",
        point_type(4, false),
        vec![
            // Non-integer single real value 1.5 warns and takes no part; 2.0 is kept.
            bins("vals", vec![value(real_const(1.5)), value(real_const(2.0))]),
            // Real range [1.5:4.5] clips to integer range [2:4] with a warning.
            bins("rng", vec![range(real_const(1.5), real_const(4.5))]),
        ],
    );
    let key = register(&mut heap, group("g_int_real", vec![cp]));
    let (obj, warnings) = construct_with_warnings(&mut heap, key, &[]);
    assert!(
        warnings > 0,
        "expected 19.5.7 warnings for non-integer real operands"
    );

    // 1 should NOT match `vals` or `rng`.
    sample(&mut heap, obj, &[1]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 2));
    // 2 matches both `vals` and `rng`.
    sample(&mut heap, obj, &[2]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (2, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn cross_with_real_coverpoint_and_database_merge() {
    let mut heap1 = Heap::new();
    let mut heap2 = Heap::new();

    let make_desc = || {
        let mut r = point(
            "r",
            real_point_type(RealKind::Real),
            vec![
                open_bins("lo", vec![range(real_const(0.0), real_const(2.0))]),
                bins("hi", vec![range(real_const(5.0), real_const(6.0))]),
            ],
        );
        r.type_options.real_interval = Some(1.0_f64.to_bits());
        let i = point(
            "i",
            point_type(2, false),
            vec![
                bins("zero", vec![value(int(0))]),
                bins("one", vec![value(int(1))]),
            ],
        );
        let mut cx = CrossDescriptor::new("cx", vec![0, 1]);
        // Ignore cross tuples where `r` intersects `[5.0:6.0]` (i.e. `hi`).
        let mut ign_cx = CrossBinDescriptor::new(
            "skip_hi",
            Select::BinsOf {
                position: 0,
                bin: None,
                intersect: Some(vec![range(real_const(5.0), real_const(6.0))]),
                negate: false,
            },
        );
        ign_cx.kind = BinKind::Ignore;
        cx.bins.push(ign_cx);
        let mut desc = group("g_cx", vec![r, i]);
        desc.crosses.push(cx);
        desc
    };

    let k1 = register(&mut heap1, make_desc());
    let o1 = construct(&mut heap1, k1, &[]);
    // r has 3 bins (lo[0:1), lo[1:2], hi), i has 2 bins -> cross has 6 - 2 ignored = 4 auto bins.
    assert_eq!(inst_counts(&mut heap1, o1, 3), (0, 4));
    sample(&mut heap1, o1, &[0.5_f64.to_bits(), 0]);
    sample(&mut heap1, o1, &[1.5_f64.to_bits(), 1]);
    assert_eq!(inst_counts(&mut heap1, o1, 3), (2, 4));

    let k2 = register(&mut heap2, make_desc());
    let o2 = construct(&mut heap2, k2, &[]);
    sample(&mut heap2, o2, &[0.5_f64.to_bits(), 1]);
    sample(&mut heap2, o2, &[1.5_f64.to_bits(), 0]);
    assert_eq!(inst_counts(&mut heap2, o2, 3), (2, 4));

    // Export both to CoverageDatabase, JSON round-trip, and merge -> 4/4 (100%) on cross!
    let db1 = CoverageDatabase::from_json(&heap1.coverage_database().to_json().unwrap()).unwrap();
    let db2 = CoverageDatabase::from_json(&heap2.coverage_database().to_json().unwrap()).unwrap();
    let merged = CoverageDatabase::merge_all([&db1, &db2]);
    let report = merged.to_report();
    let cx_item = &report.covergroups[0].items[2];
    assert_eq!(cx_item.covered, 4);
    assert_eq!(cx_item.total, 4);
    assert_close(cx_item.coverage, 100.0);
}

#[test]
fn shortreal_open_array_preserves_small_partial_interval() {
    let mut heap = Heap::new();
    // On shortreal, 1.000001 narrows to ~1.0000009536743164 > 1.0.
    // With default real_interval = 1.0, `[0.0 : 1.000001]` must split into
    // two bins `[0:1)` and `[1:1.000001]`, not snap down to a single bin.
    let cp = point(
        "sr",
        real_point_type(RealKind::Shortreal),
        vec![open_bins(
            "b",
            vec![range(real_const(0.0), real_const(1.000001))],
        )],
    );
    let key = register(&mut heap, group("g_sr_partial", vec![cp]));
    let obj = construct(&mut heap, key, &[]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 2));

    sample(&mut heap, obj, &[u64::from(0.0_f32.to_bits())]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (1, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 50.0);

    sample(&mut heap, obj, &[u64::from(1.0_f32.to_bits())]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (2, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn fixed_real_bin_array_large_finite_span_does_not_overflow() {
    let mut heap = Heap::new();
    // `bins b[4] = {[0.0 : 1.0e308]}` has a finite span whose `(i+1)*span` would
    // overflow f64 if multiplied before dividing by `size`.
    let cp = point(
        "r",
        real_point_type(RealKind::Real),
        vec![fixed_bins(
            "b",
            4,
            vec![range(real_const(0.0), real_const(1.0e308))],
        )],
    );
    let key = register(&mut heap, group("g_big_span", vec![cp]));
    let obj = construct(&mut heap, key, &[]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 4));

    for (idx, val) in [1.0e307_f64, 3.0e307, 6.0e307, 9.0e307]
        .into_iter()
        .enumerate()
    {
        sample(&mut heap, obj, &[val.to_bits()]);
        assert_eq!(inst_counts(&mut heap, obj, 1), ((idx + 1) as u64, 4));
    }
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn shortreal_narrowing_rejects_altered_singletons_and_empty_subnormal_ranges() {
    let mut heap = Heap::new();
    // `1.0e-50` narrows to `0.0_f32`, which is not equal to `1.0e-50` (19.5.7).
    // It must warn and be excluded rather than turning into an illegal bin at `0.0`.
    let mut tiny = bins("tiny", vec![value(real_const(1.0e-50))]);
    tiny.kind = BinKind::Illegal;
    let sub_range = bins(
        "sub_range",
        vec![range(real_const(1.0e-50), real_const(2.0e-50))],
    );
    let cp = point(
        "sr",
        real_point_type(RealKind::Shortreal),
        vec![bins("valid", vec![value(real_const(0.0))]), tiny, sub_range],
    );
    let key = register(&mut heap, group("g_sr_narrow", vec![cp]));
    let (obj, warnings) = construct_with_warnings(&mut heap, key, &[]);
    assert!(
        warnings >= 2,
        "expected warnings for narrowed singleton and empty subnormal range, got {warnings}"
    );
    // Only `valid` survives (`sub_range` has no representable shortreal values).
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 1));

    // Sampling 0.0 must hit `valid` without triggering `illegal_bins tiny`.
    sample(&mut heap, obj, &[u64::from(0.0_f32.to_bits())]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (1, 1));
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn descriptor_json_omits_defaults_and_postcard_round_trips() {
    let integral_cp = point(
        "iv",
        point_type(8, false),
        vec![bins("one", vec![value(constant(8, false, 1))])],
    );
    let integral_desc = group("g_integral", vec![integral_cp]);
    let integral_json = serde_json::to_string(&integral_desc).unwrap();
    assert!(
        !integral_json.contains("\"real\""),
        "integral descriptor JSON should omit default `real`: {integral_json}"
    );
    assert!(
        !integral_json.contains("\"real_interval\""),
        "integral descriptor JSON should omit default `real_interval`: {integral_json}"
    );
    assert_eq!(
        serde_json::from_str::<TypeDescriptor>(&integral_json).unwrap(),
        integral_desc
    );

    let mut real_cp = point(
        "rv",
        real_point_type(RealKind::Shortreal),
        vec![open_bins(
            "r",
            vec![range(real_const(0.0), real_const(1.0))],
        )],
    );
    real_cp.type_options.real_interval = Some(0.25_f64.to_bits());
    let mut real_desc = group("g_real", vec![real_cp]);
    real_desc.type_options.real_interval = 0.5_f64.to_bits();
    let real_json = serde_json::to_string(&real_desc).unwrap();
    assert!(real_json.contains("\"real\":\"Shortreal\""));
    assert!(real_json.contains("\"real_interval\""));
    assert_eq!(
        serde_json::from_str::<TypeDescriptor>(&real_json).unwrap(),
        real_desc
    );

    let mut heap = Heap::new();
    let ikey = register(&mut heap, integral_desc);
    let rkey = register(&mut heap, real_desc);
    let iobj = construct(&mut heap, ikey, &[]);
    let robj = construct(&mut heap, rkey, &[]);
    sample(&mut heap, iobj, &[1]);
    sample(&mut heap, robj, &[u64::from(0.5_f32.to_bits())]);

    let bytes = postcard::to_allocvec(&heap).unwrap();
    let mut restored: Heap = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(inst_counts(&mut restored, iobj, 1), (1, 1));
    assert_eq!(inst_counts(&mut restored, robj, 1), (1, 4));
}

#[test]
fn real_coverpoint_normalizes_mixed_sign_integral_range_bounds() {
    let mut heap = Heap::new();
    // `illegal_bins bad = {[32'sd-1 : 32'd1]}` has a common unsigned type,
    // so `-1` is read as `4294967295` and the range is empty (11.8.1, 19.5.7).
    // Sampling `0.0` must hit `valid` without triggering `bad`.
    let mut bad = bins(
        "bad",
        vec![range(
            constant(32, true, 0xffff_ffff),
            constant(32, false, 1),
        )],
    );
    bad.kind = BinKind::Illegal;
    // `bins narrow = {[4'sd-1 : 8'd20]}` reads `4'sd-1` as `15` beside an
    // unsigned bound, producing `[15.0 : 20.0]` rather than `[-1.0 : 20.0]`.
    let narrow = bins(
        "narrow",
        vec![range(constant(4, true, 0xf), constant(8, false, 20))],
    );
    // Mixed integral/real `[32'sd-1 : 1.0]` promotes to real, keeping `-1.0`.
    let mixed_real = bins(
        "mixed_real",
        vec![range(constant(32, true, 0xffff_ffff), real_const(1.0))],
    );
    let cp = point(
        "r",
        real_point_type(RealKind::Real),
        vec![bad, narrow, mixed_real],
    );
    let key = register(&mut heap, group("g_mixed_int_bounds", vec![cp]));
    let (obj, warnings) = construct_with_warnings(&mut heap, key, &[]);
    assert_eq!(
        warnings, 2,
        "expected warnings for both signed bounds beside unsigned bounds"
    );
    // `narrow` and `mixed_real` are coverable (`bad` is empty illegal_bins).
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 2));

    // Sampling 0.0 hits `mixed_real` (not `narrow`, and does NOT fault on `bad`).
    sample(&mut heap, obj, &[0.0_f64.to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (1, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 50.0);

    // Sampling 10.0 hits neither `narrow` ([15.0:20.0]) nor `mixed_real` ([-1.0:1.0]).
    sample(&mut heap, obj, &[10.0_f64.to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (1, 2));

    // Sampling 16.0 hits `narrow` ([15.0:20.0]).
    sample(&mut heap, obj, &[16.0_f64.to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (2, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn real_open_array_preserves_one_ulp_partial_interval() {
    let mut heap = Heap::new();
    // On `real`, `1.0 + f64::EPSILON == 1.0000000000000002` is strictly above
    // `1.0`, so `[0.0 : 1.0000000000000002]` with `real_interval = 1.0` must
    // split into `[0:1)` and `[1:upper]`, not collapse into a single bin.
    let upper = 1.0_f64 + f64::EPSILON;
    let cp = point(
        "r",
        real_point_type(RealKind::Real),
        vec![open_bins(
            "b",
            vec![range(real_const(0.0), real_const(upper))],
        )],
    );
    let key = register(&mut heap, group("g_f64_partial", vec![cp]));
    let obj = construct(&mut heap, key, &[]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 2));

    sample(&mut heap, obj, &[0.0_f64.to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (1, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 50.0);

    sample(&mut heap, obj, &[1.0_f64.to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (2, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}

#[test]
fn shortreal_fixed_array_cuts_do_not_drift() {
    let mut heap = Heap::new();
    // On `shortreal`, `bins b[10] = {[0.0 : 1.0]}` must place `shortreal'(0.8)`
    // into `b[8]`, not `b[7]`, without accumulating rounding error across cuts.
    let cp = point(
        "sr",
        real_point_type(RealKind::Shortreal),
        vec![fixed_bins(
            "b",
            10,
            vec![range(real_const(0.0), real_const(1.0))],
        )],
    );
    let key = register(&mut heap, group("g_sr_10", vec![cp]));
    let obj = construct(&mut heap, key, &[]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 10));

    sample(&mut heap, obj, &[u64::from(0.8_f32.to_bits())]);
    let report = heap.coverage_report();
    let bins = &report.covergroups[0].items[0].bins;
    assert_eq!(bins.len(), 10);
    assert_eq!(bins[7].hits, 0, "b[7] must not capture shortreal 0.8");
    assert_eq!(bins[8].hits, 1, "b[8] must capture shortreal 0.8");
}

#[test]
fn cross_with_filter_ignores_unrelated_continuous_real_bins() {
    let make_desc = |name: &str, selected_bin: Option<u32>| {
        let cp_r = point(
            "cp_r",
            real_point_type(RealKind::Real),
            vec![
                bins("single", vec![value(real_const(0.0))]),
                bins("span", vec![range(real_const(1.0), real_const(2.0))]),
            ],
        );
        let cp_i = point(
            "cp_i",
            point_type(2, false),
            vec![
                bins("zero", vec![value(constant(2, false, 0))]),
                bins("one", vec![value(constant(2, false, 1))]),
            ],
        );
        let mut desc = group(name, vec![cp_r, cp_i]);
        desc.filters.push(FilterDescriptor::new(vec![
            ValueType::real(),
            ValueType::integral(2, false),
        ]));
        let mut cross = CrossDescriptor::new("cx", vec![0, 1]);
        cross.bins.push(CrossBinDescriptor::new(
            "sel",
            Select::With {
                select: Box::new(Select::BinsOf {
                    position: 0,
                    bin: selected_bin,
                    intersect: None,
                    negate: false,
                }),
                filter: Some(0),
                matches: CrossMatches::AtLeast(Operand::Constant(constant(32, true, 1))),
            },
        ));
        desc.crosses.push(cross);
        desc
    };

    // Selecting only `cp_r.single` must succeed despite the unrelated `span` interval.
    let mut heap = Heap::new();
    let key = register(&mut heap, make_desc("g_cross_real_filter", Some(0)));
    let obj = call(&mut heap, op::NEW, 0, 0, [key, 8, CLASS.into()]) as Handle;
    let mut kept_any = false;
    let mut keep = 0u64;
    while call(&mut heap, op::FILTER_NEXT, 0, 0, [obj.into(), keep, 0]) != 0 {
        let r_bits = call(&mut heap, op::FILTER_ITEM, 0, 0, [obj.into(), 0, 0]);
        let i_val = call(&mut heap, op::FILTER_ITEM, 0, 0, [obj.into(), 1, 0]);
        keep = u64::from(f64::from_bits(r_bits) == 0.0 && i_val == 0);
        kept_any |= keep != 0;
    }
    assert!(kept_any);
    assert_eq!(call(&mut heap, op::BUILD, 0, 0, [obj.into(), 0, 0]), 0);
    assert_eq!(heap.take_fault(), None);

    // Cross has 4 products: `(single, zero)` in `sel`, plus 3 automatic bins.
    assert_eq!(inst_counts(&mut heap, obj, 3), (0, 4));
    sample(&mut heap, obj, &[0.0_f64.to_bits(), 0]);
    assert_eq!(inst_counts(&mut heap, obj, 3), (1, 4));

    // Selecting all bins of `cp_r` (including `span`) must still reject enumeration.
    let mut heap2 = Heap::new();
    let key2 = register(&mut heap2, make_desc("g_cross_real_filter_all", None));
    let obj2 = call(&mut heap2, op::NEW, 0, 0, [key2, 8, CLASS.into()]) as Handle;
    let _ = call(&mut heap2, op::FILTER_NEXT, 0, 0, [obj2.into(), 0, 0]);
    let fault = heap2.take_fault().expect("expected continuous-real fault");
    assert!(
        format!("{fault:?}").contains("cannot enumerate continuous real intervals"),
        "unexpected fault: {fault:?}"
    );
}

#[test]
fn real_open_array_preserves_remainder_hidden_by_span_rounding() {
    let mut heap = Heap::new();
    // `1.0e-17 - (-1.0)` rounds to `1.0` in binary64, yet `[-1.0 : 1.0e-17]`
    // with `real_interval = 1.0` needs two bins: `[-1:0)` and `[0:1.0e-17]`.
    let cp = point(
        "r",
        real_point_type(RealKind::Real),
        vec![open_bins(
            "b",
            vec![range(real_const(-1.0), real_const(1.0e-17))],
        )],
    );
    let key = register(&mut heap, group("g_rounded_span", vec![cp]));
    let obj = construct(&mut heap, key, &[]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (0, 2));

    sample(&mut heap, obj, &[(-1.0_f64).to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (1, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 50.0);

    sample(&mut heap, obj, &[1.0e-17_f64.to_bits()]);
    assert_eq!(inst_counts(&mut heap, obj, 1), (2, 2));
    assert_close(inst_coverage(&mut heap, obj, 1), 100.0);
}
