use std::path::Path;

use crate::{analyze_source, ir};

#[test]
fn copying_a_packed_layout_shares_members_until_renamed() {
    use super::{AggregateDeclaration, PackedMember, Type};
    let mut first = Type::implicit();
    let owner = AggregateDeclaration::new("packet".into(), Some("struct"), None);
    let field = PackedMember::storage_member(owner.into(), "field".into(), 0, Type::implicit());
    first.members = std::iter::once(field).collect();
    let mut second = Type::implicit().with_members_of(&first);
    assert!(std::ptr::eq(&first.members[0], &second.members[0]));
    second.members[0].name = "renamed".into();
    assert_eq!(first.members[0].name, "field");
    assert_eq!(second.members[0].name, "renamed");
    assert_ne!(first, second);
}

#[test]
fn preserves_layout_signedness_and_state_kind() {
    let ir = analyze_source(
        r#"
            module Top;
                typedef struct packed { logic signed [3:0] x; bit [3:0] y; } mixed_t;
                typedef struct packed signed { bit [3:0] x, y; } signed_t;
                mixed_t mixed;
                union packed signed { logic signed [7:0] a; bit [7:0] b; } mixed_union;
                union packed { bit [129:0] a; bit [129:0] b; } wide_union;
                union soft { bit [3:0] narrow_value; bit [15:0] wide_value; } soft_union;
                union soft packed signed { logic [15:0] wide_value; bit [3:0] narrow_value; } signed_soft;
                union soft { bit [2:0] narrow_value; union soft { bit [129:0] wide; bit flag; } nested; } nested_soft;
                signed_t signed_value;
                struct packed { byte a; shortint b; int c; longint d; } atoms;
            endmodule
        "#,
        Path::new("struct_layout.sv"),
    )
    .unwrap();
    let signals = ir.modules()[0].signals();
    for (name, width, signed, kind) in [
        ("mixed", 8, false, ir::TypeKind::Logic),
        ("signed_value", 8, true, ir::TypeKind::Bit),
        ("atoms", 120, false, ir::TypeKind::Bit),
        ("mixed_union", 8, true, ir::TypeKind::Logic),
        ("wide_union", 130, false, ir::TypeKind::Bit),
        ("soft_union", 16, false, ir::TypeKind::Bit),
        ("signed_soft", 16, true, ir::TypeKind::Logic),
        ("nested_soft", 130, false, ir::TypeKind::Bit),
    ] {
        let ty = signals
            .iter()
            .find(|signal| signal.name() == name)
            .unwrap()
            .r#type();
        assert_eq!(ty.resolved_width(), Some(width), "{name}");
        assert_eq!(ty.is_signed(), signed, "{name}");
        assert_eq!(ty.kind(), kind, "{name}");
    }
}

#[test]
fn selects_members_of_unpacked_array_elements() {
    for body in [
        "struct packed { logic a; } value[2]; assign y = value[0].a;",
        "struct packed { logic a; } value[2]; assign y = value[index].a;",
        "struct packed { logic a; } value[2][2]; assign y = value[index][1].a;",
    ] {
        let source = format!("module Top(input bit index, output logic y); {body} endmodule");
        assert!(
            analyze_source(&source, Path::new("element_member.sv")).is_ok(),
            "{body}"
        );
    }
}

#[test]
fn rejects_invalid_or_unsupported_struct_shapes() {
    for body in [
        "union { string a; } value;",
        "union packed { logic a; logic [1:0] b; } value;",
        "union soft { real a; bit [63:0] b; } value;",
        "union soft { logic a[2]; logic b; } value;",
        "union soft { logic a; logic a; } value;",
        "union packed { logic a; logic b; } value; always_comb value = '{a: 1'b1, b: 1'b0};",
        "struct packed { real a; } value;",
        "struct packed { logic a[2]; } value;",
        "struct packed { logic a; logic a; } value;",
        "struct packed { logic a = 1; } value;",
        "struct packed { missing_t a; } value;",
        "struct packed { logic a; } value; assign y = value.missing;",
        // A member select of a subarray, which has no members (7.4.5).
        "struct packed { logic a; } value[2][2]; assign y = value[0].a;",
    ] {
        let source = format!("module Top(input bit index, output logic y); {body} endmodule");
        assert!(
            analyze_source(&source, Path::new("unsupported_struct.sv")).is_err(),
            "{body}"
        );
    }
}

#[test]
fn rejects_member_selects_that_would_overlap_a_neighbor() {
    for access in ["value.low[4]", "value.low[-1]", "value.low[5:2]"] {
        for statement in [
            format!("assign y = {access};"),
            format!("assign {access} = 1'b1;"),
        ] {
            let source = format!(
                "module Top(output logic y); struct packed {{ logic [3:0] high, low; }} value; {statement} endmodule"
            );
            assert!(
                analyze_source(&source, Path::new("invalid_struct_select.sv")).is_err(),
                "{statement}"
            );
        }
    }
}

#[test]
fn rejects_invalid_multidimensional_member_selects() {
    for access in [
        "value.m[2]",
        "value.m[-1]",
        "value.m[2][0]",
        "value.m[0][4]",
        "value.m[0][-1]",
        "value.m[0][0][0]",
        "value.m[index][0][0]",
        "value.m[2][1:0]",
        "value.m[0][4:2]",
        "value.offset[1]",
        "value.offset[2][3]",
        "value.scalar[0][0]",
        "value.shifted[0]",
        "value.shifted[3]",
        "value.shifted[8]",
    ] {
        for statement in [
            format!("assign y = {access};"),
            format!("assign {access} = 1'b1;"),
            format!("always_comb begin value = '0; {access} = 1'b1; end"),
            format!("always_ff @(posedge clk) {access} <= 1'b1;"),
            format!("Pass p(.y({access}));"),
        ] {
            let source = format!(
                "module Top(input bit clk, index, output logic [7:0] y); struct packed {{ logic [3:0] high; logic [1:0][3:0] m; logic [3:2][7:4] offset; logic scalar; logic [7:4] shifted; }} value; {statement} endmodule module Pass(output logic y); assign y = 1'b1; endmodule"
            );
            assert!(
                analyze_source(&source, Path::new("invalid_multidimensional_member.sv")).is_err(),
                "{statement}"
            );
        }
    }
}

#[test]
fn preserves_packed_dimensions_on_struct_aliases() {
    let ir = analyze_source(
        r#"
            module Top;
                typedef struct packed signed { bit [3:0] a, b; } t;
                typedef t [1:0] pair_t;
                typedef pair_t [2:0] triple_t;
                pair_t pair;
                triple_t triple;
                struct packed { pair_t pairs; bit flag; } nested;
            endmodule
        "#,
        Path::new("struct_alias_dimensions.sv"),
    )
    .unwrap();
    for (name, width, signed) in [
        // A packed array of signed structs is unsigned (IEEE 1800-2023 7.4.1).
        ("pair", 16, false),
        ("triple", 48, false),
        ("nested", 17, false),
    ] {
        let ty = ir.modules()[0]
            .signals()
            .iter()
            .find(|signal| signal.name() == name)
            .unwrap()
            .r#type();
        assert_eq!(ty.resolved_width(), Some(width), "{name}");
        assert_eq!(ty.is_signed(), signed, "{name}");
        assert_eq!(ty.kind(), ir::TypeKind::Bit, "{name}");
    }
}

#[test]
fn checks_member_access_on_packed_struct_array_aliases() {
    for (access, supported) in [
        ("value.a", false),
        ("value[0].a", true),
        ("outer.pairs.a", false),
        ("outer.pairs[0].a", true),
    ] {
        let source = format!(
            "module Top(output logic [3:0] y); typedef struct packed {{ logic [3:0] a, b; }} t; typedef t [1:0] pair_t; pair_t value; struct packed {{ pair_t pairs; logic flag; }} outer; assign y = {access}; endmodule"
        );
        assert_eq!(
            analyze_source(&source, Path::new("struct_array_alias_member.sv")).is_ok(),
            supported,
            "{access}"
        );
    }
}

#[test]
fn tagged_union_layout_includes_minimal_tag_and_maximum_payload() {
    let ir = analyze_source(
        r#"
        module Top;
            union tagged packed { void Empty; logic [7:0] ByteValue; logic [3:0] Nibble; } three;
            union tagged packed { void Empty; bit [129:0] Full; } wide;
            union tagged packed { void A; void B; } flags;
            union tagged packed { logic [7:0] Only; } one;
            union tagged packed { bit [7:0] A; bit [7:0] B; } two_state;
            union tagged { bit [7:0] A; bit [7:0] B; } unpacked_tagged;
        endmodule
    "#,
        Path::new("tagged_layout.sv"),
    )
    .unwrap();
    for (name, width, kind) in [
        ("three", 10, ir::TypeKind::Logic),
        ("wide", 131, ir::TypeKind::Bit),
        ("flags", 1, ir::TypeKind::Bit),
        ("one", 8, ir::TypeKind::Logic),
        ("two_state", 9, ir::TypeKind::Bit),
        ("unpacked_tagged", 9, ir::TypeKind::Logic),
    ] {
        let ty = ir.modules()[0]
            .signals()
            .iter()
            .find(|s| s.name() == name)
            .unwrap()
            .r#type();
        assert_eq!(ty.resolved_width(), Some(width), "{name}");
        assert_eq!(ty.kind(), kind, "{name}");
    }
}

#[test]
fn rejects_empty_tagged_union_without_panicking() {
    assert!(
        analyze_source(
            "module Top; union tagged packed {} item; endmodule",
            Path::new("empty_tagged.sv"),
        )
        .is_err()
    );
}

#[test]
fn diagnoses_packed_union_assignment_patterns_in_context() {
    for body in [
        "U u; assign u='{pack:8'h12};",
        "U u; initial u=U'{8'h12};",
        "U u; initial u='{default:8'h12};",
        "localparam U PARAMETER=U'{pack:8'h12};",
        "U u[2]; initial u='{'{pack:8'h12},U'(0)};",
    ] {
        let text =
            format!("module Top; typedef union packed {{logic [7:0] pack;}} U; {body} endmodule");
        let error = analyze_source(&text, Path::new("union_pattern.sv")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("a union cannot be the target of an assignment pattern"),
            "{body}: {error}"
        );
    }
}

#[test]
fn tagged_pattern_elements_use_their_declared_union_type() {
    let prefix = "module Top; typedef union tagged packed { void Empty; logic [7:0] Full; } U;
        typedef struct packed { U item; logic valid; } S; S s; U row[2];";
    for (statement, valid) in [
        ("s=S'{item:tagged Full 1, valid:1};", true),
        ("row='{tagged Empty, tagged Full 2};", true),
        ("s=S'{item:1, valid:1};", false),
    ] {
        let module = format!("{prefix} initial begin {statement} end endmodule");
        let result = analyze_source(&module, Path::new("tagged_pattern.sv"));
        assert_eq!(result.is_ok(), valid, "{statement}: {:?}", result.err());
    }
}
