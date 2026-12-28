//! Register streams made to reach every part of the chips. No game data.

/// Writes a stream in the form that ymfm.cpp describes.
struct Writer {
    bytes: Vec<u8>,
    wait: u32,
    seed: u32,
}

impl Writer {
    fn opm() -> Self {
        Self::new(1, &[])
    }

    /// Sample ROMs with noise in them.
    fn opn() -> Self {
        let mut noise = Self::new(0, &[]);
        let rom: Vec<u8> = (0..0x4000).map(|_| noise.random(256)).collect();
        Self::new(2, &rom)
    }

    fn new(kind: u8, rom: &[u8]) -> Self {
        let mut bytes = vec![kind];
        for part in [rom, &rom[..rom.len() / 2]] {
            bytes.extend((part.len() as u32).to_le_bytes());
            bytes.extend(part);
        }
        Self {
            bytes,
            wait: 0,
            seed: 1,
        }
    }

    /// A number below `limit`.
    fn random(&mut self, limit: u32) -> u8 {
        self.seed = self
            .seed
            .wrapping_mul(0x0019_660d)
            .wrapping_add(0x3c6e_f35f);
        (((self.seed >> 16) * limit) >> 16) as u8
    }

    fn wait(&mut self, samples: u32) -> &mut Self {
        self.wait += samples;
        self
    }

    fn port(&mut self, port: u8, value: u8) {
        self.bytes
            .extend(std::mem::take(&mut self.wait).to_le_bytes());
        self.bytes.extend([port, value]);
    }

    /// Registers from 0x100 are those of the second bank.
    fn set(&mut self, writes: &[(u16, u8)]) -> &mut Self {
        for &(register, value) in writes {
            let bank = (register >> 7) as u8 & 2;
            self.port(bank, register as u8);
            self.port(bank + 1, value);
        }
        self
    }

    fn end(&mut self) -> Vec<u8> {
        self.port(0xff, 0);
        std::mem::take(&mut self.bytes)
    }
}

/// The values that a stream makes, two or three for each sample.
pub fn values(stream: &[u8]) -> usize {
    let number = |at: usize| u32::from_le_bytes(stream[at..at + 4].try_into().unwrap()) as usize;
    let first = 5 + number(1);
    let records = first + 4 + number(first);
    let samples: usize = (records..stream.len()).step_by(6).map(number).sum();
    samples * if stream[0] == 1 { 2 } else { 3 }
}

/// A voice on channel 0 (OPM) or the first of the OPNB, with different
/// operators so that a mistaken order is heard.
fn opm_voice(algorithm: u8) -> Vec<u8> {
    let mut out = Writer::opm();
    out.set(&[(0x20, 0xe8 | algorithm), (0x28, 0x4a), (0x30, 0x50)]);
    for op in 0..4u8 {
        let at = u16::from(op) * 8;
        out.set(&[
            (0x40 + at, 0x31 + 0x11 * op),
            (0x60 + at, 0x18 - 4 * op),
            (0x80 + at, 0x5a + op),
            (0xa0 + at, 0x08 + op),
            (0xc0 + at, 0x42 + op),
            (0xe0 + at, 0x37 + 0x11 * op),
        ]);
    }
    out.set(&[(8, 0x78)]).wait(6000);
    out.set(&[(8, 0)]).wait(3000).end()
}

fn opn_voice(algorithm: u8) -> Vec<u8> {
    let mut out = Writer::opn();
    out.set(&[
        (0xb1, 0x28 | algorithm),
        (0xb5, 0xc0),
        (0xa5, 0x22),
        (0xa1, 0x69),
    ]);
    for op in 0..4u8 {
        let at = u16::from(op) * 4 + 1;
        out.set(&[
            (0x30 + at, 0x31 + 0x11 * op),
            (0x40 + at, 0x18 - 4 * op),
            (0x50 + at, 0x5a + op),
            (0x60 + at, 0x08 + op),
            (0x70 + at, 0x02 + op),
            (0x80 + at, 0x37 + 0x11 * op),
        ]);
    }
    out.set(&[(0x28, 0xf1)]).wait(6000);
    out.set(&[(0x28, 1)]).wait(3000).end()
}

/// Any value in any register, with the keys pressed often enough to be heard.
fn opm_random(seed: u32, registers: std::ops::Range<u32>) -> Vec<u8> {
    let mut out = Writer::opm();
    out.seed = seed;
    for register in 0x20..0x100 {
        let value = out.random(256);
        let value = if register & 0xe0 == 0x60 {
            value & 0x1f
        } else {
            value
        };
        out.set(&[(register, value)]);
    }
    for _ in 0..3000 {
        let span = registers.end - registers.start;
        let register = registers.start as u16 + u16::from(out.random(span.min(256)));
        // The test register only holds the LFO.
        let value = out.random(256) & if register == 1 { 2 } else { 0xff };
        let key = out.random(128);
        let time = u32::from(out.random(60));
        out.set(&[(register, value), (8, key)]).wait(time);
    }
    out.end()
}

fn opn_random(seed: u32, registers: std::ops::Range<u32>) -> Vec<u8> {
    let mut out = Writer::opn();
    out.seed = seed;
    out.set(&[(7, 0x38)]);
    for bank in [0, 0x100] {
        for register in 0x30..0xb8 {
            let value = out.random(256);
            let value = if register & 0xf0 == 0x40 {
                value & 0x1f
            } else {
                value
            };
            out.set(&[(bank + register, value)]);
        }
    }
    for _ in 0..3000 {
        let span = registers.end - registers.start;
        let register = registers.start as u16 + u16::from(out.random(span.min(256)));
        let bank = u16::from(out.random(2)) << 8;
        let value = out.random(256);
        let key = out.random(256);
        let time = u32::from(out.random(60));
        out.set(&[(bank + register, value), (0x28, key)]).wait(time);
    }
    out.end()
}

/// Slow envelopes at each rate, with none of the pitches the same.
fn opm_envelopes() -> Vec<u8> {
    let mut out = Writer::opm();
    for rate in 0..32u8 {
        let channel = rate & 7;
        let at = u16::from(channel) + 0x18;
        out.set(&[
            (0x20 + u16::from(channel), 0xc7),
            (0x28 + u16::from(channel), 0x10 * channel + 4),
            (0x40 + at, 1),
            (0x60 + at, 0),
            (0x80 + at, rate | rate << 6),
            (0xa0 + at, 31 - rate),
            (0xc0 + at, rate),
            (0xe0 + at, rate << 4 | rate >> 1),
            (8, 0x40 | channel),
        ]);
        out.wait(4000).set(&[(8, channel)]);
    }
    out.wait(20000).end()
}

fn opm_lfo() -> Vec<u8> {
    let mut out = Writer::opm();
    for channel in 0..8 {
        out.set(&[
            (0x20 + channel, 0xc7),
            (0x28 + channel, 0x4c),
            (0x38 + channel, (channel as u8) << 4 | channel as u8 & 3),
            (0x58 + channel, 1),
            (0x98 + channel, 31),
            (0xb8 + channel, 0x80),
            (0xf8 + channel, 0x0f),
            (8, 0x40 | channel as u8),
        ]);
    }
    for (wave, depth) in [(0, 0x7f), (1, 0x40), (2, 0x7f), (3, 0x55)] {
        out.set(&[
            (0x1b, wave),
            (0x19, depth),
            (0x19, 0x80 | depth),
            (0x18, 0xe8),
        ]);
        out.wait(8000).set(&[(0x18, 0xff), (1, 2)]).wait(100);
        out.set(&[(1, 0)]).wait(3000);
    }
    // Noise in place of the last operator.
    for period in [0, 7, 31] {
        out.set(&[(0x0f, 0x80 | period)]).wait(1000);
    }
    out.end()
}

/// Timer A plays the voices.
fn opm_timer() -> Vec<u8> {
    let mut out = Writer::opm();
    for (register, value) in [
        (0x20, 0xc4),
        (0x28, 0x4c),
        (0x80, 31),
        (0x98, 31),
        (0xf8, 0x0f),
    ] {
        out.set(&[(register, value)]);
    }
    out.set(&[(0x10, 0xf0), (0x11, 1), (0x14, 0x81)]).wait(900);
    for level in 0..40 {
        out.set(&[(0x78, level)]).wait(97);
    }
    out.end()
}

fn opn_timer() -> Vec<u8> {
    let mut out = Writer::opn();
    out.set(&[
        (0xb2, 0x04),
        (0xa6, 0x22),
        (0xa2, 0x69),
        (0x52, 31),
        (0x5e, 31),
        (0x8e, 0x0f),
    ]);
    for place in 0..3 {
        out.set(&[(0xac + place, 0x1a + place as u8), (0xa8 + place, 0x55)]);
    }
    out.set(&[(0x24, 0xf0), (0x25, 1), (0x27, 0x81)]).wait(900);
    for level in 0..40 {
        out.set(&[(0x4e, level)]).wait(97);
    }
    out.set(&[(0x27, 0x40), (0x28, 0xf2)]).wait(900).end()
}

/// All looped envelope shapes.
fn opn_shapes() -> Vec<u8> {
    let mut out = Writer::opn();
    for shape in 0..16 {
        for bank in [0, 0x100] {
            out.set(&[
                (bank + 0xb2, 0x07),
                (bank + 0xa6, 0x22),
                (bank + 0xa2, 0x69),
                (bank + 0x3e, 1),
                (bank + 0x5e, 31),
                (bank + 0x6e, 20),
                (bank + 0x7e, 18),
                (bank + 0x8e, 0x4c),
                (bank + 0x9e, if bank == 0 { shape } else { 15 - shape }),
            ]);
        }
        out.set(&[(0x28, 0xf2), (0x28, 0xf6)]).wait(5000);
        out.set(&[(0x28, 2), (0x28, 6)]).wait(700);
    }
    out.end()
}

fn opn_lfo() -> Vec<u8> {
    let mut out = Writer::opn();
    for rate in 0..8 {
        for (i, place) in [1, 2, 0x101, 0x102].into_iter().enumerate() {
            out.set(&[
                (place + 0xb0, 7),
                (place + 0xb4, 0xc0 | (i as u8) << 4 | (rate + i as u8) & 7),
                (place + 0xa4, 0x24 + i as u8),
                (place + 0xa0, 0x9d),
                (place + 0x3c, 1),
                (place + 0x5c, 31),
                (place + 0x6c, 0x80),
                (place + 0x8c, 0x0f),
                (0x28, 0x80 | [1, 2, 5, 6][i]),
            ]);
        }
        out.set(&[(0x22, 8 | rate)]).wait(5000);
    }
    out.set(&[(0x22, 0)]).wait(500).end()
}

/// Square waves, noise and all envelope shapes.
fn ssg() -> Vec<u8> {
    let mut out = Writer::opn();
    out.set(&[(7, 0x38), (0, 0x11), (2, 0x57), (3, 1), (4, 1)]);
    for volume in 0..16 {
        out.set(&[(8, volume), (9, 15 - volume), (10, volume / 2)])
            .wait(200);
    }
    for shape in 0..16u8 {
        out.set(&[
            (7, (shape * 4) & 0x3f),
            (6, shape * 2),
            (8, 0x10),
            (9, 0x10 | shape),
            (0x0b, 0x40 * (shape & 3)),
            (0x0c, shape >> 2),
            (0x0d, shape),
        ]);
        out.wait(4000);
    }
    out.end()
}

/// Both kinds of samples: level, pan, loop, end flag, stop and restart.
fn adpcm() -> Vec<u8> {
    let mut out = Writer::opn();
    out.set(&[(0x101, 0x3f)]);
    for i in 0..6 {
        let first = i as u8 * 5;
        out.set(&[
            (0x108 + i, [0xdf, 0x9c, 0x58, 0xd0, 0xc8, 0xdf][i as usize]),
            (0x110 + i, first),
            (0x120 + i, first + 1 + i as u8),
            (0x128 + i, if i == 5 { 0x10 } else { 0 }),
        ]);
    }
    out.set(&[(0x100, 0x15)])
        .wait(700)
        .set(&[(0x100, 0x2b)])
        .wait(3000);
    out.set(&[(0x100, 0x81), (0x101, 0x30)]).wait(500);
    out.set(&[(0x100, 0x3f)]).wait(9000);
    for (control, rate, level) in [(0x80, 0x5a, 0xff), (0x90, 0xc1, 0x9a), (0x80, 0xff, 0x40)] {
        out.set(&[
            (0x11, 0xc0),
            (0x1b, level),
            (0x19, 0x9c),
            (0x1a, rate),
            (0x10, control),
            (0x12, 3),
            (0x14, 6),
        ]);
        out.wait(9000)
            .set(&[(0x1c, 0x80), (0x1c, 0), (0x1b, level / 2)])
            .wait(3000);
        out.set(&[(0x10, 1)]).wait(100);
        out.set(&[(0x10, 0)]).wait(10);
    }
    out.end()
}

/// Names, streams and the checksums of what ymfm makes of them.
pub fn all() -> Vec<(String, Vec<u8>, u32)> {
    let mut list: Vec<(String, Vec<u8>)> = Vec::new();
    for algorithm in 0..8 {
        list.push((format!("OPM algorithm {algorithm}"), opm_voice(algorithm)));
    }
    for algorithm in 0..8 {
        list.push((format!("OPNB algorithm {algorithm}"), opn_voice(algorithm)));
    }
    list.push(("OPM envelopes".into(), opm_envelopes()));
    list.push(("OPM vibrato, tremolo and noise".into(), opm_lfo()));
    list.push(("OPM played by timer A".into(), opm_timer()));
    list.push(("OPM voices at random".into(), opm_random(1, 0x20..0x100)));
    list.push(("OPM registers at random".into(), opm_random(2, 0x00..0x40)));
    list.push(("OPNB envelope shapes".into(), opn_shapes()));
    list.push(("OPNB vibrato and tremolo".into(), opn_lfo()));
    list.push(("OPNB played by timer A".into(), opn_timer()));
    list.push(("OPNB voices at random".into(), opn_random(3, 0x30..0xb8)));
    list.push(("OPNB registers at random".into(), opn_random(4, 0x00..0x30)));
    list.push(("SSG".into(), ssg()));
    list.push(("ADPCM".into(), adpcm()));
    let checksums = CHECKSUMS.into_iter().chain(std::iter::repeat(0));
    list.into_iter()
        .zip(checksums)
        .map(|((name, stream), sum)| (name, stream, sum))
        .collect()
}

const CHECKSUMS: [u32; 28] = [
    0xfb6d_c12b,
    0x8083_2191,
    0x5da4_b1ae,
    0xc670_fdb3,
    0x52c4_6036,
    0x94f5_ae55,
    0x0e99_513c,
    0xfbd8_bb43,
    0x7132_6f28,
    0xa2ba_3073,
    0xae36_c803,
    0x126f_9ae6,
    0xa7e1_a46f,
    0x8033_e41f,
    0x29b5_fc76,
    0x3d69_18f2,
    0xd656_b826,
    0x755c_faa9,
    0x38a3_459c,
    0x8cf4_f4ed,
    0x2dbb_930d,
    0xc389_613d,
    0x9dab_4c6c,
    0x83e1_065a,
    0x2a4d_cc22,
    0x8b28_68bc,
    0x916c_70c9,
    0x0044_a66e,
];
