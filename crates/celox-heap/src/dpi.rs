//! The call area of DPI-C imports: the C values an imported function takes
//! or gives back through a pointer (IEEE 1800-2023 35.5.6, H.7).
//!
//! A call first sizes the area, stores the words its input and inout
//! arguments point at, copies its string arguments into C strings, and
//! then takes the address of the words. The pointers stay valid until the
//! next call sizes the area again, which is as long as the C function may
//! use them (H.10.1.2).

use super::*;
use crate::containers::Element;
use std::ffi::{CStr, CString, c_char};

mod sequences;

/// The scalar, packed or record element at the innermost dimension.
#[derive(Clone, Copy)]
struct SequenceElement {
    format: u64,
    width: usize,
    stride: usize,
    fields: usize,
}

/// The storage one DPI-C call passes pointers into.
#[derive(Clone, Debug, Default)]
pub(crate) struct CallArea {
    /// Words pointed at by the output, inout and packed array arguments.
    words: Vec<u64>,
    /// The NUL-terminated copies of the string arguments.
    strings: Vec<CString>,
}

impl Heap {
    /// A wide packed element is an immutable one-field record. Its SV
    /// planes are contiguous and complemented in four-state simulation.
    /// The C representation interleaves the planes every 32 bits.
    fn dpi_wide_element(
        &mut self,
        store: bool,
        offset: u64,
        width: usize,
        format: u64,
        handle: Handle,
    ) -> Handle {
        let record_logic = format & (1 << 35) != 0;
        let bytes = width.div_ceil(8);
        let record = if store {
            handle
        } else {
            self.new_object(RECORD_CLASS, bytes << usize::from(record_logic))
        };
        self.dpi_record_field(
            store,
            offset,
            (format & !0xffff_ffff) | width as u64,
            record,
            0,
            None,
        );
        if store {
            record
        } else {
            self.finish_record(record)
        }
    }

    // SV stores record fields in separate value and mask planes. For
    // logic vectors the C representation interleaves 32-bit words.
    fn dpi_record_field(
        &mut self,
        store: bool,
        offset: u64,
        format: u64,
        record: Handle,
        start: usize,
        slice: Option<u64>,
    ) {
        let width = format as u32 as usize;
        let bytes = width.div_ceil(8);
        let vector = format & (1 << 32) != 0;
        let logic = format & (1 << 33) != 0;
        let complemented = format & (1 << 35) != 0 && format & (1 << 36) != 0;
        if format & (1 << 34) != 0 {
            // Handles are byte-aligned. For an array member the descriptor
            // supplies a bit offset within the field for each handle.
            let start = start + slice.map_or(0, |slice| slice as u32 as usize / 8);
            if store {
                let value = if record == 0 {
                    0
                } else {
                    self.load(record, start, bytes)
                };
                let ptr = self.dpi_call(ops::DPI_C_STRING, 0, value, 0);
                self.dpi_call(ops::DPI_STORE, 8, offset, ptr);
            } else {
                let ptr = self.dpi_call(ops::DPI_LOAD, 8, offset, 0);
                let value = self.dpi_call(ops::DPI_FROM_C_STRING, 0, ptr, 0);
                self.declare_handle(record, start as u32, HandleKind::String);
                self.store(record, start, bytes, value);
            }
            return;
        }
        // Adjacent array elements may share a byte. Their masks occupy
        // the same bit positions in a second plane for the whole array.
        let (start, shift, plane_bytes) = if let Some(slice) = slice {
            let bit = slice as u32 as usize;
            (start + bit / 8, bit % 8, (slice >> 32) as usize)
        } else {
            (start, 0, bytes)
        };
        for i in 0..bytes {
            let index = if logic && vector {
                8 * (i / 4) + i % 4
            } else {
                i
            };
            let at = offset + index as u64;
            let bits = 0xffu64 >> (8 - (width - 8 * i).min(8));
            let span = if bits << shift > 0xff { 2 } else { 1 };
            let (value, mask) = if store {
                let mut byte = |j| {
                    if record == 0 {
                        0
                    } else {
                        self.load(record, start + j, span) >> shift
                    }
                };
                if complemented {
                    (!byte(i), !byte(i + plane_bytes))
                } else {
                    (byte(i), 0)
                }
            } else {
                let value = self.dpi_call(ops::DPI_LOAD, 1, at, 0);
                let mask = if logic && !vector {
                    value >> 1
                } else if logic {
                    self.dpi_call(ops::DPI_LOAD, 1, at + 4, 0)
                } else {
                    0
                };
                (value, mask)
            };
            if store {
                let value = if logic { value } else { value & !mask };
                let scalar_mask = if logic && !vector { (mask & 1) << 1 } else { 0 };
                self.dpi_call(ops::DPI_STORE, 1, at, (value & bits) | scalar_mask);
                if logic && vector {
                    self.dpi_call(ops::DPI_STORE, 1, at + 4, mask & bits);
                }
            } else {
                let mut put = |j: usize, value: u64| {
                    let at = start + j;
                    let keep = if slice.is_some() && bits << shift != 0xff {
                        self.load(record, at, span) & !(bits << shift)
                    } else {
                        0
                    };
                    self.store(record, at, span, keep | ((value & bits) << shift));
                };
                if complemented {
                    put(i, !value);
                    put(i + plane_bytes, !mask);
                } else {
                    put(i, value & !mask);
                }
            }
        }
    }

    fn dpi_struct_element(
        &mut self,
        store: bool,
        slot: usize,
        offset: u64,
        element: Element,
    ) -> Element {
        let size = self.dpi.words[slot + 2] as usize;
        let count = self.dpi.words[slot + 3] as usize;
        let record = if size != 0 && !store {
            self.new_object(RECORD_CLASS, size)
        } else {
            element.value as Handle
        };
        let mut result = Element { value: 0, mask: 0 };
        let mut index = slot + 4;
        for _ in 0..count {
            let start = self.dpi.words[index] as usize;
            let at = offset + self.dpi.words[index + 1];
            let format = self.dpi.words[index + 2];
            index += 3;
            if size != 0 {
                let slice = (format & ops::DPI_FIELD_SLICE != 0).then(|| {
                    let slice = self.dpi.words[index];
                    index += 1;
                    slice
                });
                self.dpi_record_field(store, at, format, record, start, slice);
            } else {
                let width = format as u32 as usize;
                let bits = u64::MAX >> (64 - width);
                let field = Element {
                    value: (element.value >> start) & bits,
                    mask: (element.mask >> start) & bits,
                };
                let field = self.dpi_small(store, at, format, width, field);
                result.value |= field.value << start;
                result.mask |= field.mask << start;
            }
        }
        if size != 0 && !store {
            result.value = self.finish_record(record).into();
        }
        result
    }

    fn dpi_small(
        &mut self,
        store: bool,
        offset: u64,
        format: u64,
        width: usize,
        element: Element,
    ) -> Element {
        let vector = format & (1 << 32) != 0;
        let logic = format & (1 << 33) != 0;
        let string = format & (1 << 34) != 0;
        let stride = if string {
            8
        } else if vector {
            width.div_ceil(32) * if logic { 8 } else { 4 }
        } else {
            width.div_ceil(8)
        };
        if store {
            let value = if string {
                self.dpi_call(ops::DPI_C_STRING, 0, element.value, 0)
            } else if logic && vector {
                if stride == 16 {
                    self.dpi_call(
                        ops::DPI_STORE,
                        8,
                        offset + 8,
                        (element.value >> 32) | (element.mask & 0xffff_ffff_0000_0000),
                    );
                }
                (element.value & 0xffff_ffff) | (element.mask << 32)
            } else if logic {
                element.value | (element.mask << 1)
            } else {
                element.value & !element.mask
            };
            self.dpi_call(ops::DPI_STORE, stride.min(8) as u64, offset, value);
            element
        } else {
            let word = self.dpi_call(ops::DPI_LOAD, stride.min(8) as u64, offset, 0);
            let (value, mask) = if string {
                (self.dpi_call(ops::DPI_FROM_C_STRING, 0, word, 0), 0)
            } else if logic && vector {
                let high = if stride == 16 {
                    self.dpi_call(ops::DPI_LOAD, 8, offset + 8, 0)
                } else {
                    0
                };
                (
                    (word & 0xffff_ffff) | (high << 32),
                    (word >> 32) | (high & 0xffff_ffff_0000_0000),
                )
            } else if logic {
                (word & 1, word >> 1)
            } else {
                (word, 0)
            };
            let bits = u64::MAX >> (64 - width);
            Element {
                value: value & bits,
                mask: mask & bits,
            }
        }
    }

    fn dpi_sequence_element(
        &mut self,
        store: bool,
        offset: u64,
        ty: SequenceElement,
        mut element: Element,
        two_state: bool,
    ) -> Element {
        if ty.format & ops::DPI_STRUCT != 0 {
            element = self.dpi_struct_element(store, ty.fields, offset, element);
        } else if ty.width > 64 {
            element.value = self
                .dpi_wide_element(store, offset, ty.width, ty.format, element.value as Handle)
                .into();
        } else {
            element = self.dpi_small(store, offset, ty.format, ty.width, element);
        }
        if !store && two_state {
            element.value &= !element.mask;
            element.mask = 0;
        }
        element
    }

    /// Convert an SV sequence to or from a C array in the same call area
    /// as fixed-size arguments. Pointers are formed only after the final
    /// append, so vector growth here cannot invalidate earlier arguments.
    fn dpi_sequence(&mut self, op: u64, format: u64, slot: usize, handle: Handle) -> u64 {
        use crate::containers::Contents;
        let fields = if format & ops::DPI_SHAPED != 0 {
            slot + 1 + 2 * self.dpi.words[slot + 1] as usize
        } else {
            slot
        };
        let vector = format & (1 << 32) != 0;
        let logic = format & (1 << 33) != 0;
        let string = format & (1 << 34) != 0;
        let width = match format as u32 {
            0 => self
                .container(handle)
                .map_or(1, |c| c.layout().width() as usize),
            n => n as usize,
        };
        let structure = format & ops::DPI_STRUCT != 0;
        let stride = if structure {
            self.dpi.words[fields + 1] as usize
        } else if string {
            8
        } else if vector {
            width.div_ceil(32) * if logic { 8 } else { 4 }
        } else {
            width.div_ceil(8)
        };
        let store = op == ops::DPI_SEQUENCE;
        let ty = SequenceElement {
            format,
            width,
            stride,
            fields,
        };
        if fields != slot {
            return self.dpi_shaped(store, slot, handle, ty);
        }
        let mut array = self.container(handle).map(|c| c.into_owned());
        let layout = array.as_ref().map(|c| c.layout());
        let values = array.as_mut().and_then(|c| match &mut c.contents {
            Contents::Sequence(values) => Some(values),
            _ => None,
        });
        let len = values.as_ref().map_or(0, |v| v.len());
        let base = if store {
            let base = self.dpi.words.len();
            self.dpi.words[slot] = (base * 8) as u64;
            self.dpi.words.extend([
                1,
                if len == 0 { 0 } else { stride as u64 },
                width as u64 - 1,
                0,
                ops::DPI_DYNAMIC_LEFT,
                (len as u64).wrapping_sub(1),
            ]);
            self.dpi
                .words
                .resize(base + 6 + (len * stride).div_ceil(8), 0);
            base * 8
        } else {
            self.dpi.words[slot] as usize
        };
        let (Some(values), Some(layout)) = (values, layout) else {
            return handle.into();
        };
        for (index, element) in values.iter_mut().enumerate() {
            let offset = (base + 48 + index * stride) as u64;
            *element = self.dpi_sequence_element(store, offset, ty, *element, layout.two_state());
        }
        if store {
            0
        } else {
            self.publish_container(array.unwrap(), true).into()
        }
    }

    /// Perform DPI-C call area operation `op`, see [`ops::DPI_AREA`].
    pub(crate) fn dpi_call(&mut self, op: u64, bytes: u64, a: u64, b: u64) -> u64 {
        match op {
            ops::DPI_AREA => {
                self.dpi.strings.clear();
                self.dpi.words.clear();
                self.dpi.words.resize(a as usize, 0);
                0
            }
            ops::DPI_SEQUENCE | ops::DPI_COPY_BACK => {
                self.dpi_sequence(op, bytes, a as usize, b as Handle)
            }
            ops::DPI_POINTER => self.dpi.words.as_mut_ptr() as u64,
            ops::DPI_STORE | ops::DPI_LOAD if bytes != 0 => {
                // C arrays have no padding between elements. A group of
                // eight bytes can straddle two words (e.g. bit [95:0]).
                let mut value = b.to_le_bytes();
                for (i, byte) in value.iter_mut().take(bytes as usize).enumerate() {
                    let Some(offset) = (a as usize).checked_add(i) else {
                        return 0;
                    };
                    let Some(word) = self.dpi.words.get_mut(offset / 8) else {
                        return 0;
                    };
                    let shift = offset % 8 * 8;
                    if op == ops::DPI_STORE {
                        *word = (*word & !(0xffu64 << shift)) | (u64::from(*byte) << shift);
                    } else {
                        *byte = (*word >> shift) as u8;
                    }
                }
                if op == ops::DPI_LOAD {
                    u64::from_le_bytes(value)
                } else {
                    0
                }
            }
            ops::DPI_STORE => {
                if let Some(word) = self.dpi.words.get_mut(a as usize) {
                    *word = b;
                }
                0
            }
            ops::DPI_LOAD => self.dpi.words.get(a as usize).copied().unwrap_or(0),
            ops::DPI_C_STRING => {
                // Strings hold no NUL bytes.
                let string = CString::new(self.string(a as Handle)).unwrap_or_default();
                // The characters are on the C heap and do not move with the
                // vector that owns them.
                let pointer = string.as_ptr() as u64;
                self.dpi.strings.push(string);
                pointer
            }
            ops::DPI_FROM_C_STRING => {
                let pointer = a as *const c_char;
                if pointer.is_null() {
                    return EMPTY_STRING.into();
                }
                // SAFETY: the operand is the `const char *` a DPI-C function
                // gave as a `string` result or output. Whoever linked the
                // function vouched for its prototype, by which it is a
                // NUL-terminated string that is valid until the function is
                // called again (IEEE 1800-2023 35.5.6, H.10.1.2).
                let bytes = unsafe { CStr::from_ptr(pointer) }.to_bytes().to_vec();
                self.intern(&bytes).into()
            }
            _ => unreachable!("not a DPI-C call area operation: {op}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_element_crosses_bytes_and_c_words_without_changing_its_neighbors() {
        let mut heap = Heap::new();
        heap.call(ops::DPI_AREA, 2, 0, 0);
        // Three 37-bit logic elements use 14 bytes per plane. The
        // middle element starts five bits into byte four of each.
        let record = heap.new_object(RECORD_CLASS, 28);
        let format = ops::dpi_element(37, true, true, false, true, true) | ops::DPI_FIELD_SLICE;
        let slice = Some((14 << 32) | 37);
        for start in [4, 18] {
            heap.store(record, start, 6, 0xabcd_abcd_abcd);
        }
        heap.dpi_call(ops::DPI_STORE, 8, 0, 0x1122_3344_5566_7788);
        heap.dpi_call(ops::DPI_STORE, 8, 8, 0x0000_0012_0000_001a);
        heap.dpi_record_field(false, 0, format, record, 0, slice);
        let bits = ((1u64 << 37) - 1) << 5;
        for (start, value) in [(4, 0x1a_5566_7788u64), (18, 0x12_1122_3344)] {
            let raw = heap.load(record, start, 6);
            assert_eq!(raw & !bits, 0xabcd_abcd_abcd & !bits);
            assert_eq!((!raw & bits) >> 5, value);
        }
        heap.call(ops::DPI_AREA, 2, 0, 0);
        heap.dpi_record_field(true, 0, format, record, 0, slice);
        assert_eq!(
            heap.dpi.words,
            [0x1122_3344_5566_7788, 0x0000_0012_0000_001a]
        );
    }

    #[test]
    fn strings_in_a_fixed_record_field_have_distinct_traced_handles() {
        let mut heap = Heap::new();
        heap.call(ops::DPI_AREA, 2, 0, 0);
        let record = heap.new_object(RECORD_CLASS, 16);
        let format = ops::dpi_element(32, false, false, true, false, false) | ops::DPI_FIELD_SLICE;
        for (slot, text) in [c"left", c"right"].into_iter().enumerate() {
            let offset = 8 * slot as u64;
            let slice = Some((8 << 32) | (32 * slot as u64));
            heap.dpi_call(ops::DPI_STORE, 8, offset, text.as_ptr() as u64);
            heap.dpi_record_field(false, offset, format, record, 8, slice);
        }
        let record = heap.finish_record(record);
        let left = heap.load(record, 8, 4) as Handle;
        let right = heap.load(record, 12, 4) as Handle;
        heap.collect([Root::object(record)]);
        assert_eq!(heap.string(left), b"left");
        assert_eq!(heap.string(right), b"right");
        heap.collect([]);
        assert!(!heap.contains(left));
        assert!(!heap.contains(right));
    }

    #[test]
    fn copied_string_fields_survive_collection_with_their_record() {
        let mut heap = Heap::new();
        heap.call(ops::DPI_AREA, 1, 0, 0);
        heap.dpi_call(ops::DPI_STORE, 8, 0, c"returned".as_ptr() as u64);
        let record = heap.new_object(RECORD_CLASS, 8);
        heap.dpi_record_field(false, 0, 32 | (1 << 34), record, 4, None);
        let record = heap.finish_record(record);
        let string = heap.load(record, 4, 4) as Handle;
        heap.collect([Root::object(record)]);
        assert_eq!(heap.string(string), b"returned");
        heap.collect([]);
        assert!(!heap.contains(string));
    }

    #[test]
    fn the_call_area_holds_words_and_c_strings() {
        let mut heap = Heap::new();
        heap.call(ops::DPI_AREA, 2, 0, 0);
        heap.call(ops::DPI_STORE, 1, 0x1122_3344_5566_7788, 0);
        // A word outside the area is not stored.
        heap.call(ops::DPI_STORE, 2, 7, 0);
        let base = heap.call(ops::DPI_POINTER, 0, 0, 0) as *const u64;
        // SAFETY: the area holds two words until it is sized again.
        assert_eq!(unsafe { base.add(1).read() }, 0x1122_3344_5566_7788);
        assert_eq!(heap.call(ops::DPI_LOAD, 0, 0, 0), 0);
        assert_eq!(heap.call(ops::DPI_LOAD, 1, 0, 0), 0x1122_3344_5566_7788);
        assert_eq!(heap.call(ops::DPI_LOAD, 2, 0, 0), 0);

        let hello = heap.intern(b"hello");
        let first = heap.call(ops::DPI_C_STRING, hello.into(), 0, 0);
        let empty = heap.call(ops::DPI_C_STRING, EMPTY_STRING.into(), 0, 0);
        // Both copies stay valid together.
        assert_eq!(
            heap.call(ops::DPI_FROM_C_STRING, first, 0, 0),
            u64::from(hello)
        );
        assert_eq!(
            heap.call(ops::DPI_FROM_C_STRING, empty, 0, 0),
            u64::from(EMPTY_STRING)
        );
        assert_eq!(
            heap.call(ops::DPI_FROM_C_STRING, 0, 0, 0),
            u64::from(EMPTY_STRING)
        );
        // Sizing the area again clears it.
        heap.call(ops::DPI_AREA, 2, 0, 0);
        assert_eq!(heap.call(ops::DPI_LOAD, 1, 0, 0), 0);
    }
}
