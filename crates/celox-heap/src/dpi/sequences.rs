//! Open array arguments whose rows live in separate SV containers.
use super::*;
use crate::containers::Contents;

/// A sequence in the tree, in C (ascending index) order. A non-leaf
/// points at a run of child rows. A leaf points at a run of C elements.
#[derive(Clone, Copy, Default)]
struct Row {
    handle: Handle,
    first: usize,
    len: usize,
    descending: bool,
    leaf: bool,
}

/// The same element limit as a dynamic allocation in the heap. Repeated
/// child handles may expand to many more elements in the call area.
const LIMIT: usize = 1 << 24;

// Non-rectangular arrays have a table of individual row extents between
// the ordinary bounds and the data (see celox_dpi_array.h).
const RAGGED: u64 = 1 << 63;

impl Heap {
    fn dpi_rows(
        &self,
        handle: Handle,
        bounds: &mut [[u64; 2]],
    ) -> Result<(Vec<Row>, usize, bool), Fault> {
        let mut rows = vec![Row {
            handle,
            ..Row::default()
        }];
        let mut elements = 0usize;
        let mut start = 0;
        let mut ragged = false;
        let rank = bounds.len();
        for (depth, bound) in bounds.iter_mut().enumerate() {
            let [left, right] = *bound;
            let leaf = depth + 1 == rank;
            let mut size = None;
            let mut uniform = true;
            let descending = left != ops::DPI_DYNAMIC_LEFT && left as i32 > right as i32;
            let end = rows.len();
            for index in start..end {
                let handle = rows[index].handle;
                let len = self.sequence_len(handle);
                if left == ops::DPI_DYNAMIC_LEFT {
                    uniform &= *size.get_or_insert(len) == len;
                } else if len != (left as i32).abs_diff(right as i32) as usize + 1 {
                    return Err(Fault::ArraySize);
                }
                let first = if leaf { elements } else { rows.len() };
                if first + len > LIMIT {
                    return Err(Fault::ContainerAllocationLimit);
                }
                rows[index] = Row {
                    handle,
                    first,
                    len,
                    descending,
                    leaf,
                };
                if leaf {
                    elements += len;
                } else if let Some(container) = self.container(handle)
                    && let Contents::Sequence(values) = &container.contents
                {
                    rows.extend(values.iter().map(|value| Row {
                        handle: value.value as Handle,
                        ..Row::default()
                    }));
                    if descending {
                        rows[first..].reverse();
                    }
                }
            }
            if left == ops::DPI_DYNAMIC_LEFT {
                // A variable inner dimension has no single queryable
                // size (20.7). Individual accesses use the row lengths.
                let len = if uniform { size.unwrap_or(0) } else { 0 };
                bound[1] = (len as u64).wrapping_sub(1);
                ragged |= !uniform;
            }
            start = end;
        }
        Ok((rows, elements, ragged))
    }

    pub(super) fn dpi_shaped(
        &mut self,
        store: bool,
        slot: usize,
        handle: Handle,
        ty: SequenceElement,
    ) -> u64 {
        let mut bounds = self.dpi.words[slot + 2..=ty.fields]
            .as_chunks::<2>()
            .0
            .to_vec();
        let shape = self
            .dpi_rows(handle, &mut bounds)
            .and_then(|(rows, elements, ragged)| {
                let bytes = elements
                    .checked_mul(ty.stride)
                    .filter(|&n| n <= i32::MAX as usize)
                    .ok_or(Fault::ContainerAllocationLimit)?;
                Ok((rows, bytes, ragged))
            });
        let (mut rows, bytes, ragged) = match shape {
            Ok(shape) => shape,
            Err(fault) => {
                self.record_fault(fault);
                return if store { 1 } else { handle.into() };
            }
        };
        let extra = if ragged { 2 + 2 * rows.len() } else { 0 };
        let sized = ty.format & ops::DPI_SIZED != 0;
        let data = if store {
            self.dpi.words[slot] = (self.dpi.words.len() * 8) as u64;
            if !sized {
                let stride = if bytes == 0 { 0 } else { ty.stride as u64 };
                self.dpi.words.extend([
                    bounds.len() as u64,
                    if ragged { stride | RAGGED } else { stride },
                    ty.width as u64 - 1,
                    0,
                ]);
                self.dpi.words.extend(bounds.into_iter().flatten());
                if ragged {
                    self.dpi.words.extend([rows.len() as u64, bytes as u64]);
                    self.dpi.words.extend(
                        rows.iter()
                            .flat_map(|row| [row.first as u64, row.len as u64]),
                    );
                }
            }
            let start = self.dpi.words.len();
            self.dpi.words.resize(start + bytes.div_ceil(8), 0);
            if ty.format & ops::DPI_OUTPUT != 0 {
                return 0;
            }
            start * 8
        } else if sized {
            self.dpi.words[slot] as usize
        } else {
            self.dpi.words[slot] as usize + (4 + 2 * bounds.len() + extra) * 8
        };
        // Children are published before their parent on copy-back. No
        // mutation of the caller's original handles is observable.
        for i in (0..rows.len()).rev() {
            let row = rows[i];
            if store && !row.leaf {
                continue;
            }
            let Some(mut container) = self.container(row.handle).map(|c| c.into_owned()) else {
                continue;
            };
            let two_state = container.layout().two_state();
            let Contents::Sequence(values) = &mut container.contents else {
                continue;
            };
            let len = values.len();
            for (index, element) in values.iter_mut().enumerate() {
                let at = row.first
                    + if row.descending {
                        len - 1 - index
                    } else {
                        index
                    };
                if row.leaf {
                    let offset = (data + at * ty.stride) as u64;
                    *element = self.dpi_sequence_element(store, offset, ty, *element, two_state);
                } else {
                    element.value = rows[at].handle.into();
                }
            }
            if !store {
                rows[i].handle = self.publish_container(container, true);
            }
        }
        if store {
            0
        } else {
            rows.first().map_or(handle, |row| row.handle).into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::containers::parameter;

    #[test]
    fn output_keeps_declared_indices_without_copying_in_the_old_values() {
        let mut heap = Heap::new();
        let bytes = parameter(8, true, 0, 0, 0, false, false, false);
        let array = heap.random_sequence(0, bytes, vec![11, 22, 33]);
        let format = ops::DPI_SHAPED
            | ops::DPI_OUTPUT
            | ops::dpi_element(8, false, false, false, false, false);
        heap.dpi.words = vec![0, 1, 5, 3];
        assert_eq!(heap.dpi_sequence(ops::DPI_SEQUENCE, format, 0, array), 0);
        let start = heap.dpi.words[0];
        assert_eq!(&heap.dpi.words[8..10], &[5, 3]);
        let data = start + 6 * 8;
        assert_eq!(heap.dpi_call(ops::DPI_LOAD, 4, data, 0), 0);
        heap.dpi_call(ops::DPI_STORE, 1, data, 42);
        let result = heap.dpi_sequence(ops::DPI_COPY_BACK, format, 0, array) as Handle;
        assert_eq!(heap.sequence_bytes(result), [0, 0, 42]);
        assert_eq!(heap.sequence_bytes(array), [11, 22, 33]);
        assert_eq!(heap.take_fault(), None);
    }

    #[test]
    fn sized_dimensions_check_every_row_before_exposing_data() {
        let mut heap = Heap::new();
        let bytes = parameter(8, true, 0, 0, 0, false, false, false);
        let handles = parameter(32, true, 2, 0, 0, false, false, false);
        let full = heap.random_sequence(0, bytes, vec![1, 2]);
        let short = heap.random_sequence(0, bytes, vec![3]);
        let array = heap.random_sequence(0, handles, vec![full.into(), short.into()]);
        let format = ops::DPI_SHAPED | ops::dpi_element(8, false, false, false, false, false);
        heap.dpi.words = vec![0, 2, ops::DPI_DYNAMIC_LEFT, 0, 5, 4];
        assert_eq!(heap.dpi_sequence(ops::DPI_SEQUENCE, format, 0, array), 1);
        assert_eq!(heap.take_fault(), Some(Fault::ArraySize));
        assert_eq!(heap.dpi.words[0], 0);
        assert_eq!(heap.dpi.words.len(), 6);
    }

    #[test]
    fn copy_back_updates_only_the_selected_copy_of_a_shared_row() {
        let mut heap = Heap::new();
        let bytes = parameter(8, true, 0, 0, 0, false, false, false);
        let handles = parameter(32, true, 2, 0, 0, false, false, false);
        let row = heap.random_sequence(0, bytes, vec![1, 2]);
        let array = heap.random_sequence(0, handles, vec![row.into(), row.into()]);
        let format = ops::DPI_SHAPED | ops::dpi_element(8, false, false, false, false, false);
        heap.dpi.words = vec![0, 2, ops::DPI_DYNAMIC_LEFT, 0, 5, 4];
        heap.dpi_sequence(ops::DPI_SEQUENCE, format, 0, array);
        let data = heap.dpi.words[0] + 8 * 8;
        assert_eq!(heap.dpi_call(ops::DPI_LOAD, 4, data, 0), 0x0102_0102);
        heap.dpi_call(ops::DPI_STORE, 1, data + 2, 42);
        let result = heap.dpi_sequence(ops::DPI_COPY_BACK, format, 0, array) as Handle;
        assert_eq!(heap.sequence_element(result, 0), Some(row.into()));
        let changed = heap.sequence_element(result, 1).unwrap() as Handle;
        assert_eq!(heap.sequence_bytes(changed), [1, 42]);
        assert_eq!(heap.sequence_bytes(row), [1, 2]);
        assert_eq!(heap.take_fault(), None);
    }
}
