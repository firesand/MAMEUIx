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
    assert_eq!(chip.read(1), 0x3f);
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
    let end_tick = (513u64 * 432 * 48_000).div_ceil(8_000_000);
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
        let mut previous = false;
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
    // Even a checksum-correct frame cannot inject a NaN into an operator.
    let mut bad = saved.clone();
    let phase = 4 + 3 * 8 + 1 + 256;
    bad[phase..phase + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    let end = bad.len() - 4;
    let crc = crc32_ieee(&bad[..end]);
    bad[end..].copy_from_slice(&crc.to_le_bytes());
    let mut cursor = &bad[..];
    assert!(chip.load_state(&mut cursor).is_err());
    assert_eq!(cursor.len(), bad.len());
    assert_eq!(snapshot(&chip), saved);
}
