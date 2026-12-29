use super::*;
use rmame_core::{RomLoadMode, RomSetLoader};
use std::collections::HashSet;

#[test]
fn catalog_has_unique_names_and_consistent_bios_placement() {
    let mut names = HashSet::new();
    let mut boards = 0;
    for m in PGM_MACHINES {
        assert!(names.insert(m.short_name));
        assert_eq!(m.is_bios, m.short_name == "pgm");
        if let Some(parent) = m.rom_of {
            assert!(find_pgm_machine(parent).is_some());
        }
        for chip in m.roms {
            assert_eq!(chip.sha1.unwrap().len(), 40);
            if chip.region == "maincpu" {
                assert_eq!(chip.mode, RomLoadMode::Load16WordSwap);
            }
        }
        if support(m.short_name) == Some(PgmSupport::BoardBios) {
            boards += 1;
            assert!(
                m.roms
                    .iter()
                    .any(|c| c.region == "maincpu" && c.offset == 0 && c.size <= 0x80000)
            );
        }
    }
    assert_eq!(boards, 19);
    assert_eq!(support("ddpdojp"), Some(PgmSupport::Game));
    assert_eq!(
        PGM_MACHINES
            .iter()
            .filter(|m| support(m.short_name) == Some(PgmSupport::Game))
            .count(),
        21
    );
    assert_eq!(
        PGM_MACHINES
            .iter()
            .filter(|m| undumped_companion(m.short_name).is_some())
            .count(),
        20
    );
    for board in PGM_MACHINES {
        let dumped = board.roms.iter().any(|chip| chip.region == "prot");
        let missing = undumped_companion(board.short_name).is_some();
        assert!(!(missing && dumped));
        // The simulated companion chip makes these boards complete.
        assert!(!missing || support(board.short_name) == Some(PgmSupport::Game));
        assert_eq!(
            missing || dumped,
            !board.is_bios && board.short_name != "ddpdojp"
        );
    }
    assert_eq!(names.len(), 43);
    assert_eq!(support("ket"), Some(PgmSupport::Game));
    assert_eq!(support("espgal"), Some(PgmSupport::Game));
    // The bootlegs replace the chip with a different, dumped one.
    assert_eq!(support("ketbl"), Some(PgmSupport::AuditOnly));
    assert_eq!(support("espgalbl"), Some(PgmSupport::AuditOnly));
    assert_eq!(support("PGM"), Some(PgmSupport::SystemBios));
    assert!(support("bad").is_none());
}

use rmame_core::{ArcadeInput, LoadedRomSet, Machine, crc32_ieee};
use rmame_m68k::Bus68k;
use rmame_z80::BusZ80;

/// A bare board with the given words of program and the usual vectors.
fn board(program: &[(usize, &[u16])]) -> PgmMachine {
    let mut code = vec![0; 0x400];
    let mut put = |i: usize, w: &[u16]| {
        for (n, word) in w.iter().enumerate() {
            code[i + n * 2..i + n * 2 + 2].copy_from_slice(&word.to_be_bytes());
        }
    };
    put(0, &[0x0082, 0, 0, 0x100]);
    put((24 + 4) * 4, &[0, 0x180]);
    put((24 + 6) * 4, &[0, 0x190]);
    // Count each accepted interrupt in its own word.
    put(0x180, &[0x5279, 0x0080, 0x1000, 0x4e73]);
    put(0x190, &[0x5279, 0x0080, 0x1002, 0x4e73]);
    for (at, words) in program {
        put(*at, words);
    }
    let mut roms = LoadedRomSet::default();
    roms.regions.insert("maincpu".into(), code);
    PgmMachine::new(find_pgm_machine("pgm").unwrap(), roms)
}

fn diagnostic() -> PgmMachine {
    // Sleep between interrupts.
    board(&[(0x100, &[0x4e72, 0x2000, 0x60fa])])
}

#[test]
fn irq_acknowledgement_clears_only_the_accepted_level() {
    let mut m = diagnostic();
    for _ in 0..3 {
        m.run_frame(&ArcadeInput::default());
    }
    assert_eq!(m.bus.read_u16(0x801000), 3);
    assert_eq!(m.bus.read_u16(0x801002), 2);
    assert_eq!(m.bus.current_ipl(), Some(6));
    m.bus.irq |= 0x10;
    m.bus.acknowledge_interrupt(6);
    assert_eq!(m.bus.current_ipl(), Some(4));
    assert_eq!(m.cpu.total_cycles, 3 * 337920 + m.overrun as u64);
}

#[test]
fn interrupts_follow_the_timing_of_the_68000() {
    // A busy processor: one DIVU after another, each calculating to its end.
    let mut m = board(&[
        (0x200, &[0x46fc, 0x2000, 0x7201]),
        (0x206, &[0x80c1; 32]),
        (0x246, &[0x60be]),
        (0x100, &[0x4ef8, 0x0200]),
    ]);
    let mut late = 0;
    for _ in 0..20 {
        m.run_frame(&ArcadeInput::default());
        // The request of line 224 came while this instruction calculated, so
        // the next one runs before the handler.
        let interrupted = m.cpu.pc;
        let level = m.bus.current_ipl();
        assert_eq!(level, Some(6));
        let mut next = m.clone();
        next.cpu.step(&mut next.bus);
        if next.cpu.pc == 0x190 {
            continue;
        }
        late += 1;
        assert_ne!(next.cpu.pc, interrupted);
        let phase = next.cpu.total_cycles % 10;
        let clocks = next.cpu.step(&mut next.bus);
        assert_eq!(next.cpu.pc, 0x190);
        // The acknowledge cycle waits for the E clock.
        let wait = if phase < 7 { 10 - phase } else { 20 - phase };
        assert_eq!(u64::from(clocks), 45 + wait);
    }
    assert!(late > 15, "{late}");
}

#[test]
fn data_lanes_mirrors_and_battery_ram_survive_reset() {
    let mut m = diagnostic();
    let b = &mut m.bus;
    b.write_u16(0x812342, 0xabc0);
    b.write_u8(0x8f2343, 0x55);
    assert_eq!(b.read_u16(0x812342), 0xab55);
    b.write_u16(0x900006, 0x6789);
    b.write_u8(0x903006, 0xff);
    assert_eq!(b.read_u16(0x9f9006), 0xff89);
    b.write_u16(0x904000, 3);
    b.write_u16(0x907000, 4);
    assert_eq!(b.read_u16(0x906000), 3);
    assert_eq!(b.read_u16(0x905000), 0);
    assert_eq!(b.read_u16(0x90f000), 4);
    b.write_u16(0xc10000, 0x1267);
    b.write_u8(0xc10001, 0x43);
    assert_eq!(b.sound.bus.read_mem(0), 0x12);
    assert_eq!(b.sound.bus.read_mem(1), 0x43);
    m.reset();
    assert_eq!(m.bus.read_u16(0x812342), 0xab55);
}

#[test]
fn four_player_active_low_switches_and_coin_meter_edges() {
    let mut b = diagnostic().bus;
    let mut pad = ArcadeInput::default();
    pad.p1.start = true;
    pad.p2.up = true;
    pad.p3.buttons[0] = true;
    pad.p4.right = true;
    pad.p4.buttons[3] = true;
    pad.p4.coin = true;
    pad.test = true;
    pad.service = true;
    pad.dip_switches[0] = 8;
    b.input(&pad, "pgm");
    assert_eq!(b.read_u16(0xc08000), 0xfdfe);
    assert_eq!(b.read_u16(0xc08002), 0xefdf);
    assert_eq!(b.read_u16(0xc08004), !0x838);
    assert_eq!(b.read_u16(0xc08006), 0xf6);
    for n in [5, 5, 4, 7] {
        b.write_u16(0xc08006, n);
    }
    assert_eq!(b.meters, [2, 1, 1, 0]);
}

#[test]
fn uploaded_z80_program_runs_only_after_release_and_handles_nmi() {
    let mut b = diagnostic().bus;
    // HALT, then mirror the command latch to the reply latch on NMI.
    b.write_u8(0xc10000, 0x76);
    let handler = [0x01, 0, 0x82, 0xed, 0x78, 0x06, 0x84, 0xed, 0x79, 0x76];
    for (i, &byte) in handler.iter().enumerate() {
        b.write_u8(0xc10066 + i as u32, byte);
    }
    b.sound.advance(160);
    assert_eq!(b.sound.cpu.total_cycles, 0);
    b.write_u16(0xc00008, 0x5050);
    b.sound.advance(160);
    assert!(b.sound.cpu.halted);
    b.write_u8(0xc00002, 0x66);
    assert!(!b.sound.cpu.nmi_pending);
    b.write_u8(0xc00003, 0x4c);
    b.sound.advance(160);
    assert_eq!(b.read_u8(0xc00005), 0x4c);
    b.write_u16(0xc00008, 0xa659);
    let t = b.sound.cpu.total_cycles;
    b.sound.advance(160);
    assert_eq!(b.sound.cpu.total_cycles, t);
}

#[test]
fn atomic_state_replay_includes_pixels_serial_bits_and_queued_sound() {
    let mut m = diagnostic();
    m.bus.write_u16(0xa007fe, 0x7fff);
    m.bus.write_u8(0xc00007, 1);
    m.run_frame(&ArcadeInput::default());
    let snapshot = m.save_state().unwrap();
    for _ in 0..2 {
        m.run_frame(&ArcadeInput::default());
    }
    let expected = m.save_state().unwrap();
    for len in [0, 2, 17, 255, snapshot.len() - 1] {
        assert!(m.load_state(&snapshot[..len]).is_err());
    }
    let mut bad = snapshot.clone();
    bad[600] ^= 8;
    assert!(m.load_state(&bad).is_err());
    assert_eq!(m.save_state().unwrap(), expected);
    let mut next = diagnostic();
    next.load_state(&snapshot).unwrap();
    assert_eq!(next.save_state().unwrap(), snapshot);
    for _ in 0..2 {
        next.run_frame(&ArcadeInput::default());
    }
    assert_eq!(next.save_state().unwrap(), expected);
    let mut samples = Vec::new();
    next.take_audio_samples(&mut samples);
    assert_eq!(samples.len(), (3 * 101376 / 125) * 2);
}

#[test]
fn older_states_load_without_the_later_sound_words() {
    let mut m = diagnostic();
    m.run_frame(&ArcadeInput::default());
    m.bus.ahead = 0;
    let current = m.save_state().unwrap();
    // Versions 4 and 5 each added one word ahead of the picture and the
    // queued audio: the sound side's lead, then its pending port access.
    let tail = m.pixels.len() + m.bus.sound.pcm.len() * 2 + 4;
    let end = current.len() - tail;
    for version in [3, 4] {
        let mut old = current[..current.len() - 4].to_vec();
        old.drain(end - 4 * (5 - version)..end);
        old[3] = version as u8;
        old.extend(crc32_ieee(&old).to_le_bytes());
        let mut next = diagnostic();
        next.bus.ahead = 9;
        next.bus.sound.port = 8;
        next.load_state(&old).unwrap();
        assert_eq!(next.save_state().unwrap(), current, "version {version}");
    }
}

#[test]
fn a_sound_access_happens_on_its_own_clock() {
    // The fetch counted first is the last one of the instruction, so an access
    // counted at clock 20 happens at 16, which is eight pixels into the slice.
    for (counted, pixels) in [(4, 0), (8, 2), (20, 8)] {
        let mut b = diagnostic().bus;
        b.cycle = counted;
        b.write_u16(0xc10000, 0x1234);
        assert_eq!((b.ahead, b.cycle), (pixels, counted + 4));
    }
}

#[test]
fn program_window_is_a_stop_boundary() {
    let mut m = diagnostic();
    m.cpu.pc = 0x100000;
    m.run_frame(&ArcadeInput::default());
    assert!(m.at_game_handoff());
    assert_eq!(m.cpu.total_cycles, u64::from(rmame_m68k::RESET_CYCLES));
    assert_eq!(m.cpu.pc, 0x100000);
    m.reset();
    assert!(!m.at_game_handoff());
}

fn local_loader() -> RomSetLoader {
    RomSetLoader::from_rompath_str(&std::env::var("RMAME_ROMPATH").unwrap())
}

#[test]
#[ignore = "requires local PGM sets in RMAME_ROMPATH"]
fn verify_local_catalog() {
    let loader = local_loader();
    let mut stopped = 0;
    for m in PGM_MACHINES {
        let loaded = loader.load_verified(m).unwrap();
        let mode = support(m.short_name).unwrap();
        if mode != PgmSupport::AuditOnly {
            let mut board = PgmMachine::new(m, loaded);
            if mode != PgmSupport::Game {
                assert_eq!(
                    (board.cpu.a[7], board.cpu.pc),
                    (0x820000, 0x4d0),
                    "{}",
                    m.short_name
                );
            }
            for _ in 0..12 {
                board.run_frame(&ArcadeInput::default());
                if board.at_game_handoff() {
                    break;
                }
            }
            if board.at_game_handoff() {
                assert_eq!(mode, PgmSupport::BoardBios, "{}", m.short_name);
                stopped += 1;
            }
            eprintln!(
                "{} BIOS frames={} handoff={}",
                m.short_name,
                board.frame,
                board.at_game_handoff()
            );
        }
        eprintln!("verified {} chips={} {mode:?}", m.short_name, m.roms.len());
    }
    assert_eq!(stopped, 18);
}

#[test]
#[ignore = "requires the local pgm V2 system BIOS in RMAME_ROMPATH"]
fn original_bios_animates_and_restores_the_running_sound_cpu() {
    let mut m = instantiate_pgm_machine("pgm", &local_loader()).unwrap();
    let input = ArcadeInput::default();
    let mut pcm = Vec::new();
    let mut frames = 0;
    let mut peak = 0;
    for n in 1..=720 {
        m.run_frame(&input);
        pcm.clear();
        m.take_audio_samples(&mut pcm);
        frames += pcm.len() / 2;
        peak = pcm.iter().fold(peak, |v, s| v.max(s.unsigned_abs()));
        // Independent cold-boot samples from MAME 0.289, before the RTC display.
        if let Some(expected) = match n {
            40 => Some(0x61dc8ca0),
            180 => Some(0x4e30044d),
            480 => Some(0xdc4ec173),
            _ => None,
        } {
            assert_eq!(crc32_ieee(m.framebuffer_rgba()), expected, "frame {n}");
        }
        if n == 180 {
            let snapshot = m.save_state().unwrap();
            let mut replay = instantiate_pgm_machine("pgm", &local_loader()).unwrap();
            replay.load_state(&snapshot).unwrap();
            let mut reference = m.clone();
            for _ in 0..24 {
                reference.run_frame(&input);
                replay.run_frame(&input);
            }
            assert_eq!(
                reference.save_state().unwrap(),
                replay.save_state().unwrap()
            );
        }
    }
    assert!(m.bus.sound.running && m.bus.sound.cpu.total_cycles > 0);
    assert_eq!(frames, 720 * 101376 / 125);
    assert!(peak > 0);
    eprintln!("{} samples={frames} peak={peak}", m.debug_summary());
    m.reset();
    let test = ArcadeInput {
        test: true,
        ..Default::default()
    };
    for _ in 0..60 {
        m.run_frame(&test);
    }
    let menu = m.framebuffer_rgba().to_vec();
    let mut down = ArcadeInput::default();
    down.p1.down = true;
    for _ in 0..6 {
        m.run_frame(&down);
    }
    assert!(m.framebuffer_rgba()[..448 * 175 * 4] != menu[..448 * 175 * 4]);
}

// Coin and confirm through the various boot and version screens. The two
// runs differ only in player controls after the specified input frame.
pub(crate) fn joystick(n: u32, split: u32, released: bool) -> ArcadeInput {
    let mut input = ArcadeInput::default();
    if released && n > split {
        return input;
    }
    let p = &mut input.p1;
    let first_shot = if split == 3300 {
        p.coin = (500..1260).contains(&n) && n % 116 < 6;
        p.start = (2200..3020).contains(&n) && n % 70 < 6;
        720
    } else {
        p.coin = (360..815).contains(&n) && n % 96 < 6;
        p.start = (850..1520).contains(&n) && n % 81 < 6;
        430
    };
    if !p.coin && !p.start && n >= first_shot {
        p.buttons[0] = n % 32 < 25;
        if n >= split - 100 {
            p.right = n % 210 < 75;
            p.left = (105..180).contains(&(n % 210));
        }
    }
    input
}

#[test]
#[ignore = "requires the ddpdojp location test in RMAME_ROMPATH"]
fn daioujou_location_test_enters_gameplay_and_replays_a_stage() {
    let mut game = instantiate_pgm_machine("ddpdojp", &local_loader()).unwrap();
    let mut pcm = Vec::new();
    for n in 1..=1601 {
        game.run_frame(&joystick(n - 1, 1600, false));
        pcm.clear();
        game.take_audio_samples(&mut pcm);
        // Cold boot with the same switch polling as MAME 0.289. Images
        // are upright 224 x 448 RGBA, including the opaque alpha channel.
        if let Some(expected) = match n {
            480 => Some(0xdfb89133),
            1080 => Some(0x9cf86ed0),
            1560 => Some(0x29dbf907),
            _ => None,
        } {
            assert_eq!(crc32_ieee(game.framebuffer_rgba()), expected, "frame {n}");
        }
    }
    assert!(!game.at_game_handoff());
    assert!(game.bus.sound.running);
    assert_eq!(game.bus.meters, [5, 0, 0, 0]);
    let saved = game.save_state().unwrap();
    let mut run = |released| {
        game.load_state(&saved).unwrap();
        let mut samples = Vec::new();
        let mut frames = Vec::new();
        for n in 1602..=2400 {
            game.run_frame(&joystick(n - 1, 1600, released));
            game.take_audio_samples(&mut samples);
            if n % 30 == 0 {
                frames.push(crc32_ieee(game.framebuffer_rgba()));
            }
        }
        assert!(samples.iter().any(|s| s.unsigned_abs() > 1024));
        assert!(frames.windows(2).all(|f| f[0] != f[1]));
        (frames, samples, game.save_state().unwrap())
    };
    let active = run(false);
    let idle = run(true);
    assert_eq!(
        [active.0[2], active.0[10], active.0[26]],
        [0xfed5e0d9, 0xd48be1aa, 0xf50d93dd]
    );
    assert!(active.0.iter().zip(&idle.0).all(|(a, b)| a != b));
    assert_ne!(active.1, idle.1);
    let replay = run(false);
    assert!(active.0 == replay.0 && active.1 == replay.1 && active.2 == replay.2);
}

#[test]
#[ignore = "requires the ddpdojp location test in RMAME_ROMPATH"]
fn daioujou_one_credit_and_separate_shot_bomb_rapid_and_movement() {
    let mut game = instantiate_pgm_machine("ddpdojp", &local_loader()).unwrap();
    let mut pcm = Vec::new();
    for n in 1..=1600 {
        let mut input = ArcadeInput::default();
        input.p1.coin = (480..486).contains(&n);
        input.p1.start = (560..566).contains(&n);
        input.p1.buttons[0] = (676..1170).contains(&n) && n % 48 < 6;
        game.run_frame(&input);
        pcm.clear();
        game.take_audio_samples(&mut pcm);
    }
    assert_eq!(game.bus.meters, [1, 0, 0, 0]);

    // Start every branch from the same wave of tanks. The first three
    // switches must produce distinct video and sound, and steering alone
    // must change the image even without firing.
    let mut images = HashSet::new();
    let mut sounds = HashSet::new();
    for control in 0..5 {
        let mut branch = game.clone();
        let mut input = ArcadeInput::default();
        let mut sound = Vec::new();
        if control < 3 {
            input.p1.buttons[control] = true;
        }
        for n in 0..90 {
            input.p1.right = control == 4 && n < 45;
            branch.run_frame(&input);
            branch.take_audio_samples(&mut sound);
        }
        assert!(images.insert(crc32_ieee(branch.framebuffer_rgba())));
        assert_eq!(sound.len(), 72991 * 2);
        if control < 4 {
            assert!(sounds.insert(sound));
        }
    }
}

/// One coin and one start, then confirm the default choices until Stage 1.
pub(crate) fn one_credit(frame: u32) -> ArcadeInput {
    let mut input = ArcadeInput::default();
    let p = &mut input.p1;
    p.coin = (480..486).contains(&frame);
    p.start = (640..646).contains(&frame);
    p.buttons[0] = (720..1100).contains(&frame) && (frame - 720) % 46 < 6;
    input
}

/// First frame of play in the one-credit script, and of the longer run below.
pub(crate) const PLAY_FROM: u32 = 1300;

/// Fight through whole stages: sweep, hold and tap the shot, and use every
/// other button of the panel in turn. The ship is kept alive by [Shield].
pub(crate) fn stages(name: &str, frame: u32) -> ArcadeInput {
    let mut input = one_credit(frame);
    let Some(t) = frame.checked_sub(PLAY_FROM) else {
        return input;
    };
    let p = &mut input.p1;
    let fire = t % 240 < 200 || t % 8 < 4;
    let rapid = t / 240 % 4 == 3;
    p.buttons[0] = fire && !rapid;
    let sweep = t % 192;
    p.right = sweep < 48;
    p.left = (96..144).contains(&sweep);
    p.up = (600..640).contains(&(t % 1200));
    p.down = (900..960).contains(&(t % 1200));
    let special = t % 1500;
    // The bomb of Ketsui. Espgaluda transforms and changes back.
    p.buttons[1] = (700..706).contains(&special);
    if name == "espgal" {
        p.buttons[1] |= (1000..1006).contains(&special);
        p.buttons[2] = (1200..1260).contains(&special);
        p.buttons[3] = fire && rapid;
    } else {
        p.buttons[2] = fire && rapid;
    }
    input
}

/// The invincibility timer of the first ship. Both players get the same byte
/// at the same point: right after a frame, from [PLAY_FROM] on.
pub(crate) struct Shield {
    pub address: u32,
    pub value: u8,
    /// Leave the byte alone when it is already at least this large.
    pub below: u16,
}

impl Shield {
    pub fn for_set(name: &str) -> Option<Self> {
        let (address, value, below) = match name {
            "ket" => (0x80fedc, 3, 256),
            "espgal" => (0x80eecf, 2, 2),
            _ => return None,
        };
        Some(Self {
            address,
            value,
            below,
        })
    }

    pub fn hold(&self, m: &mut PgmMachine) {
        // Write the RAM itself. A bus access would take up CPU time.
        let word = &mut m.bus.work[(self.address as usize & 0x1ffff) >> 1];
        let shift = if self.address & 1 == 0 { 8 } else { 0 };
        if *word >> shift & 0xff < self.below {
            *word = *word & !(0xff << shift) | u16::from(self.value) << shift;
        }
    }
}

/// Play into Stage 1, save, and restore the save into a new machine for each
/// control. The image checksums are from MAME 0.289 with the same switches:
/// credit, selection and stage, then an early and a late frame per control.
/// Controls 0 to 3 are the buttons, 4 is Right, and none is the idle run.
fn stage_one(name: &str, opening: [u32; 3], controls: &[(Option<usize>, u32, [u32; 2])]) {
    let loader = local_loader();
    let mut game = instantiate_pgm_machine(name, &loader).unwrap();
    let mut pcm = Vec::new();
    for n in 1..=1300 {
        game.run_frame(&one_credit(n - 1));
        pcm.clear();
        game.take_audio_samples(&mut pcm);
        if let Some(i) = [530, 690, 1300].iter().position(|&check| check == n) {
            assert_eq!(
                crc32_ieee(game.framebuffer_rgba()),
                opening[i],
                "{name} {n}"
            );
        }
    }
    assert!(!game.at_game_handoff());
    assert_eq!(game.bus.meters, [1, 0, 0, 0]);
    let saved = game.save_state().unwrap();
    let play = |m: &mut PgmMachine, control: Option<usize>, held: u32| {
        let mut sound = Vec::new();
        let mut early = 0;
        for n in 1301..=1800 {
            let mut input = ArcadeInput::default();
            if let Some(control) = control
                && n - 1301 < held
            {
                match control {
                    4 => input.p1.right = true,
                    button => input.p1.buttons[button] = true,
                }
            }
            m.run_frame(&input);
            m.take_audio_samples(&mut sound);
            if n == 1330 {
                early = crc32_ieee(m.framebuffer_rgba());
            }
        }
        ([early, crc32_ieee(m.framebuffer_rgba())], sound)
    };
    let mut sounds = HashSet::new();
    for &(control, held, images) in controls {
        let mut branch = instantiate_pgm_machine(name, &loader).unwrap();
        branch.load_state(&saved).unwrap();
        let (got, sound) = play(&mut branch, control, held);
        assert_eq!(got, images, "{name} {control:?}");
        assert!(sound.iter().any(|s| s.unsigned_abs() > 1024));
        // Steering is silent. Every button must change the sound.
        assert!(sounds.insert(sound.clone()) || control == Some(4));
        if control == Some(0) {
            // The machine that was never saved must reach the same state.
            assert!(play(&mut game, control, held) == (got, sound));
            assert!(game.save_state().unwrap() == branch.save_state().unwrap());
        }
    }
}

#[test]
#[ignore = "requires the original Ketsui in RMAME_ROMPATH"]
fn ketsui_plays_stage_one_and_restores_saves() {
    stage_one(
        "ket",
        [0xb1fa5d42, 0xf2896189, 0x8e6d4b36],
        &[
            (None, 0, [0x0956ffb2, 0xb2b5ec59]),
            (Some(0), 500, [0x6a888243, 0x5f56c3fa]),
            (Some(1), 7, [0x5bb22a65, 0x7e83a300]),
            (Some(2), 500, [0xf12e6424, 0xa6726852]),
            (Some(4), 30, [0xd78cf61f, 0xd89c30f4]),
        ],
    );
}

#[test]
#[ignore = "requires the original Espgaluda in RMAME_ROMPATH"]
fn espgaluda_plays_stage_one_and_restores_saves() {
    stage_one(
        "espgal",
        [0xdf49f313, 0x4d38e235, 0x478a36fa],
        &[
            (None, 0, [0xa1ab7ef2, 0x111e2c2a]),
            (Some(0), 500, [0x92e04686, 0xaa919527]),
            (Some(1), 7, [0x66a253b0, 0xe81f2887]),
            (Some(2), 500, [0xca7a4285, 0xd1a9288b]),
            (Some(3), 60, [0x4d538713, 0x111e2c2a]),
            (Some(4), 30, [0x929b7afe, 0xc928e9a1]),
        ],
    );
}

/// Images of the run in [stages], equal in MAME 0.289 with the same switches
/// and the same invincibility byte. The comparison in `reference` checks the
/// checksums against MAME itself, as far as RMAME_PGM_FRAMES lets it run.
pub(crate) fn checkpoints(name: &str) -> &'static [(u32, u32)] {
    match name {
        "ket" => &[
            (3000, 0x0a14ea3d),
            // The game finishes the list of sprites for this picture a few
            // clocks before the blanking interval, which hides or shows it.
            (6781, 0x59bf9067),
            (8000, 0x7051c66a),  // the boss of Stage 1
            (10500, 0x70c4c103), // the same
            (11700, 0x033a20a9), // the results
            (13000, 0x42653c71), // Stage 2
            (15000, 0xb737fed8), // its mid-boss
            (22000, 0xfa9e498f), // its boss
            (25000, 0x09481ecb), // the same
            (26000, 0xe2c03630), // the results
        ],
        "espgal" => &[
            (3000, 0x31f70ef9),
            (7500, 0x8bbab4fa),  // the boss of Stage 1
            (9500, 0xfdfad6b2),  // the same
            (10600, 0x016eb37e), // the results
            (12000, 0xf1369db3), // Stage 2
            (15000, 0x66caf5aa),
            (21000, 0x87a7404a), // its boss
            (23500, 0x59848371), // the same
            (24500, 0x2d5bb4f5), // the results
            (26000, 0xa6dc992e), // Stage 3
        ],
        _ => &[],
    }
}

/// Play two whole stages with their bosses. Save during the first boss and
/// go on in a new machine.
fn whole_stages(name: &str) {
    let loader = local_loader();
    let shield = Shield::for_set(name).unwrap();
    let mut game = instantiate_pgm_machine(name, &loader).unwrap();
    let mut pcm = Vec::new();
    let mut wrong = Vec::new();
    for n in 1..=26000 {
        if n > PLAY_FROM {
            shield.hold(&mut game);
        }
        game.run_frame(&stages(name, n - 1));
        pcm.clear();
        game.take_audio_samples(&mut pcm);
        if let Some(&(_, crc)) = checkpoints(name).iter().find(|c| c.0 == n) {
            let image = crc32_ieee(game.framebuffer_rgba());
            if image != crc {
                wrong.push(format!("({n}, 0x{image:08x})"));
            }
        }
        if n == 8100 {
            let saved = game.save_state().unwrap();
            game = instantiate_pgm_machine(name, &loader).unwrap();
            game.load_state(&saved).unwrap();
        }
    }
    assert!(wrong.is_empty(), "{name}: {}", wrong.join(", "));
}

#[test]
#[ignore = "requires the original Ketsui in RMAME_ROMPATH"]
fn ketsui_plays_two_whole_stages() {
    whole_stages("ket");
}

#[test]
#[ignore = "requires the original Espgaluda in RMAME_ROMPATH"]
fn espgaluda_plays_two_whole_stages() {
    whole_stages("espgal");
}
