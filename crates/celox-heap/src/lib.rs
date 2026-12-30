//! The runtime heap of a simulator.
//!
//! Dynamic values live here and state memory refers to them by 32-bit
//! handles, never by address, so state images stay position independent.
//! Strings are interned and immutable: equal contents have equal handles, so
//! stores, commits, change detection and `==` compare handles as integers.
//!
//! References from state memory are not counted. A collection marks the
//! entries reachable from the handles the caller passes as roots and frees
//! the rest; callers collect only where every copy of a handle that may still
//! be read is in a place they can enumerate. Handles are never reused, so a
//! stale copy that is only compared, such as the value a wait started from,
//! cannot equal a later string.

use std::sync::Arc;

use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};

pub mod containers;
pub mod coverage;
mod dpi;
mod edges;
pub mod memory_files;
mod objects;
pub mod ops;
pub mod randomization;
pub mod streams;
mod uvm_dpi;
pub use uvm_dpi::deglob as uvm_deglob;

pub use objects::{
    BOX_CLASS, FIRST_RESERVED_CLASS, Fault, NULL, RECORD_CLASS, SCHEDULER_CLASS,
    SCOPE_RANDOMIZE_CLASS, class_identifier,
};

/// A reference to a heap entry, as stored in state memory.
pub type Handle = u32;

/// Byte width of a handle slot in state memory.
pub const HANDLE_BYTES: usize = 4;

/// The handle of `""`, the value of zero-initialized state memory.
pub const EMPTY_STRING: Handle = 0;

/// Entries created since the last collection before another one is due,
/// unless the live set is larger.
const MIN_COLLECTION_INTERVAL: usize = 1024;

/// What a handle refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HandleKind {
    String,
    Object,
}

/// A handle that a collection must keep alive, with what it refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Root {
    pub kind: HandleKind,
    pub handle: Handle,
}

impl Root {
    pub fn string(handle: Handle) -> Self {
        Self {
            kind: HandleKind::String,
            handle,
        }
    }

    pub fn object(handle: Handle) -> Self {
        Self {
            kind: HandleKind::Object,
            handle,
        }
    }
}

/// Dynamic strings, value containers and class objects referenced by [`Handle`].
#[repr(C)]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Heap {
    /// Non-zero when [`Self::has_fault`] or [`Self::should_collect`] is true.
    /// Kept at byte offset 0 so compiled schedulers can check it with a single
    /// indirect load at slot end instead of calling into the host every slot.
    #[serde(default)]
    attention: u64,
    strings: HashMap<Handle, Arc<[u8]>>,
    lookup: HashMap<Arc<[u8]>, Handle>,
    /// The handle the next string gets.
    next: Handle,
    /// Mutable strings under construction, see [`ops`].
    buffers: Vec<Option<Vec<u8>>>,
    free_buffers: Vec<u64>,
    /// Bit streams under construction, see [`streams`].
    #[serde(default)]
    streams: Vec<Option<streams::Stream>>,
    #[serde(default)]
    free_streams: Vec<u64>,
    objects: HashMap<Handle, objects::Object>,
    /// The handle the next object gets.
    next_object: Handle,
    /// Whether a named event got a handle, which variables hold as a value.
    #[serde(default)]
    events: bool,
    containers: HashMap<Handle, Arc<containers::Container>>,
    /// Whether value copies may encounter an attached container element reference.
    #[serde(default)]
    has_queue_references: bool,
    /// The containers that a store changed in place since, by handle (see
    /// [`containers::Superseded`]).
    #[serde(default)]
    superseded: HashMap<Handle, containers::Superseded>,
    /// The published containers by the hash of their layout, default and
    /// contents, so that equal contents have one handle. The digests that
    /// stores keep up to date make the hash without visiting every element;
    /// equality still compares the contents. A deserialized heap fills it
    /// again from the containers.
    #[serde(skip)]
    container_lookup: HashMap<u64, containers::LookupSlot>,
    /// Whether [`Self::container_lookup`] holds the containers.
    #[serde(skip)]
    container_lookup_built: bool,
    /// The result of each store into a container since the last collection,
    /// by the container, the layout of the result, the key or index and the
    /// element stored (see SET_MASK). The layout tells apart the results of
    /// the first stores of arrays of different elements, which have no
    /// container to store into.
    #[serde(skip)]
    store_results: HashMap<(Handle, u64, containers::Key, containers::Element), Handle>,
    /// The [`containers::contents_digest`] of containers by handle, which
    /// stores keep up to date without visiting the other elements. A
    /// container without one has it computed when it is needed.
    #[serde(default)]
    container_digests: HashMap<Handle, u64>,
    /// The last SET result, the container it was made from and the index
    /// it stored, until the SET_MASK of that index that completes it: a
    /// store that leaves its element as it was gives back that container.
    #[serde(skip)]
    last_set: Option<containers::LastSet>,
    /// Container handles returned by `SET` or `INSERT` that have not yet been
    /// finalized into `container_lookup` by `SET_MASK`.
    #[serde(skip)]
    unfinished_containers: containers::UnfinishedSet,
    /// Structure records by their contents, see [`ops::OBJECT_FINISH_RECORD`].
    #[serde(default)]
    record_lookup: HashMap<objects::RecordContents, Handle>,
    /// The first heap operation error since the runtime last checked.
    fault: Option<Fault>,
    /// Entries below this handle are never collected.
    pinned: Handle,
    created: usize,
    live_after_collection: usize,
    /// The number of collections so far (see [`Heap::collections`]).
    #[serde(default)]
    collections: u64,
    /// The state of UVM's C library functions, see [`uvm_dpi`].
    uvm: uvm_dpi::UvmDpi,
    /// The constraint programs of classes by class id, see
    /// [`Heap::register_program`].
    #[serde(default)]
    programs: HashMap<u32, randomization::Registered>,
    /// A reusable exact count for repeated randomization. Contains no RNG
    /// state or object references and can be rebuilt after a checkpoint.
    #[serde(skip)]
    random_cache: aplite::UniformCache,
    /// The static constraint blocks of classes by class id, each block's
    /// index with the class that declares it, see
    /// [`Heap::register_static_blocks`].
    #[serde(default)]
    static_blocks: HashMap<u32, Vec<(u32, u32)>>,
    /// The constraint modes of static constraint blocks, by the class that
    /// declares a block and its index (see [`Heap::static_block_key`]):
    /// each one of every object of the class (IEEE 1800-2023 18.5.11).
    #[serde(default)]
    static_modes: HashMap<u64, bool>,
    /// The solutions of the arguments of the functions the constraints of
    /// the randomize calls in progress call, innermost last, each of which
    /// the solve of the rest of its call keeps (see
    /// [`Heap::solve_arguments`]). A function may randomize another object
    /// between the two solves of a call.
    #[serde(default)]
    arguments: Vec<randomization::Arguments>,
    /// The objects each randomize call in progress runs the hooks of, see
    /// [`Heap::begin_visits`].
    #[serde(default)]
    visits: Vec<randomization::Visits>,
    /// The rand object members whose pre_randomize ran, by the object whose
    /// randomize call ran them, for the solves of that call, innermost call
    /// last, see [`Heap::end_visits`]: each call keeps its own for every
    /// solve, also while a function its constraints call randomizes
    /// another object.
    #[serde(default)]
    prepared: Vec<(Handle, Vec<Handle>)>,
    /// The sizes solves of sizes gave the random arrays of the randomize
    /// calls in progress whose size and elements constraints name, for the
    /// solves that follow them, innermost last (see `randomization::Staged`):
    /// a function a constraint calls may randomize another object between
    /// the solves of a call. They last only within their calls.
    #[serde(skip)]
    staged: Vec<randomization::Staged>,
    /// The sizes a solve of sizes may not give again, each set of them
    /// one with which the solve of the rest had no solution (see
    /// `randomization::SIZE_ATTEMPTS`).
    #[serde(skip)]
    rejected_sizes: Vec<fxhash::FxHashMap<(Handle, usize), usize>>,
    /// The rand object members the last successful randomize solve took,
    /// whose post_randomize runs, see [`Heap::begin_solved_visits`].
    #[serde(default)]
    solved: Vec<Handle>,
    /// The properties that event controls watch and their occurrences, by
    /// object (IEEE 1800-2023 9.4.2; see the `edges` module). An entry goes
    /// with its object.
    #[serde(default)]
    edges: HashMap<Handle, Vec<edges::Watch>>,
    /// The call area of the DPI-C call being made, which no state outlives.
    #[serde(skip)]
    dpi: dpi::CallArea,
    /// The reader of memory files and the load being stored, which no state
    /// outlives.
    #[serde(skip)]
    memory_files: memory_files::MemoryFiles,
    /// The covergroup types and instances with what they collected (IEEE
    /// 1800-2023 clause 19; see [`coverage`]). An instance stays when its
    /// object goes.
    #[serde(default)]
    coverage: coverage::Registry,
    /// What the coverage operations of the function being run noted, which
    /// no state outlives.
    #[serde(skip)]
    coverage_scratch: coverage::Scratch,
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

impl Heap {
    /// Byte offset of the host-attention flag inside [`Heap`] (non-zero when a
    /// heap fault is pending or garbage collection should run).
    pub const ATTENTION_OFFSET: usize = std::mem::offset_of!(Self, attention);

    pub fn new() -> Self {
        let empty: Arc<[u8]> = Arc::from(&[][..]);
        let mut lookup = HashMap::default();
        lookup.insert(empty.clone(), EMPTY_STRING);
        let mut strings = HashMap::default();
        strings.insert(EMPTY_STRING, empty);
        Self {
            attention: 0,
            strings,
            lookup,
            next: EMPTY_STRING + 1,
            buffers: Vec::new(),
            free_buffers: Vec::new(),
            streams: Vec::new(),
            free_streams: Vec::new(),
            objects: HashMap::default(),
            next_object: NULL + 1,
            events: false,
            containers: HashMap::default(),
            has_queue_references: false,
            superseded: HashMap::default(),
            container_lookup: HashMap::default(),
            container_lookup_built: true,
            store_results: HashMap::default(),
            container_digests: HashMap::default(),
            last_set: None,
            unfinished_containers: containers::UnfinishedSet::default(),
            record_lookup: HashMap::default(),
            fault: None,
            pinned: 1,
            created: 0,
            collections: 0,
            live_after_collection: 1,
            uvm: uvm_dpi::UvmDpi::default(),
            programs: HashMap::default(),
            random_cache: aplite::UniformCache::default(),
            static_blocks: HashMap::default(),
            static_modes: HashMap::default(),
            arguments: Vec::new(),
            visits: Vec::new(),
            prepared: Vec::new(),
            staged: Vec::new(),
            rejected_sizes: Vec::new(),
            solved: Vec::new(),
            edges: HashMap::default(),
            dpi: dpi::CallArea::default(),
            memory_files: memory_files::MemoryFiles::default(),
            coverage: coverage::Registry::default(),
            coverage_scratch: coverage::Scratch::default(),
        }
    }

    /// The handle of the string `bytes`, creating it if needed. NUL bytes are
    /// removed first, as assigning a literal to a string does (IEEE 1800-2023
    /// 6.16).
    pub fn intern(&mut self, bytes: &[u8]) -> Handle {
        if bytes.contains(&0) {
            let stripped: Vec<u8> = bytes.iter().copied().filter(|&byte| byte != 0).collect();
            return self.intern_stripped(&stripped);
        }
        self.intern_stripped(bytes)
    }

    fn intern_stripped(&mut self, bytes: &[u8]) -> Handle {
        if let Some(&handle) = self.lookup.get(bytes) {
            return handle;
        }
        let value: Arc<[u8]> = Arc::from(bytes);
        let handle = self.next;
        self.next = handle
            .checked_add(1)
            .expect("the heap created more strings than handles can name");
        self.strings.insert(handle, value.clone());
        self.lookup.insert(value, handle);
        self.record_creation();
        handle
    }

    /// The handle of `bytes` if it is already interned, stripping NUL bytes
    /// as [`Self::intern`] does.
    pub fn lookup_string(&self, bytes: &[u8]) -> Option<Handle> {
        if bytes.contains(&0) {
            let stripped: Vec<u8> = bytes.iter().copied().filter(|&byte| byte != 0).collect();
            self.lookup.get(stripped.as_slice()).copied()
        } else {
            self.lookup.get(bytes).copied()
        }
    }

    /// The contents of `handle`. A handle that names no string reads as `""`,
    /// so a value written into a handle slot by the host cannot crash a read.
    pub fn string(&self, handle: Handle) -> &[u8] {
        self.strings.get(&handle).map_or(&[], |value| value)
    }

    /// Whether `handle` names a live string.
    pub fn contains(&self, handle: Handle) -> bool {
        self.strings.contains_key(&handle)
    }

    /// Whether `other` holds the same strings, containers and objects under the same
    /// handles, including object RNG state and strings under construction,
    /// and assigns the same handles to future allocations, and the same
    /// covergroup coverage.
    pub fn same_contents(&self, other: &Heap) -> bool {
        self.strings == other.strings
            && self.next == other.next
            && self.buffers == other.buffers
            && self.free_buffers == other.free_buffers
            && self.streams == other.streams
            && self.free_streams == other.free_streams
            && self.pinned == other.pinned
            && self.objects == other.objects
            && self.next_object == other.next_object
            && self.events == other.events
            && self.same_containers(other)
            && self.uvm == other.uvm
            && self.programs == other.programs
            && self.static_blocks == other.static_blocks
            && self.static_modes == other.static_modes
            && self.arguments == other.arguments
            // The occurrences of watched properties decide the waits.
            && self.edges == other.edges
            // Coverage is a value that code reads and branches on.
            && self.coverage == other.coverage
    }

    /// Whether `other` holds containers with the same contents under the
    /// same handles, however stores changed them.
    fn same_containers(&self, other: &Heap) -> bool {
        let handles = |heap: &Heap| {
            let mut handles: Vec<Handle> = heap
                .containers
                .keys()
                .chain(heap.superseded.keys())
                .copied()
                .collect();
            handles.sort_unstable();
            handles
        };
        let mine = handles(self);
        mine == handles(other)
            && mine
                .iter()
                .all(|&handle| self.container(handle) == other.container(handle))
    }

    /// The number of live strings, including `""`.
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Bytes of string contents, container elements, object properties and covergroup hit
    /// counters, excluding allocator overhead.
    pub fn content_size(&self) -> usize {
        self.strings
            .values()
            .map(|value| value.len())
            .sum::<usize>()
            + self
                .objects
                .values()
                .map(objects::Object::size)
                .sum::<usize>()
            + self
                .containers
                .values()
                .map(|container| container.size())
                .sum::<usize>()
            + self.coverage.content_size()
    }

    /// Whether enough entries were created since the last collection to make
    /// another worthwhile. The interval grows with the live set, so the cost
    /// of collecting stays proportional to the allocation that triggered it.
    pub fn should_collect(&self) -> bool {
        self.created >= MIN_COLLECTION_INTERVAL.max(self.live_after_collection)
    }

    /// Recompute the cached host-attention flag from `fault` and `created`.
    #[inline]
    pub fn refresh_attention(&mut self) {
        self.attention = u64::from(self.has_fault() || self.should_collect());
    }

    #[inline]
    pub(crate) fn record_fault(&mut self, fault: Fault) {
        self.fault.get_or_insert(fault);
        self.attention = 1;
    }

    #[inline]
    pub(crate) fn record_fault_with(&mut self, fault: impl FnOnce() -> Fault) {
        self.fault.get_or_insert_with(fault);
        self.attention = 1;
    }

    #[inline]
    pub(crate) fn record_creation(&mut self) {
        self.created += 1;
        if self.should_collect() {
            self.attention = 1;
        }
    }

    /// The number of collections so far: an entry that a holder of handles
    /// outside the heap knows of is unreachable once it is gone after a
    /// collection.
    pub fn collections(&self) -> u64 {
        self.collections
    }

    /// Free every unpinned entry that `roots` cannot reach through the
    /// handle properties of objects. Roots that name no entry are ignored.
    pub fn collect(&mut self, roots: impl IntoIterator<Item = Root>) {
        let mut strings = HashSet::default();
        let mut objects = HashSet::default();
        let mut pending: Vec<Root> = roots.into_iter().collect();
        while let Some(root) = pending.pop() {
            match root.kind {
                HandleKind::String => {
                    strings.insert(root.handle);
                }
                HandleKind::Object => {
                    if objects.insert(root.handle) {
                        // A container that a store changed in place since
                        // is kept as it is, and the stores after it that
                        // only it needed are not.
                        self.materialize(root.handle);
                        pending.extend(
                            self.handles_of(root.handle)
                                .into_iter()
                                .map(|(kind, handle)| Root { kind, handle }),
                        );
                        pending.extend(self.container_roots(root.handle));
                    }
                }
            }
        }
        let pinned = self.pinned;
        let lookup = &mut self.lookup;
        self.strings.retain(|handle, value| {
            let live = *handle < pinned || strings.contains(handle);
            if !live {
                lookup.remove(value);
            }
            live
        });
        self.objects.retain(|handle, _| objects.contains(handle));
        // A covergroup instance keeps what it collected (IEEE 1800-2023
        // 19.11).
        self.coverage.release(|handle| objects.contains(&handle));
        self.edges.retain(|handle, _| objects.contains(handle));
        self.containers.retain(|handle, _| objects.contains(handle));
        self.superseded.retain(|handle, _| objects.contains(handle));
        self.container_digests
            .retain(|handle, _| objects.contains(handle));
        self.last_set = None;
        self.unfinished_containers
            .retain(|handle| objects.contains(&handle));
        self.store_results.retain(|(source, _, _, _), result| {
            objects.contains(source) && objects.contains(result)
        });
        self.container_lookup
            .retain(|_, slot| slot.retain_live(|handle| objects.contains(&handle)));
        self.record_lookup
            .retain(|_, handle| objects.contains(handle));
        // No buffer outlives the kernel that built it.
        self.buffers.clear();
        self.free_buffers.clear();
        self.streams.clear();
        self.free_streams.clear();
        self.created = 0;
        self.collections += 1;
        self.live_after_collection =
            self.len() + self.objects.len() + self.containers.len() + self.superseded.len();
        self.refresh_attention();
    }

    pub(crate) fn new_buffer(&mut self, bytes: Vec<u8>) -> u64 {
        match self.free_buffers.pop() {
            Some(buffer) => {
                self.buffers[buffer as usize] = Some(bytes);
                buffer
            }
            None => {
                self.buffers.push(Some(bytes));
                (self.buffers.len() - 1) as u64
            }
        }
    }

    fn buffer(&mut self, buffer: u64) -> &mut Vec<u8> {
        self.buffers
            .get_mut(buffer as usize)
            .and_then(Option::as_mut)
            .unwrap_or_else(|| panic!("heap buffer {buffer} is not live"))
    }

    pub(crate) fn take_buffer(&mut self, buffer: u64) -> Vec<u8> {
        let bytes = std::mem::take(self.buffer(buffer));
        self.buffers[buffer as usize] = None;
        self.free_buffers.push(buffer);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_detects_object_rng_divergence_before_a_property_write() {
        let mut heap = Heap::new();
        let object = heap.new_object(7, 8);
        heap.seed_object(object, 42);
        let mut other = heap.clone();
        assert!(heap.same_contents(&other));
        let drawn = other.random_object(object);
        assert_eq!(heap.load(object, 0, 8), other.load(object, 0, 8));
        assert!(!heap.same_contents(&other));
        assert_eq!(heap.random_object(object), drawn);
        assert!(heap.same_contents(&other));
    }

    #[test]
    fn comparison_detects_object_contents_and_allocation_state() {
        let mut heap = Heap::new();
        let object = heap.new_object(7, 8);
        let mut other = heap.clone();
        other.store(object, 0, 8, 99);
        assert!(!heap.same_contents(&other));
        heap.store(object, 0, 8, 99);
        assert!(heap.same_contents(&other));
        other.new_object(7, 8);
        other.collect([Root::object(object)]);
        // The same live object remains, but future allocation handles differ.
        assert!(!heap.same_contents(&other));
    }

    #[test]
    fn random_modes_restore_nested_scopes_and_participate_in_comparisons() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        assert!(heap.random_mode(object, 0, true));
        assert!(!heap.random_mode(object, 8, false));
        let original = heap.clone();
        heap.set_random_mode(object, 0, false);
        assert!(!heap.same_contents(&original));
        let disabled = heap.clone();
        heap.push_random_modes(object);
        heap.select_random_mode(object, 0, true, true);
        heap.select_random_mode(object, 8, false, true);
        assert!(heap.selected_random_mode(object, 8));
        assert!(heap.random_mode(object, 8, false));
        let outer = heap.clone();
        heap.push_random_modes(object);
        heap.select_random_mode(object, 8, false, false);
        assert!(!heap.selected_random_mode(object, 8));
        assert!(!heap.random_mode(object, 8, false));
        heap.pop_random_modes(object);
        assert!(heap.same_contents(&outer));
        heap.pop_random_modes(object);
        assert!(heap.same_contents(&disabled));
    }

    #[test]
    fn interning_gives_equal_contents_equal_handles() {
        let mut heap = Heap::new();
        let a = heap.intern(b"abc");
        assert_eq!(heap.intern(b"abc"), a);
        assert_ne!(heap.intern(b"abd"), a);
        assert_eq!(heap.intern(b""), EMPTY_STRING);
        assert_eq!(heap.string(a), b"abc");
    }

    #[test]
    fn nul_bytes_are_removed() {
        let mut heap = Heap::new();
        let a = heap.intern(b"a\0b\0");
        assert_eq!(heap.string(a), b"ab");
        assert_eq!(heap.intern(b"ab"), a);
        assert_eq!(heap.intern(b"\0\0"), EMPTY_STRING);
    }

    #[test]
    fn unknown_handles_read_as_empty() {
        let heap = Heap::new();
        assert_eq!(heap.string(12345), b"");
        assert!(!heap.contains(12345));
    }

    #[test]
    fn collection_frees_unreachable_strings_without_reusing_handles() {
        let mut heap = Heap::new();
        let kept = heap.intern(b"kept");
        let dropped = heap.intern(b"dropped");
        heap.collect([Root::string(kept), Root::string(999)]);
        assert_eq!(heap.string(kept), b"kept");
        assert!(!heap.contains(dropped));
        assert!(heap.contains(EMPTY_STRING));
        // A later string never takes a freed handle, and the freed contents
        // are gone from the intern table.
        let again = heap.intern(b"dropped");
        assert_ne!(again, dropped);
        assert_eq!(heap.string(again), b"dropped");
        assert_eq!(heap.string(dropped), b"");
    }

    #[test]
    fn collection_is_due_after_enough_allocation() {
        let mut heap = Heap::new();
        for index in 0..MIN_COLLECTION_INTERVAL - 1 {
            heap.intern(index.to_string().as_bytes());
        }
        assert!(!heap.should_collect());
        heap.intern(b"one more");
        assert!(heap.should_collect());
        heap.collect([]);
        assert!(!heap.should_collect());
        assert_eq!(heap.len(), 1);
    }

    #[test]
    fn attention_flag_tracks_collection_and_faults() {
        assert_eq!(Heap::ATTENTION_OFFSET, 0);
        let read_attention = |heap: &Heap| unsafe {
            let base = (heap as *const Heap).cast::<u8>();
            base.add(Heap::ATTENTION_OFFSET).cast::<u64>().read()
        };

        let mut heap = Heap::new();
        assert_eq!(read_attention(&heap), 0);
        let handle = heap.intern(b"hello");
        assert_eq!(heap.lookup_string(b"hello"), Some(handle));
        assert_eq!(heap.lookup_string(b"he\0llo"), Some(handle));
        assert_eq!(heap.lookup_string(b"missing"), None);

        for index in 1..MIN_COLLECTION_INTERVAL - 1 {
            heap.intern(index.to_string().as_bytes());
        }
        assert_eq!(read_attention(&heap), 0);
        heap.intern(b"threshold");
        assert_eq!(read_attention(&heap), 1);

        heap.collect([Root::string(handle)]);
        assert_eq!(read_attention(&heap), 0);

        heap.record_fault(Fault::NullDereference);
        assert_eq!(read_attention(&heap), 1);
        assert_eq!(heap.take_fault(), Some(Fault::NullDereference));
        assert_eq!(read_attention(&heap), 0);
    }
}
