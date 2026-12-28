mod alignment;
mod decision;
mod ea;
mod ops;
#[cfg(test)]
mod tests;
mod wait;

/// 24-bit external address bus interface for the Motorola MC68000.
pub trait Bus68k {
    /// Whether an interrupt acknowledge waits for the E clock, as it does on
    /// a board that answers with VPA so that the processor makes the vector.
    const AUTOVECTORS_WAIT_FOR_E: bool = false;

    fn read_u8(&mut self, addr: u32) -> u8;
    fn read_u16(&mut self, addr: u32) -> u16;
    fn read_u32(&mut self, addr: u32) -> u32 {
        let hi = self.read_u16(addr & 0x00FF_FFFF) as u32;
        let lo = self.read_u16(addr.wrapping_add(2) & 0x00FF_FFFF) as u32;
        (hi << 16) | lo
    }

    fn write_u8(&mut self, addr: u32, val: u8);
    fn write_u16(&mut self, addr: u32, val: u16);
    fn write_u32(&mut self, addr: u32, val: u32) {
        self.write_u16(addr & 0x00FF_FFFF, (val >> 16) as u16);
        self.write_u16(addr.wrapping_add(2) & 0x00FF_FFFF, val as u16);
    }

    /// Instruction stream word fetch (`FC = Program`).
    /// Overridden by CPS-2 to apply 2-layer Feistel XOR decryption on opcode fetches
    /// while leaving data reads (`FC = Data`) unencrypted.
    fn fetch_u16(&mut self, addr: u32) -> u16 {
        self.read_u16(addr & 0x00FF_FFFF)
    }

    fn fetch_u32(&mut self, addr: u32) -> u32 {
        let hi = self.fetch_u16(addr & 0x00FF_FFFF) as u32;
        let lo = self.fetch_u16(addr.wrapping_add(2) & 0x00FF_FFFF) as u32;
        (hi << 16) | lo
    }

    /// Optional callback invoked when the `RESET` instruction executes.
    fn reset_peripherals(&mut self) {}

    /// Optional live hardware IPL query so memory-mapped `IRQACK` registers take effect immediately before `RTE`.
    #[inline]
    fn current_ipl(&self) -> Option<u8> {
        None
    }

    /// Assert the interrupt acknowledge signal only when the CPU accepts a request.
    /// Boards with memory-mapped acknowledgement can leave this unconnected.
    fn acknowledge_interrupt(&mut self, _level: u8) {}

    /// Whether only the processor itself can change what `addr` reads, and
    /// reading has no side effect. See [`M68k::run`].
    fn steady(&self, _addr: u32) -> bool {
        false
    }

    /// Whether no clock kept by this bus needs service within `clocks`.
    fn may_wait(&self, _clocks: u32) -> bool {
        true
    }

    /// [`M68k::run`] starts an instruction this many clocks into the call.
    #[inline]
    fn instruction_at(&mut self, _clock: u32) {}

    /// [`M68k::run`] has spent this many clocks. Returns any more for which
    /// the bus holds the processor.
    #[inline]
    fn instruction_done(&mut self, _clocks: u32) -> u32 {
        0
    }
}

/// Clocks from releasing RESET to the first instruction: the vector fetches,
/// prefetch and internal cycles, as counted by MAME 0.289's microcode core.
pub const RESET_CYCLES: u32 = 34;

pub const FLAG_C: u16 = 0x0001;
pub const FLAG_V: u16 = 0x0002;
pub const FLAG_Z: u16 = 0x0004;
pub const FLAG_N: u16 = 0x0008;
pub const FLAG_X: u16 = 0x0010;
pub const FLAG_S: u16 = 0x2000;
pub const FLAG_T: u16 = 0x8000;
pub const SR_MASK: u16 = 0xA71F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Byte,
    Word,
    Long,
}

impl Size {
    #[inline]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long => 4,
        }
    }

    #[inline]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xFF,
            Self::Word => 0xFFFF,
            Self::Long => 0xFFFF_FFFF,
        }
    }

    #[inline]
    pub const fn msb(self) -> u32 {
        match self {
            Self::Byte => 0x80,
            Self::Word => 0x8000,
            Self::Long => 0x8000_0000,
        }
    }

    #[inline]
    pub const fn bits(self) -> u32 {
        match self {
            Self::Byte => 8,
            Self::Word => 16,
            Self::Long => 32,
        }
    }

    #[inline]
    pub const fn from_bits_012(bits: u16) -> Option<Self> {
        match bits & 3 {
            0 => Some(Self::Byte),
            1 => Some(Self::Word),
            2 => Some(Self::Long),
            _ => None,
        }
    }
}

/// Pure-Rust Motorola MC68000 CPU core.
#[derive(Debug, Clone)]
pub struct M68k {
    pub d: [u32; 8],
    pub a: [u32; 8],
    pub usp: u32,
    pub ssp: u32,
    pub pc: u32,
    pub sr: u16,
    pub stopped: bool,
    halted: bool,
    pub pending_ipl: u8,
    prev_ipl: u8,
    nmi_latched: bool,
    /// An interrupt came too late for the instruction now ending.
    late: bool,
    /// The last instruction and its clocks.
    last: (u16, u32),
    pub total_cycles: u64,
    wait: wait::Wait,
}

impl Default for M68k {
    fn default() -> Self {
        Self::new()
    }
}

impl M68k {
    pub fn new() -> Self {
        Self {
            d: [0; 8],
            a: [0; 8],
            usp: 0,
            ssp: 0,
            pc: 0,
            sr: 0x2700,
            stopped: false,
            halted: false,
            pending_ipl: 0,
            prev_ipl: 0,
            nmi_latched: false,
            late: false,
            last: (0, 0),
            total_cycles: 0,
            wait: Default::default(),
        }
    }

    /// Cold hardware reset: loads initial SSP from `0x000000` and initial PC from `0x000004`.
    pub fn reset(&mut self, bus: &mut impl Bus68k) {
        self.d = [0; 8];
        self.a = [0; 8];
        self.usp = 0;
        self.sr = 0x2700;
        self.ssp = bus.read_u32(0);
        self.a[7] = self.ssp;
        self.pc = bus.read_u32(4);
        self.stopped = false;
        self.halted = false;
        self.late = false;
        self.pending_ipl = 0;
        self.prev_ipl = 0;
        self.nmi_latched = false;
        self.wait = Default::default();
    }

    #[inline]
    pub fn is_supervisor(&self) -> bool {
        (self.sr & FLAG_S) != 0
    }

    /// Update Status Register (`SR`), automatically banking `A7` between `SSP` and `USP`.
    #[inline]
    pub fn set_sr(&mut self, new_sr: u16) {
        let masked = new_sr & SR_MASK;
        let was_sup = (self.sr & FLAG_S) != 0;
        let now_sup = (masked & FLAG_S) != 0;
        if was_sup && !now_sup {
            self.ssp = self.a[7];
            self.a[7] = self.usp;
        } else if !was_sup && now_sup {
            self.usp = self.a[7];
            self.a[7] = self.ssp;
        }
        self.sr = masked;
    }

    #[inline]
    pub fn set_ccr(&mut self, ccr: u8) {
        self.sr = (self.sr & !0x001F) | ((ccr as u16) & 0x001F);
    }

    #[inline]
    pub fn set_flag(&mut self, flag: u16, cond: bool) {
        if cond {
            self.sr |= flag;
        } else {
            self.sr &= !flag;
        }
    }

    #[inline]
    pub fn flag(&self, flag: u16) -> bool {
        (self.sr & flag) != 0
    }

    /// Set external 3-bit Interrupt Priority Level (`0..=7`).
    /// Level 7 is edge-triggered NMI; levels 1..=6 are level-triggered.
    pub fn set_ipl(&mut self, level: u8) {
        let lvl = level.min(7);
        if lvl == 7 && self.prev_ipl != 7 {
            self.nmi_latched = true;
        }
        self.prev_ipl = lvl;
        self.pending_ipl = lvl;
    }

    /// Pulse an autovector interrupt. A masked pulse is lost. Use `set_ipl`
    /// or `current_ipl` for hardware that holds a line until acknowledged.
    pub fn trigger_autovector(&mut self, bus: &mut impl Bus68k, level: u8) -> u32 {
        let lvl = level.clamp(1, 7);
        let mask = ((self.sr >> 8) & 7) as u8;
        if !self.halted && (lvl == 7 || lvl > mask) {
            self.stopped = false;
            bus.acknowledge_interrupt(lvl);
            self.take_exception(bus, 24 + (lvl as u32), Some(lvl));
            self.total_cycles += 44;
            44
        } else {
            0
        }
    }

    /// Evaluate 4-bit M68000 condition code `cc` (`0..=15`).
    #[inline]
    pub fn eval_cond(&self, cc: u16) -> bool {
        let c = self.flag(FLAG_C);
        let v = self.flag(FLAG_V);
        let z = self.flag(FLAG_Z);
        let n = self.flag(FLAG_N);
        match cc & 0xF {
            0x0 => true,           // T
            0x1 => false,          // F
            0x2 => !c && !z,       // HI
            0x3 => c || z,         // LS
            0x4 => !c,             // CC
            0x5 => c,              // CS
            0x6 => !z,             // NE
            0x7 => z,              // EQ
            0x8 => !v,             // VC
            0x9 => v,              // VS
            0xA => !n,             // PL
            0xB => n,              // MI
            0xC => n == v,         // GE
            0xD => n != v,         // LT
            0xE => !z && (n == v), // GT
            0xF => z || (n != v),  // LE
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(crate) fn fetch_pc_u16(&mut self, bus: &mut impl Bus68k) -> u16 {
        let w = bus.fetch_u16(self.pc & 0x00FF_FFFF);
        self.pc = self.pc.wrapping_add(2);
        w
    }

    #[inline]
    pub(crate) fn fetch_pc_u32(&mut self, bus: &mut impl Bus68k) -> u32 {
        let hi = self.fetch_pc_u16(bus) as u32;
        let lo = self.fetch_pc_u16(bus) as u32;
        (hi << 16) | lo
    }

    #[inline]
    pub(crate) fn push_u16(&mut self, bus: &mut impl Bus68k, val: u16) {
        self.a[7] = self.a[7].wrapping_sub(2);
        bus.write_u16(self.a[7] & 0x00FF_FFFF, val);
    }

    #[inline]
    pub(crate) fn push_u32(&mut self, bus: &mut impl Bus68k, val: u32) {
        self.a[7] = self.a[7].wrapping_sub(4);
        bus.write_u32(self.a[7] & 0x00FF_FFFF, val);
    }

    #[inline]
    pub(crate) fn pop_u16(&mut self, bus: &mut impl Bus68k) -> u16 {
        let val = bus.read_u16(self.a[7] & 0x00FF_FFFF);
        self.a[7] = self.a[7].wrapping_add(2);
        val
    }

    #[inline]
    pub(crate) fn pop_u32(&mut self, bus: &mut impl Bus68k) -> u32 {
        let val = bus.read_u32(self.a[7] & 0x00FF_FFFF);
        self.a[7] = self.a[7].wrapping_add(4);
        val
    }

    /// Enter an M68000 exception vector (`0..=255`).
    pub fn take_exception(&mut self, bus: &mut impl Bus68k, vector: u32, new_ipl: Option<u8>) {
        let old_sr = self.sr;
        let mut next_sr = (old_sr | FLAG_S) & !FLAG_T;
        if let Some(lvl) = new_ipl {
            next_sr = (next_sr & !0x0700) | (((lvl & 7) as u16) << 8);
        }
        self.set_sr(next_sr);
        self.push_u32(bus, self.pc);
        self.push_u16(bus, old_sr);
        self.pc = bus.read_u32((vector * 4) & 0x00FF_FFFF);
    }

    /// Clocks an interrupt that starts now takes to reach its handler.
    ///
    /// The acknowledge cycle begins ten clocks in. With VPA it lasts until
    /// the E clock, a tenth of the processor's, has gone round, and needs
    /// three clocks of notice to catch the next turn. MAME 0.289 counts the
    /// same.
    fn interrupt_clocks<B: Bus68k>(&self, _bus: &B) -> u32 {
        if !B::AUTOVECTORS_WAIT_FOR_E {
            return 44;
        }
        let phase = (self.total_cycles % 10) as u32;
        let wait = if phase < 7 { 10 - phase } else { 20 - phase };
        44 + wait + 1
    }

    /// Tell the processor that an interrupt line has just risen, `left`
    /// clocks before the current instruction ends. If that instruction has
    /// already settled what follows it, the interrupt waits for one more.
    /// Boards which do not call this get it at the next instruction.
    pub fn interrupt_requested(&mut self, left: u32) {
        let (op, clocks) = self.last;
        self.late = !self.stopped && left < decision::after_decision(op, clocks);
    }

    fn check_interrupts(&mut self, bus: &mut impl Bus68k) -> Option<u32> {
        if std::mem::take(&mut self.late) {
            return None;
        }
        let mask = ((self.sr >> 8) & 7) as u8;
        if self.nmi_latched {
            self.nmi_latched = false;
            self.stopped = false;
            let clocks = self.interrupt_clocks(bus);
            bus.acknowledge_interrupt(7);
            self.take_exception(bus, 24 + 7, Some(7));
            self.last = (decision::TRAP, clocks);
            return Some(clocks);
        }
        let live_ipl = bus.current_ipl().unwrap_or(self.pending_ipl);
        if live_ipl > 0 && live_ipl > mask {
            let lvl = live_ipl;
            self.stopped = false;
            let clocks = self.interrupt_clocks(bus);
            bus.acknowledge_interrupt(lvl);
            self.take_exception(bus, 24 + (lvl as u32), Some(lvl));
            self.last = (decision::TRAP, clocks);
            return Some(clocks);
        }
        None
    }

    /// Execute one MC68000 instruction (or interrupt/idle cycle) and return clock cycles used.
    #[inline]
    pub fn step(&mut self, bus: &mut impl Bus68k) -> u32 {
        debug_assert!(self.is_settled());
        if self.halted {
            self.total_cycles += 4;
            return 4;
        }
        if let Some(irq_cycles) = self.check_interrupts(bus) {
            self.total_cycles += irq_cycles as u64;
            return irq_cycles;
        }

        if self.stopped {
            self.total_cycles += 4;
            return 4;
        }

        let cycles = self.execute_aligned(bus);
        self.total_cycles += cycles as u64;
        cycles
    }

    /// Execute instructions until at least `budget` cycles have elapsed.
    pub fn run_cycles(&mut self, bus: &mut impl Bus68k, budget: i32) -> i32 {
        let mut spent = 0i32;
        while spent < budget {
            spent += self.step(bus) as i32;
        }
        spent
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        debug_assert!(self.is_settled());
        for &r in &self.d {
            out.extend_from_slice(&r.to_le_bytes());
        }
        for &r in &self.a {
            out.extend_from_slice(&r.to_le_bytes());
        }
        out.extend_from_slice(&self.usp.to_le_bytes());
        out.extend_from_slice(&self.ssp.to_le_bytes());
        out.extend_from_slice(&self.pc.to_le_bytes());
        out.extend_from_slice(&self.sr.to_le_bytes());
        out.push(
            u8::from(self.stopped) | (u8::from(self.halted) << 1) | (u8::from(self.late) << 2),
        );
        out.push(self.pending_ipl);
        out.push(self.prev_ipl);
        out.push(u8::from(self.nmi_latched));
        out.extend_from_slice(&self.total_cycles.to_le_bytes());
    }

    pub fn load_state(&mut self, cursor: &mut &[u8]) -> Result<(), &'static str> {
        const NEEDED: usize = 8 * 4 + 8 * 4 + 4 + 4 + 4 + 2 + 4 + 8;
        if cursor.len() < NEEDED {
            return Err("truncated M68k save state");
        }
        let mut take_u32 = || {
            let v = u32::from_le_bytes([cursor[0], cursor[1], cursor[2], cursor[3]]);
            *cursor = &cursor[4..];
            v
        };
        for r in &mut self.d {
            *r = take_u32();
        }
        for r in &mut self.a {
            *r = take_u32();
        }
        self.usp = take_u32();
        self.ssp = take_u32();
        self.pc = take_u32();
        self.sr = u16::from_le_bytes([cursor[0], cursor[1]]);
        *cursor = &cursor[2..];
        if cursor[0] > 7 || cursor[1] > 7 || cursor[2] > 7 || cursor[3] > 1 {
            return Err("invalid M68k interrupt state");
        }
        self.wait = Default::default();
        self.stopped = cursor[0] & 1 != 0;
        self.halted = cursor[0] & 2 != 0;
        self.late = cursor[0] & 4 != 0;
        self.last = (0, 0);
        self.pending_ipl = cursor[1];
        self.prev_ipl = cursor[2];
        self.nmi_latched = cursor[3] != 0;
        *cursor = &cursor[4..];
        self.total_cycles = u64::from_le_bytes([
            cursor[0], cursor[1], cursor[2], cursor[3], cursor[4], cursor[5], cursor[6], cursor[7],
        ]);
        *cursor = &cursor[8..];
        Ok(())
    }
}
