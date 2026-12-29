//! PGM Z80 upload RAM, three bidirectional latches and the ICS2115.
//! The ICS and Z80 share a 33.8688 MHz crystal. The chip scans one
//! oscillator per 32 clocks, so the pitch depends on the voice count.
use rmame_core::AUDIO_SAMPLE_RATE;
use rmame_z80::{BusZ80, Z80};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Sound {
    pub cpu: Z80,
    pub running: bool,
    pub bus: Ports,
    pub phase: u32,
    pub overrun: u32,
    /// Clocks spent on an instruction which is about to access a port. The
    /// chip gets there first, so that its timers start on the right clock.
    pub port: u32,
    pub sample_phase: u32,
    pub pcm: Vec<i16>,
}

impl Sound {
    pub fn new(samples: Vec<u8>) -> Self {
        Self {
            cpu: Z80::new(),
            running: false,
            bus: Ports {
                ram: vec![0; 65536],
                latches: [0; 3],
                rom: samples.into(),
                chip: Chip::default(),
            },
            phase: 0,
            overrun: 0,
            port: 0,
            sample_phase: 0,
            pcm: Vec::new(),
        }
    }

    pub fn control(&mut self, value: u16) {
        self.running = value == 0x5050;
        self.overrun = 0;
        self.port = 0;
        if self.running {
            self.cpu.reset();
            self.reset_chip();
        }
    }

    pub fn reset_chip(&mut self) {
        // A sound CPU restart clears the ICS registers while its crystal
        // continues to run. A cold board reset starts both clocks at zero.
        let old = &self.bus.chip;
        self.bus.chip = Chip {
            phase: old.phase * 1024 / old.period(),
            #[cfg(feature = "mame-reference")]
            batch: old.batch,
            #[cfg(feature = "mame-reference")]
            hasty: old.hasty,
            ..Chip::default()
        };
    }

    pub fn advance(&mut self, pixels: u32) {
        const PIXELS_PER_SECOND: u64 = 10_000_000;
        const Z80_CLOCK: u64 = 8_467_200;
        // Locate each host sample boundary inside this slice. Rounding the
        // boundary to the next CPU slice causes pitch jitter even at 160 pixels.
        let end = self.phase as u64 + pixels as u64 * Z80_CLOCK;
        let rate = AUDIO_SAMPLE_RATE as u64;
        let mut remaining = self.sample_phase as u64 + pixels as u64 * rate;
        let mut elapsed = 0;
        while remaining >= PIXELS_PER_SECOND {
            remaining -= PIXELS_PER_SECOND;
            // Split before multiplying so even a u32::MAX pixel interval fits.
            let tail = (remaining / rate) * Z80_CLOCK + (remaining % rate) * Z80_CLOCK / rate;
            let at = end.saturating_sub(tail);
            let cycles = (at / PIXELS_PER_SECOND) as u32;
            self.run(cycles - elapsed);
            elapsed = cycles;
            let fraction = (at % PIXELS_PER_SECOND) as f64 / PIXELS_PER_SECOND as f64;
            // Each completed host interval outputs the sample held at its
            // leading edge. Latch the interpolated value for the next one.
            let next = self.bus.chip.interpolate(fraction);
            let held = std::mem::replace(&mut self.bus.chip.speaker, next);
            self.pcm.extend_from_slice(&[held; 2]);
        }
        self.run((end / PIXELS_PER_SECOND) as u32 - elapsed);
        self.phase = (end % PIXELS_PER_SECOND) as u32;
        self.sample_phase = remaining as u32;
    }

    fn run(&mut self, mut cycles: u32) {
        // Do not advance the DAC or timers past a sample boundary when an
        // instruction straddles it. Holding the Z80 in reset leaves the ICS live.
        if !self.running {
            self.bus.chip.advance(cycles * 4, &self.bus.rom);
            return;
        }
        while cycles != 0 {
            if self.overrun == 0 {
                if self.port != 0 {
                    let spent = std::mem::take(&mut self.port);
                    // The 68000 may have replaced the instruction by now.
                    let clocks = self.cpu.execute(&mut self.bus);
                    self.overrun = clocks.saturating_sub(spent);
                } else {
                    self.cpu.set_irq_line(self.bus.chip.irq());
                    if let Some(clocks) = self.cpu.port_access(&mut self.bus) {
                        (self.port, self.overrun) = (clocks, clocks);
                    } else {
                        self.overrun = self.cpu.step(&mut self.bus);
                    }
                }
            }
            let used = cycles.min(self.overrun);
            self.bus.chip.advance(used * 4, &self.bus.rom);
            self.overrun -= used;
            cycles -= used;
        }
    }
}

#[derive(Clone)]
pub(crate) struct Ports {
    pub ram: Vec<u8>,
    pub latches: [u8; 3],
    pub chip: Chip,
    rom: Arc<[u8]>,
}

impl BusZ80 for Ports {
    fn read_mem(&mut self, addr: u16) -> u8 {
        self.ram[addr as usize]
    }
    fn write_mem(&mut self, addr: u16, value: u8) {
        self.ram[addr as usize] = value;
    }
    fn read_io(&mut self, addr: u16) -> u8 {
        match addr {
            0x8000..=0x8003 => self.chip.read(addr as u8),
            0x8100..=0x81ff => self.latches[2],
            0x8200..=0x82ff => self.latches[0],
            0x8400..=0x84ff => self.latches[1],
            _ => 0xff,
        }
    }
    fn write_io(&mut self, addr: u16, value: u8) {
        match addr {
            0x8000..=0x8003 => self.chip.write(addr as u8, value),
            0x8100..=0x81ff => self.latches[2] = value,
            0x8200..=0x82ff => self.latches[0] = value,
            0x8400..=0x84ff => self.latches[1] = value,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Timer {
    pub scale: u8,
    pub preset: u8,
    pub period: u32,
    pub phase: u32,
}

impl Timer {
    pub fn reload(&mut self) {
        let period =
            ((self.preset as u32 + 1) * ((self.scale & 31) as u32 + 1)) << (4 + (self.scale >> 5));
        if self.period != period {
            self.phase = 0;
            self.period = period;
        }
    }
    fn tick(&mut self, ticks: u32) -> bool {
        if self.period == 0 {
            return false;
        }
        self.phase += ticks;
        if self.phase < self.period {
            return false;
        }
        self.phase %= self.period;
        true
    }
}

#[derive(Clone)]
pub(crate) struct Chip {
    pub voices: [Voice; 32],
    pub timers: [Timer; 2],
    pub reg: u8,
    pub voice: u8,
    pub last: u8,
    pub enabled: u8,
    pub pending: u8,
    pub voice_irq: bool,
    /// Ticks into MAME's 50 Hz stream update, when imitating its late voice
    /// interrupts. MAME mixes in batches and sees a finished voice at the next
    /// update or register access. The hardware, and this chip, do not wait.
    #[cfg(feature = "mame-reference")]
    pub batch: Option<u32>,
    /// Let the Z80 see a timer up to one of its clocks early, like MAME. That
    /// rounds the end of a timer down by a fraction of a nanosecond and then
    /// runs the Z80 for whole clocks up to it, which is one too few.
    #[cfg(feature = "mame-reference")]
    pub hasty: bool,
    pub phase: u32,
    pub history: [i32; 4],
    pub dac: i32,
    pub speaker: i16,
    pub sum: i32,
    pub count: u8,
}

impl Default for Chip {
    fn default() -> Self {
        Self {
            voices: [Voice::default(); 32],
            timers: [Timer::default(); 2],
            reg: 0,
            voice: 0,
            last: 31,
            enabled: 0,
            pending: 0,
            voice_irq: false,
            #[cfg(feature = "mame-reference")]
            batch: None,
            #[cfg(feature = "mame-reference")]
            hasty: false,
            phase: 0,
            history: [0; 4],
            dac: 0,
            speaker: 0,
            sum: 0,
            count: 0,
        }
    }
}

#[cfg(feature = "mame-reference")]
const BATCH_TICKS: u32 = 33_868_800 / 50;

impl Chip {
    fn irq(&self) -> bool {
        self.pending() & self.enabled != 0 || self.voice_irq
    }

    fn pending(&self) -> u8 {
        #[cfg(feature = "mame-reference")]
        if self.hasty {
            return self.pending | self.almost_due();
        }
        self.pending
    }

    #[cfg(feature = "mame-reference")]
    fn almost_due(&self) -> u8 {
        let due = |t: &Timer| t.period != 0 && t.phase + 4 >= t.period;
        u8::from(due(&self.timers[0])) | u8::from(due(&self.timers[1])) << 1
    }

    pub fn period(&self) -> u32 {
        (self.last as u32 + 1) * 32
    }

    pub fn divisor(&self) -> u32 {
        // Fewer active voices raise the DAC rate above the host rate.
        1 + 33_868_800 / (self.period() * AUDIO_SAMPLE_RATE)
    }

    pub fn interpolate(&self, fractional_cycle: f64) -> i16 {
        // Four-point Lagrange interpolation, two samples behind the DAC.
        // Both output pins go to the PGM's mono speaker at 0.1 gain each.
        let period = self.period() as f64;
        let p = (self.count as f64 + (self.phase as f64 + fractional_cycle * 4.) / period)
            / self.divisor() as f64;
        let [a, b, c, d] = self.history.map(f64::from);
        let mid = (b * (1. - p) + c * p) * (1. + p) * (2. - p);
        let edge = (a * (2. - p) + d * (1. + p)) * p * (1. - p);
        ((3. * mid - edge) / 60.)
            .round()
            .clamp(i16::MIN as f64, i16::MAX as f64) as i16
    }

    fn advance(&mut self, ticks: u32, rom: &[u8]) {
        for (i, timer) in self.timers.iter_mut().enumerate() {
            if timer.tick(ticks) {
                self.pending |= 1 << i;
            }
        }
        self.phase += ticks;
        #[cfg(feature = "mame-reference")]
        if let Some(elapsed) = &mut self.batch {
            *elapsed += ticks;
            if *elapsed >= BATCH_TICKS {
                *elapsed -= BATCH_TICKS;
                self.publish_voice_irq();
            }
        }
        let period = self.period();
        while self.phase >= period {
            self.phase -= period;
            let mut mix = 0;
            let mut ended = false;
            for voice in &mut self.voices[..=self.last as usize] {
                if voice.on {
                    mix += voice.next(rom);
                    ended |= voice.interrupting();
                }
            }
            #[cfg(feature = "mame-reference")]
            let ended = ended && self.batch.is_none();
            self.voice_irq |= ended;
            // A register write cannot change the DAC sample already being
            // held. The newly mixed value begins at this scan boundary.
            self.sum += std::mem::replace(&mut self.dac, mix);
            self.count += 1;
            if self.count as u32 == self.divisor() {
                self.history.rotate_left(1);
                self.history[3] = self.sum / self.count as i32;
                self.sum = 0;
                self.count = 0;
            }
        }
    }

    fn publish_voice_irq(&mut self) {
        self.voice_irq = self.voices.iter().any(Voice::interrupting);
    }

    fn ack_voice(&mut self) -> u16 {
        let mut result = 0xff00;
        for (i, v) in self.voices[..=self.last as usize].iter_mut().enumerate() {
            if (v.reg[0] | v.reg[13]) & 0x8000 != 0 {
                result = 0xe000 | ((i as u16) << 8);
                result &= !(v.reg[0] & 0x8000);
                result &= !((v.reg[13] & 0x8000) >> 1);
                v.reg[0] &= 0x7fff;
                v.reg[13] &= 0x7fff;
                break;
            }
        }
        self.publish_voice_irq();
        result
    }

    fn read(&mut self, port: u8) -> u8 {
        #[cfg(feature = "mame-reference")]
        if port != 1 {
            self.publish_voice_irq();
        }
        if port == 0 {
            if !self.irq() {
                return 0;
            }
            // The oscillator status bit excludes volume-envelope interrupts.
            let wave_irq = self.voices[..=self.last as usize]
                .iter()
                .any(|v| v.reg[0] & 0x8000 != 0);
            return 0x80
                | u8::from(self.enabled != 0 && self.pending() != 0)
                | (u8::from(wave_irq) << 1);
        }
        if port == 1 {
            return self.reg;
        }
        let n = (self.reg & 1) as usize;
        let value = match self.reg {
            0x0e => self.last as u16,
            0x0f => self.ack_voice(),
            0x40 | 0x41 => {
                self.pending &= !(1 << n);
                self.timers[n].preset as u16
            }
            0x43 | 0x4a => self.pending() as u16,
            0x4b => 0x80,
            0x4c => 1,
            0x00..=0x12 => self.voices[self.voice as usize].read(self.reg as usize),
            _ => 0,
        };
        if port == 3 {
            (value >> 8) as u8
        } else {
            value as u8
        }
    }

    fn write(&mut self, port: u8, data: u8) {
        if port == 1 {
            self.reg = data;
            return;
        }
        if port < 2 {
            return;
        }
        #[cfg(feature = "mame-reference")]
        self.publish_voice_irq();
        match self.reg {
            0x0e if port == 3 => {
                if self.last != data & 31 {
                    let old_period = self.period();
                    self.last = data & 31;
                    self.phase = self.phase * self.period() / old_period;
                    self.sum = 0;
                    self.count = 0;
                }
            }
            0x40..=0x43 if port == 2 => {
                let t = &mut self.timers[(self.reg & 1) as usize];
                if self.reg < 0x42 {
                    t.preset = data;
                } else {
                    t.scale = data;
                }
                t.reload();
            }
            0x4a if port == 2 => self.enabled = data,
            0x4f if port == 2 => self.voice = data % (self.last + 1),
            0x00..=0x12 => {
                self.voices[self.voice as usize].write(self.reg as usize, port == 3, data);
                if matches!(self.reg, 0 | 13) {
                    self.publish_voice_irq();
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Voice {
    pub reg: [u16; 19],
    pub volume: u32,
    pub on: bool,
}

impl Default for Voice {
    fn default() -> Self {
        let mut reg = [0; 19];
        reg[0] = 0x0200;
        reg[12] = 0x7f00;
        reg[13] = 0x0100;
        Self {
            reg,
            volume: 0,
            on: false,
        }
    }
}

// Q20.12 sample cursors retain the fractional excess at a loop boundary.
fn advance_cursor(value: u32, step: u32, start: u32, end: u32, ctrl: &mut u16) -> u32 {
    let reverse = *ctrl & 0x4000 != 0;
    let next = if reverse {
        value as i64 - step as i64
    } else {
        value as i64 + step as i64
    };
    let excess = if reverse {
        start as i64 - next
    } else {
        next - end as i64
    };
    if excess < 0 {
        return next as u32;
    }
    if *ctrl & 0x2000 != 0 {
        *ctrl |= 0x8000;
    }
    if *ctrl & 0x800 == 0 {
        *ctrl |= 0x200;
        return if reverse { start } else { end };
    }
    if *ctrl & 0x1000 != 0 {
        *ctrl ^= 0x4000;
    }
    if *ctrl & 0x4000 != 0 {
        end.wrapping_sub(excess as u32)
    } else {
        start.wrapping_add(excess as u32)
    }
}

fn gain(index: u32, pan: u8) -> i32 {
    if pan == 0 {
        return 0;
    }
    let level = index.saturating_sub(16 - pan.ilog2());
    let exponent = level >> 8;
    let mantissa = level & 255;
    if exponent == 0 {
        (mantissa >> 7) as i32
    } else {
        (((256 + mantissa) << (exponent - 1)).div_ceil(256)) as i32
    }
}

impl Voice {
    fn interrupting(&self) -> bool {
        self.reg[0] & 0xa000 == 0xa000 || self.reg[13] & 0xa000 == 0xa000
    }
    fn read(&self, n: usize) -> u16 {
        match n {
            0 => (self.reg[0] & !0x800) | ((self.on as u16) << 11),
            6 => self.reg[6] >> 8,
            9 => (self.volume >> 10) as u16,
            13 => 0x100 | ((self.reg[13] & 0x2000) << 2),
            _ => self.reg[n],
        }
    }
    fn write(&mut self, n: usize, high: bool, data: u8) {
        let mask = match n {
            0 | 13 => 0x7f00,
            1 => 0xfffe,
            2 | 4 | 9 | 10 => 0xffff,
            7 | 8 => 0x00ff,
            11 => 0xfff8,
            _ => 0xff00,
        } & if high { 0xff00 } else { 0xff };
        let value = if high {
            (data as u16) << 8
        } else {
            data as u16
        };
        self.reg[n] = (self.reg[n] & !mask) | (value & mask);
        if n == 9 {
            self.volume = (self.reg[9] as u32) << 10;
        }
        if n == 16 && high {
            self.on = data == 0;
            if data == 15 {
                self.reg[0] |= 0x200;
                self.reg[13] |= 0x200;
            }
        }
    }
    fn address(&self, n: usize) -> u32 {
        (self.reg[n] as u32) << 16 | self.reg[n + 1] as u32
    }

    fn next(&mut self, rom: &[u8]) -> i32 {
        let conf = self.reg[0];
        if conf & 0x200 != 0 {
            return 0;
        }
        let current = self.address(10);
        let base = ((self.reg[17] as usize >> 8) & 15) << 20;
        let byte = |n: usize| rom.get(base | (n & 0xfffff)).copied().unwrap_or(0xff);
        let sample = |n: usize| -> i32 {
            let b = byte(n);
            if conf & 0x100 != 0 {
                let code = !b;
                let magnitude = ((132 + 8 * (code & 15) as i32) << ((code >> 4) & 7)) - 132;
                if b & 128 != 0 { -magnitude } else { magnitude }
            } else if conf & 0x400 != 0 {
                (b as i8 as i32) << 8
            } else {
                i16::from_le_bytes([b, byte(n + 1)]) as i32
            }
        };
        let pos = (current >> 12) as usize;
        let s = sample(pos);
        let step = self.reg[1] as u32 * 4;
        let start = self.address(2);
        let end = self.address(4);
        let left = if conf & 0x4000 != 0 {
            current.wrapping_sub(start)
        } else {
            end.wrapping_sub(current)
        };
        let t = sample(if conf & 0x500 != 0 {
            pos + 1
        } else if conf & 0x1800 == 0x0800 && left < step {
            (start >> 12) as usize
        } else {
            pos + 2
        });
        let signal = s + (((t - s) * ((current & 0xff8) as i32)) >> 12);
        let level = (self.volume >> 14) & 0xfff;
        let pan = (self.reg[12] >> 8) as u8;
        let mixed = ((signal * gain(level, pan)) >> 15) + ((signal * gain(level, 255 - pan)) >> 15);

        let next = advance_cursor(current, step, start, end, &mut self.reg[0]);
        self.reg[10] = (next >> 16) as u16;
        self.reg[11] = next as u16;
        if self.reg[0] & 0x200 != 0 {
            self.on = false;
        }
        self.advance_envelope();
        mixed
    }

    fn advance_envelope(&mut self) {
        let control = self.reg[13];
        if control & 0x0300 != 0 {
            return;
        }
        let rate = u32::from(self.reg[6] >> 8);
        let mode = self.reg[18] >> 8;
        let step = if mode & 3 == 2 {
            rate << 10
        } else {
            // Q10 fractional factors, round(1024 * 2^(i/32)).
            const EXP: [u32; 32] = [
                1024, 1046, 1069, 1093, 1117, 1141, 1166, 1192, 1218, 1244, 1272, 1300, 1328, 1357,
                1387, 1417, 1448, 1480, 1512, 1545, 1579, 1614, 1649, 1685, 1722, 1760, 1798, 1838,
                1878, 1919, 1961, 2004,
            ];
            let exponent = rate + u32::from(mode & 1) * 256;
            (EXP[(rate & 31) as usize] << (exponent >> 5)) >> 10
        };
        let start = u32::from(self.reg[7]) << 18;
        let end = u32::from(self.reg[8]) << 18;
        let reverse = control & 0x4000 != 0;
        let left = if reverse {
            self.volume = self.volume.wrapping_sub(step);
            self.volume.wrapping_sub(start)
        } else {
            self.volume = self.volume.wrapping_add(step);
            end.wrapping_sub(self.volume)
        };
        if left as i32 > 0 {
            return;
        }
        if control & 0x2000 != 0 {
            self.reg[13] |= 0x8000;
        }
        // Match the ICS2115 model's distinct boundary behaviour. In 8-bit
        // mode the IRQ still fires, but the accumulator keeps running.
        if self.reg[0] & 0x400 != 0 {
            return;
        }
        if control & 0x800 == 0 {
            self.reg[13] |= 0x100;
            return;
        }
        // The envelope loop adds the raw increment once at the crossing.
        let excess = rate.wrapping_sub(left);
        let reflect = control & 0x1000 != 0;
        self.volume = if reverse ^ reflect {
            end.wrapping_sub(excess)
        } else {
            start.wrapping_add(excess)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(c: &mut Chip, reg: u8, value: u16) {
        c.write(1, reg);
        c.write(2, value as u8);
        c.write(3, (value >> 8) as u8);
    }

    #[test]
    fn timers_have_independent_masks_and_read_to_clear() {
        let mut c = Chip::default();
        put(&mut c, 0x40, 3);
        put(&mut c, 0x41, 7);
        put(&mut c, 0x4a, 2);
        c.advance(64, &[]);
        assert_eq!(c.pending, 1);
        assert!(!c.irq());
        c.advance(64, &[]);
        assert_eq!(c.read(0), 0x81);
        c.write(1, 0x41);
        assert_eq!(c.read(2), 7);
        assert!(!c.irq());
        assert_eq!(c.pending, 1);
        put(&mut c, 0x4a, 1);
        assert!(c.irq());
        c.write(1, 0x40);
        assert_eq!(c.read(2), 3);
        assert!(!c.irq());
    }

    #[test]
    fn single_voice_signed_samples_raise_end_interrupt_at_the_programmed_address() {
        let mut c = Chip::default();
        put(&mut c, 0x0e, 0);
        put(&mut c, 0x00, 0x2400);
        put(&mut c, 0x01, 0x400);
        put(&mut c, 0x05, 0x2000);
        put(&mut c, 0x09, 0xffff);
        put(&mut c, 0x10, 0);
        c.advance(32, &[0x7f, 0x80]);
        assert_eq!(c.sum, 0);
        assert!(c.dac > 0 && !c.irq());
        c.advance(32, &[0x7f, 0x80]);
        assert!(c.sum > 0 && c.dac < 0 && c.irq());
        c.write(1, 15);
        assert_eq!(c.read(3), 0x60);
        assert!(!c.irq());
        assert_eq!(c.read(3), 0xff);
        c.advance(32, &[]);
        assert_eq!(c.dac, 0);
        assert!(c.sum < 0);
    }

    #[test]
    fn bidirectional_loop_preserves_fractional_overshoot() {
        let mut control = 0x1800;
        let a = advance_cursor(9, 3, 2, 10, &mut control);
        assert_eq!(a, 8);
        assert_eq!(control, 0x5800);
        let b = advance_cursor(a, 7, 2, 10, &mut control);
        assert_eq!(b, 3);
        assert_eq!(control, 0x1800);
    }

    fn loopback(last: u8, running: bool) -> Sound {
        let mut sound = Sound::new(vec![40, 180, 65, 219]);
        if running {
            sound.bus.ram[0] = 0x76; // HALT
            sound.control(0x5050);
        }
        let c = &mut sound.bus.chip;
        put(c, 0x0e, u16::from(last) << 8);
        put(c, 0, 0x0c00);
        put(c, 1, 0x0400);
        put(c, 5, 0x4000);
        put(c, 9, 0xffff);
        put(c, 16, 0);
        sound
    }

    #[test]
    fn host_output_is_independent_of_slice_size_and_cpu_halt() {
        for (last, divisor) in [(31, 1), (23, 1), (15, 2), (0, 23)] {
            let mut sound = loopback(last, false);
            sound.advance(25_000);
            assert_eq!(sound.pcm.len(), 2 * 120);
            assert!(sound.pcm.iter().any(|s| *s != 0));
            let c = &sound.bus.chip;
            assert_eq!(c.divisor(), divisor);
            let scans = 84_672 / c.period();
            assert_eq!(c.phase, 84_672 % c.period());
            assert_eq!(c.voices[0].address(10), (scans % 4) << 12);
            for slice in [1, 37, 160, 639] {
                let mut other = loopback(last, true);
                let mut remaining = 25_000;
                while remaining > 0 {
                    let part = remaining.min(slice);
                    other.advance(part);
                    remaining -= part;
                }
                assert_eq!(sound.pcm, other.pcm);
            }
        }
    }

    #[test]
    fn changing_scan_length_keeps_the_clock_but_discards_a_partial_average() {
        let mut sound = loopback(31, false);
        let c = &mut sound.bus.chip;
        c.advance(512, &sound.bus.rom);
        put(c, 14, 0);
        assert_eq!(c.phase, 16);
        c.advance(16, &sound.bus.rom);
        assert_eq!(c.count, 1);
        assert_ne!(c.dac, 0);
        put(c, 14, 23 << 8);
        assert_eq!((c.sum, c.count), (0, 0));
        c.advance(767, &sound.bus.rom);
        assert_eq!(c.voices[0].address(10), 0x1000);
        c.advance(1, &sound.bus.rom);
        assert_eq!(c.voices[0].address(10), 0x2000);
        assert!(c.history[3] > 0 && c.dac < 0);
    }

    #[test]
    fn resampler_follows_a_ramp_and_saturates_only_at_the_speaker() {
        let mut c = Chip {
            history: [-1000, 0, 1000, 2000],
            phase: 512,
            ..Chip::default()
        };
        assert_eq!(c.interpolate(0.), 50);
        c.history = [400_000; 4];
        assert_eq!(c.interpolate(0.), i16::MAX);
        c.history = [-400_000; 4];
        assert_eq!(c.interpolate(0.), i16::MIN);
        // An extreme pair may cancel before saturation.
        c.history = [0, -900_000, 900_000, 0];
        assert_eq!(c.interpolate(0.), 0);
    }

    #[test]
    fn pcm_wraps_inside_its_bank_and_interpolates_to_the_loop_start() {
        let mut v = Voice::default();
        v.write(9, true, 0xf0);
        v.write(9, false, 0x90);
        v.write(12, true, 255); // one pin, gain 1/2
        v.write(17, true, 0x11); // 24-bit address bus, bank 1
        v.reg[0] = 0x0800;
        v.reg[1] = 0x400;
        v.reg[5] = 0x3000;
        v.reg[11] = 0x2800;
        let mut rom = vec![0; 2 << 20];
        let base = 1 << 20;
        for (offset, value) in [(0, 1000i16), (2, 3000), (4, 8000)] {
            rom[base + offset..base + offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(v.next(&rom), 1000);
        assert_eq!(v.address(10), 0x800);
        v.reg[0] = 0;
        v.reg[10] = 0xffff;
        v.reg[11] = 0xf000;
        rom[base] = 0x20;
        rom[2 * base - 1] = 0x10;
        assert_eq!(v.next(&rom), 0x2010 / 2);
        v.reg[0] = 0x100; // mu-law
        v.reg[10] = 0;
        v.reg[11] = 0;
        rom[base] = 0;
        assert_eq!(v.next(&rom), 16_062);
        rom[base + 1] = 128;
        assert_eq!(v.next(&rom), -16_062);
    }

    #[test]
    fn envelope_irq_has_its_own_acknowledgement_and_boundary_rules() {
        for (format, done) in [(0, true), (0x0400, false)] {
            let mut c = Chip::default();
            put(&mut c, 0, format);
            put(&mut c, 5, 0x1000);
            put(&mut c, 6, 3 << 8);
            put(&mut c, 8, 1);
            put(&mut c, 9, 255);
            put(&mut c, 13, 0x2000);
            put(&mut c, 18, 2 << 8);
            put(&mut c, 16, 0);
            c.advance(1024, &[0; 4]);
            assert_eq!(c.voices[0].read(9), 258);
            assert_eq!(c.voices[0].reg[13] & 0x100 != 0, done);
            assert_eq!(c.read(0), 0x80);
            c.write(1, 15);
            assert_eq!(c.read(3), 0xa0);
            assert!(!c.irq());
            c.advance(1024, &[0; 4]);
            assert_eq!(c.voices[0].read(9), if done { 258 } else { 261 });
        }
    }

    #[test]
    fn exponential_ramp_and_loop_keep_the_fractional_accumulator() {
        let mut v = Voice::default();
        v.reg[6] = 0x2000;
        v.reg[8] = 1;
        v.reg[13] = 0;
        v.advance_envelope();
        assert_eq!(v.volume, 2);
        v.reg[18] = 0x100;
        v.advance_envelope();
        assert_eq!(v.volume, 514);
        v.reg[13] = 0x0800;
        v.volume = (1 << 18) - 4;
        v.advance_envelope();
        assert_eq!(v.volume, 508 + 32);
        v.reg[13] = 0x4800;
        v.advance_envelope();
        assert_eq!(v.volume, 28);
        v.advance_envelope();
        assert_eq!(v.volume, (1 << 18) - 484 - 32);
    }

    #[test]
    fn restart_preserves_the_scan_clock_but_cold_reset_clears_it() {
        use rmame_core::Machine;
        let meta = crate::find_pgm_machine("pgm").unwrap();
        let mut machine = crate::PgmMachine::new(meta, Default::default());
        machine.bus.sound = loopback(31, false);
        let sound = &mut machine.bus.sound;
        sound.advance(1250);
        // No register write can affect a sample that's already in progress.
        assert_eq!(sound.pcm[..6], [0; 6]);
        assert_ne!(sound.pcm[6], 0);
        let phase = sound.bus.chip.phase;
        assert_ne!(phase, 0);
        sound.control(0x5050);
        assert_eq!(sound.bus.chip.phase, phase);
        assert!(!sound.bus.chip.voices[0].on);
        assert_eq!((sound.bus.chip.dac, sound.bus.chip.speaker), (0, 0));

        machine.reset();
        let sound = &machine.bus.sound;
        assert_eq!(sound.bus.chip.phase, 0);
        assert!(sound.pcm.is_empty());
        assert!(!sound.running);
    }

    /// A Z80 about to write the high half of a timer's period, OUT (C),A.
    fn starting_a_timer() -> Sound {
        let mut sound = Sound::new(Vec::new());
        sound.bus.ram[..3].copy_from_slice(&[0xed, 0x79, 0x76]);
        sound.control(0x5050);
        sound.cpu.a = 9;
        (sound.cpu.b, sound.cpu.c) = (0x80, 2);
        sound.bus.chip.write(1, 0x40);
        sound
    }

    #[test]
    fn a_timer_starts_at_the_port_cycle_and_not_with_the_instruction() {
        // Eight clocks of fetches come before the port cycle of OUT (C),A.
        for clocks in 1..=12 {
            let mut sound = starting_a_timer();
            // One clock at a time, or all at once.
            let mut whole = sound.clone();
            for _ in 0..clocks {
                sound.run(1);
            }
            whole.run(clocks);
            for sound in [&sound, &whole] {
                let timer = &sound.bus.chip.timers[0];
                assert_eq!(timer.period != 0, clocks > 8, "{clocks}");
                assert_eq!(timer.phase, clocks.saturating_sub(8) * 4, "{clocks}");
            }
        }
        let mut sound = starting_a_timer();
        sound.run(12);
        assert_eq!((sound.cpu.total_cycles, sound.overrun), (12, 0));
        // A new program can arrive between the fetch and the port cycle.
        let mut sound = starting_a_timer();
        sound.run(5);
        sound.bus.ram[..2].fill(0);
        sound.run(20);
        assert_eq!(sound.bus.chip.timers[0].period, 0);
        assert!(sound.cpu.halted && sound.overrun < 8);
    }

    #[test]
    fn a_state_can_be_saved_between_the_fetch_and_the_port_cycle() {
        let meta = crate::find_pgm_machine("pgm").unwrap();
        let mut machine = crate::PgmMachine::new(meta, Default::default());
        machine.bus.sound = starting_a_timer();
        machine.bus.sound.run(5);
        assert_eq!((machine.bus.sound.port, machine.bus.sound.overrun), (8, 3));
        let saved = machine.encode().unwrap();
        machine.bus.sound.run(100);
        let expected = machine.encode().unwrap();
        machine.restore(&saved).unwrap();
        machine.bus.sound.run(100);
        assert_eq!(machine.encode().unwrap(), expected);
        assert_eq!(
            machine.bus.sound.bus.chip.timers[0].phase,
            (105 - 8) * 4 % 160
        );
    }

    #[test]
    fn older_snapshots_initialize_held_samples_and_invalid_levels_are_atomic() {
        let meta = crate::find_pgm_machine("pgm").unwrap();
        let mut machine = crate::PgmMachine::new(meta, Default::default());
        let c = &mut machine.bus.sound.bus.chip;
        c.history = [-12340; 4];
        c.dac = 515;
        c.speaker = 17;
        let saved = machine.encode().unwrap();
        // Locate this synthetic mix so the test need not encode unrelated
        // offsets into the board's CPU, video or RTC state.
        let marker = (-12340_i32).to_le_bytes().repeat(4);
        let at = saved
            .windows(marker.len())
            .position(|x| x == marker)
            .unwrap();
        let latch = at + marker.len() + 4 + 1;
        let mut data = saved[..saved.len() - 4].to_vec();
        let with_crc = |mut data: Vec<u8>| {
            data.extend(rmame_core::crc32_ieee(&data).to_le_bytes());
            data
        };
        data[latch..latch + 4].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(machine.restore(&with_crc(data.clone())).is_err());
        assert_eq!(machine.encode().unwrap(), saved);
        data.drain(latch..latch + 6);
        data[3] = 2;
        machine.restore(&with_crc(data.clone())).unwrap();
        let c = &machine.bus.sound.bus.chip;
        assert_eq!((c.dac, c.speaker), (-12340, -1234));

        data.splice(at..latch, 321_i16.to_le_bytes());
        data[3] = 1;
        machine.restore(&with_crc(data)).unwrap();
        let c = &machine.bus.sound.bus.chip;
        assert_eq!((c.dac, c.speaker), (3210, 321));
    }

    #[test]
    fn snapshot_preserves_partial_decimation_and_instruction_remainder() {
        let meta = crate::find_pgm_machine("pgm").unwrap();
        let mut machine = crate::PgmMachine::new(meta, Default::default());
        machine.bus.sound = loopback(0, true);
        machine.bus.sound.advance(800);
        let z = &machine.bus.sound;
        assert_ne!(z.overrun, 0);
        assert_ne!(z.bus.chip.count, 0);
        assert_ne!(z.bus.chip.sum, 0);
        let saved = machine.encode().unwrap();
        machine.bus.sound.advance(50_000);
        let result = machine.encode().unwrap();
        machine.restore(&saved).unwrap();
        for _ in 0..500 {
            machine.bus.sound.advance(100);
        }
        assert_eq!(machine.encode().unwrap(), result);
    }
}
