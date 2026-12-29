//! 4 MHz FM parts on the CAVE Z80 sound boards. The OPN uses the same
//! four-operator, SSG and timer blocks as the existing OPNB core. At the
//! default prescale 4 MHz / 72 and 8 MHz / 144 are the same FM clock.

use super::{CoreError, Reader, invalid};
use rmame_core::AUDIO_SAMPLE_RATE;
use rmame_sound::{Ym2151, Ym2610};

#[derive(Clone)]
enum Synth {
    Opm(Box<Ym2151>),
    Opn {
        core: Box<Ym2610>,
        selected: u8,
        // Multiplier relative to the reset prescale of six.
        rate: u8,
    },
}

#[derive(Clone)]
pub(super) struct Yamaha {
    synth: Synth,
    busy: u8,
}

impl Yamaha {
    pub(super) fn new(opn: bool) -> Self {
        let synth = if opn {
            let mut core = Box::new(Ym2610::new(Vec::new(), Vec::new(), AUDIO_SAMPLE_RATE));
            // Route the three FM voices to one leg so that the board's
            // independent FM and SSG amplifier gains can be applied below.
            for (port, reg) in [(0, 0xb5), (0, 0xb6), (2, 0xb5)] {
                core.write(port, reg);
                core.write(port + 1, 0x80);
            }
            core.write(0, 0);
            Synth::Opn {
                core,
                selected: 0,
                rate: 1,
            }
        } else {
            Synth::Opm(Box::new(Ym2151::new(4_000_000, AUDIO_SAMPLE_RATE)))
        };
        Self { synth, busy: 0 }
    }

    pub(super) fn read(&self, port: u8) -> u8 {
        let busy = if self.busy != 0 { 0x80 } else { 0 };
        match &self.synth {
            Synth::Opm(chip) if port & 1 != 0 => chip.read_status() | busy,
            Synth::Opm(_) => 0xff,
            Synth::Opn { core, .. } if port & 1 == 0 => (core.read(0) & 3) | busy,
            Synth::Opn { core, selected, .. } if *selected < 16 => core.read(1),
            Synth::Opn { .. } => 0,
        }
    }

    pub(super) fn write(&mut self, port: u8, data: u8) {
        match &mut self.synth {
            Synth::Opm(chip) => {
                chip.write(port, data);
                if port & 1 != 0 {
                    self.busy = 64;
                }
            }
            Synth::Opn {
                core,
                selected,
                rate,
            } => {
                if port & 1 == 0 {
                    *selected = data;
                    // The prescaler latches on the address write alone.
                    match data {
                        0..=15 => core.write(0, data),
                        0x2d => *rate = 1,
                        0x2e if *rate == 1 => *rate = 2,
                        0x2f => *rate = 3,
                        _ => {}
                    }
                    return;
                }
                self.busy = 192 / *rate;
                // YM2203's three FM channels occupy OPNB slots 1, 2, 5.
                // No access to the OPNB PCM registers is exposed.
                let (port, reg, value) = match *selected {
                    0x00..=0x0f | 0x24..=0x27 => (0, *selected, data),
                    0x28 if data & 3 != 3 => {
                        (0, 0x28, (data & 0xf0) | [1, 2, 5][(data & 3) as usize])
                    }
                    0x30..=0x9f | 0xa0..=0xa6 | 0xb0..=0xb2 => match *selected & 3 {
                        0 | 1 => (0, *selected + 1, data),
                        2 => (2, *selected - 1, data),
                        _ => return,
                    },
                    _ => return,
                };
                core.write(port, reg);
                core.write(port + 1, value);
            }
        }
    }

    pub(super) fn tick(&mut self, clocks: u32) -> bool {
        self.busy = u32::from(self.busy).saturating_sub(clocks) as u8;
        match &mut self.synth {
            Synth::Opm(chip) => {
                chip.tick_timers(clocks);
                chip.irq_active()
            }
            Synth::Opn { core, rate, .. } => {
                core.tick_timers(clocks * u32::from(*rate));
                core.irq_active()
            }
        }
    }

    pub(super) fn sample(&mut self, gain: i32) -> i32 {
        match &mut self.synth {
            Synth::Opm(chip) => {
                let (l, r) = chip.generate_sample();
                (i32::from(l) + i32::from(r)) * gain / 10
            }
            Synth::Opn { core, rate, .. } => {
                let mut mix = 0;
                for _ in 0..*rate {
                    let (combined, ssg) = core.generate_sample();
                    // The OPNB drops the lowest bit of the FM sum. The OPN keeps
                    // it, and its converter clips at 16 bits.
                    let fm = (i32::from(combined) - i32::from(ssg)) * 2;
                    let fm = fm.clamp(-0x8000, 0x7fff);
                    // The OPNB core mixes its three SSG channels at 2/3 x 6/7.
                    // This board takes each of them at 1/5, or 7/20 of that mix.
                    mix += fm * gain * 2 + i32::from(ssg) * 7;
                }
                mix / (20 * i32::from(*rate))
            }
        }
    }

    pub(super) fn save(&self, out: &mut Vec<u8>) {
        out.push(self.busy);
        match &self.synth {
            Synth::Opm(chip) => chip.save_state(out),
            Synth::Opn {
                core,
                selected,
                rate,
            } => {
                out.extend_from_slice(&[*selected, *rate]);
                core.save_state(out);
            }
        }
    }

    pub(super) fn load(&mut self, input: &mut Reader<'_>) -> Result<(), CoreError> {
        self.busy = input.byte()?;
        match &mut self.synth {
            Synth::Opm(chip) => {
                if self.busy > 64 {
                    return Err(invalid());
                }
                chip.load_state(&mut input.0)
            }
            Synth::Opn {
                core,
                selected,
                rate,
            } => {
                *selected = input.byte()?;
                *rate = input.byte()?;
                if self.busy > 192 || !(1..=3).contains(rate) {
                    return Err(invalid());
                }
                core.load_state(&mut input.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(chip: &mut Yamaha, reg: u8, value: u8) {
        chip.write(0, reg);
        chip.write(1, value);
    }

    #[test]
    fn opm_and_opn_busy_and_timer_interrupts_use_distinct_ports() {
        for (opn, base, port, period, busy) in [(false, 0x10, 1, 64, 64), (true, 0x24, 0, 72, 192)]
        {
            let mut chip = Yamaha::new(opn);
            let control = if opn { 0x27 } else { 0x14 };
            write(&mut chip, base, 255);
            write(&mut chip, base + 1, 3);
            write(&mut chip, control, 5);
            assert_eq!(chip.read(port), 0x80);
            assert!(!chip.tick(period - 1));
            assert!(chip.tick(1));
            assert_eq!(chip.read(port) & 1, 1);
            chip.tick(busy - period);
            assert_eq!(chip.read(port), 1);
            write(&mut chip, control, 0x10);
            assert!(!chip.tick(busy));
            assert_eq!(chip.read(port), 0);
        }
    }

    #[test]
    fn opn_parts_reach_the_speaker_at_the_board_levels() {
        let rms = |writes: &[(u8, u8)]| {
            let mut chip = Yamaha::new(true);
            for &(reg, value) in writes {
                write(&mut chip, reg, value);
            }
            // The mean of the SSG settles within the first half second.
            let heard = (0..48_000).map(|_| chip.sample(8)).skip(24_000);
            (heard.map(|v| f64::from(v).powi(2)).sum::<f64>() / 24_000.0).sqrt()
        };
        // One square wave of 500 Hz. The chip's loudest step is 16382.
        let ssg = rms(&[(0, 250), (7, 0x3e), (8, 15)]) / (16382.0 / 2.0);
        assert!((ssg - 0.2).abs() < 0.004, "{ssg}");
        // One operator at full level is a sine wave over 14 bits.
        let fm = rms(&[
            (0x3c, 1),
            (0x4c, 0),
            (0x5c, 31),
            (0xa4, 0x23),
            (0xa0, 0x40),
            (0xb0, 7),
            (0x28, 0x80),
        ]) / (8191.0 / 2f64.sqrt());
        assert!((fm - 0.8).abs() < 0.008, "{fm}");
    }

    #[test]
    fn opn_ssg_readback_and_all_three_fm_channels() {
        for ch in 0..3 {
            let mut chip = Yamaha::new(true);
            write(&mut chip, 1, 5);
            assert_eq!(chip.read(1), 5);
            // Single-operator test signal. No sample ROMs are installed.
            for (r, v) in [
                (0x3c, 1),
                (0x4c, 0),
                (0x5c, 31),
                (0xa4, 0x23),
                (0xa0, 0x40),
                (0xb0, 7),
            ] {
                write(&mut chip, r + ch, v);
            }
            write(&mut chip, 0x28, 0x80 | ch);
            assert!((0..128).any(|_| chip.sample(8) != 0));
        }
    }
}
