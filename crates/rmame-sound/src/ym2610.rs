use crate::{
    adpcm::{AdpcmA, AdpcmB},
    fm::{Channel, Fm, Setup, Timers, Voice},
    legacy,
    resample::Stream,
    ssg::Ssg,
    state::{self, Binary},
    tables::VIBRATO_SHIFTS,
};
use rmame_core::CoreError;
use std::sync::Arc;

const CLOCK_HZ: u32 = 8_000_000;
/// Chip clocks for each sample.
const DIVIDER: u32 = 144;

/// The low frequency oscillator.
#[derive(Debug, Clone, Default)]
struct Lfo {
    /// Counts samples in the low eight bits and steps above them.
    position: u16,
    tremolo: u16,
}
state::fields!(Lfo, position, tremolo);

impl Lfo {
    /// Returns the vibrato, -7 to 7.
    fn clock(&mut self, control: u8) -> i32 {
        if control & 8 == 0 {
            // At rest the wave stands at its deepest tremolo.
            *self = Self {
                position: 0,
                tremolo: 0x3f,
            };
            return 0;
        }
        let last = [109, 78, 72, 68, 63, 45, 9, 6][usize::from(control & 7)];
        let count = self.position & 0xff;
        // The next step begins at its third sample.
        self.position += if count < last { 1 } else { 0x102 - count };
        self.position &= 0x7fff;
        let wave = self.position >> 8;
        self.tremolo = if wave & 0x40 == 0 { !wave } else { wave } & 0x3f;
        let vibrato = if wave & 0x20 == 0 { wave } else { !wave } >> 2 & 7;
        if wave & 0x40 == 0 {
            vibrato.into()
        } else {
            -i32::from(vibrato)
        }
    }
}

/// The phase step of an operator while the vibrato stands at `vibrato`.
fn step(pitch: u32, depth: u8, setup: &Setup, vibrato: i32) -> u32 {
    let mut number = (pitch & 0x7ff) << 1;
    if depth != 0 {
        let high = pitch >> 4 & 0x7f;
        let shifts = VIBRATO_SHIFTS[usize::from(depth)][vibrato.unsigned_abs() as usize];
        let sum = (high >> (shifts & 15)) + (high >> (shifts >> 4));
        let offset = (sum << depth.saturating_sub(5) >> 2) as i32;
        number = number.wrapping_add_signed(offset * vibrato.signum()) & 0xfff;
    }
    let step = (number << (pitch >> 11) >> 2).wrapping_add_signed(setup.fine);
    ((step & 0x1_ffff) * setup.multiple) >> 1
}

/// The YM2610 leaves out the first channel of three in each bank.
fn decode(regs: &[[u8; 256]; 2], index: usize, channel: &mut Channel) {
    let (bank, place) = (&regs[index / 2], index % 2 + 1);
    let pitch = |low: usize| u32::from(bank[low + 4] & 0x3f) << 8 | u32::from(bank[low]);
    let (mode, output) = (bank[0xb0 + place], bank[0xb4 + place]);
    let running = regs[0][0x22] & 8 != 0;
    channel.voice = Voice {
        algorithm: mode & 7,
        feedback: mode >> 3 & 7,
        left: output & 0x80 != 0,
        right: output & 0x40 != 0,
        pitch: pitch(0xa0 + place),
        vibrato: output & 7,
        tremolo: output >> 4 & 3,
        moving: running && output & 7 != 0,
        shaped: (0..4).any(|op| bank[0x90 + 4 * op + place] & 8 != 0),
    };
    let voice = &channel.voice;
    // One channel can give each operator a pitch of its own.
    let apart = index == 1 && regs[0][0x27] & 0xc0 != 0;
    for (i, op) in channel.ops.iter_mut().enumerate() {
        let at = [0, 8, 4, 12][i] + place;
        let pitch = if apart && i < 3 {
            pitch([0xa9, 0xaa, 0xa8][i])
        } else {
            voice.pitch
        };
        let code = pitch >> 9 & 0x1e | 0xfe80 >> (pitch >> 7 & 15) & 1;
        op.setup = Setup::new(
            [0x30, 0x40, 0x50, 0x60, 0x70, 0x80].map(|reg| bank[reg + at]),
            code,
        );
        op.setup.shape = match bank[0x90 + at] & 15 {
            shape @ 8.. => shape,
            _ => 0,
        };
        op.setup.pitch = pitch;
        op.setup.step = step(pitch, voice.vibrato, &op.setup, 0);
    }
}

/// Yamaha YM2610 (OPNB) of the SNK Neo Geo: four channels of FM, three of SSG,
/// six of ADPCM-A and one of ADPCM-B.
#[derive(Clone)]
pub struct Ym2610 {
    adpcm_a_rom: Arc<[u8]>,
    adpcm_b_rom: Arc<[u8]>,
    sample_rate: u32,
    address: u16,
    /// Both banks. The upper byte of a pitch waits in 0xb8 or 0xb9 of the first
    /// until the lower byte is written, and then moves to its place.
    regs: [[u8; 256]; 2],
    timers: Timers,
    /// Clocks of the 4 MHz sound CPU until the next write may follow.
    busy: u8,
    /// ADPCM end-of-sample flags: bits 0..5 = ADPCM-A, bit 7 = ADPCM-B. Bit 6
    /// follows the player of the latter, to set bit 7 once when it ends.
    end_flags: u8,
    flag_mask: u8,
    fm: Fm<4>,
    lfo: Lfo,
    ssg: Ssg,
    adpcm_a: [AdpcmA; 6],
    /// What the six add up to until one of them moves. `None` after a write
    /// to their registers. Not saved.
    drums: Option<[i32; 2]>,
    adpcm_b: AdpcmB,
    /// FM and samples on the left and right, and the SSG.
    pub(super) stream: Stream<3>,
    /// The mean of the SSG output, which never goes below zero. A capacitor
    /// takes it out on the board. In 1/2^14.
    ssg_mean: i32,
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
        Self::with_roms(adpcm_a_rom.into(), adpcm_b_rom.into(), sample_rate.max(1))
    }

    fn with_roms(adpcm_a_rom: Arc<[u8]>, adpcm_b_rom: Arc<[u8]>, sample_rate: u32) -> Self {
        let mut regs = [[0; 256]; 2];
        for bank in &mut regs {
            bank[0xb4..0xb7].fill(0xc0);
        }
        // Some homebrew counts on full ADPCM-A volume.
        regs[1][0x08..0x0e].fill(0xdf);
        Self {
            adpcm_a_rom,
            adpcm_b_rom,
            sample_rate,
            address: 0,
            regs,
            timers: Timers::default(),
            busy: 0,
            end_flags: 0,
            flag_mask: 0,
            fm: Fm::default(),
            lfo: Lfo::default(),
            ssg: Ssg::default(),
            adpcm_a: Default::default(),
            drums: None,
            adpcm_b: AdpcmB::default(),
            stream: Stream::new(CLOCK_HZ, DIVIDER, sample_rate),
            ssg_mean: 0,
        }
    }

    pub fn reset(&mut self) {
        let (a, b) = (self.adpcm_a_rom.clone(), self.adpcm_b_rom.clone());
        *self = Self::with_roms(a, b, self.sample_rate);
    }

    pub fn read(&self, port: u8) -> u8 {
        match port & 3 {
            0 => self.timers.status | (u8::from(self.busy != 0) << 7),
            1 => match self.address {
                0x00..=0x0d => self.regs[0][self.address as usize],
                0x0e | 0x0f => 0xff,
                0xff => 1, // YM2610 identification
                _ => 0,
            },
            2 => self.end_flags & !self.flag_mask & 0xbf,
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
            self.catch_up();
            self.write_register(usize::from(bank >> 8), self.address as u8, data);
        }
    }

    fn write_register(&mut self, bank: usize, reg: u8, data: u8) {
        let at = usize::from(reg);
        match (bank, reg) {
            (0, ..0x0e) => self.ssg.settle(&self.regs[0]),
            (1, ..0x30) => self.drums = None,
            // The LFO switch and the mode of the second channel.
            (0, 0x22 | 0x27) => self.fm.written(15),
            (0, 0xa8..=0xaf) => self.fm.written(2),
            (_, 0x30..) if matches!(reg & 3, 1 | 2) => {
                self.fm.written(1 << (2 * bank + at % 4 - 1));
            }
            (0, 0x1d..) | (1, 0x30..) => self.fm.written(0),
            _ => {}
        }
        match reg {
            // Both banks share a latch for each of the two sets of pitches.
            0xa0..=0xaf => {
                let latch = 0xb8 | at >> 3 & 1;
                match at & 7 {
                    0..=2 => {
                        self.regs[bank][at] = data;
                        self.regs[bank][at + 4] = self.regs[0][latch];
                    }
                    4..=6 => self.regs[0][latch] = data & 0x3f,
                    _ => {}
                }
                return;
            }
            0xb8..=0xbf => return,
            _ => self.regs[bank][at] = data,
        }
        match (bank, reg) {
            (0, 0x0d) => self.ssg.envelope = 0,
            // Playback reset leaves the programmed addresses, rate and pan intact.
            (0, 0x10) => self.adpcm_b.control(&self.regs[0][0x10..]),
            (0, 0x1c) => {
                // Flag control: bit=1 masks & clears that channel's end flag
                self.flag_mask = data & 0xbf;
                self.end_flags &= !self.flag_mask;
                self.adpcm_b.ended &= data & 0x80 == 0;
            }
            (0, 0x24..=0x27) => self.timers.write(reg - 0x24, data, DIVIDER),
            (0, 0x28) if matches!(data & 3, 1 | 2) => {
                self.fm
                    .key(usize::from(data >> 1 & 2 | ((data & 3) - 1)), data >> 4);
            }
            (1, 0x00) => {
                // ADPCM-A Key On (bit 7 = 0) / Key Off (bit 7 = 1)
                for (i, channel) in self.adpcm_a.iter_mut().enumerate() {
                    if data & 0x80 != 0 {
                        channel.playing &= data & 1 << i == 0;
                    } else if data & 1 << i != 0 {
                        let regs = &self.regs[1];
                        channel.start(u16::from_le_bytes([regs[0x10 + i], regs[0x18 + i]]));
                    }
                }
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
        let mut clocks = z80_cycles_4mhz.saturating_mul(2);
        if self.regs[0][0x27] & 0xc0 == 0x80 {
            clocks = self.play_by_timer(clocks);
        }
        self.timers.advance(clocks.into(), DIVIDER);
        self.stream.run(clocks);
    }

    /// Timer A plays the channel with pitches for each operator. Returns the
    /// clocks that are left after its last end.
    #[cold]
    fn play_by_timer(&mut self, mut clocks: u32) -> u32 {
        while let Some(left) = self.timers.a_ends_within(clocks) {
            clocks -= left;
            self.timers.advance(left.into(), DIVIDER);
            self.stream.run(left);
            self.catch_up();
            self.fm.key_by_timer(1);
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

    /// The next sample at the chip's own rate, with the SSG apart.
    fn sample(&mut self) -> [i16; 3] {
        let regs = &self.regs;
        let slow = self.fm.begin(|index, channel| decode(regs, index, channel));
        let vibrato = self.lfo.clock(regs[0][0x22]);
        self.fm
            .clock(|voice, setup| step(setup.pitch, voice.vibrato, setup, vibrato));

        if slow {
            self.drums = None;
            for (i, channel) in self.adpcm_a.iter_mut().enumerate() {
                let end = u16::from_le_bytes([regs[1][0x20 + i], regs[1][0x28 + i]]);
                self.end_flags |= u8::from(channel.clock(&self.adpcm_a_rom, end)) << i;
            }
        }
        let rom = if self.adpcm_b_rom.is_empty() {
            &self.adpcm_a_rom
        } else {
            &self.adpcm_b_rom
        };
        self.adpcm_b.clock(rom, &regs[0][0x10..]);
        if self.adpcm_b.ended != (self.end_flags & 0x40 != 0) {
            self.end_flags = self.end_flags & 0x3f | if self.adpcm_b.ended { 0xc0 } else { 0 };
        }

        let tremolo =
            |voice: &Voice| self.lfo.tremolo << 1 >> [7, 3, 1, 0][usize::from(voice.tremolo)];
        let fm = self.fm.output(1, tremolo, None);
        let pan = |value, pan: u8| [0x80, 0x40].map(|side| if pan & side == 0 { 0 } else { value });
        let drums = *self.drums.get_or_insert_with(|| {
            let mut sum = [0; 2];
            for (channel, &level) in self.adpcm_a.iter().zip(&regs[1][0x08..]) {
                let [left, right] = pan(channel.output(regs[1][0x01], level), level);
                sum = [sum[0] + left, sum[1] + right];
            }
            sum
        });
        let voice = pan(self.adpcm_b.output(regs[0][0x1b]), regs[0][0x11]);
        let sum = [0, 1].map(|side| fm[side] + drums[side] + voice[side]);
        let [left, right] = sum.map(|value| value.clamp(-0x8000, 0x7fff) as i16);
        [left, right, self.ssg.sample(&regs[0])]
    }

    pub fn generate_sample(&mut self) -> (i16, i16) {
        for _ in 0..self.stream.advance() {
            let sample = self.sample();
            self.stream.push(sample);
        }
        let [left, right, ssg] = self.stream.read().map(i32::from);
        self.ssg_mean += ((ssg << 14) - self.ssg_mean) >> 10;
        // The Neo Geo mixes it at 6/7 of the level of the rest.
        let ssg = (ssg - (self.ssg_mean >> 14)) * 6 / 7;
        let mix = |value: i32| (value + ssg).clamp(-0x8000, 0x7fff) as i16;
        (mix(left), mix(right))
    }

    pub fn save_state(&self, out: &mut Vec<u8>) {
        state::save(self, out);
    }

    pub fn load_state(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        state::load(self, data)
    }
}

state::fields!(
    Ym2610, address, regs, timers, busy, end_flags, flag_mask, fm, lfo, ssg, adpcm_a, adpcm_b,
    stream, ssg_mean
);

impl state::Chip for Ym2610 {
    const TAG: [u8; 4] = *b"OPN2";

    fn config(&self) -> [u64; 3] {
        [
            self.sample_rate as u64,
            self.adpcm_a_rom.len() as u64,
            self.adpcm_b_rom.len() as u64,
        ]
    }

    fn valid(&self) -> bool {
        self.address < 512
            && self.timers.valid(DIVIDER)
            && self.busy <= 96
            && self.flag_mask & 0x40 == 0
            && self.fm.valid()
            && self.lfo.position < 0x8000
            && self.lfo.tremolo < 64
            && self.ssg.valid()
            && self.adpcm_a.iter().all(AdpcmA::valid)
            && self.adpcm_b.valid()
            && self.stream.valid()
            && self.ssg_mean.unsigned_abs() <= 1 << 29
    }

    fn restored(&mut self) {
        let regs = &self.regs;
        self.fm
            .decode(|index, channel| decode(regs, index, channel));
        self.stream.restored();
        self.drums = None;
    }

    fn upgrade(&mut self, tag: [u8; 4], data: &mut &[u8]) -> Result<(), CoreError> {
        if tag != *b"OPN1" {
            return Err(state::invalid());
        }
        let mut old = legacy::Opn::default();
        old.decode(data)?;
        self.reset();
        self.address = old.address;
        self.regs = old.regs;
        self.timers = old.timers;
        self.busy = old.busy;
        self.end_flags = old.end_flags;
        self.flag_mask = old.flag_mask;

        let mut latch = 0;
        for (i, (channel, old)) in self.fm.channels.iter_mut().zip(&old.channels).enumerate() {
            *channel = old.upgrade([0, 1, 2, 3])?;
            // The pitch in use, and the upper byte that may wait.
            let [low, high, octave, _, _, left, right] = old.registers;
            let (bank, place) = (&mut self.regs[i / 2], i % 2 + 1);
            let used = high & 7 | octave << 3;
            let written = bank[0xa4 + place] & 0x3f;
            if written != used || i == 0 {
                latch = written;
            }
            bank[0xa0 + place] = low;
            bank[0xa4 + place] = used;
            bank[0xb4 + place] = bank[0xb4 + place] & 0x3f | left << 7 | right << 6;
        }
        self.regs[0][0xb8] = latch;

        self.ssg.tone_count = old.tone_count.map(|count| count.min(4095) as u16);
        self.ssg.tone = old.tone;
        self.ssg.noise_count = old.noise_count.min(63) as u16;
        self.ssg.noise = old.noise;

        for (new, old) in self.adpcm_a.iter_mut().zip(&old.adpcm_a) {
            let address = old.address as u32 & 0xff_ffff;
            *new = AdpcmA {
                playing: old.playing,
                halfway: old.halfway,
                byte: crate::adpcm::fetch(&self.adpcm_a_rom, address),
                address: (address + u32::from(old.halfway)) & 0xff_ffff,
                signal: old.signal,
                step: old.step,
            };
        }
        let rom = if self.adpcm_b_rom.is_empty() {
            &self.adpcm_a_rom
        } else {
            &self.adpcm_b_rom
        };
        self.adpcm_b.ended = self.end_flags & 0x80 != 0;
        self.adpcm_b.resume(&old.adpcm_b, rom);
        self.end_flags |= self.end_flags >> 1 & 0x40;
        Ok(())
    }
}
