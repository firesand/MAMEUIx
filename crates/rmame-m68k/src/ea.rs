use crate::{Bus68k, M68k, Size};

/// Resolved effective-address operand location so read-modify-write instructions
/// (`ADD`, `OR`, `AND`, `SUB`, `EOR`, `ASL`, `BSET`, `NEG`, `NOT`, `TAS`, etc.)
/// evaluate side effects (`(An)+`, `-(An)`, extension words) only ONCE.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Ea {
    DataReg(usize),
    AddrReg(usize),
    Mem(u32),
    Imm(u32),
}

// MC68000 User's Manual table 8-10. Control instructions overlap
// instruction fetches differently. JMP and LEA are total cycles, MOVEM
// is the addressing overhead added to its setup and register transfers.
#[derive(Clone, Copy)]
pub(crate) struct ControlCycles {
    pub jump: u32,
    pub lea: u32,
    pub movem: u32,
}

const INDIRECT: ControlCycles = ControlCycles {
    jump: 8,
    lea: 4,
    movem: 0,
};
const DISPLACEMENT: ControlCycles = ControlCycles {
    jump: 10,
    lea: 8,
    movem: 4,
};
const INDEXED: ControlCycles = ControlCycles {
    jump: 14,
    lea: 12,
    movem: 6,
};
const ABSOLUTE_LONG: ControlCycles = ControlCycles {
    jump: 12,
    lea: 12,
    movem: 8,
};

impl M68k {
    #[inline]
    pub(crate) fn step_size_for_an(reg: usize, size: Size) -> u32 {
        if reg == 7 && size == Size::Byte {
            2
        } else {
            size.bytes()
        }
    }

    pub(crate) fn decode_brief_ext(&self, base: u32, ext: u16) -> u32 {
        let is_addr = (ext & 0x8000) != 0;
        let idx_reg = ((ext >> 12) & 7) as usize;
        let is_long = (ext & 0x0800) != 0;
        let disp = (ext as i8) as i32;

        let raw_idx = if is_addr {
            self.a[idx_reg]
        } else {
            self.d[idx_reg]
        };
        let idx_val = if is_long {
            raw_idx as i32
        } else {
            (raw_idx as i16) as i32
        };

        base.wrapping_add(disp as u32).wrapping_add(idx_val as u32)
    }

    /// Resolve a 6-bit effective address (`mode: 3 bits`, `reg: 3 bits`).
    /// Returns `(Ea, extra_cycles)` or `None` if the mode/reg encoding is invalid.
    pub(crate) fn resolve_ea(
        &mut self,
        bus: &mut impl Bus68k,
        mode: u16,
        reg: u16,
        size: Size,
    ) -> Option<(Ea, u32)> {
        let r = (reg & 7) as usize;
        let long_extra = if size == Size::Long { 4 } else { 0 };
        match mode & 7 {
            0 => Some((Ea::DataReg(r), 0)),
            1 => {
                if size == Size::Byte {
                    None
                } else {
                    Some((Ea::AddrReg(r), 0))
                }
            }
            2 => Some((Ea::Mem(self.a[r]), 4 + long_extra)),
            3 => {
                let addr = self.a[r];
                let step = Self::step_size_for_an(r, size);
                self.a[r] = addr.wrapping_add(step);
                Some((Ea::Mem(addr), 4 + long_extra))
            }
            4 => {
                let step = Self::step_size_for_an(r, size);
                let addr = self.a[r].wrapping_sub(step);
                self.a[r] = addr;
                Some((Ea::Mem(addr), 6 + long_extra))
            }
            5 => {
                let disp = (self.fetch_pc_u16(bus) as i16) as i32;
                let addr = self.a[r].wrapping_add(disp as u32);
                Some((Ea::Mem(addr), 8 + long_extra))
            }
            6 => {
                let ext = self.fetch_pc_u16(bus);
                let addr = self.decode_brief_ext(self.a[r], ext);
                Some((Ea::Mem(addr), 10 + long_extra))
            }
            7 => match r {
                0 => {
                    let addr = (self.fetch_pc_u16(bus) as i16) as i32 as u32;
                    Some((Ea::Mem(addr), 8 + long_extra))
                }
                1 => {
                    let addr = self.fetch_pc_u32(bus);
                    Some((Ea::Mem(addr), 12 + long_extra))
                }
                2 => {
                    let ext_pc = self.pc;
                    let disp = (self.fetch_pc_u16(bus) as i16) as i32;
                    let addr = ext_pc.wrapping_add(disp as u32);
                    Some((Ea::Mem(addr), 8 + long_extra))
                }
                3 => {
                    let ext_pc = self.pc;
                    let ext = self.fetch_pc_u16(bus);
                    let addr = self.decode_brief_ext(ext_pc, ext);
                    Some((Ea::Mem(addr), 10 + long_extra))
                }
                4 => {
                    let val = match size {
                        Size::Byte => (self.fetch_pc_u16(bus) & 0xFF) as u32,
                        Size::Word => self.fetch_pc_u16(bus) as u32,
                        Size::Long => self.fetch_pc_u32(bus),
                    };
                    Some((Ea::Imm(val), 4 + long_extra))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Resolve a control effective address (`LEA`, `PEA`, `JSR`, `JMP`, `MOVEM`).
    /// Does not modify registers; allows `(An)`, `(d16,An)`, `(d8,An,Xn)`, `(xxx).W`, `(xxx).L`, `(d16,PC)`, `(d8,PC,Xn)`.
    pub(crate) fn resolve_control_ea(
        &mut self,
        bus: &mut impl Bus68k,
        mode: u16,
        reg: u16,
    ) -> Option<(u32, ControlCycles)> {
        let r = (reg & 7) as usize;
        match mode & 7 {
            2 => Some((self.a[r], INDIRECT)),
            5 => {
                let disp = (self.fetch_pc_u16(bus) as i16) as i32;
                Some((self.a[r].wrapping_add(disp as u32), DISPLACEMENT))
            }
            6 => {
                let ext = self.fetch_pc_u16(bus);
                Some((self.decode_brief_ext(self.a[r], ext), INDEXED))
            }
            7 => match r {
                0 => {
                    let addr = (self.fetch_pc_u16(bus) as i16) as i32 as u32;
                    Some((addr, DISPLACEMENT))
                }
                1 => {
                    let addr = self.fetch_pc_u32(bus);
                    Some((addr, ABSOLUTE_LONG))
                }
                2 => {
                    let ext_pc = self.pc;
                    let disp = (self.fetch_pc_u16(bus) as i16) as i32;
                    Some((ext_pc.wrapping_add(disp as u32), DISPLACEMENT))
                }
                3 => {
                    let ext_pc = self.pc;
                    let ext = self.fetch_pc_u16(bus);
                    Some((self.decode_brief_ext(ext_pc, ext), INDEXED))
                }
                _ => None,
            },
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn read_ea(&self, bus: &mut impl Bus68k, ea: Ea, size: Size) -> u32 {
        match ea {
            Ea::DataReg(r) => self.d[r] & size.mask(),
            Ea::AddrReg(r) => self.a[r] & size.mask(),
            Ea::Imm(v) => v & size.mask(),
            Ea::Mem(addr) => {
                let a = addr & 0x00FF_FFFF;
                match size {
                    Size::Byte => bus.read_u8(a) as u32,
                    Size::Word => bus.read_u16(a) as u32,
                    Size::Long => bus.read_u32(a),
                }
            }
        }
    }

    #[inline]
    pub(crate) fn write_ea(&mut self, bus: &mut impl Bus68k, ea: Ea, size: Size, val: u32) {
        let masked = val & size.mask();
        match ea {
            Ea::DataReg(r) => {
                self.d[r] = (self.d[r] & !size.mask()) | masked;
            }
            Ea::AddrReg(r) => {
                self.a[r] = match size {
                    Size::Byte | Size::Word => (masked as u16 as i16 as i32) as u32,
                    Size::Long => val,
                };
            }
            Ea::Mem(addr) => {
                let a = addr & 0x00FF_FFFF;
                match size {
                    Size::Byte => bus.write_u8(a, masked as u8),
                    Size::Word => bus.write_u16(a, masked as u16),
                    Size::Long => bus.write_u32(a, val),
                }
            }
            Ea::Imm(_) => {}
        }
    }

    #[inline]
    pub(crate) fn is_data_alterable(mode: u16, reg: u16) -> bool {
        match mode & 7 {
            0 | 2..=6 => true,
            7 => (reg & 7) <= 1,
            _ => false,
        }
    }

    #[inline]
    pub(crate) fn is_memory_alterable(mode: u16, reg: u16) -> bool {
        match mode & 7 {
            2..=6 => true,
            7 => (reg & 7) <= 1,
            _ => false,
        }
    }

    #[inline]
    pub(crate) fn is_alterable(mode: u16, reg: u16) -> bool {
        match mode & 7 {
            0..=6 => true,
            7 => (reg & 7) <= 1,
            _ => false,
        }
    }
}
