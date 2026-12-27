//! Compare the two physical output devices using display RAM and sound chip
//! events from MAME. For playable boards also run a separate Rust machine
//! with just the original ROMs and the same input schedule. No MAME dependency
//! is linked to the player.
mod actions;

use super::{
    PGM_MACHINES, PgmSupport, find_pgm_machine,
    sound::Sound,
    tests::joystick,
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
};

const FRAME_TICKS: u32 = 640 * 264;
const PIXELS: usize = WIDTH * HEIGHT;
// The short run samples 800 frames of alternate input after a common cold
// start. The extended run also covers game over and the return to attract mode.
struct Plan {
    split: u32,
    frames: u32,
    stride: u32,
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
            }
        } else {
            Self {
                split,
                frames: split + 800,
                stride: 30,
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Controls {
    Active,
    Released,
    Stage1(actions::Action),
}

impl Controls {
    fn input(self, plan: &Plan, n: u32) -> ArcadeInput {
        match self {
            Self::Active => joystick(n, plan.split, false),
            Self::Released => joystick(n, plan.split, true),
            Self::Stage1(action) => action.input(n),
        }
    }

    // Encode the logical switches independently of the Rust port layout.
    // The probe returns MAME's physical connector readings for comparison.
    fn switches(self, plan: &Plan) -> String {
        let mut result = String::with_capacity(plan.frames as usize * 3);
        for n in 1..=plan.frames {
            let p = self.input(plan, n).p1;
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

const MAGIC: &[u8] = b"PGM-test-v2\n";

// A full 7200-frame run carries over 3 GB through the pipe. Only the
// current image, device state and numerical comparisons need to live on.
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
}
fn advance(sound: &mut Sound, now: &mut u32, to: u32) {
    while *now < to {
        let advance = (to - *now).min(160);
        sound.advance(advance);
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

fn measure(
    plan: &Plan,
    name: &str,
    input: impl Read,
    loader: &RomSetLoader,
    controls: Controls,
) -> Report {
    let mut game = (crate::support(name) == Some(PgmSupport::Game))
        .then(|| crate::instantiate_pgm_machine(name, loader).unwrap());
    if let Some(game) = &mut game {
        // Compare like for like: only MAME delays voice interrupts.
        game.bus.sound.bus.chip.batch = Some(0);
    }
    let mut board_frames = Vec::new();
    let mut pcm = Vec::new();

    let meta = find_pgm_machine(name).unwrap();
    let mut roms = loader.load_verified(meta).expect("verify local ROMs");
    let mut video = Video::new(
        roms.take_region("igs023").unwrap(),
        roms.take_region("igs023:sprcol").unwrap(),
        roms.take_region("igs023:sprmask").unwrap(),
    );
    let mut sound = Sound::new(roms.take_region("ics").unwrap());
    drop(roms);
    let mut rgba = vec![0; PIXELS * 4];
    let mut data = Data {
        reader: BufReader::new(input),
        buffer: vec![0; 4 * PIXELS],
    };
    assert_eq!(data.take(MAGIC.len()), MAGIC);
    let mut now = 0;
    let mut writes = 0;
    let (mut reads, mut wrong_reads) = (0, 0);
    let mut frames = Vec::new();
    let mut native = Vec::new();
    let mut speaker = Vec::new();
    let mut frame = 0;
    let mut polls = 0;
    loop {
        match data.byte() {
            b'A' => {
                let samples = data
                    .take(48 * 4)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| f32::from_le_bytes(*bytes));
                if matches!(controls, Controls::Stage1(_)) {
                    speaker.extend(samples.clone());
                }
                native.push(levels(samples.map(f64::from)));
            }
            b'I' => {
                // The field set by Lua takes effect on the following poll.
                let mut actual = [0; 4];
                data.words(&mut actual);
                let expected = crate::bus::switch_ports(&controls.input(plan, polls), name);
                assert_eq!(actual, expected, "{name} input poll {polls}");
                polls += 1;
            }
            op @ (b'W' | b'R' | b'X') => {
                let stamp = data.long();
                assert!(stamp <= plan.frames * FRAME_TICKS + 640);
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
                        wrong_reads += usize::from(sound.bus.read_io(port) != value);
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
            b'P' => {
                let reference = data.take(PIXELS * 4);
                frames.push(compare_image(frame, &rgba, reference));
                if let Some(game) = &mut game {
                    for n in frame - plan.stride..frame {
                        game.run_frame(&controls.input(plan, n));
                        game.take_audio_samples(&mut pcm);
                    }
                    board_frames.push(compare_image(frame, game.framebuffer_rgba(), reference));
                }
            }
            b'E' => break,
            _ => panic!("unexpected MAME output"),
        }
    }
    advance(&mut sound, &mut now, plan.frames * FRAME_TICKS);
    let rust = bins(&sound.pcm);
    assert_eq!(frames.len() as u32, plan.frames / plan.stride);
    assert_eq!(polls, plan.frames);
    if let Controls::Stage1(action) = controls {
        actions::compare_wave(name, action, &speaker, &sound.pcm);
        println!("PORTS\t{name}\t{action:?}\t{polls}\t{reads}\t{wrong_reads}");
        assert!(
            reads > 0 && wrong_reads == 0,
            "{name} {action:?} sound readback"
        );
    }
    assert!(
        native.len().abs_diff(rust.len()) < 100,
        "incomplete speaker data"
    );
    if let Some(mut game) = game {
        for n in (plan.frames / plan.stride) * plan.stride..plan.frames {
            game.run_frame(&controls.input(plan, n));
            game.take_audio_samples(&mut pcm);
        }
        let full = Report {
            frames: board_frames,
            native: native.clone(),
            rust: bins(&pcm),
            writes: None,
        };
        assert_eq!(full.rust.len(), rust.len());
        full.print(
            plan,
            name,
            if matches!(controls, Controls::Released) {
                "released"
            } else {
                "active"
            },
        );
    }
    Report {
        frames,
        native,
        rust,
        writes: Some(writes),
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
            let bin = |n: u32| ((n as u64 * FRAME_TICKS as u64) / 200000) as usize;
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
    }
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
        .env("PGM_TRACE_INPUT", controls.switches(plan))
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
            "135",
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
