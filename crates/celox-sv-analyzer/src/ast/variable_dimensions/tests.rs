use super::*;
use semantic_types::{PackedElement, TyData, TyId, TyTable};
use std::path::Path;

fn symbolic_shape() -> VariableDimensions {
    let mut ty = Type::new(TypeKind::Bit);
    ty.packed_ranges.push(PackedRange::new(
        ConstExpr::Binary {
            left: Box::new(ConstExpr::Ident("N".into())),
            op: BinaryOp::Sub,
            right: Box::new(ConstExpr::Literal("1".into())),
        },
        ConstExpr::Literal("0".into()),
    ));
    procedural::dimensions_from_type(&ty)
}

fn env(width: i128) -> ConstEnv {
    ConstEnv::from_iter([("N".into(), width)])
}

fn assert_width(table: &TyTable, id: TyId, width: u128) {
    let TyData::Packed(packed) = table.data(id) else {
        panic!("not integral")
    };
    assert_eq!(packed.bits(), width);
    assert_eq!(packed.element, PackedElement::Bits);
}

#[test]
fn declarations_keep_their_type_when_a_caller_shadows_a_parameter() {
    // 7.4: a declaration's bounds, not the referencing scope's names,
    // determine its array type. Preserve symbolic metadata for lowering.
    let mut shape = symbolic_shape();
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let id = shape.bind_type(&mut table, &functions, &env(5)).unwrap();
    assert_eq!(shape.type_id(&mut table, &functions, &env(11)), Some(id));
    assert_eq!(shape.bind_type(&mut table, &functions, &env(11)), Some(id));
    assert_width(&table, id, 5);
    assert!(matches!(shape.packed[0].left, ConstExpr::Binary { .. }));

    // A new specialization constructs a new declaration from the same syntax.
    let mut specialized = VariableDimensions::new(shape.clone_shape());
    let specialized_id = specialized
        .bind_type(&mut table, &functions, &env(11))
        .unwrap();
    assert_width(&table, specialized_id, 11);
    assert!(!shape.same_declaration(&specialized));
}

#[test]
fn unresolved_shapes_are_not_frozen_by_provisional_queries() {
    let mut shape = symbolic_shape();
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    assert!(
        shape
            .bind_type(&mut table, &functions, &ConstEnv::default())
            .is_none()
    );
    let five = shape.type_id(&mut table, &functions, &env(5)).unwrap();
    let eleven = shape.type_id(&mut table, &functions, &env(11)).unwrap();
    assert_ne!(five, eleven);
    assert_width(&table, eleven, 11);
    shape.bind_type(&mut table, &functions, &env(5)).unwrap();
    assert_eq!(shape.type_id(&mut table, &functions, &env(11)), Some(five));
}

#[test]
fn editing_a_cloned_shape_invalidates_only_its_own_binding() {
    let mut shape = symbolic_shape();
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let original = shape.bind_type(&mut table, &functions, &env(5)).unwrap();
    let mut edited = shape.clone();
    edited.signed = true;
    let changed = edited.type_id(&mut table, &functions, &env(11)).unwrap();
    assert_width(&table, changed, 11);
    assert!(matches!(table.data(changed), TyData::Packed(packed) if packed.signed));
    assert_eq!(
        shape.type_id(&mut table, &functions, &env(11)),
        Some(original)
    );
    assert!(!shape.same_declaration(&edited));
}

/// Handles of two classes have one shape: their element types tell them
/// apart (IEEE 1800-2023 8.4), in another table too, and a handle whose
/// shape changes forgets its class with its binding.
#[test]
fn handles_of_classes_are_told_apart_by_their_element_types() {
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let c = procedural::dimensions_from_type(&classes::handle(&mut table, "C"));
    let d = procedural::dimensions_from_type(&classes::handle(&mut table, "D"));
    assert_eq!(c.clone_shape(), d.clone_shape());
    assert_ne!(c, d);
    let id = |shape: &VariableDimensions, table: &mut TyTable| {
        shape.type_id(table, &functions, &ConstEnv::default())
    };
    assert_ne!(id(&c, &mut table), id(&d, &mut table));
    assert_eq!(c.class_in(&table).as_deref(), Some("C"));
    // A table that declared the class on its own tells the same class.
    let mut other = TyTable::default();
    let again = procedural::dimensions_from_type(&classes::handle(&mut other, "C"));
    assert_eq!(c, again);
    assert_eq!(again.class_in(&other).as_deref(), Some("C"));
    let mut changed = c.clone();
    changed.signed = true;
    assert_eq!(changed.class_in(&table), None);
}

#[test]
fn renaming_references_preserves_the_evaluated_declaration_type() {
    let mut shape = symbolic_shape();
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let id = shape.bind_type(&mut table, &functions, &env(5)).unwrap();
    let names = HashMap::from_iter([("N".into(), "P".into())]);
    let renamed = scope::Renamer { names: &names }.dimensions(shape);
    let caller = ConstEnv::from_iter([("P".into(), 99)]);
    assert_eq!(renamed.type_id(&mut table, &functions, &caller), Some(id));
    assert_width(&table, id, 5);
}

#[test]
fn table_prefix_clones_share_bindings_but_independent_appends_do_not() {
    let functions = const_functions::ConstantFunctions::default();
    let mut original = TyTable::default();
    let mut independent = original.clone();
    let mut shape = symbolic_shape();
    let id = shape.bind_type(&mut original, &functions, &env(5)).unwrap();
    let mut prefix = original.clone();
    assert_eq!(shape.type_id(&mut prefix, &functions, &env(11)), Some(id));
    assert_width(&prefix, id, 5);
    // Both branches can allocate the same numeric ID to different nodes.
    independent.intern(TyData::String);
    let fresh = shape
        .type_id(&mut independent, &functions, &env(11))
        .unwrap();
    assert_width(&independent, fresh, 11);
    assert_eq!(shape.type_id(&mut original, &functions, &env(11)), Some(id));
}

#[test]
fn name_and_element_queries_read_the_declarations_bound_type() {
    let source = "module M; bit[N-1:0] a[2]; assign out=a[0]; endmodule";
    let syntax =
        crate::source_tree::parse_scope_fixture(source, Path::new("bound-variable.sv")).unwrap();
    let tree = AnalysisContext::unspecialized(&syntax);
    let id = tree.declarations().assign_statements[0].assignments[0].right;
    let mut session = Session::default();
    let input = PackedDimensions::new(HashMap::default(), &env(5), &TypeAliases::default());
    let mut dims =
        dimensions::query_operand_dimensions_id(id, &tree, &mut session, &input).unwrap();
    dims.const_env.insert("N".into(), 11);
    let sites = session.next_call_site;
    let selected =
        expression_types::type_of(&tree, &mut session, id, tree.declarations(), &dims).unwrap();
    assert_width(&session.types, selected, 5);
    assert_eq!(session.next_call_site, sites);
}

#[test]
fn formal_publication_observes_changed_bindings_with_identical_symbolic_ranges() {
    let source = "module M; function int f(input bit[N-1:0] a[2]); return 0; endfunction assign out=f('{default:0}); endmodule";
    let syntax =
        crate::source_tree::parse_scope_fixture(source, Path::new("bound-formal.sv")).unwrap();
    let tree = AnalysisContext::unspecialized(&syntax);
    let id = tree.declarations().assign_statements[0].assignments[0].right;
    let mut session = Session::default();
    let input = PackedDimensions::new(HashMap::default(), &env(5), &TypeAliases::default());
    let mut dims =
        dimensions::query_operand_dimensions_id(id, &tree, &mut session, &input).unwrap();
    let old = dims.subroutine_param_shapes["f"][0].clone();
    dims.const_env.insert("N".into(), 11);
    let rebound = dimensions::query_operand_dimensions_id(id, &tree, &mut session, &dims).unwrap();
    let new = &rebound.subroutine_param_shapes["f"][0];
    assert_eq!(&old, new, "the symbolic shapes themselves did not change");
    assert!(!old.same_declaration(new));
    let new_type = new
        .type_id(&mut session.types, &tree.functions, &env(99))
        .unwrap();
    let TyData::Array { element, .. } = session.types.data(new_type) else {
        panic!("not an array")
    };
    assert_width(&session.types, *element, 11);
}

#[test]
fn many_declarations_share_interned_type_nodes() {
    let functions = const_functions::ConstantFunctions::default();
    let mut table = TyTable::default();
    let mut shapes = (0..1024).map(|_| symbolic_shape()).collect::<Vec<_>>();
    let first = shapes[0]
        .bind_type(&mut table, &functions, &env(5))
        .unwrap();
    let count = table.len();
    for shape in &mut shapes {
        assert_eq!(
            shape.bind_type(&mut table, &functions, &env(5)),
            Some(first)
        );
    }
    assert_eq!(table.len(), count);
}

#[test]
fn generated_formals_keep_their_declaration_scope_bounds() {
    let source = "module M; if (1) begin : g localparam int W=7; function int f(input bit[W-1:0] a[2]); return 0; endfunction end endmodule";
    let syntax =
        crate::source_tree::parse_scope_fixture(source, Path::new("generated-formal.sv")).unwrap();
    let tree = AnalysisContext::unspecialized(&syntax);
    let mut session = Session::default();
    let (_, shapes, _) = procedural::subroutine_argument_names(
        &tree,
        &mut session,
        &ConstEnv::default(),
        &SharedMap::default(),
    )
    .unwrap();
    let formal = &shapes["g.f"][0];
    let caller = ConstEnv::from_iter([("W".into(), 99)]);
    let id = formal
        .type_id(&mut session.types, &tree.functions, &caller)
        .unwrap();
    let TyData::Array { element, .. } = session.types.data(id) else {
        panic!("not an array")
    };
    assert_width(&session.types, *element, 7);
}

/// A shape whose bounds are literals has the same type in every context:
/// another declaration of that shape takes the type the first resolved, in
/// any environment, and a shape that differs does not.
#[test]
fn repeated_struct_member_queries_reuse_only_the_same_closed_type() {
    let owner = packed_structs::AggregateDeclaration::new("packet".into(), Some("struct"), None);
    let mut shape = procedural::dimensions_from_type(&Type::new(TypeKind::Bit)).clone_shape();
    shape
        .members
        .push(packed_structs::PackedMember::storage_member(
            Arc::new(owner),
            "flag".into(),
            0,
            Type::new(TypeKind::Bit),
        ));
    let shape = VariableDimensions::new(shape);
    let copy = shape.clone();
    let functions = const_functions::ConstantFunctions::default();
    let get = |shape: &VariableDimensions, table: &mut TyTable| {
        shape
            .type_id(table, &functions, &ConstEnv::default())
            .unwrap()
    };
    let mut table = TyTable::default();
    let before = CLOSED_HASHES.get();
    let id = get(&shape, &mut table);
    assert_eq!(get(&copy, &mut table), id);
    assert_eq!(get(&shape, &mut table.clone()), id);
    assert_eq!(CLOSED_HASHES.get() - before, 1);
    assert!(shape.bound(&table).is_none());

    // An unrelated table can have a different type at the same index.
    let mut other = TyTable::default();
    symbolic_shape()
        .type_id(&mut other, &functions, &env(11))
        .unwrap();
    let other_id = get(&shape, &mut other);
    assert!(matches!(other.data(other_id), TyData::Packed(data) if data.bits() == 1));
    assert_eq!(CLOSED_HASHES.get() - before, 2);
    let mut signed = copy.clone();
    signed.signed = true;
    assert_ne!(get(&signed, &mut table), id);
    let mut array = copy;
    array.unpacked_mut().push(UnpackedDimension {
        left: ConstExpr::Literal("1".into()),
        right: ConstExpr::Literal("0".into()),
        width: ConstExpr::Literal("2".into()),
    });
    let array_id = get(&array, &mut table);
    assert!(matches!(table.data(array_id), TyData::Array { .. }));
    assert_eq!(get(&shape, &mut table), id);
}

#[test]
fn closed_shapes_share_their_type_across_declarations() {
    let closed = || {
        let mut ty = Type::new(TypeKind::Bit);
        ty.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("7".into()),
            ConstExpr::Literal("0".into()),
        ));
        procedural::dimensions_from_type(&ty)
    };
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let first = closed().type_id(&mut table, &functions, &env(5)).unwrap();
    assert_width(&table, first, 8);
    assert_eq!(
        closed().type_id(&mut table, &functions, &env(11)),
        Some(first)
    );
    let mut signed = closed();
    signed.signed = true;
    let other = signed.type_id(&mut table, &functions, &env(5)).unwrap();
    assert_ne!(other, first);
    assert!(matches!(table.data(other), TyData::Packed(packed) if packed.signed));
    // A shape with a name in its bounds is still typed in each context.
    let symbolic = symbolic_shape();
    let five = symbolic.type_id(&mut table, &functions, &env(5)).unwrap();
    let eleven = symbolic.type_id(&mut table, &functions, &env(11)).unwrap();
    assert_width(&table, five, 5);
    assert_width(&table, eleven, 11);
}

#[test]
fn declarator_dimensions_are_in_the_type_a_shape_is_bound_to() {
    // 7.4: `int a[2]`, its unpacked range from the declarator, is an array
    // of `int`. A type whose dimensions change is bound afresh.
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let mut base = Type::new(TypeKind::Bit);
    base.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("31".into()),
        ConstExpr::Literal("0".into()),
    ));
    semantic_types::bind_declared(&mut table, &functions, &mut base, &ConstEnv::default());
    let scalar = base
        .binding
        .get(&table)
        .expect("the semantic type of the base");
    let array = types::type_with_unpacked_ranges(
        base.clone(),
        vec![UnpackedRange::new(
            ConstExpr::Literal("0".into()),
            ConstExpr::Literal("1".into()),
        )],
    )
    .unwrap();
    assert!(array.binding.get(&table).is_none());
    let mut shape = procedural::dimensions_from_type(&array);
    let id = shape
        .bind_type(&mut table, &functions, &ConstEnv::default())
        .unwrap();
    assert!(matches!(
        table.data(id),
        TyData::Array { element, .. } if *element == scalar
    ));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a shape is bound to a type with its unpacked dimensions")]
fn a_shape_bound_to_its_base_type_is_caught() {
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let mut base = Type::new(TypeKind::Bit);
    semantic_types::bind_declared(&mut table, &functions, &mut base, &ConstEnv::default());
    let mut array = base.clone();
    array
        .shape_keeping_binding()
        .unpacked_ranges
        .push(UnpackedRange::new(
            ConstExpr::Literal("0".into()),
            ConstExpr::Literal("1".into()),
        ));
    // A change that keeps the binding but adds a dimension.
    procedural::dimensions_from_type(&array).bound(&table);
}

#[test]
fn shapes_of_an_enumerated_type_are_not_those_of_its_bits() {
    // A shape that keeps an enumerated type (IEEE 1800-2023 6.19) is not of
    // a bit array of the same shape (6.22.2), also where neither its members
    // nor its declared type tell it, such as for an enumeration too wide
    // for its members: the closed-shape cache, which keys on the shape, does
    // not give it the type of a bit array typed before it.
    let mut ty = Type::new(TypeKind::Bit);
    ty.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal("129".into()),
        ConstExpr::Literal("0".into()),
    ));
    ty.unpacked_ranges.push(UnpackedRange::new(
        ConstExpr::Literal("0".into()),
        ConstExpr::Literal("1".into()),
    ));
    let bits = VariableDimensions::new(VariableShape {
        declared: type_names::Declared::default(),
        ..procedural::dimensions_from_type(&ty).clone_shape()
    });
    let enumerated = VariableDimensions::new(bits.clone_shape()).with_enumeration(
        semantic_types::EnumBinding::new(semantic_types::EnumDeclaration {
            exact: None,
            name: Some("w_t".into()),
            named: true,
            scope: None,
            typename: None,
            domain: None,
            dims: 1,
        }),
    );
    let mut table = TyTable::default();
    let functions = const_functions::ConstantFunctions::default();
    let env = ConstEnv::default();
    let bits = bits.type_id(&mut table, &functions, &env).unwrap();
    let enumerated = enumerated.type_id(&mut table, &functions, &env).unwrap();
    assert_ne!(bits, enumerated);
    assert_eq!(
        table.enumeration(table.fixed_element(enumerated)),
        Some(false)
    );
}
