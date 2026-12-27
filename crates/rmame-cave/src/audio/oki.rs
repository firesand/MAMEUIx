//! CAVE MSM6295 banking. Bank selection is sampled on each ROM access,
//! including mid-phrase changes and sample-table reads.

use super::{CoreError, Reader, invalid};
use rmame_core::AUDIO_SAMPLE_RATE;
use rmame_sound::oki6295::decode_oki_nibble;

const PERIOD: u32 = AUDIO_SAMPLE_RATE * 132; // pin 7 high
const GAIN: [i32; 16] = [32, 22, 16, 11, 8, 6, 4, 3, 2, 0, 0, 0, 0, 0, 0, 0];

#[derive(Clone, Debug, Default)]
struct Voice {
    pos: u32,
    end: u32,
    attenuation: u8,
    signal: i32,
    step: i32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Oki {
    banks: [u8; 4],
    pending: u8,
    phase: u32,
    held: i32,
    voices: [Voice; 4],
}

fn pages(len: usize) -> usize {
    len.div_ceil(0x10000).clamp(1, 256)
}

fn read(rom: &[u8], banks: &[u8; 4], paged: bool, addr: usize) -> u8 {
    // Only the second chip pages each group of 32 table entries separately.
    let slot = if paged && addr < 0x400 {
        addr >> 8
    } else {
        addr >> 16
    };
    let physical = (banks[slot] as usize) << 16 | (addr & 0xffff);
    rom.get(physical).copied().unwrap_or(0xff)
}

impl Oki {
    /// Z80 boards connect two independent 128 KiB windows. The bottom and
    /// top nibbles select the lower and upper half respectively.
    pub(super) fn set_halves(&mut self, data: u8, mask: u8, len: usize) {
        for (half, value) in [data, data >> 4].into_iter().enumerate() {
            let first = (value & mask) * 2;
            self.bank(half * 2, first, len);
            self.bank(half * 2 + 1, first + 1, len);
        }
    }

    pub(super) fn valid_halves(&self, mask: u8, len: usize) -> bool {
        let data = (self.banks[0] >> 1) | ((self.banks[2] >> 1) << 4);
        let mut expected = Self::default();
        expected.set_halves(data, mask, len);
        self.banks == expected.banks
    }

    pub(super) fn valid_flat(&self, len: usize, banked: bool) -> bool {
        let mut expected = Self::default();
        expected.set_halves(0x10, 3, len);
        if !banked || self.banks == expected.banks {
            return self.banks == expected.banks;
        }
        expected.set_halves(0x32, 3, len);
        self.banks == expected.banks
    }

    pub(super) fn bank(&mut self, slot: usize, data: u8, len: usize) {
        let count = pages(len);
        let page = data as usize & (count.next_power_of_two() - 1);
        // On the 3 MiB region pages 48..63 mirror 32..47.
        self.banks[slot] = if page < count {
            page
        } else {
            page & (count - 1)
        } as u8;
    }

    pub(super) fn status(&self) -> u8 {
        let mut status = 0xf0;
        for (n, voice) in self.voices.iter().enumerate() {
            if voice.pos < voice.end {
                status |= 1 << n;
            }
        }
        status
    }

    pub(super) fn command(&mut self, data: u8, rom: &[u8], paged: bool) {
        if self.pending == 0 {
            if data & 0x80 != 0 {
                self.pending = data;
            } else {
                for (n, voice) in self.voices.iter_mut().enumerate() {
                    if data & (8 << n) != 0 {
                        voice.pos = voice.end;
                    }
                }
            }
            return;
        }
        let base = (std::mem::take(&mut self.pending) & 0x7f) as usize * 8;
        let address = |offset: usize| {
            let b = |i| read(rom, &self.banks, paged, base + offset + i);
            u32::from_be_bytes([0, b(0), b(1), b(2)]) & 0x3ffff
        };
        let (start, end) = (address(0), address(3));
        if start >= end {
            return;
        }
        for (n, voice) in self.voices.iter_mut().enumerate() {
            if data & (0x10 << n) != 0 && voice.pos == voice.end {
                *voice = Voice {
                    pos: start * 2,
                    end: (end + 1) * 2, // inclusive byte end → exclusive nibble end
                    attenuation: data & 15,
                    ..Default::default()
                };
            }
        }
    }

    pub(super) fn sample(&mut self, rom: &[u8], paged: bool, clock: u32) -> i32 {
        self.phase += clock;
        if self.phase >= PERIOD {
            self.phase -= PERIOD;
            self.held = 0;
            for voice in &mut self.voices {
                if voice.pos >= voice.end {
                    continue;
                }
                let byte = read(rom, &self.banks, paged, (voice.pos / 2) as usize);
                let code = if voice.pos & 1 == 0 {
                    byte >> 4
                } else {
                    byte & 15
                };
                voice.pos += 1;
                let signal = decode_oki_nibble(code, &mut voice.signal, &mut voice.step);
                // 12-bit signal x 16 and 5-bit gain / 32.
                self.held += signal * GAIN[voice.attenuation as usize] / 2;
            }
        }
        self.held
    }

    pub(super) fn save(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.banks);
        out.push(self.pending);
        out.extend_from_slice(&self.phase.to_le_bytes());
        out.extend_from_slice(&self.held.to_le_bytes());
        for voice in &self.voices {
            out.extend_from_slice(&voice.pos.to_le_bytes());
            out.extend_from_slice(&voice.end.to_le_bytes());
            out.push(voice.attenuation);
            out.extend_from_slice(&(voice.signal as i16).to_le_bytes());
            out.push(voice.step as u8);
        }
    }

    pub(super) fn load(input: &mut Reader<'_>, len: usize) -> Result<Self, CoreError> {
        let banks = input.bytes::<4>()?;
        let pending = input.byte()?;
        let phase = input.u32()?;
        let held = i32::from_le_bytes(input.bytes()?);
        if banks.iter().any(|&n| n as usize >= pages(len))
            || (1..128).contains(&pending)
            || phase >= PERIOD
            || !(-131072..=131008).contains(&held)
        {
            return Err(invalid());
        }
        let mut voices: [Voice; 4] = Default::default();
        for v in &mut voices {
            v.pos = input.u32()?;
            v.end = input.u32()?;
            v.attenuation = input.byte()?;
            v.signal = i16::from_le_bytes(input.bytes()?) as i32;
            v.step = input.byte()? as i32;
            if v.pos > v.end
                || v.end > 0x80000
                || v.end % 2 != 0
                || v.attenuation > 15
                || !(-2048..=2047).contains(&v.signal)
                || v.step > 48
            {
                return Err(invalid());
            }
        }
        Ok(Self {
            banks,
            pending,
            phase,
            held,
            voices,
        })
    }
}
