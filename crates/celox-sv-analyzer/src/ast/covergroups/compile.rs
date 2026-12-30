//! What the items of a covergroup declaration are to the analysis (IEEE
//! 1800-2023 19.5, 19.7): which of them it compiles into the descriptor of
//! the type and the subroutines (see `procedural::covergroup_subroutines`),
//! which it rejects where the type is used, and which the standard makes
//! illegal.
//!
//! Everything here reads the declaration alone. What needs the names of the
//! scope, the types of the coverpoints and the values of the bins, is found
//! when the subroutines are made.

use super::*;
use celox_heap::coverage::{OptionId, TypeOptionId};
use celox_sv_syntax::{
    Bins, BinsArray, BinsKind, BinsValue, CoverageItem, CoverageOption, CoverageRange,
    CoverageRangeKind, CovergroupDeclaration, CovergroupKind, Coverpoint, CoverpointItem, Cross,
    CrossBins, CrossItem, ExprId, ExprKind, MatchCount, SelectId, SelectKind, TokenRange,
    TransitionRepeatKind, TransitionSet, TypeId,
};

fn invalid(text: impl Into<String>) -> AnalyzerError {
    AnalyzerError::InvalidCovergroup(text.into())
}

/// Which of a covergroup, a coverpoint and a cross has an option member
/// (IEEE 1800-2023 19.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ast) enum Level {
    Covergroup,
    Coverpoint,
    Cross,
}

impl Level {
    fn noun(self) -> &'static str {
        match self {
            Self::Covergroup => "a covergroup",
            Self::Coverpoint => "a coverpoint",
            Self::Cross => "a cross",
        }
    }
}

/// The type of an option member (19.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ast) enum OptionType {
    Int,
    Bit,
    Text,
    Real,
}

/// A member of `option` or `type_option` as the heap keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ast) enum Member {
    Option(OptionId),
    Type(TypeOptionId),
    /// `type_option.strobe`, which the heap does not keep: it has no effect
    /// on a type without a clocking event (19.3), and a type with one that
    /// sets it is rejected.
    Strobe,
}

/// A member of `option` (Table 19-1): its name, whether a covergroup, a
/// coverpoint and a cross have it (19.10), what it is to the heap, and
/// whether it "can only be set in the covergroup definition" (19.7).
#[allow(clippy::type_complexity)]
const OPTIONS: [(&str, [bool; 3], (OptionId, OptionType), bool); 11] = [
    (
        "name",
        [true, false, false],
        (OptionId::Name, OptionType::Text),
        false,
    ),
    (
        "weight",
        [true, true, true],
        (OptionId::Weight, OptionType::Int),
        false,
    ),
    (
        "goal",
        [true, true, true],
        (OptionId::Goal, OptionType::Int),
        false,
    ),
    (
        "comment",
        [true, true, true],
        (OptionId::Comment, OptionType::Text),
        false,
    ),
    (
        "at_least",
        [true, true, true],
        (OptionId::AtLeast, OptionType::Int),
        false,
    ),
    (
        "auto_bin_max",
        [true, true, false],
        (OptionId::AutoBinMax, OptionType::Int),
        true,
    ),
    (
        "cross_num_print_missing",
        [true, false, true],
        (OptionId::CrossNumPrintMissing, OptionType::Int),
        false,
    ),
    (
        "cross_retain_auto_bins",
        [true, false, true],
        (OptionId::CrossRetainAutoBins, OptionType::Bit),
        true,
    ),
    (
        "detect_overlap",
        [true, true, false],
        (OptionId::DetectOverlap, OptionType::Bit),
        true,
    ),
    (
        "per_instance",
        [true, false, false],
        (OptionId::PerInstance, OptionType::Bit),
        true,
    ),
    (
        "get_inst_coverage",
        [true, false, false],
        (OptionId::GetInstCoverage, OptionType::Bit),
        true,
    ),
];

/// A member of `type_option` (Table 19-3): its name, whether a covergroup,
/// a coverpoint and a cross have it (19.10), what it is to the heap if the
/// analysis supports it, and whether it "can only be set in the covergroup
/// definition" (19.7.1).
#[allow(clippy::type_complexity)]
const TYPE_OPTIONS: [(&str, [bool; 3], Option<(Member, OptionType)>, bool); 7] = [
    (
        "weight",
        [true, true, true],
        Some((Member::Type(TypeOptionId::Weight), OptionType::Int)),
        false,
    ),
    (
        "goal",
        [true, true, true],
        Some((Member::Type(TypeOptionId::Goal), OptionType::Int)),
        false,
    ),
    (
        "comment",
        [true, true, true],
        Some((Member::Type(TypeOptionId::Comment), OptionType::Text)),
        false,
    ),
    (
        "strobe",
        [true, false, false],
        Some((Member::Strobe, OptionType::Bit)),
        true,
    ),
    (
        "merge_instances",
        [true, false, false],
        Some((Member::Type(TypeOptionId::MergeInstances), OptionType::Bit)),
        false,
    ),
    (
        "distribute_first",
        [true, false, false],
        Some((Member::Type(TypeOptionId::DistributeFirst), OptionType::Bit)),
        false,
    ),
    (
        "real_interval",
        [true, true, false],
        Some((Member::Type(TypeOptionId::RealInterval), OptionType::Real)),
        true,
    ),
];

/// Member `member` of `type_option` if `type_option`, else of `option`, at
/// `level` of covergroup `display`, which the definition assigns if
/// `defined`, else a procedure uses: what it is to the heap and whether it
/// can be set only in the definition. An error is a member that does not
/// exist or that the level has not (19.10); `Ok(Err(_))` is the rejection
/// of a member the analysis does not support.
#[allow(clippy::type_complexity)]
fn lookup(
    type_option: bool,
    member: &str,
    level: Level,
    display: &str,
    defined: bool,
) -> Converted<Result<((Member, OptionType), bool), AnalyzerError>> {
    let structure = if type_option { "type_option" } else { "option" };
    let found = if type_option {
        TYPE_OPTIONS
            .iter()
            .find(|(name, ..)| *name == member)
            .map(|&(_, levels, compiled, definition)| (levels, compiled, definition))
    } else {
        OPTIONS.iter().find(|(name, ..)| *name == member).map(
            |&(_, levels, (id, kind), definition)| {
                (levels, Some((Member::Option(id), kind)), definition)
            },
        )
    };
    let Some((levels, compiled, definition)) = found else {
        return Err(invalid(if defined {
            format!(
                "`{structure}` has no member `{member}`, which covergroup `{display}` assigns (IEEE 1800-2023 19.10)"
            )
        } else {
            format!(
                "`{structure}` of covergroup `{display}` has no member `{member}` (IEEE 1800-2023 19.10)"
            )
        }));
    };
    let has = levels[match level {
        Level::Covergroup => 0,
        Level::Coverpoint => 1,
        Level::Cross => 2,
    }];
    if !has {
        return Err(invalid(format!(
            "`{structure}.{member}` is {} {} of covergroup `{display}`, which has no such member (IEEE 1800-2023 19.10)",
            if defined { "assigned in" } else { "used on" },
            level.noun()
        )));
    }
    Ok(match compiled {
        Some(compiled) => Ok((compiled, definition)),
        None => Err(unsupported(format!(
            "covergroup {structure}.{member} (IEEE 1800-2023 19.7.1)"
        ))),
    })
}

/// What the definition-level assignment `option` at `level` compiles to:
/// the member of the heap and its type. An error is what the standard
/// excludes, a member that does not exist or that the level has not
/// (19.7, 19.10); `Ok(Err(_))` is the rejection of a member that the
/// analysis does not support.
pub(in crate::ast) fn option_member(
    option: &CoverageOption,
    level: Level,
    display: &str,
) -> Converted<Result<(Member, OptionType), AnalyzerError>> {
    let member = instances::normalize_identifier(&option.member.spelling);
    Ok(lookup(option.type_option, &member, level, display, true)?.map(|(compiled, _)| compiled))
}

/// What a use of member `member` of `type_option` if `type_option`, else of
/// `option`, of `level` of covergroup `display` in a procedure is: a write
/// if `write` (19.7, 19.7.1). The members that "can only be set in the
/// covergroup definition" are errors to write; `Ok(Err(_))` is the
/// rejection of what the analysis does not support, a member the heap does
/// not keep.
pub(in crate::ast) fn procedural_member(
    type_option: bool,
    member: &str,
    level: Level,
    display: &str,
    write: bool,
) -> Converted<Result<(Member, OptionType), AnalyzerError>> {
    let structure = if type_option { "type_option" } else { "option" };
    let found = lookup(type_option, member, level, display, false)?;
    let definition = match &found {
        Ok((_, definition)) => *definition,
        // `real_interval` can be set only in the definition, as `strobe`.
        Err(_) => true,
    };
    if write && definition {
        return Err(invalid(format!(
            "`{structure}.{member}` of {} of covergroup `{display}` is assigned in a procedure: it can be set only in the covergroup definition (IEEE 1800-2023 {})",
            level.noun(),
            if type_option { "19.7.1" } else { "19.7" }
        )));
    }
    Ok(match found {
        Ok((compiled, _)) => Ok(compiled),
        _ => Err(unsupported(format!(
            "covergroup {structure}.{member} read in a procedure (IEEE 1800-2023 19.7.1)"
        ))),
    })
}

/// The name of coverpoint `coverpoint`, item `item` of its covergroup, and
/// whether the analysis made it up: the label, else the variable the
/// coverpoint is of, else a name that only reports show (19.5).
pub(in crate::ast) fn point_name(
    native: &Declarations,
    coverpoint: &Coverpoint,
    item: usize,
) -> (String, bool) {
    if let Some(label) = &coverpoint.label {
        return (instances::normalize_identifier(&label.spelling), false);
    }
    match &native
        .expression(expression_binding::ungroup(coverpoint.expression, native))
        .kind
    {
        ExprKind::Name(name) => (instances::normalize_identifier(&name.spelling), false),
        _ => (format!("$point{item}"), true),
    }
}

/// The crosses of `declaration` in declaration order.
pub(in crate::ast) fn crosses(declaration: &CovergroupDeclaration) -> impl Iterator<Item = &Cross> {
    declaration.items.iter().filter_map(|item| match item {
        CoverageItem::Cross(cross) => Some(cross),
        _ => None,
    })
}

/// The identifier cross item `item` spells (19.6).
pub(in crate::ast) fn cross_item_name(native: &Declarations, item: ExprId) -> String {
    match &native.expression(item).kind {
        ExprKind::Name(name) => instances::normalize_identifier(&name.spelling),
        // The parser makes a name of each.
        _ => String::new(),
    }
}

/// The name of cross `cross`, the `position`-th of its covergroup from 1:
/// its label, else one that only reports show, as an unlabelled coverpoint
/// of an expression has (19.5, 19.6).
pub(in crate::ast) fn cross_name(cross: &Cross, position: usize) -> String {
    match &cross.label {
        Some(label) => instances::normalize_identifier(&label.spelling),
        None => format!("$cross{position}"),
    }
}

/// The coverpoints of a covergroup as the analysis numbers them, and what
/// each cross crosses (19.6): the coverpoints it declares, in declaration
/// order, then a coverpoint for each variable that a cross crosses and
/// that is no coverpoint, "as if it had been created by the statement
/// `coverpoint V;`", once for each variable, in the order the crosses
/// first name them. Item `k + 1` of the type is coverpoint `k`; the crosses
/// follow them.
pub(in crate::ast) struct Layout<'x> {
    pub declared: Vec<&'x Coverpoint>,
    /// Index into `declaration.items` of each declared coverpoint.
    pub declared_item_indices: Vec<usize>,
    /// The variable of each implicit coverpoint, which is its name, with the
    /// cross item that first names it.
    pub implicit: Vec<(String, ExprId)>,
    /// Index into `declaration.items` of the cross that introduced each implicit coverpoint.
    pub implicit_item_indices: Vec<usize>,
    /// The names of the coverpoints, declared and implicit: those that
    /// reports alone show are `None` (19.5).
    pub names: Vec<Option<String>>,
    /// The crosses with the coverpoints of their items, by index.
    pub crosses: Vec<(&'x Cross, Vec<u32>)>,
    /// Index into `declaration.items` of each cross.
    pub cross_item_indices: Vec<usize>,
    /// Overridden base coverpoints kept only for surviving base crosses (19.4.1).
    pub hidden_points: Vec<usize>,
    /// Per-cross coverpoint bindings inherited from earlier declarations in a
    /// `covergroup extends` chain (19.4.1): maps each referenced coverpoint
    /// name to the exact declared coverpoint index it bound to when declared.
    pub cross_bindings: Vec<std::collections::BTreeMap<String, usize>>,
}

impl<'x> Layout<'x> {
    pub(in crate::ast) fn of(
        native: &Declarations,
        declaration: &'x CovergroupDeclaration,
    ) -> Self {
        Self::of_with_hidden(native, declaration, &[], &[])
    }

    pub(in crate::ast) fn of_with_hidden(
        native: &Declarations,
        declaration: &'x CovergroupDeclaration,
        hidden_points: &[usize],
        cross_bindings: &[std::collections::BTreeMap<String, usize>],
    ) -> Self {
        let mut declared = Vec::new();
        let mut declared_item_indices = Vec::new();
        for (item_idx, item) in declaration.items.iter().enumerate() {
            if let CoverageItem::Coverpoint(cp) = item {
                declared.push(cp);
                declared_item_indices.push(item_idx);
            }
        }
        let mut names: Vec<Option<String>> = declared
            .iter()
            .enumerate()
            .map(|(index, coverpoint)| {
                let (name, generated) = point_name(native, coverpoint, index + 1);
                (!generated).then_some(name)
            })
            .collect();
        let mut implicit = Vec::new();
        let mut implicit_item_indices = Vec::new();
        let mut crossed = Vec::new();
        let mut cross_item_indices = Vec::new();
        let mut cross_idx = 0usize;
        for (decl_item_idx, decl_item) in declaration.items.iter().enumerate() {
            let CoverageItem::Cross(cross) = decl_item else {
                continue;
            };
            let mut points = Vec::new();
            let bound = cross_bindings.get(cross_idx);
            for &item in &cross.items {
                let name = cross_item_name(native, item);
                let found = bound
                    .and_then(|map| map.get(name.as_str()).copied())
                    .or_else(|| {
                        names.iter().enumerate().rev().find_map(|(i, known)| {
                            (!hidden_points.contains(&i) && known.as_deref() == Some(name.as_str()))
                                .then_some(i)
                        })
                    });
                let index = match found {
                    Some(index) => index,
                    None => {
                        names.push(Some(name.clone()));
                        implicit.push((name, item));
                        implicit_item_indices.push(decl_item_idx);
                        names.len() - 1
                    }
                };
                points.push(index as u32);
            }
            crossed.push((cross, points));
            cross_item_indices.push(decl_item_idx);
            cross_idx += 1;
        }
        Self {
            declared,
            declared_item_indices,
            implicit,
            implicit_item_indices,
            names,
            crosses: crossed,
            cross_item_indices,
            hidden_points: hidden_points.to_vec(),
            cross_bindings: cross_bindings.to_vec(),
        }
    }

    /// The index of the coverpoint named `name` as seen by cross `cross_idx`.
    pub(in crate::ast) fn point_for_cross(&self, name: &str, cross_idx: usize) -> Option<usize> {
        self.cross_bindings
            .get(cross_idx)
            .and_then(|map| map.get(name).copied())
            .or_else(|| {
                self.names.iter().enumerate().rev().find_map(|(i, known)| {
                    (!self.hidden_points.contains(&i) && known.as_deref() == Some(name))
                        .then_some(i)
                })
            })
    }
}

/// A select expression of a cross bin (19.6.1) without its parentheses,
/// with the chains of `&&` and of `||` each as one node, as
/// `celox_heap::coverage::Select` has them.
pub(in crate::ast) enum SelectTree<'x> {
    /// A `binsof` condition, or a cross identifier or cross set expression.
    Leaf(&'x SelectKind),
    Not(Box<SelectTree<'x>>),
    And(Vec<SelectTree<'x>>),
    Or(Vec<SelectTree<'x>>),
    With {
        select: Box<SelectTree<'x>>,
        with: ExprId,
        matches: Option<&'x MatchCount>,
    },
}

/// The select expression `id` as a [`SelectTree`]. An error is what the
/// analysis does not support: nesting deeper than
/// `celox_heap::coverage::MAX_SELECT_DEPTH`.
pub(in crate::ast) fn select_tree(
    native: &Declarations,
    id: SelectId,
) -> Result<SelectTree<'_>, AnalyzerError> {
    select_node(native, id, 0)
}

fn select_node(
    native: &Declarations,
    mut id: SelectId,
    depth: usize,
) -> Result<SelectTree<'_>, AnalyzerError> {
    // Parentheses group and mean nothing else.
    while let SelectKind::Group(inner) = &native.coverage_select(id).kind {
        id = *inner;
    }
    let kind = &native.coverage_select(id).kind;
    let too_deep = || {
        unsupported(format!(
            "covergroup cross selection nested deeper than {} (IEEE 1800-2023 19.6.1)",
            celox_heap::coverage::MAX_SELECT_DEPTH
        ))
    };
    let and = match kind {
        SelectKind::And { .. } => true,
        SelectKind::Or { .. } => false,
        SelectKind::Not(inner) => {
            if depth >= celox_heap::coverage::MAX_SELECT_DEPTH {
                return Err(too_deep());
            }
            return Ok(SelectTree::Not(Box::new(select_node(
                native,
                *inner,
                depth + 1,
            )?)));
        }
        SelectKind::With {
            select,
            with,
            matches,
        } => {
            if depth >= celox_heap::coverage::MAX_SELECT_DEPTH {
                return Err(too_deep());
            }
            return Ok(SelectTree::With {
                select: Box::new(select_node(native, *select, depth + 1)?),
                with: *with,
                matches: matches.as_ref(),
            });
        }
        _ => return Ok(SelectTree::Leaf(kind)),
    };
    if depth >= celox_heap::coverage::MAX_SELECT_DEPTH {
        return Err(too_deep());
    }
    // The operands of the chain, the leftmost first.
    let mut operands = Vec::new();
    let mut pending = vec![id];
    while let Some(mut next) = pending.pop() {
        while let SelectKind::Group(inner) = &native.coverage_select(next).kind {
            next = *inner;
        }
        match &native.coverage_select(next).kind {
            SelectKind::And { left, right } if and => pending.extend([*right, *left]),
            SelectKind::Or { left, right } if !and => pending.extend([*right, *left]),
            _ => operands.push(select_node(native, next, depth + 1)?),
        }
    }
    Ok(if and {
        SelectTree::And(operands)
    } else {
        SelectTree::Or(operands)
    })
}

/// The name `item` that a `with` expression gives the value it is asked
/// about (IEEE 1800-2023 19.5.1.1).
pub(in crate::ast) const ITEM: &str = "item";

/// The `with` expression of bin declaration `bins`, if it has one
/// (19.5.1.1).
pub(in crate::ast) fn filter(bins: &Bins) -> Option<ExprId> {
    match &bins.value {
        BinsValue::Ranges { with, .. } => *with,
        BinsValue::CoverpointWith { with, .. } => Some(*with),
        _ => None,
    }
}

/// The expressions of bin declaration `bins` that a construction evaluates
/// (19.5.1, 19.5.1.1, 19.5.1.2): the size of the array, the values and
/// bounds of the range list, the `with` expression and the set expression.
/// The guard of the bin is none of them: a sample evaluates it.
pub(in crate::ast) fn construction_operands(bins: &Bins) -> Vec<ExprId> {
    let mut operands = Vec::new();
    if let Some(BinsArray::Sized(size)) = &bins.array {
        operands.push(*size);
    }
    match &bins.value {
        BinsValue::Ranges { ranges, with } => {
            operands.extend(range_operands(ranges));
            operands.extend(with);
        }
        BinsValue::CoverpointWith { with, .. } => operands.push(*with),
        BinsValue::Set(set) => operands.push(*set),
        // The values of the steps and the counts of their repetitions
        // (19.5.2).
        BinsValue::Transitions(sets) => {
            for step in sets.iter().flat_map(|set| &set.steps) {
                operands.extend(range_operands(&step.ranges));
                if let Some(repeat) = &step.repeat {
                    operands.push(repeat.low);
                    operands.extend(repeat.high);
                }
            }
        }
        BinsValue::DefaultSequence | BinsValue::Default => {}
    }
    operands
}

/// The operands of the elements of a range list (19.5.1, 19.6.1).
pub(in crate::ast) fn range_operands(ranges: &[CoverageRange]) -> Vec<ExprId> {
    let mut operands = Vec::new();
    for range in ranges {
        match &range.kind {
            CoverageRangeKind::Value(value) => operands.push(*value),
            CoverageRangeKind::Range { low, high } => operands.extend(low.iter().chain(high)),
            CoverageRangeKind::Tolerance {
                center, tolerance, ..
            } => operands.extend([*center, *tolerance]),
        }
    }
    operands
}

/// The operands of select expression `select` (19.6.1, 19.6.1.2, 19.6.1.4)
/// that a construction evaluates: `(operands, with_filters)`, where
/// `with_filters` are the `with (...)` expressions in which crossed coverpoint
/// names shadow outer names.
fn select_operands(
    native: &Declarations,
    select: SelectId,
    own_label: Option<&str>,
) -> (Vec<ExprId>, Vec<ExprId>) {
    let mut operands = Vec::new();
    let mut withs = Vec::new();
    let mut pending = vec![select];
    while let Some(id) = pending.pop() {
        match &native.coverage_select(id).kind {
            SelectKind::Binsof {
                intersect: Some(ranges),
                ..
            } => operands.extend(range_operands(ranges)),
            SelectKind::Binsof { .. } => {}
            SelectKind::Expression { value, matches } => {
                if let Some(MatchCount::Value(v)) = matches {
                    operands.push(*v);
                }
                let is_own_cross = matches!(
                    &native.expression(*value).kind,
                    ExprKind::Name(name)
                        if own_label == Some(instances::normalize_identifier(&name.spelling).as_str())
                );
                if !is_own_cross {
                    operands.push(*value);
                }
            }
            SelectKind::And { left, right } | SelectKind::Or { left, right } => {
                pending.extend([*left, *right]);
            }
            SelectKind::Group(inner) | SelectKind::Not(inner) => pending.push(*inner),
            SelectKind::With {
                select,
                with,
                matches,
            } => {
                pending.push(*select);
                withs.push(*with);
                if let Some(MatchCount::Value(v)) = matches {
                    operands.push(*v);
                }
            }
        }
    }
    (operands, withs)
}

/// The expressions and the types after the header of `declaration` that the
/// analysis binds: the coverpoint expressions with their guards and types,
/// which a sample evaluates, and the option values and bin operands, which
/// a construction evaluates.
#[derive(Debug, Default)]
pub(crate) struct Bound {
    /// Evaluated at each sample: these read the arguments of the covergroup
    /// and of its sample method (19.8.1).
    pub sampled: Vec<ExprId>,
    /// Evaluated at `new`: these read the arguments of the covergroup.
    pub constructed: Vec<ExprId>,
    /// Those of `constructed` that are the `with` expressions of coverpoint
    /// bins (19.5.1.1), in which `item` names the value the filter is asked
    /// about and nothing of the scope.
    pub filters: Vec<ExprId>,
    /// Cross `with` expressions with the crossed coverpoint names that shadow
    /// outer names inside them (19.6.1.2).
    pub cross_filters: Vec<(ExprId, Vec<String>)>,
    pub types: Vec<TypeId>,
}

impl Bound {
    pub(crate) fn of(native: &Declarations, declaration: &CovergroupDeclaration) -> Self {
        let mut bound = Self::default();
        // The variables of the implicit coverpoints (19.6).
        let layout = Layout::of(native, declaration);
        bound
            .sampled
            .extend(layout.implicit.iter().map(|(_, item)| *item));
        let mut crossed = 0usize;
        for item in &declaration.items {
            match item {
                CoverageItem::Option(option) => bound.constructed.push(option.value),
                CoverageItem::Coverpoint(coverpoint) => {
                    bound.sampled.push(coverpoint.expression);
                    bound.sampled.extend(coverpoint.iff);
                    bound.types.extend(coverpoint.data_type);
                    for item in &coverpoint.items {
                        match item {
                            CoverpointItem::Option(option) => bound.constructed.push(option.value),
                            CoverpointItem::Bins(bins) => {
                                bound.constructed.extend(construction_operands(bins));
                                bound.filters.extend(filter(bins));
                                bound.sampled.extend(bins.iff);
                            }
                        }
                    }
                }
                CoverageItem::Cross(cross) => {
                    let point_names: Vec<String> = layout.crosses[crossed]
                        .1
                        .iter()
                        .filter_map(|&pt| layout.names[pt as usize].clone())
                        .collect();
                    crossed += 1;
                    let own = cross
                        .label
                        .as_ref()
                        .map(|label| instances::normalize_identifier(&label.spelling));
                    bound.sampled.extend(cross.iff);
                    for item in &cross.body_items {
                        match item {
                            CrossItem::Option(option) => bound.constructed.push(option.value),
                            CrossItem::Bins(bins) => {
                                bound.sampled.extend(bins.iff);
                                let (operands, withs) =
                                    select_operands(native, bins.select, own.as_deref());
                                bound.constructed.extend(operands);
                                for with in withs {
                                    bound.constructed.push(with);
                                    bound.cross_filters.push((with, point_names.clone()));
                                }
                            }
                            CrossItem::Function(_) => {}
                        }
                    }
                }
            }
        }
        bound
    }

    /// Whether the expression at `tokens` is `name` as a local value in a
    /// `with` expression: `item` in a coverpoint `with` (19.5.1.1) or a
    /// crossed coverpoint name in a cross `with` (19.6.1.2).
    pub(crate) fn names_item(&self, native: &Declarations, name: &str, tokens: TokenRange) -> bool {
        (name == ITEM
            && self.filters.iter().any(|filter| {
                let filter = native.expression(*filter).tokens;
                filter.start <= tokens.start && tokens.start < filter.end
            }))
            || self.cross_filters.iter().any(|(filter, names)| {
                let filter = native.expression(*filter).tokens;
                filter.start <= tokens.start
                    && tokens.start < filter.end
                    && names.iter().any(|known| known == name)
            })
    }

    /// The token ranges of the expressions and types.
    pub(crate) fn ranges(&self, native: &Declarations) -> Vec<TokenRange> {
        self.sampled
            .iter()
            .chain(&self.constructed)
            .map(|id| native.expression(*id).tokens)
            .chain(self.types.iter().map(|id| native.data_type(*id).tokens))
            .collect()
    }
}

/// The names expression `root` uses as variables, each with its node: every
/// name in it but the function a call names, the key of an assignment
/// pattern item and the scope of `scope::name`.
pub(in crate::ast) fn variable_names(native: &Declarations, root: ExprId) -> Vec<(String, ExprId)> {
    let mut names = Vec::new();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let kind = &native.expression(id).kind;
        // The nodes of this one that name no variable.
        let mut skipped: Vec<ExprId> = Vec::new();
        match kind {
            ExprKind::Name(name) => {
                names.push((instances::normalize_identifier(&name.spelling), id));
            }
            ExprKind::Call { expression, .. } | ExprKind::Parameterized { expression, .. } => {
                skipped.push(*expression);
            }
            ExprKind::Member {
                expression,
                separator,
                ..
            } if separator == "::" => skipped.push(*expression),
            ExprKind::Pattern { target, items } => {
                skipped.extend(*target);
                skipped.extend(items.iter().filter_map(|item| item.key));
            }
            _ => {}
        }
        kind.map_expressions(|child| {
            if !skipped.contains(&child)
                || !matches!(native.expression(child).kind, ExprKind::Name(_))
            {
                pending.push(child);
            }
            child
        });
    }
    names
}

/// Merge an extended embedded covergroup declaration `ext` onto its base
/// declaration `base` (IEEE 1800-2023 19.4.1).
///
/// Returns `(merged_declaration, hidden_point_indices, cross_bindings)`:
/// - Derived covergroup options override base covergroup options of the same member.
/// - Derived crosses with the same label replace base crosses.
/// - Derived coverpoints with the same name replace base coverpoints; if a
///   surviving base cross references an overridden base coverpoint, that exact
///   base coverpoint is retained in `hidden_point_indices` (weight 0, hidden from
///   derived lookup) and recorded in that cross's entry in `cross_bindings` so
///   each inherited cross preserves its original coverpoint bindings across
///   arbitrary inheritance depths (19.4.1).
pub(super) fn merge_extended(
    native: &Declarations,
    base: &CovergroupDeclaration,
    base_hidden: &[usize],
    base_cross_bindings: &[std::collections::BTreeMap<String, usize>],
    base_owner: &str,
    base_item_owners: &[String],
    ext: &CovergroupDeclaration,
    ext_owner: &str,
    display: &str,
) -> Converted<(
    CovergroupDeclaration,
    Vec<usize>,
    Vec<std::collections::BTreeMap<String, usize>>,
    Vec<String>,
)> {
    // Validate `ext` doesn't duplicate options or item names within itself.
    let mut ext_options: HashSet<(bool, String)> = HashSet::default();
    let mut ext_point_names: HashSet<String> = HashSet::default();
    let mut ext_cross_names: HashSet<String> = HashSet::default();
    let mut ext_item_names: HashSet<String> = HashSet::default();
    let mut ext_points = 0usize;
    for item in &ext.items {
        match item {
            CoverageItem::Option(option) => {
                let member = instances::normalize_identifier(&option.member.spelling);
                if !ext_options.insert((option.type_option, member.clone())) {
                    return Err(invalid(format!(
                        "`{}.{member}` is assigned twice in covergroup `{display}` (IEEE 1800-2023 19.7)",
                        if option.type_option {
                            "type_option"
                        } else {
                            "option"
                        },
                    )));
                }
            }
            CoverageItem::Coverpoint(cp) => {
                ext_points += 1;
                let (name, generated) = point_name(native, cp, ext_points);
                if !generated {
                    if !ext_item_names.insert(name.clone()) {
                        return Err(invalid(format!(
                            "covergroup `{display}` has two items named `{name}` (IEEE 1800-2023 19.5)"
                        )));
                    }
                    ext_point_names.insert(name);
                }
            }
            CoverageItem::Cross(cx) => {
                if let Some(label) = &cx.label {
                    let name = instances::normalize_identifier(&label.spelling);
                    if !ext_item_names.insert(name.clone()) {
                        return Err(invalid(format!(
                            "covergroup `{display}` has two items named `{name}` (IEEE 1800-2023 19.5)"
                        )));
                    }
                    ext_cross_names.insert(name);
                }
            }
        }
    }

    // Resolve each surviving base cross against the base layout so multi-level
    // inheritance preserves the exact coverpoint each cross bound to when declared.
    let base_layout = Layout::of_with_hidden(native, base, base_hidden, base_cross_bindings);
    let mut needed_base_points: HashSet<usize> = HashSet::default();
    let mut surviving_cross_bindings: HashMap<usize, std::collections::BTreeMap<String, usize>> =
        HashMap::default();
    let mut base_cross_idx = 0usize;
    for item in &base.items {
        let CoverageItem::Cross(cx) = item else {
            continue;
        };
        let idx = base_cross_idx;
        base_cross_idx += 1;
        let overridden = cx.label.as_ref().is_some_and(|label| {
            ext_cross_names.contains(&instances::normalize_identifier(&label.spelling))
        });
        if overridden {
            continue;
        }
        let mut refs: Vec<String> = Vec::new();
        for &cross_item in &cx.items {
            refs.push(cross_item_name(native, cross_item));
        }
        for body_item in &cx.body_items {
            let CrossItem::Bins(bins) = body_item else {
                continue;
            };
            let mut pending = vec![bins.select];
            while let Some(sel) = pending.pop() {
                match &native.coverage_select(sel).kind {
                    SelectKind::Binsof { target, .. } => {
                        refs.push(instances::normalize_identifier(&target.spelling));
                    }
                    SelectKind::And { left, right } | SelectKind::Or { left, right } => {
                        pending.extend([*left, *right]);
                    }
                    SelectKind::Group(inner) | SelectKind::Not(inner) => pending.push(*inner),
                    SelectKind::With { select, .. } => pending.push(*select),
                    SelectKind::Expression { .. } => {}
                }
            }
        }
        let mut binding = std::collections::BTreeMap::new();
        for name in refs {
            if let Some(pt_idx) = base_layout.point_for_cross(&name, idx) {
                if pt_idx < base_layout.declared.len() {
                    binding.insert(name, pt_idx);
                    needed_base_points.insert(pt_idx);
                } else {
                    let imp_idx = pt_idx - base_layout.declared.len();
                    if ext_point_names.contains(&base_layout.implicit[imp_idx].0) {
                        binding.insert(name, pt_idx);
                        needed_base_points.insert(pt_idx);
                    }
                }
            }
        }
        surviving_cross_bindings.insert(idx, binding);
    }

    let mut merged_items = Vec::new();
    let mut merged_item_owners = Vec::new();
    let mut hidden_points = Vec::new();
    let mut pt_remap: HashMap<usize, usize> = HashMap::default();
    let mut kept_cross_old_bindings = Vec::new();
    let mut base_point_idx = 0usize;
    let mut merged_point_idx = 0usize;
    let mut base_cross_idx = 0usize;
    for (base_item_idx, item) in base.items.iter().enumerate() {
        let item_owner = base_item_owners
            .get(base_item_idx)
            .map(String::as_str)
            .unwrap_or(base_owner);
        match item {
            CoverageItem::Option(option) => {
                let key = (
                    option.type_option,
                    instances::normalize_identifier(&option.member.spelling),
                );
                if !ext_options.contains(&key) {
                    merged_items.push(item.clone());
                    merged_item_owners.push(item_owner.to_owned());
                }
            }
            CoverageItem::Coverpoint(cp) => {
                let was_hidden = base_hidden.contains(&base_point_idx);
                let (pname, generated) = point_name(native, cp, base_point_idx + 1);
                let overridden = !was_hidden && !generated && ext_point_names.contains(&pname);
                if was_hidden || overridden {
                    if needed_base_points.contains(&base_point_idx) {
                        hidden_points.push(merged_point_idx);
                        pt_remap.insert(base_point_idx, merged_point_idx);
                        merged_items.push(item.clone());
                        merged_item_owners.push(item_owner.to_owned());
                        merged_point_idx += 1;
                    }
                } else {
                    pt_remap.insert(base_point_idx, merged_point_idx);
                    merged_items.push(item.clone());
                    merged_item_owners.push(item_owner.to_owned());
                    merged_point_idx += 1;
                }
                base_point_idx += 1;
            }
            CoverageItem::Cross(cx) => {
                let idx = base_cross_idx;
                base_cross_idx += 1;
                let overridden = cx.label.as_ref().is_some_and(|label| {
                    ext_cross_names.contains(&instances::normalize_identifier(&label.spelling))
                });
                if !overridden {
                    merged_items.push(item.clone());
                    merged_item_owners.push(item_owner.to_owned());
                    kept_cross_old_bindings
                        .push(surviving_cross_bindings.remove(&idx).unwrap_or_default());
                }
            }
        }
    }
    // Materialize any implicit coverpoint from `base` that a surviving base
    // cross still references and `ext` overrides with a new coverpoint of the
    // same name, so the inherited cross keeps its original automatic-bin point.
    for (imp_idx, (_, imp_expr)) in base_layout.implicit.iter().enumerate() {
        let old_pt_idx = base_layout.declared.len() + imp_idx;
        if needed_base_points.contains(&old_pt_idx) {
            let owner = base_item_owners
                .get(base_layout.implicit_item_indices[imp_idx])
                .map(String::as_str)
                .unwrap_or(base_owner);
            hidden_points.push(merged_point_idx);
            pt_remap.insert(old_pt_idx, merged_point_idx);
            merged_items.push(CoverageItem::Coverpoint(Coverpoint {
                label: None,
                data_type: None,
                expression: *imp_expr,
                iff: None,
                items: Vec::new(),
                body: None,
                tokens: native.expression(*imp_expr).tokens,
            }));
            merged_item_owners.push(owner.to_owned());
            merged_point_idx += 1;
        }
    }
    let merged_cross_bindings: Vec<std::collections::BTreeMap<String, usize>> =
        kept_cross_old_bindings
            .into_iter()
            .map(|old| {
                old.into_iter()
                    .filter_map(|(name, old_pt)| {
                        pt_remap.get(&old_pt).map(|&new_pt| (name, new_pt))
                    })
                    .collect()
            })
            .collect();
    for item in &ext.items {
        merged_items.push(item.clone());
        merged_item_owners.push(ext_owner.to_owned());
    }

    let merged = CovergroupDeclaration {
        name: ext.name.clone(),
        kind: base.kind.clone(),
        items: merged_items,
        end_label: ext.end_label.clone(),
        header: ext.header,
        tokens: ext.tokens,
    };
    Ok((
        merged,
        hidden_points,
        merged_cross_bindings,
        merged_item_owners,
    ))
}

/// What the items of covergroup `declaration`, shown as `display`, are to
/// the analysis. An error is what the standard makes illegal: an option
/// member that does not exist, that its level has not or that one
/// definition assigns twice (19.7, 19.10), two items of one name and two
/// bins of one name in a coverpoint (19.5),
/// and an argument of the sample method in an option value or a bin
/// (19.8.1), whose names are `sample_formals`. `Ok(Some(_))` is the
/// rejection of the first item the analysis does not support, which the
/// uses of the type report.
pub(super) fn check(
    native: &Declarations,
    declaration: &CovergroupDeclaration,
    display: &str,
    sample_formals: &[String],
) -> Converted<Option<AnalyzerError>> {
    check_with_hidden(native, declaration, display, sample_formals, &[], &[])
}

pub(super) fn check_with_hidden(
    native: &Declarations,
    declaration: &CovergroupDeclaration,
    display: &str,
    sample_formals: &[String],
    hidden_points: &[usize],
    cross_bindings: &[std::collections::BTreeMap<String, usize>],
) -> Converted<Option<AnalyzerError>> {
    if matches!(declaration.kind, CovergroupKind::Extends) {
        return Ok(None);
    }
    let mut rejection: Option<AnalyzerError> = None;
    let mut reject = |error: AnalyzerError| {
        rejection.get_or_insert(error);
    };
    // The members a definition has assigned, of `option` and `type_option`.
    let assigned = |seen: &mut Vec<(bool, String)>,
                    option: &CoverageOption,
                    level: Level,
                    place: &str|
     -> Converted<Option<AnalyzerError>> {
        let compiled = option_member(option, level, display)?;
        let member = instances::normalize_identifier(&option.member.spelling);
        let key = (option.type_option, member);
        if seen.contains(&key) {
            return Err(invalid(format!(
                "`{}.{}` is assigned twice in {place} (IEEE 1800-2023 19.7)",
                if key.0 { "type_option" } else { "option" },
                key.1
            )));
        }
        seen.push(key);
        Ok(compiled.err())
    };
    // In a `with` expression, `item` (coverpoint) or crossed coverpoint names
    // (cross) shadow outer/sample-formal names.
    let no_sample_formal_except = |root: ExprId, what: &str, shadowed: &[&str]| -> Converted<()> {
        if sample_formals.is_empty() {
            return Ok(());
        }
        match variable_names(native, root)
            .into_iter()
            .find(|(name, _)| sample_formals.contains(name) && !shadowed.contains(&name.as_str()))
        {
            Some((name, _)) => Err(invalid(format!(
                "argument `{name}` of the sample method of covergroup `{display}` is used in {what}: it is visible in coverpoint expressions and their guards only (IEEE 1800-2023 19.8.1)"
            ))),
            None => Ok(()),
        }
    };
    let no_sample_formal = |root: ExprId, what: &str, in_filter: bool| -> Converted<()> {
        if in_filter {
            no_sample_formal_except(root, what, &[ITEM])
        } else {
            no_sample_formal_except(root, what, &[])
        }
    };
    let mut group_options = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut points = 0;
    let layout = Layout::of_with_hidden(native, declaration, hidden_points, cross_bindings);
    let cross_labels: Vec<String> = crosses(declaration)
        .filter_map(|cross| cross.label.as_ref())
        .map(|label| instances::normalize_identifier(&label.spelling))
        .collect();
    let mut crossed = 0;
    for item in &declaration.items {
        match item {
            CoverageItem::Option(option) => {
                let place = format!("covergroup `{display}`");
                if let Some(error) =
                    assigned(&mut group_options, option, Level::Covergroup, &place)?
                {
                    reject(error);
                }
                no_sample_formal(option.value, "an option value", false)?;
            }
            CoverageItem::Coverpoint(coverpoint) => {
                let point_idx = points;
                points += 1;
                let (name, generated) = point_name(native, coverpoint, points);
                if !generated && !hidden_points.contains(&point_idx) {
                    if names.contains(&name) {
                        return Err(invalid(format!(
                            "covergroup `{display}` has two items named `{name}` (IEEE 1800-2023 19.5)"
                        )));
                    }
                    names.push(name.clone());
                }
                let place = format!("coverpoint `{name}` of covergroup `{display}`");
                let mut options = Vec::new();
                // A coverpoint is a scope (19.5), which its bins are named
                // in.
                let mut bin_names: Vec<String> = Vec::new();
                for item in &coverpoint.items {
                    match item {
                        CoverpointItem::Option(option) => {
                            if let Some(error) =
                                assigned(&mut options, option, Level::Coverpoint, &place)?
                            {
                                reject(error);
                            }
                            no_sample_formal(option.value, "an option value", false)?;
                        }
                        CoverpointItem::Bins(bins) => {
                            let bin = instances::normalize_identifier(&bins.name.spelling);
                            if bin_names.contains(&bin) {
                                return Err(invalid(format!(
                                    "{place} has two bins named `{bin}` (IEEE 1800-2023 19.5)"
                                )));
                            }
                            bin_names.push(bin);
                            let with = filter(bins);
                            for operand in construction_operands(bins) {
                                no_sample_formal(operand, "a bin", Some(operand) == with)?;
                            }
                            check_bins(bins, &name, &place)?;
                        }
                    }
                }
            }
            CoverageItem::Cross(cross) => {
                let cross_idx = crossed;
                crossed += 1;
                let name = cross_name(cross, crossed);
                if cross.label.is_some() {
                    if names.contains(&name) {
                        return Err(invalid(format!(
                            "covergroup `{display}` has two items named `{name}` (IEEE 1800-2023 19.5)"
                        )));
                    }
                    names.push(name.clone());
                }
                let place = format!("cross `{name}` of covergroup `{display}`");
                let points = &layout.crosses[cross_idx].1;
                let cross_point_names: Vec<String> = points
                    .iter()
                    .filter_map(|&pt| layout.names[pt as usize].clone())
                    .collect();
                let cross_point_refs: Vec<&str> =
                    cross_point_names.iter().map(String::as_str).collect();
                let own_label = cross
                    .label
                    .as_ref()
                    .map(|label| instances::normalize_identifier(&label.spelling));
                for &item in &cross.items {
                    let item = cross_item_name(native, item);
                    // A cross name is visible only after a covergroup
                    // variable or `::` (19.6), so `item` is a variable, whose
                    // implicit coverpoint is an item of the name of a cross.
                    if cross_labels.contains(&item) {
                        return Err(invalid(format!(
                            "covergroup `{display}` has two items named `{item}`: the coverpoint of the variable that {place} crosses and a cross (IEEE 1800-2023 19.5, 19.6)"
                        )));
                    }
                }
                let mut options = Vec::new();
                // The label of a cross "creates a hierarchical scope for the
                // bins defined within the cross" (19.6).
                let mut bin_names: Vec<String> = Vec::new();
                let mut fn_names: Vec<String> = Vec::new();
                for item in &cross.body_items {
                    match item {
                        CrossItem::Option(option) => {
                            if let Some(error) =
                                assigned(&mut options, option, Level::Cross, &place)?
                            {
                                reject(error);
                            }
                            no_sample_formal(option.value, "an option value", false)?;
                        }
                        CrossItem::Function(function) => {
                            let fn_name = instances::normalize_identifier(&function.name.spelling);
                            if fn_names.contains(&fn_name) {
                                return Err(invalid(format!(
                                    "{place} has two functions named `{fn_name}` (IEEE 1800-2023 19.6.1.4)"
                                )));
                            }
                            fn_names.push(fn_name);
                        }
                        CrossItem::Bins(bins) => {
                            let bin = instances::normalize_identifier(&bins.name.spelling);
                            if bin_names.contains(&bin) {
                                return Err(invalid(format!(
                                    "{place} has two bins named `{bin}` (IEEE 1800-2023 19.6)"
                                )));
                            }
                            bin_names.push(bin);
                            let (operands, withs) =
                                select_operands(native, bins.select, own_label.as_deref());
                            for operand in operands {
                                no_sample_formal(operand, "a cross bin", false)?;
                            }
                            for with in withs {
                                no_sample_formal_except(with, "a cross bin", &cross_point_refs)?;
                            }
                            if let Some(error) = check_select(
                                native,
                                &layout,
                                cross,
                                cross_idx,
                                bins,
                                &cross_labels,
                                &place,
                            )? {
                                reject(error);
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(rejection)
}

/// What the standard excludes of the select expression of bin declaration
/// `bins` of `cross`, which `place` names, as the declaration alone shows: a
/// `binsof` of what is no coverpoint, of a bin that its coverpoint does not
/// declare (19.6.1), and the identifier of another cross (19.6.1.2), the
/// labels of the crosses of the covergroup being `labels`. `Ok(Some(_))` is
/// the rejection of what the analysis does not support.
fn check_select(
    native: &Declarations,
    layout: &Layout<'_>,
    cross: &Cross,
    cross_idx: usize,
    bins: &CrossBins,
    labels: &[String],
    place: &str,
) -> Converted<Option<AnalyzerError>> {
    let bin = instances::normalize_identifier(&bins.name.spelling);
    let tree = match select_tree(native, bins.select) {
        Ok(tree) => tree,
        Err(error) => return Ok(Some(error)),
    };
    let mut pending = vec![&tree];
    while let Some(tree) = pending.pop() {
        let kind = match tree {
            SelectTree::And(parts) | SelectTree::Or(parts) => {
                pending.extend(parts);
                continue;
            }
            SelectTree::Not(inner) => {
                pending.push(inner);
                continue;
            }
            SelectTree::With { select, .. } => {
                pending.push(select);
                continue;
            }
            SelectTree::Leaf(kind) => kind,
        };
        match kind {
            SelectKind::Binsof {
                target, bin: of, ..
            } => {
                let target = instances::normalize_identifier(&target.spelling);
                // "The binsof construct yields the bins of its expression,
                // which can be either a coverage point (explicitly defined
                // or implicitly defined for a single variable) or a
                // coverage point bin" (19.6.1).
                let Some(point) = layout.point_for_cross(&target, cross_idx) else {
                    return Err(invalid(format!(
                        "bin `{bin}` of {place} selects the bins of `{target}`, which is no coverpoint of the covergroup and no variable that it crosses (IEEE 1800-2023 19.6.1)"
                    )));
                };
                if let Some(of) = of {
                    let of = instances::normalize_identifier(&of.spelling);
                    let declares = layout.declared.get(point).is_some_and(|coverpoint| {
                        coverpoint.items.iter().any(|item| {
                            matches!(item, CoverpointItem::Bins(declared)
                                if instances::normalize_identifier(&declared.name.spelling) == of)
                        })
                    });
                    if !declares {
                        return Err(invalid(format!(
                            "bin `{bin}` of {place} selects `{target}.{of}`, which is no bin that coverpoint `{target}` declares (IEEE 1800-2023 19.6.1)"
                        )));
                    }
                }
            }
            SelectKind::Expression { value, .. } => {
                let named = match &native.expression(*value).kind {
                    ExprKind::Name(name) => Some(instances::normalize_identifier(&name.spelling)),
                    _ => None,
                };
                let own = cross
                    .label
                    .as_ref()
                    .map(|label| instances::normalize_identifier(&label.spelling));
                if let Some(named) = named
                    && Some(&named) != own.as_ref()
                    && labels.contains(&named)
                {
                    return Err(invalid(format!(
                        "bin `{bin}` of {place} selects the bin tuples of cross `{named}`: only the cross_identifier of the enclosing cross may be used (IEEE 1800-2023 19.6.1.2)"
                    )));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

/// What the standard excludes of bin declaration `bins` of the coverpoint
/// named `point`, which `place` names, as the declaration alone shows: an
/// ignored `default` bin (19.5), the name of another coverpoint before
/// `with` (19.5.1.1), and of transitions (19.5.2, 19.5.5, 19.5.6) one of
/// length 0, which is one step without a repetition (one value alone may
/// be an array, see [`one_value_transition`]), and a goto or
/// nonconsecutive repetition in a bin array or in an ignored or illegal
/// bin.
fn check_bins(bins: &Bins, point: &str, place: &str) -> Converted<()> {
    let name = instances::normalize_identifier(&bins.name.spelling);
    if let BinsValue::Transitions(sets) = &bins.value {
        for set in sets {
            if let [step] = &set.steps[..]
                && step.repeat.is_none()
                && one_value_transition(sets).is_none()
            {
                return Err(invalid(format!(
                    "bin `{name}` of {place} has a transition of length 0 (IEEE 1800-2023 19.5.2)"
                )));
            }
        }
        let unbounded = sets
            .iter()
            .flat_map(|set| &set.steps)
            .filter_map(|step| step.repeat.as_ref())
            .any(|repeat| repeat.kind != TransitionRepeatKind::Consecutive);
        if unbounded && bins.array.is_some() {
            return Err(invalid(format!(
                "bin `{name}` of {place} is an array of transition bins with a goto or nonconsecutive repetition, whose sequences are of unbounded length (IEEE 1800-2023 19.5.2)"
            )));
        }
        if unbounded && bins.kind != BinsKind::Bins {
            let (keyword, clause) = if bins.kind == BinsKind::IgnoreBins {
                ("ignore_bins", "19.5.5")
            } else {
                ("illegal_bins", "19.5.6")
            };
            return Err(invalid(format!(
                "`{keyword} {name}` of {place} is a transition with a goto or nonconsecutive repetition, a sequence of unbounded length (IEEE 1800-2023 {clause})"
            )));
        }
    }
    match &bins.value {
        BinsValue::Default | BinsValue::DefaultSequence if bins.kind == BinsKind::IgnoreBins => {
            Err(invalid(format!(
                "`ignore_bins {name}` of {place} is a default bin, which cannot be ignored (IEEE 1800-2023 19.5)"
            )))
        }
        BinsValue::CoverpointWith { coverpoint, .. }
            if instances::normalize_identifier(&coverpoint.spelling) != point =>
        {
            Err(invalid(format!(
                "bin `{name}` of {place} takes the values of `{}`: only the name of its own coverpoint stands for all its values (IEEE 1800-2023 19.5.1.1)",
                instances::normalize_identifier(&coverpoint.spelling)
            )))
        }
        _ => Ok(()),
    }
}

/// The value of transition list `sets` that is one value alone, `(e)`,
/// if it is: an array `e` makes it a parenthesized set expression, as a
/// transition of one value is of length 0 (19.5.1.2, 19.5.2).
pub(in crate::ast) fn one_value_transition(sets: &[TransitionSet]) -> Option<ExprId> {
    match sets {
        [set] => match &set.steps[..] {
            [step] if step.repeat.is_none() => match &step.ranges[..] {
                [range] => match range.kind {
                    CoverageRangeKind::Value(value) => Some(value),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}
