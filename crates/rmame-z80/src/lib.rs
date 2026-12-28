mod ops;
#[cfg(test)]
mod tests;

/// 16-bit memory and I/O port bus interface for the Zilog Z80.
pub trait BusZ80 {
    fn read_mem(&mut self, addr: u16) -> u8;
    fn write_mem(&mut self, addr: u16, val: u8);

    fn read_io(&mut self, port: u16) -> u8 {
        let _ = port;
        0xFF
    }

    fn write_io(&mut self, port: u16, val: u8) {
        let _ = (port, val);
    }
}

pub const FLAG_C: u8 = 0x01;
pub const FLAG_N: u8 = 0x02;
pub const FLAG_PV: u8 = 0x04;
pub const FLAG_X: u8 = 0x08;
pub const FLAG_H: u8 = 0x10;
pub const FLAG_Y: u8 = 0x20;
pub const FLAG_Z: u8 = 0x40;
pub const FLAG_S: u8 = 0x80;

/// Complete pure-Rust Zilog Z80 CPU emulator.
#[derive(Debug, Clone)]
pub struct Z80 {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub a_alt: u8,
    pub f_alt: u8,
    pub b_alt: u8,
    pub c_alt: u8,
    pub d_alt: u8,
    pub e_alt: u8,
    pub h_alt: u8,
    pub l_alt: u8,
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    pub halted: bool,
    pub irq_line: bool,
    pub irq_vector: u8,
    pub nmi_pending: bool,
    pub(crate) ei_delay: bool,
    pub total_cycles: u64,
}

impl Default for Z80 {
    fn default() -> Self {
        Self::new()
    }
}

impl Z80 {
    pub fn new() -> Self {
        let mut cpu = Self {
            a: 0xFF,
            f: 0xFF,
            b: 0,
            c: 0,
            d: 0,
            e: 0,
            h: 0,
            l: 0,
            a_alt: 0,
            f_alt: 0,
            b_alt: 0,
            c_alt: 0,
            d_alt: 0,
            e_alt: 0,
            h_alt: 0,
            l_alt: 0,
            ix: 0,
            iy: 0,
            sp: 0xFFFF,
            pc: 0,
            i: 0,
            r: 0,
            iff1: false,
            iff2: false,
            im: 0,
            halted: false,
            irq_line: false,
            irq_vector: 0xFF,
            nmi_pending: false,
            ei_delay: false,
            total_cycles: 0,
        };
        cpu.reset();
        cpu
    }

    pub fn reset(&mut self) {
        self.a = 0xFF;
        self.f = 0xFF;
        self.sp = 0xFFFF;
        self.pc = 0x0000;
        self.i = 0;
        self.r = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.im = 0;
        self.halted = false;
        self.irq_line = false;
        self.irq_vector = 0xFF;
        self.nmi_pending = false;
        self.ei_delay = false;
    }

    #[inline]
    pub fn af(&self) -> u16 {
        ((self.a as u16) << 8) | (self.f as u16)
    }

    #[inline]
    pub fn set_af(&mut self, val: u16) {
        self.a = (val >> 8) as u8;
        self.f = val as u8;
    }

    #[inline]
    pub fn bc(&self) -> u16 {
        ((self.b as u16) << 8) | (self.c as u16)
    }

    #[inline]
    pub fn set_bc(&mut self, val: u16) {
        self.b = (val >> 8) as u8;
        self.c = val as u8;
    }

    #[inline]
    pub fn de(&self) -> u16 {
        ((self.d as u16) << 8) | (self.e as u16)
    }

    #[inline]
    pub fn set_de(&mut self, val: u16) {
        self.d = (val >> 8) as u8;
        self.e = val as u8;
    }

    #[inline]
    pub fn hl(&self) -> u16 {
        ((self.h as u16) << 8) | (self.l as u16)
    }

    #[inline]
    pub fn set_hl(&mut self, val: u16) {
        self.h = (val >> 8) as u8;
        self.l = val as u8;
    }

    #[inline]
    pub fn trigger_nmi(&mut self) {
        self.nmi_pending = true;
    }

    #[inline]
    pub fn set_irq_line(&mut self, active: bool) {
        self.irq_line = active;
    }

    #[inline]
    pub fn set_irq_vector(&mut self, vector: u8) {
        self.irq_vector = vector;
    }

    #[inline]
    pub(crate) fn inc_r(&mut self) {
        self.r = (self.r & 0x80) | ((self.r.wrapping_add(1)) & 0x7F);
    }

    #[inline]
    pub(crate) fn fetch_u8(&mut self, bus: &mut impl BusZ80) -> u8 {
        let b = bus.read_mem(self.pc);
        self.pc = self.pc.wrapping_add(1);
        b
    }

    #[inline]
    pub(crate) fn fetch_u16(&mut self, bus: &mut impl BusZ80) -> u16 {
        let lo = self.fetch_u8(bus) as u16;
        let hi = self.fetch_u8(bus) as u16;
        (hi << 8) | lo
    }

    #[inline]
    pub(crate) fn read_u16(&self, bus: &mut impl BusZ80, addr: u16) -> u16 {
        let lo = bus.read_mem(addr) as u16;
        let hi = bus.read_mem(addr.wrapping_add(1)) as u16;
        (hi << 8) | lo
    }

    #[inline]
    pub(crate) fn write_u16(&self, bus: &mut impl BusZ80, addr: u16, val: u16) {
        bus.write_mem(addr, val as u8);
        bus.write_mem(addr.wrapping_add(1), (val >> 8) as u8);
    }

    #[inline]
    pub(crate) fn push(&mut self, bus: &mut impl BusZ80, val: u16) {
        self.sp = self.sp.wrapping_sub(1);
        bus.write_mem(self.sp, (val >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        bus.write_mem(self.sp, val as u8);
    }

    #[inline]
    pub(crate) fn pop(&mut self, bus: &mut impl BusZ80) -> u16 {
        let lo = bus.read_mem(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = bus.read_mem(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        (hi << 8) | lo
    }

    /// True when the next step will acknowledge a maskable interrupt.
    /// A board holding INT until acceptance can clear its request after that step.
    pub fn will_accept_irq(&self) -> bool {
        !self.nmi_pending && self.irq_line && self.iff1 && !self.ei_delay
    }

    /// Execute one Z80 step (interrupt service, HALT NOP, or instruction) and return T-states.
    pub fn step(&mut self, bus: &mut impl BusZ80) -> u32 {
        if self.nmi_pending {
            self.nmi_pending = false;
            self.halted = false;
            self.ei_delay = false;
            // NMI clears only IFF1. A second NMI before RETN must not
            // overwrite the interrupt-enable state retained in IFF2.
            self.iff1 = false;
            self.inc_r();
            let ret = self.pc;
            self.push(bus, ret);
            self.pc = 0x0066;
            self.total_cycles += 11;
            return 11;
        }

        if self.will_accept_irq() {
            self.halted = false;
            self.iff1 = false;
            self.iff2 = false;
            self.inc_r();
            let ret = self.pc;
            self.push(bus, ret);
            let t = match self.im {
                2 => {
                    let vec_addr = ((self.i as u16) << 8) | (self.irq_vector as u16);
                    self.pc = self.read_u16(bus, vec_addr);
                    19
                }
                _ => {
                    self.pc = 0x0038;
                    13
                }
            };
            self.total_cycles += t as u64;
            return t;
        }

        self.execute(bus)
    }

    /// Clocks into the next step at which it reads or writes a port, if it
    /// does. A board whose devices keep exact time can bring them up to that
    /// clock and then call [`execute`](Self::execute). Peeks at the program.
    pub fn port_access(&self, bus: &mut impl BusZ80) -> Option<u32> {
        if self.nmi_pending || self.will_accept_irq() || self.halted {
            return None;
        }
        match bus.read_mem(self.pc) {
            0xD3 | 0xDB => Some(7),
            // An index prefix does nothing here but take four clocks.
            0xDD | 0xFD => {
                let op = bus.read_mem(self.pc.wrapping_add(1));
                matches!(op, 0xD3 | 0xDB).then_some(11)
            }
            0xED => match bus.read_mem(self.pc.wrapping_add(1)) {
                op @ 0x40..=0x7F if op & 7 < 2 => Some(8),
                // Block input, then block output, which reads memory first.
                0xA2 | 0xAA | 0xB2 | 0xBA => Some(9),
                0xA3 | 0xAB | 0xB3 | 0xBB => Some(12),
                _ => None,
            },
            _ => None,
        }
    }

    /// Execute one instruction whatever interrupts are waiting.
    pub fn execute(&mut self, bus: &mut impl BusZ80) -> u32 {
        self.ei_delay = false;

        if self.halted {
            self.inc_r();
            self.total_cycles += 4;
            return 4;
        }

        let t = self.exec_instruction(bus);
        self.total_cycles += t as u64;
        t
    }

    pub fn run_cycles(&mut self, bus: &mut impl BusZ80, budget: i32) -> i32 {
        let mut spent = 0i32;
        while spent < budget {
            spent += self.step(bus) as i32;
        }
        spent
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[
            self.a,
            self.f,
            self.b,
            self.c,
            self.d,
            self.e,
            self.h,
            self.l,
            self.a_alt,
            self.f_alt,
            self.b_alt,
            self.c_alt,
            self.d_alt,
            self.e_alt,
            self.h_alt,
            self.l_alt,
            self.i,
            self.r,
            u8::from(self.iff1),
            u8::from(self.iff2),
            self.im,
            u8::from(self.halted),
            u8::from(self.irq_line),
            self.irq_vector,
            u8::from(self.nmi_pending),
            u8::from(self.ei_delay),
        ]);
        out.extend_from_slice(&self.ix.to_le_bytes());
        out.extend_from_slice(&self.iy.to_le_bytes());
        out.extend_from_slice(&self.sp.to_le_bytes());
        out.extend_from_slice(&self.pc.to_le_bytes());
        out.extend_from_slice(&self.total_cycles.to_le_bytes());
    }

    pub fn load_state(&mut self, cursor: &mut &[u8]) -> Result<(), &'static str> {
        const NEEDED: usize = 26 + 4 * 2 + 8;
        if cursor.len() < NEEDED {
            return Err("truncated Z80 save state");
        }
        self.a = cursor[0];
        self.f = cursor[1];
        self.b = cursor[2];
        self.c = cursor[3];
        self.d = cursor[4];
        self.e = cursor[5];
        self.h = cursor[6];
        self.l = cursor[7];
        self.a_alt = cursor[8];
        self.f_alt = cursor[9];
        self.b_alt = cursor[10];
        self.c_alt = cursor[11];
        self.d_alt = cursor[12];
        self.e_alt = cursor[13];
        self.h_alt = cursor[14];
        self.l_alt = cursor[15];
        self.i = cursor[16];
        self.r = cursor[17];
        self.iff1 = cursor[18] != 0;
        self.iff2 = cursor[19] != 0;
        self.im = cursor[20];
        self.halted = cursor[21] != 0;
        self.irq_line = cursor[22] != 0;
        self.irq_vector = cursor[23];
        self.nmi_pending = cursor[24] != 0;
        self.ei_delay = cursor[25] != 0;
        *cursor = &cursor[26..];

        let mut take_u16 = || {
            let v = u16::from_le_bytes([cursor[0], cursor[1]]);
            *cursor = &cursor[2..];
            v
        };
        self.ix = take_u16();
        self.iy = take_u16();
        self.sp = take_u16();
        self.pc = take_u16();
        self.total_cycles = u64::from_le_bytes([
            cursor[0], cursor[1], cursor[2], cursor[3], cursor[4], cursor[5], cursor[6], cursor[7],
        ]);
        *cursor = &cursor[8..];
        Ok(())
    }
}
