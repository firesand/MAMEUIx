//! Compare the two physical output devices using display RAM and sound chip
//! events from MAME. For playable boards also run a separate Rust machine
//! with just the original ROMs and the same input schedule. No MAME dependency
//! is linked to the player.
mod actions;

use super::{
    PGM_MACHINES, PgmSupport, find_pgm_machine,
    sound::Sound,
    tests::{PLAY_FROM, Shield, joystick, stages},
    video::{HEIGHT, Video, WIDTH},
};
use rmame_core::{ArcadeInput, Machine, RomSetLoader, crc32_ieee};
use rmame_z80::BusZ80;
use std::{
    env,
    fmt::Write,
    fs,
    io::{self, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::sync_channel,
    thread,
};

const FRAME_TICKS: u64 = 640 * 264;
const PIXELS: usize = WIDTH * HEIGHT;
// The short run samples 800 frames of alternate input after a common cold
// start. The extended run also covers game over and the return to attract mode.
struct Plan {
    split: u32,
    frames: u32,
    stride: u32,
    interrupts: Interrupts,
}

/// When a finished voice of the sound chip interrupts the sound CPU.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Interrupts {
    /// As MAME does by itself: at its next mix, up to 20 ms late. The Rust
    /// board imitates the delay, to compare everything else.
    Late,
    /// As the Rust player does: when the voice ends. MAME is made to mix once
    /// per scan line, which a read of the chip's status port forces.
    OnTime,
}

impl Plan {
    fn for_set(name: &str) -> Self {
        let split = if name.starts_with("ddpdojblk") {
            3300
        } else {
            1600
        };
        if env::var("RMAME_PGM_LONG").as_deref() == Ok("1") {
            Self {
                split,
                frames: 7200,
                stride: 1,
                interrupts: Interrupts::Late,
            }
        } else {
            Self {
                split,
                frames: split + 800,
                stride: 30,
                interrupts: Interrupts::Late,
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Controls {
    Active,
    Released,
    Stage1(actions::Action),
    /// Whole stages with their bosses, with the ship kept alive.
    Stages,
}

impl Controls {
    fn input(self, plan: &Plan, name: &str, n: u32) -> ArcadeInput {
        match self {
            Self::Active => joystick(n, plan.split, false),
            Self::Released => joystick(n, plan.split, true),
            Self::Stage1(action) => action.input(n),
            Self::Stages => stages(name, n),
        }
    }

    fn shield(self, name: &str) -> Option<Shield> {
        matches!(self, Self::Stages).then(|| Shield::for_set(name).unwrap())
    }

    // Encode the logical switches independently of the Rust port layout.
    // The probe returns MAME's physical connector readings for comparison.
    fn switches(self, plan: &Plan, name: &str) -> String {
        let mut result = String::with_capacity(plan.frames as usize * 3);
        for n in 1..=plan.frames {
            let p = self.input(plan, name, n).p1;
            let bits = u16::from(p.coin)
                | u16::from(p.start) << 1
                | u16::from(p.buttons[0]) << 2
                | u16::from(p.buttons[1]) << 3
                | u16::from(p.buttons[2]) << 4
                | u16::from(p.buttons[3]) << 5
                | u16::from(p.right) << 6
                | u16::from(p.left) << 7
                | u16::from(p.up) << 8
                | u16::from(p.down) << 9;
            write!(&mut result, "{bits:03x}").unwrap();
        }
        result
    }
}

const MAGIC: &[u8] = b"PGM-test-v3\n";

// A run of 20,000 frames carries over 10 GB through the pipe. Only a few
// images, the device state and numerical comparisons need to live on.
struct Data<R> {
    reader: BufReader<R>,
    buffer: Vec<u8>,
}
impl<R: Read> Data<R> {
    fn take(&mut self, n: usize) -> &[u8] {
        let bytes = &mut self.buffer[..n];
        self.reader
            .read_exact(bytes)
            .expect("incomplete MAME device stream");
        bytes
    }
    fn byte(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn long(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn stamp(&mut self) -> u64 {
        u64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    fn words(&mut self, dst: &mut [u16]) {
        let bytes = self.take(dst.len() * 2);
        for (d, w) in dst.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *d = u16::from_le_bytes(*w);
        }
    }
}

#[derive(Debug)]
struct Report {
    frames: Vec<(u32, u32, usize, u64)>,
    native: Vec<(f64, f64)>,
    rust: Vec<(f64, f64)>,
    writes: Option<usize>,
    /// Sound chip registers which read back differently.
    wrong_reads: Vec<String>,
}
fn advance(sound: &mut Sound, now: &mut u64, to: u64) {
    while *now < to {
        let advance = (to - *now).min(160);
        sound.advance(advance as u32);
        *now += advance;
    }
}

fn compare_image(frame: u32, rgba: &[u8], reference: &[u8]) -> (u32, u32, usize, u64) {
    assert_eq!(rgba.len(), PIXELS * 4);
    // The snapshot uses native little-endian ARGB. Compare all RGB channels.
    let mut mismatch = 0;
    let mut total = 0;
    for (got, want) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
    {
        let error = u64::from(got[0].abs_diff(want[2]))
            + u64::from(got[1].abs_diff(want[1]))
            + u64::from(got[2].abs_diff(want[0]));
        mismatch += usize::from(error > 0);
        total += error;
    }
    (frame, crc32_ieee(rgba), mismatch, total)
}

/// One picture from MAME. Whole stages also compare the 68000's work RAM,
/// where a game goes its own way long before the picture shows it.
struct Shot {
    frame: u32,
    image: Vec<u8>,
    work: Vec<u16>,
}

/// The independent Rust board next to those pictures.
#[derive(Default)]
struct BoardRun {
    frames: Vec<(u32, u32, usize, u64)>,
    pcm: Vec<i16>,
    /// Frame, number of differing words and the first of their addresses.
    work: Vec<(u32, usize, u32)>,
}

impl BoardRun {
    fn play(
        mut game: crate::PgmMachine,
        plan: &Plan,
        name: &str,
        controls: Controls,
        shots: impl Iterator<Item = Shot>,
    ) -> Self {
        game.bus.sound.bus.chip.hasty = true;
        if plan.interrupts == Interrupts::Late {
            // Compare like for like: only MAME delays voice interrupts.
            game.bus.sound.bus.chip.batch = Some(0);
        }
        let shield = controls.shield(name);
        let mut run = Self::default();
        let mut done = 0;
        let mut play_to = |game: &mut crate::PgmMachine, pcm: &mut Vec<i16>, frame| {
            for n in done..frame {
                if n >= PLAY_FROM
                    && let Some(shield) = &shield
                {
                    shield.hold(game);
                }
                game.run_frame(&controls.input(plan, name, n));
                game.take_audio_samples(pcm);
            }
            done = frame;
        };
        for shot in shots {
            play_to(&mut game, &mut run.pcm, shot.frame);
            run.frames.push(compare_image(
                shot.frame,
                game.framebuffer_rgba(),
                &shot.image,
            ));
            let mut wrong = shot
                .work
                .iter()
                .zip(&game.bus.work)
                .enumerate()
                .filter_map(|(n, (a, b))| (a != b).then_some(0x800000 + 2 * n as u32))
                .peekable();
            if let Some(&first) = wrong.peek() {
                run.work.push((shot.frame, wrong.count(), first));
            }
        }
        play_to(&mut game, &mut run.pcm, plan.frames);
        run
    }
}

fn measure(
    plan: &Plan,
    name: &str,
    input: impl Read,
    loader: &RomSetLoader,
    controls: Controls,
) -> Report {
    let game = (crate::support(name) == Some(PgmSupport::Game))
        .then(|| crate::instantiate_pgm_machine(name, loader).unwrap());
    // The board runs beside the devices. A few images may wait in between.
    thread::scope(|scope| {
        let (shots, queue) = sync_channel::<Shot>(64);
        let board = game.map(|game| {
            scope.spawn(move || BoardRun::play(game, plan, name, controls, queue.into_iter()))
        });
        let result = measure_devices(plan, name, input, loader, controls, |shot| {
            // A failure of the board's own thread is reported by its join.
            let _ = shots.send(shot);
        });
        drop(shots);
        if let Some(board) = board {
            let board = board
                .join()
                .unwrap_or_else(|error| std::panic::resume_unwind(error));
            if matches!(controls, Controls::Stages) {
                let frames = board.work.len();
                let words = board.work.iter().map(|w| w.1).max().unwrap_or(0);
                println!("RAM\t{name}\t{}\t{frames}\t{words}", plan.frames);
                for (frame, words, first) in board.work.iter().take(8) {
                    eprintln!("{name} work RAM {frame}: {words} words from {first:06x}");
                }
            }
            let full = Report {
                frames: board.frames,
                native: result.native.clone(),
                rust: bins(&board.pcm),
                writes: None,
                wrong_reads: Vec::new(),
            };
            assert_eq!(full.rust.len(), result.rust.len());
            if matches!(controls, Controls::Stages) {
                // The test which needs no MAME relies on these pictures.
                for &(n, crc) in crate::tests::checkpoints(name) {
                    if let Some(f) = full.frames.iter().find(|f| f.0 == n) {
                        assert_eq!((f.1, f.2), (crc, 0), "{name} checkpoint {n}");
                    }
                }
            }
            full.print(
                plan,
                name,
                match controls {
                    Controls::Released => "released",
                    Controls::Stages => "stages",
                    _ => "active",
                },
            );
        }
        result
    })
}

fn measure_devices(
    plan: &Plan,
    name: &str,
    input: impl Read,
    loader: &RomSetLoader,
    controls: Controls,
    mut publish: impl FnMut(Shot),
) -> Report {
    let meta = find_pgm_machine(name).unwrap();
    let mut roms = loader.load_verified(meta).expect("verify local ROMs");
    let mut video = Video::new(
        roms.take_region("igs023").unwrap(),
        roms.take_region("igs023:sprcol").unwrap(),
        roms.take_region("igs023:sprmask").unwrap(),
    );
    let mut sound = Sound::new(roms.take_region("ics").unwrap());
    sound.bus.chip.hasty = true;
    drop(roms);
    let mut rgba = vec![0; PIXELS * 4];
    let mut data = Data {
        reader: BufReader::new(input),
        buffer: vec![0; 4 * PIXELS],
    };
    assert_eq!(data.take(MAGIC.len()), MAGIC);
    let mut now = 0;
    let mut writes = 0;
    let mut reads = 0;
    let mut wrong_reads = Vec::new();
    let mut frames = Vec::new();
    let mut native = Vec::new();
    let mut speaker = Vec::new();
    let mut work = Vec::new();
    let mut frame = 0;
    let mut polls = 0;
    // One control, or a whole stage. The waveforms are then compared too.
    let waves = matches!(controls, Controls::Stage1(_) | Controls::Stages);
    loop {
        match data.byte() {
            b'A' => {
                let samples = data
                    .take(48 * 4)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| f32::from_le_bytes(*bytes));
                if waves {
                    speaker.extend(samples.clone());
                }
                native.push(levels(samples.map(f64::from)));
            }
            b'I' => {
                // The field set by Lua takes effect on the following poll.
                let mut actual = [0; 4];
                data.words(&mut actual);
                let expected = crate::bus::switch_ports(&controls.input(plan, name, polls), name);
                assert_eq!(actual, expected, "{name} input poll {polls}");
                polls += 1;
            }
            op @ (b'W' | b'R' | b'X') => {
                let stamp = data.stamp();
                assert!(stamp <= u64::from(plan.frames) * FRAME_TICKS + 640);
                let port = 0x8000 | u16::from(data.byte());
                let value = data.byte();
                advance(&mut sound, &mut now, stamp);
                match op {
                    b'W' => {
                        sound.bus.write_io(port, value);
                        writes += 1;
                    }
                    b'R' => {
                        reads += 1;
                        let selected = sound.bus.chip.reg;
                        let ours = sound.bus.read_io(port);
                        if ours != value {
                            wrong_reads.push(format!(
                                "frame {frame} clock {stamp}: port {port:04x} register \
                                 {selected:02x} is {ours:02x}, in MAME {value:02x}"
                            ));
                        }
                    }
                    _ => sound.reset_chip(),
                }
            }
            b'V' => {
                frame = data.long();
                assert_eq!(frame, (frames.len() as u32 + 1) * plan.stride);
                data.words(&mut video.registers);
                data.words(&mut video.latched_zoom);
                data.words(&mut video.bg);
                data.words(&mut video.text);
                data.words(&mut video.rows);
                data.words(&mut video.palette);
                data.words(&mut video.sprites);
                video.render(true, &mut rgba);
            }
            b'M' => {
                work = vec![0; 65536];
                data.words(&mut work);
            }
            b'P' => {
                let reference = data.take(PIXELS * 4);
                frames.push(compare_image(frame, &rgba, reference));
                publish(Shot {
                    frame,
                    image: reference.to_vec(),
                    work: std::mem::take(&mut work),
                });
            }
            b'E' => break,
            // MAME prints companion chip commands it does not know.
            other => panic!("{name} {frame}: unexpected MAME output {other:#04x}"),
        }
    }
    advance(&mut sound, &mut now, u64::from(plan.frames) * FRAME_TICKS);
    let rust = bins(&sound.pcm);
    assert_eq!(frames.len() as u32, plan.frames / plan.stride);
    assert_eq!(polls, plan.frames);
    if waves {
        let label = match controls {
            Controls::Stage1(action) => format!("{action:?}"),
            _ => "stages".into(),
        };
        actions::compare_wave(name, &label, plan.split, &speaker, &sound.pcm);
        println!(
            "PORTS\t{name}\t{label}\t{polls}\t{reads}\t{}",
            wrong_reads.len()
        );
        assert!(reads > 0, "{name} {label} sound readback");
    }
    assert!(
        native.len().abs_diff(rust.len()) < 100,
        "incomplete speaker data"
    );
    Report {
        frames,
        native,
        rust,
        writes: Some(writes),
        wrong_reads,
    }
}

fn stats(data: &[(f64, f64)]) -> (usize, f64, f64) {
    let active = data.iter().filter(|(s, _)| *s >= 1e-6).count();
    let db = 10.
        * (data.iter().map(|b| b.0).sum::<f64>() / data.len() as f64)
            .max(1e-12)
            .log10();
    let pk = 20.
        * data
            .iter()
            .map(|b| b.1)
            .fold(0., f64::max)
            .max(1e-6)
            .log10();
    (active, db, pk)
}
fn corr(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let n = a.len() as f64;
    let (mut x, mut y, mut xx, mut yy, mut xy) = (0., 0., 0., 0., 0.);
    for (u, v) in a.iter().zip(b) {
        let (l, r) = (u.0.sqrt(), v.0.sqrt());
        x += l;
        y += r;
        xx += u.0;
        yy += v.0;
        xy += l * r;
    }
    (xy * n - x * y)
        / ((xx * n - x * x) * (yy * n - y * y))
            .max(f64::EPSILON)
            .sqrt()
}
impl Report {
    fn print(&self, plan: &Plan, name: &str, control: &str) {
        let rust = windows_20ms(&self.rust);
        let native = windows_20ms(&self.native);
        for &(phase, lo, hi) in &[("all", 0, plan.frames), ("play", plan.split, plan.frames)] {
            // Timestamp each 20 ms interval by its trailing edge.
            let bin = |n: u32| (u64::from(n) * FRAME_TICKS / 200000) as usize;
            let range = bin(lo)..bin(hi).min(rust.len()).min(native.len());
            let r = &rust[range.clone()];
            let m = &native[range.clone()];
            let (ra, rv, rp) = stats(r);
            let (ma, mv, mp) = stats(m);
            let cc = corr(r, m);
            let (mut count, mut exact, mut errors, mut total) = (0, 0, 0, 0);
            for &(n, _, diff, sum) in &self.frames {
                if n > lo && n <= hi {
                    count += 1;
                    exact += usize::from(diff == 0);
                    errors += diff;
                    total += sum;
                }
            }
            let mae = total as f64 / (3 * PIXELS * count) as f64;
            let mismatch_pct = 100. * errors as f64 / (PIXELS * count) as f64;
            let kind = if self.writes.is_some() {
                "PGM"
            } else {
                "BOARD"
            };
            println!(
                "{kind}\t{name}\t{control}\t{phase}\t{count}\t{exact}\t{mismatch_pct:.6}\t{mae:.6}\t{}\t{ra}\t{ma}\t{rv:.4}\t{mv:.4}\t{rp:.4}\t{mp:.4}\t{cc:.7}\t{}",
                r.len(),
                self.writes.unwrap_or_default()
            );
            let (at, gap) = worst_tenth(r, m);
            println!("LEVEL\t{kind}\t{name}\t{control}\t{phase}\t{gap:.4}\t{at:.1}");
            if let Some((n, _, _, _)) = self
                .frames
                .iter()
                .find(|(n, _, diff, _)| *n > lo && *diff != 0)
            {
                eprintln!("{kind} {name} {control} {phase} first differing image at {n}");
            }
            assert_eq!(
                count, exact,
                "{name} {control} {phase}: {kind} image mismatch"
            );
            assert!(
                ra > 0 && ma > 0 && (rv - mv).abs() < 0.1 && cc > 0.99,
                "{name} {control} {phase}: ICS2115 level or timing"
            );
        }
        for read in &self.wrong_reads {
            eprintln!("{name} {control} {read}");
        }
        assert!(self.wrong_reads.is_empty(), "{name} {control} readback");
    }
}

/// The largest level difference in any 100 ms, and the second it starts at.
/// A mean over minutes would hide a single missing sound effect. Levels
/// below -60 dBFS count as silence.
fn worst_tenth(a: &[(f64, f64)], b: &[(f64, f64)]) -> (f64, f64) {
    let db = |w: &[(f64, f64)]| 10. * (w.iter().map(|b| b.0).sum::<f64>() / 5.).max(1e-6).log10();
    let mut worst = (0., 0.);
    for (n, (x, y)) in a
        .as_chunks::<5>()
        .0
        .iter()
        .zip(b.as_chunks::<5>().0)
        .enumerate()
    {
        let gap = (db(x) - db(y)).abs();
        if gap > worst.1 {
            worst = (n as f64 / 10., gap);
        }
    }
    worst
}

// No settings or NVRAM from previous games. The stream stays in memory.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn capture(
    mame: &str,
    rompath: &str,
    name: &str,
    plan: &Plan,
    controls: Controls,
    loader: &RomSetLoader,
) -> Report {
    let dir = env::temp_dir().join(format!(
        "rmame-pgm-reference-{}-{:?}-{name}",
        std::process::id(),
        std::thread::current().id()
    ));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).unwrap();
    let scratch = Scratch(dir);
    let mut child = Command::new(mame)
        .current_dir(&scratch.0)
        .env("HOME", &scratch.0)
        .env("SDL_VIDEODRIVER", "dummy")
        .env("SDL_AUDIODRIVER", "dummy")
        .env("PGM_TRACE_FRAMES", plan.frames.to_string())
        .env("PGM_TRACE_INPUT", controls.switches(plan, name))
        .env(
            "PGM_TRACE_SHIELD",
            controls.shield(name).map_or(String::new(), |s| {
                format!("{PLAY_FROM} {} {} {}", s.address, s.value, s.below)
            }),
        )
        .env(
            "PGM_TRACE_MIX",
            match plan.interrupts {
                Interrupts::Late => "",
                Interrupts::OnTime => "line",
            },
        )
        .env("PGM_TRACE_STRIDE", plan.stride.to_string())
        .args([
            name,
            "-noreadconfig",
            "-nowriteconfig",
            "-nonvram_save",
            "-rompath",
            rompath,
            "-skip_gameinfo",
            "-video",
            "none",
            "-sound",
            "none",
            "-nothrottle",
            "-samplerate",
            "48000",
            "-noautoframeskip",
            "-frameskip",
            "0",
            "-autoboot_delay",
            "0",
            "-autoboot_script",
            concat!(env!("CARGO_MANIFEST_DIR"), "/src/reference/observe.lua"),
            "-snapview",
            "native",
            "-snapsize",
            "224x448",
            "-nomaximize",
            "-window",
            "-seconds_to_run",
            // Leave time to spare. The script ends the run by itself.
            &(plan.frames / 59 + 13).to_string(),
        ])
        .stdout(Stdio::piped())
        .stderr(fs::File::create(scratch.0.join("mame.log")).unwrap())
        .spawn()
        .expect("launch MAME");
    let mut pipe = child.stdout.take().unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        measure(plan, name, &mut pipe, loader, controls)
    }));
    if result.is_err() {
        let _ = child.kill();
    } else {
        // MAME can print average speed after the binary stream terminator.
        io::copy(&mut pipe, &mut io::sink()).unwrap();
    }
    let status = child.wait().unwrap();
    if !status.success() {
        eprintln!(
            "{name}: MAME {status}\n{}",
            fs::read_to_string(scratch.0.join("mame.log")).unwrap_or_default()
        );
    }
    let report = result.unwrap_or_else(|error| std::panic::resume_unwind(error));
    assert!(status.success());
    report
}

fn reference_env() -> (RomSetLoader, String, String) {
    const {
        assert!(
            cfg!(target_endian = "little"),
            "MAME snapshot comparison requires a little-endian host"
        )
    };
    let loader =
        RomSetLoader::from_rompath_str(&env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH"));
    let rompath = loader
        .search_dirs()
        .iter()
        .map(|d| std::path::absolute(d).unwrap().to_str().unwrap().to_owned())
        .collect::<Vec<_>>()
        .join(";");
    let mame = env::var("MAME").unwrap_or_else(|_| "mame".to_owned());
    let version = Command::new(&mame)
        .arg("-version")
        .output()
        .expect("MAME 0.289 required");
    assert_eq!(
        String::from_utf8_lossy(&version.stdout)
            .split_whitespace()
            .next(),
        Some("0.289")
    );
    (loader, rompath, mame)
}

#[test]
#[ignore = "requires local PGM archives and MAME 0.289"]
fn compare_devices() {
    let (loader, rompath, mame) = reference_env();
    let selected = env::var("RMAME_PGM_SETS").unwrap_or_else(|_| "ket espgal ddpdojp".into());
    let names: Vec<_> = if selected == "all" {
        PGM_MACHINES
            .iter()
            .filter(|m| !m.is_bios)
            .map(|m| m.short_name)
            .collect()
    } else {
        selected.split_whitespace().collect()
    };
    assert!(!names.is_empty());
    for name in names {
        assert!(
            find_pgm_machine(name).is_some_and(|m| !m.is_bios),
            "unknown PGM title {name}"
        );
        let plan = Plan::for_set(name);
        let run = |controls| capture(&mame, &rompath, name, &plan, controls, &loader);
        let (active, idle) = std::thread::scope(|scope| {
            let active = scope.spawn(|| run(Controls::Active));
            let idle = run(Controls::Released);
            (active.join().unwrap(), idle)
        });
        active.print(&plan, name, "active");
        idle.print(&plan, name, "released");
        let mut early = 0;
        let mut late = 0;
        for (&(n, a, _, _), &(_, b, _, _)) in active.frames.iter().zip(&idle.frames) {
            if a != b {
                if n <= plan.split {
                    early += 1;
                } else {
                    late += 1;
                }
            }
        }
        println!(
            "BRANCH\t{name}\t{}\t{}\t{early}\t{late}",
            plan.split, plan.frames
        );
        assert!(
            early == 0 && late > 0,
            "{name}: could not isolate an input response"
        );
    }
}
fn bins(pcm: &[i16]) -> Vec<(f64, f64)> {
    // One millisecond at 48 kHz, two identical output channels.
    pcm.as_chunks::<96>()
        .0
        .iter()
        .map(|bin| levels(bin.iter().map(|&v| f64::from(v) / 32768.)))
        .collect()
}

fn levels(samples: impl ExactSizeIterator<Item = f64>) -> (f64, f64) {
    let count = samples.len() as f64;
    let mut energy = 0.;
    let mut peak = 0_f64;
    for f in samples {
        energy += f * f;
        peak = peak.max(f.abs());
    }
    (energy / count, peak)
}

fn windows_20ms(data: &[(f64, f64)]) -> Vec<(f64, f64)> {
    data.as_chunks::<20>()
        .0
        .iter()
        .map(|window| {
            (
                window.iter().map(|b| b.0).sum::<f64>() / 20.,
                window.iter().map(|b| b.1).fold(0., f64::max),
            )
        })
        .collect()
}
