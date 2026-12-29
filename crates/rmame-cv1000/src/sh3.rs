//! SH7709S integer execution. Opcode formats and flags follow Renesas's
//! SH-3 programming manual. The CV1000 runs with address translation off.
use crate::bus::Bus;

const T: u32 = 1;
const S: u32 = 2;
const Q: u32 = 1 << 8;
const M: u32 = 1 << 9;
const BL: u32 = 1 << 28;
const RB: u32 = 1 << 29;
const MD: u32 = 1 << 30;
const SR_MASK: u32 = 0x7000_03f3;

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Sh3 {
    pub r: [u32; 16],
    pub bank: [u32; 8],
    pub pc: u32,
    pub sr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub pr: u32,
    pub mach: u32,
    pub macl: u32,
    pub ssr: u32,
    pub spc: u32,
    pub delay: Option<u32>,
    pub sleep: bool,
    pub fault: Option<(u32, u16)>,
    pub interrupts: u64,
}

impl Sh3 {
    pub fn new(sp: u32) -> Self {
        Self {
            pc: 0xa0000000,
            sr: MD | RB | BL | 0xf0,
            r: {
                let mut r = [0; 16];
                r[15] = sp;
                r
            },
            ..Default::default()
        }
    }
    #[inline]
    fn set_t(&mut self, t: bool) {
        self.sr = (self.sr & !T) | t as u32;
    }
    #[inline]
    fn set_sr(&mut self, sr: u32) {
        let mut sr = sr & SR_MASK;
        if sr & MD == 0 {
            sr &= !RB;
        }
        if (self.sr ^ sr) & RB != 0 {
            self.r[..8].swap_with_slice(&mut self.bank);
        }
        self.sr = sr;
    }
    fn exception(&mut self, vector: u32) {
        self.ssr = self.sr;
        self.spc = self.pc;
        self.set_sr(self.sr | MD | BL | RB);
        self.pc = self.vbr.wrapping_add(vector);
        self.delay = None;
        self.sleep = false;
    }
    #[inline]
    fn instruction(&mut self, bus: &mut Bus) {
        let pc = self.pc;
        let op = bus.fetch(pc);
        self.pc = self.delay.take().unwrap_or_else(|| pc.wrapping_add(2));
        bus.cycles += 1;
        if !self.execute(bus, op) {
            self.fault = Some((pc, op));
            self.pc = pc;
        }
    }

    // Detect the common RAM polling case without program addresses or
    // assumptions about the game. A full iteration must leave *all* CPU
    // state identical, with no writes or MMIO reads. The next possible
    // external change is an IRQ, a device deadline or the slice boundary.
    // Repeat only whole iterations and execute the remainder normally.
    fn passive_loop(&mut self, bus: &mut Bus, limit: u64) {
        let before = self.clone();
        let start = bus.cycles;
        let deadline = limit.min(bus.next_event);
        bus.passive = true;
        for _ in 0..16 {
            self.instruction(bus);
            if !bus.passive
                || self.sleep
                || self.fault.is_some()
                || bus.cycles >= deadline
                || bus.next_event < deadline
            {
                return;
            }
            if self.pc == before.pc {
                if *self == before {
                    let span = bus.cycles - start;
                    bus.cycles += (deadline - bus.cycles) / span * span;
                }
                return;
            }
        }
    }
    pub fn run(&mut self, bus: &mut Bus, limit: u64) {
        if self.fault.is_none() && !self.sleep && bus.cycles < limit.min(bus.next_event) {
            self.passive_loop(bus, limit);
        }
        while bus.cycles < limit {
            if self.fault.is_some() {
                bus.cycles = limit;
                return;
            }
            if self.delay.is_none()
                && self.sr & BL == 0
                && bus.cycles >= bus.next_event
                && bus.interrupt((self.sr >> 4) & 15)
            {
                self.exception(0x600);
                self.interrupts += 1;
                bus.cycles += 5;
                continue;
            }
            if self.sleep {
                bus.cycles = if bus.next_event > bus.cycles {
                    bus.next_event.min(limit)
                } else {
                    limit
                };
                continue;
            }
            self.instruction(bus);
        }
    }

    fn control(&self, k: usize) -> Option<u32> {
        Some(match k {
            0 => self.sr,
            1 => self.gbr,
            2 => self.vbr,
            3 => self.ssr,
            4 => self.spc,
            8..=15 => self.bank[k - 8],
            _ => return None,
        })
    }
    fn load_control(&mut self, bus: &mut Bus, k: usize, v: u32) -> bool {
        match k {
            0 => {
                self.set_sr(v);
                bus.next_event = 0
            }
            1 => self.gbr = v,
            2 => self.vbr = v,
            3 => self.ssr = v,
            4 => self.spc = v,
            8..=15 => self.bank[k - 8] = v,
            _ => return false,
        }
        true
    }
    fn acc(&mut self, value: i64, sat: u32) {
        let v = if sat == 32 && self.sr & S != 0 {
            let sum = self.macl as i32 as i64 + value;
            self.macl = sum.clamp(i32::MIN as i64, i32::MAX as i64) as u32;
            return;
        } else {
            let old = ((self.mach as i64) << 32) | self.macl as i64;
            let x = old.wrapping_add(value);
            if self.sr & S != 0 {
                x.clamp(-(1 << 47), (1 << 47) - 1)
            } else {
                x
            }
        };
        self.macl = v as u32;
        self.mach = (v >> 32) as u32;
    }
    fn div1(&mut self, n: usize, m: usize) {
        let old_q = self.sr & Q != 0;
        let sign = self.r[n] >> 31 != 0;
        let divisor_negative = self.sr & M != 0;
        let next = self.r[n] << 1 | (self.sr & T);
        let (result, carry) = if old_q == divisor_negative {
            next.overflowing_sub(self.r[m])
        } else {
            next.overflowing_add(self.r[m])
        };
        let new_q = sign ^ carry ^ divisor_negative;
        self.r[n] = result;
        self.sr = (self.sr & !Q) | ((new_q as u32) << 8);
        self.set_t(new_q == divisor_negative);
    }

    // The visible PC is already one word ahead when decoding, or the branch
    // destination for an instruction in the delay slot.
    fn execute(&mut self, b: &mut Bus, op: u16) -> bool {
        let n = (op >> 8 & 15) as usize;
        let m = (op >> 4 & 15) as usize;
        let a = self.r[n];
        let c = self.r[m];
        let lo = op & 15;
        let nib = u32::from(lo);
        let imm = u32::from(op as u8);
        let signed = op as i8 as i32 as u32;
        let after = self.pc.wrapping_add(2);
        match op >> 12 {
            0 => match lo {
                2 => {
                    if let Some(v) = self.control(m) {
                        self.r[n] = v;
                    } else {
                        return false;
                    }
                }
                4 => b.w8(a.wrapping_add(self.r[0]), c as u8),
                5 => b.w16(a.wrapping_add(self.r[0]), c as u16),
                6 => b.w32(a.wrapping_add(self.r[0]), c),
                7 => {
                    self.macl = a.wrapping_mul(c);
                    b.cycles += 1;
                }
                12 => self.r[n] = b.r8(c.wrapping_add(self.r[0])) as i8 as i32 as u32,
                13 => self.r[n] = b.r16(c.wrapping_add(self.r[0])) as i16 as i32 as u32,
                14 => self.r[n] = b.r32(c.wrapping_add(self.r[0])),
                15 => {
                    let v = b.r32(c) as i32;
                    self.r[m] = c.wrapping_add(4);
                    let u = b.r32(self.r[n]) as i32;
                    self.r[n] = self.r[n].wrapping_add(4);
                    self.acc(v as i64 * u as i64, 48);
                    b.cycles += 2;
                }
                _ => match op & 0xf0ff {
                    0x0003 => {
                        self.pr = after;
                        self.delay = Some(after.wrapping_add(a));
                        b.cycles += 1
                    }
                    0x0023 => {
                        self.delay = Some(after.wrapping_add(a));
                        b.cycles += 1
                    }
                    0x0083 => {} // PREF, no visible side effects on coherent RAM
                    0x000a => self.r[n] = self.mach,
                    0x001a => self.r[n] = self.macl,
                    0x002a => self.r[n] = self.pr,
                    0x0029 => self.r[n] = self.sr & T,
                    _ => match op {
                        0x0008 => self.set_t(false),
                        0x0018 => self.set_t(true),
                        0x0028 => {
                            self.mach = 0;
                            self.macl = 0;
                        }
                        0x0048 => self.sr &= !S,
                        0x0058 => self.sr |= S,
                        0x0009 => {}
                        0x0019 => self.sr &= !(Q | M | T),
                        0x000b => {
                            self.delay = Some(self.pr);
                            b.cycles += 1
                        }
                        0x001b => self.sleep = true,
                        0x002b => {
                            self.delay = Some(self.spc);
                            self.set_sr(self.ssr);
                            b.next_event = 0;
                            b.cycles += 3
                        }
                        _ => return false,
                    },
                },
            },
            1 => b.w32(a.wrapping_add(nib << 2), c),
            2 => match lo {
                0 => b.w8(a, c as u8),
                1 => b.w16(a, c as u16),
                2 => b.w32(a, c),
                4 => {
                    self.r[n] = a.wrapping_sub(1);
                    b.w8(self.r[n], c as u8)
                }
                5 => {
                    self.r[n] = a.wrapping_sub(2);
                    b.w16(self.r[n], c as u16)
                }
                6 => {
                    self.r[n] = a.wrapping_sub(4);
                    b.w32(self.r[n], c)
                }
                7 => {
                    self.sr = (self.sr & !(Q | M | T))
                        | ((a >> 31) << 8)
                        | ((c >> 31) << 9)
                        | ((a ^ c) >> 31);
                }
                8 => self.set_t(a & c == 0),
                9 => self.r[n] = a & c,
                10 => self.r[n] = a ^ c,
                11 => self.r[n] = a | c,
                12 => self.set_t((a ^ c).to_ne_bytes().contains(&0)),
                13 => self.r[n] = (a >> 16) | (c << 16),
                14 => self.macl = (a & 0xffff) * (c & 0xffff),
                15 => self.macl = ((a as i16 as i32) * (c as i16 as i32)) as u32,
                _ => return false,
            },
            3 => match lo {
                0 => self.set_t(a == c),
                2 => self.set_t(a >= c),
                3 => self.set_t((a as i32) >= (c as i32)),
                4 => self.div1(n, m),
                5 | 13 => {
                    let p = if lo == 5 {
                        (a as u64) * (c as u64)
                    } else {
                        ((a as i32 as i64) * (c as i32 as i64)) as u64
                    };
                    self.macl = p as u32;
                    self.mach = (p >> 32) as u32;
                    b.cycles += 1;
                }
                6 => self.set_t(a > c),
                7 => self.set_t((a as i32) > (c as i32)),
                8 => self.r[n] = a.wrapping_sub(c),
                10 => {
                    let (v, x) = a.overflowing_sub(c);
                    let (v, y) = v.overflowing_sub(self.sr & T);
                    self.r[n] = v;
                    self.set_t(x || y);
                }
                11 => {
                    let (v, x) = (a as i32).overflowing_sub(c as i32);
                    self.r[n] = v as u32;
                    self.set_t(x);
                }
                12 => self.r[n] = a.wrapping_add(c),
                14 => {
                    let (v, x) = a.overflowing_add(c);
                    let (v, y) = v.overflowing_add(self.sr & T);
                    self.r[n] = v;
                    self.set_t(x || y);
                }
                15 => {
                    let (v, x) = (a as i32).overflowing_add(c as i32);
                    self.r[n] = v as u32;
                    self.set_t(x);
                }
                _ => return false,
            },
            4 => match lo {
                3 => {
                    let Some(v) = self.control(m) else {
                        return false;
                    };
                    self.r[n] = a.wrapping_sub(4);
                    b.w32(self.r[n], v);
                    b.cycles += 1
                }
                7 => {
                    let v = b.r32(a);
                    self.r[n] = a.wrapping_add(4);
                    if !self.load_control(b, m, v) {
                        return false;
                    }
                    b.cycles += 2
                }
                14 => {
                    if !self.load_control(b, m, a) {
                        return false;
                    }
                }
                12 | 13 => {
                    self.r[n] = if c >> 31 == 0 {
                        a << (c & 31)
                    } else if lo == 12 {
                        ((a as i32) >> (c.wrapping_neg().wrapping_sub(1) & 31) >> 1) as u32
                    } else {
                        (a >> (c.wrapping_neg().wrapping_sub(1) & 31)) >> 1
                    }
                }
                15 => {
                    let v = b.r16(c) as i16 as i64;
                    self.r[m] = c.wrapping_add(2);
                    let u = b.r16(self.r[n]) as i16 as i64;
                    self.r[n] = self.r[n].wrapping_add(2);
                    self.acc(v * u, 32);
                    b.cycles += 2
                }
                _ => match op as u8 {
                    0x00 | 0x20 => {
                        self.set_t(a >> 31 != 0);
                        self.r[n] = a << 1
                    }
                    0x01 => {
                        self.set_t(a & 1 != 0);
                        self.r[n] = a >> 1
                    }
                    0x21 => {
                        self.set_t(a & 1 != 0);
                        self.r[n] = ((a as i32) >> 1) as u32
                    }
                    0x02 | 0x12 | 0x22 => {
                        let v = [self.mach, self.macl, self.pr][m];
                        self.r[n] = a.wrapping_sub(4);
                        b.w32(self.r[n], v);
                    }
                    0x04 => {
                        self.set_t(a >> 31 != 0);
                        self.r[n] = a.rotate_left(1)
                    }
                    0x05 => {
                        self.set_t(a & 1 != 0);
                        self.r[n] = a.rotate_right(1)
                    }
                    0x06 | 0x16 | 0x26 => {
                        let v = b.r32(a);
                        self.r[n] = a.wrapping_add(4);
                        match m {
                            0 => self.mach = v,
                            1 => self.macl = v,
                            _ => self.pr = v,
                        }
                    }
                    0x08 => self.r[n] = a << 2,
                    0x09 => self.r[n] = a >> 2,
                    0x18 => self.r[n] = a << 8,
                    0x19 => self.r[n] = a >> 8,
                    0x28 => self.r[n] = a << 16,
                    0x29 => self.r[n] = a >> 16,
                    0x0a => self.mach = a,
                    0x1a => self.macl = a,
                    0x2a => self.pr = a,
                    0x0b => {
                        self.pr = after;
                        self.delay = Some(a);
                        b.cycles += 1
                    }
                    0x2b => {
                        self.delay = Some(a);
                        b.cycles += 1
                    }
                    0x10 => {
                        self.r[n] = a.wrapping_sub(1);
                        self.set_t(a == 1)
                    }
                    0x11 => self.set_t(a as i32 >= 0),
                    0x15 => self.set_t(a as i32 > 0),
                    0x1b => {
                        let v = b.r8(a);
                        self.set_t(v == 0);
                        b.w8(a, v | 0x80);
                        b.cycles += 3
                    }
                    0x24 => {
                        self.r[n] = (a << 1) | (self.sr & T);
                        self.set_t(a >> 31 != 0)
                    }
                    0x25 => {
                        self.r[n] = (a >> 1) | ((self.sr & T) << 31);
                        self.set_t(a & 1 != 0)
                    }
                    _ => return false,
                },
            },
            5 => self.r[n] = b.r32(c.wrapping_add(nib << 2)),
            6 => {
                self.r[n] = match lo {
                    0 | 4 => b.r8(c) as i8 as i32 as u32,
                    1 | 5 => b.r16(c) as i16 as i32 as u32,
                    2 | 6 => b.r32(c),
                    3 => c,
                    7 => !c,
                    8 => (c & 0xffff0000) | u32::from((c as u16).swap_bytes()),
                    9 => c.rotate_left(16),
                    10 => {
                        let carry = self.sr & T;
                        self.set_t(c != 0 || carry != 0);
                        0u32.wrapping_sub(c).wrapping_sub(carry)
                    }
                    11 => c.wrapping_neg(),
                    12 => c & 255,
                    13 => c & 65535,
                    14 => c as i8 as i32 as u32,
                    15 => c as i16 as i32 as u32,
                    _ => unreachable!(),
                };
                if (4..=6).contains(&lo) && n != m {
                    self.r[m] = c.wrapping_add(1 << (lo - 4));
                }
            }
            7 => self.r[n] = a.wrapping_add(signed),
            8 => match n {
                0 => b.w8(c.wrapping_add(nib), self.r[0] as u8),
                1 => b.w16(c.wrapping_add(nib << 1), self.r[0] as u16),
                4 => self.r[0] = b.r8(c.wrapping_add(nib)) as i8 as i32 as u32,
                5 => self.r[0] = b.r16(c.wrapping_add(nib << 1)) as i16 as i32 as u32,
                8 => self.set_t(self.r[0] == signed),
                9 | 11 | 13 | 15 => {
                    if (self.sr & T != 0) == (n & 2 == 0) {
                        let dest = after.wrapping_add(signed << 1);
                        if n & 4 != 0 {
                            self.delay = Some(dest);
                            b.cycles += 1
                        } else {
                            self.pc = dest;
                            b.cycles += 2
                        }
                    }
                }
                _ => return false,
            },
            9 => self.r[n] = b.r16(after.wrapping_add(imm << 1)) as i16 as i32 as u32,
            10 | 11 => {
                if op >> 12 == 11 {
                    self.pr = after;
                }
                let off = ((op << 4) as i16 as i32 >> 3) as u32;
                self.delay = Some(after.wrapping_add(off));
                b.cycles += 1;
            }
            12 => {
                let r0 = self.r[0];
                match n {
                    0 => b.w8(self.gbr.wrapping_add(imm), r0 as u8),
                    1 => b.w16(self.gbr.wrapping_add(imm << 1), r0 as u16),
                    2 => b.w32(self.gbr.wrapping_add(imm << 2), r0),
                    3 => {
                        b.w32(0xffffffd0, imm << 2);
                        b.w32(0xffffffd4, 0x160);
                        self.exception(0x100);
                        b.cycles += 7;
                    }
                    4 => self.r[0] = b.r8(self.gbr.wrapping_add(imm)) as i8 as i32 as u32,
                    5 => self.r[0] = b.r16(self.gbr.wrapping_add(imm << 1)) as i16 as i32 as u32,
                    6 => self.r[0] = b.r32(self.gbr.wrapping_add(imm << 2)),
                    7 => self.r[0] = (after & !3).wrapping_add(imm << 2),
                    8 => self.set_t(r0 & imm == 0),
                    9 => self.r[0] &= imm,
                    10 => self.r[0] ^= imm,
                    11 => self.r[0] |= imm,
                    12..=15 => {
                        let p = self.gbr.wrapping_add(r0);
                        let old = b.r8(p);
                        match n {
                            12 => self.set_t(old & imm as u8 == 0),
                            13 => b.w8(p, old & imm as u8),
                            14 => b.w8(p, old ^ imm as u8),
                            _ => b.w8(p, old | imm as u8),
                        }
                        b.cycles += 2;
                    }
                    _ => unreachable!(),
                }
            }
            13 => self.r[n] = b.r32((after & !3).wrapping_add(imm << 2)),
            14 => self.r[n] = signed,
            _ => return false,
        }
        true
    }
}
