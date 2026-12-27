use crate::{BusZ80, FLAG_C, FLAG_H, FLAG_N, FLAG_PV, FLAG_S, FLAG_X, FLAG_Y, FLAG_Z, Z80};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndexMode {
    Hl,
    Ix,
    Iy,
}

#[inline]
fn sz_xy_flags(val: u8) -> u8 {
    let mut f = val & (FLAG_S | FLAG_Y | FLAG_X);
    if val == 0 {
        f |= FLAG_Z;
    }
    f
}

#[inline]
fn parity(val: u8) -> u8 {
    if val.count_ones().is_multiple_of(2) {
        FLAG_PV
    } else {
        0
    }
}

impl Z80 {
    #[inline]
    fn get_idx_reg(&self, idx: IndexMode) -> u16 {
        match idx {
            IndexMode::Hl => self.hl(),
            IndexMode::Ix => self.ix,
            IndexMode::Iy => self.iy,
        }
    }

    #[inline]
    fn set_idx_reg(&mut self, idx: IndexMode, val: u16) {
        match idx {
            IndexMode::Hl => self.set_hl(val),
            IndexMode::Ix => self.ix = val,
            IndexMode::Iy => self.iy = val,
        }
    }

    #[inline]
    fn eval_cc(&self, cc: u8) -> bool {
        match cc & 7 {
            0 => (self.f & FLAG_Z) == 0,  // NZ
            1 => (self.f & FLAG_Z) != 0,  // Z
            2 => (self.f & FLAG_C) == 0,  // NC
            3 => (self.f & FLAG_C) != 0,  // C
            4 => (self.f & FLAG_PV) == 0, // PO
            5 => (self.f & FLAG_PV) != 0, // PE
            6 => (self.f & FLAG_S) == 0,  // P
            7 => (self.f & FLAG_S) != 0,  // M
            _ => unreachable!(),
        }
    }

    #[inline]
    fn read_r8_raw(&self, r: u8, idx: IndexMode) -> u8 {
        match r & 7 {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => match idx {
                IndexMode::Hl => self.h,
                IndexMode::Ix => (self.ix >> 8) as u8,
                IndexMode::Iy => (self.iy >> 8) as u8,
            },
            5 => match idx {
                IndexMode::Hl => self.l,
                IndexMode::Ix => self.ix as u8,
                IndexMode::Iy => self.iy as u8,
            },
            7 => self.a,
            _ => 0,
        }
    }

    #[inline]
    fn write_r8_raw(&mut self, r: u8, val: u8, idx: IndexMode) {
        match r & 7 {
            0 => self.b = val,
            1 => self.c = val,
            2 => self.d = val,
            3 => self.e = val,
            4 => match idx {
                IndexMode::Hl => self.h = val,
                IndexMode::Ix => self.ix = (self.ix & 0x00FF) | ((val as u16) << 8),
                IndexMode::Iy => self.iy = (self.iy & 0x00FF) | ((val as u16) << 8),
            },
            5 => match idx {
                IndexMode::Hl => self.l = val,
                IndexMode::Ix => self.ix = (self.ix & 0xFF00) | (val as u16),
                IndexMode::Iy => self.iy = (self.iy & 0xFF00) | (val as u16),
            },
            7 => self.a = val,
            _ => {}
        }
    }

    #[inline]
    fn read_rp(&self, rp: u8, idx: IndexMode) -> u16 {
        match rp & 3 {
            0 => self.bc(),
            1 => self.de(),
            2 => self.get_idx_reg(idx),
            3 => self.sp,
            _ => unreachable!(),
        }
    }

    #[inline]
    fn write_rp(&mut self, rp: u8, val: u16, idx: IndexMode) {
        match rp & 3 {
            0 => self.set_bc(val),
            1 => self.set_de(val),
            2 => self.set_idx_reg(idx, val),
            3 => self.sp = val,
            _ => unreachable!(),
        }
    }

    #[inline]
    fn alu_add8(&mut self, val: u8, carry_in: bool) {
        let a = self.a as u16;
        let b = val as u16;
        let c = u16::from(carry_in);
        let sum = a + b + c;
        let res = sum as u8;
        let hc = ((self.a & 0x0F) + (val & 0x0F) + (c as u8)) > 0x0F;
        let ov = ((!(self.a ^ val) & (self.a ^ res)) & 0x80) != 0;

        self.a = res;
        self.f = sz_xy_flags(res)
            | if hc { FLAG_H } else { 0 }
            | if ov { FLAG_PV } else { 0 }
            | if sum > 0xFF { FLAG_C } else { 0 };
    }

    #[inline]
    fn alu_sub8(&mut self, val: u8, carry_in: bool, store: bool) {
        let a = self.a as i16;
        let b = val as i16;
        let c = i16::from(carry_in);
        let diff = a - b - c;
        let res = diff as u8;
        let hc = ((self.a & 0x0F) as i16 - (val & 0x0F) as i16 - c) < 0;
        let ov = (((self.a ^ val) & (self.a ^ res)) & 0x80) != 0;

        if store {
            self.a = res;
        }
        let xy_src = if store { res } else { val };
        self.f = (res & FLAG_S)
            | if res == 0 { FLAG_Z } else { 0 }
            | (xy_src & (FLAG_Y | FLAG_X))
            | FLAG_N
            | if hc { FLAG_H } else { 0 }
            | if ov { FLAG_PV } else { 0 }
            | if diff < 0 { FLAG_C } else { 0 };
    }

    #[inline]
    fn alu_and8(&mut self, val: u8) {
        self.a &= val;
        self.f = sz_xy_flags(self.a) | FLAG_H | parity(self.a);
    }

    #[inline]
    fn alu_xor8(&mut self, val: u8) {
        self.a ^= val;
        self.f = sz_xy_flags(self.a) | parity(self.a);
    }

    #[inline]
    fn alu_or8(&mut self, val: u8) {
        self.a |= val;
        self.f = sz_xy_flags(self.a) | parity(self.a);
    }

    #[inline]
    fn alu_op8(&mut self, op: u8, val: u8) {
        match op & 7 {
            0 => self.alu_add8(val, false),
            1 => self.alu_add8(val, (self.f & FLAG_C) != 0),
            2 => self.alu_sub8(val, false, true),
            3 => self.alu_sub8(val, (self.f & FLAG_C) != 0, true),
            4 => self.alu_and8(val),
            5 => self.alu_xor8(val),
            6 => self.alu_or8(val),
            7 => self.alu_sub8(val, false, false),
            _ => unreachable!(),
        }
    }

    #[inline]
    fn inc8(&mut self, val: u8) -> u8 {
        let res = val.wrapping_add(1);
        let c = self.f & FLAG_C;
        self.f = sz_xy_flags(res)
            | if (val & 0x0F) == 0x0F { FLAG_H } else { 0 }
            | if val == 0x7F { FLAG_PV } else { 0 }
            | c;
        res
    }

    #[inline]
    fn dec8(&mut self, val: u8) -> u8 {
        let res = val.wrapping_sub(1);
        let c = self.f & FLAG_C;
        self.f = sz_xy_flags(res)
            | FLAG_N
            | if (val & 0x0F) == 0x00 { FLAG_H } else { 0 }
            | if val == 0x80 { FLAG_PV } else { 0 }
            | c;
        res
    }

    #[inline]
    fn add16(&mut self, dst: u16, src: u16) -> u16 {
        let sum = (dst as u32) + (src as u32);
        let res = sum as u16;
        let hc = ((dst & 0x0FFF) + (src & 0x0FFF)) > 0x0FFF;
        let keep = self.f & (FLAG_S | FLAG_Z | FLAG_PV);
        self.f = keep
            | (((res >> 8) as u8) & (FLAG_Y | FLAG_X))
            | if hc { FLAG_H } else { 0 }
            | if sum > 0xFFFF { FLAG_C } else { 0 };
        res
    }

    fn daa(&mut self) {
        let mut adjust = 0u8;
        let mut carry = (self.f & FLAG_C) != 0;
        let half = (self.f & FLAG_H) != 0;
        let sub = (self.f & FLAG_N) != 0;

        if half || (!sub && (self.a & 0x0F) > 9) {
            adjust |= 0x06;
        }
        if carry || (!sub && self.a > 0x99) {
            adjust |= 0x60;
            carry = true;
        }

        let prev_a = self.a;
        self.a = if sub {
            self.a.wrapping_sub(adjust)
        } else {
            self.a.wrapping_add(adjust)
        };
        let new_h = ((prev_a ^ adjust ^ self.a) & 0x10) != 0;
        self.f = sz_xy_flags(self.a)
            | parity(self.a)
            | (self.f & FLAG_N)
            | if new_h { FLAG_H } else { 0 }
            | if carry { FLAG_C } else { 0 };
    }

    pub(crate) fn exec_instruction(&mut self, bus: &mut impl BusZ80) -> u32 {
        let mut idx = IndexMode::Hl;
        let mut prefix_t = 0u32;

        loop {
            self.inc_r();
            let op = self.fetch_u8(bus);
            match op {
                0xDD => {
                    idx = IndexMode::Ix;
                    prefix_t += 4;
                    continue;
                }
                0xFD => {
                    idx = IndexMode::Iy;
                    prefix_t += 4;
                    continue;
                }
                0xED => {
                    // ED ignores any preceding DD/FD prefix
                    return prefix_t + self.exec_ed(bus);
                }
                0xCB => {
                    return prefix_t + self.exec_cb(bus, idx);
                }
                _ => {
                    return prefix_t + self.exec_base(bus, op, idx);
                }
            }
        }
    }

    fn resolve_mem_hl_or_idx(&mut self, bus: &mut impl BusZ80, idx: IndexMode) -> (u16, u32) {
        match idx {
            IndexMode::Hl => (self.hl(), 0),
            IndexMode::Ix => {
                let d = (self.fetch_u8(bus) as i8) as i16;
                (self.ix.wrapping_add(d as u16), 8)
            }
            IndexMode::Iy => {
                let d = (self.fetch_u8(bus) as i8) as i16;
                (self.iy.wrapping_add(d as u16), 8)
            }
        }
    }

    fn exec_base(&mut self, bus: &mut impl BusZ80, op: u8, idx: IndexMode) -> u32 {
        match op {
            0x00 => 4, // NOP
            0x08 => {
                // EX AF, AF'
                std::mem::swap(&mut self.a, &mut self.a_alt);
                std::mem::swap(&mut self.f, &mut self.f_alt);
                4
            }
            0x10 => {
                // DJNZ e
                let disp = (self.fetch_u8(bus) as i8) as i16;
                self.b = self.b.wrapping_sub(1);
                if self.b != 0 {
                    self.pc = self.pc.wrapping_add(disp as u16);
                    13
                } else {
                    8
                }
            }
            0x18 => {
                // JR e
                let disp = (self.fetch_u8(bus) as i8) as i16;
                self.pc = self.pc.wrapping_add(disp as u16);
                12
            }
            0x20 | 0x28 | 0x30 | 0x38 => {
                // JR NZ/Z/NC/C, e
                let disp = (self.fetch_u8(bus) as i8) as i16;
                let cc = (op >> 3) & 3;
                if self.eval_cc(cc) {
                    self.pc = self.pc.wrapping_add(disp as u16);
                    12
                } else {
                    7
                }
            }
            0x01 | 0x11 | 0x21 | 0x31 => {
                // LD rp, nn
                let nn = self.fetch_u16(bus);
                self.write_rp((op >> 4) & 3, nn, idx);
                10
            }
            0x09 | 0x19 | 0x29 | 0x39 => {
                // ADD HL/IX/IY, rp
                let dst = self.get_idx_reg(idx);
                let src = self.read_rp((op >> 4) & 3, idx);
                let res = self.add16(dst, src);
                self.set_idx_reg(idx, res);
                11
            }
            0x02 => {
                bus.write_mem(self.bc(), self.a);
                7
            }
            0x12 => {
                bus.write_mem(self.de(), self.a);
                7
            }
            0x0A => {
                self.a = bus.read_mem(self.bc());
                7
            }
            0x1A => {
                self.a = bus.read_mem(self.de());
                7
            }
            0x22 => {
                // LD (nn), HL/IX/IY
                let addr = self.fetch_u16(bus);
                let val = self.get_idx_reg(idx);
                self.write_u16(bus, addr, val);
                16
            }
            0x2A => {
                // LD HL/IX/IY, (nn)
                let addr = self.fetch_u16(bus);
                let val = self.read_u16(bus, addr);
                self.set_idx_reg(idx, val);
                16
            }
            0x32 => {
                // LD (nn), A
                let addr = self.fetch_u16(bus);
                bus.write_mem(addr, self.a);
                13
            }
            0x3A => {
                // LD A, (nn)
                let addr = self.fetch_u16(bus);
                self.a = bus.read_mem(addr);
                13
            }
            0x03 | 0x13 | 0x23 | 0x33 => {
                // INC rp
                let rp = (op >> 4) & 3;
                let v = self.read_rp(rp, idx).wrapping_add(1);
                self.write_rp(rp, v, idx);
                6
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                // DEC rp
                let rp = (op >> 4) & 3;
                let v = self.read_rp(rp, idx).wrapping_sub(1);
                self.write_rp(rp, v, idx);
                6
            }
            0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C => {
                // INC r
                let r = (op >> 3) & 7;
                if r == 6 {
                    let (addr, ex) = self.resolve_mem_hl_or_idx(bus, idx);
                    let v = bus.read_mem(addr);
                    let res = self.inc8(v);
                    bus.write_mem(addr, res);
                    11 + ex
                } else {
                    let v = self.read_r8_raw(r, idx);
                    let res = self.inc8(v);
                    self.write_r8_raw(r, res, idx);
                    4
                }
            }
            0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D => {
                // DEC r
                let r = (op >> 3) & 7;
                if r == 6 {
                    let (addr, ex) = self.resolve_mem_hl_or_idx(bus, idx);
                    let v = bus.read_mem(addr);
                    let res = self.dec8(v);
                    bus.write_mem(addr, res);
                    11 + ex
                } else {
                    let v = self.read_r8_raw(r, idx);
                    let res = self.dec8(v);
                    self.write_r8_raw(r, res, idx);
                    4
                }
            }
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E => {
                // LD r, n
                let r = (op >> 3) & 7;
                if r == 6 {
                    let (addr, ex) = self.resolve_mem_hl_or_idx(bus, idx);
                    let n = self.fetch_u8(bus);
                    bus.write_mem(addr, n);
                    10 + if idx != IndexMode::Hl { 5 } else { ex }
                } else {
                    let n = self.fetch_u8(bus);
                    self.write_r8_raw(r, n, idx);
                    7
                }
            }
            0x07 => {
                // RLCA
                let c = (self.a >> 7) & 1;
                self.a = (self.a << 1) | c;
                self.f = (self.f & (FLAG_S | FLAG_Z | FLAG_PV)) | (self.a & (FLAG_Y | FLAG_X)) | c;
                4
            }
            0x0F => {
                // RRCA
                let c = self.a & 1;
                self.a = (self.a >> 1) | (c << 7);
                self.f = (self.f & (FLAG_S | FLAG_Z | FLAG_PV)) | (self.a & (FLAG_Y | FLAG_X)) | c;
                4
            }
            0x17 => {
                // RLA
                let old_c = self.f & FLAG_C;
                let new_c = (self.a >> 7) & 1;
                self.a = (self.a << 1) | old_c;
                self.f =
                    (self.f & (FLAG_S | FLAG_Z | FLAG_PV)) | (self.a & (FLAG_Y | FLAG_X)) | new_c;
                4
            }
            0x1F => {
                // RRA
                let old_c = self.f & FLAG_C;
                let new_c = self.a & 1;
                self.a = (self.a >> 1) | (old_c << 7);
                self.f =
                    (self.f & (FLAG_S | FLAG_Z | FLAG_PV)) | (self.a & (FLAG_Y | FLAG_X)) | new_c;
                4
            }
            0x27 => {
                self.daa();
                4
            }
            0x2F => {
                // CPL
                self.a = !self.a;
                self.f = (self.f & (FLAG_S | FLAG_Z | FLAG_PV | FLAG_C))
                    | (self.a & (FLAG_Y | FLAG_X))
                    | FLAG_H
                    | FLAG_N;
                4
            }
            0x37 => {
                // SCF
                self.f =
                    (self.f & (FLAG_S | FLAG_Z | FLAG_PV)) | (self.a & (FLAG_Y | FLAG_X)) | FLAG_C;
                4
            }
            0x3F => {
                // CCF
                let old_c = (self.f & FLAG_C) != 0;
                self.f = (self.f & (FLAG_S | FLAG_Z | FLAG_PV))
                    | (self.a & (FLAG_Y | FLAG_X))
                    | if old_c { FLAG_H } else { FLAG_C };
                4
            }
            0x76 => {
                // HALT
                self.halted = true;
                4
            }
            0x40..=0x7F => {
                // LD dst, src (Note: when src==6 or dst==6 with DD/FD, the OTHER reg uses raw H/L, NOT IXH/IXL!)
                let dst = (op >> 3) & 7;
                let src = op & 7;
                if src == 6 {
                    let (addr, ex) = self.resolve_mem_hl_or_idx(bus, idx);
                    let val = bus.read_mem(addr);
                    self.write_r8_raw(dst, val, IndexMode::Hl);
                    7 + ex
                } else if dst == 6 {
                    let (addr, ex) = self.resolve_mem_hl_or_idx(bus, idx);
                    let val = self.read_r8_raw(src, IndexMode::Hl);
                    bus.write_mem(addr, val);
                    7 + ex
                } else {
                    let val = self.read_r8_raw(src, idx);
                    self.write_r8_raw(dst, val, idx);
                    4
                }
            }
            0x80..=0xBF => {
                // ALU A, src
                let alu = (op >> 3) & 7;
                let src = op & 7;
                if src == 6 {
                    let (addr, ex) = self.resolve_mem_hl_or_idx(bus, idx);
                    let val = bus.read_mem(addr);
                    self.alu_op8(alu, val);
                    7 + ex
                } else {
                    let val = self.read_r8_raw(src, idx);
                    self.alu_op8(alu, val);
                    4
                }
            }
            0xC0 | 0xC8 | 0xD0 | 0xD8 | 0xE0 | 0xE8 | 0xF0 | 0xF8 => {
                // RET cc
                if self.eval_cc((op >> 3) & 7) {
                    self.pc = self.pop(bus);
                    11
                } else {
                    5
                }
            }
            0xC1 | 0xD1 | 0xE1 | 0xF1 => {
                // POP rp2
                let val = self.pop(bus);
                match (op >> 4) & 3 {
                    0 => self.set_bc(val),
                    1 => self.set_de(val),
                    2 => self.set_idx_reg(idx, val),
                    3 => self.set_af(val),
                    _ => unreachable!(),
                }
                10
            }
            0xC5 | 0xD5 | 0xE5 | 0xF5 => {
                // PUSH rp2
                let val = match (op >> 4) & 3 {
                    0 => self.bc(),
                    1 => self.de(),
                    2 => self.get_idx_reg(idx),
                    3 => self.af(),
                    _ => unreachable!(),
                };
                self.push(bus, val);
                11
            }
            0xC2 | 0xCA | 0xD2 | 0xDA | 0xE2 | 0xEA | 0xF2 | 0xFA => {
                // JP cc, nn
                let nn = self.fetch_u16(bus);
                if self.eval_cc((op >> 3) & 7) {
                    self.pc = nn;
                }
                10
            }
            0xC3 => {
                self.pc = self.fetch_u16(bus);
                10
            }
            0xC4 | 0xCC | 0xD4 | 0xDC | 0xE4 | 0xEC | 0xF4 | 0xFC => {
                // CALL cc, nn
                let nn = self.fetch_u16(bus);
                if self.eval_cc((op >> 3) & 7) {
                    let ret = self.pc;
                    self.push(bus, ret);
                    self.pc = nn;
                    17
                } else {
                    10
                }
            }
            0xCD => {
                let nn = self.fetch_u16(bus);
                let ret = self.pc;
                self.push(bus, ret);
                self.pc = nn;
                17
            }
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                // ALU A, n
                let n = self.fetch_u8(bus);
                self.alu_op8((op >> 3) & 7, n);
                7
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                // RST p
                let ret = self.pc;
                self.push(bus, ret);
                self.pc = (op & 0x38) as u16;
                11
            }
            0xC9 => {
                self.pc = self.pop(bus);
                10
            }
            0xD3 => {
                // OUT (n), A
                let n = self.fetch_u8(bus) as u16;
                let port = ((self.a as u16) << 8) | n;
                bus.write_io(port, self.a);
                11
            }
            0xDB => {
                // IN A, (n)
                let n = self.fetch_u8(bus) as u16;
                let port = ((self.a as u16) << 8) | n;
                self.a = bus.read_io(port);
                11
            }
            0xD9 => {
                // EXX
                std::mem::swap(&mut self.b, &mut self.b_alt);
                std::mem::swap(&mut self.c, &mut self.c_alt);
                std::mem::swap(&mut self.d, &mut self.d_alt);
                std::mem::swap(&mut self.e, &mut self.e_alt);
                std::mem::swap(&mut self.h, &mut self.h_alt);
                std::mem::swap(&mut self.l, &mut self.l_alt);
                4
            }
            0xE3 => {
                // EX (SP), HL/IX/IY
                let sp_val = self.read_u16(bus, self.sp);
                let cur = self.get_idx_reg(idx);
                self.write_u16(bus, self.sp, cur);
                self.set_idx_reg(idx, sp_val);
                19
            }
            0xE9 => {
                // JP (HL/IX/IY)
                self.pc = self.get_idx_reg(idx);
                4
            }
            0xEB => {
                // EX DE, HL (unaffected by DD/FD on real Z80!)
                let de = self.de();
                let hl = self.hl();
                self.set_de(hl);
                self.set_hl(de);
                4
            }
            0xF3 => {
                // DI
                self.iff1 = false;
                self.iff2 = false;
                4
            }
            0xF9 => {
                // LD SP, HL/IX/IY
                self.sp = self.get_idx_reg(idx);
                6
            }
            0xFB => {
                // EI (delays IRQ acceptance until after next instruction)
                self.iff1 = true;
                self.iff2 = true;
                self.ei_delay = true;
                4
            }
            0xCB | 0xDD | 0xED | 0xFD => 4,
        }
    }

    fn cb_shift_op(&mut self, kind: u8, val: u8) -> u8 {
        let old_c = self.f & FLAG_C;
        let (res, c) = match kind & 7 {
            0 => {
                // RLC
                let c = (val >> 7) & 1;
                ((val << 1) | c, c)
            }
            1 => {
                // RRC
                let c = val & 1;
                ((val >> 1) | (c << 7), c)
            }
            2 => {
                // RL
                let c = (val >> 7) & 1;
                ((val << 1) | old_c, c)
            }
            3 => {
                // RR
                let c = val & 1;
                ((val >> 1) | (old_c << 7), c)
            }
            4 => {
                // SLA
                let c = (val >> 7) & 1;
                (val << 1, c)
            }
            5 => {
                // SRA
                let c = val & 1;
                ((val >> 1) | (val & 0x80), c)
            }
            6 => {
                // SLL (undocumented: shifts 1 into bit 0)
                let c = (val >> 7) & 1;
                ((val << 1) | 1, c)
            }
            7 => {
                // SRL
                let c = val & 1;
                (val >> 1, c)
            }
            _ => unreachable!(),
        };
        self.f = sz_xy_flags(res) | parity(res) | c;
        res
    }

    fn exec_cb(&mut self, bus: &mut impl BusZ80, idx: IndexMode) -> u32 {
        if idx == IndexMode::Hl {
            self.inc_r();
            let op = self.fetch_u8(bus);
            let r = op & 7;
            let val = if r == 6 {
                bus.read_mem(self.hl())
            } else {
                self.read_r8_raw(r, IndexMode::Hl)
            };
            match op >> 6 {
                0 => {
                    let res = self.cb_shift_op((op >> 3) & 7, val);
                    if r == 6 {
                        bus.write_mem(self.hl(), res);
                        15
                    } else {
                        self.write_r8_raw(r, res, IndexMode::Hl);
                        8
                    }
                }
                1 => {
                    // BIT b, r
                    let bit = (op >> 3) & 7;
                    let mask = 1u8 << bit;
                    let zero = (val & mask) == 0;
                    self.f = (self.f & FLAG_C)
                        | FLAG_H
                        | (val & (FLAG_Y | FLAG_X))
                        | if zero { FLAG_Z | FLAG_PV } else { 0 }
                        | if bit == 7 && !zero { FLAG_S } else { 0 };
                    if r == 6 { 12 } else { 8 }
                }
                2 => {
                    // RES b, r
                    let res = val & !(1u8 << ((op >> 3) & 7));
                    if r == 6 {
                        bus.write_mem(self.hl(), res);
                        15
                    } else {
                        self.write_r8_raw(r, res, IndexMode::Hl);
                        8
                    }
                }
                3 => {
                    // SET b, r
                    let res = val | (1u8 << ((op >> 3) & 7));
                    if r == 6 {
                        bus.write_mem(self.hl(), res);
                        15
                    } else {
                        self.write_r8_raw(r, res, IndexMode::Hl);
                        8
                    }
                }
                _ => unreachable!(),
            }
        } else {
            // DDCB / FDCB: displacement byte comes BEFORE the opcode byte!
            let disp = (self.fetch_u8(bus) as i8) as i16;
            let op = self.fetch_u8(bus);
            let base = self.get_idx_reg(idx);
            let addr = base.wrapping_add(disp as u16);
            let val = bus.read_mem(addr);
            let r = op & 7;

            match op >> 6 {
                0 => {
                    let res = self.cb_shift_op((op >> 3) & 7, val);
                    bus.write_mem(addr, res);
                    if r != 6 {
                        self.write_r8_raw(r, res, IndexMode::Hl);
                    }
                    19
                }
                1 => {
                    let bit = (op >> 3) & 7;
                    let mask = 1u8 << bit;
                    let zero = (val & mask) == 0;
                    let hi_addr = (addr >> 8) as u8;
                    self.f = (self.f & FLAG_C)
                        | FLAG_H
                        | (hi_addr & (FLAG_Y | FLAG_X))
                        | if zero { FLAG_Z | FLAG_PV } else { 0 }
                        | if bit == 7 && !zero { FLAG_S } else { 0 };
                    16
                }
                2 => {
                    let res = val & !(1u8 << ((op >> 3) & 7));
                    bus.write_mem(addr, res);
                    if r != 6 {
                        self.write_r8_raw(r, res, IndexMode::Hl);
                    }
                    19
                }
                3 => {
                    let res = val | (1u8 << ((op >> 3) & 7));
                    bus.write_mem(addr, res);
                    if r != 6 {
                        self.write_r8_raw(r, res, IndexMode::Hl);
                    }
                    19
                }
                _ => unreachable!(),
            }
        }
    }

    fn exec_ed(&mut self, bus: &mut impl BusZ80) -> u32 {
        self.inc_r();
        let op = self.fetch_u8(bus);
        match op {
            0x40 | 0x48 | 0x50 | 0x58 | 0x60 | 0x68 | 0x70 | 0x78 => {
                // IN r, (C)
                let val = bus.read_io(self.bc());
                let r = (op >> 3) & 7;
                if r != 6 {
                    self.write_r8_raw(r, val, IndexMode::Hl);
                }
                self.f = (self.f & FLAG_C) | sz_xy_flags(val) | parity(val);
                12
            }
            0x41 | 0x49 | 0x51 | 0x59 | 0x61 | 0x69 | 0x71 | 0x79 => {
                // OUT (C), r
                let r = (op >> 3) & 7;
                let val = if r == 6 {
                    0
                } else {
                    self.read_r8_raw(r, IndexMode::Hl)
                };
                bus.write_io(self.bc(), val);
                12
            }
            0x42 | 0x52 | 0x62 | 0x72 => {
                // SBC HL, rp
                let hl = self.hl() as i32;
                let src = self.read_rp((op >> 4) & 3, IndexMode::Hl) as i32;
                let c = i32::from((self.f & FLAG_C) != 0);
                let diff = hl - src - c;
                let res = diff as u16;
                let hc = ((self.hl() & 0x0FFF) as i32 - (src & 0x0FFF) - c) < 0;
                let ov = (((self.hl() ^ (src as u16)) & (self.hl() ^ res)) & 0x8000) != 0;
                self.set_hl(res);
                let hi = (res >> 8) as u8;
                self.f = (hi & (FLAG_S | FLAG_Y | FLAG_X))
                    | if res == 0 { FLAG_Z } else { 0 }
                    | FLAG_N
                    | if hc { FLAG_H } else { 0 }
                    | if ov { FLAG_PV } else { 0 }
                    | if diff < 0 { FLAG_C } else { 0 };
                15
            }
            0x4A | 0x5A | 0x6A | 0x7A => {
                // ADC HL, rp
                let hl = self.hl() as u32;
                let src = self.read_rp((op >> 4) & 3, IndexMode::Hl) as u32;
                let c = u32::from((self.f & FLAG_C) != 0);
                let sum = hl + src + c;
                let res = sum as u16;
                let hc = ((self.hl() & 0x0FFF) + ((src as u16) & 0x0FFF) + (c as u16)) > 0x0FFF;
                let ov = ((!(self.hl() ^ (src as u16)) & (self.hl() ^ res)) & 0x8000) != 0;
                self.set_hl(res);
                let hi = (res >> 8) as u8;
                self.f = (hi & (FLAG_S | FLAG_Y | FLAG_X))
                    | if res == 0 { FLAG_Z } else { 0 }
                    | if hc { FLAG_H } else { 0 }
                    | if ov { FLAG_PV } else { 0 }
                    | if sum > 0xFFFF { FLAG_C } else { 0 };
                15
            }
            0x43 | 0x53 | 0x63 | 0x73 => {
                // LD (nn), rp
                let addr = self.fetch_u16(bus);
                let val = self.read_rp((op >> 4) & 3, IndexMode::Hl);
                self.write_u16(bus, addr, val);
                20
            }
            0x4B | 0x5B | 0x6B | 0x7B => {
                // LD rp, (nn)
                let addr = self.fetch_u16(bus);
                let val = self.read_u16(bus, addr);
                self.write_rp((op >> 4) & 3, val, IndexMode::Hl);
                20
            }
            0x44 | 0x4C | 0x54 | 0x5C | 0x64 | 0x6C | 0x74 | 0x7C => {
                // NEG
                let val = self.a;
                self.a = 0;
                self.alu_sub8(val, false, true);
                8
            }
            0x45 | 0x55 | 0x5D | 0x65 | 0x6D | 0x75 | 0x7D => {
                // RETN
                self.iff1 = self.iff2;
                self.pc = self.pop(bus);
                14
            }
            0x4D => {
                // RETI
                self.iff1 = self.iff2;
                self.pc = self.pop(bus);
                14
            }
            0x46 | 0x4E | 0x66 | 0x6E => {
                self.im = 0;
                8
            }
            0x56 | 0x76 => {
                self.im = 1;
                8
            }
            0x5E | 0x7E => {
                self.im = 2;
                8
            }
            0x47 => {
                self.i = self.a;
                9
            }
            0x4F => {
                self.r = self.a;
                9
            }
            0x57 => {
                // LD A, I
                self.a = self.i;
                self.f =
                    (self.f & FLAG_C) | sz_xy_flags(self.a) | if self.iff2 { FLAG_PV } else { 0 };
                9
            }
            0x5F => {
                // LD A, R
                self.a = self.r;
                self.f =
                    (self.f & FLAG_C) | sz_xy_flags(self.a) | if self.iff2 { FLAG_PV } else { 0 };
                9
            }
            0x67 => {
                // RRD
                let m = bus.read_mem(self.hl());
                let new_m = ((self.a & 0x0F) << 4) | (m >> 4);
                self.a = (self.a & 0xF0) | (m & 0x0F);
                bus.write_mem(self.hl(), new_m);
                self.f = (self.f & FLAG_C) | sz_xy_flags(self.a) | parity(self.a);
                18
            }
            0x6F => {
                // RLD
                let m = bus.read_mem(self.hl());
                let new_m = (m << 4) | (self.a & 0x0F);
                self.a = (self.a & 0xF0) | (m >> 4);
                bus.write_mem(self.hl(), new_m);
                self.f = (self.f & FLAG_C) | sz_xy_flags(self.a) | parity(self.a);
                18
            }
            0xA0 | 0xB0 | 0xA8 | 0xB8 => {
                // LDI / LDIR / LDD / LDDR
                let inc = (op & 0x08) == 0;
                let repeat = (op & 0x10) != 0;
                let val = bus.read_mem(self.hl());
                bus.write_mem(self.de(), val);
                if inc {
                    self.set_hl(self.hl().wrapping_add(1));
                    self.set_de(self.de().wrapping_add(1));
                } else {
                    self.set_hl(self.hl().wrapping_sub(1));
                    self.set_de(self.de().wrapping_sub(1));
                }
                let bc = self.bc().wrapping_sub(1);
                self.set_bc(bc);
                let n = self.a.wrapping_add(val);
                self.f = (self.f & (FLAG_S | FLAG_Z | FLAG_C))
                    | (n & FLAG_X)
                    | ((n & 0x02) << 4)
                    | if bc != 0 { FLAG_PV } else { 0 };
                if repeat && bc != 0 {
                    self.pc = self.pc.wrapping_sub(2);
                    21
                } else {
                    16
                }
            }
            0xA1 | 0xB1 | 0xA9 | 0xB9 => {
                // CPI / CPIR / CPD / CPDR
                let inc = (op & 0x08) == 0;
                let repeat = (op & 0x10) != 0;
                let val = bus.read_mem(self.hl());
                if inc {
                    self.set_hl(self.hl().wrapping_add(1));
                } else {
                    self.set_hl(self.hl().wrapping_sub(1));
                }
                let bc = self.bc().wrapping_sub(1);
                self.set_bc(bc);
                let res = self.a.wrapping_sub(val);
                let hc = (self.a & 0x0F) < (val & 0x0F);
                let n = res.wrapping_sub(u8::from(hc));
                self.f = (self.f & FLAG_C)
                    | (res & FLAG_S)
                    | if res == 0 { FLAG_Z } else { 0 }
                    | if hc { FLAG_H } else { 0 }
                    | if bc != 0 { FLAG_PV } else { 0 }
                    | FLAG_N
                    | (n & FLAG_X)
                    | ((n & 0x02) << 4);
                if repeat && bc != 0 && res != 0 {
                    self.pc = self.pc.wrapping_sub(2);
                    21
                } else {
                    16
                }
            }
            0xA2 | 0xB2 | 0xAA | 0xBA => {
                // INI / INIR / IND / INDR
                let inc = (op & 0x08) == 0;
                let repeat = (op & 0x10) != 0;
                let val = bus.read_io(self.bc());
                bus.write_mem(self.hl(), val);
                if inc {
                    self.set_hl(self.hl().wrapping_add(1));
                } else {
                    self.set_hl(self.hl().wrapping_sub(1));
                }
                self.b = self.b.wrapping_sub(1);
                self.f = (self.f & FLAG_C) | sz_xy_flags(self.b) | FLAG_N;
                if repeat && self.b != 0 {
                    self.pc = self.pc.wrapping_sub(2);
                    21
                } else {
                    16
                }
            }
            0xA3 | 0xB3 | 0xAB | 0xBB => {
                // OUTI / OTIR / OUTD / OTDR
                let inc = (op & 0x08) == 0;
                let repeat = (op & 0x10) != 0;
                let val = bus.read_mem(self.hl());
                self.b = self.b.wrapping_sub(1);
                bus.write_io(self.bc(), val);
                if inc {
                    self.set_hl(self.hl().wrapping_add(1));
                } else {
                    self.set_hl(self.hl().wrapping_sub(1));
                }
                self.f = (self.f & FLAG_C) | sz_xy_flags(self.b) | FLAG_N;
                if repeat && self.b != 0 {
                    self.pc = self.pc.wrapping_sub(2);
                    21
                } else {
                    16
                }
            }
            _ => 8, // Undocumented ED NOPs
        }
    }
}
