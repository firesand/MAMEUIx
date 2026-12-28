// src/models/game.rs
use serde::{Deserialize, Serialize};
// Remove unused import: use std::collections::HashMap;

/// Hardware chip metadata parsed from MAME `-listxml`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChipInfo {
    pub chip_type: String,
    pub tag: String,
    pub name: String,
    pub clock: Option<u64>,
}

/// Display metadata parsed from MAME `-listxml`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayInfo {
    pub tag: String,
    pub display_type: String,
    pub rotate: u16,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub refresh: Option<f64>,
}

/// Represents a single game/ROM in the MAME system
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub name: String,           // ROM filename without extension
    pub description: String,    // Human-readable game name
    pub manufacturer: String,   // Company that made the game
    pub year: String,           // Year of release
    pub driver: String,         // MAME driver used
    pub driver_status: String,  // Driver status: good, imperfect, preliminary
    pub status: RomStatus,      // Current status of this ROM
    pub parent: Option<String>, // Parent ROM name if this is a clone
    pub category: String,       // Game category/genre
    pub play_count: u32,        // How many times played
    pub is_clone: bool,         // Whether this is a clone ROM
    pub is_device: bool,        // Whether this is a device ROM
    pub is_bios: bool,          // Whether this is a BIOS ROM
    pub controls: String,       // Control scheme description
    /// Requires dumped, mandatory ROM/disk media, directly or through a dependency.
    /// Older serialized metadata stays visible until a fresh MAME scan resolves it.
    pub requires_roms: bool,
    pub requires_chd: bool,       // Whether this game requires a CHD file
    pub chd_name: Option<String>, // Name of the required CHD file (if any)
    // Verification status tracking
    pub verification_status: Option<VerificationStatus>,
    // Extended metadata parsed from MAME `-listxml`
    pub cpus: Vec<ChipInfo>,
    pub audio_chips: Vec<ChipInfo>,
    pub displays: Vec<DisplayInfo>,
    pub required_disks: Vec<String>,
    pub optional_disks: Vec<String>,
    pub software_lists: Vec<String>,
    pub rom_of: Option<String>,
}

// Nothing is known about a machine until a scan says otherwise, so it counts as
// one that needs ROMs. The filter that hides the others is on by default.
impl Default for Game {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            manufacturer: String::new(),
            year: String::new(),
            driver: String::new(),
            driver_status: String::new(),
            status: RomStatus::default(),
            parent: None,
            category: String::new(),
            play_count: 0,
            is_clone: false,
            is_device: false,
            is_bios: false,
            controls: String::new(),
            requires_roms: true,
            requires_chd: false,
            chd_name: None,
            verification_status: None,
            cpus: Vec::new(),
            audio_chips: Vec::new(),
            displays: Vec::new(),
            required_disks: Vec::new(),
            optional_disks: Vec::new(),
            software_lists: Vec::new(),
            rom_of: None,
        }
    }
}

/// Represents the status of a ROM file
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RomStatus {
    #[default]
    Unknown, // Status hasn't been determined yet
    Available,   // ROM file is present and correct
    Missing,     // ROM file is not found
    Incorrect,   // ROM file exists but has wrong checksum
    NotWorking,  // ROM is present but game doesn't work
    Preliminary, // Early driver, not fully working
    ChdRequired, // ROM is available but CHD is required
    ChdMissing,  // ROM is available but CHD is missing
}

/// Represents the verification status from ROM verification
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VerificationStatus {
    Verified, // ROM verified successfully
    Failed,   // ROM verification failed
    Warning,  // ROM verification has warnings
    NotFound, // ROM not found during verification
    #[default]
    NotVerified, // ROM hasn't been verified yet
}

impl RomStatus {
    pub fn to_icon(self) -> &'static str {
        match self {
            RomStatus::Available => "✅",
            RomStatus::Missing => "❌",
            RomStatus::Incorrect => "⚠️",
            RomStatus::NotWorking => "🔴",
            RomStatus::Preliminary => "🟡",
            RomStatus::ChdRequired => "💿",
            RomStatus::ChdMissing => "💿❌",
            RomStatus::Unknown => "❓",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            RomStatus::Available => "Available",
            RomStatus::Missing => "Missing",
            RomStatus::Incorrect => "Incorrect",
            RomStatus::NotWorking => "Not Working",
            RomStatus::Preliminary => "Preliminary",
            RomStatus::ChdRequired => "CHD Required",
            RomStatus::ChdMissing => "CHD Missing",
            RomStatus::Unknown => "Unknown",
        }
    }
}

impl VerificationStatus {
    pub fn to_icon(self) -> &'static str {
        match self {
            VerificationStatus::Verified => "✅",
            VerificationStatus::Failed => "❌",
            VerificationStatus::Warning => "⚠️",
            VerificationStatus::NotFound => "❓",
            VerificationStatus::NotVerified => "⏳",
        }
    }

    pub fn to_color(self) -> egui::Color32 {
        match self {
            VerificationStatus::Verified => egui::Color32::GREEN,
            VerificationStatus::Failed => egui::Color32::RED,
            VerificationStatus::Warning => egui::Color32::YELLOW,
            VerificationStatus::NotFound => egui::Color32::GRAY,
            VerificationStatus::NotVerified => egui::Color32::from_rgb(128, 128, 128),
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            VerificationStatus::Verified => "Verified",
            VerificationStatus::Failed => "Failed",
            VerificationStatus::Warning => "Warning",
            VerificationStatus::NotFound => "Not Found",
            VerificationStatus::NotVerified => "Not Verified",
        }
    }
}

impl Game {
    pub fn get_driver_status_display(&self) -> (&'static str, &str) {
        match self.driver_status.as_str() {
            "good" => ("✅", "Good"),
            "imperfect" => ("⚠️", "Imperfect"),
            "preliminary" => ("🔴", "Preliminary"),
            _ => ("❓", &self.driver_status),
        }
    }

    pub fn get_driver_status_color(&self) -> egui::Color32 {
        match self.driver_status.as_str() {
            "good" => egui::Color32::from_rgb(0, 255, 0),
            "imperfect" => egui::Color32::from_rgb(255, 255, 0),
            "preliminary" => egui::Color32::from_rgb(255, 0, 0),
            _ => egui::Color32::GRAY,
        }
    }

    /// Get the verification status icon with color
    pub fn get_verification_display(&self) -> (&'static str, egui::Color32) {
        if let Some(verification_status) = &self.verification_status {
            (
                verification_status.to_icon(),
                verification_status.to_color(),
            )
        } else {
            (
                VerificationStatus::NotVerified.to_icon(),
                VerificationStatus::NotVerified.to_color(),
            )
        }
    }

    /// Update verification status
    pub fn update_verification_status(&mut self, status: VerificationStatus) {
        self.verification_status = Some(status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_extended_metadata_defaults_and_round_trips() {
        let legacy_json = r#"{"name":"pacman","description":"Pac-Man"}"#;
        let legacy: Game = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(legacy.name, "pacman");
        assert!(legacy.requires_roms && Game::default().requires_roms);
        assert!(legacy.cpus.is_empty());
        assert!(legacy.audio_chips.is_empty());
        assert!(legacy.displays.is_empty());
        assert!(legacy.required_disks.is_empty());
        assert!(legacy.optional_disks.is_empty());
        assert!(legacy.software_lists.is_empty());
        assert!(legacy.rom_of.is_none());

        let full = Game {
            name: "puckman".to_string(),
            description: "Puck Man (Japan set 1)".to_string(),
            manufacturer: "Namco".to_string(),
            year: "1980".to_string(),
            cpus: vec![ChipInfo {
                chip_type: "cpu".to_string(),
                tag: "maincpu".to_string(),
                name: "Zilog Z80".to_string(),
                clock: Some(3_072_000),
            }],
            audio_chips: vec![ChipInfo {
                chip_type: "audio".to_string(),
                tag: "namco".to_string(),
                name: "Namco WSG".to_string(),
                clock: Some(96_000),
            }],
            displays: vec![DisplayInfo {
                tag: "screen".to_string(),
                display_type: "raster".to_string(),
                rotate: 90,
                width: Some(288),
                height: Some(224),
                refresh: Some(60.606061),
            }],
            required_disks: vec!["disk1".to_string()],
            optional_disks: vec!["optdisk".to_string()],
            software_lists: vec!["nes".to_string()],
            rom_of: Some("pacman".to_string()),
            ..Default::default()
        };

        let json = serde_json::to_string(&full).unwrap();
        let decoded: Game = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.cpus, full.cpus);
        assert_eq!(decoded.audio_chips, full.audio_chips);
        assert_eq!(decoded.displays, full.displays);
        assert_eq!(decoded.required_disks, full.required_disks);
        assert_eq!(decoded.optional_disks, full.optional_disks);
        assert_eq!(decoded.software_lists, full.software_lists);
        assert_eq!(decoded.rom_of, full.rom_of);
    }

    #[test]
    fn older_serialized_games_conservatively_require_roms() {
        let mut saved = serde_json::json!({
            "name": "legacy", "description": "Imported metadata", "manufacturer": "Unknown",
            "year": "1980", "driver": "test", "driver_status": "good", "status": "Unknown",
            "parent": null, "category": "Misc.", "play_count": 0, "is_clone": false,
            "is_device": false, "is_bios": false, "controls": "", "requires_chd": false,
            "chd_name": null, "verification_status": null
        });
        let legacy: Game = serde_json::from_value(saved.clone()).unwrap();
        assert!(legacy.requires_roms);

        saved["requires_roms"] = false.into();
        let rescanned: Game = serde_json::from_value(saved).unwrap();
        assert!(!rescanned.requires_roms);
        assert_eq!(
            serde_json::to_value(rescanned).unwrap()["requires_roms"],
            false
        );
    }
}
