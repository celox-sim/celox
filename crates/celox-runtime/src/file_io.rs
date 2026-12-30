//! SystemVerilog file descriptors and multichannel descriptors (IEEE 1800-2023 21.3).
//!
//! A manager belongs to one simulation. No process-global descriptor table is used.
use crate::file_io_backend::{FileMode, FileSystem, HostFileSystem};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use celox_testbench::{DisplayFormatArg, FieldSpec, format_sv_display_arg};

const FD_FLAG: u32 = 0x8000_0000;

#[derive(Debug)]
pub struct FileIo {
    backend: Box<dyn FileSystem>,
    /// The backend handles of the open MCD channels.
    channels: BTreeMap<u32, u64>,
    descriptors: BTreeMap<u32, InputFile>,
    stdin_input: InputState,
    stdin_open: bool,
    stdout_open: bool,
    stderr_open: bool,
    errors: BTreeMap<u32, FileError>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FileError {
    code: i32,
    message: String,
}
impl From<&io::Error> for FileError {
    fn from(error: &io::Error) -> Self {
        Self {
            code: error.raw_os_error().filter(|code| *code != 0).unwrap_or(1),
            message: error.to_string(),
        }
    }
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct InputState {
    eof: bool,
    pushed: Option<u8>,
}

#[derive(Debug)]
struct InputFile {
    /// The backend handle of the file.
    id: u64,
    readable: bool,
    input: InputState,
}

/// A dropped manager closes the files it still has open, ignoring errors.
impl Drop for FileIo {
    fn drop(&mut self) {
        let open = self
            .channels
            .values()
            .copied()
            .chain(self.descriptors.values().map(|file| file.id));
        for id in open {
            let _ = self.backend.close(id);
        }
    }
}

impl Default for FileIo {
    fn default() -> Self {
        Self::new(Box::<HostFileSystem>::default())
    }
}

impl FileIo {
    pub fn new(backend: Box<dyn FileSystem>) -> Self {
        Self {
            backend,
            channels: BTreeMap::new(),
            descriptors: BTreeMap::new(),
            stdin_input: InputState::default(),
            stdin_open: true,
            stdout_open: true,
            stderr_open: true,
            errors: BTreeMap::new(),
        }
    }

    /// Capture Celox's bookkeeping and the backend's opaque state. Unsupported
    /// backend capture is retained as a restore error, allowing inspection.
    pub fn snapshot(&self) -> FileIoSnapshot {
        let backend = &self.backend;
        let state = backend
            .snapshot()
            .and_then(|bytes| {
                if backend.snapshot_format().is_empty() {
                    return Err(io::Error::other(
                        "snapshot backend must declare a format identity",
                    ));
                }
                Ok((backend.snapshot_format().to_owned(), bytes))
            })
            .map_err(|error| error.to_string());
        FileIoSnapshot {
            state,
            channels: self.channels.iter().map(|(&key, &id)| (key, id)).collect(),
            descriptors: self
                .descriptors
                .iter()
                .map(|(&key, file)| (key, file.id, file.readable, file.input.clone()))
                .collect(),
            stdin_input: self.stdin_input.clone(),
            standard_open: [self.stdin_open, self.stdout_open, self.stderr_open],
            errors: self.errors.clone(),
        }
    }

    /// Capture a resumable handler state, reporting backend capture failures.
    /// System-level checkpoint writers use this rather than publishing a
    /// diagnostic snapshot containing an error.
    pub fn try_snapshot(&self) -> io::Result<FileIoSnapshot> {
        let snapshot = self.snapshot();
        snapshot
            .state
            .as_ref()
            .map_err(|error| io::Error::other(error.clone()))?;
        Ok(snapshot)
    }

    /// Prepare a replacement without changing this manager or its backend.
    pub fn prepare_restore(&self, snapshot: &FileIoSnapshot) -> io::Result<Self> {
        let (format, bytes) = snapshot
            .state
            .as_ref()
            .map_err(|error| io::Error::other(error.clone()))?;
        let backend = &self.backend;
        if backend.snapshot_format() != format {
            return Err(io::Error::other(
                "file I/O snapshot backend format mismatch",
            ));
        }
        let restored = backend.restore(bytes)?;
        if restored.snapshot_format() != format {
            return Err(io::Error::other(
                "restored file I/O backend format mismatch",
            ));
        }
        let mut manager = Self::new(restored);
        for &(key, id) in &snapshot.channels {
            manager.channels.insert(key, id);
        }
        for (key, id, readable, input) in &snapshot.descriptors {
            manager.descriptors.insert(
                *key,
                InputFile {
                    id: *id,
                    readable: *readable,
                    input: input.clone(),
                },
            );
        }
        manager.errors = snapshot.errors.clone();
        manager.stdin_input = snapshot.stdin_input.clone();
        [manager.stdin_open, manager.stdout_open, manager.stderr_open] = snapshot.standard_open;
        Ok(manager)
    }

    /// Open an MCD when mode is absent, otherwise an FD. Failure returns zero,
    /// as specified by 21.3.1. Closed channel numbers are reused.
    pub fn open(&mut self, path: impl AsRef<Path>, mode: Option<&str>) -> u32 {
        match self.open_inner(path.as_ref(), mode) {
            Ok(descriptor) => {
                self.errors.remove(&0);
                self.errors.remove(&descriptor);
                descriptor
            }
            Err(error) => {
                self.errors.insert(0, FileError::from(&error));
                0
            }
        }
    }

    fn open_inner(&mut self, path: &Path, mode: Option<&str>) -> io::Result<u32> {
        let Some(options) = FileMode::parse(mode.unwrap_or("w")) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid file mode",
            ));
        };
        let key = if mode.is_some() {
            let Some(key) = (3..FD_FLAG).find(|key| !self.descriptors.contains_key(key)) else {
                return Err(io::Error::other("file descriptor table is full"));
            };
            key
        } else {
            let Some(key) = (1..31)
                .map(|bit| 1u32 << bit)
                .find(|key| !self.channels.contains_key(key))
            else {
                return Err(io::Error::other("file descriptor table is full"));
            };
            key
        };
        let id = self.backend.open(path, options)?;
        if let Some(mode) = mode {
            // Table 21-6 places the initial position at EOF for append modes,
            // including the read position of update streams (a+).
            if mode.starts_with('a')
                && let Err(error) = self.file(id).seek(SeekFrom::End(0))
            {
                let _ = self.backend.close(id);
                return Err(error);
            }
            self.descriptors.insert(
                key,
                InputFile {
                    id,
                    readable: mode.starts_with('r') || mode.contains('+'),
                    input: InputState::default(),
                },
            );
            Ok(key | FD_FLAG)
        } else {
            self.channels.insert(key, id);
            Ok(key)
        }
    }

    /// Close every selected MCD channel, or one FD. Closing a standard stream
    /// changes this simulation only; it never closes the host process stream.
    pub fn close(&mut self, descriptor: u32) -> io::Result<()> {
        match self.close_selected(descriptor)? {
            0 => Ok(()),
            _ => Err(invalid_descriptor()),
        }
    }

    /// Close every selected file, returning the MCD bits that selected
    /// no open file. Keep these separate from FD and backend errors so
    /// `$fclose` can diagnose them without losing an actual close failure.
    pub fn close_selected(&mut self, descriptor: u32) -> io::Result<u32> {
        self.with_status(descriptor, |manager| manager.close_inner(descriptor))
    }

    fn close_inner(&mut self, descriptor: u32) -> io::Result<u32> {
        // An MCD selects one channel per set bit (IEEE 1800-2023 21.3.1), so
        // MCD 0, which a failed `$fopen` returns, selects none: closing it
        // closes nothing.
        if descriptor == 0 {
            return Ok(0);
        }
        if descriptor & FD_FLAG != 0 {
            let key = descriptor & !FD_FLAG;
            let standard_open = match key {
                0 => Some(&mut self.stdin_open),
                1 => Some(&mut self.stdout_open),
                2 => Some(&mut self.stderr_open),
                _ => None,
            };
            if let Some(open) = standard_open {
                return if std::mem::replace(open, false) {
                    Ok(0)
                } else {
                    Err(invalid_descriptor())
                };
            }
            let Some(file) = self.descriptors.remove(&key) else {
                return Err(invalid_descriptor());
            };
            return self.backend.close(file.id).map(|()| 0);
        }
        let mut error = None;
        let mut inactive = 0;
        if descriptor & 1 != 0 && !std::mem::replace(&mut self.stdout_open, false) {
            inactive = 1;
        }
        for bit in 1..31 {
            let key = 1u32 << bit;
            if descriptor & key != 0 {
                match self.channels.remove(&key) {
                    Some(id) => {
                        if let Err(err) = self.backend.close(id) {
                            error = Some(err);
                        }
                    }
                    None => inactive |= key,
                }
            }
        }
        error.map_or(Ok(inactive), Err)
    }

    /// Write bytes in call order. MCD bit zero and FD stdout are returned to the
    /// caller so they can use the simulator's ordinary output/event interface.
    /// Stderr is written directly. All selected valid channels are attempted.
    pub fn write(&mut self, descriptor: u32, bytes: &[u8]) -> io::Result<bool> {
        self.with_status(descriptor, |manager| manager.write_inner(descriptor, bytes))
    }

    fn write_inner(&mut self, descriptor: u32, bytes: &[u8]) -> io::Result<bool> {
        // MCD 0 selects no channel (21.3.1): the output goes nowhere.
        if descriptor == 0 {
            return Ok(false);
        }
        if descriptor & FD_FLAG != 0 {
            return match descriptor & !FD_FLAG {
                0 => Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "STDIN is not writable",
                )),
                1 if self.stdout_open => Ok(true),
                2 if self.stderr_open => {
                    self.backend.write_stderr(bytes)?;
                    Ok(false)
                }
                key => {
                    let id = self
                        .descriptors
                        .get(&key)
                        .ok_or_else(invalid_descriptor)?
                        .id;
                    self.file(id).write_all(bytes)?;
                    Ok(false)
                }
            };
        }
        let mut error = None;
        for bit in 1..31 {
            let key = 1u32 << bit;
            if descriptor & key != 0 {
                let result = self
                    .channels
                    .get(&key)
                    .copied()
                    .ok_or_else(invalid_descriptor)
                    .and_then(|id| self.file(id).write_all(bytes));
                if let Err(err) = result {
                    error = Some(err);
                }
            }
        }
        if descriptor & 1 != 0 && !self.stdout_open {
            error = Some(invalid_descriptor());
        }
        error.map_or(Ok(descriptor & 1 != 0), Err)
    }

    /// Write all selected channels and report stdout selection independently of
    /// other channel errors, so callers can publish stdout before returning an error.
    pub fn write_with_stdout(&mut self, descriptor: u32, bytes: &[u8]) -> (bool, io::Result<()>) {
        let stdout = self.stdout_open
            && (descriptor == FD_FLAG | 1 || descriptor & FD_FLAG == 0 && descriptor & 1 != 0);
        let result = self.write(descriptor, bytes).map(|_| ());
        (stdout, result)
    }

    /// Check the memory window of `$fread` before consuming any input.
    /// A bad window is a read error visible to `$ferror` (21.3.4.4, 21.3.7).
    /// A count larger than the remaining space just fills the memory.
    pub fn fread_count(
        &mut self,
        descriptor: u32,
        bounds: std::ops::RangeInclusive<i128>,
        start: i128,
        count: Option<i128>,
    ) -> io::Result<usize> {
        self.with_status(descriptor, |_| {
            let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
            if !bounds.contains(&start) {
                return Err(invalid("$fread start outside array bounds"));
            }
            let available = bounds.end().abs_diff(start).saturating_add(1);
            let words = match count {
                Some(n) if n < 0 => return Err(invalid("negative $fread count")),
                Some(n) => available.min(n as u128),
                None => available,
            };
            usize::try_from(words).map_err(|_| invalid("$fread range exceeds addressable memory"))
        })
    }

    /// Read a byte from an FD. EOF is latched only after a read reaches it;
    /// a pushed-back byte is returned before the underlying file is read.
    pub fn read_byte(&mut self, descriptor: u32) -> io::Result<Option<u8>> {
        self.with_status(descriptor, |manager| manager.read_byte_inner(descriptor))
    }

    fn read_byte_inner(&mut self, descriptor: u32) -> io::Result<Option<u8>> {
        if descriptor == FD_FLAG && self.stdin_open {
            return read_input_byte(
                &mut BackendStdin(self.backend.as_mut()),
                &mut self.stdin_input,
            );
        }
        let (mut file, input) = self.readable_file(descriptor)?;
        read_input_byte(&mut file, input)
    }

    /// Push back one character without changing the file. One byte is
    /// guaranteed, as with C stdio; another unread before a read is rejected.
    pub fn unread_byte(&mut self, descriptor: u32, byte: u8) -> io::Result<()> {
        self.with_status(descriptor, |manager| {
            manager.unread_byte_inner(descriptor, byte)
        })
    }

    fn unread_byte_inner(&mut self, descriptor: u32, byte: u8) -> io::Result<()> {
        let input = if descriptor == FD_FLAG && self.stdin_open {
            &mut self.stdin_input
        } else {
            self.readable_file(descriptor)?.1
        };
        if input.pushed.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "file pushback buffer is full",
            ));
        }
        input.pushed = Some(byte);
        input.eof = false;
        Ok(())
    }

    /// Whether a previous read encountered EOF (21.3.8).
    pub fn eof(&mut self, descriptor: u32) -> io::Result<bool> {
        self.with_status(descriptor, |manager| manager.eof_inner(descriptor))
    }

    fn eof_inner(&mut self, descriptor: u32) -> io::Result<bool> {
        if descriptor == FD_FLAG && self.stdin_open {
            return Ok(self.stdin_input.eof);
        }
        Ok(self.readable_file(descriptor)?.1.eof)
    }

    /// Byte position of the next read/write, accounting for pushback.
    pub fn tell(&mut self, descriptor: u32) -> io::Result<u64> {
        self.with_status(descriptor, |manager| manager.tell_inner(descriptor))
    }

    fn tell_inner(&mut self, descriptor: u32) -> io::Result<u64> {
        let (mut file, input) = self.positioned_file(descriptor)?;
        file.stream_position()?
            .checked_sub(u64::from(input.pushed.is_some()))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "pushback precedes beginning of file",
                )
            })
    }

    /// Seek relative to start (0), logical current position (1), or end (2).
    /// Successful positioning clears both pushback and the EOF indicator.
    pub fn seek(&mut self, descriptor: u32, offset: i64, operation: i32) -> io::Result<()> {
        self.with_status(descriptor, |manager| {
            manager.seek_inner(descriptor, offset, operation)
        })
    }

    fn seek_inner(&mut self, descriptor: u32, offset: i64, operation: i32) -> io::Result<()> {
        let (mut file, input) = self.positioned_file(descriptor)?;
        let position = match operation {
            0 => SeekFrom::Start(u64::try_from(offset).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "negative file position")
            })?),
            1 => {
                let current = file
                    .stream_position()?
                    .checked_sub(u64::from(input.pushed.is_some()))
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "pushback precedes beginning of file",
                        )
                    })?;
                let target = current.checked_add_signed(offset).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "file position out of range")
                })?;
                SeekFrom::Start(target)
            }
            2 => SeekFrom::End(offset),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid seek operation",
                ));
            }
        };
        file.seek(position)?;
        *input = InputState::default();
        Ok(())
    }

    /// Reposition to the beginning, clearing EOF and pushback.
    pub fn rewind(&mut self, descriptor: u32) -> io::Result<()> {
        self.seek(descriptor, 0, 0)
    }

    /// Flush one FD/MCD, or all open output files when no descriptor is given.
    /// Attempt every selected channel even if another selected channel fails.
    pub fn flush(&mut self, descriptor: Option<u32>) -> io::Result<()> {
        if let Some(descriptor) = descriptor {
            return self.with_status(descriptor, |manager| manager.flush_inner(Some(descriptor)));
        }
        let descriptors: Vec<_> = self
            .descriptors
            .keys()
            .map(|key| key | FD_FLAG)
            .chain(self.channels.keys().copied())
            .chain(self.stdout_open.then_some(FD_FLAG | 1))
            .chain(self.stderr_open.then_some(FD_FLAG | 2))
            .collect();
        let mut result = Ok(());
        for descriptor in descriptors {
            if let Err(error) = self.flush(Some(descriptor)) {
                result = Err(error);
            }
        }
        result
    }

    fn flush_inner(&mut self, descriptor: Option<u32>) -> io::Result<()> {
        if let Some(descriptor) = descriptor {
            // MCD 0 selects no channel (21.3.1): there is nothing to flush.
            if descriptor == 0 {
                return Ok(());
            }
            if descriptor & FD_FLAG != 0 {
                return match descriptor & !FD_FLAG {
                    0 if self.stdin_open => Ok(()),
                    1 if self.stdout_open => self.backend.flush_stdout(),
                    2 if self.stderr_open => self.backend.flush_stderr(),
                    _ => self.positioned_file(descriptor)?.0.flush(),
                };
            }
        }
        let mut error = None;
        let mut attempt = |result: io::Result<()>| {
            if let Err(err) = result {
                error = Some(err);
            }
        };
        if descriptor.is_none() || descriptor.is_some_and(|bits| bits & 1 != 0) {
            if self.stdout_open {
                attempt(self.backend.flush_stdout());
            } else if descriptor.is_some() {
                attempt(Err(invalid_descriptor()));
            }
        }
        if descriptor.is_none() && self.stderr_open {
            attempt(self.backend.flush_stderr());
        }
        for bit in 1..31 {
            let key = 1u32 << bit;
            if descriptor.is_none() || descriptor.is_some_and(|bits| bits & key != 0) {
                match self.channels.get(&key).copied() {
                    Some(id) => attempt(self.file(id).flush()),
                    None if descriptor.is_some() => attempt(Err(invalid_descriptor())),
                    None => {}
                }
            }
        }
        if descriptor.is_none() {
            for file in self.descriptors.values() {
                attempt(
                    BackendFile {
                        backend: self.backend.as_mut(),
                        id: file.id,
                    }
                    .flush(),
                );
            }
        }
        error.map_or(Ok(()), Err)
    }

    fn with_status<T>(
        &mut self,
        descriptor: u32,
        action: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        let result = action(self);
        match &result {
            Ok(_) => {
                self.errors.remove(&descriptor);
            }
            Err(error) if self.valid_fd(descriptor) => {
                self.errors.insert(descriptor, FileError::from(error));
            }
            Err(_) => {
                self.errors.remove(&descriptor);
            }
        }
        result
    }

    /// Latest I/O status for an FD (21.3.7). Querying does not clear it.
    /// Codes and messages depend on the host; successful operations clear both.
    pub fn error(&self, descriptor: u32) -> (i32, String) {
        if let Some(error) = self.errors.get(&descriptor) {
            return (error.code, error.message.clone());
        }
        if self.valid_fd(descriptor) {
            (0, String::new())
        } else {
            let error = FileError::from(&invalid_descriptor());
            (error.code, error.message)
        }
    }

    fn valid_fd(&self, descriptor: u32) -> bool {
        match descriptor {
            0x8000_0000 => self.stdin_open,
            0x8000_0001 => self.stdout_open,
            0x8000_0002 => self.stderr_open,
            _ => {
                descriptor & FD_FLAG != 0 && self.descriptors.contains_key(&(descriptor & !FD_FLAG))
            }
        }
    }

    /// Open file `id` of the backend.
    fn file(&mut self, id: u64) -> BackendFile<'_> {
        BackendFile {
            backend: self.backend.as_mut(),
            id,
        }
    }

    /// The file of FD `descriptor` and its input state.
    fn positioned_file(
        &mut self,
        descriptor: u32,
    ) -> io::Result<(BackendFile<'_>, &mut InputState)> {
        if descriptor & FD_FLAG == 0 {
            return Err(invalid_descriptor());
        }
        let file = self
            .descriptors
            .get_mut(&(descriptor & !FD_FLAG))
            .ok_or_else(invalid_descriptor)?;
        Ok((
            BackendFile {
                backend: self.backend.as_mut(),
                id: file.id,
            },
            &mut file.input,
        ))
    }

    /// [`Self::positioned_file`] for an FD open for reading.
    fn readable_file(&mut self, descriptor: u32) -> io::Result<(BackendFile<'_>, &mut InputState)> {
        if self
            .descriptors
            .get(&(descriptor & !FD_FLAG))
            .is_some_and(|file| !file.readable)
            && descriptor & FD_FLAG != 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "file is not open for reading",
            ));
        }
        self.positioned_file(descriptor)
    }

    /// The contents of `path`, read through the injected backend, such as
    /// the memory file of a `$readmemh` (IEEE 1800-2023 21.4).
    pub fn read_to_string(&mut self, path: impl AsRef<Path>) -> io::Result<String> {
        read_to_string(self.backend.as_mut(), path)
    }

    /// Write `bytes` to `path` through the injected backend, creating or
    /// truncating the file (e.g. for `$set_coverage_db_name` output).
    pub fn write_bytes(&mut self, path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        let id = self
            .backend
            .open(path.as_ref(), FileMode::parse("w").unwrap())?;
        let written = {
            let mut file = self.file(id);
            file.write_all(bytes).and_then(|()| file.flush())
        };
        let closed = self.backend.close(id);
        written.and(closed)
    }

    /// Write memory through the injected backend, including its snapshot policy.
    pub fn write_memory_with_backend<'a>(
        &mut self,
        path: impl AsRef<Path>,
        binary: bool,
        words: impl IntoIterator<Item = DisplayFormatArg<'a>>,
    ) -> io::Result<()> {
        self.write_memory_entries(path, binary, words.into_iter().map(|word| (None, word)))
    }

    /// Write an optional hexadecimal address directive before each memory word (21.5.3).
    pub fn write_memory_entries<'a>(
        &mut self,
        path: impl AsRef<Path>,
        binary: bool,
        words: impl IntoIterator<Item = (Option<u64>, DisplayFormatArg<'a>)>,
    ) -> io::Result<()> {
        let id = self
            .backend
            .open(path.as_ref(), FileMode::parse("w").unwrap())?;
        let written = write_memory_words(&mut self.file(id), binary, words);
        let closed = self.backend.close(id);
        written.and(closed)
    }

    /// Write a static unpacked memory snapshot, without address specifiers
    /// (21.5.3). The caller supplies elements in the requested address order.
    pub fn write_memory<'a>(
        path: impl AsRef<Path>,
        binary: bool,
        words: impl IntoIterator<Item = DisplayFormatArg<'a>>,
    ) -> io::Result<()> {
        let mut file = File::create(path)?;
        write_memory_words(
            &mut file,
            binary,
            words.into_iter().map(|word| (None, word)),
        )
    }
}

fn write_memory_words<'a>(
    file: &mut impl Write,
    binary: bool,
    words: impl IntoIterator<Item = (Option<u64>, DisplayFormatArg<'a>)>,
) -> io::Result<()> {
    for (address, word) in words {
        if let Some(address) = address {
            writeln!(file, "@{address:x}")?;
        }
        file.write_all(&format_sv_display_arg(
            &word,
            if binary { 'b' } else { 'h' },
            FieldSpec::default(),
        ))?;
        file.write_all(b"\n")?;
    }
    file.flush()
}

/// Host-owned I/O snapshot, separate from core checkpoints. Backend bytes are opaque; descriptor
/// bookkeeping cannot be edited independently of them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FileIoSnapshot {
    state: Result<(String, Vec<u8>), String>,
    channels: Vec<(u32, u64)>,
    descriptors: Vec<(u32, u64, bool, InputState)>,
    stdin_input: InputState,
    standard_open: [bool; 3],
    #[serde(default)]
    errors: BTreeMap<u32, FileError>,
}

/// An open file of a backend, for one operation of the manager that owns
/// both.
/// The contents of `path`, read through file system `backend`.
pub fn read_to_string(backend: &mut dyn FileSystem, path: impl AsRef<Path>) -> io::Result<String> {
    let id = backend.open(path.as_ref(), FileMode::parse("r").unwrap())?;
    let mut content = String::new();
    let read = BackendFile {
        backend: &mut *backend,
        id,
    }
    .read_to_string(&mut content);
    let closed = backend.close(id);
    read.and(closed).map(|()| content)
}

struct BackendFile<'a> {
    backend: &'a mut dyn FileSystem,
    id: u64,
}
impl Read for BackendFile<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.backend.read(self.id, buffer)
    }
}
impl Write for BackendFile<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.backend.write(self.id, buffer)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.backend.flush(self.id)
    }
}
impl Seek for BackendFile<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.backend.seek(self.id, position)
    }
}
struct BackendStdin<'a>(&'a mut dyn FileSystem);
impl Read for BackendStdin<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read_stdin(buffer)
    }
}

fn read_input_byte(reader: &mut impl Read, input: &mut InputState) -> io::Result<Option<u8>> {
    if let Some(byte) = input.pushed.take() {
        return Ok(Some(byte));
    }
    if input.eof {
        return Ok(None);
    }
    let mut byte = [0];
    loop {
        match reader.read(&mut byte) {
            Ok(0) => {
                input.eof = true;
                return Ok(None);
            }
            Ok(_) => return Ok(Some(byte[0])),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

fn invalid_descriptor() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid or closed SystemVerilog file descriptor",
    )
}

#[cfg(test)]
mod tests;
