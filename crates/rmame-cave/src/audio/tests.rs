use super::*;

#[test]
fn speaker_preserves_quiet_inputs_and_bounds_overlapping_voices() {
    for x in -0x7000..=0x7000 {
        assert_eq!(i32::from(speaker_sample(x)), x);
    }
    let mut previous = speaker_sample(0x7000);
    for x in 0x7001..=8 * 32768 {
        let sample = speaker_sample(x);
        assert_eq!(speaker_sample(-x), -sample);
        assert!((previous..=previous + 1).contains(&sample));
        assert!(sample < i16::MAX);
        previous = sample;
    }
    assert!(speaker_sample(i32::MIN) > i16::MIN);
    assert!(speaker_sample(i32::MAX) < i16::MAX);
    assert!(speaker_sample(65536) > speaker_sample(32768));
}

fn audio(board: Board, samples: Vec<u8>) -> Audio {
    let mut roms = LoadedRomSet::default();
    if board == Board::Donpachi {
        roms.regions.insert("oki1".into(), samples.clone());
        roms.regions.insert("oki2".into(), samples);
    } else {
        roms.regions.insert("ymz".into(), samples);
    }
    Audio::new(board, &mut roms)
}

fn reg(audio: &mut Audio, register: u8, data: u8) {
    let port = audio.ymz_port();
    audio.write(port, register);
    audio.write(port + 2, data);
}

fn snapshot(audio: &Audio) -> Vec<u8> {
    let mut state = Vec::new();
    audio.save(&mut state);
    state
}

fn playback(audio: &mut Audio, frames: usize) -> Vec<i16> {
    (0..frames)
        .map(|_| {
            let (l, r) = audio.sample();
            assert_eq!(l, r);
            l
        })
        .collect()
}

#[test]
fn ymz_ports_readback_and_reset() {
    for board in [
        Board::Ddonpach,
        Board::Esprade,
        Board::Feveron,
        Board::Guwange,
    ] {
        let mut chip = audio(board, vec![1, 2, 3]);
        let addr = if board == Board::Guwange {
            0x800001
        } else {
            0x300001
        };
        assert_eq!(chip.read(addr), 0xff);
        chip.write(addr, 0xff);
        chip.write(addr + 2, 0x40);
        reg(&mut chip, 0x86, 1);
        // The first value was latched by the address write.
        assert_eq!(chip.read(addr), 2);
        assert_eq!(chip.read(addr), 2);
        assert_eq!(chip.read(addr), 3);
        assert_eq!(chip.read(addr + 1), 0xff);
        chip.reset();
        assert_eq!(chip.read(addr), 0xff);
        assert_eq!(chip.read(addr + 2), 0);
    }
}

#[test]
fn ymz_all_voices_end_at_exact_rate_and_status_acknowledges() {
    let mut chip = audio(Board::Ddonpach, vec![0x80; 147]);
    reg(&mut chip, 0xff, 0x90);
    for voice in 0..8 {
        reg(&mut chip, 0x63 + voice * 4, 147);
        reg(&mut chip, voice * 4, 255);
        reg(&mut chip, voice * 4 + 2, 255);
        reg(&mut chip, voice * 4 + 3, 8);
        reg(&mut chip, voice * 4 + 1, 0xc0);
    }
    let samples = playback(&mut chip, 159);
    let loud = speaker_sample(-8 * 32768 * 255 / 256);
    assert!(loud < -0x7000);
    assert!(samples.contains(&loud));
    assert!(samples.iter().all(|v| *v > i16::MIN));
    assert_eq!(chip.read(0x300003), 0);
    chip.sample();
    assert!(!chip.irq());
    reg(&mut chip, 0xfe, 0x80);
    assert!(chip.irq());
    reg(&mut chip, 0xff, 0x80);
    assert!(!chip.irq());
    reg(&mut chip, 0xff, 0x90);
    assert_eq!(chip.read(0x300003), 0xff);
    assert!(!chip.irq());
    assert_eq!(chip.read(0x300003), 0);
    assert_eq!(playback(&mut chip, 8)[7], 0);
}

#[test]
fn m68k_interrupts_keep_sound_and_vblank_acknowledgements_separate() {
    use crate::bus::Bus;
    use rmame_m68k::Bus68k;

    let mut roms = LoadedRomSet::default();
    roms.regions.insert("ymz".into(), vec![0x80]);
    roms.regions.insert("eeprom".into(), vec![0xff; 128]);
    let mut bus = Bus::new(Board::Guwange, &mut roms).unwrap();
    // A muted one-shot must still assert IPL1 at end of playback.
    for (r, data) in [(0xfe, 1), (0xff, 0x90), (0x63, 1), (0, 255), (1, 0xc0)] {
        bus.write_u8(0x800001, r);
        bus.write_u16(0x800002, data);
    }
    assert_eq!(bus.current_ipl(), Some(0));
    playback(&mut bus.audio, 2);
    assert_eq!(bus.current_ipl(), Some(1));
    assert_eq!(bus.read_u8(0x800002), 0xff);
    assert_eq!(bus.current_ipl(), Some(1)); // upper lane cannot clear status
    bus.vblank_pending = true;
    assert_eq!(bus.read_u16(0x800002), 0xff01);
    assert_eq!(bus.current_ipl(), Some(1));
    bus.read_u16(0x300004);
    assert_eq!(bus.current_ipl(), Some(0));
}

#[test]
fn ymz_pcm16_little_endian_uses_ninth_pitch_bit() {
    let mut chip = audio(Board::Esprade, vec![0, 0x40, 0, 0x40, 0, 0x40]);
    reg(&mut chip, 0xff, 0x90);
    reg(&mut chip, 0xfe, 1);
    reg(&mut chip, 0x63, 6);
    reg(&mut chip, 0, 255);
    reg(&mut chip, 2, 255);
    reg(&mut chip, 3, 8);
    reg(&mut chip, 1, 0xe1);
    chip.sample();
    assert!(!chip.irq());
    assert_eq!(chip.sample(), (16320, 16320)); // 0x4000 at 255/256
    assert!(chip.irq());
    assert_eq!(chip.read(0x300003), 1);
}

#[test]
fn ymz_adpcm_loop_restores_predictor_and_fractional_phase() {
    let mut chip = audio(Board::Feveron, vec![0x71, 0x32, 0x77]);
    reg(&mut chip, 0xff, 0x90);
    reg(&mut chip, 0xfe, 1);
    reg(&mut chip, 0x61, 1);
    reg(&mut chip, 0x62, 3);
    reg(&mut chip, 0x63, 3);
    reg(&mut chip, 0, 255);
    reg(&mut chip, 2, 255);
    reg(&mut chip, 3, 8);
    reg(&mut chip, 1, 0xb1); // ADPCM ignores pitch bit 8
    playback(&mut chip, 9);
    let state = snapshot(&chip);
    // 640 host samples = 588 source nibbles = 147 complete loops.
    let expected = playback(&mut chip, 640);
    assert!(expected.iter().all(|v| *v > 0 && *v < 6000));
    assert_eq!(playback(&mut chip, 640), expected);
    chip.reset();
    chip.load(&mut &state[..]).unwrap();
    assert_eq!(playback(&mut chip, 640), expected);
    reg(&mut chip, 1, 0x20); // key-off must not raise a natural end IRQ
    assert_eq!(playback(&mut chip, 4), [0; 4]);
    assert!(!chip.irq());
}

#[test]
fn donpachi_banks_read_through_the_two_different_table_maps() {
    let mut rom = vec![0; 0x20000];
    // Phrase 32's header is in group 1; samples occupy window 2.
    rom[0x10100..0x10106].copy_from_slice(&[2, 1, 0, 2, 1, 1]);
    rom[0x100..0x102].copy_from_slice(&[0x77, 0x77]);
    let mut chip = audio(Board::Donpachi, rom);
    chip.write(0xb00023, 1);
    chip.write(0xb0002b, 1);
    for addr in [0xb00001, 0xb00011] {
        chip.write(addr, 0xa0);
        chip.write(addr + 2, 0x10);
    }
    // The first chip needs bank 0 explicitly, the second already sees page 1.
    assert_eq!(chip.read(0xb00001), 0xf0);
    assert_eq!(chip.read(0xb00011), 0xf1);
    chip.write(0xb00021, 1);
    chip.write(0xb00001, 0xa0);
    let state = snapshot(&chip);
    chip.write(0xb00001, 0x80);
    assert_eq!(chip.read(0xb00003), 0xf8);
    let samples = playback(&mut chip, 13);
    assert!(samples.iter().any(|v| *v > 0));
    assert_eq!(chip.read(0xb00013), 0xf0);
    assert_eq!(chip.read(0xb00003), 0xf8);
    playback(&mut chip, 12);
    assert_eq!(chip.read(0xb00003), 0xf0);
    chip.load(&mut &state[..]).unwrap();
    chip.write(0xb00003, 0x80);
    assert_eq!(playback(&mut chip, 13), samples);
    chip.write(0xb00003, 0x40);
    assert_eq!(chip.read(0xb00001), 0xf0);
    assert!(!chip.irq());
}

#[test]
fn donpachi_changes_a_sample_bank_during_playback_and_mirrors_the_last_megabyte() {
    let mut roms = LoadedRomSet::default();
    let mut rom = vec![0; 0x30_0000];
    rom[..6].copy_from_slice(&[1, 0, 0, 1, 0, 1]);
    rom[0x20_0000] = 0x0f;
    roms.regions.insert("oki2".into(), rom);
    let mut chip = Audio::new(Board::Donpachi, &mut roms);
    chip.write(0xb00011, 0x80);
    chip.write(0xb00011, 0x10);
    // First nibble read from page 0, then change page before reading the low nibble.
    assert_eq!(playback(&mut chip, 4)[3], 32);
    chip.write(0xb0002b, 0x30);
    let save = snapshot(&chip);
    let samples = playback(&mut chip, 12);
    assert!(samples[2] < 0);
    chip.load(&mut &save[..]).unwrap();
    assert_eq!(playback(&mut chip, 12), samples);
}

#[test]
fn invalid_audio_state_is_rejected_without_partial_restore() {
    for board in [Board::Donpachi, Board::Ddonpach] {
        let mut chip = audio(board, vec![0; 16]);
        let mut saved = snapshot(&chip);
        chip.write(0xb00001, 0x82);
        chip.write(0x300001, 0x42);
        let before = snapshot(&chip);
        for n in 0..saved.len() {
            let mut source = &saved[..n];
            assert!(chip.load(&mut source).is_err());
            assert_eq!(source.len(), n);
        }
        // The last field is an OKI step index or a YMZ predictor step.
        *saved.last_mut().unwrap() = 0xff;
        assert!(chip.load(&mut &saved[..]).is_err());
        assert_eq!(snapshot(&chip), before);
        let mut framed = before;
        framed.push(0x42);
        let mut source = framed.as_slice();
        chip.load(&mut source).unwrap();
        assert_eq!(source, &[0x42]);
    }
}

#[test]
fn gaia_third_socket_and_exact_16_mhz_clock() {
    let mut rom = vec![0; 0xc00000];
    rom[0x800000..0x80007d].fill(0x40);
    let mut chip = audio(Board::Gaia, rom);
    reg(&mut chip, 0xff, 0xd0);
    reg(&mut chip, 0x84, 0x80);
    reg(&mut chip, 0x86, 0);
    assert_eq!(chip.read(0x300001), 0x40);
    // 125 PCM8 bytes at 16 MHz / 384 last exactly 144 host samples.
    for (addr, value) in [
        (0xfe, 1),
        (0x20, 0x80),
        (0x23, 0x80),
        (0x63, 125),
        (0, 255),
        (2, 255),
        (3, 8),
        (1, 0xc0),
    ] {
        reg(&mut chip, addr, value);
    }
    assert_eq!(playback(&mut chip, 143)[2], 16320);
    assert!(!chip.irq());
    let before = snapshot(&chip);
    chip.sample();
    assert!(chip.irq());
    chip.load(&mut &before[..]).unwrap();
    assert!(!chip.irq());
    chip.sample();
    assert!(chip.irq());
}

fn sound_board(board: Board) -> Audio {
    let mut roms = LoadedRomSet::default();
    let mut code = vec![0; 0x80000];
    // Idle in HALT. Echo both command bytes from the NMI handler and return.
    code[..3].copy_from_slice(&[0x76, 0x18, 0xfd]);
    code[0x66..0x70].copy_from_slice(&[0xdb, 0x30, 0xd3, 0x10, 0xdb, 0x40, 0xd3, 0x10, 0xed, 0x45]);
    roms.regions.insert("audiocpu".into(), code);
    Audio::new(board, &mut roms)
}

#[test]
fn z80_nmi_echo_reply_fifo_and_single_main_cpu_wait() {
    let mut chip = sound_board(Board::Agallet);
    chip.sample();
    assert_eq!(chip.flags(), 2);
    assert_eq!(chip.response(), 0xff);
    for i in 0..17 {
        chip.command(0xa000 + i * 0x101);
        assert_eq!(chip.take_wait_cycles(), 800);
        assert_eq!(chip.take_wait_cycles(), 0);
        chip.sample();
    }
    // The 17th pair arrives when the FIFO is full. Retain existing replies.
    for i in 0..16 {
        assert_eq!(chip.flags(), 0);
        assert_eq!(chip.response(), i);
        assert_eq!(chip.response(), 0xa0 + i);
    }
    assert_eq!(chip.flags(), 2);
    assert_eq!(chip.response(), 0xff);
    assert!(!chip.irq());
}

#[test]
fn z80_pending_nmi_and_queued_reply_survive_restore() {
    for board in [Board::Agallet, Board::Hotdogst, Board::Metmqstr] {
        let mut chip = sound_board(board);
        chip.command(0x1234);
        chip.take_wait_cycles();
        playback(&mut chip, 3);
        chip.command(0x5678);
        let before = snapshot(&chip);
        assert!(before.len() < 16 * 1024);
        let expected = playback(&mut chip, 127);
        let after = snapshot(&chip);
        chip.reset();
        chip.load(&mut &before[..]).unwrap();
        assert_eq!(playback(&mut chip, 127), expected);
        assert_eq!(snapshot(&chip), after);
        if board == Board::Agallet {
            assert_eq!(
                std::array::from_fn(|_| chip.response()),
                [0x34, 0x12, 0x78, 0x56]
            );
        }
        assert_eq!(chip.flags(), 2);
    }
}

#[test]
fn corrupt_sound_cpu_state_preserves_machine_and_cursor() {
    let mut chip = sound_board(Board::Agallet);
    chip.command(0x30);
    let before = snapshot(&chip);
    let mut bad = before.clone();
    // Includes a malformed bank, pending flag, clock accumulator, FIFO size,
    // CPU state, RAM, sample predictor and checksum.
    for i in [5, 6, 17, 18, 39, 1024, before.len() - 5, before.len() - 1] {
        bad[i] ^= 0xff;
        let mut cursor = bad.as_slice();
        assert!(chip.load(&mut cursor).is_err());
        assert_eq!(cursor.len(), before.len());
        assert_eq!(snapshot(&chip), before);
        bad[i] ^= 0xff;
    }
    let mut other = sound_board(Board::Metmqstr);
    assert!(other.load(&mut &before[..]).is_err());
    for n in [0, 4, 45, 8192, before.len() - 1] {
        assert!(chip.load(&mut &before[..n]).is_err());
    }
}

#[test]
fn takumi_ymz_on_write_only_low_lane() {
    for board in [Board::Korokoro, Board::Crusherm] {
        let mut chip = audio(board, vec![0x40; 4]);
        for (r, v) in [
            (0xff, 0x90),
            (0xfe, 1),
            (0x63, 4),
            (0, 255),
            (2, 255),
            (3, 8),
            (1, 0xc0),
        ] {
            chip.write(0x240001, r);
            chip.write(0x240003, v);
        }
        assert_eq!(playback(&mut chip, 5)[2], 16320);
        assert!(chip.irq());
        assert_eq!(chip.read(0x240003), 0xff);
        assert!(chip.irq());
    }
}

#[test]
fn direct_oki_boards_use_flat_rom_and_chip_specific_clocks() {
    for board in [
        Board::Cellage,
        Board::Jumbogod,
        Board::Tekkencw,
        Board::Tekkenbs,
        Board::Tjumpman,
        Board::Pacslot,
        Board::Paccarn,
        Board::Paceight,
    ] {
        let mut roms = LoadedRomSet::default();
        let mut data = vec![0; 0x40000];
        // One 32-byte phrase in the last quarter of the chip.
        data[..6].copy_from_slice(&[3, 0, 0, 3, 0, 31]);
        data[0x30000] = 0x77;
        roms.regions.insert("oki1".into(), data.clone());
        roms.regions.insert("oki2".into(), data);
        let mut chip = Audio::new(board, &mut roms);
        for addr in [0x800001, 0x900001] {
            chip.write(addr, 0x80);
            chip.write(addr, 0x10);
        }
        assert_eq!(chip.read(0x800001), 0xf1);
        assert_eq!(
            chip.read(0x900001),
            if matches!(board, Board::Cellage | Board::Jumbogod) {
                0xf1
            } else {
                0xff
            }
        );
        let samples = if matches!(board, Board::Tekkencw | Board::Tekkenbs | Board::Tjumpman) {
            406
        } else {
            385
        };
        assert!(playback(&mut chip, samples - 1).iter().any(|&v| v > 0));
        assert_eq!(chip.read(0x800001), 0xf1);
        chip.sample();
        assert_eq!(chip.read(0x800001), 0xf0);
    }
}

#[test]
fn ppsatan_output_latch_switches_whole_oki_window() {
    let mut roms = LoadedRomSet::default();
    let mut data = vec![0; 0x80000];
    data[0x40000..0x40006].copy_from_slice(&[0, 1, 0, 0, 1, 15]);
    data[0x40100] = 0x77;
    roms.regions.insert("oki1".into(), data);
    let mut chip = Audio::new(Board::Ppsatan, &mut roms);
    for (value, expected) in [(0x7f, 0xf0), (0x80, 0xf1)] {
        chip.write(0x200000, value);
        chip.write(0x300001, 0x80);
        chip.write(0x300001, 0x10);
        assert_eq!(chip.read(0x300001), expected);
    }
    let state = snapshot(&chip);
    let expected = playback(&mut chip, 16);
    assert!(expected[5] > 0);
    chip.reset();
    // Each page exists, but the latch cannot map halves of different banks.
    let mut invalid = state.clone();
    invalid[4..6].copy_from_slice(&[0, 1]);
    assert!(chip.load(&mut &invalid[..]).is_err());
    chip.load(&mut &state[..]).unwrap();
    assert_eq!(playback(&mut chip, 16), expected);
}
