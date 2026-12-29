//! Mono Yamaha AMM. A variable packet count and an explicit allocation
//! table replace the usual MPEG Layer II frame length and bitrate fields.
//! Format reference: Olivier Galibert, MAME src/devices/sound/mpeg_audio.cpp.
use std::sync::LazyLock;

struct Bits<'a> {
    stream: &'a [u8],
    at: usize,
}
impl Bits<'_> {
    fn get(&mut self, n: usize) -> Option<usize> {
        let i = self.at / 8;
        let offset = self.at % 8;
        if self.at + n > self.stream.len() * 8 {
            return None;
        }
        let mut word = self.stream[i] as usize;
        for j in 1..(n + offset).div_ceil(8) {
            word = (word << 8) | self.stream[i + j] as usize;
        }
        self.at += n;
        Some((word >> ((8 - self.at % 8) % 8)) & ((1 << n) - 1))
    }
    fn amplitude(&mut self) -> Option<f64> {
        let n = self.get(6)?;
        Some(if n == 63 {
            0.0
        } else {
            2.0 * (-((n as f64) / 3.)).exp2()
        })
    }
    fn allocation(&mut self, table: usize, band: usize) -> Option<usize> {
        let (bits, map) = match table {
            0 | 1 if band < 3 => (4, 0),
            0 | 1 if band < 11 => (4, 1),
            0 | 1 if band < 23 => (3, 1),
            0 | 1 => (2, 1),
            2 | 3 if band < 2 => (4, 2),
            2 | 3 => (3, 2),
            _ if band < 4 => (4, 3),
            _ if band < 11 => (3, 2),
            _ => (2, 2),
        };
        let raw = self.get(bits)?;
        Some(match map {
            0 if raw >= 3 => raw + 2,
            0 if raw == 2 => 3,
            1 if raw + 1 == 1 << bits => 17,
            2 if raw >= 3 => raw + 1,
            _ => raw,
        })
    }
    fn triplet(&mut self, class: usize) -> Option<[f64; 3]> {
        let mut q = [0; 3];
        let levels = if matches!(class, 1 | 2 | 4) {
            let (radix, bits) = match class {
                1 => (3, 5),
                2 => (5, 7),
                _ => (9, 10),
            };
            let mut packed = self.get(bits)?;
            for n in &mut q {
                *n = packed % radix;
                packed /= radix;
            }
            radix
        } else {
            let bits = if class == 3 { 3 } else { class - 1 };
            for n in &mut q {
                *n = self.get(bits)?;
            }
            (1 << bits) - 1
        };
        Some(q.map(|n| ((2 * n + 1) as f64 - levels as f64) / levels as f64))
    }
}

// 32 subband samples form one time slot. The synthesis matrix has only
// 32 independent rows. Fold the other rows using cosine symmetry.
static BASIS: LazyLock<[[f64; 32]; 32]> = LazyLock::new(|| {
    std::array::from_fn(|j| {
        std::array::from_fn(|k| (std::f64::consts::PI * (j * (2 * k + 1)) as f64 / 64.).cos())
    })
});
fn synth(hist: &mut [[f64; 32]; 16], bands: &[f64; 32], out: &mut Vec<i16>) {
    hist.rotate_right(1);
    for (x, row) in hist[0].iter_mut().zip(BASIS.iter()) {
        *x = row.iter().zip(bands).map(|(k, b)| k * b).sum();
    }
    let mut sums = [0.; 32];
    for (slot, h) in hist.iter().enumerate() {
        for (p, value) in sums.iter_mut().enumerate() {
            let n = 16 + p + 32 * (slot & 1);
            let x = match n {
                0..=31 => h[n],
                32 => 0.,
                _ => -h[n.abs_diff(64)],
            };
            let i = slot * 32 + p;
            let coef = if i <= 256 {
                D[i]
            } else if i % 64 == 0 {
                D[512 - i]
            } else {
                -D[512 - i]
            };
            *value += x * coef as f64;
        }
    }
    out.extend(sums.map(|x| (x * 0.5 + 0.5) as i16));
}

pub(super) fn decode(
    stream: &[u8],
    pos: &mut usize,
    cbr: usize,
    history: &mut [[f64; 32]; 16],
    out: &mut Vec<i16>,
) -> Option<u32> {
    let mut b = Bits { stream, at: *pos };
    // Allow bit alignment between packets without scanning into other phrases.
    let header = (0..64).find_map(|_| {
        let sync = b.get(15)?;
        if matches!(sync, 0x7ffa | 0x7ffe) {
            Some(sync)
        } else {
            b.at -= 14;
            None
        }
    })?;
    let fixed = b.get(1)? != 0;
    let count = b.get(4)?;
    let rate = *[44100_u32, 48000, 32000].get(b.get(2)?)? / if header == 0x7ffa { 2 } else { 1 };
    let tail = b.get(2)?;
    if b.get(2)? != 3 {
        return None;
    }
    b.get(2)?;
    let index = b.get(3)?;
    let table = if fixed { cbr } else { index };
    b.get(1)?;
    let slots = if fixed { 36 } else { 3 * count + tail };
    if !(1..=36).contains(&slots) {
        return None;
    }
    let bands = *[27, 30, 8, 12, 30].get(table)?;
    let mut classes = [0; 32];
    let mut scfsi = [0; 32];
    let mut scales = [[0.; 3]; 32];
    for (i, v) in classes.iter_mut().enumerate().take(bands) {
        *v = b.allocation(table, i)?;
    }
    for i in 0..bands {
        if classes[i] != 0 {
            scfsi[i] = b.get(2)?;
        }
    }
    for i in 0..bands {
        if classes[i] == 0 {
            continue;
        }
        let a = b.amplitude()?;
        scales[i] = match scfsi[i] {
            0 => [a, b.amplitude()?, b.amplitude()?],
            1 => [a, a, b.amplitude()?],
            2 => [a; 3],
            _ => {
                let d = b.amplitude()?;
                [a, d, d]
            }
        }
    }
    for slot in (0..slots).step_by(3) {
        let mut triplets = [[0.; 32]; 3];
        for i in 0..bands {
            if classes[i] != 0 {
                let values = b.triplet(classes[i])?;
                for j in 0..3 {
                    triplets[j][i] = values[j] * scales[i][slot / 12];
                }
            }
        }
        for row in triplets.iter().take(slots - slot) {
            synth(history, row, out);
        }
    }
    *pos = b.at;
    Some(rate)
}

// ISO/IEC 11172-3 Table B.3, first half of the symmetric synthesis window
// represented in units of 1/65536.
const D: [i32; 257] = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3, -3, -4, -4, -5, -5, -6, -7, -7, -8, -9, -10,
    -11, -13, -14, -16, -17, -19, -21, -24, -26, -29, -31, -35, -38, -41, -45, -49, -53, -58, -63,
    -68, -73, -79, -85, -91, -97, -104, -111, -117, -125, -132, -139, -147, -154, -161, -169, -176,
    -183, -190, -196, -202, -208, 213, 218, 222, 225, 227, 228, 228, 227, 224, 221, 215, 208, 200,
    189, 177, 163, 146, 127, 106, 83, 57, 29, -2, -36, -72, -111, -153, -197, -244, -294, -347,
    -401, -459, -519, -581, -645, -711, -779, -848, -919, -991, -1064, -1137, -1210, -1283, -1356,
    -1428, -1498, -1567, -1634, -1698, -1759, -1817, -1870, -1919, -1962, -2001, -2032, -2057,
    -2075, -2085, -2087, -2080, -2063, 2037, 2000, 1952, 1893, 1822, 1739, 1644, 1535, 1414, 1280,
    1131, 970, 794, 605, 402, 185, -45, -288, -545, -814, -1095, -1388, -1692, -2006, -2330, -2663,
    -3004, -3351, -3705, -4063, -4425, -4788, -5153, -5517, -5879, -6237, -6589, -6935, -7271,
    -7597, -7910, -8209, -8491, -8755, -8998, -9219, -9416, -9585, -9727, -9838, -9916, -9959,
    -9966, -9935, -9863, -9750, -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134, 6574, 5959,
    5288, 4561, 3776, 2935, 2037, 1082, 70, -998, -2122, -3300, -4533, -5818, -7154, -8540, -9975,
    -11455, -12980, -14548, -16155, -17799, -19478, -21189, -22929, -24694, -26482, -28289, -30112,
    -31947, -33791, -35640, -37489, -39336, -41176, -43006, -44821, -46617, -48390, -50137, -51853,
    -53534, -55178, -56778, -58333, -59838, -61289, -62684, -64019, -65290, -66494, -67629, -68692,
    -69679, -70590, -71420, -72169, -72835, -73415, -73908, -74313, -74630, -74856, -74992, 75038,
];
