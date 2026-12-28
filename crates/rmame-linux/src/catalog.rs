//! Every set this build knows, joined with the table of tested results.
//!
//! `docs/rmame-coverage.tsv` is the only place that records how well a set
//! runs. The hardware crates describe chips and wiring, never grades.
use anyhow::{Context, Result};
use rmame_catalog::{Chip, Display, Game, Rom, Support};
use rmame_core::{Machine, MachineMetadata, PlatformKind, RomSetLoader};
use std::collections::HashMap;
use std::sync::LazyLock;

const TESTED: &str = include_str!("../../../docs/rmame-coverage.tsv");

pub(crate) fn machines() -> impl Iterator<Item = &'static MachineMetadata> {
    rmame_cps::CPS_MACHINES
        .iter()
        .chain(rmame_neogeo::NEOGEO_MACHINES)
        .chain(rmame_neogeo::AUDIT_ONLY)
        .chain(rmame_cave::CAVE_MACHINES)
        .chain(rmame_cave::AUDIT_ONLY)
        .chain(rmame_cv1000::CV1000_MACHINES)
        .chain(rmame_pgm::PGM_MACHINES)
}

pub(crate) fn find(name: &str) -> Option<&'static MachineMetadata> {
    machines().find(|m| m.short_name.eq_ignore_ascii_case(name))
}

pub(crate) fn instantiate(m: &MachineMetadata, loader: &RomSetLoader) -> Result<Box<dyn Machine>> {
    let name = m.short_name;
    Ok(match m.platform {
        PlatformKind::NeoGeo => Box::new(rmame_neogeo::instantiate_neogeo_machine(name, loader)?),
        PlatformKind::Cave => Box::new(rmame_cave::instantiate_cave_machine(name, loader)?),
        PlatformKind::Cv1000 => Box::new(rmame_cv1000::instantiate_cv1000_machine(name, loader)?),
        PlatformKind::Pgm => Box::new(rmame_pgm::instantiate_pgm_machine(name, loader)?),
        PlatformKind::Cps1 | PlatformKind::Cps2 => {
            Box::new(rmame_cps::instantiate_cps_machine(name, loader)?)
        }
    })
}

/// What to press on a cabinet that isn't a joystick with buttons.
pub(crate) fn controls(m: &MachineMetadata) -> Option<&'static str> {
    let of = |set: &str| {
        Some(match set {
            "mmmbanc" => "5 inserts medals, touch or click the screen to play, 1 pays out",
            "ppsatan" => "5 credit, then touch or click the lower screens, player 1 on the right",
            "bakatono" | "janshin" | "minasan" => {
                "A-N tiles, Z Pon, X Chi, T Kan, V Ron, Space Reach"
            }
            "irrmaze" => "mouse or arrows roll the ball, Z X buttons",
            "popbounc" => "mouse or left and right turn the dial, A D for player 2",
            "vliner" => {
                "C leaves setup, 5 credit, X bets, V or 1 starts, C stops, 9 opens the menu"
            }
            "lasthope" => "Z on Start Game, no credit needed",
            "kizuna4p" => "players 3 and 4 use the third and fourth gamepad",
            "uopoko" => "hold down, then let go to launch",
            "jumbogod" => "5 credit, Z body slam, C tail attack, X and V atomic breath",
            "paccarn" => "5 medal, 6 credit, 1 plays, Z X C V B bet 2, 3, 4, 8 and 12, N pays out",
            "paceight" => "5 medal, 6 credit, Z bets, X bets the most, arrows choose, N pays out",
            "pacslot" => "5 medal, 6 credit, Z bets, 1 plays, arrows choose, N pays out",
            "tekkenbs" => "5 medal, 6 credit, Z bets, X starts, N pays out",
            "tekkencw" => "5 medal, 6 credit, Z bets, X acts, left is yes, right is no, N pays out",
            "tjumpman" => {
                "5 medal, Z bets 1, X bets 3, C goes, left is yes, right is no, N pays out"
            }
            "crusherm" | "korokoro" => "5, 6 and 7 insert medals, Z chooses, X pays out",
            "cellage" => {
                "1 starts, 5 three times, then left and right choose a frame and 1 takes it"
            }
            "dragonsh" => "down twice for FIGHT, then Z, and Z and G choose the fighters",
            _ => return None,
        })
    };
    of(m.short_name).or_else(|| of(m.clone_of?))
}

struct Row {
    mame: &'static str,
    support: Support,
    beyond_mame: bool,
    notes: &'static str,
}

static ROWS: LazyLock<HashMap<&str, Row>> = LazyLock::new(|| {
    let rows = TESTED.lines().skip(1).filter_map(|line| {
        let cols: Vec<_> = line.split('\t').collect();
        let [set, _, _, _, _, _, mame, result, notes] = cols[..] else {
            panic!("the coverage table has a malformed row {line:?}")
        };
        let (support, beyond_mame) = match result {
            "Input" | "Coinless" => (Support::Playable, false),
            "Beyond MAME" => (Support::Playable, true),
            "Partial" => (Support::Partial, false),
            "System" => (Support::System, false),
            "BIOS only" => (Support::BootOnly, false),
            "Blocked" => (Support::Blocked, false),
            "Audit only" => (Support::RomsOnly, false),
            // Listed in the table to say so. There is nothing to run or check.
            "No driver" => return None,
            _ => panic!("the coverage table has an unknown result {result:?}"),
        };
        Some((
            set,
            Row {
                mame,
                support,
                beyond_mame,
                notes,
            },
        ))
    });
    rows.collect()
});

fn chip(role: &str, name: &str, hz: u32) -> Chip {
    Chip {
        name: name.into(),
        role: role.into(),
        hz,
    }
}

fn hardware(m: &MachineMetadata) -> (Vec<Chip>, Vec<Chip>, u16) {
    const M68K: &str = "Motorola MC68000";
    const Z80: &str = "Zilog Z80";
    let two = |main, sound| vec![chip("main", M68K, main), chip("sound", Z80, sound)];
    match m.platform {
        PlatformKind::Cave => {
            let hw = rmame_cave::cave_hardware(m.short_name).expect("every CAVE set has a board");
            let mut cpus = vec![chip("main", M68K, hw.main_hz)];
            cpus.extend(hw.z80_hz.map(|hz| chip("sound", Z80, hz)));
            let sound = hw.audio.iter().map(|&(tag, name, hz)| chip(tag, name, hz));
            (cpus, sound.collect(), hw.rotation as u16)
        }
        PlatformKind::Cv1000 => (
            vec![chip("main", "Hitachi SH7709S", 102_400_000)],
            vec![chip("voices", "Yamaha YMZ770C AMMS-A", 16_384_000)],
            if m.screen_width == 240 { 270 } else { 0 },
        ),
        PlatformKind::Pgm => {
            let mut cpus = two(20_000_000, 8_467_200);
            if !m.is_bios && m.short_name != "ddpdojp" {
                cpus.push(chip("companion", "ARM7", 20_000_000));
            }
            let ics = chip("wavetable", "ICS2115 WaveFront", 33_868_800);
            (cpus, vec![ics], if m.is_bios { 0 } else { 270 })
        }
        PlatformKind::NeoGeo => (
            two(12_000_000, 4_000_000),
            vec![chip("FM and samples", "Yamaha YM2610", 8_000_000)],
            0,
        ),
        PlatformKind::Cps1 => (
            two(10_000_000, 3_579_545),
            vec![
                chip("FM", "Yamaha YM2151", 3_579_545),
                chip("samples", "OKI MSM6295", 1_000_000),
            ],
            if m.short_name == "1941" { 270 } else { 0 },
        ),
        PlatformKind::Cps2 => (
            two(16_000_000, 8_000_000),
            vec![chip("samples", "Capcom QSound", 60_000_000)],
            0,
        ),
    }
}

fn displays(m: &MachineMetadata, rotation: u16) -> Vec<Display> {
    let monitor = |width, height| Display {
        width,
        height,
        rotation,
        refresh_hz: m.refresh_hz,
    };
    if m.short_name == "ppsatan" {
        // The player draws the cabinet's three monitors in one window.
        return vec![monitor(320, 224); 3];
    }
    // The metadata describes the finished, upright picture.
    vec![if rotation.is_multiple_of(180) {
        monitor(m.screen_width, m.screen_height)
    } else {
        monitor(m.screen_height, m.screen_width)
    }]
}

pub(crate) fn roms(m: &MachineMetadata) -> Vec<Rom> {
    let mut roms: Vec<_> = m
        .roms
        .iter()
        .map(|r| Rom {
            name: r.name.into(),
            region: r.region.into(),
            size: r.size,
            crc32: (r.crc32 != 0).then(|| format!("{:08x}", r.crc32)),
            sha1: r.sha1.map(Into::into),
            optional: r.optional,
        })
        .collect();
    // A chip wired to several places is still one chip.
    let mut seen = std::collections::HashSet::new();
    roms.retain(|r| seen.insert((r.name.clone(), r.crc32.clone())));
    roms
}

/// Describe a set. Synthetic test programs are not games and return nothing.
pub(crate) fn describe(m: &'static MachineMetadata) -> Option<Game> {
    let row = ROWS.get(m.short_name)?;
    let (processors, sound, rotation) = hardware(m);
    Some(Game {
        id: m.short_name.into(),
        title: m.description.into(),
        year: m.year.into(),
        maker: m.manufacturer.into(),
        board: m.platform.as_str().into(),
        parent: m.clone_of.map(Into::into),
        support: row.support,
        mame: Some(row.mame.into()),
        beyond_mame: row.beyond_mame,
        simulated: rmame_pgm::undumped_companion(m.short_name)
            .map(|chip| format!("companion chip {chip} (never dumped)"))
            .into_iter()
            .collect(),
        notes: row.notes.into(),
        ready: None,
        displays: displays(m, rotation),
        processors,
        sound,
        roms: vec![],
    })
}

pub(crate) fn games() -> Vec<Game> {
    let mut games: Vec<_> = machines().filter_map(describe).collect();
    games.sort_by_cached_key(|g| (g.title.to_lowercase(), g.id.clone()));
    games
}

/// Look every game up in the ROM folders. Only archive indexes are read, so
/// this answers "is it there", and `rmame check` answers "is it intact".
pub(crate) fn mark_ready(games: &mut [Game], loader: &RomSetLoader) {
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let share = games.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        for part in games.chunks_mut(share) {
            scope.spawn(move || {
                for g in part {
                    g.ready = find(&g.id).map(|m| loader.has_all(m));
                }
            });
        }
    });
}

pub(crate) fn game(name: &str) -> Result<Game> {
    find(name)
        .and_then(describe)
        .with_context(|| format!("no game is called {name:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_and_the_hardware_list_the_same_sets() {
        let known: Vec<_> = machines().filter(|m| !m.is_synthetic_demo).collect();
        let names: HashSet<_> = known.iter().map(|m| m.short_name).collect();
        assert_eq!(names.len(), known.len(), "duplicate set");
        let tested: HashSet<_> = ROWS.keys().copied().collect();
        assert_eq!(names, tested);
        assert_eq!(
            TESTED
                .lines()
                .skip(1)
                .map(|l| l.split('\t').next())
                .collect::<HashSet<_>>()
                .len(),
            TESTED.lines().count() - 1
        );
        for m in known {
            let line = TESTED
                .lines()
                .find(|l| l.split('\t').next() == Some(m.short_name))
                .unwrap();
            let cols: Vec<_> = line.split('\t').collect();
            assert_eq!(cols[2], m.description, "{}", m.short_name);
            assert_eq!(cols[3], m.year, "{}", m.short_name);
            assert_eq!(cols[4], m.clone_of.unwrap_or(""), "{}", m.short_name);
        }
    }

    #[test]
    fn unusual_cabinets_say_what_to_press() {
        for set in ["mmmbanc", "ppsatan", "irrmaze", "tjumpman", "vliner"] {
            assert!(controls(find(set).unwrap()).is_some(), "{set}");
        }
        // A revision is the same cabinet, and a joystick needs no explaining.
        assert_eq!(
            controls(find("uopokoj").unwrap()),
            controls(find("uopoko").unwrap())
        );
        assert_eq!(controls(find("ket").unwrap()), None);
        assert!(machines().filter_map(controls).all(|line| line.len() < 80));
    }

    #[test]
    fn grades_follow_what_the_boards_can_do() {
        for m in machines().filter(|m| !m.is_synthetic_demo) {
            let s = ROWS[m.short_name].support;
            let audited = rmame_neogeo::AUDIT_ONLY
                .iter()
                .chain(rmame_cave::AUDIT_ONLY)
                .any(|x| x.short_name == m.short_name);
            if audited {
                assert_eq!(s, Support::RomsOnly, "{}", m.short_name);
            }
            use rmame_pgm::PgmSupport as Pgm;
            if let Some(board) = rmame_pgm::support(m.short_name) {
                let expected = match board {
                    Pgm::Game => Support::Playable,
                    Pgm::SystemBios => Support::System,
                    Pgm::BoardBios => Support::BootOnly,
                    Pgm::AuditOnly => Support::RomsOnly,
                };
                assert_eq!(s, expected, "{}", m.short_name);
            }
            assert_eq!(s == Support::System, m.is_bios, "{}", m.short_name);
        }
    }

    #[test]
    fn descriptions_carry_what_the_old_listing_could_not() {
        let ket = game("KET").unwrap();
        assert_eq!(ket.support, Support::Playable);
        assert!(ket.simulated[0].contains("never dumped"));
        assert_eq!(
            ket.displays,
            [Display {
                width: 448,
                height: 224,
                rotation: 270,
                refresh_hz: ket.displays[0].refresh_hz
            }]
        );
        assert_eq!(ket.processors.len(), 3);
        assert_eq!(game("ddpdojp").unwrap().processors.len(), 2);
        assert_eq!(game("ppsatan").unwrap().displays.len(), 3);
        let size = |name| {
            let d = game(name).unwrap().displays[0].clone();
            (d.width, d.height, d.rotation)
        };
        assert_eq!(size("1941"), (384, 224, 270));
        assert_eq!(size("sf2"), (384, 224, 0));
        assert_eq!(size("mslug"), (320, 224, 0));
        assert_eq!(size("ibara"), (320, 240, 270));
        assert_eq!(size("deathsml"), (320, 240, 0));
        assert_eq!(size("hotdogst"), (384, 240, 90));
        assert_eq!(size("mazinger"), (384, 240, 90));
        assert!(game("neogeo_demo").is_err() && game("not_a_set").is_err());
    }
}
