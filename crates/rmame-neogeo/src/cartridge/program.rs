//! Scrambled 68000 programs. Every address here is the processor's own.
use super::pick;

const MIB: usize = 0x100000;

fn words(rom: &[u8]) -> Vec<u16> {
    let (pairs, _) = rom.as_chunks::<2>();
    pairs.iter().map(|&pair| u16::from_be_bytes(pair)).collect()
}

fn store(rom: &mut [u8], words: &[u16]) {
    for (pair, word) in rom.as_chunks_mut::<2>().0.iter_mut().zip(words) {
        *pair = word.to_be_bytes();
    }
}

/// Crossed data lines, highest first.
fn cross(words: &mut [u16], lines: [u8; 16]) {
    let table = |shift: usize| -> Vec<u16> {
        (0..256)
            .map(|v: usize| pick(v << shift, lines) as u16)
            .collect()
    };
    let (low, high) = (table(0), table(8));
    for word in words {
        *word = low[usize::from(*word & 0xff)] | high[usize::from(*word >> 8)];
    }
}

/// The same for the data lines of an 8-bit ROM.
pub(super) fn cross_bytes(rom: &mut [u8], lines: [u8; 8]) {
    let table: Vec<u8> = (0..256).map(|v| pick(v, lines) as u8).collect();
    for byte in rom {
        *byte = table[usize::from(*byte)];
    }
}

/// Take `rom` apart into blocks and put them back in another order.
pub(super) fn reorder(rom: &mut [u8], block: usize, order: &[usize]) {
    let stored = rom[..block * order.len()].to_vec();
    for (out, from) in rom.chunks_exact_mut(block).zip(order) {
        out.copy_from_slice(&stored[from * block..][..block]);
    }
}

/// The SMA chip holds 256 KiB of the program and has every line crossed.
pub(super) struct Sma {
    data: [u8; 16],
    /// Where the fixed 768 KiB is kept and how its addresses are crossed.
    fixed: (usize, [u8; 19]),
    /// The same for the banks: their size, and the lines within each block.
    banks: (usize, &'static [u8]),
}

impl Sma {
    pub(super) fn unscramble(&self, rom: &mut Vec<u8>) {
        rom.resize(9 * MIB, 0);
        let mut program = words(rom);
        cross(&mut program[MIB / 2..], self.data);
        let (at, lines) = self.fixed;
        let (fixed, banks) = program.split_at_mut(MIB / 2);
        for (i, out) in fixed.iter_mut().take(0xc0000 / 2).enumerate() {
            *out = banks[(at - MIB) / 2 + pick(i, lines)];
        }
        let (size, lines) = self.banks;
        let mut stored = vec![0; 1 << lines.len()];
        for block in banks[..size / 2].chunks_exact_mut(stored.len()) {
            stored.copy_from_slice(block);
            for (i, out) in block.iter_mut().enumerate() {
                *out = stored[lines.iter().fold(0, |v, bit| v << 1 | i >> bit & 1)];
            }
        }
        store(rom, &program);
    }
}

pub(super) static KOF99: Sma = Sma {
    data: [13, 7, 3, 0, 9, 4, 5, 6, 1, 12, 8, 14, 10, 11, 2, 15],
    fixed: (
        0x700000,
        [
            18, 11, 6, 14, 17, 16, 5, 8, 10, 12, 0, 4, 3, 2, 7, 9, 15, 13, 1,
        ],
    ),
    banks: (0x600000, &[6, 2, 4, 9, 8, 3, 1, 7, 0, 5]),
};
pub(super) static GAROU: Sma = Sma {
    data: [13, 12, 14, 10, 8, 2, 3, 1, 5, 9, 11, 4, 15, 0, 6, 7],
    fixed: (
        0x710000,
        [
            18, 4, 5, 16, 14, 7, 9, 6, 13, 17, 15, 3, 1, 2, 12, 11, 8, 10, 0,
        ],
    ),
    banks: (0x800000, &[9, 4, 8, 3, 13, 6, 2, 7, 0, 12, 1, 11, 10, 5]),
};
pub(super) static GAROUH: Sma = Sma {
    data: [14, 5, 1, 11, 7, 4, 10, 15, 3, 12, 8, 13, 0, 2, 9, 6],
    fixed: (
        0x7f8000,
        [
            18, 5, 16, 11, 2, 6, 7, 17, 3, 12, 8, 14, 4, 0, 9, 1, 10, 15, 13,
        ],
    ),
    banks: (0x800000, &[12, 8, 1, 7, 11, 3, 13, 10, 6, 9, 5, 4, 0, 2]),
};
pub(super) static MSLUG3: Sma = Sma {
    data: [4, 11, 14, 3, 1, 13, 0, 7, 2, 8, 12, 15, 10, 9, 5, 6],
    fixed: (
        0x5d0000,
        [
            18, 15, 2, 1, 13, 3, 0, 9, 6, 16, 4, 11, 5, 7, 12, 17, 14, 10, 8,
        ],
    ),
    banks: (
        0x800000,
        &[2, 11, 0, 14, 6, 4, 13, 8, 9, 3, 10, 7, 5, 12, 1],
    ),
};
pub(super) static MSLUG3A: Sma = Sma {
    data: [2, 11, 12, 14, 9, 3, 1, 4, 13, 7, 6, 8, 10, 15, 0, 5],
    fixed: (
        0x5d0000,
        [
            18, 1, 16, 14, 7, 17, 5, 8, 4, 15, 6, 3, 2, 0, 13, 10, 12, 9, 11,
        ],
    ),
    banks: (
        0x800000,
        &[12, 0, 11, 3, 4, 13, 6, 8, 14, 7, 5, 2, 10, 9, 1],
    ),
};
pub(super) static KOF2000: Sma = Sma {
    data: [12, 8, 11, 3, 15, 14, 7, 0, 10, 13, 6, 5, 9, 2, 1, 4],
    fixed: (
        0x73a000,
        [
            18, 8, 4, 15, 13, 3, 14, 16, 2, 6, 17, 7, 12, 10, 0, 5, 11, 1, 9,
        ],
    ),
    banks: (0x63a000, &[4, 1, 3, 8, 6, 2, 7, 0, 9, 5]),
};

/// Programs on boards with the PVC chip.
pub(super) struct Pvc {
    first: [u8; 32],
    rest: [u8; 32],
    data: [u8; 16],
    /// Address lines of the 64 KiB blocks in the first MiB, highest first.
    fixed: [u8; 4],
    /// The same for the 4 KiB blocks above, whose 256-byte pages are also moved.
    banks: [u8; 8],
    page: usize,
}

impl Pvc {
    pub(super) fn unscramble(&self, rom: &mut Vec<u8>) {
        if rom.len() > 8 * MIB {
            rom.resize(9 * MIB, 0);
            let (rom, last) = rom.split_at_mut(8 * MIB);
            for (i, byte) in last.iter_mut().enumerate() {
                *byte ^= rom[MIB | 2 | i];
            }
        }
        for (at, byte) in rom[..8 * MIB].iter_mut().enumerate() {
            let key = if at < MIB { &self.first } else { &self.rest };
            *byte ^= key[(at ^ 1) & 31];
        }
        // The crossed lines belong to the outer two bytes of a longword.
        for long in rom[MIB..8 * MIB].as_chunks_mut::<4>().0 {
            let word = pick(u16::from_le_bytes([long[0], long[3]]).into(), self.data);
            [long[0], long[3]] = (word as u16).to_le_bytes();
        }
        let stored = rom.clone();
        for (n, block) in rom[..MIB]
            .as_chunks_mut::<0x10000>()
            .0
            .iter_mut()
            .enumerate()
        {
            block.copy_from_slice(&stored[pick(n, self.fixed) << 16..][..0x10000]);
        }
        for (n, page) in rom[MIB..].as_chunks_mut::<0x100>().0.iter_mut().enumerate() {
            let at = MIB + n * 0x100;
            let block = pick(at >> 12 & 0xff, self.banks) << 12;
            let from = at & 0xf00000 | block | (at & 0xf00) ^ self.page;
            page.copy_from_slice(&stored[from..][..0x100]);
        }
        rom[MIB..].rotate_right(MIB);
    }
}

pub(super) static MSLUG5: Pvc = Pvc {
    first: [
        0xc2, 0x4b, 0x74, 0xfd, 0x0b, 0x34, 0xeb, 0xd7, 0x10, 0x6d, 0xf9, 0xce, 0x5d, 0xd5, 0x61,
        0x29, 0xf5, 0xbe, 0x0d, 0x82, 0x72, 0x45, 0x0f, 0x24, 0xb3, 0x34, 0x1b, 0x99, 0xea, 0x09,
        0xf3, 0x03,
    ],
    rest: [
        0x36, 0x09, 0xb0, 0x64, 0x95, 0x0f, 0x90, 0x42, 0x6e, 0x0f, 0x30, 0xf6, 0xe5, 0x08, 0x30,
        0x64, 0x08, 0x04, 0x00, 0x2f, 0x72, 0x09, 0xa0, 0x13, 0xc9, 0x0b, 0xa0, 0x3e, 0xc2, 0x00,
        0x40, 0x2b,
    ],
    data: [15, 14, 13, 12, 10, 11, 8, 9, 6, 7, 4, 5, 3, 2, 1, 0],
    fixed: [1, 0, 3, 2],
    banks: [5, 4, 7, 6, 1, 0, 3, 2],
    page: 0x700,
};
pub(super) static SVC: Pvc = Pvc {
    first: [
        0x3b, 0x6a, 0xf7, 0xb7, 0xe8, 0xa9, 0x20, 0x99, 0x9f, 0x39, 0x34, 0x0c, 0xc3, 0x9a, 0xa5,
        0xc8, 0xb8, 0x18, 0xce, 0x56, 0x94, 0x44, 0xe3, 0x7a, 0xf7, 0xdd, 0x42, 0xf0, 0x18, 0x60,
        0x92, 0x9f,
    ],
    rest: [
        0x69, 0x0b, 0x60, 0xd6, 0x4f, 0x01, 0x40, 0x1a, 0x9f, 0x0b, 0xf0, 0x75, 0x58, 0x0e, 0x60,
        0xb4, 0x14, 0x04, 0x20, 0xe4, 0xb9, 0x0d, 0x10, 0x89, 0xeb, 0x07, 0x30, 0x90, 0x50, 0x0e,
        0x20, 0x26,
    ],
    data: [15, 14, 13, 12, 10, 11, 8, 9, 6, 7, 4, 5, 3, 2, 1, 0],
    fixed: [2, 3, 0, 1],
    banks: [4, 5, 6, 7, 1, 0, 3, 2],
    page: 0xa00,
};
pub(super) static KOF2003: Pvc = Pvc {
    first: SVC.first,
    rest: [
        0x2f, 0x02, 0x60, 0xbb, 0x77, 0x01, 0x30, 0x08, 0xd8, 0x01, 0xa0, 0xdf, 0x37, 0x0a, 0xf0,
        0x65, 0x28, 0x03, 0xd0, 0x23, 0xd3, 0x03, 0x70, 0x42, 0xbb, 0x06, 0xf0, 0x28, 0xba, 0x0f,
        0xf0, 0x7a,
    ],
    data: [15, 14, 13, 12, 5, 4, 7, 6, 9, 8, 11, 10, 3, 2, 1, 0],
    fixed: [0, 1, 2, 3],
    banks: [4, 5, 6, 7, 1, 0, 3, 2],
    page: 0x800,
};
pub(super) static KOF2003H: Pvc = Pvc {
    first: MSLUG5.first,
    rest: [
        0x2b, 0x09, 0xd0, 0x7f, 0x51, 0x0b, 0x10, 0x4c, 0x5b, 0x07, 0x70, 0x9d, 0x3e, 0x0b, 0xb0,
        0xb6, 0x54, 0x09, 0xe0, 0xcc, 0x3d, 0x0d, 0x80, 0x99, 0x87, 0x03, 0x90, 0x82, 0xfe, 0x04,
        0x20, 0x18,
    ],
    data: [15, 14, 13, 12, 10, 11, 8, 9, 6, 7, 4, 5, 3, 2, 1, 0],
    fixed: [1, 0, 3, 2],
    banks: [6, 7, 4, 5, 0, 1, 2, 3],
    page: 0x400,
};

/// Swapped 512 KiB blocks. The first game leaves the first MiB alone.
pub(super) const KOF2002: [usize; 8] = [2, 5, 6, 3, 0, 7, 4, 1];
pub(super) const SAMSHO5: [usize; 16] = [0, 1, 14, 13, 10, 3, 4, 9, 6, 15, 12, 5, 2, 11, 8, 7];
pub(super) const SAMSH5SP: [usize; 16] = [0, 1, 10, 9, 12, 11, 14, 5, 2, 13, 8, 15, 4, 7, 6, 3];

/// The King of Fighters '98 mixes the two halves of its first 2 MiB.
pub(super) fn kof98(rom: &mut [u8]) {
    const FROM: [usize; 8] = [0x000000, 0x100000, 4, 0x100004, 0x10000a, 10, 0x10000e, 14];
    let stored = rom[..2 * MIB].to_vec();
    let mut word = |to: usize, from: usize| {
        rom[to..to + 2].copy_from_slice(&stored[from..from + 2]);
    };
    for page in (0x800..MIB).step_by(0x200) {
        for line in (page..page + 0x100).step_by(0x10) {
            for (k, from) in FROM.into_iter().enumerate() {
                word(line + 2 * k, line + from + 0x100);
                word(line + 2 * k + 0x100, line + from);
            }
            // Four of the eight words in a line are treated apart higher up.
            let moved = match page {
                0x080000..0x0c0000 => 0,
                0x0c0000.. => 0x100,
                _ => continue,
            };
            for at in [0, 4, 10, 14].map(|k| line + k) {
                word(at, at + moved);
                word(at + 0x100, at + 0x100 - moved);
            }
        }
        for at in [page, page + 0x100] {
            word(at, at);
            word(at + 2, at + MIB);
        }
    }
    rom.copy_within(2 * MIB..6 * MIB, MIB);
}
