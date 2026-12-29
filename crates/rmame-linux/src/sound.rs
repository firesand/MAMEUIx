//! Sound output. The board makes its samples one picture at a time and by the
//! computer's clock, the sound card takes them in blocks and by its own. The
//! two never agree exactly, so the difference is stretched away over time,
//! far below what can be heard, and the queue between them stays short.

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rmame_core::AUDIO_SAMPLE_RATE;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

/// Queue between the game and the sound card, 1.3 seconds of stereo samples.
/// Only what the sound card's blocks need is ever used.
const QUEUE: usize = 1 << 16;
/// Longest burst: the samples of one picture at 55 pictures a second.
const PICTURE: usize = 873;

struct Shared {
    samples: Box<[AtomicU32]>,
    written: AtomicUsize,
    read: AtomicUsize,
    /// Forget what is queued, for a pause or a jump in the game.
    hush: AtomicBool,
    gaps: AtomicU32,
    delay_us: AtomicU32,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            samples: (0..QUEUE).map(|_| AtomicU32::new(0)).collect(),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            hush: AtomicBool::new(false),
            gaps: AtomicU32::new(0),
            delay_us: AtomicU32::new(0),
        })
    }

    /// Called by the game only. Samples a stalled sound card can't take in
    /// time are dropped.
    fn push(&self, samples: &[i16]) {
        let mut at = self.written.load(Relaxed);
        let free = QUEUE - at.wrapping_sub(self.read.load(Acquire));
        for pair in samples.as_chunks::<2>().0.iter().take(free) {
            let packed = u32::from(pair[0] as u16) | u32::from(pair[1] as u16) << 16;
            self.samples[at % QUEUE].store(packed, Relaxed);
            at = at.wrapping_add(1);
        }
        self.written.store(at, Release);
    }
}

const TAPS: usize = 32;
const PHASES: usize = 128;

/// A low-pass filter at every 128th of a sample, which gives the signal's value
/// anywhere between two samples.
struct Kernel(Box<[[f32; TAPS]]>);

impl Kernel {
    /// `step`: samples taken in for each one given out.
    fn new(step: f64) -> Self {
        use std::f64::consts::PI;
        // The top of the band both sides have, a little early for the slope.
        let cutoff = 0.94 / step.max(1.);
        let row = |phase: usize| {
            let centre = (TAPS / 2 - 1) as f64 + phase as f64 / PHASES as f64;
            let weights: [f64; TAPS] = std::array::from_fn(|i| {
                let x = i as f64 - centre;
                let sinc = if x == 0. {
                    1.
                } else {
                    (PI * cutoff * x).sin() / (PI * cutoff * x)
                };
                let w = PI * (x / (TAPS / 2) as f64).clamp(-1., 1.);
                sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2. * w).cos())
            });
            let sum: f64 = weights.iter().sum();
            weights.map(|w| (w / sum) as f32)
        };
        Self((0..=PHASES).map(row).collect())
    }

    /// `at` runs from 0 to 1 between the two samples in the middle.
    fn value(&self, samples: &[[f32; 2]; TAPS], at: f64) -> [f32; 2] {
        let place = at * PHASES as f64;
        let row = (place as usize).min(PHASES - 1);
        let part = (place - row as f64) as f32;
        let mut out = [0.; 2];
        for ((s, a), b) in samples.iter().zip(&self.0[row]).zip(&self.0[row + 1]) {
            let w = a + (b - a) * part;
            out[0] += s[0] * w;
            out[1] += s[1] * w;
        }
        out
    }
}

/// What a block longer than a picture needs on top of its own length. The next
/// picture can come just after such a block instead of just before it.
fn slack(need: usize) -> usize {
    need.saturating_sub(PICTURE).min(PICTURE)
}

/// Samples to have before a block of `need` starts the sound.
fn reserve(need: usize) -> usize {
    need.max(PICTURE) + slack(need)
}

/// The sound card's side of the queue.
struct Mixer {
    shared: Arc<Shared>,
    kernel: Kernel,
    /// The last samples, twice, so that they are always in one piece.
    recent: [[f32; 2]; TAPS * 2],
    newest: usize,
    at: f64,
    step: f64,
    /// Correction for the two clocks, at most half a percent.
    trim: f64,
    playing: bool,
    fade: f32,
    volume: f32,
    /// Samples that should always remain queued. Grows with each gap.
    margin: usize,
    lowest: usize,
    /// Samples one block takes. Sound cards that vary their blocks go on
    /// counting as large for a while after a large one.
    block: usize,
    until_check: usize,
    rate: usize,
}

impl Mixer {
    fn new(shared: Arc<Shared>, rate: u32, volume: u8) -> Self {
        let step = f64::from(AUDIO_SAMPLE_RATE) / f64::from(rate);
        // Loudness follows roughly the square of the level.
        let volume = f32::from(volume) / 100.;
        Self {
            shared,
            kernel: Kernel::new(step),
            recent: [[0.; 2]; TAPS * 2],
            newest: 0,
            at: 0.,
            step,
            trim: 0.,
            playing: false,
            fade: 0.,
            volume: volume * volume,
            margin: AUDIO_SAMPLE_RATE as usize / 200,
            lowest: usize::MAX,
            block: 0,
            until_check: rate as usize / 4,
            rate: rate as usize,
        }
    }

    fn stop(&mut self, gap: bool) {
        self.playing = false;
        self.lowest = usize::MAX;
        if gap {
            self.shared.gaps.fetch_add(1, Relaxed);
            self.margin = (self.margin * 3 / 2).min(AUDIO_SAMPLE_RATE as usize / 20);
        }
    }

    fn fill(&mut self, out: &mut [[f32; 2]]) {
        let shared = self.shared.clone();
        let mut read = shared.read.load(Relaxed);
        let written = shared.written.load(Acquire);
        let queued = |read| written.wrapping_sub(read);
        if shared.hush.swap(false, AcqRel) {
            read = written;
            self.stop(false);
        }
        let need = ((out.len() as f64 * self.step) as usize).min(QUEUE / 2);
        self.block = need.max(self.block - self.block / 16);
        let enough = self.margin + reserve(self.block);
        if queued(read) > enough + 3 * PICTURE {
            // The sound card slept. Join the game where it is now.
            read = written.wrapping_sub(enough);
            self.stop(self.playing);
        }
        if !self.playing && queued(read) >= self.margin + reserve(need) {
            self.playing = true;
            self.fade = 0.;
        }
        for frame in out.iter_mut() {
            self.at += self.step * (1. + self.trim);
            while self.at >= 1. {
                self.at -= 1.;
                if self.playing && queued(read) == 0 {
                    self.stop(true);
                }
                let sample = if self.playing {
                    let packed = shared.samples[read % QUEUE].load(Relaxed);
                    read = read.wrapping_add(1);
                    self.fade = (self.fade + 1. / 96.).min(1.);
                    [packed as i16, (packed >> 16) as i16]
                        .map(|s| f32::from(s) / 32768. * self.fade)
                } else {
                    // Let the last level die away instead of a click.
                    self.recent[self.newest].map(|s| s * 0.97)
                };
                self.newest = (self.newest + 1) % TAPS;
                self.recent[self.newest] = sample;
                self.recent[self.newest + TAPS] = sample;
            }
            let samples = self.recent[self.newest + 1..][..TAPS]
                .first_chunk()
                .unwrap();
            *frame = self
                .kernel
                .value(samples, self.at)
                .map(|s| (s * self.volume).clamp(-1., 1.));
        }
        shared.read.store(read, Release);
        if self.playing {
            self.lowest = self.lowest.min(queued(read));
        }
        self.until_check = self.until_check.saturating_sub(out.len());
        if self.until_check == 0 {
            // What is left differs from block to block, as pictures come in
            // between. Only the least of several says something.
            self.until_check = (self.rate / 4).max(8 * out.len()).min(3 * self.rate);
            if self.lowest != usize::MAX {
                let excess = self.lowest as f64 - self.margin as f64;
                // What long blocks have on top may come and go.
                let excess = excess - excess.clamp(0., slack(self.block) as f64);
                let wanted = (excess * 2e-5).clamp(-0.005, 0.005);
                self.trim += (wanted - self.trim) * 0.5;
            }
            self.lowest = usize::MAX;
        }
    }
}

/// Whether the driver used up all it had and fell silent in the time between
/// two calls. It had `ahead` waiting, and at least the last block.
fn ran_dry(between: Duration, ahead: Duration, last_block: Duration) -> bool {
    between > ahead.max(last_block) + Duration::from_millis(40)
}

pub(crate) struct Sound {
    _stream: cpal::Stream,
    shared: Arc<Shared>,
}

impl Sound {
    pub fn open(volume: u8) -> Result<Self> {
        let host = cpal::default_host();
        let default = || {
            let device = host.default_output_device().context("No audio device")?;
            Self::open_device(device, volume)
        };
        let named = |name: &str| -> Result<Self> {
            let device = host
                .devices()?
                .find(|d| d.name().is_ok_and(|s| s == name))
                .with_context(|| format!("Audio device {name:?} unavailable"))?;
            Self::open_device(device, volume)
        };
        if let Some(name) = std::env::var_os("RMAME_AUDIO_DEVICE") {
            return match name.to_str().context("Invalid audio device name")? {
                "default" => default(),
                name => named(name),
            };
        }
        // Access the named ALSA PipeWire PCM directly on an active desktop.
        // The ALSA default may be a broken Pulse bridge. If the daemon goes
        // away or the plugin isn't installed, retain the normal default path.
        let live = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .is_some_and(|dir| dir.join("pipewire-0").exists());
        if live {
            named("pipewire").or_else(|_| default())
        } else {
            default().or_else(|_| named("pipewire"))
        }
    }

    fn open_device(device: cpal::Device, volume: u8) -> Result<Self> {
        use cpal::SampleFormat::*;
        let formats = [F32, I16, I32, U16];
        let rate = |c: &cpal::SupportedStreamConfigRange| {
            AUDIO_SAMPLE_RATE.clamp(c.min_sample_rate().0, c.max_sample_rate().0)
        };
        let config = device
            .supported_output_configs()?
            .filter(|c| formats.contains(&c.sample_format()))
            .min_by_key(|c| {
                (
                    c.channels() != 2,
                    rate(c).abs_diff(AUDIO_SAMPLE_RATE),
                    c.channels(),
                    formats.iter().position(|f| *f == c.sample_format()),
                )
            })
            .context("No usable sound format")?;
        let rate = rate(&config);
        // The usual 100 ms in the driver would be most of the delay.
        let sizes = [32, 64].map(|ms| cpal::BufferSize::Fixed(rate * ms / 4000 * 4));
        let mut result = Err(anyhow::anyhow!("no buffer size"));
        for buffer_size in sizes.into_iter().chain([cpal::BufferSize::Default]) {
            let stream = cpal::StreamConfig {
                channels: config.channels(),
                sample_rate: cpal::SampleRate(rate),
                buffer_size,
            };
            result = match config.sample_format() {
                F32 => Self::start::<f32>(&device, &stream, volume),
                I16 => Self::start::<i16>(&device, &stream, volume),
                I32 => Self::start::<i32>(&device, &stream, volume),
                U16 => Self::start::<u16>(&device, &stream, volume),
                other => bail!("unexpected sound format {other}"),
            };
            if result.is_ok() {
                break;
            }
        }
        result
    }

    fn start<T: cpal::SizedSample + cpal::FromSample<f32>>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        volume: u8,
    ) -> Result<Self> {
        let shared = Shared::new();
        let rate = config.sample_rate.0;
        let channels = usize::from(config.channels);
        let buffer = match config.buffer_size {
            cpal::BufferSize::Fixed(frames) => frames as usize,
            cpal::BufferSize::Default => 0,
        };
        let mut mixer = Mixer::new(shared.clone(), rate, volume);
        let mut mixed = Vec::new();
        let mut last: Option<(Instant, Duration)> = None;
        let stream = device.build_output_stream(
            config,
            move |out: &mut [T], info| {
                let now = Instant::now();
                let time = info.timestamp();
                let ahead = time.playback.duration_since(&time.callback);
                let ahead = ahead.unwrap_or_default();
                // The driver restarts without a word after running dry.
                if last.is_some_and(|(t, block)| ran_dry(now - t, ahead, block)) && mixer.playing {
                    mixer.stop(true);
                }
                let block = (out.len() / channels) as f64 / f64::from(rate);
                last = Some((now, Duration::from_secs_f64(block)));
                mixed.clear();
                mixed.resize(out.len() / channels, [0f32; 2]);
                let queue = &mixer.shared;
                let queued = queue.written.load(Relaxed) - queue.read.load(Relaxed);
                let queued = (queued + TAPS / 2) as u32 * 1000 / (AUDIO_SAMPLE_RATE / 1000);
                // Some drivers report nothing, but what they don't ask for now is
                // still waiting in their buffer.
                let held = buffer.saturating_sub(out.len() / channels) as f64;
                let held = Duration::from_secs_f64(held / f64::from(rate));
                let delay = queued + ahead.max(held).as_micros() as u32;
                let old = queue.delay_us.load(Relaxed);
                let smooth = if old == 0 {
                    delay
                } else {
                    old - old / 64 + delay / 64
                };
                queue.delay_us.store(smooth, Relaxed);
                mixer.fill(&mut mixed);
                for (out, [left, right]) in out.chunks_exact_mut(channels).zip(&mixed) {
                    out.fill(T::EQUILIBRIUM);
                    if let [l, r, ..] = out {
                        *l = T::from_sample(*left);
                        *r = T::from_sample(*right);
                    } else {
                        out[0] = T::from_sample((left + right) * 0.5);
                    }
                }
            },
            |err| eprintln!("Audio output error ({err})"),
            None,
        )?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            shared,
        })
    }

    pub fn push(&self, samples: &[i16]) {
        self.shared.push(samples);
    }

    /// Fall silent until new samples come.
    pub fn hush(&self) {
        self.shared.hush.store(true, Release);
    }

    /// Interruptions so far, and the time from the board to the sound card.
    pub fn report(&self) -> (u32, Duration) {
        let delay = u64::from(self.shared.delay_us.load(Relaxed));
        (self.shared.gaps.load(Relaxed), Duration::from_micros(delay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game at `refresh` pictures a second and a sound card that takes blocks
    /// of `block` samples at `rate`, both on their own clocks. `late` delays a
    /// picture's sound, given its number. Returns the played sound.
    fn play(
        mixer: &mut Mixer,
        refresh: f64,
        block: usize,
        rate: f64,
        seconds: f64,
        mut late: impl FnMut(u32) -> f64,
    ) -> Vec<[f32; 2]> {
        let (mut picture, mut made) = (0, 0);
        let mut out = Vec::new();
        let mut buffer = vec![[0f32; 2]; block];
        let mut due = 0.;
        for n in 0..(seconds * rate / block as f64) as u32 {
            let now = f64::from(n) * block as f64 / rate;
            while due <= now {
                picture += 1;
                let end = (f64::from(picture) / refresh * 48000.) as u32;
                let sound: Vec<i16> = (made..end)
                    .flat_map(|i| {
                        let t = f64::from(i) / 48000. * std::f64::consts::TAU;
                        [(t * 440.).sin(), (t * 3000.).sin()].map(|s| (s * 12000.) as i16)
                    })
                    .collect();
                made = end;
                mixer.shared.push(&sound);
                due = f64::from(picture) / refresh + late(picture);
            }
            mixer.fill(&mut buffer);
            out.extend(&buffer);
        }
        out
    }

    #[test]
    fn clocks_that_disagree_never_cause_a_gap_or_a_long_queue() {
        for (rate, error) in [(48000, 0.), (48000, 4e-4), (48000, -4e-4), (44100, 1e-3)] {
            for (refresh, block) in [(59.17, 384), (54.25, 384), (60., 1024)] {
                let shared = Shared::new();
                let mut mixer = Mixer::new(shared.clone(), rate, 100);
                let real = f64::from(rate) * (1. + error);
                play(&mut mixer, refresh, block, real, 90., |_| 0.);
                let queued = shared.written.load(Relaxed) - shared.read.load(Relaxed);
                assert_eq!(shared.gaps.load(Relaxed), 0, "{rate} {error} {refresh}");
                assert!(queued < 240 + PICTURE + 200, "{queued} left");
                // Within a cent, the hundredth part of a semitone.
                assert!((mixer.trim + error).abs() < 5e-4, "{}", mixer.trim);
            }
        }
    }

    #[test]
    fn the_queue_grows_only_as_far_as_a_busy_computer_needs() {
        let shared = Shared::new();
        let mut mixer = Mixer::new(shared.clone(), 48000, 100);
        // Every fiftieth picture comes 14 ms late.
        let late = |n: u32| f64::from(u8::from(n.is_multiple_of(50))) * 0.014;
        play(&mut mixer, 60., 384, 48000., 60., late);
        let gaps = shared.gaps.load(Relaxed);
        assert!((1..=4).contains(&gaps), "{gaps}");
        play(&mut mixer, 60., 384, 48000., 60., late);
        assert_eq!(shared.gaps.load(Relaxed), gaps);
    }

    #[test]
    fn sound_cards_that_take_long_blocks_still_get_sound() {
        for (rate, block) in [
            (48000, 2048),
            (48000, 3840),
            (48000, 4096),
            (44100, 8192),
            (48000, 16384),
            (96000, 16384),
        ] {
            let shared = Shared::new();
            let mut mixer = Mixer::new(shared.clone(), rate, 100);
            let out = play(&mut mixer, 59.17, block, f64::from(rate), 60., |_| 0.);
            let gaps = shared.gaps.load(Relaxed);
            assert_eq!(gaps, 0, "{block} at {rate}");
            // A tone at this level never rests for 5 ms.
            let start = out.iter().position(|s| s[0].abs() > 0.1);
            let start = start.unwrap_or_else(|| panic!("silent, {block} at {rate}"));
            assert!(start < 4 * block + 9600, "{start}, {block} at {rate}");
            for part in out[start + 200..].chunks_exact(rate as usize / 200) {
                assert!(part.iter().any(|s| s[0].abs() > 0.1));
            }
            // The two clocks agree, and any correction is heard as pitch.
            assert!(mixer.trim.abs() < 1e-3, "{}, {block} at {rate}", mixer.trim);
            for (refresh, error) in [(60., 4e-4), (59.17, -4e-4), (54.25, -1e-3)] {
                let shared = Shared::new();
                let mut mixer = Mixer::new(shared.clone(), rate, 100);
                let real = f64::from(rate) * (1. + error);
                play(&mut mixer, refresh, block, real, 90., |_| 0.);
                let gaps = shared.gaps.load(Relaxed);
                assert!(gaps <= 1, "{gaps}, {block} at {rate}, {refresh} {error}");
            }
        }
    }

    #[test]
    fn a_long_block_is_no_interruption() {
        let ms = Duration::from_millis;
        assert!(!ran_dry(ms(8), ms(24), ms(8)));
        assert!(ran_dry(ms(80), ms(24), ms(8)));
        // 4096 samples from a driver that doesn't say how much it holds.
        assert!(!ran_dry(ms(86), ms(0), ms(85)));
        assert!(ran_dry(ms(140), ms(0), ms(85)));
    }

    #[test]
    fn a_block_of_any_size_can_follow_any_other() {
        for sizes in [&[4096, 256][..], &[256, 256, 256, 6000], &[20000, 100]] {
            let shared = Shared::new();
            let mut mixer = Mixer::new(shared.clone(), 48000, 100);
            let (mut played, mut made, mut heard) = (0, 0, 0);
            for n in 0..2000 {
                while made <= played {
                    mixer.shared.push(&[9000; 1622]);
                    made += 811;
                }
                let mut out = vec![[0f32; 2]; sizes[n % sizes.len()]];
                mixer.fill(&mut out);
                played += out.len();
                heard += out.iter().filter(|s| s[0] > 0.2).count();
            }
            let gaps = shared.gaps.load(Relaxed);
            assert!(gaps <= 8, "{gaps} gaps, {sizes:?}");
            assert!(heard * 10 > played * 9, "{heard} of {played}, {sizes:?}");
        }
    }

    #[test]
    fn a_pause_is_silent_and_neither_a_gap_nor_a_click() {
        let shared = Shared::new();
        let mut mixer = Mixer::new(shared.clone(), 48000, 100);
        let mut out = play(&mut mixer, 60., 384, 48000., 1., |_| 0.);
        shared.hush.store(true, Relaxed);
        let mut quiet = vec![[0f32; 2]; 9600];
        mixer.fill(&mut quiet);
        out.extend(&quiet);
        assert_eq!(shared.gaps.load(Relaxed), 0);
        assert!(quiet[4800..].iter().all(|s| s[0].abs() < 1e-4));
        assert!(out.iter().any(|s| s[0] > 0.3));
        // A 440 Hz tone at this level moves by 0.02 from sample to sample.
        for pair in out.windows(2) {
            assert!((pair[1][0] - pair[0][0]).abs() < 0.04);
        }
    }

    #[test]
    fn tones_stay_pure_at_any_rate() {
        for step in [1.003, 48000. / 44100., 0.5] {
            let kernel = Kernel::new(step);
            for tone in [200., 3000., 12000.] {
                let wave = |n: f64| (n * tone / 48000. * std::f64::consts::TAU).sin();
                for i in 0..500 {
                    let place = 100. + f64::from(i) * step;
                    let first = place.floor() - (TAPS / 2 - 1) as f64;
                    let samples: [[f32; 2]; TAPS] =
                        std::array::from_fn(|k| [wave(first + k as f64) as f32; 2]);
                    let error = f64::from(kernel.value(&samples, place.fract())[0]) - wave(place);
                    // 60 dB below the tone.
                    assert!(error.abs() < 1e-3, "{step} {tone}: {error}");
                }
            }
        }
    }
}
