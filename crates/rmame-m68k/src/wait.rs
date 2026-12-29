//! Fast-forwarding through loops that only wait for an interrupt.
//!
//! Most games finish their work early in a frame and then test a flag in RAM
//! until the vertical blank handler sets it. One pass that leaves every
//! register as it was, writes nothing and reads only [`Bus68k::steady`]
//! memory repeats exactly until an interrupt arrives. The clocks of those
//! passes are owed and paid all at once, so the processor is in the same
//! state, on the same clock, as if each instruction had run.
use super::{Bus68k, M68k};

/// Longest backward jump and longest pass considered, in bytes and instructions.
const SPAN: u32 = 64;
const STEPS: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Registers {
    d: [u32; 8],
    a: [u32; 8],
    usp: u32,
    ssp: u32,
    pc: u32,
    pub(super) sr: u16,
    stopped: bool,
    halted: bool,
}

#[derive(Debug, Clone, Default)]
enum State {
    #[default]
    Running,
    /// Watching one pass from its first instruction.
    Proving {
        start: Registers,
        clocks: u32,
        steps: u32,
        retried: bool,
    },
    /// Each pass takes `clocks`. `owed` is negative after an overshoot.
    Waiting { clocks: u32, owed: i64 },
}

#[derive(Debug, Clone, Default)]
pub(super) struct Wait {
    state: State,
    /// Loops which turned out to do some work, forgotten at each `settle`.
    busy: [u32; 8],
}

struct Watched<'a, B> {
    bus: &'a mut B,
    quiet: bool,
}

impl<B: Bus68k> Bus68k for Watched<'_, B> {
    const AUTOVECTORS_WAIT_FOR_E: bool = B::AUTOVECTORS_WAIT_FOR_E;

    fn read_u8(&mut self, addr: u32) -> u8 {
        self.quiet &= self.bus.steady(addr);
        self.bus.read_u8(addr)
    }
    fn read_u16(&mut self, addr: u32) -> u16 {
        self.quiet &= self.bus.steady(addr);
        self.bus.read_u16(addr)
    }
    fn read_u32(&mut self, addr: u32) -> u32 {
        self.quiet &= self.bus.steady(addr) && self.bus.steady(addr.wrapping_add(2));
        self.bus.read_u32(addr)
    }
    fn write_u8(&mut self, addr: u32, val: u8) {
        self.quiet = false;
        self.bus.write_u8(addr, val);
    }
    fn write_u16(&mut self, addr: u32, val: u16) {
        self.quiet = false;
        self.bus.write_u16(addr, val);
    }
    fn write_u32(&mut self, addr: u32, val: u32) {
        self.quiet = false;
        self.bus.write_u32(addr, val);
    }
    fn fetch_u16(&mut self, addr: u32) -> u16 {
        self.bus.fetch_u16(addr)
    }
    fn fetch_u32(&mut self, addr: u32) -> u32 {
        self.bus.fetch_u32(addr)
    }
    fn reset_peripherals(&mut self) {
        self.quiet = false;
        self.bus.reset_peripherals();
    }
    fn current_ipl(&self) -> Option<u8> {
        self.bus.current_ipl()
    }
    fn acknowledge_interrupt(&mut self, level: u8) {
        self.quiet = false;
        self.bus.acknowledge_interrupt(level);
    }
}

impl M68k {
    #[inline]
    pub(super) fn registers(&self) -> Registers {
        Registers {
            d: self.d,
            a: self.a,
            usp: self.usp,
            ssp: self.ssp,
            pc: self.pc,
            sr: self.sr,
            stopped: self.stopped,
            halted: self.halted,
        }
    }

    pub(super) fn set_registers(&mut self, r: &Registers) {
        self.d = r.d;
        self.a = r.a;
        self.usp = r.usp;
        self.ssp = r.ssp;
        self.pc = r.pc;
        self.sr = r.sr;
        self.stopped = r.stopped;
        self.halted = r.halted;
    }

    fn interrupt_due(&self, bus: &impl Bus68k) -> bool {
        let level = bus.current_ipl().unwrap_or(self.pending_ipl);
        self.nmi_latched || u16::from(level) > (self.sr >> 8) & 7
    }

    /// Clocks granted by [`run`](Self::run) which no instruction has used yet.
    pub fn owed(&self) -> u32 {
        match self.wait.state {
            State::Waiting { owed, .. } => owed.max(0) as u32,
            _ => 0,
        }
    }

    /// Run whole instructions for `clocks`. An instruction which passes the
    /// end is paid for through `debt` by the next call.
    ///
    /// Devices may raise interrupts between calls. Before they change
    /// steady memory, read a clock kept by the bus or save the processor,
    /// call [`settle`](Self::settle).
    pub fn run<B: Bus68k>(&mut self, bus: &mut B, debt: &mut u32, clocks: u32) {
        if let State::Waiting { owed, .. } = self.wait.state {
            let total = owed + i64::from(clocks);
            if !self.interrupt_due(bus) && bus.may_wait(total.max(0) as u32) {
                if let State::Waiting { owed, .. } = &mut self.wait.state {
                    *owed = total;
                }
                return;
            }
            self.pay(bus, debt);
        }
        while *debt < clocks {
            bus.instruction_at(*debt);
            if matches!(self.wait.state, State::Proving { .. }) && !self.interrupt_due(bus) {
                if let Some(pass) = self.prove(bus, debt) {
                    self.wait.state = State::Running;
                    // A timer may have gone off during the pass, or may do so
                    // in the rest of this call.
                    let rest = clocks.saturating_sub(*debt);
                    if !self.interrupt_due(bus) && bus.may_wait(rest) {
                        self.wait.state = State::Waiting {
                            clocks: pass,
                            owed: i64::from(clocks) - i64::from(*debt),
                        };
                        *debt = 0;
                        return;
                    }
                }
                continue;
            }
            self.wait.state = State::Running;
            let from = self.pc;
            let spent = self.step(bus);
            *debt += spent + bus.instruction_done(spent);
            if from.wrapping_sub(self.pc) <= SPAN
                && !self.wait.busy.contains(&self.pc)
                && bus.steady(self.pc)
            {
                self.wait.state = State::Proving {
                    start: self.registers(),
                    clocks: 0,
                    steps: 0,
                    retried: false,
                };
            }
        }
        *debt -= clocks;
    }

    /// Run one instruction of a pass. Returns its length once proven.
    fn prove<B: Bus68k>(&mut self, bus: &mut B, debt: &mut u32) -> Option<u32> {
        let mut watched = Watched { bus, quiet: true };
        let mut spent = self.step(&mut watched);
        let quiet = watched.quiet;
        spent += bus.instruction_done(spent);
        *debt += spent;
        let now = self.registers();
        let State::Proving {
            start,
            clocks,
            steps,
            retried,
        } = &mut self.wait.state
        else {
            return None;
        };
        *clocks += spent;
        *steps += 1;
        let looped = now.pc == start.pc;
        if quiet && now == *start {
            return Some(*clocks);
        }
        if !quiet || *steps == STEPS || (looped && *retried) {
            let pc = start.pc;
            self.wait.busy[(pc >> 1) as usize & 7] = pc;
            self.wait.state = State::Running;
        } else if looped {
            // The first pass may load the registers the later ones reuse.
            (*start, *clocks, *steps, *retried) = (now, 0, 0, true);
        }
        None
    }

    fn pay<B: Bus68k>(&mut self, bus: &mut B, debt: &mut u32) {
        let State::Waiting { clocks, mut owed } = std::mem::take(&mut self.wait.state) else {
            return;
        };
        let passes = owed.max(0) / i64::from(clocks) * i64::from(clocks);
        self.total_cycles += passes as u64;
        bus.instruction_done(passes as u32);
        owed -= passes;
        while owed > 0 {
            // No interrupt was due when these clocks were granted.
            bus.instruction_at(0);
            let spent = if self.stopped || self.halted {
                4
            } else {
                self.execute_aligned(bus)
            };
            self.total_cycles += u64::from(spent);
            owed -= i64::from(spent + bus.instruction_done(spent));
        }
        *debt = -owed as u32;
    }

    /// Bring the processor up to date with the clocks it was granted.
    pub fn settle<B: Bus68k>(&mut self, bus: &mut B, debt: &mut u32) {
        self.pay(bus, debt);
        self.wait = Wait::default();
    }

    pub(super) fn is_settled(&self) -> bool {
        !matches!(self.wait.state, State::Waiting { .. })
    }
}
