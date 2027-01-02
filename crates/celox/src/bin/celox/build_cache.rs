//! Local, opt-in cache of trusted native compiler artifacts for Veryl,
//! SystemVerilog, and cocotb/VPI builds.
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use celox::{NativeProgramImage, NativeTargetCpu, OptLevel, SirPass};

use super::{
    project::{Design, SvDesignSources},
    runner::{Options, RunError},
};

// Version 3 drops the manifest of memory files, which a run reads when it
// executes their loads (IEEE 1800-2023 21.4), not when it compiles.
const VERYL_MAGIC: &[u8] = b"CELOX-BUILD-CACHE-3\n";
const SV_MAGIC: &[u8] = b"CELOX-SV-BUILD-CACHE-1\n";
const VERYL_VPI_MAGIC: &[u8] = b"CELOX-VERYL-VPI-CACHE-1\n";

/// Environment variable naming a default build cache directory when neither
/// `--build-cache-dir` nor `--no-build-cache` is passed on the command line.
pub(super) const ENV_BUILD_CACHE_DIR: &str = "CELOX_BUILD_CACHE_DIR";
/// Environment variable setting the maximum total byte size of `*.cache`
/// entries retained in the build cache directory (e.g. `512M`, `2G`, `0` for
/// unlimited).
pub(super) const ENV_BUILD_CACHE_MAX_SIZE: &str = "CELOX_BUILD_CACHE_MAX_SIZE";
/// Environment variable selecting the default `--target-cpu` profile
/// (`native`, `portable`, or `x86-64-v3`).
pub(super) const ENV_TARGET_CPU: &str = "CELOX_TARGET_CPU";

pub(super) struct BuildCache {
    path: PathBuf,
    root: PathBuf,
    magic: &'static [u8],
    max_size: Option<u64>,
}

/// Compilation inputs that completely determine a SystemVerilog native image.
///
/// Runtime-only inputs such as `+plusargs`, `$readmemh` data files, waveform
/// output paths, step limits, checkpoints, and `--compile-threads` are
/// deliberately excluded so fan-out CI runs share a single cache entry.
pub(super) struct SvBuildCacheKey<'a> {
    pub mode: &'static str,
    pub design: &'a Design,
    pub root: &'a Path,
    pub sources: SvCacheSources<'a>,
    pub opt_level: OptLevel,
    pub four_state: bool,
    pub target_cpu: NativeTargetCpu,
    pub threads: u32,
    pub always_partition: bool,
    pub native_memory_width: usize,
    pub x86_slp: bool,
    pub pass_overrides: &'a [(bool, SirPass)],
    pub has_waveform: bool,
    pub cdsp: bool,
    pub settle_check: bool,
    pub settle_profile: bool,
    pub activation_profile: bool,
    pub trace_native: bool,
    pub has_dpi: bool,
    pub pgo_mode_key: String,
}

pub(super) enum SvCacheSources<'a> {
    Raw(&'a [(String, PathBuf)]),
    Preprocessed(&'a celox::PreprocessedSv),
}

impl<'a> SvCacheSources<'a> {
    pub(super) fn from_design_sources(sources: &'a SvDesignSources) -> Self {
        match sources {
            SvDesignSources::Raw(raw) => Self::Raw(raw),
            SvDesignSources::Preprocessed(preprocessed) => Self::Preprocessed(preprocessed),
        }
    }
}

/// Resolve the active build cache directory and whether it was requested
/// explicitly via `--build-cache-dir` (vs implicitly via `CELOX_BUILD_CACHE_DIR`).
pub(super) fn effective_build_cache_dir(
    explicit: Option<&Path>,
    no_build_cache: bool,
) -> (Option<PathBuf>, bool) {
    if no_build_cache {
        return (None, false);
    }
    if let Some(dir) = explicit {
        return (Some(dir.to_path_buf()), true);
    }
    match env::var_os(ENV_BUILD_CACHE_DIR) {
        Some(value) if !value.is_empty() => (Some(PathBuf::from(value)), false),
        _ => (None, false),
    }
}

/// Resolve the maximum cache byte budget (`None` means unlimited).
pub(super) fn effective_build_cache_max_size(explicit: Option<u64>) -> Result<Option<u64>, String> {
    if let Some(limit) = explicit {
        return Ok((limit > 0).then_some(limit));
    }
    let Some(raw) = env::var_os(ENV_BUILD_CACHE_MAX_SIZE) else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .ok_or_else(|| format!("{ENV_BUILD_CACHE_MAX_SIZE} is not valid UTF-8"))?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    let limit = parse_byte_size(text)
        .map_err(|error| format!("invalid {ENV_BUILD_CACHE_MAX_SIZE} `{text}`: {error}"))?;
    Ok((limit > 0).then_some(limit))
}

/// Resolve the target CPU ISA profile from `--target-cpu` or `CELOX_TARGET_CPU`.
pub(super) fn effective_target_cpu(
    explicit: Option<NativeTargetCpu>,
) -> Result<NativeTargetCpu, String> {
    if let Some(cpu) = explicit {
        return Ok(cpu);
    }
    let Some(raw) = env::var_os(ENV_TARGET_CPU) else {
        return Ok(NativeTargetCpu::Native);
    };
    let text = raw
        .to_str()
        .ok_or_else(|| format!("{ENV_TARGET_CPU} is not valid UTF-8"))?;
    if text.trim().is_empty() {
        return Ok(NativeTargetCpu::Native);
    }
    NativeTargetCpu::parse(text).ok_or_else(|| {
        format!("invalid {ENV_TARGET_CPU} `{text}`: expected native, portable, or x86-64-v3")
    })
}

/// Parse a human-readable byte size (`0`, `512K`, `64M`, `2G`, `100MiB`, `1GB`, etc.).
///
/// Binary prefixes (`K`/`KiB`, `M`/`MiB`, `G`/`GiB`, `T`/`TiB`) use powers of
/// 1024; explicit decimal suffixes (`KB`, `MB`, `GB`, `TB`) use powers of 1000.
pub(super) fn parse_byte_size(value: &str) -> Result<u64, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("expected a byte size such as 512M or 2G".to_string());
    }
    let split = trimmed
        .find(|c: char| !c.is_ascii_digit() && c != '_')
        .unwrap_or(trimmed.len());
    let (digits, suffix) = trimmed.split_at(split);
    let cleaned: String = digits.chars().filter(|&c| c != '_').collect();
    if cleaned.is_empty() {
        return Err(format!("missing numeric size in `{value}`"));
    }
    let number: u64 = cleaned
        .parse()
        .map_err(|_| format!("size `{value}` exceeds u64"))?;
    let unit = suffix.trim().to_ascii_lowercase();
    let multiplier: u64 = match unit.as_str() {
        "" | "b" => 1,
        "k" | "kib" => 1024,
        "kb" => 1_000,
        "m" | "mib" => 1024 * 1024,
        "mb" => 1_000_000,
        "g" | "gib" => 1024 * 1024 * 1024,
        "gb" => 1_000_000_000,
        "t" | "tib" => 1024u64 * 1024 * 1024 * 1024,
        "tb" => 1_000_000_000_000,
        _ => {
            return Err(format!(
                "unknown size suffix `{suffix}` (expected B, K, M, G, T, KiB, MiB, GiB, KB, MB, GB)"
            ));
        }
    };
    number
        .checked_mul(multiplier)
        .ok_or_else(|| format!("size `{value}` overflows u64"))
}

fn field(hash: &mut blake3::Hasher, bytes: &[u8]) {
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn hash_native_word_pack(hash: &mut blake3::Hasher) {
    let enabled = celox::DiagnosticsOptions::native_word_pack_from_env();
    field(hash, &[u8::from(enabled)]);
}

fn file_hash(path: &Path) -> io::Result<String> {
    let mut hash = blake3::Hasher::new();
    let mut file = fs::File::open(path)?;
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().to_hex().to_string())
}

/// Build-cache key component describing the active offline AOT PGO mode.
pub(super) fn pgo_cache_key(mode: &celox::NativePgoMode) -> String {
    match mode {
        celox::NativePgoMode::Auto => "auto".to_string(),
        celox::NativePgoMode::Generate => "generate".to_string(),
        celox::NativePgoMode::Use(profile) => {
            let hot_pct = env::var("CELOX_PGO_HOT_PCT").unwrap_or_default();
            format!("use:{:016x}:{hot_pct}", profile.content_hash())
        }
    }
}

fn hash_native_bit_pack(hash: &mut blake3::Hasher) {
    let enabled = celox::DiagnosticsOptions::native_bit_pack_from_env();
    field(hash, &[u8::from(enabled)]);
}

fn dependency_hash(path: &Path) -> io::Result<Option<String>> {
    match file_hash(path) {
        Ok(hash) => Ok(Some(hash)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_project_relative(path: &Path) -> bool {
    !path
        .components()
        .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn absolute_dir_of(path: &Path, cwd: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let dir = abs.parent().unwrap_or(abs.as_path());
    fs::canonicalize(dir).unwrap_or_else(|_| normalize_lexical(dir))
}

/// Compute a stable, checkout-relative design root for SystemVerilog caching.
///
/// Uses `project_root` when a `celox.toml` manifest is active; otherwise takes
/// the longest common ancestor directory of all design source/header paths so
/// separate test working directories and separate CI checkout paths produce the
/// same relative paths and share cache entries.
pub(super) fn sv_design_root(project_root: Option<&Path>, paths: &[&Path]) -> io::Result<PathBuf> {
    let cwd = env::current_dir()?;
    if let Some(root) = project_root {
        let abs = if root.is_absolute() {
            root.to_path_buf()
        } else {
            cwd.join(root)
        };
        return Ok(fs::canonicalize(&abs).unwrap_or_else(|_| normalize_lexical(&abs)));
    }
    let mut iter = paths.iter().map(|path| absolute_dir_of(path, &cwd));
    let Some(mut common) = iter.next() else {
        return Ok(fs::canonicalize(&cwd).unwrap_or(cwd));
    };
    for dir in iter {
        let shared: PathBuf = common
            .components()
            .zip(dir.components())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a)
            .collect();
        if shared.as_os_str().is_empty() {
            return Ok(fs::canonicalize(&cwd).unwrap_or(cwd));
        }
        common = shared;
    }
    Ok(common)
}

/// Strip SystemVerilog `//` and `/* ... */` comments while preserving exact
/// newline counts (for `$error`/`$warning`/assertion line numbers), string
/// literals, and escaped identifiers.
pub(super) fn strip_sv_comments_preserving_lines(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                out.push_str(&text[start..i]);
            }
            b'\\' => {
                // Escaped identifier continues until ASCII whitespace.
                let start = i;
                i += 1;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                out.push_str(&text[start..i]);
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                let mut had_newline = false;
                while i < bytes.len() {
                    if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                        i += 2;
                        break;
                    }
                    if bytes[i] == b'\n' {
                        out.push('\n');
                        had_newline = true;
                    }
                    i += 1;
                }
                // Preserve token separation for inline `a/*c*/b`.
                if !had_newline {
                    out.push(' ');
                }
            }
            _ => {
                let ch = text[i..].chars().next().expect("valid UTF-8 boundary");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// Preserve lookup symlinks below the project root. Only aliases of the root
/// itself are normalized, so changing a nested symlink is observed on reload.
pub(super) fn relative_path(path: &Path, root: &Path) -> io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()?.join(path)
    };
    if let Ok(relative) = absolute.strip_prefix(root) {
        return Ok(relative.to_path_buf());
    }
    for ancestor in absolute.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if ancestor == root || fs::canonicalize(ancestor).is_ok_and(|base| base == root) {
            return Ok(absolute.strip_prefix(ancestor).unwrap().to_path_buf());
        }
    }
    pathdiff::diff_paths(absolute, root)
        // On Windows, differing drive/UNC prefixes can produce Some(absolute).
        .filter(|path| is_project_relative(path))
        .ok_or_else(|| io::Error::other("cache path has no project-relative representation"))
}

pub(super) fn write_relative_image(
    image: &NativeProgramImage,
    root: &Path,
    output: &Path,
) -> Result<(), RunError> {
    let mut image = image.clone();
    image.try_map_paths(|path| relative_path(path, root))?;
    image.write_container(output)?;
    Ok(())
}

pub(super) fn load_standalone_image(
    path: &Path,
    root: &Path,
) -> Result<NativeProgramImage, RunError> {
    let mut image = NativeProgramImage::from_container_bytes(&fs::read(path)?)?;
    image.try_map_paths(|entry| Ok::<_, io::Error>(bind_path(entry, root)))?;
    Ok(image)
}

pub(super) fn bind_path(path: &Path, root: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(path)
    }
}

// Normalize only metadata fields declared as filesystem paths. Compiler
// arguments, descriptions, and other literal strings retain their exact value.
fn relative_metadata(value: &mut serde_json::Value, root: &Path) -> io::Result<()> {
    fn paths(value: &mut serde_json::Value, root: &Path) -> io::Result<()> {
        match value {
            serde_json::Value::String(text) if Path::new(text).is_absolute() => {
                *text = relative_path(Path::new(text), root)?
                    .to_string_lossy()
                    .into_owned();
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    paths(value, root)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let metadata = &mut value[0];
    for pointer in [
        "/build/source",
        "/build/sources",
        "/build/target/path",
        "/build/sourcemap_target/path",
        "/doc/path",
        "/test/include_files",
        "/test/waveform_target/path",
    ] {
        if let Some(value) = metadata.pointer_mut(pointer) {
            paths(value, root)?;
        }
    }
    if let Some(components) = metadata["components"].as_array_mut() {
        for component in components {
            paths(&mut component["path"], root)?;
            paths(&mut component["wasm"], root)?;
        }
    }
    if let Some(dependencies) = metadata["dependencies"].as_object_mut() {
        for dependency in dependencies.values_mut() {
            if let Some(entry) = dependency.as_object_mut() {
                for name in ["path", "git"] {
                    if let Some(value) = entry.get_mut(name) {
                        paths(value, root)?;
                    }
                }
            }
        }
    }
    if let Some(projects) = value[1].as_array_mut() {
        for project in projects {
            let source = &mut project["source"];
            if let Some(repository) = source.as_object_mut() {
                for name in ["url", "path", "override"] {
                    if let Some(value) = repository.get_mut(name) {
                        paths(value, root)?;
                    }
                }
            } else {
                paths(source, root)?;
            }
        }
    }
    Ok(())
}

fn component_inputs(
    hash: &mut blake3::Hasher,
    components: &[veryl_metadata::Component],
    root: &Path,
    target_dir: &Path,
    project_root: &Path,
) -> io::Result<()> {
    for component in components {
        let crate_dir = root.join(&component.path);
        let mut paths = vec![
            (crate_dir.join("Cargo.toml"), false),
            (
                crate_dir.join(veryl_metadata::COMMITTED_MANIFEST_FILE),
                true,
            ),
        ];
        if let Some(name) = veryl_metadata::component_crate_name(&crate_dir) {
            paths.push((
                veryl_metadata::sidecar_manifest_path(target_dir, &name),
                true,
            ));
        }
        if let Some(wasm) = &component.wasm {
            paths.push((root.join(wasm), false));
        }
        // The image embeds the runtime library selected by the compiler.
        // Match its native candidate, including a Cargo [lib].name override.
        // Only presence affects compilation: library contents are loaded anew
        // when executing the testbench.
        if let Some(name) = fs::read_to_string(crate_dir.join("Cargo.toml"))
            .ok()
            .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
            .and_then(|value| {
                value
                    .get("lib")
                    .and_then(|lib| lib.get("name"))
                    .and_then(toml::Value::as_str)
                    .or_else(|| {
                        value
                            .get("package")
                            .and_then(|package| package.get("name"))
                            .and_then(toml::Value::as_str)
                    })
                    .map(str::to_owned)
            })
        {
            let native = target_dir.join("release").join(format!(
                "{}{}{}",
                std::env::consts::DLL_PREFIX,
                name.replace('-', "_"),
                std::env::consts::DLL_SUFFIX
            ));
            field(
                hash,
                relative_path(&native, project_root)?
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            field(hash, &[u8::from(native.is_file())]);
        }
        for (path, track_mtime) in paths {
            field(
                hash,
                relative_path(&path, project_root)?
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            let content = dependency_hash(&path)?;
            field(
                hash,
                &serde_json::to_vec(&content).map_err(io::Error::other)?,
            );
            if track_mtime && content.is_some() {
                // The newest valid sidecar/committed manifest wins. A touch
                // alone can change the selected interface without changing bytes.
                let modified = fs::metadata(&path)?.modified()?;
                field(
                    hash,
                    &serde_json::to_vec(&modified).map_err(io::Error::other)?,
                );
            }
        }
    }
    Ok(())
}

fn evict_lru(dir: &Path, keep_path: &Path, max_size: u64) {
    let keep_name = keep_path.file_name();
    let keep_size = fs::metadata(keep_path).map(|m| m.len()).unwrap_or(0);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut total: u64 = keep_size;
    let mut victims: Vec<(SystemTime, PathBuf, u64)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("cache") {
            continue;
        }
        if path.file_name() == keep_name {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let size = meta.len();
        total = total.saturating_add(size);
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        victims.push((modified, path, size));
    }
    if total <= max_size {
        return;
    }
    victims.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path, size) in victims {
        if total <= max_size {
            break;
        }
        match fs::remove_file(&path) {
            Ok(()) => total = total.saturating_sub(size),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                total = total.saturating_sub(size);
            }
            Err(_) => {}
        }
    }
}

impl BuildCache {
    pub(super) fn for_veryl(
        dir: &Path,
        max_size: Option<u64>,
        opts: &Options,
        sources: &[(String, PathBuf)],
        metadata: &veryl_metadata::Metadata,
    ) -> Result<Self, RunError> {
        // Source loading deliberately excludes dependency discovery. Resolve
        // the same namespaces and properties as the compiler before hashing.
        let mut metadata = metadata.clone();
        let namespaces = metadata
            .paths::<&Path>(&[], false, true)?
            .into_iter()
            .map(|path| (path.src, path.prj))
            .collect::<fxhash::FxHashMap<_, _>>();
        let root = metadata.project_path();
        let mut hash = blake3::Hasher::new();
        field(&mut hash, VERYL_MAGIC);
        // The exact compiler binary covers revisions, dirty builds, Cargo
        // features, target architecture, and changes to image serialization.
        field(&mut hash, file_hash(&env::current_exe()?)?.as_bytes());
        // Selected CPU ISA profile determines which instructions and state-base
        // strategy the backend emits. For `Native`, this tracks host CPU/OS
        // capabilities; for `Portable`/`X86_64V3`, it is independent of host
        // variations across CI runners.
        field(
            &mut hash,
            &[celox::native_backend::target_image_feature_bits(
                opts.target_cpu,
            )],
        );
        field(&mut hash, opts.target_cpu.as_str().as_bytes());
        field(
            &mut hash,
            relative_path(&env::current_dir()?, &root)?
                .as_os_str()
                .as_encoded_bytes(),
        );
        field(&mut hash, opts.test.as_bytes());
        // Tracing needs addressable storage and write tracking; the output
        // filename itself does not affect the compiled image.
        field(
            &mut hash,
            &[u8::from(opts.vcd.is_some() || opts.fst.is_some())],
        );
        field(
            &mut hash,
            format!(
                "{:?}:{:?}:{:?}:{}",
                opts.design.parameters,
                opts.design.diagnostics,
                opts.design.signal_access,
                opts.design.legacy_empty_reductions
            )
            .as_bytes(),
        );
        field(
            &mut hash,
            format!(
                "{}:{}:{}:{}:{:?}:{}:{}:{}",
                opts.opt_level.as_str(),
                opts.four_state,
                opts.native_memory_width,
                opts.x86_slp,
                opts.pass_overrides,
                opts.threads,
                opts.always_partition,
                pgo_cache_key(&opts.native_pgo),
            )
            .as_bytes(),
        );
        hash_native_word_pack(&mut hash);
        field(
            &mut hash,
            format!("{:?}", celox::DiagnosticsOptions::from_env()).as_bytes(),
        );
        hash_native_bit_pack(&mut hash);
        // Value uses ordered object keys, including metadata's HashMaps.
        // Lockfile's active lock_table is skipped by serde; projects() reads
        // that table in stable order, including refreshed dependency properties.
        let mut resolved =
            serde_json::to_value((&metadata, metadata.lockfile.projects(), &metadata.pubfile))
                .map_err(io::Error::other)?;
        relative_metadata(&mut resolved, &root)?;
        field(
            &mut hash,
            &serde_json::to_vec(&resolved).map_err(io::Error::other)?,
        );
        component_inputs(
            &mut hash,
            &metadata.components,
            &root,
            &root.join("target/veryl-components"),
            &root,
        )?;
        let mut dependencies = metadata.collect_dependency_components()?;
        dependencies.sort_by(|a, b| a.project.cmp(&b.project));
        for dependency in dependencies {
            field(&mut hash, dependency.project.as_bytes());
            component_inputs(
                &mut hash,
                &dependency.components,
                &dependency.root,
                &dependency.target_dir,
                &root,
            )?;
        }
        for (source, path) in sources {
            field(
                &mut hash,
                relative_path(path, &root)?.as_os_str().as_encoded_bytes(),
            );
            // Match the compiler's exact source-to-namespace lookup. A supplied
            // external source can fall back to the root namespace after relocation.
            field(
                &mut hash,
                namespaces
                    .get(path)
                    .unwrap_or(&metadata.project.name)
                    .as_bytes(),
            );
            field(&mut hash, source.as_bytes());
        }
        Ok(Self {
            path: dir.join(format!("{}.cache", hash.finalize().to_hex())),
            root,
            magic: VERYL_MAGIC,
            max_size,
        })
    }

    pub(super) fn for_sv(
        dir: &Path,
        max_size: Option<u64>,
        key: &SvBuildCacheKey<'_>,
    ) -> Result<Self, String> {
        let mut hash = blake3::Hasher::new();
        field(&mut hash, SV_MAGIC);
        field(&mut hash, key.mode.as_bytes());
        field(
            &mut hash,
            file_hash(&env::current_exe().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        );
        field(&mut hash, env::consts::ARCH.as_bytes());
        field(&mut hash, env::consts::OS.as_bytes());
        field(
            &mut hash,
            &[celox::native_backend::target_image_feature_bits(
                key.target_cpu,
            )],
        );
        field(&mut hash, key.target_cpu.as_str().as_bytes());
        field(&mut hash, key.design.top.as_bytes());
        field(&mut hash, format!("{:?}", key.design.tops).as_bytes());
        field(
            &mut hash,
            format!(
                "{}:{}:{}:{}:{}:{}:{:?}:{}:{}:{}:{}:{}:{}:{}:{}",
                key.opt_level.as_str(),
                key.four_state,
                key.threads,
                key.always_partition,
                key.native_memory_width,
                key.x86_slp,
                key.pass_overrides,
                key.has_waveform,
                key.cdsp,
                key.settle_check,
                key.settle_profile,
                key.activation_profile,
                key.trace_native,
                key.has_dpi,
                key.pgo_mode_key,
            )
            .as_bytes(),
        );
        field(
            &mut hash,
            format!(
                "{:?}:{:?}:{:?}:{:?}:{:?}:{}:{}",
                key.design.parameters,
                key.design.sv_parameters(),
                key.design.diagnostics,
                key.design.signal_access,
                key.design.timescale,
                key.design.legacy_empty_reductions,
                key.design.shared_always_temporary,
            )
            .as_bytes(),
        );
        hash_native_word_pack(&mut hash);
        field(
            &mut hash,
            format!("{:?}", celox::DiagnosticsOptions::from_env()).as_bytes(),
        );
        hash_native_bit_pack(&mut hash);
        match key.sources {
            SvCacheSources::Raw(sources) => {
                field(&mut hash, b"raw");
                for (text, path) in sources {
                    let rel = relative_path(path, key.root).map_err(|e| e.to_string())?;
                    field(&mut hash, rel.as_os_str().as_encoded_bytes());
                    let stripped = strip_sv_comments_preserving_lines(text);
                    field(&mut hash, stripped.as_bytes());
                }
            }
            SvCacheSources::Preprocessed(preprocessed) => {
                field(&mut hash, b"preprocessed");
                let stripped_preprocessed =
                    strip_sv_comments_preserving_lines(&preprocessed.text());
                field(&mut hash, stripped_preprocessed.as_bytes());
                // Include observed file paths and comment-stripped line layout
                // so file-relative `$readmemh` bases and line numbers stay exact
                // while comment-only edits on the same line still hit the cache.
                for file in preprocessed.observed_files() {
                    let rel = relative_path(&file.path, key.root).map_err(|e| e.to_string())?;
                    field(&mut hash, rel.as_os_str().as_encoded_bytes());
                    let stripped = strip_sv_comments_preserving_lines(&file.text);
                    field(&mut hash, stripped.as_bytes());
                }
            }
        }
        Ok(Self {
            path: dir.join(format!("{}.cache", hash.finalize().to_hex())),
            root: key.root.to_path_buf(),
            magic: SV_MAGIC,
            max_size,
        })
    }

    pub(super) fn for_veryl_vpi(
        dir: &Path,
        max_size: Option<u64>,
        source: &Path,
        design: &Design,
        opt_level: OptLevel,
        target_cpu: NativeTargetCpu,
        pgo_mode_key: &str,
    ) -> Result<Self, String> {
        let mut hash = blake3::Hasher::new();
        field(&mut hash, VERYL_VPI_MAGIC);
        field(
            &mut hash,
            file_hash(&env::current_exe().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        );
        field(&mut hash, env::consts::ARCH.as_bytes());
        field(&mut hash, env::consts::OS.as_bytes());
        field(
            &mut hash,
            &[celox::native_backend::target_image_feature_bits(target_cpu)],
        );
        field(&mut hash, target_cpu.as_str().as_bytes());
        field(&mut hash, design.top.as_bytes());
        field(
            &mut hash,
            format!(
                "{}:{}:{:?}:{:?}:{:?}:{}:{}",
                opt_level.as_str(),
                design.four_state.unwrap_or(false),
                design.parameters,
                design.diagnostics,
                design.signal_access,
                design.legacy_empty_reductions,
                pgo_mode_key,
            )
            .as_bytes(),
        );
        hash_native_word_pack(&mut hash);
        field(
            &mut hash,
            format!("{:?}", celox::DiagnosticsOptions::from_env()).as_bytes(),
        );
        hash_native_bit_pack(&mut hash);
        let root = if let Ok(metadata_path) = veryl_metadata::Metadata::search_from(source) {
            let mut metadata = veryl_metadata::Metadata::load(&metadata_path)
                .map_err(|error| format!("failed to load {}: {error}", metadata_path.display()))?;
            let root = metadata.project_path();
            let paths = metadata
                .paths(&[source], false, true)
                .map_err(|error| format!("failed to discover project sources: {error}"))?;
            let mut resolved =
                serde_json::to_value((&metadata, metadata.lockfile.projects(), &metadata.pubfile))
                    .map_err(|e| e.to_string())?;
            relative_metadata(&mut resolved, &root).map_err(|e| e.to_string())?;
            field(
                &mut hash,
                &serde_json::to_vec(&resolved).map_err(|e| e.to_string())?,
            );
            for path in paths {
                let rel = relative_path(&path.src, &root).map_err(|e| e.to_string())?;
                field(&mut hash, rel.as_os_str().as_encoded_bytes());
                field(&mut hash, path.prj.as_bytes());
                let text = fs::read_to_string(&path.src)
                    .map_err(|error| format!("failed to read {}: {error}", path.src.display()))?;
                field(&mut hash, text.as_bytes());
            }
            root
        } else {
            let root = sv_design_root(design.project_root.as_deref(), &[source])
                .map_err(|e| e.to_string())?;
            let rel = relative_path(source, &root).map_err(|e| e.to_string())?;
            field(&mut hash, rel.as_os_str().as_encoded_bytes());
            let text = fs::read_to_string(source)
                .map_err(|error| format!("failed to read {}: {error}", source.display()))?;
            field(&mut hash, text.as_bytes());
            root
        };
        Ok(Self {
            path: dir.join(format!("{}.cache", hash.finalize().to_hex())),
            root,
            magic: VERYL_VPI_MAGIC,
            max_size,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn load(&self) -> Option<NativeProgramImage> {
        match self.try_load() {
            Ok(image) => image,
            Err(error) => {
                let _ = writeln!(
                    io::stderr().lock(),
                    "build cache ignored {}: {error}",
                    self.path.display()
                );
                None
            }
        }
    }

    fn try_load(&self) -> Result<Option<NativeProgramImage>, RunError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid build cache envelope");
        let rest = bytes.strip_prefix(self.magic).ok_or_else(invalid)?;
        let mut image = NativeProgramImage::from_container_bytes(rest)?;
        image.try_map_paths(|path| {
            if !is_project_relative(path) {
                return Err(invalid());
            }
            Ok(bind_path(path, &self.root))
        })?;
        // Refresh mtime for LRU eviction; ignore errors on read-only CI mounts.
        if let Ok(file) = fs::OpenOptions::new().write(true).open(&self.path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Ok(Some(image))
    }

    pub(super) fn store(&self, image: &NativeProgramImage) {
        if let Err(error) = self.try_store(image) {
            let _ = writeln!(
                io::stderr().lock(),
                "build cache write skipped {}: {error}",
                self.path.display()
            );
        }
    }

    fn try_store(&self, image: &NativeProgramImage) -> Result<(), RunError> {
        let dir = self.path.parent().expect("cache entry has a parent");
        fs::create_dir_all(dir)?;
        // A reader sees either a complete old entry or a complete new entry.
        // Concurrent writers use distinct files and may replace the same key.
        let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
        temporary.write_all(self.magic)?;
        let mut image = image.clone();
        image.try_map_paths(|path| relative_path(path, &self.root))?;
        temporary.write_all(&image.to_container_bytes()?)?;
        temporary.persist(&self.path).map_err(|error| error.error)?;
        if let Some(limit) = self.max_size {
            evict_lru(dir, &self.path, limit);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stored_paths_must_preserve_the_project_root_when_joined() {
        for path in ["", "src/test.veryl", "../dependency/mem.hex"] {
            assert!(is_project_relative(Path::new(path)));
        }
        assert!(!is_project_relative(&env::current_dir().unwrap()));
        #[cfg(windows)]
        for path in [
            r"C:\memory.hex",
            r"C:memory.hex",
            r"\memory.hex",
            r"\\server\share\memory.hex",
        ] {
            assert!(!is_project_relative(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn parse_byte_size_handles_units_and_rejects_invalid() {
        assert_eq!(parse_byte_size("0").unwrap(), 0);
        assert_eq!(parse_byte_size("4096").unwrap(), 4096);
        assert_eq!(parse_byte_size("1_024B").unwrap(), 1024);
        assert_eq!(parse_byte_size("512K").unwrap(), 512 * 1024);
        assert_eq!(parse_byte_size("512KiB").unwrap(), 512 * 1024);
        assert_eq!(parse_byte_size("512KB").unwrap(), 512_000);
        assert_eq!(parse_byte_size("64m").unwrap(), 64 * 1024 * 1024);
        assert_eq!(parse_byte_size("64MB").unwrap(), 64_000_000);
        assert_eq!(parse_byte_size("2G").unwrap(), 2 * 1024 * 1024 * 1024);
        assert_eq!(parse_byte_size("2GiB").unwrap(), 2 * 1024 * 1024 * 1024);
        assert!(parse_byte_size("").is_err());
        assert!(parse_byte_size("abc").is_err());
        assert!(parse_byte_size("10X").is_err());
    }

    #[test]
    fn strip_sv_comments_preserves_lines_strings_and_escaped_identifiers() {
        let a = "// first comment\nmodule m; string s = \"http://a/*b*/\"; logic \\a//b ; /* multi\nline */ logic y; endmodule\n";
        let b = "// edited comment text\nmodule m; string s = \"http://a/*b*/\"; logic \\a//b ; /* changed\ncomment */ logic y; endmodule\n";
        let c = "// extra\n// line\nmodule m; string s = \"http://a/*b*/\"; logic \\a//b ; /* multi\nline */ logic y; endmodule\n";
        assert_eq!(
            strip_sv_comments_preserving_lines(a),
            strip_sv_comments_preserving_lines(b)
        );
        assert_ne!(
            strip_sv_comments_preserving_lines(a),
            strip_sv_comments_preserving_lines(c)
        );
        assert!(strip_sv_comments_preserving_lines(a).contains("\"http://a/*b*/\""));
        assert!(strip_sv_comments_preserving_lines(a).contains("\\a//b"));
    }

    #[test]
    fn evict_lru_removes_oldest_cache_entries_above_limit() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.cache");
        let mid = dir.path().join("mid.cache");
        let fresh = dir.path().join("fresh.cache");
        let unrelated = dir.path().join("notes.txt");
        fs::write(&old, vec![0u8; 400]).unwrap();
        fs::write(&mid, vec![0u8; 400]).unwrap();
        fs::write(&fresh, vec![0u8; 400]).unwrap();
        fs::write(&unrelated, vec![0u8; 1000]).unwrap();

        let now = SystemTime::now();
        fs::OpenOptions::new()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(now - Duration::from_secs(300))
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&mid)
            .unwrap()
            .set_modified(now - Duration::from_secs(100))
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&fresh)
            .unwrap()
            .set_modified(now)
            .unwrap();

        evict_lru(dir.path(), &fresh, 850);
        assert!(!old.exists(), "oldest cache entry must be evicted");
        assert!(mid.exists(), "second-newest entry fits under 850 bytes");
        assert!(fresh.exists(), "newly written entry must be kept");
        assert!(unrelated.exists(), "non-.cache files must never be deleted");
    }
}
