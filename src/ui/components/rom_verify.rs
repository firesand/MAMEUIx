use crate::mame::{VerificationSearchPaths, rom_folders};
use crate::models::{AppConfig, Game, RomStatus, VerificationStatus};
use crate::ui::redesign::fonts;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::Duration;

/// One game to check.
#[derive(Clone)]
struct VerifyEntry {
    name: String,
    description: String,
    /// Name of its disk image, which MAME reports without a file extension.
    chd_name: Option<String>,
}

impl From<&Game> for VerifyEntry {
    fn from(game: &Game) -> Self {
        Self {
            name: game.name.clone(),
            description: game.description.clone(),
            chd_name: game.chd_name.clone(),
        }
    }
}

/// The emulator that checks the sets, and where it looks for them. Taken when a
/// check starts, so changing the settings meanwhile doesn't affect it.
struct Checker {
    path: String,
    rompath: OsString,
    /// Only for MAME: rmame knows none of its options.
    search: Option<VerificationSearchPaths>,
}

impl Checker {
    fn new(path: &str, config: &AppConfig) -> Self {
        let is_mame = !crate::mame::rmame::is_rmame(path);
        Self {
            path: path.to_string(),
            rompath: rom_folders(config),
            search: is_mame.then(|| VerificationSearchPaths::new(config)),
        }
    }

    /// Whether a game has its own folders, so that a check of everything at
    /// once would look for it in the wrong ones.
    fn needs_own_run(&self, set: &str) -> bool {
        let search = self.search.as_ref();
        search.is_some_and(|s| s.has_own_paths(set))
    }

    /// Checks one set, or all of them.
    fn command(&self, set: Option<&str>) -> Command {
        let mut cmd = match &self.search {
            None => crate::mame::rmame::check_command(&self.path, &self.rompath, set),
            Some(search) => {
                let mut cmd = Command::new(&self.path);
                // Put overrides last so a malformed trailing path option cannot
                // consume the verification verb as its value and start emulation.
                cmd.arg("-verifyroms").args(set);
                cmd.args(set.map_or_else(|| search.shared(), |set| search.for_game(set)));
                cmd
            }
        };
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd
    }
}

/// Global verification manager to track verification status across the application
pub struct VerificationManager {
    verification_results: Arc<Mutex<HashMap<String, VerificationResult>>>,
    dirty_generation: Arc<AtomicU64>,
}

impl VerificationManager {
    pub fn new() -> Self {
        Self {
            verification_results: Arc::new(Mutex::new(HashMap::new())),
            dirty_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn dirty_generation(&self) -> u64 {
        self.dirty_generation.load(Ordering::Acquire)
    }

    /// Update verification result for a game
    pub fn update_result(&self, game_name: String, result: VerificationResult) {
        if let Ok(mut results) = self.verification_results.lock() {
            results.insert(game_name, result);
            self.dirty_generation.fetch_add(1, Ordering::Release);
        }
    }

    /// Update a batch of verification results under a single lock
    pub fn update_results_batch(&self, batch: Vec<(String, VerificationResult)>) {
        if batch.is_empty() {
            return;
        }
        if let Ok(mut results) = self.verification_results.lock() {
            for (game_name, result) in batch {
                results.insert(game_name, result);
            }
            self.dirty_generation.fetch_add(1, Ordering::Release);
        }
    }

    /// Sync verification statuses onto `games` only when `dirty_generation` advanced.
    pub fn apply_to_games_if_dirty(&self, games: &mut [Game], last_gen: &mut u64) -> bool {
        let current_gen = self.dirty_generation.load(Ordering::Acquire);
        if current_gen == *last_gen {
            return false;
        }
        if let Ok(results) = self.verification_results.lock() {
            for game in games.iter_mut() {
                let status = results
                    .get(&game.name)
                    .map(|r| r.status.to_verification_status())
                    .unwrap_or(VerificationStatus::NotVerified);
                game.update_verification_status(status);
            }
            *last_gen = current_gen;
            true
        } else {
            false
        }
    }

    /// Get verification result for a game
    pub fn get_result(&self, game_name: &str) -> Option<VerificationResult> {
        if let Ok(results) = self.verification_results.lock() {
            results.get(game_name).cloned()
        } else {
            None
        }
    }

    /// Get verification status for a game
    pub fn get_verification_status(&self, game_name: &str) -> VerificationStatus {
        if let Some(result) = self.get_result(game_name) {
            result.status.to_verification_status()
        } else {
            VerificationStatus::NotVerified
        }
    }

    /// Update game verification status
    pub fn update_game_status(&self, game: &mut Game) {
        let status = self.get_verification_status(&game.name);
        game.update_verification_status(status);
    }

    /// Clear all verification results
    pub fn clear_results(&self) {
        if let Ok(mut results) = self.verification_results.lock() {
            results.clear();
            self.dirty_generation.fetch_add(1, Ordering::Release);
        }
    }

    /// Get all verification results
    pub fn get_all_results(&self) -> Vec<VerificationResult> {
        if let Ok(results) = self.verification_results.lock() {
            results.values().cloned().collect()
        } else {
            Vec::new()
        }
    }

    /// Get verification statistics without cloning stored results
    pub fn get_stats(&self) -> VerificationStats {
        let Ok(results) = self.verification_results.lock() else {
            return VerificationStats::default();
        };

        let mut stats = VerificationStats {
            total_verified: results.len(),
            passed: 0,
            failed: 0,
            warnings: 0,
            missing: 0,
            incorrect: 0,
            missing_chd: 0,
        };

        for result in results.values() {
            match result.status {
                VerifyStatus::Passed => stats.passed += 1,
                VerifyStatus::Failed => {
                    stats.failed += 1;
                    stats.missing += result.missing_files.len();
                    stats.incorrect += result.incorrect_files.len();
                    if result.chd_status.is_some() {
                        stats.missing_chd += 1;
                    }
                }
                VerifyStatus::Warning => stats.warnings += 1,
                VerifyStatus::NotFound => stats.failed += 1,
            }
        }

        stats
    }
}

impl Default for VerificationManager {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
struct VerifyControlState {
    paused: bool,
    stopped: bool,
}

struct VerifyControl {
    state: Mutex<VerifyControlState>,
    condvar: Condvar,
    children: Mutex<Vec<Arc<Mutex<Option<Child>>>>>,
}

impl VerifyControl {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(VerifyControlState::default()),
            condvar: Condvar::new(),
            children: Mutex::new(Vec::new()),
        })
    }

    fn set_paused(&self, paused: bool) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if !guard.stopped {
            guard.paused = paused;
        }
        self.condvar.notify_all();
    }

    fn request_stop(&self) {
        {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.stopped = true;
            guard.paused = false;
        }
        let handles: Vec<Arc<Mutex<Option<Child>>>> = {
            let guard = self.children.lock().unwrap_or_else(|p| p.into_inner());
            guard.clone()
        };
        for handle in handles {
            if let Ok(mut child_opt) = handle.lock()
                && let Some(ref mut child) = *child_opt
            {
                let _ = child.kill();
            }
        }
        self.condvar.notify_all();
    }

    fn is_stopped(&self) -> bool {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).stopped
    }

    fn wait_if_paused_or_stopped(&self) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        while guard.paused && !guard.stopped {
            guard = self.condvar.wait(guard).unwrap_or_else(|p| p.into_inner());
        }
        guard.stopped
    }

    fn register_child(&self, child: Child) -> Arc<Mutex<Option<Child>>> {
        let handle = Arc::new(Mutex::new(Some(child)));
        {
            let mut guard = self.children.lock().unwrap_or_else(|p| p.into_inner());
            guard.push(handle.clone());
        }
        if self.is_stopped()
            && let Ok(mut child_opt) = handle.lock()
            && let Some(ref mut child) = *child_opt
        {
            let _ = child.kill();
        }
        handle
    }

    fn unregister_and_wait(&self, handle: &Arc<Mutex<Option<Child>>>) -> Option<i32> {
        let child = handle.lock().unwrap_or_else(|p| p.into_inner()).take();
        {
            let mut guard = self.children.lock().unwrap_or_else(|p| p.into_inner());
            guard.retain(|existing| !Arc::ptr_eq(existing, handle));
        }
        child
            .and_then(|mut c| {
                if self.is_stopped() {
                    let _ = c.kill();
                }
                c.wait().ok()
            })
            .and_then(|s| s.code())
    }
}

pub struct RomVerifyDialog {
    is_verifying: bool,
    verification_results: Vec<VerificationResult>,
    current_progress: f32,
    current_game: String,
    total_games: usize,
    verified_games: usize,
    receiver: Option<mpsc::Receiver<VerifyMessage>>,
    filter_text: String,
    show_only_issues: bool,
    // Control state
    should_stop: bool,
    is_paused: bool,
    control: Option<Arc<VerifyControl>>,
    show_warning: bool,
    estimated_time: Option<String>,
    start_time: Option<std::time::Instant>,
    // Window state
    window_open: bool,
    // Enhanced stats tracking
    stats: VerificationStats,
    // Export options
    export_format: ExportFormat,
    export_error: Option<String>,
    /// Why the last run ended before it had checked every game.
    failure: Option<String>,
    // Verification manager
    verification_manager: Arc<VerificationManager>,
}

#[derive(Clone, Debug)]
pub struct VerificationResult {
    pub game_name: String,
    pub description: String,
    pub status: VerifyStatus,
    pub missing_files: Vec<String>,
    pub incorrect_files: Vec<String>,
    pub extra_files: Vec<String>,
    pub chd_status: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VerifyStatus {
    Passed,
    Failed,
    Warning,
    NotFound,
}

impl VerifyStatus {
    pub fn to_verification_status(&self) -> VerificationStatus {
        match self {
            VerifyStatus::Passed => VerificationStatus::Verified,
            VerifyStatus::Failed => VerificationStatus::Failed,
            VerifyStatus::Warning => VerificationStatus::Warning,
            VerifyStatus::NotFound => VerificationStatus::NotFound,
        }
    }
}

#[derive(Default)]
pub struct VerificationStats {
    pub total_verified: usize,
    pub passed: usize,
    pub failed: usize,
    pub warnings: usize,
    pub missing: usize,
    pub incorrect: usize,
    pub missing_chd: usize,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum ExportFormat {
    #[default]
    Text,
    CSV,
    HTML,
}

enum VerifyMessage {
    Progress(f32, String),
    Result(VerificationResult),
    BatchResults(Vec<VerificationResult>),
    Complete,
    Error(String),
}

enum VerifyMode {
    AllStreaming,
    SubsetParallel,
    SingleGame(String),
}

impl Default for RomVerifyDialog {
    fn default() -> Self {
        Self {
            is_verifying: false,
            verification_results: Vec::new(),
            current_progress: 0.0,
            current_game: String::new(),
            total_games: 0,
            verified_games: 0,
            receiver: None,
            filter_text: String::new(),
            show_only_issues: true,
            should_stop: false,
            is_paused: false,
            control: None,
            show_warning: true,
            estimated_time: None,
            start_time: None,
            window_open: false,
            stats: VerificationStats::default(),
            export_format: ExportFormat::default(),
            export_error: None,
            failure: None,
            verification_manager: Arc::new(VerificationManager::new()),
        }
    }
}

impl RomVerifyDialog {
    // New method to open the window
    pub fn open(&mut self) {
        self.window_open = true;
    }

    // Close the window
    pub fn close(&mut self) {
        self.window_open = false;
    }

    // New method to check if window is open
    pub fn is_open(&self) -> bool {
        self.window_open
    }

    /// Get reference to verification manager
    pub fn verification_manager(&self) -> Arc<VerificationManager> {
        self.verification_manager.clone()
    }

    // Modified show method for standalone window
    pub fn show_window(&mut self, ctx: &egui::Context, config: &AppConfig, games: &[Game]) {
        // Check if we should show warning first
        if self.show_warning && !self.is_verifying && games.len() > 100 {
            let mut should_close = false;
            egui::Window::new("⚠️ ROM Verification Warning")
                .open(&mut self.window_open)
                .default_size([500.0, 200.0])
                .resizable(false)
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.colored_label(egui::Color32::YELLOW, "⚠️ Time Warning");
                        ui.add_space(10.0);
                        ui.label(format!("ROM verification for {} games may take a long time (10-30 minutes for large collections).", games.len()));
                        ui.label("The process can be paused or stopped at any time.");
                        ui.add_space(20.0);
                        ui.horizontal(|ui| {
                            if ui.button("I understand, proceed").clicked() {
                                self.show_warning = false;
                            }
                            if ui.button("Cancel").clicked() {
                                should_close = true;
                            }
                        });
                    });
                });
            if should_close {
                self.window_open = false;
            }
            return;
        }

        // Create a separate window that's not modal
        let mut window_open = self.window_open;
        egui::Window::new("🔍 ROM Verification - CLRMamePro Lite")
            .open(&mut window_open)
            .default_size([900.0, 600.0])
            .min_size([700.0, 450.0])
            .max_size([1200.0, 900.0])
            .resizable(true)
            .collapsible(false)
            .drag_to_scroll(false)
            .show(ctx, |ui| {
                self.show_content(ui, config, games);
            });
        self.window_open &= window_open;

        if self.is_verifying {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    // Extract the content into a separate method
    fn show_content(&mut self, ui: &mut egui::Ui, config: &AppConfig, games: &[Game]) {
        self.process_pending_messages();

        // Header with close button
        ui.horizontal(|ui| {
            ui.heading("🔍 ROM Verification - CLRMamePro Lite");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("×").clicked() {
                    self.window_open = false;
                }
            });
        });

        ui.separator();

        // Enhanced stats display
        self.show_stats_panel(ui);

        ui.separator();

        // Control buttons in a more compact layout
        ui.vertical(|ui| {
            // First row: Main action buttons
            ui.horizontal_wrapped(|ui| {
                if !self.is_verifying {
                    if ui.button("🔍 Verify All ROMs").clicked() {
                        self.start_verification(config, games, None);
                    }

                    if ui.button("Verify Available Only").clicked() {
                        let available_games: Vec<VerifyEntry> = games
                            .iter()
                            .filter(|g| matches!(g.status, RomStatus::Available))
                            .map(VerifyEntry::from)
                            .collect();
                        self.start_verification_entries(
                            config,
                            available_games,
                            VerifyMode::SubsetParallel,
                        );
                    }

                    if ui.button("Clear Results").clicked() {
                        self.verification_results.clear();
                        self.verified_games = 0;
                        self.stats = VerificationStats::default();
                        self.export_error = None;
                        self.failure = None;
                        self.should_stop = false;
                        self.verification_manager.clear_results();
                    }
                } else {
                    ui.add_enabled(false, egui::Button::new("⏳ Verifying..."));
                }
            });

            // Second row: Options and bulk actions
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.show_only_issues, "Show only issues");
                ui.add_space(10.0);
                ui.label(format!("Total: {}", games.len()));

                // Bulk actions
                if !self.verification_results.is_empty() {
                    ui.add_space(20.0);
                    ui.separator();
                    ui.add_space(10.0);

                    if ui.button("🌐 Find Missing ROMs (No-Intro)").clicked() {
                        self.open_no_intro_search();
                    }

                    ui.add_space(10.0);

                    ui.label("Export:");
                    ui.radio_value(&mut self.export_format, ExportFormat::Text, "Text");
                    ui.radio_value(&mut self.export_format, ExportFormat::CSV, "CSV");
                    ui.radio_value(&mut self.export_format, ExportFormat::HTML, "HTML");

                    if ui.button("📄 Export Report").clicked() {
                        self.export_results();
                    }
                }
            });

            if let Some(err) = &self.export_error {
                ui.colored_label(egui::Color32::RED, format!("⚠ {err}"));
            }
            if self.failure.is_some() || (self.should_stop && !self.is_verifying) {
                ui.colored_label(egui::Color32::RED, format!("⚠ {}", self.outcome()));
            }
        });

        ui.separator();

        // Enhanced progress bar and controls
        if self.is_verifying {
            self.show_progress_panel(ui);
            ui.separator();
        }

        // Filter controls
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter_text)
                    .desired_width(ui.available_width() - 120.0),
            );
            if ui.button("Clear").clicked() {
                self.filter_text.clear();
            }
        });

        ui.separator();

        // Results display with color coding
        self.show_results_panel(ui);
    }

    fn show_stats_panel(&self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.heading("📊 Verification Statistics");

            if self.verification_results.is_empty() {
                ui.label("No verification results yet. Click 'Verify All ROMs' to start.");
                return;
            }

            ui.horizontal_wrapped(|ui| {
                // Main stats
                ui.vertical(|ui| {
                    ui.colored_label(
                        egui::Color32::GREEN,
                        format!("✅ Verified: {}", self.stats.passed),
                    );
                    ui.colored_label(
                        egui::Color32::RED,
                        format!("❌ Failed: {}", self.stats.failed),
                    );
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        format!("⚠️ Warnings: {}", self.stats.warnings),
                    );
                });

                ui.add_space(20.0);

                // Detailed stats
                ui.vertical(|ui| {
                    ui.label(format!("📁 Missing Files: {}", self.stats.missing));
                    ui.label(format!("🔧 Incorrect Files: {}", self.stats.incorrect));
                    ui.label(format!("💿 Missing CHD: {}", self.stats.missing_chd));
                });

                ui.add_space(20.0);

                // Progress stats
                ui.vertical(|ui| {
                    let progress_percent =
                        self.verified_games.saturating_mul(100) / self.total_games.max(1);
                    ui.label(format!(
                        "📈 Progress: {} / {} ({}%)",
                        self.verified_games, self.total_games, progress_percent
                    ));

                    if let Some(eta) = &self.estimated_time {
                        ui.label(format!("⏱️ ETA: {}", eta));
                    }
                });
            });
        });
    }

    fn show_progress_panel(&mut self, ui: &mut egui::Ui) {
        ui.group(|ui| {
            ui.heading("⏳ Verification Progress");

            // Enhanced progress bar with stats
            ui.horizontal(|ui| {
                ui.add(
                    egui::ProgressBar::new(self.current_progress)
                        .show_percentage()
                        .animate(true)
                        .desired_width(ui.available_width() - 200.0),
                );

                if let Some(estimated) = &self.estimated_time {
                    ui.label(format!("ETA: {}", estimated));
                }
            });

            // Current status
            ui.horizontal(|ui| {
                ui.label(format!("Current: {}", self.current_game));
                ui.add_space(10.0);
                ui.label(format!(
                    "Progress: {} / {}",
                    self.verified_games, self.total_games
                ));
            });

            // Live stats during verification
            if !self.verification_results.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        egui::Color32::GREEN,
                        format!("✅ {} passed", self.stats.passed),
                    );
                    ui.colored_label(
                        egui::Color32::RED,
                        format!("❌ {} failed", self.stats.failed),
                    );
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        format!("⚠️ {} warnings", self.stats.warnings),
                    );
                });
            }

            // Control buttons
            ui.horizontal_wrapped(|ui| {
                if self.is_paused {
                    if ui
                        .add(egui::Button::new("▶ Resume").fill(egui::Color32::GREEN))
                        .clicked()
                    {
                        if let Some(control) = &self.control {
                            control.set_paused(false);
                        }
                        self.is_paused = false;
                    }
                } else if ui
                    .add(egui::Button::new("⏸ Pause").fill(egui::Color32::YELLOW))
                    .clicked()
                {
                    if let Some(control) = &self.control {
                        control.set_paused(true);
                    }
                    self.is_paused = true;
                }

                if ui
                    .add(egui::Button::new("⏹ Stop").fill(egui::Color32::RED))
                    .clicked()
                {
                    self.stop_verification();
                }

                // Show pause status
                if self.is_paused {
                    ui.colored_label(egui::Color32::YELLOW, "⏸ PAUSED");
                }
            });
        });
    }

    fn matches_result_filter(&self, result: &VerificationResult) -> bool {
        let matches_filter = self.filter_text.is_empty()
            || result
                .game_name
                .to_lowercase()
                .contains(&self.filter_text.to_lowercase())
            || result
                .description
                .to_lowercase()
                .contains(&self.filter_text.to_lowercase());

        let matches_show_only = !self.show_only_issues || result.status != VerifyStatus::Passed;

        matches_filter && matches_show_only
    }

    fn show_results_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("📋 Verification Results");

        egui::ScrollArea::vertical()
            .max_height(300.0)
            .show(ui, |ui| {
                let filtered_results: Vec<_> = self
                    .verification_results
                    .iter()
                    .filter(|result| self.matches_result_filter(result))
                    .collect();

                if filtered_results.is_empty() {
                    if self.verification_results.is_empty() {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                "No verification results yet. Click 'Verify All ROMs' to start.",
                            );
                        });
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label("No results match the current filter.");
                        });
                    }
                } else {
                    for result in filtered_results {
                        self.render_result_item(ui, result);
                    }
                }
            });
    }

    fn render_result_item(&self, ui: &mut egui::Ui, result: &VerificationResult) {
        let (bg_color, _border_color) = match result.status {
            VerifyStatus::Passed => (
                egui::Color32::from_rgba_unmultiplied(0, 100, 0, 30),
                egui::Color32::GREEN,
            ),
            VerifyStatus::Failed => (
                egui::Color32::from_rgba_unmultiplied(100, 0, 0, 30),
                egui::Color32::RED,
            ),
            VerifyStatus::Warning => (
                egui::Color32::from_rgba_unmultiplied(100, 100, 0, 30),
                egui::Color32::YELLOW,
            ),
            VerifyStatus::NotFound => (
                egui::Color32::from_rgba_unmultiplied(50, 50, 50, 30),
                egui::Color32::GRAY,
            ),
        };

        // Use a frame instead of group for better control over background
        egui::Frame::NONE
            .fill(bg_color)
            .corner_radius(4.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let status_icon = match result.status {
                        VerifyStatus::Passed => "✅",
                        VerifyStatus::Failed => "❌",
                        VerifyStatus::Warning => "⚠️",
                        VerifyStatus::NotFound => "❓",
                    };

                    ui.label(status_icon);
                    ui.label(format!("{} - {}", result.game_name, result.description));
                });

                if !result.missing_files.is_empty() {
                    ui.colored_label(egui::Color32::RED, "Missing files:");
                    for file in &result.missing_files {
                        ui.label(format!("  • {}", file));
                    }
                }

                if !result.incorrect_files.is_empty() {
                    ui.colored_label(egui::Color32::YELLOW, "Incorrect files:");
                    for file in &result.incorrect_files {
                        ui.label(format!("  • {}", file));
                    }
                }

                if !result.extra_files.is_empty() {
                    ui.colored_label(egui::Color32::BLUE, "Extra files:");
                    for file in &result.extra_files {
                        ui.label(format!("  • {}", file));
                    }
                }

                if let Some(chd_status) = &result.chd_status {
                    ui.colored_label(egui::Color32::YELLOW, format!("CHD Status: {}", chd_status));
                }
            });
    }

    fn update_stats(&mut self) {
        self.stats = self.verification_manager.get_stats();
    }

    fn open_no_intro_search(&self) {
        // Open No-Intro website in default browser
        let url = "https://datomatic.no-intro.org/";
        if let Err(e) = webbrowser::open(url) {
            log::warn!("Failed to open browser: {}", e);
        }
    }

    fn start_verification(
        &mut self,
        config: &AppConfig,
        games: &[Game],
        specific_game: Option<&str>,
    ) {
        if let Some(game_name) = specific_game {
            let entries: Vec<VerifyEntry> = games
                .iter()
                .filter(|g| g.name == game_name)
                .map(VerifyEntry::from)
                .collect();
            self.start_verification_entries(
                config,
                entries,
                VerifyMode::SingleGame(game_name.to_string()),
            );
        } else {
            let entries: Vec<VerifyEntry> = games.iter().map(VerifyEntry::from).collect();
            self.start_verification_entries(config, entries, VerifyMode::AllStreaming);
        }
    }

    fn start_verification_entries(
        &mut self,
        config: &AppConfig,
        entries: Vec<VerifyEntry>,
        mode: VerifyMode,
    ) {
        let Some(mame) = config.mame_executables.get(config.selected_mame_index) else {
            return;
        };

        // Ensure any prior verification run is stopped cleanly before replacing state.
        if let Some(prev_control) = self.control.take() {
            prev_control.request_stop();
        }

        self.is_verifying = true;
        self.should_stop = false;
        self.failure = None;
        self.is_paused = false;
        if matches!(mode, VerifyMode::AllStreaming) {
            self.verification_results.clear();
            self.verification_manager.clear_results();
            self.stats = VerificationStats::default();
        } else {
            self.stats = self.verification_manager.get_stats();
        }
        self.current_progress = 0.0;
        self.current_game.clear();
        self.estimated_time = None;
        self.total_games = match &mode {
            VerifyMode::SingleGame(_) => 1,
            _ => entries.len(),
        };
        self.verified_games = 0;
        self.start_time = Some(std::time::Instant::now());

        let (tx, rx) = mpsc::channel();
        let control = VerifyControl::new();

        self.receiver = Some(rx);
        self.control = Some(control.clone());

        let checker = Arc::new(Checker::new(&mame.path, config));
        let verification_manager = self.verification_manager.clone();

        thread::spawn(move || {
            Self::run_verification_worker(
                checker,
                entries,
                mode,
                control,
                verification_manager,
                tx,
            );
        });
    }

    fn run_verification_worker(
        checker: Arc<Checker>,
        entries: Vec<VerifyEntry>,
        mode: VerifyMode,
        control: Arc<VerifyControl>,
        verification_manager: Arc<VerificationManager>,
        tx: mpsc::Sender<VerifyMessage>,
    ) {
        match mode {
            VerifyMode::SingleGame(target_name) => {
                let game = entries.into_iter().find(|e| e.name == target_name);
                let game = game.unwrap_or_else(|| VerifyEntry {
                    description: target_name.clone(),
                    name: target_name,
                    chd_name: None,
                });
                if !control.wait_if_paused_or_stopped() {
                    let result = Self::verify_single_game_with_control(&checker, &game, &control);
                    if !control.is_stopped() {
                        verification_manager.update_result(game.name.clone(), result.clone());
                        let _ = tx.send(VerifyMessage::Result(result));
                        let _ = tx.send(VerifyMessage::Progress(1.0, game.name));
                    }
                }
            }
            VerifyMode::AllStreaming => {
                if entries.is_empty() {
                    let _ = tx.send(VerifyMessage::Complete);
                    return;
                }
                // One run checks every set, except games with their own folders.
                let total = entries.len();
                let (own, shared): (Vec<_>, Vec<_>) = entries
                    .into_iter()
                    .partition(|game| total == 1 || checker.needs_own_run(&game.name));
                if !shared.is_empty()
                    && let Err(why) = Self::verify_all_streaming(
                        &checker,
                        &shared,
                        total,
                        &control,
                        &verification_manager,
                        &tx,
                    )
                {
                    let _ = tx.send(VerifyMessage::Error(why));
                    return;
                }
                for (i, game) in own.iter().enumerate() {
                    if control.wait_if_paused_or_stopped() {
                        break;
                    }
                    let result = Self::verify_single_game_with_control(&checker, game, &control);
                    if control.is_stopped() {
                        break;
                    }
                    verification_manager.update_result(game.name.clone(), result.clone());
                    let _ = tx.send(VerifyMessage::Result(result));
                    let progress = (shared.len() + i + 1) as f32 / total as f32;
                    let _ = tx.send(VerifyMessage::Progress(progress, game.name.clone()));
                }
            }
            VerifyMode::SubsetParallel => {
                if entries.is_empty() {
                    let _ = tx.send(VerifyMessage::Complete);
                    return;
                }
                let worker_count = thread::available_parallelism()
                    .map_or(4, |n| n.get())
                    .clamp(2, 8)
                    .min(entries.len());
                let total = entries.len();
                let entries = Arc::new(entries);
                let next_idx = Arc::new(AtomicUsize::new(0));
                let completed = Arc::new(AtomicUsize::new(0));

                let mut handles = Vec::with_capacity(worker_count);
                for _ in 0..worker_count {
                    let checker = Arc::clone(&checker);
                    let entries = Arc::clone(&entries);
                    let next_idx = Arc::clone(&next_idx);
                    let completed = Arc::clone(&completed);
                    let control = Arc::clone(&control);
                    let verification_manager = Arc::clone(&verification_manager);
                    let tx = tx.clone();

                    handles.push(thread::spawn(move || {
                        loop {
                            if control.wait_if_paused_or_stopped() {
                                break;
                            }
                            let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                            let Some(game) = entries.get(idx) else {
                                break;
                            };

                            let result =
                                Self::verify_single_game_with_control(&checker, game, &control);
                            if control.is_stopped() {
                                break;
                            }

                            verification_manager.update_result(game.name.clone(), result.clone());
                            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                            let progress = done as f32 / total as f32;
                            let _ = tx.send(VerifyMessage::Result(result));
                            let _ = tx.send(VerifyMessage::Progress(progress, game.name.clone()));
                        }
                    }));
                }

                for handle in handles {
                    let _ = handle.join();
                }
            }
        }

        let _ = tx.send(VerifyMessage::Complete);
    }

    /// Checks `entries` in one run of the emulator. `total` counts the games
    /// checked after it too. An error tells why the run ended early.
    fn verify_all_streaming(
        checker: &Checker,
        entries: &[VerifyEntry],
        total: usize,
        control: &Arc<VerifyControl>,
        verification_manager: &Arc<VerificationManager>,
        tx: &mpsc::Sender<VerifyMessage>,
    ) -> Result<(), String> {
        let mut child = checker
            .command(None)
            .spawn()
            .map_err(|e| format!("Failed to launch MAME for streaming verification: {e}"))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child_handle = control.register_child(child);

        let (line_tx, line_rx) = mpsc::channel::<(bool, String)>();
        let stdout_handle = stdout.map(|out| {
            let line_tx = line_tx.clone();
            thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    if line_tx.send((false, line)).is_err() {
                        break;
                    }
                }
            })
        });
        let stderr_handle = stderr.map(|err| {
            let line_tx = line_tx.clone();
            thread::spawn(move || {
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(Result::ok) {
                    if line_tx.send((true, line)).is_err() {
                        break;
                    }
                }
            })
        });
        drop(line_tx);

        let catalog_map: HashMap<&str, &VerifyEntry> = entries
            .iter()
            .map(|game| (game.name.as_str(), game))
            .collect();

        let mut pending_lines: HashMap<String, Vec<String>> = HashMap::new();
        let mut seen_sets: HashSet<String> = HashSet::new();
        let mut pending_manager_batch: Vec<(String, VerificationResult)> = Vec::new();
        let mut pending_ui_batch: Vec<VerificationResult> = Vec::new();
        let mut stderr_tail: Vec<String> = Vec::new();
        let mut total_mame_sets_seen = 0usize;
        let mut saw_romsets_summary = false;

        let flush_batches = |manager_batch: &mut Vec<(String, VerificationResult)>,
                             ui_batch: &mut Vec<VerificationResult>| {
            if !manager_batch.is_empty() {
                verification_manager.update_results_batch(std::mem::take(manager_batch));
            }
            if !ui_batch.is_empty() {
                let _ = tx.send(VerifyMessage::BatchResults(std::mem::take(ui_batch)));
            }
        };

        loop {
            if control.wait_if_paused_or_stopped() {
                break;
            }

            match line_rx.recv_timeout(Duration::from_millis(50)) {
                Ok((is_stderr, raw_line)) => {
                    let trimmed = raw_line.trim();
                    if is_stderr && !trimmed.is_empty() {
                        if stderr_tail.len() >= 32 {
                            stderr_tail.remove(0);
                        }
                        stderr_tail.push(trimmed.to_string());
                    }

                    if let Some(result) = parse_rmame_check(trimmed, |set| {
                        catalog_map.get(set).map(|game| game.description.as_str())
                    }) {
                        total_mame_sets_seen += 1;
                        let set_name = result.game_name.clone();
                        if catalog_map.contains_key(set_name.as_str())
                            && seen_sets.insert(set_name.clone())
                        {
                            pending_manager_batch.push((set_name.clone(), result.clone()));
                            pending_ui_batch.push(result);
                            if pending_ui_batch.len() >= 64 {
                                flush_batches(&mut pending_manager_batch, &mut pending_ui_batch);
                                let progress = seen_sets.len() as f32 / total as f32;
                                let _ = tx.send(VerifyMessage::Progress(progress, set_name));
                            }
                        }
                    } else if let Some((set_name, summary_exit)) =
                        parse_romset_summary_line(trimmed)
                    {
                        total_mame_sets_seen += 1;
                        let mut set_lines = pending_lines.remove(&set_name).unwrap_or_default();
                        set_lines.push(trimmed.to_string());

                        if let Some(&game) = catalog_map.get(set_name.as_str())
                            && seen_sets.insert(set_name.clone())
                        {
                            let combined = set_lines.join("\n");
                            let result =
                                parse_verification_output(game, &combined, "", summary_exit);
                            pending_manager_batch.push((set_name.clone(), result.clone()));
                            pending_ui_batch.push(result);

                            if pending_ui_batch.len() >= 64 {
                                flush_batches(&mut pending_manager_batch, &mut pending_ui_batch);
                                let progress = seen_sets.len() as f32 / total as f32;
                                let _ = tx.send(VerifyMessage::Progress(progress, set_name));
                            }
                        }
                    } else if trimmed.to_lowercase().contains("romsets found") {
                        saw_romsets_summary = true;
                    } else if let Some((prefix, _)) = trimmed.split_once(':') {
                        let set_name = prefix.trim();
                        if !set_name.is_empty()
                            && !set_name.contains(char::is_whitespace)
                            && catalog_map.contains_key(set_name)
                        {
                            pending_lines
                                .entry(set_name.to_string())
                                .or_default()
                                .push(trimmed.to_string());
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        let exit_code = control.unregister_and_wait(&child_handle);
        if control.is_stopped() {
            drop(line_rx);
            return Ok(());
        }
        if let Some(h) = stdout_handle {
            let _ = h.join();
        }
        if let Some(h) = stderr_handle {
            let _ = h.join();
        }
        flush_batches(&mut pending_manager_batch, &mut pending_ui_batch);

        // Both emulators also fail when a set is bad, so the exit code alone
        // doesn't tell whether they got to the end. MAME's last line does, and
        // rmame has a line for every set.
        let finished = saw_romsets_summary
            || exit_code == Some(0)
            || entries.iter().all(|game| seen_sets.contains(&game.name));
        if !finished {
            let mut why = match total_mame_sets_seen {
                0 => "nothing could be checked".to_string(),
                _ => format!("{} of {total} sets checked", seen_sets.len()),
            };
            if !stderr_tail.is_empty() {
                why += &format!(" ({})", stderr_tail.join(" | "));
            }
            return Err(why);
        }

        // Any catalog game absent from MAME's streaming output is NotFound.
        let mut missing_manager_batch = Vec::new();
        let mut missing_ui_batch = Vec::new();
        for game in entries {
            if !seen_sets.contains(&game.name) {
                let result = VerificationResult {
                    game_name: game.name.clone(),
                    description: game.description.clone(),
                    status: VerifyStatus::NotFound,
                    missing_files: Vec::new(),
                    incorrect_files: Vec::new(),
                    extra_files: Vec::new(),
                    chd_status: None,
                };
                missing_manager_batch.push((game.name.clone(), result.clone()));
                missing_ui_batch.push(result);
            }
        }
        flush_batches(&mut missing_manager_batch, &mut missing_ui_batch);
        let progress = entries.len() as f32 / total as f32;
        let _ = tx.send(VerifyMessage::Progress(progress, "Complete".to_string()));
        Ok(())
    }

    fn verify_single_game_with_control(
        checker: &Checker,
        game: &VerifyEntry,
        control: &VerifyControl,
    ) -> VerificationResult {
        let mut child = match checker.command(Some(&game.name)).spawn() {
            Ok(child) => child,
            Err(e) => {
                return VerificationResult {
                    game_name: game.name.clone(),
                    description: game.description.clone(),
                    status: VerifyStatus::Failed,
                    missing_files: vec![format!("Error running verification: {e}")],
                    incorrect_files: vec![],
                    extra_files: vec![],
                    chd_status: None,
                };
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child_handle = control.register_child(child);

        let (done_tx, done_rx) = mpsc::channel::<(bool, String)>();
        let stdout_thread = stdout.map(|out| {
            let done_tx = done_tx.clone();
            thread::spawn(move || {
                let mut buf = String::new();
                let mut reader = BufReader::new(out);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line) {
                    if n == 0 {
                        break;
                    }
                    buf.push_str(&line);
                    line.clear();
                }
                let _ = done_tx.send((false, buf));
            })
        });
        let stderr_thread = stderr.map(|err| {
            let done_tx = done_tx.clone();
            thread::spawn(move || {
                let mut buf = String::new();
                let mut reader = BufReader::new(err);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line) {
                    if n == 0 {
                        break;
                    }
                    buf.push_str(&line);
                    line.clear();
                }
                let _ = done_tx.send((true, buf));
            })
        });
        drop(done_tx);

        let mut stdout_str = String::new();
        let mut stderr_str = String::new();
        loop {
            if control.is_stopped() {
                drop(done_rx);
                let exit_code = control.unregister_and_wait(&child_handle);
                return parse_verification_output(game, &stdout_str, &stderr_str, exit_code);
            }
            match done_rx.recv_timeout(Duration::from_millis(20)) {
                Ok((is_stderr, buf)) => {
                    if is_stderr {
                        stderr_str = buf;
                    } else {
                        stdout_str = buf;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        if let Some(h) = stdout_thread {
            let _ = h.join();
        }
        if let Some(h) = stderr_thread {
            let _ = h.join();
        }
        let exit_code = control.unregister_and_wait(&child_handle);

        stdout_str
            .lines()
            .find_map(|line| parse_rmame_check(line, |_| Some(&game.description)))
            .unwrap_or_else(|| parse_verification_output(game, &stdout_str, &stderr_str, exit_code))
    }

    pub fn export_error(&self) -> Option<&str> {
        self.export_error.as_deref()
    }

    pub fn set_export_format(&mut self, format: ExportFormat) {
        self.export_format = format;
    }

    pub fn write_report_to_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        let content = match self.export_format {
            ExportFormat::Text => self.generate_text_report(),
            ExportFormat::CSV => self.generate_csv_report(),
            ExportFormat::HTML => self.generate_html_report(),
        };

        if let Err(e) = fs::write(path, content) {
            let msg = format!("Failed to save report to {}: {e}", path.display());
            log::warn!("{msg}");
            self.export_error = Some(msg.clone());
            return Err(msg);
        }

        self.export_error = None;
        Ok(())
    }

    fn export_results(&mut self) {
        let file_extension = match self.export_format {
            ExportFormat::Text => "txt",
            ExportFormat::CSV => "csv",
            ExportFormat::HTML => "html",
        };

        let file_name = format!("rom_verification_report.{}", file_extension);

        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(&file_name)
            .add_filter("Report files", &[file_extension])
            .save_file()
        {
            let _ = self.write_report_to_path(&path);
        }
    }

    pub fn generate_text_report(&self) -> String {
        let mut content = String::new();
        content.push_str("ROM Verification Report - CLRMamePro Lite\n");
        content.push_str("==========================================\n\n");

        content.push_str("Summary:\n");
        content.push_str(&format!("Total verified: {}\n", self.stats.total_verified));
        content.push_str(&format!("Passed: {}\n", self.stats.passed));
        content.push_str(&format!("Failed: {}\n", self.stats.failed));
        content.push_str(&format!("Warnings: {}\n", self.stats.warnings));
        content.push_str(&format!("Missing files: {}\n", self.stats.missing));
        content.push_str(&format!("Incorrect files: {}\n", self.stats.incorrect));
        content.push_str(&format!("Missing CHD: {}\n\n", self.stats.missing_chd));

        for result in &self.verification_results {
            content.push_str(&format!(
                "Game: {} ({})\n",
                result.game_name, result.description
            ));
            content.push_str(&format!("Status: {:?}\n", result.status));

            if !result.missing_files.is_empty() {
                content.push_str("Missing files:\n");
                for file in &result.missing_files {
                    content.push_str(&format!("  - {}\n", file));
                }
            }

            if !result.incorrect_files.is_empty() {
                content.push_str("Incorrect files:\n");
                for file in &result.incorrect_files {
                    content.push_str(&format!("  - {}\n", file));
                }
            }

            if let Some(chd) = &result.chd_status {
                content.push_str(&format!("CHD: {}\n", chd));
            }

            content.push('\n');
        }

        content
    }

    pub fn generate_csv_report(&self) -> String {
        let mut content = String::new();
        content.push_str(
            "Game Name,Description,Status,Missing Files,Incorrect Files,Extra Files,CHD Status\n",
        );

        for result in &self.verification_results {
            let missing_files = result.missing_files.join(";");
            let incorrect_files = result.incorrect_files.join(";");
            let extra_files = result.extra_files.join(";");
            let chd_status = result.chd_status.as_deref().unwrap_or("");
            let status_str = format!("{:?}", result.status);

            content.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                escape_csv_field(&result.game_name),
                escape_csv_field(&result.description),
                escape_csv_field(&status_str),
                escape_csv_field(&missing_files),
                escape_csv_field(&incorrect_files),
                escape_csv_field(&extra_files),
                escape_csv_field(chd_status),
            ));
        }

        content
    }

    pub fn generate_html_report(&self) -> String {
        let mut content = String::new();
        content.push_str(
            r#"<!DOCTYPE html>
<html>
<head>
    <meta charset="UTF-8">
    <title>ROM Verification Report - CLRMamePro Lite</title>
    <style>
        body { font-family: Arial, sans-serif; margin: 20px; }
        .header { background-color: #f0f0f0; padding: 20px; border-radius: 5px; }
        .stats { display: flex; gap: 20px; margin: 20px 0; }
        .stat { padding: 10px; border-radius: 5px; color: white; }
        .passed { background-color: #28a745; }
        .failed { background-color: #dc3545; }
        .warning { background-color: #ffc107; color: black; }
        .result { margin: 10px 0; padding: 10px; border-radius: 5px; border-left: 5px solid; }
        .result.passed { background-color: #d4edda; border-color: #28a745; }
        .result.failed { background-color: #f8d7da; border-color: #dc3545; }
        .result.warning { background-color: #fff3cd; border-color: #ffc107; }
        .result.notfound { background-color: #e2e3e5; border-color: #6c757d; }
    </style>
</head>
<body>
    <div class="header">
        <h1>🔍 ROM Verification Report - CLRMamePro Lite</h1>
        <p>Generated on: "#,
        );
        let now = time::OffsetDateTime::now_utc();
        content.push_str(&format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        ));
        content.push_str("</p></div>");

        content.push_str(&format!(
            r#"
    <div class="stats">
        <div class="stat passed">✅ Passed: {}</div>
        <div class="stat failed">❌ Failed: {}</div>
        <div class="stat warning">⚠️ Warnings: {}</div>
    </div>
    <div class="stats">
        <div class="stat failed">📁 Missing Files: {}</div>
        <div class="stat warning">🔧 Incorrect Files: {}</div>
        <div class="stat warning">💿 Missing CHD: {}</div>
    </div>"#,
            self.stats.passed,
            self.stats.failed,
            self.stats.warnings,
            self.stats.missing,
            self.stats.incorrect,
            self.stats.missing_chd
        ));

        content.push_str("<h2>Detailed Results</h2>");

        for result in &self.verification_results {
            let status_class = match result.status {
                VerifyStatus::Passed => "passed",
                VerifyStatus::Failed => "failed",
                VerifyStatus::Warning => "warning",
                VerifyStatus::NotFound => "notfound",
            };

            content.push_str(&format!(
                r#"<div class="result {}">
                <h3>{} - {}</h3>
                <p><strong>Status:</strong> {:?}</p>"#,
                status_class,
                escape_html(&result.game_name),
                escape_html(&result.description),
                result.status
            ));

            if !result.missing_files.is_empty() {
                content.push_str("<p><strong>Missing files:</strong></p><ul>");
                for file in &result.missing_files {
                    content.push_str(&format!("<li>{}</li>", escape_html(file)));
                }
                content.push_str("</ul>");
            }

            if !result.incorrect_files.is_empty() {
                content.push_str("<p><strong>Incorrect files:</strong></p><ul>");
                for file in &result.incorrect_files {
                    content.push_str(&format!("<li>{}</li>", escape_html(file)));
                }
                content.push_str("</ul>");
            }

            if !result.extra_files.is_empty() {
                content.push_str("<p><strong>Extra files:</strong></p><ul>");
                for file in &result.extra_files {
                    content.push_str(&format!("<li>{}</li>", escape_html(file)));
                }
                content.push_str("</ul>");
            }

            if let Some(chd) = &result.chd_status {
                content.push_str(&format!(
                    "<p><strong>CHD Status:</strong> {}</p>",
                    escape_html(chd)
                ));
            }

            content.push_str("</div>");
        }

        content.push_str("</body></html>");
        content
    }

    // --- Public API for the redesign shell (inline page, no window) ---

    pub fn is_verifying(&self) -> bool {
        self.is_verifying
    }

    pub fn is_paused(&self) -> bool {
        self.is_paused
    }

    pub fn start_verification_all(&mut self, config: &AppConfig, games: &[Game]) {
        self.show_warning = false;
        self.start_verification(config, games, None);
    }

    pub fn start_verification_game(&mut self, config: &AppConfig, game: &Game) {
        self.show_warning = false;
        self.start_verification(config, std::slice::from_ref(game), Some(&game.name));
    }

    pub fn stop_verification(&mut self) {
        self.should_stop = true;
        if let Some(control) = &self.control {
            control.request_stop();
        }
        self.is_verifying = false;
        self.is_paused = false;
    }

    /// How the last run ended.
    fn outcome(&self) -> String {
        if let Some(why) = &self.failure {
            format!("Ended early, {why}")
        } else if self.should_stop {
            format!(
                "Stopped, {} of {} checked",
                self.verified_games, self.total_games
            )
        } else if self.verification_results.is_empty() {
            "Idle — press Start to verify all sets".to_string()
        } else {
            "Complete".to_string()
        }
    }

    pub fn toggle_pause(&mut self) {
        self.is_paused = !self.is_paused;
        if let Some(control) = &self.control {
            control.set_paused(self.is_paused);
        }
    }

    pub fn show_redesign_panel(&mut self, ui: &mut egui::Ui) {
        self.process_pending_messages();
        if self.is_verifying {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        use crate::ui::redesign::tokens::RedesignTokens;

        let status_text = if self.is_verifying {
            if self.is_paused {
                "Paused".to_string()
            } else {
                format!("Verifying {} …", self.current_game)
            }
        } else {
            self.outcome()
        };

        let eta_text = format!(
            "{} / {} · ETA {}",
            self.verified_games,
            self.total_games,
            self.estimated_time.as_deref().unwrap_or("—")
        );
        if ui.available_width() < 480.0 {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&status_text)
                        .size(13.0)
                        .color(RedesignTokens::TEXT_PRIMARY),
                )
                .truncate(),
            );
            ui.label(
                egui::RichText::new(&eta_text)
                    .size(12.0)
                    .color(RedesignTokens::TEXT_MUTED)
                    .family(egui::FontFamily::Monospace),
            );
        } else {
            ui.horizontal(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&status_text)
                            .size(13.0)
                            .color(RedesignTokens::TEXT_PRIMARY),
                    )
                    .truncate(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(&eta_text)
                            .size(12.0)
                            .color(RedesignTokens::TEXT_MUTED)
                            .family(egui::FontFamily::Monospace),
                    );
                });
            });
        }
        ui.add_space(8.0);
        ui.add(
            egui::ProgressBar::new(self.current_progress)
                .fill(RedesignTokens::ACCENT)
                .animate(self.is_verifying),
        );

        ui.add_space(12.0);
        let stat_column_count = if ui.available_width() < 480.0 { 2 } else { 4 };
        ui.columns(stat_column_count, |cols| {
            let stats = [
                (self.stats.passed, "PASSED", RedesignTokens::STATUS_OK),
                (self.stats.warnings, "WARNINGS", RedesignTokens::STATUS_WARN),
                (self.stats.failed, "MISSING", RedesignTokens::STATUS_MISSING),
                (
                    self.total_games.saturating_sub(self.verified_games),
                    "PENDING",
                    RedesignTokens::STATUS_NEUTRAL,
                ),
            ];
            for (i, (n, label, color)) in stats.into_iter().enumerate() {
                let col = i % stat_column_count;
                if i >= stat_column_count {
                    cols[col].add_space(10.0);
                }
                cols[col].vertical(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{n}"))
                            .font(fonts::bold(22.0))
                            .color(color),
                    );
                    ui.label(
                        egui::RichText::new(label)
                            .font(fonts::semibold(11.0))
                            .color(RedesignTokens::TEXT_FAINT),
                    );
                });
            }
        });

        ui.add_space(8.0);
        if ui.available_width() < 520.0 {
            ui.checkbox(&mut self.show_only_issues, "Show only issues");
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Export TXT").clicked() {
                    self.export_format = ExportFormat::Text;
                    self.export_results();
                }
                if ui.button("Export CSV").clicked() {
                    self.export_format = ExportFormat::CSV;
                    self.export_results();
                }
                if ui.button("Export HTML").clicked() {
                    self.export_format = ExportFormat::HTML;
                    self.export_results();
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.show_only_issues, "Show only issues");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Export HTML").clicked() {
                        self.export_format = ExportFormat::HTML;
                        self.export_results();
                    }
                    if ui.button("Export CSV").clicked() {
                        self.export_format = ExportFormat::CSV;
                        self.export_results();
                    }
                    if ui.button("Export TXT").clicked() {
                        self.export_format = ExportFormat::Text;
                        self.export_results();
                    }
                });
            });
        }

        if let Some(err) = &self.export_error {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!("⚠ {err}"))
                    .size(12.0)
                    .color(RedesignTokens::STATUS_MISSING),
            );
        }
    }

    pub fn show_redesign_results(&mut self, ui: &mut egui::Ui) {
        self.process_pending_messages();
        use crate::ui::redesign::tokens::RedesignTokens;
        use egui_extras::{Column, TableBuilder};

        let results: Vec<_> = self
            .verification_results
            .iter()
            .rev()
            .filter(|result| !self.show_only_issues || result.status != VerifyStatus::Passed)
            .collect();

        if results.is_empty() {
            ui.label(
                egui::RichText::new(if self.show_only_issues {
                    "No verification issues to show."
                } else {
                    "No verification results yet."
                })
                .size(13.0)
                .color(RedesignTokens::TEXT_FAINT),
            );
            return;
        }

        let presentation = |result: &VerificationResult| {
            let (color, label) = match result.status {
                VerifyStatus::Passed => (RedesignTokens::STATUS_OK, "Passed"),
                VerifyStatus::Warning => (RedesignTokens::STATUS_WARN, "Warning"),
                VerifyStatus::Failed => (RedesignTokens::STATUS_MISSING, "Failed"),
                VerifyStatus::NotFound => (RedesignTokens::STATUS_NEUTRAL, "Not found"),
            };
            let note = match result.status {
                VerifyStatus::Passed => "All CRCs match datfile".to_string(),
                VerifyStatus::Warning => {
                    if let Some(chd) = &result.chd_status {
                        chd.clone()
                    } else if !result.extra_files.is_empty() {
                        format!("{} extra file(s)", result.extra_files.len())
                    } else {
                        "No good dump / best available".to_string()
                    }
                }
                VerifyStatus::Failed => format!(
                    "{} missing · {} incorrect",
                    result.missing_files.len(),
                    result.incorrect_files.len()
                ),
                VerifyStatus::NotFound => "ROM set was not found".to_string(),
            };
            (color, label, note)
        };

        let available_height = ui.available_height();
        let body_height = if available_height.is_finite() {
            available_height.max(180.0)
        } else {
            // This renderer can live inside the page-level fallback scroll
            // area on short windows. Avoid propagating an infinite height
            // into the nested virtual table in that configuration.
            320.0
        };

        if ui.available_width() < 620.0 {
            TableBuilder::new(ui)
                .id_salt("redesign_verification_results_compact")
                .striped(false)
                .cell_layout(egui::Layout::top_down(egui::Align::LEFT))
                .column(Column::remainder().clip(true))
                .max_scroll_height(body_height)
                .auto_shrink([false, false])
                .body(|body| {
                    body.rows(70.0, results.len(), |mut row| {
                        let Some(result) = results.get(row.index()) else {
                            return;
                        };
                        let (color, label, note) = presentation(result);
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&result.description)
                                        .font(fonts::semibold(13.0))
                                        .color(RedesignTokens::TEXT_PRIMARY),
                                )
                                .truncate(),
                            );
                            ui.horizontal(|ui| {
                                let set_width = (ui.available_width() * 0.55).max(80.0);
                                ui.add_sized(
                                    [set_width, 18.0],
                                    egui::Label::new(
                                        egui::RichText::new(format!("{}.zip", result.game_name))
                                            .monospace()
                                            .size(12.0)
                                            .color(RedesignTokens::TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
                                let (dot_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 8.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot_rect.center(), 4.0, color);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(label)
                                            .font(fonts::semibold(12.0))
                                            .color(color),
                                    )
                                    .truncate(),
                                );
                            });
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(note)
                                        .size(12.0)
                                        .color(RedesignTokens::TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
        } else {
            TableBuilder::new(ui)
                .id_salt("redesign_verification_results")
                .striped(false)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::remainder().at_least(200.0).clip(true))
                .column(Column::initial(120.0).at_least(90.0).clip(true))
                .column(Column::initial(140.0).at_least(110.0).clip(true))
                .column(Column::remainder().at_least(150.0).clip(true))
                .max_scroll_height(body_height)
                .auto_shrink([false, false])
                .body(|body| {
                    body.rows(38.0, results.len(), |mut row| {
                        let Some(result) = results.get(row.index()) else {
                            return;
                        };
                        let (color, label, note) = presentation(result);
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&result.description)
                                        .font(fonts::semibold(13.0))
                                        .color(RedesignTokens::TEXT_PRIMARY),
                                )
                                .truncate(),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("{}.zip", result.game_name))
                                        .monospace()
                                        .size(12.0)
                                        .color(RedesignTokens::TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                let (dot_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 8.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot_rect.center(), 4.0, color);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(label)
                                            .font(fonts::semibold(12.0))
                                            .color(color),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(note)
                                        .size(12.0)
                                        .color(RedesignTokens::TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
        }
    }

    fn upsert_result(&mut self, result: VerificationResult) {
        if let Some(existing) = self
            .verification_results
            .iter_mut()
            .find(|existing| existing.game_name == result.game_name)
        {
            *existing = result;
        } else {
            self.verification_results.push(result);
        }
    }

    fn process_pending_messages(&mut self) {
        let Some(rx) = &self.receiver else {
            return;
        };

        let mut messages = Vec::new();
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

        let mut stats_dirty = false;
        let mut finished = false;
        for msg in messages {
            match msg {
                VerifyMessage::Progress(progress, game) => {
                    self.current_progress = progress;
                    self.current_game = game;

                    if let Some(start_time) = self.start_time
                        && self.verified_games > 0
                    {
                        let elapsed = start_time.elapsed();
                        let avg_time_per_game = elapsed.as_secs_f32() / self.verified_games as f32;
                        let remaining_games = self.total_games.saturating_sub(self.verified_games);
                        let estimated_remaining = avg_time_per_game * remaining_games as f32;

                        if estimated_remaining > 60.0 {
                            let minutes = (estimated_remaining / 60.0) as u32;
                            let seconds = (estimated_remaining % 60.0) as u32;
                            self.estimated_time = Some(format!("{}m {}s", minutes, seconds));
                        } else {
                            self.estimated_time = Some(format!("{:.0}s", estimated_remaining));
                        }
                    }
                }
                VerifyMessage::Result(result) => {
                    self.upsert_result(result);
                    self.verified_games = self.verified_games.saturating_add(1);
                    stats_dirty = true;
                }
                VerifyMessage::BatchResults(batch) => {
                    let batch_len = batch.len();
                    self.verification_results.extend(batch);
                    self.verified_games = self.verified_games.saturating_add(batch_len);
                    stats_dirty = true;
                }
                VerifyMessage::Complete => {
                    self.is_verifying = false;
                    self.is_paused = false;
                    finished = true;
                }
                VerifyMessage::Error(err) => {
                    log::error!("Verification error: {err}");
                    self.failure = Some(err);
                    self.is_verifying = false;
                    self.is_paused = false;
                    finished = true;
                }
            }
        }

        if disconnected && !finished {
            log::error!("Verification worker disconnected unexpectedly before completing");
            self.failure = Some("the check itself failed".to_string());
            self.is_verifying = false;
            self.is_paused = false;
            finished = true;
        }
        if stats_dirty {
            self.update_stats();
        }
        if finished {
            self.receiver = None;
            self.control = None;
        }
    }
}

/// One line of `rmame check --json`. MAME never prints a line like it.
fn parse_rmame_check<'a>(
    line: &str,
    describe: impl Fn(&str) -> Option<&'a str>,
) -> Option<VerificationResult> {
    let check: rmame_catalog::Check = serde_json::from_str(line.trim()).ok()?;
    let description = describe(&check.id).unwrap_or(&check.id);
    Some(VerificationResult {
        description: description.to_string(),
        status: match check {
            _ if check.ok => VerifyStatus::Passed,
            _ if check.absent => VerifyStatus::NotFound,
            _ => VerifyStatus::Failed,
        },
        missing_files: check.missing,
        incorrect_files: check.wrong,
        extra_files: vec![],
        chd_status: None,
        game_name: check.id,
    })
}

/// Reads what MAME reports about one set.
///
/// Only an explicit result for that very set, and a successful run, count as
/// passed. A warning never hides a missing or bad file.
fn parse_verification_output(
    game: &VerifyEntry,
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
) -> VerificationResult {
    let mut missing_files = Vec::new();
    let mut incorrect_files = Vec::new();
    let mut extra_files = Vec::new();
    let mut chd_status = None;
    let mut explicit_result = false;
    let mut failed = false;
    let mut warning = false;
    let mut not_found = false;

    for line in stdout.lines().chain(stderr.lines()).map(str::trim) {
        // MAME emits a per-set summary, optionally followed by its parent:
        // `romset pacman [puckman] is good`. A total containing "OK" is
        // not evidence that the requested set itself passed verification.
        if let Some(summary) = line.strip_prefix("romset ") {
            let mut fields = summary.split_whitespace();
            if fields.next().map(|name| name.trim_matches('"')) == Some(game.name.as_str()) {
                let mut outcome = fields.collect::<Vec<_>>();
                if outcome.first().is_some_and(|part| part.starts_with('[')) {
                    outcome.remove(0);
                }
                match outcome.join(" ").trim_end_matches('!') {
                    "is good" => explicit_result = true,
                    "is best available" => {
                        explicit_result = true;
                        warning = true;
                    }
                    "is bad" => {
                        explicit_result = true;
                        failed = true;
                    }
                    "not found" => {
                        explicit_result = true;
                        not_found = true;
                    }
                    _ => {}
                }
            }
            continue;
        }
        // This MAME doesn't know the game.
        if line
            .to_ascii_lowercase()
            .contains("no matching systems found")
        {
            not_found = true;
            continue;
        }

        // Audit records are prefixed by the set name. Restrict parsing to
        // this set, and handle optional/undumped media before NOT FOUND.
        let Some((set_name, record)) = line.split_once(':') else {
            continue;
        };
        if set_name.trim() != game.name {
            continue;
        }
        let record_upper = record.to_ascii_uppercase();
        if record_upper.contains("NO GOOD DUMP")
            || record_upper.contains("NEEDS REDUMP")
            || record_upper.contains("NOT FOUND BUT OPTIONAL")
        {
            warning = true;
        } else if record_upper.contains("NOT FOUND") {
            failed = true;
            if let Some(file) = extract_filename(line) {
                let expected_chd = game.chd_name.as_ref();
                if file.to_ascii_lowercase().ends_with(".chd")
                    || expected_chd.is_some_and(|name| file.eq_ignore_ascii_case(name))
                {
                    chd_status = Some(format!("CHD file not found: {file}"));
                } else {
                    missing_files.push(file);
                }
            }
        } else if record_upper.contains("INCORRECT")
            || record_upper.contains("BAD")
            || record_upper.contains("WRONG CHECKSUM")
        {
            failed = true;
            incorrect_files.extend(extract_filename(line));
        } else if record_upper.contains("FOUND") && record_upper.contains("EXTRA") {
            warning = true;
            extra_files.extend(extract_filename(line));
        }
    }

    // Errors must never be downgraded by a later best-available/NO DUMP
    // record. Missing whole sets have their own status, even when MAME
    // reports them using a nonzero exit code.
    let process_succeeded = exit_code == Some(0);
    let status = if failed {
        VerifyStatus::Failed
    } else if not_found {
        VerifyStatus::NotFound
    } else if !process_succeeded || !explicit_result {
        let reason = if process_succeeded {
            "MAME returned no explicit verification result for this set"
        } else {
            "MAME verification process exited unsuccessfully"
        };
        let details = format!("{}\n{}", stdout.trim(), stderr.trim());
        let details = details.trim();
        missing_files.push(if details.is_empty() {
            reason.to_string()
        } else {
            format!("{reason}: {details}")
        });
        VerifyStatus::Failed
    } else if warning {
        VerifyStatus::Warning
    } else {
        VerifyStatus::Passed
    };

    VerificationResult {
        game_name: game.name.clone(),
        description: game.description.clone(),
        status,
        missing_files,
        incorrect_files,
        extra_files,
        chd_status,
    }
}

fn parse_romset_summary_line(line: &str) -> Option<(String, Option<i32>)> {
    let trimmed = line.trim();
    let prefix = trimmed.get(..7)?;
    if !prefix.eq_ignore_ascii_case("romset ") {
        return None;
    }
    let rest = trimmed.get(7..)?.trim_start();
    let mut tokens = rest.split_whitespace();
    let raw_name = tokens.next()?;
    let name = raw_name.trim_matches('"').to_string();
    if name.is_empty() {
        return None;
    }
    let remainder = tokens.collect::<Vec<_>>().join(" ").to_lowercase();
    if remainder.contains("is good") || remainder.contains("is best available") {
        Some((name, Some(0)))
    } else if remainder.contains("is bad") || remainder.contains("not found") {
        Some((name, Some(2)))
    } else {
        None
    }
}

fn extract_filename(line: &str) -> Option<String> {
    let (_, record) = line.split_once(':')?;
    // MAME's audit format is `set : filename (length bytes) - reason`;
    // disk records omit the length. Preserve spaces within the filename.
    let record = record.trim();
    let name = record.split(" - ").next()?.split(" (").next()?.trim();
    (!name.is_empty()).then(|| name.trim_matches('"').to_string())
}

fn escape_csv_field(value: &str) -> String {
    let neutralized = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    format!("\"{}\"", neutralized.replace('"', "\"\""))
}

fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MameExecutable;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    fn sample_game(name: &str, desc: &str) -> Game {
        Game {
            name: name.to_string(),
            description: desc.to_string(),
            ..Default::default()
        }
    }

    fn entry(name: &str, desc: &str) -> VerifyEntry {
        VerifyEntry::from(&sample_game(name, desc))
    }

    #[cfg(unix)]
    fn write_mock_mame_script(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("mock_mame.sh");
        crate::testing::write_executable_script(&path, &format!("#!/bin/sh\n{body}\n"));
        path
    }

    fn wait_for_completion(dialog: &mut RomVerifyDialog, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < deadline {
            dialog.process_pending_messages();
            if !dialog.is_verifying() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn parse_verification_output_handles_lowercase_mame_0289_and_exit_codes() {
        let not_found = parse_verification_output(
            &entry("pacman", "Pac-Man"),
            "",
            "romset \"pacman\" not found!\n",
            Some(2),
        );
        assert_eq!(not_found.status, VerifyStatus::NotFound);

        let unknown = parse_verification_output(
            &entry("missing", "Missing"),
            "",
            "No matching systems found for 'missing'\n",
            Some(5),
        );
        assert_eq!(unknown.status, VerifyStatus::NotFound);

        let bad = parse_verification_output(
            &entry("puckman", "Puck Man"),
            "puckman     : pm1_prg1.6e (2048 bytes) - INCORRECT LENGTH: 1 bytes\n\
             puckman     : pm1_prg2.6k (2048 bytes) - NOT FOUND\n\
             romset puckman is bad\n",
            "1 romsets found, 0 were OK.\n",
            Some(2),
        );
        assert_eq!(bad.status, VerifyStatus::Failed);
        assert_eq!(bad.incorrect_files, vec!["pm1_prg1.6e"]);
        assert_eq!(bad.missing_files, vec!["pm1_prg2.6k"]);

        // NO GOOD DUMP KNOWN + is best available must NOT be Marked Failed
        let best_avail = parse_verification_output(
            &entry("alfaskop4101", "Alfaskop 4101"),
            "alfaskop4101: alfaskop4101.bin (2048 bytes) - NOT FOUND - NO GOOD DUMP KNOWN\n\
             romset alfaskop4101 is best available\n",
            "1 romsets found, 1 were OK.\n",
            Some(0),
        );
        assert_eq!(best_avail.status, VerifyStatus::Warning);
        assert!(best_avail.missing_files.is_empty());

        let good = parse_verification_output(
            &entry("pacman", "Pac-Man"),
            "romset pacman is good\n",
            "1 romsets found, 1 were OK.\n",
            Some(0),
        );
        assert_eq!(good.status, VerifyStatus::Passed);

        // Non-zero exit without explicit pass must NEVER return Passed
        let error_exit = parse_verification_output(
            &entry("pacman", "Pac-Man"),
            "",
            "Fatal error: unable to open config\n",
            Some(1),
        );
        assert_eq!(error_exit.status, VerifyStatus::Failed);

        let chd_missing = parse_verification_output(
            &entry("kinst", "Killer Instinct"),
            "kinst : kinst.chd - NOT FOUND\nromset kinst is bad\n",
            "",
            Some(2),
        );
        assert_eq!(chd_missing.status, VerifyStatus::Failed);
        assert!(chd_missing.chd_status.is_some());
    }

    #[test]
    fn rmame_check_lines_become_results() {
        let read = |line: &str| parse_rmame_check(line, |_| Some("Ketsui"));
        let good = read(r#"{"id":"ket","ok":true}"#).unwrap();
        assert_eq!(
            (good.status, good.description.as_str()),
            (VerifyStatus::Passed, "Ketsui")
        );
        let bad = read(r#"{"id":"ket","ok":false,"missing":["a"],"wrong":["b is damaged"]}"#);
        let bad = bad.unwrap();
        assert_eq!(bad.status, VerifyStatus::Failed);
        assert_eq!(
            (bad.missing_files, bad.incorrect_files),
            (vec!["a".into()], vec!["b is damaged".into()])
        );
        let gone = read(r#"{"id":"ket","ok":false,"absent":true,"missing":["a"]}"#).unwrap();
        assert_eq!(gone.status, VerifyStatus::NotFound);
        assert!(read("romset ket is good").is_none());
    }

    #[test]
    fn parse_romset_summary_line_handles_parent_brackets_and_quotes() {
        assert_eq!(
            parse_romset_summary_line("romset 1392apvs [1292apvs] is best available"),
            Some(("1392apvs".to_string(), Some(0)))
        );
        assert_eq!(
            parse_romset_summary_line("romset \"pacman\" not found!"),
            Some(("pacman".to_string(), Some(2)))
        );
        assert_eq!(
            parse_romset_summary_line("romset puckman is bad"),
            Some(("puckman".to_string(), Some(2)))
        );
        assert_eq!(
            parse_romset_summary_line("202 romsets found, 202 were OK."),
            None
        );
    }

    #[test]
    fn verification_manager_dirty_generation_zero_clone_stats_and_apply() {
        let manager = VerificationManager::new();
        assert_eq!(manager.dirty_generation(), 0);

        let mut games = vec![
            sample_game("pacman", "Pac-Man"),
            sample_game("galaga", "Galaga"),
        ];
        let mut last_gen = 0;
        assert!(!manager.apply_to_games_if_dirty(&mut games, &mut last_gen));

        manager.update_result(
            "pacman".to_string(),
            VerificationResult {
                game_name: "pacman".to_string(),
                description: "Pac-Man".to_string(),
                status: VerifyStatus::Passed,
                missing_files: vec![],
                incorrect_files: vec![],
                extra_files: vec![],
                chd_status: None,
            },
        );
        assert_eq!(manager.dirty_generation(), 1);
        assert!(manager.apply_to_games_if_dirty(&mut games, &mut last_gen));
        assert_eq!(last_gen, 1);
        assert_eq!(
            games[0].verification_status,
            Some(VerificationStatus::Verified)
        );
        assert_eq!(
            games[1].verification_status,
            Some(VerificationStatus::NotVerified)
        );
        assert!(!manager.apply_to_games_if_dirty(&mut games, &mut last_gen));

        manager.update_results_batch(vec![(
            "galaga".to_string(),
            VerificationResult {
                game_name: "galaga".to_string(),
                description: "Galaga".to_string(),
                status: VerifyStatus::Failed,
                missing_files: vec!["galaga.bin".to_string()],
                incorrect_files: vec![],
                extra_files: vec![],
                chd_status: Some("CHD missing".to_string()),
            },
        )]);
        assert_eq!(manager.dirty_generation(), 2);
        let stats = manager.get_stats();
        assert_eq!(stats.total_verified, 2);
        assert_eq!(stats.passed, 1);
        assert_eq!(stats.failed, 1);
        assert_eq!(stats.missing, 1);
        assert_eq!(stats.missing_chd, 1);

        manager.clear_results();
        assert_eq!(manager.dirty_generation(), 3);
        assert!(manager.apply_to_games_if_dirty(&mut games, &mut last_gen));
        assert_eq!(
            games[0].verification_status,
            Some(VerificationStatus::NotVerified)
        );
    }

    #[test]
    fn csv_and_html_reports_escape_rfc4180_and_entities() {
        let mut dialog = RomVerifyDialog::default();
        dialog.verification_results.push(VerificationResult {
            game_name: "=CMD(\"calc\")".to_string(),
            description: "R&D <Proto>\nLine2, \"X\", Inc. 'Test'".to_string(),
            status: VerifyStatus::Failed,
            missing_files: vec!["+a<b&c\"d'>.bin".to_string(), "-neg.rom".to_string()],
            incorrect_files: vec!["@bad\"1.rom".to_string()],
            extra_files: vec!["\textra'1.rom".to_string(), "\rextra2.rom".to_string()],
            chd_status: Some("Missing <chd> & \"disk\"".to_string()),
        });

        let csv = dialog.generate_csv_report();
        assert!(csv.contains("\"'=CMD(\"\"calc\"\")\""));
        assert!(!csv.contains("\"=CMD"));
        assert!(csv.contains("\"R&D <Proto>\nLine2, \"\"X\"\", Inc. 'Test'\""));
        assert!(csv.contains("\"'+a<b&c\"\"d'>.bin;-neg.rom\""));
        assert!(csv.contains("\"'@bad\"\"1.rom\""));
        assert!(csv.contains("\"'\textra'1.rom;\rextra2.rom\""));

        let html = dialog.generate_html_report();
        assert!(
            html.to_ascii_lowercase()
                .contains("<meta charset=\"utf-8\">")
        );
        assert!(html.contains("=CMD(&quot;calc&quot;)"));
        assert!(html.contains("R&amp;D &lt;Proto&gt;\nLine2, &quot;X&quot;, Inc. &#39;Test&#39;"));
        assert!(html.contains("+a&lt;b&amp;c&quot;d&#39;&gt;.bin"));
        assert!(html.contains("Missing &lt;chd&gt; &amp; &quot;disk&quot;"));
        assert!(!html.contains("<Proto>"));
    }

    #[test]
    fn export_write_error_is_surfaced_in_dialog_state() {
        let mut dialog = RomVerifyDialog::default();
        dialog.set_export_format(ExportFormat::CSV);
        let dir = TempDir::new().unwrap();
        let bad_path = dir.path().join("missing_subdir").join("report.csv");
        let err = dialog.write_report_to_path(&bad_path).unwrap_err();
        assert!(err.contains("Failed to save report"));
        assert_eq!(dialog.export_error(), Some(err.as_str()));

        let ok_path = dir.path().join("report.csv");
        dialog.write_report_to_path(&ok_path).unwrap();
        assert_eq!(dialog.export_error(), None);
        assert!(ok_path.exists());
    }

    #[test]
    fn close_method_toggles_window_open() {
        let mut dialog = RomVerifyDialog::default();
        assert!(!dialog.is_open());
        dialog.open();
        assert!(dialog.is_open());
        dialog.close();
        assert!(!dialog.is_open());
    }

    #[cfg(unix)]
    #[test]
    fn single_game_verification_passes_rompath_and_targets_only_selected_game() {
        let tmp = TempDir::new().unwrap();
        let args_log = tmp.path().join("args.txt");
        let script = write_mock_mame_script(
            tmp.path(),
            &format!(
                "printf '%s\\n' \"$@\" > \"{}\"\necho \"romset pacman is good\"\nexit 0",
                args_log.display()
            ),
        );

        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "Mock".to_string(),
            path: script.to_string_lossy().into_owned(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        config.rom_paths = vec![tmp.path().join("r1")];
        config.extra_rom_dirs = vec![tmp.path().join("chds")];

        let games = [
            sample_game("puckman", "Puck Man"),
            sample_game("pacman", "Pac-Man"),
        ];

        let mut dialog = RomVerifyDialog::default();
        dialog.start_verification_game(&config, &games[1]);
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));

        let logged = fs::read_to_string(&args_log).unwrap();
        let lines: Vec<&str> = logged.lines().collect();
        assert_eq!(lines[..3], ["-verifyroms", "pacman", "-rompath"]);
        assert!(lines[3].contains("r1"));
        assert!(lines[3].contains("chds"));
        assert_eq!(dialog.verification_results.len(), 1);
        assert_eq!(dialog.verification_results[0].game_name, "pacman");
        assert_eq!(dialog.verification_results[0].status, VerifyStatus::Passed);
    }

    #[cfg(unix)]
    #[test]
    fn pause_then_stop_wakes_worker_and_kills_child_without_deadlock() {
        let tmp = TempDir::new().unwrap();
        let script = write_mock_mame_script(tmp.path(), "sleep 10");

        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "Mock".to_string(),
            path: script.to_string_lossy().into_owned(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        let games = vec![sample_game("a", "Game A"), sample_game("b", "Game B")];

        let mut dialog = RomVerifyDialog::default();
        dialog.start_verification_all(&config, &games);
        thread::sleep(Duration::from_millis(80));
        dialog.toggle_pause();
        assert!(dialog.is_paused());
        thread::sleep(Duration::from_millis(50));

        let stop_started = std::time::Instant::now();
        dialog.stop_verification();
        assert!(!dialog.is_verifying());
        assert!(!dialog.is_paused());
        assert!(stop_started.elapsed() < Duration::from_secs(1));
    }

    #[cfg(unix)]
    #[test]
    fn streaming_all_verification_parses_mixed_statuses_and_marks_unseen_not_found() {
        let tmp = TempDir::new().unwrap();
        let script = write_mock_mame_script(
            tmp.path(),
            "echo \"romset alpha is good\"\n\
             echo \"beta : b.bin (16 bytes) - NOT FOUND - NO GOOD DUMP KNOWN\"\n\
             echo \"romset beta is best available\"\n\
             echo \"gamma : g.bin (16 bytes) - INCORRECT LENGTH: 1 bytes\"\n\
             echo \"romset gamma is bad\"\n\
             echo \"3 romsets found, 2 were OK.\" >&2\n\
             exit 2",
        );

        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "Mock".to_string(),
            path: script.to_string_lossy().into_owned(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        config.rom_paths = vec![tmp.path().to_path_buf()];

        let games = vec![
            sample_game("alpha", "Alpha"),
            sample_game("beta", "Beta"),
            sample_game("gamma", "Gamma"),
            sample_game("delta", "Delta"),
        ];

        let mut dialog = RomVerifyDialog::default();
        dialog.start_verification_all(&config, &games);
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));

        let mgr = dialog.verification_manager();
        assert_eq!(
            mgr.get_verification_status("alpha"),
            VerificationStatus::Verified
        );
        assert_eq!(
            mgr.get_verification_status("beta"),
            VerificationStatus::Warning
        );
        assert_eq!(
            mgr.get_verification_status("gamma"),
            VerificationStatus::Failed
        );
        assert_eq!(
            mgr.get_verification_status("delta"),
            VerificationStatus::NotFound
        );
        assert_eq!(dialog.verification_results.len(), 4);
    }

    #[cfg(unix)]
    #[test]
    fn a_check_that_breaks_off_is_not_complete() {
        let games = ["alpha", "beta", "gamma"].map(|g| sample_game(g, g));
        let run = |name: &str, body: &str| {
            let tmp = TempDir::new().unwrap();
            let script = write_mock_mame_script(tmp.path(), body);
            let player = tmp.path().join(name);
            fs::rename(script, &player).unwrap();
            let mut config = AppConfig::default();
            config.mame_executables.push(MameExecutable {
                path: player.to_string_lossy().into_owned(),
                ..Default::default()
            });
            let mut dialog = RomVerifyDialog::default();
            dialog.start_verification_all(&config, &games);
            assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));
            dialog
        };
        let good = |set: &str| format!("echo '{{\"id\":\"{set}\",\"ok\":true}}'\n");
        let bad = |set: &str| format!("echo '{{\"id\":\"{set}\",\"ok\":false}}'\n");

        // Killed after the first set.
        let killed = run("rmame", &(good("alpha") + "kill -9 $$"));
        assert_eq!(killed.outcome(), "Ended early, 1 of 3 sets checked");
        assert_eq!(killed.verification_results.len(), 1);
        let status = killed.verification_manager();
        let status = status.get_verification_status("beta");
        assert_ne!(status, VerificationStatus::NotFound);
        // The same exit code as for a bad set, but not all of them.
        let failed = run("rmame", &(good("alpha") + "echo 'disk gone' >&2\nexit 1"));
        let why = "Ended early, 1 of 3 sets checked (disk gone)";
        assert_eq!(failed.outcome(), why);
        let whole = good("alpha") + &bad("beta") + &good("gamma") + "exit 1";
        assert_eq!(run("rmame", &whole).outcome(), "Complete");

        let killed = run("mame", "echo 'romset alpha is good'\nkill -9 $$");
        assert_eq!(killed.outcome(), "Ended early, 1 of 3 sets checked");
        let mut stopped = run("mame", "echo 'romset alpha is good'\nexit 0");
        assert_eq!(stopped.outcome(), "Complete");
        stopped.stop_verification();
        assert_eq!(stopped.outcome(), "Stopped, 3 of 3 checked");
    }

    #[test]
    fn live_mame_single_and_streaming_verifyroms_when_installed() {
        let mame_path = "/usr/bin/mame";
        if !Path::new(mame_path).exists() {
            return;
        }

        let empty_roms = TempDir::new().unwrap();
        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "System MAME".to_string(),
            path: mame_path.to_string(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        config.rom_paths = vec![empty_roms.path().to_path_buf()];

        // Single-game verify against empty rompath -> NotFound (never Passed)
        let pacman = sample_game("pacman", "Pac-Man");
        let mut single_dialog = RomVerifyDialog::default();
        single_dialog.start_verification_game(&config, &pacman);
        assert!(wait_for_completion(
            &mut single_dialog,
            Duration::from_secs(15)
        ));
        assert_eq!(
            single_dialog
                .verification_manager()
                .get_verification_status("pacman"),
            VerificationStatus::NotFound
        );

        // Full streaming -verifyroms against empty rompath completes cleanly
        let games = vec![
            sample_game("pong", "Pong"),
            sample_game("pacman", "Pac-Man"),
        ];
        let mut stream_dialog = RomVerifyDialog::default();
        stream_dialog.start_verification_all(&config, &games);
        assert!(wait_for_completion(
            &mut stream_dialog,
            Duration::from_secs(30)
        ));
        let mgr = stream_dialog.verification_manager();
        assert_ne!(
            mgr.get_verification_status("pong"),
            VerificationStatus::Failed
        );
        assert_eq!(
            mgr.get_verification_status("pacman"),
            VerificationStatus::NotFound
        );
    }

    #[test]
    fn live_mame_multi_dir_rompath_finds_zip_in_second_directory() {
        let mame_path = "/usr/bin/mame";
        if !Path::new(mame_path).exists() {
            return;
        }

        let empty_dir = TempDir::new().unwrap();
        let extra_dir = TempDir::new().unwrap();
        let zip_path = extra_dir.path().join("puckman.zip");
        {
            use std::io::Write;
            let file = fs::File::create(&zip_path).expect("create puckman.zip");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("pm1_prg1.6e", options)
                .expect("start zip entry");
            writer
                .write_all(b"CORRUPT_ROM_BYTES")
                .expect("write corrupt entry");
            writer.finish().expect("finish zip");
        }

        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "System MAME".to_string(),
            path: mame_path.to_string(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        config.rom_paths = vec![empty_dir.path().to_path_buf()];
        config.extra_rom_dirs = vec![extra_dir.path().to_path_buf()];

        let puckman = sample_game("puckman", "Puck Man");
        let mut dialog = RomVerifyDialog::default();
        dialog.start_verification_game(&config, &puckman);
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(15)));

        let result = dialog
            .verification_manager()
            .get_result("puckman")
            .expect("puckman verification result");
        assert_eq!(result.status, VerifyStatus::Failed);
        assert!(
            !result.incorrect_files.is_empty(),
            "expected incorrect_files for corrupt puckman.zip in second rompath dir, got {:?}",
            result
        );
    }

    #[cfg(unix)]
    #[test]
    fn start_verification_preserves_manager_arc_monotonic_gen_and_unrelated_results() {
        let tmp = TempDir::new().unwrap();
        let script = write_mock_mame_script(
            tmp.path(),
            "set=\"$2\"\n\
             if [ \"$set\" = \"-rompath\" ]; then\n\
                 echo \"romset alpha is good\"\n\
                 echo \"romset beta is good\"\n\
                 echo \"2 romsets found, 2 were OK.\" >&2\n\
                 exit 0\n\
             elif [ \"$set\" = \"gamma\" ]; then\n\
                 echo \"gamma : g.bin (16 bytes) - INCORRECT LENGTH: 1 bytes\"\n\
                 echo \"romset gamma is bad\"\n\
                 exit 2\n\
             elif [ \"$set\" = \"beta\" ]; then\n\
                 echo \"beta : b.bin (16 bytes) - NOT FOUND\"\n\
                 echo \"romset beta is bad\"\n\
                 exit 2\n\
             fi\n\
             echo \"romset \\\"$set\\\" not found!\" >&2\n\
             exit 2",
        );

        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "Mock".to_string(),
            path: script.to_string_lossy().into_owned(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        config.rom_paths = vec![tmp.path().to_path_buf()];

        let alpha = sample_game("alpha", "Alpha");
        let beta = sample_game("beta", "Beta");
        let gamma = sample_game("gamma", "Gamma");

        let mut dialog = RomVerifyDialog::default();
        let held_vm = dialog.verification_manager();
        let gen0 = held_vm.dirty_generation();
        assert_eq!(gen0, 0);

        dialog.start_verification_all(&config, &[alpha.clone(), beta.clone()]);
        assert!(Arc::ptr_eq(&held_vm, &dialog.verification_manager()));
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));

        let gen_after_all = held_vm.dirty_generation();
        assert!(gen_after_all > gen0);
        assert_eq!(
            held_vm.get_verification_status("alpha"),
            VerificationStatus::Verified
        );
        assert_eq!(
            held_vm.get_verification_status("beta"),
            VerificationStatus::Verified
        );
        assert_eq!(dialog.total_games, 2);
        assert_eq!(dialog.verified_games, 2);
        assert_eq!(dialog.verification_results.len(), 2);

        // Single-game verification must keep the same Arc, increment dirty_generation
        // monotonically, and preserve unrelated prior results.
        dialog.start_verification_game(&config, &gamma);
        assert!(Arc::ptr_eq(&held_vm, &dialog.verification_manager()));
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));

        let gen_after_gamma = held_vm.dirty_generation();
        assert!(gen_after_gamma > gen_after_all);
        assert_eq!(
            held_vm.get_verification_status("alpha"),
            VerificationStatus::Verified
        );
        assert_eq!(
            held_vm.get_verification_status("beta"),
            VerificationStatus::Verified
        );
        assert_eq!(
            held_vm.get_verification_status("gamma"),
            VerificationStatus::Failed
        );
        assert_eq!(dialog.total_games, 1);
        assert_eq!(dialog.verified_games, 1);
        assert_eq!(dialog.verification_results.len(), 3);

        // Re-verifying an existing entry updates in-place without duplicating results.
        dialog.start_verification_game(&config, &beta);
        assert!(Arc::ptr_eq(&held_vm, &dialog.verification_manager()));
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));

        assert!(held_vm.dirty_generation() > gen_after_gamma);
        assert_eq!(
            held_vm.get_verification_status("alpha"),
            VerificationStatus::Verified
        );
        assert_eq!(
            held_vm.get_verification_status("beta"),
            VerificationStatus::Failed
        );
        assert_eq!(
            held_vm.get_verification_status("gamma"),
            VerificationStatus::Failed
        );
        assert_eq!(dialog.total_games, 1);
        assert_eq!(dialog.verified_games, 1);
        assert_eq!(dialog.verification_results.len(), 3);
    }

    #[test]
    fn show_only_issues_includes_not_found_and_excludes_passed() {
        let mut dialog = RomVerifyDialog::default();
        assert!(dialog.show_only_issues);

        let mk = |name: &str, status: VerifyStatus| VerificationResult {
            game_name: name.to_string(),
            description: name.to_string(),
            status,
            missing_files: vec![],
            incorrect_files: vec![],
            extra_files: vec![],
            chd_status: None,
        };

        assert!(!dialog.matches_result_filter(&mk("ok", VerifyStatus::Passed)));
        assert!(dialog.matches_result_filter(&mk("bad", VerifyStatus::Failed)));
        assert!(dialog.matches_result_filter(&mk("warn", VerifyStatus::Warning)));
        assert!(dialog.matches_result_filter(&mk("missing", VerifyStatus::NotFound)));

        dialog.show_only_issues = false;
        assert!(dialog.matches_result_filter(&mk("ok", VerifyStatus::Passed)));
    }

    #[cfg(unix)]
    #[test]
    fn pause_then_stop_streaming_reaps_child_without_zombie_when_grandchild_holds_pipes() {
        let tmp = TempDir::new().unwrap();
        let pid_file = tmp.path().join("child.pid");
        let script = write_mock_mame_script(
            tmp.path(),
            &format!(
                "echo $$ > \"{}\"\nsleep 2 &\necho \"romset alpha is good\"\nsleep 10",
                pid_file.display()
            ),
        );

        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "Mock".to_string(),
            path: script.to_string_lossy().into_owned(),
            version: "0.289".to_string(),
            ..Default::default()
        });
        let games = vec![sample_game("alpha", "Alpha"), sample_game("beta", "Beta")];

        let mut dialog = RomVerifyDialog::default();
        dialog.start_verification_all(&config, &games);

        // Wait for the child script to start and record its PID.
        let pid_deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut child_pid = String::new();
        while std::time::Instant::now() < pid_deadline {
            if let Ok(content) = fs::read_to_string(&pid_file) {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    child_pid = trimmed.to_string();
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !child_pid.is_empty(),
            "mock verification child did not record PID"
        );

        dialog.toggle_pause();
        assert!(dialog.is_paused());
        thread::sleep(Duration::from_millis(50));

        let stop_started = std::time::Instant::now();
        dialog.stop_verification();
        assert!(!dialog.is_verifying());
        assert!(!dialog.is_paused());
        assert!(stop_started.elapsed() < Duration::from_secs(1));

        // Verify the killed direct child was reaped (no <defunct> zombie) even while
        // the `sleep 2 &` grandchild still holds stdout/stderr open.
        if Path::new("/proc/self").exists() {
            let proc_dir = format!("/proc/{child_pid}");
            let reap_deadline = std::time::Instant::now() + Duration::from_millis(500);
            let mut reaped = false;
            while std::time::Instant::now() < reap_deadline {
                if !Path::new(&proc_dir).exists() {
                    reaped = true;
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert!(
                reaped,
                "killed child {child_pid} remained in /proc (zombie/unreaped) after stop"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn unregister_and_wait_kills_and_reaps_unkilled_child_when_stopped() {
        let control = VerifyControl::new();
        let child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let child_pid = child.id();
        let handle = control.register_child(child);

        // Simulate stopped=true becoming visible before request_stop kills registered children.
        {
            let mut guard = control.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.stopped = true;
        }
        assert!(control.is_stopped());

        let started = std::time::Instant::now();
        let _ = control.unregister_and_wait(&handle);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "unregister_and_wait hung on unkilled child after stop"
        );
        assert!(handle.lock().unwrap_or_else(|p| p.into_inner()).is_none());
        assert!(
            control
                .children
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_empty()
        );

        if Path::new("/proc/self").exists() {
            let proc_dir = format!("/proc/{child_pid}");
            assert!(
                !Path::new(&proc_dir).exists(),
                "child {child_pid} remained in /proc after unregister_and_wait"
            );
        }
    }

    #[test]
    fn parse_romset_summary_line_handles_non_ascii_without_panic() {
        // "日本語テスト: pacman" has byte index 7 inside '語' (bytes 6..9).
        assert_eq!(parse_romset_summary_line("日本語テスト: pacman"), None);
        assert_eq!(parse_romset_summary_line("🦀🦀"), None);
        assert_eq!(parse_romset_summary_line(""), None);
        assert_eq!(
            parse_romset_summary_line("romset pacman is good"),
            Some(("pacman".to_string(), Some(0)))
        );
    }

    #[test]
    fn process_pending_messages_clears_is_verifying_when_worker_disconnects() {
        let mut dialog = RomVerifyDialog::default();
        let (tx, rx) = mpsc::channel();
        dialog.is_verifying = true;
        dialog.is_paused = true;
        dialog.receiver = Some(rx);
        dialog.control = Some(VerifyControl::new());

        tx.send(VerifyMessage::Progress(0.25, "pacman".to_string()))
            .unwrap();
        // Drop sender without sending Complete or Error (simulates worker panic/exit).
        drop(tx);

        dialog.process_pending_messages();

        assert!(!dialog.is_verifying());
        assert!(!dialog.is_paused());
        assert!(dialog.receiver.is_none());
        assert!(dialog.control.is_none());
        assert_eq!(dialog.current_game, "pacman");
    }

    fn parse(output: &str, process_succeeded: bool) -> VerificationResult {
        let exit_code = Some(i32::from(!process_succeeded));
        parse_verification_output(&entry("pacman", "Pac-Man"), output, "", exit_code)
    }

    fn verify_single_game(executable: &str, config: &AppConfig, name: &str) -> VerificationResult {
        RomVerifyDialog::verify_single_game_with_control(
            &Checker::new(executable, config),
            &entry(name, "Pac-Man"),
            &VerifyControl::new(),
        )
    }

    #[test]
    fn verification_requires_success_and_an_explicit_result_for_the_requested_set() {
        assert_eq!(
            parse(
                "romset pacman [puckman] is good\n1 romsets found, 1 were OK.\n",
                true
            )
            .status,
            VerifyStatus::Passed
        );
        for (output, success) in [
            ("", false),
            ("", true),
            ("Fatal error: unable to initialize MAME", false),
            ("1 romsets found, 1 were OK.", true),
            ("romset puckman is good", true),
            ("romset pacman is good", false),
        ] {
            let result = parse(output, success);
            assert_eq!(result.status, VerifyStatus::Failed, "{output:?}");
            assert!(!result.missing_files.is_empty(), "{output:?}");
        }
    }

    #[test]
    fn missing_whole_set_is_not_found() {
        assert_eq!(
            parse("romset \"pacman\" not found!\n", false).status,
            VerifyStatus::NotFound
        );
        assert_eq!(
            parse("romset pacman [puckman] not found\n", false).status,
            VerifyStatus::NotFound
        );
    }

    #[test]
    fn warnings_never_downgrade_missing_or_bad_media() {
        let missing = "pacman      : program.bin (4096 bytes) - NOT FOUND\n";
        let warning = "pacman      : undumped.bin (1024 bytes) - NO GOOD DUMP KNOWN\n";
        for output in [
            format!("{missing}{warning}romset pacman [puckman] is bad\n"),
            format!("{warning}{missing}romset pacman [puckman] is bad\n"),
            format!("{missing}{warning}romset pacman is best available\n"),
        ] {
            let result = parse(&output, false);
            assert_eq!(result.status, VerifyStatus::Failed);
            assert_eq!(result.missing_files, vec!["program.bin"]);
        }
        let incorrect = parse(
            "pacman : bad rom.bin (42 bytes) - INCORRECT CHECKSUM:\nEXPECTED: CRC(12345678)\n   FOUND: CRC(87654321)\nromset pacman is bad\n",
            false,
        );
        assert_eq!(incorrect.status, VerifyStatus::Failed);
        assert_eq!(incorrect.incorrect_files, vec!["bad rom.bin"]);
        assert_eq!(
            parse("romset pacman is bad", true).status,
            VerifyStatus::Failed
        );
    }

    #[test]
    fn optional_and_undumped_media_are_best_available_warnings() {
        for diagnostic in [
            "NOT FOUND BUT OPTIONAL",
            "NOT FOUND - NO GOOD DUMP KNOWN",
            "NO GOOD DUMP KNOWN",
            "NEEDS REDUMP",
        ] {
            let result = parse(
                &format!(
                    "pacman : optional.bin (42 bytes) - {diagnostic}\nromset pacman [puckman] is best available\n"
                ),
                true,
            );
            assert_eq!(result.status, VerifyStatus::Warning, "{diagnostic}");
            assert!(result.missing_files.is_empty());
            assert!(result.incorrect_files.is_empty());
        }
    }

    #[test]
    fn missing_chd_matches_xml_disk_name_without_a_file_extension() {
        let result = parse_verification_output(
            &VerifyEntry {
                chd_name: Some("area51".into()),
                ..entry("area51", "Area 51")
            },
            "area51      : area51 - NOT FOUND\nromset area51 is bad\n",
            "",
            Some(1),
        );
        assert_eq!(result.status, VerifyStatus::Failed);
        assert_eq!(
            result.chd_status.as_deref(),
            Some("CHD file not found: area51")
        );
        assert!(result.missing_files.is_empty());
        let manager = VerificationManager::new();
        manager.update_result("area51".into(), result);
        assert_eq!(manager.get_stats().missing_chd, 1);
    }

    #[test]
    #[ignore = "set MAMEUIX_TEST_MAME to an installed MAME executable"]
    fn native_mame_verification_checks_empty_and_overridden_collections() {
        let executable = std::env::var("MAMEUIX_TEST_MAME").expect("set MAMEUIX_TEST_MAME");
        let temp = tempfile::tempdir().unwrap();
        let empty_roms = temp.path().join("empty");
        fs::create_dir(&empty_roms).unwrap();
        let mut config = AppConfig {
            rom_paths: vec![empty_roms],
            ..Default::default()
        };
        config.default_game_properties.miscellaneous.custom_args = "-noreadconfig".into();
        for (name, expected) in [
            ("pong", VerifyStatus::Warning),
            ("pacman", VerifyStatus::NotFound),
        ] {
            let result = verify_single_game(&executable, &config, name);
            assert_eq!(result.status, expected, "{name}: {result:?}");
        }

        // An incomplete set only in the custom root must be audited there:
        // the structured empty root would instead produce NotFound.
        let custom_roms = temp.path().join("custom");
        fs::create_dir_all(custom_roms.join("pacman")).unwrap();
        fs::write(
            custom_roms.join("pacman/pacman.6e"),
            b"deliberately invalid fixture",
        )
        .unwrap();
        for alias in ["-rompath", "-rp", "-biospath", "-bp"] {
            let mut properties = config.default_game_properties.clone();
            properties.miscellaneous.custom_args = format!(
                "-norc {alias} {} -bench 60 -plugin ignored -autoboot_script ignored.lua",
                custom_roms.display()
            );
            config.game_properties.insert("pacman".into(), properties);
            let result = verify_single_game(&executable, &config, "pacman");
            assert_eq!(result.status, VerifyStatus::Failed, "{alias}: {result:?}");
            assert!(!result.incorrect_files.is_empty(), "{alias}: {result:?}");
        }

        // A missing option value must fail the audit, never consume -verifyroms
        // as a directory and accidentally start the emulator.
        config
            .game_properties
            .get_mut("pacman")
            .unwrap()
            .miscellaneous
            .custom_args = "-norc -rp".into();
        let result = verify_single_game(&executable, &config, "pacman");
        assert_eq!(result.status, VerifyStatus::Failed);
    }

    #[cfg(unix)]
    #[test]
    fn subprocess_verification_uses_configured_paths_and_checks_exit_status() {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("mame-stub");
        let ini = temp.path().join("ini with spaces");
        let home = temp.path().join("home");
        fs::create_dir(&ini).unwrap();
        fs::create_dir(&home).unwrap();
        let mut config = AppConfig {
            rom_paths: vec![temp.path().join("arcade roms")],
            extra_rom_dirs: vec![temp.path().join("extra roms")],
            software_rom_paths: vec![temp.path().join("software roms")],
            ini_path: Some(ini),
            home_path: Some(home),
            ..Default::default()
        };
        let mut per_game = config.default_game_properties.clone();
        per_game.miscellaneous.custom_args = "-rp custom -norc -bench 60 -plugin ignored".into();
        config.game_properties.insert("pacman".into(), per_game);
        let search_args = VerificationSearchPaths::new(&config).for_game("pacman");
        for (body, expected) in [
            (
                "echo 'romset pacman [puckman] is good'\nexit 0\n",
                VerifyStatus::Passed,
            ),
            ("exit 1\n", VerifyStatus::Failed),
            (
                "echo 'romset pacman is good'\nexit 2\n",
                VerifyStatus::Failed,
            ),
            (
                "echo 'romset \"pacman\" not found!' >&2\nexit 2\n",
                VerifyStatus::NotFound,
            ),
        ] {
            crate::testing::write_executable_script(
                &executable,
                &format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"\n{body}"),
            );
            let result = verify_single_game(executable.to_str().unwrap(), &config, "pacman");
            assert_eq!(result.status, expected, "{body}");
            let mut expected_args = vec!["-verifyroms".to_string(), "pacman".to_string()];
            expected_args.extend(
                search_args
                    .iter()
                    .map(|arg| arg.to_string_lossy().into_owned()),
            );
            let captured = fs::read_to_string(temp.path().join("args")).unwrap();
            assert_eq!(captured.lines().collect::<Vec<_>>(), expected_args);
        }
    }

    /// One run of MAME checks every set, but a game with its own folders is
    /// looked for there.
    #[cfg(unix)]
    #[test]
    fn checking_everything_uses_the_own_folders_of_a_game() {
        let tmp = TempDir::new().unwrap();
        let script = write_mock_mame_script(
            tmp.path(),
            "echo \"$@\" >> \"$(dirname \"$0\")/runs\"\n\
             case \"$2\" in\n\
             pacman) echo 'romset pacman is good' ;;\n\
             *) echo 'romset alpha is good'; echo 'romset beta is good'\n\
                echo 'romset \"pacman\" not found!'; echo '3 romsets found, 2 were OK.' ;;\n\
             esac",
        );
        let mut config = AppConfig {
            rom_paths: vec!["shared".into()],
            ..Default::default()
        };
        config.mame_executables.push(MameExecutable {
            path: script.to_string_lossy().into_owned(),
            ..Default::default()
        });
        let mut own = config.default_game_properties.clone();
        own.miscellaneous.custom_args = "-rp own".into();
        config.game_properties.insert("pacman".into(), own);
        // Properties without other folders need no run of their own.
        let same = config.default_game_properties.clone();
        config.game_properties.insert("beta".into(), same);

        let games = ["alpha", "beta", "pacman"].map(|g| sample_game(g, g));
        let mut dialog = RomVerifyDialog::default();
        dialog.start_verification_all(&config, &games);
        assert!(wait_for_completion(&mut dialog, Duration::from_secs(5)));

        assert_eq!(dialog.outcome(), "Complete");
        assert_eq!(dialog.verified_games, 3);
        let status = dialog.verification_manager();
        for game in ["alpha", "beta", "pacman"] {
            let status = status.get_verification_status(game);
            assert_eq!(status, VerificationStatus::Verified, "{game}");
        }
        let runs = fs::read_to_string(tmp.path().join("runs")).unwrap();
        let expected = "-verifyroms -rompath shared\n\
                        -verifyroms pacman -rompath shared -rp own\n";
        assert_eq!(runs, expected);
    }
}
