//! Dynamic streaming concatenations share the heap's bit order, range
//! checks and cursor with the compiled backends.
use super::*;
use celox_frontend_core::direct::{HeapStream, StreamItem};
use celox_heap::{ops::encode, streams as heap};

fn word(value: &SIRValue) -> u64 {
    let low = |v: &BigUint| v.iter_u64_digits().next().unwrap_or_default();
    low(&value.payload) & !low(&value.mask)
}

impl Eval<'_> {
    pub(super) fn heap_stream(&mut self, method: &HeapStream, args: &[Expr]) -> Exec<SIRValue> {
        // A nested operand can itself pack, consume and free a stream.
        // Evaluate the operands once before starting the outer operation.
        let values = args
            .iter()
            .map(|arg| self.expr(arg))
            .collect::<Exec<Vec<_>>>()?;
        let heap = &mut self.backend.heap;
        let range = |i: usize| heap::range(word(&values[i]) as u32, word(&values[i + 1]) as u32);
        let result = match method {
            HeapStream::Pack { items, finish } => {
                let mut stream = heap.call(heap::NEW, 0, 0, 0);
                let mut i = 0;
                for item in items {
                    let value = &values[i];
                    match item {
                        StreamItem::Bits => {
                            let mut remaining = args[i].width;
                            while remaining > 0 {
                                let n = remaining.min(64);
                                remaining -= n;
                                let chunk = |plane: &BigUint| {
                                    (plane >> remaining)
                                        .iter_u64_digits()
                                        .next()
                                        .unwrap_or_default()
                                };
                                stream = heap.call(
                                    encode(heap::BITS, n as u64),
                                    stream,
                                    chunk(&value.payload),
                                    chunk(&value.mask),
                                );
                            }
                        }
                        StreamItem::Append(op) => stream = heap.call(*op, stream, word(value), 0),
                        StreamItem::Range(op) => {
                            stream = heap.call(*op, stream, word(value), range(i + 1));
                            i += 2;
                        }
                    }
                    i += 1;
                }
                for op in finish {
                    stream = heap.call(*op, stream, 0, 0);
                }
                stream
            }
            HeapStream::Peek { width, check } => {
                let mut stream = word(&values[0]);
                if let Some(check) = check {
                    stream = heap.call(encode(heap::CHECK, *check), stream, 0, 0);
                    crate::backend::take_heap_fault(heap)?;
                }
                let skip = values.get(1).map_or(0, word);
                let mut result = SIRValue::new(0u8);
                for offset in (0..*width).step_by(64) {
                    let count = (*width - offset).min(64);
                    let mut plane = |mask| {
                        heap.call(
                            encode(heap::PEEK, heap::peek_parameter(count as u32, mask)),
                            stream,
                            skip.wrapping_add(offset as u64),
                            0,
                        )
                    };
                    result.payload <<= count;
                    result.payload |= BigUint::from(plane(false));
                    if self.backend.four_state {
                        result.mask <<= count;
                        result.mask |= BigUint::from(plane(true));
                    }
                }
                if check.is_some() {
                    heap.call(heap::FREE, stream, 0, 0);
                }
                return Ok(result);
            }
            HeapStream::Take {
                opcode,
                reserve,
                free,
            } => {
                let stream = word(&values[0]);
                let handle = heap.call(*opcode, stream, *reserve, 0);
                if opcode & 0xff == heap::CHECK {
                    crate::backend::take_heap_fault(heap)?;
                }
                if *free {
                    heap.call(heap::FREE, stream, 0, 0);
                }
                handle
            }
            HeapStream::TakeRange(op) => {
                heap.call(*op, word(&values[0]), word(&values[1]), range(2))
            }
        };
        Ok(SIRValue::new(result))
    }
}
