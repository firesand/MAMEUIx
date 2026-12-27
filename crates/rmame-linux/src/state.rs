//! One opt-in quick save per set, separate from MAME's own .sta files.
use anyhow::{Context, Result, ensure};
use rmame_core::{Machine, crc32_ieee};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

// CV1000-D has 16 MiB of work RAM and up to 64 MiB of non-empty
// blitter memory, followed by device state, page indices and scanout.
fn max_state(machine: &dyn Machine) -> u64 {
    match machine.metadata().platform {
        rmame_core::PlatformKind::Cv1000 => 84 << 20,
        _ => 16 << 20,
    }
}

fn path(base: Option<&Path>, machine: &dyn Machine) -> Result<PathBuf> {
    let root = base
        .map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("XDG_STATE_HOME")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")))
        .context("no save location, specify -state_directory")?;
    Ok(root
        .join("rmame")
        .join(format!("{}.rms", machine.metadata().short_name)))
}

pub(crate) fn save(base: Option<&Path>, machine: &dyn Machine) -> Result<PathBuf> {
    let path = path(base, machine)?;
    let bytes = machine.save_state()?;
    ensure!(
        bytes.len() as u64 + 4 <= max_state(machine),
        "state too large"
    );
    std::fs::create_dir_all(path.parent().context("invalid save directory")?)?;
    let temp = path.with_extension(format!("rms.{}.tmp", std::process::id()));
    let mut file =
        std::fs::File::create_new(&temp).with_context(|| format!("creating {}", temp.display()))?;
    // A failed write must leave the previous slot usable, including on ENOSPC.
    let result = (|| -> std::io::Result<()> {
        file.write_all(&bytes)?;
        file.write_all(&crc32_ieee(&bytes).to_le_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, &path)
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(err.into());
    }
    Ok(path)
}

pub(crate) fn load(base: Option<&Path>, machine: &mut dyn Machine) -> Result<PathBuf> {
    let path = path(base, machine)?;
    let file = std::fs::File::open(&path).with_context(|| format!("opening {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(max_state(machine) + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= max_state(machine), "state too large");
    let (payload, crc) = bytes
        .split_last_chunk::<4>()
        .context("truncated quick save")?;
    ensure!(
        crc32_ieee(payload) == u32::from_le_bytes(*crc),
        "invalid quick save checksum"
    );
    machine.load_state(payload)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmame_core::{ArcadeInput, RomSetLoader};

    #[test]
    fn save_restores_board_and_rejects_truncation() {
        let root = std::env::temp_dir().join(format!("rmame-test-save-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut m =
            rmame_neogeo::instantiate_neogeo_machine("neogeo_demo", &RomSetLoader::new(vec![]))
                .unwrap();
        let dir = Some(root.as_path());
        m.run_frame(&ArcadeInput::default());
        let saved = m.save_state().unwrap();
        let path = save(dir, &m).unwrap();
        m.run_frame(&ArcadeInput::default());
        load(dir, &mut m).unwrap();
        assert!(m.save_state().unwrap() == saved);
        std::fs::write(&path, [0; 7]).unwrap();
        assert!(load(dir, &mut m).is_err());
        assert!(m.save_state().unwrap() == saved);
        std::fs::remove_dir_all(root).unwrap();
    }
}
