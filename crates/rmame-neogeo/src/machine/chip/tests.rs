//! None of these need ROMs. The last ones reach the chips over the bus.
use super::*;
use crate::NeoGeoMachine;
use rmame_core::{Machine, MachineMetadata};
use rmame_m68k::Bus68k;

const GAMES: [&str; 28] = [
    "mslugx", "kof98", "kof98a", "kof98k", "kof98ka", "fatfury2", "ssideki", "kof99", "kof99e",
    "kof99h", "kof99k", "garou", "garouha", "garouh", "mslug3", "mslug3a", "kof2000", "mslug5",
    "svc", "kof2003", "kf2k3bl", "kf2k3upl", "kf2k3bla", "kf2k3pl", "cthd2003", "ct2k3sp",
    "ms5plus", "kof10th",
];

fn chip(game: &str) -> Chip {
    Chip::fit(game, &[0; 0x40000]).unwrap()
}

impl Chip {
    fn get(&mut self, at: usize) -> u16 {
        self.read(at, &[], &[]).unwrap()
    }

    fn put(&mut self, at: usize, word: u16) -> Option<usize> {
        match self.write(at, word, 0xffff) {
            Wrote::Bank(to) => Some(to),
            _ => None,
        }
    }

    fn state(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.save(&mut out);
        out
    }
}

fn noise(seed: u32, len: usize) -> Vec<u8> {
    let step = |v: &u32| Some(v.wrapping_mul(0x915f_77f5).wrapping_add(1));
    let words = std::iter::successors(Some(seed), step);
    words.map(|v| (v >> 24) as u8).take(len).collect()
}

#[test]
fn metal_slug_x_streams_bits_of_its_program() {
    let mut program = vec![0; 0x100000];
    program[0xdedd2..0xdedd4].copy_from_slice(&[0b1010_0110, 0b0100_0001]);
    let mut ram = vec![0; 0x10000];
    let mut c = chip("mslugx");
    assert!(c.read(0xffff0, &program, &ram).is_none());
    assert_eq!(c.read(0xfffe8, &program, &ram), Some(0));
    c.put(0xfffe0, 0);
    c.put(0xfffe2, 1);
    let bits = |c: &mut Chip, ram: &[u8], n| -> Vec<u16> {
        (0..n)
            .map(|_| c.read(0xfffe8, &program, ram).unwrap())
            .collect()
    };
    assert_eq!(bits(&mut c, &ram, 10), [1, 0, 1, 0, 0, 1, 1, 0, 0, 1]);
    assert_eq!(bits(&mut c, &ram, 6), [0, 0, 0, 0, 0, 1]);
    c.put(0xfffea, 0);
    c.put(0xfffe4, 1);
    assert_eq!(bits(&mut c, &ram, 3), [1, 0, 1]);
    // The other command takes the number of the bit from work RAM.
    c.put(0xfffe0, 0);
    c.put(0xfffe4, 0xfff);
    for (number, bit) in [(1, 1), (2, 0), (10, 1), (9, 0)] {
        ram[0xf00b] = number;
        assert_eq!(bits(&mut c, &ram, 2), [bit, bit]);
    }
}

#[test]
fn kof98_shows_other_words_on_command() {
    let mut c = chip("kof98");
    assert_eq!(c.cover(), None);
    assert!(matches!(c.write(0xaaac, 0x90, 0xffff), Wrote::Nothing));
    c.put(0xaaaa, 0x90);
    assert_eq!(c.cover(), Some([0, 0xc2, 0, 0xfd]));
    c.put(0xaaaa, 0x55);
    c.put(0xaaaa, 0xf0);
    assert_eq!(c.cover(), Some(*b"NEO-"));
}

/// Answers the games wait for, as people wrote them down before the chip was
/// known. A write to the address read from moves on to the next byte, and
/// address line 3 tells from which end.
#[test]
fn serializer_gives_the_answers_fatal_fury_2_expects() {
    let mut c = chip("fatfury2");
    for (key, word, from, answer) in [
        (0x11112, 0x1111, 0xffff0, [0xff_u8, 0, 0, 0]),
        (0x33332, 0x3333, 0x36008, [0, 0, 0xff, 0xff]),
        (0x44442, 0x4444, 0x36008, [0, 0xff, 0, 0]),
        (0x55552, 0x5555, 0x55550, [0xff, 0, 0xff, 0]),
        (0x56782, 0x1234, 0x36000, [0xf0, 0x5a, 0x36, 0x01]),
        (0x42812, 0x1824, 0x36008, [0x81, 0x42, 0x24, 0x18]),
    ] {
        c.put(key, word);
        for byte in answer {
            assert_eq!(c.get(from), byte.into(), "{key:x}");
            assert_eq!(c.get(from | 4), byte.rotate_left(4).into(), "{key:x}");
            c.put(from, 0);
        }
    }
}

#[test]
fn sma_draws_its_random_numbers_and_starts_over_on_reset() {
    let games = [
        ("kof99", 0xffff8, 0xffffa),
        ("garou", 0xfffcc, 0xffff0),
        ("garouh", 0xfffcc, 0xffff0),
        ("kof2000", 0xfffd8, 0xfffda),
    ];
    for (game, a, b) in games {
        let mut c = chip(game);
        assert_eq!(c.get(0xfe446), 0x9a37);
        let mut expected = SEED;
        for n in 0..70000 {
            assert_eq!(c.get(if n % 3 == 0 { a } else { b }), expected);
            let bit = [2, 3, 5, 6, 7, 11, 12, 15].map(|b| expected >> b & 1);
            expected = expected << 1 | bit.into_iter().fold(0, |x, y| x ^ y);
        }
        assert_ne!(expected, SEED);
        c.reset();
        assert_eq!(c.get(a), SEED);
        assert!(c.read(a - 2, &[], &[]).is_none());
    }
    assert!(chip("mslug3").read(0xffff8, &[], &[]).is_none());
}

#[test]
fn sma_banks_are_chosen_by_scattered_lines() {
    for (game, select, board) in [
        ("kof99", 0xffff0, &KOF99),
        ("garou", 0xfffc0, &GAROU),
        ("garouh", 0xfffc0, &GAROUH),
        ("mslug3", 0xfffe4, &MSLUG3),
        ("mslug3a", 0xfffe4, &MSLUG3A),
        ("kof2000", 0xfffec, &KOF2000),
    ] {
        let mut c = chip(game);
        for n in 0..64 {
            let lines = board.lines.iter().rev().enumerate();
            let word = lines.fold(0, |word, (bit, line)| word | (n as u16 >> bit & 1) << line);
            let bank = board.banks.get(n).unwrap_or(&0);
            let rest = !board.lines.iter().fold(0, |all, line| all | 1 << line);
            assert_eq!(c.put(select, word), Some(0x100000 + bank), "{game} {n}");
            assert_eq!(c.put(select, word | rest), Some(0x100000 + bank));
        }
        assert!(matches!(c.write(select + 2, 1, 0xffff), Wrote::Nothing));
    }
    let mut c = chip("kof99");
    // Lines 14, 6, 8 and 10 make up number 15.
    assert_eq!(c.put(0xffff0, 0x4540), Some(0x620800));
}

#[test]
fn pvc_mixes_colors_and_selects_banks_bytewise() {
    let mut c = chip("kof2003");
    c.put(0xfe000, 0x1234);
    assert!(matches!(c.write(0xfe000, 0xabab, 0xff), Wrote::Taken));
    assert_eq!(c.get(0xfe000), 0x12ab);
    assert!(matches!(c.write(0xfdffe, 0, 0xffff), Wrote::Nothing));
    // Color 0xb5c7: blue 0b01111, green 0b11001, red 0b01010 and dark.
    c.put(0xfffe0, 0xb5c7);
    assert_eq!([c.get(0xfffe2), c.get(0xfffe4)], [0x190f, 0x010a]);
    c.put(0xfffe8, 0x190f);
    c.put(0xfffea, 0x010a);
    assert_eq!(c.get(0xfffec), 0xb5c7);
    for color in (0..=0xffff).step_by(7) {
        c.put(0xfffe0, color);
        let [gb, sr] = [c.get(0xfffe2), c.get(0xfffe4)];
        c.put(0xfffe8, gb);
        c.put(0xfffea, sr);
        assert_eq!(c.get(0xfffec), color);
    }
    assert_eq!(c.put(0xffff2, 0x8012), Some(0x901200));
    assert_eq!(c.get(0xffff2), 0x0012);
    assert_eq!(c.put(0xffff0, 0x3456), Some(0x101234));
    assert_eq!(c.get(0xffff0), 0x34a0);
}

#[test]
fn kof2003_copies_wire_the_bank_in_two_ways() {
    let rom = noise(1, 0x100000);
    let mut c = chip("kf2k3bl");
    c.put(0xffff2, 0x0012);
    assert_eq!(c.put(0xffff0, 0x3456), Some(0x101234));
    assert_eq!([c.get(0xffff0), c.get(0xffff2)], [0x34a0, 0x12]);
    // The board shows part of the bank in the middle of the program.
    assert_eq!(c.plain_program(), 0x58196);
    assert_eq!([c.low(0x58196, &rom), c.low(0x58197, &rom)], [0, 0x12]);
    assert_eq!(c.low(0x58198, &rom), rom[0x58198]);
    assert_eq!(c.put(0xffff4, 0xffff), None);
    c.reset();
    assert_eq!([c.get(0xffff0), c.get(0xffff4)], [0, 0]);
    assert_eq!(c.low(0x58197, &rom), 0);

    let mut c = chip("kf2k3pl");
    c.put(0xffff2, 0x8012);
    assert_eq!(c.put(0xffff0, 0x3457), Some(0x101257));
    assert_eq!([c.get(0xffff0), c.get(0xffff2)], [0x3456, 0x12]);
    assert_eq!(c.plain_program(), 0x100000);
}

#[test]
fn other_copies_order_their_banks() {
    let mut c = chip("cthd2003");
    let banks: Vec<_> = (0..8).map(|n| c.put(0xffff0, n).unwrap() >> 20).collect();
    assert_eq!(banks, [2, 1, 2, 1, 2, 1, 4, 3]);
    let mut c = chip("ms5plus");
    assert_eq!(c.get(0xffff0), 0xa0);
    assert_eq!(c.put(0xffff0, 0xa0), Some(0xa0));
    assert_eq!(c.put(0xffff4, 0x37), Some(0x300000));
    assert_eq!(c.put(0xffff8, 0x37), None);
}

#[test]
fn kof_10th_writes_its_program_and_text() {
    let rom = noise(2, 0x900000);
    let mut c = chip("kof10th");
    assert_eq!(c.plain_program(), 0x10000);
    assert_eq!(c.low(0x12345, &rom), rom[0x12345]);
    c.put(0x01234, 0xcafe);
    c.write(0x21234, 0x5555, 0xff);
    assert_eq!([c.low(0xe1234, &rom), c.low(0xe1235, &rom)], [0xca, 0x55]);
    // The words at $2ffff8 and $2ffffc choose what the program and the
    // writes reach.
    c.put(0xffff8, 1);
    assert_eq!(c.low(0x12345, &rom), rom[0x812345]);
    c.put(0xffff8, 0);
    assert_eq!(c.low(0x12345, &rom), rom[0x712345]);
    c.put(0xffffc, 1);
    c.put(0x01234, 0b0100_0011);
    assert_eq!(c.low(0xe1234, &rom), 0xca);
    // Lines 0 and 5 are crossed.
    assert_eq!(c.text().unwrap()[0x91a], 0b0110_0010);
    let banks: Vec<_> = (0..8).map(|n| c.put(0xffff0, n).unwrap() >> 20).collect();
    assert_eq!(banks, [1, 2, 3, 4, 5, 6, 1, 1]);
    c.reset();
    assert_eq!(c.low(0xe1234, &rom), 0);
    assert_eq!(c.low(0x12345, &rom), rom[0x12345]);
    assert_ne!(c.text().unwrap()[0x91a], 0);
}

#[test]
fn states_bring_every_chip_back() {
    for game in GAMES {
        let mut c = chip(game);
        let fresh = c.state();
        let use_it = |c: &mut Chip| {
            for (n, word) in noise(3, 400).chunks(2).enumerate() {
                let word = u16::from_be_bytes([word[0], word[1]]);
                let at = [0xffffe - 2 * (n % 32), 0xfe000 + 2 * n, 0xaaaa, 2 * n][n % 4];
                c.put(at, word);
                c.read(0xfffcc + 2 * (n % 24), &[0; 0x100000], &[0; 0x10000]);
            }
            c.put(0xaaaa, 0x90);
            c.put(0xfffe2, 0x91);
        };
        use_it(&mut c);
        let used = c.state();
        let constant = game.starts_with("mslug3") || matches!(c, Chip::Order | Chip::Plus);
        assert_eq!(used == fresh, constant, "{game}");
        let mut other = chip(game);
        let mut rest = &[&used[..], &[1, 2, 3]].concat()[..];
        other.load(&mut rest).unwrap();
        assert_eq!(rest, [1, 2, 3], "{game}");
        assert!(other.state() == used, "{game}");
        use_it(&mut c);
        use_it(&mut other);
        assert!(other.state() == c.state(), "{game}");
        if !used.is_empty() {
            assert!(other.load(&mut &used[..used.len() - 1]).is_err(), "{game}");
        }
    }
    assert!(chip("kof98").load(&mut &[3][..]).is_err());
    let mut state = chip("kof10th").state();
    *state.last_mut().unwrap() = 9;
    assert!(chip("kof10th").load(&mut &state[..]).is_err());
}

/// A machine with noise in its chips.
fn machine(game: &str) -> NeoGeoMachine {
    let demo = crate::find_neogeo_machine("neogeo_demo").unwrap();
    let meta: &'static MachineMetadata = Box::leak(Box::new(MachineMetadata {
        short_name: Box::leak(game.to_string().into_boxed_str()),
        ..demo.clone()
    }));
    NeoGeoMachine::new(
        meta,
        noise(4, 0x20000),
        noise(5, 0x900000),
        vec![0; 0x20000],
        noise(6, 0x40000),
        vec![0; 0x20000],
        vec![0; 0x100000],
        vec![0; 0x20000],
        vec![0; 0x20000],
        vec![0; 0x1000],
        vec![],
    )
}

/// Words are read in one step where possible, bytes never are.
#[test]
fn words_and_bytes_agree_on_the_bus() {
    let ordinary = ["mslug", "vliner", "jockeygp"];
    for game in GAMES.into_iter().chain(ordinary) {
        let mut m = machine(game);
        let b = &mut m.bus;
        for (n, byte) in noise(7, 0x10000).into_iter().enumerate() {
            b.write_u8(0x100000 + n as u32, byte);
        }
        b.write_u16(0x2ffff0, 3);
        let parts = [0, 0x100000, 0x1f0000, 0xc00000, 0xc80000, 0xcffc00];
        for at in parts
            .into_iter()
            .chain([0x58000, 0xe0000, 0xffc00, 0x200000, 0x2fd000])
        {
            for a in (at..at + 0x400).step_by(2) {
                // Some answers change with every read.
                let before = b.chip.clone();
                let word = b.read_u16(a);
                b.chip.clone_from(&before);
                let high = b.read_u8(a);
                b.chip = before;
                let low = b.read_u8(a + 1);
                assert_eq!(word, u16::from_be_bytes([high, low]), "{game} {a:x}");
            }
        }
    }
}

#[test]
fn bus_reaches_chips_with_words_and_single_bytes() {
    let mut m = machine("kof2003");
    m.bus.write_u16(0x2fe100, 0x1234);
    m.bus.write_u8(0x2fe101, 0xab);
    m.bus.write_u8(0x2fe102, 0xcd);
    assert_eq!(m.bus.read_u16(0x2fe100), 0x12ab);
    assert_eq!(m.bus.read_u8(0x2fe101), 0xab);
    assert_eq!(m.bus.read_u16(0x2fe102), 0xcd00);
    let rom = noise(5, 0x900000);
    m.bus.write_u16(0x2ffff2, 0x0012);
    m.bus.write_u8(0x2ffff0, 0x34);
    assert_eq!(m.bus.p2_bank_offset, 0x101234);
    assert_eq!(m.bus.read_u8(0x200001), rom[0x101235]);
    // The bank and the chip are both part of a state.
    let state = m.save_state().unwrap();
    m.bus.write_u16(0x2ffff2, 0x0045);
    m.bus.write_u16(0x2fe100, 0);
    m.load_state(&state).unwrap();
    assert_eq!(m.bus.read_u8(0x200001), rom[0x101235]);
    assert_eq!(m.bus.read_u16(0x2fe100), 0x12ab);
    assert!(m.load_state(&state[..state.len() - 1]).is_err());
    m.reset();
    assert_eq!(m.bus.p2_bank_offset, 0x100000);
    assert_eq!(m.bus.read_u16(0x2fe100), 0);

    let mut m = machine("kof98");
    m.bus.write_u16(0x20aaaa, 0xf0);
    assert_eq!(m.bus.read_u16(0x100), u16::from_be_bytes(*b"NE"));
    assert_eq!(
        m.bus.read_u16(0x104),
        u16::from_be_bytes([rom[0x104], rom[0x105]])
    );
    // Other writes still reach the bank latch most cartridges have.
    m.bus.write_u16(0x2ffff0, 2);
    assert_eq!(m.bus.read_u8(0x200000), rom[0x300000]);
}
