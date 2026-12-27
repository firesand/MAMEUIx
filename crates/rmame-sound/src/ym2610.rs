use crate::oki6295::OKI_STEP_TABLE;
use crate::{
    eval_4op_algorithm,
    fm::{Operator, Timers},
    state,
};
use rmame_core::CoreError;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default)]
struct OpnbFmCh {
    ops: [Operator; 4],
    fnum: u16,
    block: u8,
    alg: u8,
    fb: u8,
    pan_l: bool,
    pan_r: bool,
    fb_hist: [f32; 2],
}

#[derive(Debug, Clone, Copy, Default)]
struct AdpcmACh {
    playing: bool,
    cur_addr: usize,
    end_addr: usize,
    high_nib_done: bool,
    signal: i32,
    step_idx: i32,
    level: u8,
    pan_l: bool,
    pan_r: bool,
    phase_accum: u64,
}

#[derive(Debug, Clone, Copy)]
struct AdpcmBCh {
    playing: bool,
    repeat: bool,
    start_addr: usize,
    end_addr: usize,
    cur_addr: usize,
    high_nib_done: bool,
    delta_n: u16,
    level: u8,
    pan_l: bool,
    pan_r: bool,
    signal: i32,
    step_size: i32,
    phase_accum: u64,
}

impl Default for AdpcmBCh {
    fn default() -> Self {
        Self {
            playing: false,
            repeat: false,
            start_addr: 0,
            end_addr: 0xff,
            cur_addr: 0,
            high_nib_done: false,
            delta_n: 0,
            level: 0xFF,
            pan_l: true,
            pan_r: true,
            signal: 0,
            step_size: 127,
            phase_accum: 0,
        }
    }
}

/// Pure-Rust Yamaha YM2610 (OPNB) synthesizer for SNK Neo Geo (4 FM + 3 SSG + 6 ADPCM-A + 1 ADPCM-B).
#[derive(Clone)]
pub struct Ym2610 {
    adpcm_a_rom: Arc<[u8]>,
    adpcm_b_rom: Arc<[u8]>,
    sample_rate: u32,
    inv_sr: f32,
    address: u16,
    regs_a: [u8; 256],
    regs_b: [u8; 256],
    // Timers (8 MHz chip clock)
    timers: Timers,
    busy: u8,
    // ADPCM end-of-sample status flags (bits 0..5 = ADPCM-A, bit 7 = ADPCM-B)
    adpcm_end_flags: u8,
    adpcm_flag_mask: u8,
    // SSG (AY-3-8910 compatible)
    ssg_phase: [u32; 3],
    ssg_fraction: u64,
    ssg_out: [bool; 3],
    ssg_noise_cnt: u32,
    ssg_lfsr: u32,
    // 4 FM channels: index 0,1 = Port A ch 1,2; index 2,3 = Port B ch 1,2
    fm: [OpnbFmCh; 4],
    // 6 ADPCM-A + master TL
    adpcm_a_tl: u8,
    adpcm_a: [AdpcmACh; 6],
    // 1 ADPCM-B
    adpcm_b: AdpcmBCh,
}

impl std::fmt::Debug for Ym2610 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ym2610")
            .field("adpcm_a_len", &self.adpcm_a_rom.len())
            .field("adpcm_b_len", &self.adpcm_b_rom.len())
            .field("status0", &self.read(0))
            .field("status2", &self.read(2))
            .finish()
    }
}

impl Ym2610 {
    pub fn new(adpcm_a_rom: Vec<u8>, adpcm_b_rom: Vec<u8>, sample_rate: u32) -> Self {
        let mut chip = Self {
            adpcm_a_rom: adpcm_a_rom.into(),
            adpcm_b_rom: adpcm_b_rom.into(),
            sample_rate: sample_rate.max(1),
            inv_sr: 1.0 / (sample_rate.max(1) as f32),
            address: 0,
            regs_a: [0; 256],
            regs_b: [0; 256],
            timers: Timers::default(),
            busy: 0,
            adpcm_end_flags: 0,
            adpcm_flag_mask: 0,
            ssg_phase: [0; 3],
            ssg_fraction: 0,
            ssg_out: [false; 3],
            ssg_noise_cnt: 0,
            ssg_lfsr: 0x1FFFF,
            fm: [OpnbFmCh::default(); 4],
            adpcm_a_tl: 0,
            adpcm_a: [AdpcmACh::default(); 6],
            adpcm_b: AdpcmBCh::default(),
        };
        chip.reset();
        chip
    }

    pub fn reset(&mut self) {
        self.address = 0;
        self.regs_a = [0; 256];
        self.regs_b = [0; 256];
        self.regs_a[0x07] = 0x3F; // SSG mixer all muted initially
        self.timers = Timers::default();
        self.busy = 0;
        self.adpcm_end_flags = 0;
        self.adpcm_flag_mask = 0;
        self.ssg_phase = [0; 3];
        self.ssg_out = [false; 3];
        self.ssg_noise_cnt = 0;
        self.ssg_fraction = 0;
        self.adpcm_a_tl = 0;
        self.ssg_lfsr = 0x1FFFF;
        self.fm = [OpnbFmCh::default(); 4];
        for ch in &mut self.fm {
            ch.ops = [Operator::opnb(); 4];
            ch.pan_l = true;
            ch.pan_r = true;
        }
        self.adpcm_a = [AdpcmACh::default(); 6];
        self.adpcm_b = AdpcmBCh::default();
    }

    pub fn read(&self, port: u8) -> u8 {
        match port & 3 {
            0 => self.timers.status | (u8::from(self.busy != 0) << 7),
            1 => match self.address {
                0x00..=0x0d => self.regs_a[self.address as usize],
                0x0e | 0x0f => 0xff,
                0xff => 1, // YM2610 identification
                _ => 0,
            },
            2 => self.adpcm_end_flags & !self.adpcm_flag_mask,
            _ => 0,
        }
    }

    pub fn write(&mut self, port: u8, data: u8) {
        // Both banks share one address latch. A data write to the wrong bank
        // is ignored. A successful write asserts BUSY for 192 chip clocks.
        let bank = u16::from(port & 2) << 7;
        if port & 1 == 0 {
            self.address = bank | u16::from(data);
        } else if self.address & 0x100 == bank {
            self.busy = 96;
            if bank == 0 {
                self.write_port_a(self.address as u8, data);
            } else {
                self.write_port_b(self.address as u8, data);
            }
        }
    }

    fn write_port_a(&mut self, reg: u8, data: u8) {
        self.regs_a[reg as usize] = data;
        match reg {
            // ADPCM-B Delta-T (0x10..=0x1C)
            0x10 => {
                // Playback reset leaves the programmed addresses, rate and pan intact.
                self.adpcm_b.repeat = (data & 0x10) != 0;
                if data & 1 != 0 {
                    if self.adpcm_b.playing {
                        self.adpcm_end_flags |= 0x80;
                    }
                    self.adpcm_b.playing = false;
                } else if (data & 0x80) != 0 {
                    self.adpcm_b.phase_accum = 0;
                    self.adpcm_b.playing = true;
                    self.adpcm_b.cur_addr = self.adpcm_b.start_addr;
                    self.adpcm_b.high_nib_done = false;
                    self.adpcm_b.signal = 0;
                    self.adpcm_b.step_size = 127;
                    self.adpcm_end_flags &= !0x80;
                } else {
                    self.adpcm_b.playing = false;
                }
            }
            0x11 => {
                self.adpcm_b.pan_l = (data & 0x80) != 0;
                self.adpcm_b.pan_r = (data & 0x40) != 0;
            }
            0x12 | 0x13 => {
                let lo = self.regs_a[0x12] as usize;
                let hi = self.regs_a[0x13] as usize;
                self.adpcm_b.start_addr = ((hi << 8) | lo) << 8;
            }
            0x14 | 0x15 => {
                let lo = self.regs_a[0x14] as usize;
                let hi = self.regs_a[0x15] as usize;
                self.adpcm_b.end_addr = (((hi << 8) | lo) << 8) | 0xFF;
            }
            0x19 | 0x1A => {
                self.adpcm_b.delta_n = u16::from_le_bytes([self.regs_a[0x19], self.regs_a[0x1A]]);
            }
            0x1B => {
                self.adpcm_b.level = data;
            }
            0x1C => {
                // Flag control: bit=1 masks & clears that channel's end flag
                self.adpcm_flag_mask = data & 0xbf;
                self.adpcm_end_flags &= !data;
            }
            // FM Timers & Key-On
            0x24..=0x27 => self.timers.write(reg - 0x24, data, 144),
            0x28 => {
                // YM2610 FM channels are hardware slots 1, 2 (Port A) and 5, 6 (Port B)
                let ch_idx = match data & 7 {
                    1 => Some(0),
                    2 => Some(1),
                    5 => Some(2),
                    6 => Some(3),
                    _ => None,
                };
                if let Some(c) = ch_idx {
                    self.fm[c].ops[0].set_key((data & 0x10) != 0);
                    self.fm[c].ops[1].set_key((data & 0x20) != 0);
                    self.fm[c].ops[2].set_key((data & 0x40) != 0);
                    self.fm[c].ops[3].set_key((data & 0x80) != 0);
                }
            }
            0x30..=0xB7 => self.write_fm_reg(0, reg, data),
            _ => {}
        }
    }

    fn write_port_b(&mut self, reg: u8, data: u8) {
        self.regs_b[reg as usize] = data;
        match reg {
            0x00 => {
                // ADPCM-A Key On (bit 7 = 0) / Key Off (bit 7 = 1)
                let dump = (data & 0x80) != 0;
                for i in 0..6 {
                    if (data & (1 << i)) != 0 {
                        if dump {
                            self.adpcm_a[i].playing = false;
                        } else {
                            let start_lo = self.regs_b[0x10 + i] as usize;
                            let start_hi = self.regs_b[0x18 + i] as usize;
                            let end_lo = self.regs_b[0x20 + i] as usize;
                            let end_hi = self.regs_b[0x28 + i] as usize;
                            self.adpcm_a[i].cur_addr = ((start_hi << 8) | start_lo) << 8;
                            self.adpcm_a[i].end_addr = (((end_hi << 8) | end_lo) << 8) | 0xFF;
                            self.adpcm_a[i].high_nib_done = false;
                            self.adpcm_a[i].signal = 0;
                            self.adpcm_a[i].step_idx = 0;
                            self.adpcm_a[i].playing = true;
                            self.adpcm_a[i].phase_accum = 0;
                        }
                    }
                }
            }
            0x01 => {
                self.adpcm_a_tl = data & 0x3F;
            }
            0x08..=0x0D => {
                let ch = (reg - 0x08) as usize;
                self.adpcm_a[ch].pan_l = (data & 0x80) != 0;
                self.adpcm_a[ch].pan_r = (data & 0x40) != 0;
                self.adpcm_a[ch].level = data & 0x1F;
            }
            0x30..=0xB7 => self.write_fm_reg(2, reg, data),
            _ => {}
        }
    }

    fn write_fm_reg(&mut self, bank_offset: usize, reg: u8, data: u8) {
        // On YM2610 only channel offsets 1 and 2 per port are active
        let sub_ch = (reg & 3) as usize;
        if sub_ch != 1 && sub_ch != 2 {
            return;
        }
        let ch = bank_offset + (sub_ch - 1);
        let op_hw = (((reg - 0x30) >> 2) & 3) as usize;
        // OPN slot order: 0=Op1, 1=Op3, 2=Op2, 3=Op4 -> map to logical 0..3
        let op = match op_hw {
            0 => 0,
            1 => 2,
            2 => 1,
            _ => 3,
        };
        match reg {
            0x30..=0x3F => {
                self.fm[ch].ops[op].dt1 = (data >> 4) & 7;
                self.fm[ch].ops[op].mul = data & 0x0F;
            }
            0x40..=0x4F => {
                self.fm[ch].ops[op].tl = data & 0x7F;
            }
            0x50..=0x5F => {
                self.fm[ch].ops[op].ar = data & 0x1F;
            }
            0x60..=0x6F => {
                self.fm[ch].ops[op].d1r = data & 0x1F;
            }
            0x70..=0x7F => {
                self.fm[ch].ops[op].d2r = data & 0x1F;
            }
            0x80..=0x8F => {
                self.fm[ch].ops[op].d1l = (data >> 4) & 0x0F;
                self.fm[ch].ops[op].rr = data & 0x0F;
            }
            0xA0..=0xA2 => {
                let hi = if bank_offset == 0 {
                    self.regs_a[(reg + 4) as usize]
                } else {
                    self.regs_b[(reg + 4) as usize]
                };
                self.fm[ch].fnum = (((hi & 7) as u16) << 8) | (data as u16);
                self.fm[ch].block = (hi >> 3) & 7;
            }
            // A4..A6 are latched until the corresponding low byte write.
            0xB0..=0xB2 => {
                self.fm[ch].fb = (data >> 3) & 7;
                self.fm[ch].alg = data & 7;
            }
            0xB4..=0xB6 => {
                self.fm[ch].pan_l = (data & 0x80) != 0;
                self.fm[ch].pan_r = (data & 0x40) != 0;
            }
            _ => {}
        }
    }

    #[inline]
    pub fn irq_active(&self) -> bool {
        self.timers.status != 0
    }

    /// Advance YM2610 timers given 4 MHz Z80 elapsed T-states (2 × 8 MHz chip clocks per Z80 T-state).
    pub fn tick_timers(&mut self, z80_cycles_4mhz: u32) {
        self.busy = (u32::from(self.busy).saturating_sub(z80_cycles_4mhz)) as u8;
        self.timers.advance(u64::from(z80_cycles_4mhz) * 2, 144);
    }

    fn step_adpcm_b_nibble(nib: u8, signal: &mut i32, step_size: &mut i32) {
        const STEP_SCALE: [i32; 8] = [57, 57, 57, 57, 77, 102, 128, 153];
        let delta = (((((nib & 7) as i32) * 2 + 1) * (*step_size)) >> 3).max(1);
        if (nib & 8) != 0 {
            *signal = (*signal - delta).clamp(-32768, 32767);
        } else {
            *signal = (*signal + delta).clamp(-32768, 32767);
        }
        *step_size = ((*step_size * STEP_SCALE[(nib & 7) as usize]) >> 6).clamp(127, 24576);
    }

    pub fn generate_sample(&mut self) -> (i16, i16) {
        let mut left = 0.0f32;
        let mut right = 0.0f32;
        let inv_sr = self.inv_sr;
        let sr_u64 = self.sample_rate as u64;

        // 1. 4-channel FM
        for ch in &mut self.fm {
            if !ch.ops.iter().any(Operator::active) {
                continue;
            }
            // 8 MHz OPNB FM base frequency: (fnum * 8_000_000 / 144) * 2^(block - 21)
            let base_hz =
                (ch.fnum as f32) * (8_000_000.0 / 144.0) * (2.0f32).powi((ch.block as i32) - 21);
            let mut phases = [0.0f32; 4];
            let mut envs = [0.0f32; 4];
            for i in 0..4 {
                let op = &mut ch.ops[i];
                let mul = if op.mul == 0 { 0.5 } else { op.mul as f32 };
                phases[i] = op.phase;
                op.phase = (op.phase + base_hz * mul * inv_sr).fract();
                envs[i] = op.step_envelope(inv_sr);
            }
            let fb_mod = if ch.fb == 0 {
                0.0
            } else {
                ((ch.fb_hist[0] + ch.fb_hist[1]) * 0.5) * ((1u32 << ch.fb) as f32 / 128.0)
            };
            let (out, op1) = eval_4op_algorithm(ch.alg, phases, envs, fb_mod);
            ch.fb_hist[1] = ch.fb_hist[0];
            ch.fb_hist[0] = op1;
            if ch.pan_l {
                left += out * 3600.0;
            }
            if ch.pan_r {
                right += out * 3600.0;
            }
        }

        // 2. 3-channel SSG (2 MHz / 8 = 250 kHz; each tone period toggles the output)
        const SSG_VOL: [f32; 16] = [
            0.0, 24.0, 34.0, 48.0, 68.0, 96.0, 136.0, 192.0, 272.0, 385.0, 545.0, 770.0, 1090.0,
            1540.0, 2180.0, 3080.0,
        ];
        self.ssg_fraction += 250_000;
        let ssg_ticks = (self.ssg_fraction / sr_u64) as u32;
        self.ssg_fraction %= sr_u64;
        let noise_period = ((self.regs_a[0x06] & 0x1F) as u32).max(1) * 2;
        self.ssg_noise_cnt += ssg_ticks;
        while self.ssg_noise_cnt >= noise_period {
            self.ssg_noise_cnt -= noise_period;
            let bit = ((self.ssg_lfsr ^ (self.ssg_lfsr >> 3)) & 1) << 16;
            self.ssg_lfsr = (self.ssg_lfsr >> 1) | bit;
        }
        let noise_high = (self.ssg_lfsr & 1) != 0;
        let mixer = self.regs_a[0x07];
        for c in 0..3 {
            let period = (((self.regs_a[c * 2 + 1] as u32 & 0x0F) << 8)
                | (self.regs_a[c * 2] as u32))
                .max(1);
            self.ssg_phase[c] += ssg_ticks;
            while self.ssg_phase[c] >= period {
                self.ssg_phase[c] -= period;
                self.ssg_out[c] = !self.ssg_out[c];
            }
            let tone_disabled = (mixer & (1 << c)) != 0;
            let noise_disabled = (mixer & (8 << c)) != 0;
            let vol = SSG_VOL[(self.regs_a[0x08 + c] & 0x0F) as usize];
            if vol > 0.0 && !(tone_disabled && noise_disabled) {
                let tone_ok = tone_disabled || self.ssg_out[c];
                let noise_ok = noise_disabled || noise_high;
                let s = if tone_ok && noise_ok { vol } else { -vol };
                left += s;
                right += s;
            }
        }

        // 3. 6-channel ADPCM-A (~18,518 Hz = 8 MHz / 432)
        if !self.adpcm_a_rom.is_empty() {
            let rom_len = self.adpcm_a_rom.len();
            let master_atten = 63 - self.adpcm_a_tl;
            let period = sr_u64 * 432;
            for (i, ch) in self.adpcm_a.iter_mut().enumerate() {
                if !ch.playing {
                    continue;
                }
                ch.phase_accum += 8_000_000;
                while ch.phase_accum >= period {
                    ch.phase_accum -= period;
                    // The YM2610 compares only the low 20 address lines on a byte fetch.
                    if !ch.high_nib_done && ((ch.cur_addr ^ (ch.end_addr + 1)) & 0xf_ffff) == 0 {
                        ch.playing = false;
                        ch.phase_accum = 0;
                        ch.signal = 0;
                        self.adpcm_end_flags |= 1 << i;
                        break;
                    }
                    let byte = self.adpcm_a_rom[ch.cur_addr % rom_len];
                    let nib = if !ch.high_nib_done {
                        ch.high_nib_done = true;
                        byte >> 4
                    } else {
                        ch.high_nib_done = false;
                        ch.cur_addr = (ch.cur_addr + 1) & 0xff_ffff;
                        byte & 0x0F
                    };
                    // Unlike MSM6295, ADPCM-A wraps its signed 12-bit predictor,
                    // uses a single rounded delta and advances by 2/5/7/9 steps.
                    let magnitude = (nib & 7) as usize;
                    let delta =
                        (2 * magnitude as i32 + 1) * OKI_STEP_TABLE[ch.step_idx as usize] / 8;
                    let next = ch.signal + if nib & 8 == 0 { delta } else { -delta };
                    ch.signal = ((next + 2048) & 4095) - 2048;
                    let adjust = [-1, -1, -1, -1, 2, 5, 7, 9][magnitude];
                    ch.step_idx = (ch.step_idx + adjust).clamp(0, 48);
                }
                // Both levels increase with gain. Each eight attenuation steps
                // halves the amplitude; 63 or greater silences the channel.
                let attenuation = master_atten + (31 - ch.level);
                if attenuation >= 63 {
                    continue;
                }
                let scale = 15 - (attenuation & 7) as i32;
                let s = (((ch.signal * scale) >> (1 + attenuation / 8)) & !3) as f32;
                if ch.pan_l {
                    left += s;
                }
                if ch.pan_r {
                    right += s;
                }
            }
        }

        // 4. 1-channel ADPCM-B Delta-T
        let b_rom = if !self.adpcm_b_rom.is_empty() {
            &self.adpcm_b_rom
        } else {
            &self.adpcm_a_rom
        };
        if self.adpcm_b.playing && !b_rom.is_empty() {
            let period = sr_u64 * 144 * 65_536;
            self.adpcm_b.phase_accum += self.adpcm_b.delta_n as u64 * 8_000_000;
            let rom_len = b_rom.len();
            while self.adpcm_b.phase_accum >= period {
                self.adpcm_b.phase_accum -= period;
                if self.adpcm_b.cur_addr > self.adpcm_b.end_addr {
                    if self.adpcm_b.repeat {
                        self.adpcm_b.cur_addr = self.adpcm_b.start_addr;
                        self.adpcm_b.high_nib_done = false;
                        self.adpcm_b.signal = 0;
                        self.adpcm_b.step_size = 127;
                    } else {
                        self.adpcm_b.playing = false;
                        self.adpcm_b.phase_accum = 0;
                        self.adpcm_b.signal = 0;
                        self.adpcm_end_flags |= 0x80;
                        break;
                    }
                }
                let byte = b_rom[self.adpcm_b.cur_addr % rom_len];
                let nib = if !self.adpcm_b.high_nib_done {
                    self.adpcm_b.high_nib_done = true;
                    byte >> 4
                } else {
                    self.adpcm_b.high_nib_done = false;
                    self.adpcm_b.cur_addr += 1;
                    byte & 0x0F
                };
                Self::step_adpcm_b_nibble(
                    nib,
                    &mut self.adpcm_b.signal,
                    &mut self.adpcm_b.step_size,
                );
            }
            let s = (self.adpcm_b.signal as f32) * (self.adpcm_b.level as f32 / 255.0) * 0.4;
            if self.adpcm_b.pan_l {
                left += s;
            }
            if self.adpcm_b.pan_r {
                right += s;
            }
        }

        (
            left.clamp(-32767.0, 32767.0) as i16,
            right.clamp(-32767.0, 32767.0) as i16,
        )
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        state::save(self, out);
    }

    pub fn load_state(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        state::load(self, data)
    }
}

state::fields!(OpnbFmCh, ops, fnum, block, alg, fb, pan_l, pan_r, fb_hist);
state::fields!(
    AdpcmACh,
    playing,
    cur_addr,
    end_addr,
    high_nib_done,
    signal,
    step_idx,
    level,
    pan_l,
    pan_r,
    phase_accum
);
state::fields!(
    AdpcmBCh,
    playing,
    repeat,
    start_addr,
    end_addr,
    cur_addr,
    high_nib_done,
    delta_n,
    level,
    pan_l,
    pan_r,
    signal,
    step_size,
    phase_accum
);
state::fields!(
    Ym2610,
    address,
    regs_a,
    regs_b,
    timers,
    busy,
    adpcm_end_flags,
    adpcm_flag_mask,
    ssg_phase,
    ssg_fraction,
    ssg_out,
    ssg_noise_cnt,
    ssg_lfsr,
    fm,
    adpcm_a_tl,
    adpcm_a,
    adpcm_b
);

impl state::Chip for Ym2610 {
    const TAG: [u8; 4] = *b"OPN1";

    fn config(&self) -> [u64; 3] {
        [
            self.sample_rate as u64,
            self.adpcm_a_rom.len() as u64,
            self.adpcm_b_rom.len() as u64,
        ]
    }

    fn valid(&self) -> bool {
        let rate = self.sample_rate as u64;
        let b = &self.adpcm_b;
        self.address < 512
            && self.timers.valid(144)
            && self.busy <= 96
            && (self.adpcm_end_flags | self.adpcm_flag_mask) & 0x40 == 0
            && self.ssg_phase.iter().all(|&p| p < 4095)
            && self.ssg_fraction < rate
            && self.ssg_noise_cnt < 62
            && (1..=0x1ffff).contains(&self.ssg_lfsr)
            && self.fm.iter().all(|ch| {
                ch.fnum < 2048
                    && ch.block < 8
                    && ch.alg < 8
                    && ch.fb < 8
                    && ch.ops.iter().all(Operator::valid)
                    && ch.fb_hist.iter().all(|v| (-1.0..=1.0).contains(v))
            })
            && self.adpcm_a_tl < 64
            && self.adpcm_a.iter().all(|v| {
                v.cur_addr <= 0xff_ffff
                    && v.end_addr <= 0xff_ffff
                    && (-2048..=2047).contains(&v.signal)
                    && (0..=48).contains(&v.step_idx)
                    && v.level < 32
                    && v.phase_accum < rate * 432
            })
            && b.start_addr <= 0xff_ffff
            && b.end_addr <= 0xff_ffff
            && b.cur_addr <= 0x100_0000
            && (127..=24576).contains(&b.step_size)
            && i16::try_from(b.signal).is_ok()
            && b.phase_accum < rate * 144 * 65_536
    }
}
