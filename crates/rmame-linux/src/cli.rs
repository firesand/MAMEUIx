//! Five commands instead of a page of switches. Anything that isn't a command
//! is the name of a game, or words from its title.
use crate::catalog;
use crate::settings::{self, Settings};
use anyhow::{Context, Result, bail, ensure};
use rmame_catalog::{Check, Game, Query, Support, parse_years};
use rmame_core::{
    ArcadeInput, Machine, MachineMetadata, RomAuditEntry, RomAuditStatus, RomSetLoader,
};
use std::io::Write;

const VERSION: &str = concat!("rmame ", env!("CARGO_PKG_VERSION"));
const COMMANDS: [&str; 5] = ["games", "show", "check", "set", "help"];

const HELP: &str = "\
Play       rmame ketsui              a set name, or words from the title
Find       rmame games cave 1995-2003
           Narrow with words, years, playable, ready, beyond-mame, parents.
           Add all for sets that can't be played, --json for programs.
Details    rmame show ket
Check      rmame check [GAME ...]    test your files, chip by chip
Settings   rmame set                 or: rmame set roms /path/to/roms
           Any setting also works for one run, as in --picture sharp

Player 1   5 credit, 1 start, 3 select, arrows, Z X C V B N or numpad 456/123
Player 2   6 credit, 2 start, 4 select, WASD, G H J K L ;
Gamepad    D-pad or left stick, A B X Y LB RB, Back for credit, Start to play
Mahjong    A-N tiles, Z Pon, X Chi, T Kan, V Ron, Space Reach
Keys       F4 picture, F11 full screen, F5 save, F7 load, P pause,
           F3 reset, 9 service, F2 test, Esc quit

rmame show GAME names the controls of unusual cabinets.";

/// Everything after the program name, sorted into words and switches.
#[derive(Default)]
struct Args {
    words: Vec<String>,
    json: bool,
    mute: bool,
    no_gamepad: bool,
    frames: Option<u32>,
    window_frames: Option<u32>,
    snapshot: Option<String>,
    snapshot_size: Option<(u32, u32)>,
}

/// MAME's spelling of things that exist here under a simpler name.
fn successor(option: &str) -> Option<&'static str> {
    Some(match option {
        "-listxml" | "-lx" => "rmame games all --json",
        "-listfull" | "-ll" | "-listsource" | "-ls" | "-listclones" | "-lc" => "rmame games",
        "-listroms" | "-lr" | "-listcrc" | "-listbios" => "rmame show GAME",
        "-verifyroms" => "rmame check",
        "-showconfig" | "-sc" | "-createconfig" | "-cc" => "rmame set",
        "-showusage" | "-su" => "rmame help",
        "-rompath" | "-rp" => "--roms",
        "-state_directory" => "--saves",
        "-volume" | "-vol" => "--volume",
        "-window" | "-w" | "-maximize" | "-max" => "--fullscreen",
        "-filter" | "-effect" | "-gl_glsl" => "--picture",
        "-keepaspect" | "-ka" | "-aspect" => "--shape",
        "-lowlatency" => "--run-ahead",
        "-nosound" => "--mute",
        _ => return None,
    })
}

fn parse(args: impl IntoIterator<Item = String>, settings: &mut Settings) -> Result<Args> {
    let mut args = args.into_iter();
    let mut parsed = Args::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        let count = |v: String| -> Result<u32> {
            let n = v.parse().ok().filter(|&n| n > 0);
            n.with_context(|| format!("{v:?} is not a frame count"))
        };
        match arg.as_str() {
            "--json" => parsed.json = true,
            "--mute" => parsed.mute = true,
            "--no-gamepad" => parsed.no_gamepad = true,
            // Unattended runs for tests and bug reports.
            "--frames" => parsed.frames = Some(count(value()?)?),
            "--window-frames" => parsed.window_frames = Some(count(value()?)?),
            "--snapshot" => parsed.snapshot = Some(value()?),
            "--snapshot-size" => {
                let size = value()?;
                let sides = size
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                parsed.snapshot_size =
                    Some(sides.with_context(|| format!("{size:?} is not WIDTHxHEIGHT"))?);
            }
            s if s.strip_prefix("--").is_some_and(settings::is_name) => {
                settings.apply(&s[2..], &value()?)?;
            }
            s if s.starts_with('-') && s.len() > 1 => match successor(s) {
                Some(new) => bail!("{s} is MAME's option. Here it is: {new}"),
                None => bail!("unknown option {s}, see rmame help"),
            },
            _ => parsed.words.push(arg),
        }
    }
    Ok(parsed)
}

/// Turn plain words into a search. A word is a filter only when it can't be
/// part of a title, which a test checks against every game.
fn query(words: &[String]) -> (Query, bool) {
    let mut q = Query::default();
    let mut all = false;
    for word in words {
        let w = word.to_lowercase();
        if let Ok(level) = w.parse::<Support>() {
            q.support.push(level);
        } else if w == "ready" {
            q.ready = true;
        } else if w == "beyond-mame" {
            q.beyond_mame = true;
        } else if w == "parents" {
            q.parents_only = true;
        } else if w == "all" {
            all = true;
        } else if let Some(years) = parse_years(&w).ok().filter(|_| w.contains('-')) {
            q.years = Some(years);
        } else {
            q.words.push(w);
        }
    }
    if !all && q.support.is_empty() {
        q.support = vec![Support::Playable, Support::Partial, Support::System];
    }
    (q, all)
}

/// The one game meant by `words`, or the list to choose from.
fn choose(words: &[String], loader: &RomSetLoader) -> Result<Game> {
    let text = words.join(" ");
    if let [word] = words
        && let Ok(mut game) = catalog::game(word)
    {
        catalog::mark_ready(std::slice::from_mut(&mut game), loader);
        return Ok(game);
    }
    let (q, _) = query(words);
    let mut found = catalog::games();
    // Looking up every game takes longer, so only when that is the question.
    if q.ready {
        catalog::mark_ready(&mut found, loader);
    }
    found.retain(|g| q.matches(g));
    ensure!(
        !found.is_empty(),
        "nothing matches {text:?}, try rmame games"
    );
    if !q.ready {
        catalog::mark_ready(&mut found, loader);
    }
    // Revisions of one game: take the main one, or the first you own.
    let family = |g: &Game| g.parent.clone().unwrap_or_else(|| g.id.clone());
    let first = family(&found[0]);
    if found.iter().all(|g| family(g) == first) {
        let best = found
            .iter()
            .position(|g| g.id == first && g.ready == Some(true))
            .or_else(|| found.iter().position(|g| g.ready == Some(true)))
            .or_else(|| found.iter().position(|g| g.id == first));
        return Ok(found.swap_remove(best.unwrap_or(0)));
    }
    let mut list = Vec::new();
    table(&mut list, &found)?;
    bail!(
        "{text:?} could be any of these\n\n{}",
        String::from_utf8(list)?
    )
}

fn table(out: &mut impl Write, games: &[Game]) -> Result<()> {
    let looked_up = games.iter().any(|g| g.ready == Some(true));
    let width = games.iter().map(|g| g.id.len()).max().unwrap_or(0);
    for g in games {
        // A mark in front of the games whose files are in your folders.
        let mark = match (looked_up, g.ready) {
            (true, Some(true)) => "* ",
            (true, _) => "  ",
            _ => "",
        };
        let grade = match g.support {
            _ if g.beyond_mame => "beyond MAME".into(),
            Support::Playable => String::new(),
            s => s.to_string(),
        };
        let line = format!(
            "{mark}{:<width$}  {:<5} {:<60} {grade}",
            g.id, g.year, g.title
        );
        writeln!(out, "{}", line.trim_end())?;
    }
    if looked_up {
        writeln!(out, "\n* found in your ROM folders")?;
    }
    Ok(())
}

fn games(args: &Args, loader: &RomSetLoader, out: &mut impl Write) -> Result<()> {
    let (q, all) = query(&args.words);
    let mut found = catalog::games();
    catalog::mark_ready(&mut found, loader);
    let total = found.len();
    found.retain(|g| q.matches(g));
    if args.json {
        rmame_catalog::write(out, VERSION, &found)?;
        return Ok(());
    }
    table(out, &found)?;
    let count = found.len();
    writeln!(out, "{count} game{}", if count == 1 { "" } else { "s" })?;
    if !all && args.words.is_empty() {
        let rest = total - count;
        writeln!(
            out,
            "{rest} more sets can't be played yet, see rmame games all"
        )?;
    }
    Ok(())
}

fn show(args: &Args, loader: &RomSetLoader, out: &mut impl Write) -> Result<()> {
    ensure!(
        !args.words.is_empty(),
        "which game? For example rmame show ket"
    );
    let mut g = choose(&args.words, loader)?;
    let m = catalog::find(&g.id).context("missing set")?;
    g.roms = catalog::roms(m);
    if args.json {
        return Ok(rmame_catalog::write(out, VERSION, &[g])?);
    }
    writeln!(out, "{}\n{}, {}\n", g.title, g.maker, g.year)?;
    let mut line = |name: &str, text: String| writeln!(out, "{name:<11}{text}");
    line("Set", g.id.clone())?;
    if let Some(parent) = &g.parent {
        line("Version of", parent.clone())?;
    }
    line("Runs", g.support.to_string())?;
    if let Some(mame) = &g.mame {
        let better = if g.beyond_mame {
            ", rmame does better"
        } else {
            ""
        };
        line("In MAME", format!("{mame}{better}"))?;
    }
    if !g.notes.is_empty() {
        line("Notes", g.notes.clone())?;
    }
    if let Some(keys) = catalog::controls(m) {
        line("Controls", keys.into())?;
    }
    for part in &g.simulated {
        line("Simulated", part.clone())?;
    }
    line("Board", g.board.clone())?;
    for (n, d) in g.displays.iter().enumerate() {
        let name = if n == 0 { "Monitor" } else { "" };
        let turn = if d.rotation == 0 {
            String::new()
        } else {
            ", upright".into()
        };
        line(
            name,
            format!("{}x{} at {:.2} Hz{turn}", d.width, d.height, d.refresh_hz),
        )?;
    }
    for (n, c) in g.processors.iter().chain(&g.sound).enumerate() {
        let name = if n == 0 { "Chips" } else { "" };
        line(
            name,
            format!("{} ({}, {:.2} MHz)", c.name, c.role, f64::from(c.hz) / 1e6),
        )?;
    }
    let bytes: usize = g.roms.iter().map(|r| r.size).sum();
    let size = if bytes < 1 << 20 {
        format!("{} KB", bytes >> 10)
    } else {
        format!("{:.1} MB", bytes as f64 / f64::from(1 << 20))
    };
    let found = match g.ready {
        Some(true) => "all found",
        _ => "not all found, see rmame check",
    };
    line("Files", format!("{} chips, {size}, {found}", g.roms.len()))?;
    Ok(())
}

fn check(args: &Args, loader: &RomSetLoader, out: &mut (impl Write + Send)) -> Result<()> {
    let named = !args.words.is_empty();
    let sets = if named {
        let find = |w: &String| catalog::find(w).with_context(|| format!("no set is called {w:?}"));
        args.words.iter().map(find).collect::<Result<Vec<_>>>()?
    } else {
        catalog::machines()
            .filter(|m| !m.is_synthetic_demo)
            .collect()
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    // Good, damaged or incomplete, absent.
    let tally = std::sync::Mutex::new((out, [0usize; 3]));
    // Reading is limited by the disk. A few readers help, many only fight.
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().min(6));
    std::thread::scope(|scope| -> Result<()> {
        let work = || -> Result<()> {
            while let Some(m) = sets.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                let report = inspect(m, loader);
                let mut guard = tally.lock().unwrap();
                let (out, counts) = &mut *guard;
                counts[if report.ok {
                    0
                } else if report.absent {
                    2
                } else {
                    1
                }] += 1;
                if args.json {
                    serde_json::to_writer(&mut *out, &report)?;
                    writeln!(out)?;
                } else if report.ok && named {
                    writeln!(out, "{:<12} good", report.id)?;
                } else if report.absent && named {
                    writeln!(out, "{:<12} not found", report.id)?;
                } else if !report.ok && !report.absent {
                    for name in &report.missing {
                        writeln!(out, "{:<12} {name} is missing", report.id)?;
                    }
                    for problem in &report.wrong {
                        writeln!(out, "{:<12} {problem}", report.id)?;
                    }
                }
            }
            Ok(())
        };
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        threads
            .into_iter()
            .try_for_each(|t| t.join().expect("a checker panicked"))
    })?;
    let (out, [good, bad, absent]) = tally.into_inner().unwrap();
    if !args.json {
        writeln!(
            out,
            "{good} good, {bad} with problems, {absent} not in your ROM folders"
        )?;
    }
    out.flush()?;
    ensure!(
        bad == 0 && (!named || absent == 0),
        "some files need attention"
    );
    Ok(())
}

/// Whether the ROM folders hold nothing of `m` but what other sets share with
/// it, such as the system ROMs. A parent can also have another chip of the
/// same name, which says nothing about `m`.
fn is_absent(m: &MachineMetadata, entries: &[RomAuditEntry], loader: &RomSetLoader) -> bool {
    if loader.has_own(m) {
        return false;
    }
    let sets = [m.clone_of, m.rom_of].map(|set| catalog::find(set?));
    let shared: Vec<_> = sets.iter().flatten().flat_map(|set| set.roms).collect();
    // A system's archive also has versions that only a few games use.
    let system = sets.into_iter().flatten().find(|set| set.is_bios);
    let system = system.map(|set| {
        let within = MachineMetadata {
            short_name: set.short_name,
            clone_of: None,
            rom_of: None,
            ..*m
        };
        loader.audit(&within).entries
    });
    let good = |e: &RomAuditEntry| matches!(e.status, RomAuditStatus::Ok);
    !m.roms.iter().zip(entries).enumerate().any(|(n, (r, e))| {
        good(e)
            && !system.as_ref().is_some_and(|s| good(&s[n]))
            && !shared
                .iter()
                .any(|s| (s.size, s.crc32) == (r.size, r.crc32))
    })
}

fn inspect(m: &MachineMetadata, loader: &RomSetLoader) -> Check {
    use RomAuditStatus::*;
    let entries = loader.audit(m).entries;
    let mut report = Check {
        id: m.short_name.into(),
        ok: true,
        absent: false,
        missing: vec![],
        wrong: vec![],
    };
    // A chip wired to several places is still one file.
    let mut seen = std::collections::HashSet::new();
    for e in entries.iter().filter(|e| seen.insert(&e.name)) {
        match e.status {
            Ok | OptionalMissing => continue,
            Missing => report.missing.push(e.name.clone()),
            SizeMismatch { expected, actual } => report
                .wrong
                .push(format!("{} is {actual} bytes, not {expected}", e.name)),
            ChecksumMismatch { .. } | Sha1Mismatch => report
                .wrong
                .push(format!("{} is damaged or from another version", e.name)),
        }
        report.ok = false;
    }
    report.absent = !report.ok && is_absent(m, &entries, loader);
    report
}

fn play(args: Args, settings: Settings, loader: &RomSetLoader) -> Result<()> {
    // Test programs built into rmame have no catalog entry and need no files.
    let demo = args
        .words
        .first()
        .and_then(|w| catalog::find(w))
        .filter(|m| m.is_synthetic_demo);
    let m = match demo {
        Some(m) => m,
        None => {
            let g = choose(&args.words, loader)?;
            let why = if g.notes.is_empty() {
                String::new()
            } else {
                format!(" ({})", g.notes)
            };
            match g.support {
                Support::RomsOnly => bail!("{} can't run yet, only be checked{why}", g.title),
                Support::BootOnly if args.frames.is_none() => {
                    bail!("{} stops before the game starts{why}", g.title)
                }
                Support::Blocked => eprintln!("{} doesn't work yet{why}", g.title),
                _ => {}
            }
            if g.ready != Some(true) {
                eprintln!("Some files of {} weren't found in {}", g.id, settings.roms);
            }
            catalog::find(&g.id).context("missing set")?
        }
    };
    let mut machine = catalog::instantiate(m, loader)?;
    if let Some(frames) = args.frames {
        headless(&mut *machine, frames)?;
        let Some(path) = args.snapshot else {
            return Ok(());
        };
        // The board's own pixels, or what a window of some size would show.
        let (size, picture) = (machine.screen_size(), machine.framebuffer_rgba());
        let (look, square) = (settings.picture, settings.square_pixels);
        let shown;
        let ((w, h), pixels) = match args.snapshot_size {
            Some(window) => {
                shown = crate::picture::render(look, square, picture, size, window)?;
                (window, &shown[..])
            }
            None => (size, picture),
        };
        rmame_core::save_rgba_png(path.as_ref(), w, h, pixels)?;
        return Ok(());
    }
    ensure!(args.snapshot.is_none(), "--snapshot needs --frames");
    super::window::play(
        machine,
        settings,
        args.mute,
        !args.no_gamepad,
        args.window_frames,
    )
}

fn headless(machine: &mut dyn Machine, frames: u32) -> Result<()> {
    let mut pcm = Vec::new();
    let (mut pairs, mut peak) = (0u64, 0u16);
    for _ in 0..frames {
        machine.run_frame(&ArcadeInput::default());
        pcm.clear();
        machine.take_audio_samples(&mut pcm);
        pairs += (pcm.len() / 2) as u64;
        peak = pcm.iter().map(|x| x.unsigned_abs()).fold(peak, u16::max);
    }
    let (w, h) = machine.screen_size();
    println!(
        "{} {w}x{h} audio_frames={pairs} peak={peak}",
        machine.debug_summary()
    );
    Ok(())
}

pub fn run() -> Result<()> {
    let mut settings = Settings::load();
    if let Some(roms) = std::env::var("RMAME_ROMPATH")
        .ok()
        .filter(|s| !s.is_empty())
    {
        settings.roms = roms;
    }
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    match raw.first().map(String::as_str) {
        None | Some("help" | "--help" | "-help" | "-h" | "-?") => {
            println!("{VERSION}\n\n{HELP}");
            return Ok(());
        }
        Some("--version" | "-version" | "-V") => {
            println!("{VERSION}");
            return Ok(());
        }
        _ => {}
    }
    let command = COMMANDS.contains(&raw[0].as_str()).then(|| raw.remove(0));
    if command.as_deref() == Some("set") {
        // Values such as `-5` must reach the setting that explains them.
        return match &raw[..] {
            [] => {
                print!("{}", settings.show());
                Ok(())
            }
            [name, value @ ..] if !value.is_empty() => {
                let path = settings::store(name, &value.join(" "))?;
                println!("Saved in {}", path.display());
                Ok(())
            }
            [name, ..] => bail!("rmame set {name} needs a value, or default"),
        };
    }
    let args = parse(raw, &mut settings)?;
    let loader = RomSetLoader::from_rompath_str(&settings.roms);
    let needs_files = matches!(command.as_deref(), None | Some("check"));
    let demo = args
        .words
        .first()
        .and_then(|w| catalog::find(w))
        .is_some_and(|m| m.is_synthetic_demo);
    ensure!(
        !needs_files || demo || !settings.roms.trim().is_empty(),
        "tell rmame where your games are first: rmame set roms /path/to/roms"
    );
    let mut out = std::io::BufWriter::new(std::io::stdout());
    let result = match command.as_deref() {
        Some("games") => games(&args, &loader, &mut out),
        Some("show") => show(&args, &loader, &mut out),
        Some("check") => check(&args, &loader, &mut out),
        _ => return play(args, settings, &loader),
    };
    // `rmame games | head` closes the pipe early. That isn't a failure.
    let closed = |e: &anyhow::Error| {
        e.downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe)
    };
    match result.and_then(|()| Ok(out.flush()?)) {
        Err(e) if closed(&e) => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(Into::into).collect()
    }
    fn nowhere() -> RomSetLoader {
        RomSetLoader::from_rompath_str("")
    }

    #[test]
    fn commands_and_filters_never_hide_a_game() {
        for g in catalog::games() {
            assert!(!COMMANDS.contains(&g.id.as_str()), "{}", g.id);
            for word in words(&format!("{} {} {}", g.id, g.title, g.maker)) {
                let (q, all) = query(std::slice::from_ref(&word));
                let anywhere = Query {
                    support: vec![g.support],
                    ..q
                };
                assert!(!all && anywhere.matches(&g), "{word:?} loses {}", g.title);
            }
        }
    }

    #[test]
    fn words_find_the_game_people_mean() {
        let pick = |text: &str| choose(&words(text), &nowhere()).map(|g| g.id);
        assert_eq!(pick("KET").unwrap(), "ket");
        assert_eq!(pick("ketsui").unwrap(), "ket");
        assert_eq!(pick("espgaluda 2003").unwrap(), "espgal");
        assert_eq!(pick("street fighter").unwrap(), "sf2");
        assert_eq!(pick("1941").unwrap(), "1941");
        let several = pick("metal slug").unwrap_err().to_string();
        assert!(several.contains("mslug2") && several.contains("could be any"));
        assert!(
            pick("pac man")
                .unwrap_err()
                .to_string()
                .contains("nothing matches")
        );
    }

    /// Files of the right length for `sets` in a folder of its own.
    fn collection(name: &str, sets: &[&str]) -> (PathBuf, RomSetLoader) {
        let root = std::env::temp_dir().join(format!("rmame-{name}-{}", std::process::id()));
        for set in sets {
            let m = catalog::find(set).unwrap();
            let folder = root.join(set);
            std::fs::create_dir_all(&folder).unwrap();
            for r in m.roms {
                let file = std::fs::File::create(folder.join(r.name)).unwrap();
                file.set_len(r.size as u64).unwrap();
            }
        }
        (root.clone(), RomSetLoader::new(vec![root]))
    }

    #[test]
    fn ready_narrows_a_search_for_one_game() {
        let (root, loader) = collection("ready", &["ket", "neogeo"]);
        let pick = |text: &str| choose(&words(text), &loader).map(|g| g.id);
        assert_eq!(pick("ready ketsui").unwrap(), "ket");
        let nothing = pick("ready espgaluda").unwrap_err().to_string();
        assert!(nothing.contains("nothing matches"), "{nothing}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn games_you_do_not_own_are_no_problem() {
        // The parent has the system ROMs' names and those of its clones.
        let (root, loader) = collection("absent", &["neogeo", "kof98"]);
        let check = |set: &str| inspect(catalog::find(set).unwrap(), &loader);
        for set in ["mslug", "mslug3", "kof98a", "kof99", "ket"] {
            let report = check(set);
            assert!(!report.ok && report.absent, "{set}");
        }
        // These are there, and wrong.
        for set in ["neogeo", "kof98"] {
            let report = check(set);
            assert!(!report.ok && !report.absent, "{set}");
        }
        std::fs::create_dir(root.join("mslug")).unwrap();
        assert!(check("mslug").absent);
        let chip = catalog::find("mslug").unwrap().roms[0].name;
        std::fs::write(root.join("mslug").join(chip), "half").unwrap();
        assert!(!check("mslug").absent);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn listings_show_playable_games_unless_asked() {
        let list = |text: &str| {
            let args = Args {
                words: words(text),
                ..Default::default()
            };
            let mut out = Vec::new();
            games(&args, &nowhere(), &mut out).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert!(!list("").contains("roms-only"));
        assert!(list("all").contains("roms-only"));
        assert!(list("ddp2 all").contains("boot-only"));
        assert!(list("cave 2002-2003").contains("ket "));
        assert!(!list("cave 1995-1996").contains("ket "));
        assert!(list("roms-only sailormn").contains("sailormn "));
    }

    #[test]
    fn program_output_reads_back() {
        let args = Args {
            words: words("all"),
            json: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        games(&args, &nowhere(), &mut out).unwrap();
        let (header, games) = rmame_catalog::read(&out[..]).unwrap();
        assert_eq!(header.games, catalog::games().len());
        assert_eq!(games.len(), header.games);
        assert!(
            games
                .iter()
                .all(|g| g.ready == Some(false) && !g.displays.is_empty())
        );

        let args = Args {
            words: words("ket"),
            json: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        show(&args, &nowhere(), &mut out).unwrap();
        let (_, one) = rmame_catalog::read(&out[..]).unwrap();
        assert!(one[0].roms.len() > 5);
        let mut names = std::collections::HashSet::new();
        assert!(one[0].roms.iter().all(|r| names.insert(&r.name)));
    }

    #[test]
    fn switches_use_the_names_of_the_settings() {
        let mut s = Settings::default();
        let args = parse(
            words("ket --volume 20 --picture sharp --mute --frames 60"),
            &mut s,
        )
        .unwrap();
        assert_eq!((s.volume, args.mute, args.frames), (20, true, Some(60)));
        assert_eq!(args.words, ["ket"]);
        let fail = |text: &str| {
            parse(words(text), &mut Settings::default())
                .err()
                .unwrap()
                .to_string()
        };
        assert!(fail("-listxml").contains("rmame games all --json"));
        assert!(fail("ket -rompath /x").contains("--roms"));
        assert!(fail("--frames 0").contains("frame count"));
        assert!(fail("--volume").contains("needs a value"));
        assert!(fail("--volume loud").contains("0 to 100"));
        assert!(fail("--what").contains("rmame help"));
    }
}
