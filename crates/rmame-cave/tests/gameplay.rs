//! Explicit opt-in. Set RMAME_ROMPATH and use an optimized build for these
//! real-set replays. RMAME_SOAK_FRAMES=7200 also verifies a late replay.
//! No game files are bundled, and missing sets fail the test.
use rmame_cave::{cave_hardware, instantiate_cave_machine};
use rmame_core::{ArcadeInput, Machine, RomSetLoader, crc32_ieee};

struct Script {
    screen: (u32, u32),
    credit: usize,
    turn: usize,
    capture: usize,
    min_changes: usize,
    end: usize,
    input: fn(usize, bool) -> ArcadeInput,
}

const SHOOTER: Script = Script {
    screen: (240, 320),
    credit: 1670,
    turn: 2570,
    capture: 2570,
    min_changes: 100,
    end: 3000,
    input,
};

fn input(n: usize, right: bool) -> ArcadeInput {
    // Leave time for the longest startup notice before inserting a coin.
    let mut pad = ArcadeInput::default();
    pad.p1.coin = n == SHOOTER.credit;
    pad.p1.start = (1740..=1748).contains(&n) || (1820..=1828).contains(&n);
    pad.p1.buttons[0] = n >= 1860 && n % 20 < 10;
    pad.p1.right = right && ((SHOOTER.turn..=2600).contains(&n) || (2830..=2870).contains(&n));
    pad
}

const AIR_GALLET: Script = Script {
    screen: (240, 320),
    credit: 750,
    turn: 2050,
    capture: 2050,
    min_changes: 100,
    end: 2350,
    input: play,
};
const HOTDOG: Script = Script {
    screen: (240, 384),
    ..AIR_GALLET
};
const GAIA: Script = Script {
    screen: (320, 224),
    ..AIR_GALLET
};
const METAMO: Script = Script {
    screen: (384, 240),
    ..AIR_GALLET
};
const PUZZLE: Script = Script {
    screen: (320, 240),
    input: puzzle,
    ..AIR_GALLET
};

fn play(n: usize, right: bool) -> ArcadeInput {
    let mut pad = ArcadeInput::default();
    // The second credit falls after the longest territory warning.
    pad.p1.coin = n == AIR_GALLET.credit || n == 1150;
    pad.p1.start = [825, 1000, 1230, 1400]
        .iter()
        .any(|&t| (t..t + 6).contains(&n));
    pad.p1.buttons[0] = n >= 1020 && n % 18 < 6;
    pad.p1.right = (1520..=1630).contains(&n)
        || (1820..=1950).contains(&n)
        || (right && ((2050..=2090).contains(&n) || (2200..=2250).contains(&n)));
    pad
}

fn puzzle(n: usize, release: bool) -> ArcadeInput {
    let mut pad = play(n, false);
    pad.p1.right = false;
    pad.p1.buttons[0] = false;
    // Uo Poko uses the downward throw and release of a lever as its launcher.
    pad.p1.down = (1180..PUZZLE.turn).contains(&n) && n % 53 < 19
        || release && n >= PUZZLE.turn && n % 47 < 21;
    pad
}

const MEDAL: Script = Script {
    screen: (320, 240),
    credit: 750,
    turn: 1000,
    capture: 1500,
    end: 2100,
    min_changes: 10,
    input: medal,
};
// The first spin draws a long near-win sequence that ignores the switches
// until frame 2341. MAME 0.289 draws a short losing spin from the same inputs,
// so the board's timing still differs. Continue into the following spins.
const SLOT: Script = Script { end: 2700, ..MEDAL };
const EIGHT: Script = Script {
    turn: 800,
    capture: 1130,
    input: paceight_round,
    ..MEDAL
};
const DICE: Script = Script {
    screen: (318, 239),
    input: takumi,
    ..MEDAL
};
const JUMBO: Script = Script {
    turn: 1750,
    capture: 2050,
    end: 2400,
    input: jumbo,
    ..MEDAL
};
const STICKER: Script = Script {
    screen: (384, 240),
    turn: 2100,
    capture: 2150,
    end: 2475,
    min_changes: 2,
    input: sticker,
    ..MEDAL
};
const TOUCH: Script = Script {
    screen: (640, 448),
    turn: 1060,
    capture: 2050,
    input: touch,
    ..MEDAL
};

fn medal(n: usize, idle: bool) -> ArcadeInput {
    let mut pad = ArcadeInput::default();
    pad.p1.coin = [750, 1050, 1100, 1150, 1200, 1250, 1300, 1350].contains(&n);
    pad.p1.start = (825..831).contains(&n) || !idle && n >= 1000 && n % 100 < 6;
    pad.p1.buttons[0] = !idle && n >= 1020 && n % 18 < 6;
    pad.p1.buttons[1] = !idle && n >= 1050 && n % 40 < 8;
    pad.p1.buttons[2] = !idle && n >= 1050 && n % 60 < 10;
    pad
}

fn paceight_round(n: usize, idle: bool) -> ArcadeInput {
    let mut pad = medal(n, idle);
    pad.p1.start = !idle && n >= 825 && n % 80 < 10;
    pad.p1.left = !idle && n >= 825 && n % 35 < 8;
    pad.p1.buttons[1] = false;
    pad.p1.buttons[2] = false;
    pad
}

fn takumi(n: usize, idle: bool) -> ArcadeInput {
    let mut pad = ArcadeInput::default();
    pad.p1.coin = n == 750 || n == 1150;
    pad.p1.buttons[0] = !idle && n >= 1020 && n % 18 < 6;
    pad
}

fn jumbo(n: usize, idle: bool) -> ArcadeInput {
    let mut pad = medal(n, false);
    if n >= JUMBO.turn && idle {
        pad.p1.buttons.fill(false);
    }
    pad
}

fn sticker(n: usize, idle: bool) -> ArcadeInput {
    // Cellage is a photo booth. Verify its credit and frame selection UI;
    // camera capture and physical sticker printing are outside this test.
    let mut pad = ArcadeInput::default();
    pad.p1.start = (150..160).contains(&n) || n >= 800 && n % 200 < 6;
    pad.p1.coin = [750, 1150, 1200, 1250, 1300].contains(&n);
    pad.p1.buttons[0] = (1401..=2100).contains(&n) && n % 100 < 10;
    pad.p1.right = !idle && (2110..2290).contains(&n) && n % 60 < 10;
    pad.p1.left = !idle && n >= 2290 && n % 60 < 10;
    pad
}

fn touch(n: usize, idle: bool) -> ArcadeInput {
    let mut pad = ArcadeInput::default();
    pad.p1.coin = n == 750 || n == 1150;
    if n > 760 && n % 13 < 7 && (!idle || n < TOUCH.turn) {
        pad.touch[0] = Some([((n % 7) * 33 + 21) as u16, ((n % 6) * 27 + 11) as u16]);
    }
    pad
}

#[derive(Clone, Copy, Default)]
struct Levels {
    peak: u16,
    at_rail: usize,
    active_frames: usize,
}

impl Levels {
    fn measure(&mut self, pcm: &[i16]) {
        let mut peak = 0;
        for &v in pcm {
            peak = peak.max(v.unsigned_abs());
            self.at_rail += usize::from(matches!(v, i16::MIN | i16::MAX));
        }
        self.peak = self.peak.max(peak);
        self.active_frames += usize::from(peak > 0);
    }
}

fn replay(name: &str, script: Script) {
    let Script {
        credit,
        turn,
        capture,
        min_changes,
        end,
        screen,
        input,
    } = script;
    let loader =
        RomSetLoader::from_rompath_str(&std::env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH"));
    let build = || instantiate_cave_machine(name, &loader).unwrap();
    let mut machine = build();
    assert_eq!(machine.screen_size(), screen);
    if cave_hardware(name).unwrap().main_hz == 14_000_000 {
        // A cabinet reset must keep the settings and battery-backed RAM
        // created by the game's first-boot initialization routines.
        let configured = machine.save_state().unwrap();
        machine.reset();
        assert!(
            machine.save_state().unwrap() == configured,
            "{name} lost its configuration on reset"
        );
    }
    let mut pcm = Vec::new();
    let mut samples = 0usize;
    let mut levels = Levels::default();
    let mut prior = levels;
    let mut idle = None;
    let mut initial = None;
    let mut baseline = Vec::new();
    let mut replay_audio = Vec::new();
    for n in 1..=end {
        if n == credit {
            idle = Some(machine.save_state().unwrap());
        }
        if n == turn {
            prior = levels;
            initial = Some(machine.save_state().unwrap());
        }
        machine.run_frame(&input(n, false));
        if n == capture {
            screenshot(&machine, name, "gameplay");
        }
        baseline.push(crc32_ieee(machine.framebuffer_rgba()));
        machine.take_audio_samples(&mut pcm);
        samples += pcm.len() / 2;
        if n >= turn {
            replay_audio.extend_from_slice(&pcm);
        }
        levels.measure(&pcm);
        pcm.clear();
    }
    assert_eq!(samples, end * 104_256 / 125, "{name} wrong sample clock");
    let Levels {
        peak,
        at_rail: clipped,
        ..
    } = levels;
    assert!(peak > 0, "{name} produced only silence");

    let final_state = machine.save_state().unwrap();
    let mut restored = build();
    let mut compare = |start: usize, state: &[u8], play: bool, alternate: bool| {
        restored.load_state(state).unwrap();
        let mut diffs = 0;
        pcm.clear();
        for n in start..=end {
            let pad = if play {
                input(n, alternate)
            } else {
                ArcadeInput::default()
            };
            restored.run_frame(&pad);
            restored.take_audio_samples(&mut pcm);
            diffs += usize::from(crc32_ieee(restored.framebuffer_rgba()) != baseline[n - 1]);
        }
        if play && !alternate {
            assert_eq!(diffs, 0, "{name} video changed after restore");
            assert!(pcm == replay_audio, "{name} audio changed after restore");
            assert_eq!(restored.framebuffer_rgba(), machine.framebuffer_rgba());
            assert!(
                restored.save_state().unwrap() == final_state,
                "{name} internal state changed after restore"
            );
        }
        diffs
    };
    let initial = initial.unwrap();
    compare(turn, &initial, true, false);
    let turned = compare(turn, &initial, true, true);
    let started = compare(credit, &idle.unwrap(), false, false);
    println!(
        "{name} frames={end} vs_idle={started} vs_action={turned} samples={samples} peak={peak} at_rail={clipped} replay=exact"
    );
    assert!(
        started > 300,
        "{name} no sustained difference after coin and Start"
    );
    assert!(turned > 30, "{name} did not respond to the stage controls");
    let changes = baseline[end - 300..]
        .windows(2)
        .filter(|w| w[0] != w[1])
        .count();
    assert!(
        changes > min_changes,
        "{name} changed only {changes} times in the last 300 frames"
    );
    if let Ok(target) = std::env::var("RMAME_SOAK_FRAMES") {
        let target = target.parse().expect("invalid RMAME_SOAK_FRAMES");
        machine.load_state(&initial).unwrap();
        soak(name, &script, &mut machine, target, prior);
    }
}

fn screenshot(machine: &impl Machine, name: &str, at: impl std::fmt::Display) {
    if let Some(dir) = std::env::var_os("RMAME_EVIDENCE") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (width, height) = machine.screen_size();
        rmame_core::save_rgba_png(
            &dir.join(format!("{name}-{at}.png")),
            width,
            height,
            machine.framebuffer_rgba(),
        )
        .unwrap();
    }
}

// Continue from the same gameplay checkpoint. Exercise the other player or
// panel where present. A booth cannot continue beyond its frame selector.
fn soak_input(name: &str, script: &Script, n: usize) -> ArcadeInput {
    let mut pad = (script.input)(n, false);
    if name == "cellage" {
        pad.p1.start &= n <= 2400;
        pad.p1.right = n > 2100 && n % 180 < 6;
        pad.p1.left = n > 2400 && n % 240 < 6;
    } else if n >= script.end {
        if name == "ppsatan" {
            if n % 15 < 5 {
                pad.touch[1] = Some([((n % 11) * 26 + 17) as u16, ((n % 7) * 25 + 15) as u16]);
            }
            pad.p1.coin = n == 4100 || n == 4250;
        } else if cave_hardware(name).unwrap().main_hz == 14_000_000 || script.screen == (318, 239)
        {
            pad.p1.coin = n.is_multiple_of(460);
            pad.p1.buttons[0] = n % 31 < 10;
        } else {
            pad.p1.coin = n == 4100 || n == 5380;
            pad.p1.start = (4170..4179).contains(&n) || (5440..5449).contains(&n);
            pad.p1.right = n % 213 < 48;
            pad.p1.left = (82..143).contains(&(n % 213));
            pad.p1.down = n % 53 < 18;
            pad.p1.buttons[0] = n % 20 < 12;
            pad.p1.buttons[1] = n % 140 < 4;
            pad.p2.coin = n == 3150;
            pad.p2.start = (3230..3241).contains(&n);
            pad.p2.right = n % 173 < 40;
            pad.p2.left = (70..125).contains(&(n % 173));
            pad.p2.down = n % 79 < 24;
            pad.p2.buttons[0] = n % 24 < 10;
        }
    }
    pad
}

fn soak(name: &str, script: &Script, machine: &mut impl Machine, end: usize, mut levels: Levels) {
    const TAIL: usize = 120;
    assert!(
        end >= script.end + TAIL,
        "RMAME_SOAK_FRAMES must allow a 120-frame tail after the primary script"
    );
    let mut pcm = Vec::new();
    let mut samples = (script.turn - 1) * 104_256 / 125;
    let mut checks = Vec::with_capacity(TAIL);
    let mut state = Vec::new();
    let start = end - TAIL + 1;
    for n in script.turn..=end {
        if n == start {
            state = machine.save_state().unwrap();
        }
        machine.run_frame(&soak_input(name, script, n));
        let before = pcm.len();
        machine.take_audio_samples(&mut pcm);
        levels.measure(&pcm[before..]);
        samples += (pcm.len() - before) / 2;
        if n < start {
            pcm.clear();
        } else {
            checks.push(crc32_ieee(machine.framebuffer_rgba()));
        }
    }
    assert_eq!(samples, end * 104_256 / 125, "{name} sample drift");
    let expected = machine.save_state().unwrap();
    let rgba = machine.framebuffer_rgba().to_vec();
    machine.load_state(&state).unwrap();
    let mut actual = Vec::new();
    for (n, crc) in (start..=end).zip(checks) {
        machine.run_frame(&soak_input(name, script, n));
        machine.take_audio_samples(&mut actual);
        assert_eq!(
            crc32_ieee(machine.framebuffer_rgba()),
            crc,
            "{name} frame {n} diverged"
        );
    }
    assert!(
        actual == pcm
            && machine.framebuffer_rgba() == rgba
            && machine.save_state().unwrap() == expected,
        "{name} soak restore diverged"
    );
    screenshot(machine, name, end);
    let Levels {
        peak,
        at_rail,
        active_frames,
    } = levels;
    println!(
        "{name} soak_frames={end} samples={samples} nonzero_audio_frames={active_frames} peak={peak} at_rail={at_rail} replayed={TAIL} replay=exact"
    );
}

macro_rules! real_sets {
    ($script:expr; $($set:ident),*) => {$(
        #[test]
        #[ignore = "requires the named local CAVE ROMs and RMAME_ROMPATH"]
        fn $set() {
            replay(stringify!($set), $script);
        }
    )*};
}

real_sets!(SHOOTER;
    ddonpach, ddonpachj, ddonpacha, donpachi, donpachij, donpachihk, donpachijs, donpachikr,
    esprade, espradej, espradejo, guwange, guwanges, feversos, dfeveron
);
real_sets!(AIR_GALLET;
    agallet, agalleta, agalletah, agalletaj, agalletak, agalletat, agalletau,
    agalleth, agalletj, agalletk, agallett, agalletu
);
real_sets!(HOTDOG; hotdogst);
real_sets!(GAIA; gaia, theroes, theroesa);
real_sets!(METAMO; metmqstr, nmaster);
real_sets!(PUZZLE; uopoko, uopokoj);
real_sets!(MEDAL; tekkencw, tekkenbs, tjumpman, paccarn);
real_sets!(SLOT; pacslot);
real_sets!(EIGHT; paceight);
real_sets!(DICE; korokoro, crusherm);
real_sets!(JUMBO; jumbogod);
real_sets!(STICKER; cellage);
real_sets!(TOUCH; ppsatan);
