use crate::state;
use rmame_core::CoreError;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default)]
struct QSoundVoice {
    bank: usize,
    cur_pos_fp12: u64,
    pitch: u16,
    loop_len: usize,
    end_addr: usize,
    volume: i32,
    pan: u16,
    enabled: bool,
}

/// Pure-Rust Capcom QSound 16-channel spatial PCM synthesizer (CPS-1.5 / CPS-2).
#[derive(Clone)]
pub struct QSound {
    sample_rom: Arc<[u8]>,
    sample_rate: u32,
    data_hi: u8,
    data_lo: u8,
    regs: [u16; 256],
    voices: [QSoundVoice; 16],
}

impl std::fmt::Debug for QSound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QSound")
            .field("rom_len", &self.sample_rom.len())
            .field("sample_rate", &self.sample_rate)
            .finish()
    }
}

impl QSound {
    /// Native QSound DSP mixing rate (~24,038 Hz = 60 MHz / 2496).
    const NATIVE_RATE: u64 = 24_038;

    pub fn new(sample_rom: Vec<u8>, sample_rate: u32) -> Self {
        let mut qs = Self {
            sample_rom: sample_rom.into(),
            sample_rate: sample_rate.max(1),
            data_hi: 0,
            data_lo: 0,
            regs: [0; 256],
            voices: [QSoundVoice::default(); 16],
        };
        qs.reset();
        qs
    }

    pub fn reset(&mut self) {
        self.data_hi = 0;
        self.data_lo = 0;
        self.regs = [0; 256];
        self.voices = [QSoundVoice::default(); 16];
        for v in &mut self.voices {
            v.pan = 0x0120; // center pan
        }
    }

    #[inline]
    pub fn write_data_hi(&mut self, val: u8) {
        self.data_hi = val;
    }

    #[inline]
    pub fn write_data_lo(&mut self, val: u8) {
        self.data_lo = val;
    }

    /// QSound status port (`0xD003` on Z80): bit 7 = `1` (`0x80`) indicates DSP ready for command.
    #[inline]
    pub fn read_status(&self) -> u8 {
        0x80
    }

    pub fn write_cmd(&mut self, reg: u8) {
        let word = ((self.data_hi as u16) << 8) | (self.data_lo as u16);
        self.regs[reg as usize] = word;

        match reg {
            0x00..=0x7F => {
                let ch = (reg >> 3) as usize;
                let sub = reg & 7;
                match sub {
                    0 => {
                        // Bank register (note: hardware writes bank for `(ch + 1) & 15` on DL-1425!)
                        let target_ch = (ch + 1) & 15;
                        self.voices[target_ch].bank = ((word & 0x7FFF) as usize) << 16;
                    }
                    1 => {
                        // Start offset -> triggers/positions voice
                        self.voices[ch].cur_pos_fp12 = (word as u64) << 12;
                        self.voices[ch].enabled = true;
                    }
                    2 => {
                        self.voices[ch].pitch = word;
                    }
                    4 => {
                        self.voices[ch].loop_len = word as usize;
                    }
                    5 => {
                        self.voices[ch].end_addr = word as usize;
                    }
                    6 => {
                        self.voices[ch].volume = word as i16 as i32;
                        if word == 0 {
                            self.voices[ch].enabled = false;
                        }
                    }
                    _ => {}
                }
            }
            0x80..=0x8F => {
                let ch = (reg - 0x80) as usize;
                self.voices[ch].pan = word;
            }
            _ => {}
        }
    }

    pub fn generate_sample(&mut self) -> (i16, i16) {
        if self.sample_rom.is_empty() {
            return (0, 0);
        }
        let rom_len = self.sample_rom.len();
        let step_scale_num = Self::NATIVE_RATE;
        let step_scale_den = self.sample_rate as u64;
        let mut mix_l = 0i64;
        let mut mix_r = 0i64;

        for v in &mut self.voices {
            if !v.enabled || v.volume == 0 || v.pitch == 0 {
                continue;
            }
            let cur_offset = (v.cur_pos_fp12 >> 12) as usize;
            let rom_idx = v.bank.wrapping_add(cur_offset) % rom_len;
            let sample = (self.sample_rom[rom_idx] as i8) as i64;

            // Pan value typically 0x0110 (left) .. 0x0120 (center) .. 0x0130 (right)
            let pan_idx = (v.pan.saturating_sub(0x0110)).min(32) as i64;
            let gain_r = pan_idx * 8; // 0..256
            let gain_l = (32 - pan_idx) * 8; // 256..0

            let amp = (sample * (v.volume as i64)) >> 6;
            mix_l += (amp * gain_l) >> 8;
            mix_r += (amp * gain_r) >> 8;

            let delta_fp12 = ((v.pitch as u64) * step_scale_num) / step_scale_den;
            v.cur_pos_fp12 = v.cur_pos_fp12.wrapping_add(delta_fp12);

            let next_offset = (v.cur_pos_fp12 >> 12) as usize;
            if v.end_addr > 0 && next_offset >= v.end_addr {
                if v.loop_len > 0 && v.loop_len <= v.end_addr {
                    let loop_fp12 = (v.loop_len as u64) << 12;
                    v.cur_pos_fp12 = v.cur_pos_fp12.saturating_sub(loop_fp12);
                } else {
                    v.enabled = false;
                }
            }
        }

        (
            mix_l.clamp(-32767, 32767) as i16,
            mix_r.clamp(-32767, 32767) as i16,
        )
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        state::save(self, out);
    }

    pub fn load_state(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        state::load(self, data)
    }
}

state::fields!(
    QSoundVoice,
    bank,
    cur_pos_fp12,
    pitch,
    loop_len,
    end_addr,
    volume,
    pan,
    enabled
);
state::fields!(QSound, data_hi, data_lo, regs, voices);

impl state::Chip for QSound {
    const TAG: [u8; 4] = *b"QSD1";

    fn config(&self) -> [u64; 3] {
        [
            self.sample_rate as u64,
            Self::NATIVE_RATE,
            self.sample_rom.len() as u64,
        ]
    }

    fn valid(&self) -> bool {
        self.voices.iter().all(|v| {
            v.bank & !0x7fff_0000 == 0
                && u16::try_from(v.loop_len).is_ok()
                && u16::try_from(v.end_addr).is_ok()
                && i16::try_from(v.volume).is_ok()
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Oki6295, QSound, Ym2151, Ym2610};

    #[test]
    fn ym2151_timers_irq_and_fm_output() {
        let mut ym = Ym2151::new(3_579_545, 48_000);
        // Configure Timer A near overflow (1023 -> 64 clocks) and enable Load + IRQ
        ym.write(0, 0x10);
        ym.write(1, 0xFF);
        ym.write(0, 0x11);
        ym.write(1, 0x03);
        ym.write(0, 0x14);
        ym.write(1, 0x05);
        assert!(!ym.irq_active());
        ym.tick_timers(128);
        assert!(ym.irq_active());
        assert_eq!(ym.read_status() & 1, 1);

        // Configure additive algorithm 7 on ch 0, TL=0, AR=31, Key-On all 4 slots
        ym.write(0, 0x20);
        ym.write(1, 0xC7); // L+R, alg 7
        ym.write(0, 0x28);
        ym.write(1, 0x48); // A4 = 440 Hz
        for slot in [0x60, 0x68, 0x70, 0x78] {
            ym.write(0, slot);
            ym.write(1, 0x00); // TL = 0
            ym.write(0, slot + 0x20);
            ym.write(1, 0x1F); // AR = 31
        }
        ym.write(0, 0x08);
        ym.write(1, 0x78); // Key-on ch 0 all 4 ops

        let mut peak = 0i16;
        for _ in 0..200 {
            let (l, r) = ym.generate_sample();
            peak = peak.max(l.saturating_abs()).max(r.saturating_abs());
        }
        assert!(
            peak > 500,
            "expected audible YM2151 FM tone, got peak={peak}"
        );
    }

    #[test]
    fn oki6295_phrase_command_and_adpcm_decode() {
        let mut rom = vec![0u8; 256];
        // Phrase 1 at offset 8: start = 0x000020, stop = 0x000040
        rom[8..14].copy_from_slice(&[0x00, 0x00, 0x20, 0x00, 0x00, 0x40]);
        for b in &mut rom[0x20..=0x40] {
            *b = 0x77; // positive ADPCM delta nibbles
        }
        let mut oki = Oki6295::new(rom, 1_000_000, true, 48_000);
        oki.write_command(0x81); // phrase 1
        oki.write_command(0x10); // voice 0, max volume (atten 0)
        assert_eq!(oki.read_status(), 0x01);

        let mut non_zero = false;
        for _ in 0..100 {
            if oki.generate_sample() != 0 {
                non_zero = true;
            }
        }
        assert!(non_zero);
    }

    #[test]
    fn ym2610_timers_status_ports_and_ssg_adpcm() {
        let mut rom_a = vec![0x66u8; 1024];
        rom_a[0] = 0x77;
        let mut ym = Ym2610::new(rom_a, Vec::new(), 48_000);

        // Enable SSG channel A tone
        ym.write(0, 0x00);
        ym.write(1, 0x40);
        ym.write(0, 0x07);
        ym.write(1, 0x3E); // enable ch A tone
        ym.write(0, 0x08);
        ym.write(1, 0x0F); // max vol

        // Timer A overflow check
        ym.write(0, 0x24);
        ym.write(1, 0xFF);
        ym.write(0, 0x25);
        ym.write(1, 0x03);
        ym.write(0, 0x27);
        ym.write(1, 0x05);
        ym.tick_timers(200);
        assert!(ym.irq_active());
        assert_eq!(ym.read(0) & 1, 1);

        let mut peak = 0i16;
        for _ in 0..64 {
            let (l, _) = ym.generate_sample();
            peak = peak.max(l.saturating_abs());
        }
        assert!(peak > 0);
    }

    #[test]
    fn qsound_ready_bit_and_pcm_playback() {
        let mut rom = vec![0u8; 1024];
        for (i, b) in rom.iter_mut().enumerate() {
            *b = ((i & 31) as i8 * 3) as u8;
        }
        let mut qs = QSound::new(rom, 48_000);
        assert_eq!(qs.read_status(), 0x80);

        // Set pitch = 0x1000 (1.0x), end = 512, vol = 0x1000, start = 0 on ch 0
        qs.write_data_hi(0x10);
        qs.write_data_lo(0x00);
        qs.write_cmd(0x02); // pitch
        qs.write_data_hi(0x02);
        qs.write_data_lo(0x00);
        qs.write_cmd(0x05); // end
        qs.write_data_hi(0x08);
        qs.write_data_lo(0x00);
        qs.write_cmd(0x06); // vol
        qs.write_data_hi(0x00);
        qs.write_data_lo(0x04);
        qs.write_cmd(0x01); // start -> triggers voice!

        let mut peak = 0i16;
        for _ in 0..32 {
            let (l, r) = qs.generate_sample();
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 0);
    }
}
