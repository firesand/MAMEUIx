//! CAVE's 14 and 16 MHz 68000 boards. See `docs/cave.md` for the supported sets.

mod audio;
mod audit;
pub use audit::AUDIT_ONLY;
mod bus;
mod machine;
mod medal;
mod panels;
mod romdb;
mod video;

use bus::VideoRam;
pub use machine::CaveMachine;
use rmame_core::{CoreError, RomSetLoader, eeprom};
pub use romdb::{CAVE_MACHINES, find_cave_machine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Board {
    Ddonpach,
    Donpachi,
    Esprade,
    Guwange,
    Feveron,
    Agallet,
    Gaia,
    Hotdogst,
    Metmqstr,
    Uopoko,
    Korokoro,
    Crusherm,
    Tekkencw,
    Tekkenbs,
    Tjumpman,
    Pacslot,
    Paceight,
    Paccarn,
    Jumbogod,
    Cellage,
    Ppsatan,
}

impl Board {
    pub(crate) const fn namco(self) -> bool {
        matches!(
            self,
            Self::Tekkencw
                | Self::Tekkenbs
                | Self::Tjumpman
                | Self::Pacslot
                | Self::Paceight
                | Self::Paccarn
                | Self::Jumbogod
                | Self::Cellage
        )
    }

    const fn takumi(self) -> bool {
        matches!(self, Self::Korokoro | Self::Crusherm)
    }

    const fn medal(self) -> bool {
        self.takumi() || self.namco()
    }

    const fn main_hz(self) -> u32 {
        if self.namco() { 14_000_000 } else { 16_000_000 }
    }

    const fn delayed_sprites(self) -> bool {
        self.namco() || matches!(self, Self::Metmqstr)
    }

    const fn display(self) -> (u32, u32) {
        match self {
            Self::Gaia => (320, 224),
            Self::Ppsatan => (640, 448),
            Self::Uopoko => (320, 240),
            Self::Hotdogst => (240, 384),
            Self::Metmqstr | Self::Cellage => (384, 240),
            b if b.namco() => (320, 240),
            b if b.takumi() => (318, 239),
            _ => (240, 320),
        }
    }

    const fn z80(self) -> bool {
        matches!(self, Self::Agallet | Self::Hotdogst | Self::Metmqstr)
    }
}

/// Physical board information for front ends. MachineMetadata reports the
/// final upright image. Rotation is clockwise from the native raster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaveHardware {
    pub rotation: u32,
    pub main_hz: u32,
    pub z80_hz: Option<u32>,
    /// Each sound device's tag, chip name and input clock in Hz.
    pub audio: &'static [(&'static str, &'static str, u32)],
}

pub fn cave_hardware(short_name: &str) -> Option<CaveHardware> {
    const OKI: &str = "OKI MSM6295 ADPCM";
    const YMZ: &str = "Yamaha YMZ280B PCMD8";
    if let Some(m) = AUDIT_ONLY
        .iter()
        .find(|m| m.short_name.eq_ignore_ascii_case(short_name))
    {
        let mazinger = m.short_name.starts_with("mazinger");
        return Some(CaveHardware {
            rotation: if mazinger { 90 } else { 0 },
            main_hz: 16_000_000,
            z80_hz: Some(if mazinger { 4_000_000 } else { 8_000_000 }),
            audio: if mazinger {
                &[("ym1", "YM2203 OPN", 4_000_000), ("oki1", OKI, 1_056_000)]
            } else if m.short_name.starts_with("sailormn") {
                &[
                    ("ym1", "YM2151 OPM", 4_000_000),
                    ("oki1", OKI, 2_112_000),
                    ("oki2", OKI, 2_112_000),
                ]
            } else {
                &[
                    ("ym1", "YM2203 OPN", 4_000_000),
                    ("oki1", OKI, 3_000_000),
                    ("oki2", OKI, 3_000_000),
                ]
            },
        });
    }
    let board = romdb::board_for_machine(find_cave_machine(short_name)?.short_name);
    Some(CaveHardware {
        rotation: match board {
            Board::Gaia | Board::Uopoko | Board::Metmqstr => 0,
            Board::Hotdogst => 90,
            Board::Ppsatan => 0,
            b if b.medal() => 0,
            _ => 270,
        },
        main_hz: board.main_hz(),
        z80_hz: match board {
            Board::Hotdogst => Some(4_000_000),
            Board::Metmqstr | Board::Agallet => Some(8_000_000),
            _ => None,
        },
        audio: match board {
            Board::Agallet => &[
                ("ymsnd", "YM2151 OPM", 4_000_000),
                ("oki1", OKI, 2_112_000),
                ("oki2", OKI, 2_112_000),
            ],
            Board::Hotdogst => &[("ymsnd", "YM2203 OPN", 4_000_000), ("oki1", OKI, 2_000_000)],
            Board::Metmqstr => &[
                ("ymsnd", "YM2151 OPM", 4_000_000),
                ("oki1", OKI, 2_000_000),
                ("oki2", OKI, 2_000_000),
            ],
            Board::Ppsatan => &[("oki1", OKI, 1_056_000)],
            Board::Tjumpman | Board::Tekkencw | Board::Tekkenbs => &[("oki1", OKI, 1_000_000)],
            b if b.namco() => &[("oki1", OKI, 1_055_000), ("oki2", OKI, 1_055_000)],
            Board::Donpachi => &[("oki1", OKI, 1_055_000), ("oki2", OKI, 2_110_000)],
            Board::Gaia => &[("ymz", YMZ, 16_000_000)],
            _ => &[("ymz", YMZ, 16_934_400)],
        },
    })
}

pub fn instantiate_cave_machine(
    short_name: &str,
    loader: &RomSetLoader,
) -> Result<CaveMachine, CoreError> {
    let meta = find_cave_machine(short_name)
        .ok_or_else(|| CoreError::UnsupportedMachine(short_name.into()))?;
    let roms = romdb::load_roms(meta, loader)?;
    let board = romdb::board_for_machine(meta.short_name);
    let mut machine = CaveMachine::new(meta, board, roms)?;
    if board.namco() && board != Board::Cellage {
        machine.initialize_backup();
    }
    Ok(machine)
}
