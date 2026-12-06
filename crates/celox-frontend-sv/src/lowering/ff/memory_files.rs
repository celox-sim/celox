//! `$readmemh` and `$readmemb` in imperative code: the file is read when the
//! task executes (IEEE 1800-2023 21.4).

use super::*;
use celox_frontend_core::memory_file::lowering::{
    MemoryInput, lower_memory_file_load, message_present,
};

impl Ff<'_, '_> {
    /// `$readmemh`/`$readmemb`: the heap's memory-file reader reads the file
    /// when the task executes, and the words it gives are stored into the
    /// memory, whose other words keep their values. A warning or an error
    /// of the load is reported then; an error terminates the load, keeping
    /// the words loaded before it, and the simulation goes on.
    pub(super) fn readmem(
        &mut self,
        format: sv::ir::MemoryFormat,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
        text: Option<&str>,
        site: Option<&sv::ir::SourceSpan>,
    ) -> Result<(), sv::AnalyzerError> {
        let task = sv::ir::SystemTask::Readmem(format);
        // The file name is evaluated first, then the addresses (IEEE
        // 1800-2023 21.4).
        let input = if let Some(text) = text {
            MemoryInput::Text(text)
        } else if constant_file_name(args.first()) {
            MemoryInput::File(None)
        } else {
            let Some(sv::ir::SystemTaskArg::Expr(name)) = args.first() else {
                return Err(unsupported(format!("`{task}` without a file name")));
            };
            let name = self.string_argument(name)?;
            MemoryInput::File(Some(self.handle(&name)?))
        };
        if let Some(target) = container_load(args) {
            return self.readmem_container(format, args, input, target, site);
        }
        let (id, load) = self.m.readmem_load(format, args, None, None, site)?;
        let (_, _, default_start, default_finish) = range_addresses(&load);
        let mut addresses = [None, None];
        let mut unknown = None;
        for (slot, arg) in addresses.iter_mut().zip(args.iter().skip(2)) {
            let sv::ir::SystemTaskArg::Expr(expr) = arg else {
                continue;
            };
            let (value, value_unknown) = self.address_operand(expr, 64, true)?;
            *slot = Some(value);
            unknown = Some(match unknown {
                None => value_unknown,
                Some(previous) => {
                    let either = self.b.alloc_bit(64, false);
                    self.b.emit(SIRInstruction::Binary(
                        either,
                        previous,
                        BinaryOp::Or,
                        value_unknown,
                    ));
                    either
                }
            });
        }
        let range = match (addresses, unknown) {
            ([start, finish], Some(unknown)) => {
                let mut address = |given: Option<RegisterId>, default: i128| match given {
                    Some(register) => register,
                    None => self.constant64(default as i64 as u64),
                };
                Some((
                    address(start, default_start),
                    address(finish, default_finish),
                    unknown,
                ))
            }
            _ => None,
        };
        let element_width = load.element_width;
        if let Some((lsb, msb)) = load.written_bits() {
            self.writes
                .memory_loads
                .push((id, BitAccess::new(lsb, msb)));
        }
        let four_state = self.m.four_state && self.m.var(id).is_4state;
        let messages = lower_memory_file_load(
            self,
            |this| &mut this.b,
            &load,
            input,
            range,
            four_state,
            |this, position, word| {
                let offset = SIROffset::Element {
                    index: position,
                    element_width,
                    bit_offset: 0,
                    dynamic_bit_offset: None,
                };
                this.store(id, offset, element_width, word);
            },
        );
        for (severity, message) in [
            (celox_design::Severity::Warning, messages.warning),
            (celox_design::Severity::Error, messages.error),
        ] {
            self.report_message(severity, message, site)?;
        }
        Ok(())
    }

    /// Store each loaded word at its sequence position or associative key.
    fn readmem_container(
        &mut self,
        format: sv::ir::MemoryFormat,
        args: &[sv::ir::SystemTaskArg<sv::ir::Expr>],
        input: MemoryInput<'_>,
        target: MemoryContainer<'_>,
        site: Option<&sv::ir::SourceSpan>,
    ) -> Result<(), sv::AnalyzerError> {
        let load = self.m.readmem_container_load(format, args, &target, site)?;
        let container = target.value;
        let layout = target.layout;
        let (key_width, signed) = match layout.kind {
            sv::ir::ContainerKind::Associative {
                key_width, signed, ..
            } => (key_width.unwrap_or(64), signed),
            _ => (64, true),
        };
        let mut addresses = [None, None];
        let mut range_info = None;
        for (slot, arg) in addresses.iter_mut().zip(args.iter().skip(2)) {
            let sv::ir::SystemTaskArg::Expr(expr) = arg else {
                continue;
            };
            // A bound is an index, given as its bit pattern (21.4.1).
            let (value, value_unknown) = self.address_operand(expr, key_width as usize, signed)?;
            *slot = Some(value);
            range_info = Some(match range_info {
                None => value_unknown,
                Some(previous) => {
                    let either = self.b.alloc_bit(64, false);
                    self.b.emit(SIRInstruction::Binary(
                        either,
                        previous,
                        BinaryOp::Or,
                        value_unknown,
                    ));
                    either
                }
            });
        }
        if matches!(
            load.addressing,
            celox_design::MemoryFileAddressing::Sequence { .. }
        ) {
            // Sample the size after the address expressions, which can change it.
            let size = sv::ir::Expr::Call {
                callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Container {
                    op: sv::ir::ContainerOp::Size,
                    layout: layout.clone(),
                })),
                args: vec![Some(container.clone())],
                arg_order: Vec::new(),
            };
            let size = self.hoist(&size)?;
            let size = self.eval(&size, Some((64, false)))?;
            let shift = self.constant64(2);
            let info = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Binary(info, size, BinaryOp::Shl, shift));
            range_info = Some(if let Some(flags) = range_info {
                let combined = self.b.alloc_bit(64, false);
                self.b
                    .emit(SIRInstruction::Binary(combined, flags, BinaryOp::Or, info));
                combined
            } else {
                info
            });
        }
        // An address the call does not give is not read.
        let range = range_info.map(|range_info| {
            let [start, finish] =
                addresses.map(|address| address.unwrap_or_else(|| self.constant64(0)));
            (start, finish, range_info)
        });
        let width = layout.width as usize;
        // An x or z of the file is 0 in a 2-state element (21.4.2).
        let four_state = self.m.four_state && !layout.two_state;
        let set = |key: String, value: String| sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Container {
                op: sv::ir::ContainerOp::Set,
                layout,
            })),
            args: vec![
                Some(container.clone()),
                Some(sv::ir::Expr::Ident(key)),
                Some(sv::ir::Expr::Ident(value)),
            ],
            arg_order: Vec::new(),
        };
        let mut failure = None;
        let messages = lower_memory_file_load(
            self,
            |this| &mut this.b,
            &load,
            input,
            range,
            four_state,
            |this, position, word| {
                let index = this.b.alloc_bit(key_width as usize, false);
                this.b.emit(SIRInstruction::Slice(
                    index,
                    position,
                    0,
                    key_width as usize,
                ));
                let (key, key_name) =
                    this.m
                        .temp("readmem_index", key_width as usize, signed, false);
                this.store(key, SIROffset::Static(0), key_width as usize, index);
                let (value, value_name) = this.m.temp("readmem_word", width, false, four_state);
                this.store(value, SIROffset::Static(0), width, word);
                if let Err(error) = this.store_place(&set.clone()(key_name, value_name)) {
                    failure.get_or_insert(error);
                }
            },
        );
        if let Some(error) = failure {
            return Err(error);
        }
        for (severity, message) in [
            (celox_design::Severity::Warning, messages.warning),
            (celox_design::Severity::Error, messages.error),
        ] {
            self.report_message(severity, message, site)?;
        }
        Ok(())
    }

    /// Address `expr` as the bit pattern of an address of `limit_bits`
    /// bits, signed when `limit_signed`, in a 64-bit register, with its
    /// flags in a 64-bit register: 1 when it has an unknown bit, 2 when
    /// that address type cannot hold it, which no array is addressed by.
    fn address_operand(
        &mut self,
        expr: &sv::ir::Expr,
        limit_bits: usize,
        limit_signed: bool,
    ) -> Result<(RegisterId, RegisterId), sv::AnalyzerError> {
        let signed = self.expr_signed(expr);
        let expr = self.hoist(expr)?;
        let natural = self.eval(&expr, None)?;
        let wide = self.b.register(&natural).width().max(64);
        let value = self.eval(&expr, Some((wide, signed)))?;
        let unknown = self.b.alloc_bit(1, false);
        if let RegisterType::Logic { width } = self.b.register(&value).clone() {
            // The planes of whole 64-bit words.
            let (value, width) = if width.is_multiple_of(64) {
                (value, width)
            } else {
                let words = width.next_multiple_of(64);
                let widened = self.b.alloc_logic(words);
                self.b
                    .emit(SIRInstruction::Unary(widened, UnaryOp::Ident, value));
                (widened, words)
            };
            let planes = self.b.alloc_bit(2 * width, false);
            self.b
                .emit(SIRInstruction::Unary(planes, UnaryOp::ToPlanes, value));
            let mask = self.b.alloc_bit(width, false);
            self.b
                .emit(SIRInstruction::Slice(mask, planes, width, width));
            let zero = self.b.alloc_bit(width, false);
            self.b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
            self.b
                .emit(SIRInstruction::Binary(unknown, mask, BinaryOp::Ne, zero));
        } else {
            self.b
                .emit(SIRInstruction::Imm(unknown, SIRValue::new(0u64)));
        }
        let known = self.b.alloc_bit(wide, signed);
        self.b
            .emit(SIRInstruction::Unary(known, UnaryOp::ToTwoState, value));
        // The bits above those of the address type must be all zero, or
        // all ones continuing its sign for a signed address type whose
        // address is signed.
        let start = if limit_signed {
            limit_bits - 1
        } else {
            limit_bits
        };
        let unrepresentable = self.b.alloc_bit(1, false);
        if wide > start {
            let high = self.b.alloc_bit(wide - start, false);
            self.b
                .emit(SIRInstruction::Slice(high, known, start, wide - start));
            let zero = self.b.alloc_bit(wide - start, false);
            self.b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u64)));
            let nonzero = self.b.alloc_bit(1, false);
            self.b
                .emit(SIRInstruction::Binary(nonzero, high, BinaryOp::Ne, zero));
            if limit_signed && signed {
                let ones = self.b.alloc_bit(wide - start, false);
                self.b.emit(SIRInstruction::Imm(
                    ones,
                    SIRValue::new((BigUint::from(1u8) << (wide - start)) - 1u8),
                ));
                let not_ones = self.b.alloc_bit(1, false);
                self.b
                    .emit(SIRInstruction::Binary(not_ones, high, BinaryOp::Ne, ones));
                self.b.emit(SIRInstruction::Binary(
                    unrepresentable,
                    nonzero,
                    BinaryOp::And,
                    not_ones,
                ));
            } else {
                self.b.emit(SIRInstruction::Unary(
                    unrepresentable,
                    UnaryOp::Ident,
                    nonzero,
                ));
            }
        } else {
            self.b
                .emit(SIRInstruction::Imm(unrepresentable, SIRValue::new(0u64)));
        }
        let low = self.b.alloc_bit(64, false);
        self.b.emit(SIRInstruction::Slice(low, known, 0, 64));
        let flags = self.b.alloc_bit(2, false);
        self.b.emit(SIRInstruction::Concat(
            flags,
            vec![unrepresentable, unknown],
        ));
        let flags64 = self.b.alloc_bit(64, false);
        self.b
            .emit(SIRInstruction::Unary(flags64, UnaryOp::Ident, flags));
        Ok((low, flags64))
    }

    /// Report string `message`, a 64-bit handle, at `severity` unless it is
    /// empty.
    fn report_message(
        &mut self,
        severity: celox_design::Severity,
        message: RegisterId,
        site: Option<&sv::ir::SourceSpan>,
    ) -> Result<(), sv::AnalyzerError> {
        let present = message_present(&mut self.b, message);
        let report = self.b.new_block();
        let done = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: present,
            true_block: (report, Vec::new()),
            false_block: (done, Vec::new()),
        });
        self.b.switch_to_block(report);
        let handle = self.b.alloc_bit(celox_design::HANDLE_WIDTH, false);
        self.b.emit(SIRInstruction::Slice(
            handle,
            message,
            0,
            celox_design::HANDLE_WIDTH,
        ));
        // A report carries the time it is issued at (IEEE 1800-2023 20.10).
        let time = sv::ir::Expr::Ident(self.m.time_slot());
        let time = self.eval(&time, None)?;
        let time_width = self.b.register(&time).width();
        let site_id = self.m.event_site(RuntimeEventSite {
            kind: RuntimeEventKind::Report(severity),
            template: Some("%s".to_string()),
            sizing: DisplaySizing::Ieee,
            scope: None,
            location: report_location(site),
            assertion: None,
            deferred: None,
            timestamp_arg: true,
            time_format_arg: false,
            arg_widths: vec![celox_design::HANDLE_WIDTH, time_width],
            arg_signed: vec![false, false],
            arg_is_string: vec![false, false],
            arg_float_precision: vec![None, None],
            arg_is_handle: vec![true, false],
            home: None,
        });
        self.b.emit(SIRInstruction::RuntimeEvent {
            site_id,
            args: vec![handle, time],
        });
        self.b.seal_block(SIRTerminator::Jump(done, Vec::new()));
        self.b.switch_to_block(done);
        Ok(())
    }
}
