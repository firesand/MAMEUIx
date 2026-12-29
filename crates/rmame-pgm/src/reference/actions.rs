//! One credit, one start, then change exactly one control during Stage 1.
//! MAME runs the games. Rust tests the cabinet, video and sound devices.
use super::{
    ArcadeInput, Controls, FRAME_TICKS, Interrupts, Plan, Report, capture, reference_env, stats,
};
use crate::tests::one_credit;

const PLAY: Plan = Plan {
    split: 1300,
    frames: 1800,
    stride: 1,
    interrupts: Interrupts::Late,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Idle,
    A,
    B,
    C,
    D,
    Right,
}

impl Action {
    pub(super) fn input(self, frame: u32) -> ArcadeInput {
        let mut input = one_credit(frame);
        let p = &mut input.p1;
        if let Some(held) = frame.checked_sub(PLAY.split) {
            match self {
                Self::Idle => {}
                Self::A => p.buttons[0] = true,
                Self::B => p.buttons[1] = held < 7,
                Self::C => p.buttons[2] = true,
                Self::D => p.buttons[3] = held < 60,
                Self::Right => p.right = held < 30,
            }
        }
        input
    }
}

// Compare the actual waveforms without shifting, normalizing or filtering.
// Neither waveform is retained in a report. Both PGM outputs must be mono.
pub(super) fn compare_wave(name: &str, label: &str, split: u32, speaker: &[f32], pcm: &[i16]) {
    let start = (u64::from(split) * FRAME_TICKS * 48_000).div_ceil(10_000_000) as usize;
    let frames = pcm.as_chunks::<2>().0;
    let end = speaker.len().min(frames.len());
    let mut energy = 0.;
    let mut error = 0.;
    let mut worst = 0_f64;
    let mut over_one = 0;
    for (&sample, &[left, right]) in speaker[start..end].iter().zip(&frames[start..end]) {
        assert_eq!(left, right, "{name} stereo divergence");
        let reference = f64::from(sample) * 32768.;
        let diff = (f64::from(left) - reference).abs();
        energy += reference * reference;
        error += diff * diff;
        worst = worst.max(diff);
        over_one += usize::from(diff > 1.);
    }
    let ratio = 10. * (energy / error).log10();
    println!(
        "WAVE\t{name}\t{label}\t{}\t{ratio:.4}\t{worst:.6}\t{over_one}",
        end - start
    );
    assert!(
        end - start > 400_000 && ratio > 60.,
        "{name} {label} waveform SNR {ratio} dB"
    );
}

// Measure the change in the level envelope relative to the identical run
// with no button pressed. This catches missing effects under loud music.
fn compare_action(name: &str, action: Action, idle: &Report, result: &Report) {
    let changes: Vec<_> = idle
        .frames
        .iter()
        .zip(&result.frames)
        .filter_map(|(i, r)| (i.1 != r.1).then_some(r.0))
        .collect();
    let expected = if name == "espgal" && action == Action::B {
        1
    } else {
        2
    };
    assert_eq!(
        changes.first(),
        Some(&(PLAY.split + expected)),
        "{name} {action:?} first visible response"
    );

    let start = (u64::from(PLAY.split) * FRAME_TICKS / 10_000) as usize;
    let end = [
        result.native.len(),
        result.rust.len(),
        idle.native.len(),
        idle.rust.len(),
    ]
    .into_iter()
    .min()
    .unwrap();
    assert!(
        result.native[..start] == idle.native[..start],
        "{name} {action:?} early speaker change"
    );
    assert!(
        result.rust[..start] == idle.rust[..start],
        "{name} {action:?} early Rust sound change"
    );
    let (mut power, mut error, mut effect, mut residual) = (0., 0., 0., 0.);
    let mut changed = 0;
    for n in start..end {
        let native = result.native[n].0.sqrt();
        let rust = result.rust[n].0.sqrt();
        let native_delta = native - idle.native[n].0.sqrt();
        let rust_delta = rust - idle.rust[n].0.sqrt();
        power += native * native;
        error += (rust - native).powi(2);
        changed += usize::from(native_delta != 0.);
        effect += native_delta.powi(2);
        residual += (rust_delta - native_delta).powi(2);
    }
    let percent = |e: f64, p: f64| 100. * (e / p).sqrt();
    let (_, rms, peak) = stats(&result.rust[start..end]);
    let (_, reference, reference_peak) = stats(&result.native[start..end]);
    let level_error = percent(error, power);
    let effect_error = if effect > 0. {
        percent(residual, effect)
    } else {
        0.
    };
    println!(
        "ACTION\t{name}\t{action:?}\t{}\t{}\t{}\t{changed}\t{rms:.6}\t{reference:.6}\t{peak:.6}\t{reference_peak:.6}\t{level_error:.6}\t{effect_error:.6}",
        changes[0],
        changes.len(),
        end - start
    );
    assert!(
        level_error < 0.1,
        "{name} {action:?} 1 ms envelope error {level_error}%"
    );
    if action != Action::Right {
        assert!(changed > 0, "{name} {action:?} no audible response");
    }
    if changed > 0 {
        assert!(
            effect_error < 0.5,
            "{name} {action:?} effect error {effect_error}%"
        );
    } else {
        assert_eq!(residual, 0., "{name} {action:?} unexpected sound");
    }
}

// RGBA checksums from separate MAME 0.289 runs. Guard against a demo
// or selection screen responding to input without a real game starting.
// Check the credit, selection and stage, then an early and late action
// frame. Espgaluda D has already returned to the idle image by the end.
fn check(name: &str, opening: [u32; 3], neutral: [u32; 2], actions: &[(Action, [u32; 2])]) {
    let (loader, rompath, mame) = reference_env();
    let run = |action, outcome: [u32; 2]| {
        let result = capture(
            &mame,
            &rompath,
            name,
            &PLAY,
            Controls::Stage1(action),
            &loader,
        );
        result.print(&PLAY, name, &format!("{action:?}"));
        for (n, expected) in [530, 690, 1300, 1330, 1800]
            .into_iter()
            .zip(opening.into_iter().chain(outcome))
        {
            assert_eq!(
                result.frames[n - 1].1,
                expected,
                "{name} {action:?} checkpoint {n}"
            );
        }
        result
    };
    let run = &run;
    std::thread::scope(|scope| {
        let results: Vec<_> = actions
            .iter()
            .map(|&(action, outcome)| (action, scope.spawn(move || run(action, outcome))))
            .collect();
        let idle = run(Action::Idle, neutral);
        for (action, result) in results {
            compare_action(name, action, &idle, &result.join().unwrap());
        }
    });
}

#[test]
#[ignore = "requires local Ketsui archives and MAME 0.289"]
fn ket() {
    check(
        "ket",
        [0xb1fa5d42, 0xf2896189, 0x8e6d4b36],
        [0x0956ffb2, 0xb2b5ec59],
        &[
            (Action::A, [0x6a888243, 0x5f56c3fa]),
            (Action::B, [0x5bb22a65, 0x7e83a300]),
            (Action::C, [0xf12e6424, 0xa6726852]),
            (Action::Right, [0xd78cf61f, 0xd89c30f4]),
        ],
    );
}

#[test]
#[ignore = "requires local Espgaluda archives and MAME 0.289"]
fn espgal() {
    check(
        "espgal",
        [0xdf49f313, 0x4d38e235, 0x478a36fa],
        [0xa1ab7ef2, 0x111e2c2a],
        &[
            (Action::A, [0x92e04686, 0xaa919527]),
            (Action::B, [0x66a253b0, 0xe81f2887]),
            (Action::C, [0xca7a4285, 0xd1a9288b]),
            (Action::D, [0x4d538713, 0x111e2c2a]),
            (Action::Right, [0x929b7afe, 0xc928e9a1]),
        ],
    );
}

/// Every other board with a simulated companion chip, frame by frame. Each run
/// presses the last button on its panel, so it also checks the clone's wiring.
#[test]
#[ignore = "requires local CAVE PGM archives and MAME 0.289"]
fn clones() {
    let (loader, rompath, mame) = reference_env();
    let selected = std::env::var("RMAME_PGM_SETS").unwrap_or_default();
    for set in super::PGM_MACHINES {
        let name = set.short_name;
        if crate::protection::Board::for_set(name).is_none()
            || !(selected.is_empty() || selected.split_whitespace().any(|s| s == name))
        {
            continue;
        }
        // Black Label shows a longer sequence of warnings before the title.
        if name.starts_with("ddpdojblk") {
            let plan = Plan {
                stride: 1,
                ..Plan::for_set(name)
            };
            capture(&mame, &rompath, name, &plan, Controls::Active, &loader)
                .print(&plan, name, "active");
            continue;
        }
        let mut pad = ArcadeInput::default();
        pad.p1.buttons[3] = true;
        let fourth = crate::bus::switch_ports(&pad, name)[2] != 0xffff;
        let action = if fourth { Action::D } else { Action::C };
        let controls = Controls::Stage1(action);
        capture(&mame, &rompath, name, &PLAY, controls, &loader).print(
            &PLAY,
            name,
            &format!("{action:?}"),
        );
    }
}

/// Whole stages with their bosses. Every image and the sound of every frame,
/// from power-on through the clear screen and into the following stage.
fn stages(name: &str, frames: u32) {
    let (loader, rompath, mame) = reference_env();
    let frames = std::env::var("RMAME_PGM_FRAMES").map_or(frames, |n| n.parse().unwrap());
    let interrupts = match std::env::var("RMAME_PGM_PROMPT").as_deref() {
        Ok("1") => Interrupts::OnTime,
        _ => Interrupts::Late,
    };
    let plan = Plan {
        frames,
        interrupts,
        ..PLAY
    };
    capture(&mame, &rompath, name, &plan, Controls::Stages, &loader).print(&plan, name, "stages");
}

#[test]
#[ignore = "requires local Ketsui archives and MAME 0.289"]
fn ket_whole_stages() {
    stages("ket", 13_000);
}

#[test]
#[ignore = "requires local Espgaluda archives and MAME 0.289"]
fn espgal_whole_stages() {
    stages("espgal", 12_000);
}

/// Holding a shot in Ketsui starts and ends voices all the time. Here the Rust
/// board interrupts its sound CPU when a voice ends, as it does in the player,
/// and MAME mixes once per scan line, so that it does so too.
#[test]
#[ignore = "requires local Ketsui archives and MAME 0.289"]
fn ket_shots_with_prompt_voice_interrupts() {
    let (loader, rompath, mame) = reference_env();
    let (loader, rompath, mame) = (&loader, &rompath, &mame);
    let plan = &Plan {
        interrupts: Interrupts::OnTime,
        ..PLAY
    };
    std::thread::scope(|scope| {
        for action in [Action::A, Action::C] {
            scope.spawn(move || {
                capture(mame, rompath, "ket", plan, Controls::Stage1(action), loader).print(
                    plan,
                    "ket",
                    &format!("{action:?} prompt"),
                );
            });
        }
    });
}
