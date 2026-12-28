// src/models/mod.rs
// File ini mendefinisikan semua model data yang digunakan aplikasi
// Termasuk struktur baru untuk optimasi performance

pub mod config;
pub mod filters;
pub mod game;
pub mod game_properties;

// Re-export everything from submodules
pub use config::*;
pub use filters::*;
pub use game::*;
pub use game_properties::*;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

// Loading stage and message types for background operations
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoadingStage {
    Idle,
    LoadingMame,
    ScanningRoms,
    Complete,
    Error,
}

#[derive(Debug, Clone)]
pub enum LoadingMessage {
    MameLoadStarted,
    MameLoadProgress(String),
    MameLoadComplete(Vec<crate::models::Game>, Vec<String>),
    MameLoadFailed(String),
    RomScanStarted,
    RomScanProgress(usize, usize),
    RomScanComplete(Vec<crate::models::Game>),
    RomScanFailed(String),
}

// GameIndex for managing game data efficiently
#[derive(Debug, Clone)]
pub struct GameIndex {
    pub favorites: HashSet<String>,
    pub available_games: Vec<usize>,
    pub missing_games: Vec<usize>,
    pub favorite_games: Vec<usize>,
    pub parent_games: Vec<usize>,
    pub clone_games: Vec<usize>,
    pub working_games: Vec<usize>,
    pub chd_games: Vec<usize>,
    pub name_to_index: HashMap<String, usize>,
    pub parent_to_clones: HashMap<String, Vec<usize>>,
    pub search_cache: HashMap<String, Vec<usize>>,
    pub max_cache_size: usize,
}

impl GameIndex {
    pub fn build_from_slice(games: &[crate::models::Game], favorites: HashSet<String>) -> Self {
        let mut index = Self {
            favorites,
            available_games: Vec::new(),
            missing_games: Vec::new(),
            favorite_games: Vec::new(),
            parent_games: Vec::new(),
            clone_games: Vec::new(),
            working_games: Vec::new(),
            chd_games: Vec::new(),
            name_to_index: HashMap::with_capacity(games.len()),
            parent_to_clones: HashMap::new(),
            search_cache: HashMap::new(),
            max_cache_size: 100,
        };
        index.build_indices_from(games);
        index
    }

    fn build_indices_from(&mut self, games: &[crate::models::Game]) {
        for (i, game) in games.iter().enumerate() {
            self.name_to_index.insert(game.name.clone(), i);

            if let Some(ref parent) = game.parent
                && !parent.is_empty()
            {
                self.parent_to_clones
                    .entry(parent.clone())
                    .or_default()
                    .push(i);
            }

            // Available games
            if matches!(game.status, RomStatus::Available) {
                self.available_games.push(i);
            }

            // Missing games
            if matches!(game.status, RomStatus::Missing) {
                self.missing_games.push(i);
            }

            // Favorite games
            if self.favorites.contains(&game.name) {
                self.favorite_games.push(i);
            }

            // Parent games (non-clones)
            if !game.is_clone {
                self.parent_games.push(i);
            } else {
                self.clone_games.push(i);
            }

            // Working games
            if game.driver_status == "good" {
                self.working_games.push(i);
            }

            // CHD games
            if game.requires_chd {
                self.chd_games.push(i);
            }
        }
    }

    pub fn has_clones(&self, game_name: &str) -> bool {
        self.parent_to_clones
            .get(game_name)
            .is_some_and(|clones| !clones.is_empty())
    }

    pub fn get_clones(&self, game_name: &str) -> Vec<usize> {
        self.parent_to_clones
            .get(game_name)
            .cloned()
            .unwrap_or_default()
    }

    pub fn get_clone_indices(&self, game_name: &str) -> &[usize] {
        self.parent_to_clones
            .get(game_name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn clone_count(&self, game_name: &str) -> usize {
        self.parent_to_clones.get(game_name).map_or(0, Vec::len)
    }

    pub fn get_game_index(&self, game_name: &str) -> Option<usize> {
        self.name_to_index.get(game_name).copied()
    }

    pub fn get_cached_search(&self, search_text: &str) -> Option<Vec<usize>> {
        self.search_cache.get(search_text).cloned()
    }

    pub fn cache_search(&mut self, search_text: String, results: Vec<usize>) {
        if self.search_cache.len() >= self.max_cache_size {
            // Remove oldest entry
            let oldest_key = self.search_cache.keys().next().cloned();
            if let Some(key) = oldest_key {
                self.search_cache.remove(&key);
            }
        }
        self.search_cache.insert(search_text, results);
    }

    pub fn clear_cache(&mut self) {
        self.search_cache.clear();
    }

    pub fn update_favorites(&mut self, _games: &[Game], favorites: &HashSet<String>) {
        self.favorites = favorites.clone();
        self.favorite_games.clear();
        for fav in &self.favorites {
            if let Some(&idx) = self.name_to_index.get(fav) {
                self.favorite_games.push(idx);
            }
        }
        self.favorite_games.sort_unstable();
    }
}

// IconInfo for managing game icons
#[derive(Debug, Clone)]
pub struct IconInfo {
    pub path: String,
    pub loaded: bool,
    pub last_accessed: std::time::Instant,
}

// CategoryLoader trait for loading game categories
pub trait CategoryLoader: Send + Sync {
    fn categories(&self) -> &HashMap<String, String>;
}

// FilterCategory enum - kategori filter untuk game list
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FilterCategory {
    #[default]
    All,
    Available,
    Missing,
    Unavailable, // New: Games that exist but can't be run (vs Missing: ROMs not found)
    Clones,
    NonClones,
    Favorites,
    Working,
    NotWorking,
    Parents,
    ChdGames,  // New filter for CHD games
    NonMerged, // Special filter for non-merged sets (parents only)
}

// New hierarchical filter system
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilterCategoryGroup {
    All,
    Availability(FilterCategory),
    Status(FilterCategory),
    Others(FilterCategory),
}

impl FilterCategoryGroup {
    pub fn to_filter_category(self) -> FilterCategory {
        match self {
            FilterCategoryGroup::All => FilterCategory::All,
            FilterCategoryGroup::Availability(cat) => cat,
            FilterCategoryGroup::Status(cat) => cat,
            FilterCategoryGroup::Others(cat) => cat,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            FilterCategoryGroup::All => "All Games",
            FilterCategoryGroup::Availability(FilterCategory::Available) => "Available",
            FilterCategoryGroup::Availability(FilterCategory::Missing) => "Missing",
            FilterCategoryGroup::Status(FilterCategory::Working) => "Working",
            FilterCategoryGroup::Status(FilterCategory::NotWorking) => "Not Working",
            FilterCategoryGroup::Others(FilterCategory::Favorites) => "Favorites",
            FilterCategoryGroup::Others(FilterCategory::Parents) => "Parent ROMs",
            FilterCategoryGroup::Others(FilterCategory::ChdGames) => "CHD Games",
            _ => "Unknown",
        }
    }

    pub fn group_name(&self) -> &'static str {
        match self {
            FilterCategoryGroup::All => "All",
            FilterCategoryGroup::Availability(_) => "AVAILABILITY",
            FilterCategoryGroup::Status(_) => "STATUS",
            FilterCategoryGroup::Others(_) => "OTHERS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum RomSetType {
    NonMerged, // Each game is independent with all required files
    Split,     // Parent contains normal data, clones contain only changes
    Merged,    // All clones are merged into parent archive
    #[default]
    Unknown, // Type not detected yet
}

// GameStats melacak statistik bermain untuk setiap game
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GameStats {
    pub play_count: u32,
    pub last_played: Option<String>,
    pub total_play_time: u32, // dalam detik
}

// VisibleColumns mengontrol kolom mana yang ditampilkan di game list
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VisibleColumns {
    pub game_name: bool,
    pub play_count: bool,
    pub manufacturer: bool,
    pub year: bool,
    pub driver: bool,
    pub category: bool,
    pub rom: bool,
    pub chd: bool,           // CHD column visibility
    pub driver_status: bool, // Driver status column visibility
}

impl Default for VisibleColumns {
    fn default() -> Self {
        Self {
            game_name: true,
            play_count: true,
            manufacturer: true,
            year: true,
            driver: false,
            category: true,
            rom: false,
            chd: false,          // CHD column hidden by default
            driver_status: true, // Driver status column visible by default
        }
    }
}

// Preferences menyimpan semua opsi yang bisa dikonfigurasi user
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    // Window settings
    pub window_width: f32,
    pub window_height: f32,
    pub fullscreen: bool,
    pub vsync: bool,
    pub show_fps: bool,

    // General preferences
    pub language: String,
    pub auto_save: bool,
    pub confirm_exit: bool,

    // MAME-specific preferences
    pub search_new_games: bool,
    pub version_mismatch_warning: bool,
    pub use_mame_defaults: bool,
    pub joystick_selection: bool,

    // Display preferences
    pub visible_columns: VisibleColumns,
    pub clone_color: [f32; 3], // RGB color untuk clone games

    // BARU: Performance settings
    pub performance: PerformanceSettings,

    // v0.1.5: Layout and notifications
    #[serde(default = "default_true")]
    pub use_dock_layout: bool,
    #[serde(default = "default_true")]
    pub enable_toast_notifications: bool,

    /// Experimental Steam-inspired shell. When set to RedesignPreview, legacy layout is skipped.
    #[serde(default)]
    pub ui_shell: UiShellMode,

    /// Size of the whole interface as a zoom factor; 1.0 is the normal size.
    pub ui_scale: f32,
}

/// Bounds of the interface size. Beyond them the window stops being usable.
pub const UI_SCALE_MIN: f32 = 0.8;
pub const UI_SCALE_MAX: f32 = 2.5;

/// Interface sizes offered by name in the settings.
pub const UI_SCALE_PRESETS: [(&str, f32); 5] = [
    ("Normal", 1.0),
    ("Large", 1.25),
    ("Larger", 1.5),
    ("Huge", 1.75),
    ("Maximum", 2.0),
];

impl Preferences {
    /// The interface size, kept within usable bounds whatever was stored.
    pub fn clamped_ui_scale(&self) -> f32 {
        if self.ui_scale.is_finite() {
            self.ui_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
        } else {
            1.0
        }
    }

    /// Ensure ui_shell is always written to config.toml (not omitted as default).
    pub fn sync_legacy_layout_flag(&mut self) {
        self.use_dock_layout = self.ui_shell == UiShellMode::LegacyDock;
    }
}

fn default_true() -> bool {
    true
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            window_width: 1280.0,
            window_height: 720.0,
            fullscreen: false,
            vsync: true,
            show_fps: false,
            language: "English".to_string(),
            auto_save: true,
            confirm_exit: true,
            search_new_games: true,
            version_mismatch_warning: true,
            use_mame_defaults: false,
            joystick_selection: false,
            visible_columns: VisibleColumns::default(),
            clone_color: [0.7, 0.7, 1.0],
            performance: PerformanceSettings::default(),
            use_dock_layout: false,
            enable_toast_notifications: true,
            ui_shell: UiShellMode::default(),
            ui_scale: 1.0,
        }
    }
}

// BARU: PerformanceSettings - konfigurasi untuk optimasi performance
// Struktur ini memungkinkan user fine-tune performance vs quality
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    // Virtual scrolling - hanya render items yang terlihat
    pub enable_virtual_scrolling: bool,
    pub virtual_scroll_buffer: usize, // Berapa banyak item extra di luar viewport
    pub max_visible_items: usize,     // Maksimum items yang di-render sekaligus

    // Icon loading - lazy load untuk memory efficiency
    pub enable_lazy_icons: bool,
    pub icon_cache_size: usize, // Maksimum icons di memory

    // Search optimization
    pub search_debounce_ms: u64,   // Delay sebelum search dijalankan
    pub enable_search_cache: bool, // Cache hasil search

    // Render optimization
    pub enable_fps_limit: bool,
    pub target_fps: u32,
    pub enable_low_quality_mode: bool, // Mode untuk PC lemah
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            enable_virtual_scrolling: true,
            virtual_scroll_buffer: 20, // 20 items di atas/bawah viewport
            max_visible_items: 100,    // Maksimal render 100 items
            enable_lazy_icons: true,
            icon_cache_size: 500,    // Cache 500 icons
            search_debounce_ms: 300, // 300ms delay untuk search
            enable_search_cache: true,
            enable_fps_limit: true,
            target_fps: 60,
            enable_low_quality_mode: false,
        }
    }
}

// centralized sort enums
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SortColumn {
    #[default]
    Name,
    Manufacturer,
    Year,
    Status,
    Category,
    Set,
    PlayCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_game(name: &str, parent: Option<&str>) -> Game {
        Game {
            name: name.to_string(),
            description: name.to_string(),
            parent: parent.map(ToOwned::to_owned),
            is_clone: parent.is_some(),
            ..Default::default()
        }
    }

    #[test]
    fn game_index_builds_o1_name_and_clone_lookups() {
        let games = vec![
            sample_game("puckman", None),
            sample_game("pacman", Some("puckman")),
            sample_game("pacmanjp", Some("puckman")),
            sample_game("galaga", None),
        ];
        let mut favs = HashSet::new();
        favs.insert("pacman".to_string());

        let mut index = GameIndex::build_from_slice(&games, favs);

        assert_eq!(index.get_game_index("puckman"), Some(0));
        assert_eq!(index.get_game_index("pacman"), Some(1));
        assert_eq!(index.get_game_index("missing"), None);

        assert!(index.has_clones("puckman"));
        assert!(!index.has_clones("galaga"));
        assert!(!index.has_clones("pacman"));

        assert_eq!(index.clone_count("puckman"), 2);
        assert_eq!(index.clone_count("galaga"), 0);
        assert_eq!(index.get_clones("puckman"), vec![1, 2]);
        assert_eq!(index.get_clone_indices("puckman"), &[1, 2]);
        assert!(index.get_clone_indices("galaga").is_empty());

        assert_eq!(index.favorite_games, vec![1]);

        let mut new_favs = HashSet::new();
        new_favs.insert("galaga".to_string());
        new_favs.insert("puckman".to_string());
        new_favs.insert("nonexistent".to_string());
        index.update_favorites(&[], &new_favs);
        assert_eq!(index.favorite_games, vec![0, 3]);
    }

    #[test]
    fn game_index_build_from_slice_tracks_status_and_hierarchy_indices() {
        let mut g1 = sample_game("puckman", None);
        g1.status = RomStatus::Available;
        g1.driver_status = "good".to_string();
        g1.requires_chd = true;
        let mut g2 = sample_game("pacman", Some("puckman"));
        g2.status = RomStatus::Missing;
        let games = vec![g1, g2];

        let mut favs = HashSet::new();
        favs.insert("pacman".to_string());

        let slice_idx = GameIndex::build_from_slice(&games, favs);

        assert_eq!(slice_idx.name_to_index.get("puckman"), Some(&0));
        assert_eq!(slice_idx.name_to_index.get("pacman"), Some(&1));
        assert_eq!(slice_idx.parent_to_clones.get("puckman"), Some(&vec![1]));
        assert_eq!(slice_idx.available_games, vec![0]);
        assert_eq!(slice_idx.missing_games, vec![1]);
        assert_eq!(slice_idx.favorite_games, vec![1]);
        assert_eq!(slice_idx.parent_games, vec![0]);
        assert_eq!(slice_idx.clone_games, vec![1]);
        assert_eq!(slice_idx.working_games, vec![0]);
        assert_eq!(slice_idx.chd_games, vec![0]);
    }
}
