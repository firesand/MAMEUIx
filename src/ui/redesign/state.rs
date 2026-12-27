//! Session state for the redesign shell — kept separate from legacy UI state.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::mame::BgfxChainInfo;
use crate::models::{FilterSettings, RomStatus, SortColumn, SortDirection};
use crate::ui::panels::artwork_loader::ArtworkLoader;
use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RedesignScreen {
    #[default]
    Library,
    Detail,
    Verification,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedesignNavTab {
    Library,
    Verification,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailTab {
    #[default]
    Overview,
    Hardware,
    SoftwareLists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RedesignCollection {
    #[default]
    AllGames,
    Available,
    Favorites,
    Missing,
    Issues,
    RecentlyPlayed,
    MostPlayed,
}

impl RedesignCollection {
    /// Match the ROM states represented by this collection.
    ///
    /// Favorites, RecentlyPlayed, and MostPlayed are filtered by config metadata
    /// rather than ROM verification state. Missing sets are deliberately excluded
    /// from Issues so the two collections remain useful, disjoint views.
    pub fn matches_status(self, status: RomStatus) -> bool {
        match self {
            Self::AllGames | Self::Favorites | Self::RecentlyPlayed | Self::MostPlayed => true,
            Self::Available => matches!(status, RomStatus::Available),
            Self::Missing => matches!(status, RomStatus::Missing),
            Self::Issues => matches!(
                status,
                RomStatus::ChdMissing
                    | RomStatus::ChdRequired
                    | RomStatus::Incorrect
                    | RomStatus::NotWorking
                    | RomStatus::Preliminary
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Directories,
    Appearance,
    Performance,
    Shaders,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct YearDecade {
    start: u16,
}

impl YearDecade {
    pub const FILTER_CHOICES: [Self; 7] = [
        Self { start: 1960 },
        Self { start: 1970 },
        Self { start: 1980 },
        Self { start: 1990 },
        Self { start: 2000 },
        Self { start: 2010 },
        Self { start: 2020 },
    ];

    pub fn label(self) -> String {
        format!("{}s", self.start)
    }

    pub fn range(self) -> (u16, u16) {
        (self.start, self.start.saturating_add(9))
    }

    pub fn from_year(year: u16) -> Option<Self> {
        Self::FILTER_CHOICES.iter().copied().find(|decade| {
            let (start, end) = decade.range();
            (start..=end).contains(&year)
        })
    }
}

pub struct RedesignState {
    pub screen: RedesignScreen,
    pub detail_game_index: Option<usize>,
    pub detail_tab: DetailTab,
    pub software_search_buf: String,
    pub selected_software: Option<(String, String)>,
    pub collection: RedesignCollection,
    pub selected_manufacturer: Option<String>,
    pub selected_category: Option<String>,
    pub year_decade: Option<YearDecade>,
    pub chd_only: bool,
    pub manufacturer_open: bool,
    pub category_open: bool,
    pub year_open: bool,
    pub manufacturer_search_buf: String,
    pub category_search_buf: String,
    /// The library sidebar becomes an on-demand drawer on narrow windows.
    pub narrow_sidebar_open: bool,
    pub expanded_parents: HashSet<String>,
    pub settings_section: SettingsSection,
    /// One-shot request consumed by whichever library search field is visible.
    pub search_focus_requested: bool,
    pub style_applied: bool,
    /// Legacy style snapshot restored when leaving the redesign shell.
    pub previous_style: Option<egui::Style>,
    /// Cached flattened row indices for the game table (rebuilt when filters change).
    pub table_rows: Vec<TableRow>,
    pub table_rows_dirty: bool,
    /// Currently selected row index in `table_rows` for keyboard navigation.
    pub selected_row: Option<usize>,
    pub scroll_to_selected_row: bool,
    /// Active table sort column & direction (synced with AppConfig).
    pub sort_column: SortColumn,
    pub sort_direction: SortDirection,
    /// Whether the user explicitly clicked a column header for the current collection.
    pub user_sort_override: bool,
    /// Cached sidebar stats (rebuilt when game list changes).
    pub sidebar_stats: SidebarStats,
    pub sidebar_stats_dirty: bool,
    /// Local search buffer — debounced before applying to filter_settings.
    pub search_text_buf: String,
    search_buf_initialized: bool,
    filters_initialized: bool,
    pub search_debounce_deadline: Option<f64>,
    /// Avoid re-syncing filter_settings when nothing changed.
    filter_fingerprint: FilterFingerprint,
    /// Texture cache for artwork rendered by the redesign shell.
    pub artwork_loader: ArtworkLoader,
    /// Cached BGFX chains discovered from disk for Settings -> Shaders.
    pub discovered_bgfx_chains: Vec<BgfxChainInfo>,
    pub bgfx_cache_key: Option<(Option<PathBuf>, Option<String>)>,
    pub mame_validation_error: Option<String>,
}

#[derive(Default, Clone, PartialEq, Eq)]
struct FilterFingerprint {
    collection: RedesignCollection,
    chd_only: bool,
    manufacturer: Option<String>,
    category: Option<String>,
    year_decade: Option<YearDecade>,
    search_text: String,
    sort_column: SortColumn,
    sort_direction: SortDirection,
}

#[derive(Default, Clone)]
pub struct SidebarStats {
    pub all: usize,
    pub available: usize,
    pub favorites: usize,
    pub missing: usize,
    pub issues: usize,
    pub recently_played: usize,
    pub most_played: usize,
    pub chd_count: usize,
    pub manufacturers: Vec<(String, usize)>,
    pub categories: Vec<(String, usize)>,
    pub decades: Vec<YearDecade>,
    pub games_len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableRow {
    Parent { index: usize, clone_count: usize },
    Clone { index: usize },
}

impl TableRow {
    pub fn game_index(&self) -> usize {
        match *self {
            Self::Parent { index, .. } | Self::Clone { index } => index,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardNavKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Enter,
    Space,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryNavOutcome {
    SelectionMoved { row: usize, game_index: usize },
    LaunchGame(usize),
    OpenDetail(usize),
}

impl Default for RedesignState {
    fn default() -> Self {
        Self {
            screen: RedesignScreen::default(),
            detail_game_index: None,
            detail_tab: DetailTab::default(),
            software_search_buf: String::new(),
            selected_software: None,
            collection: RedesignCollection::default(),
            selected_manufacturer: None,
            selected_category: None,
            year_decade: None,
            chd_only: false,
            manufacturer_open: false,
            category_open: false,
            year_open: false,
            manufacturer_search_buf: String::new(),
            category_search_buf: String::new(),
            narrow_sidebar_open: false,
            expanded_parents: HashSet::new(),
            settings_section: SettingsSection::default(),
            search_focus_requested: false,
            style_applied: false,
            previous_style: None,
            table_rows: Vec::new(),
            table_rows_dirty: true,
            selected_row: None,
            scroll_to_selected_row: false,
            sort_column: SortColumn::Name,
            sort_direction: SortDirection::Ascending,
            user_sort_override: false,
            sidebar_stats: SidebarStats::default(),
            sidebar_stats_dirty: true,
            search_text_buf: String::new(),
            search_buf_initialized: false,
            filters_initialized: false,
            search_debounce_deadline: None,
            filter_fingerprint: FilterFingerprint::default(),
            artwork_loader: ArtworkLoader::new(),
            discovered_bgfx_chains: Vec::new(),
            bgfx_cache_key: None,
            mame_validation_error: None,
        }
    }
}

impl RedesignState {
    pub fn active_nav_tab(&self) -> RedesignNavTab {
        match self.screen {
            RedesignScreen::Library | RedesignScreen::Detail => RedesignNavTab::Library,
            RedesignScreen::Verification => RedesignNavTab::Verification,
            RedesignScreen::Settings => RedesignNavTab::Settings,
        }
    }

    pub fn open_detail(&mut self, game_index: usize) {
        self.detail_game_index = Some(game_index);
        self.detail_tab = DetailTab::Overview;
        self.software_search_buf.clear();
        self.selected_software = None;
        self.screen = RedesignScreen::Detail;
    }

    pub fn back_to_library(&mut self) {
        self.screen = RedesignScreen::Library;
    }

    pub fn clear_selection(&mut self) {
        self.detail_game_index = None;
        self.selected_row = None;
        self.selected_software = None;
        if self.screen == RedesignScreen::Detail {
            self.back_to_library();
        }
    }

    pub fn navigate_to(&mut self, tab: RedesignNavTab) {
        self.screen = match tab {
            RedesignNavTab::Library => RedesignScreen::Library,
            RedesignNavTab::Verification => RedesignScreen::Verification,
            RedesignNavTab::Settings => RedesignScreen::Settings,
        };
    }

    pub fn mark_table_dirty(&mut self) {
        self.table_rows_dirty = true;
    }

    pub fn mark_sidebar_stats_dirty(&mut self) {
        self.sidebar_stats_dirty = true;
    }

    pub fn ensure_search_buf(&mut self, current: &str) {
        if !self.search_buf_initialized {
            self.search_text_buf = current.to_string();
            self.search_buf_initialized = true;
        }
    }

    pub fn ensure_filters_initialized(
        &mut self,
        fs: &FilterSettings,
        sort_column: SortColumn,
        sort_direction: SortDirection,
    ) {
        if self.filters_initialized {
            return;
        }
        self.filters_initialized = true;
        self.sort_column = sort_column;
        self.sort_direction = sort_direction;
        self.chd_only = fs.other_filters.show_chd_games;
        self.selected_manufacturer = fs
            .selected_manufacturers
            .iter()
            .next()
            .cloned()
            .or_else(|| (!fs.manufacturer.is_empty()).then(|| fs.manufacturer.clone()));
        self.selected_category = fs.catver_category.clone();
        self.year_decade = fs
            .year_from
            .trim()
            .parse::<u16>()
            .ok()
            .and_then(YearDecade::from_year);
        self.collection = if fs.other_filters.show_favorites || fs.show_favorites_only {
            RedesignCollection::Favorites
        } else if !fs.availability_filters.show_unavailable
            && fs.availability_filters.show_available
        {
            RedesignCollection::Available
        } else if !fs.availability_filters.show_available
            && fs.availability_filters.show_unavailable
        {
            RedesignCollection::Missing
        } else {
            RedesignCollection::AllGames
        };
    }

    pub fn request_search_focus(&mut self) {
        self.search_focus_requested = true;
    }

    pub fn take_search_focus_request(&mut self) -> bool {
        std::mem::take(&mut self.search_focus_requested)
    }

    pub fn invalidate_on_games_loaded(&mut self, games_len: usize) {
        if self.sidebar_stats.games_len != games_len {
            self.mark_table_dirty();
            self.mark_sidebar_stats_dirty();
            self.filter_fingerprint = FilterFingerprint::default();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mark_filters_synced(
        &mut self,
        collection: RedesignCollection,
        chd_only: bool,
        manufacturer: &Option<String>,
        category: &Option<String>,
        year_decade: Option<YearDecade>,
        search_text: &str,
        sort_column: SortColumn,
        sort_direction: SortDirection,
    ) {
        self.filter_fingerprint = FilterFingerprint {
            collection,
            chd_only,
            manufacturer: manufacturer.clone(),
            category: category.clone(),
            year_decade,
            search_text: search_text.to_string(),
            sort_column,
            sort_direction,
        };
    }

    pub fn sync_selected_row_with_game(&mut self, selected_game: Option<usize>) {
        self.selected_row = selected_game.and_then(|game_idx| {
            self.table_rows
                .iter()
                .position(|row| row.game_index() == game_idx)
        });
    }

    pub fn invalidate_bgfx_cache(&mut self) {
        self.bgfx_cache_key = None;
    }

    pub fn apply_library_keyboard_nav(
        &mut self,
        key: KeyboardNavKey,
        fallback_selected_game: Option<usize>,
    ) -> Option<LibraryNavOutcome> {
        const PAGE_STEP: usize = 20;

        if self.table_rows.is_empty() {
            return None;
        }

        let len = self.table_rows.len();
        let current_row = self.selected_row.or_else(|| {
            fallback_selected_game.and_then(|game_idx| {
                self.table_rows
                    .iter()
                    .position(|row| row.game_index() == game_idx)
            })
        });

        match key {
            KeyboardNavKey::Up => {
                let next_row = match current_row {
                    Some(r) => r.saturating_sub(1),
                    None => 0,
                };
                self.selected_row = Some(next_row);
                self.scroll_to_selected_row = true;
                Some(LibraryNavOutcome::SelectionMoved {
                    row: next_row,
                    game_index: self.table_rows[next_row].game_index(),
                })
            }
            KeyboardNavKey::Down => {
                let next_row = match current_row {
                    Some(r) => (r + 1).min(len - 1),
                    None => 0,
                };
                self.selected_row = Some(next_row);
                self.scroll_to_selected_row = true;
                Some(LibraryNavOutcome::SelectionMoved {
                    row: next_row,
                    game_index: self.table_rows[next_row].game_index(),
                })
            }
            KeyboardNavKey::PageUp => {
                let next_row = match current_row {
                    Some(r) => r.saturating_sub(PAGE_STEP),
                    None => 0,
                };
                self.selected_row = Some(next_row);
                self.scroll_to_selected_row = true;
                Some(LibraryNavOutcome::SelectionMoved {
                    row: next_row,
                    game_index: self.table_rows[next_row].game_index(),
                })
            }
            KeyboardNavKey::PageDown => {
                let next_row = match current_row {
                    Some(r) => (r + PAGE_STEP).min(len - 1),
                    None => PAGE_STEP.min(len - 1),
                };
                self.selected_row = Some(next_row);
                self.scroll_to_selected_row = true;
                Some(LibraryNavOutcome::SelectionMoved {
                    row: next_row,
                    game_index: self.table_rows[next_row].game_index(),
                })
            }
            KeyboardNavKey::Enter => {
                let row = current_row?;
                let game_index = self.table_rows.get(row)?.game_index();
                Some(LibraryNavOutcome::LaunchGame(game_index))
            }
            KeyboardNavKey::Space => {
                let row = current_row?;
                let game_index = self.table_rows.get(row)?.game_index();
                Some(LibraryNavOutcome::OpenDetail(game_index))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RedesignCollection, RedesignState, YearDecade};
    use crate::models::RomStatus;

    #[test]
    fn filter_decades_are_fixed_to_1960s_through_2020s() {
        let sixties = YearDecade::from_year(1965).expect("valid four-digit year");
        let twenties = YearDecade::from_year(2029).expect("valid filter year");

        assert_eq!(sixties.label(), "1960s");
        assert_eq!(sixties.range(), (1960, 1969));
        assert_eq!(twenties.label(), "2020s");
        assert_eq!(twenties.range(), (2020, 2029));
        assert_eq!(
            YearDecade::FILTER_CHOICES.map(|decade| decade.label()),
            [
                "1960s", "1970s", "1980s", "1990s", "2000s", "2010s", "2020s"
            ]
        );
        assert_eq!(YearDecade::from_year(1959), None);
        assert_eq!(YearDecade::from_year(2030), None);
    }

    #[test]
    fn missing_and_issues_are_disjoint_status_collections() {
        assert!(RedesignCollection::Missing.matches_status(RomStatus::Missing));
        assert!(!RedesignCollection::Issues.matches_status(RomStatus::Missing));

        for status in [
            RomStatus::ChdMissing,
            RomStatus::ChdRequired,
            RomStatus::Incorrect,
            RomStatus::NotWorking,
            RomStatus::Preliminary,
        ] {
            assert!(RedesignCollection::Issues.matches_status(status));
            assert!(!RedesignCollection::Missing.matches_status(status));
        }

        assert!(!RedesignCollection::Issues.matches_status(RomStatus::Available));
        assert!(!RedesignCollection::Issues.matches_status(RomStatus::Unknown));
    }

    #[test]
    fn search_focus_request_is_consumed_once() {
        let mut state = RedesignState::default();

        assert!(!state.take_search_focus_request());
        state.request_search_focus();
        assert!(state.take_search_focus_request());
        assert!(!state.take_search_focus_request());
    }
}
