use crate::ea::Ea;
use crate::{Bus68k, FLAG_C, FLAG_N, FLAG_V, FLAG_X, FLAG_Z, M68k, Size};

// MC68000 User's Manual section 8 leaves some cases to a footnote. These
// helpers were checked opcode by opcode against MAME 0.289's microcode core.

/// `ADD`, `SUB`, `AND` and `OR` into a register. Long operations take two
/// extra cycles when the source needs no memory access of its own.
#[inline]
fn to_register_cycles(ea: Ea, ea_cycles: u32, size: Size) -> u32 {
    4 + ea_cycles
        + match (size, ea) {
            (Size::Long, Ea::Mem(_)) => 2,
            (Size::Long, _) => 4,
            _ => 0,
        }
}

/// Read-modify-write on a memory operand.
#[inline]
fn memory_cycles(ea_cycles: u32, size: Size) -> u32 {
    if size == Size::Long {
        12 + ea_cycles
    } else {
        8 + ea_cycles
    }
}

/// `DIVU` without effective address time. The microcode's restoring loop is
/// one step shorter for each quotient bit that is set.
fn divu_cycles(dividend: u32, divisor: u16) -> u32 {
    let high = u32::from(divisor) << 16;
    if dividend >= high {
        return 10;
    }
    let mut rest = dividend;
    let mut cycles = 76;
    for _ in 0..15 {
        let carry = rest & 0x8000_0000 != 0;
        rest <<= 1;
        if carry {
            rest = rest.wrapping_sub(high);
        } else {
            cycles += 4;
            if rest >= high {
                rest -= high;
                cycles -= 2;
            }
        }
    }
    cycles
}

/// `DIVS` without effective address time.
fn divs_cycles(dividend: i32, divisor: i16) -> u32 {
    let sign = if dividend < 0 { 2 } else { 0 };
    let (top, bottom) = (dividend.unsigned_abs(), u32::from(divisor.unsigned_abs()));
    if top >> 16 >= bottom {
        return 16 + sign;
    }
    let zeros = 15 - ((top / bottom) as u16 >> 1).count_ones();
    let signs = match (divisor < 0, dividend < 0) {
        (true, _) => 0,
        (false, true) => 2,
        (false, false) => -2,
    };
    (122 + signs) as u32 + sign + 2 * zeros
}

impl M68k {
    #[inline]
    fn set_logic_flags(&mut self, res: u32, size: Size) {
        let v = res & size.mask();
        self.set_flag(FLAG_N, (v & size.msb()) != 0);
        self.set_flag(FLAG_Z, v == 0);
        self.set_flag(FLAG_V, false);
        self.set_flag(FLAG_C, false);
    }

    #[inline]
    fn alu_add(&mut self, dst: u32, src: u32, size: Size, set_x: bool) -> u32 {
        let mask = size.mask();
        let msb = size.msb();
        let d = (dst & mask) as u64;
        let s = (src & mask) as u64;
        let sum = d + s;
        let res = (sum as u32) & mask;
        let carry = sum > (mask as u64);
        let overflow = ((!(dst ^ src) & (dst ^ res)) & msb) != 0;

        self.set_flag(FLAG_C, carry);
        if set_x {
            self.set_flag(FLAG_X, carry);
        }
        self.set_flag(FLAG_V, overflow);
        self.set_flag(FLAG_Z, res == 0);
        self.set_flag(FLAG_N, (res & msb) != 0);
        res
    }

    #[inline]
    fn alu_addx(&mut self, dst: u32, src: u32, size: Size) -> u32 {
        let mask = size.mask();
        let msb = size.msb();
        let x = u64::from(self.flag(FLAG_X));
        let sum = ((dst & mask) as u64) + ((src & mask) as u64) + x;
        let res = (sum as u32) & mask;
        let carry = sum > (mask as u64);
        let overflow = ((!(dst ^ src) & (dst ^ res)) & msb) != 0;

        self.set_flag(FLAG_C, carry);
        self.set_flag(FLAG_X, carry);
        self.set_flag(FLAG_V, overflow);
        if res != 0 {
            self.set_flag(FLAG_Z, false);
        }
        self.set_flag(FLAG_N, (res & msb) != 0);
        res
    }

    #[inline]
    fn alu_sub(&mut self, dst: u32, src: u32, size: Size, set_x: bool) -> u32 {
        let mask = size.mask();
        let msb = size.msb();
        let d = (dst & mask) as u64;
        let s = (src & mask) as u64;
        let res = d.wrapping_sub(s) as u32 & mask;
        let borrow = s > d;
        let overflow = (((dst ^ src) & (dst ^ res)) & msb) != 0;

        self.set_flag(FLAG_C, borrow);
        if set_x {
            self.set_flag(FLAG_X, borrow);
        }
        self.set_flag(FLAG_V, overflow);
        self.set_flag(FLAG_Z, res == 0);
        self.set_flag(FLAG_N, (res & msb) != 0);
        res
    }

    #[inline]
    fn alu_subx(&mut self, dst: u32, src: u32, size: Size) -> u32 {
        let mask = size.mask();
        let msb = size.msb();
        let x = u64::from(self.flag(FLAG_X));
        let d = (dst & mask) as u64;
        let s = (src & mask) as u64;
        let subtrahend = s + x;
        let res = d.wrapping_sub(subtrahend) as u32 & mask;
        let borrow = subtrahend > d;
        let overflow = (((dst ^ src) & (dst ^ res)) & msb) != 0;

        self.set_flag(FLAG_C, borrow);
        self.set_flag(FLAG_X, borrow);
        self.set_flag(FLAG_V, overflow);
        if res != 0 {
            self.set_flag(FLAG_Z, false);
        }
        self.set_flag(FLAG_N, (res & msb) != 0);
        res
    }

    /// Decimal results including the invalid-digit cases, where the 68000
    /// corrects each nibble from the binary carries.
    fn set_decimal_flags(&mut self, res: u8, carry: bool, overflow: bool) -> u8 {
        self.set_flag(FLAG_C, carry);
        self.set_flag(FLAG_X, carry);
        self.set_flag(FLAG_V, overflow);
        if res != 0 {
            self.set_flag(FLAG_Z, false);
        }
        self.set_flag(FLAG_N, res & 0x80 != 0);
        res
    }

    fn alu_abcd(&mut self, dst: u8, src: u8) -> u8 {
        let x = u16::from(self.flag(FLAG_X));
        let (d, s) = (u16::from(dst), u16::from(src));
        let sum = d + s + x;
        let binary = ((d & s) | (!sum & (d | s))) & 0x88;
        let decimal = (((sum + 0x66) ^ sum) & 0x110) >> 1;
        let carries = binary | decimal;
        let res = sum + (carries - (carries >> 2));
        let carry = (binary | (sum & !res)) & 0x80 != 0;
        self.set_decimal_flags(res as u8, carry, !sum & res & 0x80 != 0)
    }

    fn alu_sbcd(&mut self, dst: u8, src: u8) -> u8 {
        let x = u16::from(self.flag(FLAG_X));
        let (d, s) = (u16::from(dst), u16::from(src));
        let diff = d.wrapping_sub(s).wrapping_sub(x);
        let borrows = ((!d & s) | (diff & (!d | s))) & 0x88;
        let res = diff.wrapping_sub(borrows - (borrows >> 2));
        let carry = (borrows | (!diff & res)) & 0x80 != 0;
        self.set_decimal_flags(res as u8, carry, diff & !res & 0x80 != 0)
    }

    fn illegal(&mut self, bus: &mut impl Bus68k, op_pc: u32, vector: u32) -> u32 {
        self.pc = op_pc;
        self.take_exception(bus, vector, None);
        34
    }

    fn privilege_violation(&mut self, bus: &mut impl Bus68k, op_pc: u32) -> u32 {
        self.pc = op_pc;
        self.take_exception(bus, 8, None);
        34
    }

    pub(crate) fn exec_opcode(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        match op >> 12 {
            0x0 => self.exec_group_0(bus, op, op_pc),
            0x1 => self.exec_move(bus, op, op_pc, Size::Byte),
            0x2 => self.exec_move(bus, op, op_pc, Size::Long),
            0x3 => self.exec_move(bus, op, op_pc, Size::Word),
            0x4 => self.exec_group_4(bus, op, op_pc),
            0x5 => self.exec_group_5(bus, op, op_pc),
            0x6 => self.exec_group_6(bus, op, op_pc),
            0x7 => {
                // MOVEQ #imm8, Dn
                if (op & 0x0100) != 0 {
                    return self.illegal(bus, op_pc, 4);
                }
                let dn = ((op >> 9) & 7) as usize;
                let val = ((op & 0xFF) as u8 as i8 as i32) as u32;
                self.d[dn] = val;
                self.set_logic_flags(val, Size::Long);
                4
            }
            0x8 => self.exec_group_8(bus, op, op_pc),
            0x9 => self.exec_add_sub(bus, op, op_pc, true),
            0xA => self.illegal(bus, op_pc, 10),
            0xB => self.exec_group_b(bus, op, op_pc),
            0xC => self.exec_group_c(bus, op, op_pc),
            0xD => self.exec_add_sub(bus, op, op_pc, false),
            0xE => self.exec_group_e(bus, op, op_pc),
            0xF => self.illegal(bus, op_pc, 11),
            _ => unreachable!(),
        }
    }

    /// Group 0: Immediate ALU (`ORI/ANDI/SUBI/ADDI/EORI/CMPI`), `BTST/BCHG/BCLR/BSET`, and `MOVEP`.
    fn exec_group_0(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let mode = (op >> 3) & 7;
        let reg = op & 7;

        // MOVEP: 0000 ddd 1mm 001 aaa
        if (op & 0x0138) == 0x0108 {
            let dn = ((op >> 9) & 7) as usize;
            let an = (op & 7) as usize;
            let disp = (self.fetch_pc_u16(bus) as i16) as i32;
            let base = self.a[an].wrapping_add(disp as u32);
            let opmode = (op >> 6) & 3;
            match opmode {
                0 => {
                    // MOVEP.W (d16,An), Dn
                    let hi = bus.read_u8(base & 0x00FF_FFFF) as u32;
                    let lo = bus.read_u8(base.wrapping_add(2) & 0x00FF_FFFF) as u32;
                    let w = (hi << 8) | lo;
                    self.d[dn] = (self.d[dn] & 0xFFFF_0000) | w;
                    return 16;
                }
                1 => {
                    // MOVEP.L (d16,An), Dn
                    let b0 = bus.read_u8(base & 0x00FF_FFFF) as u32;
                    let b1 = bus.read_u8(base.wrapping_add(2) & 0x00FF_FFFF) as u32;
                    let b2 = bus.read_u8(base.wrapping_add(4) & 0x00FF_FFFF) as u32;
                    let b3 = bus.read_u8(base.wrapping_add(6) & 0x00FF_FFFF) as u32;
                    self.d[dn] = (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
                    return 24;
                }
                2 => {
                    // MOVEP.W Dn, (d16,An)
                    let v = self.d[dn];
                    bus.write_u8(base & 0x00FF_FFFF, (v >> 8) as u8);
                    bus.write_u8(base.wrapping_add(2) & 0x00FF_FFFF, v as u8);
                    return 16;
                }
                3 => {
                    // MOVEP.L Dn, (d16,An)
                    let v = self.d[dn];
                    bus.write_u8(base & 0x00FF_FFFF, (v >> 24) as u8);
                    bus.write_u8(base.wrapping_add(2) & 0x00FF_FFFF, (v >> 16) as u8);
                    bus.write_u8(base.wrapping_add(4) & 0x00FF_FFFF, (v >> 8) as u8);
                    bus.write_u8(base.wrapping_add(6) & 0x00FF_FFFF, v as u8);
                    return 24;
                }
                _ => unreachable!(),
            }
        }

        // Dynamic bit ops (0000 ddd 1tt mmm rrr) or Static bit ops (0000 1000 tt mmm rrr)
        if (op & 0x0100) != 0 || (op & 0x0F00) == 0x0800 {
            let fetch = if (op & 0x0100) != 0 { 0 } else { 4 };
            let bit_num = if (op & 0x0100) != 0 {
                let dn = ((op >> 9) & 7) as usize;
                self.d[dn]
            } else {
                self.fetch_pc_u16(bus) as u32
            };
            let bit_op = (op >> 6) & 3; // 0=BTST, 1=BCHG, 2=BCLR, 3=BSET
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            if bit_op != 0 && !Self::is_data_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let size = if mode == 0 { Size::Long } else { Size::Byte };
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let mask_bit = if size == Size::Long {
                1u32 << (bit_num & 31)
            } else {
                1u32 << (bit_num & 7)
            };
            let val = self.read_ea(bus, ea, size);
            self.set_flag(FLAG_Z, (val & mask_bit) == 0);
            match bit_op {
                0 => {
                    let register = matches!(ea, Ea::DataReg(_) | Ea::Imm(_));
                    return 4 + fetch + ea_cyc + if register { 2 } else { 0 };
                }
                1 => self.write_ea(bus, ea, size, val ^ mask_bit),
                2 => self.write_ea(bus, ea, size, val & !mask_bit),
                3 => self.write_ea(bus, ea, size, val | mask_bit),
                _ => unreachable!(),
            }
            if size == Size::Byte {
                return 8 + fetch + ea_cyc;
            }
            // Bits 16-31 of a register take another ALU pass.
            let clear = if bit_op == 2 { 2 } else { 0 };
            6 + fetch + clear + if mask_bit > 0xffff { 2 } else { 0 }
        } else {
            // Immediate instructions: ORI (0), ANDI (1), SUBI (2), ADDI (3), EORI (5), CMPI (6)
            let subop = (op >> 9) & 7;
            // Special CCR / SR targets for ORI (0), ANDI (1), EORI (5): mode=7, reg=4
            if matches!(subop, 0 | 1 | 5) && mode == 7 && reg == 4 {
                let sz_bits = (op >> 6) & 3;
                let imm = self.fetch_pc_u16(bus);
                if sz_bits == 0 {
                    // to CCR
                    let cur = self.sr & 0x1F;
                    let next = match subop {
                        0 => cur | (imm & 0x1F),
                        1 => cur & (imm & 0x1F),
                        5 => cur ^ (imm & 0x1F),
                        _ => unreachable!(),
                    };
                    self.set_ccr(next as u8);
                    return 20;
                } else if sz_bits == 1 {
                    // to SR (privileged!)
                    if !self.is_supervisor() {
                        return self.privilege_violation(bus, op_pc);
                    }
                    let next = match subop {
                        0 => self.sr | imm,
                        1 => self.sr & imm,
                        5 => self.sr ^ imm,
                        _ => unreachable!(),
                    };
                    self.set_sr(next);
                    return 20;
                } else {
                    return self.illegal(bus, op_pc, 4);
                }
            }

            let Some(size) = Size::from_bits_012((op >> 6) & 3) else {
                return self.illegal(bus, op_pc, 4);
            };
            if subop == 4 || subop == 7 {
                return self.illegal(bus, op_pc, 4);
            }
            if subop != 6 && !Self::is_data_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }

            let imm = match size {
                Size::Byte => (self.fetch_pc_u16(bus) & 0xFF) as u32,
                Size::Word => self.fetch_pc_u16(bus) as u32,
                Size::Long => self.fetch_pc_u32(bus),
            };
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let dst = self.read_ea(bus, ea, size);
            match subop {
                0 => {
                    let res = (dst | imm) & size.mask();
                    self.write_ea(bus, ea, size, res);
                    self.set_logic_flags(res, size);
                }
                1 => {
                    let res = (dst & imm) & size.mask();
                    self.write_ea(bus, ea, size, res);
                    self.set_logic_flags(res, size);
                }
                2 => {
                    let res = self.alu_sub(dst, imm, size, true);
                    self.write_ea(bus, ea, size, res);
                }
                3 => {
                    let res = self.alu_add(dst, imm, size, true);
                    self.write_ea(bus, ea, size, res);
                }
                5 => {
                    let res = (dst ^ imm) & size.mask();
                    self.write_ea(bus, ea, size, res);
                    self.set_logic_flags(res, size);
                }
                6 => {
                    let _ = self.alu_sub(dst, imm, size, false);
                }
                _ => unreachable!(),
            }
            let long = size == Size::Long;
            match (mode == 0, subop == 6) {
                (true, true) => 8 + if long { 6 } else { 0 },
                (true, false) => 8 + if long { 8 } else { 0 },
                (false, true) => 8 + ea_cyc + if long { 4 } else { 0 },
                (false, false) => 12 + ea_cyc + if long { 8 } else { 0 },
            }
        }
    }

    /// Groups 1, 2, 3: `MOVE` and `MOVEA`.
    fn exec_move(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32, size: Size) -> u32 {
        let src_mode = (op >> 3) & 7;
        let src_reg = op & 7;
        let dst_reg = (op >> 9) & 7;
        let dst_mode = (op >> 6) & 7;

        // MOVEA: dst_mode == 1 (Word or Long only)
        if dst_mode == 1 {
            if size == Size::Byte {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((src_ea, src_cyc)) = self.resolve_ea(bus, src_mode, src_reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let val = self.read_ea(bus, src_ea, size);
            self.a[dst_reg as usize] = match size {
                Size::Word => (val as u16 as i16 as i32) as u32,
                Size::Long => val,
                Size::Byte => unreachable!(),
            };
            return 4 + src_cyc;
        }

        if !Self::is_data_alterable(dst_mode, dst_reg) {
            return self.illegal(bus, op_pc, 4);
        }

        let Some((src_ea, src_cyc)) = self.resolve_ea(bus, src_mode, src_reg, size) else {
            return self.illegal(bus, op_pc, 4);
        };
        let val = self.read_ea(bus, src_ea, size);

        let Some((dst_ea, dst_cyc)) = self.resolve_ea(bus, dst_mode, dst_reg, size) else {
            return self.illegal(bus, op_pc, 4);
        };
        self.write_ea(bus, dst_ea, size, val);
        self.set_logic_flags(val, size);
        // A destination predecrement overlaps the prefetch.
        4 + src_cyc + dst_cyc - if dst_mode == 4 { 2 } else { 0 }
    }

    /// Group 4: Misc, `LEA`, `PEA`, `CHK`, `EXT`, `MOVEM`, `NEGX/CLR/NEG/NOT/TST/TAS`, `TRAP`, `LINK/UNLK`, `JMP/JSR`, `RTS/RTE/RTR`, `MOVE SR/CCR/USP`.
    fn exec_group_4(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let mode = (op >> 3) & 7;
        let reg = op & 7;

        // Exact single-word opcodes first
        match op {
            0x4AFC => return self.illegal(bus, op_pc, 4),
            0x4E70 => {
                if !self.is_supervisor() {
                    return self.privilege_violation(bus, op_pc);
                }
                bus.reset_peripherals();
                return 132;
            }
            0x4E71 => return 4, // NOP
            0x4E72 => {
                // STOP #imm16
                if !self.is_supervisor() {
                    return self.privilege_violation(bus, op_pc);
                }
                let imm = self.fetch_pc_u16(bus);
                self.set_sr(imm);
                self.stopped = true;
                return 4;
            }
            0x4E73 => {
                // RTE
                if !self.is_supervisor() {
                    return self.privilege_violation(bus, op_pc);
                }
                let new_sr = self.pop_u16(bus);
                let new_pc = self.pop_u32(bus);
                self.pc = new_pc;
                self.set_sr(new_sr);
                return 20;
            }
            0x4E75 => {
                // RTS
                self.pc = self.pop_u32(bus);
                return 16;
            }
            0x4E76 => {
                // TRAPV
                if self.flag(FLAG_V) {
                    self.take_exception(bus, 7, None);
                    return 34;
                }
                return 4;
            }
            0x4E77 => {
                // RTR
                let ccr = self.pop_u16(bus);
                self.set_ccr(ccr as u8);
                self.pc = self.pop_u32(bus);
                return 20;
            }
            _ => {}
        }

        // TRAP #vector (0100 1110 0100 vvvv)
        if (op & 0xFFF0) == 0x4E40 {
            let vec = 32 + ((op & 0xF) as u32);
            self.take_exception(bus, vec, None);
            return 34;
        }

        // LINK An, #disp16 (0100 1110 0101 0aaa)
        if (op & 0xFFF8) == 0x4E50 {
            let an = (op & 7) as usize;
            let disp = (self.fetch_pc_u16(bus) as i16) as i32;
            let old_an = self.a[an];
            self.push_u32(bus, old_an);
            self.a[an] = self.a[7];
            self.a[7] = self.a[7].wrapping_add(disp as u32);
            return 16;
        }

        // UNLK An (0100 1110 0101 1aaa)
        if (op & 0xFFF8) == 0x4E58 {
            let an = (op & 7) as usize;
            self.a[7] = self.a[an];
            self.a[an] = self.pop_u32(bus);
            return 12;
        }

        // MOVE USP (0100 1110 0110 d aaa)
        if (op & 0xFFF0) == 0x4E60 {
            if !self.is_supervisor() {
                return self.privilege_violation(bus, op_pc);
            }
            let an = (op & 7) as usize;
            if (op & 8) == 0 {
                self.usp = self.a[an];
            } else {
                self.a[an] = self.usp;
            }
            return 4;
        }

        // JSR (0100 1110 10 mmm rrr)
        if (op & 0xFFC0) == 0x4E80 {
            let Some((target, ea_cyc)) = self.resolve_control_ea(bus, mode, reg) else {
                return self.illegal(bus, op_pc, 4);
            };
            let ret_pc = self.pc;
            self.push_u32(bus, ret_pc);
            self.pc = target;
            return 8 + ea_cyc.jump;
        }

        // JMP (0100 1110 11 mmm rrr)
        if (op & 0xFFC0) == 0x4EC0 {
            let Some((target, ea_cyc)) = self.resolve_control_ea(bus, mode, reg) else {
                return self.illegal(bus, op_pc, 4);
            };
            self.pc = target;
            return ea_cyc.jump;
        }

        // SWAP Dn (0100 1000 0100 0ddd)
        if (op & 0xFFF8) == 0x4840 {
            let dn = (op & 7) as usize;
            let v = self.d[dn].rotate_right(16);
            self.d[dn] = v;
            self.set_logic_flags(v, Size::Long);
            return 4;
        }

        // EXT.W Dn (0x4880) and EXT.L Dn (0x48C0)
        if (op & 0xFFB8) == 0x4880 {
            let dn = (op & 7) as usize;
            if (op & 0x0040) == 0 {
                let w = ((self.d[dn] as u8) as i8 as i16) as u16;
                self.d[dn] = (self.d[dn] & 0xFFFF_0000) | (w as u32);
                self.set_logic_flags(w as u32, Size::Word);
            } else {
                let l = ((self.d[dn] as u16) as i16 as i32) as u32;
                self.d[dn] = l;
                self.set_logic_flags(l, Size::Long);
            }
            return 4;
        }

        // PEA (0100 1000 01 mmm rrr)
        if (op & 0xFFC0) == 0x4840 {
            let Some((addr, ea_cyc)) = self.resolve_control_ea(bus, mode, reg) else {
                return self.illegal(bus, op_pc, 4);
            };
            self.push_u32(bus, addr);
            return 8 + ea_cyc.lea;
        }

        // NBCD (0100 1000 00 mmm rrr)
        if (op & 0xFFC0) == 0x4800 {
            if !Self::is_data_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Byte) else {
                return self.illegal(bus, op_pc, 4);
            };
            let src = self.read_ea(bus, ea, Size::Byte) as u8;
            let res = self.alu_sbcd(0, src);
            self.write_ea(bus, ea, Size::Byte, res as u32);
            return if mode == 0 { 6 } else { 8 + ea_cyc };
        }

        // TAS (0100 1010 11 mmm rrr)
        if (op & 0xFFC0) == 0x4AC0 {
            if !Self::is_data_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Byte) else {
                return self.illegal(bus, op_pc, 4);
            };
            let v = self.read_ea(bus, ea, Size::Byte) as u8;
            self.set_logic_flags(v as u32, Size::Byte);
            self.write_ea(bus, ea, Size::Byte, (v | 0x80) as u32);
            return 4 + ea_cyc + if mode >= 2 { 6 } else { 0 };
        }

        // LEA (0100 aaa 111 mmm rrr)
        if (op & 0x01C0) == 0x01C0 {
            let an = ((op >> 9) & 7) as usize;
            let Some((addr, ea_cyc)) = self.resolve_control_ea(bus, mode, reg) else {
                return self.illegal(bus, op_pc, 4);
            };
            self.a[an] = addr;
            return ea_cyc.lea;
        }

        // CHK.W <ea>, Dn (0100 ddd 110 mmm rrr)
        if (op & 0x01C0) == 0x0180 {
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let dn = ((op >> 9) & 7) as usize;
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let bound = self.read_ea(bus, ea, Size::Word) as u16 as i16;
            let val = self.d[dn] as u16 as i16;
            self.set_flag(FLAG_N, val < 0);
            self.set_flag(FLAG_Z, val == 0);
            self.set_flag(FLAG_V, false);
            self.set_flag(FLAG_C, false);
            // The upper bound is tested first, and an overflowing compare
            // already counts as out of bounds.
            let (above, overflow) = val.overflowing_sub(bound);
            if overflow || above > 0 {
                self.take_exception(bus, 6, None);
                return 38 + ea_cyc;
            } else if val < 0 {
                self.take_exception(bus, 6, None);
                return 40 + ea_cyc;
            }
            return 10 + ea_cyc;
        }

        // MOVEM (0100 1d00 1s mmm rrr)
        if (op & 0xFB80) == 0x4880 && mode >= 2 {
            let to_reg = (op & 0x0400) != 0;
            let size = if (op & 0x0040) != 0 {
                Size::Long
            } else {
                Size::Word
            };
            let step = size.bytes();
            let mask = self.fetch_pc_u16(bus);
            let mut count = 0u32;

            if !to_reg {
                // Registers to memory
                if mode == 4 {
                    // Predecrement -(An): bit 0 = A7 .. bit 7 = A0, bit 8 = D7 .. bit 15 = D0
                    let an = reg as usize;
                    let initial_an = self.a[an];
                    let mut addr = initial_an;
                    for bit in 0..16 {
                        if (mask & (1 << bit)) != 0 {
                            addr = addr.wrapping_sub(step);
                            let val = if bit < 8 {
                                let r = 7 - bit;
                                if r == an { initial_an } else { self.a[r] }
                            } else {
                                self.d[15 - bit]
                            };
                            if size == Size::Long {
                                bus.write_u32(addr & 0x00FF_FFFF, val);
                            } else {
                                bus.write_u16(addr & 0x00FF_FFFF, val as u16);
                            }
                            count += 1;
                        }
                    }
                    self.a[an] = addr;
                    return 8 + count * step * 2;
                } else {
                    if mode == 3 || (mode == 7 && reg >= 2) {
                        return self.illegal(bus, op_pc, 4);
                    }
                    let Some((mut addr, ea_cyc)) = self.resolve_control_ea(bus, mode, reg) else {
                        return self.illegal(bus, op_pc, 4);
                    };
                    for bit in 0..16 {
                        if (mask & (1 << bit)) != 0 {
                            let val = if bit < 8 {
                                self.d[bit]
                            } else {
                                self.a[bit - 8]
                            };
                            if size == Size::Long {
                                bus.write_u32(addr & 0x00FF_FFFF, val);
                            } else {
                                bus.write_u16(addr & 0x00FF_FFFF, val as u16);
                            }
                            addr = addr.wrapping_add(step);
                            count += 1;
                        }
                    }
                    return 8 + ea_cyc.movem + count * step * 2;
                }
            } else {
                // Memory to registers: allows postincrement (An)+ or control addressing modes
                let (mut addr, ea_cyc, postinc_reg) = if mode == 3 {
                    let r = reg as usize;
                    (self.a[r], 0, Some(r))
                } else {
                    let Some((a, c)) = self.resolve_control_ea(bus, mode, reg) else {
                        return self.illegal(bus, op_pc, 4);
                    };
                    (a, c.movem, None)
                };

                for bit in 0..16 {
                    if (mask & (1 << bit)) != 0 {
                        let val = if size == Size::Long {
                            bus.read_u32(addr & 0x00FF_FFFF)
                        } else {
                            (bus.read_u16(addr & 0x00FF_FFFF) as i16 as i32) as u32
                        };
                        if bit < 8 {
                            self.d[bit] = val;
                        } else {
                            self.a[bit - 8] = val;
                        }
                        addr = addr.wrapping_add(step);
                        count += 1;
                    }
                }
                if let Some(r) = postinc_reg {
                    self.a[r] = addr;
                }
                return 12 + ea_cyc + count * step * 2;
            }
        }

        // MOVE from SR (0x40C0), MOVE to CCR (0x44C0), MOVE to SR (0x46C0)
        if (op & 0xFFC0) == 0x40C0 {
            if !Self::is_data_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let sr = self.sr as u32;
            self.write_ea(bus, ea, Size::Word, sr);
            return if mode == 0 { 6 } else { 8 + ea_cyc };
        }
        if (op & 0xFFC0) == 0x44C0 {
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let val = self.read_ea(bus, ea, Size::Word);
            self.set_ccr(val as u8);
            return 12 + ea_cyc;
        }
        if (op & 0xFFC0) == 0x46C0 {
            if !self.is_supervisor() {
                return self.privilege_violation(bus, op_pc);
            }
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let val = self.read_ea(bus, ea, Size::Word) as u16;
            self.set_sr(val);
            return 12 + ea_cyc;
        }

        // NEGX (0x4000), CLR (0x4200), NEG (0x4400), NOT (0x4600), TST (0x4A00)
        let sub = (op >> 9) & 7;
        let Some(size) = Size::from_bits_012((op >> 6) & 3) else {
            return self.illegal(bus, op_pc, 4);
        };
        if !matches!(sub, 0 | 1 | 2 | 3 | 5) {
            return self.illegal(bus, op_pc, 4);
        }
        if sub != 5 && !Self::is_data_alterable(mode, reg) {
            return self.illegal(bus, op_pc, 4);
        }
        if mode == 1 {
            return self.illegal(bus, op_pc, 4);
        }
        let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
            return self.illegal(bus, op_pc, 4);
        };
        match sub {
            0 => {
                // NEGX
                let v = self.read_ea(bus, ea, size);
                let res = self.alu_subx(0, v, size);
                self.write_ea(bus, ea, size, res);
            }
            1 => {
                // CLR
                self.write_ea(bus, ea, size, 0);
                self.set_logic_flags(0, size);
            }
            2 => {
                // NEG
                let v = self.read_ea(bus, ea, size);
                let res = self.alu_sub(0, v, size, true);
                self.write_ea(bus, ea, size, res);
            }
            3 => {
                // NOT
                let v = self.read_ea(bus, ea, size);
                let res = (!v) & size.mask();
                self.write_ea(bus, ea, size, res);
                self.set_logic_flags(res, size);
            }
            5 => {
                // TST
                let v = self.read_ea(bus, ea, size);
                self.set_logic_flags(v, size);
            }
            _ => unreachable!(),
        }
        match (sub == 5, mode == 0) {
            (true, _) => 4 + ea_cyc,
            (false, true) => 4 + if size == Size::Long { 2 } else { 0 },
            // CLR also reads its operand first on this processor.
            (false, false) => memory_cycles(ea_cyc, size),
        }
    }

    /// Group 5: `ADDQ`, `SUBQ`, `Scc`, and `DBcc`.
    fn exec_group_5(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let mode = (op >> 3) & 7;
        let reg = op & 7;
        let sz_bits = (op >> 6) & 3;

        if sz_bits == 3 {
            let cc = (op >> 8) & 0xF;
            if mode == 1 {
                // DBcc Dn, disp16
                let disp_pc = self.pc;
                let disp = (self.fetch_pc_u16(bus) as i16) as i32;
                if self.eval_cond(cc) {
                    return 12;
                }
                let dn = reg as usize;
                let next_w = (self.d[dn] as u16).wrapping_sub(1);
                self.d[dn] = (self.d[dn] & 0xFFFF_0000) | (next_w as u32);
                if next_w != 0xFFFF {
                    self.pc = disp_pc.wrapping_add(disp as u32);
                    return 10;
                }
                return 14;
            } else {
                // Scc <ea>
                if !Self::is_data_alterable(mode, reg) {
                    return self.illegal(bus, op_pc, 4);
                }
                let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Byte) else {
                    return self.illegal(bus, op_pc, 4);
                };
                let set = self.eval_cond(cc);
                self.write_ea(bus, ea, Size::Byte, if set { 0xFF } else { 0x00 });
                return match (mode == 0, set) {
                    (true, true) => 6,
                    (true, false) => 4,
                    (false, _) => 8 + ea_cyc,
                };
            }
        }

        let Some(size) = Size::from_bits_012(sz_bits) else {
            return self.illegal(bus, op_pc, 4);
        };
        if !Self::is_alterable(mode, reg) {
            return self.illegal(bus, op_pc, 4);
        }
        let imm_raw = ((op >> 9) & 7) as u32;
        let imm = if imm_raw == 0 { 8 } else { imm_raw };
        let is_sub = (op & 0x0100) != 0;

        // ADDQ/SUBQ targeting An always operates on 32 bits and does NOT affect condition flags!
        if mode == 1 {
            if size == Size::Byte {
                return self.illegal(bus, op_pc, 4);
            }
            let r = reg as usize;
            self.a[r] = if is_sub {
                self.a[r].wrapping_sub(imm)
            } else {
                self.a[r].wrapping_add(imm)
            };
            return 8;
        }

        let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
            return self.illegal(bus, op_pc, 4);
        };
        let dst = self.read_ea(bus, ea, size);
        let res = if is_sub {
            self.alu_sub(dst, imm, size, true)
        } else {
            self.alu_add(dst, imm, size, true)
        };
        self.write_ea(bus, ea, size, res);
        if mode == 0 {
            4 + if size == Size::Long { 4 } else { 0 }
        } else {
            memory_cycles(ea_cyc, size)
        }
    }

    /// Group 6: `BRA`, `BSR`, and `Bcc`.
    fn exec_group_6(&mut self, bus: &mut impl Bus68k, op: u16, _op_pc: u32) -> u32 {
        let cc = (op >> 8) & 0xF;
        let disp8 = (op & 0xFF) as u8;
        let branch_base = self.pc;
        let disp: i32 = if disp8 == 0 {
            (self.fetch_pc_u16(bus) as i16) as i32
        } else if disp8 == 0xFF {
            // 68020+ 32-bit branch displacement fallback (harmless, 68000 rarely emits 0xFF)
            (disp8 as i8) as i32
        } else {
            (disp8 as i8) as i32
        };

        if cc == 0 {
            // BRA
            self.pc = branch_base.wrapping_add(disp as u32);
            10
        } else if cc == 1 {
            // BSR
            let ret_pc = self.pc;
            self.push_u32(bus, ret_pc);
            self.pc = branch_base.wrapping_add(disp as u32);
            18
        } else if self.eval_cond(cc) {
            self.pc = branch_base.wrapping_add(disp as u32);
            10
        } else {
            if disp8 == 0 { 12 } else { 8 }
        }
    }

    /// Group 8: `OR`, `DIVU`, `DIVS`, `SBCD`.
    fn exec_group_8(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let dn = ((op >> 9) & 7) as usize;
        let opmode = (op >> 6) & 7;
        let mode = (op >> 3) & 7;
        let reg = op & 7;

        // SBCD: 1000 xxx 10000 m yyy
        if (op & 0x01F0) == 0x0100 {
            let rx = dn;
            let ry = reg as usize;
            if (op & 8) == 0 {
                let res = self.alu_sbcd(self.d[rx] as u8, self.d[ry] as u8);
                self.d[rx] = (self.d[rx] & !0xFF) | (res as u32);
                return 6;
            } else {
                let src_step = Self::step_size_for_an(ry, Size::Byte);
                self.a[ry] = self.a[ry].wrapping_sub(src_step);
                let src = bus.read_u8(self.a[ry] & 0x00FF_FFFF);
                let dst_step = Self::step_size_for_an(rx, Size::Byte);
                self.a[rx] = self.a[rx].wrapping_sub(dst_step);
                let dst = bus.read_u8(self.a[rx] & 0x00FF_FFFF);
                let res = self.alu_sbcd(dst, src);
                bus.write_u8(self.a[rx] & 0x00FF_FFFF, res);
                return 18;
            }
        }

        // DIVU.W <ea>, Dn (opmode == 3) / DIVS.W <ea>, Dn (opmode == 7)
        if opmode == 3 || opmode == 7 {
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let divisor_raw = self.read_ea(bus, ea, Size::Word) as u16;
            self.set_flag(FLAG_C, false);
            if divisor_raw == 0 {
                // DIVU has only looked at the dividend's upper word by now.
                let seen = if opmode == 3 { self.d[dn] >> 16 } else { 0 };
                self.set_logic_flags(seen, Size::Word);
                self.take_exception(bus, 5, None);
                return 38 + ea_cyc;
            }
            if opmode == 3 {
                // DIVU
                let dividend = self.d[dn];
                let divisor = divisor_raw as u32;
                let quot = dividend / divisor;
                let rem = dividend % divisor;
                if quot > 0xFFFF {
                    self.set_flag(FLAG_V, true);
                    self.set_flag(FLAG_N, true);
                    self.set_flag(FLAG_Z, false);
                } else {
                    self.d[dn] = (rem << 16) | (quot & 0xFFFF);
                    self.set_flag(FLAG_V, false);
                    self.set_flag(FLAG_Z, (quot & 0xFFFF) == 0);
                    self.set_flag(FLAG_N, (quot & 0x8000) != 0);
                }
                return divu_cycles(dividend, divisor_raw) + ea_cyc;
            } else {
                // DIVS
                let dividend = self.d[dn] as i32;
                let divisor = (divisor_raw as i16) as i32;
                let (quot, overflow) = dividend.overflowing_div(divisor);
                if overflow || !(-32768..=32767).contains(&quot) {
                    self.set_flag(FLAG_V, true);
                    self.set_flag(FLAG_N, true);
                    self.set_flag(FLAG_Z, false);
                } else {
                    let rem = (dividend % divisor) as i16 as u16 as u32;
                    let q16 = (quot as i16 as u16) as u32;
                    self.d[dn] = (rem << 16) | q16;
                    self.set_flag(FLAG_V, false);
                    self.set_flag(FLAG_Z, q16 == 0);
                    self.set_flag(FLAG_N, (q16 & 0x8000) != 0);
                }
                return divs_cycles(dividend, divisor_raw as i16) + ea_cyc;
            }
        }

        // OR
        let to_mem = (opmode & 4) != 0;
        let Some(size) = Size::from_bits_012(opmode & 3) else {
            return self.illegal(bus, op_pc, 4);
        };
        if !to_mem {
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let src = self.read_ea(bus, ea, size);
            let res = ((self.d[dn] & size.mask()) | src) & size.mask();
            self.d[dn] = (self.d[dn] & !size.mask()) | res;
            self.set_logic_flags(res, size);
            to_register_cycles(ea, ea_cyc, size)
        } else {
            if !Self::is_memory_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let dst = self.read_ea(bus, ea, size);
            let res = (dst | (self.d[dn] & size.mask())) & size.mask();
            self.write_ea(bus, ea, size, res);
            self.set_logic_flags(res, size);
            memory_cycles(ea_cyc, size)
        }
    }

    /// Groups 9 (`SUB/SUBA/SUBX`) and D (`ADD/ADDA/ADDX`).
    fn exec_add_sub(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32, is_sub: bool) -> u32 {
        let rx = ((op >> 9) & 7) as usize;
        let opmode = (op >> 6) & 7;
        let mode = (op >> 3) & 7;
        let reg = op & 7;

        // ADDA / SUBA (opmode == 3 for Word, opmode == 7 for Long)
        if opmode == 3 || opmode == 7 {
            let size = if opmode == 3 { Size::Word } else { Size::Long };
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let raw = self.read_ea(bus, ea, size);
            let ext = if size == Size::Word {
                (raw as u16 as i16 as i32) as u32
            } else {
                raw
            };
            self.a[rx] = if is_sub {
                self.a[rx].wrapping_sub(ext)
            } else {
                self.a[rx].wrapping_add(ext)
            };
            return if size == Size::Word {
                8 + ea_cyc
            } else {
                to_register_cycles(ea, ea_cyc, size)
            };
        }

        // ADDX / SUBX: 1x01 rrr 1ss 00 m yyy (opmode 4,5,6 with mode 0 or 1)
        if (opmode & 4) != 0 && (mode == 0 || mode == 1) {
            let Some(size) = Size::from_bits_012(opmode & 3) else {
                return self.illegal(bus, op_pc, 4);
            };
            let ry = reg as usize;
            if mode == 0 {
                let src = self.d[ry] & size.mask();
                let dst = self.d[rx] & size.mask();
                let res = if is_sub {
                    self.alu_subx(dst, src, size)
                } else {
                    self.alu_addx(dst, src, size)
                };
                self.d[rx] = (self.d[rx] & !size.mask()) | res;
                return if size == Size::Long { 8 } else { 4 };
            } else {
                let step_y = Self::step_size_for_an(ry, size);
                self.a[ry] = self.a[ry].wrapping_sub(step_y);
                let src = self.read_ea(bus, Ea::Mem(self.a[ry]), size);

                let step_x = Self::step_size_for_an(rx, size);
                self.a[rx] = self.a[rx].wrapping_sub(step_x);
                let dst = self.read_ea(bus, Ea::Mem(self.a[rx]), size);

                let res = if is_sub {
                    self.alu_subx(dst, src, size)
                } else {
                    self.alu_addx(dst, src, size)
                };
                self.write_ea(bus, Ea::Mem(self.a[rx]), size, res);
                return if size == Size::Long { 30 } else { 18 };
            }
        }

        let to_mem = (opmode & 4) != 0;
        let Some(size) = Size::from_bits_012(opmode & 3) else {
            return self.illegal(bus, op_pc, 4);
        };
        if !to_mem {
            if mode == 1 && size == Size::Byte {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let src = self.read_ea(bus, ea, size);
            let dst = self.d[rx] & size.mask();
            let res = if is_sub {
                self.alu_sub(dst, src, size, true)
            } else {
                self.alu_add(dst, src, size, true)
            };
            self.d[rx] = (self.d[rx] & !size.mask()) | res;
            to_register_cycles(ea, ea_cyc, size)
        } else {
            if !Self::is_memory_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let dst = self.read_ea(bus, ea, size);
            let src = self.d[rx] & size.mask();
            let res = if is_sub {
                self.alu_sub(dst, src, size, true)
            } else {
                self.alu_add(dst, src, size, true)
            };
            self.write_ea(bus, ea, size, res);
            memory_cycles(ea_cyc, size)
        }
    }

    /// Group B: `CMP`, `CMPA`, `CMPM`, and `EOR`.
    fn exec_group_b(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let rx = ((op >> 9) & 7) as usize;
        let opmode = (op >> 6) & 7;
        let mode = (op >> 3) & 7;
        let reg = op & 7;

        // CMPA (opmode == 3 for Word, 7 for Long)
        if opmode == 3 || opmode == 7 {
            let size = if opmode == 3 { Size::Word } else { Size::Long };
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let raw = self.read_ea(bus, ea, size);
            let src = if size == Size::Word {
                (raw as u16 as i16 as i32) as u32
            } else {
                raw
            };
            let _ = self.alu_sub(self.a[rx], src, Size::Long, false);
            return 6 + ea_cyc;
        }

        // CMP (opmode 0, 1, 2)
        if opmode <= 2 {
            let size = Size::from_bits_012(opmode).unwrap();
            if mode == 1 && size == Size::Byte {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let src = self.read_ea(bus, ea, size);
            let _ = self.alu_sub(self.d[rx] & size.mask(), src, size, false);
            return 4 + ea_cyc + if size == Size::Long { 2 } else { 0 };
        }

        // CMPM: 1011 xxx 1ss 001 yyy (mode == 1 with opmode 4,5,6)
        let Some(size) = Size::from_bits_012(opmode & 3) else {
            return self.illegal(bus, op_pc, 4);
        };
        if mode == 1 {
            let ry = reg as usize;
            let src = self.read_ea(bus, Ea::Mem(self.a[ry]), size);
            self.a[ry] = self.a[ry].wrapping_add(Self::step_size_for_an(ry, size));

            let dst = self.read_ea(bus, Ea::Mem(self.a[rx]), size);
            self.a[rx] = self.a[rx].wrapping_add(Self::step_size_for_an(rx, size));

            let _ = self.alu_sub(dst, src, size, false);
            return if size == Size::Long { 20 } else { 12 };
        }

        // EOR Dn, <ea> (opmode 4, 5, 6)
        if !Self::is_data_alterable(mode, reg) {
            return self.illegal(bus, op_pc, 4);
        }
        let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
            return self.illegal(bus, op_pc, 4);
        };
        let dst = self.read_ea(bus, ea, size);
        let res = (dst ^ (self.d[rx] & size.mask())) & size.mask();
        self.write_ea(bus, ea, size, res);
        self.set_logic_flags(res, size);
        if mode == 0 {
            4 + if size == Size::Long { 4 } else { 0 }
        } else {
            memory_cycles(ea_cyc, size)
        }
    }

    /// Group C: `AND`, `MULU`, `MULS`, `ABCD`, and `EXG`.
    fn exec_group_c(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let rx = ((op >> 9) & 7) as usize;
        let opmode = (op >> 6) & 7;
        let mode = (op >> 3) & 7;
        let reg = op & 7;
        let ry = reg as usize;

        // ABCD: 1100 xxx 10000 m yyy
        if (op & 0x01F0) == 0x0100 {
            if (op & 8) == 0 {
                let res = self.alu_abcd(self.d[rx] as u8, self.d[ry] as u8);
                self.d[rx] = (self.d[rx] & !0xFF) | (res as u32);
                return 6;
            } else {
                self.a[ry] = self.a[ry].wrapping_sub(Self::step_size_for_an(ry, Size::Byte));
                let src = bus.read_u8(self.a[ry] & 0x00FF_FFFF);
                self.a[rx] = self.a[rx].wrapping_sub(Self::step_size_for_an(rx, Size::Byte));
                let dst = bus.read_u8(self.a[rx] & 0x00FF_FFFF);
                let res = self.alu_abcd(dst, src);
                bus.write_u8(self.a[rx] & 0x00FF_FFFF, res);
                return 18;
            }
        }

        // EXG: 1100 xxx 1 mmmmm yyy (modes 01000=Dx/Dy, 01001=Ax/Ay, 10001=Dx/Ay)
        let exg_mode = (op >> 3) & 0x1F;
        if (op & 0x0100) != 0 && matches!(exg_mode, 0b01000 | 0b01001 | 0b10001) {
            match exg_mode {
                0b01000 => self.d.swap(rx, ry),
                0b01001 => self.a.swap(rx, ry),
                0b10001 => std::mem::swap(&mut self.d[rx], &mut self.a[ry]),
                _ => unreachable!(),
            }
            return 6;
        }

        // MULU.W <ea>, Dn (opmode == 3) / MULS.W <ea>, Dn (opmode == 7)
        if opmode == 3 || opmode == 7 {
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let src = self.read_ea(bus, ea, Size::Word) as u16;
            let dst = self.d[rx] as u16;
            let res = if opmode == 3 {
                (dst as u32).wrapping_mul(src as u32)
            } else {
                ((dst as i16 as i32).wrapping_mul(src as i16 as i32)) as u32
            };
            self.d[rx] = res;
            self.set_logic_flags(res, Size::Long);
            // One extra step per set bit, or per sign change when signed.
            let steps = if opmode == 3 { src } else { src ^ (src << 1) };
            return 38 + 2 * steps.count_ones() + ea_cyc;
        }

        // AND
        let to_mem = (opmode & 4) != 0;
        let Some(size) = Size::from_bits_012(opmode & 3) else {
            return self.illegal(bus, op_pc, 4);
        };
        if !to_mem {
            if mode == 1 {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let src = self.read_ea(bus, ea, size);
            let res = (self.d[rx] & src) & size.mask();
            self.d[rx] = (self.d[rx] & !size.mask()) | res;
            self.set_logic_flags(res, size);
            to_register_cycles(ea, ea_cyc, size)
        } else {
            if !Self::is_memory_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, size) else {
                return self.illegal(bus, op_pc, 4);
            };
            let dst = self.read_ea(bus, ea, size);
            let res = (dst & self.d[rx]) & size.mask();
            self.write_ea(bus, ea, size, res);
            self.set_logic_flags(res, size);
            memory_cycles(ea_cyc, size)
        }
    }

    /// Group E: Shifts and Rotates (`ASR/ASL`, `LSR/LSL`, `ROXR/ROXL`, `ROR/ROL`).
    fn exec_group_e(&mut self, bus: &mut impl Bus68k, op: u16, op_pc: u32) -> u32 {
        let sz_bits = (op >> 6) & 3;
        let left = (op & 0x0100) != 0;

        if sz_bits == 3 {
            // Memory 1-bit Word shift/rotate: 1110 0tt d 11 mmm rrr
            let kind = (op >> 9) & 3;
            if (op & 0x0800) != 0 {
                return self.illegal(bus, op_pc, 4);
            }
            let mode = (op >> 3) & 7;
            let reg = op & 7;
            if !Self::is_memory_alterable(mode, reg) {
                return self.illegal(bus, op_pc, 4);
            }
            let Some((ea, ea_cyc)) = self.resolve_ea(bus, mode, reg, Size::Word) else {
                return self.illegal(bus, op_pc, 4);
            };
            let val = self.read_ea(bus, ea, Size::Word);
            let res = self.shift_rotate_op(kind, left, val, 1, Size::Word);
            self.write_ea(bus, ea, Size::Word, res);
            8 + ea_cyc
        } else {
            let size = Size::from_bits_012(sz_bits).unwrap();
            let kind = (op >> 3) & 3;
            let dn = (op & 7) as usize;
            let count_src = (op >> 9) & 7;
            let count = if (op & 0x0020) != 0 {
                self.d[count_src as usize] & 63
            } else if count_src == 0 {
                8
            } else {
                count_src as u32
            };
            let val = self.d[dn] & size.mask();
            let res = self.shift_rotate_op(kind, left, val, count, size);
            self.d[dn] = (self.d[dn] & !size.mask()) | res;
            6 + 2 * count + if size == Size::Long { 2 } else { 0 }
        }
    }

    fn shift_rotate_op(&mut self, kind: u16, left: bool, val: u32, count: u32, size: Size) -> u32 {
        let mask = size.mask();
        let msb = size.msb();
        let bits = size.bits();
        let mut cur = val & mask;
        let mut last_out = false;
        let mut overflow = false;
        let mut x_bit = self.flag(FLAG_X);

        if count == 0 {
            self.set_flag(FLAG_C, kind == 2 && x_bit);
            self.set_flag(FLAG_V, false);
            self.set_flag(FLAG_Z, cur == 0);
            self.set_flag(FLAG_N, (cur & msb) != 0);
            return cur;
        }

        match kind & 3 {
            0 => {
                // Arithmetic Shift (ASL / ASR)
                for _ in 0..count {
                    if left {
                        let prev_msb = (cur & msb) != 0;
                        last_out = prev_msb;
                        cur = (cur << 1) & mask;
                        let new_msb = (cur & msb) != 0;
                        if new_msb != prev_msb {
                            overflow = true;
                        }
                    } else {
                        let sign = cur & msb;
                        last_out = (cur & 1) != 0;
                        cur = ((cur >> 1) | sign) & mask;
                    }
                }
                self.set_flag(FLAG_C, last_out);
                self.set_flag(FLAG_X, last_out);
                self.set_flag(FLAG_V, overflow);
            }
            1 => {
                // Logical Shift (LSL / LSR)
                for _ in 0..count {
                    if left {
                        last_out = (cur & msb) != 0;
                        cur = (cur << 1) & mask;
                    } else {
                        last_out = (cur & 1) != 0;
                        cur = (cur >> 1) & mask;
                    }
                }
                self.set_flag(FLAG_C, last_out);
                self.set_flag(FLAG_X, last_out);
                self.set_flag(FLAG_V, false);
            }
            2 => {
                // Rotate with Extend (ROXL / ROXR)
                for _ in 0..count {
                    if left {
                        let out = (cur & msb) != 0;
                        cur = ((cur << 1) | u32::from(x_bit)) & mask;
                        x_bit = out;
                        last_out = out;
                    } else {
                        let out = (cur & 1) != 0;
                        cur = ((cur >> 1) | (if x_bit { msb } else { 0 })) & mask;
                        x_bit = out;
                        last_out = out;
                    }
                }
                self.set_flag(FLAG_C, last_out);
                self.set_flag(FLAG_X, x_bit);
                self.set_flag(FLAG_V, false);
            }
            3 => {
                // Rotate (ROL / ROR) — does NOT modify X!
                let eff = count % bits;
                for _ in 0..count {
                    if left {
                        last_out = (cur & msb) != 0;
                        cur = ((cur << 1) | u32::from(last_out)) & mask;
                    } else {
                        last_out = (cur & 1) != 0;
                        cur = ((cur >> 1) | (if last_out { msb } else { 0 })) & mask;
                    }
                }
                let _ = eff;
                self.set_flag(FLAG_C, last_out);
                self.set_flag(FLAG_V, false);
            }
            _ => unreachable!(),
        }

        self.set_flag(FLAG_Z, cur == 0);
        self.set_flag(FLAG_N, (cur & msb) != 0);
        cur
    }
}
