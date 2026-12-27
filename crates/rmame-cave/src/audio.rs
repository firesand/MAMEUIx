//! 68000 sound devices and Z80 daughterboards. The boards mix to one speaker,
//! duplicated at the machine's stereo output. Muting the host must leave the
//! sound CPU, YMZ interrupts and OKI busy flags running.

mod oki;
#[cfg(test)]
mod tests;
mod yamaha;
mod ymz;
mod z80;

use crate::{Board, machine};
use oki::Oki;
use rmame_core::{CoreError, LoadedRomSet};
use std::sync::Arc;
use ymz::Ymz;
use z80::SoundCpu;

// Keep the board's summed speaker gain until the last conversion to signed
// 16-bit PCM. Simultaneous voices can exceed full scale, even when each DAC
// is within range. Preserve unity gain below 7/8 scale and use the remaining
// eighth for a smooth, monotone approach to the limit. For excess x and
// headroom h, h*x/(h+x) has unit slope at the knee and stays strictly below h.
// This is a host output policy. No gain history enters the emulated chips.
fn speaker_sample(mix: i32) -> i16 {
    const KNEE: i32 = 0x7000;
    const HEADROOM: i64 = (i16::MAX as i32 - KNEE) as i64;
    if (-KNEE..=KNEE).contains(&mix) {
        return mix as i16;
    }
    let excess = i64::from(mix).abs() - i64::from(KNEE);
    let tail = HEADROOM * excess / (HEADROOM + excess);
    (mix.signum() * (KNEE + tail as i32)) as i16
}

#[derive(Clone)]
enum Chips {
    Ymz(Box<Ymz>, Arc<[u8]>),
    Okis([Oki; 2], [Arc<[u8]>; 2]),
    Cpu(Box<SoundCpu>),
}

#[derive(Clone)]
pub(crate) struct Audio {
    board: Board,
    chips: Chips,
}

impl std::fmt::Debug for Audio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Audio")
            .field("board", &self.board)
            .finish_non_exhaustive()
    }
}

impl Audio {
    pub fn new(board: Board, roms: &mut LoadedRomSet) -> Self {
        let mut take = |name| Arc::from(roms.take_region(name).unwrap_or_default());
        let chips = match board {
            b if b == Board::Donpachi || b.namco() || b == Board::Ppsatan => {
                let samples = [take("oki1"), take("oki2")];
                Chips::Okis(Self::init_okis(b, &samples), samples)
            }
            b if b.z80() => Chips::Cpu(Box::new(SoundCpu::new(
                board,
                take("audiocpu"),
                [take("oki1"), take("oki2")],
            ))),
            _ => Chips::Ymz(Box::default(), take("ymz")),
        };
        Self { board, chips }
    }

    fn init_okis(board: Board, roms: &[Arc<[u8]>; 2]) -> [Oki; 2] {
        let mut chips: [Oki; 2] = Default::default();
        if board != Board::Donpachi {
            for (chip, samples) in chips.iter_mut().zip(roms) {
                chip.set_halves(0x10, 3, samples.len());
            }
        }
        chips
    }

    pub fn command(&mut self, command: u16) {
        if let Chips::Cpu(cpu) = &mut self.chips {
            cpu.command(command);
        }
    }

    pub fn take_wait_cycles(&mut self) -> u32 {
        match &mut self.chips {
            Chips::Cpu(cpu) => cpu.take_wait_cycles(),
            _ => 0,
        }
    }

    pub fn flags(&self) -> u16 {
        match &self.chips {
            Chips::Cpu(cpu) => cpu.flags(),
            _ => 0xffff,
        }
    }

    pub fn response(&mut self) -> u16 {
        match &mut self.chips {
            Chips::Cpu(cpu) => cpu.response(),
            _ => 0xffff,
        }
    }

    pub fn reset(&mut self) {
        match &mut self.chips {
            Chips::Ymz(chip, _) => **chip = Ymz::default(),
            Chips::Okis(chips, roms) => *chips = Self::init_okis(self.board, roms),
            Chips::Cpu(cpu) => cpu.reset(),
        }
    }

    fn ymz_port(&self) -> u32 {
        match self.board {
            Board::Guwange => 0x800001,
            b if b.takumi() => 0x240001,
            _ => 0x300001,
        }
    }

    fn oki_port(board: Board, addr: u32) -> Option<usize> {
        match (board, addr) {
            (Board::Ppsatan, 0x300001) => Some(0),
            (b, 0x800001) if b.namco() => Some(0),
            (Board::Cellage | Board::Jumbogod, 0x900001) => Some(1),
            (Board::Donpachi, 0xb00001 | 0xb00003) => Some(0),
            (Board::Donpachi, 0xb00011 | 0xb00013) => Some(1),
            _ => None,
        }
    }

    pub fn read(&mut self, addr: u32) -> u8 {
        let port = self.ymz_port();
        match &mut self.chips {
            Chips::Ymz(_, _) if self.board.takumi() => 0xff,
            Chips::Ymz(chip, rom) if addr == port => chip.read_rom(rom),
            Chips::Ymz(chip, _) if addr == port + 2 => chip.status(),
            Chips::Okis(chips, _) => {
                Self::oki_port(self.board, addr).map_or(0xff, |i| chips[i].status())
            }
            _ => 0xff,
        }
    }

    pub fn write(&mut self, addr: u32, data: u8) {
        let port = self.ymz_port();
        match &mut self.chips {
            Chips::Ymz(chip, _) if addr == port => chip.select(data),
            Chips::Ymz(chip, rom) if addr == port + 2 => chip.write(data, rom),
            Chips::Okis(chips, roms) => match (self.board, addr) {
                (Board::Ppsatan, 0x200000) => {
                    // Bit 15 of the shared output latch selects a 256 KiB bank.
                    let bank = if data & 0x80 == 0 { 0x10 } else { 0x32 };
                    chips[0].set_halves(bank, 3, roms[0].len());
                }
                (Board::Donpachi, 0xb00021..=0xb0002f) if addr & 1 != 0 => {
                    let index = ((addr - 0xb00021) / 2) as usize;
                    chips[index / 4].bank(index % 4, data, roms[index / 4].len());
                }
                _ => {
                    if let Some(i) = Self::oki_port(self.board, addr) {
                        let paged = self.board == Board::Donpachi && i == 1;
                        chips[i].command(data, &roms[i], paged);
                    }
                }
            },
            _ => {}
        }
    }

    pub fn irq(&self) -> bool {
        matches!(&self.chips, Chips::Ymz(chip, _) if chip.irq())
    }

    pub fn sample(&mut self) -> (i16, i16) {
        let mixed = match &mut self.chips {
            Chips::Ymz(chip, rom) => chip.sample(rom, self.board),
            Chips::Cpu(cpu) => cpu.sample(),
            Chips::Okis(chips, roms) if self.board == Board::Ppsatan => {
                2 * chips[0].sample(&roms[0], false, 1_056_000)
            }
            Chips::Okis(chips, roms) if self.board.namco() => {
                let clock = match self.board {
                    Board::Tekkencw | Board::Tekkenbs | Board::Tjumpman => 1_000_000,
                    _ => 1_055_000,
                };
                let mut mix = chips[0].sample(&roms[0], false, clock);
                if matches!(self.board, Board::Cellage | Board::Jumbogod) {
                    mix += chips[1].sample(&roms[1], false, clock);
                }
                mix
            }
            Chips::Okis(chips, roms) => {
                // DonPachi's 4.22 MHz oscillator is divided by four and two.
                let first = chips[0].sample(&roms[0], false, 1_055_000);
                let second = chips[1].sample(&roms[1], true, 2_110_000);
                first * 8 / 5 + second
            }
        };
        let mono = speaker_sample(mixed);
        (mono, mono)
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        match &self.chips {
            Chips::Cpu(cpu) => {
                out.extend_from_slice(b"CZ81");
                cpu.save(out);
            }
            Chips::Ymz(chip, _) => {
                out.extend_from_slice(b"YMZ1");
                chip.save(out);
            }
            Chips::Okis(chips, _) => {
                out.extend_from_slice(b"OKI1");
                for chip in chips {
                    chip.save(out);
                }
            }
        }
    }

    /// Decode into a separate state, so errors leave both the live chips and
    /// the caller's input cursor untouched. ROMs are never part of the save.
    pub fn load(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        let mut input = Reader(data);
        let tag = input.bytes::<4>()?;
        self.chips = match &self.chips {
            Chips::Cpu(cpu) if tag == *b"CZ81" => {
                let mut next = cpu.clone();
                next.load(&mut input)?;
                Chips::Cpu(next)
            }
            Chips::Ymz(_, rom) if tag == *b"YMZ1" => {
                Chips::Ymz(Box::new(Ymz::load(&mut input, self.board)?), rom.clone())
            }
            Chips::Okis(_, roms) if tag == *b"OKI1" => {
                let chips = [
                    Oki::load(&mut input, roms[0].len())?,
                    Oki::load(&mut input, roms[1].len())?,
                ];
                if self.board != Board::Donpachi {
                    for (i, chip) in chips.iter().enumerate() {
                        let banked = self.board == Board::Ppsatan && i == 0;
                        if !chip.valid_flat(roms[i].len(), banked) {
                            return Err(invalid());
                        }
                    }
                }
                Chips::Okis(chips, roms.clone())
            }
            _ => return Err(invalid()),
        };
        *data = input.0;
        Ok(())
    }
}

fn invalid() -> CoreError {
    machine::invalid("invalid CAVE audio state")
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], CoreError> {
        machine::take(&mut self.0)
    }

    fn byte(&mut self) -> Result<u8, CoreError> {
        Ok(self.bytes::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, CoreError> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
}
