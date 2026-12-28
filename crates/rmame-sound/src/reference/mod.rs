//! Compares every sample the chips make with ymfm, the library that MAME uses.
//!
//! A stream holds the kind of chip, two sample ROMs with their lengths, and
//! records of the samples to wait, a port and a value. ymfm.cpp plays it on
//! ymfm. Here it plays on the same calls that a machine makes.

use crate::{Ym2151, Ym2610};
use rmame_core::crc32_ieee;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

mod streams;

const HOST_RATE: u32 = 48_000;

/// Runs a chip for some of its samples, and takes the host samples due by then.
fn wait(samples: u32, clocks: u64, host: u64, time: &mut u64, mut tick: impl FnMut(bool)) {
    for _ in 0..samples {
        tick(false);
        *time += clocks * u64::from(HOST_RATE);
        while *time >= host {
            *time -= host;
            tick(true);
        }
    }
}

fn play(stream: &[u8]) -> Vec<i16> {
    let (&kind, mut rest) = stream.split_first().unwrap();
    let mut take = |count: usize| {
        let (part, tail) = rest.split_at(count);
        rest = tail;
        part
    };
    let number = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap());
    let roms = [(); 2].map(|()| {
        let size = number(take(4));
        take(size as usize).to_vec()
    });
    let mut records = std::iter::from_fn(|| {
        let record = take(6);
        Some((number(&record[..4]), record[4], record[5]))
    });
    let mut time = 0;
    if kind == 1 {
        let clock = 3_579_545;
        let mut chip = Ym2151::new(clock, HOST_RATE);
        loop {
            let (samples, port, data) = records.next().unwrap();
            wait(samples, 64, clock.into(), &mut time, |host| match host {
                true => drop(chip.generate_sample()),
                false => chip.tick_timers(64),
            });
            if port == 0xff {
                chip.generate_sample();
                return chip.stream.log.concat();
            }
            chip.write(port, data);
        }
    }
    let [a, b] = roms;
    let mut chip = Ym2610::new(a, b, HOST_RATE);
    loop {
        let (samples, port, data) = records.next().unwrap();
        wait(samples, 144, 8_000_000, &mut time, |host| match host {
            true => drop(chip.generate_sample()),
            false => chip.tick_timers(72),
        });
        if port == 0xff {
            chip.generate_sample();
            return chip.stream.log.concat();
        }
        chip.write(port, data);
    }
}

/// The reference program, built once for each test in its own directory.
struct Reference {
    folder: PathBuf,
}

impl Drop for Reference {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Reference {
    fn new(test: &str) -> Self {
        let source = PathBuf::from(
            env::var_os("YMFM_SOURCE").expect("YMFM_SOURCE names the src folder of ymfm"),
        );
        let folder = env::temp_dir().join(format!("rmame-{test}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let reference = Self { folder };
        let parts = ["ymfm_opm", "ymfm_opn", "ymfm_adpcm", "ymfm_ssg"];
        let built = Command::new("c++")
            .args(["-std=c++17", "-O2", "-DNDEBUG", "-I"])
            .arg(&source)
            .arg("-o")
            .arg(reference.program())
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/reference/ymfm.cpp"
            ))
            .args(parts.map(|part| source.join(part).with_extension("cpp")))
            .status();
        assert!(built.expect("a C++ compiler is required").success());
        reference
    }

    fn program(&self) -> PathBuf {
        self.folder.join("ymfm")
    }

    fn play(&self, stream: &[u8]) -> Vec<i16> {
        let mut child = Command::new(self.program())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let output = std::thread::scope(|scope| {
            scope.spawn(move || input.write_all(stream).unwrap());
            child.wait_with_output().unwrap()
        });
        assert!(output.status.success());
        let (values, []) = output.stdout.as_chunks::<2>() else {
            panic!("half a value");
        };
        values.iter().map(|v| i16::from_le_bytes(*v)).collect()
    }

    fn compare(&self, name: &str, stream: &[u8]) -> Vec<i16> {
        let (expected, mut actual) = (self.play(stream), play(stream));
        // The last host sample can ask for more than the stream covers.
        assert!(actual.len() >= expected.len(), "{name}: sound is missing");
        actual.truncate(expected.len());
        let width = if stream[0] == 1 { 2 } else { 3 };
        if let Some(at) = expected.iter().zip(&actual).position(|(a, b)| a != b) {
            let wrong = expected.iter().zip(&actual).filter(|(a, b)| a != b).count();
            let from = at / width * width;
            panic!(
                "{name}: {wrong} of {} values differ, first at sample {} of the chip: {:?} not {:?}",
                expected.len(),
                at / width,
                &actual[from..from + width],
                &expected[from..from + width],
            );
        }
        let peak = expected.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        println!(
            "{name}: {} samples equal, peak {peak}",
            expected.len() / width
        );
        expected
    }
}

fn checksum(sound: &[i16]) -> u32 {
    crc32_ieee(
        &sound
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

/// Checksums of what ymfm made of the written streams.
#[test]
fn written_streams_sound_as_recorded() {
    for (name, stream, expected) in streams::all() {
        let mut sound = play(&stream);
        sound.truncate(streams::values(&stream));
        assert_eq!(checksum(&sound), expected, "{name}");
    }
}

#[test]
#[ignore = "requires the ymfm sources and a C++ compiler"]
fn written_streams_match_ymfm() {
    let reference = Reference::new("streams");
    let mut stale = false;
    for (name, stream, expected) in streams::all() {
        let sound = reference.compare(&name, &stream);
        assert_eq!(sound.len(), streams::values(&stream));
        stale |= checksum(&sound) != expected;
        println!("    {name}: 0x{:08x}", checksum(&sound));
    }
    assert!(!stale, "update the checksums");
}

/// Records some minutes of play in MAME and plays them on both.
#[test]
#[ignore = "requires MAME, the ymfm sources, a C++ compiler and RMAME_ROMPATH"]
fn games_match_ymfm() {
    let reference = Reference::new("games");
    let roms = env::var("RMAME_ROMPATH").expect("RMAME_ROMPATH");
    let games = env::var("RMAME_YM_SETS")
        .unwrap_or_else(|_| "sf2 ffight ghouls mslug kof97 samsho2".into());
    let frames = env::var("RMAME_YM_FRAMES").unwrap_or_else(|_| "5400".into());
    let record = |game: &str| {
        let home = reference.folder.join(game);
        fs::create_dir(&home).unwrap();
        let file = home.join("stream");
        let status = Command::new(env::var("RMAME_MAME").unwrap_or_else(|_| "mame".into()))
            .current_dir(&home)
            .env("HOME", &home)
            .env("SDL_VIDEODRIVER", "dummy")
            .env("SDL_AUDIODRIVER", "dummy")
            .env("YM_STREAM", &file)
            .env("YM_FRAMES", &frames)
            .args([game, "-rompath", &roms, "-autoboot_delay", "0"])
            .args(["-noreadconfig", "-nowriteconfig", "-nonvram_save"])
            .args(["-skip_gameinfo", "-video", "none", "-sound", "none"])
            .args(["-nothrottle", "-autoboot_script"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/reference/record.lua"))
            .stdout(Stdio::null())
            .status();
        assert!(status.expect("MAME is required").success(), "{game}");
        reference.compare(game, &fs::read(file).unwrap());
    };
    std::thread::scope(|scope| {
        for game in games.split_whitespace() {
            scope.spawn(move || record(game));
        }
    });
}
