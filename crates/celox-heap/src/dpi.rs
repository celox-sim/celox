//! The call area of DPI-C imports: the C values an imported function takes
//! or gives back through a pointer (IEEE 1800-2023 35.5.6, H.7).
//!
//! A call first sizes the area, stores the words its input and inout
//! arguments point at, copies its string arguments into C strings, and
//! then takes the address of the words. The pointers stay valid until the
//! next call sizes the area again, which is as long as the C function may
//! use them (H.10.1.2).

use super::*;
use std::ffi::{CStr, CString, c_char};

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
        let logic = format & (1 << 33) != 0;
        let record_logic = format & (1 << 35) != 0;
        let complemented = record_logic && format & (1 << 36) != 0;
        let bytes = width.div_ceil(8);
        let record = if store {
            handle
        } else {
            self.new_object(RECORD_CLASS, bytes << usize::from(record_logic))
        };
        for i in 0..bytes {
            let index = if logic { 8 * (i / 4) + i % 4 } else { i };
            let at = offset + index as u64;
            let bits = 0xffu64 >> (8 - (width - 8 * i).min(8));
            let (value, mask) = if store {
                let byte = |j| {
                    self.object_bytes(record)
                        .and_then(|raw| raw.get(j))
                        .copied()
                        .unwrap_or(0) as u64
                };
                if complemented {
                    (!byte(i), !byte(i + bytes))
                } else {
                    (byte(i), 0)
                }
            } else {
                let value = self.dpi_call(ops::DPI_LOAD, 1, at, 0);
                let mask = if logic {
                    self.dpi_call(ops::DPI_LOAD, 1, at + 4, 0)
                } else {
                    0
                };
                (value, mask)
            };
            if store {
                let value = if logic { value } else { value & !mask };
                self.dpi_call(ops::DPI_STORE, 1, at, value & bits);
                if logic {
                    self.dpi_call(ops::DPI_STORE, 1, at + 4, mask & bits);
                }
            } else if complemented {
                self.store(record, i, 1, !value & bits);
                self.store(record, i + bytes, 1, !mask & bits);
            } else {
                self.store(record, i, 1, value & !mask & bits);
            }
        }
        if store {
            record
        } else {
            self.finish_record(record)
        }
    }

    /// Convert an SV sequence to or from a C array in the same call area
    /// as fixed-size arguments. Pointers are formed only after the final
    /// append, so vector growth here cannot invalidate earlier arguments.
    fn dpi_sequence(&mut self, op: u64, format: u64, slot: usize, handle: Handle) -> u64 {
        use crate::containers::{Contents, Element};
        let mut array = self.container(handle).map(|c| c.into_owned());
        let layout = array.as_ref().map(|c| c.layout());
        let values = array.as_mut().and_then(|c| match &mut c.contents {
            Contents::Sequence(values) => Some(values),
            _ => None,
        });
        let len = values.as_ref().map_or(0, |v| v.len());
        let vector = format & (1 << 32) != 0;
        let logic = format & (1 << 33) != 0;
        let string = format & (1 << 34) != 0;
        let width = match format as u32 {
            0 => layout.map_or(1, |l| l.width() as usize),
            n => n as usize,
        };
        let stride = if string {
            8
        } else if vector {
            width.div_ceil(32) * if logic { 8 } else { 4 }
        } else {
            width.div_ceil(8)
        };
        let store = op == ops::DPI_SEQUENCE;
        let base = if store {
            let base = self.dpi.words.len();
            self.dpi.words[slot] = (base * 8) as u64;
            self.dpi.words.extend([
                1,
                if len == 0 { 0 } else { stride as u64 },
                width as u64 - 1,
                0,
                0,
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
            if width > 64 {
                element.value = self
                    .dpi_wide_element(store, offset, width, format, element.value as Handle)
                    .into();
                continue;
            }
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
                let bits = u64::MAX >> (64 - layout.width());
                *element = if layout.two_state() {
                    Element {
                        value: value & !mask & bits,
                        mask: 0,
                    }
                } else {
                    Element {
                        value: value & bits,
                        mask: mask & bits,
                    }
                };
            }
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
