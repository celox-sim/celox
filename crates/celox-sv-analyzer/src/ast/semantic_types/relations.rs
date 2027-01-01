//! Type compatibility (IEEE 1800-2023 6.22) between interned types.
use super::*;

/// Why a value of one type cannot be assigned to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) enum Mismatch {
    /// The source or the target is not an unpacked array.
    NotArrays,
    /// Only an associative array is assigned to an associative array (7.9.9).
    Associative,
    /// The index types of two associative arrays differ (7.9.9).
    IndexType,
    /// The element types are not equivalent (7.6).
    ElementType,
    /// A fixed-size target has another number of elements than the source.
    Size { actual: u128, target: u128 },
    /// The source or the target is not a handle.
    NotHandles,
    /// The source's class neither is nor derives from or implements the
    /// target's (8.16, 8.26.5).
    ClassHandle,
    /// A virtual interface of another interface, or with a modport that the
    /// target's is not (25.9).
    VirtualInterface,
    /// A value of another type than an enumeration's is assigned to it
    /// without a cast (6.19.4).
    Enum,
    /// The types have no assignment between them (6.22.3).
    NotAssignable,
    /// The types have no cast between them (6.22.4, 6.24).
    NotCastable,
}

/// How a cast that the types allow converts its operand (IEEE 1800-2023
/// 6.24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ast) enum Castable {
    /// The operand is assignment compatible: the cast assigns it (6.24.1).
    Assign(Assignable),
    /// To an enumeration from a value of another type, converted to its base
    /// type without checking that it is a member (6.19.4).
    Enum,
    /// Between bit-stream types (6.24.3), with the sizes in bits of the
    /// source and the target when they are fixed: a fixed size the other
    /// has only at run time is checked there.
    BitStream {
        source_bits: Option<u128>,
        target_bits: Option<u128>,
    },
    /// A class handle whose object `$cast` checks at run time (8.16): to a
    /// class derived from the source's, or from an interface class.
    Dynamic,
}

/// What an assignment that the types allow still checks when it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ast) enum Assignable {
    Always,
    /// The source is resized at run time; a fixed-size target of this many
    /// elements takes it only if it has as many (7.6).
    WhenSized(u128),
}

impl TyData {
    pub(in crate::ast) fn is_numeric(&self) -> bool {
        matches!(self, Self::Packed(_) | Self::Real | Self::Shortreal)
    }
}

impl TyTable {
    /// A cast to these sequence types supplies an element context to
    /// an unpacked concatenation before bit-stream conversion (6.24.1,
    /// 10.8, 10.10). Some operands, such as reals, cannot form a packed
    /// concatenation at all.
    pub(in crate::ast) fn array_concatenation_cast(&self, id: TyId) -> bool {
        match self.data(id) {
            TyData::Array {
                kind: ArrayKind::Dynamic | ArrayKind::Queue { .. },
                ..
            } => true,
            TyData::Array {
                kind: ArrayKind::Fixed(_),
                element,
            } => self.data(*element).is_numeric(),
            _ => false,
        }
    }

    /// Whether `id` is an integral type: a packed type, made of bits, of an
    /// enumeration or of a packed structure or union (IEEE 1800-2023 6.11.1).
    pub fn is_integral(&self, id: TyId) -> bool {
        matches!(self.data(id), TyData::Packed(_))
    }

    /// The members of the enumeration `id` is, or is a packed array of
    /// (6.19).
    pub fn enum_domain(&self, id: TyId) -> Option<&Arc<super::super::enums::EnumDomain>> {
        let TyData::Packed(Packed {
            element: PackedElement::Enum { decl, .. },
            ..
        }) = self.data(id)
        else {
            return None;
        };
        match decl {
            Decl::AnonymousEnum { domain, .. } => domain.as_ref(),
            Decl::Named(decl) => self.decl(*decl).domain.as_ref(),
            _ => None,
        }
    }

    /// Full-width patterns of the members of a named or anonymous enum.
    pub fn exact_enum(&self, decl: &Decl) -> Option<&super::super::enums::ExactEnum> {
        let id = match decl {
            Decl::Named(id) | Decl::AnonymousEnum { decl: Some(id), .. } => *id,
            _ => return None,
        };
        self.decl(id).exact.as_deref()
    }

    /// Record how `$typename` names declaration `decl`: the `typename` of
    /// its typedef and the `aggregate` keyword of a structure or union.
    pub(in crate::ast) fn record_spelling(
        &mut self,
        decl: super::DeclId,
        typename: Option<&super::super::type_names::TypedefName>,
        aggregate: Option<&'static str>,
    ) {
        let data = &mut self.decls[decl.0 as usize];
        if let Some(typename) = typename {
            let recorded = data.typename.get_or_insert_with(|| typename.clone());
            debug_assert!(
                recorded == typename,
                "declaration `{}` of scope {:?} named {recorded:?} and {typename:?}",
                data.name,
                data.scope
            );
        }
        if let Some(aggregate) = aggregate {
            let recorded = data.aggregate.get_or_insert(aggregate);
            debug_assert!(
                *recorded == aggregate,
                "declaration `{}` of scope {:?} is both a {recorded} and a {aggregate}",
                data.name,
                data.scope
            );
        }
    }

    /// Record the parameter values `arguments` of class specialization
    /// `decl`.
    pub(in crate::ast) fn record_class_arguments(
        &mut self,
        decl: super::DeclId,
        arguments: Arc<[super::ClassArgument]>,
    ) {
        let data = &mut self.decls[decl.0 as usize];
        let recorded = data.arguments.get_or_insert_with(|| arguments.clone());
        debug_assert!(
            *recorded == arguments,
            "class `{}` specialized with {recorded:?} and {arguments:?}",
            data.name
        );
    }

    /// Record the members of the enumeration declaration `decl` declares
    /// (6.19). A declaration is one per elaborated scope, which its
    /// parameters belong to, so it has one set of members.
    pub(in crate::ast) fn record_enum_domain(
        &mut self,
        decl: super::DeclId,
        domain: &Arc<super::super::enums::EnumDomain>,
    ) {
        let data = &mut self.decls[decl.0 as usize];
        let recorded = data.domain.get_or_insert_with(|| domain.clone());
        debug_assert!(
            recorded == domain,
            "enumeration `{}` of scope {:?} recorded with two sets of members",
            data.name,
            data.scope
        );
    }

    /// Whether `id` is an enumerated type (`Some(false)`) or a packed array
    /// of one (`Some(true)`), which tells its enumeration (6.19, 7.4.1).
    pub fn enumeration(&self, id: TyId) -> Option<bool> {
        match self.data(id) {
            TyData::Packed(Packed {
                element: PackedElement::Enum { array_dims, .. },
                ..
            }) => Some(*array_dims != 0),
            _ => None,
        }
    }

    /// Whether `id` is an enumerated type, not a packed array of one (6.19).
    pub fn is_enum(&self, id: TyId) -> bool {
        matches!(self.data(id), TyData::Packed(packed) if scalar_enum(packed))
    }

    /// Whether `id` is an unpacked structure type, not an array of one (7.2).
    pub fn is_unpacked_struct(&self, id: TyId) -> bool {
        matches!(self.data(id), TyData::UnpackedStruct(_))
    }

    /// Whether `a` and `b` are equivalent types (IEEE 1800-2023 6.22.2).
    pub fn equivalent(&self, a: TyId, b: TyId) -> bool {
        if self.matches(a, b) {
            return true;
        }
        match (self.data(a), self.data(b)) {
            // Rule c: the same number of bits, states and signing; an
            // enumeration is not a packed array, but an array of one is.
            (TyData::Packed(a), TyData::Packed(b)) => {
                !scalar_enum(a)
                    && !scalar_enum(b)
                    && a.bits() == b.bits()
                    && a.four_state == b.four_state
                    && a.signed == b.signed
            }
            (
                TyData::Array {
                    kind: a_kind,
                    element: a_element,
                },
                TyData::Array {
                    kind: b_kind,
                    element: b_element,
                },
            ) => {
                let kinds = match (a_kind, b_kind) {
                    // Rule d: bounds may differ.
                    (ArrayKind::Fixed(a), ArrayKind::Fixed(b)) => a.size() == b.size(),
                    // Rule e: the same kind and equivalent index types.
                    (ArrayKind::Dynamic, ArrayKind::Dynamic)
                    | (ArrayKind::Queue { .. }, ArrayKind::Queue { .. }) => true,
                    (ArrayKind::Associative { key: a }, ArrayKind::Associative { key: b }) => {
                        match (a, b) {
                            (Some(a), Some(b)) => self.equivalent(*a, *b),
                            _ => a == b,
                        }
                    }
                    _ => false,
                };
                kinds && self.equivalent(*a_element, *b_element)
            }
            _ => false,
        }
    }

    /// Whether distributing `actual` element-by-element across an instance
    /// array of `count` elements produces a type equivalent to `formal`
    /// (IEEE 1800-2023 7.4.1, 23.3.2.3, 23.3.3.5).
    pub fn distributed_element_equivalent(&self, actual: TyId, formal: TyId, count: usize) -> bool {
        let count = count as u128;
        match (self.data(actual), self.data(formal)) {
            (
                TyData::Array {
                    kind: ArrayKind::Fixed(range),
                    element,
                },
                _,
            ) if range.size() == count => self.equivalent(*element, formal),
            (TyData::Packed(a), TyData::Packed(b))
                if b.bits().checked_mul(count) == Some(a.bits())
                    && a.four_state == b.four_state =>
            {
                let mut peeled = 0usize;
                let mut product = 1u128;
                for dim in &a.dims {
                    let Some(next) = product.checked_mul(dim.size()) else {
                        break;
                    };
                    product = next;
                    peeled += 1;
                    if product >= count {
                        break;
                    }
                }
                let peels_dims = (product == count && peeled > 0).then_some(peeled);
                if let PackedElement::Enum {
                    decl: a_decl,
                    array_dims,
                } = &a.element
                    && *array_dims > 0
                    && peels_dims == Some(*array_dims)
                {
                    return matches!(
                        &b.element,
                        PackedElement::Enum {
                            decl: b_decl,
                            array_dims: 0,
                        } if a_decl == b_decl
                    );
                }
                if scalar_enum(b) {
                    return false;
                }
                let element_signed = peels_dims.is_some() && a.signed_element_depth == peels_dims;
                element_signed == b.signed
            }
            _ => false,
        }
    }

    /// Whether two equivalent types agree on queue bounds at every array
    /// nesting level. [`Self::equivalent`] ignores queue bounds per IEEE
    /// 1800-2023 6.22.2, whereas `ref` port connections require matching bounds
    /// at every level.
    pub(crate) fn queue_bounds_match(&self, a: TyId, b: TyId) -> bool {
        match (self.data(a), self.data(b)) {
            (
                TyData::Array {
                    kind: a_kind,
                    element: a_element,
                },
                TyData::Array {
                    kind: b_kind,
                    element: b_element,
                },
            ) => {
                let bounds_ok = match (a_kind, b_kind) {
                    (ArrayKind::Queue { bound: a_bound }, ArrayKind::Queue { bound: b_bound }) => {
                        a_bound == b_bound
                    }
                    (
                        ArrayKind::Associative { key: Some(a_key) },
                        ArrayKind::Associative { key: Some(b_key) },
                    ) => self.queue_bounds_match(*a_key, *b_key),
                    _ => true,
                };
                bounds_ok && self.queue_bounds_match(*a_element, *b_element)
            }
            _ => true,
        }
    }

    /// Whether an unpacked array of type `source` may be assigned to one of
    /// type `target` (IEEE 1800-2023 7.6, 7.9.9): the kinds of their
    /// slowest-varying dimensions may differ, but their elements are
    /// equivalent and a fixed-size target has as many elements.
    pub fn assignable_array(&self, source: TyId, target: TyId) -> Result<Assignable, Mismatch> {
        let (
            TyData::Array {
                kind: source_kind,
                element: source_element,
            },
            TyData::Array {
                kind: target_kind,
                element: target_element,
            },
        ) = (self.data(source), self.data(target))
        else {
            return Err(Mismatch::NotArrays);
        };
        let assignable = match (source_kind, target_kind) {
            (ArrayKind::Associative { key: source }, ArrayKind::Associative { key: target }) => {
                if !match (source, target) {
                    (Some(a), Some(b)) => self.matches(*a, *b),
                    _ => source == target,
                } {
                    return Err(Mismatch::IndexType);
                }
                Assignable::Always
            }
            (ArrayKind::Associative { .. }, _) | (_, ArrayKind::Associative { .. }) => {
                return Err(Mismatch::Associative);
            }
            (ArrayKind::Fixed(source), ArrayKind::Fixed(target)) => {
                if source.size() != target.size() {
                    return Err(Mismatch::Size {
                        actual: source.size(),
                        target: target.size(),
                    });
                }
                Assignable::Always
            }
            (_, ArrayKind::Fixed(target)) => Assignable::WhenSized(target.size()),
            _ => Assignable::Always,
        };
        if !self.equivalent(*source_element, *target_element) {
            return Err(Mismatch::ElementType);
        }
        Ok(assignable)
    }

    /// Whether a handle of type `source` may be assigned to a handle of type
    /// `target` (IEEE 1800-2023 6.22.3): `null` to any class, chandle or
    /// virtual interface handle (6.11.1, 6.14, 25.9), and a class to its own
    /// class, a class it derives from or an interface class it implements
    /// (8.16, 8.26.5), as far as the classes' supertypes are recorded; a
    /// virtual interface takes one of its interface with no modport or with
    /// its own modport (25.9).
    pub fn assignable_handle(&self, source: TyId, target: TyId) -> Result<(), Mismatch> {
        match (self.data(source), self.data(target)) {
            (
                TyData::VirtualInterface {
                    interface: source_interface,
                    modport: source_modport,
                },
                TyData::VirtualInterface {
                    interface: target_interface,
                    modport: target_modport,
                },
            ) => {
                if source_interface == target_interface
                    && (source_modport.is_none() || source_modport == target_modport)
                {
                    Ok(())
                } else {
                    Err(Mismatch::VirtualInterface)
                }
            }
            (
                TyData::Null,
                TyData::Class(_) | TyData::Chandle | TyData::VirtualInterface { .. },
            ) => Ok(()),
            (TyData::Class(_), TyData::Class(_)) => {
                if self.lineage(source).contains(&target) {
                    Ok(())
                } else {
                    Err(Mismatch::ClassHandle)
                }
            }
            _ => Err(Mismatch::NotHandles),
        }
    }

    /// Whether a value of type `source` may be assigned to a variable of
    /// type `target` (IEEE 1800-2023 6.22.3): numeric types convert into
    /// each other except into an enumeration, which takes only its own type
    /// (6.19.4); strings, structures and handles take their own kinds; and
    /// unpacked arrays follow [`Self::assignable_array`]. An integral value
    /// is assigned to a string only by a cast (6.16).
    pub fn assignable(&self, source: TyId, target: TyId) -> Result<Assignable, Mismatch> {
        if self.matches(source, target) {
            return Ok(Assignable::Always);
        }
        match (self.data(source), self.data(target)) {
            (TyData::Array { .. }, TyData::Array { .. }) => self.assignable_array(source, target),
            (
                TyData::Null | TyData::Class(_) | TyData::Chandle | TyData::VirtualInterface { .. },
                _,
            )
            | (_, TyData::Class(_) | TyData::Chandle | TyData::VirtualInterface { .. }) => self
                .assignable_handle(source, target)
                .map(|()| Assignable::Always),
            (_, TyData::Packed(packed)) if scalar_enum(packed) => Err(Mismatch::Enum),
            (source, target) if source.is_numeric() && target.is_numeric() => {
                Ok(Assignable::Always)
            }
            (TyData::UnpackedStruct(_), TyData::UnpackedStruct(_))
                if self.equivalent(source, target) =>
            {
                Ok(Assignable::Always)
            }
            _ => Err(Mismatch::NotAssignable),
        }
    }

    /// Whether a value of type `source` may be cast to type `target` (IEEE
    /// 1800-2023 6.22.4): assignment compatible types, an enumeration from a
    /// numeric value (6.19.4), class handles that `$cast` checks at run time
    /// (8.16), and bit-stream types (6.24.3) other than into a class or a
    /// type holding an associative array.
    pub fn castable(&self, source: TyId, target: TyId) -> Result<Castable, Mismatch> {
        if let Ok(assignable) = self.assignable(source, target) {
            return Ok(Castable::Assign(assignable));
        }
        match (self.data(source), self.data(target)) {
            (TyData::Packed(_) | TyData::Real | TyData::Shortreal, TyData::Packed(packed))
                if scalar_enum(packed) =>
            {
                return Ok(Castable::Enum);
            }
            (TyData::Class(_), TyData::Class(_)) => {
                let interface = |class| {
                    self.supertypes(class)
                        .is_some_and(|supertypes| supertypes.interface)
                };
                return if self.lineage(target).contains(&source) || interface(source) {
                    Ok(Castable::Dynamic)
                } else {
                    Err(Mismatch::ClassHandle)
                };
            }
            _ => {}
        }
        // An associative array, or a type holding one, has no indices a
        // stream could give (6.24.3).
        if self.holds_associative(target) {
            return Err(Mismatch::NotCastable);
        }
        match (self.bit_stream(source), self.bit_stream(target)) {
            (Some(Some(actual)), Some(Some(target))) if actual != target => {
                Err(Mismatch::Size { actual, target })
            }
            (Some(source_bits), Some(target_bits)) => Ok(Castable::BitStream {
                source_bits,
                target_bits,
            }),
            _ => Err(Mismatch::NotCastable),
        }
    }

    /// Whether type `id` is an associative array or holds one as an element
    /// or a member.
    fn holds_associative(&self, id: TyId) -> bool {
        match self.data(id) {
            TyData::Array {
                kind: ArrayKind::Associative { .. },
                ..
            } => true,
            TyData::Array { element, .. } => self.holds_associative(*element),
            TyData::UnpackedStruct(Decl::Aggregate { members, .. })
            | TyData::UnpackedUnion(Decl::Aggregate { members, .. }) => members
                .iter()
                .any(|(_, member)| self.holds_associative(*member)),
            _ => false,
        }
    }

    /// The size in bits of a value of bit-stream type `id` (6.24.3): `None`
    /// if `id` is not one, `Some(None)` if its size is known only at run time.
    /// A class is treated as no bit-stream type: the types of its properties
    /// are not in the table.
    pub(in crate::ast) fn bit_stream(&self, id: TyId) -> Option<Option<u128>> {
        match self.data(id) {
            TyData::Packed(packed) => Some(Some(packed.bits())),
            // A string is a dynamic array of bytes here (6.24.3).
            TyData::String => Some(None),
            TyData::UnpackedStruct(Decl::Aggregate { members, .. }) => {
                members.iter().try_fold(Some(0u128), |bits, (_, member)| {
                    let member = self.bit_stream(*member)?;
                    Some(bits.zip(member).map(|(bits, member)| bits + member))
                })
            }
            TyData::Array { kind, element } => {
                let element = self.bit_stream(*element)?;
                Some(match kind {
                    ArrayKind::Fixed(range) => element.map(|bits| bits * range.size()),
                    _ => None,
                })
            }
            _ => None,
        }
    }
}

/// Whether `packed` is an enumeration, not a packed array of one.
fn scalar_enum(packed: &Packed) -> bool {
    matches!(packed.element, PackedElement::Enum { array_dims: 0, .. })
}
