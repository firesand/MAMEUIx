use crate::state::{self, Binary};
use rmame_core::CoreError;
use std::sync::Arc;

/// Standard 49-step Dialogic / OKI 12-bit ADPCM step table.
pub(crate) const OKI_STEP_TABLE: [i32; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];

pub(crate) const OKI_INDEX_SHIFT: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Hardware 16-level OKI MSM6295 volume attenuation table (in 256ths, ~-2dB to -32dB steps).
const OKI_VOLUME_TABLE: [i32; 16] = [256, 181, 128, 90, 64, 45, 32, 22, 16, 11, 8, 6, 4, 3, 2, 0];

/// Decode one MSM6295 nibble, preserving the 12-bit predictor for the next sample.
#[inline]
pub fn decode_oki_nibble(nibble: u8, signal: &mut i32, step_idx: &mut i32) -> i32 {
    let step = OKI_STEP_TABLE[(*step_idx).clamp(0, 48) as usize];
    let mut diff = step >> 3;
    if (nibble & 1) != 0 {
        diff += step >> 2;
    }
    if (nibble & 2) != 0 {
        diff += step >> 1;
    }
    if (nibble & 4) != 0 {
        diff += step;
    }
    if (nibble & 8) != 0 {
        *signal = (*signal - diff).clamp(-2048, 2047);
    } else {
        *signal = (*signal + diff).clamp(-2048, 2047);
    }
    *step_idx = (*step_idx + OKI_INDEX_SHIFT[(nibble & 7) as usize]).clamp(0, 48);
    *signal
}

#[derive(Debug, Clone, Copy, Default)]
struct OkiVoice {
    playing: bool,
    cur_addr: usize,
    end_addr: usize,
    high_nibble_done: bool,
    signal: i32,
    step_idx: i32,
    volume: i32,
    phase_accum: u64,
}

/// Pure-Rust OKI MSM6295 4-channel 12-bit ADPCM voice synthesizer (CPS-1).
#[derive(Clone)]
pub struct Oki6295 {
    rom: Arc<[u8]>,
    clock_hz: u32,
    pin7_high: bool,
    sample_rate: u32,
    bank_base: usize,
    pending_phrase: Option<u8>,
    voices: [OkiVoice; 4],
}

impl std::fmt::Debug for Oki6295 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Oki6295")
            .field("rom_len", &self.rom.len())
            .field("clock_hz", &self.clock_hz)
            .field("pin7_high", &self.pin7_high)
            .field("status", &self.read_status())
            .finish()
    }
}

impl Oki6295 {
    pub fn new(rom: Vec<u8>, clock_hz: u32, pin7_high: bool, sample_rate: u32) -> Self {
        Self {
            rom: rom.into(),
            clock_hz: clock_hz.max(1),
            pin7_high,
            sample_rate: sample_rate.max(1),
            bank_base: 0,
            pending_phrase: None,
            voices: [OkiVoice::default(); 4],
        }
    }

    pub fn reset(&mut self) {
        self.pending_phrase = None;
        self.voices = [OkiVoice::default(); 4];
    }

    #[inline]
    pub fn set_pin7(&mut self, high: bool) {
        self.pin7_high = high;
    }

    #[inline]
    pub fn set_bank_base(&mut self, bank_offset: usize) {
        self.bank_base = bank_offset % self.rom.len().max(1);
    }

    #[inline]
    fn read_rom(&self, addr: usize) -> u8 {
        if self.rom.is_empty() {
            0
        } else {
            let eff = self.bank_base.wrapping_add(addr & 0x3FFFF) % self.rom.len();
            self.rom[eff]
        }
    }

    #[inline]
    pub fn read_status(&self) -> u8 {
        let mut s = 0u8;
        for (i, v) in self.voices.iter().enumerate() {
            if v.playing {
                s |= 1 << i;
            }
        }
        s
    }

    pub fn write_command(&mut self, data: u8) {
        if let Some(phrase) = self.pending_phrase.take() {
            let voice_mask = (data >> 4) & 0x0F;
            let vol = OKI_VOLUME_TABLE[(data & 0x0F) as usize];
            let hdr = (phrase as usize) * 8;
            let start = (((self.read_rom(hdr) as usize) << 16)
                | ((self.read_rom(hdr + 1) as usize) << 8)
                | (self.read_rom(hdr + 2) as usize))
                & 0x3FFFF;
            let stop = (((self.read_rom(hdr + 3) as usize) << 16)
                | ((self.read_rom(hdr + 4) as usize) << 8)
                | (self.read_rom(hdr + 5) as usize))
                & 0x3FFFF;

            if start < stop && !self.rom.is_empty() {
                for (i, v) in self.voices.iter_mut().enumerate() {
                    if (voice_mask & (1 << i)) != 0 {
                        v.playing = true;
                        v.cur_addr = start;
                        v.end_addr = stop;
                        v.high_nibble_done = false;
                        v.signal = 0;
                        v.step_idx = 0;
                        v.volume = vol;
                        v.phase_accum = 0;
                    }
                }
            }
        } else if (data & 0x80) != 0 {
            self.pending_phrase = Some(data & 0x7F);
        } else {
            let stop_mask = (data >> 3) & 0x0F;
            for (i, v) in self.voices.iter_mut().enumerate() {
                if (stop_mask & (1 << i)) != 0 {
                    v.playing = false;
                }
            }
        }
    }

    pub fn generate_sample(&mut self) -> i16 {
        if self.rom.is_empty() {
            return 0;
        }
        let divider = if self.pin7_high { 132u64 } else { 165u64 };
        let adpcm_rate = (self.clock_hz as u64) / divider;
        let out_rate = self.sample_rate as u64;
        let rom_len = self.rom.len();
        let bank_base = self.bank_base;

        let mut total = 0i32;
        for v in &mut self.voices {
            if !v.playing {
                continue;
            }
            v.phase_accum += adpcm_rate;
            while v.phase_accum >= out_rate {
                v.phase_accum -= out_rate;
                if v.cur_addr > v.end_addr {
                    v.playing = false;
                    v.phase_accum = 0;
                    break;
                }
                let eff = bank_base.wrapping_add(v.cur_addr & 0x3FFFF) % rom_len;
                let byte = self.rom[eff];
                let nib = if !v.high_nibble_done {
                    v.high_nibble_done = true;
                    byte >> 4
                } else {
                    v.high_nibble_done = false;
                    v.cur_addr += 1;
                    byte & 0x0F
                };
                decode_oki_nibble(nib, &mut v.signal, &mut v.step_idx);
            }
            // Scale 12-bit [-2048..2047] * [0..256] -> 16-bit
            total += (v.signal * v.volume) >> 6;
        }

        total.clamp(-32767, 32767) as i16
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        state::save(self, out);
    }

    pub fn load_state(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        state::load(self, data)
    }
}

// The first MSM6295 command byte can be pending across a save boundary.
impl Binary for Option<u8> {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.unwrap_or(0xff));
    }

    fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        let mut id = 0u8;
        id.decode(data)?;
        *self = match id {
            0..=127 => Some(id),
            0xff => None,
            _ => return Err(state::invalid()),
        };
        Ok(())
    }
}

state::fields!(
    OkiVoice,
    playing,
    cur_addr,
    end_addr,
    high_nibble_done,
    signal,
    step_idx,
    volume,
    phase_accum
);
state::fields!(Oki6295, pin7_high, bank_base, pending_phrase, voices);

impl state::Chip for Oki6295 {
    const TAG: [u8; 4] = *b"MSM1";

    fn config(&self) -> [u64; 3] {
        [
            self.sample_rate as u64,
            self.clock_hz as u64,
            self.rom.len() as u64,
        ]
    }

    fn valid(&self) -> bool {
        self.bank_base < self.rom.len().max(1)
            && self.voices.iter().all(|v| {
                (!v.playing || !self.rom.is_empty())
                    && v.end_addr < 0x40000
                    && v.cur_addr <= v.end_addr + 1
                    && (-2048..=2047).contains(&v.signal)
                    && (0..=48).contains(&v.step_idx)
                    && OKI_VOLUME_TABLE.contains(&v.volume)
                    && v.phase_accum < self.sample_rate as u64
            })
    }
}
