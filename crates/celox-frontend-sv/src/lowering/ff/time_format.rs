//! The format of `%t` (IEEE 1800-2023 20.4.3).
//!
//! `$timeformat` stores its format in a variable of the design's state,
//! [`TIME_FORMAT`], which every module of a design that calls it shares.
//! Each site that converts a time with `%t` captures the variable with its
//! arguments, so an event is formatted as the format was when the site ran,
//! and checkpoints, restores and mirrors carry the format with the rest of
//! the state.

use super::*;
use celox_design::time_format::{
    FIELD_WIDTH, MAX_FIELD_WIDTH, MAX_PRECISION, PRECISION, SET, SUFFIX, SUFFIX_BYTES,
    SUFFIX_LENGTH, UNITS,
};

/// The units numbers `$timeformat` accepts: 100 s to 1 fs (IEEE 1800-2023
/// 20.4.3).
const MIN_UNITS: i32 = -15;
const MAX_UNITS: i32 = 2;

/// The package of the [`TIME_FORMAT`] variable, and the variable itself.
pub(crate) const TIME_FORMAT: &str = "$timeformat";

/// Whether `module` calls `$timeformat`, which makes the design share the
/// [`TIME_FORMAT`] variable.
pub(crate) fn calls_time_format(module: &sv::ir::Module) -> bool {
    shared_tasks(module).time_format
}

/// Both tasks need information from modules other than the caller. Collect
/// them in the same traversal even for large hierarchies.
#[derive(Default)]
pub(in crate::lowering) struct SharedTasks {
    pub time_format: bool,
    pub dump_ports: bool,
}

pub(in crate::lowering) fn shared_tasks(module: &sv::ir::Module) -> SharedTasks {
    let mut found = SharedTasks::default();
    let mut visit = |stmts: &[sv::ir::Stmt]| {
        for stmt in stmts {
            stmt.walk(&mut |stmt| {
                if let sv::ir::Stmt::SystemTask { task, .. } = stmt {
                    match task {
                        sv::ir::SystemTask::Timeformat => found.time_format = true,
                        sv::ir::SystemTask::Vcd(sv::ir::VcdTask::Ports) => found.dump_ports = true,
                        _ => {}
                    }
                }
            });
        }
    };
    for process in module.initial_processes() {
        visit(process.body());
    }
    for process in module.ff_processes() {
        visit(process.body());
    }
    for process in module.comb_processes() {
        visit(process.body());
    }
    for subroutine in module.subroutines() {
        visit(&subroutine.body);
    }
    found
}

/// Whether `template` converts a time with `%t`.
pub(in crate::lowering) fn converts_time(template: &str) -> bool {
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            continue;
        }
        while chars
            .next_if(|ch| matches!(ch, '-' | '+' | ' ' | '#' | '0'))
            .is_some()
        {}
        while chars.next_if(char::is_ascii_digit).is_some() {}
        if chars.next_if_eq(&'.').is_some() {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        }
        if matches!(chars.next(), Some('t' | 'T')) {
            return true;
        }
    }
    false
}

/// The [`TIME_FORMAT`] variable as an operand of a site whose format
/// `converts` a time, when the design calls `$timeformat`.
pub(in crate::lowering) fn time_format_operand(
    module: &ProcModule<'_>,
    converts: bool,
) -> Option<sv::ir::Expr> {
    (converts && module.id(TIME_FORMAT).is_some())
        .then(|| sv::ir::Expr::Ident(TIME_FORMAT.to_string()))
}

impl Ff<'_, '_> {
    /// `$timeformat(units, precision, suffix, width)`, to which the
    /// analyzer appended the power of ten seconds of the simulation's time
    /// unit: it stores the format, with the units counted from the time
    /// unit, in the [`TIME_FORMAT`] variable. Units outside 2 to -15 end the
    /// simulation with an error, as a constant outside them fails the
    /// analysis (IEEE 1800-2023 20.4.3), and so do a negative precision or
    /// field width; Celox prints at most [`MAX_PRECISION`] decimal places
    /// and pads to at most [`MAX_FIELD_WIDTH`] characters, and a larger one
    /// is an error that says so.
    pub(super) fn time_format(
        &mut self,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
    ) -> Result<(), sv::AnalyzerError> {
        use sv::ir::SystemTaskArg;
        let id = self
            .m
            .id(TIME_FORMAT)
            .ok_or_else(|| unsupported("`$timeformat` without its format variable"))?;
        // Capture each argument before any later call can change it. Include
        // the suffix even when the final field width calls a subroutine.
        let mut fields = args.to_vec();
        if let Some(last) = fields
            .iter()
            .rposition(|arg| matches!(arg, SystemTaskArg::Expr(e) if self.m.calls(e)))
        {
            for (index, arg) in fields[..=last].iter_mut().enumerate() {
                if let SystemTaskArg::Expr(expr) = arg {
                    *expr = self.hoist(expr)?;
                    if index < last && !matches!(expr, sv::ir::Expr::Literal(_)) {
                        // Units, precision and field width use 32-bit arithmetic.
                        // Only the suffix is evaluated at its own type.
                        let context = (index != 2).then_some((32, true));
                        *expr = self.heap_operand(expr, context, None)?;
                    }
                }
            }
        }
        let [
            SystemTaskArg::Expr(units),
            SystemTaskArg::Expr(precision),
            suffix,
            SystemTaskArg::Expr(width),
            SystemTaskArg::Expr(tick),
        ] = fields.as_slice()
        else {
            return Err(unsupported("`$timeformat` arguments"));
        };
        let units = self.eval(units, Some((32, true)))?;
        let precision = self.eval(precision, Some((32, true)))?;
        let (suffix, length) = self.time_format_suffix(suffix)?;
        let width = self.eval(width, Some((32, true)))?;
        self.fail_outside(
            units,
            MIN_UNITS,
            MAX_UNITS,
            format!(
                "`$timeformat` units number is outside {MIN_UNITS}..{MAX_UNITS} (IEEE 1800-2023 20.4.3)"
            ),
        );
        for (value, name, most) in [
            (precision, "precision number", MAX_PRECISION),
            (width, "minimum field width", MAX_FIELD_WIDTH),
        ] {
            self.fail_outside(
                value,
                0,
                i32::MAX,
                format!("`$timeformat` {name} is outside 0.. (IEEE 1800-2023 20.4.3)"),
            );
            self.fail_outside(
                value,
                0,
                most,
                format!("`$timeformat` {name} above {most} is not supported"),
            );
        }
        let tick = self.eval(tick, Some((32, true)))?;
        let counted = self.b.alloc_bit(32, true);
        self.b
            .emit(SIRInstruction::Binary(counted, units, BinaryOp::Sub, tick));
        for (offset, value) in [
            (UNITS, counted),
            (PRECISION, precision),
            (FIELD_WIDTH, width),
        ] {
            self.store(id, SIROffset::Static(offset), 32, value);
        }
        self.store(id, SIROffset::Static(SUFFIX), 8 * SUFFIX_BYTES, suffix);
        self.store(id, SIROffset::Static(SUFFIX_LENGTH), 8, length);
        let set = self.b.alloc_bit(1, false);
        self.b.emit(SIRInstruction::Imm(set, SIRValue::new(1u8)));
        self.store(id, SIROffset::Static(SET), 1, set);
        Ok(())
    }

    /// Pack the suffix into the shared format state before updating any field.
    fn time_format_suffix(
        &mut self,
        suffix: &sv::ir::SystemTaskArg<sv::ir::Expr>,
    ) -> Result<(RegisterId, RegisterId), sv::AnalyzerError> {
        use sv::ir::SystemTaskArg;
        const BITS: usize = SUFFIX_BYTES * 8;
        let limit_error = || format!("`$timeformat` suffix longer than {SUFFIX_BYTES} characters");
        let bytes = match suffix {
            SystemTaskArg::Empty => Vec::new(),
            SystemTaskArg::Str(text) => unescape(text)?,
            SystemTaskArg::Expr(sv::ir::Expr::Literal(text)) => {
                let literal = sv::typecheck::parse_integral_literal(text).ok_or_else(|| {
                    unsupported("`$timeformat` suffix must be a string or packed integral value")
                })?;
                if literal.value.is_zero() {
                    Vec::new()
                } else {
                    literal.value.to_bytes_be()
                }
            }
            SystemTaskArg::Expr(expr) => {
                let (packed, length) = if self.m.expr_is_string(expr) {
                    let handle = self.handle(expr)?;
                    let length = self.heap_call(celox_heap::ops::LEN, &[handle]);
                    self.check_suffix_length(length, limit_error());
                    (self.pack_suffix_string(handle, length), length)
                } else {
                    let value = self.eval(expr, None)?;
                    let width = self.b.register(&value).width();
                    let known = self.b.alloc_bit(width, false);
                    self.b
                        .emit(SIRInstruction::Unary(known, UnaryOp::ToTwoState, value));
                    // Packed values have leading zero padding, but a zero byte
                    // after their first character belongs to the suffix (11.10.2).
                    let zeros = self.b.alloc_bit(64, false);
                    self.b.emit(SIRInstruction::Unary(
                        zeros,
                        UnaryOp::CountLeadingZeros,
                        known,
                    ));
                    let rounded = self.constant64(width as u64 + 7);
                    let bits = self.b.alloc_bit(64, false);
                    self.b
                        .emit(SIRInstruction::Binary(bits, rounded, BinaryOp::Sub, zeros));
                    let three = self.constant64(3);
                    let length = self.b.alloc_bit(64, false);
                    self.b
                        .emit(SIRInstruction::Binary(length, bits, BinaryOp::Shr, three));
                    if width > BITS {
                        self.check_suffix_length(length, limit_error());
                    }
                    let packed = self.b.alloc_bit(BITS, false);
                    self.b
                        .emit(SIRInstruction::Unary(packed, UnaryOp::Ident, known));
                    (packed, length)
                };
                let byte_length = self.b.alloc_bit(8, false);
                self.b
                    .emit(SIRInstruction::Slice(byte_length, length, 0, 8));
                return Ok((packed, byte_length));
            }
        };
        if bytes.len() > SUFFIX_BYTES {
            return Err(unsupported(limit_error()));
        }
        let packed = self.b.alloc_bit(BITS, false);
        self.b.emit(SIRInstruction::Imm(
            packed,
            SIRValue::new(BigUint::from_bytes_be(&bytes)),
        ));
        let length = self.b.alloc_bit(8, false);
        self.b.emit(SIRInstruction::Imm(
            length,
            SIRValue::new(bytes.len() as u8),
        ));
        Ok((packed, length))
    }

    fn check_suffix_length(&mut self, length: RegisterId, message: String) {
        let limit = self.constant64(SUFFIX_BYTES as u64);
        let exceeds = self.b.alloc_bit(1, false);
        self.b.emit(SIRInstruction::Binary(
            exceeds,
            length,
            BinaryOp::GtU,
            limit,
        ));
        self.fail_if(exceeds, message);
    }

    /// Snapshot a runtime string, most significant byte first. The caller
    /// checked its length, so this loop executes at most SUFFIX_BYTES times.
    fn pack_suffix_string(&mut self, handle: RegisterId, length: RegisterId) -> RegisterId {
        const BITS: usize = SUFFIX_BYTES * 8;
        let zero = self.constant64(0);
        let empty = self.b.alloc_bit(BITS, false);
        self.b.emit(SIRInstruction::Imm(empty, SIRValue::new(0u8)));
        let index = self.b.alloc_bit(64, false);
        let packed = self.b.alloc_bit(BITS, false);
        let head = self.b.new_block_with(vec![index, packed]);
        let body = self.b.new_block();
        let result = self.b.alloc_bit(BITS, false);
        let done = self.b.new_block_with(vec![result]);
        self.b
            .seal_block(SIRTerminator::Jump(head, vec![zero, empty]));
        self.b.switch_to_block(head);
        let more = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(more, index, BinaryOp::LtU, length));
        self.b.seal_block(SIRTerminator::Branch {
            cond: more,
            true_block: (body, vec![]),
            false_block: (done, vec![packed]),
        });
        self.b.switch_to_block(body);
        let character = self.heap_call(celox_heap::ops::GETC, &[handle, index]);
        let byte = self.b.alloc_bit(8, false);
        self.b.emit(SIRInstruction::Slice(byte, character, 0, 8));
        let tail = self.b.alloc_bit(BITS - 8, false);
        self.b
            .emit(SIRInstruction::Slice(tail, packed, 0, BITS - 8));
        let appended = self.b.alloc_bit(BITS, false);
        self.b
            .emit(SIRInstruction::Concat(appended, vec![tail, byte]));
        let one = self.constant64(1);
        let next = self.b.alloc_bit(64, false);
        self.b
            .emit(SIRInstruction::Binary(next, index, BinaryOp::Add, one));
        self.b
            .seal_block(SIRTerminator::Jump(head, vec![next, appended]));
        self.b.switch_to_block(done);
        result
    }

    /// End the simulation with the error `message` unless the 32-bit signed
    /// `value` is from `low` to `high`.
    fn fail_outside(&mut self, value: RegisterId, low: i32, high: i32, message: String) {
        let mut compare = |op, bound: i32| {
            let immediate = self.b.alloc_bit(32, true);
            self.b.emit(SIRInstruction::Imm(
                immediate,
                SIRValue::new(BigUint::from(bound as u32)),
            ));
            let result = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Binary(result, value, op, immediate));
            result
        };
        let (below, above) = (compare(BinaryOp::LtS, low), compare(BinaryOp::GtS, high));
        let outside = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(outside, below, BinaryOp::Or, above));
        self.fail_if(outside, message);
    }

    fn fail_if(&mut self, outside: RegisterId, message: String) {
        let error = self.b.new_block();
        let inside = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: outside,
            true_block: (error, Vec::new()),
            false_block: (inside, Vec::new()),
        });
        self.b.switch_to_block(error);
        let code = self.m.runtime_error(message);
        self.b.seal_block(SIRTerminator::Error(code));
        self.b.switch_to_block(inside);
    }
}
