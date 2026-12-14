//! The module-wide assignment slice is derived from its combinational
//! processes. Most consumers work directly on the processes, so keep only
//! one copy until a caller actually asks for a contiguous slice.

#[derive(Debug)]
#[expect(
    clippy::disallowed_types,
    reason = "each module owns its view and parallel lowering workers may request the same immutable slice"
)]
pub(crate) struct AssignmentView<T>(std::sync::OnceLock<Vec<T>>);

impl<T> AssignmentView<T> {
    pub(crate) fn new() -> Self {
        Self(Default::default())
    }

    pub(crate) fn get<'a>(&'a self, values: impl Iterator<Item = &'a T>) -> &'a [T]
    where
        T: Clone,
    {
        self.0.get_or_init(|| values.cloned().collect())
    }

    pub(crate) fn clear(&mut self) {
        self.0.take();
    }
}

// The owning modules already clone and compare their processes. Reading
// the view must not change module equality or increase the cost of cloning.
impl<T> Clone for AssignmentView<T> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl<T> PartialEq for AssignmentView<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl<T> Eq for AssignmentView<T> {}
