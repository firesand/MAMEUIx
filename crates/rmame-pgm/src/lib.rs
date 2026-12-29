//! IGS PolyGame Master motherboard, CAVE's own boards with a simulated IGS027A
//! companion chip, and the plain Dai-Ou-Jou location-test board.
//! Other cartridges stop at the BIOS handoff or support ROM verification only.

mod bus;
mod machine;
mod protection;
mod romdb;
mod rtc;
mod sound;
mod state;
mod video;

pub use machine::PgmMachine;
use rmame_core::{CoreError, RomSetLoader};

pub use romdb::{PGM_MACHINES, find_pgm_machine};

/// The furthest level of emulation currently implemented for a set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PgmSupport {
    /// Standalone PGM motherboard BIOS, no cartridge.
    SystemBios,
    /// A complete board. The program is plain, or its companion chip is
    /// modeled by [protection].
    Game,
    /// A separate BIOS is present. Execution stops at game handoff.
    BoardBios,
    /// The board lacks an independently executable BIOS.
    AuditOnly,
}

pub fn support(name: &str) -> Option<PgmSupport> {
    let set = find_pgm_machine(name)?;
    Some(if set.is_bios {
        PgmSupport::SystemBios
    } else if set.short_name == "ddpdojp" || protection::Board::for_set(name).is_some() {
        PgmSupport::Game
    } else if set
        .roms
        .iter()
        .any(|chip| chip.region == "maincpu" && chip.offset == 0x100000)
    {
        PgmSupport::BoardBios
    } else {
        PgmSupport::AuditOnly
    })
}

/// Chip names for the undumped 16 KiB companion ROMs in MAME 0.289.
/// These are catalog metadata. No file is expected from the ROM loader.
/// The driver simulates the chip on each of these boards.
pub fn undumped_companion(name: &str) -> Option<&'static str> {
    let set = find_pgm_machine(name)?;
    match set.short_name {
        "ddp3" | "ddpdoj" | "ddpdoja" | "ddpdojb" | "ddpdojblk" | "ddpdojblka" | "ddpdojblkb" => {
            Some("ddp3_igs027a.bin")
        }
        "espgal" => Some("espgal_igs027a.bin"),
        "ketbl" => None,
        name if name.starts_with("ket") => Some("ket_igs027a.bin"),
        _ => None,
    }
}

/// Load and verify all dumped chips. Only boards with a separate original
/// BIOS can be started. Check [support] before exposing an entry for play.
pub fn instantiate_pgm_machine(name: &str, loader: &RomSetLoader) -> Result<PgmMachine, CoreError> {
    let meta =
        find_pgm_machine(name).ok_or_else(|| CoreError::UnsupportedMachine(name.to_owned()))?;
    if support(name) == Some(PgmSupport::AuditOnly) {
        return Err(CoreError::UnsupportedMachine(format!(
            "{} (PGM audit only, no independent BIOS)",
            meta.short_name
        )));
    }
    let loaded = loader.load_verified(meta)?;
    Ok(PgmMachine::new(meta, loaded))
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "mame-reference"))]
mod reference;
