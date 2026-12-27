//! The Air Gallet / Sailor Moon, Hotdog Storm and Metamoqester sound boards.
//! Wiring and clock reference: MAME src/mame/atlus/cave.cpp.

use super::{Arc, Board, CoreError, Oki, Reader, invalid, yamaha::Yamaha};
use rmame_core::{AUDIO_SAMPLE_RATE, crc32_ieee};
use rmame_z80::{BusZ80, Z80};
use std::collections::VecDeque;

const FIFO_SIZE: usize = 32;
type Samples = [Arc<[u8]>; 2];

#[derive(Clone)]
pub(super) struct SoundCpu {
    cpu: Z80,
    // Executed clocks in excess of the previous sample boundary, in
    // 1/AUDIO_SAMPLE_RATE units of a T-state.
    phase: u64,
    bus: Bus,
    wait: bool,
}

#[derive(Clone)]
struct Bus {
    board: Board,
    program: Arc<[u8]>,
    samples: Samples,
    bank: u8,
    ram: [u8; 0x2000],
    command: u16,
    pending: bool,
    replies: VecDeque<u8>,
    fm: Yamaha,
    oki: [Oki; 2],
}

impl Bus {
    fn bank_mask(&self) -> u8 {
        if self.board == Board::Agallet { 31 } else { 15 }
    }

    fn oki_mask(&self) -> u8 {
        match self.board {
            Board::Agallet => 15,
            Board::Metmqstr => 7,
            _ => 3,
        }
    }

    fn set_halves(&mut self, chip: usize, data: u8) {
        self.oki[chip].set_halves(data, self.oki_mask(), self.samples[chip].len());
    }

    fn ram_index(&self, addr: u16) -> Option<usize> {
        // Air Gallet decodes A13 as a mirror. The other two boards
        // expose the same amount of RAM only at the top of the bus.
        let base = if self.board == Board::Agallet {
            0xc000
        } else {
            0xe000
        };
        (addr >= base).then_some(usize::from(addr & 0x1fff))
    }

    fn mix(&mut self) -> i32 {
        let (fm_gain, oki_clock, oki_gain) = match self.board {
            Board::Agallet => (3, 2_112_000, 10),
            Board::Metmqstr => (6, 2_000_000, 5),
            _ => (8, 2_000_000, 10),
        };
        let mut mix = self.oki[0].sample(&self.samples[0], false, oki_clock);
        if self.board != Board::Hotdogst {
            mix += self.oki[1].sample(&self.samples[1], false, oki_clock);
        }
        self.fm.sample(fm_gain) + mix * oki_gain / 10
    }
}

impl BusZ80 for Bus {
    fn read_mem(&mut self, addr: u16) -> u8 {
        let i = match addr {
            0..=0x3fff => usize::from(addr),
            0x4000..=0x7fff => usize::from(self.bank) * 0x4000 + usize::from(addr & 0x3fff),
            _ => return self.ram_index(addr).map_or(0xff, |i| self.ram[i]),
        };
        self.program.get(i).copied().unwrap_or(0xff)
    }

    fn write_mem(&mut self, addr: u16, data: u8) {
        if let Some(i) = self.ram_index(addr) {
            self.ram[i] = data;
        }
    }

    fn read_io(&mut self, port: u16) -> u8 {
        match port as u8 {
            0x20 if self.board != Board::Hotdogst => 0,
            0x30 | 0x40 => {
                // Either byte read acknowledges the NMI line; the other
                // byte remains readable until the next main CPU write.
                self.pending = false;
                self.command.to_le_bytes()[usize::from(port as u8 == 0x40)]
            }
            0x50 | 0x51 => self.fm.read(port as u8),
            0x60 if self.board != Board::Metmqstr => self.oki[0].status(),
            0x80 if self.board == Board::Agallet => self.oki[1].status(),
            _ => 0xff,
        }
    }

    fn write_io(&mut self, port: u16, data: u8) {
        match port as u8 {
            0 => self.bank = data & self.bank_mask(),
            0x10 if self.board == Board::Agallet && self.replies.len() < FIFO_SIZE => {
                self.replies.push_back(data);
            }
            0x50 | 0x51 => self.fm.write(port as u8, data),
            0x60 => self.oki[0].command(data, &self.samples[0], false),
            0x70 => self.set_halves(0, data),
            0x80 if self.board != Board::Hotdogst => {
                self.oki[1].command(data, &self.samples[1], false)
            }
            0x90 if self.board == Board::Metmqstr => self.set_halves(1, data),
            0xc0 if self.board == Board::Agallet => self.set_halves(1, data),
            _ => {}
        }
    }
}

impl SoundCpu {
    pub(super) fn new(board: Board, program: Arc<[u8]>, samples: Samples) -> Self {
        let mut bus = Bus {
            board,
            program,
            samples,
            bank: 0,
            ram: [0; 0x2000],
            command: 0,
            pending: false,
            replies: VecDeque::with_capacity(FIFO_SIZE),
            fm: Yamaha::new(board == Board::Hotdogst),
            oki: Default::default(),
        };
        bus.set_halves(0, 0);
        bus.set_halves(1, 0);
        Self {
            cpu: Z80::new(),
            phase: 0,
            bus,
            wait: false,
        }
    }

    pub(super) fn reset(&mut self) {
        *self = Self::new(
            self.bus.board,
            self.bus.program.clone(),
            self.bus.samples.clone(),
        );
    }

    pub(super) fn command(&mut self, command: u16) {
        self.bus.command = command;
        if !self.bus.pending {
            self.cpu.trigger_nmi();
            self.bus.pending = true;
        }
        self.wait = true;
    }

    pub(super) fn take_wait_cycles(&mut self) -> u32 {
        // The main CPU yields 50 µs to allow the sound CPU to reply.
        u32::from(std::mem::take(&mut self.wait)) * 800
    }

    pub(super) fn flags(&self) -> u16 {
        u16::from(self.bus.replies.is_empty()) << 1
    }

    pub(super) fn response(&mut self) -> u16 {
        self.bus.replies.pop_front().unwrap_or(0xff).into()
    }

    pub(super) fn sample(&mut self) -> i32 {
        let divider = if self.bus.board == Board::Hotdogst {
            1
        } else {
            2
        };
        let clock = u64::from(4_000_000 * divider);
        while self.phase < clock {
            // Keep the half FM clock across odd-length 8 MHz instructions.
            let fractional = (self.cpu.total_cycles as u32) & (divider - 1);
            let cycles = self.cpu.step(&mut self.bus);
            let irq = self.bus.fm.tick((cycles + fractional) / divider);
            self.cpu.set_irq_line(irq);
            self.phase += u64::from(cycles) * u64::from(AUDIO_SAMPLE_RATE);
        }
        self.phase -= clock;
        self.bus.mix()
    }

    pub(super) fn save(&self, out: &mut Vec<u8>) {
        let start = out.len();
        let b = &self.bus;
        out.extend([b.oki_mask(), b.bank, b.pending as u8, self.wait as u8]);
        out.extend(b.command.to_le_bytes());
        out.extend(self.phase.to_le_bytes());
        out.push(b.replies.len() as u8);
        out.extend(b.replies.iter());
        self.cpu.save_state(out);
        out.extend_from_slice(&b.ram);
        b.fm.save(out);
        for chip in &b.oki {
            chip.save(out);
        }
        out.extend(crc32_ieee(&out[start..]).to_le_bytes());
    }

    /// Called only on a private copy. Program and sample ROMs stay shared.
    pub(super) fn load(&mut self, input: &mut Reader<'_>) -> Result<(), CoreError> {
        let start = input.0;
        let b = &mut self.bus;
        let [mask, bank, pending, wait] = input.bytes()?;
        b.command = u16::from_le_bytes(input.bytes()?);
        self.phase = u64::from_le_bytes(input.bytes()?);
        let count = usize::from(input.byte()?);
        if mask != b.oki_mask()
            || bank > b.bank_mask()
            || pending > 1
            || wait > 1
            || count > FIFO_SIZE
            || (count != 0 && b.board != Board::Agallet)
            || self.phase > 0x40000 * u64::from(AUDIO_SAMPLE_RATE)
        {
            return Err(invalid());
        }
        b.bank = bank;
        b.pending = pending != 0;
        self.wait = wait != 0;
        b.replies.clear();
        for _ in 0..count {
            b.replies.push_back(input.byte()?);
        }
        self.cpu.load_state(&mut input.0).map_err(|_| invalid())?;
        if self.cpu.im > 2
            || self.cpu.irq_vector != 0xff
            || (self.cpu.nmi_pending && !b.pending)
            || self.cpu.total_cycles > i64::MAX as u64
        {
            return Err(invalid());
        }
        b.ram = input.bytes()?;
        b.fm.load(input)?;
        for i in 0..2 {
            let length = b.samples[i].len();
            b.oki[i] = Oki::load(input, length)?;
            if !b.oki[i].valid_halves(mask, length) {
                return Err(invalid());
            }
        }
        let expected = crc32_ieee(&start[..start.len() - input.0.len()]);
        if input.u32()? != expected {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_banks_ram_mirror_and_clock_accounting() {
        for board in [Board::Agallet, Board::Metmqstr, Board::Hotdogst] {
            let mut rom = vec![0; 0x80000];
            rom[0] = 0x76; // HALT
            for bank in 0..32 {
                rom[bank * 0x4000 + 7] = bank as u8;
            }
            let mut sound = SoundCpu::new(board, rom.into(), Default::default());
            let b = &mut sound.bus;
            b.write_io(0xab00, 0xff);
            assert_eq!(b.read_mem(7), 0);
            assert_eq!(
                b.read_mem(0x4007),
                if board == Board::Agallet { 31 } else { 15 }
            );
            b.write_mem(0xe043, 7);
            assert_eq!(b.read_mem(0xe043), 7);
            assert_eq!(
                b.read_mem(0xc043),
                if board == Board::Agallet { 7 } else { 0xff }
            );
            for _ in 0..48 {
                sound.sample();
            }
            assert_eq!(
                sound.cpu.total_cycles,
                if board == Board::Hotdogst { 4000 } else { 8000 }
            );
        }
    }

    #[test]
    fn oki_low_and_high_banks_route_to_each_board() {
        for board in [Board::Agallet, Board::Metmqstr, Board::Hotdogst] {
            let mut sample = vec![0; 0x80000];
            // Header in lower window bank 1, data in upper window bank 2.
            sample[0x20000..0x20006].copy_from_slice(&[2, 0, 0, 2, 0, 7]);
            sample[0x40000] = 0x77;
            let mut sound = SoundCpu::new(
                board,
                Arc::from([0x76]),
                [sample.clone().into(), sample.into()],
            );
            let b = &mut sound.bus;
            b.write_io(0x70, 0x21);
            b.write_io(if board == Board::Metmqstr { 0x90 } else { 0xc0 }, 0x21);
            for port in [0x60, 0x80] {
                b.write_io(port, 0x80);
                b.write_io(port, 0x10);
            }
            assert_eq!(b.oki[0].status(), 0xf1);
            assert_eq!(
                b.oki[1].status(),
                if board == Board::Hotdogst { 0xf0 } else { 0xf1 }
            );
            assert_eq!(
                b.read_io(0x60),
                if board == Board::Metmqstr { 0xff } else { 0xf1 }
            );
            assert!((0..4).any(|_| sound.sample() > 0));
            let mut state = Vec::new();
            sound.save(&mut state);
            let expected = std::array::from_fn::<_, 128, _>(|_| sound.sample());
            sound.reset();
            sound.load(&mut Reader(&state)).unwrap();
            assert_eq!(std::array::from_fn(|_| sound.sample()), expected);
        }
    }
}
