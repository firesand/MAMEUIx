//! Opt in with RMAME_ROMPATH set to a semicolon-separated ROM/BIOS path.
//! RMAME_EVIDENCE optionally records the compared frames as PNGs.
use rmame_core::{ArcadeInput, Machine, RomSetLoader, crc32_ieee, save_rgba_png};
use rmame_neogeo::{NeoGeoMachine, instantiate_neogeo_machine};
use std::path::PathBuf;

fn capture(m: &NeoGeoMachine, label: &str) {
    if let Some(dir) = std::env::var_os("RMAME_EVIDENCE") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}-{label}.png", m.metadata().short_name));
        save_rgba_png(&path, 320, 224, m.framebuffer_rgba()).unwrap();
    }
}

fn play(game: &str) {
    let paths = std::env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH");
    let loader = RomSetLoader::from_rompath_str(&paths);
    let mut m = instantiate_neogeo_machine(game, &loader).unwrap();
    let mut sound = Vec::new();
    let mut samples = 0;
    // Some titles take a watchdog reset during their power-on test.
    let warmup = match game {
        "kof97" | "mslug2" | "kof98" | "fatfury2" | "kof2000" | "samsho5" => 340,
        _ => 0,
    };
    for _ in 0..warmup {
        m.run_frame(&ArcadeInput::default());
        sound.clear();
        m.take_audio_samples(&mut sound);
        samples += sound.len() / 2;
    }
    for frame in 1..=2100 {
        // At the credit prompt branch to a hands-off run for comparison.
        if frame == 900 {
            let saved = m.save_state().unwrap();
            let mut idle = m.clone();
            for _ in 900..=1050 {
                idle.run_frame(&ArcadeInput::default());
            }
            for n in 900..=1050 {
                m.run_frame(&script(game, n));
            }
            assert!(
                idle.framebuffer_rgba() != m.framebuffer_rgba(),
                "{game} ignored coin and start"
            );
            m.load_state(&saved).unwrap();
        }
        m.run_frame(&script(game, frame));
        sound.clear();
        m.take_audio_samples(&mut sound);
        samples += sound.len() / 2;
        assert_eq!(
            samples,
            (frame + warmup) * 101376 / 125,
            "{game} sample clock"
        );
        if frame == 952 {
            capture(&m, "credit");
        }
    }
    capture(&m, "gameplay");
    let save = m.save_state().unwrap();
    let replay = |m: &mut NeoGeoMachine, active: bool, capture_frame: bool| {
        let mut crcs = Vec::new();
        let mut pcm = Vec::new();
        // Samurai Shodown II can be in a sustained attack at the split.
        // Keep running through recovery before comparing its two inputs.
        let last = if game == "samsho2" { 2580 } else { 2281 };
        for frame in 2101..=last {
            let mut input = ArcadeInput::default();
            input.p1.right = active;
            input.p1.buttons[button(game, frame)] = active && frame % 18 < 6;
            m.run_frame(&input);
            m.take_audio_samples(&mut pcm);
            crcs.push(crc32_ieee(m.framebuffer_rgba()));
            if capture_frame && frame == last - 41 {
                capture(m, if active { "right-fire" } else { "neutral" });
            }
        }
        (crcs, pcm, m.save_state().unwrap())
    };
    let (neutral, audio, state) = replay(&mut m, false, true);
    m.load_state(&save).unwrap();
    let (repeat, pcm, restored) = replay(&mut m, false, false);
    assert_eq!(repeat, neutral, "{game} replay video mismatch");
    assert!(pcm == audio, "{game} replay sound mismatch");
    assert!(state == restored, "{game} replay machine state mismatch");
    m.load_state(&save).unwrap();
    let (active, action_pcm, _) = replay(&mut m, true, true);
    let changes = active.iter().zip(&neutral).filter(|(a, b)| a != b).count();
    let peak = action_pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
    println!(
        "{game} boot+gameplay samples={samples}, replay={} frames, changed={changes}, action peak={peak}",
        neutral.len()
    );
    assert!(peak > 0, "{game} silent gameplay");
    assert!(changes > 0, "{game} ignored action inputs");
}

/// A alone gets nowhere once these ask in which order the team fights.
fn button(game: &str, frame: usize) -> usize {
    match game {
        "kof99" | "kf2k3pl" | "kof10th" => frame / 18 % 4,
        _ => 0,
    }
}

fn script(game: &str, frame: usize) -> ArcadeInput {
    let mut input = ArcadeInput::default();
    input.p1.coin = (900..906).contains(&frame);
    // One title takes its time before it listens to Start.
    let start = if game == "kof10th" { 1360 } else { 965 };
    input.p1.start = (start..start + 6).contains(&frame);
    input.p1.right = (1600..=1750).contains(&frame);
    input.p1.buttons[button(game, frame)] = frame >= 1030 && frame % 18 < 6;
    input
}

macro_rules! mvs_cases {
    ($($game:ident),*) => {$(
        #[test]
        #[ignore = "requires local ROMs and MVS BIOS via RMAME_ROMPATH"]
        fn $game() { play(stringify!($game)) }
    )*};
}
mvs_cases!(
    mslug, mslug2, samsho, samsho2, samsho4, samsho4k, nam1975, bstars, kof97,
    // One for each kind of cartridge hardware.
    mslugx, kof98, fatfury2, kof99, garou, mslug3, kof2000, zupapa, kof2001, mslug4, matrim,
    samsho5, mslug5, svc, kof2003, kf2k3bl, kf2k3pl, cthd2003, ms5plus, kof10th
);

#[test]
#[ignore = "requires local ROMs and MVS BIOS via RMAME_ROMPATH"]
fn dragonsh_development_fight() {
    let paths = std::env::var("RMAME_ROMPATH").unwrap();
    let mut machine =
        instantiate_neogeo_machine("dragonsh", &RomSetLoader::from_rompath_str(&paths)).unwrap();
    let mut samples = Vec::new();
    let advance = |m: &mut NeoGeoMachine, frame: usize, controls: bool, samples: &mut Vec<i16>| {
        // The development menu boots directly with TOOL/GAME selected.
        let mut p = ArcadeInput::default();
        p.p1.down = (1251..1256).contains(&frame) || (1271..1276).contains(&frame);
        p.p1.buttons[0] = (1291..1296).contains(&frame) || frame > 1630 && frame % 40 < 5;
        p.p2.buttons[0] = frame > 1640 && frame % 40 < 5;
        p.p1.right = controls && frame >= 2100 && frame % 96 < 65;
        p.p2.left = controls && frame >= 2100 && frame % 96 < 45;
        m.run_frame(&p);
        samples.clear();
        m.take_audio_samples(samples);
        // There is no audio CPU image or working sample SRAM on this set.
        assert!(!samples.is_empty() && samples.iter().all(|v| *v == 0));
    };
    for frame in 1..=2099 {
        advance(&mut machine, frame, true, &mut samples);
        match frame {
            1200 => assert!(machine.debug_summary().contains("TOOL/GAME")),
            1600 => capture(&machine, "select"),
            2000 => capture(&machine, "fight"),
            _ => {}
        }
    }
    let before = machine.save_state().unwrap();
    let mut run = |m: &mut NeoGeoMachine, active: bool| {
        let mut frames = Vec::new();
        for frame in 2100..=2800 {
            advance(m, frame, active, &mut samples);
            if frame % 50 == 0 {
                frames.push(crc32_ieee(m.framebuffer_rgba()));
            }
        }
        frames
    };
    let expected = run(&mut machine, true);
    machine.load_state(&before).unwrap();
    assert_ne!(run(&mut machine, false), expected);
    machine.load_state(&before).unwrap();
    assert_eq!(run(&mut machine, true), expected);
}

#[test]
#[ignore = "requires local MVS BIOS via RMAME_ROMPATH"]
fn empty_mvs_slot_shows_grid() {
    let paths = std::env::var("RMAME_ROMPATH").unwrap();
    let mut m =
        instantiate_neogeo_machine("neogeo", &RomSetLoader::from_rompath_str(&paths)).unwrap();
    let mut samples = Vec::new();
    for _ in 0..1200 {
        m.run_frame(&ArcadeInput::default());
        samples.clear();
        m.take_audio_samples(&mut samples);
    }
    capture(&m, "grid");
    let image = m.framebuffer_rgba();
    // The outer grid is blue and the interior grid is white.
    assert_eq!(&image[(16 * 320 + 16) * 4..][..3], &[0, 0, 233]);
    assert_eq!(&image[(32 * 320 + 32) * 4..][..3], &[233; 3]);
    assert_eq!(&image[(20 * 320 + 20) * 4..][..3], &[0; 3]);
}
