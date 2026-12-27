//! UVM register backdoor reads of integral signals.
use super::*;
use celox_design::{HostRequestSite, PortTypeKind, ValueKind};
use celox_runtime::{Halt, SimulatorErrorCode};

/// A partly selected memory has a size but no integral value to read.
enum HdlSelection {
    Array(usize),
    Bits(SignalSlot, usize, usize),
}

impl HdlSelection {
    fn size(self) -> usize {
        match self {
            Self::Array(count) => count,
            Self::Bits(_, _, width) => width,
        }
    }
}

impl<B: SimBackend> Simulator<B> {
    pub(crate) fn run_hdl_read_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
    ) -> Result<(), Halt> {
        use celox_design::hdl_read;
        let ([path], [status, rest @ ..]) = (site.args.as_slice(), site.results.as_slice()) else {
            return Err(SimulatorErrorCode::InternalError.into());
        };
        let handle = self
            .backend
            .get(path.id)
            .iter_u32_digits()
            .next()
            .unwrap_or_default();
        let bytes = self.backend.heap().string(handle);
        let path = std::str::from_utf8(bytes).ok().map(str::to_owned);
        let selected = path.and_then(|path| self.hdl_selection(&path));
        let output = match (site.operation, rest) {
            (hdl_read::READ, [output]) => output,
            (hdl_read::CHECK_PATH | hdl_read::SIGNAL_SIZE, []) => {
                let result = if site.operation == hdl_read::CHECK_PATH {
                    u32::from(selected.is_some())
                } else {
                    selected
                        .and_then(|selection| u32::try_from(selection.size()).ok())
                        .unwrap_or(0)
                };
                self.backend.set(status.id, result);
                self.dirty = true;
                return Ok(());
            }
            _ => return Err(SimulatorErrorCode::InternalError.into()),
        };
        let success = selected.is_some_and(|selection| {
            let HdlSelection::Bits(signal, offset, width) = selection else {
                return false;
            };
            if width > output.width {
                return false;
            }
            let (mut bits, mut xz) = self.backend.get_four_state(signal);
            if offset != 0 || width != signal.width {
                let mask = (BigUint::from(1u8) << width) - 1u8;
                bits = (bits >> offset) & &mask;
                xz = (xz >> offset) & mask;
            }
            self.backend.set_four_state(output.id, bits, xz);
            true
        });
        self.backend.set(status.id, u32::from(success));
        self.dirty = true;
        Ok(())
    }

    fn hdl_selection(&mut self, path: &str) -> Option<HdlSelection> {
        let path = path.strip_prefix("$root.").unwrap_or(path);
        // Brackets in an instance path belong to that instance. Selections
        // of the final signal are interpreted in its declared index space.
        let leaf = path.rsplit('.').next()?;
        let split = leaf
            .find('[')
            .map_or(path.len(), |n| path.len() - leaf.len() + n);
        let (name, mut selectors) = path.split_at(split);
        let address = if let Some(&address) = self.native.hdl_signals.get(name) {
            address
        } else {
            let address = self.program.hierarchical_signal_addr(name)?;
            let root = self
                .program
                .design
                .top_instances()
                .iter()
                .any(|top| top.id == address.instance_id);
            if !self.observable_under_dead_store_policy(address, root) {
                return None;
            }
            self.native.hdl_signals.insert(name.to_owned(), address);
            address
        };
        let metadata = self.program.design.semantic().state_objects.get(&address)?;
        if metadata.value_kind != ValueKind::Bits
            || self.program.design.embedded_strings.contains_key(&address)
            || matches!(
                metadata.type_kind,
                PortTypeKind::Real | PortTypeKind::ShortReal | PortTypeKind::String
            )
        {
            return None;
        }
        let mut signal = self.backend.resolve_signal(&address);
        let variable = self.program.design.variable(&address)?;
        let mut width = signal.width;
        let mut offset = 0usize;
        if variable.unpacked_ranges.len() != metadata.array_dims.len() {
            return None;
        }
        // Unpacked elements are stored starting at the left bound.
        // Packed dimensions below count from their right bound instead.
        for (&(left, right), &count) in variable.unpacked_ranges.iter().zip(&metadata.array_dims) {
            if selectors.is_empty() {
                return Some(HdlSelection::Array(count));
            }
            let (index, rest) = selectors.strip_prefix('[')?.split_once(']')?;
            let index = index.trim().parse::<i128>().ok()?;
            if !(left.min(right)..=left.max(right)).contains(&index) {
                return None;
            }
            let position = usize::try_from(index.abs_diff(left)).ok()?;
            width = width.checked_div(count)?;
            offset = offset.checked_add(position.checked_mul(width)?)?;
            selectors = rest;
        }
        // A strided memory can be read one element at a time. Preserve the
        // original plane size, which locates the matching X/Z bits.
        if !metadata.array_dims.is_empty()
            && let Some(layout) = &mut signal.array_layout
        {
            let index = offset.checked_div(width)?;
            if layout.element_width != width || index >= layout.element_count {
                return None;
            }
            signal.offset = signal
                .offset
                .checked_add(index.checked_mul(layout.element_stride)?)?;
            signal.width = width;
            layout.element_count = 1;
            offset = 0;
        }
        let mut bounds = variable.packed_ranges.iter().copied();
        let mut implicit = variable.packed_ranges.is_empty();
        while !selectors.is_empty() {
            let (select, rest) = selectors.strip_prefix('[')?.split_once(']')?;
            let (left, right) = bounds.next().or_else(|| {
                let present = std::mem::take(&mut implicit);
                present.then(|| (width as i128 - 1, 0))
            })?;
            let size = usize::try_from(left.abs_diff(right).checked_add(1)?).ok()?;
            let stride = width.checked_div(size)?;
            let index = |s: &str| {
                let i = s.trim().parse::<i128>().ok()?;
                (i >= left.min(right) && i <= left.max(right)).then(|| i.abs_diff(right) as usize)
            };
            let (msb, lsb) = select.split_once(':').unwrap_or((select, select));
            let lo = index(lsb)?;
            width = index(msb)?
                .checked_sub(lo)?
                .checked_add(1)?
                .checked_mul(stride)?;
            offset += lo * stride;
            if select.contains(':') && !rest.is_empty() {
                return None;
            }
            selectors = rest;
        }
        Some(HdlSelection::Bits(signal, offset, width))
    }
}
