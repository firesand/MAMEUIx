pub mod clock;
pub mod eeprom;
pub mod input;
pub mod machine;
pub mod rom;

pub use clock::ClockDivider;
pub use input::{ArcadeInput, PlayerInput};
pub use machine::{AUDIO_SAMPLE_RATE, CoreError, Machine, MachineMetadata, PlatformKind};
pub use rom::{
    LoadedRomSet, RomAuditEntry, RomAuditReport, RomAuditStatus, RomEntry, RomLoadMode,
    RomSetLoader, crc32_ieee, sha1_bytes, sha1_hex,
};

/// Save an RGBA8 framebuffer slice to a PNG file on disk.
pub fn save_rgba_png(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), CoreError> {
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(CoreError::InvalidState(format!(
            "framebuffer size mismatch: expected {expected} bytes for {width}x{height}, got {}",
            rgba.len()
        )));
    }
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| CoreError::InvalidState("failed to construct RgbaImage".to_string()))?;
    img.save(path)
        .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))
}
