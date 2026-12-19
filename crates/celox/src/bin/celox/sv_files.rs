//! File input shared by the Celox CLI and the sv-tests driver.

use std::{collections::BTreeSet, path::PathBuf};

use celox_sv_analyzer::syntax::SourceEncoding;

/// Read each explicit root path at its first position in this compilation
/// unit (IEEE 1800-2023 3.12.1). Includes are expanded later, at each use.
pub(super) fn read_unit(
    paths: &[PathBuf],
    encoding: SourceEncoding,
) -> Result<Vec<(String, &PathBuf)>, String> {
    let mut seen = BTreeSet::new();
    paths
        .iter()
        .filter(|path| seen.insert(path.as_os_str()))
        .map(|path| {
            encoding
                .read(path)
                .map(|text| (text, path))
                .map_err(|error| format!("failed to read {}: {error}", path.display()))
        })
        .collect()
}
