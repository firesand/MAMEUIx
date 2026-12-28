//! Four-operator FM the way the Yamaha OPM and OPN chips compute it: phases,
//! envelopes and waves in the integer widths of the chip, one call for each
//! sample the chip makes. Ported from ymfm, see LICENSE-YMFM.
//!
//! The chips keep the register layout to themselves. They hand over the
//! decoded values whenever a register changed, see [`Fm::begin`].

use crate::state;
use crate::tables::{DETUNE, ENVELOPE_STEPS, LOG_SINE, MANTISSA};

/// The timers of both chips. The registers specify the reload value. An
/// in-flight interval keeps its previous length.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Timers {
    reload_a: u16,
    reload_b: u8,
    remaining: [u32; 2],
    control: u8,
    pub status: u8,
}

state::fields!(Timers, reload_a, reload_b, remaining, control, status);

impl Timers {
    fn period(&self, timer: usize, prescale: u32) -> u32 {
        prescale
            * match timer {
                0 => 1024 - self.reload_a as u32,
                _ => (256 - self.reload_b as u32) * 16,
            }
    }

    pub fn write(&mut self, reg: u8, data: u8, prescale: u32) {
        match reg {
            0 => self.reload_a = (data as u16) << 2 | self.reload_a & 3,
            1 => self.reload_a = self.reload_a & !3 | (data & 3) as u16,
            2 => self.reload_b = data,
            3 => {
                self.control = data & 15;
                self.status &= !(data >> 4);
                for i in 0..2 {
                    if data & (1 << i) == 0 {
                        self.remaining[i] = 0;
                    } else if self.remaining[i] == 0 {
                        self.remaining[i] = self.period(i, prescale);
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn advance(&mut self, clocks: u64, prescale: u32) {
        for i in 0..2 {
            let remaining = self.remaining[i] as u64;
            if remaining == 0 {
                continue;
            }
            if clocks < remaining {
                self.remaining[i] -= clocks as u32;
            } else {
                let period = self.period(i, prescale);
                let excess = (clocks - remaining) % period as u64;
                self.remaining[i] = period - excess as u32;
                // Enable bits gate flag generation. A latched flag remains
                // asserted until a write to its explicit reset bit.
                if self.control & (4 << i) != 0 {
                    self.status |= 1 << i;
                }
            }
        }
    }

    /// Clocks until timer A runs out, if that is within the next `clocks`.
    pub fn a_ends_within(&self, clocks: u32) -> Option<u32> {
        Some(self.remaining[0]).filter(|left| (1..=clocks).contains(left))
    }

    pub fn valid(&self, prescale: u32) -> bool {
        self.reload_a < 1024
            && self.control < 16
            && self.status < 4
            && self.remaining[0] <= prescale * 1024
            && self.remaining[1] <= prescale * 4096
            && self
                .remaining
                .iter()
                .enumerate()
                .all(|(i, &left)| (left != 0) == (self.control & (1 << i) != 0))
    }
}

pub(super) const ATTACK: u8 = 0;
pub(super) const DECAY: u8 = 1;
pub(super) const SUSTAIN: u8 = 2;
pub(super) const RELEASE: u8 = 3;
/// Full attenuation, 64 steps to the octave. Beyond `QUIET` nothing is left
/// of the largest wave.
pub(super) const OFF: u16 = 0x3ff;
const QUIET: u16 = 0x380;

/// What the registers say about one operator.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Setup {
    /// OPN operators can have a pitch of their own.
    pub pitch: u32,
    /// Phase step with the vibrato at rest.
    pub step: u32,
    pub fine: i32,
    /// The OPM's second, coarse detune in 1/64 semitones.
    pub coarse: i32,
    /// Frequency multiple in halves.
    pub multiple: u32,
    pub level: u16,
    pub sustain: u16,
    /// Envelope rates by stage.
    pub rates: [u8; 4],
    pub tremolo: bool,
    /// The OPN's looped envelope shape, with bit 3 set when it is in use.
    pub shape: u8,
}

impl Setup {
    /// Decodes the fields that both register maps hold in the same bits.
    /// `code` is the pitch in quarter octaves that scales rates and detune.
    #[rustfmt::skip]
    pub fn new([multiple, level, attack, decay, sustain, release]: [u8; 6], code: u32) -> Self {
        let bits = |value: u8, count: u32| u32::from(value) & ((1 << count) - 1);
        let scale = code >> (3 - (attack >> 6));
        let rate = |raw: u32| if raw == 0 { 0 } else { (raw + scale).min(63) as u8 };
        let fine = i32::from(DETUNE[code as usize & 31][usize::from(multiple >> 4 & 3)]);
        let hold = u16::from(release >> 4);
        Self {
            pitch: 0,
            step: 0,
            fine: if multiple & 0x40 == 0 { fine } else { -fine },
            coarse: 0,
            multiple: (bits(multiple, 4) * 2).max(1),
            level: u16::from(level & 0x7f) << 3,
            // Level 15 stands for 31.
            sustain: (hold | (hold + 1) & 16) << 5,
            rates: [
                rate(bits(attack, 5) * 2), rate(bits(decay, 5) * 2),
                rate(bits(sustain, 5) * 2), rate(bits(release, 4) * 4 + 2),
            ],
            tremolo: decay & 0x80 != 0,
            shape: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Operator {
    /// Position in the wave, ten bits and ten more of fraction.
    pub phase: u32,
    pub attenuation: u16,
    pub stage: u8,
    pub keyed: bool,
    /// Who holds the key down: bit 0 the key register, bit 1 timer A.
    pub held: u8,
    pub inverted: bool,
    pub setup: Setup,
}
state::fields!(Operator, phase, attenuation, stage, keyed, held, inverted);

impl Default for Operator {
    fn default() -> Self {
        Self {
            phase: 0,
            attenuation: OFF,
            stage: RELEASE,
            keyed: false,
            held: 0,
            inverted: false,
            setup: Setup::default(),
        }
    }
}

impl Operator {
    pub fn valid(&self) -> bool {
        self.attenuation <= OFF && self.stage <= RELEASE && self.held < 4
    }

    fn start(&mut self, again: bool) {
        if self.stage == ATTACK {
            return;
        }
        self.stage = ATTACK;
        if !again {
            self.inverted = self.setup.shape & 0xc == 0xc;
            self.phase = 0;
        }
        if self.setup.rates[usize::from(ATTACK)] >= 62 {
            self.attenuation = 0;
        }
    }

    /// Follows the key. Returns whether the operator can be heard.
    fn follow_key(&mut self) -> bool {
        let down = self.held != 0;
        if down != self.keyed {
            self.keyed = down;
            if down {
                self.start(false);
            } else if self.stage != RELEASE {
                self.stage = RELEASE;
                if self.inverted {
                    self.attenuation = 0x200u16.wrapping_sub(self.attenuation) & OFF;
                    self.inverted = false;
                }
            }
        }
        self.held &= 1;
        self.stage != RELEASE || self.attenuation < QUIET
    }

    /// Loops, holds or mirrors the envelope once it has fallen half way.
    fn clock_shape(&mut self) {
        if self.attenuation & 0x200 == 0 {
            return;
        }
        let (hold, alternate, attack) = (
            self.setup.shape & 1 != 0,
            self.setup.shape & 2 != 0,
            self.setup.shape & 4 != 0,
        );
        if hold {
            self.inverted = attack != alternate;
            if self.stage != ATTACK {
                self.attenuation = if self.inverted { 0x200 } else { OFF };
            }
        } else {
            self.inverted ^= alternate;
            if matches!(self.stage, DECAY | SUSTAIN) {
                self.start(true);
            }
            if !alternate {
                self.phase = 0;
            }
        }
        if self.stage == RELEASE {
            self.attenuation = OFF;
        }
    }

    fn clock_envelope(&mut self, counter: u32) {
        if self.stage == RELEASE && self.attenuation == OFF {
            return;
        }
        if self.stage == ATTACK && self.attenuation == 0 {
            self.stage = DECAY;
        }
        // At once, for a sustain level of zero skips the decay.
        if self.stage == DECAY && self.attenuation >= self.setup.sustain {
            self.stage = SUSTAIN;
        }
        let rate = self.setup.rates[usize::from(self.stage & 3)];
        let octave = u32::from(rate >> 2);
        let counter = counter << octave;
        if counter & 0x7ff != 0 {
            return;
        }
        let index = counter >> octave.max(11) & 7;
        let step = (ENVELOPE_STEPS[usize::from(rate & 63)] >> (4 * index) & 15) as u16;
        if self.stage == ATTACK {
            // The two fastest rates act on key-on alone.
            if rate < 62 {
                self.attenuation -=
                    (((self.attenuation + 1) * step + 15) >> 4).min(self.attenuation);
            }
        } else if self.setup.shape == 0 {
            self.attenuation = (self.attenuation + step).min(OFF);
        } else if self.attenuation < 0x200 {
            self.attenuation += 4 * step;
        }
    }

    #[inline]
    fn attenuation(&self, tremolo: u16) -> u32 {
        let mut total = self.attenuation;
        if self.inverted {
            total = 0x200u16.wrapping_sub(total) & OFF;
        }
        if self.setup.tremolo {
            total += tremolo;
        }
        u32::from((total + self.setup.level).min(OFF))
    }

    /// One sample, 14 bits signed. `shift` moves the phase, ten bits a turn.
    #[inline]
    fn wave(&self, shift: i32, tremolo: u16) -> i32 {
        if self.attenuation > QUIET {
            return 0;
        }
        let phase = (self.phase >> 10).wrapping_add_signed(shift);
        // The second quarter runs back through the first.
        let quarter = if phase & 0x100 == 0 { phase } else { !phase } as usize & 0xff;
        let total = u32::from(LOG_SINE[quarter]) + (self.attenuation(tremolo) << 2);
        let mantissa = u32::from(MANTISSA[total as usize & 0xff]) | 0x400;
        let volume = (mantissa << 2 >> (total >> 8)) as i32;
        if phase & 0x200 == 0 { volume } else { -volume }
    }

    /// The noise generator bypasses the logarithmic volume.
    fn noise(&self, high: bool, tremolo: u16) -> i32 {
        let volume = (self.attenuation(tremolo) ^ 0x3ff) as i32 * 2;
        if high { -volume } else { volume }
    }
}

/// What the registers say about one channel.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Voice {
    pub algorithm: u8,
    pub feedback: u8,
    pub left: bool,
    pub right: bool,
    /// Octave and frequency in the chip's own format.
    pub pitch: u32,
    pub vibrato: u8,
    pub tremolo: u8,
    /// The vibrato is running, so that phase steps change with each sample.
    pub moving: bool,
    /// An operator has a looped envelope.
    pub shaped: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Channel {
    pub ops: [Operator; 4],
    /// The first operator's last two samples, and the one before they move up.
    pub feedback: [i16; 2],
    pub newest: i16,
    pub voice: Voice,
}
state::fields!(Channel, ops, feedback, newest);

impl Channel {
    pub fn valid(&self) -> bool {
        let [a, b] = self.feedback;
        self.ops.iter().all(Operator::valid)
            && [a, b, self.newest]
                .iter()
                .all(|v| v.unsigned_abs() < 0x2000)
    }

    #[inline]
    fn faded_out(&self) -> bool {
        let done = |op: &Operator| op.stage == RELEASE && op.attenuation == OFF;
        self.ops.iter().all(done)
    }

    /// `noise` replaces the last operator. `scale` drops low bits of each
    /// carrier, as the converter of the OPNB does.
    #[inline]
    fn output(&mut self, tremolo: u16, noise: Option<bool>, scale: u32) -> i32 {
        let [first, second, third, fourth] = &self.ops;
        let voice = &self.voice;
        let own = match voice.feedback {
            0 => 0,
            amount => (i32::from(self.feedback[0]) + i32::from(self.feedback[1])) >> (10 - amount),
        };
        let a = first.wave(own, tremolo);
        self.newest = a as i16;
        if !(voice.left || voice.right) {
            return 0;
        }
        let b = |by: i32| second.wave(by >> 1, tremolo);
        let c = |by: i32| third.wave(by >> 1, tremolo);
        let d = |by: i32| match noise {
            None => fourth.wave(by >> 1, tremolo),
            Some(high) => fourth.noise(high, tremolo),
        };
        // Four full carriers stay within 16 bits.
        match voice.algorithm {
            0 => d(c(b(a))) >> scale,
            1 => d(c(a + b(0))) >> scale,
            2 => d(a + c(b(0))) >> scale,
            3 => d(b(a) + c(0)) >> scale,
            4 => (d(c(0)) >> scale) + (b(a) >> scale),
            5 => (d(a) >> scale) + (b(a) >> scale) + (c(a) >> scale),
            6 => (d(0) >> scale) + (b(a) >> scale) + (c(0) >> scale),
            _ => (d(0) >> scale) + (a >> scale) + (b(0) >> scale) + (c(0) >> scale),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Fm<const N: usize> {
    pub channels: [Channel; N],
    /// Counts envelope time in thirds of a step: its low digits go 1, 2, 4.
    counter: u32,
    /// A register was written. The chips look at their registers and keys
    /// before the next sample, and otherwise once in 4097 samples.
    changed: bool,
    unchanged: u16,
    /// Channels to decode again at that time, one bit each. Not saved.
    stale: u8,
    /// Channels that could be heard at that time, one bit each.
    active: u8,
    /// Channels that have faded out and rest until a key is pressed, which
    /// starts their phases again.
    idle: u8,
}
state::fields!(Fm<N> [const N: usize], channels, counter, changed, unchanged, active, idle);

impl<const N: usize> Default for Fm<N> {
    fn default() -> Self {
        Self {
            channels: [Channel::default(); N],
            counter: 0,
            changed: true,
            unchanged: 0,
            stale: 0xff,
            active: 0xff,
            idle: 0,
        }
    }
}

impl<const N: usize> Fm<N> {
    pub fn valid(&self) -> bool {
        let rests = |i: usize| self.idle & 1 << i == 0 || self.channels[i].faded_out();
        self.channels.iter().all(Channel::valid)
            && self.counter & 3 != 3
            && self.unchanged <= 4097
            && (0..N).all(rests)
    }

    /// Reads the registers again without a look at the keys.
    pub fn decode(&mut self, mut decode: impl FnMut(usize, &mut Channel)) {
        for (i, channel) in self.channels.iter_mut().enumerate() {
            decode(i, channel);
        }
        self.stale = 0;
    }

    /// A register was written that `channels` depend on, one bit each.
    pub fn written(&mut self, channels: u8) {
        self.changed = true;
        self.stale |= channels;
    }

    /// The key register: one bit for each operator.
    pub fn key(&mut self, channel: usize, operators: u8) {
        for (i, op) in self.channels[channel].ops.iter_mut().enumerate() {
            op.held = op.held & 2 | operators >> i & 1;
        }
    }

    /// Timer A presses all keys of a channel for a moment.
    pub fn key_by_timer(&mut self, channel: usize) {
        self.changed = true;
        for op in &mut self.channels[channel].ops {
            op.held |= 2;
        }
    }

    /// Starts a sample. `decode` fills in what the registers say. Returns
    /// whether the envelopes and everything tied to them move this time.
    pub fn begin(&mut self, mut decode: impl FnMut(usize, &mut Channel)) -> bool {
        let due = self.unchanged >= 4096;
        self.unchanged += u16::from(!self.changed);
        if self.changed || due {
            self.active = 0;
            for (i, channel) in self.channels.iter_mut().enumerate() {
                if self.stale & 1 << i != 0 {
                    decode(i, channel);
                }
                let mut heard = false;
                for op in &mut channel.ops {
                    heard |= op.follow_key();
                    // No longer used, once the key has taken note of it.
                    op.inverted &= op.setup.shape != 0;
                }
                self.active |= u8::from(heard) << i;
            }
            self.idle = 0;
            self.changed = false;
            self.unchanged = 0;
            self.stale = 0;
        }
        self.counter = self.counter.wrapping_add(1);
        self.counter = self.counter.wrapping_add(u32::from(self.counter & 3 == 3));
        self.counter & 3 == 0
    }

    /// Moves envelopes and phases. `step` gives the phase step of an operator
    /// under vibrato.
    pub fn clock(&mut self, step: impl Fn(&Voice, &Setup) -> u32) {
        let envelope = (self.counter & 3 == 0).then_some(self.counter >> 2);
        for (i, channel) in self.channels.iter_mut().enumerate() {
            channel.feedback = [channel.feedback[1], channel.newest];
            if self.idle & 1 << i != 0 {
                continue;
            }
            if channel.voice.shaped {
                for op in &mut channel.ops {
                    if op.setup.shape != 0 {
                        op.clock_shape();
                    }
                }
            }
            if let Some(counter) = envelope {
                for op in &mut channel.ops {
                    op.clock_envelope(counter);
                }
                self.idle |= u8::from(channel.faded_out()) << i;
            }
            for op in &mut channel.ops {
                let step = if channel.voice.moving {
                    step(&channel.voice, &op.setup)
                } else {
                    op.setup.step
                };
                op.phase = op.phase.wrapping_add(step);
            }
        }
    }

    /// Sums the channels for the left and right converter.
    pub fn output(
        &mut self,
        scale: u32,
        tremolo: impl Fn(&Voice) -> u16,
        noise: Option<bool>,
    ) -> [i32; 2] {
        let mut sum = [0; 2];
        for (i, channel) in self.channels.iter_mut().enumerate() {
            if self.active & 1 << i == 0 {
                continue;
            }
            let noise = noise.filter(|_| i == 7);
            let out = channel.output(tremolo(&channel.voice), noise, scale);
            if channel.voice.left {
                sum[0] += out;
            }
            if channel.voice.right {
                sum[1] += out;
            }
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds a key and returns the stage and attenuation after each sample.
    fn hold(rates: [u8; 4], sustain: u16, samples: usize) -> Vec<(u8, u16)> {
        let mut fm = Fm::<1>::default();
        fm.key(0, 1);
        let mut seen = Vec::new();
        for _ in 0..samples {
            fm.begin(|_, channel| {
                channel.ops[0].setup.rates = rates;
                channel.ops[0].setup.sustain = sustain;
            });
            fm.clock(|_, setup| setup.step);
            let op = &fm.channels[0].ops[0];
            seen.push((op.stage, op.attenuation));
        }
        seen
    }

    #[test]
    fn attack_rises_by_a_share_of_what_is_left() {
        // Rate 48 to 51 take a sixteenth or more with each step of three samples.
        let seen = hold([48, 0, 0, 0], 0x3e0, 120);
        let mut levels: Vec<u16> = seen.iter().map(|&(_, level)| level).collect();
        levels.dedup();
        assert_eq!(levels[..6], [1023, 959, 899, 842, 789, 739]);
        assert!(levels.is_sorted_by(|a, b| a > b));
        // The fastest rates have no slope at all.
        let seen = hold([62, 0, 0, 0], 0x3e0, 3);
        assert_eq!(seen, [(ATTACK, 0), (ATTACK, 0), (DECAY, 0)]);
    }

    #[test]
    fn decay_stops_at_the_sustain_level_and_goes_on_at_its_own_rate() {
        let seen = hold([63, 60, 52, 0], 0x100, 600);
        // Eight steps in three samples, down to a quarter of the range.
        let turn = seen
            .iter()
            .position(|&(stage, _)| stage == SUSTAIN)
            .unwrap();
        assert_eq!(seen[turn - 1], (DECAY, 0x100));
        assert!((94..=99).contains(&turn), "{turn}");
        // A quarter of that rate from there.
        assert_eq!(seen[turn + 300].1 - seen[turn].1, 200);
        // Rate zero holds.
        let held = hold([63, 60, 0, 0], 0x100, 600);
        assert_eq!(held[599], (SUSTAIN, 0x100));
    }

    #[test]
    fn waves_reach_14_bits_and_mirror() {
        let mut op = Operator {
            attenuation: 0,
            ..Operator::default()
        };
        let wave: Vec<i32> = (0..1024)
            .map(|phase| {
                op.phase = phase << 10;
                op.wave(0, 0)
            })
            .collect();
        assert_eq!(wave[255], 8168);
        for i in 0..256 {
            assert_eq!(wave[i], wave[511 - i]);
            assert_eq!(wave[i], -wave[512 + i]);
            let exact = 8168.0 * ((i as f64 + 0.5) * std::f64::consts::PI / 512.0).sin();
            assert!((f64::from(wave[i]) - exact).abs() < 24.0, "{i}");
        }
        // 64 envelope steps halve it.
        op.phase = 255 << 10;
        op.attenuation = 64;
        assert_eq!(op.wave(0, 0), 8168 / 2);
    }
}
