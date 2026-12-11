//! Incremental readiness, with the original declaration-priority order.

use std::{cmp::Reverse, collections::BinaryHeap};

use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};

pub(crate) struct DependencyOrder {
    prerequisites: Vec<usize>,
    dependents: Vec<Vec<usize>>,
    ready: BinaryHeap<Reverse<usize>>,
    remaining: usize,
    #[cfg(test)]
    released_edges: usize,
}

impl DependencyOrder {
    /// Lower indices have priority. Callers list signals before parameters,
    /// each in declaration order. Only names in this scope form graph edges.
    pub(super) fn new<'a>(
        declarations: impl IntoIterator<Item = (&'a str, &'a HashSet<String>)>,
    ) -> Self {
        let declarations: Vec<_> = declarations.into_iter().collect();
        let names: HashMap<_, _> = declarations
            .iter()
            .enumerate()
            .map(|(index, (name, _))| (*name, index))
            .collect();
        debug_assert_eq!(names.len(), declarations.len());
        Self::from_indices(declarations.iter().map(|(_, dependencies)| {
            dependencies
                .iter()
                .filter_map(|name| names.get(name.as_str()).copied())
        }))
    }

    pub(crate) fn from_indices(
        dependencies: impl ExactSizeIterator<Item = impl IntoIterator<Item = usize>>,
    ) -> Self {
        let len = dependencies.len();
        let mut prerequisites = vec![0; len];
        let mut dependents = vec![Vec::new(); len];
        for (index, inputs) in dependencies.enumerate() {
            for input in inputs {
                prerequisites[index] += 1;
                dependents[input].push(index);
            }
        }
        let ready = prerequisites
            .iter()
            .enumerate()
            .filter(|(_, count)| **count == 0)
            .map(|(index, _)| Reverse(index))
            .collect();
        Self {
            prerequisites,
            dependents,
            ready,
            remaining: len,
            #[cfg(test)]
            released_edges: 0,
        }
    }

    pub(super) fn is_complete(&self) -> bool {
        self.remaining == 0
    }

    pub(crate) fn pop_ready(&mut self) -> Option<usize> {
        self.ready.pop().map(|Reverse(index)| index)
    }

    pub(super) fn peek_ready(&self) -> Option<usize> {
        self.ready.peek().map(|Reverse(index)| *index)
    }

    /// Release dependencies only after the declaration's metadata was bound.
    /// A failed binding must retain its original diagnostic before cycle errors.
    pub(crate) fn complete(&mut self, index: usize) {
        self.remaining -= 1;
        for &dependent in &self.dependents[index] {
            #[cfg(test)]
            {
                self.released_edges += 1;
            }
            self.prerequisites[dependent] -= 1;
            if self.prerequisites[dependent] == 0 {
                self.ready.push(Reverse(dependent));
            }
        }
    }
}

#[cfg(test)]
#[path = "dependency_order/tests.rs"]
mod tests;
