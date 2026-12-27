use crate::{
    eval_4op_algorithm,
    fm::{Operator, Timers},
    state,
};
use rmame_core::CoreError;

#[derive(Debug, Clone, Copy, Default)]
struct OpmChannel {
    /// Hardware slot order: 0=M1, 1=M2, 2=C1, 3=C2 -> logical (1=M1, 2=C1, 3=M2, 4=C2)
    ops: [Operator; 4],
    kc: u8,
    kf: u8,
    alg: u8,
    fb: u8,
    pan_l: bool,
    pan_r: bool,
    fb_hist: [f32; 2],
}

/// Pure-Rust Yamaha YM2151 (OPM) 8-channel, 4-operator FM synthesizer (CPS-1).
#[derive(Debug, Clone)]
pub struct Ym2151 {
    clock_hz: u32,
    sample_rate: u32,
    inv_sr: f32,
    addr_latch: u8,
    regs: [u8; 256],
    channels: [OpmChannel; 8],
    timers: Timers,
    ct1_pin: bool,
    ct2_pin: bool,
}

impl Ym2151 {
    pub fn new(clock_hz: u32, sample_rate: u32) -> Self {
        let mut chip = Self {
            clock_hz: clock_hz.max(1),
            sample_rate: sample_rate.max(1),
            inv_sr: 1.0 / (sample_rate.max(1) as f32),
            addr_latch: 0,
            regs: [0; 256],
            channels: [OpmChannel::default(); 8],
            timers: Timers::default(),
            ct1_pin: false,
            ct2_pin: false,
        };
        chip.reset();
        chip
    }

    pub fn reset(&mut self) {
        self.addr_latch = 0;
        self.regs = [0; 256];
        self.channels = [OpmChannel::default(); 8];
        for ch in &mut self.channels {
            ch.pan_l = true;
            ch.pan_r = true;
        }
        self.timers = Timers::default();
        self.ct1_pin = false;
        self.ct2_pin = false;
    }

    #[inline]
    pub fn write_addr(&mut self, addr: u8) {
        self.addr_latch = addr;
    }

    pub fn write_data(&mut self, data: u8) {
        let reg = self.addr_latch;
        self.regs[reg as usize] = data;

        match reg {
            0x08 => {
                // Key On/Off: bits 2..0 = channel, bits 6..3 = M1(3), C1(4), M2(5), C2(6)
                let ch = (data & 7) as usize;
                self.channels[ch].ops[0].set_key((data & 0x08) != 0); // M1
                self.channels[ch].ops[2].set_key((data & 0x10) != 0); // C1
                self.channels[ch].ops[1].set_key((data & 0x20) != 0); // M2
                self.channels[ch].ops[3].set_key((data & 0x40) != 0); // C2
            }
            0x10..=0x12 => self.timers.write(reg - 0x10, data, 64),
            0x14 => self.timers.write(3, data, 64),
            0x1B => {
                self.ct1_pin = (data & 0x40) != 0;
                self.ct2_pin = (data & 0x80) != 0;
            }
            0x20..=0x27 => {
                let ch = (reg & 7) as usize;
                self.channels[ch].pan_r = (data & 0x80) != 0;
                self.channels[ch].pan_l = (data & 0x40) != 0;
                self.channels[ch].fb = (data >> 3) & 7;
                self.channels[ch].alg = data & 7;
            }
            0x28..=0x2F => {
                let ch = (reg & 7) as usize;
                self.channels[ch].kc = data & 0x7F;
            }
            0x30..=0x37 => {
                let ch = (reg & 7) as usize;
                self.channels[ch].kf = data >> 2;
            }
            0x40..=0x5F => {
                let ch = (reg & 7) as usize;
                let op = ((reg - 0x40) >> 3) as usize;
                self.channels[ch].ops[op].dt1 = (data >> 4) & 7;
                self.channels[ch].ops[op].mul = data & 0x0F;
            }
            0x60..=0x7F => {
                let ch = (reg & 7) as usize;
                let op = ((reg - 0x60) >> 3) as usize;
                self.channels[ch].ops[op].tl = data & 0x7F;
            }
            0x80..=0x9F => {
                let ch = (reg & 7) as usize;
                let op = ((reg - 0x80) >> 3) as usize;
                self.channels[ch].ops[op].ar = data & 0x1F;
            }
            0xA0..=0xBF => {
                let ch = (reg & 7) as usize;
                let op = ((reg - 0xA0) >> 3) as usize;
                self.channels[ch].ops[op].d1r = data & 0x1F;
            }
            0xC0..=0xDF => {
                let ch = (reg & 7) as usize;
                let op = ((reg - 0xC0) >> 3) as usize;
                self.channels[ch].ops[op].dt2 = (data >> 6) & 3;
                self.channels[ch].ops[op].d2r = data & 0x1F;
            }
            0xE0..=0xFF => {
                let ch = (reg & 7) as usize;
                let op = ((reg - 0xE0) >> 3) as usize;
                self.channels[ch].ops[op].d1l = (data >> 4) & 0x0F;
                self.channels[ch].ops[op].rr = data & 0x0F;
            }
            _ => {}
        }
    }

    #[inline]
    pub fn write(&mut self, offset: u8, data: u8) {
        if (offset & 1) == 0 {
            self.write_addr(data);
        } else {
            self.write_data(data);
        }
    }

    #[inline]
    pub fn read_status(&self) -> u8 {
        self.timers.status
    }

    #[inline]
    pub fn irq_active(&self) -> bool {
        self.timers.status != 0
    }

    #[inline]
    pub fn ct1(&self) -> bool {
        self.ct1_pin
    }

    #[inline]
    pub fn ct2(&self) -> bool {
        self.ct2_pin
    }

    /// Advance YM2151 hardware timers by `chip_clocks` (3.579545 MHz ticks).
    pub fn tick_timers(&mut self, chip_clocks: u32) {
        self.timers.advance(chip_clocks as u64, 64);
    }

    /// Convert OPM `KC` (octave + 4-bit non-linear note code) + `KF` (6-bit fraction) into Hz.
    #[inline]
    fn kc_kf_to_hz(clock_hz: u32, kc: u8, kf: u8) -> f32 {
        // YM2151 note map within octave (0,1,2, 4,5,6, 8,9,10, 12,13,14 -> C#,D,D#,E,F,F#,G,G#,A,A#,B,C+1)
        const NOTE_SEMITONES: [f32; 16] = [
            0.0, 1.0, 2.0, 2.0, 3.0, 4.0, 5.0, 5.0, 6.0, 7.0, 8.0, 8.0, 9.0, 10.0, 11.0, 11.0,
        ];
        let oct = ((kc >> 4) & 7) as i32;
        let note = NOTE_SEMITONES[(kc & 0x0F) as usize] + (kf as f32 / 64.0);
        // KC octave 4, note 8 (A4 = 440 Hz at 3.579545 MHz)
        let semitones_from_a4 = ((oct - 4) as f32) * 12.0 + (note - 8.0);
        let clock_scale = clock_hz as f32 / 3_579_545.0;
        440.0 * clock_scale * (2.0f32).powf(semitones_from_a4 / 12.0)
    }

    pub fn generate_sample(&mut self) -> (i16, i16) {
        const DT2_RATIO: [f32; 4] = [1.0, std::f32::consts::SQRT_2, 1.5811, 1.7320];
        let mut mix_l = 0.0f32;
        let mut mix_r = 0.0f32;
        let clock_hz = self.clock_hz;
        let inv_sr = self.inv_sr;

        for ch in &mut self.channels {
            if !ch.ops.iter().any(Operator::active) {
                continue;
            }
            let base_hz = Self::kc_kf_to_hz(clock_hz, ch.kc, ch.kf);
            let mut envs = [0.0f32; 4];
            let mut phases = [0.0f32; 4];
            // Hardware slot order: 0=M1, 1=M2, 2=C1, 3=C2 -> logical 1..4 = [0, 2, 1, 3]
            let slot_map = [0usize, 2, 1, 3];
            for (logical_i, &hw_slot) in slot_map.iter().enumerate() {
                let op = &mut ch.ops[hw_slot];
                let mul = if op.mul == 0 { 0.5 } else { op.mul as f32 };
                let detune_hz = match op.dt1 & 7 {
                    0 | 4 => 0.0,
                    1 => 0.35,
                    2 => 0.75,
                    3 => 1.25,
                    5 => -0.35,
                    6 => -0.75,
                    _ => -1.25,
                };
                let freq = (base_hz * mul * DT2_RATIO[(op.dt2 & 3) as usize] + detune_hz).max(0.0);
                phases[logical_i] = op.phase;
                op.phase = (op.phase + freq * inv_sr).fract();
                envs[logical_i] = op.step_envelope(inv_sr);
            }

            let fb_mod = if ch.fb == 0 {
                0.0
            } else {
                let mean = (ch.fb_hist[0] + ch.fb_hist[1]) * 0.5;
                mean * ((1u32 << ch.fb) as f32 / 128.0)
            };

            let (out, op1_out) = eval_4op_algorithm(ch.alg, phases, envs, fb_mod);
            ch.fb_hist[1] = ch.fb_hist[0];
            ch.fb_hist[0] = op1_out;

            if ch.pan_l {
                mix_l += out;
            }
            if ch.pan_r {
                mix_r += out;
            }
        }

        let l = (mix_l * 4500.0).clamp(-32767.0, 32767.0) as i16;
        let r = (mix_r * 4500.0).clamp(-32767.0, 32767.0) as i16;
        (l, r)
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        state::save(self, out);
    }

    pub fn load_state(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        state::load(self, data)
    }
}

state::fields!(OpmChannel, ops, kc, kf, alg, fb, pan_l, pan_r, fb_hist);
state::fields!(Ym2151, addr_latch, regs, channels, timers, ct1_pin, ct2_pin);

impl state::Chip for Ym2151 {
    const TAG: [u8; 4] = *b"OPM1";

    fn config(&self) -> [u64; 3] {
        [self.sample_rate as u64, self.clock_hz as u64, 0]
    }

    fn valid(&self) -> bool {
        self.timers.valid(64)
            && self.channels.iter().all(|ch| {
                ch.kc < 128
                    && ch.kf < 64
                    && ch.alg < 8
                    && ch.fb < 8
                    && ch.ops.iter().all(Operator::valid)
                    && ch.fb_hist.iter().all(|v| (-1.0..=1.0).contains(v))
            })
    }
}
