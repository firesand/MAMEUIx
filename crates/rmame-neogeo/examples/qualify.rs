//! Local MVS regression sweep. Each game runs three control comparisons
//! plus a frame-exact replay from a serialized checkpoint. INPUT means three
//! independent observable responses, animation, non-silent sound and replay.
//! Last Hope is a coinless AES conversion. COINLESS means its confirm-A and
//! later action checks passed. CHECK requests review. Neither result establishes
//! stage completion or full accuracy.
//! RMAME_SOAK_FRAMES continues the active branch to a longer time horizon.
//! Usage: RMAME_ROMPATH=... RMAME_EVIDENCE=... cargo run --release
//! -p rmame-neogeo --example qualify -- [optional short names]
use rmame_core::{ArcadeInput, Machine, RomSetLoader, crc32_ieee, save_rgba_png};
use rmame_neogeo::{NEOGEO_MACHINES, NeoGeoMachine, instantiate_neogeo_machine};
use std::{
    env,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

const LENGTH: usize = 181;
type Failure = Box<dyn std::error::Error>;

fn panel(name: &str, n: usize, input: &mut ArcadeInput) {
    if matches!(name, "bakatono" | "minasan" | "janshin") && n % 13 < 5 {
        let tile = n / 13 % 14;
        input.mahjong[tile / 7] = 1 << (tile % 7);
    }
    if name == "irrmaze" && input.p1.right {
        input.motion = [1, -1];
    }
}

fn pad(name: &str, n: usize, credit: usize, start: usize) -> ArcadeInput {
    let mut input = ArcadeInput::default();
    let p = &mut input.p1;
    p.coin = (credit..credit + 6).contains(&n);
    p.start = (start..start + 6).contains(&n);
    p.buttons[0] = n >= start + 65 && n % 18 < 6;
    p.right = (1610..1640).contains(&n) || (2170..2230).contains(&n);
    if name == "lasthope" {
        // This AES conversion has no coin slot. Confirm Start Game with A.
        p.coin = false;
        p.buttons[0] |= p.start;
        p.start = false;
    }
    if name.starts_with("vliner") {
        p.buttons[0] = false;
        p.buttons[2] = [780, 920, 1060].iter().any(|&t| (t..t + 6).contains(&n));
        p.buttons[1] = (credit + 40..credit + 46).contains(&n);
        p.buttons[3] = (start..start + 6).contains(&n);
    }
    if name.starts_with("jockeygp") {
        // The cabinet has no Start button. The first bet starts the game.
        p.start = false;
        p.buttons[0] |= (start..start + 6).contains(&n);
    }
    if n > start + 65 {
        panel(name, n, &mut input);
    }
    input
}

fn advance(m: &mut NeoGeoMachine, input: &ArcadeInput, pcm: &mut Vec<i16>) {
    pcm.clear();
    m.run_frame(input);
    m.take_audio_samples(pcm);
}

fn capture(dir: Option<&Path>, m: &NeoGeoMachine, tag: &str) -> Result<(), Failure> {
    if let Some(dir) = dir {
        save_rgba_png(
            &dir.join(format!("{}-{tag}.png", m.metadata().short_name)),
            320,
            224,
            m.framebuffer_rgba(),
        )?;
    }
    Ok(())
}

fn exercise(name: &str, loader: &RomSetLoader, dir: Option<&Path>) -> Result<String, Failure> {
    let param = |key: &str, def| {
        env::var(key)
            .ok()
            .and_then(|x| x.parse::<usize>().ok())
            .unwrap_or(def)
    };
    // Some sets ignore credits during the power-on tests or delay accepting
    // Start until after their title sequence. Query inputs outside cutscenes.
    let (first, delay, stop) = match name {
        "diggerma" => (1800, 180, 3850),
        "irrmaze" | "bstars2" | "eightman" | "fatfursp" | "fatfurspa" | "ironclad"
        | "ironclado" | "kof99p" | "trally" | "puzzledp" | "puzzldpr" | "moshougi" | "ssideki4"
        | "wh2" | "wh2h" => (1750, 180, 3850),
        "bakatono" | "janshin" | "popbounc" | "pspikes2" => (1240, 65, 1830),
        "marukodq" | "froman2b" | "quizkofk" => (1240, 65, 1590),
        "lbowling" => (1240, 65, 3400),
        // With the MVS clock strobe at boot, repeated A presses finish the
        // first Puzzle Bobble round well before frame 4200. Test aiming
        // during that first round, and fighting / answering while active.
        "pbobblen" | "pbobblenb" => (1240, 65, 1450),
        "pbobbl2n" => (1240, 65, 1850),
        "samsho2k" | "quizkof" => (1240, 65, 2260),
        "minasan" => (1240, 65, 4000),
        "lasthope" => (0, 1315, 2560),
        "ghostlop" => (1240, 300, 3200),
        "zintrckb" => (1240, 260, 2560),
        // A long lesson comes before the first round.
        "pnyaa" | "pnyaaa" => (1240, 65, 7500),
        "s1945p" => (1240, 65, 1900),
        "kof10th" => (1240, 460, 3900),
        n if n.starts_with("vliner") => (1240, 100, 1650),
        _ => (1240, 65, 2560),
    };
    let credit = first;
    let start = credit + delay;
    let checkpoint: usize = stop;
    let until = param("RMAME_SOAK_FRAMES", 0).max(checkpoint + LENGTH);
    let mut m = instantiate_neogeo_machine(name, loader)?;
    let mut pcm = vec![];
    let mut peak = 0;
    let mut samples = 0usize;
    let idle = ArcadeInput::default();
    let mut credit_diff = 0;
    let mut start_diff = 0;
    let mut reference = None;
    for n in 1..=checkpoint {
        if n == credit || n == start {
            reference = Some(m.clone());
        }
        let input = pad(name, n, credit, start);
        advance(&mut m, &input, &mut pcm);
        samples += pcm.len() / 2;
        if samples != n * 101376 / 125 {
            return Err(format!("sample count {samples} at {n}").into());
        }
        if n > start + 65 {
            peak = peak.max(pcm.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0));
        }
        if let Some(other) = reference.as_mut() {
            // Change only the switch under test, including on V-Liner where
            // we need to leave the setup screen and bet before pressing Start.
            let mut control = input;
            if n < start {
                control.p1.coin = false;
            } else {
                control.p1.start = false;
                if name == "lasthope" || name.starts_with("jockeygp") {
                    control.p1.buttons[0] = false;
                }
                if name.starts_with("vliner") {
                    control.p1.buttons[3] = false;
                }
            }
            advance(other, &control, &mut pcm);
            if m.framebuffer_rgba() != other.framebuffer_rgba() {
                if n < start {
                    credit_diff += 1;
                } else {
                    start_diff += 1;
                }
            }
        }
        if n == start + 64 {
            reference = None;
        }
        if n == start - 1 {
            capture(dir, &m, "credit")?;
        }
        if n == (start + 445).min(checkpoint - 80) {
            capture(dir, &m, "first")?;
        }
    }
    let state = m.save_state()?;
    let mut crcs = Vec::new();
    let mut sound = Vec::new();
    for _ in 0..LENGTH {
        m.run_frame(&idle);
        m.take_audio_samples(&mut sound);
        crcs.push(crc32_ieee(m.framebuffer_rgba()));
    }
    let final_state = m.save_state()?;
    capture(dir, &m, "idle")?;
    m.load_state(&state)?;
    let mut replay = Vec::new();
    for crc in &crcs {
        m.run_frame(&idle);
        m.take_audio_samples(&mut replay);
        if *crc != crc32_ieee(m.framebuffer_rgba()) {
            return Err("frame replay mismatch".into());
        }
    }
    if replay != sound || m.save_state()? != final_state {
        return Err("PCM or final state mismatch".into());
    }
    m.load_state(&state)?;
    let mut changed = 0;
    let mut active_anim = 0;
    let mut last = None;
    for (n, crc) in crcs.iter().enumerate() {
        let mut action = ArcadeInput::default();
        action.p1.right = n < 95;
        action.p1.buttons[0] = n % 18 < 6;
        action.p1.buttons[1] = n % 37 < 6;
        action.p1.buttons[2] = name.starts_with("vliner") && n % 22 < 6;
        panel(name, n, &mut action);
        advance(&mut m, &action, &mut pcm);
        let active = crc32_ieee(m.framebuffer_rgba());
        if *crc != active {
            changed += 1;
        }
        if last.is_some_and(|v| v != active) {
            active_anim += 1;
        }
        last = Some(active);
        peak = peak.max(pcm.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0));
    }
    capture(dir, &m, "active")?;
    let animated = crcs
        .windows(2)
        .filter(|w| w[0] != w[1])
        .count()
        .max(active_anim);
    let status = if start_diff == 0 || changed <= 15 || animated <= 15 || peak == 0 {
        "CHECK"
    } else if name == "lasthope" {
        "COINLESS"
    } else if credit_diff > 0 {
        "INPUT"
    } else {
        "CHECK"
    };
    samples += sound.len() / 2;
    let mut changes = 0;
    let mut prev = m.framebuffer_rgba().to_vec();
    for n in checkpoint + LENGTH + 1..=until {
        let cycle = n % 1800;
        let mut input = ArcadeInput::default();
        input.p1.coin = name != "lasthope" && cycle < 6;
        input.p1.start = (160..166).contains(&cycle);
        input.p1.right = n % 280 < 90;
        input.p1.left = (130..220).contains(&(n % 280));
        input.p1.up = n % 160 < 25;
        input.p1.down = (80..110).contains(&(n % 160));
        input.p1.buttons[0] = n % 29 < 9;
        input.p1.buttons[1] = n % 67 < 11;
        input.p1.buttons[2] = n % 107 < 11;
        input.p1.buttons[3] = n % 149 < 7;
        panel(name, n, &mut input);
        advance(&mut m, &input, &mut pcm);
        samples += pcm.len() / 2;
        if samples != n * 101376 / 125 {
            return Err(format!("sample count {samples} at {n}").into());
        }
        if n % 30 == 0 && m.framebuffer_rgba() != prev {
            changes += 1;
            prev.copy_from_slice(m.framebuffer_rgba());
        }
        if n == until {
            capture(dir, &m, "later")?;
        }
    }
    let summary = m.debug_summary();
    let hint = summary.chars().take(180).collect::<String>();
    Ok(format!(
        "{status}\t{credit_diff}\t{start_diff}\t{changed}\t{animated}\t{peak}\tok\t{credit}\t{start}\t{checkpoint}\t{until}\t{changes}\t{hint}"
    ))
}

fn main() -> Result<(), Failure> {
    let paths = env::var("RMAME_ROMPATH")?;
    let dir = env::var_os("RMAME_EVIDENCE").map(std::path::PathBuf::from);
    if let Some(dir) = &dir {
        std::fs::create_dir_all(dir)?;
    }
    let loader = RomSetLoader::from_rompath_str(&paths);
    let mut games: Vec<_> = env::args().skip(1).collect();
    if games.is_empty() {
        games = NEOGEO_MACHINES
            .iter()
            // dragonsh uses a silent two-player tool menu (see tests/mvs.rs).
            // mvstemp is a development system with no game to start.
            .filter(|m| {
                !m.is_synthetic_demo
                    && !m.is_bios
                    && !matches!(m.short_name, "dragonsh" | "mvstemp")
            })
            .map(|m| m.short_name.to_owned())
            .collect();
    }
    let jobs = env::var("RMAME_JOBS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(4)
        .clamp(1, 32);
    let next = AtomicUsize::new(0);
    let failures = AtomicUsize::new(0);
    println!(
        "game\tstatus\tcoin\tstart\taction\tanimated\tpeak\treplay\tcoin_frame\tstart_frame\tcheckpoint\tframes\tsoak_changes\tend"
    );
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(games.len()) {
            scope.spawn(|| {
                while let Some(name) = games.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result =
                        std::panic::catch_unwind(|| exercise(name, &loader, dir.as_deref()));
                    match result {
                        Ok(Ok(stats)) => {
                            // The incomplete development cartridge never leaves the BIOS.
                            if stats.starts_with("CHECK\t") && name != "stakwindev" {
                                failures.fetch_add(1, Ordering::Relaxed);
                            }
                            println!("{name}\t{stats}");
                        }
                        err => {
                            failures.fetch_add(1, Ordering::Relaxed);
                            let info = match err {
                                Ok(Err(e)) => e.to_string(),
                                _ => "panicked".to_string(),
                            };
                            println!("{name}\tERROR\t0\t0\t0\t0\t0\tfailed\t0\t0\t0\t0\t0\t{info}");
                        }
                    }
                }
            });
        }
    });
    if failures.into_inner() > 0 {
        return Err("unexpected result in CHECK or ERROR rows".into());
    }
    Ok(())
}
