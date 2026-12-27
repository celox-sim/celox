//! Unpacked structure declarations shared by the adapter and native sources.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use celox_sv_analyzer::ast::{CallbackField, CallbackType};

use super::{Bindings, c_identifier, c_type};

// Callback declarations are included by both the C adapter and user C++
// sources. Preserve the SV names whenever they can appear in that header.
fn header_identifier(name: &str) -> bool {
    const KEYWORDS: &str = "
        alignas alignof and and_eq asm auto bitand bitor bool break case catch char
        char8_t char16_t char32_t class compl concept const consteval constexpr
        constinit const_cast continue co_await co_return co_yield decltype default
        delete do double dynamic_cast else enum explicit export extern false float
        for friend goto if inline int long mutable namespace new noexcept not not_eq
        nullptr operator or or_eq private protected public register reinterpret_cast
        requires restrict return short signed sizeof static static_assert static_cast
        struct switch template this thread_local throw true try typedef typeid typename
        union unsigned using virtual void volatile wchar_t while xor xor_eq
        _Alignas _Alignof _Atomic _BitInt _Bool _Complex _Generic _Imaginary _Noreturn
        _Static_assert _Thread_local NULL sv_0 sv_1 sv_x sv_z sv_sim_time sv_scaled_real_time
        vpiScaledRealTime vpiSimTime vpiSuppressTime DPI_DLLISPEC DPI_DLLESPEC
        DPI_EXTERN DPI_PROTOTYPES XXTERN EETERN VPI_VECVAL VPI_TIME INCLUDED_SVDPI
        INT8_MIN INT8_MAX INT16_MIN INT16_MAX INT32_MIN INT32_MAX INT64_MIN INT64_MAX
        UINT8_MAX UINT16_MAX UINT32_MAX UINT64_MAX SIZE_MAX INTMAX_MAX UINTMAX_MAX";
    c_identifier(name).is_ok() && !KEYWORDS.split_ascii_whitespace().any(|s| s == name)
}

fn field_name(record: &CallbackType, index: usize, types: &[String]) -> String {
    let member = &record.fields[index];
    if header_identifier(&member.name) && !types.contains(&member.name) {
        return member.name.clone();
    }
    let mut name = format!("celox_dpi_field_{index}");
    while types.contains(&name) || record.fields.iter().any(|f| f.name == name) {
        name.push('_');
    }
    name
}

fn type_identifier(name: &str) -> bool {
    const TYPES: &str = "
        int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t
        intmax_t uintmax_t uintptr_t intptr_t size_t ptrdiff_t
        svBit svScalar svLogic svLogicVecVal svBitVecVal svTimeVal svScope
        svOpenArrayHandle svBitVec32 svLogicVec32 svBitPackedArrRef svLogicPackedArrRef
        s_vpi_vecval p_vpi_vecval s_vpi_time p_vpi_time
        dpi_scope dpi_value dpi_buffer dpi_invocation dpi_signature dpi_user_data
        dpi_process
        malloc calloc free realloc strlen strcmp memcpy memcmp memset strcpy std";
    // Include the standard API declarations, including the numbered array
    // accessors generated with token pasting in svdpi.h.
    let dpi_api = name.starts_with("sv")
        && (include_str!("svdpi.h")
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|s| s == name)
            || [
                "svGetArrElemPtr",
                "svGetBitArrElem",
                "svGetLogicArrElem",
                "svPutBitArrElem",
                "svPutLogicArrElem",
            ]
            .iter()
            .any(|p| name.starts_with(p)));
    let helper = (name.starts_with("celox_dpi_") || name.starts_with("dpi_"))
        && [super::RUNTIME, include_str!("celox_dpi_array.h")]
            .iter()
            .any(|source| {
                source
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|s| s == name)
            });
    header_identifier(name)
        && !dpi_api
        && !helper
        && !TYPES
            .split_ascii_whitespace()
            .chain(super::PRIVATE_NAMES.split_ascii_whitespace())
            .any(|s| s == name)
}

fn nested_name(ty: &CallbackType) -> &str {
    ty.record_name
        .as_deref()
        .and_then(|n| n.rsplit([':', '.']).next())
        .unwrap_or_default()
}

// Two independent scopes can reuse a type name. Only the member declarations
// determine the C element type, regardless of the dimensions of each formal.
fn observe<'a>(
    name: &'a str,
    ty: &'a CallbackType,
    definitions: &mut BTreeMap<&'a str, &'a [CallbackField]>,
    ambiguous: &mut BTreeSet<String>,
) {
    if !ty.fields.is_empty() {
        if type_identifier(name)
            && definitions
                .insert(name, &ty.fields)
                .is_some_and(|prior| prior != ty.fields)
        {
            ambiguous.insert(name.to_owned());
        }
        for member in &ty.fields {
            observe(nested_name(&member.ty), &member.ty, definitions, ambiguous);
        }
    }
}

struct Records<'a> {
    header: &'a mut String,
    ambiguous: BTreeSet<String>,
    reserved: BTreeSet<String>,
    emitted: BTreeMap<String, String>,
    renamed: BTreeMap<String, Vec<(&'a [CallbackField], String)>>,
}

impl<'a> Records<'a> {
    // Emit dependencies first. A packed member occupies one canonical C
    // word per 32 SV bits, including the one-word case (H.7.8).
    fn emit(
        &mut self,
        preferred: &str,
        fallback: String,
        shape: &'a CallbackType,
    ) -> Result<String, String> {
        let mut name = if type_identifier(preferred) && !self.ambiguous.contains(preferred) {
            preferred.to_owned()
        } else {
            // An explicitly repeated typedef, like an inherited one, has a
            // single C type even if its SV spelling cannot serve as its name.
            if let Some(names) = self.renamed.get(preferred)
                && let Some((_, name)) = names.iter().find(|(fields, _)| *fields == shape.fields)
            {
                return Ok(name.clone());
            }
            let mut name = fallback;
            while self.reserved.contains(&name) {
                name.push('_');
            }
            name
        };
        // Resolve all the types first. In C++, even an earlier member can
        // hide a later member's typedef, including a generated fallback.
        let mut types = Vec::with_capacity(shape.fields.len());
        for (index, member) in shape.fields.iter().enumerate() {
            let ty = &member.ty;
            types.push(if ty.fields.is_empty() {
                c_type(ty.abi)?.to_owned()
            } else {
                let stem = field_name(shape, index, &[]);
                self.emit(nested_name(ty), format!("{name}_{stem}_t"), ty)?
            });
        }
        let mut body = String::new();
        for (index, member) in shape.fields.iter().enumerate() {
            let ty = &member.ty;
            let c = &types[index];
            let field = field_name(shape, index, &types);
            write!(body, "    {c} {field}").unwrap();
            for dim in &ty.unpacked {
                let (left, right) = dim.ok_or("unsized DPI-C structure member")?;
                write!(body, "[{}]", left.abs_diff(right) as usize + 1).unwrap();
            }
            if ty.fields.is_empty() && ty.abi.is_vector() {
                write!(body, "[{}]", ty.abi.width().div_ceil(32)).unwrap();
            }
            body.push_str(";\n");
        }
        while let Some(prior) = self.emitted.get(&name) {
            if prior == &body {
                return Ok(name);
            }
            name.push('_');
            while self.reserved.contains(&name) {
                name.push('_');
            }
        }
        writeln!(self.header, "typedef struct {{\n{body}}} {name};").unwrap();
        if !preferred.is_empty() && name != preferred {
            self.renamed
                .entry(preferred.to_owned())
                .or_default()
                .push((&shape.fields, name.clone()));
        }
        self.emitted.insert(name.clone(), body);
        Ok(name)
    }
}

pub(super) fn declare(bindings: &mut Bindings, header: &mut String) -> Result<(), String> {
    let mut ambiguous: BTreeSet<_> = bindings.linkage.keys().cloned().collect();
    let mut definitions = BTreeMap::new();
    ambiguous.insert("call".to_owned());
    for sub in bindings.imports.iter().chain(&bindings.exports) {
        for (i, port) in sub.ports.iter().enumerate() {
            ambiguous.insert(format!("a{i}"));
            if let Some(shape) = &port.ty.shape {
                observe(&port.ty.c, shape, &mut definitions, &mut ambiguous);
            }
        }
    }
    let reserved = definitions
        .into_keys()
        .map(str::to_owned)
        .chain(ambiguous.iter().cloned())
        .collect();
    let mut records = Records {
        header,
        ambiguous,
        reserved,
        emitted: BTreeMap::new(),
        renamed: BTreeMap::new(),
    };
    for sub in bindings.imports.iter_mut().chain(&mut bindings.exports) {
        for port in &mut sub.ports {
            let ty = &mut port.ty;
            if let (Some(index), Some(shape)) = (ty.record_position, &ty.shape) {
                ty.c = records.emit(&ty.c, format!("celox_dpi_{}_{index}_t", sub.c), shape)?;
            }
        }
    }
    Ok(())
}

/// C stores successive records at the padded record stride. Only the
/// innermost string array consists of adjacent pointers. Generate a loop
/// for each enclosing array, independent of the actual element counts.
pub(super) fn copy_strings(
    c: &mut String,
    strides: &[Vec<celox_sv_analyzer::ir::DpiRecordArray>],
    record: &celox_sv_analyzer::ir::DpiStructure,
    index: usize,
    open: u8,
    handle: &str,
    elements: &str,
) {
    let size = |dims: &[(i32, i32)]| {
        dims.iter()
            .map(|(l, r)| l.abs_diff(*r) as usize + 1)
            .product::<usize>()
    };
    for (i, field) in record.fields.iter().enumerate() {
        if field.ty != celox_sv_analyzer::ir::DpiType::String {
            continue;
        }
        let mut offset = field.byte_offset.to_string();
        let mut dims = field.bounds.as_slice();
        let arrays = strides.get(i).map_or(&[][..], Vec::as_slice);
        for (depth, array) in arrays.iter().rev().enumerate() {
            let (outer, rest) = dims.split_at(array.rank);
            dims = rest;
            let count = size(outer);
            write!(
                c,
                " for (size_t k{depth}=0; k{depth}<{count}; ++k{depth}) {{"
            )
            .unwrap();
            write!(offset, " + k{depth}*{}", array.bytes).unwrap();
        }
        write!(
            c,
            " copy_strings({handle}, {index}, {elements}, {open}, {}, {offset}, {});",
            record.bytes,
            size(dims)
        )
        .unwrap();
        for _ in arrays {
            c.push_str(" }");
        }
    }
}
