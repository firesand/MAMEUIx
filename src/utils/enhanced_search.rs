// src/utils/enhanced_search.rs
// Fast in-memory search engine with rayon parallelism, fuzzy matching, and regex caching

use crate::models::{Game, SearchMode};
use crate::utils::hardware_filter::HardwareFilter;
use anyhow::Result;
use fuzzy_matcher::{FuzzyMatcher, skim::SkimMatcherV2};
use rayon::prelude::*;
use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const MAX_REGEX_CACHE_ENTRIES: usize = 256;
const PARALLEL_THRESHOLD: usize = 512;

/// Global bounded regex cache (case-insensitive compiled regexes)
static REGEX_CACHE: LazyLock<Mutex<HashMap<String, Regex>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Configuration for search behavior and limits
#[derive(Clone, Debug)]
pub struct SearchConfig {
    pub fuzzy_threshold: i64,     // Minimum fuzzy match score
    pub max_fuzzy_results: usize, // Maximum results for fuzzy search
    pub enable_fuzzy: bool,       // Enable/disable fuzzy search
    pub enable_fulltext: bool,    // Enable/disable full-text search
    pub enable_regex: bool,       // Enable/disable regex search
    pub fulltext_limit: usize,    // Maximum full-text search results
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            fuzzy_threshold: 30,
            max_fuzzy_results: usize::MAX,
            enable_fuzzy: true,
            enable_fulltext: true,
            enable_regex: true,
            fulltext_limit: usize::MAX,
        }
    }
}

/// Fast, thread-safe in-memory search engine replacing Tantivy
pub struct SearchEngine {
    config: SearchConfig,
    fulltext_ready: bool,
    last_search_duration: Duration,
    search_count: usize,
}

/// Backward-compatible alias for legacy/M3 callers
pub type EnhancedSearchEngine = SearchEngine;

impl SearchEngine {
    /// Create a new search engine with the given configuration
    pub fn new(config: SearchConfig) -> Self {
        Self {
            config,
            fulltext_ready: false,
            last_search_duration: Duration::ZERO,
            search_count: 0,
        }
    }

    /// O(1) readiness marker (in-memory search requires no upfront index build)
    pub fn initialize_fulltext_index(&mut self, _games: &[Game]) -> Result<()> {
        self.fulltext_ready = self.config.enable_fulltext;
        Ok(())
    }

    /// Perform fuzzy search across games using rayon + SkimMatcherV2
    pub fn fuzzy_search(
        &self,
        games: &[Game],
        query: &str,
        search_mode: &SearchMode,
    ) -> Vec<(usize, i64)> {
        if !self.config.enable_fuzzy || query.is_empty() {
            return Vec::new();
        }

        let indices: Vec<usize> = (0..games.len()).collect();
        self.fuzzy_search_indices(games, &indices, query, search_mode)
    }

    fn fuzzy_search_indices(
        &self,
        games: &[Game],
        indices: &[usize],
        query: &str,
        search_mode: &SearchMode,
    ) -> Vec<(usize, i64)> {
        if !self.config.enable_fuzzy || query.is_empty() || indices.is_empty() {
            return Vec::new();
        }

        let threshold = self.config.fuzzy_threshold;

        let score_game = |matcher: &SkimMatcherV2, idx: usize| -> Option<(usize, i64)> {
            let game = games.get(idx)?;
            let best_score = match search_mode {
                SearchMode::GameTitle => matcher.fuzzy_match(&game.description, query),
                SearchMode::TitleOrRom => {
                    let desc_score = matcher.fuzzy_match(&game.description, query);
                    let name_score = matcher.fuzzy_match(&game.name, query);
                    match (desc_score, name_score) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    }
                }
                SearchMode::Manufacturer => matcher.fuzzy_match(&game.manufacturer, query),
                SearchMode::RomFileName => matcher.fuzzy_match(&game.name, query),
                SearchMode::Year => matcher.fuzzy_match(&game.year, query),
                SearchMode::Status => matcher.fuzzy_match(game.status.description(), query),
                SearchMode::Cpu => {
                    let mut best = matcher.fuzzy_match(&game.driver, query);
                    for cpu in &game.cpus {
                        if let Some(s) = matcher.fuzzy_match(&cpu.name, query) {
                            best = Some(best.map_or(s, |b| b.max(s)));
                        }
                    }
                    best
                }
                SearchMode::Device => {
                    let mut best = matcher.fuzzy_match(&game.controls, query);
                    if let Some(s) = matcher.fuzzy_match(&game.driver, query) {
                        best = Some(best.map_or(s, |b| b.max(s)));
                    }
                    best
                }
                SearchMode::Sound => {
                    let mut best = matcher.fuzzy_match(&game.category, query);
                    for chip in &game.audio_chips {
                        if let Some(s) = matcher.fuzzy_match(&chip.name, query) {
                            best = Some(best.map_or(s, |b| b.max(s)));
                        }
                    }
                    best
                }
                SearchMode::FuzzySearch | SearchMode::FullText | SearchMode::Regex => {
                    let desc_score = matcher.fuzzy_match(&game.description, query);
                    let name_score = matcher.fuzzy_match(&game.name, query);
                    match (desc_score, name_score) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    }
                }
            };

            best_score.filter(|&s| s >= threshold).map(|s| (idx, s))
        };

        let mut results: Vec<(usize, i64)> = if indices.len() >= PARALLEL_THRESHOLD {
            indices
                .par_iter()
                .map_init(SkimMatcherV2::default, |matcher, &idx| {
                    score_game(matcher, idx)
                })
                .flatten()
                .collect()
        } else {
            let matcher = SkimMatcherV2::default();
            indices
                .iter()
                .filter_map(|&idx| score_game(&matcher, idx))
                .collect()
        };

        results.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        if self.config.max_fuzzy_results < usize::MAX {
            results.truncate(self.config.max_fuzzy_results);
        }

        results
    }

    /// Legacy compatibility stub (use `search_candidates` or `enhanced_search`)
    pub fn fulltext_search(&self, _query: &str) -> Result<Vec<usize>> {
        Ok(Vec::new())
    }

    /// Perform full-text multi-term AND search across all game fields via rayon
    pub fn fulltext_search_games(&self, games: &[Game], query: &str) -> Vec<usize> {
        let indices: Vec<usize> = (0..games.len()).collect();
        self.fulltext_search_indices(games, &indices, query)
    }

    fn fulltext_search_indices(
        &self,
        games: &[Game],
        indices: &[usize],
        query: &str,
    ) -> Vec<usize> {
        if !self.config.enable_fulltext || query.is_empty() || indices.is_empty() {
            return Vec::new();
        }

        let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
        if terms.is_empty() {
            return Vec::new();
        }

        let matches_all_terms = |idx: usize| -> bool {
            let Some(game) = games.get(idx) else {
                return false;
            };
            terms.iter().all(|term| Self::game_matches_term(game, term))
        };

        let mut results: Vec<usize> = if indices.len() >= PARALLEL_THRESHOLD {
            indices
                .par_iter()
                .copied()
                .filter(|&idx| matches_all_terms(idx))
                .collect()
        } else {
            indices
                .iter()
                .copied()
                .filter(|&idx| matches_all_terms(idx))
                .collect()
        };

        if self.config.fulltext_limit < usize::MAX {
            results.truncate(self.config.fulltext_limit);
        }

        results
    }

    fn game_matches_term(game: &Game, term_lower: &str) -> bool {
        contains_ci(&game.name, term_lower)
            || contains_ci(&game.description, term_lower)
            || contains_ci(&game.manufacturer, term_lower)
            || contains_ci(&game.year, term_lower)
            || contains_ci(&game.driver, term_lower)
            || contains_ci(&game.category, term_lower)
            || contains_ci(&game.controls, term_lower)
            || game
                .cpus
                .iter()
                .any(|c| contains_ci(&c.name, term_lower) || contains_ci(&c.tag, term_lower))
            || game
                .audio_chips
                .iter()
                .any(|c| contains_ci(&c.name, term_lower) || contains_ci(&c.tag, term_lower))
            || game
                .software_lists
                .iter()
                .any(|s| contains_ci(s, term_lower))
    }

    /// Perform case-insensitive regex search with bounded caching.
    /// Invalid partial regexes return empty results cleanly without panicking.
    pub fn regex_search(
        &self,
        games: &[Game],
        pattern: &str,
        search_mode: &SearchMode,
    ) -> Result<Vec<usize>> {
        if pattern.is_empty() {
            return Ok(Vec::new());
        }
        if !matches!(search_mode, SearchMode::Regex) && !self.config.enable_regex {
            return Ok(Vec::new());
        }

        let indices: Vec<usize> = (0..games.len()).collect();
        Ok(self.regex_search_indices(games, &indices, pattern, search_mode))
    }

    fn regex_search_indices(
        &self,
        games: &[Game],
        indices: &[usize],
        pattern: &str,
        search_mode: &SearchMode,
    ) -> Vec<usize> {
        if pattern.is_empty() || indices.is_empty() {
            return Vec::new();
        }

        let Some(regex) = Self::get_or_compile_regex(pattern) else {
            return Vec::new();
        };

        let matches_regex = |idx: usize| -> bool {
            let Some(game) = games.get(idx) else {
                return false;
            };
            match search_mode {
                SearchMode::GameTitle => regex.is_match(&game.description),
                SearchMode::TitleOrRom => {
                    regex.is_match(&game.description) || regex.is_match(&game.name)
                }
                SearchMode::Manufacturer => regex.is_match(&game.manufacturer),
                SearchMode::RomFileName => regex.is_match(&game.name),
                SearchMode::Year => regex.is_match(&game.year),
                SearchMode::Status => regex.is_match(game.status.description()),
                SearchMode::Cpu => {
                    regex.is_match(&game.driver)
                        || game
                            .cpus
                            .iter()
                            .any(|c| regex.is_match(&c.name) || regex.is_match(&c.tag))
                }
                SearchMode::Device => {
                    regex.is_match(&game.controls)
                        || regex.is_match(&game.driver)
                        || game
                            .displays
                            .iter()
                            .any(|d| regex.is_match(&d.display_type) || regex.is_match(&d.tag))
                }
                SearchMode::Sound => {
                    regex.is_match(&game.category)
                        || game
                            .audio_chips
                            .iter()
                            .any(|c| regex.is_match(&c.name) || regex.is_match(&c.tag))
                }
                SearchMode::FuzzySearch | SearchMode::FullText | SearchMode::Regex => {
                    regex.is_match(&game.description) || regex.is_match(&game.name)
                }
            }
        };

        if indices.len() >= PARALLEL_THRESHOLD {
            indices
                .par_iter()
                .copied()
                .filter(|&idx| matches_regex(idx))
                .collect()
        } else {
            indices
                .iter()
                .copied()
                .filter(|&idx| matches_regex(idx))
                .collect()
        }
    }

    fn get_or_compile_regex(pattern: &str) -> Option<Regex> {
        {
            let cache = REGEX_CACHE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(cached) = cache.get(pattern) {
                return Some(cached.clone());
            }
        }

        let compiled = RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .ok()?;

        let mut cache = REGEX_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.len() >= MAX_REGEX_CACHE_ENTRIES
            && !cache.contains_key(pattern)
            && let Some(evict_key) = cache.keys().next().cloned()
        {
            cache.remove(&evict_key);
        }
        cache.insert(pattern.to_string(), compiled.clone());
        Some(compiled)
    }

    /// Scoped search over optional candidate subset with optional HardwareFilter
    pub fn search_candidates(
        &mut self,
        games: &[Game],
        candidates: Option<&[usize]>,
        query: &str,
        search_mode: &SearchMode,
        hardware_filter: Option<&HardwareFilter>,
    ) -> Vec<usize> {
        let started = Instant::now();
        self.search_count += 1;

        let owned_all: Vec<usize>;
        let active_indices: &[usize] = match candidates {
            Some(slice) => slice,
            None => {
                owned_all = (0..games.len()).collect();
                &owned_all
            }
        };

        if query.is_empty() {
            self.last_search_duration = started.elapsed();
            return active_indices.to_vec();
        }

        let results = match search_mode {
            SearchMode::FuzzySearch => self
                .fuzzy_search_indices(games, active_indices, query, search_mode)
                .into_iter()
                .map(|(idx, _)| idx)
                .collect(),
            SearchMode::FullText => self.fulltext_search_indices(games, active_indices, query),
            SearchMode::Regex => {
                self.regex_search_indices(games, active_indices, query, search_mode)
            }
            SearchMode::GameTitle
            | SearchMode::TitleOrRom
            | SearchMode::Manufacturer
            | SearchMode::RomFileName
            | SearchMode::Year
            | SearchMode::Status
            | SearchMode::Cpu
            | SearchMode::Device
            | SearchMode::Sound => {
                let query_lower = query.to_lowercase();
                let matches_scoped = |idx: usize| -> bool {
                    let Some(game) = games.get(idx) else {
                        return false;
                    };
                    match search_mode {
                        SearchMode::GameTitle => contains_ci(&game.description, &query_lower),
                        SearchMode::TitleOrRom => {
                            contains_ci(&game.description, &query_lower)
                                || contains_ci(&game.name, &query_lower)
                        }
                        SearchMode::Manufacturer => contains_ci(&game.manufacturer, &query_lower),
                        SearchMode::RomFileName => contains_ci(&game.name, &query_lower),
                        SearchMode::Year => contains_ci(&game.year, &query_lower),
                        SearchMode::Status => contains_ci(game.status.description(), &query_lower),
                        SearchMode::Cpu => {
                            hardware_filter.is_some_and(|hw| hw.game_uses_cpu(&game.name, query))
                                || game.cpus.iter().any(|c| {
                                    contains_ci(&c.name, &query_lower)
                                        || contains_ci(&c.tag, &query_lower)
                                })
                        }
                        SearchMode::Sound => {
                            hardware_filter.is_some_and(|hw| hw.game_uses_sound(&game.name, query))
                                || game.audio_chips.iter().any(|c| {
                                    contains_ci(&c.name, &query_lower)
                                        || contains_ci(&c.tag, &query_lower)
                                })
                        }
                        SearchMode::Device => {
                            hardware_filter.is_some_and(|hw| hw.game_uses_device(&game.name, query))
                                || contains_ci(&game.controls, &query_lower)
                                || contains_ci(&game.driver, &query_lower)
                                || game.displays.iter().any(|d| {
                                    contains_ci(&d.display_type, &query_lower)
                                        || contains_ci(&d.tag, &query_lower)
                                })
                                || game
                                    .software_lists
                                    .iter()
                                    .any(|s| contains_ci(s, &query_lower))
                        }
                        _ => false,
                    }
                };

                if active_indices.len() >= PARALLEL_THRESHOLD {
                    active_indices
                        .par_iter()
                        .copied()
                        .filter(|&idx| matches_scoped(idx))
                        .collect()
                } else {
                    active_indices
                        .iter()
                        .copied()
                        .filter(|&idx| matches_scoped(idx))
                        .collect()
                }
            }
        };

        self.last_search_duration = started.elapsed();
        results
    }

    /// Search the title, set name, manufacturer and year at once. Every word must
    /// be found, each in any of them, so that "cave 1997" finds what Cave
    /// released in 1997.
    pub fn search_every_field(
        &mut self,
        games: &[Game],
        candidates: &[usize],
        query: &str,
    ) -> Vec<usize> {
        let started = Instant::now();
        self.search_count += 1;
        let query_lower = query.to_lowercase();
        let words: Vec<&str> = query_lower.split_whitespace().collect();
        let matches = |idx: &usize| {
            games.get(*idx).is_some_and(|game| {
                words
                    .iter()
                    .all(|word| Self::any_field_contains(game, word))
            })
        };
        let results = if candidates.len() >= PARALLEL_THRESHOLD {
            candidates
                .par_iter()
                .copied()
                .filter(|idx| matches(idx))
                .collect()
        } else {
            candidates
                .iter()
                .copied()
                .filter(|idx| matches(idx))
                .collect()
        };
        self.last_search_duration = started.elapsed();
        results
    }

    /// Whether the title, set name, manufacturer or year contains a word.
    pub(crate) fn any_field_contains(game: &Game, word_lower: &str) -> bool {
        contains_ci(&game.description, word_lower)
            || contains_ci(&game.name, word_lower)
            || contains_ci(&game.manufacturer, word_lower)
            || contains_ci(&game.year, word_lower)
    }

    /// Backward-compatible scoped search without external HardwareFilter
    pub fn enhanced_search(
        &mut self,
        games: &[Game],
        query: &str,
        search_mode: &SearchMode,
    ) -> Result<Vec<usize>> {
        if query.is_empty() {
            self.search_count += 1;
            self.last_search_duration = Duration::ZERO;
            return Ok(Vec::new());
        }
        Ok(self.search_candidates(games, None, query, search_mode, None))
    }

    /// Scoped search with optional HardwareFilter
    pub fn enhanced_search_with_hardware(
        &mut self,
        games: &[Game],
        query: &str,
        search_mode: &SearchMode,
        hardware_filter: Option<&HardwareFilter>,
    ) -> Result<Vec<usize>> {
        if query.is_empty() {
            self.search_count += 1;
            self.last_search_duration = Duration::ZERO;
            return Ok(Vec::new());
        }
        Ok(self.search_candidates(games, None, query, search_mode, hardware_filter))
    }

    /// Get search performance stats
    pub fn get_stats(&self) -> SearchStats {
        let regex_cache_size = REGEX_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len();

        SearchStats {
            total_searches: self.search_count,
            last_search_duration: self.last_search_duration,
            fulltext_enabled: self.config.enable_fulltext || self.fulltext_ready,
            fuzzy_enabled: self.config.enable_fuzzy,
            regex_enabled: self.config.enable_regex,
            regex_cache_size,
        }
    }

    /// Clear regex cache (for memory management)
    pub fn clear_regex_cache() {
        let mut cache = REGEX_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.clear();
    }

    /// Update search configuration
    pub fn update_config(&mut self, config: SearchConfig) {
        self.config = config;
    }
}

/// Fast case-insensitive substring check (`needle_lower` must already be lowercase)
#[inline]
fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.len() < needle_lower.len() && haystack.is_ascii() && needle_lower.is_ascii() {
        return false;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let needle_bytes = needle_lower.as_bytes();
        return haystack
            .as_bytes()
            .windows(needle_bytes.len())
            .any(|window| window.eq_ignore_ascii_case(needle_bytes));
    }
    haystack.to_lowercase().contains(needle_lower)
}

/// Search performance statistics
#[derive(Debug, Clone)]
pub struct SearchStats {
    pub total_searches: usize,
    pub last_search_duration: Duration,
    pub fulltext_enabled: bool,
    pub fuzzy_enabled: bool,
    pub regex_enabled: bool,
    pub regex_cache_size: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ChipInfo, DisplayInfo, RomStatus};
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn make_game(name: &str, desc: &str, mfr: &str, year: &str) -> Game {
        Game {
            name: name.to_string(),
            description: desc.to_string(),
            manufacturer: mfr.to_string(),
            year: year.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn scoped_modes_match_only_target_field() {
        let mut engine = SearchEngine::new(SearchConfig::default());
        let mut g1 = make_game("a_tribute", "A Namco 1985 Tribute", "Bootleg Corp", "1990");
        g1.status = RomStatus::Missing;
        let mut g2 = make_game("z_pac", "Z Pac", "Namco", "1980");
        g2.status = RomStatus::Available;
        let games = vec![g1, g2];

        // Manufacturer must NOT match description "A Namco 1985 Tribute"
        let mfr_hits = engine
            .enhanced_search(&games, "namco", &SearchMode::Manufacturer)
            .unwrap();
        assert_eq!(mfr_hits, vec![1]);

        // Year must NOT match description "1985"
        let year_hits = engine
            .enhanced_search(&games, "1985", &SearchMode::Year)
            .unwrap();
        assert!(year_hits.is_empty());
        let year_hits_1980 = engine
            .enhanced_search(&games, "1980", &SearchMode::Year)
            .unwrap();
        assert_eq!(year_hits_1980, vec![1]);

        // RomFileName must NOT match description
        let rom_hits = engine
            .enhanced_search(&games, "tribute", &SearchMode::RomFileName)
            .unwrap();
        assert_eq!(rom_hits, vec![0]);

        // Status matches RomStatus::description()
        let status_hits = engine
            .enhanced_search(&games, "available", &SearchMode::Status)
            .unwrap();
        assert_eq!(status_hits, vec![1]);
    }

    #[test]
    fn cpu_sound_device_match_listxml_chips_and_hardware_filter() {
        let mut engine = SearchEngine::new(SearchConfig::default());

        let mut g_z80 = make_game("z_z80", "Zeta Game", "Namco", "1982");
        g_z80.cpus.push(ChipInfo {
            chip_type: "cpu".to_string(),
            tag: "maincpu".to_string(),
            name: "Zilog Z80".to_string(),
            clock: Some(3_072_000),
        });
        g_z80.audio_chips.push(ChipInfo {
            chip_type: "audio".to_string(),
            tag: "namco".to_string(),
            name: "Namco WSG".to_string(),
            clock: Some(96_000),
        });
        g_z80.displays.push(DisplayInfo {
            tag: "screen".to_string(),
            display_type: "vector".to_string(),
            ..Default::default()
        });

        let mut g_68k = make_game("a_other", "Alpha 68000", "Capcom", "1989");
        g_68k.cpus.push(ChipInfo {
            chip_type: "cpu".to_string(),
            tag: "maincpu".to_string(),
            name: "Motorola 68000".to_string(),
            clock: Some(10_000_000),
        });

        let g_ini_only = make_game("pacman", "Pac-Man", "Namco", "1980");

        let games = vec![g_z80, g_68k, g_ini_only];

        // Without HardwareFilter: matches -listxml chips
        assert_eq!(
            engine.search_candidates(&games, None, "z80", &SearchMode::Cpu, None),
            vec![0]
        );
        assert_eq!(
            engine.search_candidates(&games, None, "wsg", &SearchMode::Sound, None),
            vec![0]
        );
        assert_eq!(
            engine.search_candidates(&games, None, "vector", &SearchMode::Device, None),
            vec![0]
        );

        // With HardwareFilter INI: matches both INI games and -listxml chips
        let mut cpu_ini = NamedTempFile::new().unwrap();
        writeln!(cpu_ini, "[Zilog Z80]\npacman").unwrap();
        let hw = HardwareFilter::load_from_ini_files(Some(cpu_ini.path()), None, None).unwrap();

        let combined = engine.search_candidates(&games, None, "z80", &SearchMode::Cpu, Some(&hw));
        assert_eq!(combined, vec![0, 2]);
    }

    #[test]
    fn fulltext_exceeds_500_docs_and_supports_multi_term_and() {
        let mut engine = SearchEngine::new(SearchConfig::default());
        let games: Vec<Game> = (0..650)
            .map(|i| {
                make_game(
                    &format!("g{i:03}"),
                    &format!("Arcade {i:03}"),
                    if i % 2 == 0 { "Namco" } else { "Capcom" },
                    "1985",
                )
            })
            .collect();

        let all_arcade = engine
            .enhanced_search(&games, "Arcade", &SearchMode::FullText)
            .unwrap();
        assert_eq!(all_arcade.len(), 650);

        let specific = engine
            .enhanced_search(&games, "Namco 648", &SearchMode::FullText)
            .unwrap();
        assert_eq!(specific, vec![648]);
    }

    #[test]
    fn regex_search_always_enabled_and_handles_invalid_patterns_cleanly() {
        SearchEngine::clear_regex_cache();
        let mut engine = SearchEngine::new(SearchConfig {
            enable_regex: false, // Even if disabled in config, SearchMode::Regex must work
            ..SearchConfig::default()
        });
        let games = vec![
            make_game("pacman", "Pac-Man (Midway)", "Namco", "1980"),
            make_game("galaga", "Galaga", "Namco", "1981"),
        ];

        // Plain literal regex without .* ^ $ still works
        let plain_hits = engine
            .enhanced_search(&games, "pac-man", &SearchMode::Regex)
            .unwrap();
        assert_eq!(plain_hits, vec![0]);

        let regex_hits = engine
            .enhanced_search(&games, r"^pac.*midway\)$", &SearchMode::Regex)
            .unwrap();
        assert_eq!(regex_hits, vec![0]);
        assert!(engine.get_stats().regex_cache_size >= 2);

        // Invalid partial regex must not panic and must not fall back to substring
        let games_with_bracket = vec![make_game("brk", "Game [unclosed", "Test", "1990")];
        let invalid_hits = engine
            .enhanced_search(&games_with_bracket, "[unclosed", &SearchMode::Regex)
            .unwrap();
        assert!(invalid_hits.is_empty());

        // Bounded regex cache eviction test
        SearchEngine::clear_regex_cache();
        for i in 0..(MAX_REGEX_CACHE_ENTRIES + 10) {
            let pat = format!("pat_{i}");
            let _ = engine.enhanced_search(&games, &pat, &SearchMode::Regex);
        }
        assert!(engine.get_stats().regex_cache_size <= MAX_REGEX_CACHE_ENTRIES);
    }

    #[test]
    fn fuzzy_search_filters_candidates_and_sorts_by_score() {
        let mut engine = SearchEngine::new(SearchConfig::default());
        let games = vec![
            make_game("galaga", "Galaga", "Namco", "1981"),
            make_game("pacman", "Pac-Man", "Namco", "1980"),
            make_game("puckman", "Puck Man", "Namco", "1980"),
        ];

        let hits = engine.search_candidates(
            &games,
            Some(&[0, 1]),
            "pcmn",
            &SearchMode::FuzzySearch,
            None,
        );
        assert_eq!(hits, vec![1]);
    }

    #[test]
    fn title_or_rom_matches_rom_name_and_description_while_game_title_matches_description_only() {
        let mut engine = SearchEngine::new(SearchConfig::default());
        let games = vec![
            make_game("pacman", "Pac-Man (Midway)", "Namco", "1980"),
            make_game("puckman", "Puck Man (Japan set 1)", "Namco", "1980"),
        ];

        // GameTitle searches description only: "pacman" does not match "Pac-Man (Midway)"
        let title_only = engine
            .enhanced_search(&games, "pacman", &SearchMode::GameTitle)
            .unwrap();
        assert!(title_only.is_empty());

        // TitleOrRom matches both ROM set name ("pacman") and description ("Midway")
        let rom_match = engine
            .enhanced_search(&games, "pacman", &SearchMode::TitleOrRom)
            .unwrap();
        assert_eq!(rom_match, vec![0]);

        let desc_match = engine
            .enhanced_search(&games, "midway", &SearchMode::TitleOrRom)
            .unwrap();
        assert_eq!(desc_match, vec![0]);
    }

    #[test]
    fn fulltext_search_returns_current_game_ids_after_reindexing() {
        let mut engine = SearchEngine::new(SearchConfig::default());
        let first = [
            make_game("alpha", "Space Fighter", "Maker", "1990"),
            make_game("bravo", "Racing Driver", "Maker", "1990"),
        ];
        let second = [make_game("charlie", "Racing Legend", "Maker", "1990")];
        let mut find = |games: &[Game], query| {
            engine.initialize_fulltext_index(games).unwrap();
            engine
                .enhanced_search(games, query, &SearchMode::FullText)
                .unwrap()
        };
        assert_eq!(find(&first, "Racing"), vec![1]);
        assert_eq!(find(&second, "Racing"), vec![0]);
        assert!(find(&second, "Space").is_empty());
    }

    #[test]
    fn candidate_search_filters_before_limits_and_keeps_original_game_ids() {
        let games = vec![
            make_game("strong", "Racing", "Maker", "1990"),
            make_game(
                "target",
                "A long Racing title with extra words",
                "Maker",
                "1990",
            ),
        ];
        let mut engine = SearchEngine::new(SearchConfig {
            max_fuzzy_results: 1,
            fulltext_limit: 1,
            ..SearchConfig::default()
        });
        for mode in [SearchMode::FuzzySearch, SearchMode::FullText] {
            let mut find = |among: Option<&[usize]>| {
                engine.search_candidates(&games, among, "Racing", &mode, None)
            };
            assert_eq!(find(None), vec![0]);
            assert_eq!(find(Some(&[1])), vec![1]);
            assert!(find(Some(&[])).is_empty());
            assert!(find(Some(&[99])).is_empty());
        }
        engine.update_config(SearchConfig {
            fulltext_limit: 0,
            ..SearchConfig::default()
        });
        assert!(
            engine
                .enhanced_search(&games, "Racing", &SearchMode::FullText)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn explicit_regex_supports_alternation_and_never_unions_other_search_modes() {
        let games = vec![
            make_game("sf", "Street Fighter", "Maker", "1990"),
            make_game("pac", "Pac Man", "Maker", "1990"),
            make_game("other", "Unrelated", "Street Fighter", "1990"),
        ];
        let mut engine = SearchEngine::new(SearchConfig::default());
        let mut find = |among: Option<&[usize]>, pattern| {
            engine.search_candidates(&games, among, pattern, &SearchMode::Regex, None)
        };
        assert_eq!(find(None, "Street|Pac"), vec![0, 1]);
        assert_eq!(find(None, "Street"), vec![0]);
        assert_eq!(find(Some(&[1]), "Street|Pac"), vec![1]);
        assert!(find(Some(&[]), "Street|Pac").is_empty());
        assert!(find(Some(&[99]), "Street|Pac").is_empty());
        assert!(find(None, "[").is_empty());
    }
}
