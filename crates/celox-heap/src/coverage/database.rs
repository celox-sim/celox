//! Portable, mergeable covergroup coverage database (IEEE 1800-2023 19.9).
//!
//! A [`CoverageDatabase`] stores functional coverage in a layout-independent,
//! versioned JSON format so that runs with different seeds, testbenches,
//! backends, or optimization settings can save, load (`$load_coverage_db`),
//! and merge their coverage into a single cumulative view.

use std::fmt;
use std::io::Write as _;
use std::path::Path;

use fxhash::FxHashMap;
use serde::{Deserialize, Serialize};

use super::compute::{self, Parts, Score};
use super::descriptor::BinKind;
use super::report::{
    self, BinReport, BinReportKind, CoverItemKind, CoverItemReport, CoverageReport,
    CovergroupInstanceReport, CovergroupReport,
};
use super::shape::bin_name;
use super::{Instance, Registry, TypeEntry};

/// Current format version of the Celox coverage database JSON schema.
pub const COVERAGE_DB_FORMAT_VERSION: u32 = 1;

fn default_weight() -> i32 {
    1
}

fn default_goal() -> i32 {
    100
}

fn default_at_least() -> i32 {
    1
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// Lossless JSON encoding for 64-bit covergroup type keys.
///
/// Serializes as a decimal string so JavaScript `JSON.parse` / `JSON.stringify`
/// never rounds keys above `Number.MAX_SAFE_INTEGER` (2^53 - 1). Accepts both
/// string and integer JSON values on deserialization for backwards compatibility.
mod key_serde {
    use std::fmt;

    use serde::Deserialize;
    use serde::de::{self, Visitor};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.serialize_str(&value.to_string())
        } else {
            serializer.serialize_u64(*value)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        if !deserializer.is_human_readable() {
            return u64::deserialize(deserializer);
        }

        struct KeyVisitor;

        impl Visitor<'_> for KeyVisitor {
            type Value = u64;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a 64-bit unsigned integer or decimal string")
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<u64, E> {
                Ok(value)
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<u64, E> {
                u64::try_from(value).map_err(|_| E::custom(format!("negative key {value}")))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<u64, E> {
                if let Some(hex) = value
                    .strip_prefix("0x")
                    .or_else(|| value.strip_prefix("0X"))
                {
                    u64::from_str_radix(hex, 16)
                        .map_err(|_| E::custom(format!("invalid hex key `{value}`")))
                } else {
                    value
                        .parse::<u64>()
                        .map_err(|_| E::custom(format!("invalid key `{value}`")))
                }
            }
        }

        deserializer.deserialize_any(KeyVisitor)
    }
}

/// Binary-checkpoint-safe positional serde adapter for `Registry.loaded`.
///
/// The public JSON database types use stringified 64-bit keys (`deserialize_any`)
/// and `skip_serializing_if` for clean JSON output, neither of which is compatible
/// with positional binary encodings such as `postcard`. This mirror encodes every
/// field unconditionally in fixed order.
pub(super) mod loaded_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{
        BinReportKind, CoverItemKind, CoverageDbBin, CoverageDbCrossDim, CoverageDbCrossShape,
        CoverageDbGroup, CoverageDbInstance, CoverageDbItem,
    };

    #[derive(Serialize, Deserialize)]
    struct PersistedCrossDim {
        bins: Vec<String>,
        classes: Vec<u32>,
        class_count: u32,
    }

    #[derive(Serialize, Deserialize)]
    struct PersistedCrossShape {
        dims: Vec<PersistedCrossDim>,
        automatic_runs: Option<Vec<(u32, u32)>>,
    }

    #[derive(Serialize, Deserialize)]
    struct PersistedBin {
        name: String,
        kind: BinReportKind,
        hits: u64,
    }

    #[derive(Serialize, Deserialize)]
    struct PersistedItem {
        name: String,
        kind: CoverItemKind,
        id: Option<u32>,
        coverpoints: Vec<String>,
        comment: String,
        weight: i32,
        goal: i32,
        at_least: i32,
        bins: Vec<PersistedBin>,
        auto_bins: Vec<PersistedBin>,
        auto_bin_total: u64,
        auto_shapes: Vec<PersistedCrossShape>,
    }

    #[derive(Serialize, Deserialize)]
    struct PersistedInstance {
        name: String,
        comment: String,
        weight: i32,
        goal: i32,
        at_least: i32,
        per_instance: bool,
        get_inst_coverage: bool,
        samples: u64,
        items: Vec<PersistedItem>,
    }

    #[derive(Serialize, Deserialize)]
    struct PersistedGroup {
        name: String,
        key: u64,
        comment: String,
        weight: i32,
        goal: i32,
        merge_instances: bool,
        merged_type_scoring: bool,
        samples: u64,
        items: Vec<PersistedItem>,
        instances: Vec<PersistedInstance>,
    }

    impl From<&CoverageDbCrossDim> for PersistedCrossDim {
        fn from(d: &CoverageDbCrossDim) -> Self {
            Self {
                bins: d.bins.clone(),
                classes: d.classes.clone(),
                class_count: d.class_count,
            }
        }
    }

    impl From<PersistedCrossDim> for CoverageDbCrossDim {
        fn from(d: PersistedCrossDim) -> Self {
            Self {
                bins: d.bins,
                classes: d.classes,
                class_count: d.class_count,
            }
        }
    }

    impl From<&CoverageDbCrossShape> for PersistedCrossShape {
        fn from(s: &CoverageDbCrossShape) -> Self {
            Self {
                dims: s.dims.iter().map(Into::into).collect(),
                automatic_runs: s.automatic_runs.clone(),
            }
        }
    }

    impl From<PersistedCrossShape> for CoverageDbCrossShape {
        fn from(s: PersistedCrossShape) -> Self {
            Self {
                dims: s.dims.into_iter().map(Into::into).collect(),
                automatic_runs: s.automatic_runs,
            }
        }
    }

    impl From<&CoverageDbBin> for PersistedBin {
        fn from(b: &CoverageDbBin) -> Self {
            Self {
                name: b.name.clone(),
                kind: b.kind,
                hits: b.hits,
            }
        }
    }

    impl From<PersistedBin> for CoverageDbBin {
        fn from(b: PersistedBin) -> Self {
            Self {
                name: b.name,
                kind: b.kind,
                hits: b.hits,
            }
        }
    }

    impl From<&CoverageDbItem> for PersistedItem {
        fn from(i: &CoverageDbItem) -> Self {
            Self {
                name: i.name.clone(),
                kind: i.kind,
                id: i.id,
                coverpoints: i.coverpoints.clone(),
                comment: i.comment.clone(),
                weight: i.weight,
                goal: i.goal,
                at_least: i.at_least,
                bins: i.bins.iter().map(Into::into).collect(),
                auto_bins: i.auto_bins.iter().map(Into::into).collect(),
                auto_bin_total: i.auto_bin_total,
                auto_shapes: i.auto_shapes.iter().map(Into::into).collect(),
            }
        }
    }

    impl From<PersistedItem> for CoverageDbItem {
        fn from(i: PersistedItem) -> Self {
            Self {
                name: i.name,
                kind: i.kind,
                id: i.id,
                coverpoints: i.coverpoints,
                comment: i.comment,
                weight: i.weight,
                goal: i.goal,
                at_least: i.at_least,
                bins: i.bins.into_iter().map(Into::into).collect(),
                auto_bins: i.auto_bins.into_iter().map(Into::into).collect(),
                auto_bin_total: i.auto_bin_total,
                auto_shapes: i.auto_shapes.into_iter().map(Into::into).collect(),
            }
        }
    }

    impl From<&CoverageDbInstance> for PersistedInstance {
        fn from(i: &CoverageDbInstance) -> Self {
            Self {
                name: i.name.clone(),
                comment: i.comment.clone(),
                weight: i.weight,
                goal: i.goal,
                at_least: i.at_least,
                per_instance: i.per_instance,
                get_inst_coverage: i.get_inst_coverage,
                samples: i.samples,
                items: i.items.iter().map(Into::into).collect(),
            }
        }
    }

    impl From<PersistedInstance> for CoverageDbInstance {
        fn from(i: PersistedInstance) -> Self {
            Self {
                name: i.name,
                comment: i.comment,
                weight: i.weight,
                goal: i.goal,
                at_least: i.at_least,
                per_instance: i.per_instance,
                get_inst_coverage: i.get_inst_coverage,
                samples: i.samples,
                items: i.items.into_iter().map(Into::into).collect(),
            }
        }
    }

    impl From<&CoverageDbGroup> for PersistedGroup {
        fn from(g: &CoverageDbGroup) -> Self {
            Self {
                name: g.name.clone(),
                key: g.key,
                comment: g.comment.clone(),
                weight: g.weight,
                goal: g.goal,
                merge_instances: g.merge_instances,
                merged_type_scoring: g.merged_type_scoring,
                samples: g.samples,
                items: g.items.iter().map(Into::into).collect(),
                instances: g.instances.iter().map(Into::into).collect(),
            }
        }
    }

    impl From<PersistedGroup> for CoverageDbGroup {
        fn from(g: PersistedGroup) -> Self {
            Self {
                name: g.name,
                key: g.key,
                comment: g.comment,
                weight: g.weight,
                goal: g.goal,
                merge_instances: g.merge_instances,
                merged_type_scoring: g.merged_type_scoring,
                samples: g.samples,
                items: g.items.into_iter().map(Into::into).collect(),
                instances: g.instances.into_iter().map(Into::into).collect(),
            }
        }
    }

    pub fn serialize<S: Serializer>(
        groups: &[CoverageDbGroup],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let persisted: Vec<PersistedGroup> = groups.iter().map(Into::into).collect();
        persisted.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<CoverageDbGroup>, D::Error> {
        let persisted = Vec::<PersistedGroup>::deserialize(deserializer)?;
        Ok(persisted.into_iter().map(Into::into).collect())
    }
}

/// Failure reading, writing, or decoding a [`CoverageDatabase`].
#[derive(Debug)]
pub enum CoverageDbError {
    Io(std::io::Error),
    Json(serde_json::Error),
    UnsupportedVersion { found: u32, expected: u32 },
}

impl fmt::Display for CoverageDbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "coverage database I/O error: {err}"),
            Self::Json(err) => write!(f, "invalid coverage database JSON: {err}"),
            Self::UnsupportedVersion { found, expected } => write!(
                f,
                "unsupported coverage database format version {found} (expected {expected})"
            ),
        }
    }
}

impl std::error::Error for CoverageDbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Json(err) => Some(err),
            Self::UnsupportedVersion { .. } => None,
        }
    }
}

impl From<std::io::Error> for CoverageDbError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for CoverageDbError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

/// Metadata for one simulation run that contributed to a [`CoverageDatabase`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_version: Option<String>,
}

/// A portable, mergeable covergroup coverage database.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDatabase {
    /// Schema format version ([`COVERAGE_DB_FORMAT_VERSION`]).
    pub format_version: u32,
    /// Metadata for the simulation runs that produced or were merged into this database.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<CoverageDbRun>,
    /// Covergroup types stored in the database, ordered by `(name, key)`.
    #[serde(default)]
    pub covergroups: Vec<CoverageDbGroup>,
}

impl Default for CoverageDatabase {
    fn default() -> Self {
        Self::new()
    }
}

/// A covergroup type stored in a [`CoverageDatabase`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbGroup {
    /// Display name of the covergroup type, such as `Top.cg` or `p::cg`.
    pub name: String,
    /// Stable type key distinguishing parameterized specializations with the
    /// same display name (`celox_heap::coverage::type_key`). `0` matches by name.
    /// Encoded as a decimal string in JSON so 64-bit keys round-trip losslessly
    /// across JavaScript / JSON consumers.
    #[serde(default, with = "key_serde")]
    pub key: u64,
    /// `type_option.comment`.
    #[serde(default)]
    pub comment: String,
    /// `type_option.weight`.
    #[serde(default = "default_weight")]
    pub weight: i32,
    /// `type_option.goal`.
    #[serde(default = "default_goal")]
    pub goal: i32,
    /// `type_option.merge_instances`.
    #[serde(default)]
    pub merge_instances: bool,
    /// Whether type-level coverage scoring uses merged `items` directly even
    /// when `merge_instances` is false (for example, when type-level coverage
    /// was loaded via `$load_coverage_db`, IEEE 1800-2023 19.9).
    #[serde(default, skip_serializing_if = "is_false")]
    pub merged_type_scoring: bool,
    /// Total samples accumulated across all instances and merged runs.
    #[serde(default)]
    pub samples: u64,
    /// Merged type-level coverpoints (first) and crosses (next) in declaration order.
    #[serde(default)]
    pub items: Vec<CoverageDbItem>,
    /// Per-instance coverage records, keeping distinct instances within a run
    /// and matching corresponding instances by name across merged runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<CoverageDbInstance>,
}

/// Per-instance coverage stored in a [`CoverageDbGroup`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbInstance {
    pub name: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default = "default_weight")]
    pub weight: i32,
    #[serde(default = "default_goal")]
    pub goal: i32,
    #[serde(default = "default_at_least")]
    pub at_least: i32,
    #[serde(default)]
    pub per_instance: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub get_inst_coverage: bool,
    #[serde(default)]
    pub samples: u64,
    #[serde(default)]
    pub items: Vec<CoverageDbItem>,
}

/// One crossed coverpoint axis in a [`CoverageDbCrossShape`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbCrossDim {
    /// Participating coverpoint bin names in this dimension.
    pub bins: Vec<String>,
    /// Equivalence class index per bin; empty when all bins share class 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<u32>,
    /// Number of equivalence classes in this dimension when greater than 1.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub class_count: u32,
}

impl CoverageDbCrossDim {
    pub(super) fn class_of(&self, position: usize) -> u32 {
        self.classes.get(position).copied().unwrap_or(0)
    }

    pub(super) fn effective_class_count(&self) -> u32 {
        if self.class_count > 0 {
            self.class_count
        } else if self.classes.is_empty() {
            1
        } else {
            self.classes.iter().copied().max().unwrap_or(0) + 1
        }
    }
}

/// Portable, name-based cross shape used to compute exact automatic cross bin
/// unions when merging runs or loading databases across varying constructor
/// arguments (IEEE 1800-2023 19.9, 19.11.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbCrossShape {
    /// Crossed coverpoint axes in cross order.
    pub dims: Vec<CoverageDbCrossDim>,
    /// Half-open `[start, end)` runs of class-tuple indices that produce
    /// automatic cross bins. `None` means every class tuple is automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic_runs: Option<Vec<(u32, u32)>>,
}

impl CoverageDbCrossShape {
    pub(super) fn is_automatic(&self, tuple: u32) -> bool {
        match &self.automatic_runs {
            None => true,
            Some(runs) => {
                let idx = runs.partition_point(|&(start, _)| start <= tuple);
                idx > 0 && tuple < runs[idx - 1].1
            }
        }
    }
}

/// A coverpoint or cross stored in a [`CoverageDatabase`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbItem {
    pub name: String,
    pub kind: CoverItemKind,
    /// Disambiguating occurrence index when multiple items in the covergroup
    /// share `(name, kind)` (for example, an overridden coverpoint retained for
    /// a surviving base cross in `covergroup extends`). Omitted when unique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// Crossed coverpoint names; empty for coverpoints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coverpoints: Vec<String>,
    #[serde(default)]
    pub comment: String,
    #[serde(default = "default_weight")]
    pub weight: i32,
    #[serde(default = "default_goal")]
    pub goal: i32,
    #[serde(default = "default_at_least")]
    pub at_least: i32,
    /// For coverpoints: all non-empty bins. For crosses: all non-empty declared bins.
    #[serde(default)]
    pub bins: Vec<CoverageDbBin>,
    /// For crosses: sampled automatic cross bins (`<a,b>`) with cumulative hits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_bins: Vec<CoverageDbBin>,
    /// For crosses: total number of automatic bins in the cross, including unsampled ones.
    #[serde(default)]
    pub auto_bin_total: u64,
    /// For crosses: portable cross shapes contributing automatic bins, used to
    /// compute exact cross-bin unions across runs with varying constructor arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_shapes: Vec<CoverageDbCrossShape>,
}

/// One bin and its cumulative hit count.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbBin {
    pub name: String,
    pub kind: BinReportKind,
    pub hits: u64,
}

/// Structural diff between two coverage databases.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbDiff {
    pub base_coverage: f64,
    pub head_coverage: f64,
    pub delta: f64,
    pub covergroups: Vec<CoverageDbGroupDiff>,
}

/// Diff of a single covergroup between two coverage databases.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbGroupDiff {
    pub name: String,
    pub base_coverage: Option<f64>,
    pub head_coverage: Option<f64>,
    pub delta: f64,
    pub items: Vec<CoverageDbItemDiff>,
}

/// Diff of a single coverpoint or cross between two coverage databases.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDbItemDiff {
    pub name: String,
    pub kind: CoverItemKind,
    pub base_coverage: Option<f64>,
    pub head_coverage: Option<f64>,
    pub delta: f64,
    pub newly_covered: Vec<String>,
    pub newly_uncovered: Vec<String>,
}

impl CoverageDatabase {
    /// An empty coverage database at [`COVERAGE_DB_FORMAT_VERSION`].
    pub fn new() -> Self {
        Self {
            format_version: COVERAGE_DB_FORMAT_VERSION,
            runs: Vec::new(),
            covergroups: Vec::new(),
        }
    }

    /// Whether the database has no covergroup entries.
    pub fn is_empty(&self) -> bool {
        self.covergroups.is_empty()
    }

    /// Decode a coverage database from JSON, rejecting unsupported format versions.
    pub fn from_json(json: &str) -> Result<Self, CoverageDbError> {
        let mut db: Self = serde_json::from_str(json)?;
        if db.format_version != COVERAGE_DB_FORMAT_VERSION {
            return Err(CoverageDbError::UnsupportedVersion {
                found: db.format_version,
                expected: COVERAGE_DB_FORMAT_VERSION,
            });
        }
        db.sort();
        Ok(db)
    }

    /// Encode this database as compact JSON.
    pub fn to_json(&self) -> Result<String, CoverageDbError> {
        Ok(serde_json::to_string(self)?)
    }

    /// Encode this database as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, CoverageDbError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Read and decode a coverage database from `path`.
    pub fn read_file(path: impl AsRef<Path>) -> Result<Self, CoverageDbError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// Write this coverage database to `path` as pretty-printed JSON ending in a newline.
    pub fn write_file(&self, path: impl AsRef<Path>) -> Result<(), CoverageDbError> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        serde_json::to_writer_pretty(&mut file, self)?;
        file.write_all(b"\n")?;
        file.flush()?;
        Ok(())
    }

    /// Merge `other` into `self`: bins of matching covergroup types add their hit counts.
    pub fn merge(&mut self, other: &Self) {
        self.runs.extend(other.runs.iter().cloned());
        for group in &other.covergroups {
            if let Some(index) = match_group_index(&self.covergroups, &group.name, group.key) {
                self.covergroups[index].merge_from(group);
            } else {
                self.covergroups.push(group.clone());
            }
        }
        self.sort();
    }

    /// Merge all databases in `dbs` into a new [`CoverageDatabase`].
    pub fn merge_all<'a>(dbs: impl IntoIterator<Item = &'a Self>) -> Self {
        let mut merged = Self::new();
        for db in dbs {
            merged.merge(db);
        }
        merged
    }

    /// Filter covergroups whose name contains `substring`.
    pub fn filter_covergroups(&self, substring: &str) -> Self {
        Self {
            format_version: self.format_version,
            runs: self.runs.clone(),
            covergroups: self
                .covergroups
                .iter()
                .filter(|g| g.name.contains(substring))
                .cloned()
                .collect(),
        }
    }

    /// Compute the overall weighted coverage percentage (IEEE 1800-2023 19.9).
    pub fn overall_coverage(&self) -> f64 {
        compute::average_types(
            self.covergroups
                .iter()
                .map(|group| (group_report_score(group), group.weight)),
        )
    }

    /// Convert this database into a [`CoverageReport`].
    pub fn to_report(&self) -> CoverageReport {
        let groups: Vec<CovergroupReport> = self.covergroups.iter().map(group_to_report).collect();
        let coverage = compute::average_types(
            self.covergroups
                .iter()
                .map(|group| (group_report_score(group), group.weight)),
        );
        CoverageReport {
            coverage,
            covergroups: groups,
        }
    }

    /// Compare `self` (base) against `head`.
    pub fn diff(&self, head: &Self) -> CoverageDbDiff {
        let base_report = self.to_report();
        let head_report = head.to_report();
        let mut groups = Vec::new();
        let mut head_matched = vec![false; head.covergroups.len()];

        for (base_idx, base_group) in self.covergroups.iter().enumerate() {
            let base_rep = &base_report.covergroups[base_idx];
            if let Some(head_idx) =
                match_group_index(&head.covergroups, &base_group.name, base_group.key)
            {
                head_matched[head_idx] = true;
                let head_rep = &head_report.covergroups[head_idx];
                let items = diff_items(&base_rep.items, &head_rep.items);
                groups.push(CoverageDbGroupDiff {
                    name: base_rep.name.clone(),
                    base_coverage: Some(base_rep.coverage),
                    head_coverage: Some(head_rep.coverage),
                    delta: head_rep.coverage - base_rep.coverage,
                    items,
                });
            } else {
                let items = diff_items(&base_rep.items, &[]);
                groups.push(CoverageDbGroupDiff {
                    name: base_rep.name.clone(),
                    base_coverage: Some(base_rep.coverage),
                    head_coverage: None,
                    delta: -base_rep.coverage,
                    items,
                });
            }
        }
        for (head_idx, matched) in head_matched.into_iter().enumerate() {
            if !matched {
                let head_rep = &head_report.covergroups[head_idx];
                let items = diff_items(&[], &head_rep.items);
                groups.push(CoverageDbGroupDiff {
                    name: head_rep.name.clone(),
                    base_coverage: None,
                    head_coverage: Some(head_rep.coverage),
                    delta: head_rep.coverage,
                    items,
                });
            }
        }
        groups.sort_by(|a, b| a.name.cmp(&b.name));
        CoverageDbDiff {
            base_coverage: base_report.coverage,
            head_coverage: head_report.coverage,
            delta: head_report.coverage - base_report.coverage,
            covergroups: groups,
        }
    }

    fn sort(&mut self) {
        self.covergroups
            .sort_by(|a, b| (&a.name, a.key).cmp(&(&b.name, b.key)));
    }
}

fn effective_item_ids(items: &[CoverageDbItem]) -> Vec<u32> {
    let mut explicit: FxHashMap<(&str, CoverItemKind), Vec<u32>> = FxHashMap::default();
    for item in items {
        if let Some(id) = item.id {
            explicit
                .entry((item.name.as_str(), item.kind))
                .or_default()
                .push(id);
        }
    }
    let mut next_auto: FxHashMap<(&str, CoverItemKind), u32> = FxHashMap::default();
    items
        .iter()
        .map(|item| {
            if let Some(id) = item.id {
                return id;
            }
            let key = (item.name.as_str(), item.kind);
            let used = explicit.get(&key);
            let counter = next_auto.entry(key).or_insert(0);
            while used.is_some_and(|ids| ids.contains(counter)) {
                *counter += 1;
            }
            let id = *counter;
            *counter += 1;
            id
        })
        .collect()
}

fn diff_items(base: &[CoverItemReport], head: &[CoverItemReport]) -> Vec<CoverageDbItemDiff> {
    let mut diffs = Vec::new();
    let mut head_matched = vec![false; head.len()];
    let mut base_occ: FxHashMap<(&str, CoverItemKind), usize> = FxHashMap::default();
    for b in base {
        let occ = base_occ.entry((b.name.as_str(), b.kind)).or_insert(0);
        let target_occ = *occ;
        *occ += 1;
        let mut seen = 0usize;
        if let Some(idx) = head.iter().position(|h| {
            if h.name == b.name && h.kind == b.kind {
                let matched = seen == target_occ;
                seen += 1;
                matched
            } else {
                false
            }
        }) {
            head_matched[idx] = true;
            let h = &head[idx];
            let (newly_covered, newly_uncovered) = diff_bins(&b.bins, &h.bins);
            diffs.push(CoverageDbItemDiff {
                name: b.name.clone(),
                kind: b.kind,
                base_coverage: Some(b.coverage),
                head_coverage: Some(h.coverage),
                delta: h.coverage - b.coverage,
                newly_covered,
                newly_uncovered,
            });
        } else {
            let newly_uncovered = b
                .bins
                .iter()
                .filter(|bin| bin.kind == BinReportKind::Bins && bin.covered)
                .map(|bin| bin.name.clone())
                .collect();
            diffs.push(CoverageDbItemDiff {
                name: b.name.clone(),
                kind: b.kind,
                base_coverage: Some(b.coverage),
                head_coverage: None,
                delta: -b.coverage,
                newly_covered: Vec::new(),
                newly_uncovered,
            });
        }
    }
    for (idx, matched) in head_matched.into_iter().enumerate() {
        if !matched {
            let h = &head[idx];
            let newly_covered = h
                .bins
                .iter()
                .filter(|bin| bin.kind == BinReportKind::Bins && bin.covered)
                .map(|bin| bin.name.clone())
                .collect();
            diffs.push(CoverageDbItemDiff {
                name: h.name.clone(),
                kind: h.kind,
                base_coverage: None,
                head_coverage: Some(h.coverage),
                delta: h.coverage,
                newly_covered,
                newly_uncovered: Vec::new(),
            });
        }
    }
    diffs
}

fn diff_bins(base: &[BinReport], head: &[BinReport]) -> (Vec<String>, Vec<String>) {
    let base_cov: FxHashMap<&str, bool> = base
        .iter()
        .filter(|b| b.kind == BinReportKind::Bins)
        .map(|b| (b.name.as_str(), b.covered))
        .collect();
    let head_cov: FxHashMap<&str, bool> = head
        .iter()
        .filter(|b| b.kind == BinReportKind::Bins)
        .map(|b| (b.name.as_str(), b.covered))
        .collect();
    let mut newly_covered = Vec::new();
    let mut newly_uncovered = Vec::new();
    for h in head.iter().filter(|b| b.kind == BinReportKind::Bins) {
        if h.covered && !base_cov.get(h.name.as_str()).copied().unwrap_or(false) {
            newly_covered.push(h.name.clone());
        }
    }
    for b in base.iter().filter(|b| b.kind == BinReportKind::Bins) {
        if b.covered && !head_cov.get(b.name.as_str()).copied().unwrap_or(false) {
            newly_uncovered.push(b.name.clone());
        }
    }
    (newly_covered, newly_uncovered)
}

impl CoverageDbGroup {
    pub fn merge_from(&mut self, other: &Self) {
        if self.key == 0 {
            self.key = other.key;
        }
        if self.comment.is_empty() && !other.comment.is_empty() {
            self.comment = other.comment.clone();
        }
        self.merge_instances |= other.merge_instances;
        self.merged_type_scoring |= other.merged_type_scoring;
        self.samples = self.samples.saturating_add(other.samples);
        merge_items(&mut self.items, &other.items);
        let mut seen: FxHashMap<String, usize> = FxHashMap::default();
        for inst in &other.instances {
            let occ = seen.entry(inst.name.clone()).or_insert(0);
            let target_occ = *occ;
            *occ += 1;
            let mut count = 0usize;
            if let Some(existing) = self.instances.iter_mut().find(|i| {
                if i.name == inst.name {
                    let matched = count == target_occ;
                    count += 1;
                    matched
                } else {
                    false
                }
            }) {
                existing.merge_from(inst);
            } else {
                self.instances.push(inst.clone());
            }
        }
    }

    pub(super) fn find_item(
        &self,
        name: &str,
        kind: CoverItemKind,
        occurrence: u32,
    ) -> Option<&CoverageDbItem> {
        let ids = effective_item_ids(&self.items);
        self.items
            .iter()
            .zip(ids)
            .find(|(item, id)| item.name == name && item.kind == kind && *id == occurrence)
            .map(|(item, _)| item)
    }
}

impl CoverageDbInstance {
    pub fn merge_from(&mut self, other: &Self) {
        if self.comment.is_empty() && !other.comment.is_empty() {
            self.comment = other.comment.clone();
        }
        self.at_least = self.at_least.max(other.at_least);
        self.per_instance |= other.per_instance;
        self.get_inst_coverage |= other.get_inst_coverage;
        self.samples = self.samples.saturating_add(other.samples);
        merge_items(&mut self.items, &other.items);
    }
}

fn push_unique_shape(dst: &mut Vec<CoverageDbCrossShape>, shape: CoverageDbCrossShape) {
    if !dst.contains(&shape) {
        dst.push(shape);
    }
}

fn merge_auto_shapes(dst: &mut Vec<CoverageDbCrossShape>, src: &[CoverageDbCrossShape]) {
    for shape in src {
        if !dst.contains(shape) {
            dst.push(shape.clone());
        }
    }
}

/// Compute the total number of distinct automatic cross bins across all live
/// instances of `entry` united with a loaded database cross item `loaded_item`.
pub(super) fn united_cross_auto_with_loaded(
    registry: &Registry,
    entry: &TypeEntry,
    cross: usize,
    live_auto: u128,
    loaded_item: &CoverageDbItem,
) -> u128 {
    let fallback = live_auto.max(u128::from(loaded_item.auto_bin_total));
    if entry.instances.is_empty() || loaded_item.auto_shapes.is_empty() {
        return fallback;
    }
    let descriptor = &entry.descriptor;
    let mut shapes = loaded_item.auto_shapes.clone();
    for shape_idx in compute::shapes(registry, entry) {
        let crossed = compute::crossed(entry, shape_idx, cross);
        if let Some(db_shape) = crossed.to_db_shape(descriptor) {
            push_unique_shape(&mut shapes, db_shape);
        }
    }
    super::cross::union_db_shapes(&shapes, super::MAX_CROSS_WORK)
        .unwrap_or(fallback)
        .max(fallback)
}

impl CoverageDbItem {
    pub fn merge_from(&mut self, other: &Self) {
        if self.id.is_none() && other.id.is_some() {
            self.id = other.id;
        }
        if self.comment.is_empty() && !other.comment.is_empty() {
            self.comment = other.comment.clone();
        }
        if self.coverpoints.is_empty() && !other.coverpoints.is_empty() {
            self.coverpoints = other.coverpoints.clone();
        }
        self.at_least = self.at_least.max(other.at_least);
        merge_bins(&mut self.bins, &other.bins);
        if self.kind == CoverItemKind::Cross {
            merge_bins(&mut self.auto_bins, &other.auto_bins);
            merge_auto_shapes(&mut self.auto_shapes, &other.auto_shapes);
            let shape_union = if self.auto_shapes.is_empty() {
                0
            } else {
                super::cross::union_db_shapes(&self.auto_shapes, super::MAX_CROSS_WORK)
                    .map(|n| u64::try_from(n).unwrap_or(u64::MAX))
                    .unwrap_or(0)
            };
            self.auto_bin_total = shape_union
                .max(self.auto_bin_total)
                .max(other.auto_bin_total)
                .max(self.auto_bins.len() as u64);
        }
    }
}

fn merge_items(dst: &mut Vec<CoverageDbItem>, src: &[CoverageDbItem]) {
    let mut dst_ids = effective_item_ids(dst);
    let src_ids = effective_item_ids(src);
    for (item, src_id) in src.iter().zip(src_ids) {
        if let Some(pos) = dst
            .iter()
            .zip(&dst_ids)
            .position(|(d, &dst_id)| d.name == item.name && d.kind == item.kind && dst_id == src_id)
        {
            dst[pos].merge_from(item);
        } else {
            dst.push(item.clone());
            dst_ids.push(src_id);
        }
    }
}

fn merge_bins(dst: &mut Vec<CoverageDbBin>, src: &[CoverageDbBin]) {
    let mut index: FxHashMap<(String, BinReportKind), usize> = dst
        .iter()
        .enumerate()
        .map(|(i, b)| ((b.name.clone(), b.kind), i))
        .collect();
    for bin in src {
        if let Some(&at) = index.get(&(bin.name.clone(), bin.kind)) {
            dst[at].hits = dst[at].hits.saturating_add(bin.hits);
        } else {
            index.insert((bin.name.clone(), bin.kind), dst.len());
            dst.push(bin.clone());
        }
    }
}

/// Find the index of a covergroup in `groups` matching `(name, key)`.
///
/// Exact non-zero keys always match first so parameterized specializations
/// with the same display name stay distinct. A zero key (such as in a
/// hand-authored database) or a `$unit::` covergroup (whose key includes the
/// source file path) falls back to matching by display name.
pub(super) fn match_group_index(groups: &[CoverageDbGroup], name: &str, key: u64) -> Option<usize> {
    if key != 0
        && let Some(idx) = groups.iter().position(|g| g.key == key)
    {
        return Some(idx);
    }
    let name_fallback = key == 0 || name.starts_with("$unit::");
    if name_fallback {
        return groups.iter().position(|g| g.name == name);
    }
    // Also match a loaded group whose key was omitted (0).
    groups.iter().position(|g| g.key == 0 && g.name == name)
}

/// Whether `group` matches a registered type `(name, key)`.
pub(super) fn group_matches_type(group: &CoverageDbGroup, name: &str, key: u64) -> bool {
    if group.key != 0 && key != 0 && group.key == key {
        return true;
    }
    if group.name != name {
        return false;
    }
    group.key == 0 || key == 0 || name.starts_with("$unit::")
}

/// Compute the score of a standalone [`CoverageDbItem`].
pub(super) fn item_score(item: &CoverageDbItem, weight_override: Option<i32>) -> Score {
    let weight = weight_override.unwrap_or(item.weight);
    let at_least = item.at_least;
    match item.kind {
        CoverItemKind::Coverpoint => {
            let mut parts = Parts::default();
            for bin in item.bins.iter().filter(|b| b.kind == BinReportKind::Bins) {
                parts.total = parts.total.saturating_add(1);
                parts.covered = parts
                    .covered
                    .saturating_add(u64::from(compute::covered(bin.hits, at_least)));
            }
            compute::score_parts(parts, weight)
        }
        CoverItemKind::Cross => {
            let auto_total = item.auto_bin_total.max(item.auto_bins.len() as u64);
            let auto_covered = if at_least <= 0 {
                auto_total
            } else {
                item.auto_bins
                    .iter()
                    .filter(|b| b.kind == BinReportKind::Bins && compute::covered(b.hits, at_least))
                    .count() as u64
            };
            let mut parts = Parts {
                covered: auto_covered,
                total: auto_total,
            };
            for bin in item.bins.iter().filter(|b| b.kind == BinReportKind::Bins) {
                parts.total = parts.total.saturating_add(1);
                parts.covered = parts
                    .covered
                    .saturating_add(u64::from(compute::covered(bin.hits, at_least)));
            }
            compute::score_parts(parts, weight)
        }
    }
}

/// Compute the merged type-level score of a [`CoverageDbGroup`] directly from its items.
pub(super) fn group_merged_score(group: &CoverageDbGroup) -> Score {
    compute::average_scores(
        group
            .items
            .iter()
            .map(|item| (item_score(item, None), item.weight)),
        group.weight,
    )
}

/// Compute the score of a [`CoverageDbInstance`].
fn instance_score(instance: &CoverageDbInstance) -> (Score, Parts) {
    let mut parts = Parts::default();
    let score = compute::average_scores(
        instance.items.iter().map(|item| {
            let s = item_score(item, None);
            parts.covered = parts.covered.saturating_add(s.parts.covered);
            parts.total = parts.total.saturating_add(s.parts.total);
            (s, item.weight)
        }),
        instance.weight,
    );
    (score, parts)
}

/// Compute the covergroup score for reporting a [`CoverageDbGroup`], respecting
/// `merge_instances` and `merged_type_scoring` when per-instance records exist.
fn group_report_score(group: &CoverageDbGroup) -> Score {
    if group.merge_instances || group.merged_type_scoring || group.instances.is_empty() {
        return group_merged_score(group);
    }
    let mut parts = Parts::default();
    let mut score = compute::average_scores(
        group.instances.iter().map(|inst| {
            let (s, p) = instance_score(inst);
            parts.covered = parts.covered.saturating_add(p.covered);
            parts.total = parts.total.saturating_add(p.total);
            (s, inst.weight)
        }),
        group.weight,
    );
    if score.contributes {
        score.parts = parts;
    }
    score
}

/// Convert a [`CoverageDbItem`] to a [`CoverItemReport`].
fn item_to_report(item: &CoverageDbItem, score: Score) -> CoverItemReport {
    let at_least = item.at_least;
    let mut bins: Vec<BinReport> = item
        .bins
        .iter()
        .map(|b| BinReport {
            name: b.name.clone(),
            kind: b.kind,
            hits: b.hits,
            covered: compute::covered(b.hits, at_least),
        })
        .collect();
    let omitted_bins = if item.kind == CoverItemKind::Cross {
        bins.extend(item.auto_bins.iter().map(|b| BinReport {
            name: b.name.clone(),
            kind: b.kind,
            hits: b.hits,
            covered: compute::covered(b.hits, at_least),
        }));
        item.auto_bin_total
            .saturating_sub(item.auto_bins.len() as u64)
    } else {
        0
    };
    CoverItemReport {
        name: item.name.clone(),
        kind: item.kind,
        coverpoints: item.coverpoints.clone(),
        comment: item.comment.clone(),
        weight: item.weight,
        goal: item.goal,
        at_least,
        coverage: score.coverage,
        covered: score.parts.covered,
        total: score.parts.total,
        bins,
        omitted_bins,
    }
}

/// Convert a standalone [`CoverageDbGroup`] to a [`CovergroupReport`].
pub(super) fn group_to_report(group: &CoverageDbGroup) -> CovergroupReport {
    group_to_report_inner(group, false)
}

/// Convert a loaded [`CoverageDbGroup`] to a [`CovergroupReport`], applying
/// merged type-level scoring (IEEE 1800-2023 19.9) so unmatched loaded groups
/// agree with `$get_coverage()` and exported databases.
pub(super) fn loaded_group_to_report(group: &CoverageDbGroup) -> CovergroupReport {
    group_to_report_inner(group, true)
}

fn group_to_report_inner(group: &CoverageDbGroup, force_merged_type: bool) -> CovergroupReport {
    let group_score = if force_merged_type {
        group_merged_score(group)
    } else {
        group_report_score(group)
    };
    let group_item_ids = effective_item_ids(&group.items);
    let inst_item_ids: Vec<Vec<u32>> = group
        .instances
        .iter()
        .map(|inst| effective_item_ids(&inst.items))
        .collect();
    let item_scores: Vec<Score> = if force_merged_type
        || group.merge_instances
        || group.merged_type_scoring
        || group.instances.is_empty()
    {
        group
            .items
            .iter()
            .map(|item| item_score(item, None))
            .collect()
    } else {
        group
            .items
            .iter()
            .zip(&group_item_ids)
            .map(|(item, &item_id)| {
                let mut parts = Parts::default();
                let mut avg = compute::average_scores(
                    group
                        .instances
                        .iter()
                        .zip(&inst_item_ids)
                        .filter_map(|(inst, ids)| {
                            let inst_item = inst
                                .items
                                .iter()
                                .zip(ids)
                                .find(|(i, id)| {
                                    i.name == item.name && i.kind == item.kind && **id == item_id
                                })
                                .map(|(i, _)| i)?;
                            let s = item_score(inst_item, None);
                            parts.covered = parts.covered.saturating_add(s.parts.covered);
                            parts.total = parts.total.saturating_add(s.parts.total);
                            Some((s, inst_item.weight))
                        }),
                    item.weight,
                );
                if avg.contributes {
                    avg.parts = parts;
                }
                avg
            })
            .collect()
    };
    let items: Vec<CoverItemReport> = group
        .items
        .iter()
        .zip(&item_scores)
        .map(|(item, &score)| item_to_report(item, score))
        .collect();
    let instances = group
        .instances
        .iter()
        .zip(&inst_item_ids)
        .map(|(inst, ids)| {
            let takes_type = group.merge_instances && !inst.get_inst_coverage;
            let (inst_score, _) = if takes_type {
                (group_score, group_score.parts)
            } else {
                instance_score(inst)
            };
            let inst_items = inst
                .items
                .iter()
                .zip(ids)
                .map(|(item, &inst_id)| {
                    let s = if takes_type {
                        group
                            .items
                            .iter()
                            .zip(&group_item_ids)
                            .zip(&item_scores)
                            .find(|((gi, gi_id), _)| {
                                gi.name == item.name && gi.kind == item.kind && **gi_id == inst_id
                            })
                            .map(|(_, &s)| s)
                            .unwrap_or_else(|| item_score(item, None))
                    } else {
                        item_score(item, None)
                    };
                    item_to_report(item, s)
                })
                .collect();
            CovergroupInstanceReport {
                name: inst.name.clone(),
                comment: inst.comment.clone(),
                weight: inst.weight,
                goal: inst.goal,
                at_least: inst.at_least,
                per_instance: inst.per_instance,
                collecting: false,
                live: false,
                samples: inst.samples,
                coverage: inst_score.coverage,
                covered: inst_score.parts.covered,
                total: inst_score.parts.total,
                items: inst_items,
            }
        })
        .collect();
    CovergroupReport {
        name: group.name.clone(),
        comment: group.comment.clone(),
        weight: group.weight,
        goal: group.goal,
        merge_instances: group.merge_instances,
        coverage: group_score.coverage,
        covered: group_score.parts.covered,
        total: group_score.parts.total,
        items,
        instances,
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn bin_kind(kind: BinKind) -> BinReportKind {
    match kind {
        BinKind::Bins => BinReportKind::Bins,
        BinKind::Ignore => BinReportKind::Ignore,
        BinKind::Illegal => BinReportKind::Illegal,
    }
}

fn extract_instance_item_point(
    registry: &Registry,
    instance: &Instance,
    point_index: usize,
) -> CoverageDbItem {
    let descriptor = &registry.types[instance.ty as usize].descriptor;
    let point = &descriptor.points[point_index];
    let point_options = &instance.options.items[point_index];
    let at_least = instance.options.at_least(point_index);
    let (listed, _) = report::listed(registry, instance, point_index);
    let bins = listed
        .into_iter()
        .map(|bin| CoverageDbBin {
            name: bin_name(point, &bin.id),
            kind: bin.kind,
            hits: bin.hits,
        })
        .collect();
    CoverageDbItem {
        name: point.name.clone(),
        kind: CoverItemKind::Coverpoint,
        id: descriptor.item_db_id(point_index),
        coverpoints: Vec::new(),
        comment: text(&point_options.comment),
        weight: point_options.weight,
        goal: point_options.goal,
        at_least,
        bins,
        auto_bins: Vec::new(),
        auto_bin_total: 0,
        auto_shapes: Vec::new(),
    }
}

fn extract_instance_item_cross(
    registry: &Registry,
    instance: &Instance,
    cross_index: usize,
) -> CoverageDbItem {
    let descriptor = &registry.types[instance.ty as usize].descriptor;
    let declared = &descriptor.crosses[cross_index];
    let item_index = descriptor.points.len() + cross_index;
    let options = &instance.options.items[item_index];
    let at_least = instance.options.at_least(item_index);
    let mut bins = Vec::new();
    let mut auto_bins = Vec::new();
    let mut auto_bin_total = 0u64;
    let mut auto_shapes = Vec::new();
    if let Some(shape) = compute::shape(registry, instance) {
        let crossed = super::cross::Crossed {
            cross: &shape.crosses[cross_index],
            points: &shape.points,
        };
        for (bin, bin_shape) in declared.bins.iter().zip(&crossed.cross.bins) {
            if !bin_shape.empty {
                bins.push(CoverageDbBin {
                    name: bin.name.clone(),
                    kind: bin_kind(bin.kind),
                    hits: instance.counts[bin_shape.counter as usize],
                });
            }
        }
        let mut sampled: Vec<(u128, u64)> = instance.crosses[cross_index]
            .iter()
            .map(|(&k, &h)| (k, h))
            .collect();
        sampled.sort_unstable();
        for (key, hits) in sampled {
            auto_bins.push(CoverageDbBin {
                name: crossed.name(descriptor, crossed.cross.product(key)),
                kind: BinReportKind::Bins,
                hits,
            });
        }
        auto_bin_total = u64::try_from(crossed.cross.auto_bins).unwrap_or(u64::MAX);
        if let Some(db_shape) = crossed.to_db_shape(descriptor) {
            auto_shapes.push(db_shape);
        }
    }
    CoverageDbItem {
        name: declared.name.clone(),
        kind: CoverItemKind::Cross,
        id: descriptor.item_db_id(item_index),
        coverpoints: declared
            .points
            .iter()
            .map(|&p| descriptor.points[p as usize].name.clone())
            .collect(),
        comment: text(&options.comment),
        weight: options.weight,
        goal: options.goal,
        at_least,
        bins,
        auto_bins,
        auto_bin_total,
        auto_shapes,
    }
}

fn extract_type(registry: &Registry, entry: &TypeEntry, unions: &[u128]) -> CoverageDbGroup {
    let descriptor = &entry.descriptor;
    let mut items = Vec::with_capacity(descriptor.items());
    for (point_index, point) in descriptor.points.iter().enumerate() {
        let options = &entry.options.items[point_index];
        let at_least = compute::merged_at_least(registry, entry, point_index);
        let mut bins: Vec<CoverageDbBin> = Vec::new();
        let mut at: FxHashMap<(String, BinReportKind), usize> = FxHashMap::default();
        for &inst_idx in &entry.instances {
            let (listed, _) = report::listed(
                registry,
                &registry.instances[inst_idx as usize],
                point_index,
            );
            for bin in listed {
                let name = bin_name(point, &bin.id);
                let key = (name.clone(), bin.kind);
                match at.get(&key) {
                    Some(&idx) => bins[idx].hits = bins[idx].hits.saturating_add(bin.hits),
                    None => {
                        at.insert(key, bins.len());
                        bins.push(CoverageDbBin {
                            name,
                            kind: bin.kind,
                            hits: bin.hits,
                        });
                    }
                }
            }
        }
        items.push(CoverageDbItem {
            name: point.name.clone(),
            kind: CoverItemKind::Coverpoint,
            id: descriptor.item_db_id(point_index),
            coverpoints: Vec::new(),
            comment: text(&options.comment),
            weight: options.weight,
            goal: options.goal,
            at_least,
            bins,
            auto_bins: Vec::new(),
            auto_bin_total: 0,
            auto_shapes: Vec::new(),
        });
    }
    let live_shapes = compute::shapes(registry, entry);
    for (cross_index, declared) in descriptor.crosses.iter().enumerate() {
        let item_index = descriptor.points.len() + cross_index;
        let options = &entry.options.items[item_index];
        let at_least = compute::merged_at_least(registry, entry, item_index);
        let mut bins = Vec::new();
        for (bin_index, bin) in declared.bins.iter().enumerate() {
            if let Some(hits) = compute::united_bin(registry, entry, cross_index, bin_index) {
                bins.push(CoverageDbBin {
                    name: bin.name.clone(),
                    kind: bin_kind(bin.kind),
                    hits,
                });
            }
        }
        let sampled = compute::united_hits(registry, entry, cross_index, true);
        let auto_bins = sampled
            .iter()
            .map(|hit| {
                let crossed = compute::crossed(entry, hit.shape, cross_index);
                CoverageDbBin {
                    name: crossed.name(descriptor, crossed.cross.product(hit.key)),
                    kind: BinReportKind::Bins,
                    hits: hit.hits,
                }
            })
            .collect();
        let auto_bin_total =
            u64::try_from(unions.get(cross_index).copied().unwrap_or(0)).unwrap_or(u64::MAX);
        let mut auto_shapes = Vec::new();
        for &shape_idx in &live_shapes {
            let crossed = compute::crossed(entry, shape_idx, cross_index);
            if let Some(db_shape) = crossed.to_db_shape(descriptor) {
                push_unique_shape(&mut auto_shapes, db_shape);
            }
        }
        items.push(CoverageDbItem {
            name: declared.name.clone(),
            kind: CoverItemKind::Cross,
            id: descriptor.item_db_id(item_index),
            coverpoints: declared
                .points
                .iter()
                .map(|&p| descriptor.points[p as usize].name.clone())
                .collect(),
            comment: text(&options.comment),
            weight: options.weight,
            goal: options.goal,
            at_least,
            bins,
            auto_bins,
            auto_bin_total,
            auto_shapes,
        });
    }
    let mut instances: Vec<CoverageDbInstance> = Vec::new();
    let mut total_samples = 0u64;
    for &inst_idx in &entry.instances {
        let inst = &registry.instances[inst_idx as usize];
        total_samples = total_samples.saturating_add(inst.samples);
        let mut inst_items = Vec::with_capacity(descriptor.items());
        for point_index in 0..descriptor.points.len() {
            inst_items.push(extract_instance_item_point(registry, inst, point_index));
        }
        for cross_index in 0..descriptor.crosses.len() {
            inst_items.push(extract_instance_item_cross(registry, inst, cross_index));
        }
        let inst_record = CoverageDbInstance {
            name: text(&inst.options.name),
            comment: text(&inst.options.comment),
            weight: inst.options.weight,
            goal: inst.options.goal,
            at_least: inst.options.at_least,
            per_instance: inst.options.per_instance,
            get_inst_coverage: inst.options.get_inst_coverage,
            samples: inst.samples,
            items: inst_items,
        };
        instances.push(inst_record);
    }
    let mut group = CoverageDbGroup {
        name: descriptor.name.clone(),
        key: entry.key,
        comment: text(&entry.options.comment),
        weight: entry.options.weight,
        goal: entry.options.goal,
        merge_instances: entry.options.merge_instances,
        merged_type_scoring: false,
        samples: total_samples,
        items,
        instances,
    };
    if let Some(loaded) = registry.loaded_for(entry) {
        let mut merged = loaded.clone();
        // Live type options take precedence over loaded metadata, while loaded
        // databases always contribute merged type-level coverage (19.9).
        merged.key = entry.key;
        merged.weight = entry.options.weight;
        merged.goal = entry.options.goal;
        if !group.comment.is_empty() {
            merged.comment = group.comment.clone();
        }
        merged.merge_instances = entry.options.merge_instances;
        merged.merged_type_scoring = true;
        if !entry.instances.is_empty() {
            merged.merge_from(&group);
        }
        let merged_ids = effective_item_ids(&merged.items);
        let live_ids = effective_item_ids(&group.items);
        for (live_item, live_id) in group.items.iter().zip(live_ids) {
            if let Some(pos) = merged.items.iter().zip(&merged_ids).position(|(i, &mid)| {
                i.name == live_item.name && i.kind == live_item.kind && mid == live_id
            }) {
                let item = &mut merged.items[pos];
                item.weight = live_item.weight;
                item.goal = live_item.goal;
                if !live_item.comment.is_empty() {
                    item.comment = live_item.comment.clone();
                }
            }
        }
        group = merged;
    }
    group
}

/// Export the current simulation coverage (live instances merged with any
/// loaded coverage databases) as a [`CoverageDatabase`].
pub(super) fn extract(registry: &Registry) -> CoverageDatabase {
    let mut db = CoverageDatabase {
        format_version: COVERAGE_DB_FORMAT_VERSION,
        runs: vec![CoverageDbRun {
            name: None,
            tool_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }],
        covergroups: Vec::new(),
    };
    let mut found = 0u64;
    for entry in &registry.types {
        if entry.instances.is_empty() && registry.loaded_for(entry).is_none() {
            continue;
        }
        let unions = compute::unions(registry, entry, &mut found);
        db.covergroups.push(extract_type(registry, entry, &unions));
    }
    for loaded in registry.unmatched_loaded() {
        let mut group = loaded.clone();
        group.merged_type_scoring = true;
        db.covergroups.push(group);
    }
    db.sort();
    db
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use num_bigint::BigUint;

    use crate::Heap;
    use crate::coverage::{
        BinDescriptor, BinReportKind, BinValues, Constant, CoverItemKind, CoverageDatabase,
        CoverageDbError, CrossDescriptor, Operand, PointDescriptor, PointType, RangeDescriptor,
        TypeDescriptor, ValueType, type_key,
    };

    fn pt(width: u32) -> PointType {
        PointType {
            width,
            signed: false,
            four_state: false,
            members: Vec::new(),
            real: None,
        }
    }

    fn val(v: u64) -> RangeDescriptor {
        RangeDescriptor::Value(Operand::Constant(Constant {
            ty: ValueType {
                width: 32,
                signed: false,
                real: None,
            },
            value: BigUint::from(v),
            mask: BigUint::ZERO,
        }))
    }

    fn simple_type(name: &str) -> (u64, Arc<TypeDescriptor>) {
        let mut desc = TypeDescriptor::new(name);
        let mut p = PointDescriptor::new("cp", pt(2));
        p.bins.push(BinDescriptor::new(
            "lo",
            BinValues::ranges(vec![val(0), val(1)]),
        ));
        p.bins.push(BinDescriptor::new(
            "hi",
            BinValues::ranges(vec![val(2), val(3)]),
        ));
        desc.points.push(p);
        let q = PointDescriptor::new("cw", pt(1));
        desc.points.push(q);
        desc.crosses.push(CrossDescriptor::new("x", vec![0, 1]));
        let key = type_key(&format!("$covergroup::{name}"));
        (key, Arc::new(desc))
    }

    fn run_sample(heap: &mut Heap, handle: u32, cp: u64, cw: u64) {
        heap.cover_point(1, 0, cp, 0);
        heap.cover_point(2, 0, cw, 0);
        assert_eq!(heap.cover_sample_end(handle), 0);
    }

    #[test]
    fn roundtrip_merge_and_live_load_preserve_instance_isolation() {
        let (key, desc) = simple_type("Top.cg");

        // Run 1: samples (lo, auto[0]) -> cp=50%, cw=50%, x=25% => group=(50+50+25)/3
        let mut h1 = Heap::default();
        h1.register_cover_type(key, Arc::clone(&desc));
        let c1 = h1.new_cover_instance(key, 0, 100);
        assert_eq!(h1.cover_build(c1), 0);
        run_sample(&mut h1, c1, 0, 0);

        let db1 = h1.coverage_database();
        let json = db1.to_json_pretty().unwrap();
        let decoded = CoverageDatabase::from_json(&json).unwrap();
        assert_eq!(decoded, db1);
        assert_eq!(decoded.to_report().coverage, h1.coverage_report().coverage);

        // Run 2: loads db1 BEFORE constructing c2, then samples (hi, auto[1]).
        let mut h2 = Heap::default();
        h2.load_coverage_database(decoded.clone());
        // Even before registering Top.cg, overall coverage reflects loaded DB.
        assert!((h2.overall_coverage() - h1.overall_coverage()).abs() < 1e-9);

        h2.register_cover_type(key, Arc::clone(&desc));
        // Type coverage before any live instance reflects loaded DB (1/2, 1/2, 1/4).
        let (cov_before, covered_before, total_before) = h2.type_coverage(key, 0);
        assert!((cov_before - h1.overall_coverage()).abs() < 1e-9);
        assert_eq!((covered_before, total_before), (3, 8));

        let c2 = h2.new_cover_instance(key, 0, 100);
        assert_eq!(h2.cover_build(c2), 0);
        run_sample(&mut h2, c2, 2, 1);

        // IEEE 1800-2023 19.9: $load_coverage_db does not affect live instance coverage.
        let (inst_cov, inst_covered, inst_total) = h2.inst_coverage(c2, 0);
        assert_eq!((inst_covered, inst_total), (3, 8));
        assert!((inst_cov - (50.0 + 50.0 + 25.0) / 3.0).abs() < 1e-9);

        // Type coverage merges loaded DB (lo, auto[0], <lo,auto[0]>) + live (hi, auto[1], <hi,auto[1]>):
        // cp=2/2 (100%), cw=2/2 (100%), x=2/4 (50%) => (100 + 100 + 50)/3 = 83.333...%
        let (type_cov, type_covered, type_total) = h2.type_coverage(key, 0);
        assert_eq!((type_covered, type_total), (6, 8));
        assert!((type_cov - (100.0 + 100.0 + 50.0) / 3.0).abs() < 1e-9);
        assert!((h2.overall_coverage() - type_cov).abs() < 1e-9);

        // Offline merge of Run 1 DB + standalone Run 2 DB yields identical type coverage.
        let mut h2_fresh = Heap::default();
        h2_fresh.register_cover_type(key, Arc::clone(&desc));
        let c2f = h2_fresh.new_cover_instance(key, 0, 100);
        assert_eq!(h2_fresh.cover_build(c2f), 0);
        run_sample(&mut h2_fresh, c2f, 2, 1);
        let db2 = h2_fresh.coverage_database();

        let merged = CoverageDatabase::merge_all([&db1, &db2]);
        let merged_rep = merged.to_report();
        assert!((merged_rep.coverage - type_cov).abs() < 1e-9);
        assert_eq!(merged_rep.covergroups[0].covered, 6);
        assert_eq!(merged_rep.covergroups[0].total, 8);
        assert_eq!(
            merged_rep.covergroups[0].items[2].kind,
            CoverItemKind::Cross
        );
        assert_eq!(merged_rep.covergroups[0].items[2].covered, 2);
        assert_eq!(merged_rep.covergroups[0].items[2].total, 4);
        assert_eq!(merged_rep.covergroups[0].items[2].omitted_bins, 2);

        // Diff from Run 1 to merged reports newly covered bins.
        let diff = db1.diff(&merged);
        assert!(diff.delta > 40.0);
        assert_eq!(diff.covergroups[0].items[0].newly_covered, vec!["hi"]);
        assert_eq!(diff.covergroups[0].items[1].newly_covered, vec!["auto[1]"]);
        assert_eq!(
            diff.covergroups[0].items[2].newly_covered,
            vec!["<hi,auto[1]>"]
        );
        assert!(diff.covergroups[0].items[0].newly_uncovered.is_empty());
    }

    #[test]
    fn rejects_unsupported_format_version() {
        let err =
            CoverageDatabase::from_json(r#"{"formatVersion":99,"covergroups":[]}"#).unwrap_err();
        assert!(matches!(
            err,
            CoverageDbError::UnsupportedVersion {
                found: 99,
                expected: 1
            }
        ));
    }

    #[test]
    fn hand_authored_zero_key_matches_live_type_by_name() {
        let (key, desc) = simple_type("Top.cg");
        let db = CoverageDatabase::from_json(
            r#"{
                "formatVersion": 1,
                "covergroups": [{
                    "name": "Top.cg",
                    "items": [{
                        "name": "cp",
                        "kind": "coverpoint",
                        "bins": [
                            {"name": "lo", "kind": "bins", "hits": 3},
                            {"name": "hi", "kind": "bins", "hits": 0}
                        ]
                    }]
                }]
            }"#,
        )
        .unwrap();
        let mut h = Heap::default();
        h.load_coverage_database(db);
        h.register_cover_type(key, desc);
        let (cov, covered, total) = h.type_coverage(key, 1);
        assert_eq!((covered, total), (1, 2));
        assert!((cov - 50.0).abs() < 1e-9);
        assert_eq!(
            h.coverage_report().covergroups[0].items[0].bins[0].kind,
            BinReportKind::Bins
        );
    }

    #[test]
    fn key_serializes_losslessly_as_decimal_string_and_accepts_integers() {
        let key = type_key("$covergroup::Top::cg");
        assert!(key > (1u64 << 53), "expected key above 2^53: {key}");
        let mut desc = TypeDescriptor::new("Top.cg");
        let mut p = PointDescriptor::new("cp", pt(2));
        p.bins
            .push(BinDescriptor::new("lo", BinValues::ranges(vec![val(0)])));
        desc.points.push(p);

        let mut h = Heap::default();
        h.register_cover_type(key, Arc::new(desc));
        let inst = h.new_cover_instance(key, 0, 100);
        assert_eq!(h.cover_build(inst), 0);
        let json = h.coverage_database().to_json().unwrap();
        // Serialized as JSON string so JS JSON.parse preserves all 64 bits.
        assert!(
            json.contains(&format!("\"key\":\"{key}\"")),
            "expected string-encoded key in JSON: {json}"
        );
        let decoded = CoverageDatabase::from_json(&json).unwrap();
        assert_eq!(decoded.covergroups[0].key, key);

        // Legacy/hand-authored integer keys also still deserialize.
        let int_json =
            r#"{"formatVersion":1,"covergroups":[{"name":"Top.cg","key":12345,"items":[]}]}"#;
        let int_decoded = CoverageDatabase::from_json(int_json).unwrap();
        assert_eq!(int_decoded.covergroups[0].key, 12345);
    }

    #[test]
    fn exported_db_preserves_loaded_type_level_scoring_with_distinct_instances() {
        use crate::coverage::OptionId;

        let mut desc = TypeDescriptor::new("Top.cg");
        let mut p = PointDescriptor::new("cp", pt(2));
        p.bins.push(BinDescriptor::new(
            "lo",
            BinValues::ranges(vec![val(0), val(1)]),
        ));
        p.bins.push(BinDescriptor::new(
            "hi",
            BinValues::ranges(vec![val(2), val(3)]),
        ));
        desc.points.push(p);
        let key = type_key("$covergroup::Top::cg_loaded_score");
        let desc = Arc::new(desc);

        // Run 1: merge_instances = false, instance `inst_a` hits only `lo` (50%).
        let mut h1 = Heap::default();
        h1.register_cover_type(key, Arc::clone(&desc));
        let c1 = h1.new_cover_instance(key, 0, 100);
        assert_eq!(h1.cover_build(c1), 0);
        let name_a = h1.intern(b"inst_a");
        h1.set_cover_option(c1, 0, OptionId::Name, u64::from(name_a));
        h1.cover_point(1, 0, 0, 0);
        assert_eq!(h1.cover_sample_end(c1), 0);
        let db1 = h1.coverage_database();
        assert!(!db1.covergroups[0].merge_instances);
        assert!(!db1.covergroups[0].merged_type_scoring);
        assert!((db1.overall_coverage() - 50.0).abs() < 1e-9);

        // Run 2: loads db1, creates differently named `inst_b` hitting only `hi` (50%).
        let mut h2 = Heap::default();
        h2.load_coverage_database(db1);
        h2.register_cover_type(key, Arc::clone(&desc));
        let c2 = h2.new_cover_instance(key, 0, 100);
        assert_eq!(h2.cover_build(c2), 0);
        let name_b = h2.intern(b"inst_b");
        h2.set_cover_option(c2, 0, OptionId::Name, u64::from(name_b));
        h2.cover_point(1, 0, 2, 0);
        assert_eq!(h2.cover_sample_end(c2), 0);

        // Live simulator reports 100% type coverage, 50% live instance coverage.
        assert!((h2.overall_coverage() - 100.0).abs() < 1e-9);
        assert!((h2.inst_coverage(c2, 0).0 - 50.0).abs() < 1e-9);

        // Exported DB preserves the 100% type-level score AND keeps per-instance 50% scores.
        let db2 = h2.coverage_database();
        let db2 = CoverageDatabase::from_json(&db2.to_json().unwrap()).unwrap();
        let rep2 = db2.to_report();
        assert!((db2.overall_coverage() - 100.0).abs() < 1e-9);
        assert!((rep2.coverage - 100.0).abs() < 1e-9);
        assert!(!rep2.covergroups[0].merge_instances);
        assert!((rep2.covergroups[0].coverage - 100.0).abs() < 1e-9);
        assert_eq!(rep2.covergroups[0].instances.len(), 2);
        assert!((rep2.covergroups[0].instances[0].coverage - 50.0).abs() < 1e-9);
        assert!((rep2.covergroups[0].instances[1].coverage - 50.0).abs() < 1e-9);
    }

    #[test]
    fn merging_cross_runs_with_different_constructor_ranges_computes_exact_union() {
        use crate::coverage::{BinArray, Bound, InputDescriptor};

        // 3 coverpoints with open bin arrays over `[lo:hi]`, crossed together with
        // `merge_instances = true`: Run 1 has [0:1]^3 = 8 auto bins, Run 2 has
        // [1:2]^3 = 8 auto bins; their union has 8 + 8 - 1 = 15 distinct auto bins.
        let make_desc = || {
            let mut desc = TypeDescriptor::new("Top.cg_var_cross");
            desc.type_options.merge_instances = true;
            desc.inputs.push(InputDescriptor::Integral(ValueType {
                width: 32,
                signed: false,
                real: None,
            }));
            desc.inputs.push(InputDescriptor::Integral(ValueType {
                width: 32,
                signed: false,
                real: None,
            }));
            for name in ["a", "b", "c"] {
                let mut p = PointDescriptor::new(name, pt(4));
                let mut b = BinDescriptor::new(
                    name,
                    BinValues::ranges(vec![RangeDescriptor::Range {
                        low: Bound::Operand(Operand::Input(0)),
                        high: Bound::Operand(Operand::Input(1)),
                    }]),
                );
                b.array = BinArray::Open;
                p.bins.push(b);
                desc.points.push(p);
            }
            desc.crosses.push(CrossDescriptor::new("x", vec![0, 1, 2]));
            Arc::new(desc)
        };

        let key = type_key("$covergroup::Top::cg_var_cross");
        let desc = make_desc();

        let run_one = |lo: u64, hi: u64| {
            let mut h = Heap::default();
            h.register_cover_type(key, Arc::clone(&desc));
            let c = h.new_cover_instance(key, 0, 100);
            h.cover_input(c, 0, 0, lo, 0);
            h.cover_input(c, 1, 0, hi, 0);
            assert_eq!(h.cover_build(c), 0);
            // Sample only the shared tuple (1, 1, 1).
            h.cover_point(1, 0, 1, 0);
            h.cover_point(2, 0, 1, 0);
            h.cover_point(3, 0, 1, 0);
            assert_eq!(h.cover_sample_end(c), 0);
            (h, c)
        };

        let (h1, _) = run_one(0, 1);
        let (h2_standalone, _) = run_one(1, 2);
        let db1 = CoverageDatabase::from_json(&h1.coverage_database().to_json().unwrap()).unwrap();
        let db2 =
            CoverageDatabase::from_json(&h2_standalone.coverage_database().to_json().unwrap())
                .unwrap();

        // Offline merge: union of [0:1]^3 and [1:2]^3 has 15 automatic cross bins, 1 hit.
        let merged = CoverageDatabase::merge_all([&db1, &db2]);
        let merged_rep = merged.to_report();
        let cross_rep = &merged_rep.covergroups[0].items[3];
        assert_eq!(cross_rep.kind, CoverItemKind::Cross);
        assert_eq!(cross_rep.covered, 1);
        assert_eq!(cross_rep.total, 15);
        assert_eq!(cross_rep.omitted_bins, 14);
        assert!((cross_rep.coverage - 100.0 / 15.0).abs() < 1e-9);

        // Live DB load into Run 2 computes the exact same 1/15 cross union.
        let mut h2_live = Heap::default();
        h2_live.load_coverage_database(db1);
        h2_live.register_cover_type(key, Arc::clone(&desc));
        let c2 = h2_live.new_cover_instance(key, 0, 100);
        h2_live.cover_input(c2, 0, 0, 1, 0);
        h2_live.cover_input(c2, 1, 0, 2, 0);
        assert_eq!(h2_live.cover_build(c2), 0);
        h2_live.cover_point(1, 0, 1, 0);
        h2_live.cover_point(2, 0, 1, 0);
        h2_live.cover_point(3, 0, 1, 0);
        assert_eq!(h2_live.cover_sample_end(c2), 0);

        let (live_cross_cov, live_covered, live_total) = h2_live.type_coverage(key, 4);
        assert_eq!((live_covered, live_total), (1, 15));
        assert!((live_cross_cov - 100.0 / 15.0).abs() < 1e-9);
        let live_rep = h2_live.coverage_report();
        assert_eq!(live_rep.covergroups[0].items[3].total, 15);
        assert_eq!(live_rep.covergroups[0].items[3].omitted_bins, 14);
        let exported_rep = h2_live.coverage_database().to_report();
        assert_eq!(exported_rep.covergroups[0].items[3].total, 15);
        assert!((exported_rep.covergroups[0].items[3].coverage - 100.0 / 15.0).abs() < 1e-9);
    }

    #[test]
    fn loaded_coverage_database_round_trips_through_postcard_heap_checkpoint() {
        use crate::coverage::OptionId;

        let (key, desc) = simple_type("Top.cg_postcard");
        assert!(key > (1u64 << 53));

        let mut h1 = Heap::default();
        h1.register_cover_type(key, Arc::clone(&desc));
        let c1 = h1.new_cover_instance(key, 0, 100);
        assert_eq!(h1.cover_build(c1), 0);
        h1.set_cover_option(c1, 0, OptionId::GetInstCoverage, 1);
        run_sample(&mut h1, c1, 0, 0);
        let db1 = h1.coverage_database();

        let mut h2 = Heap::default();
        h2.load_coverage_database(db1.clone());
        h2.register_cover_type(key, Arc::clone(&desc));
        let c2 = h2.new_cover_instance(key, 0, 100);
        assert_eq!(h2.cover_build(c2), 0);
        run_sample(&mut h2, c2, 2, 1);

        let bytes = postcard::to_allocvec(&h2).expect("serialize Heap with loaded coverage DB");
        let restored: Heap =
            postcard::from_bytes(&bytes).expect("deserialize Heap with loaded coverage DB");
        assert_eq!(restored.coverage_report(), h2.coverage_report());
        assert_eq!(restored.coverage_database(), h2.coverage_database());
        assert!((restored.overall_coverage() - h2.overall_coverage()).abs() < 1e-9);
    }

    #[test]
    fn database_report_honors_get_inst_coverage_with_merge_instances() {
        use crate::coverage::OptionId;

        let mut desc = TypeDescriptor::new("Top.cg_inst_cov");
        desc.type_options.merge_instances = true;
        let mut p = PointDescriptor::new("cp", pt(2));
        p.bins.push(BinDescriptor::new(
            "lo",
            BinValues::ranges(vec![val(0), val(1)]),
        ));
        p.bins.push(BinDescriptor::new(
            "hi",
            BinValues::ranges(vec![val(2), val(3)]),
        ));
        desc.points.push(p);
        let key = type_key("$covergroup::Top::cg_inst_cov");
        let desc = Arc::new(desc);

        let mut h = Heap::default();
        h.register_cover_type(key, Arc::clone(&desc));
        let c1 = h.new_cover_instance(key, 0, 100);
        assert_eq!(h.cover_build(c1), 0);
        let n1 = h.intern(b"own");
        h.set_cover_option(c1, 0, OptionId::Name, u64::from(n1));
        h.set_cover_option(c1, 0, OptionId::GetInstCoverage, 1);
        h.cover_point(1, 0, 0, 0);
        assert_eq!(h.cover_sample_end(c1), 0);

        let c2 = h.new_cover_instance(key, 0, 100);
        assert_eq!(h.cover_build(c2), 0);
        let n2 = h.intern(b"merged");
        h.set_cover_option(c2, 0, OptionId::Name, u64::from(n2));
        h.cover_point(1, 0, 2, 0);
        assert_eq!(h.cover_sample_end(c2), 0);

        let live_rep = h.coverage_report();
        let db = CoverageDatabase::from_json(&h.coverage_database().to_json().unwrap()).unwrap();
        let db_rep = db.to_report();

        // Both live and DB reports show 100% merged type coverage, 50% for `own`
        // (option.get_inst_coverage = 1), and 100% for `merged` (takes type score).
        for rep in [&live_rep, &db_rep] {
            let cg = &rep.covergroups[0];
            assert!((cg.coverage - 100.0).abs() < 1e-9);
            assert_eq!(cg.instances.len(), 2);
            assert_eq!(cg.instances[0].name, "own");
            assert!((cg.instances[0].coverage - 50.0).abs() < 1e-9);
            assert!((cg.instances[0].items[0].coverage - 50.0).abs() < 1e-9);
            assert_eq!(cg.instances[1].name, "merged");
            assert!((cg.instances[1].coverage - 100.0).abs() < 1e-9);
            assert!((cg.instances[1].items[0].coverage - 100.0).abs() < 1e-9);
        }
    }

    #[test]
    fn same_named_live_instances_stay_separate_on_export() {
        use crate::coverage::OptionId;

        let mut desc = TypeDescriptor::new("Top.cg_same_name");
        let mut p = PointDescriptor::new("cp", pt(2));
        p.bins.push(BinDescriptor::new(
            "lo",
            BinValues::ranges(vec![val(0), val(1)]),
        ));
        p.bins.push(BinDescriptor::new(
            "hi",
            BinValues::ranges(vec![val(2), val(3)]),
        ));
        desc.points.push(p);
        let key = type_key("$covergroup::Top::cg_same_name");
        let desc = Arc::new(desc);

        let make_run = || {
            let mut h = Heap::default();
            h.register_cover_type(key, Arc::clone(&desc));
            let c1 = h.new_cover_instance(key, 0, 100);
            assert_eq!(h.cover_build(c1), 0);
            let n1 = h.intern(b"dup");
            h.set_cover_option(c1, 0, OptionId::Name, u64::from(n1));
            h.cover_point(1, 0, 0, 0);
            assert_eq!(h.cover_sample_end(c1), 0);

            let c2 = h.new_cover_instance(key, 0, 100);
            assert_eq!(h.cover_build(c2), 0);
            let n2 = h.intern(b"dup");
            h.set_cover_option(c2, 0, OptionId::Name, u64::from(n2));
            h.cover_point(1, 0, 2, 0);
            assert_eq!(h.cover_sample_end(c2), 0);
            h
        };

        let h1 = make_run();
        assert!((h1.overall_coverage() - 50.0).abs() < 1e-9);

        let db1 = CoverageDatabase::from_json(&h1.coverage_database().to_json().unwrap()).unwrap();
        let rep1 = db1.to_report();
        assert!((db1.overall_coverage() - 50.0).abs() < 1e-9);
        assert_eq!(rep1.covergroups[0].instances.len(), 2);
        assert!((rep1.covergroups[0].instances[0].coverage - 50.0).abs() < 1e-9);
        assert!((rep1.covergroups[0].instances[1].coverage - 50.0).abs() < 1e-9);

        // Merging two identical runs with duplicate instance names keeps each slot aligned
        // instead of collapsing both instances into the first one.
        let h2 = make_run();
        let db2 = h2.coverage_database();
        let merged = CoverageDatabase::merge_all([&db1, &db2]);
        let merged_rep = merged.to_report();
        assert!((merged.overall_coverage() - 50.0).abs() < 1e-9);
        assert_eq!(merged_rep.covergroups[0].instances.len(), 2);
        assert!((merged_rep.covergroups[0].instances[0].coverage - 50.0).abs() < 1e-9);
        assert!((merged_rep.covergroups[0].instances[1].coverage - 50.0).abs() < 1e-9);
    }

    #[test]
    fn overridden_coverpoints_with_same_name_stay_distinct_in_db_merge_load_and_report() {
        // Simulates `covergroup extends` where base `cp` (1 bin `{0}`, weight 0 hidden)
        // is retained alongside overriding `cp` (2 bins `{0}` and `{1}`, weight 1).
        let mut desc = TypeDescriptor::new("D.cg");
        let mut base_cp = PointDescriptor::new("cp", pt(2));
        base_cp.type_options.weight = 0;
        base_cp
            .bins
            .push(BinDescriptor::new("b0", BinValues::ranges(vec![val(0)])));
        let mut derived_cp = PointDescriptor::new("cp", pt(2));
        derived_cp
            .bins
            .push(BinDescriptor::new("d0", BinValues::ranges(vec![val(0)])));
        derived_cp
            .bins
            .push(BinDescriptor::new("d1", BinValues::ranges(vec![val(1)])));
        desc.points.push(base_cp);
        desc.points.push(derived_cp);
        let key = type_key("$covergroup::D::cg_override_cp");
        let desc = Arc::new(desc);

        // Run 1: hits 0 on both points -> base cp = 100% (1/1), derived cp = 50% (1/2).
        let mut h1 = Heap::default();
        h1.register_cover_type(key, Arc::clone(&desc));
        let c1 = h1.new_cover_instance(key, 0, 100);
        assert_eq!(h1.cover_build(c1), 0);
        h1.set_cover_option(c1, 1, crate::coverage::OptionId::Weight, 0);
        h1.cover_point(1, 0, 0, 0);
        h1.cover_point(2, 0, 0, 0);
        assert_eq!(h1.cover_sample_end(c1), 0);

        let db1 = CoverageDatabase::from_json(&h1.coverage_database().to_json().unwrap()).unwrap();
        assert_eq!(db1.covergroups[0].items.len(), 2);
        assert_eq!(db1.covergroups[0].items[0].id, Some(0));
        assert_eq!(db1.covergroups[0].items[1].id, Some(1));
        let rep1 = db1.to_report();
        assert!((rep1.covergroups[0].items[0].coverage - 100.0).abs() < 1e-9);
        assert!((rep1.covergroups[0].items[1].coverage - 50.0).abs() < 1e-9);
        assert!((rep1.covergroups[0].coverage - 50.0).abs() < 1e-9);

        // Load db1 into a fresh simulator with no new samples: derived `cp` (item 2)
        // must score 50% from its own loaded bins, not 100% from hidden base `cp`.
        let mut h2 = Heap::default();
        h2.load_coverage_database(db1.clone());
        h2.register_cover_type(key, Arc::clone(&desc));
        let (base_cov, base_c, base_t) = h2.type_coverage(key, 1);
        let (derived_cov, derived_c, derived_t) = h2.type_coverage(key, 2);
        assert_eq!((base_c, base_t), (1, 1));
        assert!((base_cov - 100.0).abs() < 1e-9);
        assert_eq!((derived_c, derived_t), (1, 2));
        assert!((derived_cov - 50.0).abs() < 1e-9);
        let live_rep = h2.coverage_report();
        assert!((live_rep.covergroups[0].items[0].coverage - 100.0).abs() < 1e-9);
        assert!((live_rep.covergroups[0].items[1].coverage - 50.0).abs() < 1e-9);
        assert!((live_rep.covergroups[0].coverage - 50.0).abs() < 1e-9);

        // Run 2 hits `1` on derived `cp` (covering `d1`): offline merge reaches 100%
        // on derived `cp` without conflating base `b0` with derived `d0`/`d1`.
        let mut h_r2 = Heap::default();
        h_r2.register_cover_type(key, Arc::clone(&desc));
        let c_r2 = h_r2.new_cover_instance(key, 0, 100);
        assert_eq!(h_r2.cover_build(c_r2), 0);
        h_r2.set_cover_option(c_r2, 1, crate::coverage::OptionId::Weight, 0);
        h_r2.cover_point(1, 0, 1, 0);
        h_r2.cover_point(2, 0, 1, 0);
        assert_eq!(h_r2.cover_sample_end(c_r2), 0);
        let db2 = h_r2.coverage_database();

        let merged = CoverageDatabase::merge_all([&db1, &db2]);
        assert_eq!(merged.covergroups[0].items.len(), 2);
        let merged_rep = merged.to_report();
        assert_eq!(merged_rep.covergroups[0].items[0].bins.len(), 1);
        assert_eq!(merged_rep.covergroups[0].items[1].bins.len(), 2);
        assert!((merged_rep.covergroups[0].items[1].coverage - 100.0).abs() < 1e-9);
        let diff = db1.diff(&merged);
        assert_eq!(diff.covergroups[0].items.len(), 2);
        assert!(diff.covergroups[0].items[0].newly_covered.is_empty());
        assert_eq!(diff.covergroups[0].items[1].newly_covered, vec!["d1"]);
    }

    #[test]
    fn unmatched_loaded_group_report_matches_overall_and_exported_score() {
        use crate::coverage::OptionId;

        let mut desc = TypeDescriptor::new("Other.cg_unmatched");
        let mut p = PointDescriptor::new("cp", pt(2));
        p.bins.push(BinDescriptor::new(
            "lo",
            BinValues::ranges(vec![val(0), val(1)]),
        ));
        p.bins.push(BinDescriptor::new(
            "hi",
            BinValues::ranges(vec![val(2), val(3)]),
        ));
        desc.points.push(p);
        let key = type_key("$covergroup::Other::cg_unmatched");
        let desc = Arc::new(desc);

        // Source run: merge_instances = false, two instances covering opposite halves -> 50%.
        let mut src = Heap::default();
        src.register_cover_type(key, Arc::clone(&desc));
        let c1 = src.new_cover_instance(key, 0, 100);
        assert_eq!(src.cover_build(c1), 0);
        let n1 = src.intern(b"i1");
        src.set_cover_option(c1, 0, OptionId::Name, u64::from(n1));
        src.cover_point(1, 0, 0, 0);
        assert_eq!(src.cover_sample_end(c1), 0);

        let c2 = src.new_cover_instance(key, 0, 100);
        assert_eq!(src.cover_build(c2), 0);
        let n2 = src.intern(b"i2");
        src.set_cover_option(c2, 0, OptionId::Name, u64::from(n2));
        src.cover_point(1, 0, 2, 0);
        assert_eq!(src.cover_sample_end(c2), 0);
        let db = src.coverage_database();
        assert!(!db.covergroups[0].merge_instances);
        assert!((db.overall_coverage() - 50.0).abs() < 1e-9);

        // Load into a fresh heap that does NOT register `Other.cg_unmatched`:
        // loaded coverage contributes merged type-level scoring (100%) consistently
        // across overall_coverage(), coverage_report(), and exported database.
        let mut dst = Heap::default();
        dst.load_coverage_database(db);
        let live_rep = dst.coverage_report();
        let exported_rep = dst.coverage_database().to_report();
        assert!((dst.overall_coverage() - 100.0).abs() < 1e-9);
        assert!((live_rep.coverage - 100.0).abs() < 1e-9);
        assert!((live_rep.covergroups[0].coverage - 100.0).abs() < 1e-9);
        assert!((live_rep.covergroups[0].items[0].coverage - 100.0).abs() < 1e-9);
        assert!((live_rep.covergroups[0].instances[0].coverage - 50.0).abs() < 1e-9);
        assert!((live_rep.covergroups[0].instances[1].coverage - 50.0).abs() < 1e-9);
        assert_eq!(exported_rep, live_rep);
    }
}
