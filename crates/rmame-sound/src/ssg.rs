//! The three square waves, noise and envelope that Yamaha took over from the
//! AY-3-8910, clocked at 250 kHz. Ported from ymfm, see LICENSE-YMFM.

use crate::state;

/// Output by volume in steps of 1.5 dB. The registers reach every second one.
const AMPLITUDES: [i32; 32] = [
    0, 32, 78, 141, 178, 222, 262, 306, 369, 441, 509, 585, 701, 836, 965, 1112, 1334, 1595, 1853,
    2146, 2576, 3081, 3576, 4135, 5000, 6006, 7023, 8155, 9963, 11976, 14132, 16382,
];

const MOST_WAITING: u32 = 4096;

#[derive(Clone, Debug)]
pub(super) struct Ssg {
    pub tone_count: [u16; 3],
    pub tone: [bool; 3],
    pub noise_count: u16,
    pub noise: u32,
    envelope_count: u16,
    pub envelope: u32,
    /// Nine clocks span two samples. Every other sample starts within one.
    halfway: bool,
    last: i32,
    /// Clocks that went by unheard and are not counted yet.
    waiting: u32,
}
state::fields!(
    Ssg,
    tone_count,
    tone,
    noise_count,
    noise,
    envelope_count,
    envelope,
    halfway,
    last,
    waiting
);

impl Default for Ssg {
    fn default() -> Self {
        Self {
            tone_count: [0; 3],
            tone: [false; 3],
            noise_count: 0,
            noise: 1,
            envelope_count: 0,
            envelope: 0,
            halfway: false,
            last: 0,
            waiting: 0,
        }
    }
}

impl Ssg {
    pub fn valid(&self) -> bool {
        (1..=0x1ffff).contains(&self.noise)
            && self.noise_count < 64
            && self.tone_count.iter().all(|&count| count < 4096)
            && (0..=3 * AMPLITUDES[31]).contains(&self.last)
            && self.waiting < MOST_WAITING
    }

    /// Goes on by some clocks. Returns the parts that changed on the way: a bit
    /// for each square wave, 8 for the noise and 16 for the envelope.
    #[inline]
    fn advance(&mut self, regs: &[u8; 256], clocks: u32) -> u8 {
        let mut changed = 0;
        for (channel, count) in self.tone_count.iter_mut().enumerate() {
            let period = u16::from_le_bytes([regs[2 * channel], regs[2 * channel + 1] & 15]);
            let turns = turn(count, period, clocks);
            self.tone[channel] ^= turns & 1 != 0;
            changed |= u8::from(turns != 0) << channel;
        }
        let turns = turn(
            &mut self.noise_count,
            2 * u16::from(regs[6] & 31).max(1),
            clocks,
        );
        for _ in 0..turns {
            self.noise |= (self.noise ^ self.noise >> 3) << 17 & 1 << 17;
            self.noise >>= 1;
            changed |= 8;
        }
        let period = u16::from_le_bytes([regs[0x0b], regs[0x0c]]);
        let turns = turn(&mut self.envelope_count, period, clocks);
        if turns != 0 {
            self.envelope = self.envelope.wrapping_add(turns);
            changed |= 16;
        }
        if regs[0x0d] & 9 != 8 {
            // The shape has run once and holds its end.
            self.envelope = self.envelope.min(32);
        }
        changed
    }

    /// Counts what is waiting, for a register is about to change.
    pub fn settle(&mut self, regs: &[u8; 256]) {
        if self.waiting != 0 {
            let clocks = std::mem::take(&mut self.waiting);
            self.advance(regs, clocks);
        }
    }

    fn level(&self, regs: &[u8; 256]) -> i32 {
        let shape = regs[0x0d];
        let (goes_on, attack) = (shape & 8 != 0, shape & 4 != 0);
        let (alternate, hold) = (shape & 2 != 0, shape & 1 != 0);
        let envelope = if (hold || !goes_on) && self.envelope >= 32 {
            if goes_on && attack != alternate {
                31
            } else {
                0
            }
        } else {
            let up = attack != (alternate && self.envelope & 32 != 0);
            self.envelope as usize & 31 ^ if up { 0 } else { 31 }
        };

        let noise = self.noise & 1 != 0;
        let mixer = regs[7];
        (0..3)
            .filter(|&channel| {
                (self.tone[channel] || mixer & 1 << channel != 0)
                    && (noise || mixer & 8 << channel != 0)
            })
            .map(|channel| match regs[8 + channel] {
                volume if volume & 16 != 0 => AMPLITUDES[envelope],
                volume if volume & 15 == 0 => 0,
                volume => AMPLITUDES[usize::from(volume & 15) * 2 + 1],
            })
            .sum()
    }

    /// The average over a sample of the FM part, 4.5 clocks. The output lies
    /// between zero and full scale.
    pub fn sample(&mut self, regs: &[u8; 256]) -> i16 {
        // The parts that can be heard, as `advance` returns them.
        let (mut used, mut loud) = (0, false);
        for channel in 0..3 {
            let volume = regs[8 + channel];
            if volume & 31 != 0 {
                loud = true;
                used |= !regs[7] & 1 << channel | volume & 16;
                used |= u8::from(regs[7] & 8 << channel == 0) << 3;
            }
        }
        let clocks = 4 + u32::from(!self.halfway);
        let mut sum = if self.halfway { self.last } else { 0 };
        if used == 0 {
            // With tone and noise off a channel holds its volume.
            self.last = if loud { self.level(regs) } else { 0 };
            sum += (4 + clocks as i32) * self.last;
            self.waiting += clocks;
            if self.waiting >= MOST_WAITING {
                self.settle(regs);
            }
            self.halfway = !self.halfway;
            return (sum * 2 / 27) as i16;
        }
        self.settle(regs);
        let before = self.clone();
        if self.advance(regs, clocks) & used == 0 {
            // Most often nothing that is heard changes within one sample.
            self.last = self.level(regs);
            sum += (4 + clocks as i32) * self.last;
        } else {
            *self = before;
            for _ in 0..4 {
                self.advance(regs, 1);
                sum += 2 * self.level(regs);
            }
            if !self.halfway {
                self.advance(regs, 1);
                self.last = self.level(regs);
                sum += self.last;
            }
        }
        self.halfway = !self.halfway;
        (sum * 2 / 27) as i16
    }
}

/// Counts up to a period and from zero again. Returns how often it got there.
#[inline]
fn turn(count: &mut u16, period: u16, clocks: u32) -> u32 {
    let period = u32::from(period.max(1));
    // A period can become shorter than what was counted.
    let time = u32::from(*count).min(period - 1) + clocks;
    if time < period {
        *count = time as u16;
        return 0;
    }
    if period == 1 {
        *count = 0;
        return clocks;
    }
    *count = (time % period) as u16;
    time / period
}
