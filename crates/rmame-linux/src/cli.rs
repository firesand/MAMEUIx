//! MAMEUIx invokes the emulator for metadata, verification and gameplay.
//! All three paths use the same board registry and verified chip tables.
use anyhow::{Context, Result, bail, ensure};
use rmame_core::{ArcadeInput, Machine, MachineMetadata, PlatformKind, RomSetLoader};
use std::io::Write;

const VERSION: &str = "0.289-rmame (Rust CPS-1 / CPS-2 / Neo Geo / CAVE / CV1000 / PGM)";

fn machines() -> impl Iterator<Item = &'static MachineMetadata> {
    rmame_cps::CPS_MACHINES
        .iter()
        .chain(rmame_neogeo::NEOGEO_MACHINES)
        .chain(rmame_neogeo::AUDIT_ONLY)
        .chain(rmame_cave::CAVE_MACHINES)
        .chain(rmame_cave::AUDIT_ONLY)
        .chain(rmame_cv1000::CV1000_MACHINES)
        .chain(rmame_pgm::PGM_MACHINES)
}

fn find(name: &str) -> Result<&'static MachineMetadata> {
    machines()
        .find(|m| m.short_name.eq_ignore_ascii_case(name))
        .with_context(|| format!("unsupported set {name:?}, see -listfull"))
}

fn instantiate(m: &MachineMetadata, loader: &RomSetLoader) -> Result<Box<dyn Machine>> {
    ensure!(
        !m.is_bios || matches!(m.short_name, "pgm" | "neogeo"),
        "{} is a BIOS",
        m.short_name
    );
    Ok(match m.platform {
        PlatformKind::Pgm => Box::new(rmame_pgm::instantiate_pgm_machine(m.short_name, loader)?),
        PlatformKind::Cv1000 => Box::new(rmame_cv1000::instantiate_cv1000_machine(
            m.short_name,
            loader,
        )?),
        PlatformKind::Cave => Box::new(rmame_cave::instantiate_cave_machine(m.short_name, loader)?),
        PlatformKind::Cps1 | PlatformKind::Cps2 => {
            Box::new(rmame_cps::instantiate_cps_machine(m.short_name, loader)?)
        }
        PlatformKind::NeoGeo => Box::new(rmame_neogeo::instantiate_neogeo_machine(
            m.short_name,
            loader,
        )?),
    })
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn pgm_game(m: &MachineMetadata) -> bool {
    m.platform == PlatformKind::Pgm
        && rmame_pgm::support(m.short_name) == Some(rmame_pgm::PgmSupport::Game)
}

// Keep discovery and auditing available for incomplete hardware, while
// excluding it from the default game browser.
fn audit_only(m: &MachineMetadata) -> bool {
    m.short_name == "kof98"
        || rmame_neogeo::AUDIT_ONLY
            .iter()
            .chain(rmame_cave::AUDIT_ONLY)
            .any(|x| x.short_name == m.short_name)
        || rmame_pgm::support(m.short_name) == Some(rmame_pgm::PgmSupport::AuditOnly)
}
fn experimental(m: &MachineMetadata) -> bool {
    m.platform == PlatformKind::Cps2
        || (m.platform == PlatformKind::Pgm && !pgm_game(m))
        || audit_only(m)
        || matches!(
            m.short_name,
            "dragonsh" | "mvstemp" | "stakwindev" | "cellage"
        )
}
fn game(m: &MachineMetadata) -> bool {
    !m.is_bios && !m.is_synthetic_demo && !experimental(m)
}

fn support(m: &MachineMetadata) -> &'static str {
    if let Some(board) = rmame_pgm::support(m.short_name) {
        return match board {
            rmame_pgm::PgmSupport::Game => "game",
            rmame_pgm::PgmSupport::SystemBios => "BIOS and service menu",
            rmame_pgm::PgmSupport::BoardBios => "BIOS to handoff only",
            rmame_pgm::PgmSupport::AuditOnly => "ROM audit only",
        };
    }
    if m.short_name == "neogeo" {
        "empty-slot BIOS"
    } else if m.is_bios {
        "BIOS dependency"
    } else if audit_only(m) {
        "ROM audit only"
    } else if m.is_synthetic_demo {
        "synthetic demo"
    } else if experimental(m) {
        "experimental"
    } else {
        "game"
    }
}
fn best_available(m: &MachineMetadata) -> bool {
    // Some PGM sets identify an undumped companion chip. Only the
    // available dumps can be checked in that case.
    if rmame_pgm::undumped_companion(m.short_name).is_some() {
        return true;
    }
    // ROMs flagged BAD_DUMP, missing link MCUs, or undumped board PLDs.
    matches!(
        m.short_name,
        "dragonsh"
            | "kof97oro"
            | "2020bbh"
            | "burningfpb"
            | "ridheroh"
            | "lbowling"
            | "trally"
            | "guwange"
            | "guwanges"
            | "jumbogod"
            | "paccarn"
            | "pacslot"
            | "tekkenbs"
            | "tekkencw"
    )
}

fn write_machine(out: &mut impl Write, m: &MachineMetadata) -> Result<()> {
    write!(
        out,
        r#"  <machine name="{}" sourcefile="{}""#,
        m.short_name,
        m.platform.mame_sourcefile()
    )?;
    for (key, value) in [("cloneof", m.clone_of), ("romof", m.rom_of)] {
        if let Some(value) = value {
            write!(out, r#" {key}="{}""#, xml(value))?;
        }
    }
    if m.is_bios {
        write!(out, r#" isbios="yes""#)?;
    }
    if (m.is_bios && !matches!(m.short_name, "pgm" | "neogeo"))
        || audit_only(m)
        || (m.platform == PlatformKind::Pgm && !m.is_bios && !pgm_game(m))
    {
        write!(out, r#" runnable="no""#)?;
    }
    writeln!(out, ">")?;
    writeln!(out, "    <description>{}</description>", xml(m.description))?;
    writeln!(out, "    <year>{}</year>", xml(m.year))?;
    writeln!(
        out,
        "    <manufacturer>{}</manufacturer>",
        xml(m.manufacturer)
    )?;
    for chip in m.roms {
        write!(
            out,
            r#"    <rom name="{}" size="{}" region="{}" offset="{:x}""#,
            xml(chip.name),
            chip.size,
            xml(chip.region),
            chip.offset
        )?;
        if chip.crc32 != 0 {
            write!(out, r#" crc="{:08x}""#, chip.crc32)?;
        }
        if let Some(hash) = chip.sha1 {
            write!(out, r#" sha1="{hash}""#)?;
        }
        if chip.optional {
            write!(out, r#" optional="yes""#)?;
        }
        writeln!(out, "/>")?;
    }
    if let Some(chip) = rmame_pgm::undumped_companion(m.short_name) {
        writeln!(
            out,
            r#"    <rom name="{chip}" size="16384" status="nodump" region="prot" offset="0"/>"#
        )?;
    }
    let (width, height, rotation) = if m.platform == PlatformKind::Cave {
        let hw = rmame_cave::cave_hardware(m.short_name).context("missing CAVE hardware")?;
        writeln!(
            out,
            r#"    <chip type="cpu" tag="maincpu" name="Motorola MC68000" clock="{}"/>"#,
            hw.main_hz
        )?;
        if let Some(clock) = hw.z80_hz {
            writeln!(
                out,
                r#"    <chip type="cpu" tag="audiocpu" name="Zilog Z80" clock="{clock}"/>"#
            )?;
        }
        for (tag, name, clock) in hw.audio {
            writeln!(
                out,
                r#"    <chip type="audio" tag="{tag}" name="{name}" clock="{clock}"/>"#
            )?;
        }
        // Framebuffers already show the cabinet orientation. XML consumers
        // expect the unrotated raster and the rotation separately.
        if hw.rotation % 180 != 0 {
            (m.screen_height, m.screen_width, hw.rotation)
        } else {
            (m.screen_width, m.screen_height, hw.rotation)
        }
    } else if m.platform == PlatformKind::Cv1000 {
        writeln!(
            out,
            r#"    <chip type="cpu" tag="maincpu" name="Hitachi SH7709S" clock="102400000"/>"#
        )?;
        writeln!(
            out,
            r#"    <chip type="audio" tag="ymz770" name="Yamaha YMZ770C AMMS-A" clock="16384000"/>"#
        )?;
        (320, 240, if m.screen_width == 240 { 270 } else { 0 })
    } else if m.platform == PlatformKind::Pgm {
        writeln!(
            out,
            r#"    <chip type="cpu" tag="maincpu" name="Motorola MC68000" clock="20000000"/>"#
        )?;
        writeln!(
            out,
            r#"    <chip type="cpu" tag="soundcpu" name="Zilog Z80" clock="8467200"/>"#
        )?;
        if !m.is_bios && m.short_name != "ddpdojp" {
            writeln!(
                out,
                r#"    <chip type="cpu" tag="prot" name="ARM7 (little)" clock="20000000"/>"#
            )?;
        }
        writeln!(
            out,
            r#"    <chip type="audio" tag="ics" name="ICS2115 WaveFront Synthesizer" clock="33868800"/>"#
        )?;
        (448, 224, if m.is_bios { 0 } else { 270 })
    } else {
        let (main, audio) = match m.platform {
            PlatformKind::NeoGeo => (12_000_000, 4_000_000),
            PlatformKind::Cps1 => (10_000_000, 3_579_545),
            PlatformKind::Cps2 => (16_000_000, 8_000_000),
            PlatformKind::Cave | PlatformKind::Cv1000 | PlatformKind::Pgm => unreachable!(),
        };
        writeln!(
            out,
            r#"    <chip type="cpu" tag="maincpu" name="Motorola MC68000" clock="{main}"/>"#
        )?;
        writeln!(
            out,
            r#"    <chip type="cpu" tag="audiocpu" name="Zilog Z80" clock="{audio}"/>"#
        )?;
        if m.platform == PlatformKind::NeoGeo {
            writeln!(
                out,
                r#"    <chip type="audio" tag="ymsnd" name="Yamaha YM2610" clock="8000000"/>"#
            )?;
        }
        if m.short_name == "1941" {
            (m.screen_height, m.screen_width, 270)
        } else {
            (m.screen_width, m.screen_height, 0)
        }
    };
    if m.short_name == "ppsatan" {
        // The player composites three independent monitors into one window.
        for idx in 0..3 {
            writeln!(
                out,
                r#"    <display tag="screen.{idx}" type="raster" width="320" height="224" rotate="0" refresh="{}"/>"#,
                m.refresh_hz
            )?;
        }
    } else {
        writeln!(
            out,
            r#"    <display type="raster" width="{width}" height="{height}" rotate="{rotation}" refresh="{}"/>"#,
            m.refresh_hz
        )?;
    }
    writeln!(
        out,
        "    <driver status=\"{}\"/>",
        if experimental(m) {
            "preliminary"
        } else {
            "imperfect"
        }
    )?;
    writeln!(out, "  </machine>")?;
    Ok(())
}

#[derive(Default, PartialEq)]
enum Action {
    #[default]
    Play,
    List,
    Games,
    Status,
    Xml,
    Verify,
}

pub fn run() -> Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_none() {
        println!("{VERSION}");
        return Ok(());
    }
    let mut action = Action::Play;
    let mut paths = std::env::var("RMAME_ROMPATH").unwrap_or_else(|_| "roms".into());
    let mut muted = false;
    let mut maximize = false;
    let mut pads = true;
    let mut state_dir = None;
    let mut names = Vec::new();
    let mut frames: Option<u32> = None;
    let mut window_frames: Option<u32> = None;
    let mut snapshot = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-version" | "--version" => {
                println!("{VERSION}");
                return Ok(());
            }
            "-help" | "--help" | "-h" => {
                println!(
                    "{VERSION}
rmame SET [-rompath DIR] [-state_directory DIR] [--mute] [--no-gamepad]
          [--frames N [--snapshot FILE.png] | --window-frames N]
rmame -listgames | -listfull | -liststatus | -listxml | -verifyroms [SET ...]
Use RMAME_ROMPATH or -rompath for semicolon-separated directories.
P1    5 credit, 1 start, 3 select, arrows, Z X C V B N or numpad 456/123
P2    6 credit, 2 start, 4 select, WASD, G H J K L and semicolon
Pads  D-pad or left stick, A/B/X/Y/LB/RB, Back for credit, Start to play
Last Hope starts with Z. On V-Liner, C exits setup, X bets, V starts, C stops.
Kizuna 4P uses pads 3 and 4. Trackball and dial use the mouse or directions.
Click or touch either lower screen in Poka Poka Satan or the display in mmmbanc.
Run neogeo for the empty-slot grid or pgm for the PGM BIOS. Hold F2 at reset
for PGM service. Ketsui (ket), Espgaluda (espgal), Dai-Ou-Jou (ddpdoj, ddp3) and
their retail clones run with a simulated companion chip.
Dragon’s Heaven has no sound. Choose FIGHT with Down twice and Z, then Z and G.
-liststatus separates games, experimental drivers and preservation-only sets.
Mahjong  A-N tiles, Z Pon, X Chi, T Kan, V Ron, Space Reach
9 service, F2 test, F3 reset, P pause, F5 save, F7 load, Esc exit"
                );
                return Ok(());
            }
            "-listxml" => action = Action::Xml,
            "-listgames" => action = Action::Games,
            "-liststatus" => action = Action::Status,
            "-listfull" => action = Action::List,
            "-verifyroms" => action = Action::Verify,
            "-rompath" => paths = value()?,
            "-state_directory" => state_dir = Some(value()?.into()),
            "--no-gamepad" => pads = false,
            "--window-frames" => {
                window_frames = Some(value()?.parse().context("invalid window frame count")?)
            }
            "--frames" => frames = Some(value()?.parse().context("invalid frame count")?),
            "--snapshot" => snapshot = Some(value()?),
            "--mute" | "-nosound" => muted = true,
            "-sound" => muted = value()? == "none",
            "-maximize" => maximize = true,
            "-nomaximize" => maximize = false,
            "-output" => ensure!(value()? == "none", "only -output none is supported"),
            // Directory and display options supplied by MAMEUIx when its
            // default launcher profile is selected. No MAME config is written.
            "-readconfig" | "-noreadconfig" | "-nowriteconfig" | "-skip_gameinfo" | "-window"
            | "-noplugins" | "-keepaspect" | "-unevenstretch" | "-nofilter" | "-sleep"
            | "-samples" => {}
            s if s.starts_with('-')
                && (s.ends_with("_directory") || s.ends_with("path") || s == "-language") =>
            {
                value()?;
            }
            s if s.starts_with('-') => bail!("unsupported option {s}, see --help"),
            _ => names.push(arg),
        }
    }
    let loader = RomSetLoader::from_rompath_str(&paths);
    if action == Action::Play {
        ensure!(names.len() == 1, "specify one game, see -listfull");
        ensure!(window_frames != Some(0), "--window-frames must be positive");
        ensure!(
            window_frames.is_none() || frames.is_none(),
            "choose --frames or --window-frames"
        );
        let m = find(&names[0])?;
        if m.platform == PlatformKind::Pgm && !m.is_bios && !pgm_game(m) {
            ensure!(
                frames.is_some()
                    && rmame_pgm::support(m.short_name) == Some(rmame_pgm::PgmSupport::BoardBios),
                "{} supports {}. Use pgm for the motherboard menu or -verifyroms {} to check the set.",
                m.short_name,
                support(m),
                m.short_name
            );
            eprintln!(
                "{} runs the board BIOS only and stops at cartridge handoff.",
                m.short_name
            );
        }
        ensure!(
            !audit_only(m),
            "{} supports ROM verification only. Use -verifyroms {}.",
            m.short_name,
            m.short_name
        );
        let mut machine = instantiate(m, &loader)?;
        if let Some(frames) = frames {
            ensure!(frames > 0, "--frames must be positive");
            let mut pcm = Vec::new();
            let mut pairs = 0u64;
            let mut peak = 0u16;
            for _ in 0..frames {
                machine.run_frame(&ArcadeInput::default());
                pcm.clear();
                machine.take_audio_samples(&mut pcm);
                pairs += (pcm.len() / 2) as u64;
                peak = peak.max(
                    pcm.iter()
                        .map(|x| x.unsigned_abs())
                        .max()
                        .unwrap_or_default(),
                );
            }
            let (w, h) = machine.screen_size();
            if let Some(path) = snapshot {
                rmame_core::save_rgba_png(path.as_ref(), w, h, machine.framebuffer_rgba())?;
            }
            println!(
                "{} {w}x{h} audio_frames={pairs} peak={peak}",
                machine.debug_summary()
            );
            return Ok(());
        }
        ensure!(snapshot.is_none(), "--snapshot requires --frames N");
        return super::window::play(machine, muted, maximize, pads, state_dir, window_frames);
    }
    let sets = if names.is_empty() {
        machines().collect::<Vec<_>>()
    } else {
        names.iter().map(|s| find(s)).collect::<Result<Vec<_>>>()?
    };
    let mut out = std::io::stdout().lock();
    match action {
        Action::Xml => {
            writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
            writeln!(out, r#"<mame build="0.289-rmame">"#)?;
            for m in sets {
                write_machine(&mut out, m)?;
            }
            writeln!(out, "</mame>")?;
        }
        Action::Status => {
            writeln!(out, "set\tboard\tsupport\tdescription")?;
            for m in sets {
                writeln!(
                    out,
                    "{}\t{}\t{}\t{}",
                    m.short_name,
                    m.platform.as_str(),
                    support(m),
                    m.description
                )?;
            }
        }
        Action::List | Action::Games => {
            writeln!(out, "Name:             Description:")?;
            for m in sets {
                if action == Action::Games && !game(m) {
                    continue;
                }
                writeln!(out, "{:<18}\"{}\"", m.short_name, m.description)?;
            }
        }
        Action::Verify => {
            let mut ok = 0;
            for m in &sets {
                let result = if audit_only(m) || m.platform == PlatformKind::Pgm {
                    let report = loader.audit(m);
                    if report.is_ok() {
                        Ok(())
                    } else {
                        use rmame_core::RomAuditStatus::{Ok as Good, OptionalMissing};
                        let bad = report
                            .entries
                            .into_iter()
                            .filter(|x| !matches!(x.status, Good | OptionalMissing))
                            .map(|x| format!("{} ({:?})", x.name, x.status))
                            .collect::<Vec<_>>();
                        Err(anyhow::anyhow!("{}: {}", m.short_name, bad.join(", ")))
                    }
                } else {
                    loader
                        .load_verified(m)
                        .map(|_| ())
                        .map_err(anyhow::Error::from)
                };
                match result {
                    Ok(_) => {
                        ok += 1;
                        if let Some(chip) = rmame_pgm::undumped_companion(m.short_name) {
                            writeln!(out, "{}: {chip} undumped (16384 bytes)", m.short_name)?;
                        }
                        let quality = if best_available(m) {
                            "best available"
                        } else {
                            "good"
                        };
                        writeln!(out, "romset {} is {quality}", m.short_name)?;
                    }
                    Err(err) => {
                        writeln!(out, "{err}\nromset {} is bad", m.short_name)?;
                    }
                }
            }
            writeln!(out, "{} romsets found, {ok} were OK.", sets.len())?;
            ensure!(ok == sets.len(), "ROM verification failed");
        }
        Action::Play => unreachable!(),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_sets_have_unique_names_and_a_valid_status() {
        let mut names = std::collections::HashSet::new();
        for m in machines() {
            assert!(names.insert(m.short_name), "duplicate {}", m.short_name);
            assert_eq!(game(m), support(m) == "game");
            if audit_only(m) {
                assert_eq!(support(m), "ROM audit only");
            }
            write_machine(&mut std::io::sink(), m).unwrap();
        }
    }

    #[test]
    fn browser_excludes_bios_and_experimental_entries() {
        for name in [
            "neogeo",
            "neogeo_demo",
            "pgm",
            "ketbl",
            "espgalbl",
            "ddpdojblkbl",
            "ddp2",
            "avsp",
            "cellage",
            "kof98",
            "stakwindev",
            "garou",
            "mslugx",
            "mazinger",
            "sailormn",
        ] {
            assert!(!game(find(name).unwrap()), "{name}");
        }
        for name in [
            "ket",
            "ketarr",
            "espgal",
            "ddp3",
            "ddpdoj",
            "ddpdojblk",
            "ddpdojp",
            "kof98h",
            "agallet",
            "mslug",
            "vliner",
            "hotdogst",
            "ibara",
            "deathsml",
            "ddpdfk",
        ] {
            assert!(game(find(name).unwrap()), "{name}");
        }
    }

    #[test]
    fn pgm_metadata_names_the_companion_chip_and_playable_sets() {
        for name in ["ddp3", "ket", "espgal", "ddpdojp", "ddp2"] {
            let m = find(name).unwrap();
            let mut out = Vec::new();
            write_machine(&mut out, m).unwrap();
            let xml = String::from_utf8(out).unwrap();
            let nodump = matches!(name, "ddp3" | "ket" | "espgal");
            assert_eq!(best_available(m), nodump);
            assert_eq!(xml.contains(r#"status="nodump""#), nodump);
            assert_eq!(xml.contains(r#"tag="prot""#), name != "ddpdojp");
            assert_eq!(xml.contains(r#"runnable="no""#), name == "ddp2");
            assert_eq!(game(m), name != "ddp2");
        }
    }

    #[test]
    fn multi_monitor_xml_describes_each_physical_display() {
        let mut out = Vec::new();
        write_machine(&mut out, find("ppsatan").unwrap()).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert_eq!(s.matches("<display ").count(), 3);
        assert_eq!(s.matches(r#"width="320" height="224""#).count(), 3);
    }

    #[test]
    fn xml_matches_upright_and_rotated_cabinets() {
        for (set, expected) in [
            ("pgm", "ICS2115"),
            ("ket", r#"width="448" height="224" rotate="270""#),
            ("ketbl", r#"runnable="no""#),
            ("ibara", r#"width="320" height="240" rotate="270""#),
            ("deathsml", "Yamaha YMZ770C"),
            ("1941", r#"width="384" height="224" rotate="270""#),
            ("sf2", r#"width="384" height="224" rotate="0""#),
            ("mslug", r#"width="320" height="224" rotate="0""#),
            ("mslug2", "Yamaha YM2610"),
            ("gaia", r#"width="320" height="224" rotate="0""#),
            ("agallet", r#"name="Zilog Z80" clock="8000000""#),
            ("hotdogst", r#"width="384" height="240" rotate="90""#),
            ("hotdogst", "YM2203 OPN"),
            ("nmaster", r#"width="384" height="240" rotate="0""#),
            ("uopoko", r#"width="320" height="240" rotate="0""#),
            ("kof98", r#"runnable="no""#),
            ("mazinger", r#"width="384" height="240" rotate="90""#),
            ("sailormn", r#"runnable="no""#),
            ("garou", r#"runnable="no""#),
        ] {
            let mut out = Vec::new();
            write_machine(&mut out, find(set).unwrap()).unwrap();
            assert!(String::from_utf8(out).unwrap().contains(expected));
        }
    }
    #[test]
    fn xml_preserves_board_rotation_and_clone_name() {
        let mut out = Vec::new();
        write_machine(&mut out, find("DDONPACHJ").unwrap()).unwrap();
        let s = String::from_utf8(out).unwrap();
        for value in [
            r#"cloneof="ddonpach""#,
            r#"sourcefile="atlus/cave.cpp""#,
            r#"width="320" height="240" rotate="270""#,
            "YMZ280B",
        ] {
            assert!(s.contains(value));
        }
        assert!(find("not_a_set").is_err());
    }
}
