//! Token-order indexes of the native arenas, built once per source file.
//!
//! Scope analyses select arena entries by token range. Visiting every entry of
//! the file for each scope makes a design shipped as one file quadratic, so
//! these indexes let a scope visit only the entries starting inside its own
//! ranges. Results keep arena order, so diagnostics are reported in the order
//! a whole-arena scan would report them.

use celox_sv_syntax::{Declarations, ExprId, TokenRange, TypeId};

/// Arena entries ordered by their first token.
#[derive(Debug)]
pub(crate) struct Starts<I = usize> {
    /// First token and arena position of each entry.
    sorted: Vec<(usize, usize)>,
    /// Retain arena order for queries covering the whole file.
    ids: Vec<I>,
}

impl<I: Copy> Starts<I> {
    pub(crate) fn new(entries: impl Iterator<Item = (I, TokenRange)>) -> Self {
        let (mut sorted, ids): (Vec<_>, Vec<_>) = entries
            .enumerate()
            .map(|(index, (id, tokens))| ((tokens.start, index), id))
            .unzip();
        sorted.sort_unstable();
        Self { sorted, ids }
    }

    /// The entries whose first token lies in one of `ranges`, in arena
    /// order. Every entry a range contains is among them.
    pub(crate) fn within(&self, ranges: &[TokenRange]) -> Vec<I> {
        if self.sorted.is_empty() {
            return Vec::new();
        }
        // An elaborated item usually has one contiguous range. Only a
        // selection of multiple ranges needs sorting and merging.
        let merged;
        let ranges = if ranges.windows(2).any(|pair| pair[0].end >= pair[1].start) {
            merged = merge(ranges);
            merged.as_slice()
        } else {
            ranges
        };
        if let [range] = ranges
            && range.start <= self.sorted[0].0
            && self.sorted.last().unwrap().0 <= range.end
        {
            return self.ids.clone();
        }
        // The ranges are disjoint and ordered. Most follow one another
        // closely, so only search for a start across a substantial gap.
        let mut entries = Vec::new();
        let mut rest = self.sorted.as_slice();
        for range in ranges {
            if rest.get(16).is_some_and(|&(at, _)| at < range.start) {
                let first = rest.partition_point(|&(at, _)| at < range.start);
                rest = &rest[first..];
            }
            while let Some((&(at, index), tail)) = rest.split_first() {
                if at > range.end {
                    break;
                }
                if at >= range.start {
                    entries.push(index);
                }
                rest = tail;
            }
        }
        // Each arena index appears at most once. A selection containing
        // every index between its extrema already has a contiguous slice
        // in arena order, even when child nodes precede their parents.
        if entries.len() > 4 {
            let mut first = usize::MAX;
            let mut last = 0;
            for &index in &entries {
                first = first.min(index);
                last = last.max(index);
            }
            if last - first + 1 == entries.len() {
                return self.ids[first..=last].to_vec();
            }
        }
        entries.sort_unstable();
        entries.into_iter().map(|index| self.ids[index]).collect()
    }
}

/// Token ranges whose union is that of `ranges`, without overlaps.
fn merge(ranges: &[TokenRange]) -> Vec<TokenRange> {
    let mut sorted = ranges.to_vec();
    sorted.sort_unstable_by_key(|range| range.start);
    merge_sorted(sorted)
}

fn merge_sorted(ranges: impl IntoIterator<Item = TokenRange>) -> Vec<TokenRange> {
    let mut merged = Vec::<TokenRange>::new();
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// Token ranges answering which of them contain a range or a token.
#[derive(Debug, Default)]
pub(crate) struct Ranges {
    /// Ranges ordered by start with their position in the input, each with
    /// the largest end up to it.
    sorted: Vec<(TokenRange, usize, usize)>,
}

impl Ranges {
    pub(crate) fn new(ranges: impl IntoIterator<Item = TokenRange>) -> Self {
        let mut ranges = ranges.into_iter().enumerate().collect::<Vec<_>>();
        ranges.sort_by_key(|(_, range)| range.start);
        let mut end = 0;
        Self {
            sorted: ranges
                .into_iter()
                .map(|(index, range)| {
                    end = end.max(range.end);
                    (range, index, end)
                })
                .collect(),
        }
    }

    /// Scope queries on first tokens can merge adjacent items once.
    /// Containment checks must still use the separate item bounds.
    pub(crate) fn union(&self) -> Vec<TokenRange> {
        merge_sorted(self.sorted.iter().map(|&(range, _, _)| range))
    }

    /// Whether there is no range.
    pub(crate) fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }

    /// Input positions of the ranges for which `keep` holds, in input order.
    fn matching(&self, start: usize, keep: impl Fn(TokenRange) -> bool) -> Vec<usize> {
        let count = self
            .sorted
            .partition_point(|(range, ..)| range.start <= start);
        let mut indexes = self.sorted[..count]
            .iter()
            .rev()
            .take_while(|(.., reach)| keep(TokenRange { start, end: *reach }))
            .filter(|(range, ..)| keep(*range))
            .map(|(_, index, _)| *index)
            .collect::<Vec<_>>();
        indexes.sort_unstable();
        indexes
    }

    /// Input positions of the ranges that contain `inner`.
    pub(crate) fn containing(&self, inner: TokenRange) -> Vec<usize> {
        self.matching(inner.start, |range| inner.end <= range.end)
    }

    /// Input positions of the ranges that have token `at` before their end.
    pub(crate) fn covering(&self, at: usize) -> Vec<usize> {
        self.matching(at, |range| at < range.end)
    }

    /// The largest end of the ranges starting at or before `start`.
    fn reach(&self, start: usize) -> Option<usize> {
        let count = self
            .sorted
            .partition_point(|(range, ..)| range.start <= start);
        count.checked_sub(1).map(|last| self.sorted[last].2)
    }

    /// Whether a range contains `inner`.
    pub(crate) fn contains(&self, inner: TokenRange) -> bool {
        self.reach(inner.start).is_some_and(|end| inner.end <= end)
    }

    /// Whether a range has token `at` before its end.
    pub(crate) fn covers(&self, at: usize) -> bool {
        self.reach(at).is_some_and(|end| at < end)
    }
}

/// The arenas analyses select from by token range.
#[derive(Debug)]
pub(crate) struct Spans {
    pub expressions: Starts<ExprId>,
    pub types: Starts<TypeId>,
    pub body_items: Starts,
    pub net_declarations: Starts,
    pub subroutines: Starts,
    /// Facts the scope validation derives from the whole file.
    pub validation: crate::ast::validation::Facts,
    /// Facts the import analysis derives from the whole file.
    pub imports: crate::ast::imports::Facts,
    /// The class declarations by their declared names.
    pub classes: crate::ast::ClassIndex,
    /// The `f.v` names of subroutines' static variables the file may use
    /// (see `procedural::static_references`).
    pub static_references: Vec<crate::ast::StaticReference>,
    /// What follows the name of each covergroup, for the analyses that walk
    /// the arenas themselves.
    pub covergroups: CovergroupInteriors,
    /// The covergroup declarations by where they are declared.
    pub covergroup_index: crate::ast::CovergroupIndex,
    /// The expressions and types of what the analysis binds of what follows
    /// the name of each covergroup: its formals and those of its sample
    /// method (IEEE 1800-2023 19.3, 19.8.1), which the scope that declares
    /// it binds, and the coverpoint expressions, guards and types, the
    /// option values and the bin operands, which are bound with the
    /// subroutines of the type (see `crate::ast::CovergroupBound`). Their
    /// names resolve in the scope that declares the covergroup, after its
    /// formals. `expressions` and `types` have none of them.
    pub covergroup_bound: (Starts<ExprId>, Starts<TypeId>),
    /// The names of the coverage database tasks (IEEE 1800-2023 19.9) the
    /// file calls, in arena order, each with which of
    /// `crate::ast::COVERAGE_DATABASE_TASKS` it is.
    pub coverage_database_tasks: Vec<(TokenRange, usize)>,
    pub(super) text: SourceText,
}

/// The expanded token text of a file, which identifies its source across
/// trees. Its hash is computed once, so lookups by it do not rehash the file.
#[derive(Clone, Debug)]
pub(crate) struct SourceText {
    // Timescale scopes are indexed by token number. The same source
    // bytes with omitted trivia have different scope positions.
    compact: bool,
    hash: u64,
    text: std::sync::Arc<str>,
}

impl SourceText {
    pub(super) fn new(native: &Declarations) -> Self {
        use std::hash::{Hash, Hasher};
        let text = native.contiguous_text().cloned().unwrap_or_else(|| {
            native
                .tokens
                .iter()
                .map(|token| token.text.as_str())
                .collect::<String>()
                .into()
        });
        let mut hasher = fxhash::FxHasher::default();
        let compact = native.contiguous_text().is_some();
        compact.hash(&mut hasher);
        text.hash(&mut hasher);
        Self {
            compact,
            hash: hasher.finish(),
            text,
        }
    }
}

impl PartialEq for SourceText {
    fn eq(&self, other: &Self) -> bool {
        self.compact == other.compact
            && (std::sync::Arc::ptr_eq(&self.text, &other.text)
                || (self.hash == other.hash && self.text == other.text))
    }
}

impl Eq for SourceText {}

impl std::hash::Hash for SourceText {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

/// What follows the name of each covergroup of a file: its formals, its
/// event, its coverpoint expressions, guards and option values and its
/// bins. These name the formals, `item`, the cross items and
/// `CrossQueueType` (IEEE 1800-2023 19.3, 19.5.1.1, 19.6.1), which the scope
/// that declares the covergroup cannot bind, so its analyses of the
/// expressions and types in its token ranges select none of them.
#[derive(Debug)]
pub(crate) struct CovergroupInteriors(Option<Ranges>);

impl CovergroupInteriors {
    fn new(native: &Declarations) -> Self {
        // A file without covergroups pays nothing.
        Self((!native.covergroups.is_empty()).then(|| {
            Ranges::new(native.covergroups.iter().map(|covergroup| TokenRange {
                start: covergroup.header.end,
                end: covergroup.tokens.end,
            }))
        }))
    }

    /// Whether the node of `tokens` follows the name of a covergroup that
    /// contains it.
    pub(crate) fn contain(&self, tokens: TokenRange) -> bool {
        self.0
            .as_ref()
            .is_some_and(|interiors| interiors.covers(tokens.start))
    }
}

impl Spans {
    pub(super) fn new(native: &Declarations) -> Self {
        let indexed =
            |tokens: &mut dyn Iterator<Item = TokenRange>| Starts::new(tokens.enumerate());
        let covergroups = CovergroupInteriors::new(native);
        Self {
            expressions: Starts::new(
                native
                    .expression_nodes()
                    .map(|(id, node)| (id, node.tokens))
                    .filter(|(_, tokens)| !covergroups.contain(*tokens)),
            ),
            types: Starts::new(
                native
                    .type_nodes()
                    .map(|(id, node)| (id, node.tokens))
                    .filter(|(_, tokens)| !covergroups.contain(*tokens)),
            ),
            body_items: indexed(&mut native.body_items.iter().map(|node| node.tokens)),
            net_declarations: indexed(&mut native.net_declarations.iter().map(|node| node.tokens)),
            subroutines: indexed(&mut native.subroutines.iter().map(|node| node.tokens)),
            // The facts are derived from the arenas when they are built, as
            // every analysis of the file reads them.
            validation: crate::ast::validation::Facts::new(native, &covergroups),
            imports: crate::ast::imports::Facts::new(native),
            classes: crate::ast::ClassIndex::new(native),
            static_references: crate::ast::static_reference_candidates(native),
            covergroup_index: crate::ast::CovergroupIndex::new(native),
            covergroup_bound: {
                // A file without covergroups pays nothing.
                let formals = Ranges::new(
                    native
                        .covergroups
                        .iter()
                        .flat_map(crate::ast::covergroup_formal_ports)
                        .map(|port| port.tokens)
                        .chain(native.covergroups.iter().flat_map(|covergroup| {
                            crate::ast::CovergroupBound::of(native, covergroup).ranges(native)
                        })),
                );
                if formals.is_empty() {
                    (
                        Starts::new(std::iter::empty()),
                        Starts::new(std::iter::empty()),
                    )
                } else {
                    (
                        Starts::new(
                            native
                                .expression_nodes()
                                .map(|(id, node)| (id, node.tokens))
                                .filter(|(_, tokens)| formals.covers(tokens.start)),
                        ),
                        Starts::new(
                            native
                                .type_nodes()
                                .map(|(id, node)| (id, node.tokens))
                                .filter(|(_, tokens)| formals.covers(tokens.start)),
                        ),
                    )
                }
            },
            coverage_database_tasks: native
                .expression_nodes()
                .filter_map(|(_, node)| match &node.kind {
                    celox_sv_syntax::ExprKind::Name(name) if name.spelling.starts_with('$') => {
                        crate::ast::COVERAGE_DATABASE_TASKS
                            .iter()
                            .position(|task| *task == name.spelling)
                            .map(|task| (node.tokens, task))
                    }
                    _ => None,
                })
                .collect(),
            covergroups,
            text: SourceText::new(native),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: usize, end: usize) -> TokenRange {
        TokenRange { start, end }
    }

    /// Ranges of every length over a short token sequence, overlapping,
    /// nested, empty and repeated.
    fn all_ranges() -> Vec<TokenRange> {
        (0..8)
            .flat_map(|start| (start..8).map(move |end| range(start, end)))
            .collect()
    }

    #[test]
    fn selections_match_whole_arena_scans() {
        let entries = all_ranges();
        let starts = Starts::new(entries.iter().copied().enumerate());
        let ranges = Ranges::new(entries.iter().copied());
        for scope in entries
            .iter()
            .flat_map(|a| entries.iter().map(move |b| [*a, *b]))
        {
            let contained = (0..entries.len())
                .filter(|index| {
                    scope.iter().any(|outer| {
                        outer.start <= entries[*index].start && entries[*index].end <= outer.end
                    })
                })
                .collect::<Vec<_>>();
            let within = starts.within(&scope);
            assert_eq!(within, starts.within(&Ranges::new(scope).union()));
            assert!(within.is_sorted(), "{scope:?}");
            assert!(
                contained.iter().all(|index| within.contains(index)),
                "{scope:?}"
            );
            assert!(
                within.iter().all(|index| scope
                    .iter()
                    .any(|outer| outer.start <= entries[*index].start
                        && entries[*index].start <= outer.end)),
                "{scope:?}"
            );
        }
        for inner in all_ranges() {
            let containing = (0..entries.len())
                .filter(|index| {
                    entries[*index].start <= inner.start && inner.end <= entries[*index].end
                })
                .collect::<Vec<_>>();
            assert_eq!(ranges.containing(inner), containing, "{inner:?}");
            assert_eq!(ranges.contains(inner), !containing.is_empty(), "{inner:?}");
        }
        for at in 0..9 {
            let covering = (0..entries.len())
                .filter(|index| entries[*index].start <= at && at < entries[*index].end)
                .collect::<Vec<_>>();
            assert_eq!(ranges.covering(at), covering, "{at}");
            assert_eq!(ranges.covers(at), !covering.is_empty(), "{at}");
        }
    }

    #[test]
    fn single_range_keeps_arena_order_and_boundary_entries() {
        let entries = [range(5, 7), range(1, 3), range(3, 4), range(0, 1)];
        let starts = Starts::new(entries.into_iter().enumerate());
        assert_eq!(starts.within(&[range(1, 5)]), vec![0, 1, 2]);
    }

    #[test]
    fn sparse_and_contiguous_ranges_match_an_arena_scan() {
        // Ordered runs, nested entries with the same start, and gaps
        // longer than the short scan. The arena order differs from both
        // token order and the order of the selected ranges.
        let entries = (0..512)
            .map(|i| {
                let start = i / 16 * 64 + (15 - i % 16) / 2;
                range(start, start + 1)
            })
            .collect::<Vec<_>>();
        let starts = Starts::new(entries.iter().copied().enumerate());
        for selection in [
            vec![range(256, 320), range(320, 511)],
            vec![range(800, 902), range(64, 65), range(899, 974)],
            vec![
                range(17, 19),
                range(129, 130),
                range(447, 449),
                range(900, 900),
            ],
        ] {
            let expected = entries
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| {
                    selection
                        .iter()
                        .any(|r| (r.start..=r.end).contains(&entry.start))
                        .then_some(i)
                })
                .collect::<Vec<_>>();
            assert_eq!(starts.within(&selection), expected, "{selection:?}");
        }
    }

    #[test]
    fn ranges_without_entries_select_nothing() {
        let ranges = Ranges::default();
        assert!(!ranges.contains(range(0, 0)));
        assert!(!ranges.covers(0));
        assert!(
            Starts::<usize>::new(std::iter::empty())
                .within(&[range(0, 9)])
                .is_empty()
        );
    }
}
