//! C adapters for DPI-C prototypes outside SIR's direct integer ABI.
//!
//! Every backend passes the address of the same argument word array. The
//! host compiler handles the platform's register classes and stack layout.
//! Generate one library per resolved table and only for the imports that
//! need adapters. The C source contains neither user names nor addresses.

use std::fmt::Write;
use std::process::Command;

use celox_design::{ExternDirection, ExternFunction, ExternSignature, ExternType};

#[derive(Debug)]
pub(super) struct Library {
    _code: libloading::Library,
    // Windows cannot unlink a DLL while it is loaded.
    _dir: tempfile::TempDir,
}

fn c_type(ty: ExternType, direction: ExternDirection) -> String {
    let input = direction == ExternDirection::Input;
    let name = match ty {
        ExternType::Bit | ExternType::Logic => "unsigned char",
        ExternType::Integer { width, signed } => {
            let base = match width {
                8 => "char",
                16 => "short",
                32 => "int",
                64 => "long long",
                _ => unreachable!("C integer width"),
            };
            let sign = if signed { "signed" } else { "unsigned" };
            return format!("{sign} {base}{}", if input { "" } else { " *" });
        }
        ExternType::Chandle => "void *",
        ExternType::String => "const char *",
        ExternType::Aggregate { .. }
        | ExternType::BitVector { .. }
        | ExternType::LogicVector { .. } => {
            return "void *".into();
        }
        ExternType::Real => "double",
        ExternType::Shortreal => "float",
    };
    if input {
        name.to_owned()
    } else {
        format!("{name} *")
    }
}

fn emit(source: &mut String, index: usize, sig: &ExternSignature) {
    let result = sig
        .result
        .map_or_else(|| "void".into(), |ty| c_type(ty, ExternDirection::Input));
    let types: Vec<_> = sig
        .arguments
        .iter()
        .enumerate()
        .map(|(i, &ty)| c_type(ty, sig.directions.get(i).copied().unwrap_or_default()))
        .collect();
    let params = if types.is_empty() {
        "void".into()
    } else {
        types.join(", ")
    };
    writeln!(source, "static {result} (*fn{index})({params});").unwrap();
    writeln!(
        source,
        "EXPORT uint64_t call{index}(const uint64_t *args) {{"
    )
    .unwrap();
    // Copy object representations, including signed zeros and NaN payloads,
    // without aliasing the call area's words as pointers or real numbers.
    for (i, ty) in types.iter().enumerate() {
        writeln!(
            source,
            "    {ty} a{i}; memcpy(&a{i}, args + {i}, sizeof(a{i}));"
        )
        .unwrap();
    }
    let args = (0..types.len())
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    source.push_str("    uint64_t bits = 0;\n");
    if sig.result.is_some() {
        writeln!(source, "    {result} value = fn{index}({args});").unwrap();
        source.push_str("    memcpy(&bits, &value, sizeof(value));\n");
    } else {
        writeln!(source, "    fn{index}({args});").unwrap();
    }
    source.push_str("    return bits;\n}\n");
}

pub(super) fn bind(
    functions: &[ExternFunction],
    addresses: &mut [usize],
) -> Result<Option<Library>, String> {
    let adapted: Vec<_> = functions
        .iter()
        .enumerate()
        .filter(|(i, f)| {
            addresses[*i] != 0
                && f.signature
                    .needs_adapter(celox_sir::MAX_EXTERN_CALL_ARGUMENTS)
        })
        .collect();
    if adapted.is_empty() {
        return Ok(None);
    }
    let mut source = String::from(
        "#include <stdint.h>\n#include <string.h>\n#ifdef _WIN32\n#define EXPORT __declspec(dllexport)\n#else\n#define EXPORT\n#endif\n",
    );
    for &(index, function) in &adapted {
        emit(&mut source, index, &function.signature);
    }
    source.push_str("EXPORT void bind_targets(const uintptr_t *addresses) {\n");
    for &(index, _) in &adapted {
        writeln!(
            source,
            "    memcpy(&fn{index}, addresses + {index}, sizeof(fn{index}));"
        )
        .unwrap();
    }
    source.push_str("}\n");
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    std::fs::write(dir.path().join("calls.c"), source).map_err(|e| e.to_string())?;
    let output = if cfg!(target_env = "msvc") {
        Command::new("cl")
            .args(["/nologo", "/LD", "/O2", "calls.c", "/Fe:calls.dll"])
            .current_dir(dir.path())
            .output()
    } else {
        Command::new("cc")
            .args([
                "-std=c11", "-shared", "-fPIC", "-O2", "calls.c", "-o", "calls.so",
            ])
            .current_dir(dir.path())
            .output()
    }
    .map_err(|e| format!("cannot run the host C compiler: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let path = dir.path().join(if cfg!(target_env = "msvc") {
        "calls.dll"
    } else {
        "calls.so"
    });
    // SAFETY: this private library contains only the generated C code above.
    let code = unsafe { super::open_library(&path) }.map_err(|e| e.to_string())?;
    // SAFETY: bind_targets reads the adapted indices of the complete address
    // table once, before its wrappers can be called on any thread.
    unsafe {
        let bind = code
            .get::<unsafe extern "C" fn(*const usize)>(b"bind_targets")
            .map_err(|e| e.to_string())?;
        bind(addresses.as_ptr());
    }
    for (index, _) in adapted {
        let name = format!("call{index}");
        // SAFETY: emit gives every wrapper the same SIR-facing ABI.
        let call = unsafe { code.get::<unsafe extern "C" fn(*const u64) -> u64>(name.as_bytes()) }
            .map_err(|e| e.to_string())?;
        addresses[index] = *call as usize;
    }
    Ok(Some(Library {
        _code: code,
        _dir: dir,
    }))
}
