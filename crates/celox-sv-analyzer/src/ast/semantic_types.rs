//! Semantic data types (IEEE 1800-2023 6.22): each type is a tree of
//! [`TyData`] interned in a [`TyTable`], so that a [`TyId`] names it and the
//! type compatibility relations compare ids instead of reconstructing types
//! from syntax.
//!
//! Ranges are evaluated integers. Named types (enumerations, structures,
//! unions, classes, interfaces) carry the identity of their declaration; a
//! simple typedef is not a type of its own (6.22.1 b), so it interns to the
//! type it renames.

use super::variable_dimensions::VariableShape;
use fxhash::FxHashMap as HashMap;
use std::sync::{Arc, Weak};

mod bindings;
mod conversion;
mod relations;
mod spelling;
mod streams;
#[cfg(test)]
mod tests;

pub(super) use bindings::ConstantType;
pub(super) use conversion::{
    bind_declared, bound_builtin, of_builtin, of_declared, of_shape, of_type,
};

/// The bounds of the packed dimensions of `ty`, outermost first, as the
/// type table resolves them with the constants of `env` (an element's, for
/// a fixed-size unpacked array); none for a type without packed bits.
/// `None` when `ty` has no semantic type.
pub(super) fn packed_bounds(
    table: &mut TyTable,
    functions: &crate::ast::const_functions::ConstantFunctions,
    ty: &crate::ast::Type,
    env: &crate::ast::ConstEnv,
) -> Option<Vec<(i128, i128)>> {
    let id = of_type(table, functions, ty, env)?;
    packed_bounds_of(table, id)
}

/// The bounds of the packed dimensions of `ty` as [`packed_bounds`] tells
/// them, for a type that `env` may not name the way its declaring scope does
/// (see [`of_declared`]).
pub(super) fn declared_packed_bounds(
    table: &mut TyTable,
    functions: &crate::ast::const_functions::ConstantFunctions,
    ty: &crate::ast::Type,
    env: &crate::ast::ConstEnv,
) -> Option<Vec<(i128, i128)>> {
    let id = of_declared(table, functions, ty, env)?;
    packed_bounds_of(table, id)
}

/// The bounds of the packed dimensions of semantic type `id`, as
/// [`packed_bounds`] gives them.
pub(super) fn packed_bounds_of(table: &TyTable, mut id: TyId) -> Option<Vec<(i128, i128)>> {
    loop {
        match table.data(id) {
            TyData::Packed(packed) => {
                return Some(
                    packed
                        .dims
                        .iter()
                        .map(|range| (range.left, range.right))
                        .collect(),
                );
            }
            TyData::Array {
                kind: ArrayKind::Fixed(_),
                element,
            } => id = *element,
            TyData::Array { .. } => return None,
            _ => return Some(Vec::new()),
        }
    }
}
pub(super) use relations::{Assignable, Castable, Mismatch};
pub(super) use streams::{StreamLayout, StreamRole};

/// An interned semantic type of a [`TyTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TyId(u32);

/// The bounds of one dimension, `[left:right]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Range {
    pub left: i128,
    pub right: i128,
}

impl Range {
    /// How many elements or bits the dimension has.
    pub fn size(self) -> u128 {
        self.left.abs_diff(self.right) + 1
    }
}

/// A declaration of a named enumeration, structure or union type
/// ([`TyTable::declare`]), of a class or class specialization
/// ([`TyTable::class`]) or of an interface ([`TyTable::interface`]), as the
/// table interns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct DeclId(u32);

/// What tells a declaration apart: its typedef or its source position, and
/// the elaborated scope that declares it. Each instance of a module,
/// interface or program declares types of its own (IEEE 1800-2023 6.22);
/// instances with the same parameter values share one analysis and so one
/// scope here.
#[derive(Debug, Clone)]
pub(super) struct DeclData {
    pub name: Arc<str>,
    pub scope: Option<Arc<str>>,
    /// The members of an enumeration the declaration declares (6.19),
    /// once a type of it has been converted with them.
    pub domain: Option<Arc<super::enums::EnumDomain>>,
    /// Complete patterns for members outside the narrow numeric domain.
    pub exact: Option<Arc<[celox_design::EnumWord]>>,
    /// The name `$typename` gives the typedef that declares the type, with
    /// the scope that declares it (20.6.1 rule f), once a type of it has
    /// been converted with it. `None` for an anonymous type.
    pub typename: Option<super::type_names::TypedefName>,
    /// `struct` or `union` of a structure or union type other than a soft
    /// or tagged union, which `$typename` writes.
    pub aggregate: Option<&'static str>,
    /// The parameter values of a class specialization, in the order of its
    /// parameter port list, which `$typename` writes (20.6.1, 8.25), once
    /// they have been recorded.
    pub arguments: Option<Arc<[ClassArgument]>>,
}

/// A parameter value of a class specialization (8.25).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum ClassArgument {
    Type(TyId),
    /// The value of a value parameter, or `None` for one without an
    /// integral value.
    Value(Option<i128>),
}

/// The identity of the declaration of a named type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Decl {
    /// An enumeration declared by a typedef.
    Named(DeclId),
    /// An enumeration no typedef names: identified by its declaration, the
    /// source position of the `enum` (IEEE 1800-2023 6.22.1 c), where the
    /// type records it, else by its members. The members are `None` where
    /// they are not resolved or the type is a packed array of it.
    AnonymousEnum {
        decl: Option<DeclId>,
        domain: Option<Arc<super::enums::EnumDomain>>,
    },
    /// A structure or union declaration, identified by its typedef or its
    /// source position together with the types of its members as its scope
    /// gives them (7.2, 7.3): each specialization of a parameterized scope
    /// declares a type of its own.
    Aggregate {
        decl: DeclId,
        members: Arc<[(Arc<str>, TyId)]>,
    },
    /// A class, or a specialization of a parameterized class, by the name
    /// the analysis gives it (`DeclData::name`).
    Class(DeclId),
    /// An interface.
    Interface(DeclId),
}

/// What the bits of a packed type are made of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum PackedElement {
    /// Single bits: a simple bit vector or an integer type.
    Bits,
    /// Elements of an enumerated type (6.19): the type itself, or a packed
    /// array of it with `array_dims` leading dimensions.
    Enum { decl: Decl, array_dims: usize },
    /// Elements of a packed structure or union type (7.2.1, 7.3.1).
    Aggregate(Decl),
}

/// A packed type (6.11, 7.4.1): its packed dimensions, outermost first,
/// including those of a named element type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Packed {
    pub element: PackedElement,
    pub four_state: bool,
    pub signed: bool,
    /// How many leading dimensions select an element of a signed named type,
    /// which is signed although the whole array is not (7.4.1).
    pub signed_element_depth: Option<usize>,
    pub dims: Box<[Range]>,
    /// The integer type with a predefined width (6.11) that declared the
    /// type, which `$typename` tells apart from a vector of its width
    /// (20.6.1) but type matching does not (6.22.1 e).
    pub keyword: Option<&'static str>,
}

impl Packed {
    /// Whether the outermost range indexes a packed array of elements.
    pub(super) fn has_array_dimension(&self) -> bool {
        match self.element {
            PackedElement::Enum { array_dims, .. } => array_dims != 0,
            PackedElement::Aggregate(_) | PackedElement::Bits => self.dims.len() > 1,
        }
    }

    /// How many bits the type has.
    pub fn bits(&self) -> u128 {
        self.dims.iter().map(|range| range.size()).product()
    }
}

/// The kind of the slowest-varying dimension of an unpacked array (7.4).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum ArrayKind {
    Fixed(Range),
    Dynamic,
    /// A queue, bounded to `bound + 1` elements if `bound` is given (7.10).
    Queue {
        bound: Option<u32>,
    },
    Associative {
        key: Option<TyId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum TyData {
    Packed(Packed),
    Real,
    Shortreal,
    String,
    /// The null literal, before conversion to a handle (6.11.1, 11.4.11).
    Null,
    /// A `chandle`, which only another chandle or `null` is assigned to
    /// (6.14).
    Chandle,
    /// A handle of a class object (8.4).
    Class(Decl),
    /// A virtual interface, with a modport if one is selected (25.9).
    VirtualInterface {
        interface: Decl,
        modport: Option<Arc<str>>,
    },
    /// An unpacked structure (7.2).
    UnpackedStruct(Decl),
    /// An unpacked union (7.3).
    UnpackedUnion(Decl),
    /// An unpacked array of `element` (7.4).
    Array {
        kind: ArrayKind,
        element: TyId,
    },
}

/// The interned types of an analysis.
#[derive(Clone, Debug, Default)]
pub(super) struct TyTable {
    /// Each type with the id of the type it matches in canonical form.
    types: Vec<(Arc<TyData>, TyId)>,
    ids: HashMap<Arc<TyData>, TyId>,
    /// The base class and the interface classes of each class whose
    /// declaration has been resolved (8.13, 8.26).
    supertypes: HashMap<TyId, Supertypes>,
    /// The type of each variable shape whose bounds are all literals, by
    /// the hash of the shape: such a shape has the same type in every
    /// context (see `VariableShape::is_closed`).
    closed_shapes: HashMap<u64, Vec<(Arc<VariableShape>, TyId)>>,
    /// Repeated field accesses usually query the same closed aggregate.
    /// Keep one immutable shape so edits detach before another lookup.
    last_closed_aggregate: Option<(Arc<VariableShape>, TyId)>,
    /// Whether a `chandle` type has been interned (6.14).
    chandle: bool,
    pub(in crate::ast) has_unpacked_union: bool,
    /// The members, defaults and layout of each unpacked structure type
    /// (7.2), as the declaration of the first value converted to it gives
    /// them.
    structs: HashMap<TyId, Arc<super::unpacked_structs::UnpackedStruct>>,
    /// The layout, element and index types of each dynamic array, queue or
    /// associative array type (7.5, 7.10, 7.8), as the first value converted
    /// to it gives them.
    containers: HashMap<TyId, Arc<super::ContainerType>>,
    /// The declarations the types of the table name.
    decls: Vec<DeclData>,
    /// The declarations by name, then by scope (`""` for none, which no
    /// elaborated scope is called): a lookup allocates nothing, as types
    /// are converted at every reference.
    decl_ids: HashMap<Arc<str>, HashMap<Arc<str>, DeclId>>,
    /// The classes and class specializations by name.
    class_ids: HashMap<Arc<str>, DeclId>,
    /// The interfaces by name.
    interface_ids: HashMap<Arc<str>, DeclId>,
    /// The specializations of parameterized interfaces by name and the
    /// values of their parameters (25.9).
    interface_specializations: HashMap<(Arc<str>, Arc<[i128]>), DeclId>,
    /// Each elaborated scope of an analysis of a design element, as
    /// declarations record it, with the name and parameter values of the
    /// element that the scope's name only hashes (see
    /// [`TyTable::declaration_key`]).
    analysis_scopes: HashMap<Arc<str>, Arc<str>>,
    /// How many times a reader resolved a type that was not bound where it
    /// was declared, which tests check producers against.
    #[cfg(test)]
    pub(super) unbound_reads: usize,
}

/// The classes a class extends and implements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Supertypes {
    /// The base class (8.13).
    pub base: Option<TyId>,
    /// The interface classes the class implements, or that an interface
    /// class extends (8.26).
    pub interfaces: Arc<[TyId]>,
    /// Whether the class is an interface class (8.26).
    pub interface: bool,
}

/// The semantic type a [`crate::ast::Type`] was bound to, kept until the
/// type changes: the one the scope that declares it tells (see
/// [`bind_declared`]). Whoever builds a type binds it; a copy of the type
/// keeps the binding, and any change of its shape forgets it.
#[derive(Debug, Clone, Default)]
pub(super) struct Binding(Option<RetainedType>);

/// A binding never tells two types apart: their shapes do.
impl PartialEq for Binding {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Binding {}

impl std::hash::Hash for Binding {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl Binding {
    /// Forget the semantic type, as the type changes.
    pub(super) fn forget(&mut self) {
        self.0 = None;
    }

    /// The semantic type in `table`, if bound to one of its types.
    pub(super) fn get(&self, table: &TyTable) -> Option<TyId> {
        self.0.as_ref()?.in_table(table)
    }

    /// Bind to type `id` of `table`.
    pub(super) fn set(&mut self, table: &TyTable, id: TyId) {
        self.0 = Some(table.retain(id));
    }

    /// What tells the type apart where its shape does not (see
    /// [`RetainedType::identity`]).
    pub(super) fn identity(&self) -> Option<Identity> {
        self.0.as_ref()?.identity()
    }

    /// The retained semantic type, for a holder of the same type, such as
    /// the shape of a variable declared with it.
    pub(super) fn retained(&self) -> Option<RetainedType> {
        self.0.clone()
    }

    /// The class of the class handle type the type is bound to, by the
    /// name its declaration has, which needs no table to read.
    pub(super) fn retained_class(&self) -> Option<&Arc<str>> {
        self.0.as_ref().and_then(|retained| retained.class.as_ref())
    }

    /// Whether the type is bound to a class handle type that `table` does
    /// not hold (see [`RetainedType::class_outside`]).
    pub(super) fn class_outside(&self, table: &TyTable) -> bool {
        self.0
            .as_ref()
            .is_some_and(|retained| retained.class_outside(table))
    }
}

/// A declaration's ID together with its immutable interned node. A cloned
/// table shares its prefix; unrelated or independently appended nodes do not.
#[derive(Clone, Debug)]
pub(super) struct RetainedType {
    id: TyId,
    node: Weak<TyData>,
    /// The class of a class handle type, by the name its declaration has
    /// in the table the type was retained from.
    class: Option<Arc<str>>,
}

/// What tells a type apart from another of the same shape, in any table.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Identity {
    /// The interned data of a virtual interface type (IEEE 1800-2023
    /// 25.9), which is the same in every table that shares the prefix the
    /// design's interfaces were declared in.
    Interface(Arc<TyData>),
    /// The class of a class handle type (8.4) by its specialization name,
    /// which tables that declared the class on their own also agree on.
    Class(Arc<str>),
}

impl RetainedType {
    /// Whether the type is a class handle type that `table` does not hold,
    /// so that its class cannot be read there. Types are read in the table
    /// they were bound in or one that extends it: the design's, which the
    /// analyses of its packages and modules extend in turn.
    pub(super) fn class_outside(&self, table: &TyTable) -> bool {
        self.class.is_some() && self.in_table(table).is_none()
    }

    /// What tells the type apart from another of the same shape, where its
    /// shape does not: a virtual interface or class handle type.
    pub(super) fn identity(&self) -> Option<Identity> {
        if let Some(class) = &self.class {
            return Some(Identity::Class(class.clone()));
        }
        self.node
            .upgrade()
            .filter(|data| matches!(**data, TyData::VirtualInterface { .. }))
            .map(Identity::Interface)
    }

    pub(super) fn same_node(&self, other: &Self) -> bool {
        self.id == other.id && Weak::ptr_eq(&self.node, &other.node)
    }

    pub(super) fn in_table(&self, table: &TyTable) -> Option<TyId> {
        table
            .types
            .get(self.id.0 as usize)
            .filter(|(node, _)| std::ptr::eq(Arc::as_ptr(node), self.node.as_ptr()))
            .map(|_| self.id)
    }
}

/// The enumerated type (IEEE 1800-2023 6.19) a [`crate::ast::Type`] is,
/// or whose elements a packed or unpacked array of it has, kept across
/// changes of its dimensions: the declaration that declares it, which
/// tells it apart in any table, even before the constants its dimensions
/// name are known.
#[derive(Debug, Clone, Default)]
pub(super) struct EnumBinding(Option<Arc<EnumDeclaration>>);

/// What declares an enumerated type (6.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EnumDeclaration {
    /// The typedef that names the type (6.18), or the source position of
    /// its declaration if none does (6.22.1 c), if recorded.
    pub name: Option<Arc<str>>,
    /// Whether `name` is a typedef.
    pub named: bool,
    /// The elaborated scope that declares the type, if not a package or
    /// compilation unit.
    pub scope: Option<Arc<str>>,
    /// How `$typename` writes the typedef (20.6.1).
    pub typename: Option<super::type_names::TypedefName>,
    /// The members, if resolved.
    pub domain: Option<Arc<super::enums::EnumDomain>>,
    /// Complete patterns for members outside the narrow numeric domain.
    pub exact: Option<Arc<[celox_design::EnumWord]>>,
    /// How many packed dimensions the enumerated type has itself, inside
    /// those of a packed array of it (7.4.1).
    pub dims: usize,
}

/// A binding never tells two types apart: their shapes do.
impl PartialEq for EnumBinding {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for EnumBinding {}

impl std::hash::Hash for EnumBinding {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl EnumBinding {
    /// Keep the enumerated type `declaration` declares.
    pub(super) fn new(declaration: EnumDeclaration) -> Self {
        Self(Some(Arc::new(declaration)))
    }

    /// Forget the enumerated type, as the type changes.
    pub(super) fn forget(&mut self) {
        self.0 = None;
    }

    /// What declares the kept enumerated type.
    pub(super) fn declaration(&self) -> Option<&EnumDeclaration> {
        self.0.as_deref()
    }

    /// Enumerated type `id` of `table`, if it is one, or none for a packed
    /// array of one, which keeps the enumerated type it has.
    pub(super) fn of(table: &TyTable, id: TyId) -> Option<Self> {
        if table.enumeration(id)? {
            return None;
        }
        let TyData::Packed(Packed {
            element:
                PackedElement::Enum {
                    decl,
                    array_dims: 0,
                },
            dims,
            ..
        }) = table.data(id)
        else {
            unreachable!("an enumerated type is packed");
        };
        let (data, domain) = match decl {
            Decl::Named(decl) => (Some(table.decl(*decl)), table.decl(*decl).domain.clone()),
            Decl::AnonymousEnum { decl, domain } => {
                (decl.map(|decl| table.decl(decl)), domain.clone())
            }
            _ => unreachable!("an enumerated type is declared by an enumeration"),
        };
        Some(Self::new(EnumDeclaration {
            name: data.map(|data| data.name.clone()),
            named: matches!(decl, Decl::Named(_)),
            scope: data.and_then(|data| data.scope.clone()),
            typename: data.and_then(|data| data.typename.clone()),
            domain,
            exact: data.and_then(|data| data.exact.clone()),
            dims: dims.len(),
        }))
    }

    /// The kept enumerated type as typedef `name` of `scope` names it
    /// (6.18), written `typename` by `$typename`. A named one stays as it
    /// is, as an earlier typedef named it.
    pub(super) fn name(
        &mut self,
        name: &str,
        scope: Option<&Arc<str>>,
        typename: &super::type_names::TypedefName,
    ) {
        if let Some(declaration) = &mut self.0
            && !declaration.named
        {
            let declaration = Arc::make_mut(declaration);
            declaration.name = Some(name.into());
            declaration.named = true;
            declaration.scope = scope.cloned();
            declaration.typename = Some(typename.clone());
        }
    }
}

/// Hashes what [`PartialEq`] compares but the spelling of the typedef,
/// which the name and scope tell.
impl std::hash::Hash for EnumDeclaration {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (
            &self.name,
            self.named,
            &self.scope,
            &self.domain,
            &self.exact,
            self.dims,
        )
            .hash(state);
    }
}

impl EnumDeclaration {
    /// The element of a packed type of `dimensions` packed dimensions that
    /// is this enumerated type, or a packed array of it if it has more
    /// dimensions than the enumerated type (7.4.1), declared in `table`.
    pub(super) fn element(&self, table: &mut TyTable, dimensions: usize) -> PackedElement {
        let array_dims = dimensions.saturating_sub(self.dims);
        let declared = self
            .name
            .as_deref()
            .map(|name| table.declare(name, self.scope.as_deref()));
        if let (Some(id), Some(exact)) = (declared, &self.exact) {
            table.decls[id.0 as usize].exact = Some(exact.clone());
        }
        let decl = match declared {
            Some(decl) if self.named => {
                table.record_spelling(decl, self.typename.as_ref(), None);
                if let Some(domain) = &self.domain {
                    table.record_enum_domain(decl, domain);
                }
                Decl::Named(decl)
            }
            decl => Decl::AnonymousEnum {
                decl,
                domain: self.domain.clone(),
            },
        };
        PackedElement::Enum { decl, array_dims }
    }
}

impl TyTable {
    /// The type of member `name` of a value of structure type `aggregate`,
    /// packed or unpacked (7.2): a packed structure only when it is one
    /// structure, not a packed array of them.
    pub fn member(&self, aggregate: TyId, name: &str) -> Option<TyId> {
        let members = match self.data(aggregate) {
            TyData::UnpackedStruct(Decl::Aggregate { members, .. })
            | TyData::UnpackedUnion(Decl::Aggregate { members, .. }) => members,
            TyData::Packed(Packed {
                element: PackedElement::Aggregate(Decl::Aggregate { members, .. }),
                dims,
                ..
            }) if dims.len() == 1 => members,
            _ => return None,
        };
        members
            .iter()
            .find(|(member, _)| member.as_ref() == name)
            .map(|(_, ty)| *ty)
    }

    /// Records that class `class` extends or implements `supertypes`.
    pub fn record_supertypes(&mut self, class: TyId, supertypes: Supertypes) {
        self.supertypes.insert(class, supertypes);
    }

    /// The base class and interface classes recorded of class `class`.
    pub fn supertypes(&self, class: TyId) -> Option<&Supertypes> {
        self.supertypes.get(&class)
    }

    /// Class `class` and its base classes, nearest first, as far as their
    /// supertypes are recorded.
    pub fn base_classes(&self, class: TyId) -> Vec<TyId> {
        let mut classes = vec![class];
        while let Some(base) = self
            .supertypes(*classes.last().unwrap())
            .and_then(|supertypes| supertypes.base)
            && !classes.contains(&base)
        {
            classes.push(base);
        }
        classes
    }

    /// Class `class` and every class it derives from or implements as far as
    /// their supertypes are recorded.
    pub fn lineage(&self, class: TyId) -> Vec<TyId> {
        let mut lineage = vec![class];
        let mut next = 0;
        while let Some(&class) = lineage.get(next) {
            next += 1;
            let Some(supertypes) = self.supertypes(class) else {
                continue;
            };
            for &supertype in supertypes.base.iter().chain(supertypes.interfaces.iter()) {
                if !lineage.contains(&supertype) {
                    lineage.push(supertype);
                }
            }
        }
        lineage
    }

    pub(super) fn retain(&self, id: TyId) -> RetainedType {
        let node = &self.types[id.0 as usize].0;
        RetainedType {
            id,
            node: Arc::downgrade(node),
            class: match &**node {
                TyData::Class(Decl::Class(decl)) => Some(self.decl(*decl).name.clone()),
                _ => None,
            },
        }
    }

    pub(super) fn last_closed_aggregate(&self, shape: &Arc<VariableShape>) -> Option<TyId> {
        let (known, id) = self.last_closed_aggregate.as_ref()?;
        Arc::ptr_eq(known, shape).then_some(*id)
    }

    pub(super) fn remember_closed_aggregate(&mut self, shape: Arc<VariableShape>, id: TyId) {
        self.last_closed_aggregate = Some((shape, id));
    }

    /// The type of the closed shape `shape` of hash `key`, once it is known.
    pub(super) fn closed_shape(&self, key: u64, shape: &VariableShape) -> Option<TyId> {
        self.closed_shapes
            .get(&key)?
            .iter()
            .find(|(known, _)| known.same_closed(shape))
            .map(|(_, id)| *id)
    }

    /// Remember the type `id` of the closed shape `shape` of hash `key`.
    pub(super) fn insert_closed_shape(&mut self, key: u64, shape: Arc<VariableShape>, id: TyId) {
        self.closed_shapes.entry(key).or_default().push((shape, id));
    }

    /// The declaration `name` of elaborated scope `scope`, or of a package or
    /// compilation unit when `scope` is `None`.
    pub fn declare(&mut self, name: &str, scope: Option<&str>) -> DeclId {
        if let Some(&id) = self
            .decl_ids
            .get(name)
            .and_then(|scopes| scopes.get(scope.unwrap_or("")))
        {
            return id;
        }
        let id = DeclId(self.decls.len() as u32);
        let data = DeclData {
            name: name.into(),
            scope: scope.map(Into::into),
            domain: None,
            exact: None,
            typename: None,
            aggregate: None,
            arguments: None,
        };
        self.decl_ids
            .entry(data.name.clone())
            .or_default()
            .insert(data.scope.clone().unwrap_or_else(|| "".into()), id);
        self.decls.push(data);
        id
    }

    /// The declaration of class or class specialization `name`.
    pub fn class(&mut self, name: &str) -> Decl {
        Decl::Class(Self::named_decl(&mut self.decls, &mut self.class_ids, name))
    }

    /// The declaration of interface `name`.
    pub fn interface(&mut self, name: &str) -> Decl {
        Decl::Interface(Self::named_decl(
            &mut self.decls,
            &mut self.interface_ids,
            name,
        ))
    }

    /// The declaration of the specialization of parameterized interface
    /// `name` whose value parameters, in the order the interface declares
    /// them, have `values`: a virtual interface type of it is another type
    /// than one of another specialization (IEEE 1800-2023 25.9).
    pub fn interface_specialization(&mut self, name: &str, values: &Arc<[i128]>) -> Decl {
        let key = (Arc::<str>::from(name), values.clone());
        if let Some(&id) = self.interface_specializations.get(&key) {
            return Decl::Interface(id);
        }
        let id = DeclId(self.decls.len() as u32);
        self.decls.push(DeclData {
            name: key.0.clone(),
            scope: None,
            domain: None,
            exact: None,
            typename: None,
            aggregate: None,
            arguments: Some(
                values
                    .iter()
                    .map(|value| ClassArgument::Value(Some(*value)))
                    .collect(),
            ),
        });
        self.interface_specializations.insert(key, id);
        Decl::Interface(id)
    }

    fn named_decl(
        decls: &mut Vec<DeclData>,
        ids: &mut HashMap<Arc<str>, DeclId>,
        name: &str,
    ) -> DeclId {
        if let Some(&id) = ids.get(name) {
            return id;
        }
        let id = DeclId(decls.len() as u32);
        let name: Arc<str> = name.into();
        decls.push(DeclData {
            name: name.clone(),
            scope: None,
            domain: None,
            exact: None,
            typename: None,
            aggregate: None,
            arguments: None,
        });
        ids.insert(name, id);
        id
    }

    /// Declaration `id`.
    pub fn decl(&self, id: DeclId) -> &DeclData {
        &self.decls[id.0 as usize]
    }

    /// Record that `scope`, the elaborated scope of an analysis of a design
    /// element, is that element with the parameter values `text` writes.
    pub fn record_analysis_scope(&mut self, scope: Arc<str>, text: String) {
        self.analysis_scopes.insert(scope, text.into());
    }

    /// Whether [`Self::record_analysis_scope`] recorded `scope`.
    pub fn records_analysis_scope(&self, scope: &str) -> bool {
        self.analysis_scopes.contains_key(scope)
    }

    /// The declaration of enumeration, structure or union type `id`, or of
    /// the elements of a packed array of one, as the name of a class
    /// specialization writes it (IEEE 1800-2023 8.25): its name, then the
    /// elaborated scope that declares it, with the design element of that
    /// scope written by its name and parameter values. The text is the same
    /// in every run, as it holds no hash, address or id; an anonymous
    /// enumeration without a recorded declaration is written by its
    /// members. `None` for another type.
    pub fn declaration_key(&self, mut id: TyId) -> Option<String> {
        // A fixed-size unpacked array is one of its elements, whose
        // dimensions the name writes itself.
        while let TyData::Array {
            kind: ArrayKind::Fixed(_),
            element,
        } = self.data(id)
        {
            id = *element;
        }
        let decl = match self.data(id) {
            TyData::Packed(Packed {
                element: PackedElement::Enum { decl, .. } | PackedElement::Aggregate(decl),
                ..
            })
            | TyData::UnpackedStruct(decl) => decl,
            _ => return None,
        };
        let decl = match decl {
            Decl::Named(decl)
            | Decl::Aggregate { decl, .. }
            | Decl::AnonymousEnum {
                decl: Some(decl), ..
            } => self.decl(*decl),
            Decl::AnonymousEnum { decl: None, .. } => return Some(self.spell(id)),
            Decl::Class(_) | Decl::Interface(_) => return None,
        };
        Some(match &decl.scope {
            Some(scope) => format!("{}@{}", decl.name, self.scope_key(scope)),
            None => decl.name.to_string(),
        })
    }

    /// Type `id` as the name of a class specialization or of the analysis
    /// of a design element writes it: as a diagnostic spells it, with the
    /// declaration of an enumeration, structure or union (see
    /// [`Self::declaration_key`]), and the same in every run.
    pub fn canonical_text(&self, id: TyId) -> String {
        match self.data(id) {
            TyData::Array { kind, element } => {
                let dimension = match kind {
                    ArrayKind::Fixed(range) => format!("[{}:{}]", range.left, range.right),
                    ArrayKind::Dynamic => "[]".to_owned(),
                    ArrayKind::Queue { bound: None } => "[$]".to_owned(),
                    ArrayKind::Queue { bound: Some(bound) } => format!("[$:{bound}]"),
                    ArrayKind::Associative { key: Some(key) } => {
                        format!("[{}]", self.canonical_text(*key))
                    }
                    ArrayKind::Associative { key: None } => "[*]".into(),
                };
                format!("{}{dimension}", self.canonical_text(*element))
            }
            _ => match self.declaration_key(id) {
                Some(declaration) => format!("{}@{declaration}", self.spell(id)),
                None => self.spell(id),
            },
        }
    }

    /// `scope` with the analysis it begins with written by its design
    /// element and parameter values, which its name only hashes.
    fn scope_key(&self, scope: &str) -> String {
        self.analysis_scopes
            .iter()
            .find_map(|(analysis, text)| {
                let rest = scope.strip_prefix(&**analysis)?;
                (rest.is_empty() || rest.starts_with('.') || rest.starts_with("::"))
                    .then(|| format!("{text}{rest}"))
            })
            .unwrap_or_else(|| scope.to_owned())
    }

    /// The id of type `data`.
    pub fn intern(&mut self, data: TyData) -> TyId {
        if let Some(&id) = self.ids.get(&data) {
            return id;
        }
        let canonical = match self.canonical_data(&data) {
            Some(canonical) => self.intern(canonical),
            None => TyId(self.types.len() as u32),
        };
        let id = TyId(self.types.len() as u32);
        self.has_unpacked_union |= matches!(data, TyData::UnpackedUnion(_));
        self.chandle |= matches!(data, TyData::Chandle);
        let data = Arc::new(data);
        self.types.push((data.clone(), canonical));
        self.ids.insert(data, id);
        id
    }

    /// Whether some type of the analysis is a `chandle` (6.14): binding the
    /// `chandle` type, a DPI formal of it or a type parameter bound to one
    /// interns it ([`Self::declare_chandle`]), as typing any value of it does.
    pub fn has_chandle(&self) -> bool {
        self.chandle
    }

    /// Record that the analysis has a `chandle` type: a declaration, a
    /// formal or a type argument names one.
    pub fn declare_chandle(&mut self) {
        self.intern(TyData::Chandle);
    }

    /// The type `id` names.
    pub fn data(&self, id: TyId) -> &TyData {
        &self.types[id.0 as usize].0
    }

    /// Record the declaration `aggregate` of unpacked structure type `id`.
    pub(super) fn record_struct(
        &mut self,
        id: TyId,
        aggregate: &Arc<super::unpacked_structs::UnpackedStruct>,
    ) {
        let Some(known) = self.structs.get(&id) else {
            self.structs.insert(id, aggregate.clone());
            return;
        };
        debug_assert!(
            known.same_layout(aggregate),
            "one declaration of unpacked structure type {:?}: {known:?} and {aggregate:?}",
            match self.data(id) {
                TyData::UnpackedStruct(Decl::Aggregate { decl, .. }) => Some(self.decl(*decl)),
                _ => None,
            }
        );
    }

    /// Record the container type `container` of dynamic array, queue or
    /// associative array type `id`.
    pub(super) fn record_container(&mut self, id: TyId, container: &Arc<super::ContainerType>) {
        // The storage of a fixed-size array property has the range of its
        // declaration, which the type does not tell (see
        // `classes::Property::storage`).
        if container.fixed.is_some() {
            return;
        }
        let Some(known) = self.containers.get(&id) else {
            self.containers.insert(id, container.clone());
            return;
        };
        // Containers of the same type agree in what their element and index
        // types evaluate to, though another scope may spell their bounds
        // with other constants.
        debug_assert!(
            known.layout == container.layout && known.record == container.record,
            "one container type of dynamic array type {:?}: {known:?} and {container:?}",
            self.data(id)
        );
    }

    /// The container type of dynamic array, queue or associative array type
    /// `id` (7.5, 7.10, 7.8), or of the elements of a fixed-size unpacked
    /// array of them (7.4.2), once a value of it has been converted.
    pub(super) fn container(&self, id: TyId) -> Option<&Arc<super::ContainerType>> {
        let id = self.fixed_element(id);
        // Only a dynamically sized array is registered; any other type
        // needs no lookup.
        match self.data(id) {
            TyData::Array {
                kind: ArrayKind::Fixed(_),
                ..
            } => None,
            TyData::Array { .. } => self.containers.get(&id),
            _ => None,
        }
    }

    /// The declaration of unpacked structure type `id`, or of the elements
    /// of a fixed-size unpacked array of them (7.2, 7.4.2), once a value of
    /// it has been converted.
    pub(super) fn unpacked_struct(
        &self,
        id: TyId,
    ) -> Option<&Arc<super::unpacked_structs::UnpackedStruct>> {
        self.structs.get(&self.fixed_element(id))
    }

    /// Declared dimensions from the slowest-varying unpacked dimension
    /// through the terminal packed or string dimensions (20.7).
    pub(super) fn array_dimensions(&self, mut id: TyId) -> impl Iterator<Item = ArrayKind> + '_ {
        let mut terminal_index = 0;
        std::iter::from_fn(move || match self.data(id) {
            TyData::Array { kind, element } => {
                id = *element;
                Some(kind.clone())
            }
            TyData::Packed(packed) => {
                let range = *packed.dims.get(terminal_index)?;
                terminal_index += 1;
                Some(ArrayKind::Fixed(range))
            }
            TyData::String if terminal_index == 0 => {
                terminal_index += 1;
                Some(ArrayKind::Dynamic)
            }
            _ => None,
        })
    }

    /// Total and unpacked dimension counts of a declared type (20.7).
    pub(super) fn dimension_counts(&self, mut id: TyId) -> (usize, usize) {
        let mut unpacked = 0;
        loop {
            match self.data(id) {
                TyData::Array { element, .. } => {
                    unpacked += 1;
                    id = *element;
                }
                TyData::Packed(packed) => return (unpacked + packed.dims.len(), unpacked),
                TyData::String => return (unpacked + 1, unpacked),
                _ => return (unpacked, unpacked),
            }
        }
    }

    /// The number of array dimensions around an unpacked structure.
    /// Its members and its flattened storage add no dimensions (20.7).
    pub(super) fn unpacked_struct_dimensions(&self, mut id: TyId) -> Option<usize> {
        let mut count = 0;
        while let TyData::Array { element, .. } = self.data(id) {
            count += 1;
            id = *element;
        }
        self.is_unpacked_struct(id).then_some(count)
    }

    /// Whether a value of type `id` may hold a handle of a class that
    /// `class` is true of: a handle, an array or container of them, or an
    /// unpacked structure with such a member (IEEE 1800-2023 8.4, 7.2, 7.4).
    pub(super) fn holds_class(&self, id: TyId, class: &dyn Fn(&str) -> bool) -> bool {
        match self.data(id) {
            TyData::Class(Decl::Class(decl)) => class(&self.decl(*decl).name),
            TyData::Array { element, .. } => self.holds_class(*element, class),
            TyData::UnpackedStruct(Decl::Aggregate { members, .. }) => members
                .iter()
                .any(|(_, member)| self.holds_class(*member, class)),
            _ => false,
        }
    }

    pub(super) fn is_fixed_chandle_array(&self, ty: TyId) -> bool {
        let element = self.fixed_element(ty);
        ty != element && matches!(self.data(element), TyData::Chandle)
    }

    /// Whether a value holds a chandle directly, in an array, or in an
    /// unpacked structure member (6.14, 7.2, 7.4).
    pub(super) fn holds_chandle(&self, id: TyId) -> bool {
        match self.data(id) {
            TyData::Chandle => true,
            TyData::Array { element, .. } => self.holds_chandle(*element),
            TyData::UnpackedStruct(Decl::Aggregate { members, .. }) => members
                .iter()
                .any(|(_, member)| self.holds_chandle(*member)),
            _ => false,
        }
    }

    /// The class of handle type `id`, or of the elements of a fixed-size
    /// unpacked array of handles (IEEE 1800-2023 8.4, 7.4.2).
    pub fn handle_class(&self, id: TyId) -> Option<&Arc<str>> {
        match self.data(self.fixed_element(id)) {
            TyData::Class(Decl::Class(decl)) => Some(&self.decl(*decl).name),
            _ => None,
        }
    }

    /// Type `id` without the integer type keyword that declared it, which
    /// only `$typename` tells apart (20.6.1, 6.22.1 e).
    pub fn without_keyword(&mut self, id: TyId) -> TyId {
        match self.data(id) {
            TyData::Packed(packed) if packed.keyword.is_some() => {
                let packed = Packed {
                    keyword: None,
                    ..packed.clone()
                };
                self.intern(TyData::Packed(packed))
            }
            _ => id,
        }
    }

    /// The element of `id` through `dimensions` fixed-size unpacked
    /// dimensions (7.4.2), if it has as many.
    pub fn unpacked_element(&self, mut id: TyId, dimensions: usize) -> Option<TyId> {
        for _ in 0..dimensions {
            match self.data(id) {
                TyData::Array {
                    kind: ArrayKind::Fixed(_),
                    element,
                } => id = *element,
                _ => return None,
            }
        }
        Some(id)
    }

    /// The element of `id` if it is a fixed-size unpacked array, through
    /// every dimension, else `id` (7.4.2).
    pub fn fixed_element(&self, mut id: TyId) -> TyId {
        while let TyData::Array {
            kind: ArrayKind::Fixed(_),
            element,
        } = self.data(id)
        {
            id = *element;
        }
        id
    }

    /// Whether `a` and `b` are matching types (IEEE 1800-2023 6.22.1).
    pub fn matches(&self, a: TyId, b: TyId) -> bool {
        self.canonical(a) == self.canonical(b)
    }

    /// The type that every type matching `id` shares.
    pub fn canonical(&self, id: TyId) -> TyId {
        self.types[id.0 as usize].1
    }

    // Without nominal declarations, analysis only extends the structural
    // type interner. Its caches do not affect the identity of a type.
    pub(super) fn structural(&self) -> bool {
        self.decls.is_empty()
            && !self.chandle
            && !self.has_unpacked_union
            && self.types.iter().all(|(t, _)| {
                matches!(
                    t.as_ref(),
                    TyData::Packed(Packed {
                        element: PackedElement::Bits,
                        ..
                    }) | TyData::Array {
                        kind: ArrayKind::Fixed(_),
                        ..
                    } | TyData::Real
                        | TyData::Shortreal
                        | TyData::String
                        | TyData::Null
                )
            })
    }

    pub(super) fn fork_structural(&self) -> Self {
        Self {
            types: self.types.clone(),
            ids: self.ids.clone(),
            ..Self::default()
        }
    }

    /// Intern in the same order as one worker would, rewriting array
    /// elements through the translation for their already-interned types.
    pub(super) fn incorporate(&mut self, work: Self, ir: &mut crate::ir::Ir) {
        let prefix = self
            .types
            .iter()
            .zip(&work.types)
            .take_while(|(a, b)| Arc::ptr_eq(&a.0, &b.0))
            .count();
        let mut ids = Vec::with_capacity(work.types.len() - prefix);
        let translate = |id: TyId, ids: &[TyId]| {
            if (id.0 as usize) < prefix {
                id
            } else {
                ids[id.0 as usize - prefix]
            }
        };
        for (ty, _) in &work.types[prefix..] {
            let mut data = (**ty).clone();
            if let TyData::Array { element, .. } = &mut data {
                *element = translate(*element, &ids);
            }
            ids.push(self.intern(data));
        }
        let translate = |id| translate(id, &ids);
        ir.remap_types(translate, |ty| {
            for binding in [&mut ty.binding, &mut ty.element] {
                if let Some(id) = binding.get(&work) {
                    binding.set(self, translate(id));
                }
            }
        });
        for (scope, description) in work.analysis_scopes {
            self.analysis_scopes.entry(scope).or_insert(description);
        }
    }

    /// How many types the table holds.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.types.len()
    }

    /// The canonical form of `data` if it is not `data` itself: the type
    /// without what tells matching types apart.
    fn canonical_data(&self, data: &TyData) -> Option<TyData> {
        let canonical = match data {
            TyData::Packed(packed) => TyData::Packed(Packed {
                keyword: None,
                ..packed.clone()
            }),
            TyData::Array { kind, element } => TyData::Array {
                kind: match kind {
                    ArrayKind::Associative { key } => ArrayKind::Associative {
                        key: key.map(|key| self.canonical(key)),
                    },
                    kind => kind.clone(),
                },
                element: self.canonical(*element),
            },
            _ => return None,
        };
        (canonical != *data).then_some(canonical)
    }
}
