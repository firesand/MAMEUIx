//! Brings the samples of a chip to the rate of the host, and keeps the time at
//! which each one is due.
//!
//! The filter passes 20 kHz and stops what would fold back below that. It has
//! minimum phase, like the analog filters behind the converters of the boards:
//! a sound starts at once, two or three chip samples late at most, and nothing
//! rings ahead of it.

use crate::state;
use std::sync::{Arc, Mutex};

const TAPS: usize = 32;
/// Filters are stored for this many positions between two chip samples.
const PHASES: usize = 64;
const PHASE_BITS: u32 = 10;
const ONE_BITS: u32 = 14;
const ONE: i32 = 1 << ONE_BITS;
/// Samples kept, a power of two. All but `TAPS` may lie ahead of the host.
const KEPT: usize = 64;

/// One row for each phase and the next whole sample, the oldest tap first.
type Filter = [[i16; TAPS]; PHASES + 1];

#[derive(Clone)]
pub(super) struct Stream<const C: usize> {
    /// Lengths of a host and a chip sample in units of 1/`rate` chip clocks.
    host: u64,
    chip: u64,
    rate: u64,
    filter: Arc<Filter>,
    /// The time from the newest chip sample to the latest host sample.
    position: u64,
    /// How far the CPU has run past the latest host sample.
    ahead: i64,
    /// Chip clocks to add to that.
    clocks: u32,
    /// Chip samples made for the time after the latest host sample.
    lead: i32,
    newest: u32,
    /// Twice the same, so that any `TAPS` samples lie in one piece.
    samples: [[i16; 2 * KEPT]; C],
    /// How many samples before the newest are equal to it. Not saved.
    same: [u32; C],
    /// All that the chip has made, to compare with a reference.
    #[cfg(test)]
    pub log: Vec<[i16; C]>,
}
state::fields!(Stream<C> [const C: usize], position, ahead, clocks, lead, newest, samples);

impl<const C: usize> std::fmt::Debug for Stream<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream")
            .field("position", &self.position)
            .field("ahead", &self.ahead)
            .field("lead", &self.lead)
            .finish_non_exhaustive()
    }
}

impl<const C: usize> Stream<C> {
    pub fn new(clock: u32, divider: u32, rate: u32) -> Self {
        let (host, chip) = (u64::from(clock), u64::from(divider) * u64::from(rate));
        Self {
            host,
            chip,
            rate: rate.into(),
            filter: filter(host, chip),
            position: 0,
            ahead: 0,
            clocks: 0,
            lead: 0,
            newest: 0,
            samples: [[0; 2 * KEPT]; C],
            same: [0; C],
            #[cfg(test)]
            log: Vec::new(),
        }
    }

    pub fn valid(&self) -> bool {
        self.position < self.chip
            && self.ahead.unsigned_abs() <= 4 * self.host
            && (0..=(KEPT - TAPS) as i32).contains(&self.lead)
            && self.newest < KEPT as u32
    }

    /// After a load.
    pub fn restored(&mut self) {
        self.same = [0; C];
    }

    /// The CPU has run for some chip clocks.
    #[inline]
    pub fn run(&mut self, clocks: u32) {
        self.clocks = self.clocks.saturating_add(clocks);
    }

    /// Where the CPU does not keep step with the sound, it is held within a few
    /// host samples.
    fn settle(&mut self) {
        let clocks = std::mem::take(&mut self.clocks);
        let ahead = self.ahead + i64::from(clocks) * self.rate as i64;
        self.ahead = ahead.min(4 * self.host as i64);
    }

    /// Chip samples to make before the CPU may change a register.
    pub fn due(&mut self) -> u32 {
        self.settle();
        let time = self.position + self.ahead.max(0) as u64;
        let room = (KEPT - TAPS) as u64;
        ((time / self.chip).min(room) as u32).saturating_sub(self.lead as u32)
    }

    /// Goes on by a host sample. Returns the chip samples to make for it.
    pub fn advance(&mut self) -> u32 {
        self.settle();
        let host = self.host as i64;
        self.ahead = (self.ahead - host).max(-host);
        self.position += self.host;
        while self.position >= self.chip {
            self.position -= self.chip;
            self.lead -= 1;
        }
        // `push` makes up for what is missing.
        self.lead.min(0).unsigned_abs()
    }

    pub fn push(&mut self, sample: [i16; C]) {
        self.newest = (self.newest + 1) % KEPT as u32;
        self.lead += 1;
        #[cfg(test)]
        self.log.push(sample);
        for ((channel, same), value) in self.samples.iter_mut().zip(&mut self.same).zip(sample) {
            let before = channel[self.newest as usize + KEPT - 1];
            *same = if value == before {
                same.saturating_add(1)
            } else {
                0
            };
            channel[self.newest as usize] = value;
            channel[self.newest as usize + KEPT] = value;
        }
    }

    /// The latest host sample.
    pub fn read(&self) -> [i16; C] {
        let time = self.position * (PHASES << PHASE_BITS) as u64 / self.chip;
        let (phase, part) = (
            time as usize >> PHASE_BITS,
            time as i64 & ((1 << PHASE_BITS) - 1),
        );
        let end = (self.newest as usize + KEPT - self.lead as usize) % KEPT + KEPT + 1;
        std::array::from_fn(|i| {
            let window: &[i16; TAPS] = self.samples[i][end - TAPS..end].try_into().unwrap();
            if self.same[i] as usize >= self.lead as usize + TAPS {
                // The filter passes a constant unchanged.
                return window[0];
            }
            let [a, b] = [0, 1].map(|next| apply(&self.filter[phase + next], window));
            let sum = (i64::from(a) << PHASE_BITS) + i64::from(b - a) * part;
            // A shift rounds alike on both sides of zero, a division would not.
            let bits = ONE_BITS + PHASE_BITS;
            ((sum + (1 << (bits - 1))) >> bits).clamp(-0x8000, 0x7fff) as i16
        })
    }
}

/// Compiled on its own, this becomes a few vector instructions.
#[inline(never)]
fn apply(row: &[i16; TAPS], window: &[i16; TAPS]) -> i32 {
    let products = row.iter().zip(window);
    products.map(|(&f, &v)| i32::from(f) * i32::from(v)).sum()
}

/// Filters depend on nothing but the two rates.
fn filter(host: u64, chip: u64) -> Arc<Filter> {
    type Known = ((u64, u64), Arc<Filter>);
    static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((_, filter)) = known.iter().find(|(rates, _)| *rates == (host, chip)) {
        return filter.clone();
    }
    let filter = Arc::new(design(chip as f64 / host as f64));
    known.push(((host, chip), filter.clone()));
    filter
}

/// Lays out a low pass filter for a chip sample that lasts `ratio` host samples.
fn design(ratio: f64) -> Filter {
    use std::f64::consts::PI;
    const LENGTH: usize = TAPS * PHASES;
    const SIZE: usize = 8 * LENGTH;
    // Everything above half the lower rate goes, in cycles per chip sample.
    let cutoff = ratio.min(1.0) / 2.0;
    // A sinc under a Kaiser window, 70 dB down 4 kHz above the cutoff.
    let mut wave = vec![(0.0, 0.0); SIZE];
    for (i, value) in wave[1..LENGTH].iter_mut().enumerate() {
        let x = (i + 1) as f64 / PHASES as f64 - TAPS as f64 / 2.0;
        let edge = 2.0 * x / TAPS as f64;
        let angle = 2.0 * PI * cutoff * x;
        let sinc = if x == 0.0 { 1.0 } else { angle.sin() / angle };
        value.0 = sinc * bessel(7.0 * (1.0 - edge * edge).max(0.0).sqrt());
    }
    // The same spectrum with minimum phase, through the folded cepstrum.
    fourier(&mut wave, 1.0);
    let peak = wave.iter().map(|z| z.0.hypot(z.1)).fold(0.0, f64::max);
    for z in &mut wave {
        *z = ((z.0.hypot(z.1) / peak).max(1e-5).ln(), 0.0);
    }
    fourier(&mut wave, -1.0);
    for (i, z) in wave.iter_mut().enumerate() {
        let fold = match i {
            0 => 1.0,
            _ if i < SIZE / 2 => 2.0,
            _ if i == SIZE / 2 => 1.0,
            _ => 0.0,
        };
        *z = (z.0 * fold / SIZE as f64, 0.0);
    }
    fourier(&mut wave, 1.0);
    for z in &mut wave {
        let (sin, cos) = z.1.sin_cos();
        *z = (z.0.exp() * cos, z.0.exp() * sin);
    }
    fourier(&mut wave, -1.0);

    let mut rows = [[0; TAPS]; PHASES + 1];
    for (phase, row) in rows.iter_mut().enumerate() {
        // Each row passes a constant unchanged.
        let taps: [f64; TAPS] =
            std::array::from_fn(|tap| wave[(TAPS - 1 - tap) * PHASES + phase].0);
        let sum: f64 = taps.iter().sum();
        *row = taps.map(|tap| (tap / sum * f64::from(ONE)).round() as i16);
        let rest = ONE - row.iter().map(|&tap| i32::from(tap)).sum::<i32>();
        let largest = row.iter_mut().max_by_key(|tap| **tap).unwrap();
        *largest += rest as i16;
    }
    rows
}

fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    let terms = (1..40).map(|n| {
        term *= (x / 2.0 / f64::from(n)).powi(2);
        term
    });
    1.0 + terms.sum::<f64>()
}

/// Discrete Fourier transform, unscaled. The length is a power of two.
fn fourier(wave: &mut [(f64, f64)], sign: f64) {
    let half = wave.len() / 2;
    if half == 0 {
        return;
    }
    let (mut even, mut odd): (Vec<_>, Vec<_>) = wave
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0], pair[1]))
        .unzip();
    fourier(&mut even, sign);
    fourier(&mut odd, sign);
    for i in 0..half {
        let angle = -sign * std::f64::consts::PI * i as f64 / half as f64;
        let ((sin, cos), (a, b)) = (angle.sin_cos(), odd[i]);
        let turned = (a * cos - b * sin, a * sin + b * cos);
        wave[i] = (even[i].0 + turned.0, even[i].1 + turned.1);
        wave[i + half] = (even[i].0 - turned.0, even[i].1 - turned.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [(u32, u32, u32); 4] = [
        (3_579_545, 64, 48_000),
        (3_579_545, 64, 44_100),
        (4_000_000, 64, 48_000),
        (8_000_000, 144, 48_000),
    ];

    /// The part of a tone that comes out at the frequency `heard`.
    fn gain((clock, divider, rate): (u32, u32, u32), tone: f64, heard: f64) -> f64 {
        use std::f64::consts::TAU;
        let mut stream = Stream::<1>::new(clock, divider, rate);
        let chip = f64::from(clock) / f64::from(divider);
        let (mut made, mut sum) = (0, (0.0, 0.0));
        let count = 9600;
        for i in 0..count + 100 {
            for _ in 0..stream.advance() {
                made += 1;
                let wave = (TAU * tone * f64::from(made) / chip).sin();
                stream.push([(wave * 16384.0) as i16]);
            }
            let [value] = stream.read();
            if i >= 100 {
                let (sin, cos) = (TAU * heard * f64::from(i) / f64::from(rate)).sin_cos();
                sum = (
                    sum.0 + f64::from(value) * sin,
                    sum.1 + f64::from(value) * cos,
                );
            }
        }
        sum.0.hypot(sum.1) / f64::from(count) / 8192.0
    }

    #[test]
    fn passes_the_audible_range_and_folds_nothing_into_it() {
        for rates in RATES {
            let limit = if rates.2 == 48_000 {
                20_000.0
            } else {
                18_000.0
            };
            for tone in [100.0, 1000.0, 10_000.0, 16_000.0, limit] {
                let gain = 20.0 * gain(rates, tone, tone).log10();
                assert!(gain.abs() < 0.05, "{rates:?} {tone} Hz: {gain} dB");
            }
            // What the chip makes above the host's range would come back below.
            for fold in [100.0, 10_000.0, 16_000.0, limit] {
                let tone = f64::from(rates.2) - fold;
                if tone * 2.0 < f64::from(rates.0) / f64::from(rates.1) {
                    let gain = 20.0 * gain(rates, tone, fold).log10();
                    assert!(gain < -50.0, "{rates:?} {tone} Hz: {gain} dB");
                }
            }
        }
    }

    #[test]
    fn starts_at_once_and_keeps_a_constant() {
        for (clock, divider, rate) in RATES {
            let mut stream = Stream::<2>::new(clock, divider, rate);
            let heard: Vec<[i16; 2]> = (0..120)
                .map(|_| {
                    for _ in 0..stream.advance() {
                        stream.push([10_000, -10_001]);
                    }
                    let value = stream.read();
                    // With the shortcut for constants and without.
                    let mut filtered = stream.clone();
                    filtered.restored();
                    assert_eq!(filtered.read(), value);
                    value
                })
                .collect();
            // Half way up within three chip samples, and flat after the filter.
            assert!(heard[3][0] > 5000 && heard[3][1] < -5000, "{heard:?}");
            assert!(heard[32..].iter().all(|&value| value == [10_000, -10_001]));
        }
    }

    #[test]
    fn follows_the_cpu_and_bounds_it() {
        let mut stream = Stream::<1>::new(8_000_000, 144, 48_000);
        // The first chip sample is over after 144 clocks.
        stream.run(143);
        assert_eq!(stream.due(), 0);
        stream.run(1);
        assert_eq!(stream.due(), 1);
        stream.push([1]);
        assert_eq!(stream.due(), 0);
        // The host sample at 166.7 clocks needs no other.
        assert_eq!(stream.advance(), 0);
        assert_eq!(stream.advance(), 1);
        stream.push([1]);
        // A CPU that never stops for sound cannot fill the store.
        stream.run(u32::MAX);
        assert!(stream.due() < 8);
        assert!(stream.valid());
    }
}
