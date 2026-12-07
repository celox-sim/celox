//! Memory files `$readmemh` and `$readmemb` load while the design runs
//! (IEEE 1800-2023 21.4). The host reads and parses the file when compiled
//! code calls [`crate::ops::MEMORY_FILE_LOAD`]; the code then stores the
//! words the file gives, one at a time.

use crate::{EMPTY_STRING, Handle, Heap};

/// How the host loads a memory file for compiled code.
pub trait MemoryFileReader: Send {
    /// Run the load `descriptor` describes, an encoding of the call's
    /// constant parameters that the compiler chose, reading file `file`;
    /// `range` holds the addresses the call loads from and toward when it
    /// gives them.
    fn load(
        &mut self,
        descriptor: &[u8],
        file: &[u8],
        range: Option<MemoryFileRange>,
    ) -> MemoryFileWords;

    /// Load literal memory data supplied by the design, without opening a file.
    fn load_text(
        &mut self,
        _descriptor: &[u8],
        _text: &[u8],
        _range: Option<MemoryFileRange>,
    ) -> MemoryFileWords {
        MemoryFileWords {
            error: Some(b"literal memory loads are unsupported by this reader".to_vec()),
            ..Default::default()
        }
    }

    /// The reader as its own type, for the simulator that installed it.
    fn as_any(&self) -> &dyn std::any::Any;

    /// The reader as its own type, for the simulator that installed it.
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// The addresses a memory file load is given at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryFileRange {
    pub start: i64,
    pub finish: i64,
    /// Whether either address has an unknown bit, which loads nothing.
    pub unknown: bool,
    /// Whether either address is beyond a signed 64-bit integer, which no
    /// array is addressed by.
    pub unrepresentable: bool,
    /// The number of elements currently held by a sequence destination.
    pub sequence_len: u64,
}

/// The words a memory file load gives, and its messages.
#[derive(Clone, Debug, Default)]
pub struct MemoryFileWords {
    /// The position of each word in the storage order of the array, or the
    /// index of the element of an associative array it stores.
    pub positions: Vec<u64>,
    /// The 64-bit chunks a word's plane takes.
    pub chunks: usize,
    /// The value plane of each word, `chunks` chunks each, least
    /// significant first.
    pub values: Vec<u64>,
    /// The unknown plane of each word, as `values`.
    pub masks: Vec<u64>,
    /// The warning of the load, such as a word count that differs from the
    /// range.
    pub warning: Option<Vec<u8>>,
    /// The error that terminated the load; the words before it are given.
    pub error: Option<Vec<u8>>,
}

/// The reader of a heap and the load compiled code is storing.
#[derive(Default)]
pub(crate) struct MemoryFiles {
    reader: Option<Box<dyn MemoryFileReader>>,
    range: Option<MemoryFileRange>,
    loaded: MemoryFileWords,
}

/// A copy of a heap, such as a checkpoint's, takes its state, not the
/// reader of the simulator that owns it.
impl Clone for MemoryFiles {
    fn clone(&self) -> Self {
        Self {
            reader: None,
            range: self.range,
            loaded: self.loaded.clone(),
        }
    }
}

impl std::fmt::Debug for MemoryFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryFiles")
            .field("reader", &self.reader.is_some())
            .field("range", &self.range)
            .field("loaded", &self.loaded)
            .finish()
    }
}

impl Heap {
    /// Load the memory files of compiled code through `reader`.
    pub fn set_memory_file_reader(&mut self, reader: Box<dyn MemoryFileReader>) {
        self.memory_files.reader = Some(reader);
    }

    /// Take the reader [`Self::set_memory_file_reader`] installed.
    pub fn take_memory_file_reader(&mut self) -> Option<Box<dyn MemoryFileReader>> {
        self.memory_files.reader.take()
    }

    /// The reader [`Self::set_memory_file_reader`] installed.
    pub fn memory_file_reader(&self) -> Option<&dyn MemoryFileReader> {
        self.memory_files.reader.as_deref()
    }

    /// The reader [`Self::set_memory_file_reader`] installed.
    pub fn memory_file_reader_mut(&mut self) -> Option<&mut (dyn MemoryFileReader + 'static)> {
        self.memory_files.reader.as_deref_mut()
    }

    pub(crate) fn memory_file_call(
        &mut self,
        op: u64,
        parameter: u64,
        a: u64,
        b: u64,
        c: u64,
    ) -> u64 {
        let files = &mut self.memory_files;
        match op {
            crate::ops::MEMORY_FILE_RANGE => {
                files.range = Some(MemoryFileRange {
                    start: a as i64,
                    finish: b as i64,
                    unknown: c & 1 != 0,
                    unrepresentable: c & 2 != 0,
                    sequence_len: c >> 2,
                });
                0
            }
            crate::ops::MEMORY_FILE_LOAD => {
                let range = files.range.take();
                let descriptor = self.string(a as Handle).to_vec();
                let file = self.string(b as Handle).to_vec();
                let loaded = match &mut self.memory_files.reader {
                    Some(reader) if parameter == 1 => reader.load_text(&descriptor, &file, range),
                    Some(reader) => reader.load(&descriptor, &file, range),
                    None => MemoryFileWords {
                        error: Some(b"memory files cannot be read by this simulator".to_vec()),
                        ..MemoryFileWords::default()
                    },
                };
                let count = loaded.positions.len() as u64;
                self.memory_files.loaded = loaded;
                count
            }
            crate::ops::MEMORY_FILE_POSITION => {
                files.loaded.positions.get(a as usize).copied().unwrap_or(0)
            }
            crate::ops::MEMORY_FILE_WORD => {
                let plane = if parameter & 1 == 0 {
                    &files.loaded.values
                } else {
                    &files.loaded.masks
                };
                (a as usize)
                    .checked_mul(files.loaded.chunks)
                    .and_then(|index| index.checked_add(b as usize))
                    .and_then(|index| plane.get(index))
                    .copied()
                    .unwrap_or(0)
            }
            crate::ops::MEMORY_FILE_MESSAGE => {
                let message = if parameter & 1 == 0 {
                    files.loaded.warning.take()
                } else {
                    // The error is the last thing compiled code takes of a
                    // load; its words are stored by now.
                    std::mem::take(&mut files.loaded).error
                };
                match message {
                    Some(message) => self.intern(&message).into(),
                    None => EMPTY_STRING.into(),
                }
            }
            _ => 0,
        }
    }
}
