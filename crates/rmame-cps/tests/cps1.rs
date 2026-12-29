//! Run with RMAME_ROMPATH set to a local, verified parent set directory:
//! cargo test -p rmame-cps --test cps1 -- --ignored --nocapture
//! Optionally set RMAME_EVIDENCE to a directory for gameplay captures.
use rmame_core::{ArcadeInput, Machine, RomSetLoader, crc32_ieee, save_rgba_png};
use rmame_cps::{CpsMachine, instantiate_cps_machine};
use std::path::PathBuf;

fn input(game: &str, frame: u32, move_right: bool) -> ArcadeInput {
    let mut input = ArcadeInput::default();
    let p = &mut input.p1;
    // Ghouls runs an extended RAM check before accepting credits.
    let (coin, starts, fire) = if game == "ghouls" {
        (1510, [1600, 1700, 1800], 1720..=2300)
    } else {
        (485, [840, 980, 1240], 1020..=2100)
    };
    p.coin = (coin..coin + 6).contains(&frame);
    p.start = starts.iter().any(|&n| (n..n + 6).contains(&frame));
    p.right = (game != "1941" && (1610..=1750).contains(&frame)) || (move_right && frame >= 2120);
    p.buttons[0] = fire.contains(&frame) && frame % 18 < 6;
    input
}

fn capture(m: &CpsMachine, label: &str) {
    if let Some(dir) = std::env::var_os("RMAME_EVIDENCE") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = m.screen_size();
        let path = dir.join(format!("{}-{label}.png", m.metadata().short_name));
        save_rgba_png(&path, w, h, m.framebuffer_rgba()).unwrap();
    }
}

fn exercise(game: &str) {
    let loader =
        RomSetLoader::from_rompath_str(&std::env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH"));
    let mut m = instantiate_cps_machine(game, &loader).unwrap();
    assert_eq!(
        m.screen_size(),
        if game == "1941" {
            (224, 384)
        } else {
            (384, 224)
        }
    );
    let mut pcm = Vec::new();
    let mut step = |m: &mut CpsMachine, input: ArcadeInput| {
        m.run_frame(&input);
        pcm.clear();
        m.take_audio_samples(&mut pcm);
    };
    let (coin, check) = if game == "ghouls" {
        (1510, 1900)
    } else {
        (485, 1200)
    };
    for _ in 1..coin {
        step(&mut m, ArcadeInput::default());
    }
    let boot = m.save_state().unwrap();
    for _ in coin..=check {
        step(&mut m, ArcadeInput::default());
    }
    let idle = crc32_ieee(m.framebuffer_rgba());
    m.load_state(&boot).unwrap();
    for frame in coin..2120 {
        step(&mut m, input(game, frame, false));
        if frame == check {
            assert_ne!(
                crc32_ieee(m.framebuffer_rgba()),
                idle,
                "{game}: coin/start did not change video"
            );
            capture(&m, "started");
        }
    }
    let gameplay = m.save_state().unwrap();
    let run = |m: &mut CpsMachine, right: bool, snapshots: bool| {
        let mut frames = Vec::new();
        let mut audio = Vec::new();
        for frame in 2120..=2300 {
            m.run_frame(&input(game, frame, right));
            m.take_audio_samples(&mut audio);
            frames.push(crc32_ieee(m.framebuffer_rgba()));
            if snapshots && [2200, 2300].contains(&frame) {
                let dir = if right { "right" } else { "neutral" };
                capture(m, &format!("{dir}-{frame}"));
            }
        }
        (frames, audio, m.save_state().unwrap())
    };
    let (neutral, samples, after) = run(&mut m, false, true);
    m.load_state(&gameplay).unwrap();
    let (replay, audio, state) = run(&mut m, false, false);
    assert_eq!(neutral, replay, "{game}: frame replay mismatch");
    assert!(samples == audio, "{game}: PCM replay mismatch");
    assert!(after == state, "{game}: state replay mismatch");
    m.load_state(&gameplay).unwrap();
    let (right, audio, _) = run(&mut m, true, true);
    let different = right.iter().zip(&neutral).filter(|(r, n)| r != n).count();
    let peak = audio.iter().map(|s| s.unsigned_abs()).max().unwrap();
    println!(
        "{game} 181 replayed frames, {} diverged on right, {} stereo samples, peak {}, final CRC {:08x}",
        different,
        audio.len() / 2,
        peak,
        right.last().unwrap()
    );
    assert!(different > 20, "{game}: right did not change gameplay");
    assert!(peak > 0, "{game}: silent gameplay");
    assert_eq!(
        audio.len() / 2,
        (2300 * 100_608 / 125) - (2119 * 100_608 / 125)
    );
}

#[test]
#[ignore = "requires sf2 in RMAME_ROMPATH"]
fn sf2() {
    exercise("sf2");
}

#[test]
#[ignore = "requires ffight in RMAME_ROMPATH"]
fn ffight() {
    exercise("ffight");
}

#[test]
#[ignore = "requires 1941 in RMAME_ROMPATH"]
fn counter_attack() {
    exercise("1941");
}

#[test]
#[ignore = "requires ghouls in RMAME_ROMPATH"]
fn ghouls() {
    exercise("ghouls");
}
