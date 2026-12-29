use super::Target;
use crate::metrics::{Audio, Trace, Video};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SCRIPT: &str = include_str!("../../../../tools/rmame-compare/reference.lua");

pub fn check_version(command: &str) -> Result<()> {
    let version = Command::new(command)
        .args(["-noreadconfig", "-version"])
        .output()?;
    let out = String::from_utf8(version.stdout)?;
    ensure!(
        version.status.success() && out.split_whitespace().next() == Some("0.289"),
        "MAME 0.289 required, got {out}"
    );
    Ok(())
}

struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Target<'_> {
    pub fn reference(&self, idle: bool) -> Result<Trace> {
        let dir = std::path::absolute(std::env::temp_dir())?
            .join(format!("rmame-compare-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let _work = Work(dir.clone());

        let p = self.plan;
        let mut plan = BufWriter::new(File::create(dir.join("plan"))?);
        writeln!(
            plan,
            "{} {} {} {} {}",
            p.frames, p.stride, self.rotation, self.size.0, self.size.1
        )?;
        for n in 1..=p.frames {
            writeln!(plan, "{}", p.switches(n, idle))?;
        }
        plan.flush()?;

        let mut command = Command::new(self.mame);
        let log = File::create(dir.join("log"))?;
        command
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("XDG_CONFIG_HOME", &dir)
            .env("SDL_AUDIODRIVER", "dummy")
            .env("SDL_VIDEODRIVER", "dummy")
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .arg(self.name)
            .args([
                "-noreadconfig",
                "-nowriteconfig",
                "-nvram_directory",
                "local-nvram",
                "-rompath",
                self.rompath,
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
                "-numprocessors",
                "1",
                "-autoboot_delay",
                "0",
                "-autoboot_script",
                "probe.lua",
            ]);
        if self.platform == rmame_core::PlatformKind::NeoGeo {
            command.args(["-bios", "euro"]);
        }
        let initialize = p.requires_initialization();
        command.arg(if initialize {
            "-nvram_save"
        } else {
            "-nonvram_save"
        });
        let mut run = || -> Result<()> {
            let mut child = command.spawn()?;
            let start = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if start.elapsed() > Duration::from_secs(45 + p.frames as u64 / 50) {
                    let _ = child.kill();
                    child.wait()?;
                    bail!("MAME timed out: {}", fs::read_to_string(dir.join("log"))?);
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            if !status.success() {
                bail!(
                    "MAME exited {status}: {}",
                    fs::read_to_string(dir.join("log"))?
                );
            }
            Ok(())
        };
        if initialize {
            // Match CaveMachine::initialize_backup using firmware cold boots
            // and a private NVRAM directory that is removed with the run.
            fs::write(
                dir.join("probe.lua"),
                "local m=manager.machine; emu.wait(450*m.screens:at(1).frame_period); m:exit()",
            )?;
            run()?;
            run()?;
            ensure!(
                dir.join("local-nvram").is_dir(),
                "missing cabinet initialization"
            );
        }
        fs::write(dir.join("probe.lua"), SCRIPT)?;
        run()?;
        File::open(dir.join("metrics"))
            .context("missing reference report")
            .and_then(|file| parse(BufReader::new(file), p.frames, p.stride))
            .with_context(|| fs::read_to_string(dir.join("log")).unwrap_or_default())
    }
}

fn parse(reader: impl BufRead, frames: usize, stride: usize) -> Result<Trace> {
    let mut trace = Trace::default();
    let mut complete = false;
    for line in reader.lines() {
        let line = line?;
        let mut words = line.split_ascii_whitespace();
        let mut next = || words.next().context("short metric row");
        match next()? {
            "P" => trace.period = next()?.parse()?,
            "A" => trace.audio.push(Audio {
                power: next()?.parse()?,
                peak: next()?.parse()?,
                rails: next()?.parse()?,
            }),
            "V" => {
                ensure!(
                    next()?.parse::<usize>()? == (trace.video.len() + 1) * stride,
                    "unexpected frame"
                );
                let mut video = Video {
                    hud: next()?.parse()?,
                    field: next()?.parse()?,
                    cells: [0; 48],
                };
                for cell in &mut video.cells {
                    *cell = next()?.parse()?;
                }
                trace.video.push(video);
            }
            "END" => complete = true,
            _ => bail!("invalid metric row"),
        }
        ensure!(words.next().is_none(), "trailing metric data");
    }
    ensure!(
        complete && trace.video.len() == frames / stride,
        "incomplete video measurements"
    );
    let expected = (frames as f64 * trace.period / 0.02) as usize;
    ensure!(
        trace.audio.len().abs_diff(expected) <= 2 && expected > 0,
        "speaker stream has {} bins, expected {expected}",
        trace.audio.len()
    );
    Ok(trace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_short_missing_or_out_of_order_streams() {
        let valid = format!(
            "P 0.02\n{}V 6 0 0{}\nEND\n",
            "A 0 0 0\n".repeat(6),
            " 0".repeat(48)
        );
        assert!(parse(valid.as_bytes(), 6, 6).is_ok());
        for malformed in [
            valid.replace("END", "ERROR"),
            valid.replace("V 6", "V 5"),
            valid.replace("A 0 0 0\n", ""),
            valid.replace("V 6 0", "V 6"),
        ] {
            assert!(parse(malformed.as_bytes(), 6, 6).is_err());
        }
    }
}
