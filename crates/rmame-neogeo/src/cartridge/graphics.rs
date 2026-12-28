//! The CMC42 and CMC50 chips scramble the sprite ROMs. The text tiles are
//! hidden at the end of the sprites. CMC50 also scrambles the sound program.
use super::keys::{SOUND_HIGH, SOUND_LOW};
use super::pick;

/// Tables of one chip. A sprite ROM address is a longword number of 24 bits,
/// here called top, middle and low byte.
pub(super) struct Cmc {
    pub(super) outer: [u8; 256],
    pub(super) inner: [u8; 256],
    pub(super) outer_low: [u8; 256],
    pub(super) inner_low: [u8; 256],
    pub(super) middle_by_top: [u8; 256],
    pub(super) middle_by_low: [u8; 256],
    pub(super) top_by_low: [u8; 256],
    pub(super) top_by_middle: [u8; 256],
    pub(super) low_by_middle: [u8; 256],
}

impl Cmc {
    /// Where the longword that belongs at `at` is stored.
    fn source(&self, at: usize, key: u8, size: usize) -> usize {
        let byte = |v: usize, shift: usize| v >> shift & 0xff;
        let mut a = at ^ usize::from(key);
        a ^= usize::from(self.middle_by_top[byte(a, 16)]) << 8;
        a ^= usize::from(self.middle_by_low[byte(a, 0)]) << 8;
        a ^= usize::from(self.top_by_low[byte(a, 0)]) << 16;
        a ^= usize::from(self.top_by_middle[byte(a, 8)]) << 16;
        a ^= usize::from(self.low_by_middle[byte(a, 8)]);
        // Chips of two sizes are each scrambled within themselves.
        let large = 1 << size.ilog2();
        if at < large {
            a & (large - 1)
        } else {
            large + (a & ((size - large) - 1))
        }
    }

    /// Decode the four bytes stored at longword `at`.
    fn longword(&self, stored: [u8; 4], at: usize) -> [u8; 4] {
        let (low, middle, top) = (at & 0xff, at >> 8 & 0xff, at >> 16);
        let column = low ^ usize::from(self.low_by_middle[middle]);
        let pair = |a: u8, b: u8, row: [&[u8; 256]; 2], by_low: &[u8; 256], swap: usize| {
            let key = by_low[column];
            let first = row[0][middle] & 0xfe | key & 1;
            let second = key & 0xfe | row[1][middle] & 1;
            if swap & 1 == 0 {
                [a ^ first, b ^ second]
            } else {
                [b ^ first, a ^ second]
            }
        };
        let (outer, inner) = (&self.outer, &self.inner);
        let [a, b, c, d] = stored;
        let [a, d] = pair(a, d, [outer, inner], &self.outer_low, middle);
        let swap = top ^ usize::from(self.top_by_middle[middle]);
        let [b, c] = pair(b, c, [inner, outer], &self.inner_low, swap);
        [a, b, c, d]
    }

    /// Put the sprites in order. `key` differs from game to game.
    pub(super) fn sprites(&self, rom: &mut Vec<u8>, key: u8) {
        let stored = rom.as_chunks::<4>().0;
        let mut plain = vec![0; rom.len()];
        let share = plain
            .len()
            .div_ceil(std::thread::available_parallelism().map_or(1, |n| n.get().min(8)))
            .next_multiple_of(4)
            .max(4);
        std::thread::scope(|scope| {
            for (n, part) in plain.chunks_mut(share).enumerate() {
                scope.spawn(move || {
                    let first = n * share / 4;
                    for (at, out) in (first..).zip(part.as_chunks_mut::<4>().0) {
                        let from = self.source(at, key, stored.len());
                        *out = self.longword(stored[from], from);
                    }
                });
            }
        });
        *rom = plain;
    }
}

/// Collect `size` bytes of text tiles from the end of the plain sprites.
pub(super) fn text(sprites: &[u8], size: usize) -> Vec<u8> {
    let tail = &sprites[sprites.len() - size..];
    (0..size)
        .map(|i| tail[i & !0x1f | (i & 7) << 2 | (!i & 8) >> 2 | (i & 0x10) >> 4])
        .collect()
}

/// Bits of the scrambled address, lowest first, in each 64 KiB block.
const SOUND_LINES: [[u8; 16]; 8] = [
    [15, 14, 10, 7, 1, 2, 3, 8, 0, 12, 11, 13, 6, 9, 5, 4],
    [7, 1, 8, 11, 15, 9, 2, 3, 5, 13, 4, 14, 10, 0, 6, 12],
    [8, 6, 14, 3, 10, 7, 15, 1, 4, 0, 2, 5, 13, 11, 12, 9],
    [2, 8, 15, 9, 3, 4, 11, 7, 13, 6, 0, 10, 1, 12, 14, 5],
    [1, 13, 6, 15, 14, 3, 8, 10, 9, 4, 7, 12, 5, 2, 0, 11],
    [11, 15, 3, 4, 7, 0, 9, 2, 6, 14, 12, 1, 8, 5, 10, 13],
    [10, 5, 13, 8, 6, 15, 1, 14, 11, 9, 3, 0, 12, 7, 4, 2],
    [9, 3, 7, 0, 2, 12, 4, 11, 14, 10, 5, 8, 15, 13, 1, 6],
];

/// Put the sound program in order. The key is the sum of its first 64 KiB.
pub(super) fn sound(rom: &mut [u8]) {
    let sum = rom.iter().take(0x10000);
    let sum = sum.fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
    let key = pick(
        sum.into(),
        [12, 0, 2, 4, 8, 15, 7, 13, 10, 1, 3, 6, 11, 9, 14, 5],
    );
    for (block, mut lines) in rom.as_chunks_mut::<0x10000>().0.iter_mut().zip(SOUND_LINES) {
        let stored = *block;
        lines.reverse();
        for (at, out) in block.iter_mut().enumerate() {
            let mut a = pick(at ^ key, lines);
            a ^= usize::from(SOUND_LOW[a >> 8]);
            a ^= usize::from(SOUND_HIGH[a & 0xff]) << 8;
            *out = stored[pick(a, [7, 15, 14, 6, 5, 13, 12, 4, 11, 3, 10, 2, 9, 1, 8, 0])];
        }
    }
}
