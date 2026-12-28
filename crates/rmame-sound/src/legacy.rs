//! Reads the snapshots from before the chips computed FM in integers.
//! Registers, timers and sample positions carry over as they are. Envelopes
//! and phases were fractions and land on the nearest step of the chip.

use crate::{
    fm::{self, Channel, Timers},
    state::{fields, invalid},
};
use rmame_core::CoreError;

#[derive(Clone, Copy, Default)]
struct OldOperator {
    phase: f32,
    level: f32,
    stage: u8,
    registers: [u8; 9],
    keyed: bool,
}
fields!(OldOperator, phase, level, stage, registers, keyed);

/// `registers` repeat what the chip's registers hold, here and below.
#[derive(Clone, Copy)]
pub(super) struct OldChannel<const R: usize> {
    ops: [OldOperator; 4],
    pub registers: [u8; R],
    feedback: [f32; 2],
}
fields!(OldChannel<R> [const R: usize], ops, registers, feedback);

impl<const R: usize> OldChannel<R> {
    const EMPTY: Self = Self {
        ops: [OldOperator {
            phase: 0.0,
            level: 0.0,
            stage: 0,
            registers: [0; 9],
            keyed: false,
        }; 4],
        registers: [0; R],
        feedback: [0.0; 2],
    };

    /// `order` gives the place that each operator had.
    pub fn upgrade(&self, order: [usize; 4]) -> Result<Channel, CoreError> {
        let mut channel = Channel::default();
        for (new, place) in channel.ops.iter_mut().zip(order) {
            let old = &self.ops[place];
            if !(0.0..1.0).contains(&old.phase) || !(0.0..=1.0).contains(&old.level) {
                return Err(invalid());
            }
            new.phase = (old.phase * (1 << 20) as f32) as u32;
            new.attenuation = (-64.0 * old.level.log2()).clamp(0.0, fm::OFF.into()) as u16;
            new.stage = *[fm::RELEASE, fm::ATTACK, fm::DECAY, fm::SUSTAIN, fm::RELEASE]
                .get(usize::from(old.stage))
                .ok_or_else(invalid)?;
            new.keyed = old.keyed;
            new.held = old.keyed.into();
        }
        if !self.feedback.iter().all(|v| (-1.0..=1.0).contains(v)) {
            return Err(invalid());
        }
        let [newest, older] = self.feedback.map(|wave| (wave * 8184.0) as i16);
        channel.feedback = [older, newest];
        channel.newest = newest;
        Ok(channel)
    }
}

pub(super) struct Opm {
    pub address: u8,
    pub regs: [u8; 256],
    pub channels: [OldChannel<6>; 8],
    pub timers: Timers,
    pins: [bool; 2],
}
fields!(Opm, address, regs, channels, timers, pins);

impl Default for Opm {
    fn default() -> Self {
        Self {
            address: 0,
            regs: [0; 256],
            channels: [OldChannel::EMPTY; 8],
            timers: Timers::default(),
            pins: [false; 2],
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct OldAdpcmA {
    pub playing: bool,
    pub address: u64,
    end: u64,
    pub halfway: bool,
    pub signal: i32,
    pub step: i32,
    registers: [u8; 3],
    time: u64,
}
fields!(
    OldAdpcmA, playing, address, end, halfway, signal, step, registers, time
);

#[derive(Clone, Copy, Default)]
pub(super) struct OldAdpcmB {
    pub playing: bool,
    pub repeat: bool,
    start: u64,
    pub end: u64,
    pub address: u64,
    pub halfway: bool,
    registers: [u8; 5],
    pub signal: i32,
    pub step: i32,
    time: u64,
}
fields!(
    OldAdpcmB, playing, repeat, start, end, address, halfway, registers, signal, step, time
);

pub(super) struct Opn {
    pub address: u16,
    pub regs: [[u8; 256]; 2],
    pub timers: Timers,
    pub busy: u8,
    pub end_flags: u8,
    pub flag_mask: u8,
    pub tone_count: [u32; 3],
    fraction: u64,
    pub tone: [bool; 3],
    pub noise_count: u32,
    pub noise: u32,
    pub channels: [OldChannel<7>; 4],
    total_level: u8,
    pub adpcm_a: [OldAdpcmA; 6],
    pub adpcm_b: OldAdpcmB,
}
fields!(
    Opn,
    address,
    regs,
    timers,
    busy,
    end_flags,
    flag_mask,
    tone_count,
    fraction,
    tone,
    noise_count,
    noise,
    channels,
    total_level,
    adpcm_a,
    adpcm_b
);

impl Default for Opn {
    fn default() -> Self {
        Self {
            address: 0,
            regs: [[0; 256]; 2],
            timers: Timers::default(),
            busy: 0,
            end_flags: 0,
            flag_mask: 0,
            tone_count: [0; 3],
            fraction: 0,
            tone: [false; 3],
            noise_count: 0,
            noise: 1,
            channels: [OldChannel::EMPTY; 4],
            total_level: 0,
            adpcm_a: Default::default(),
            adpcm_b: Default::default(),
        }
    }
}
