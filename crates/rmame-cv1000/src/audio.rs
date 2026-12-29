//! YMZ770C. CV1000 connects only the right DAC to its mono output.
//! Register reference: MAME src/devices/sound/ymz770.cpp.
mod amm;

use rmame_core::CoreError;

#[derive(Clone, Default)]
struct Sequence {
    number: u8,
    active: bool,
    repeat: bool,
    stop: u8,
    timer: u16,
    delay: u32,
    pos: usize,
}

#[derive(Clone)]
struct Voice {
    number: u8,
    active: bool,
    start: bool,
    repeat: bool,
    last: bool,
    gain: u8,
    pan: u8,
    current_gain: u8,
    current_pan: u8,
    table: u8,
    bit: usize,
    history: Box<[[f64; 32]; 16]>,
    pcm: Vec<i16>,
    offset: usize,
}
impl Default for Voice {
    fn default() -> Self {
        Self {
            number: 0,
            active: false,
            start: false,
            repeat: false,
            last: false,
            gain: 0,
            pan: 64,
            current_gain: 0,
            current_pan: 64,
            table: 0,
            bit: 0,
            history: Box::new([[0.; 32]; 16]),
            pcm: Vec::new(),
            offset: 0,
        }
    }
}
fn pointer(rom: &[u8], addr: usize) -> usize {
    rom.get(addr + 1..addr + 4).map_or(rom.len(), |p| {
        u32::from_be_bytes([0, p[0], p[1], p[2]]) as usize
    })
}
impl Voice {
    fn refill(&mut self, rom: &[u8], rate: &mut u32) {
        self.pcm.clear();
        self.offset = 0;
        for _ in 0..2 {
            if self.last {
                if !self.repeat {
                    break;
                }
                self.start = true;
            }
            if self.start {
                let addr = 4 * self.number as usize;
                self.table = (rom.get(addr).copied().unwrap_or_default() >> 4) & 7;
                self.bit = pointer(rom, addr) * 8;
                if !self.last && self.current_gain != self.gain {
                    self.history.fill([0.; 32]);
                }
                self.start = false;
            }
            if let Some(hz) = amm::decode(
                rom,
                &mut self.bit,
                self.table as usize,
                &mut self.history,
                &mut self.pcm,
            ) {
                self.last = self.pcm.len() < 1152;
                *rate = hz;
                self.current_gain = self.gain;
                self.current_pan = self.pan;
                return;
            }
            self.pcm.clear();
            self.last = true;
        }
        self.active = false;
        self.history.fill([0.; 32]);
    }
    fn next(&mut self, rom: &[u8], rate: &mut u32) -> i32 {
        if self.offset >= self.pcm.len() && self.active {
            self.refill(rom, rate);
        }
        if let Some(&v) = self.pcm.get(self.offset) {
            self.offset += 1;
            if self.offset == self.pcm.len() && !self.active {
                self.history.fill([0.; 32]);
            }
            let amp = (i32::from(v) * i32::from(self.current_gain)) >> 7;
            (amp * i32::from(self.current_pan)) >> 7
        } else {
            0
        }
    }
}

#[derive(Clone)]
pub(crate) struct Audio {
    rom: Vec<u8>,
    reg: u8,
    master: u8,
    control: u8,
    mute: bool,
    voices: [Voice; 8],
    sequences: [Sequence; 8],
    hz: u32,
    phase: u32,
    held: i16,
}
impl Audio {
    pub(crate) fn new(rom: Vec<u8>) -> Self {
        Self {
            rom,
            reg: 0,
            master: 0,
            control: 0,
            mute: false,
            voices: Default::default(),
            sequences: Default::default(),
            hz: 16000,
            phase: 48000,
            held: 0,
        }
    }
    pub(crate) fn reset(&mut self) {
        *self = Self::new(std::mem::take(&mut self.rom));
    }
    pub(crate) fn write(&mut self, offset: u8, value: u8) {
        if offset & 1 == 0 {
            self.reg = value;
        } else {
            self.apply(self.reg, value);
        }
    }
    fn apply(&mut self, reg: u8, v: u8) {
        match reg {
            0 => self.mute = v & 1 != 0,
            1 => self.master = v,
            2 => self.control = v,
            0x40..=0x5f => {
                let ch = &mut self.voices[(reg >> 2 & 7) as usize];
                match reg & 3 {
                    0 => ch.number = v,
                    1 => ch.gain = v,
                    2 => ch.pan = v << 3,
                    _ => {
                        if v & 6 == 2 || (v & 6 == 6 && !ch.active) {
                            ch.active = true;
                            ch.start = true;
                            ch.last = false;
                        } else if v & 6 == 0 {
                            ch.active = false;
                        }
                        ch.repeat = v & 1 != 0;
                    }
                }
            }
            0x80..=255 => {
                let s = &mut self.sequences[(reg >> 4 & 7) as usize];
                match reg & 15 {
                    0 => s.number = v,
                    1 => {
                        if v & 6 == 2 || (v & 6 == 6 && !s.active) {
                            s.pos = pointer(&self.rom, 0x400 + 4 * s.number as usize);
                            s.active = true;
                            s.delay = 0;
                        } else if v & 6 == 0 && s.active {
                            s.active = false;
                            stop(&mut self.voices, s.stop);
                        }
                        s.repeat = v & 1 != 0;
                    }
                    2 => s.timer = (s.timer & 255) | (u16::from(v) << 8),
                    3 => s.timer = (s.timer & 0xff00) | u16::from(v),
                    6 => s.stop = v,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    fn advance(&mut self) -> i16 {
        for i in 0..8 {
            let s = &mut self.sequences[i];
            if !s.active {
                continue;
            }
            if s.delay != 0 {
                s.delay -= 1;
                continue;
            }
            let Some(pair) = self.rom.get(s.pos..s.pos + 2) else {
                s.active = false;
                continue;
            };
            s.pos += 2;
            match pair[0] {
                0xe => s.delay = 32 * (u32::from(s.timer) + 1) - 1,
                0xf => {
                    stop(&mut self.voices, s.stop);
                    s.active = s.repeat;
                    s.pos = pointer(&self.rom, 0x400 + 4 * s.number as usize);
                }
                reg => self.apply(reg, pair[1]),
            }
        }
        let sum: i32 = self
            .voices
            .iter_mut()
            .map(|v| v.next(&self.rom, &mut self.hz))
            .sum();
        if self.mute {
            return 0;
        }
        let out = (sum * i32::from(self.master)) >> (7 - (self.control & 7));
        let limit = match self.control >> 4 & 7 {
            3 => 24576,
            2 => 28672,
            _ => 32768,
        };
        out.clamp(-limit, limit.min(32767)) as i16
    }
    pub(crate) fn sample(&mut self) -> i16 {
        if self.phase >= 48000 {
            self.phase -= 48000;
            self.held = self.advance();
        }
        self.phase += self.hz;
        self.held
    }
    pub(crate) fn save(&self, out: &mut Vec<u8>) {
        out.extend([self.reg, self.master, self.control, self.mute as u8]);
        out.extend(self.hz.to_le_bytes());
        out.extend(self.phase.to_le_bytes());
        out.extend(self.held.to_le_bytes());
        for s in &self.sequences {
            out.extend([s.number, s.active as u8, s.repeat as u8, s.stop]);
            out.extend(s.timer.to_le_bytes());
            out.extend(s.delay.to_le_bytes());
            out.extend((s.pos as u32).to_le_bytes());
        }
        for c in &self.voices {
            out.extend([
                c.number,
                c.active as u8,
                c.start as u8,
                c.repeat as u8,
                c.last as u8,
                c.gain,
                c.pan,
                c.current_gain,
                c.current_pan,
                c.table,
            ]);
            out.extend((c.bit as u32).to_le_bytes());
            for x in c.history.iter().flatten() {
                out.extend(x.to_le_bytes());
            }
            out.extend((c.pcm.len() as u16).to_le_bytes());
            out.extend((c.offset as u16).to_le_bytes());
            for v in &c.pcm {
                out.extend(v.to_le_bytes());
            }
        }
    }
    pub(crate) fn load(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        fn get<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], CoreError> {
            let (head, tail) = data.split_first_chunk().ok_or_else(invalid)?;
            *data = tail;
            Ok(*head)
        }
        fn invalid() -> CoreError {
            CoreError::InvalidState("invalid YMZ770C snapshot".into())
        }
        let [reg, master, control, mute] = get(data)?;
        self.reg = reg;
        self.master = master;
        self.control = control;
        self.mute = mute != 0;
        self.hz = u32::from_le_bytes(get(data)?);
        self.phase = u32::from_le_bytes(get(data)?);
        self.held = i16::from_le_bytes(get(data)?);
        if self.phase >= 96000 || !matches!(self.hz, 16000 | 22050 | 24000 | 32000 | 44100 | 48000)
        {
            return Err(invalid());
        }
        for s in &mut self.sequences {
            let [number, active, repeat, stop] = get(data)?;
            s.number = number;
            s.active = active != 0;
            s.repeat = repeat != 0;
            s.stop = stop;
            s.timer = u16::from_le_bytes(get(data)?);
            s.delay = u32::from_le_bytes(get(data)?);
            s.pos = u32::from_le_bytes(get(data)?) as usize;
        }
        for c in &mut self.voices {
            let [
                number,
                active,
                start,
                repeat,
                last,
                gain,
                pan,
                cg,
                cp,
                table,
            ] = get(data)?;
            c.number = number;
            c.active = active != 0;
            c.start = start != 0;
            c.repeat = repeat != 0;
            c.last = last != 0;
            c.gain = gain;
            c.pan = pan;
            c.current_gain = cg;
            c.current_pan = cp;
            c.table = table;
            c.bit = u32::from_le_bytes(get(data)?) as usize;
            for x in c.history.iter_mut().flatten() {
                *x = f64::from_le_bytes(get(data)?);
                if !x.is_finite() || x.abs() > 128.0 {
                    return Err(invalid());
                }
            }
            let count = u16::from_le_bytes(get(data)?) as usize;
            c.offset = u16::from_le_bytes(get(data)?) as usize;
            if count > 1152 || c.offset > count {
                return Err(invalid());
            }
            c.pcm.clear();
            for _ in 0..count {
                c.pcm.push(i16::from_le_bytes(get(data)?));
            }
        }
        Ok(())
    }
}
fn stop(voices: &mut [Voice; 8], mask: u8) {
    for (i, v) in voices.iter_mut().enumerate() {
        if mask & (1 << i) != 0 {
            v.active = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A synthetic single-band impulse, with no borrowed ROM data. Table 2
    // has 8 subbands, only the lowest one carries any allocation here.
    fn packet() -> Vec<u8> {
        let mut bits = Vec::new();
        let mut put = |n: usize, x: u32| {
            bits.extend((0..n).rev().map(|bit| ((x >> bit) & 1) as u8));
        };
        put(15, 0x7ffa);
        put(1, 0);
        put(4, 12);
        put(2, 2);
        put(2, 0);
        put(2, 3);
        put(2, 0);
        put(3, 2);
        put(1, 0);
        put(4, 1);
        put(22, 0);
        put(2, 2);
        put(6, 9);
        put(5, 14);
        for _ in 1..12 {
            put(5, 13);
        }
        bits.resize(bits.len().next_multiple_of(8), 0);
        bits.as_chunks::<8>()
            .0
            .iter()
            .map(|b| b.iter().fold(0, |acc, x| acc * 2 + x))
            .collect()
    }

    #[test]
    fn packet_bounds_and_synthesis() {
        let bytes = packet();
        let mut history = [[0.; 32]; 16];
        let mut pcm = Vec::new();
        let mut pos = 0;
        assert_eq!(
            amm::decode(&bytes, &mut pos, 0, &mut history, &mut pcm),
            Some(16000)
        );
        assert_eq!(pos, 126);
        assert_eq!(pcm.len(), 1152);
        assert!(pcm.iter().any(|x| *x != 0));
        assert!(pcm[512..].iter().all(|x| *x == 0));
        for end in 0..bytes.len() {
            let mut pos = 0;
            pcm.clear();
            assert!(amm::decode(&bytes[..end], &mut pos, 0, &mut history, &mut pcm).is_none());
            assert_eq!(pos, 0);
        }
    }

    #[test]
    fn sequencer_routes_right_only_and_restores_mid_packet() {
        let mut rom = vec![0; 0x900];
        rom[2] = 9;
        rom[0x402] = 8;
        // One instruction per chip tick, timer wait, then end.
        rom[0x800..0x80a].copy_from_slice(&[0x41, 128, 0x42, 16, 0x43, 2, 0xe, 0, 0xf, 0]);
        rom.extend(packet());
        let mut chip = Audio::new(rom);
        chip.write(0, 1);
        chip.write(1, 128);
        chip.write(0, 0x81);
        chip.write(1, 2);
        for _ in 0..10 {
            chip.sample();
        }
        assert_eq!(chip.sequences[0].delay, 31);
        assert_eq!(chip.voices[0].current_pan, 128);
        let mut state = Vec::new();
        chip.save(&mut state);
        let expected = (0..1800).map(|_| chip.sample()).collect::<Vec<_>>();
        assert!(expected.iter().any(|v| *v != 0));
        assert!(!chip.sequences[0].active);
        chip.reset();
        chip.load(&mut state.as_slice()).unwrap();
        assert!(
            expected
                .iter()
                .copied()
                .eq((0..1800).map(|_| chip.sample()))
        );
        chip.rom[0x803] = 0;
        chip.reset();
        chip.apply(1, 128);
        chip.apply(0x81, 2);
        assert!((0..1800).all(|_| chip.sample() == 0));
    }
    #[test]
    fn invalid_repeating_phrase_stops_without_hanging() {
        let mut c = Audio::new(vec![0; 2048]);
        c.apply(0x43, 3);
        assert_eq!(c.sample(), 0);
        assert!(!c.voices[0].active);
    }
}
