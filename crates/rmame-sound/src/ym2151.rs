use crate::{
    fm::{Channel, Fm, Setup, Timers, Voice},
    legacy,
    resample::Stream,
    state::{self, Binary},
    tables::NOTE_STEPS,
};
use rmame_core::CoreError;

/// Chip clocks for each sample.
const DIVIDER: u32 = 64;

/// The low frequency oscillator and the noise generator that can feed it.
#[derive(Debug, Clone)]
struct Lfo {
    position: u32,
    /// The present tremolo in envelope steps.
    tremolo: u16,
    /// The noise shift register, 17 bits above its latest eight outputs.
    shift: u32,
    noise_count: u8,
    noise: bool,
    noise_wave: [u8; 256],
}
state::fields!(
    Lfo,
    position,
    tremolo,
    shift,
    noise_count,
    noise,
    noise_wave
);

impl Default for Lfo {
    fn default() -> Self {
        Self {
            position: 0,
            tremolo: 0,
            shift: 1,
            noise_count: 0,
            noise: false,
            noise_wave: [0; 256],
        }
    }
}

impl Lfo {
    /// Returns the vibrato in 1/64 semitones at its largest unshifted depth.
    fn clock(&mut self, regs: &[u8; 256]) -> i32 {
        let period = !regs[0x0f] & 0x1f;
        for _ in 0..2 {
            self.shift <<= 1;
            self.shift |= (self.shift >> 17 ^ self.shift >> 14 ^ 1) & 1;
            if self.noise_count >= period {
                self.noise_count = 0;
                self.noise = self.shift & 1 << 17 != 0;
            } else {
                self.noise_count += 1;
            }
        }
        let rate = u32::from(regs[0x18]);
        self.position = self.position.wrapping_add((rate & 15 | 16) << (rate >> 4));
        if regs[1] & 2 != 0 {
            self.position = 0;
        }
        let at = (self.position >> 22) as u8;
        self.noise_wave[usize::from(at.wrapping_add(1))] = (self.shift >> 17) as u8;
        let (tremolo, vibrato) = match regs[0x1b] & 3 {
            0 => (!at, at),
            1 if at < 0x80 => (0xff, 0x7f),
            1 => (0, 0x80),
            2 => {
                let slope = if at < 0x80 { !at << 1 } else { at << 1 };
                (slope, if at & 0x40 == 0 { !slope } else { slope })
            }
            _ => [self.noise_wave[usize::from(at)]; 2].into(),
        };
        self.tremolo = (u16::from(tremolo) * u16::from(regs[0x19] & 0x7f)) >> 7;
        (i32::from(vibrato as i8) * i32::from(regs[0x1a] & 0x7f)) >> 7
    }
}

/// The phase step of an operator while the vibrato stands at `vibrato`.
fn step(voice: &Voice, setup: &Setup, vibrato: i32) -> u32 {
    let shift = match voice.vibrato {
        0 => 0,
        depth @ 1..=5 => vibrato >> (6 - depth),
        depth => vibrato << (depth - 5),
    };
    // Each fourth note code repeats its successor.
    let code = voice.pitch >> 6 & 15;
    let note = (voice.pitch >> 10) * 768 + ((code - (code >> 2)) << 6) + (voice.pitch & 63);
    let note = (note as i32 + setup.coarse + shift).clamp(0, 8 * 768 - 1) as usize;
    let step = u32::from(NOTE_STEPS[note % 768]) << 5 >> (7 - note / 768);
    (step.wrapping_add_signed(setup.fine) * setup.multiple) >> 1
}

fn decode(regs: &[u8; 256], index: usize, channel: &mut Channel) {
    let [mode, code, fraction, depth] = [0x20, 0x28, 0x30, 0x38].map(|reg| regs[reg + index]);
    channel.voice = Voice {
        algorithm: mode & 7,
        feedback: mode >> 3 & 7,
        left: mode & 0x40 != 0,
        right: mode & 0x80 != 0,
        pitch: u32::from(code & 0x7f) << 6 | u32::from(fraction >> 2),
        vibrato: depth >> 4 & 7,
        tremolo: depth & 3,
        moving: regs[0x1a] & 0x7f != 0 && depth & 0x70 != 0,
        shaped: false,
    };
    let voice = &channel.voice;
    for (op, slot) in channel.ops.iter_mut().zip([0, 16, 8, 24]) {
        let fields = [0x40, 0x60, 0x80, 0xa0, 0xc0, 0xe0].map(|reg| regs[reg + slot + index]);
        op.setup = Setup::new(fields, voice.pitch >> 8);
        op.setup.coarse = [0, 384, 500, 608][usize::from(fields[4] >> 6)];
        op.setup.step = step(voice, &op.setup, 0);
    }
}

/// The YM3012 converter keeps nine bits below the sign and shifts them.
fn convert(value: i32) -> i16 {
    if value > 0x7fff {
        return 0x7fff;
    }
    let value = value.max(-0x8000);
    let size = 32 - (value ^ value >> 31).leading_zeros();
    (value & -1 << size.saturating_sub(9)) as i16
}

/// Yamaha YM2151 (OPM), eight channels of four-operator FM (CPS-1).
#[derive(Debug, Clone)]
pub struct Ym2151 {
    clock_hz: u32,
    sample_rate: u32,
    address: u8,
    /// As written, but for the vibrato depth. That shares its address with the
    /// tremolo depth and moves on to the unused 0x1a.
    regs: [u8; 256],
    timers: Timers,
    fm: Fm<8>,
    lfo: Lfo,
    pub(super) stream: Stream<2>,
}

impl Ym2151 {
    pub fn new(clock_hz: u32, sample_rate: u32) -> Self {
        let (clock_hz, sample_rate) = (clock_hz.max(1), sample_rate.max(1));
        let mut regs = [0; 256];
        regs[0x20..0x28].fill(0xc0);
        Self {
            clock_hz,
            sample_rate,
            address: 0,
            regs,
            timers: Timers::default(),
            fm: Fm::default(),
            lfo: Lfo::default(),
            stream: Stream::new(clock_hz, DIVIDER, sample_rate),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.clock_hz, self.sample_rate);
    }

    #[inline]
    pub fn write_addr(&mut self, addr: u8) {
        self.address = addr;
    }

    pub fn write_data(&mut self, data: u8) {
        self.catch_up();
        self.fm.written(match self.address {
            // The depth of the vibrato.
            0x19 => 0xff,
            reg @ 0x20.. => 1 << (reg & 7),
            _ => 0,
        });
        match self.address {
            0x19 if data & 0x80 != 0 => self.regs[0x1a] = data,
            0x1a => {}
            reg => self.regs[usize::from(reg)] = data,
        }
        match self.address {
            0x08 => self.fm.key(usize::from(data & 7), data >> 3),
            reg @ 0x10..=0x12 => self.timers.write(reg - 0x10, data, DIVIDER),
            0x14 => self.timers.write(3, data, DIVIDER),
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
        self.regs[0x1b] & 0x40 != 0
    }

    #[inline]
    pub fn ct2(&self) -> bool {
        self.regs[0x1b] & 0x80 != 0
    }

    /// Advance YM2151 hardware timers by `chip_clocks` (3.579545 MHz ticks).
    pub fn tick_timers(&mut self, mut chip_clocks: u32) {
        if self.regs[0x14] & 0x80 != 0 {
            chip_clocks = self.play_by_timer(chip_clocks);
        }
        self.timers.advance(chip_clocks.into(), DIVIDER);
        self.stream.run(chip_clocks);
    }

    /// Timer A plays all channels. Returns the clocks that are left after its
    /// last end.
    #[cold]
    fn play_by_timer(&mut self, mut clocks: u32) -> u32 {
        while let Some(left) = self.timers.a_ends_within(clocks) {
            clocks -= left;
            self.timers.advance(left.into(), DIVIDER);
            self.stream.run(left);
            self.catch_up();
            (0..8).for_each(|channel| self.fm.key_by_timer(channel));
        }
        clocks
    }

    /// Makes the samples that came before what the CPU does now.
    fn catch_up(&mut self) {
        for _ in 0..self.stream.due() {
            let sample = self.sample();
            self.stream.push(sample);
        }
    }

    /// The next sample at the chip's own rate.
    fn sample(&mut self) -> [i16; 2] {
        let regs = &self.regs;
        self.fm.begin(|index, channel| decode(regs, index, channel));
        let vibrato = self.lfo.clock(regs);
        self.fm.clock(|voice, setup| step(voice, setup, vibrato));
        let noise = (regs[0x0f] & 0x80 != 0).then_some(self.lfo.noise);
        let tremolo = |voice: &Voice| match voice.tremolo {
            0 => 0,
            depth => self.lfo.tremolo << (depth - 1),
        };
        self.fm.output(0, tremolo, noise).map(convert)
    }

    pub fn generate_sample(&mut self) -> (i16, i16) {
        for _ in 0..self.stream.advance() {
            let sample = self.sample();
            self.stream.push(sample);
        }
        self.stream.read().into()
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        state::save(self, out);
    }

    pub fn load_state(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        state::load(self, data)
    }
}

state::fields!(Ym2151, address, regs, timers, fm, lfo, stream);

impl state::Chip for Ym2151 {
    const TAG: [u8; 4] = *b"OPM2";

    fn config(&self) -> [u64; 3] {
        [self.sample_rate as u64, self.clock_hz as u64, 0]
    }

    fn valid(&self) -> bool {
        self.timers.valid(DIVIDER)
            && self.fm.valid()
            && self.stream.valid()
            && self.lfo.noise_count < 32
            && self.lfo.tremolo < 256
    }

    fn restored(&mut self) {
        let regs = &self.regs;
        self.fm
            .decode(|index, channel| decode(regs, index, channel));
        self.stream.restored();
    }

    fn upgrade(&mut self, tag: [u8; 4], data: &mut &[u8]) -> Result<(), CoreError> {
        if tag != *b"OPM1" {
            return Err(state::invalid());
        }
        let mut old = legacy::Opm::default();
        old.decode(data)?;
        self.reset();
        self.address = old.address;
        self.regs = old.regs;
        if self.regs[0x19] & 0x80 != 0 {
            self.regs[0x1a] = std::mem::take(&mut self.regs[0x19]);
        }
        self.timers = old.timers;
        for (i, (channel, old)) in self.fm.channels.iter_mut().zip(&old.channels).enumerate() {
            *channel = old.upgrade([0, 2, 1, 3])?;
            let [.., left, right] = old.registers;
            self.regs[0x20 + i] = self.regs[0x20 + i] & 0x3f | left << 6 | right << 7;
        }
        Ok(())
    }
}
