//! Black-box timed input comparison. See tools/rmame-compare/README.md.
mod controls;
mod metrics;
mod reference;

use anyhow::{Context, Result, ensure};
use metrics::{Audio, Trace, Video};
use rmame_core::{ArcadeInput, Machine, PlatformKind, RomSetLoader};
use std::{env, path::Path};

#[derive(Clone, Copy)]
struct Plan {
    frames: usize,
    coin: usize,
    start: usize,
    split: usize,
    stride: usize,
    cv1000: bool,
    qualification_pad: bool,
    set: &'static str,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            frames: 3300,
            coin: 1240,
            start: 1305,
            split: 2460,
            stride: 3,
            cv1000: false,
            qualification_pad: false,
            set: "",
        }
    }
}

struct Target<'a> {
    name: &'a str,
    platform: PlatformKind,
    rotation: u32,
    size: (u32, u32),
    plan: Plan,
    rompath: &'a str,
    mame: &'a str,
}

impl Target<'_> {
    fn rust(&self, idle: bool) -> Result<Trace> {
        let loader = RomSetLoader::from_rompath_str(self.rompath);
        let mut machine: Box<dyn Machine> = match self.platform {
            PlatformKind::NeoGeo => Box::new(rmame_neogeo::instantiate_neogeo_machine(
                self.name, &loader,
            )?),
            PlatformKind::Cave => {
                Box::new(rmame_cave::instantiate_cave_machine(self.name, &loader)?)
            }
            PlatformKind::Cv1000 => Box::new(rmame_cv1000::instantiate_cv1000_machine(
                self.name, &loader,
            )?),
            _ => anyhow::bail!("unsupported comparison platform"),
        };
        let mut trace = Trace::default();
        let mut pcm = Vec::new();
        let mut bin = Audio::default();
        let mut count = 0;
        for n in 1..=self.plan.frames {
            machine.run_frame(&self.plan.input(n, idle));
            if n % self.plan.stride == 0 {
                ensure!(machine.screen_size() == self.size, "unexpected screen size");
                trace
                    .video
                    .push(Video::sample(machine.framebuffer_rgba(), self.size));
            }
            pcm.clear();
            machine.take_audio_samples(&mut pcm);
            let (pairs, trailing) = pcm.as_chunks::<2>();
            ensure!(trailing.is_empty(), "incomplete stereo sample");
            for pair in pairs {
                let l = f64::from(pair[0]) / 32768.0;
                let r = f64::from(pair[1]) / 32768.0;
                bin.power += (l * l + r * r) * 0.5;
                let top = l.abs().max(r.abs());
                bin.peak = bin.peak.max(top);
                bin.rails += usize::from(top >= 32767.0 / 32768.0);
                count += 1;
                if count == 960 {
                    bin.power /= 960.0;
                    trace.audio.push(bin);
                    bin = Audio::default();
                    count = 0;
                }
            }
        }
        trace.period =
            (trace.audio.len() * 960 + count) as f64 / (48000.0 * self.plan.frames as f64);
        Ok(trace)
    }

    fn run(&self, single: bool, windows: bool) -> Result<()> {
        let rust = self.rust(false)?;
        let mame = self.reference(false)?;
        let baseline = if single {
            None
        } else {
            Some((self.rust(true)?, self.reference(true)?))
        };
        metrics::report(self, rust, mame, baseline, windows)
    }
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mut plan = Plan::default();
    let mut single = false;
    let mut windows = false;
    let mut names = vec![];
    while let Some(arg) = args.next() {
        let mut number = || -> Result<usize> { Ok(args.next().context("missing value")?.parse()?) };
        match arg.as_str() {
            "--single" => single = true,
            "--windows" => windows = true,
            "--qualification-pad" => plan.qualification_pad = true,
            "--frames" => plan.frames = number()?,
            "--coin" => plan.coin = number()?,
            "--start" => plan.start = number()?,
            "--split" => plan.split = number()?,
            "--stride" => plan.stride = number()?,
            _ if arg.starts_with('-') => anyhow::bail!("unknown option {arg}"),
            _ => names.push(arg),
        }
    }
    ensure!(
        !names.is_empty(),
        "usage: compare [--single] [--windows] [--qualification-pad] [--frames N] [--coin N] [--start N] [--split N] [--stride N] SET ..."
    );
    ensure!(
        (1..=30).contains(&plan.stride)
            && plan.coin > 0
            && plan.coin < plan.start
            && plan.start < plan.split
            && plan.split < plan.frames
            && plan.frames <= 36000
            && plan.coin + 6 < plan.start
            && plan.start + 65 < plan.split
            && plan.split + 90 <= plan.frames,
        "invalid input schedule"
    );
    let rompath = env::var("RMAME_ROMPATH")
        .context("set RMAME_ROMPATH to semicolon-separated ROM directories")?
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| std::path::absolute(Path::new(s)).map(|p| p.to_string_lossy().into_owned()))
        .collect::<std::io::Result<Vec<_>>>()?
        .join(";");
    ensure!(!rompath.is_empty(), "empty ROM path");
    let mame = env::var("MAME").unwrap_or_else(|_| "mame".into());
    reference::check_version(&mame)?;
    println!("{}", metrics::HEADER);
    let mut failed = 0;
    for name in names {
        let Some(meta) = rmame_neogeo::find_neogeo_machine(&name)
            .or_else(|| rmame_cave::find_cave_machine(&name))
            .or_else(|| rmame_cv1000::find_cv1000_machine(&name))
        else {
            eprintln!("{name}: no registered matching board");
            failed += 1;
            continue;
        };
        let cv1000 = meta.platform == PlatformKind::Cv1000;
        ensure!(
            !plan.qualification_pad || meta.platform == PlatformKind::NeoGeo,
            "the qualification pad is for Neo Geo joystick sets"
        );
        ensure!(
            !cv1000 || (plan.coin, plan.start) == (1240, 1305),
            "CV1000 uses a fixed, repeated coin/start schedule"
        );
        let target = Target {
            name: meta.short_name,
            platform: meta.platform,
            rotation: if cv1000 && meta.screen_width == 240 {
                270
            } else {
                rmame_cave::cave_hardware(&name).map_or(0, |hw| hw.rotation)
            },
            size: (meta.screen_width, meta.screen_height),
            plan: plan.for_set(meta.short_name, cv1000)?,
            rompath: &rompath,
            mame: &mame,
        };
        if let Err(err) = target.run(single, windows) {
            eprintln!("{name}: {err:#}");
            failed += 1;
        }
    }
    ensure!(failed == 0, "{failed} comparison(s) failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_switches_before_control_split() {
        for cv1000 in [false, true] {
            let plan = Plan {
                cv1000,
                ..Plan::default()
            };
            for n in 1..plan.split {
                assert_eq!(plan.switches(n, false), plan.switches(n, true));
            }
            for n in plan.split..=plan.frames {
                assert_eq!(plan.switches(n, true), 0);
            }
            assert_ne!(plan.switches(plan.split, false), 0);
        }
    }

    #[test]
    fn credit_start_and_first_action_use_one_based_frames() {
        let plan = Plan::default();
        assert!(!plan.input(1239, false).p1.coin);
        assert!(plan.input(1240, false).p1.coin);
        assert!(plan.input(1245, false).p1.coin);
        assert!(!plan.input(1246, false).p1.coin);
        assert!(plan.input(1305, false).p1.start);
        let split = plan.input(2460, false).p1;
        assert!(split.right && split.buttons[1]);
        let cv = Plan {
            cv1000: true,
            ..plan
        };
        assert!(!cv.input(239, false).p1.start);
        assert!(cv.input(255, false).p1.start);
        assert!(cv.input(360, false).p1.coin);
        assert!(cv.input(330, false).p1.buttons[0]);
    }
}
