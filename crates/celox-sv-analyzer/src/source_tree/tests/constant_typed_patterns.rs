//! Native typed caller patterns reuse the existing constant fold/shape kernel.
use super::*;
use crate::ast::{BoundPattern, Source};
use crate::{ModuleInterfaces, ParsedSource};
use celox_sv_syntax::{DataTypeKind, ExprKind};
fn bound(declaration: &str, expression: &str, atom: bool) -> BoundPattern {
    let mut tree = parse_source(
        &format!("module M;{declaration}C#(.P({expression}))c();endmodule"),
        Path::new("native-constant-typed-pattern.sv"),
    )
    .unwrap();
    for node in &mut tree.declarations.expressions {
        if let ExprKind::Binary { operator, .. } = &mut node.kind
            && operator == "+"
        {
            *operator = "-".into();
        }
    }
    if atom {
        for ty in &mut tree.declarations.types {
            if let DataTypeKind::Builtin(name) = &mut ty.kind
                && name == "byte"
            {
                *name = "shortint".into();
            }
        }
    }
    Source::from_syntax(&tree).unwrap().modules()[0].instances()[0].parameter_overrides()[0]
        .bound_pattern()
        .unwrap()
        .clone()
}
fn initialized(pattern: BoundPattern, declaration: &str) -> (usize, u128) {
    let child = ParsedSource::parse(
        &format!("module C#(parameter {declaration});endmodule"),
        Path::new("native-constant-pattern-child.sv"),
    )
    .unwrap();
    let packages = ParsedSource::analyze_packages(&[&child]).unwrap();
    let ir = child
        .analyze_module(
            "C",
            &HashMap::default(),
            &[],
            &[("P".into(), pattern)],
            &ModuleInterfaces::default(),
            &packages,
            &mut packages.design(),
        )
        .unwrap();
    // A packed parameter has the pattern as its value; an unpacked array
    // parameter is a variable that the pattern initializes.
    let module = &ir.modules()[0];
    let text = if let Some(initial) = module.initial_processes().first() {
        let crate::ir::Stmt::Assign {
            rhs: crate::ir::Expr::Literal(text),
            ..
        } = &initial.body()[0]
        else {
            panic!("expected a folded array initializer")
        };
        text
    } else {
        let parameter = module
            .parameters()
            .iter()
            .find(|parameter| parameter.name() == "P")
            .unwrap();
        let Some(crate::ir::ConstExpr::Literal(text)) = parameter.value() else {
            panic!("{:?}", parameter.value())
        };
        text
    };
    let literal = crate::typecheck::parse_integral_literal(text).unwrap();
    assert_eq!(literal.mask.bits(), 0);
    (literal.width, u128::try_from(literal.value).unwrap())
}
#[test]
fn native_constant_typed_alias_and_struct_pattern_values_reach_child_storage() {
    for (declaration, value) in [
        ("typedef logic[1:0][7:0]T;", "T'{10+2,8+2}"),
        (
            "typedef struct packed{logic[7:0]x;logic[7:0]z;}T;",
            "T'{x:10+2,z:8+2}",
        ),
    ] {
        assert_eq!(
            initialized(bound(declaration, value, false), "logic[15:0]P='0"),
            (16, 0x0806)
        );
    }
}
#[test]
fn native_constant_typed_atom_target_metadata_reaches_folded_value() {
    assert_eq!(
        initialized(bound("", "byte'{default:1}", true), "logic[15:0]P='0"),
        (16, 0xffff)
    );
}
#[test]
fn native_constant_typed_unpacked_patterns_preserve_element_conversion_and_order() {
    assert_eq!(
        initialized(
            bound("typedef byte T[2];", "T'{10+2,8+2}", false),
            "byte P[2]='{0,0}"
        ),
        (16, 0x0608)
    );
}
#[test]
fn native_constant_typed_pattern_missing_items_never_retry_original_values() {
    let mut tree = parse_source(
        "module M;typedef logic[1:0][7:0]T;C#(.P(T'{10,8}))c();endmodule",
        Path::new("native-constant-pattern-guard.sv"),
    )
    .unwrap();
    for expr in &mut tree.declarations.expressions {
        if let ExprKind::Pattern { items, .. } = &mut expr.kind {
            items.pop();
        }
    }
    assert!((Source::from_syntax(&tree)).is_err());
}

#[test]
fn unsupported_constant_typed_target_forms_keep_their_diagnostic() {
    let tree = parse_source(
        "module M;typedef logic[1:0]T;C#(.P(type(T)'{default:1}))c();endmodule",
        Path::new("native-constant-pattern-target.sv"),
    )
    .unwrap();
    let error = Source::from_syntax(&tree).unwrap_err();
    assert!(matches!(error, AnalyzerError::Unsupported(_)));
    assert!(
        error.to_string().contains("assignment pattern type"),
        "{error}"
    );
}
