//! Numeric assignment in an unpacked concatenation with at least one
//! wide operand (IEEE 1800-2023 10.10). Storage is either one machine
//! word per plane or a record holding the declared width of each plane.

use super::{Element, Layout, REAL_ELEMENTS};
use crate::{Handle, Heap};
use celox_design::{FloatPrecision, FloatUnaryOp, eval_wide_float_unary};
use num_bigint::BigUint;

pub(super) struct Numeric {
    width: usize,
    bits: BigUint,
    logic: bool,
    real: bool,
    record_size: usize,
}

impl Numeric {
    pub(super) fn new(layout: Layout, field: u64) -> Self {
        let (width, logic) = if field == 0 {
            (layout.width() as usize, !layout.two_state())
        } else {
            (field as u32 as usize, field >> 32 & 1 != 0)
        };
        Self {
            width,
            bits: (BigUint::from(1u8) << width) - 1u8,
            logic,
            real: layout.0 & REAL_ELEMENTS != 0,
            record_size: width.div_ceil(8) << usize::from(field >> 32 != 0),
        }
    }

    fn precision(&self) -> FloatPrecision {
        if self.width == 32 {
            FloatPrecision::F32
        } else {
            FloatPrecision::F64
        }
    }

    fn read(&self, heap: &Heap, element: Element) -> (BigUint, BigUint) {
        if self.width <= 64 {
            return (
                BigUint::from(element.value) & &self.bits,
                BigUint::from(element.mask) & &self.bits,
            );
        }
        let bytes = self.width.div_ceil(8);
        let data = heap.object_bytes(element.value as Handle);
        let plane = |offset| {
            let raw = data
                .map(|d| BigUint::from_bytes_le(&d[offset..offset + bytes]) & &self.bits)
                .unwrap_or_default();
            // Missing records are all-zero storage: X for logic, zero for bit.
            if self.logic { raw ^ &self.bits } else { raw }
        };
        (
            plane(0),
            if self.logic {
                plane(bytes)
            } else {
                BigUint::ZERO
            },
        )
    }

    fn write(&self, heap: &mut Heap, value: BigUint, mask: BigUint) -> Element {
        if self.width <= 64 {
            let word = |p: BigUint| p.iter_u64_digits().next().unwrap_or_default();
            return Element {
                value: word(value),
                mask: word(mask),
            };
        }
        let bytes = self.width.div_ceil(8);
        let handle = heap.new_object(crate::RECORD_CLASS, self.record_size);
        if let Some(data) = heap.object_bytes_mut(handle) {
            let mut store = |offset, plane: BigUint| {
                let raw = if self.logic {
                    plane ^ &self.bits
                } else {
                    plane
                }
                .to_bytes_le();
                data[offset..offset + raw.len()].copy_from_slice(&raw);
            };
            store(0, value);
            if self.logic {
                store(bytes, mask);
            }
        }
        Element {
            value: heap.finish_record(handle).into(),
            mask: 0,
        }
    }

    pub(super) fn assign(
        &self,
        heap: &mut Heap,
        element: Element,
        signed: bool,
        target: &Self,
    ) -> Element {
        let (value, mask) = self.read(heap, element);
        if self.real || target.real {
            let (op, precision) = if self.real {
                (
                    FloatUnaryOp::ToUnsigned {
                        width: target.width,
                        round: true,
                    },
                    self.precision(),
                )
            } else {
                let width = self.width;
                let op = if signed {
                    FloatUnaryOp::FromSigned { width }
                } else {
                    FloatUnaryOp::FromUnsigned { width }
                };
                (op, target.precision())
            };
            let known = &value ^ (&value & mask);
            let bits = eval_wide_float_unary(op, precision, known);
            return target.write(heap, bits, BigUint::ZERO);
        }
        // Replicate the sign bit on both planes before replacing X/Z in
        // a two-state destination. In particular, preserve a leading Z.
        let resize = |plane: BigUint| {
            if signed && target.width > self.width && plane.bit(self.width as u64 - 1) {
                plane | (&target.bits ^ &self.bits)
            } else {
                plane & &target.bits
            }
        };
        let value = resize(value);
        let mask = resize(mask);
        if target.logic {
            target.write(heap, value, mask)
        } else {
            target.write(heap, &value ^ (&value & mask), BigUint::ZERO)
        }
    }
}
