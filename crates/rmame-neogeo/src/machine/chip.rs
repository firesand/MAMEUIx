//! Chips on the cartridge that answer the 68000 while a game runs. The bus
//! asks them about the bank window at $200000 only, so a cartridge without
//! one pays nothing. Addresses count from the start of that window.
//!
//! The behavior is ported from MAME 0.289. See LICENSE-MAME next to this
//! crate's manifest. Razoola and Mr.K found out how most of it works.
#[cfg(test)]
mod tests;
use super::state::{block, invalid, read};
use crate::cartridge::pick;
use rmame_core::CoreError;

const WINDOW: usize = 0x100000;
/// An address no chip answers.
const NOWHERE: usize = WINDOW;

#[derive(Clone)]
pub(super) enum Chip {
    /// Metal Slug X reads a hidden bit stream from its own program.
    Stream { command: u16, count: u16 },
    /// The King of Fighters '98 checks two words that change on command.
    Cover { shown: u8 },
    /// PRO-CT0, a graphics serializer that serves as a lock.
    Serializer { bits: u32 },
    /// SMA: scrambled banks and a random number.
    Sma { board: &'static Sma, random: u16 },
    /// PVC: 8 KiB of RAM whose last words select the bank and mix colors.
    Pvc { ram: Box<[u16; 0x1000]> },
    /// Copies of a board with PVC. They have its RAM and bank only.
    Copy {
        ram: Box<[u16; 0x1000]>,
        wiring: Wiring,
        /// Shown in the program, if it is one of the boards that check it.
        shown: u8,
    },
    /// The bank latch of the Crouching Tiger copies, wired in another order.
    Order,
    /// The bank latch of Metal Slug 5 Plus.
    Plus,
    /// The King of Fighters 10th Anniversary, which writes its text tiles.
    Tenth {
        ram: Box<[u16; 0x1000]>,
        program: Box<[u8; 0x20000]>,
        text: Vec<u8>,
        /// Where the program from $10000 up comes from.
        high: usize,
    },
}

/// Which half of a word the lowest bits of the bank are written to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wiring {
    High,
    Low,
}

/// The word of the program that `kf2k3bl` and `kf2k3upl` check.
const SHOWN: usize = 0x58196;

/// What a write to the cartridge did.
pub(super) enum Wrote {
    /// The chip did not take it.
    Nothing,
    Taken,
    /// The window shows this part of the program from now on.
    Bank(usize),
}

pub(super) struct Sma {
    select: usize,
    /// Bits of the word written that make up the number of a bank.
    lines: [u8; 6],
    random: [usize; 2],
    banks: &'static [usize],
}

const SEED: u16 = 0x2345;

/// PVC registers, counted in words.
const COLOR: usize = 0xff0;
const CHANNELS: usize = 0xff4;
const BANK: usize = 0xff8;

impl Chip {
    pub(super) fn fit(game: &str, text: &[u8]) -> Option<Self> {
        let ram = || Box::new([0; 0x1000]);
        Some(match game {
            "mslugx" => Self::Stream {
                command: 0,
                count: 0,
            },
            "kof98" | "kof98a" | "kof98k" | "kof98ka" => Self::Cover { shown: 0 },
            "fatfury2" | "ssideki" => Self::Serializer { bits: 0 },
            "kof99" | "kof99e" | "kof99h" | "kof99k" => Self::sma(&KOF99),
            "garou" | "garouha" => Self::sma(&GAROU),
            "garouh" => Self::sma(&GAROUH),
            "mslug3" => Self::sma(&MSLUG3),
            "mslug3a" => Self::sma(&MSLUG3A),
            "kof2000" => Self::sma(&KOF2000),
            "mslug5" | "mslug5h" | "svc" | "svcboot" | "svcsplus" | "kof2003" | "kof2003h" => {
                Self::Pvc { ram: ram() }
            }
            "kf2k3bl" | "kf2k3upl" => Self::Copy {
                ram: ram(),
                wiring: Wiring::High,
                shown: 0,
            },
            "kf2k3bla" | "kf2k3pl" => Self::Copy {
                ram: ram(),
                wiring: Wiring::Low,
                shown: 0,
            },
            "cthd2003" | "ct2k3sp" => Self::Order,
            "ms5plus" => Self::Plus,
            "kof10th" => Self::Tenth {
                ram: ram(),
                program: Box::new([0; 0x20000]),
                text: text.to_vec(),
                high: 0,
            },
            _ => return None,
        })
    }

    fn sma(board: &'static Sma) -> Self {
        Self::Sma {
            board,
            random: SEED,
        }
    }

    /// The first address in the window the chip may answer.
    pub(super) fn reads_from(&self) -> usize {
        match self {
            Self::Stream { .. } => 0xfffe0,
            Self::Cover { .. } | Self::Order => NOWHERE,
            Self::Serializer { .. } => 0,
            Self::Sma { .. } => 0xfe446,
            Self::Pvc { .. } | Self::Copy { .. } | Self::Tenth { .. } => 0xfe000,
            Self::Plus => 0xffff0,
        }
    }

    /// How much of the fixed program is plain ROM. The rest goes through
    /// `low`.
    pub(super) fn plain_program(&self) -> usize {
        match self {
            Self::Copy {
                wiring: Wiring::High,
                ..
            } => SHOWN,
            Self::Tenth { .. } => 0x10000,
            _ => WINDOW,
        }
    }

    pub(super) fn low(&self, at: usize, rom: &[u8]) -> u8 {
        match self {
            Self::Copy { shown, .. } if at & !1 == SHOWN => [0, *shown][at & 1],
            Self::Tenth { program, .. } if at >= 0xe0000 => program[at - 0xe0000],
            Self::Tenth { high, .. } => rom[at + high],
            _ => rom[at],
        }
    }

    /// Text tiles the game has written.
    pub(super) fn text(&self) -> Option<&[u8]> {
        match self {
            Self::Tenth { text, .. } => Some(text),
            _ => None,
        }
    }

    pub(super) fn read(&mut self, at: usize, program: &[u8], work_ram: &[u8]) -> Option<u16> {
        match self {
            Self::Stream { command, count } => {
                if at > 0xfffee {
                    return None;
                }
                let bit = match *command {
                    1 => {
                        *count = count.wrapping_add(1);
                        count.wrapping_sub(1)
                    }
                    0xfff => {
                        u16::from_be_bytes([work_ram[0xf00a], work_ram[0xf00b]]).wrapping_sub(1)
                    }
                    _ => return Some(0),
                };
                let byte = program[0xdedd2 + usize::from(bit >> 3 & 0xfff)];
                Some(u16::from(byte >> (!bit & 7) & 1))
            }
            Self::Cover { .. } | Self::Order => None,
            Self::Plus => Some(0xa0),
            Self::Serializer { bits } => {
                let (even, high) = (at & 4 != 0, at & 8 != 0);
                let pixel = |plane: u32| {
                    let bit = |byte: u32| *bits >> (8 * byte + plane) & 1;
                    // Four planes of the dot on screen A and of the one on B.
                    bit(0) | bit(1) << 1 | bit(2) << 2 | bit(3) << 3
                };
                let (mut a, mut b) = if high {
                    (pixel(7), pixel(6))
                } else {
                    (pixel(0), pixel(1))
                };
                if even {
                    std::mem::swap(&mut a, &mut b);
                }
                Some(((b & 3) << 6 | (b & 12) << 2 | (a & 3) << 2 | a >> 2) as u16)
            }
            Self::Sma { board, random } => {
                if at == 0xfe446 {
                    return Some(0x9a37);
                }
                if !board.random.contains(&at) {
                    return None;
                }
                let now = *random;
                let taps = now & 0b1001_1000_1110_1100;
                *random = now << 1 | (taps.count_ones() & 1) as u16;
                Some(now)
            }
            Self::Pvc { ram } | Self::Copy { ram, .. } | Self::Tenth { ram, .. } => {
                Some(ram[(at & 0x1fff) / 2])
            }
        }
    }

    /// Take a word. A single byte arrives on both halves of the bus, and
    /// `mask` tells which one counts.
    pub(super) fn write(&mut self, at: usize, word: u16, mask: u16) -> Wrote {
        match self {
            Self::Stream { command, count } => {
                match at {
                    0xfffe0 => *command = 0,
                    0xfffe2 | 0xfffe4 => *command |= word,
                    0xfffea => (*command, *count) = (0, 0),
                    0xfffe6..=0xfffee => {}
                    _ => return Wrote::Nothing,
                }
                Wrote::Taken
            }
            Self::Cover { shown } => {
                if at != 0xaaaa {
                    return Wrote::Nothing;
                }
                match word {
                    0x90 => *shown = 1,
                    0xf0 => *shown = 2,
                    _ => {}
                }
                Wrote::Taken
            }
            Self::Serializer { bits } => {
                const EVERY_SIXTH: u32 = 0x3f3f_3f3f;
                *bits = if at & 2 != 0 {
                    let cross = |v: usize| {
                        pick(v, [15, 11, 14, 10, 13, 9, 12, 8, 7, 3, 6, 2, 5, 1, 4, 0]) as u32
                    };
                    cross(at >> 4) << 16 | cross(word.into())
                } else if at & 8 != 0 {
                    (*bits & EVERY_SIXTH) << 2
                } else {
                    *bits >> 2 & EVERY_SIXTH
                };
                Wrote::Taken
            }
            Self::Sma { board, .. } => {
                if at != board.select {
                    return Wrote::Nothing;
                }
                let bank = pick(word.into(), board.lines);
                Wrote::Bank(WINDOW + board.banks.get(bank).copied().unwrap_or(0))
            }
            Self::Pvc { ram } => {
                if at < 0xfe000 {
                    return Wrote::Nothing;
                }
                let at = (at & 0x1fff) / 2;
                ram[at] = ram[at] & !mask | word & mask;
                match at {
                    COLOR => {
                        let pen = ram[COLOR];
                        let channel =
                            |shift: u16, low: u16| (pen >> shift & 15) << 1 | pen >> low & 1;
                        ram[COLOR + 1] = channel(4, 13) << 8 | channel(0, 12);
                        ram[COLOR + 2] = pen >> 15 << 8 | channel(8, 14);
                    }
                    CHANNELS | 0xff5 => {
                        let [gb, sr] = [ram[CHANNELS], ram[CHANNELS + 1]];
                        ram[CHANNELS + 2] = (gb & 0x001e) >> 1
                            | (gb & 0x1e00) >> 5
                            | (sr & 0x001e) << 7
                            | (gb & 0x0001) << 12
                            | (gb & 0x0100) << 5
                            | (sr & 0x0001) << 14
                            | (sr & 0x0100) << 7;
                    }
                    BANK.. => return Wrote::Bank(bank(ram, Wiring::High)),
                    _ => {}
                }
                Wrote::Taken
            }
            Self::Copy { ram, wiring, shown } => {
                if at < 0xfe000 {
                    return Wrote::Nothing;
                }
                let at = (at & 0x1fff) / 2;
                ram[at] = ram[at] & !mask | word & mask;
                if at != BANK && at != BANK + 1 {
                    return Wrote::Taken;
                }
                *shown = ram[BANK + 1] as u8;
                Wrote::Bank(bank(ram, *wiring))
            }
            Self::Order => {
                if at != 0xffff0 {
                    return Wrote::Nothing;
                }
                let bank = [1, 0, 1, 0, 1, 0, 3, 2][usize::from(word & 7)];
                Wrote::Bank((1 + bank) * WINDOW)
            }
            Self::Plus => match (at, word) {
                (0xffff0, 0xa0) => Wrote::Bank(0xa0),
                (0xffff4, _) => Wrote::Bank(usize::from(word >> 4) * WINDOW),
                (0xffff0.., _) => Wrote::Taken,
                _ => Wrote::Nothing,
            },
            Self::Tenth {
                ram,
                program,
                text,
                high,
            } => {
                if at < 0x40000 && ram[0xffe] == 0 {
                    let at = at & 0x1fffe;
                    let old = u16::from_be_bytes([program[at], program[at + 1]]);
                    let new = old & !mask | word & mask;
                    program[at..at + 2].copy_from_slice(&new.to_be_bytes());
                } else if at < 0x40000 {
                    text[at / 2] = pick(word.into(), [7, 6, 0, 4, 3, 2, 1, 5]) as u8;
                } else if at >= 0xfe000 {
                    if at == 0xffff8 && ram[0xffc] != word {
                        *high = if word & 1 != 0 { 0x800000 } else { 0x700000 };
                    }
                    let to = (at & 0x1fff) / 2;
                    ram[to] = ram[to] & !mask | word & mask;
                    if at == 0xffff0 {
                        let bank = match word & 7 {
                            6 | 7 => 0,
                            bank => usize::from(bank),
                        };
                        return Wrote::Bank((1 + bank) * WINDOW);
                    }
                }
                Wrote::Taken
            }
        }
    }

    /// What the program shows at $100 to $103, if the chip covers it.
    pub(super) fn cover(&self) -> Option<[u8; 4]> {
        match self {
            Self::Cover { shown: 1 } => Some([0x00, 0xc2, 0x00, 0xfd]),
            Self::Cover { shown: 2 } => Some(*b"NEO-"),
            _ => None,
        }
    }

    /// The watchdog restarts the random number and clears the copies' RAM.
    /// Everything else stays.
    pub(super) fn reset(&mut self) {
        match self {
            Self::Sma { random, .. } => *random = SEED,
            Self::Copy { ram, shown, .. } => {
                ram.fill(0);
                *shown = 0;
            }
            Self::Tenth {
                ram, program, high, ..
            } => {
                ram.fill(0);
                program.fill(0);
                *high = 0;
            }
            _ => {}
        }
    }

    pub(super) fn save(&self, out: &mut Vec<u8>) {
        match self {
            Self::Stream { command, count } => {
                out.extend(command.to_le_bytes());
                out.extend(count.to_le_bytes());
            }
            Self::Cover { shown } => out.push(*shown),
            Self::Serializer { bits } => out.extend(bits.to_le_bytes()),
            Self::Sma { random, .. } => out.extend(random.to_le_bytes()),
            Self::Pvc { ram } => out.extend(ram.iter().flat_map(|word| word.to_le_bytes())),
            Self::Copy { ram, shown, .. } => {
                out.extend(ram.iter().flat_map(|word| word.to_le_bytes()));
                out.push(*shown);
            }
            Self::Order | Self::Plus => {}
            Self::Tenth {
                ram,
                program,
                text,
                high,
            } => {
                out.extend(ram.iter().flat_map(|word| word.to_le_bytes()));
                out.extend_from_slice(&program[..]);
                out.extend_from_slice(text);
                out.push((*high >> 20) as u8);
            }
        }
    }

    pub(super) fn load(&mut self, data: &mut &[u8]) -> Result<(), CoreError> {
        match self {
            Self::Stream { command, count } => {
                *command = u16::from_le_bytes(read(data)?);
                *count = u16::from_le_bytes(read(data)?);
            }
            Self::Cover { shown } => {
                [*shown] = read(data)?;
                if *shown > 2 {
                    return Err(invalid("malformed cartridge latch"));
                }
            }
            Self::Serializer { bits } => *bits = u32::from_le_bytes(read(data)?),
            Self::Sma { random, .. } => *random = u16::from_le_bytes(read(data)?),
            Self::Pvc { ram } => load_words(data, ram)?,
            Self::Copy { ram, shown, .. } => {
                load_words(data, ram)?;
                [*shown] = read(data)?;
            }
            Self::Order | Self::Plus => {}
            Self::Tenth {
                ram,
                program,
                text,
                high,
            } => {
                load_words(data, ram)?;
                block(data, &mut program[..])?;
                block(data, text)?;
                let [from] = read(data)?;
                if !matches!(from, 0 | 7 | 8) {
                    return Err(invalid("malformed cartridge latch"));
                }
                *high = usize::from(from) << 20;
            }
        }
        Ok(())
    }
}

/// The bank a PVC board selects. The registers change once they are used.
fn bank(ram: &mut [u16; 0x1000], wiring: Wiring) -> usize {
    let [low, high] = [ram[BANK], ram[BANK + 1]];
    ram[BANK + 1] &= 0x7fff;
    let low = match wiring {
        Wiring::High => {
            ram[BANK] = low & 0xfe00 | 0xa0;
            low >> 8
        }
        Wiring::Low => {
            ram[BANK] &= 0xfffe;
            low & 0xff
        }
    };
    WINDOW + (usize::from(high) << 8 | usize::from(low))
}

fn load_words(data: &mut &[u8], ram: &mut [u16; 0x1000]) -> Result<(), CoreError> {
    let mut bytes = [0; 0x2000];
    block(data, &mut bytes)?;
    for (word, pair) in ram.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *word = u16::from_le_bytes(*pair);
    }
    Ok(())
}

static KOF99: Sma = Sma {
    select: 0xffff0,
    lines: [5, 12, 10, 8, 6, 14],
    random: [0xffff8, 0xffffa],
    banks: &[
        0x000000, 0x100000, 0x200000, 0x300000, 0x3cc000, 0x4cc000, 0x3f2000, 0x4f2000, 0x407800,
        0x507800, 0x40d000, 0x50d000, 0x417800, 0x517800, 0x420800, 0x520800, 0x424800, 0x524800,
        0x429000, 0x529000, 0x42e800, 0x52e800, 0x431800, 0x531800, 0x54d000, 0x551000, 0x567000,
        0x592800, 0x588800, 0x581800, 0x599800, 0x594800, 0x598000,
    ],
};
static GAROU: Sma = Sma {
    select: 0xfffc0,
    lines: [12, 14, 6, 7, 9, 5],
    random: [0xfffcc, 0xffff0],
    banks: &[
        0x000000, 0x100000, 0x200000, 0x300000, 0x280000, 0x380000, 0x2d0000, 0x3d0000, 0x2f0000,
        0x3f0000, 0x400000, 0x500000, 0x420000, 0x520000, 0x440000, 0x540000, 0x498000, 0x598000,
        0x4a0000, 0x5a0000, 0x4a8000, 0x5a8000, 0x4b0000, 0x5b0000, 0x4b8000, 0x5b8000, 0x4c0000,
        0x5c0000, 0x4c8000, 0x5c8000, 0x4d0000, 0x5d0000, 0x458000, 0x558000, 0x460000, 0x560000,
        0x468000, 0x568000, 0x470000, 0x570000, 0x478000, 0x578000, 0x480000, 0x580000, 0x488000,
        0x588000, 0x490000, 0x590000, 0x5d0000, 0x5d8000, 0x5e0000, 0x5e8000, 0x5f0000, 0x5f8000,
        0x600000,
    ],
};
static GAROUH: Sma = Sma {
    select: 0xfffc0,
    lines: [13, 11, 2, 14, 8, 4],
    random: [0xfffcc, 0xffff0],
    banks: &[
        0x000000, 0x100000, 0x200000, 0x300000, 0x280000, 0x380000, 0x2d0000, 0x3d0000, 0x2c8000,
        0x3c8000, 0x400000, 0x500000, 0x420000, 0x520000, 0x440000, 0x540000, 0x598000, 0x698000,
        0x5a0000, 0x6a0000, 0x5a8000, 0x6a8000, 0x5b0000, 0x6b0000, 0x5b8000, 0x6b8000, 0x5c0000,
        0x6c0000, 0x5c8000, 0x6c8000, 0x5d0000, 0x6d0000, 0x458000, 0x558000, 0x460000, 0x560000,
        0x468000, 0x568000, 0x470000, 0x570000, 0x478000, 0x578000, 0x480000, 0x580000, 0x488000,
        0x588000, 0x490000, 0x590000, 0x5d8000, 0x6d8000, 0x5e0000, 0x6e0000, 0x5e8000, 0x6e8000,
        0x6e8000,
    ],
};
static MSLUG3: Sma = Sma {
    select: 0xfffe4,
    lines: [9, 3, 6, 15, 12, 14],
    random: [NOWHERE; 2],
    banks: &[
        0x000000, 0x020000, 0x040000, 0x060000, 0x070000, 0x090000, 0x0b0000, 0x0d0000, 0x0e0000,
        0x0f0000, 0x120000, 0x130000, 0x140000, 0x150000, 0x180000, 0x190000, 0x1a0000, 0x1b0000,
        0x1e0000, 0x1f0000, 0x200000, 0x210000, 0x240000, 0x250000, 0x260000, 0x270000, 0x2a0000,
        0x2b0000, 0x2c0000, 0x2d0000, 0x300000, 0x310000, 0x320000, 0x330000, 0x360000, 0x370000,
        0x380000, 0x390000, 0x3c0000, 0x3d0000, 0x400000, 0x410000, 0x440000, 0x450000, 0x460000,
        0x470000, 0x4a0000, 0x4b0000, 0x4c0000,
    ],
};
static MSLUG3A: Sma = Sma {
    select: 0xfffe4,
    lines: [11, 12, 6, 1, 3, 15],
    random: [NOWHERE; 2],
    banks: &[
        0x000000, 0x030000, 0x040000, 0x070000, 0x080000, 0x0a0000, 0x0c0000, 0x0e0000, 0x0f0000,
        0x100000, 0x130000, 0x140000, 0x150000, 0x160000, 0x190000, 0x1a0000, 0x1b0000, 0x1c0000,
        0x1f0000, 0x200000, 0x210000, 0x220000, 0x250000, 0x260000, 0x270000, 0x280000, 0x2b0000,
        0x2c0000, 0x2d0000, 0x2e0000, 0x310000, 0x320000, 0x330000, 0x340000, 0x370000, 0x380000,
        0x390000, 0x3a0000, 0x3d0000, 0x3e0000, 0x400000, 0x410000, 0x440000, 0x450000, 0x460000,
        0x470000, 0x4a0000, 0x4b0000, 0x4c0000,
    ],
};
static KOF2000: Sma = Sma {
    select: 0xfffec,
    lines: [5, 10, 3, 7, 14, 15],
    random: [0xfffd8, 0xfffda],
    banks: &[
        0x000000, 0x100000, 0x200000, 0x300000, 0x3f7800, 0x4f7800, 0x3ff800, 0x4ff800, 0x407800,
        0x507800, 0x40f800, 0x50f800, 0x416800, 0x516800, 0x41d800, 0x51d800, 0x424000, 0x524000,
        0x523800, 0x623800, 0x526000, 0x626000, 0x528000, 0x628000, 0x52a000, 0x62a000, 0x52b800,
        0x62b800, 0x52d000, 0x62d000, 0x52e800, 0x62e800, 0x618000, 0x619000, 0x61a000, 0x61a800,
    ],
};
