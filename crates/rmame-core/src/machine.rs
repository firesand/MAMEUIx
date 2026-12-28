use crate::input::ArcadeInput;
use crate::rom::RomEntry;
use thiserror::Error;

/// Standard output sample rate across all emulated arcade boards (48 kHz stereo).
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP archive error: {0}")]
    Zip(String),
    #[error("Missing required ROM `{rom}` (CRC {crc:08x}) for set `{machine}`")]
    MissingRom {
        machine: String,
        rom: String,
        crc: u32,
    },
    #[error("Invalid ROM `{rom}` for set `{machine}`: {reason}")]
    InvalidRom {
        machine: String,
        rom: String,
        reason: String,
    },
    #[error("Unsupported machine `{0}`")]
    UnsupportedMachine(String),
    #[error("Invalid emulator state: {0}")]
    InvalidState(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformKind {
    Cps1,
    Cps2,
    NeoGeo,
    Cave,
    Cv1000,
    Pgm,
}

impl PlatformKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cps1 => "CPS-1",
            Self::Cps2 => "CPS-2",
            Self::NeoGeo => "Neo Geo",
            Self::Cave => "CAVE",
            Self::Cv1000 => "CAVE CV1000",
            Self::Pgm => "IGS PGM",
        }
    }

    pub fn mame_sourcefile(self) -> &'static str {
        match self {
            Self::Cps1 => "capcom/cps1.cpp",
            Self::Cps2 => "capcom/cps2.cpp",
            Self::NeoGeo => "snk/neogeo.cpp",
            Self::Cave => "atlus/cave.cpp",
            Self::Cv1000 => "cave/cv1k.cpp",
            Self::Pgm => "igs/pgm.cpp",
        }
    }
}

/// Static MAME-compatible machine descriptor used for ROM loading, auditing and the game catalog.
#[derive(Debug, Clone)]
pub struct MachineMetadata {
    pub short_name: &'static str,
    pub description: &'static str,
    pub year: &'static str,
    pub manufacturer: &'static str,
    pub platform: PlatformKind,
    pub clone_of: Option<&'static str>,
    pub rom_of: Option<&'static str>,
    pub screen_width: u32,
    pub screen_height: u32,
    pub refresh_hz: f64,
    pub is_bios: bool,
    pub is_synthetic_demo: bool,
    pub roms: &'static [RomEntry],
}

/// Unified pure-Rust arcade machine interface driven by the Linux frontend or tests.
pub trait Machine: Send {
    fn metadata(&self) -> &MachineMetadata;

    /// Perform a cold/warm hardware reset.
    fn reset(&mut self);

    /// Advance the hardware by exactly one video frame, updating framebuffer and audio queue.
    fn run_frame(&mut self, input: &ArcadeInput);

    /// Current video frame in tightly packed `RGBA8` (`width * height * 4` bytes).
    fn framebuffer_rgba(&self) -> &[u8];

    /// Active visible resolution `(width, height)` in pixels.
    fn screen_size(&self) -> (u32, u32) {
        let m = self.metadata();
        (m.screen_width, m.screen_height)
    }

    /// Drain interleaved stereo `i16` `[L0, R0, L1, R1, ...]` samples generated at 48 kHz.
    fn take_audio_samples(&mut self, out: &mut Vec<i16>);

    /// Serialize full machine state into bytes.
    fn save_state(&self) -> Result<Vec<u8>, CoreError>;

    /// Restore machine state from bytes produced by [`Machine::save_state`].
    fn load_state(&mut self, data: &[u8]) -> Result<(), CoreError>;

    /// Human-readable one-line status of CPU PCs, IRQ counters, and sound latches.
    fn debug_summary(&self) -> String;
}
