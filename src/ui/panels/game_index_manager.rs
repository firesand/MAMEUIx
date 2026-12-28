// src/ui/game_index_manager.rs
// Game indexing, filtering, and search management module

use crate::models::*;
use crate::utils::enhanced_search::{EnhancedSearchEngine, SearchConfig, SearchStats};
use crate::utils::hardware_filter::HardwareFilter;
use rayon::prelude::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub struct GameIndexManager {
    // Core indexing
    pub game_index: Option<GameIndex>,
    pub filtered_games_cache: Vec<usize>,
    pub filter_cache_dirty: bool,
    last_hide_romless_systems: bool,
    pub last_filter_update: Instant,

    // Search management
    pub search_debounce_timer: Option<Instant>,
    pub pending_search: Option<String>,

    // Enhanced search engine
    pub enhanced_search: Option<EnhancedSearchEngine>,

    // Category management - REMOVED

    // Performance settings
    pub search_debounce_ms: u64,
    pub max_cache_size: usize,

    // Whether a title search also matches the set name, manufacturer and
    // year. It belongs to the UI in use, not to the stored filters.
    search_all_fields: bool,
}

impl GameIndexManager {
    pub fn new() -> Self {
        Self {
            game_index: None,
            filtered_games_cache: Vec::new(),
            filter_cache_dirty: true,
            last_hide_romless_systems: true,
            last_filter_update: Instant::now(),
            search_debounce_timer: None,
            pending_search: None,
            enhanced_search: Some(EnhancedSearchEngine::new(SearchConfig::default())),
            search_debounce_ms: 300, // Default 300ms debounce
            max_cache_size: 100,
            search_all_fields: false,
        }
    }

    /// Make a title search match the set name, manufacturer and year as well,
    /// as a single search box without a field selector should. Returns whether
    /// this changed, in which case the filtered games are recomputed.
    pub fn set_search_all_fields(&mut self, all_fields: bool) -> bool {
        if self.search_all_fields == all_fields {
            return false;
        }
        self.search_all_fields = all_fields;
        self.filter_cache_dirty = true;
        true
    }

    /// Initialize with performance settings
    pub fn with_settings(mut self, search_debounce_ms: u64, max_cache_size: usize) -> Self {
        self.search_debounce_ms = search_debounce_ms;
        self.max_cache_size = max_cache_size;
        self
    }

    /// Build game index for fast lookup - CRITICAL for performance!
    pub fn build_game_index(&mut self, games: &[Game], favorites: &HashSet<String>) {
        log::debug!("Building optimized game index for {} games...", games.len());
        let start = Instant::now();

        self.game_index = Some(GameIndex::build_from_slice(games, favorites.clone()));

        let elapsed = start.elapsed();
        log::debug!("Game index built in {:.2}s", elapsed.as_secs_f32());

        // Initialize enhanced search engine with games data
        if let Some(ref mut search_engine) = self.enhanced_search
            && let Err(e) = search_engine.initialize_fulltext_index(games)
        {
            log::warn!("Failed to initialize full-text search: {}", e);
        }

        // Force filter update with new index
        self.filter_cache_dirty = true;
    }

    /// OPTIMIZED: Update filtered games cache with new multi-selection filters
    pub fn update_filtered_games_cache(
        &mut self,
        games: &[Game],
        _selected_filter: FilterCategory, // Deprecated parameter, kept for compatibility
        filter_settings: &FilterSettings,
        hidden_categories: &HashSet<String>,
        hardware_filter: Option<&HardwareFilter>,
    ) {
        if !self.filter_cache_dirty
            && self.last_hide_romless_systems == filter_settings.hide_romless_systems
        {
            return;
        }

        let start = Instant::now();

        // Start with all games
        self.filtered_games_cache = (0..games.len()).collect();

        // Apply new multi-selection filters
        let favorites = if let Some(idx) = &self.game_index {
            idx.favorites.clone()
        } else {
            HashSet::new()
        };
        self.apply_categorized_filters_with_favorites(
            games,
            filter_settings,
            &favorites,
            hidden_categories,
            hardware_filter,
        );

        // Apply search filter only if there's text. Cache entries are scoped to
        // the complete filter state: a query cached for one manufacturer or
        // decade must never replace the result for another selection.
        if !filter_settings.search_text.is_empty() {
            let search_key = Self::filtered_search_cache_key(
                filter_settings,
                hidden_categories,
                self.search_all_fields,
            );

            if let Some(ref index) = self.game_index {
                if let Some(cached) = index.get_cached_search(&search_key) {
                    // This entry already represents this exact filter/search
                    // combination, so it is safe to use as the final result.
                    self.filtered_games_cache = cached.to_vec();
                } else {
                    // Cache miss - search and cache the result
                    self.apply_search_filter_optimized(
                        games,
                        &filter_settings.search_text,
                        &filter_settings.search_mode,
                        hardware_filter,
                    );

                    // Store in cache for next time
                    if let Some(index) = &mut self.game_index {
                        index.cache_search(search_key.clone(), self.filtered_games_cache.clone());
                    }
                }
            } else {
                // No index available, do regular search
                self.apply_search_filter_optimized(
                    games,
                    &filter_settings.search_text,
                    &filter_settings.search_mode,
                    hardware_filter,
                );
            }
        }

        self.filter_cache_dirty = false;
        self.last_hide_romless_systems = filter_settings.hide_romless_systems;
        self.last_filter_update = Instant::now();

        let elapsed = start.elapsed();
        if elapsed.as_millis() > 50 {
            log::warn!(
                "Filter update took {}ms for {} results",
                elapsed.as_millis(),
                self.filtered_games_cache.len()
            );
        }
    }

    fn filtered_search_cache_key(
        filters: &FilterSettings,
        hidden_categories: &HashSet<String>,
        all_fields: bool,
    ) -> String {
        let mut manufacturers: Vec<_> = filters.selected_manufacturers.iter().collect();
        manufacturers.sort_unstable();
        let mut hidden: Vec<_> = if filters.apply_hidden_categories {
            hidden_categories.iter().collect()
        } else {
            Vec::new()
        };
        hidden.sort_unstable();

        // Prefix keeps these final-result entries separate from the legacy list
        // widgets, which still cache plain text queries in the same GameIndex.
        format!(
            "__manager_v4__|q={:?}|mode={:?}|all_fields={all_fields}|availability={}:{}|status={}:{}|other={}:{}:{}|mfr={:?}|year={:?}:{:?}|hardware={:?}:{:?}:{:?}|catver={:?}|apply_hidden={}|hidden={:?}|hide_romless={}",
            filters.search_text,
            filters.search_mode,
            filters.availability_filters.show_available,
            filters.availability_filters.show_unavailable,
            filters.status_filters.show_working,
            filters.status_filters.show_not_working,
            filters.other_filters.show_favorites,
            filters.other_filters.show_parents_only,
            filters.other_filters.show_chd_games,
            manufacturers,
            filters.year_from,
            filters.year_to,
            filters.cpu_filter,
            filters.device_filter,
            filters.sound_filter,
            filters.catver_category,
            filters.apply_hidden_categories,
            hidden,
            filters.hide_romless_systems,
        )
    }

    /// Apply the new categorized multi-selection filters
    fn apply_categorized_filters_with_favorites(
        &mut self,
        games: &[Game],
        filters: &FilterSettings,
        favorites: &HashSet<String>,
        hidden_categories: &HashSet<String>,
        hardware_filter: Option<&HardwareFilter>,
    ) {
        let hardware_fields_active = !filters.cpu_filter.is_empty()
            || !filters.device_filter.is_empty()
            || !filters.sound_filter.is_empty();

        self.filtered_games_cache.retain(|&idx| {
            if let Some(game) = games.get(idx) {
                // AVAILABILITY check (OR within category)
                let availability_match = {
                    let avail = &filters.availability_filters;
                    // If no filters selected, show all
                    if !avail.show_available && !avail.show_unavailable {
                        true
                    } else {
                        (avail.show_available && matches!(game.status, RomStatus::Available))
                            || (avail.show_unavailable
                                && !matches!(game.status, RomStatus::Available))
                    }
                };

                // STATUS check (OR within category)
                let status_match = {
                    let status = &filters.status_filters;
                    // If no filters selected, show all
                    if !status.show_working && !status.show_not_working {
                        true
                    } else {
                        let is_working =
                            matches!(game.driver_status.as_str(), "good" | "imperfect");
                        (status.show_working && is_working)
                            || (status.show_not_working && !is_working)
                    }
                };

                // OTHERS check (AND across active predicates)
                let others_match = {
                    let others = &filters.other_filters;
                    (!others.show_favorites || favorites.contains(&game.name))
                        && (!others.show_parents_only || !game.is_clone)
                        && (!others.show_chd_games || game.requires_chd)
                };

                let hardware_match = if !hardware_fields_active {
                    true
                } else if let Some(hw) = hardware_filter {
                    hw.matches_hardware_filters(
                        &game.name,
                        &filters.cpu_filter,
                        &filters.device_filter,
                        &filters.sound_filter,
                    )
                } else {
                    false
                };

                let catver_match = filters
                    .catver_category
                    .as_ref()
                    .is_none_or(|cat| &game.category == cat);

                let hidden_match =
                    !filters.apply_hidden_categories || !hidden_categories.contains(&game.category);

                // AND logic between categories
                filters.rom_requirement_matches(game.requires_roms)
                    && availability_match
                    && status_match
                    && others_match
                    && hardware_match
                    && catver_match
                    && hidden_match
                    && filters.manufacturer_matches(&game.manufacturer)
                    && filters.year_matches(&game.year)
            } else {
                false
            }
        });
    }

    fn hardware_search_match(
        game: &Game,
        search_lower: &str,
        search_mode: &SearchMode,
        hardware_filter: Option<&HardwareFilter>,
    ) -> bool {
        match search_mode {
            SearchMode::Cpu => {
                hardware_filter.is_some_and(|hw| hw.game_uses_cpu(&game.name, search_lower))
                    || game.cpus.iter().any(|c| {
                        c.name.to_lowercase().contains(search_lower)
                            || c.tag.to_lowercase().contains(search_lower)
                    })
            }
            SearchMode::Device => {
                hardware_filter.is_some_and(|hw| hw.game_uses_device(&game.name, search_lower))
                    || game.controls.to_lowercase().contains(search_lower)
                    || game.driver.to_lowercase().contains(search_lower)
                    || game.displays.iter().any(|d| {
                        d.display_type.to_lowercase().contains(search_lower)
                            || d.tag.to_lowercase().contains(search_lower)
                    })
                    || game
                        .software_lists
                        .iter()
                        .any(|s| s.to_lowercase().contains(search_lower))
            }
            SearchMode::Sound => {
                hardware_filter.is_some_and(|hw| hw.game_uses_sound(&game.name, search_lower))
                    || game.audio_chips.iter().any(|c| {
                        c.name.to_lowercase().contains(search_lower)
                            || c.tag.to_lowercase().contains(search_lower)
                    })
            }
            _ => false,
        }
    }

    /// ENHANCED: Apply search filter with multiple search strategies
    fn apply_search_filter_optimized(
        &mut self,
        games: &[Game],
        search_text: &str,
        search_mode: &SearchMode,
        hardware_filter: Option<&HardwareFilter>,
    ) {
        let all_fields = self.search_all_fields
            && matches!(search_mode, SearchMode::GameTitle | SearchMode::TitleOrRom);

        // The engine searches the current candidates only, so a limit on its
        // results never drops a game that the other filters let through.
        if let Some(ref mut search_engine) = self.enhanced_search {
            self.filtered_games_cache = if all_fields {
                search_engine.search_every_field(games, &self.filtered_games_cache, search_text)
            } else {
                search_engine.search_candidates(
                    games,
                    Some(&self.filtered_games_cache),
                    search_text,
                    search_mode,
                    hardware_filter,
                )
            };
            return;
        }

        // Fallback: basic search without the engine
        let search_lower = search_text.to_lowercase();
        let matches = |idx: &usize| {
            games.get(*idx).is_some_and(|game| {
                Self::text_search_match(
                    game,
                    &search_lower,
                    search_mode,
                    all_fields,
                    hardware_filter,
                )
            })
        };

        // Use parallel processing for large datasets (huge speedup!)
        if self.filtered_games_cache.len() > 1000 {
            self.filtered_games_cache = self
                .filtered_games_cache
                .par_iter() // Parallel iterator from rayon
                .filter(|idx| matches(idx))
                .copied()
                .collect();
        } else {
            // Sequential processing for smaller datasets
            self.filtered_games_cache.retain(matches);
        }
    }

    /// Whether a game matches a plain-text search.
    fn text_search_match(
        game: &Game,
        search_lower: &str,
        search_mode: &SearchMode,
        all_fields: bool,
        hardware_filter: Option<&HardwareFilter>,
    ) -> bool {
        match search_mode {
            SearchMode::GameTitle if all_fields => search_lower
                .split_whitespace()
                .all(|word| EnhancedSearchEngine::any_field_contains(game, word)),
            SearchMode::GameTitle => game.description.to_lowercase().contains(search_lower),
            SearchMode::TitleOrRom => {
                game.description.to_lowercase().contains(search_lower)
                    || game.name.to_lowercase().contains(search_lower)
            }
            SearchMode::Manufacturer => game.manufacturer.to_lowercase().contains(search_lower),
            SearchMode::RomFileName => game.name.to_lowercase().contains(search_lower),
            SearchMode::Year => game.year.to_lowercase().contains(search_lower),
            SearchMode::Status => game
                .status
                .description()
                .to_lowercase()
                .contains(search_lower),
            SearchMode::Cpu | SearchMode::Device | SearchMode::Sound => {
                Self::hardware_search_match(game, search_lower, search_mode, hardware_filter)
            }
            // Enhanced search modes shouldn't reach here, but just in case
            SearchMode::FuzzySearch | SearchMode::FullText | SearchMode::Regex => {
                game.description.to_lowercase().contains(search_lower)
            }
        }
    }

    /// Handle search input with debouncing
    pub fn handle_search_input(&mut self, new_text: String) {
        self.pending_search = Some(new_text);
        self.search_debounce_timer = Some(Instant::now());
    }

    /// Process pending search after debounce delay
    pub fn process_pending_search(&mut self) -> Option<String> {
        if let Some(pending) = &self.pending_search
            && let Some(timer) = self.search_debounce_timer
        {
            let delay = Duration::from_millis(self.search_debounce_ms);

            if timer.elapsed() >= delay {
                // Return the pending search text for application
                let result = pending.clone();
                self.pending_search = None;
                self.search_debounce_timer = None;
                self.filter_cache_dirty = true;
                return Some(result);
            }
        }
        None
    }

    /// Check if there's a pending search
    pub fn has_pending_search(&self) -> bool {
        self.pending_search.is_some()
    }

    /// Check if pending search should be processed based on debounce timer
    pub fn should_process_pending_search(&self, debounce_ms: u64) -> bool {
        if let Some(timer) = self.search_debounce_timer {
            let delay = Duration::from_millis(debounce_ms);
            timer.elapsed() >= delay
        } else {
            false
        }
    }

    /// Get filtered games cache
    pub fn get_filtered_games(&self) -> &[usize] {
        &self.filtered_games_cache
    }

    /// Check if filter cache is dirty
    pub fn is_cache_dirty(&self) -> bool {
        self.filter_cache_dirty
    }

    /// Mark cache as dirty
    pub fn mark_cache_dirty(&mut self) {
        self.filter_cache_dirty = true;
    }

    /// Get search cache statistics
    pub fn get_cache_stats(&self) -> (usize, usize) {
        if let Some(index) = &self.game_index {
            (index.search_cache.len(), index.max_cache_size)
        } else {
            (0, self.max_cache_size)
        }
    }

    /// Update favorites in the index
    pub fn update_favorites(&mut self, games: &[Game], favorites: &HashSet<String>) {
        if let Some(index) = &mut self.game_index {
            index.update_favorites(games, favorites);
            index.clear_cache();
        }
        self.filter_cache_dirty = true;
    }

    /// Configure enhanced search settings
    pub fn configure_enhanced_search(&mut self, config: SearchConfig) {
        if let Some(ref mut search_engine) = self.enhanced_search {
            search_engine.update_config(config);
        }
        if let Some(index) = &mut self.game_index {
            index.clear_cache();
        }
        self.filter_cache_dirty = true;
    }

    /// Get enhanced search statistics
    pub fn get_enhanced_search_stats(&self) -> Option<SearchStats> {
        self.enhanced_search
            .as_ref()
            .map(|engine| engine.get_stats())
    }

    /// Clear regex cache to free memory
    pub fn clear_regex_cache() {
        EnhancedSearchEngine::clear_regex_cache();
    }

    /// Check if enhanced search is available
    pub fn has_enhanced_search(&self) -> bool {
        self.enhanced_search.is_some()
    }

    /// Jump to game starting with character
    pub fn jump_to_game_starting_with(
        &self,
        games: &[Game],
        character: char,
        expanded_rows_cache: &[crate::ui::panels::game_list::RowData],
    ) -> Option<usize> {
        let search_char = character.to_lowercase().to_string();

        // Search through the expanded rows cache (which includes the current filter and sort)
        if let Some(row_index) = expanded_rows_cache.iter().position(|row| {
            if let Some(game) = games.get(row.game_idx) {
                // Jump based on game description (what's shown in the Game column)
                game.description.to_lowercase().starts_with(&search_char)
            } else {
                false
            }
        }) {
            // Found a game - get the actual game index
            if let Some(row_data) = expanded_rows_cache.get(row_index) {
                return Some(row_data.game_idx);
            }
        }
        None
    }

    /// Reset the manager
    pub fn reset(&mut self) {
        self.game_index = None;
        self.filtered_games_cache.clear();
        self.filter_cache_dirty = true;
        self.search_debounce_timer = None;
        self.pending_search = None;
        self.last_filter_update = Instant::now();
    }

    /// Get performance statistics
    pub fn get_stats(&self) -> GameIndexStats {
        GameIndexStats {
            has_index: self.game_index.is_some(),
            filtered_count: self.filtered_games_cache.len(),
            cache_dirty: self.filter_cache_dirty,
            search_cache_size: self.get_cache_stats().0,
            max_cache_size: self.get_cache_stats().1,
            last_update: self.last_filter_update,
        }
    }
}

impl Default for GameIndexManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Game index statistics
#[derive(Debug, Clone)]
pub struct GameIndexStats {
    pub has_index: bool,
    pub filtered_count: usize,
    pub cache_dirty: bool,
    pub search_cache_size: usize,
    pub max_cache_size: usize,
    pub last_update: Instant,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, title: &str, manufacturer: &str, year: &str) -> Game {
        Game {
            name: name.to_string(),
            description: title.to_string(),
            manufacturer: manufacturer.to_string(),
            year: year.to_string(),
            driver: "test".to_string(),
            driver_status: "good".to_string(),
            status: RomStatus::Available,
            parent: None,
            category: "Test".to_string(),
            play_count: 0,
            is_clone: false,
            is_device: false,
            is_bios: false,
            controls: String::new(),
            requires_chd: false,
            chd_name: None,
            verification_status: None,
            ..Default::default()
        }
    }

    fn manager_with_index(games: &[Game]) -> GameIndexManager {
        let mut manager = GameIndexManager::new();
        manager.enhanced_search = None;
        manager.game_index = Some(GameIndex::build_from_slice(games, HashSet::new()));
        manager
    }

    fn update(manager: &mut GameIndexManager, games: &[Game], filters: &FilterSettings) {
        manager.update_filtered_games_cache(
            games,
            FilterCategory::All,
            filters,
            &HashSet::new(),
            None,
        );
    }

    #[test]
    fn manufacturer_and_year_filters_are_anded() {
        let games = vec![
            game("capcom89", "Capcom 1989", "Capcom", "1989"),
            game("capcom91", "Capcom 1991", "Capcom", "1991"),
            game("sega89", "Sega 1989", "Sega", "1989"),
            game("unknown", "Unknown year", "Capcom", "????"),
        ];
        let mut manager = manager_with_index(&games);
        let mut filters = FilterSettings {
            year_from: "1980".to_string(),
            year_to: "1989".to_string(),
            ..FilterSettings::default()
        };
        filters.selected_manufacturers.insert("Capcom".to_string());

        update(&mut manager, &games, &filters);

        assert_eq!(manager.get_filtered_games(), &[0]);
    }

    #[test]
    fn cached_search_is_scoped_to_manufacturer_and_year_filters() {
        let games = vec![
            game("sf", "Street Fighter", "Capcom", "1987"),
            game("streetsm", "Street Smart", "SNK", "1989"),
            game("sf2", "Street Fighter II", "Capcom", "1991"),
        ];
        let mut manager = manager_with_index(&games);
        let mut filters = FilterSettings {
            search_text: "Street".to_string(),
            ..FilterSettings::default()
        };

        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[0, 1, 2]);

        filters.selected_manufacturers.insert("Capcom".to_string());
        filters.year_from = "1980".to_string();
        filters.year_to = "1989".to_string();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[0]);

        filters.year_from = "1990".to_string();
        filters.year_to = "1999".to_string();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[2]);

        // Same manufacturer and query, earlier decade: this must hit the
        // decade-specific entry rather than reuse the 1990s result.
        filters.year_from = "1980".to_string();
        filters.year_to = "1989".to_string();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[0]);

        filters.selected_manufacturers.clear();
        filters.selected_manufacturers.insert("SNK".to_string());
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[1]);

        // Return to an earlier combination to exercise a cache hit.
        filters.selected_manufacturers.clear();
        filters.selected_manufacturers.insert("Capcom".to_string());
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[0]);
    }

    #[test]
    fn narrowed_manufacturer_search_is_not_lost_to_global_rank_limit() {
        let mut games: Vec<_> = (0..120)
            .map(|index| game(&format!("other{index}"), "Street", "Other", "1987"))
            .collect();
        let target_index = games.len();
        games.push(game("target", "zzzz Street zzzz", "Capcom", "1987"));

        let mut manager = GameIndexManager::new();
        manager.game_index = Some(GameIndex::build_from_slice(&games, HashSet::new()));
        let mut filters = FilterSettings {
            search_text: "Street".to_string(),
            ..FilterSettings::default()
        };
        filters.selected_manufacturers.insert("Capcom".to_string());

        update(&mut manager, &games, &filters);

        assert_eq!(manager.get_filtered_games(), &[target_index]);
    }

    #[test]
    fn build_game_index_uses_slice_without_duplicating_games() {
        let games = vec![game("pacman", "Pac-Man", "Namco", "1980")];
        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &HashSet::new());

        let index = manager.game_index.as_ref().expect("index built");
        assert_eq!(index.parent_games, vec![0]);
        assert_eq!(index.get_game_index("pacman"), Some(0));
    }

    #[test]
    fn others_filters_are_anded_together() {
        let mut fav_only = game("fav_only", "Fav Only", "Namco", "1980");
        fav_only.requires_chd = false;
        let mut chd_only = game("chd_only", "CHD Only", "Namco", "1995");
        chd_only.requires_chd = true;
        let mut fav_and_chd_clone = game("fav_chd_clone", "Fav CHD Clone", "Namco", "1996");
        fav_and_chd_clone.requires_chd = true;
        fav_and_chd_clone.is_clone = true;
        let mut fav_chd_parent = game("fav_chd_parent", "Fav CHD Parent", "Namco", "1996");
        fav_chd_parent.requires_chd = true;

        let games = vec![fav_only, chd_only, fav_and_chd_clone, fav_chd_parent];
        let mut favs = HashSet::new();
        favs.insert("fav_only".to_string());
        favs.insert("fav_chd_clone".to_string());
        favs.insert("fav_chd_parent".to_string());

        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &favs);

        let mut filters = FilterSettings::default();
        filters.other_filters.show_favorites = true;
        filters.other_filters.show_chd_games = true;
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[2, 3]);

        filters.other_filters.show_parents_only = true;
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[3]);
    }

    #[test]
    fn hidden_categories_and_catver_category_filter_and_cache_key_isolation() {
        let mut g1 = game("g1", "Maze Classic", "Namco", "1980");
        g1.category = "Maze".to_string();
        let mut g2 = game("g2", "Quiz Mature", "Capcom", "1990");
        g2.category = "Quiz".to_string();
        let mut g3 = game("g3", "Maze Deluxe", "Namco", "1982");
        g3.category = "Maze".to_string();

        let games = vec![g1, g2, g3];
        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &HashSet::new());

        let mut hidden = HashSet::new();
        hidden.insert("Quiz".to_string());

        let mut filters = FilterSettings {
            search_text: "Classic".to_string(),
            apply_hidden_categories: true,
            ..FilterSettings::default()
        };

        manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
        assert_eq!(manager.get_filtered_games(), &[0]);

        // Disabling apply_hidden_categories must not hit stale hidden-category cache
        filters.search_text = "Quiz".to_string();
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
        assert!(manager.get_filtered_games().is_empty());

        filters.apply_hidden_categories = false;
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
        assert_eq!(manager.get_filtered_games(), &[1]);

        // catver_category filters and stays isolated in cache keys
        filters.search_text = "Maze".to_string();
        filters.catver_category = Some("Maze".to_string());
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
        assert_eq!(manager.get_filtered_games(), &[0, 2]);

        filters.catver_category = Some("Quiz".to_string());
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
        assert!(manager.get_filtered_games().is_empty());
    }

    #[test]
    fn scoped_search_and_hardware_filter_over_narrowed_candidates_without_500_doc_cap() {
        use std::io::Write;
        use tempfile::NamedTempFile;

        let mut games: Vec<Game> = (0..650)
            .map(|i| {
                let mut g = game(
                    &format!("arc{i:03}"),
                    &format!("Arcade Runner {i:03}"),
                    if i % 2 == 0 { "Capcom" } else { "Namco" },
                    "1988",
                );
                if i == 640 {
                    g.cpus.push(ChipInfo {
                        chip_type: "cpu".to_string(),
                        tag: "maincpu".to_string(),
                        name: "Zilog Z80".to_string(),
                        clock: Some(4_000_000),
                    });
                    g.audio_chips.push(ChipInfo {
                        chip_type: "audio".to_string(),
                        tag: "ym2151".to_string(),
                        name: "Yamaha YM2151".to_string(),
                        clock: Some(3_579_545),
                    });
                    g.displays.push(DisplayInfo {
                        tag: "screen".to_string(),
                        display_type: "vector".to_string(),
                        ..Default::default()
                    });
                }
                g
            })
            .collect();

        // Add one game matched via HardwareFilter INI
        games.push(game("ini_z80", "INI Z80 Game", "Capcom", "1988"));
        let mut cpu_ini = NamedTempFile::new().unwrap();
        writeln!(cpu_ini, "[Zilog Z80]\nini_z80").unwrap();
        let hw = HardwareFilter::load_from_ini_files(Some(cpu_ini.path()), None, None).unwrap();

        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &HashSet::new());

        // > 500 matches in FullText must not truncate at 500
        let mut filters = FilterSettings {
            search_text: "Arcade".to_string(),
            search_mode: SearchMode::FullText,
            ..FilterSettings::default()
        };
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games().len(), 650);

        // Narrowed by manufacturer + Regex mode (and invalid partial regex must not panic)
        filters.selected_manufacturers.insert("Capcom".to_string());
        filters.search_mode = SearchMode::Regex;
        filters.search_text = r"^Arcade Runner 640$".to_string();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[640]);

        filters.search_text = "[unclosed".to_string();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert!(manager.get_filtered_games().is_empty());

        // FuzzySearch over narrowed candidates
        filters.search_mode = SearchMode::FuzzySearch;
        filters.search_text = "INIZ80".to_string();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[650]);

        // Cpu/Sound/Device search over narrowed candidates with HardwareFilter + -listxml chips
        filters.search_mode = SearchMode::Cpu;
        filters.search_text = "z80".to_string();
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(
            &games,
            FilterCategory::All,
            &filters,
            &HashSet::new(),
            Some(&hw),
        );
        assert_eq!(manager.get_filtered_games(), &[640, 650]);

        filters.search_mode = SearchMode::Sound;
        filters.search_text = "ym2151".to_string();
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(
            &games,
            FilterCategory::All,
            &filters,
            &HashSet::new(),
            Some(&hw),
        );
        assert_eq!(manager.get_filtered_games(), &[640]);

        filters.search_mode = SearchMode::Device;
        filters.search_text = "vector".to_string();
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(
            &games,
            FilterCategory::All,
            &filters,
            &HashSet::new(),
            Some(&hw),
        );
        assert_eq!(manager.get_filtered_games(), &[640]);
    }
    #[test]
    fn a_single_search_box_finds_by_manufacturer_year_and_set_name() {
        let games = vec![
            game("ddonpach", "DoDonPachi", "Cave", "1997"),
            game("esprade", "ESP Ra.De.", "Cave", "1998"),
            game("cavelon", "Cavelon", "Jetsoft", "1983"),
            game("sf2", "Street Fighter II", "Capcom", "1991"),
        ];
        for engine in [
            None,
            Some(EnhancedSearchEngine::new(SearchConfig::default())),
        ] {
            let mut manager = manager_with_index(&games);
            manager.enhanced_search = engine;
            let mut filters = FilterSettings {
                search_text: "cave".into(),
                ..FilterSettings::default()
            };

            // The Game Title mode of the legacy shells keeps to the title.
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), [2]);

            // The same stored filters behind a single search box.
            assert!(manager.set_search_all_fields(true));
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), [0, 1, 2]);

            // Every word must be found, each in any field.
            for (query, expected) in [
                ("CAVE 1997", vec![0]),
                ("1991", vec![3]),
                ("esprade", vec![1]),
                ("fighter capcom", vec![3]),
                ("cave capcom", vec![]),
            ] {
                filters.search_text = query.into();
                manager.mark_cache_dirty();
                update(&mut manager, &games, &filters);
                assert_eq!(manager.get_filtered_games(), expected, "{query}");
            }

            // Switching back refreshes the results of an unchanged query.
            filters.search_text = "cave".into();
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), [0, 1, 2]);
            assert!(manager.set_search_all_fields(false));
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), [2]);
            assert!(!manager.set_search_all_fields(false));
        }
    }

    #[test]
    fn an_all_fields_search_stays_within_the_other_filters() {
        let mut games = vec![
            game("ddonpach", "DoDonPachi", "Cave", "1997"),
            game("esprade", "ESP Ra.De.", "Cave", "1998"),
            game("cavelon", "Cavelon", "Jetsoft", "1983"),
            game("cavesys", "Cave System Board", "Cave", "1997"),
        ];
        games[3].requires_roms = false;
        let mut manager = manager_with_index(&games);
        manager.set_search_all_fields(true);
        let mut filters = FilterSettings {
            search_text: "cave".into(),
            ..FilterSettings::default()
        };

        // Systems that need no ROMs stay hidden while that filter is on.
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), [0, 1, 2]);
        filters.hide_romless_systems = false;
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), [0, 1, 2, 3]);

        // A decade and a manufacturer narrow the search further.
        filters.year_from = "1990".into();
        filters.year_to = "1997".into();
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), [0, 3]);
        filters.year_from.clear();
        filters.year_to.clear();
        filters.selected_manufacturers.insert("Jetsoft".into());
        manager.mark_cache_dirty();
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), [2]);
    }

    #[test]
    fn romless_toggle_invalidates_same_query_results_in_both_directions() {
        let mut games = vec![
            game("arcade", "ROM Arcade", "Maker", "1980"),
            game("system", "ROM-less System", "Maker", "1980"),
            game("bios", "ROM BIOS", "Maker", "1980"),
        ];
        games[1].requires_roms = false;
        games[2].is_bios = true;
        games[2].is_device = true;
        let mut manager = manager_with_index(&games);
        let mut filters = FilterSettings {
            search_text: "ROM".into(),
            ..FilterSettings::default()
        };
        for (hide, expected) in [
            (true, vec![0, 2]),
            (false, vec![0, 1, 2]),
            (true, vec![0, 2]),
        ] {
            filters.hide_romless_systems = hide;
            // Do not manually invalidate: the exclusion itself is part of cache state.
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), expected, "hide={hide}");
        }
    }

    #[test]
    fn favorites_and_parent_filter_cannot_restore_romless_systems() {
        let mut games = vec![
            game("arcade", "Arcade", "Maker", "1980"),
            game("system", "System", "Maker", "1980"),
        ];
        games[1].requires_roms = false;
        let mut manager = manager_with_index(&games);
        let favorites = &mut manager.game_index.as_mut().unwrap().favorites;
        favorites.extend(["arcade".into(), "system".into()]);
        let mut filters = FilterSettings::default();
        filters.other_filters.show_favorites = true;
        filters.other_filters.show_parents_only = true;
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[0]);
        filters.hide_romless_systems = false;
        update(&mut manager, &games, &filters);
        assert_eq!(manager.get_filtered_games(), &[0, 1]);
    }

    #[test]
    fn enhanced_modes_keep_their_semantics_with_romless_and_manufacturer_filters() {
        let mut games = vec![
            game("sf2", "Street Fighter II", "Capcom", "1991"),
            game("console", "Street Fighter Console", "Capcom", "1991"),
            game("other", "Street Fighter Special", "Other", "1991"),
            game("pacman", "Pac Man", "Namco", "1980"),
        ];
        games[1].requires_roms = false;
        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &HashSet::new());
        for (mode, query, visible, all) in [
            (SearchMode::FullText, "Capcom", vec![0], vec![0, 1]),
            (
                SearchMode::FuzzySearch,
                "strt fgtr",
                vec![0, 2],
                vec![0, 1, 2],
            ),
            (
                SearchMode::Regex,
                "Street.*Fighter",
                vec![0, 2],
                vec![0, 1, 2],
            ),
        ] {
            let mut filters = FilterSettings {
                search_mode: mode.clone(),
                search_text: query.into(),
                ..FilterSettings::default()
            };
            assert!(filters.hide_romless_systems);
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), visible, "default {mode:?}");

            filters.selected_manufacturers.insert("Capcom".into());
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), &[0], "manufacturer {mode:?}");

            filters.hide_romless_systems = false;
            update(&mut manager, &games, &filters);
            assert_eq!(
                manager.get_filtered_games(),
                &[0, 1],
                "include ROM-less {mode:?}"
            );

            filters.selected_manufacturers.clear();
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), all, "unfiltered {mode:?}");

            // Revisit the same query/filter pair to check the cached result too.
            filters.hide_romless_systems = true;
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), visible, "cached {mode:?}");
        }
    }

    #[test]
    fn enhanced_rank_limits_apply_after_manufacturer_and_romless_filters() {
        let mut games: Vec<_> = (0..120)
            .map(|idx| game(&format!("other{idx}"), "Racing", "Other", "1990"))
            .collect();
        let target = games.len();
        games.push(game(
            "target",
            "A lengthy Racing title with several extra words",
            "Capcom",
            "1990",
        ));
        let mut romless = game("romless", "Racing", "Capcom", "1990");
        romless.requires_roms = false;
        games.push(romless);
        let mut manager = GameIndexManager::new();
        manager.configure_enhanced_search(SearchConfig {
            max_fuzzy_results: 1,
            fulltext_limit: 1,
            ..SearchConfig::default()
        });
        manager.build_game_index(&games, &HashSet::new());
        for mode in [
            SearchMode::FuzzySearch,
            SearchMode::FullText,
            SearchMode::Regex,
        ] {
            let mut filters = FilterSettings {
                search_mode: mode.clone(),
                search_text: "Racing".into(),
                ..FilterSettings::default()
            };
            filters.selected_manufacturers.insert("Capcom".into());
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), &[target], "{mode:?}");
        }
    }

    #[test]
    fn invalid_enhanced_patterns_do_not_fall_back_to_literal_titles() {
        let games = vec![game("bracket", "A title with [ bracket", "Maker", "1990")];
        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &HashSet::new());
        // Full text looks for plain words, where a bracket is an ordinary sign.
        for (mode, found) in [(SearchMode::Regex, vec![]), (SearchMode::FullText, vec![0])] {
            let filters = FilterSettings {
                search_mode: mode.clone(),
                search_text: "[".into(),
                ..FilterSettings::default()
            };
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), found, "{mode:?}");
        }
    }

    #[test]
    fn field_search_keeps_its_meaning_with_and_without_facets() {
        let games = vec![
            game("sega", "Capcom 1990", "Sega", "1987"),
            game("capcom", "Fighter", "Capcom", "1990"),
            game("namco", "Pacman", "Namco", "1980"),
        ];
        let mut manager = GameIndexManager::new();
        // Keep the real enhanced engine enabled: the regression was hidden by
        // older fixtures that disabled it before testing field-specific search.
        manager.build_game_index(&games, &HashSet::new());
        for (mode, query) in [
            (SearchMode::Manufacturer, "Capcom"),
            (SearchMode::Year, "1990"),
            (SearchMode::RomFileName, "capcom"),
        ] {
            let mut filters = FilterSettings {
                search_mode: mode.clone(),
                search_text: query.into(),
                ..FilterSettings::default()
            };
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), &[1], "unrestricted {mode:?}");

            filters.selected_manufacturers.insert("Sega".into());
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert!(
                manager.get_filtered_games().is_empty(),
                "Sega facet {mode:?}"
            );

            filters.selected_manufacturers.clear();
            filters.selected_manufacturers.insert("Capcom".into());
            manager.mark_cache_dirty();
            update(&mut manager, &games, &filters);
            assert_eq!(manager.get_filtered_games(), &[1], "Capcom facet {mode:?}");
        }
    }

    #[test]
    fn hardware_search_uses_ini_mappings_even_without_other_filters() {
        let directory = tempfile::tempdir().unwrap();
        let cpu = directory.path().join("cpu.ini");
        let device = directory.path().join("device.ini");
        let sound = directory.path().join("sound.ini");
        std::fs::write(&cpu, "[Z80]\nhardware_game\n").unwrap();
        std::fs::write(&device, "[V9938]\nhardware_game\n").unwrap();
        std::fs::write(&sound, "[YM2151]\nhardware_game\n").unwrap();
        let hardware =
            HardwareFilter::load_from_ini_files(Some(&cpu), Some(&device), Some(&sound)).unwrap();
        let mut misleading = game("wrong_fields", "Unrelated", "Sega", "1987");
        misleading.driver = "Z80".into();
        misleading.category = "YM2151".into();
        let games = vec![
            game("hardware_game", "Hardware game", "Sega", "1987"),
            misleading,
            game("excluded", "Excluded", "Namco", "1980"),
        ];
        let mut manager = GameIndexManager::new();
        manager.build_game_index(&games, &HashSet::new());

        for (mode, query) in [
            (SearchMode::Cpu, "Z80"),
            (SearchMode::Device, "V9938"),
            (SearchMode::Sound, "YM2151"),
        ] {
            let mut filters = FilterSettings {
                search_mode: mode.clone(),
                search_text: query.into(),
                ..FilterSettings::default()
            };
            for with_facet in [false, true] {
                if with_facet {
                    filters.selected_manufacturers.insert("Sega".into());
                }
                manager.mark_cache_dirty();
                manager.update_filtered_games_cache(
                    &games,
                    FilterCategory::All,
                    &filters,
                    &HashSet::new(),
                    Some(&hardware),
                );
                assert_eq!(
                    manager.get_filtered_games(),
                    &[0],
                    "{mode:?}, facet={with_facet}"
                );
            }
        }
    }
}
