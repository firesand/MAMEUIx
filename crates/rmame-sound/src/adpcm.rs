//! The sample players of the YM2610. Ported from ymfm, see LICENSE-YMFM.

use crate::{legacy::OldAdpcmB, oki6295::OKI_STEP_TABLE, state};

pub(super) fn fetch(rom: &[u8], address: u32) -> u8 {
    match rom.len() {
        0 => 0,
        len => rom[address as usize % len],
    }
}

/// One of the six channels at a fixed rate, a 432nd of the chip clock.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct AdpcmA {
    pub playing: bool,
    /// The low half of `byte` comes next.
    pub halfway: bool,
    pub byte: u8,
    pub address: u32,
    /// Twelve bits, and it wraps.
    pub signal: i32,
    pub step: i32,
}
state::fields!(AdpcmA, playing, halfway, byte, address, signal, step);

impl AdpcmA {
    pub fn valid(&self) -> bool {
        self.address <= 0xff_ffff
            && (-2048..=2047).contains(&self.signal)
            && (0..=48).contains(&self.step)
    }

    pub fn start(&mut self, unit: u16) {
        *self = Self {
            playing: true,
            address: u32::from(unit) << 8,
            ..Self::default()
        };
    }

    /// Plays half a byte. Returns true at the end of the sample.
    pub fn clock(&mut self, rom: &[u8], end: u16) -> bool {
        if !self.playing {
            self.signal = 0;
            return false;
        }
        let nibble = if self.halfway {
            self.byte & 15
        } else {
            // The YM2610 compares only the low 20 address lines on a byte fetch.
            if (self.address ^ (u32::from(end) + 1) << 8) & 0xf_ffff == 0 {
                self.playing = false;
                self.signal = 0;
                return true;
            }
            self.byte = fetch(rom, self.address);
            self.address = (self.address + 1) & 0xff_ffff;
            self.byte >> 4
        };
        self.halfway = !self.halfway;
        // Unlike MSM6295, ADPCM-A wraps its signed 12-bit predictor,
        // uses a single rounded delta and advances by 2/5/7/9 steps.
        let magnitude = i32::from(nibble & 7);
        let delta = (2 * magnitude + 1) * OKI_STEP_TABLE[self.step as usize] / 8;
        let next = self.signal + if nibble & 8 == 0 { delta } else { -delta };
        self.signal = ((next + 2048) & 4095) - 2048;
        let adjust = [-1, -1, -1, -1, 2, 5, 7, 9][magnitude as usize];
        self.step = (self.step + adjust).clamp(0, 48);
        false
    }

    /// `total` and `level` both rise with the volume. Eight steps halve the
    /// output, and 63 below the maximum silence it.
    pub fn output(&self, total: u8, level: u8) -> i32 {
        let attenuation = i32::from(!total & 63) + i32::from(!level & 31);
        if attenuation >= 63 || self.signal == 0 {
            return 0;
        }
        ((self.signal * (15 - (attenuation & 7))) >> (1 + (attenuation >> 3))) & !3
    }
}

/// The channel with a variable rate. It reads ahead by a byte or two.
#[derive(Debug, Clone, Copy)]
pub(super) struct AdpcmB {
    pub playing: bool,
    /// The sample has ended, once or in a loop, since it was last started.
    pub ended: bool,
    /// Nibbles to play, the next one in the highest bits.
    pub buffer: u32,
    pub nibbles: u8,
    /// The time since the latest nibble.
    pub position: u16,
    /// `UNSET` before the first fetch, for games may set it after the start.
    pub address: u32,
    pub signal: i32,
    pub step: i32,
    pub output: [i32; 2],
}
state::fields!(
    AdpcmB, playing, ended, buffer, nibbles, position, address, signal, step, output
);

const UNSET: u32 = u32::MAX;
const FIRST_STEP: i32 = 127;

impl Default for AdpcmB {
    fn default() -> Self {
        Self {
            playing: false,
            ended: false,
            buffer: 0,
            nibbles: 0,
            position: 0,
            address: UNSET,
            signal: 0,
            step: FIRST_STEP,
            output: [0; 2],
        }
    }
}

impl AdpcmB {
    pub fn valid(&self) -> bool {
        let [old, new] = self.output;
        self.nibbles <= 4
            && (self.address <= 0xff_ffff || self.address == UNSET)
            && [self.signal, old, new]
                .iter()
                .all(|&v| i16::try_from(v).is_ok())
            && (FIRST_STEP..=24576).contains(&self.step)
    }

    /// `regs` are 0x10 to 0x1b of the first bank, here and below.
    pub fn control(&mut self, regs: &[u8]) {
        if regs[0] & 1 != 0 {
            self.ended |= self.playing;
            self.playing = false;
            return;
        }
        self.playing = regs[0] & 0x80 != 0;
        self.address = UNSET;
        if self.playing {
            *self = Self {
                playing: true,
                output: [self.output[0], 0],
                ..Self::default()
            };
        }
    }

    pub fn clock(&mut self, rom: &[u8], regs: &[u8]) {
        if regs[0] & 0x80 == 0 || !self.playing {
            self.output[0] = self.output[1];
            self.position = 0;
            self.playing = false;
            return;
        }
        let rate = u16::from_le_bytes([regs[9], regs[10]]);
        let due;
        (self.position, due) = self.position.overflowing_add(rate);
        if !due {
            return;
        }
        let repeat = regs[0] & 0x10 != 0;
        if self.nibbles != 0 {
            let nibble = (self.buffer >> 28) as u8;
            self.drop_nibbles(1);
            let magnitude = usize::from(nibble & 7);
            let delta = (2 * magnitude as i32 + 1) * self.step / 8;
            let next = self.signal + if nibble & 8 == 0 { delta } else { -delta };
            self.signal = next.clamp(-32768, 32767);
            let scale = [57, 57, 57, 57, 77, 102, 128, 153][magnitude];
            self.step = (self.step * scale / 64).clamp(FIRST_STEP, 24576);
            self.output = [self.output[1], self.signal];
            if self.nibbles == 0 {
                self.signal = 0;
                self.step = FIRST_STEP;
                self.ended = true;
                self.playing = repeat;
            }
        }
        if self.playing && self.nibbles < 3 {
            let start = u32::from_le_bytes([0, regs[2], regs[3], 0]);
            let last = u32::from_le_bytes([0xff, regs[4], regs[5], 0]);
            let address = if self.address == UNSET {
                start
            } else {
                self.address
            };
            self.buffer |= u32::from(fetch(rom, address)) << (24 - 4 * self.nibbles);
            self.nibbles += 2;
            if address != last {
                self.address = (address + 1) & 0xff_ffff;
            } else {
                // The final three nibbles never play.
                self.drop_nibbles(3);
                self.address = if repeat { start } else { address };
            }
        }
    }

    /// Goes on from the former player, which did not read ahead.
    pub fn resume(&mut self, old: &OldAdpcmB, rom: &[u8]) {
        self.playing = old.playing;
        self.signal = old.signal;
        self.step = old.step;
        self.output = [old.signal; 2];
        if !old.playing {
            return;
        }
        self.address = old.address as u32;
        if old.halfway {
            self.buffer = u32::from(fetch(rom, self.address)) << 28;
            self.nibbles = 1;
            self.address += 1;
        }
        if u64::from(self.address) > old.end {
            self.address = UNSET;
            self.ended = true;
            self.playing = old.repeat;
        }
    }

    fn drop_nibbles(&mut self, count: u8) {
        self.buffer <<= 4 * count;
        self.nibbles = self.nibbles.saturating_sub(count);
    }

    pub fn output(&self, level: u8) -> i32 {
        let position = i32::from(self.position);
        let between = self.output[0] * (0x1_0000 - position) + self.output[1] * position;
        ((between >> 16) * i32::from(level)) >> 9
    }
}
