//! Enumerated types (IEEE 1800-2023 6.19) and their methods (6.19.5).

/// Complete member patterns outside the numeric domain. Keep the sorted
/// words used for file and key validation, and the name and word index
/// of each member in declaration order for coverage (6.19, 19.5.3).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ExactEnum {
    pub words: Vec<celox_design::EnumWord>,
    pub members: Vec<(String, usize)>,
}

/// One named member of an enumerated type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct EnumMember {
    pub name: String,
    pub value: i128,
    /// Unknown-bit mask (`1` = X/Z, with `value` bit `1` = X and `0` = Z),
    /// matching `IntegralLiteral` and `EnumWord`. Zero for known 2-state values.
    pub mask: u128,
}

/// The members of an enumerated type in declaration order, with the shape
/// of its base type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct EnumDomain {
    pub members: Vec<EnumMember>,
    pub width: usize,
    pub signed: bool,
    /// Whether the base type is 4-state, whose default initial value is
    /// `'x` rather than `'0` (Table 6-7).
    pub four_state: bool,
}

impl EnumDomain {
    /// Whether any member has an X or Z bit.
    pub fn has_unknown(&self) -> bool {
        self.members.iter().any(|member| member.mask != 0)
    }

    /// The values of the members, in declaration order, as their base type
    /// interprets them.
    pub fn values(&self) -> Vec<MemberValue> {
        self.members
            .iter()
            .map(|member| self.value_of(member))
            .collect()
    }

    /// The value of `member` as the base type interprets its bits (6.19):
    /// its `width` bits, sign-extended when the base type is signed and
    /// zero-extended otherwise. A member's stored `value` holds those bits
    /// in two's complement, so an unsigned 128-bit member with its top bit
    /// set is stored as a negative `i128`; this is its value. Members with
    /// X/Z bits preserve their 4-state `(bits, mask)` pattern.
    pub fn value_of(&self, member: &EnumMember) -> MemberValue {
        let width = self.width.clamp(1, 128);
        let keep = if width == 128 {
            u128::MAX
        } else {
            (1u128 << width) - 1
        };
        let bits = (member.value as u128) & keep;
        let mask = member.mask & keep;
        if mask != 0 {
            return MemberValue::Unknown {
                bits,
                mask,
                width,
                signed: self.signed,
            };
        }
        if self.signed && (bits >> (width - 1)) & 1 == 1 {
            // Sign-extend the base width's bits.
            MemberValue::Negative((bits | !keep) as i128)
        } else {
            MemberValue::NonNegative(bits)
        }
    }
}

/// The value of an enum member as its base type interprets it: negative only
/// for a signed base type, up to `2^128 - 1` for an unsigned one, or a
/// 4-state bit pattern with at least one X/Z bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum MemberValue {
    Negative(i128),
    NonNegative(u128),
    Unknown {
        bits: u128,
        mask: u128,
        width: usize,
        signed: bool,
    },
}

impl MemberValue {
    /// The value's bits in two's complement, as many as a `u128` holds.
    pub fn bits(self) -> u128 {
        match self {
            Self::Negative(value) => value as u128,
            Self::NonNegative(value) => value,
            Self::Unknown { bits, .. } => bits,
        }
    }

    /// Whether an integral type of `width` bits and signing `signed`
    /// represents this value.
    pub fn fits(self, width: usize, signed: bool) -> bool {
        match (self, signed) {
            (Self::Negative(_), false) => false,
            (Self::Negative(value), true) => width >= 128 || value >= -(1i128 << (width - 1)),
            (Self::NonNegative(value), false) => width >= 128 || value < 1u128 << width,
            (Self::NonNegative(value), true) => width > 128 || value < 1u128 << (width - 1),
            (
                Self::Unknown {
                    bits,
                    mask,
                    width: base_width,
                    signed: base_signed,
                },
                signed,
            ) => {
                let sign_val = base_signed && ((bits >> (base_width - 1)) & 1) != 0;
                let sign_mask = base_signed && ((mask >> (base_width - 1)) & 1) != 0;
                let nonzero = bits | mask;
                if !sign_val && !sign_mask {
                    let value_bits = if signed { width - 1 } else { width };
                    value_bits >= base_width || value_bits >= 128 || (nonzero >> value_bits) == 0
                } else if signed {
                    if width >= base_width {
                        true
                    } else {
                        let base_keep = if base_width == 128 {
                            u128::MAX
                        } else {
                            (1u128 << base_width) - 1
                        };
                        let upper = !((1u128 << (width - 1)) - 1) & base_keep;
                        let expected_bits = if sign_val { upper } else { 0 };
                        let expected_mask = if sign_mask { upper } else { 0 };
                        (bits & upper) == expected_bits && (mask & upper) == expected_mask
                    }
                } else {
                    // A signed 4-state member whose MSB is 1/x/z matches an
                    // unsigned source only at the exact base width (e.g.
                    // `$cast(e, 32'bx)` on `enum integer`).
                    width == base_width
                }
            }
        }
    }

    /// A literal of `width` bits and signing `signed` with this value: its
    /// two's complement or 4-state bit pattern at that width.
    pub fn literal(self, width: usize, signed: bool) -> String {
        let signing = if signed { "s" } else { "" };
        match self {
            Self::NonNegative(value) => {
                // Truncated to the width, as an assignment to it would.
                let value = if width < 128 {
                    value & ((1u128 << width) - 1)
                } else {
                    value
                };
                format!("{width}'{signing}h{value:x}")
            }
            Self::Negative(value) => {
                super::parameters::format_typed_parameter_literal(value, width, signed)
            }
            Self::Unknown {
                bits,
                mask,
                width: base_width,
                signed: base_signed,
            } => super::casts::resize_integral_literal_for_cast(
                crate::typecheck::IntegralLiteral {
                    width: base_width,
                    signed: base_signed,
                    value: num_bigint::BigUint::from(bits),
                    mask: num_bigint::BigUint::from(mask),
                },
                width,
                signed,
            ),
        }
    }
}

impl std::fmt::Display for MemberValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Negative(value) => write!(formatter, "{value}"),
            Self::NonNegative(value) => write!(formatter, "{value}"),
            Self::Unknown { width, signed, .. } => {
                write!(formatter, "{}", self.literal(width, signed))
            }
        }
    }
}
/// What a type is of an enumeration (IEEE 1800-2023 6.19), as its semantic
/// type tells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Enumeration {
    /// The type is an enumerated type or a packed array of one.
    pub(super) enumeration: bool,
    /// The type is a packed array of an enumerated type.
    pub(super) packed: bool,
    /// The members of an enumerated type that is no array, if resolved.
    pub(super) domain: Option<std::sync::Arc<EnumDomain>>,
}

impl Enumeration {
    /// The type is an enumeration whose members are not resolved to known
    /// 2-state values, or a packed array of one, whose values are not
    /// supported where numeric member domains (such as randomization and
    /// constraint solving) are needed.
    pub(super) fn unresolved(&self) -> bool {
        self.enumeration
            && self
                .domain
                .as_ref()
                .is_none_or(|domain| domain.has_unknown())
    }

    /// The enumeration of a type that has no semantic type yet but keeps
    /// the enumerated type `declaration` declares, with `packed` packed
    /// dimensions.
    pub(super) fn kept(
        declaration: &super::semantic_types::EnumDeclaration,
        packed: usize,
    ) -> Self {
        let array = packed > declaration.dims;
        Self {
            enumeration: true,
            packed: array,
            domain: declaration.domain.clone().filter(|_| !array),
        }
    }

    /// The enumeration of a type, or of the elements of a fixed-size
    /// unpacked array of it, whose semantic type in `table` is `id`: none
    /// for a type with none.
    pub(super) fn of(
        id: Option<super::semantic_types::TyId>,
        table: &super::semantic_types::TyTable,
    ) -> Self {
        let Some(id) = id.map(|id| table.fixed_element(id)) else {
            return Self::default();
        };
        match table.enumeration(id) {
            Some(array) => Self {
                enumeration: true,
                packed: array,
                domain: table.enum_domain(id).filter(|_| !array).cloned(),
            },
            None => Self::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain(width: usize, signed: bool, values: &[i128]) -> EnumDomain {
        EnumDomain {
            members: values
                .iter()
                .enumerate()
                .map(|(index, &value)| EnumMember {
                    name: format!("M{index}"),
                    value,
                    mask: 0,
                })
                .collect(),
            width,
            signed,
            four_state: true,
        }
    }

    #[test]
    fn members_have_the_value_their_base_type_gives_their_bits() {
        // 6.19: an unsigned 128-bit member with its top bit set, stored as a
        // negative i128, is a large nonnegative value; a signed one is
        // negative; a narrower signed base sign-extends from its width.
        let top = i128::MIN;
        let unsigned = domain(128, false, &[0, top]);
        assert_eq!(
            unsigned.value_of(&unsigned.members[1]),
            MemberValue::NonNegative(1u128 << 127)
        );
        let signed = domain(128, true, &[top]);
        assert_eq!(
            signed.value_of(&signed.members[0]),
            MemberValue::Negative(top)
        );
        let narrow = domain(4, true, &[0b1110]);
        assert_eq!(
            narrow.value_of(&narrow.members[0]),
            MemberValue::Negative(-2)
        );
        let narrow = domain(4, false, &[-2]);
        assert_eq!(
            narrow.value_of(&narrow.members[0]),
            MemberValue::NonNegative(0b1110)
        );
    }

    #[test]
    fn member_values_fit_and_format_by_the_comparing_type() {
        let high = MemberValue::NonNegative(1u128 << 127);
        assert!(high.fits(128, false));
        assert!(!high.fits(128, true));
        assert!(high.fits(129, true));
        assert!(!high.fits(127, false));
        let minus = MemberValue::Negative(-2);
        assert!(!minus.fits(64, false));
        assert!(minus.fits(2, true));
        assert!(!minus.fits(1, true));
        assert_eq!(
            high.literal(128, false),
            "128'h80000000000000000000000000000000"
        );
        assert_eq!(MemberValue::NonNegative(0x1ff).literal(8, false), "8'hff");
        assert_eq!(minus.literal(8, true), "8'sd254");
        assert_eq!(high.to_string(), "170141183460469231731687303715884105728");
        assert_eq!(minus.bits(), u128::MAX - 1);
    }

    #[test]
    fn four_state_unknown_members_preserve_masks_and_extension() {
        let domain = EnumDomain {
            members: vec![
                EnumMember {
                    name: "A".into(),
                    value: 0,
                    mask: 0,
                },
                EnumMember {
                    name: "B".into(),
                    value: 0b11,
                    mask: 0b01,
                },
                EnumMember {
                    name: "C".into(),
                    value: 0b00,
                    mask: 0b11,
                },
            ],
            width: 2,
            signed: false,
            four_state: true,
        };
        assert!(domain.has_unknown());
        let b = domain.value_of(&domain.members[1]);
        let c = domain.value_of(&domain.members[2]);
        assert!(b.fits(2, false));
        assert!(b.fits(4, false));
        assert!(b.fits(3, true));
        assert!(!b.fits(2, true));
        assert_eq!(b.literal(2, false), "2'b1x");
        assert_eq!(b.literal(4, false), "4'b001x");
        assert_eq!(b.literal(3, true), "3'sb01x");
        assert_eq!(c.literal(2, false), "2'bzz");
        assert_eq!(c.literal(4, false), "4'b00zz");
        assert_eq!(b.to_string(), "2'b1x");
        assert_eq!(c.to_string(), "2'bzz");
    }
}
