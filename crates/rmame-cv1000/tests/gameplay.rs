//! Opt-in local checks. In an optimized build, provide RMAME_ROMPATH and
//! optionally RMAME_EVIDENCE. Each test uses the same public machine API
//! as the player. No ROM content, audio or save files are written.
use rmame_core::{ArcadeInput, Machine, RomSetLoader, crc32_ieee, save_rgba_png};
use rmame_cv1000::instantiate_cv1000_machine;
use std::path::PathBuf;

fn script(name: &str, f: usize) -> ArcadeInput {
    let mut p = ArcadeInput::default();
    p.p1.coin = f >= 240 && f % 180 < 6;
    if name == "mmmbanc" {
        // Start a round and touch tiles, without asserting the payout line.
        p.touch[0] = (f % 80 < 15).then_some(if f < 1900 { [286, 212] } else { [148, 206] });
    } else {
        p.p1.start = f >= 240 && (30..34).contains(&(f % 45));
        p.p1.buttons[0] = f >= 330 && f % 27 < 15;
        p.p1.left = f >= 330 && f % 96 < 42;
        p.p1.right = f >= 330 && f % 96 >= 48;
    }
    p
}

fn branch(
    m: &mut dyn Machine,
    name: &str,
    start: usize,
    frames: usize,
    alter: bool,
) -> (Vec<u8>, Vec<i16>) {
    let mut pcm = vec![];
    for f in start + 1..=start + frames {
        let mut p = script(name, f);
        if alter {
            if name == "mmmbanc" {
                p.touch[0] = None;
            } else if matches!(name, "mushitam" | "mushitama") {
                // Exercise vertical aiming and the other throw controls while
                // leaving credits, start and the horizontal stick unchanged.
                p.p1.up = f % 97 < 46;
                p.p1.down = f % 97 > 51;
                p.p1.buttons[1] = f % 14 < 4;
                p.p1.buttons[2] = f % 13 < 5;
            } else {
                p.p1.left = !p.p1.left;
                p.p1.right = !p.p1.left;
                p.p1.buttons[0] = !p.p1.buttons[0];
            }
        }
        m.run_frame(&p);
        m.take_audio_samples(&mut pcm);
    }
    (m.framebuffer_rgba().to_vec(), pcm)
}

fn check(name: &str) {
    let path =
        std::env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH to the local ROM directory");
    let evidence = std::env::var_os("RMAME_EVIDENCE").map(PathBuf::from);
    let loader = RomSetLoader::from_rompath_str(&path);
    let mut m = instantiate_cv1000_machine(name, &loader).unwrap();
    let (w, h) = m.screen_size();
    let mut samples = vec![];
    let mut peak = 0;
    let mut rails = 0usize;
    let mut active = 0usize;
    let mut pcm_len = 0usize;
    let mut changed = 0;
    // Deathsmiles has a long stage cinematic and Puzzle! Mushihime-tama
    // introduces its character before the first controllable turn.
    let end = match name {
        "deathsml" | "dsmbl" | "mushitam" | "mushitama" => 4320,
        _ => 3240,
    };
    // Probe the first Mahjong start button and the older shooter revisions
    // before the player loses a life and the controls temporarily disconnect.
    let probe = match name {
        "mmmbanc" => 1120,
        "mushitam" | "mushitama" => 2909,
        "ibarao" | "pinkswtsa" | "pinkswtsb" => 2400,
        _ => end,
    };
    let during = match name {
        "mmmbanc" | "mushitam" | "mushitama" => 360,
        _ => 48,
    };
    let start = std::time::Instant::now();
    for f in 1..=end {
        m.run_frame(&script(name, f));
        samples.clear();
        m.take_audio_samples(&mut samples);
        pcm_len += samples.len();
        for &s in &samples {
            peak = peak.max(s.unsigned_abs());
            active += usize::from(s != 0);
            rails += usize::from(matches!(s, i16::MIN | i16::MAX));
        }
        if f == 2400 || f == 3240 || f == end {
            assert!(
                !m.debug_summary().contains("fault=Some"),
                "{}",
                m.debug_summary()
            );
            if let Some(dir) = &evidence {
                std::fs::create_dir_all(dir).unwrap();
                save_rgba_png(
                    &dir.join(format!("{name}-{f}.png")),
                    w,
                    h,
                    m.framebuffer_rgba(),
                )
                .unwrap();
            }
        }
        if f == probe {
            let saved = m.save_state().unwrap();
            let play = branch(&mut m, name, f, during, false);
            let post = m.save_state().unwrap();
            m.load_state(&saved).unwrap();
            let other = branch(&mut m, name, f, during, true);
            changed = play
                .0
                .as_chunks::<4>()
                .0
                .iter()
                .zip(other.0.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            m.load_state(&saved).unwrap();
            let replay = branch(&mut m, name, f, during, false);
            assert!(play == replay, "{name} replay changed the frame or audio");
            assert!(
                m.save_state().unwrap() == post,
                "{name} replay changed board state"
            );
            m.load_state(&saved).unwrap();
        }
    }
    let elapsed = start.elapsed().as_millis();
    let hash = crc32_ieee(m.framebuffer_rgba());
    let summary = m.debug_summary();
    let row = format!(
        "{name}\t{end}\t{w}x{h}\t{hash:08x}\t{changed}\t{pcm_len}\t{active}\t{peak}\t{rails}\t{elapsed}\t{probe}\t{during}\t{summary}"
    );
    println!("{row}");
    if let Some(dir) = &evidence {
        std::fs::write(dir.join(format!("{name}.tsv")), format!("{row}\n")).unwrap();
    }
    assert_eq!(
        pcm_len,
        (end as u64 * 407 * 262 * 48000 / 6_400_000 * 2) as usize
    );
    assert!(active > 0, "{name} was silent");
    assert!(
        changed > 0,
        "{name} did not respond visibly to the alternate controls"
    );
}

macro_rules! real {
    ($($name:ident),+ $(,)?)=>{$(
        #[test]
        #[ignore="requires local CV1000 game archives"]
        fn $name(){check(stringify!($name));}
    )+};
}
real!(
    ddpdfk, ddpdfk10, deathsml, dfkbl, dsmbl, espgal2, espgal2a, espgal2b, futari10, futari15,
    futari15a, futaribl, futariblj, ibara, ibarablk, ibarablka, ibarao, mmmbanc, mmpork, mushisam,
    mushisama, mushisamb, mushitam, mushitama, pinkswts, pinkswtsa, pinkswtsb, pinkswtssc,
    pinkswtsx
);
