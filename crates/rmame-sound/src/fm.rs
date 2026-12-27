//! Shared Yamaha OPM/OPNB envelopes and timer behavior. The timer registers specify the
//! reload value. An in-flight interval keeps its previous length.
use crate::state::{self, Binary};
use rmame_core::CoreError;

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
    fn periods(&self, prescale: u32) -> [u32; 2] {
        [
            (1024 - self.reload_a as u32) * prescale,
            (256 - self.reload_b as u32) * 16 * prescale,
        ]
    }

    pub fn write(&mut self, reg: u8, data: u8, prescale: u32) {
        match reg {
            0 => self.reload_a = (data as u16) << 2 | self.reload_a & 3,
            1 => self.reload_a = self.reload_a & !3 | (data & 3) as u16,
            2 => self.reload_b = data,
            3 => {
                self.control = data & 15;
                self.status &= !(data >> 4);
                for (i, period) in self.periods(prescale).into_iter().enumerate() {
                    if data & (1 << i) == 0 {
                        self.remaining[i] = 0;
                    } else if self.remaining[i] == 0 {
                        self.remaining[i] = period;
                    }
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn advance(&mut self, clocks: u64, prescale: u32) {
        for (i, period) in self.periods(prescale).into_iter().enumerate() {
            let remaining = self.remaining[i] as u64;
            if remaining == 0 {
                continue;
            }
            if clocks < remaining {
                self.remaining[i] -= clocks as u32;
            } else {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum EnvStage {
    Off,
    Attack,
    Decay1,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Operator {
    pub phase: f32,
    env: f32,
    stage: EnvStage,
    pub tl: u8,
    pub mul: u8,
    pub dt1: u8,
    pub dt2: u8,
    pub ar: u8,
    pub d1r: u8,
    pub d2r: u8,
    pub d1l: u8,
    pub rr: u8,
    key_on: bool,
}

impl Default for Operator {
    fn default() -> Self {
        Self {
            phase: 0.0,
            env: 0.0,
            stage: EnvStage::Off,
            tl: 127,
            mul: 1,
            dt1: 0,
            dt2: 0,
            ar: 31,
            d1r: 0,
            d2r: 0,
            d1l: 0,
            rr: 7,
            key_on: false,
        }
    }
}

impl Operator {
    pub fn set_key(&mut self, on: bool) {
        if on && !self.key_on {
            self.key_on = true;
            self.phase = 0.0;
            self.stage = EnvStage::Attack;
        } else if !on && self.key_on {
            self.key_on = false;
            if self.stage != EnvStage::Off {
                self.stage = EnvStage::Release;
            }
        }
    }

    #[inline]
    pub fn step_envelope(&mut self, inv_sr: f32) -> f32 {
        match self.stage {
            EnvStage::Off => {
                self.env = 0.0;
            }
            EnvStage::Attack => {
                if self.ar == 0 {
                    // AR=0 holds silent
                } else {
                    let rate = (2.0f32).powf((self.ar as f32 - 12.0) * 0.32) * 18.0;
                    self.env += rate * inv_sr;
                    if self.env >= 1.0 {
                        self.env = 1.0;
                        self.stage = EnvStage::Decay1;
                    }
                }
            }
            EnvStage::Decay1 => {
                let sustain_target = if self.d1l >= 15 {
                    0.0
                } else {
                    10.0f32.powf(-(self.d1l as f32 * 3.0) / 20.0)
                };
                if self.env <= sustain_target {
                    self.env = sustain_target;
                    self.stage = EnvStage::Sustain;
                } else if self.d1r > 0 {
                    let rate = (2.0f32).powf((self.d1r as f32 - 14.0) * 0.28) * 3.5;
                    self.env = (self.env - rate * inv_sr).max(sustain_target);
                }
            }
            EnvStage::Sustain => {
                if self.d2r > 0 {
                    let rate = (2.0f32).powf((self.d2r as f32 - 16.0) * 0.26) * 2.0;
                    self.env = (self.env - rate * inv_sr).max(0.0);
                    if self.env <= 0.0001 {
                        self.env = 0.0;
                        self.stage = EnvStage::Off;
                    }
                }
            }
            EnvStage::Release => {
                let rr_eff = (self.rr as f32) * 2.0 + 1.0;
                let rate = (2.0f32).powf((rr_eff - 14.0) * 0.28) * 6.0;
                self.env -= rate * inv_sr;
                if self.env <= 0.0002 {
                    self.env = 0.0;
                    self.stage = EnvStage::Off;
                }
            }
        }

        // Apply Total Level (0.75 dB per step, 0..127)
        if self.tl >= 127 || self.env <= 0.0 {
            0.0
        } else {
            let tl_gain = 10.0f32.powf(-(self.tl as f32 * 0.75) / 20.0);
            self.env * tl_gain
        }
    }

    pub fn opnb() -> Self {
        Self {
            tl: 0,
            mul: 0,
            ar: 0,
            rr: 0,
            ..Self::default()
        }
    }

    pub fn active(&self) -> bool {
        self.stage != EnvStage::Off
    }

    pub fn valid(&self) -> bool {
        (0.0..1.0).contains(&self.phase)
            && (0.0..=1.0).contains(&self.env)
            && self.tl < 128
            && self.mul < 16
            && self.dt1 < 8
            && self.dt2 < 4
            && self.ar < 32
            && self.d1r < 32
            && self.d2r < 32
            && self.d1l < 16
            && self.rr < 16
    }
}

impl Binary for EnvStage {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn decode(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        let mut code = 0u8;
        code.decode(data)?;
        *self = match code {
            0 => Self::Off,
            1 => Self::Attack,
            2 => Self::Decay1,
            3 => Self::Sustain,
            4 => Self::Release,
            _ => return Err(state::invalid()),
        };
        Ok(())
    }
}

state::fields!(
    Operator, phase, env, stage, tl, mul, dt1, dt2, ar, d1r, d2r, d1l, rr, key_on
);
