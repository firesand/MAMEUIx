//! Synthetic register and data patterns. No game data is required.
use super::{Oki6295, QSound, Ym2151, Ym2610, state};
use rmame_core::crc32_ieee;

fn snapshot(chip: &impl state::Chip) -> Vec<u8> {
    let mut saved = Vec::new();
    state::save(chip, &mut saved);
    saved
}

fn ym(chip: &mut Ym2610, port: u8, writes: &[(u8, u8)]) {
    for &(register, value) in writes {
        chip.write(port, register);
        chip.write(port + 1, value);
    }
}

#[test]
fn ym2610_banks_busy_timer_gate_and_ack() {
    let mut chip = Ym2610::new(vec![], vec![], 48000);
    chip.write(0, 0xff);
    assert_eq!(chip.read(1), 1);
    chip.write(0, 0x0e);
    assert_eq!(chip.read(1), 0xff);
    chip.write(2, 0x07);
    chip.write(1, 0x12); // mismatched address/data ports
    chip.write(0, 7);
    assert_eq!(chip.read(1), 0);
    assert_eq!(chip.read(0), 0);
    ym(
        &mut chip,
        0,
        &[(0x24, 255), (0x25, 3), (0x26, 255), (0x27, 1)],
    );
    chip.tick_timers(95);
    assert_eq!(chip.read(0), 0x80); // running with flag generation disabled
    chip.tick_timers(1);
    assert_eq!(chip.read(0), 0);
    ym(&mut chip, 0, &[(0x27, 0), (0x27, 0x0f)]);
    chip.tick_timers(71);
    assert!(!chip.irq_active());
    chip.tick_timers(1);
    assert!(chip.irq_active());
    chip.tick_timers(1152 - 72);
    assert_eq!(chip.read(0), 3);
    ym(&mut chip, 0, &[(0x27, 0x10)]);
    assert_eq!(chip.read(0) & 3, 2);
    assert!(chip.irq_active());
    ym(&mut chip, 0, &[(0x27, 0x20)]);
    assert!(!chip.irq_active());
}

#[test]
fn ym2610_adpcm_a_level_wrap_pan_and_end_flag() {
    let mut chip = Ym2610::new(vec![0x77; 256], vec![], 48_000);
    ym(&mut chip, 2, &[(1, 0), (8, 0x9f), (0, 1)]);
    for _ in 0..50 {
        assert_eq!(chip.generate_sample(), (0, 0));
    }
    // Start at 0, end at 0x1000ff. The A engine compares low 20 bits only.
    ym(&mut chip, 2, &[(1, 63), (0x28, 0x10), (0, 1)]);
    let mut left_peak = 0;
    let mut negative = false;
    // The channels step with every third sample of the chip, whenever the key
    // came. It has made 57 so far, and the end follows 512 steps after the first.
    let end_tick = ((60 + 3 * 512) * 144 * 48_000u64).div_ceil(8_000_000) - 50;
    for _ in 1..end_tick {
        let (l, r) = chip.generate_sample();
        left_peak = left_peak.max(l);
        negative |= l < 0;
        assert_eq!(r, 0);
    }
    assert!(left_peak > 10000 && negative);
    assert_eq!(chip.read(2), 0);
    chip.generate_sample();
    assert_eq!(chip.read(2), 1);
    assert!(!chip.irq_active());
    ym(&mut chip, 0, &[(0x1c, 1), (0x1c, 0)]);
    assert_eq!(chip.read(2), 0);
}

#[test]
fn ym2610_ssg_pitch_is_independent_of_the_output_rate() {
    for rate in [44_100, 48_000] {
        let mut chip = Ym2610::new(vec![], vec![], rate);
        ym(&mut chip, 0, &[(0, 125), (7, 0x3e), (8, 15)]);
        // The chip puts out nothing below zero. The mean goes within a moment.
        let mut previous = false;
        for _ in 0..rate / 5 {
            previous = chip.generate_sample().0 > 0;
        }
        let mut transitions = 0;
        for _ in 0..rate {
            let high = chip.generate_sample().0 > 0;
            transitions += usize::from(previous != high);
            previous = high;
        }
        assert_eq!(transitions, 2000);
    }
}

#[test]
fn ym2610_replays_active_adpcm_fm_ssg_timer_and_pending_write() {
    let mut chip = Ym2610::new(vec![0x8f; 256], vec![0x3b; 256], 48_000);
    let fresh = snapshot(&chip);
    ym(&mut chip, 2, &[(1, 63), (8, 0x9f), (0, 1)]);
    ym(
        &mut chip,
        0,
        &[
            (0, 77),
            (6, 9),
            (7, 0x36),
            (8, 15), // SSG and noise
            (0x11, 0x40),
            (0x19, 0x12),
            (0x1a, 0xd9),
            (0x10, 0x80),
            (0x24, 0xff),
            (0x25, 3),
            (0x27, 5),
            (0x31, 1),
            (0x51, 31),
            (0xa5, 0x24),
            (0xa1, 0x42),
            (0xb1, 0x3f),
            (0x28, 0x11),
        ],
    );
    for _ in 0..37 {
        chip.generate_sample();
    }
    chip.tick_timers(48);
    chip.write(2, 8);
    let mut saved = vec![0xaa];
    chip.save_state(&mut saved);
    saved.push(0xbb);
    let replay = |chip: &mut Ym2610| {
        chip.write(3, 0x5b);
        (0..1600)
            .map(|_| {
                chip.tick_timers(7);
                (
                    chip.generate_sample(),
                    chip.read(0),
                    chip.read(2),
                    chip.irq_active(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = replay(&mut chip);
    assert!(expected.iter().any(|&(pcm, _, _, _)| pcm.0 != pcm.1));
    assert_eq!(chip.read(2), 0x81);
    let after = snapshot(&chip);
    chip.reset();
    assert_eq!(snapshot(&chip), fresh);
    let mut cursor = &saved[1..];
    chip.load_state(&mut cursor).unwrap();
    assert_eq!(cursor, &[0xbb]);
    assert_eq!(replay(&mut chip), expected);
    assert_eq!(snapshot(&chip), after);
}

#[test]
fn ym2151_replays_fm_envelope_feedback_timer_and_pins() {
    let mut chip = Ym2151::new(3_579_545, 48_000);
    for (reg, data) in [
        (0x10, 255),
        (0x11, 3),
        (0x14, 5),
        (0x1b, 0x40),
        (0x20, 0xff),
        (0x28, 0x43),
        (0x60, 0),
        (0x80, 31),
        (8, 8),
    ] {
        chip.write_addr(reg);
        chip.write_data(data);
    }
    chip.tick_timers(44);
    for _ in 0..23 {
        chip.generate_sample();
    }
    chip.write_addr(0x30);
    let mut saved = Vec::new();
    chip.save_state(&mut saved);
    let replay = |chip: &mut Ym2151| {
        chip.write_data(0x68);
        (0..256)
            .map(|_| {
                chip.tick_timers(10);
                (
                    chip.generate_sample(),
                    chip.read_status(),
                    chip.irq_active(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = replay(&mut chip);
    assert!(!expected[0].2 && expected[1].2);
    assert!(expected.iter().any(|&(pcm, _, _)| pcm.0 != 0));
    chip.reset();
    chip.load_state(&mut &saved[..]).unwrap();
    assert!(chip.ct1() && !chip.ct2());
    assert_eq!(replay(&mut chip), expected);
}

#[test]
fn oki_replays_banked_voices_and_pending_command() {
    let mut rom = vec![0; 0x200];
    rom[0x108..0x10e].copy_from_slice(&[0, 0, 32, 0, 0, 63]);
    rom[0x120..0x140].fill(0x72);
    let mut chip = Oki6295::new(rom, 1_000_000, false, 48_000);
    chip.set_bank_base(0x100);
    chip.write_command(0x81);
    chip.write_command(0x10);
    for _ in 0..31 {
        chip.generate_sample();
    }
    chip.write_command(0x81);
    let mut saved = Vec::new();
    chip.save_state(&mut saved);
    let replay = |chip: &mut Oki6295| {
        chip.write_command(0x22);
        (0..600)
            .map(|_| (chip.generate_sample(), chip.read_status()))
            .collect::<Vec<_>>()
    };
    let expected = replay(&mut chip);
    assert_eq!(expected[0].1, 3);
    assert_eq!(expected[599].1, 0);
    chip.reset();
    chip.set_bank_base(0);
    chip.set_pin7(true);
    chip.load_state(&mut &saved[..]).unwrap();
    assert_eq!(replay(&mut chip), expected);
}

#[test]
fn qsound_replays_loop_and_pending_data_without_embedding_rom() {
    let mut rom = vec![0; 0x20_0000];
    rom[0x10002..0x10004].copy_from_slice(&[0x67, 0x82]);
    let mut chip = QSound::new(rom, 48_000);
    for (reg, value) in [
        (0x78, 1u16),
        (2, 0x1000),
        (4, 3),
        (5, 5),
        (6, 0x2000),
        (1, 2),
    ] {
        let [hi, lo] = value.to_be_bytes();
        chip.write_data_hi(hi);
        chip.write_data_lo(lo);
        chip.write_cmd(reg);
    }
    for _ in 0..17 {
        chip.generate_sample();
    }
    chip.write_data_hi(1);
    chip.write_data_lo(0x10);
    let mut saved = Vec::new();
    chip.save_state(&mut saved);
    assert!(saved.len() < 2048);
    let replay = |chip: &mut QSound| {
        chip.write_cmd(0x80);
        (0..91).map(|_| chip.generate_sample()).collect::<Vec<_>>()
    };
    let expected = replay(&mut chip);
    assert!(expected.iter().any(|&(l, r)| l > 0 && r == 0));
    chip.reset();
    chip.load_state(&mut &saved[..]).unwrap();
    assert_eq!(replay(&mut chip), expected);
}

fn reject_corruption<T: state::Chip>(mut chip: T) {
    let mut bytes = snapshot(&chip);
    for len in 0..bytes.len() {
        let mut cursor = &bytes[..len];
        assert!(state::load(&mut chip, &mut cursor).is_err());
        assert_eq!(cursor.len(), len);
    }
    let index = bytes.len() / 2;
    bytes[index] ^= 1;
    assert!(state::load(&mut chip, &mut &bytes[..]).is_err());
    bytes[index] ^= 1;
    assert_eq!(snapshot(&chip), bytes);
}

#[test]
fn snapshots_reject_corruption_and_incompatible_configs_without_mutation() {
    reject_corruption(Ym2151::new(3_579_545, 48_000));
    reject_corruption(Ym2610::new(vec![], vec![], 48_000));
    reject_corruption(Oki6295::new(vec![], 1_000_000, false, 48_000));
    reject_corruption(QSound::new(vec![], 48_000));
    let mut chip = Ym2151::new(3_579_545, 48_000);
    let saved = snapshot(&chip);
    let mut wrong = Ym2151::new(3_579_545, 44_100);
    assert!(wrong.load_state(&mut &saved[..]).is_err());
    let mut other = Ym2610::new(vec![], vec![], 48_000);
    assert!(other.load_state(&mut &saved[..]).is_err());
    // Even a checksum-correct frame cannot raise an operator beyond its range.
    let mut bad = saved.clone();
    let timers = 2 + 1 + 2 * 4 + 1 + 1;
    let attenuation = 4 + 3 * 8 + 1 + 256 + timers + 4;
    assert_eq!(bad[attenuation..attenuation + 2], [0xff, 3]);
    bad[attenuation + 1] = 4;
    let end = bad.len() - 4;
    let crc = crc32_ieee(&bad[..end]);
    bad[end..].copy_from_slice(&crc.to_le_bytes());
    let mut cursor = &bad[..];
    assert!(chip.load_state(&mut cursor).is_err());
    assert_eq!(cursor.len(), bad.len());
    assert_eq!(snapshot(&chip), saved);
}

/// Four carriers at different levels, held, with both timers and an output pin.
const OPM_WRITES: &[(u8, u8)] = &[
    (0x10, 0xe1),
    (0x11, 2),
    (0x12, 0xc3),
    (0x14, 0x0f),
    (0x1b, 0x80),
    (0x22, 0x47),
    (0x2a, 0x4a),
    (0x32, 0x5c),
    (0x42, 1),
    (0x4a, 2),
    (0x52, 1),
    (0x5a, 4),
    (0x62, 0x18),
    (0x6a, 0x20),
    (0x72, 0x10),
    (0x7a, 0x28),
    (0x82, 31),
    (0x8a, 31),
    (0x92, 31),
    (0x9a, 31),
    (0xe2, 0x05),
    (0xea, 0x05),
    (0xf2, 0x05),
    (0xfa, 0x05),
    (8, 0x7a),
];

/// FM on the left, ADPCM-A on the right, a quiet square wave and ADPCM-B on
/// both. Registers from 0x100 are those of the second bank.
const OPN_WRITES: &[(u16, u8)] = &[
    (0x24, 0xc1),
    (0x25, 1),
    (0x26, 0xe0),
    (0x27, 0x0f),
    (0, 0xfe),
    (7, 0x3e),
    (8, 6),
    (0x1b2, 0x07),
    (0x1b6, 0x80),
    (0x1a6, 0x1c),
    (0x1a2, 0xd5),
    (0x132, 1),
    (0x136, 2),
    (0x142, 0x18),
    (0x14a, 0x7f),
    (0x146, 0x10),
    (0x14e, 0x7f),
    (0x152, 31),
    (0x156, 31),
    (0x182, 5),
    (0x186, 5),
    (0x28, 0xf6),
    (0x101, 0x3f),
    (0x10a, 0x5c),
    (0x112, 1),
    (0x122, 6),
    (0x100, 4),
    (0x11, 0xc0),
    (0x12, 2),
    (0x14, 9),
    (0x19, 0x55),
    (0x1a, 0x55),
    (0x1b, 0x60),
    (0x10, 0x80),
];

fn opm(chip: &mut Ym2151) {
    for &(register, value) in OPM_WRITES {
        chip.write(0, register);
        chip.write(1, value);
    }
}

fn opn(chip: &mut Ym2610) {
    for &(register, value) in OPN_WRITES {
        let bank = (register >> 7) as u8 & 2;
        chip.write(bank, register as u8);
        chip.write(bank + 1, value);
    }
}

fn noise(size: usize) -> Vec<u8> {
    (0..size as u32)
        .map(|i| (i.wrapping_mul(0x9e37_79b1) >> 13) as u8)
        .collect()
}

/// Written by the version before the chips computed FM in integers, 1200
/// samples after the writes above.
const OLD_OPM: &[u8] = include_bytes!("old_states/opm1");
const OLD_OPN: &[u8] = include_bytes!("old_states/opn1");

/// Level and zero crossings of each side.
fn measure(sound: &[(i16, i16)]) -> [(f64, usize); 2] {
    let side = |values: Vec<f64>| {
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let power = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>();
        let crossings = values.windows(2).filter(|w| w[0] < mean && w[1] >= mean);
        ((power / values.len() as f64).sqrt(), crossings.count())
    };
    [
        side(sound.iter().map(|v| v.0.into()).collect()),
        side(sound.iter().map(|v| v.1.into()).collect()),
    ]
}

/// Runs a chip at the host rate from the sample `from` after its start.
fn run<C, T>(
    chip: &mut C,
    clock: u32,
    (from, count): (u64, u64),
    tick: fn(&mut C, u32),
    sample: fn(&mut C) -> T,
) -> Vec<T> {
    let time = |samples: u64| samples * u64::from(clock) / 48_000;
    (from..from + count)
        .map(|i| {
            tick(chip, (time(i + 1) - time(i)) as u32);
            sample(chip)
        })
        .collect()
}

fn assert_alike(resumed: &[(i16, i16)], whole: &[(i16, i16)]) {
    for (new, old) in measure(resumed).into_iter().zip(measure(whole)) {
        if old == (0.0, 0) {
            // Panned to the other side.
            assert_eq!(new, old);
            continue;
        }
        assert!(old.0 > 300.0, "{old:?}");
        assert!((new.0 / old.0 - 1.0).abs() < 0.1, "{new:?} {old:?}");
        assert!(new.1.abs_diff(old.1) * 50 <= old.1, "{new:?} {old:?}");
    }
}

#[test]
fn ym2151_takes_up_a_snapshot_of_the_former_version() {
    let clock = 3_579_545;
    let mut whole = Ym2151::new(clock, 48_000);
    opm(&mut whole);
    run(&mut whole, clock, (0, 1200), Ym2151::tick_timers, |chip| {
        chip.generate_sample()
    });
    let mut resumed = Ym2151::new(clock, 48_000);
    resumed.load_state(&mut { OLD_OPM }).unwrap();
    assert!(resumed.ct2() && !resumed.ct1());

    let [(whole, expected), (resumed, actual)] = [whole, resumed].map(|mut chip| {
        // Clear both flags, to see the timers set them again.
        chip.write(0, 0x14);
        chip.write(1, 0x3f);
        let tick = Ym2151::tick_timers;
        run(&mut chip, clock, (1200, 9600), tick, |chip| {
            (chip.generate_sample(), chip.read_status())
        })
        .into_iter()
        .unzip::<_, _, Vec<_>, Vec<_>>()
    });
    assert_eq!(actual, expected);
    assert!(actual[0] == 0 && actual[9599] == 3);
    assert!(whole.iter().any(|v| v.0 != 0));
    assert_alike(&resumed, &whole);
}

#[test]
fn ym2610_takes_up_a_snapshot_of_the_former_version() {
    let roms = || [noise(0x1000), noise(0x0c00)];
    let new = || {
        let [a, b] = roms();
        Ym2610::new(a, b, 48_000)
    };
    let mut whole = new();
    opn(&mut whole);
    run(
        &mut whole,
        4_000_000,
        (0, 1200),
        Ym2610::tick_timers,
        |chip| chip.generate_sample(),
    );
    let mut resumed = new();
    resumed.load_state(&mut { OLD_OPN }).unwrap();

    let [whole, resumed] = [whole, resumed].map(|mut chip| {
        ym(&mut chip, 0, &[(0x27, 0x3f)]);
        run(
            &mut chip,
            4_000_000,
            (1200, 9600),
            Ym2610::tick_timers,
            |chip| (chip.generate_sample(), chip.read(0), chip.read(2)),
        )
    });
    let sound = |all: &[((i16, i16), u8, u8)]| all.iter().map(|v| v.0).collect::<Vec<_>>();
    assert_alike(&sound(&resumed), &sound(&whole));
    assert!(resumed.iter().zip(&whole).all(|(a, b)| a.1 == b.1));
    // Both samples end where they would have, within the step of a nibble.
    for flag in [4, 0x80] {
        let end = |all: &[((i16, i16), u8, u8)]| all.iter().position(|v| v.2 & flag != 0);
        let [a, b] = [&resumed, &whole].map(|all| end(all).unwrap());
        assert!(a > 1000 && a.abs_diff(b) <= 9, "{flag:x}: {a} {b}");
    }
}

#[test]
fn former_snapshots_are_checked() {
    let mut chip = Ym2151::new(3_579_545, 48_000);
    let fresh = snapshot(&chip);
    let resealed = |change: &dyn Fn(&mut [u8])| {
        let mut bytes = OLD_OPM.to_vec();
        let end = bytes.len() - 4;
        change(&mut bytes[..end]);
        let crc = crc32_ieee(&bytes[..end]);
        bytes[end..].copy_from_slice(&crc.to_le_bytes());
        bytes
    };
    let phase = 4 + 3 * 8 + 1 + 256;
    for bad in [
        OLD_OPM[..500].to_vec(),
        // A damaged register without a new checksum.
        [&OLD_OPM[..100], &[0x55], &OLD_OPM[101..]].concat(),
        resealed(&|bytes| bytes[phase..phase + 4].copy_from_slice(&f32::NAN.to_le_bytes())),
        // A version that never was.
        resealed(&|bytes| bytes[3] = b'0'),
        // Of the other chip.
        OLD_OPN.to_vec(),
    ] {
        let error = chip.load_state(&mut &bad[..]).unwrap_err();
        assert!(error.to_string().contains("sound chip snapshot"), "{error}");
        assert_eq!(snapshot(&chip), fresh);
    }
    chip.load_state(&mut &resealed(&|_| ())[..]).unwrap();
}

#[test]
fn resting_voices_go_on_to_the_same_state() {
    let mut chip = Ym2610::new(noise(0x1000), vec![], 48_000);
    opn(&mut chip);
    let play = |chip: &mut Ym2610, from| {
        run(chip, 4_000_000, (from, 100), Ym2610::tick_timers, |chip| {
            chip.generate_sample()
        })
    };
    play(&mut chip, 0);
    ym(&mut chip, 0, &[(0x28, 6)]);
    for i in 1..60 {
        play(&mut chip, 100 * i);
        let mut again = Ym2610::new(noise(0x1000), vec![], 48_000);
        again.load_state(&mut &snapshot(&chip)[..]).unwrap();
        assert_eq!(play(&mut again, 7), play(&mut chip, 7));
        assert!(snapshot(&again) == snapshot(&chip), "{i}");
    }
}
