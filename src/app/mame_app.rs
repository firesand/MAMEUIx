// src/app/mame_app.rs
// File utama yang mengkoordinasikan seluruh aplikasi
// FIXED VERSION dengan optimasi untuk handle 48,000+ games

use crate::mame::{GameExit, GameScanner, PluginSupport};
use crate::models::*;
use crate::ui::components::mame_finder::MameFinderDialog;
use crate::ui::components::preferences::PreferencesDialog;
use crate::ui::components::steam_ui::SteamUi;
use crate::ui::dock::{
    DockTab, MameTabViewer, create_default_layout, dock_style, restore_dock_state,
    serialize_dock_state,
};
use crate::ui::notifications::NotificationManager;
use crate::ui::panels::{
    ArtworkPanel, GameIndexManager, GameList, GameListView, HistoryPanel, IconManager,
    PerformanceManager, Sidebar, SoftwareListPanel,
};
use crate::ui::redesign::{RedesignShell, tokens::RedesignTokens};
use crate::ui::{DialogAction, DialogManager, DialogType};
use crate::utils::hardware_filter::HardwareFilter;
use crate::utils::rom_utils::RomLoader;
use eframe::egui;
use egui_dock::DockState;
use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Only an in-flight scan should prevent a new load; errors are retryable.
fn can_start_mame_load(stage: LoadingStage) -> bool {
    matches!(
        stage,
        LoadingStage::Idle | LoadingStage::Complete | LoadingStage::Error
    )
}

/// Record a finished run in the play statistics. A run that did not exit
/// successfully is not a play: nothing is recorded and its reason is returned
/// so the caller can show it.
fn record_game_exit(config: &mut AppConfig, exit: &GameExit) -> Option<String> {
    if let Some(reason) = exit.failure_reason() {
        return Some(reason);
    }

    let stats = config.game_stats.entry(exit.rom_name.clone()).or_default();
    stats.play_count = stats.play_count.saturating_add(1);
    // RFC 3339 in UTC. Formatting a UTC timestamp cannot fail for the
    // current date range, so a failure only leaves the field unchanged.
    if let Ok(now) =
        time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)
    {
        stats.last_played = Some(now);
    }
    let seconds = u32::try_from(exit.play_time.as_secs()).unwrap_or(u32::MAX);
    stats.total_play_time = stats.total_play_time.saturating_add(seconds);
    None
}

#[derive(Debug, Default)]
struct PerPassRenderGuard {
    last_rendered_pass: Option<u64>,
}

impl PerPassRenderGuard {
    fn claim(&mut self, pass: u64) -> bool {
        if self.last_rendered_pass == Some(pass) {
            return false;
        }

        self.last_rendered_pass = Some(pass);
        true
    }
}

pub struct MameApp {
    // Core data
    pub config: AppConfig,
    pub games: Vec<Game>,

    // UI state
    pub selected_filter: FilterCategory, // DEPRECATED - kept for compatibility during transition
    pub selected_game: Option<usize>,
    pub runtime_shell_override: Option<UiShellMode>,

    // UI components
    pub game_list: GameList,
    pub game_list_view: GameListView,
    pub sidebar: Sidebar,
    pub artwork_panel: ArtworkPanel,
    pub history_panel: HistoryPanel,
    pub software_list_panel: SoftwareListPanel,

    // Data organization
    pub all_manufacturers: Vec<String>,
    pub category_manager: CategoryManager,
    pub expanded_parents: HashMap<String, bool>,

    // Icon management
    pub icon_manager: IconManager,

    // Loading state
    pub loading_rx: Option<mpsc::Receiver<LoadingMessage>>,
    pub loading_stage: LoadingStage,
    pub loading_progress: (usize, usize),
    pub loading_start_time: Option<Instant>,
    pub need_reload_after_dialog: bool,
    pub roms_loading: bool,
    pub roms_tx: Option<mpsc::Sender<LoadingMessage>>,

    // Performance optimization fields
    pub game_index_manager: GameIndexManager, // Game indexing, filtering, and search management
    pub performance_manager: PerformanceManager, // Monitor FPS dan lag
    pub last_verify_gen: u64,

    // Exits reported by the thread that watches each launched game.
    game_exit_tx: mpsc::Sender<GameExit>,
    game_exit_rx: mpsc::Receiver<GameExit>,
    // Lets a watcher thread wake the UI when a game exits while the window is idle.
    repaint_ctx: egui::Context,
    pub last_launch_error: Option<(String, String)>,

    // Async plugin support info modal
    plugin_info_rx: Option<mpsc::Receiver<Result<PluginSupport, String>>>,
    plugin_info_window_open: bool,
    plugin_info_loading: bool,
    plugin_info_result: Option<Result<PluginSupport, String>>,

    // Exit & viewport state tracking
    confirm_exit_modal_open: bool,
    last_fullscreen_applied: bool,
    last_pref_window_size: (f32, f32),

    // Dialog management
    pub dialog_manager: DialogManager,

    // Protect globally identified chrome from duplicate rendering in one pass.
    toolbar_render_guard: PerPassRenderGuard,

    // The interface size last handed to egui, to tell a change made with
    // egui's own zoom shortcuts from one made in the settings.
    applied_ui_scale: Option<f32>,

    pub dock_tree: DockState<DockTab>,
    pub hardware_filter: Option<HardwareFilter>,
    pub notifications: NotificationManager,
    pub redesign_shell: Option<RedesignShell>,
}

impl MameApp {
    pub fn new(cc: &eframe::CreationContext<'_>, loaded: crate::config::LoadedConfig) -> Self {
        // Register named Public Sans weight families before the first UI pass.
        // Redesign styles can then safely reference them without affecting the
        // legacy shell's default proportional font family.
        RedesignTokens::install_fonts(&cc.egui_ctx);

        let force_redesign = std::env::args().any(|a| a == "--redesign");
        let crate::config::LoadedConfig { mut config, notice } = loaded;
        let runtime_shell_override = if force_redesign {
            log::info!("Redesign preview shell enabled (--redesign)");
            Some(UiShellMode::RedesignPreview)
        } else {
            None
        };

        // Check if this is first launch (no MAME executables configured)
        let mut show_mame_finder = false;
        let mut found_mames = Vec::new();

        if config.mame_executables.is_empty() {
            log::info!("First launch detected - searching for MAME executables...");
            found_mames = MameFinderDialog::find_mame_executables();

            if !found_mames.is_empty() {
                log::info!("Found {} MAME executable(s)", found_mames.len());
                for mame in &found_mames {
                    log::debug!("  - {} ({})", mame.path, mame.version);
                }
                show_mame_finder = true;
            } else {
                log::info!("No MAME executables found in standard locations");
                show_mame_finder = true; // Will show manual selection dialog
            }
        }

        // Migrate old filter settings if needed
        config.filter_settings.migrate_from_legacy();

        let mut app = Self::build_app(config, runtime_shell_override);
        app.repaint_ctx = cc.egui_ctx.clone();
        // Settings that could not be used as stored must not vanish silently.
        // This is shown even when routine notifications are turned off.
        if let Some(notice) = notice {
            log::warn!("{notice}");
            app.notifications.error_detailed("Settings", notice);
        }

        // Initialize MAME finder dialog if needed
        if show_mame_finder {
            app.dialog_manager
                .set_found_mame_executables(found_mames.clone());
            if !found_mames.is_empty() {
                app.dialog_manager.open_dialog(DialogType::MameFinder);
            } else {
                app.dialog_manager.open_dialog(DialogType::ManualMame);
            }
        }

        // Only start initial load if we already have MAME configured and startup scan is enabled
        if app.config.preferences.search_new_games
            && !app.config.mame_executables.is_empty()
            && app.config.selected_mame_index < app.config.mame_executables.len()
        {
            log::info!(
                "Initial load: Found {} MAME executables",
                app.config.mame_executables.len()
            );
            app.start_initial_load();
        } else if !app.config.preferences.search_new_games {
            log::info!("Skipping automatic startup game scan (search_new_games=false)");
        }

        log::debug!("Initial theme: {}", app.config.theme.display_name());

        app
    }

    pub(crate) fn build_app(
        config: AppConfig,
        runtime_shell_override: Option<UiShellMode>,
    ) -> Self {
        let (game_exit_tx, game_exit_rx) = mpsc::channel();
        let dock_tree = restore_dock_state(config.dock_state_json.as_deref());
        let mut performance_manager = PerformanceManager::new();
        performance_manager.set_debug_info_visible(config.preferences.show_fps);
        let last_fullscreen_applied = config.preferences.fullscreen;
        let last_pref_window_size = (
            config.preferences.window_width,
            config.preferences.window_height,
        );

        Self {
            games: vec![],
            selected_filter: FilterCategory::All, // Deprecated
            selected_game: None,
            runtime_shell_override,
            game_list: GameList::new(),
            game_list_view: GameListView::new(),
            sidebar: Sidebar::new(),
            artwork_panel: ArtworkPanel::new(),
            history_panel: HistoryPanel::new(),
            software_list_panel: SoftwareListPanel::new(),
            all_manufacturers: Vec::new(),
            category_manager: CategoryManager::new(),
            expanded_parents: HashMap::new(),
            icon_manager: IconManager::new(&config),
            roms_loading: false,
            roms_tx: None,
            loading_rx: None,
            loading_stage: LoadingStage::Idle,
            loading_progress: (0, 0),
            loading_start_time: None,
            need_reload_after_dialog: false,
            game_index_manager: GameIndexManager::new().with_settings(
                config.preferences.performance.search_debounce_ms,
                100, // max_cache_size
            ),
            performance_manager,
            last_verify_gen: 0,
            game_exit_tx,
            game_exit_rx,
            repaint_ctx: egui::Context::default(),
            last_launch_error: None,
            plugin_info_rx: None,
            plugin_info_window_open: false,
            plugin_info_loading: false,
            plugin_info_result: None,
            confirm_exit_modal_open: false,
            last_fullscreen_applied,
            last_pref_window_size,
            dialog_manager: DialogManager::new(),
            toolbar_render_guard: PerPassRenderGuard::default(),
            applied_ui_scale: None,
            dock_tree,
            hardware_filter: HardwareFilter::load_from_config(&config),
            notifications: NotificationManager::new(),
            redesign_shell: Some(RedesignShell::default()),
            config,
        }
    }

    pub fn active_ui_shell(&self) -> UiShellMode {
        self.runtime_shell_override
            .unwrap_or(self.config.preferences.ui_shell)
    }

    pub fn clear_runtime_shell_override(&mut self) {
        self.runtime_shell_override = None;
    }

    pub fn sync_performance_debug_visibility(&mut self) {
        self.performance_manager
            .set_debug_info_visible(self.config.preferences.show_fps);
    }

    pub fn clear_history_caches(&mut self) {
        self.history_panel.clear_caches();
    }

    pub fn clear_artwork_caches(&mut self) {
        self.artwork_panel.clear_caches();
        if let Some(shell) = self.redesign_shell.as_mut() {
            shell.state.artwork_loader.clear_cache();
        }
    }

    pub fn populate_category_manager_from_games(&mut self) {
        let map: HashMap<String, String> = self
            .games
            .iter()
            .filter(|g| !g.category.is_empty())
            .map(|g| (g.name.clone(), g.category.clone()))
            .collect();
        self.category_manager.load_from_catver_map(&map);
    }

    fn valid_rom_scan_dirs(config: &AppConfig) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut dirs = Vec::new();
        for dir in config
            .rom_paths
            .iter()
            .chain(config.extra_rom_dirs.iter())
            .chain(config.software_rom_paths.iter())
        {
            if dir.exists() && dir.is_dir() && seen.insert(dir.clone()) {
                dirs.push(dir.clone());
            }
        }
        dirs
    }

    fn restore_last_selected_game(&mut self) {
        if self.selected_game.is_some() {
            return;
        }
        if let Some(ref name) = self.config.last_selected_game
            && let Some(idx) = self
                .game_index_manager
                .game_index
                .as_ref()
                .and_then(|index| index.get_game_index(name))
        {
            self.selected_game = Some(idx);
        }
    }

    /// Make every game list show changed data.
    fn refresh_game_lists(&mut self) {
        self.game_list.invalidate_cache();
        self.game_list_view.invalidate_cache();
        if let Some(shell) = self.redesign_shell.as_mut() {
            shell.state.mark_sidebar_stats_dirty();
            shell.state.mark_table_dirty();
        }
    }

    /// Build game index untuk fast lookup - CRITICAL untuk performance!
    pub fn build_game_index(&mut self) {
        self.game_index_manager
            .build_game_index(&self.games, &self.config.favorite_games);
        self.refresh_game_lists();
    }

    /// OPTIMIZED: Update filtered games cache dengan GameIndex
    pub fn update_filtered_games_cache(&mut self) {
        self.game_index_manager.update_filtered_games_cache(
            &self.games,
            self.selected_filter,
            &self.config.filter_settings,
            &self.config.hidden_categories,
            self.hardware_filter.as_ref(),
        );
    }

    pub fn reload_hardware_filter(&mut self) {
        self.hardware_filter = HardwareFilter::load_from_config(&self.config);
        self.game_index_manager.mark_cache_dirty();
        self.game_list.invalidate_cache();

        if self.config.preferences.enable_toast_notifications {
            if let Some(hw) = &self.hardware_filter {
                self.notifications.success(
                    "Hardware INI loaded",
                    format!(
                        "{} CPUs, {} devices, {} sound chips",
                        hw.cpu_count(),
                        hw.device_count(),
                        hw.sound_count()
                    ),
                );
            } else {
                self.notifications.warning(
                    "Hardware INI",
                    "cpu.ini / device.ini / sound.ini not found in INI directory",
                );
            }
        }
    }

    pub fn launch_game_at_index(&mut self, idx: usize) {
        self.launch_game_with_software(idx, None);
    }

    pub fn launch_game_with_software(&mut self, idx: usize, software_name: Option<&str>) {
        let Some(game) = self.games.get(idx) else {
            return;
        };
        let game_name = game.name.clone();
        let game_description = game.description.clone();

        let exit_tx = self.game_exit_tx.clone();
        let repaint_ctx = self.repaint_ctx.clone();
        let launched = crate::mame::launch_game_monitored(
            &game_name,
            software_name,
            &self.config,
            move |exit| {
                // The window may be idle behind the game; wake it to handle the exit.
                let _ = exit_tx.send(exit);
                repaint_ctx.request_repaint();
            },
        );

        match launched {
            Ok(()) => {
                self.last_launch_error = None;
                if self.config.preferences.enable_toast_notifications {
                    let msg = match software_name.map(str::trim).filter(|s| !s.is_empty()) {
                        Some(sw) => format!("{game_description} ({sw})"),
                        None => game_description,
                    };
                    self.notifications.info("Launching", msg);
                }
            }
            // A failure is shown even when routine notifications are turned
            // off: not every screen shows `last_launch_error`.
            Err(error) => {
                log::error!("Failed to launch '{game_name}': {error}");
                self.notifications
                    .error_detailed("Launch failed", format!("{game_description}\n{error}"));
                self.last_launch_error = Some((game_name, error.to_string()));
            }
        }
    }

    /// Keep the interface size setting and egui's zoom in step. The setting is
    /// handed to egui; a change made with egui's own shortcuts (Ctrl +, Ctrl -,
    /// Ctrl 0) is taken back into the setting so that it is remembered.
    /// Returns whether the setting changed and should be saved.
    fn sync_ui_scale(&mut self, ctx: &egui::Context) -> bool {
        // egui moves in steps of a tenth; anything smaller is rounding.
        const SAME: f32 = 0.005;
        let current = ctx.zoom_factor();
        let changed_from_keyboard = self
            .applied_ui_scale
            .is_some_and(|applied| (current - applied).abs() > SAME);
        if changed_from_keyboard {
            self.config.preferences.ui_scale = current;
        }
        let wanted = self.config.preferences.clamped_ui_scale();
        self.config.preferences.ui_scale = wanted;
        if (current - wanted).abs() > SAME {
            // Takes effect at the start of the next pass.
            ctx.set_zoom_factor(wanted);
        }
        self.applied_ui_scale = Some(wanted);
        changed_from_keyboard
    }

    /// The redesign has one search box and no field selector, so there a
    /// search covers title, set name, manufacturer and year. The legacy shells
    /// keep their explicit search modes. The stored filters are the same for
    /// both, so changing shell alone has to refresh the results.
    fn follow_shell_search_scope(&mut self) {
        let all_fields = self.active_ui_shell() == UiShellMode::RedesignPreview;
        if self.game_index_manager.set_search_all_fields(all_fields) {
            self.refresh_game_lists();
        }
    }

    /// Handle the games that exited since the last frame: count the successful
    /// runs as plays and report the others. Returns whether there were any.
    pub fn process_game_exits(&mut self) -> bool {
        let exits: Vec<GameExit> = self.game_exit_rx.try_iter().collect();
        for exit in &exits {
            let Some(reason) = record_game_exit(&mut self.config, exit) else {
                self.show_recorded_play(&exit.rom_name);
                continue;
            };
            let index = self.game_index_manager.game_index.as_ref();
            let game = index
                .and_then(|index| index.get_game_index(&exit.rom_name))
                .and_then(|idx| self.games.get(idx))
                .map_or(exit.rom_name.as_str(), |game| game.description.as_str());
            log::error!("{game} ({}): {reason}", exit.rom_name);
            self.notifications.error_detailed(
                format!("{} reported an error", exit.emulator),
                format!("{game}\n{reason}"),
            );
            self.last_launch_error = Some((exit.rom_name.clone(), reason));
        }
        !exits.is_empty()
    }

    /// Bring the game lists up to date with a play that was just recorded.
    fn show_recorded_play(&mut self, rom_name: &str) {
        let played = self.config.game_stats.get(rom_name);
        let play_count = played.map_or(0, |stats| stats.play_count);
        if let Some(game) = self.games.iter_mut().find(|g| g.name == rom_name) {
            game.play_count = play_count;
        }
        self.refresh_game_lists();
        self.auto_save_config();
    }

    /// Process pending search after debounce delay
    pub fn process_pending_search(&mut self) {
        if let Some(search_text) = self.game_index_manager.process_pending_search() {
            // Apply search
            self.config.filter_settings.search_text = search_text;
            self.game_index_manager.mark_cache_dirty();
            self.game_list.invalidate_cache();
            self.game_list_view.invalidate_cache();
        }
    }

    /// IMPROVED: Smart resource cleanup
    fn cleanup_resources(&mut self) {
        // Clean up old icons using IconManager
        self.icon_manager.cleanup_old_icons();

        // Clear oversized search cache using GameIndexManager
        let (cache_size, max_size) = self.game_index_manager.get_cache_stats();
        if cache_size > max_size {
            GameIndexManager::clear_regex_cache();
        }
    }

    fn start_initial_load(&mut self) {
        if self.loading_stage != LoadingStage::Idle {
            return;
        }
        self.load_mame_data_threaded();
    }

    pub fn load_mame_data_threaded(&mut self) {
        self.load_mame_data_with_options(false);
    }

    pub fn rescan_mame_database(&mut self) {
        self.load_mame_data_with_options(true);
    }

    fn load_mame_data_with_options(&mut self, force_rescan: bool) {
        if !can_start_mame_load(self.loading_stage) {
            log::debug!("Load already in progress, skipping...");
            return;
        }

        let mame = match self
            .config
            .mame_executables
            .get(self.config.selected_mame_index)
        {
            Some(m) if !m.path.is_empty() => m.clone(),
            _ => {
                log::warn!("No valid MAME executable configured");
                return;
            }
        };

        let (tx, rx) = mpsc::channel();
        self.loading_rx = Some(rx);
        self.loading_stage = LoadingStage::LoadingMame;
        self.loading_start_time = Some(Instant::now());

        // Get catver.ini path for category support and disk cache invalidation
        let catver_path = self.config.catver_ini_path.clone();

        thread::spawn(move || {
            log::info!(
                "Starting MAME data load in background thread (force_rescan={})...",
                force_rescan
            );
            let _ = tx.send(LoadingMessage::MameLoadStarted);

            // Initialize CategoryLoader if catver.ini path is configured
            let category_loader = if let Some(ref catver_path) = catver_path {
                match crate::mame::CategoryLoader::new(catver_path) {
                    Ok(loader) => Some(loader),
                    Err(e) => {
                        log::warn!("Failed to load categories from {:?}: {}", catver_path, e);
                        None
                    }
                }
            } else {
                None
            };

            // Create scanner with category loader and catver path for cache key
            let mut scanner = GameScanner::new(&mame.path).with_catver_path(catver_path);
            if let Some(ref loader) = category_loader {
                scanner = scanner.with_category_loader(loader.clone());
            }

            let _ = tx.send(LoadingMessage::MameLoadProgress(
                "Running mame -listxml... This may take 10-30 seconds".to_string(),
            ));

            match scanner.scan_games_with_options(force_rescan) {
                Ok(games) => {
                    log::info!("MAME scan complete: {} games found", games.len());

                    let mut manufacturers: Vec<String> = games
                        .iter()
                        .map(|g| g.manufacturer.clone())
                        .filter(|m| !m.is_empty())
                        .collect();
                    manufacturers.sort();
                    manufacturers.dedup();

                    let _ = tx.send(LoadingMessage::MameLoadComplete(games, manufacturers));
                }
                Err(e) => {
                    log::error!("MAME scan failed: {}", e);
                    let _ = tx.send(LoadingMessage::MameLoadFailed(e.to_string()));
                }
            }
        });
    }

    /// The selected emulator, if it is rmame. It knows itself which of its games
    /// it can start, and finds ROM folders in its own settings too.
    fn selected_rmame(&self) -> Option<&str> {
        let selected = self.config.selected_mame_index;
        let path = &self.config.mame_executables.get(selected)?.path;
        crate::mame::rmame::is_rmame(path).then_some(path)
    }

    /// Ask rmame which games it can start, with the folders a launch gets.
    fn ask_rmame_for_roms(&mut self, player: String) {
        let folders = crate::mame::rom_folders(&self.config);
        let mut games = self.games.clone();
        let (tx, rx) = mpsc::channel();
        self.loading_rx = Some(rx);
        self.loading_stage = LoadingStage::ScanningRoms;
        self.loading_progress = (0, 0);
        thread::spawn(move || {
            let _ = tx.send(LoadingMessage::RomScanStarted);
            let ready = crate::mame::rmame::ready_sets(&player, &folders);
            if let Err(why) = &ready {
                log::warn!("No ROM status from {player}: {why}");
            }
            for game in &mut games {
                game.status = match &ready {
                    Ok(ready) if ready.contains(&game.name) => RomStatus::Available,
                    Ok(_) => RomStatus::Missing,
                    Err(_) => RomStatus::Unknown,
                };
            }
            let _ = tx.send(LoadingMessage::RomScanComplete(games));
        });
    }

    pub fn reload_roms_threaded(&mut self) {
        if self.games.is_empty() {
            log::warn!("No game catalog loaded - need to load MAME data first");
            self.loading_stage = LoadingStage::Error;
            return;
        }

        if self.loading_stage == LoadingStage::ScanningRoms {
            log::debug!("ROM scan already in progress");
            return;
        }

        if let Some(player) = self.selected_rmame() {
            self.ask_rmame_for_roms(player.to_string());
            return;
        }

        let valid_dirs = Self::valid_rom_scan_dirs(&self.config);
        if valid_dirs.is_empty() {
            log::info!("No valid ROM directories configured; keeping MAME catalog as-is");
            self.loading_stage = LoadingStage::Complete;
            self.loading_start_time = None;
            return;
        }

        log::info!(
            "Starting ROM scan with {} directories (assume_merged_sets={})",
            valid_dirs.len(),
            self.config.assume_merged_sets
        );

        let metadata: HashMap<String, Game> = self
            .games
            .iter()
            .map(|g| (g.name.clone(), g.clone()))
            .collect();
        let assume_merged_sets = self.config.assume_merged_sets;
        let (tx, rx) = mpsc::channel();
        self.loading_rx = Some(rx);
        self.loading_stage = LoadingStage::ScanningRoms;
        self.loading_progress = (0, 0);

        thread::spawn(move || {
            let _ = tx.send(LoadingMessage::RomScanStarted);

            let loader = RomLoader::new(valid_dirs).with_assume_merged_sets(assume_merged_sets);
            let progress_tx = tx.clone();
            let games = loader.load_roms_with_progress(metadata, move |current, total| {
                let _ = progress_tx.send(LoadingMessage::RomScanProgress(current, total));
            });

            log::info!("ROM scan complete in thread: {} games", games.len());
            let _ = tx.send(LoadingMessage::RomScanComplete(games));
        });
    }

    pub fn process_loading_messages(&mut self) {
        if let Some(rx) = self.loading_rx.take() {
            let mut messages = Vec::new();
            let mut need_rom_scan = false;
            let mut need_index_build = false;

            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(msg) => messages.push(msg),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }

            let mut should_keep_receiver = true;

            for msg in messages {
                match msg {
                    LoadingMessage::MameLoadStarted => {
                        log::debug!("UI: MAME load started");
                        self.loading_stage = LoadingStage::LoadingMame;
                    }

                    LoadingMessage::MameLoadProgress(msg) => {
                        log::debug!("UI: MAME load progress: {}", msg);
                    }

                    LoadingMessage::MameLoadComplete(games, manufacturers) => {
                        log::info!("UI: MAME load complete with {} games", games.len());

                        self.games = games;
                        self.all_manufacturers = manufacturers;
                        self.last_verify_gen = 0;
                        self.populate_category_manager_from_games();
                        if let Some(shell) = self.redesign_shell.as_mut() {
                            shell.state.mark_sidebar_stats_dirty();
                            shell.state.mark_table_dirty();
                        }

                        if self.selected_rmame().is_some()
                            || !Self::valid_rom_scan_dirs(&self.config).is_empty()
                        {
                            need_rom_scan = true;
                            should_keep_receiver = false;
                        } else {
                            self.loading_stage = LoadingStage::Complete;
                            self.loading_start_time = None;
                            need_index_build = true;
                            should_keep_receiver = false;
                        }
                    }

                    LoadingMessage::MameLoadFailed(error) => {
                        log::error!("UI: MAME load failed: {}", error);
                        self.loading_stage = LoadingStage::Error;
                        should_keep_receiver = false;
                    }

                    LoadingMessage::RomScanStarted => {
                        log::debug!("UI: ROM scan started");
                        self.loading_stage = LoadingStage::ScanningRoms;
                        self.loading_progress = (0, 0);
                    }

                    LoadingMessage::RomScanProgress(current, total) => {
                        self.loading_progress = (current, total);
                    }

                    LoadingMessage::RomScanComplete(games) => {
                        self.games = games;
                        self.last_verify_gen = 0;
                        self.populate_category_manager_from_games();
                        self.loading_stage = LoadingStage::Complete;
                        self.loading_start_time = None;
                        should_keep_receiver = false;
                        need_index_build = true; // CRITICAL: Build index after loading!
                        if let Some(shell) = self.redesign_shell.as_mut() {
                            shell.state.mark_sidebar_stats_dirty();
                            shell.state.mark_table_dirty();
                        }
                        log::info!("UI: Loading stage set to: {:?}", self.loading_stage);

                        if self.config.preferences.enable_toast_notifications {
                            self.notifications.success(
                                "Games loaded",
                                format!("{} games ready", self.games.len()),
                            );
                        }
                    }

                    LoadingMessage::RomScanFailed(error) => {
                        log::error!("UI: ROM scan failed: {}", error);
                        self.loading_stage = LoadingStage::Error;
                        should_keep_receiver = false;
                    }
                }
            }

            if disconnected && should_keep_receiver && !need_rom_scan && !need_index_build {
                log::error!("UI: Background loading worker disconnected unexpectedly");
                self.loading_stage = LoadingStage::Error;
                self.loading_start_time = None;
                should_keep_receiver = false;
            }

            if should_keep_receiver {
                self.loading_rx = Some(rx);
            } else {
                self.loading_rx = None;
            }

            // Post-processing
            if need_rom_scan {
                self.reload_roms_threaded();
            }

            if need_index_build {
                self.build_game_index(); // Build optimized index!
                self.restore_last_selected_game();
                self.game_index_manager.mark_cache_dirty();
            }
        }
    }

    pub fn on_refresh_clicked(&mut self) {
        match self.loading_stage {
            LoadingStage::Idle | LoadingStage::Complete | LoadingStage::Error => {
                if self.games.is_empty() {
                    self.load_mame_data_threaded();
                } else if self.selected_rmame().is_none()
                    && Self::valid_rom_scan_dirs(&self.config).is_empty()
                {
                    self.load_mame_data_threaded();
                } else {
                    self.reload_roms_threaded();
                }
            }
            _ => {
                log::debug!("Load already in progress, please wait...");
            }
        }
    }

    pub fn on_directories_changed(&mut self) {
        log::info!("Directories configuration changed, reloading data...");

        self.save_config();
        self.reload_hardware_filter();
        self.software_list_panel.invalidate();
        self.clear_history_caches();
        self.clear_artwork_caches();
        self.icon_manager.clear_cache();
        self.games.clear();
        self.selected_game = None;
        self.category_manager = CategoryManager::new();
        self.last_verify_gen = 0;
        self.game_index_manager.reset();
        if let Some(shell) = self.redesign_shell.as_mut() {
            shell.state.clear_selection();
            shell.state.mark_sidebar_stats_dirty();
            shell.state.mark_table_dirty();
        }

        if !self.config.mame_executables.is_empty()
            && self.config.selected_mame_index < self.config.mame_executables.len()
        {
            self.load_mame_data_threaded();
        }
    }

    /// Reload categories from catver.ini file
    pub fn reload_categories(&mut self) {
        if let Some(ref catver_path) = self.config.catver_ini_path
            && let Ok(loader) = crate::mame::CategoryLoader::new(catver_path)
        {
            for game in &mut self.games {
                if let Some(cat) = loader.categories.get(&game.name) {
                    game.category = cat.clone();
                }
            }
        }
        self.populate_category_manager_from_games();

        if !self.games.is_empty() {
            self.game_index_manager.mark_cache_dirty();
            self.refresh_game_lists();
            self.update_filtered_games_cache();
        }
    }

    pub fn save_config(&mut self) {
        self.config.preferences.sync_legacy_layout_flag();
        if let Err(e) = crate::config::save_config(&self.config) {
            log::error!("Failed to save config: {}", e);
        }
    }

    fn auto_save_config(&mut self) {
        if self.config.preferences.auto_save {
            self.save_config();
        }
    }

    pub fn toggle_favorite(&mut self, rom_name: &str) {
        if self.config.favorite_games.contains(rom_name) {
            self.config.favorite_games.remove(rom_name);
        } else {
            self.config.favorite_games.insert(rom_name.to_string());
        }

        // Update index favorites list
        self.game_index_manager
            .update_favorites(&self.games, &self.config.favorite_games);
        self.auto_save_config();
    }

    pub fn init_default_icon(&mut self, ctx: &egui::Context) {
        self.icon_manager
            .init_default_icon(ctx, self.config.icon_size);
    }

    pub fn queue_icon_load(&mut self, rom_name: String) {
        self.icon_manager.queue_icon_load(
            rom_name,
            self.config.preferences.performance.enable_lazy_icons,
        );
    }

    /// OPTIMIZED: Adaptive icon loading based on performance
    pub fn process_icon_queue(&mut self, ctx: &egui::Context) {
        let fps = self.performance_manager.get_average_fps();
        self.icon_manager.process_icon_queue(ctx, &self.config, fps);
    }

    /// Update game verification statuses only when VerificationManager dirty generation advances.
    pub fn update_game_verification_statuses(&mut self) -> bool {
        let changed = self
            .dialog_manager
            .verification_manager()
            .apply_to_games_if_dirty(&mut self.games, &mut self.last_verify_gen);
        if changed {
            self.game_index_manager.mark_cache_dirty();
            self.refresh_game_lists();
        }
        changed
    }

    /// Jump to the first game that starts with the given character
    pub fn jump_to_game_starting_with(&mut self, character: char) {
        let search_char = character.to_lowercase().to_string();

        // First, ensure the filtered games cache is up to date
        if self.game_index_manager.is_cache_dirty() {
            self.update_filtered_games_cache();
        }

        // Search through the expanded rows cache (which includes the current filter and sort)
        if let Some(row_index) = self.game_list.expanded_rows_cache.iter().position(|row| {
            if let Some(game) = self.games.get(row.game_idx) {
                // Jump based on game description (what's shown in the Game column)
                game.description.to_lowercase().starts_with(&search_char)
            } else {
                false
            }
        }) {
            // Found a game - get the actual game index
            if let Some(row_data) = self.game_list.expanded_rows_cache.get(row_index) {
                // Update selection
                self.selected_game = Some(row_data.game_idx);

                // Calculate the scroll position to center the selected game
                let visible_rows = 30; // Approximate number of visible rows
                let target_start = row_index.saturating_sub(visible_rows / 2);

                // Update the game list's visible range
                self.game_list.visible_start = target_start;
                self.game_list.visible_end =
                    (target_start + visible_rows).min(self.game_list.expanded_rows_cache.len());

                // Force the game list to scroll to this position
                // We'll need to add a flag to tell the game list to scroll
                self.game_list.scroll_to_row = Some(row_index);

                log::debug!(
                    "Jumping to game at row {} starting with '{}'",
                    row_index,
                    character
                );
            }
        } else {
            log::debug!("No game found starting with '{}'", character);
        }
    }

    /// Move selection up/down; page=true jumps ~20 rows (Page Up/Down).
    pub fn navigate_game_selection(&mut self, direction: i32, page: bool) {
        if self.games.is_empty() {
            return;
        }

        if self.game_index_manager.is_cache_dirty() {
            self.update_filtered_games_cache();
        }

        let filtered = self.game_index_manager.get_filtered_games();
        if filtered.is_empty() {
            return;
        }

        let step = if page { 20 } else { 1 };
        let delta = direction * step;

        let current_pos = self
            .selected_game
            .and_then(|idx| filtered.iter().position(|&i| i == idx))
            .unwrap_or(0);

        let new_pos = (current_pos as i32 + delta).clamp(0, filtered.len() as i32 - 1) as usize;
        let new_game_idx = filtered[new_pos];
        self.selected_game = Some(new_game_idx);

        let is_table = matches!(
            self.config.view_mode,
            crate::models::config::ViewMode::Table
        );
        if is_table {
            let row = self
                .game_list
                .row_for_game_idx(new_game_idx)
                .unwrap_or(new_pos);
            self.game_list.scroll_to_row = Some(row);
        } else {
            let row = self
                .game_list_view
                .row_for_game_idx(new_game_idx)
                .unwrap_or(new_pos);
            self.game_list_view.scroll_to_row = Some(row);
        }
    }
}

/// CRITICAL: Optimized App trait implementation
impl eframe::App for MameApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Update performance monitor
        self.performance_manager.frame_start();

        if self.sync_ui_scale(ctx) {
            self.save_config();
        }
        self.follow_shell_search_scope();

        // Batch all state updates before rendering
        let mut needs_repaint = false;

        // Track viewport geometry/maximized state for persistence
        ctx.input(|i| {
            let vp = i.viewport();
            if let Some(max) = vp.maximized {
                self.config.window_maximized = max;
            }
            if !self.config.window_maximized
                && !self.config.preferences.fullscreen
                && let Some(rect) = vp.inner_rect
                && rect.width() >= 320.0
                && rect.height() >= 240.0
            {
                self.config.window_width = Some(rect.width());
                self.config.window_height = Some(rect.height());
            }
        });

        // Keep last_selected_game synced whenever a valid game is selected
        if let Some(idx) = self.selected_game
            && let Some(game) = self.games.get(idx)
            && self.config.last_selected_game.as_deref() != Some(game.name.as_str())
        {
            self.config.last_selected_game = Some(game.name.clone());
            self.config.selected_rom = Some(game.name.clone());
        }

        // Before drawing, which takes self.redesign_shell.
        if self.process_game_exits() {
            needs_repaint = true;
        }

        // Poll async plugin support probe
        if self.poll_plugin_info() {
            needs_repaint = true;
        }

        // Process background messages
        if self.loading_rx.is_some() {
            self.process_loading_messages();
            needs_repaint = true;
        }

        // Process pending search with debouncing
        if self.game_index_manager.has_pending_search()
            && self.game_index_manager.should_process_pending_search(
                self.config.preferences.performance.search_debounce_ms,
            )
        {
            self.process_pending_search();
            needs_repaint = true;
        }

        let active_shell = self.active_ui_shell();

        // Handle legacy keyboard input for game list navigation ONLY in Legacy shells
        if active_shell != UiShellMode::RedesignPreview {
            let mut should_process_keyboard_nav = false;
            let mut typed_char = None;
            let mut list_nav_direction: Option<i32> = None;
            let mut list_nav_page = false;

            // Check if any dialog is open
            let dialog_open = self.dialog_manager.is_any_dialog_open()
                || self.confirm_exit_modal_open
                || self.last_launch_error.is_some();
            let keyboard_blocked = ctx.wants_keyboard_input();

            ctx.input(|i| {
                let search_active = self.game_index_manager.has_pending_search();

                if !self.games.is_empty() && !dialog_open && !keyboard_blocked && !search_active {
                    for event in &i.events {
                        if let egui::Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } = event
                        {
                            if modifiers.alt || modifiers.ctrl || modifiers.command {
                                continue;
                            }
                            match key {
                                egui::Key::PageDown => {
                                    list_nav_direction = Some(1);
                                    list_nav_page = true;
                                    break;
                                }
                                egui::Key::PageUp => {
                                    list_nav_direction = Some(-1);
                                    list_nav_page = true;
                                    break;
                                }
                                egui::Key::ArrowDown => {
                                    list_nav_direction = Some(1);
                                    break;
                                }
                                egui::Key::ArrowUp => {
                                    list_nav_direction = Some(-1);
                                    break;
                                }
                                _ => {}
                            }
                        }

                        if let egui::Event::Text(text) = event
                            && list_nav_direction.is_none()
                            && let Some(first_char) = text.chars().next()
                            && first_char.is_alphanumeric()
                        {
                            should_process_keyboard_nav = true;
                            typed_char = Some(first_char);
                            break;
                        }
                    }
                }
            });

            if let Some(direction) = list_nav_direction {
                self.navigate_game_selection(direction, list_nav_page);
                needs_repaint = true;
            } else if should_process_keyboard_nav && let Some(character) = typed_char {
                self.jump_to_game_starting_with(character);
                needs_repaint = true;
            }
        }

        // Update filter cache with rate limiting
        if self.game_index_manager.is_cache_dirty()
            && self.game_index_manager.last_filter_update.elapsed() > Duration::from_millis(10)
        {
            self.update_filtered_games_cache();
            needs_repaint = true;
        }

        // Cleanup resources periodically (not every frame!)
        if self.icon_manager.last_icon_cleanup.elapsed() > Duration::from_secs(120) {
            self.cleanup_resources();
        }

        // Smart repaint scheduling
        if needs_repaint
            || self.plugin_info_loading
            || (self.loading_stage == LoadingStage::LoadingMame
                || self.loading_stage == LoadingStage::ScanningRoms)
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        if self.icon_manager.default_icon_texture.is_none() && self.config.show_rom_icons {
            self.init_default_icon(ctx);
        }

        if self.config.preferences.performance.enable_lazy_icons {
            self.process_icon_queue(ctx);
        }

        if self.update_game_verification_statuses() {
            ctx.request_repaint();
        }

        self.show_main_layout(ctx);

        // Dialogs + toasts run for both legacy and redesign shells
        let dialog_actions = self.dialog_manager.render_dialogs(
            ctx,
            &mut self.config,
            &self.games,
            self.selected_game,
            Some(&self.category_manager),
            &mut self.need_reload_after_dialog,
        );

        for action in dialog_actions {
            match action {
                DialogAction::SaveConfig => {
                    self.sync_performance_debug_visibility();
                    if self.config.preferences.fullscreen != self.last_fullscreen_applied {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                            self.config.preferences.fullscreen,
                        ));
                        self.last_fullscreen_applied = self.config.preferences.fullscreen;
                    }
                    let current_pref_size = (
                        self.config.preferences.window_width,
                        self.config.preferences.window_height,
                    );
                    if (current_pref_size.0 - self.last_pref_window_size.0).abs() > 0.5
                        || (current_pref_size.1 - self.last_pref_window_size.1).abs() > 0.5
                    {
                        self.last_pref_window_size = current_pref_size;
                        self.config.window_width = Some(current_pref_size.0);
                        self.config.window_height = Some(current_pref_size.1);
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            current_pref_size.0,
                            current_pref_size.1,
                        )));
                    }
                    self.save_config();
                }
                DialogAction::StartInitialLoad => self.start_initial_load(),
                DialogAction::ReloadCategories => self.reload_categories(),
                DialogAction::OnDirectoriesChanged => self.on_directories_changed(),
                DialogAction::FiltersChanged => {
                    self.game_index_manager.mark_cache_dirty();
                    self.game_list.invalidate_cache();
                    self.game_list_view.invalidate_cache();
                    self.update_filtered_games_cache();
                }
            }
        }

        self.show_plugin_info_window(ctx);
        self.show_launch_error_modal(ctx);
        self.show_confirm_exit_modal(ctx);

        // Routine toasts are only queued when the preference allows them;
        // launch failures are queued regardless and must still be drawn.
        self.notifications.show(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.active_ui_shell() == UiShellMode::LegacyDock
            || self.config.dock_state_json.is_some()
        {
            self.config.dock_state_json = serialize_dock_state(&self.dock_tree);
        }
        if let Some(idx) = self.selected_game
            && let Some(game) = self.games.get(idx)
        {
            self.config.last_selected_game = Some(game.name.clone());
            self.config.selected_rom = Some(game.name.clone());
        }
        self.save_config();
    }
}

impl MameApp {
    fn show_plugin_info(&mut self) {
        let Some(mame) = self
            .config
            .mame_executables
            .get(self.config.selected_mame_index)
            .cloned()
        else {
            self.plugin_info_result = Some(Err("No MAME executable configured".to_string()));
            self.plugin_info_loading = false;
            self.plugin_info_window_open = true;
            return;
        };

        let (tx, rx) = mpsc::channel();
        self.plugin_info_rx = Some(rx);
        self.plugin_info_loading = true;
        self.plugin_info_result = None;
        self.plugin_info_window_open = true;

        thread::spawn(move || {
            let res = crate::mame::verify_plugin_support(&mame.path);
            let _ = tx.send(res);
        });
    }

    fn poll_plugin_info(&mut self) -> bool {
        let Some(rx) = self.plugin_info_rx.take() else {
            return false;
        };

        match rx.try_recv() {
            Ok(res) => {
                self.plugin_info_loading = false;
                match &res {
                    Ok(support) => {
                        log::info!(
                            "MAME plugin support: available={}, plugins={:?}",
                            support.has_plugin_support,
                            support.available_plugins
                        );
                    }
                    Err(err) => {
                        log::warn!("Failed to check plugin support: {}", err);
                    }
                }
                self.plugin_info_result = Some(res);
                true
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.plugin_info_rx = Some(rx);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.plugin_info_loading = false;
                self.plugin_info_result =
                    Some(Err("Plugin support check worker stopped".to_string()));
                true
            }
        }
    }

    fn show_plugin_info_window(&mut self, ctx: &egui::Context) {
        if !self.plugin_info_window_open {
            return;
        }

        let mut open = self.plugin_info_window_open;
        egui::Window::new("Plugin Support Info")
            .open(&mut open)
            .default_pos([24.0, 96.0])
            .default_width(340.0)
            .resizable(true)
            .show(ctx, |ui| {
                if self.plugin_info_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking MAME plugin support...");
                    });
                } else if let Some(result) = &self.plugin_info_result {
                    match result {
                        Ok(support) => {
                            ui.label(format!(
                                "Plugin system available: {}",
                                if support.has_plugin_support {
                                    "Yes"
                                } else {
                                    "No"
                                }
                            ));
                            ui.label(format!(
                                "Hiscore plugin: {}",
                                if support.hiscore_available {
                                    "Yes"
                                } else {
                                    "No"
                                }
                            ));
                            ui.label(format!(
                                "Cheat plugin: {}",
                                if support.cheat_available { "Yes" } else { "No" }
                            ));
                            ui.label(format!(
                                "Autofire plugin: {}",
                                if support.autofire_available {
                                    "Yes"
                                } else {
                                    "No"
                                }
                            ));
                            ui.separator();
                            if support.available_plugins.is_empty() {
                                ui.label("No enabled plugins detected.");
                            } else {
                                ui.label(format!(
                                    "Enabled plugins: {}",
                                    support.available_plugins.join(", ")
                                ));
                            }
                        }
                        Err(err) => {
                            ui.colored_label(
                                egui::Color32::from_rgb(224, 92, 92),
                                format!("Failed to check plugin support: {err}"),
                            );
                        }
                    }
                }
            });
        self.plugin_info_window_open = open;
    }

    fn show_launch_error_modal(&mut self, ctx: &egui::Context) {
        if self.active_ui_shell() == UiShellMode::RedesignPreview {
            return;
        }
        let Some((rom_name, err_text)) = self.last_launch_error.clone() else {
            return;
        };

        let mut open = true;
        let mut dismiss = false;
        egui::Window::new(format!("MAME Launch Error ({rom_name})"))
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label("MAME reported an error during launch:");
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.monospace(&err_text);
                    });
                ui.add_space(8.0);
                if ui.button("Dismiss").clicked() {
                    dismiss = true;
                }
            });

        if !open || dismiss {
            self.last_launch_error = None;
        }
    }

    fn show_confirm_exit_modal(&mut self, ctx: &egui::Context) {
        if !self.confirm_exit_modal_open {
            return;
        }

        let mut open = true;
        let mut should_close = false;
        let mut cancel = false;
        egui::Window::new("Confirm Exit")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Exit MAMEUIx?");
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Exit").clicked() {
                        should_close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if should_close {
            self.confirm_exit_modal_open = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if !open || cancel {
            self.confirm_exit_modal_open = false;
        }
    }

    /// The selected theme, or the one tried out in the preferences.
    fn shown_theme(&self, ctx: &egui::Context) -> Theme {
        let open = self.dialog_manager.is_dialog_open(DialogType::Preferences);
        let tried_out = PreferencesDialog::previewed_theme(ctx).filter(|_| open);
        tried_out.unwrap_or_else(|| self.config.theme.clone())
    }

    fn show_main_layout(&mut self, ctx: &egui::Context) {
        let active_shell = self.active_ui_shell();
        if active_shell == UiShellMode::RedesignPreview {
            if let Some(mut shell) = self.redesign_shell.take() {
                shell.show(ctx, self);
                self.redesign_shell = Some(shell);
            }
        } else {
            // Apply the selected full style before every legacy frame. Dialogs can
            // change the theme or shell live, so a one-time flag can become stale.
            if let Some(shell) = self.redesign_shell.as_mut() {
                shell.state.style_applied = false;
            }
            self.shown_theme(ctx).apply(ctx);
            // Both legacy layouts share one toolbar; each renders only its content.
            self.show_toolbar(ctx);

            // Reserve the footer before the content panels consume the remaining area.
            egui::TopBottomPanel::bottom("status_bar")
                .frame(
                    egui::Frame::new()
                        .fill(ctx.style().visuals.panel_fill)
                        .stroke(ctx.style().visuals.widgets.noninteractive.bg_stroke)
                        .inner_margin(egui::Margin::symmetric(16, 4)),
                )
                .exact_height(40.0)
                .show(ctx, |ui| {
                    self.show_legacy_status_bar(ui);
                });

            match active_shell {
                UiShellMode::LegacyClassic => self.show_classic_content(ctx),
                UiShellMode::LegacyDock | UiShellMode::RedesignPreview => {
                    self.show_dock_layout(ctx);
                }
            }
        }
    }

    fn show_classic_content(&mut self, ctx: &egui::Context) {
        let outer_frame = egui::Frame::new()
            .fill(ctx.style().visuals.panel_fill)
            .inner_margin(egui::Margin::same(12));
        egui::SidePanel::left("sidebar")
            .resizable(true)
            .default_width(300.0)
            .min_width(100.0)
            .max_width(500.0)
            .frame(outer_frame)
            .show(ctx, |ui| self.render_sidebar_panel(ui));

        egui::SidePanel::right("artwork")
            .resizable(true)
            .default_width(350.0)
            .min_width(100.0)
            .max_width(1000.0)
            .frame(outer_frame)
            .show(ctx, |ui| {
                let artwork_height = (ui.available_height() - 12.0).max(0.0) * 0.45;
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), artwork_height),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        SteamUi::content_frame(ui.style()).show(ui, |ui| {
                            self.render_artwork_panel(ui);
                        });
                    },
                );
                ui.add_space(12.0);
                SteamUi::content_frame(ui.style()).show(ui, |ui| {
                    self.render_history_panel(ui);
                });
            });

        egui::CentralPanel::default()
            .frame(outer_frame)
            .show(ctx, |ui| {
                SteamUi::content_frame(ui.style()).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.render_game_list_panel(ui, ctx);
                });
            });
    }

    pub fn show_dock_layout(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut tree = mem::replace(&mut self.dock_tree, create_default_layout());
            let mut viewer = MameTabViewer { ctx, app: self };
            egui_dock::DockArea::new(&mut tree)
                .style(dock_style(ui))
                .show_inside(ui, &mut viewer);
            self.dock_tree = tree;
        });
    }

    pub fn render_sidebar_panel(&mut self, ui: &mut egui::Ui) {
        let old_search = self.config.filter_settings.search_text.clone();
        let old_search_mode = self.config.filter_settings.search_mode.clone();
        let old_hide_romless = self.config.filter_settings.hide_romless_systems;
        let old_catver_category = self.config.filter_settings.catver_category.clone();
        let old_hidden_categories = self.config.hidden_categories.clone();
        let old_apply_hidden_categories = self.config.filter_settings.apply_hidden_categories;
        let old_availability = self.config.filter_settings.availability_filters.clone();
        let old_status = self.config.filter_settings.status_filters.clone();
        let old_others = self.config.filter_settings.other_filters.clone();
        let old_cpu = self.config.filter_settings.cpu_filter.clone();
        let old_device = self.config.filter_settings.device_filter.clone();
        let old_sound = self.config.filter_settings.sound_filter.clone();
        let old_manufacturer = self.config.filter_settings.manufacturer.clone();
        let old_selected_manufacturers = self.config.filter_settings.selected_manufacturers.clone();

        egui::ScrollArea::vertical()
            .id_salt("main_sidebar_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.sidebar.show(
                    ui,
                    &mut self.selected_filter,
                    &mut self.config.filter_settings,
                    Some(&self.category_manager),
                    &mut self.config.hidden_categories,
                    &mut self.dialog_manager,
                    self.hardware_filter.as_ref(),
                    &self.all_manufacturers,
                )
            });

        let rom_requirement_changed =
            self.config.filter_settings.hide_romless_systems != old_hide_romless;
        let filters_changed = rom_requirement_changed
            || self
                .config
                .filter_settings
                .availability_filters
                .show_available
                != old_availability.show_available
            || self
                .config
                .filter_settings
                .availability_filters
                .show_unavailable
                != old_availability.show_unavailable
            || self.config.filter_settings.status_filters.show_working != old_status.show_working
            || self.config.filter_settings.status_filters.show_not_working
                != old_status.show_not_working
            || self.config.filter_settings.other_filters.show_favorites
                != old_others.show_favorites
            || self.config.filter_settings.other_filters.show_parents_only
                != old_others.show_parents_only
            || self.config.filter_settings.other_filters.show_chd_games
                != old_others.show_chd_games
            || self.config.filter_settings.search_mode != old_search_mode
            || self.config.filter_settings.catver_category != old_catver_category
            || self.config.filter_settings.cpu_filter != old_cpu
            || self.config.filter_settings.device_filter != old_device
            || self.config.filter_settings.sound_filter != old_sound
            || self.config.filter_settings.manufacturer != old_manufacturer
            || self.config.filter_settings.selected_manufacturers != old_selected_manufacturers;

        let hidden_categories_changed = self.config.hidden_categories != old_hidden_categories
            || self.config.filter_settings.apply_hidden_categories != old_apply_hidden_categories;

        if filters_changed
            || self.config.filter_settings.search_text != old_search
            || hidden_categories_changed
        {
            self.game_index_manager.mark_cache_dirty();
            self.game_list.invalidate_cache();
            self.game_list_view.invalidate_cache();
            if hidden_categories_changed || filters_changed {
                self.update_filtered_games_cache();
            }
        }

        if rom_requirement_changed {
            self.refresh_game_lists();
            self.save_config();
            ui.ctx().request_repaint();
        }

        if self.config.preferences.show_fps {
            ui.add_space(16.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Performance")
                    .size(14.5)
                    .strong()
                    .color(ui.visuals().hyperlink_color),
            );
            self.performance_manager.show_debug_info(ui);
        }
        ui.add_space(12.0);
    }

    pub fn render_artwork_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("Game Artwork")
                .size(14.5)
                .strong()
                .color(ui.visuals().hyperlink_color),
        );
        ui.add_space(8.0);
        self.artwork_panel.show(
            ui,
            &self.selected_game,
            &self.games,
            &self.config.extra_asset_dirs,
            &self.config,
        );
    }

    pub fn render_history_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("Game History")
                .size(14.5)
                .strong()
                .color(ui.visuals().hyperlink_color),
        );
        ui.add_space(8.0);
        if let Some(idx) = self.selected_game {
            if let Some(game) = self.games.get(idx) {
                self.history_panel.set_selected_game(
                    Some(game.name.clone()),
                    Some(game.name.clone()),
                    &self.config,
                );
            }
        } else {
            self.history_panel
                .set_selected_game(None, None, &self.config);
        }
        self.history_panel.show(ui, &self.config);
    }

    pub fn render_software_list_panel(&mut self, ui: &mut egui::Ui) {
        self.software_list_panel.show(ui, &self.config);
    }

    pub fn render_game_list_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.loading_stage {
            LoadingStage::LoadingMame => {
                ui.centered_and_justified(|ui| {
                    ui.add_space(40.0);
                    ui.heading(
                        egui::RichText::new("Loading MAME Database")
                            .heading()
                            .size(24.0),
                    );
                    ui.add_space(20.0);
                    ui.spinner();
                    ui.add_space(20.0);
                    ui.label(
                        egui::RichText::new("Scanning MAME for available games...").size(16.0),
                    );
                    ui.label(
                        egui::RichText::new("This may take 10-30 seconds for 40,000+ games").weak(),
                    );

                    if let Some(start_time) = self.loading_start_time {
                        let elapsed = start_time.elapsed().as_secs();
                        ui.add_space(10.0);
                        ui.label(format!("Time elapsed: {} seconds", elapsed));
                    }
                });
            }

            LoadingStage::ScanningRoms => {
                ui.centered_and_justified(|ui| {
                    ui.add_space(40.0);
                    ui.heading(
                        egui::RichText::new("Scanning ROM Files")
                            .heading()
                            .size(24.0),
                    );
                    ui.add_space(20.0);
                    ui.spinner();
                    ui.add_space(20.0);

                    let (current, total) = self.loading_progress;
                    if total > 0 {
                        let progress = current as f32 / total as f32;
                        ui.add(
                            egui::ProgressBar::new(progress)
                                .text(format!("{}/{} files", current, total))
                                .desired_width(400.0),
                        ); // Increased width
                    } else {
                        ui.label(
                            egui::RichText::new("Checking ROM directories for available games...")
                                .size(16.0),
                        );
                    }

                    ui.add_space(10.0);
                    ui.label(format!(
                        "Scanning {} ROM directories",
                        Self::valid_rom_scan_dirs(&self.config).len()
                    ));
                });
            }

            LoadingStage::Error => {
                ui.centered_and_justified(|ui| {
                    ui.add_space(40.0);
                    ui.heading(
                        egui::RichText::new("⚠ Loading Error")
                            .heading()
                            .size(24.0)
                            .color(ui.visuals().error_fg_color),
                    );
                    ui.add_space(20.0);
                    ui.label(
                        egui::RichText::new("Failed to load game data. Please check:").size(16.0),
                    );
                    ui.label("• MAME executable is correctly configured");
                    ui.label("• MAME executable has proper permissions");
                    ui.label("• ROM directories are accessible");
                    ui.add_space(20.0);
                    if ui
                        .button(egui::RichText::new("Open Directories Settings").size(16.0))
                        .clicked()
                    {
                        self.dialog_manager.open_dialog(DialogType::Directories);
                    }
                });
            }

            _ => {
                if self.games.is_empty()
                    && !Self::valid_rom_scan_dirs(&self.config).is_empty()
                    && self.loading_stage == LoadingStage::Complete
                {
                    ui.centered_and_justified(|ui| {
                        ui.add_space(40.0);
                        ui.heading(egui::RichText::new("No games found").heading().size(24.0));
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(
                                "ROM directories were scanned but no matching games were found.",
                            )
                            .size(16.0),
                        );
                        ui.label("Please check:");
                        ui.label("• ROM files are in .zip format");
                        ui.label("• ROM files have correct names (e.g., pacman.zip)");
                        ui.label("• ROM directories contain actual game files");
                        ui.add_space(20.0);
                        if ui
                            .button(egui::RichText::new("Configure Directories").size(16.0))
                            .clicked()
                        {
                            self.dialog_manager.open_dialog(DialogType::Directories);
                        }
                    });
                } else if self.games.is_empty() && self.loading_stage == LoadingStage::Idle {
                    ui.centered_and_justified(|ui| {
                        ui.add_space(40.0);
                        ui.heading(
                            egui::RichText::new("Welcome to MAMEUIx")
                                .heading()
                                .size(28.0),
                        );
                        ui.add_space(20.0);
                        ui.label(egui::RichText::new("To get started:").size(18.0));
                        ui.label("1. Configure your MAME executable");
                        ui.label("2. Add ROM directories");
                        ui.label("3. Click OK to scan for games");
                        ui.add_space(20.0);
                        if ui
                            .button(egui::RichText::new("Configure Directories").size(16.0))
                            .clicked()
                        {
                            self.dialog_manager.open_dialog(DialogType::Directories);
                        }
                    });
                } else {
                    // CRITICAL: Update filter cache BEFORE showing game list
                    if self.game_index_manager.is_cache_dirty() {
                        self.update_filtered_games_cache();
                    }

                    // Queue icons for visible games before showing the list
                    if self.config.show_rom_icons {
                        // Get visible range from game list
                        let visible_start = self.game_list.visible_start;
                        let visible_end = self.game_list.visible_end;

                        // Extended range for pre-loading (load 10 games before and after visible range)
                        let preload_start = visible_start.saturating_sub(10);
                        let preload_end =
                            (visible_end + 10).min(self.game_list.expanded_rows_cache.len());

                        // Collect game names to queue with priority
                        let mut high_priority_games = Vec::new();
                        let mut low_priority_games = Vec::new();

                        // Process all games in extended range
                        if let Some(rows) = self
                            .game_list
                            .expanded_rows_cache
                            .get(preload_start..preload_end)
                        {
                            for (idx, row_data) in rows.iter().enumerate() {
                                if let Some(game) = self.games.get(row_data.game_idx) {
                                    let absolute_idx = preload_start + idx;

                                    // High priority for visible games
                                    if absolute_idx >= visible_start && absolute_idx < visible_end {
                                        high_priority_games.push(game.name.clone());
                                    } else {
                                        // Low priority for pre-load games
                                        low_priority_games.push(game.name.clone());
                                    }
                                }
                            }
                        }

                        // Queue high priority games first (visible games)
                        for game_name in high_priority_games {
                            self.queue_icon_load(game_name);
                        }

                        // Then queue low priority games (pre-load)
                        for game_name in low_priority_games {
                            self.queue_icon_load(game_name);
                        }
                    }

                    // Show game list with improved styling - switch between table and list view
                    let theme_colors =
                        crate::models::GameListColors::for_theme(self.shown_theme(ctx));
                    self.game_list
                        .set_clone_color(Some(self.config.preferences.clone_color));
                    self.game_list_view
                        .set_clone_color(Some(self.config.preferences.clone_color));
                    let (play_requested, favorite_toggled, properties_requested) =
                        match self.config.view_mode {
                            crate::models::config::ViewMode::Table => {
                                self.game_list.show(
                                    ui,
                                    &self.games,
                                    &self.config.filter_settings,
                                    &mut self.selected_game,
                                    &mut self.expanded_parents,
                                    &self.config.favorite_games,
                                    &mut self.icon_manager.rom_icons,
                                    self.config.show_rom_icons,
                                    self.config.icon_size,
                                    self.game_index_manager.game_index.as_ref(),
                                    self.selected_filter,
                                    &mut self.config.column_widths,
                                    &self.config.preferences.visible_columns,
                                    self.icon_manager.default_icon_texture.as_ref(),
                                    &self.config.game_stats,
                                    self.hardware_filter.as_ref(),
                                    self.config.catver_ini_path.is_some(),
                                    Some(self.game_index_manager.get_filtered_games()), // Pass pre-filtered indices
                                    Some(&theme_colors), // Pass theme colors
                                )
                            }
                            crate::models::config::ViewMode::List => {
                                self.game_list_view.show(
                                    ui,
                                    &self.games,
                                    &self.config.filter_settings,
                                    &mut self.selected_game,
                                    &mut self.expanded_parents,
                                    &self.config.favorite_games,
                                    &mut self.icon_manager.rom_icons,
                                    self.config.show_rom_icons,
                                    self.config.icon_size,
                                    self.game_index_manager.game_index.as_ref(),
                                    self.selected_filter,
                                    &mut self.config.column_widths,
                                    &self.config.preferences.visible_columns,
                                    self.icon_manager.default_icon_texture.as_ref(),
                                    &self.config.game_stats,
                                    self.hardware_filter.as_ref(),
                                    self.config.catver_ini_path.is_some(),
                                    Some(self.game_index_manager.get_filtered_games()), // Pass pre-filtered indices
                                    Some(&theme_colors), // Pass theme colors
                                )
                            }
                        };

                    // Handle favorite toggle
                    if let Some(game_name) = favorite_toggled {
                        self.toggle_favorite(&game_name);
                    }

                    // Handle properties request
                    if let Some(target_idx) = properties_requested
                        && let Some(game) = self.games.get(target_idx)
                    {
                        let dialog = crate::ui::components::game_properties::GamePropertiesDialog::new_with_config(
                                Some(game),
                                &self.config
                            );
                        self.dialog_manager.set_game_properties_dialog(Some(dialog));
                        self.dialog_manager
                            .open_dialog(crate::ui::DialogType::GameProperties);
                    }

                    // Handle double-click to launch game
                    if let Some(idx) = play_requested {
                        self.launch_game_at_index(idx);
                    }
                }
            }
        }

        ui.add_space(12.0); // Add bottom padding
    }

    fn show_legacy_status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            match self.loading_stage {
                LoadingStage::LoadingMame => {
                    ui.label(egui::RichText::new("Loading MAME database...").size(14.0));
                    ui.spinner();
                }
                LoadingStage::ScanningRoms => {
                    ui.label(egui::RichText::new("Scanning ROM files...").size(14.0));
                    ui.spinner();
                }
                LoadingStage::Complete => {
                    ui.label(
                        egui::RichText::new(format!("{} games loaded", self.games.len()))
                            .size(14.0),
                    );
                    if !self.games.is_empty() {
                        let available = self
                            .games
                            .iter()
                            .filter(|g| matches!(g.status, RomStatus::Available))
                            .count();
                        ui.label(egui::RichText::new(format!("({available} available)")).weak());
                    }

                    let filtered_games = self.game_index_manager.get_filtered_games();
                    if !filtered_games.is_empty() && filtered_games.len() < self.games.len() {
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!(
                                "Showing {} filtered",
                                filtered_games.len()
                            ))
                            .weak(),
                        );
                    }
                }
                _ => {
                    ui.label(egui::RichText::new(format!("{} games", self.games.len())).size(14.0));
                    if !self.games.is_empty() {
                        let available = self
                            .games
                            .iter()
                            .filter(|g| matches!(g.status, RomStatus::Available))
                            .count();
                        ui.label(egui::RichText::new(format!("({available} available)")).weak());
                    }

                    let filtered_games = self.game_index_manager.get_filtered_games();
                    if !filtered_games.is_empty() && filtered_games.len() < self.games.len() {
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!(
                                "Showing {} filtered",
                                filtered_games.len()
                            ))
                            .weak(),
                        );
                    }
                }
            }

            if !self.config.mame_executables.is_empty()
                && self.config.selected_mame_index < self.config.mame_executables.len()
            {
                let mame_version =
                    &self.config.mame_executables[self.config.selected_mame_index].version;
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_space(16.0);
                    ui.add(
                        egui::Button::new(
                            egui::RichText::new(format!("🎮 MAME {mame_version}")).size(12.0),
                        )
                        .fill(ui.visuals().faint_bg_color)
                        .min_size(egui::Vec2::new(80.0, 24.0)),
                    );
                });
            }

            if self.config.preferences.show_fps {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fps = self.performance_manager.get_average_fps();
                    let color = if fps < 20.0 {
                        SteamUi::DANGER
                    } else if fps < 30.0 {
                        SteamUi::WARNING
                    } else {
                        SteamUi::SUCCESS
                    };
                    ui.colored_label(
                        color,
                        egui::RichText::new(format!("FPS: {fps:.1}")).size(14.0),
                    );
                });
            }
        });
    }

    fn show_toolbar(&mut self, ctx: &egui::Context) {
        // Top-level egui panels and their child widgets use global IDs. Rendering this
        // toolbar twice in one pass makes the visible menus fight over the same popup
        // state, so keep this guard even though the legacy shell has a single owner.
        if !self.toolbar_render_guard.claim(ctx.cumulative_pass_nr()) {
            return;
        }

        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .stroke(ctx.style().visuals.widgets.noninteractive.bg_stroke)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    ui.separator();

                    // Add ROM verification option
                    if ui.button("🔍 Verify ROMs...").clicked() {
                        self.dialog_manager.rom_verify_dialog().open();
                        ui.close();
                    }

                    ui.separator();

                    if ui.button("Exit").clicked() {
                        if self.config.preferences.confirm_exit {
                            self.confirm_exit_modal_open = true;
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ui.close();
                    }
                });

                ui.menu_button("Game", |ui| {
                    if ui.button("🎮 Play").clicked() {
                        if let Some(idx) = self.selected_game {
                            self.launch_game_at_index(idx);
                        }
                        ui.close();
                    }

                    ui.separator();

                    if ui.button("ℹ ROM Info...").clicked() {
                        self.dialog_manager.open_dialog(DialogType::RomInfo);
                        ui.close();
                    }
                });

                ui.menu_button("Options", |ui| {
                    // New modern UI for Directories & Paths
                    if ui.button("📁 Directories & Paths").clicked() {
                        self.dialog_manager.open_dialog(DialogType::Directories);
                        ui.close();
                    }

                    if ui.button("Preferences").clicked() {
                        self.dialog_manager.open_dialog(DialogType::Preferences);
                        ui.close();
                    }

                    ui.menu_button("Advanced MAME Settings", |ui| {
                        if ui.button("⚙️ Advanced MAME Settings").clicked() {
                            self.dialog_manager.set_advanced_mame_settings_dialog(Some(
                                crate::ui::components::AdvancedMameSettingsDialog::new(
                                    &self.config,
                                ),
                            ));
                            self.dialog_manager
                                .open_dialog(DialogType::AdvancedMameSettings);
                            ui.close();
                        }
                    });

                    ui.separator();

                    if ui.button("🔍 Find MAME Executables").clicked() {
                        let found_mames = MameFinderDialog::find_mame_executables();
                        self.dialog_manager
                            .set_found_mame_executables(found_mames.clone());
                        if !found_mames.is_empty() {
                            self.dialog_manager.open_dialog(DialogType::MameFinder);
                        } else {
                            self.dialog_manager.open_dialog(DialogType::ManualMame);
                        }
                        ui.close();
                    }

                    ui.separator();
                });

                // Add Tools menu
                ui.menu_button("Tools", |ui| {
                    if ui.button("🔍 ROM Verification").clicked() {
                        self.dialog_manager.rom_verify_dialog().open();
                        ui.close();
                    }

                    let selected_game = self.selected_game.and_then(|idx| self.games.get(idx)).cloned();
                    if ui
                        .add_enabled(
                            selected_game.is_some(),
                            egui::Button::new("🎯 Verify Selected ROM"),
                        )
                        .clicked()
                        && let Some(game) = selected_game
                    {
                        let dialog = self.dialog_manager.rom_verify_dialog();
                        dialog.open();
                        dialog.start_verification_game(&self.config, &game);
                        ui.close();
                    }

                    ui.separator();

                    if ui.button("📊 Plugin Support Info").clicked() {
                        self.show_plugin_info();
                        ui.close();
                    }

                    ui.separator();

                    if ui.button("🔄 Rescan MAME Database").clicked() {
                        self.rescan_mame_database();
                        ui.close();
                    }
                });

                ui.menu_button("Help", |ui| {
                    if ui.button("About").clicked() {
                        self.dialog_manager.open_dialog(DialogType::About);
                        ui.close();
                    }
                });
            });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let loading = matches!(
                        self.loading_stage,
                        LoadingStage::LoadingMame | LoadingStage::ScanningRoms
                    );
                    ui.add_enabled_ui(!loading, |ui| {
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new("▶ Play").strong())
                                    .fill(ui.visuals().selection.bg_fill)
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        ui.visuals().hyperlink_color,
                                    ))
                                    .min_size(egui::vec2(100.0, 36.0)),
                            )
                            .clicked()
                            && let Some(idx) = self.selected_game
                        {
                            self.launch_game_at_index(idx);
                        }
                        if ui
                            .add_sized([120.0, 36.0], egui::Button::new("ℹ Properties"))
                            .clicked()
                        {
                            let game = self.selected_game.and_then(|idx| self.games.get(idx));
                            let dialog =
                                crate::ui::components::game_properties::GamePropertiesDialog::new_with_config(
                                    game,
                                    &self.config,
                                );
                            self.dialog_manager.set_game_properties_dialog(Some(dialog));
                            self.dialog_manager.open_dialog(DialogType::GameProperties);
                        }
                        ui.separator();
                        ui.label(
                            egui::RichText::new("View:").color(ui.visuals().weak_text_color()),
                        );
                        for (mode, label) in [
                            (crate::models::config::ViewMode::Table, "⊞ Table"),
                            (crate::models::config::ViewMode::List, "☰ List"),
                        ] {
                            if ui
                                .add_sized(
                                    [80.0, 36.0],
                                    egui::Button::selectable(self.config.view_mode == mode, label),
                                )
                                .clicked()
                            {
                                self.config.view_mode = mode;
                                self.save_config();
                            }
                        }
                    });
                    ui.separator();
                    if loading {
                        ui.add_enabled(false, egui::Button::new("🔄 Loading..."));
                    } else if ui
                        .add_sized([100.0, 36.0], egui::Button::new("🔄 Refresh"))
                        .clicked()
                    {
                        self.on_refresh_clicked();
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::components::rom_verify::{VerificationResult, VerifyStatus};
    use tempfile::TempDir;

    fn sample_game(name: &str, category: &str) -> Game {
        Game {
            name: name.to_string(),
            description: format!("{name} title"),
            category: category.to_string(),
            driver_status: "good".to_string(),
            status: RomStatus::Missing,
            ..Default::default()
        }
    }

    #[test]
    fn toolbar_render_guard_allows_only_one_render_per_egui_pass() {
        let mut guard = PerPassRenderGuard::default();

        assert!(guard.claim(41));
        assert!(!guard.claim(41));
        assert!(guard.claim(42));
        assert!(!guard.claim(42));
    }

    #[test]
    fn redesign_cli_override_does_not_mutate_saved_ui_shell() {
        let mut cfg = AppConfig::default();
        cfg.preferences.ui_shell = UiShellMode::LegacyClassic;

        let mut app = MameApp::build_app(cfg, Some(UiShellMode::RedesignPreview));
        assert_eq!(app.active_ui_shell(), UiShellMode::RedesignPreview);
        assert_eq!(app.config.preferences.ui_shell, UiShellMode::LegacyClassic);

        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        app.config.preferences.sync_legacy_layout_flag();
        crate::config::save_config_to_path(&app.config, &path).unwrap();
        let reloaded = crate::config::load_config_from_path(&path).config;
        assert_eq!(reloaded.preferences.ui_shell, UiShellMode::LegacyClassic);

        app.clear_runtime_shell_override();
        assert_eq!(app.active_ui_shell(), UiShellMode::LegacyClassic);
    }

    #[test]
    fn verification_manager_dirty_generation_syncs_only_on_change() {
        let mut app = MameApp::build_app(AppConfig::default(), None);
        app.games = vec![sample_game("pacman", "Maze")];
        app.build_game_index();

        assert!(!app.update_game_verification_statuses());

        app.dialog_manager.verification_manager().update_result(
            "pacman".to_string(),
            VerificationResult {
                game_name: "pacman".to_string(),
                description: "Pac-Man".to_string(),
                status: VerifyStatus::Passed,
                missing_files: Vec::new(),
                incorrect_files: Vec::new(),
                extra_files: Vec::new(),
                chd_status: None,
            },
        );

        assert!(app.update_game_verification_statuses());
        assert_eq!(
            app.games[0].verification_status,
            Some(VerificationStatus::Verified)
        );
        assert!(app.game_index_manager.is_cache_dirty());
        assert!(!app.update_game_verification_statuses());
    }

    #[test]
    fn game_exits_update_stats_on_success_and_surface_stderr_on_failure() {
        let mut cfg = AppConfig::default();
        cfg.preferences.auto_save = false;
        let mut app = MameApp::build_app(cfg, None);
        app.games = vec![sample_game("pacman", "Maze")];
        app.build_game_index();

        let report = |app: &mut MameApp, seconds, code, stderr| {
            let exit = GameExit::for_test("pacman", Duration::from_secs(seconds), code, stderr);
            app.game_exit_tx.send(exit).unwrap();
            assert!(app.process_game_exits());
        };
        report(&mut app, 42, 0, "");
        let stats = app.config.game_stats.get("pacman").expect("stats created");
        assert_eq!(stats.play_count, 1);
        assert_eq!(stats.total_play_time, 42);
        assert!(stats.last_played.is_some());
        assert_eq!(app.games[0].play_count, 1);
        assert!(app.last_launch_error.is_none());

        report(&mut app, 0, 2, "pacman.6e NOT FOUND");
        assert_eq!(app.config.game_stats["pacman"].play_count, 1);
        assert_eq!(
            app.last_launch_error,
            Some((
                "pacman".to_string(),
                "MAME exited with code 2: pacman.6e NOT FOUND".to_string()
            ))
        );
    }

    #[test]
    fn mame_load_complete_with_empty_rom_paths_populates_catalog_and_categories() {
        let mut app = MameApp::build_app(AppConfig::default(), None);
        let (tx, rx) = mpsc::channel();
        app.loading_rx = Some(rx);
        tx.send(LoadingMessage::MameLoadComplete(
            vec![
                sample_game("pacman", "Maze"),
                sample_game("galaga", "Shooter"),
            ],
            vec!["Namco".to_string()],
        ))
        .unwrap();

        app.process_loading_messages();

        assert_eq!(app.loading_stage, LoadingStage::Complete);
        assert_eq!(app.games.len(), 2);
        assert_eq!(app.all_manufacturers, vec!["Namco".to_string()]);
        assert_eq!(app.category_manager.categories.len(), 2);
        assert!(app.game_index_manager.game_index.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn rmame_says_itself_which_games_are_available() {
        // `keta` is ready from the player's own settings, and `kof98` from the
        // folders set here.
        let lines = include_str!("../../tests/fixtures/rmame-games.jsonl");
        let list = |ready: &str| {
            let mark = |line: &str| match line.contains(&format!("\"id\":\"{ready}\"")) {
                true => line.replace("\"ready\":false", "\"ready\":true"),
                false => line.to_string(),
            };
            lines.lines().map(mark).collect::<Vec<_>>().join("\n")
        };
        let dir = TempDir::new().unwrap();
        let player = dir.path().join("rmame");
        let body = format!(
            "case \"$*\" in\n'games all --json') cat <<'E'\n{}\nE\n;;\n\
             'games all --json --roms /not/there') cat <<'E'\n{}\nE\n;;\nesac\n",
            list("keta"),
            list("kof98")
        );
        crate::testing::write_executable_script(&player, &format!("#!/bin/sh\n{body}"));

        let mut config = AppConfig::default();
        config.mame_executables.push(crate::models::MameExecutable {
            path: player.to_string_lossy().into_owned(),
            ..Default::default()
        });
        let mut app = MameApp::build_app(config, None);
        let wait = |app: &mut MameApp| {
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while app.loading_stage != LoadingStage::Complete && Instant::now() < deadline {
                app.process_loading_messages();
                thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(app.loading_stage, LoadingStage::Complete);
            assert!(app.game_index_manager.game_index.is_some());
            let mut status: Vec<_> = app
                .games
                .iter()
                .map(|g| (g.name.clone(), g.status))
                .collect();
            status.sort_by(|a, b| a.0.cmp(&b.0));
            status
        };
        let (tx, rx) = mpsc::channel();
        app.loading_rx = Some(rx);
        let games = vec![
            sample_game("keta", "Shooter"),
            sample_game("kof98", "Fighter"),
        ];
        tx.send(LoadingMessage::MameLoadComplete(games, vec![]))
            .unwrap();
        app.loading_stage = LoadingStage::LoadingMame;
        let own = wait(&mut app);

        app.config.rom_paths.push("/not/there".into());
        app.on_refresh_clicked();
        let given = wait(&mut app);
        let named = |keta, kof98| vec![("keta".to_string(), keta), ("kof98".to_string(), kof98)];
        assert_eq!(own, named(RomStatus::Available, RomStatus::Missing));
        assert_eq!(given, named(RomStatus::Missing, RomStatus::Available));

        // A player that can't answer leaves the list, without a claim.
        crate::testing::write_executable_script(&player, "#!/bin/sh\nexit 1\n");
        app.on_refresh_clicked();
        assert_eq!(
            wait(&mut app),
            named(RomStatus::Unknown, RomStatus::Unknown)
        );
    }

    #[test]
    fn valid_rom_scan_dirs_includes_extra_rom_dirs_and_software_rom_paths() {
        let dir = TempDir::new().unwrap();
        let extra = dir.path().join("extra");
        let sw = dir.path().join("sw");
        std::fs::create_dir_all(&extra).unwrap();
        std::fs::create_dir_all(&sw).unwrap();

        let mut cfg = AppConfig::default();
        cfg.extra_rom_dirs.push(extra.clone());
        cfg.software_rom_paths.push(sw.clone());
        cfg.extra_rom_dirs.push(dir.path().join("nonexistent"));

        let valid = MameApp::valid_rom_scan_dirs(&cfg);
        assert_eq!(valid, vec![extra, sw]);
    }

    #[test]
    fn on_directories_changed_clears_stale_selected_game_for_reload_restore() {
        let mut cfg = AppConfig::default();
        cfg.preferences.auto_save = false;
        cfg.last_selected_game = Some("pacman".to_string());
        let mut app = MameApp::build_app(cfg, Some(UiShellMode::RedesignPreview));
        app.games = vec![
            sample_game("pacman", "Maze"),
            sample_game("galaga", "Shooter"),
        ];
        app.build_game_index();
        app.selected_game = Some(1);
        if let Some(shell) = app.redesign_shell.as_mut() {
            shell.state.open_detail(1);
            shell.state.selected_row = Some(1);
        }

        app.on_directories_changed();
        assert!(app.games.is_empty());
        assert_eq!(app.selected_game, None);
        if let Some(shell) = app.redesign_shell.as_ref() {
            assert_eq!(shell.state.detail_game_index, None);
            assert_eq!(shell.state.selected_row, None);
            assert_eq!(
                shell.state.screen,
                crate::ui::redesign::state::RedesignScreen::Library
            );
        }

        // After reload completes, restore_last_selected_game can now re-select "pacman" (index 0).
        let (tx, rx) = mpsc::channel();
        app.loading_rx = Some(rx);
        tx.send(LoadingMessage::MameLoadComplete(
            vec![
                sample_game("pacman", "Maze"),
                sample_game("galaga", "Shooter"),
            ],
            vec![],
        ))
        .unwrap();
        app.process_loading_messages();
        assert_eq!(app.selected_game, Some(0));
    }

    fn app_for_loading_test(config: AppConfig) -> MameApp {
        let mut app = MameApp::build_app(config, None);
        app.loading_stage = LoadingStage::Error;
        app.hardware_filter = None;
        app
    }

    #[test]
    fn only_successful_runs_are_recorded_as_plays() {
        let mut config = AppConfig::default();
        let rejected = GameExit::for_test(
            "pacman",
            Duration::from_secs(1),
            6,
            "Error: unknown option: -bilinear\n",
        );
        assert_eq!(
            record_game_exit(&mut config, &rejected).as_deref(),
            Some("MAME exited with code 6: Error: unknown option: -bilinear")
        );
        assert!(config.game_stats.is_empty());

        let played = GameExit::for_test("pacman", Duration::from_secs(90), 0, "");
        assert_eq!(record_game_exit(&mut config, &played), None);
        assert_eq!(record_game_exit(&mut config, &played), None);
        let stats = &config.game_stats["pacman"];
        assert_eq!((stats.play_count, stats.total_play_time), (2, 180));
        assert!(stats.last_played.is_some());
    }

    #[test]
    fn a_failed_exit_reported_by_a_watcher_is_not_counted() {
        let mut app = app_for_loading_test(AppConfig::default());
        // Only the failure path runs here; a recorded play would save the
        // configuration, which a unit test must not do.
        app.game_exit_tx
            .send(GameExit::for_test(
                "pacman",
                Duration::from_secs(2),
                2,
                "Fatal error: Required files are missing, the machine cannot be run.\n",
            ))
            .unwrap();
        app.process_game_exits();
        assert!(app.config.game_stats.is_empty());
        assert!(app.game_exit_rx.try_recv().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_launch_that_mame_rejects_wakes_the_ui_and_is_not_counted() {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("mame-stub");
        crate::testing::write_executable_script(&executable, "#!/bin/sh\nexit 6\n");
        let mut app = app_for_loading_test(AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Test MAME".into(),
                path: executable.to_string_lossy().into_owned(),
                version: "test".into(),
                total_games: 0,
                working_games: 0,
            }],
            ..Default::default()
        });
        app.games = vec![Game {
            name: "pacman".into(),
            description: "Pac-Man".into(),
            manufacturer: "Namco".into(),
            year: "1980".into(),
            driver: "pacman.cpp".into(),
            driver_status: "good".into(),
            status: RomStatus::Available,
            parent: None,
            category: String::new(),
            play_count: 0,
            is_clone: false,
            is_device: false,
            is_bios: false,
            controls: String::new(),
            requires_chd: false,
            requires_roms: true,
            chd_name: None,
            verification_status: None,
            ..Default::default()
        }];
        // Stands in for the event loop: eframe repaints when this is called.
        let (wake_tx, wake_rx) = mpsc::channel();
        app.repaint_ctx.set_request_repaint_callback(move |_| {
            let _ = wake_tx.send(());
        });

        app.launch_game_at_index(0);
        wake_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("the watcher must wake an idle UI when MAME exits");
        // Only the failure path runs here; a recorded play would save the
        // configuration, which a unit test must not do.
        app.process_game_exits();
        assert!(app.config.game_stats.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_finished_game_wakes_the_ui_and_counts_as_one_play() {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("rmame");
        // What the sound system may print is not a failure.
        crate::testing::write_executable_script(
            &executable,
            "#!/bin/sh\necho 'ALSA lib pcm_dmix.c: unable to open slave' >&2\n",
        );
        let mut config = AppConfig::default();
        config.preferences.auto_save = false;
        config.mame_executables.push(MameExecutable {
            path: executable.to_string_lossy().into_owned(),
            ..Default::default()
        });
        let mut app = app_for_loading_test(config);
        app.games = vec![sample_game("ket", "Shooter")];
        app.build_game_index();
        let (wake_tx, wake_rx) = mpsc::channel();
        app.repaint_ctx.set_request_repaint_callback(move |_| {
            let _ = wake_tx.send(());
        });

        app.launch_game_at_index(0);
        wake_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("the watcher must wake an idle UI when the game exits");
        assert!(app.process_game_exits());
        assert_eq!(app.config.game_stats["ket"].play_count, 1);
        assert_eq!(app.games[0].play_count, 1);
        assert_eq!(app.last_launch_error, None);
        assert!(!app.process_game_exits());
    }

    fn search_fixture(name: &str, title: &str, manufacturer: &str, year: &str) -> Game {
        Game {
            name: name.into(),
            description: title.into(),
            manufacturer: manufacturer.into(),
            year: year.into(),
            driver: "fixture.cpp".into(),
            driver_status: "good".into(),
            status: RomStatus::Available,
            parent: None,
            category: String::new(),
            play_count: 0,
            is_clone: false,
            is_device: false,
            is_bios: false,
            controls: String::new(),
            requires_chd: false,
            requires_roms: true,
            chd_name: None,
            verification_status: None,
            ..Default::default()
        }
    }

    #[test]
    fn the_redesign_search_box_covers_every_field_and_legacy_title_search_does_not() {
        let mut app = app_for_loading_test(AppConfig::default());
        app.games = vec![
            search_fixture("ddonpach", "DoDonPachi", "Cave", "1997"),
            search_fixture("cavelon", "Cavelon", "Jetsoft", "1983"),
            search_fixture("sf2", "Street Fighter II", "Capcom", "1991"),
        ];
        app.build_game_index();
        app.config.filter_settings.search_text = "cave".into();

        app.config.preferences.ui_shell = UiShellMode::RedesignPreview;
        app.follow_shell_search_scope();
        app.update_filtered_games_cache();
        assert_eq!(app.game_index_manager.get_filtered_games(), [0, 1]);

        // The scope comes from the shell and is not stored: the file keeps a
        // search mode that every version of the application can read.
        assert_eq!(
            app.config.filter_settings.search_mode,
            SearchMode::GameTitle
        );
        let stored = toml::to_string(&app.config).unwrap();
        assert!(stored.contains("search_mode = \"GameTitle\""), "{stored}");

        // Changing shell alone refreshes the results of the same query.
        app.config.preferences.ui_shell = UiShellMode::LegacyDock;
        app.follow_shell_search_scope();
        assert!(app.game_index_manager.is_cache_dirty());
        app.update_filtered_games_cache();
        assert_eq!(app.game_index_manager.get_filtered_games(), [1]);
    }

    #[test]
    fn interface_size_follows_the_setting_and_remembers_keyboard_zoom() {
        let mut config = AppConfig::default();
        config.preferences.ui_scale = 1.5;
        let mut app = app_for_loading_test(config);
        let ctx = egui::Context::default();
        // One pass in which the application looks at the size, as `update` does.
        let pass = |app: &mut MameApp| {
            let mut save = false;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                save = app.sync_ui_scale(ctx);
            });
            save
        };

        // The stored size is applied, and applying it is not a change to save.
        assert!(!pass(&mut app));
        assert!(!pass(&mut app));
        assert_eq!(ctx.zoom_factor(), 1.5);

        // A size chosen in the settings.
        app.config.preferences.ui_scale = 2.0;
        assert!(!pass(&mut app));
        assert!(!pass(&mut app));
        assert_eq!(ctx.zoom_factor(), 2.0);

        // Ctrl + and Ctrl - change egui's zoom directly, before the
        // application's pass. The new size is taken into the setting and
        // reported for saving, once.
        ctx.set_zoom_factor(1.7);
        assert!(pass(&mut app));
        assert_eq!(app.config.preferences.ui_scale, 1.7);
        assert!(!pass(&mut app));
        assert_eq!(ctx.zoom_factor(), 1.7);

        // The keyboard can go far beyond what is usable; the setting cannot.
        ctx.set_zoom_factor(0.3);
        assert!(pass(&mut app));
        assert_eq!(app.config.preferences.ui_scale, crate::models::UI_SCALE_MIN);
        assert!(!pass(&mut app));
        assert_eq!(ctx.zoom_factor(), crate::models::UI_SCALE_MIN);
    }

    #[test]
    fn the_redesign_library_still_lists_games_at_the_largest_interface_size() {
        fn has_text(shape: &egui::Shape, wanted: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.job.text.contains(wanted),
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_text(shape, wanted)),
                _ => false,
            }
        }

        let mut config = AppConfig::default();
        config.preferences.ui_shell = UiShellMode::RedesignPreview;
        config.preferences.ui_scale = crate::models::UI_SCALE_PRESETS
            .iter()
            .map(|(_, scale)| *scale)
            .fold(1.0, f32::max);
        let scale = config.preferences.ui_scale;
        let mut app = app_for_loading_test(config);
        app.loading_stage = LoadingStage::Complete;
        app.games = vec![search_fixture("ddonpach", "DoDonPachi", "Cave", "1997")];
        app.build_game_index();
        let context = egui::Context::default();
        crate::ui::redesign::fonts::install(&context);

        // A 1200x800 pixel window: the larger everything is drawn, the fewer
        // points there are to lay it out in.
        let mut output = None;
        for frame in 0..4 {
            output = Some(context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0) / scale,
                    )),
                    time: Some(f64::from(frame) * 0.05),
                    ..Default::default()
                },
                |ctx| {
                    app.sync_ui_scale(ctx);
                    app.follow_shell_search_scope();
                    app.show_main_layout(ctx);
                },
            ));
        }
        assert_eq!(context.zoom_factor(), scale);
        let output = output.unwrap();
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| has_text(&shape.shape, "DoDonPachi")),
            "the game list is not drawn at {scale}x"
        );
    }

    #[test]
    fn main_style_tracks_theme_and_shell_changes_after_preferences() {
        let mut app = app_for_loading_test(AppConfig::default());
        let context = egui::Context::default();
        crate::ui::redesign::fonts::install(&context);
        let mut time = 0.0;
        for (mode, theme) in [
            (UiShellMode::LegacyClassic, Theme::DarkBlue),
            (UiShellMode::LegacyClassic, Theme::ModernSpacious),
            (UiShellMode::LegacyDock, Theme::LightClassic),
            (UiShellMode::RedesignPreview, Theme::ModernSpacious),
            (UiShellMode::LegacyClassic, Theme::ModernSpacious),
            (UiShellMode::RedesignPreview, Theme::ModernSpacious),
            (UiShellMode::LegacyDock, Theme::ModernSpacious),
        ] {
            app.config.preferences.ui_shell = mode;
            app.config.theme = theme.clone();
            let expected = egui::Context::default();
            if mode == UiShellMode::RedesignPreview {
                RedesignTokens::apply(&expected);
            } else if theme == Theme::ModernSpacious {
                // Compare the main window with the reference dialog style,
                // rather than merely checking Theme::apply against itself.
                SteamUi::apply(&expected);
            } else {
                theme.apply(&expected);
            }
            time += 0.05;
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 1000.0),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    app.show_main_layout(ctx);
                    let main_style = ctx.style();
                    assert_eq!(main_style.visuals, expected.style().visuals);
                    assert_eq!(main_style.text_styles, expected.style().text_styles);
                    assert_eq!(
                        main_style.spacing.button_padding,
                        expected.style().spacing.button_padding
                    );
                    assert_eq!(
                        main_style.spacing.item_spacing,
                        expected.style().spacing.item_spacing
                    );
                    let mut open = true;
                    PreferencesDialog::show(
                        ctx,
                        &mut app.config.preferences,
                        &mut app.config.theme,
                        &mut open,
                        false,
                    );
                    assert_eq!(ctx.style().as_ref(), main_style.as_ref());
                },
            );
        }
    }

    #[test]
    fn shell_switching_renders_each_legacy_toolbar_control_once() {
        fn count_label(shape: &egui::Shape, label: &str) -> usize {
            match shape {
                egui::Shape::Text(text) => usize::from(text.galley.job.text == label),
                egui::Shape::Vec(shapes) => {
                    shapes.iter().map(|shape| count_label(shape, label)).sum()
                }
                _ => 0,
            }
        }

        for stage in [LoadingStage::Error, LoadingStage::Complete] {
            let mut app = app_for_loading_test(AppConfig::default());
            app.loading_stage = stage;
            let context = egui::Context::default();
            crate::ui::redesign::fonts::install(&context);
            let mut time = 0.0;

            for mode in [
                UiShellMode::LegacyClassic,
                UiShellMode::LegacyDock,
                UiShellMode::LegacyClassic,
                UiShellMode::RedesignPreview,
                UiShellMode::LegacyClassic,
            ] {
                app.config.preferences.ui_shell = mode;
                // Exercise the same shell dispatch as App::update. The initial
                // frame measures toolbar groups before egui paints their contents.
                for frame in 0..3 {
                    time += 0.05;
                    let output = context.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1280.0, 900.0),
                            )),
                            time: Some(time),
                            ..Default::default()
                        },
                        |ctx| app.show_main_layout(ctx),
                    );
                    if frame == 0 {
                        continue;
                    }
                    for label in [
                        "File",
                        "Game",
                        "Options",
                        "Tools",
                        "Help",
                        "▶ Play",
                        "ℹ Properties",
                        "⊞ Table",
                        "☰ List",
                        "🔄 Refresh",
                    ] {
                        let count: usize = output
                            .shapes
                            .iter()
                            .map(|shape| count_label(&shape.shape, label))
                            .sum();
                        assert_eq!(
                            count,
                            usize::from(mode != UiShellMode::RedesignPreview),
                            "unexpected count for {label:?} in {mode:?}, {stage:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn refresh_restarts_a_failed_initial_mame_load() {
        let directory = tempfile::tempdir().unwrap();
        let config = AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Retry fixture".into(),
                path: directory.path().join("missing-mame").display().to_string(),
                version: String::new(),
                total_games: 0,
                working_games: 0,
            }],
            ..AppConfig::default()
        };
        let mut app = app_for_loading_test(config);

        app.on_refresh_clicked();

        assert_eq!(app.loading_stage, LoadingStage::LoadingMame);
        assert!(app.loading_rx.is_some());
        assert!(app.loading_start_time.is_some());
    }

    #[test]
    fn retry_guard_preserves_an_in_flight_scan_receiver() {
        for stage in [LoadingStage::LoadingMame, LoadingStage::ScanningRoms] {
            let mut app = app_for_loading_test(AppConfig::default());
            let (sender, receiver) = mpsc::channel();
            app.loading_stage = stage;
            app.loading_rx = Some(receiver);

            app.load_mame_data_threaded();

            assert_eq!(app.loading_stage, stage);
            sender.send(LoadingMessage::MameLoadStarted).unwrap();
            assert!(matches!(
                app.loading_rx.as_ref().unwrap().try_recv(),
                Ok(LoadingMessage::MameLoadStarted)
            ));
        }
    }

    #[test]
    fn changing_sidebar_search_mode_recomputes_an_unchanged_query() {
        fn game(name: &str, title: &str, manufacturer: &str) -> Game {
            Game {
                name: name.into(),
                description: title.into(),
                manufacturer: manufacturer.into(),
                year: "1990".into(),
                driver: "fixture.cpp".into(),
                driver_status: "good".into(),
                status: RomStatus::Available,
                parent: None,
                category: String::new(),
                play_count: 0,
                is_clone: false,
                is_device: false,
                is_bios: false,
                controls: String::new(),
                requires_chd: false,
                requires_roms: true,
                chd_name: None,
                verification_status: None,
                ..Default::default()
            }
        }
        fn label_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
            fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() / 2.0)
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                    _ => None,
                }
            }
            // Popup labels are painted after the sidebar's identical section
            // label; interact with the topmost matching text.
            output
                .shapes
                .iter()
                .rev()
                .find_map(|shape| find(&shape.shape, label))
                .unwrap()
        }
        fn click(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        }

        let mut app = app_for_loading_test(AppConfig::default());
        app.games = vec![
            game("sega", "Capcom Fighter", "Sega"),
            game("capcom", "Fighter", "Capcom"),
        ];
        app.config.filter_settings.search_text = "Capcom".into();
        app.build_game_index();
        app.update_filtered_games_cache();
        assert_eq!(app.game_index_manager.get_filtered_games(), &[0]);

        let context = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |events| {
            time += 0.05;
            context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360.0, 900.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.render_sidebar_panel(ui));
                },
            )
        };
        frame(Vec::new());
        let output = frame(Vec::new());
        let mode = label_position(&output, "🎯 Game Title");
        frame(click(mode, true));
        frame(click(mode, false));
        let output = frame(Vec::new());
        let manufacturer = label_position(&output, "🏭 Manufacturer");
        frame(click(manufacturer, true));
        frame(click(manufacturer, false));

        assert_eq!(app.config.filter_settings.search_text, "Capcom");
        assert_eq!(
            app.config.filter_settings.search_mode,
            SearchMode::Manufacturer
        );
        assert_eq!(app.game_index_manager.get_filtered_games(), &[1]);
    }

    #[test]
    fn romless_filter_ui_persists_and_switches_shells_in_an_isolated_process() {
        let directory = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::mame_app::tests::romless_filter_ui_child",
                "--ignored",
                "--nocapture",
            ])
            .env("MAMEUIX_ROMLESS_UI_CHILD", "1")
            .env("XDG_CONFIG_HOME", directory.path().join("config"))
            .env("HOME", directory.path().join("home"))
            .env("APPDATA", directory.path().join("appdata"))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "child UI regression failed:\n{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[test]
    #[ignore = "invoked by isolated UI regression with a temporary config home"]
    fn romless_filter_ui_child() {
        use crate::ui::panels::sidebar::ROMLESS_FILTER_LABEL;
        use crate::ui::redesign::{RedesignState, test_library as library};
        assert_eq!(
            std::env::var("MAMEUIX_ROMLESS_UI_CHILD").as_deref(),
            Ok("1")
        );

        fn text_position(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
            fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(item) if item.galley.job.text.contains(text) => {
                        Some(item.pos + item.galley.size() / 2.0)
                    }
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().rev().find_map(|shape| find(shape, text))
                    }
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .rev()
                .find_map(|shape| find(&shape.shape, text))
        }
        fn frame(
            context: &egui::Context,
            app: &mut MameApp,
            state: &mut RedesignState,
            redesign: bool,
            time: &mut f64,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            *time += 0.05;
            context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    time: Some(*time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    if redesign {
                        library::show(ctx, app, state);
                    } else {
                        egui::SidePanel::left("test_legacy_sidebar")
                            .exact_width(300.0)
                            .show(ctx, |ui| app.render_sidebar_panel(ui));
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.render_game_list_panel(ui, ctx));
                    }
                },
            )
        }
        fn click(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        }
        fn assert_visible(
            app: &MameApp,
            state: &RedesignState,
            output: &egui::FullOutput,
            redesign: bool,
        ) {
            let hide = app.config.filter_settings.hide_romless_systems;
            let expected: &[usize] = if hide { &[0] } else { &[0, 1] };
            assert_eq!(app.game_index_manager.get_filtered_games(), expected);
            assert!(text_position(output, "Audit Needs ROMs").is_some());
            assert_eq!(text_position(output, "Audit ROM Free").is_some(), !hide);
            if redesign {
                assert_eq!(state.sidebar_stats.all, expected.len());
                assert_eq!(state.sidebar_stats.available, expected.len());
                assert_eq!(state.sidebar_stats.favorites, expected.len());
                assert_eq!(state.table_rows.len(), expected.len());
            }
        }

        let media_game = Game {
            name: "media".into(),
            description: "Audit Needs ROMs".into(),
            manufacturer: "Audit".into(),
            year: "1990".into(),
            driver: "fixture.cpp".into(),
            driver_status: "good".into(),
            status: RomStatus::Available,
            parent: None,
            category: String::new(),
            play_count: 0,
            is_clone: false,
            is_device: false,
            is_bios: false,
            controls: String::new(),
            requires_chd: false,
            requires_roms: true,
            chd_name: None,
            verification_status: None,
            ..Default::default()
        };
        let mut romfree_game = media_game.clone();
        romfree_game.name = "romfree".into();
        romfree_game.description = "Audit ROM Free".into();
        romfree_game.requires_roms = false;
        let games = vec![media_game, romfree_game];
        let config = AppConfig {
            show_rom_icons: false,
            favorite_games: std::collections::HashSet::from(["media".into(), "romfree".into()]),
            ..AppConfig::default()
        };
        let mut app = app_for_loading_test(config);
        app.games = games.clone();
        app.loading_stage = LoadingStage::Complete;
        app.build_game_index();
        let context = egui::Context::default();
        RedesignTokens::install_fonts(&context);
        let mut state = RedesignState::default();
        let mut time = 0.0;

        for redesign in [false, true] {
            if redesign {
                RedesignTokens::apply(&context);
            }
            frame(
                &context,
                &mut app,
                &mut state,
                redesign,
                &mut time,
                Vec::new(),
            );
            let mut output = frame(
                &context,
                &mut app,
                &mut state,
                redesign,
                &mut time,
                Vec::new(),
            );
            assert_visible(&app, &state, &output, redesign);
            // Exercise both directions in each real UI. The final off state in
            // legacy must be read directly by the previously unused redesign.
            let expected_values: &[bool] = if redesign {
                &[true, false, true]
            } else {
                &[false, true, false]
            };
            for &expected_hide in expected_values {
                let checkbox =
                    text_position(&output, ROMLESS_FILTER_LABEL).expect("ROM requirement checkbox");
                frame(
                    &context,
                    &mut app,
                    &mut state,
                    redesign,
                    &mut time,
                    click(checkbox, true),
                );
                frame(
                    &context,
                    &mut app,
                    &mut state,
                    redesign,
                    &mut time,
                    click(checkbox, false),
                );
                output = frame(
                    &context,
                    &mut app,
                    &mut state,
                    redesign,
                    &mut time,
                    Vec::new(),
                );
                assert_eq!(
                    app.config.filter_settings.hide_romless_systems,
                    expected_hide
                );
                assert_visible(&app, &state, &output, redesign);
                assert_eq!(
                    crate::config::load_config()
                        .config
                        .filter_settings
                        .hide_romless_systems,
                    expected_hide
                );
            }
        }
        // Returning to a cached legacy table must honor the redesign toggle.
        let output = frame(&context, &mut app, &mut state, false, &mut time, Vec::new());
        assert_visible(&app, &state, &output, false);

        // A fresh app state loaded from disk retains the same option.
        let reloaded = crate::config::load_config();
        assert_eq!(reloaded.notice, None);
        let mut restarted = app_for_loading_test(reloaded.config);
        restarted.games = games;
        restarted.loading_stage = LoadingStage::Complete;
        restarted.build_game_index();
        let output = frame(
            &context,
            &mut restarted,
            &mut state,
            false,
            &mut time,
            Vec::new(),
        );
        assert_visible(&restarted, &state, &output, false);
    }
}
