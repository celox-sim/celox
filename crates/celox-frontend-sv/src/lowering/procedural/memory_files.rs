//! Memory files (IEEE 1800-2023 21.4): the words `$readmemh`/`$readmemb`
//! load, and the shape of the array a memory task reads or writes.

use super::*;

/// Inline data and the destination/range operands in the memory loader's order.
pub(in crate::lowering) struct StringMemoryLoad {
    pub args: [sv::ir::SystemTaskArg<sv::ir::Expr>; 4],
    pub text: String,
}

impl StringMemoryLoad {
    pub fn from_args(
        task: sv::ir::SystemTask,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
    ) -> Result<Self, sv::AnalyzerError> {
        let [destination, start, finish, data @ ..] = args else {
            return Err(unsupported(format!("invalid arguments to `{task}`")));
        };
        let mut text = String::new();
        for arg in data {
            let sv::ir::SystemTaskArg::Str(line) = arg else {
                return Err(unsupported(format!(
                    "`{task}` data must be string literals"
                )));
            };
            text.push_str(line);
            text.push('\n');
        }
        let args = [
            sv::ir::SystemTaskArg::Empty,
            destination.clone(),
            start.clone(),
            finish.clone(),
        ];
        Ok(Self { args, text })
    }
}

impl ProcModule<'_> {
    /// The load `$readmemh`/`$readmemb` (IEEE 1800-2023 21.4) makes, with
    /// the values of its optional start and finish addresses, and the
    /// variable it loads. The file is read when the load runs; a name that
    /// is not a constant string (see [`constant_file_name`]) is left empty
    /// for the code that runs it to give.
    pub fn readmem_load(
        &mut self,
        format: sv::ir::MemoryFormat,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
        start: Option<i128>,
        finish: Option<i128>,
        site: Option<&sv::ir::SourceSpan>,
    ) -> Result<(SourceVarId, celox_design::MemoryFileLoad), sv::AnalyzerError> {
        let name = sv::ir::SystemTask::Readmem(format).name();
        let filename = memory_file_name(name, args)?;
        // Veryl also emits a constant element select, which loads from that
        // element on.
        let (destination, select_lsb) = match args.get(1) {
            Some(sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Ident(destination))) => {
                (destination, None)
            }
            Some(sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Select { expr, lsb, .. }))
                if let sv::ir::Expr::Ident(destination) = &**expr =>
            {
                let lsb = sv::typecheck::eval_const_expr_with_types(
                    lsb,
                    self.constants,
                    self.parameter_types,
                )
                .and_then(|lsb| usize::try_from(lsb).ok())
                .ok_or_else(|| {
                    unsupported(format!("`{name}` destination with a run-time index"))
                })?;
                (destination, Some(lsb))
            }
            _ => {
                return Err(unsupported(format!(
                    "`{name}` destination that is not an array"
                )));
            }
        };
        let id = self
            .id(destination)
            .ok_or_else(|| unsupported(format!("`{name}` destination `{destination}`")))?;
        let variable = self.var(id);
        let (Some(memory), Some(element_width)) = (
            self.fixed_memories.get(&id),
            unpacked_element_width(variable),
        ) else {
            return Err(unsupported(format!(
                "`{name}` destination that is not an unpacked array"
            )));
        };
        // A single dimension is addressed by its index values; several are
        // addressed in their storage order.
        let depth = variable.width / element_width;
        let (left, right) = match memory.bounds.as_slice() {
            [bound] => *bound,
            _ => (0, depth as i128 - 1),
        };
        let (low, high) = (left.min(right), left.max(right));
        let selected = select_lsb.map(|lsb| {
            let position = (lsb / element_width) as i128;
            if left <= right {
                left + position
            } else {
                left - position
            }
        });
        let start = start.or(selected).unwrap_or(low);
        let finish = finish.unwrap_or(high);
        let addressing = if memory
            .enumeration
            .is_some_and(|ty| ty.exact_enum_words().is_some())
        {
            celox_design::MemoryFileAddressing::EnumRange {
                left,
                right,
                start,
                finish,
            }
        } else {
            celox_design::MemoryFileAddressing::Range {
                left,
                right,
                start,
                finish,
            }
        };
        let load = celox_design::MemoryFileLoad {
            radix: format.base(),
            file: filename,
            base: None,
            base_key: None,
            element_width,
            addressing,
            location: report_location(site),
            index_members: None,
            word_members: memory
                .enumeration
                .and_then(|ty| ty.enum_file_words(element_width)),
        };
        Ok((id, load))
    }

    /// Describe a heap-backed memory load, retaining its index type or
    /// declared bounds. The call supplies the actual range at execution.
    pub fn readmem_container_load(
        &self,
        format: sv::ir::MemoryFormat,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
        target: &MemoryContainer<'_>,
        site: Option<&sv::ir::SourceSpan>,
    ) -> Result<celox_design::MemoryFileLoad, sv::AnalyzerError> {
        let name = sv::ir::SystemTask::Readmem(format).name();
        let layout = &target.layout;
        let given = |index: usize| {
            matches!(args.get(index), Some(sv::ir::SystemTaskArg::Expr(_))).then_some(0)
        };
        let addressing = match layout.kind {
            sv::ir::ContainerKind::Associative {
                key_width,
                signed,
                string: false,
                object: false,
            } => {
                let key_width = key_width.unwrap_or(64);
                if key_width > 64 {
                    return Err(unsupported(format!(
                        "`{name}` into an associative array whose index is wider than 64 bits"
                    )));
                }
                celox_design::MemoryFileAddressing::Associative {
                    address_bits: key_width,
                    signed,
                    start: given(2),
                    finish: given(3),
                }
            }
            sv::ir::ContainerKind::Associative { .. } => {
                return Err(unsupported(format!(
                    "`{name}` destination that is not an array"
                )));
            }
            sv::ir::ContainerKind::Dynamic | sv::ir::ContainerKind::Queue { .. } => {
                let (left, descending) = target
                    .bounds
                    .map_or((0, false), |(left, right)| (left, left > right));
                celox_design::MemoryFileAddressing::Sequence {
                    left,
                    descending,
                    start: given(2),
                    finish: given(3),
                }
            }
        };
        Ok(celox_design::MemoryFileLoad {
            radix: format.base(),
            file: memory_file_name(name, args)?,
            base: None,
            base_key: None,
            element_width: layout.width as usize,
            addressing,
            location: report_location(site),
            index_members: layout
                .key_enum_values
                .as_ref()
                .map(|values| values.values().to_vec()),
            word_members: layout
                .enum_values
                .as_ref()
                .map(|values| values.values().to_vec()),
        })
    }

    pub fn file_memory_shape(
        &self,
        id: SourceVarId,
    ) -> Result<(i128, i128, usize), sv::AnalyzerError> {
        let Some(memory) = self.fixed_memories.get(&id) else {
            return Err(unsupported("$writemem requires a static unpacked array"));
        };
        let Some(width) = unpacked_element_width(self.var(id)) else {
            return Err(unsupported("$writemem packed element type"));
        };
        let (left, right) = match memory.bounds.as_slice() {
            [bound] => *bound,
            _ => (0, (self.var(id).width / width) as i128 - 1),
        };
        Ok((left, right, width))
    }
}

/// The bounds of the array a SystemVerilog load writes and the addresses it
/// loads from and toward: `(left, right, start, finish)`.
pub(in crate::lowering) fn range_addresses(
    load: &celox_design::MemoryFileLoad,
) -> (i128, i128, i128, i128) {
    match load.addressing {
        celox_design::MemoryFileAddressing::Range {
            left,
            right,
            start,
            finish,
        }
        | celox_design::MemoryFileAddressing::EnumRange {
            left,
            right,
            start,
            finish,
            ..
        } => (left, right, start, finish),
        // [`ProcModule::readmem_load`] addresses a range; an offset load
        // counts its positions from zero.
        celox_design::MemoryFileAddressing::Offset { start, depth } => {
            let last = depth as i128 - 1;
            (0, last, start as i128, last)
        }
        // An associative array has no bounds; its addresses are indices.
        celox_design::MemoryFileAddressing::Associative { start, finish, .. }
        | celox_design::MemoryFileAddressing::Sequence { start, finish, .. } => {
            let (start, finish) = (start.unwrap_or(0), finish.unwrap_or(0));
            (start, finish, start, finish)
        }
    }
}

/// The file name of a `$readmemh`/`$readmemb` call when it is a constant
/// string, or the empty string for a name the task evaluates when it
/// executes.
fn memory_file_name(
    name: &str,
    args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
) -> Result<String, sv::AnalyzerError> {
    Ok(match args.first() {
        Some(sv::ir::SystemTaskArg::Str(filename)) => String::from_utf8(unescape(filename)?)
            .map_err(|_| unsupported(format!("`{name}` with a file name that is not UTF-8")))?,
        Some(sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Literal(value)))
            if let Some(filename) = literal_characters(value) =>
        {
            filename
        }
        _ => String::new(),
    })
}

pub(in crate::lowering) struct MemoryContainer<'a> {
    pub value: &'a sv::ir::Expr,
    pub layout: sv::ir::ContainerLayout,
    pub bounds: Option<(i128, i128)>,
}

/// The element store supplied by the analyzer for a heap-backed memory.
pub(in crate::lowering) fn container_load(
    args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
) -> Option<MemoryContainer<'_>> {
    let Some(sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Call { callee, args, .. })) = args.get(1)
    else {
        return None;
    };
    let sv::ir::Callee::Object(op) = callee else {
        return None;
    };
    let sv::ir::ObjectOp::Container {
        op: sv::ir::ContainerOp::Set,
        ref layout,
    } = **op
    else {
        return None;
    };
    let (value, bounds) = match args.as_slice() {
        [Some(value)] => (value, None),
        [
            Some(value),
            Some(sv::ir::Expr::Literal(left)),
            Some(sv::ir::Expr::Literal(right)),
        ] => (value, Some((left.parse().ok()?, right.parse().ok()?))),
        _ => return None,
    };
    Some(MemoryContainer {
        value,
        layout: layout.clone(),
        bounds,
    })
}

/// The variable `$readmemh`/`$readmemb` writes, if it is a task of these.
pub(in crate::lowering) fn readmem_destination(
    task: sv::ir::SystemTask,
    args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
) -> Option<&str> {
    match args.get(task.memory_destination()?)? {
        sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Ident(destination)) => Some(destination),
        sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Select { expr, .. }) => match &**expr {
            sv::ir::Expr::Ident(destination) => Some(destination),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the file name argument of `$readmemh`/`$readmemb` is a constant
/// string, whose file [`ProcModule::readmem`] reads when the design is
/// compiled.
pub(in crate::lowering) fn constant_file_name(
    arg: Option<&sv::ir::SystemTaskArg<sv::ir::Expr>>,
) -> bool {
    match arg {
        Some(sv::ir::SystemTaskArg::Str(_)) => true,
        Some(sv::ir::SystemTaskArg::Expr(sv::ir::Expr::Literal(value))) => {
            literal_characters(value).is_some()
        }
        _ => false,
    }
}

/// The characters of a constant integral value that holds a character
/// string, such as a `string` parameter substituted as its bytes: one per
/// byte, most significant first, without the zero bytes that only pad it
/// (IEEE 1800-2023 21.4, 6.16). `None` for a value with unknown bits.
pub(super) fn literal_characters(value: &str) -> Option<String> {
    let literal = sv::typecheck::parse_integral_literal(value)?;
    if literal.mask != BigUint::from(0u8) {
        return None;
    }
    let bytes = literal.value.to_bytes_be();
    String::from_utf8(bytes.into_iter().filter(|byte| *byte != 0).collect()).ok()
}
