//! Yamaha YMZ280B. Each voice has a 24-bit byte-addressed program, but the
//! sequencer counts nibbles so the three formats can share the same loop logic.

use super::{Board, CoreError, Reader, invalid};
use rmame_core::AUDIO_SAMPLE_RATE;

const KEY: u8 = 0x80;
const LOOP: u8 = 0x10;

fn clock(board: Board) -> (u32, u32) {
    // The sequencer runs at clock / 384. Keep 16 MHz / 384 = 125000/3
    // exact on Gaia Crusaders and Thunder Heroes.
    match board {
        Board::Gaia => (125_000, 3 * AUDIO_SAMPLE_RATE * 256),
        _ => (44_100, AUDIO_SAMPLE_RATE * 256),
    }
}

fn rom_byte(rom: &[u8], pos: u32) -> u8 {
    // Only unconnected high address lines mirror. The 12 MiB sets have
    // three distinct chips on the 24-bit bus, with the last socket empty.
    let mask = rom.len().next_power_of_two() - 1;
    rom.get((pos & 0xff_ffff) as usize & mask)
        .copied()
        .unwrap_or(0xff)
}

#[derive(Clone, Copy, Debug)]
struct Predictor {
    signal: i16,
    step: u16,
}

impl Default for Predictor {
    fn default() -> Self {
        Self {
            signal: 0,
            step: 127,
        }
    }
}

impl Predictor {
    fn decode(&mut self, code: u8) -> i16 {
        const SCALE: [u32; 8] = [230, 230, 230, 230, 307, 409, 512, 614];
        let magnitude = code & 7;
        let delta = (2 * magnitude as i32 + 1) * self.step as i32 / 8;
        let value = self.signal as i32 + if code & 8 != 0 { -delta } else { delta };
        self.signal = value.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        self.step = ((self.step as u32 * SCALE[magnitude as usize]) >> 8).clamp(127, 24576) as u16;
        self.signal
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    regs: [u8; 16],
    active: bool,
    pos: u32,
    phase: u32,
    prev: i16,
    curr: i16,
    predictor: Predictor,
    checkpoint: Predictor,
}

impl Voice {
    fn address(&self, which: usize) -> u32 {
        let [hi, mid, lo] = [
            self.regs[4 + which],
            self.regs[8 + which],
            self.regs[12 + which],
        ];
        u32::from_be_bytes([0, hi, mid, lo]) * 2
    }

    fn mode(&self) -> u8 {
        (self.regs[1] >> 5) & 3
    }

    fn looping(&self) -> bool {
        self.regs[1] & LOOP != 0
    }

    fn start(&mut self, rom: &[u8]) {
        self.active = true;
        self.phase = 0;
        self.pos = self.address(0);
        self.predictor = Predictor::default();
        self.checkpoint = self.predictor;
        self.prev = 0;
        self.curr = self.decode(rom);
    }

    fn stop(&mut self) {
        self.active = false;
        self.prev = 0;
        self.curr = 0;
    }

    fn write(&mut self, index: usize, mut value: u8, enabled: bool, rom: &[u8]) {
        let old = self.regs[index];
        if index == 1 && value & 0x60 == 0 {
            // Reserved mode drops key-on without changing the selected decoder.
            value = (value & !KEY) | (old & 0x60);
        }
        self.regs[index] = value;
        if index == 1 && (old ^ value) & KEY != 0 {
            if value & KEY == 0 {
                self.stop();
            } else if enabled {
                self.start(rom);
            }
        }
    }

    fn decode(&mut self, rom: &[u8]) -> i16 {
        let offset = self.pos >> 1;
        let byte = rom_byte(rom, offset);
        match self.mode() {
            1 => {
                if self.pos == self.address(1) {
                    self.checkpoint = self.predictor;
                }
                let code = if self.pos & 1 == 0 {
                    byte >> 4
                } else {
                    byte & 15
                };
                self.predictor.decode(code)
            }
            2 => (byte as i8 as i16) << 8,
            3 => i16::from_le_bytes([byte, rom_byte(rom, offset + 1)]),
            _ => 0,
        }
    }

    /// Returns the unscaled mono contribution and an end-of-sample edge.
    fn render(&mut self, rom: &[u8], (rate, period): (u32, u32)) -> (i32, bool) {
        if !self.active && self.prev == 0 {
            return (0, false);
        }
        let sample = self.prev as i64
            + (self.curr as i64 - self.prev as i64) * self.phase as i64 / period as i64;
        let mode = self.mode();
        let mut pitch = self.regs[0] as u32;
        if mode != 1 {
            pitch |= (self.regs[1] as u32 & 1) << 8;
        }
        self.phase += rate * (pitch + 1);
        let mut ended = false;
        while self.phase >= period {
            self.phase -= period;
            self.prev = self.curr;
            if !self.active {
                continue;
            }
            self.pos += [0, 1, 2, 4][mode as usize];
            if self.looping() && self.pos >= self.address(2) {
                self.pos = self.address(1);
                self.predictor = self.checkpoint;
            }
            if self.pos >= self.address(3) {
                self.active = false;
                self.curr = 0;
                ended = true;
            } else {
                self.curr = self.decode(rom);
            }
        }
        // One pan leg always has full gain; the other falls linearly to zero.
        let pan = (self.regs[3] & 15).max(1);
        let level = self.regs[2] as i32;
        let gain = level + level * (7 - pan.abs_diff(8)) as i32 / 7;
        (sample as i32 * gain, ended)
    }

    fn save(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.regs);
        out.push(self.active as u8);
        out.extend_from_slice(&self.pos.to_le_bytes());
        out.extend_from_slice(&self.phase.to_le_bytes());
        out.extend_from_slice(&self.prev.to_le_bytes());
        out.extend_from_slice(&self.curr.to_le_bytes());
        for state in [self.predictor, self.checkpoint] {
            out.extend_from_slice(&state.signal.to_le_bytes());
            out.extend_from_slice(&state.step.to_le_bytes());
        }
    }

    fn load(&mut self, input: &mut Reader<'_>, period: u32) -> Result<(), CoreError> {
        self.regs = input.bytes()?;
        let active = input.byte()?;
        let keyed = self.regs[1] & KEY != 0;
        if active > 1 || (active == 1 && !keyed) || (keyed && self.mode() == 0) {
            return Err(invalid());
        }
        self.active = active == 1;
        self.pos = input.u32()?;
        self.phase = input.u32()?;
        self.prev = i16::from_le_bytes(input.bytes()?);
        self.curr = i16::from_le_bytes(input.bytes()?);
        if self.phase >= period
            // The final PCM16 fetch can cross the last byte by two nibbles.
            || self.pos > 0x0200_0002
            || (self.active && self.pos >= 0x0200_0000)
            || (!self.active && self.curr != 0)
        {
            return Err(invalid());
        }
        for state in [&mut self.predictor, &mut self.checkpoint] {
            state.signal = i16::from_le_bytes(input.bytes()?);
            state.step = u16::from_le_bytes(input.bytes()?);
            if !(127..=24576).contains(&state.step) {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Ymz {
    selected: u8,
    control: u8,
    mask: u8,
    finished: u8,
    high: u8,
    mid: u8,
    latch: u8,
    cursor: u32,
    voices: [Voice; 8],
}

impl Ymz {
    pub(super) fn irq(&self) -> bool {
        self.control & 0x10 != 0 && self.finished & self.mask != 0
    }

    pub(super) fn status(&mut self) -> u8 {
        std::mem::take(&mut self.finished)
    }

    pub(super) fn read_rom(&mut self, rom: &[u8]) -> u8 {
        if self.control & 0x40 == 0 {
            return 0xff;
        }
        let value = self.latch;
        self.latch = rom_byte(rom, self.cursor);
        self.cursor = (self.cursor + 1) & 0xff_ffff;
        value
    }

    pub(super) fn select(&mut self, reg: u8) {
        self.selected = reg;
    }

    pub(super) fn write(&mut self, data: u8, rom: &[u8]) {
        match self.selected {
            0..=0x7f => {
                let r = self.selected as usize;
                let index = (r >> 5) * 4 + (r & 3);
                self.voices[(r >> 2) & 7].write(index, data, self.control & KEY != 0, rom);
            }
            0x84 => self.high = data,
            0x85 => self.mid = data,
            0x86 => {
                self.cursor = u32::from_be_bytes([0, self.high, self.mid, data]);
                if self.control & 0x40 != 0 {
                    self.latch = rom_byte(rom, self.cursor);
                }
            }
            0x87 if self.control & 0x40 != 0 => {
                // Only read-only memory is fitted on these boards.
                self.cursor = (self.cursor + 1) & 0xff_ffff;
            }
            0xfe => self.mask = data,
            0xff => {
                if (self.control ^ data) & KEY != 0 {
                    for v in &mut self.voices {
                        if !v.looping() {
                            v.stop();
                        } else if data & KEY != 0 && v.regs[1] & KEY != 0 && !v.active {
                            v.start(rom);
                        }
                    }
                }
                self.control = data;
            }
            _ => {}
        }
    }

    pub(super) fn sample(&mut self, rom: &[u8], board: Board) -> i32 {
        if self.control & KEY == 0 {
            return 0;
        }
        let mut mix = 0;
        for (index, v) in self.voices.iter_mut().enumerate() {
            let (sample, ended) = v.render(rom, clock(board));
            if ended {
                self.finished |= 1 << index;
            }
            mix += sample;
        }
        mix / 512
    }

    pub(super) fn save(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[
            self.selected,
            self.control,
            self.mask,
            self.finished,
            self.high,
            self.mid,
            self.latch,
        ]);
        out.extend_from_slice(&self.cursor.to_le_bytes());
        for voice in &self.voices {
            voice.save(out);
        }
    }

    pub(super) fn load(input: &mut Reader<'_>, board: Board) -> Result<Self, CoreError> {
        let [selected, control, mask, finished, high, mid, latch] = input.bytes()?;
        let cursor = input.u32()?;
        if cursor > 0xff_ffff {
            return Err(invalid());
        }
        let mut voices: [Voice; 8] = Default::default();
        for voice in &mut voices {
            Voice::load(voice, input, clock(board).1)?;
        }
        Ok(Self {
            selected,
            control,
            mask,
            finished,
            high,
            mid,
            latch,
            cursor,
            voices,
        })
    }
}
