//! Offline / AOT profile-guided optimization (PGO) data format and options for
//! the native backend.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// File header magic for serialized [`NativePgoProfile`] files.
pub const PGO_PROFILE_MAGIC: &[u8; 8] = b"CELOXPGO";
/// Current container version for [`NativePgoProfile`] files.
pub const PGO_PROFILE_VERSION: u16 = 1;

/// Errors returned when reading or writing a [`NativePgoProfile`] container.
#[derive(Debug, Error)]
pub enum NativePgoProfileError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("invalid PGO profile header (expected CELOXPGO magic)")]
    InvalidMagic,
    #[error("unsupported PGO profile version {found} (expected {PGO_PROFILE_VERSION})")]
    UnsupportedVersion { found: u16 },
    #[error("corrupt PGO profile payload: {0}")]
    Codec(#[from] postcard::Error),
}

/// Offline / AOT execution profile for a single compiled native function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePgoFunctionProfile {
    /// Stable function unit name (e.g. `"eval_comb"`, `"process[0]"`,
    /// `"eval_comb_apply_ff[0]"`).
    pub name: String,
    /// Structural CFG fingerprint computed before register allocation.
    pub pre_ra_cfg_hash: u64,
    /// Structural CFG fingerprint computed after register allocation.
    pub post_ra_cfg_hash: u64,
    /// Post-RA MIR `BlockId` for each entry in `block_counts`.
    pub block_ids: Vec<u32>,
    /// Exact 64-bit execution count for each basic block.
    pub block_counts: Vec<u64>,
}

impl NativePgoFunctionProfile {
    /// Number of times this function's entry block executed during training.
    pub fn entry_count(&self) -> u64 {
        self.block_counts.first().copied().unwrap_or(0)
    }

    /// Maximum execution count of any basic block in this function (captures
    /// hot inner loops in compiled schedulers entered only once).
    pub fn peak_count(&self) -> u64 {
        self.block_counts.iter().copied().max().unwrap_or(0)
    }

    /// Saturating-add `other`'s counts into `self` if both share the same
    /// pre-RA CFG fingerprint. Returns `false` if incompatible.
    pub fn merge_from(&mut self, other: &Self) -> bool {
        if self.pre_ra_cfg_hash != other.pre_ra_cfg_hash {
            return false;
        }
        if self.post_ra_cfg_hash == other.post_ra_cfg_hash
            && self.block_ids == other.block_ids
            && self.block_counts.len() == other.block_counts.len()
        {
            for (dst, &src) in self.block_counts.iter_mut().zip(&other.block_counts) {
                *dst = dst.saturating_add(src);
            }
            return true;
        }
        let other_map: crate::HashMap<u32, u64> = other
            .block_ids
            .iter()
            .copied()
            .zip(other.block_counts.iter().copied())
            .collect();
        for (&id, dst) in self.block_ids.iter().zip(&mut self.block_counts) {
            if let Some(&src) = other_map.get(&id) {
                *dst = dst.saturating_add(src);
            }
        }
        true
    }

    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    pub(crate) fn to_x86(&self) -> celox_backend_x86::native::pgo::PgoFunctionProfile {
        celox_backend_x86::native::pgo::PgoFunctionProfile {
            name: self.name.clone(),
            pre_ra_cfg_hash: self.pre_ra_cfg_hash,
            post_ra_cfg_hash: self.post_ra_cfg_hash,
            block_ids: self.block_ids.clone(),
            block_counts: self.block_counts.clone(),
        }
    }

    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    pub(crate) fn from_x86(value: celox_backend_x86::native::pgo::PgoFunctionProfile) -> Self {
        Self {
            name: value.name,
            pre_ra_cfg_hash: value.pre_ra_cfg_hash,
            post_ra_cfg_hash: value.post_ra_cfg_hash,
            block_ids: value.block_ids,
            block_counts: value.block_counts,
        }
    }
}

/// Portable offline PGO profile collected from one or more training runs of a
/// native-compiled design (`--pgo-profile-generate`) and fed into subsequent
/// native compilations (`--pgo-profile-use`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePgoProfile {
    /// Per-function profiles kept sorted by `name` for deterministic hashing
    /// and O(log N) lookup.
    pub functions: Vec<NativePgoFunctionProfile>,
}

impl NativePgoProfile {
    /// Construct a canonical profile sorted by function name (merging any
    /// duplicate names with matching pre-RA CFG fingerprints).
    pub fn from_functions(mut functions: Vec<NativePgoFunctionProfile>) -> Self {
        functions.sort_by(|a, b| a.name.cmp(&b.name));
        let mut deduped: Vec<NativePgoFunctionProfile> = Vec::with_capacity(functions.len());
        for func in functions {
            if let Some(last) = deduped.last_mut()
                && last.name == func.name
            {
                let _ = last.merge_from(&func);
                continue;
            }
            deduped.push(func);
        }
        Self { functions: deduped }
    }

    /// Look up one function's profile by stable unit name.
    pub fn get(&self, name: &str) -> Option<&NativePgoFunctionProfile> {
        self.functions
            .binary_search_by(|f| f.name.as_str().cmp(name))
            .ok()
            .map(|idx| &self.functions[idx])
    }

    /// Entry execution count for `name`, or `0` if absent.
    pub fn entry_count(&self, name: &str) -> u64 {
        self.get(name)
            .map_or(0, NativePgoFunctionProfile::entry_count)
    }

    /// Peak block execution count for `name`, or `0` if absent.
    pub fn peak_count(&self, name: &str) -> u64 {
        self.get(name)
            .map_or(0, NativePgoFunctionProfile::peak_count)
    }

    /// Merge `other` into `self` by saturating-adding block counts for matching
    /// `(name, pre_ra_cfg_hash)` functions and inserting newly seen functions.
    pub fn merge(&mut self, other: &Self) {
        let mut merged = std::mem::take(&mut self.functions);
        for func in &other.functions {
            match merged.binary_search_by(|f| f.name.as_str().cmp(func.name.as_str())) {
                Ok(idx) => {
                    let _ = merged[idx].merge_from(func);
                }
                Err(idx) => {
                    merged.insert(idx, func.clone());
                }
            }
        }
        self.functions = merged;
    }

    /// Deterministic FNV-1a content fingerprint used by build-cache keys so
    /// cached native images automatically invalidate when the PGO profile
    /// changes.
    pub fn content_hash(&self) -> u64 {
        const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = FNV_OFFSET_BASIS;
        let mix_bytes = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(FNV_PRIME);
            }
        };
        mix_bytes(&mut hash, &(self.functions.len() as u64).to_le_bytes());
        for func in &self.functions {
            mix_bytes(&mut hash, &(func.name.len() as u64).to_le_bytes());
            mix_bytes(&mut hash, func.name.as_bytes());
            mix_bytes(&mut hash, &func.pre_ra_cfg_hash.to_le_bytes());
            mix_bytes(&mut hash, &func.post_ra_cfg_hash.to_le_bytes());
            mix_bytes(&mut hash, &(func.block_ids.len() as u64).to_le_bytes());
            for &id in &func.block_ids {
                mix_bytes(&mut hash, &id.to_le_bytes());
            }
            mix_bytes(&mut hash, &(func.block_counts.len() as u64).to_le_bytes());
            for &cnt in &func.block_counts {
                mix_bytes(&mut hash, &cnt.to_le_bytes());
            }
        }
        hash
    }

    /// Serialize into the versioned `CELOXPGO` binary container format.
    pub fn to_bytes(&self) -> Result<Vec<u8>, NativePgoProfileError> {
        let payload = postcard::to_allocvec(self)?;
        let mut out = Vec::with_capacity(PGO_PROFILE_MAGIC.len() + 2 + payload.len());
        out.extend_from_slice(PGO_PROFILE_MAGIC);
        out.extend_from_slice(&PGO_PROFILE_VERSION.to_le_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Deserialize from a `CELOXPGO` binary container byte slice.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NativePgoProfileError> {
        let header_len = PGO_PROFILE_MAGIC.len() + 2;
        if bytes.len() < header_len || &bytes[..PGO_PROFILE_MAGIC.len()] != PGO_PROFILE_MAGIC {
            return Err(NativePgoProfileError::InvalidMagic);
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != PGO_PROFILE_VERSION {
            return Err(NativePgoProfileError::UnsupportedVersion { found: version });
        }
        let mut profile: Self = postcard::from_bytes(&bytes[header_len..])?;
        profile.functions.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(profile)
    }

    /// Write this profile to `path` (creating parent directories if needed).
    pub fn write_to_path(&self, path: &Path) -> Result<(), NativePgoProfileError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let bytes = self.to_bytes()?;
        let pid = std::process::id();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "profile".to_string());
        let tmp_path = path.with_file_name(format!(".{file_name}.{pid}.tmp"));
        match fs::write(&tmp_path, &bytes) {
            Ok(()) => {
                if fs::rename(&tmp_path, path).is_err() {
                    let _ = fs::remove_file(&tmp_path);
                    fs::write(path, &bytes)?;
                }
            }
            Err(_) => {
                fs::write(path, &bytes)?;
            }
        }
        Ok(())
    }

    /// Read a profile from `path`.
    pub fn read_from_path(path: &Path) -> Result<Self, NativePgoProfileError> {
        let bytes = fs::read(path)?;
        Self::from_bytes(&bytes)
    }

    /// Read and merge one or more profile files in order.
    pub fn read_and_merge_paths(paths: &[impl AsRef<Path>]) -> Result<Self, NativePgoProfileError> {
        let mut combined = Self::default();
        for path in paths {
            let profile = Self::read_from_path(path.as_ref())?;
            combined.merge(&profile);
        }
        Ok(combined)
    }
}

/// Profile-guided optimization mode for native compilation.
#[derive(Debug, Clone, Default)]
pub enum NativePgoMode {
    /// Default mode: emit standard Tier 1 code with online JIT-PGO blueprints
    /// on eligible x86-64 builds.
    #[default]
    Auto,
    /// Offline AOT PGO instrumentation mode (`--pgo-profile-generate`): emit
    /// 64-bit block-counter instrumentation directly into the native image and
    /// disable online JIT-PGO. Extract the profile after simulation via
    /// `pgo_profile()`.
    Generate,
    /// Offline AOT PGO optimization mode (`--pgo-profile-use`): bake the
    /// profile directly into register allocation, MIR PGO passes, and
    /// whole-image hot/cold function layout, omitting runtime online JIT-PGO
    /// blueprints.
    Use(Arc<NativePgoProfile>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_roundtrips_merges_and_hashes_deterministically() {
        let p1 = NativePgoProfile::from_functions(vec![
            NativePgoFunctionProfile {
                name: "process[0]".into(),
                pre_ra_cfg_hash: 0x1111,
                post_ra_cfg_hash: 0x2222,
                block_ids: vec![0, 1, 2],
                block_counts: vec![100, 80, 20],
            },
            NativePgoFunctionProfile {
                name: "eval_comb".into(),
                pre_ra_cfg_hash: 0x3333,
                post_ra_cfg_hash: 0x4444,
                block_ids: vec![0, 1],
                block_counts: vec![500, 0],
            },
        ]);
        let bytes = p1.to_bytes().expect("encode");
        let decoded = NativePgoProfile::from_bytes(&bytes).expect("decode");
        assert_eq!(p1, decoded);
        assert_eq!(p1.content_hash(), decoded.content_hash());
        assert_eq!(decoded.entry_count("eval_comb"), 500);
        assert_eq!(decoded.entry_count("missing"), 0);

        let p2 = NativePgoProfile::from_functions(vec![
            NativePgoFunctionProfile {
                name: "eval_comb".into(),
                pre_ra_cfg_hash: 0x3333,
                post_ra_cfg_hash: 0x4444,
                block_ids: vec![0, 1],
                block_counts: vec![300, 50],
            },
            NativePgoFunctionProfile {
                name: "eval_ff[0]".into(),
                pre_ra_cfg_hash: 0x5555,
                post_ra_cfg_hash: 0x6666,
                block_ids: vec![0],
                block_counts: vec![42],
            },
        ]);
        let mut merged = p1.clone();
        merged.merge(&p2);
        assert_eq!(merged.functions.len(), 3);
        assert_eq!(merged.get("eval_comb").unwrap().block_counts, vec![800, 50]);
        assert_eq!(merged.entry_count("eval_ff[0]"), 42);
        assert_ne!(merged.content_hash(), p1.content_hash());
    }

    #[test]
    fn rejects_invalid_magic_and_unsupported_version() {
        assert!(matches!(
            NativePgoProfile::from_bytes(b"BADMAGIC\x01\x00"),
            Err(NativePgoProfileError::InvalidMagic)
        ));
        let mut bad_ver = PGO_PROFILE_MAGIC.to_vec();
        bad_ver.extend_from_slice(&99u16.to_le_bytes());
        assert!(matches!(
            NativePgoProfile::from_bytes(&bad_ver),
            Err(NativePgoProfileError::UnsupportedVersion { found: 99 })
        ));
    }
}
