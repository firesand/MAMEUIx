//! Copies made without the original chips. Their makers crossed lines and
//! moved blocks in simple ways. Addresses in programs are the processor's own.
use super::pick;
use super::program::{cross_bytes, reorder};

const MIB: usize = 0x100000;

/// Every block takes the bytes of the block `from` tells.
fn gather(rom: &mut [u8], block: usize, from: impl Fn(usize) -> usize) {
    let stored = rom.to_vec();
    for (n, out) in rom.chunks_exact_mut(block).enumerate() {
        out.copy_from_slice(&stored[from(n) * block..][..block]);
    }
}

fn word(rom: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([rom[at], rom[at + 1]])
}

fn patch(rom: &mut [u8], words: &[(usize, u16)]) {
    for &(at, word) in words {
        rom[at..at + 2].copy_from_slice(&word.to_be_bytes());
    }
}

/// Put `parts` of the stored ROM, each a target, a source and a size, in place.
fn collect(rom: &mut [u8], parts: &[(usize, usize, usize)]) {
    let stored = rom.to_vec();
    for &(to, from, size) in parts {
        rom[to..to + size].copy_from_slice(&stored[from..from + size]);
    }
}

/// Sprites with neighboring halves of a tile exchanged.
pub(super) fn sprites(rom: &mut [u8]) {
    gather(rom, 0x40, |n| n ^ 1);
}

/// Text tiles with their left and right half exchanged.
pub(super) fn text_halves(rom: &mut [u8]) {
    gather(rom, 8, |n| n ^ 1);
}

/// Text tiles with two data lines crossed.
pub(super) fn text_lines(rom: &mut [u8]) {
    cross_bytes(rom, [7, 6, 0, 4, 3, 2, 1, 5]);
}

/// Samples with their data lines crossed.
pub(super) fn samples(rom: &mut [u8]) {
    cross_bytes(rom, [0, 1, 5, 4, 3, 2, 6, 7]);
}

pub(super) fn kof97oro(rom: &mut [u8]) {
    // The two larger chips are wired with their halves exchanged.
    reorder(&mut rom[MIB..], MIB, &[1, 0, 3, 2]);
    gather(&mut rom[..5 * MIB], 2, |n| n ^ 0x7ffef);
}

/// Eight 128 KiB blocks make the fixed program of `kog` and `lans2004`.
fn eight_blocks(rom: &mut [u8]) {
    let blocks = [3, 8, 7, 12, 1, 10, 6, 13];
    let mut parts: Vec<_> = blocks
        .iter()
        .enumerate()
        .map(|(n, from)| (n * 0x20000, from * 0x20000, 0x20000))
        .collect();
    parts.push((MIB, 2 * MIB, 4 * MIB));
    collect(&mut rom[..6 * MIB], &parts);
    rom[5 * MIB..6 * MIB].fill(0);
}

/// King of Gladiator. The board patches the moved code while it runs.
pub(super) fn kog(rom: &mut [u8]) {
    let stored = rom[..2 * MIB].to_vec();
    eight_blocks(rom);
    for (to, from, size) in [
        (0x007a6, 0x407a6, 6),
        (0x007c6, 0x407c6, 6),
        (0x007e6, 0x407e6, 6),
        (0x90000, 0x40000, 0x4000),
    ] {
        rom[to..to + size].copy_from_slice(&stored[from..from + size]);
    }
    for at in (0x90000..0x94000).step_by(2) {
        let code = word(rom, at);
        if (code & 0xffbf == 0x4eb9 || code == 0x43f9) && word(rom, at + 2) == 0 {
            patch(rom, &[(at + 2, 9)]);
        }
        if code == 0x4eb8 {
            patch(rom, &[(at, 0x6100)]);
        }
    }
    for at in [0x7a8, 0x7c8, 0x7e8, 0x924ac, 0x9251c] {
        patch(rom, &[(at, 9)]);
    }
    patch(rom, &[(0x93408, 0xf168), (0x9340c, 0xfb7a)]);
    for n in 0..8 {
        patch(rom, &[(0x93966 + 14 * n, 0xffda - 14 * n as u16)]);
    }
    for n in 0..10 {
        patch(rom, &[(0x939d4 + 12 * n, 0xfa5c - 12 * n as u16)]);
    }
    patch(
        rom,
        &[
            (0x93a4c, 0xfd14),
            (0x93a58, 0xfd08),
            (0x93a66, 0xf9ca),
            (0x93a72, 0xf9be),
        ],
    );
}

pub(super) fn lans2004(rom: &mut [u8]) {
    let stored = rom[..2 * MIB].to_vec();
    eight_blocks(rom);
    rom[0xbbb00..0xbd210].copy_from_slice(&stored[0x45b00..0x47210]);
    rom[0x2fff0..0x30000].copy_from_slice(&stored[0x1a92be..0x1a92ce]);
    for at in (0xbbb00..0xbe000).step_by(2) {
        let code = word(rom, at) & 0xffbf;
        if (code == 0x4eb9 || code == 0x43b9) && word(rom, at + 2) == 0 {
            let low = word(rom, at + 4).wrapping_add(0x6000);
            patch(rom, &[(at + 2, 0xb), (at + 4, low)]);
        }
    }
    patch(rom, &[(0x2d15c, 0x000b), (0x2d15e, 0xbb00)]);
    for at in [0x2d1e4, 0x2ea7e, 0xbbcd0, 0xbbdf2, 0xbbe42] {
        patch(rom, &[(at, 0x6002)]);
    }
}

pub(super) fn kf10thep(rom: &mut [u8]) {
    collect(
        rom,
        &[
            (0x000000, 0x060000, 0x20000),
            (0x020000, 0x100000, 0x20000),
            (0x040000, 0x0e0000, 0x20000),
            (0x060000, 0x180000, 0x20000),
            (0x080000, 0x020000, 0x20000),
            (0x0a0000, 0x140000, 0x20000),
            (0x0c0000, 0x0c0000, 0x20000),
            (0x0e0000, 0x1a0000, 0x20000),
            (0x0002e0, 0x0402e0, 0x6a),
            (0x0f92bc, 0x0492bc, 0xb9e),
            (0x100000, 0x200000, 0x600000),
        ],
    );
    for at in (0xf92bc..0xf9e58).step_by(2) {
        if word(rom, at) & 0xffbf == 0x4eb9 && word(rom, at + 2) == 0 {
            patch(rom, &[(at + 2, 0xf)]);
        }
    }
    patch(rom, &[(0x342, 0xf)]);
}

pub(super) fn kf2k5uni(program: &mut [u8], text: &mut [u8], sound: &mut [u8]) {
    let lines = [0, 3, 4, 5, 6, 1, 2, 7];
    gather(&mut program[..8 * MIB], 2, |n| {
        n & !0x3f | (pick(2 * (n & 0x3f), lines) / 2)
    });
    program.copy_within(6 * MIB..7 * MIB, 0);
    for rom in [text, sound] {
        cross_bytes(rom, [4, 5, 6, 7, 0, 1, 2, 3]);
    }
}

/// Four 1 MiB banks in reverse.
pub(super) fn kof2k4se(rom: &mut [u8]) {
    reorder(&mut rom[MIB..], MIB, &[3, 2, 1, 0]);
}

pub(super) fn samsho5b(rom: &mut [u8]) {
    gather(rom, 2, |n| {
        (n & !0xff | pick(n & 0xff, [7, 6, 5, 4, 3, 0, 1, 2])) ^ 0x060005
    });
    rom[..8 * MIB].rotate_right(MIB);
}

pub(super) fn mslug5b(sprites: &mut [u8], samples: &mut [u8]) {
    gather(sprites, 0x80000, |n| match n & 3 {
        1 => n + 1,
        2 => n - 1,
        _ => n,
    });
    let line: Vec<u8> = (0..256)
        .map(|v| pick(v, [3, 2, 4, 1, 5, 0, 6, 7]) as u8)
        .collect();
    for byte in samples.iter_mut().skip(1).step_by(2) {
        *byte = line[usize::from(*byte)];
    }
}

/// Sprites of the SvC Chaos copies.
pub(super) fn svc_sprites(rom: &mut [u8]) {
    const KIND: [usize; 16] = [0, 1, 0, 1, 2, 3, 2, 3, 3, 4, 3, 4, 4, 5, 4, 5];
    const LINES: [[u8; 4]; 6] = [
        [3, 0, 1, 2],
        [2, 3, 0, 1],
        [1, 2, 3, 0],
        [0, 1, 2, 3],
        [3, 2, 1, 0],
        [3, 0, 2, 1],
    ];
    gather(rom, 0x80, |n| {
        let mut lines = LINES[KIND[n >> 8 & 15]];
        lines.reverse();
        n & !15 | pick(n & 15, lines)
    });
}

pub(super) fn svcboot(rom: &mut [u8]) {
    reorder(rom, MIB, &[6, 7, 1, 2, 3, 4, 5, 0]);
    gather(rom, 2, |n| {
        n & !0xff | pick(n & 0xff, [7, 6, 1, 0, 3, 2, 5, 4])
    });
}

pub(super) fn svcplus(rom: &mut [u8]) {
    let lines = [
        19, 0, 1, 2, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 16, 17, 18,
    ];
    gather(rom, 2, |n| {
        n & !0xfffff | pick(n & 0xfffff, lines) ^ 0xf0007
    });
    reorder(rom, MIB, &[0, 3, 2, 5, 4, 1]);
    patch(rom, &[(0xf8016, 0x33c1)]);
}

pub(super) fn svcplusa(rom: &mut [u8]) {
    reorder(rom, MIB, &[1, 2, 3, 4, 5, 0]);
    patch(rom, &[(0xf8016, 0x33c1)]);
}

pub(super) fn svcsplus(rom: &mut [u8]) {
    const BLOCKS: [usize; 8] = [6, 7, 1, 2, 3, 4, 5, 0];
    let lines = [15, 0, 8, 9, 11, 10, 12, 13, 4, 3, 1, 7, 6, 2, 5, 14];
    gather(rom, 2, |n| {
        BLOCKS[n >> 19] << 19 | n & 0x78000 | pick(n & 0x7fff, lines)
    });
    patch(
        rom,
        &[
            (0x9e90, 0x000f),
            (0x9e92, 0xc9c0),
            (0xa10c, 0x4eb9),
            (0xa10e, 0x000e),
            (0xa110, 0x9750),
        ],
    );
}

/// The King of Fighters 2002 bootleg moves whole tiles instead of using CMC50.
pub(super) fn kof2002b_tiles(rom: &mut [u8]) {
    const LINES: [[u8; 6]; 8] = [
        [0, 8, 7, 6, 2, 1],
        [1, 0, 8, 7, 6, 2],
        [2, 1, 0, 8, 7, 6],
        [6, 2, 1, 0, 8, 7],
        [7, 6, 2, 1, 0, 8],
        [0, 1, 2, 6, 7, 8],
        [2, 1, 0, 6, 7, 8],
        [8, 0, 7, 6, 2, 1],
    ];
    let mut stored = [0; 0x10000];
    for block in rom.as_chunks_mut::<0x10000>().0 {
        stored.copy_from_slice(block);
        for (n, tile) in stored.as_chunks::<0x80>().0.iter().enumerate() {
            let [a, b, c, d, e, f] = LINES[n >> 3 & 7];
            let to = pick(n, [a, b, c, 5, 4, 3, d, e, f]);
            block[to * 0x80..][..0x80].copy_from_slice(tile);
        }
    }
}

pub(super) fn kf2k2mp(rom: &mut [u8]) {
    rom.copy_within(3 * MIB..8 * MIB, 0);
    gather(&mut rom[..8 * MIB], 2, |n| {
        n & !0x3f | pick(n & 0x3f, [2, 3, 4, 5, 0, 1])
    });
}

pub(super) fn kf2k2mp2(rom: &mut [u8]) {
    collect(
        rom,
        &[
            (0x000000, 0x1c0000, 0x040000),
            (0x040000, 0x140000, 0x080000),
            (0x0c0000, 0x100000, 0x040000),
            (0x100000, 0x200000, 0x400000),
        ],
    );
    rom[5 * MIB..].fill(0);
}

/// The last quarter of the second chip is the fixed program.
pub(super) fn kf2k3bl(rom: &mut Vec<u8>) {
    rom.copy_within(8 * MIB..9 * MIB, 0);
    rom.truncate(8 * MIB);
    rom[7 * MIB..].fill(0);
}

pub(super) fn kf2k3pl(rom: &mut [u8]) {
    let lines = std::array::from_fn::<u8, 19, _>(|n| n as u8);
    gather(&mut rom[..7 * MIB], 2, |n| {
        n & !0x7ffff | pick(n & 0x7ffff, lines)
    });
    patch(rom, &[(0xf38ac, 0x4e75)]);
}

pub(super) fn kf2k3upl(rom: &mut [u8]) {
    let last = rom[7 * MIB..].to_vec();
    // The last MiB is read after the others have moved over it.
    rom.copy_within(..6 * MIB, MIB);
    rom[..MIB].copy_from_slice(&last);
    let stored = rom[0xd0610..0xd2610].to_vec();
    for (n, out) in rom[0xfe000..MIB]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .enumerate()
    {
        let from = n & !0xff | pick(n & 0xff, [7, 6, 0, 4, 3, 2, 1, 5]);
        out.copy_from_slice(&stored[2 * from..][..2]);
    }
}

pub(super) fn kof10th(rom: &mut Vec<u8>) {
    let stored = [&rom[7 * MIB..8 * MIB], &rom[..8 * MIB]].concat();
    rom.resize(9 * MIB, 0);
    for (n, pair) in stored.as_chunks::<2>().0.iter().enumerate() {
        let to = n & !0x3ff | pick(n, [1, 8, 7, 6, 0, 4, 3, 2, 9, 5]);
        rom[2 * to..][..2].copy_from_slice(pair);
    }
    // The board covers these words: options and the code that draws text.
    patch(
        rom,
        &[
            (0x0124, 0x000d),
            (0x0126, 0xf7a8),
            (0x8bf4, 0x4ef9),
            (0x8bf6, 0x000d),
            (0x8bf8, 0xf980),
        ],
    );
}

/// Two middle quarters of a ROM exchanged.
pub(super) fn quarters(rom: &mut [u8]) {
    reorder(rom, 0x8000, &[0, 2, 1, 3]);
}

/// Sprites of the Crouching Tiger copies: tiles moved within groups of 16.
pub(super) fn cthd_sprites(rom: &mut [u8]) {
    gather(rom, 0x80, |n| {
        let lines = match n >> 9 & 7 {
            0 => [0, 3, 2, 1],
            1 => [1, 0, 3, 2],
            2 => [2, 1, 0, 3],
            5 | 6 => [0, 1, 2, 3],
            7 => [0, 2, 3, 1],
            _ => return n,
        };
        // `lines` says where each bit of the number goes, highest first.
        let moved = (0..4).fold(0, |to, bit| to | (n >> (3 - bit) & 1) << lines[bit]);
        n & !15 | moved
    });
}

/// Text of `ct2k3sp`, in two halves treated alike.
pub(super) fn ct2k3sp_text(rom: &mut [u8]) {
    let lines = [3, 0, 1, 4, 2, 13, 14, 16, 15, 5, 6, 11, 10, 9, 8, 7, 12];
    gather(rom, 1, |n| n & !0x1ffff | pick(n & 0x1ffff, lines));
    for half in rom.as_chunks_mut::<0x20000>().0 {
        quarters(half);
    }
}

/// Repairs by Razoola for slips of the copy's makers.
pub(super) fn cthd2003(rom: &mut [u8]) {
    // Garbage over everything.
    patch(
        rom,
        &[(0xf415a, 0x4ef9), (0xf415c, 0x000f), (0xf415e, 0x4cf2)],
    );
    // Corruption before the title, and the title itself.
    rom[0x1ae290..0x1ae8d0].fill(0);
    for at in (0x1f8ef0..0x1fa1f0).step_by(4) {
        let [high, low] = [word(rom, at), word(rom, at + 2)];
        let fixed = [high.wrapping_sub(0x7000), low.wrapping_sub(0x10)];
        patch(rom, &[(at, fixed[0]), (at + 2, fixed[1])]);
    }
    rom[0xac500..0xac520].fill(0xff);
    // Blanks at the end of a level.
    for at in [0x991d0, 0x99306, 0x99354, 0x9943e] {
        patch(rom, &[(at, 0xdd03)]);
    }
}

/// Sound program of the Matrimelee bootleg.
pub(super) fn matrimbl_sound(rom: &mut [u8]) {
    let stored = rom[..0x20000].to_vec();
    for (at, byte) in stored.into_iter().enumerate() {
        let crossed = (at & 0x10000 != 0) != (at & 0x800 != 0);
        // Rows with a crossed pair of bytes and rows with crossed halves.
        let from = if crossed { at ^ 1 } else { at };
        let mut to = from ^ pick(from & 3, [4, 3, 1, 2, 0, 7, 6, 5]) << 8;
        if at & 0x800 != 0 {
            to ^= 0x10000;
        }
        rom[to] = byte;
    }
}
