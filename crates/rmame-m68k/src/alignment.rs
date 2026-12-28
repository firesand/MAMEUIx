//! The original 68000 aborts an odd word/long access before the peripheral
//! sees it. Record the first fault and suppress any remaining bus activity
//! from that instruction, including the write part of read-modify-write.
use super::{Bus68k, FLAG_S, FLAG_T, M68k};

pub(super) struct AddressError {
    address: u32,
    read: bool,
    fetch: bool,
    next_pc: u32,
}

struct Aligned<'a, B> {
    bus: &'a mut B,
    next_pc: u32,
    fault: Option<AddressError>,
}

impl<B> Aligned<'_, B> {
    #[inline]
    fn aligned(&mut self, address: u32, read: bool, fetch: bool) -> bool {
        if self.fault.is_some() {
            return false;
        }
        if address & 1 != 0 {
            self.fault = Some(AddressError {
                address,
                read,
                fetch,
                next_pc: self.next_pc,
            });
            return false;
        }
        true
    }
}

impl<B: Bus68k> Bus68k for Aligned<'_, B> {
    #[inline]
    fn fetch_u16(&mut self, addr: u32) -> u16 {
        if !self.aligned(addr, true, true) {
            return 0;
        }
        self.next_pc = self.next_pc.wrapping_add(2);
        self.bus.fetch_u16(addr)
    }

    #[inline]
    fn read_u8(&mut self, addr: u32) -> u8 {
        if self.fault.is_some() {
            0
        } else {
            self.bus.read_u8(addr)
        }
    }

    #[inline]
    fn read_u16(&mut self, addr: u32) -> u16 {
        if self.aligned(addr, true, false) {
            self.bus.read_u16(addr)
        } else {
            0
        }
    }

    #[inline]
    fn read_u32(&mut self, addr: u32) -> u32 {
        if self.aligned(addr, true, false) {
            self.bus.read_u32(addr)
        } else {
            0
        }
    }

    #[inline]
    fn write_u8(&mut self, addr: u32, value: u8) {
        if self.fault.is_none() {
            self.bus.write_u8(addr, value);
        }
    }

    #[inline]
    fn write_u16(&mut self, addr: u32, value: u16) {
        if self.aligned(addr, false, false) {
            self.bus.write_u16(addr, value);
        }
    }

    #[inline]
    fn write_u32(&mut self, addr: u32, value: u32) {
        if self.aligned(addr, false, false) {
            self.bus.write_u32(addr, value);
        }
    }

    fn reset_peripherals(&mut self) {
        if self.fault.is_none() {
            self.bus.reset_peripherals();
        }
    }
}

impl M68k {
    pub(super) fn execute_aligned(&mut self, bus: &mut impl Bus68k) -> u32 {
        let op_pc = self.pc;
        if op_pc & 1 != 0 {
            let err = AddressError {
                address: op_pc,
                next_pc: op_pc,
                read: true,
                fetch: true,
            };
            return self.address_error(bus, 0, err);
        }
        let opcode = self.fetch_pc_u16(bus);
        let before = self.registers();
        let mut checked = Aligned {
            bus,
            next_pc: self.pc,
            fault: None,
        };
        let mut cycles = self.exec_opcode(&mut checked, opcode, op_pc);
        if let Some(fault) = checked.fault {
            self.set_registers(&before);
            return self.address_error(bus, opcode, fault);
        }
        if before.sr & FLAG_T != 0 && !self.stopped {
            self.take_exception(bus, 9, None);
            cycles += 34;
        }
        self.last = (opcode, cycles);
        cycles
    }

    // MC68000 User's Manual sections 6.3.9–10, 14-byte group 0 stack frame.
    #[cold]
    fn address_error(&mut self, bus: &mut impl Bus68k, opcode: u16, err: AddressError) -> u32 {
        let old_sr = self.sr;
        let fc = if self.is_supervisor() { 4 } else { 0 } | if err.fetch { 2 } else { 1 };
        let info = (opcode & 0xffe0) | (u16::from(err.read) << 4) | fc;
        self.set_sr((old_sr | FLAG_S) & !FLAG_T);
        if self.a[7] & 1 != 0 {
            // A second address fault during group 0 exception processing
            // halts the processor until RESET, even in the presence of IRQs.
            self.halted = true;
            return 50;
        }
        self.push_u32(bus, err.next_pc);
        self.push_u16(bus, old_sr);
        self.push_u16(bus, opcode);
        self.push_u32(bus, err.address);
        self.push_u16(bus, info);
        self.pc = bus.read_u32(3 * 4);
        self.halted = self.pc & 1 != 0;
        50
    }
}
