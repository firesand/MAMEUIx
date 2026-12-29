// src/ui/dialog_manager.rs
// Dialog state management and rendering module

use crate::models::*;
use crate::ui::components::advanced_mame_settings::AdvancedMameSettingsDialog;
use crate::ui::components::directories::DirectoriesDialog;
use crate::ui::components::game_properties::GamePropertiesDialog;
use crate::ui::components::hidden_categories::HiddenCategoriesDialog;
use crate::ui::components::mame_finder::{FoundMame, MameFinderDialog, MameSelectionAction};
use crate::ui::components::preferences::{PreferencesDialog, PreferencesOutcome};
use crate::ui::components::rom_info::RomInfoDialog;
use crate::ui::components::rom_verify::{RomVerifyDialog, VerificationManager};
use eframe::egui;
use std::collections::HashMap;
use std::sync::Arc;

/// Actions that dialogs can trigger
#[derive(Debug, Clone)]
pub enum DialogAction {
    SaveConfig,
    StartInitialLoad,
    ReloadCategories,
    OnDirectoriesChanged,
    FiltersChanged,
}

/// Enum representing all available dialog types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogType {
    Directories,
    DirectoriesPaths, // Alias for Directories (legacy)
    Preferences,
    RomInfo,
    About,
    HiddenCategories,
    MameFinder,
    ManualMame,
    GameProperties,
    RomVerify,
    AdvancedMameSettings,
}

/// Dialog state management
pub struct DialogManager {
    // Dialog visibility states
    dialog_states: HashMap<DialogType, bool>,

    // Dialog-specific data
    found_mame_executables: Vec<FoundMame>,
    directories_dialog: DirectoriesDialog,
    rom_verify_dialog: RomVerifyDialog,
    game_properties_dialog: Option<GamePropertiesDialog>,
    advanced_mame_settings_dialog: Option<AdvancedMameSettingsDialog>,

    // Callback for when dialogs need to trigger actions
    on_dialog_closed: Option<Box<dyn Fn(DialogType, bool) + Send + Sync>>,
}

impl DialogManager {
    pub fn new() -> Self {
        let mut dialog_states = HashMap::new();

        // Initialize all dialog states to false
        for dialog_type in [
            DialogType::Directories,
            DialogType::DirectoriesPaths,
            DialogType::Preferences,
            DialogType::RomInfo,
            DialogType::About,
            DialogType::HiddenCategories,
            DialogType::MameFinder,
            DialogType::ManualMame,
            DialogType::GameProperties,
            DialogType::AdvancedMameSettings,
        ] {
            dialog_states.insert(dialog_type, false);
        }

        Self {
            dialog_states,
            found_mame_executables: Vec::new(),
            directories_dialog: DirectoriesDialog::new(),
            rom_verify_dialog: RomVerifyDialog::default(),
            game_properties_dialog: None,
            advanced_mame_settings_dialog: None,
            on_dialog_closed: None,
        }
    }

    /// Set callback for dialog closed events
    pub fn set_dialog_closed_callback<F>(&mut self, callback: F)
    where
        F: Fn(DialogType, bool) + Send + Sync + 'static,
    {
        self.on_dialog_closed = Some(Box::new(callback));
    }

    /// Check if any dialog is currently open
    pub fn is_any_dialog_open(&self) -> bool {
        self.dialog_states.values().any(|&state| state) || self.rom_verify_dialog.is_open()
    }

    /// Check if a specific dialog is open
    pub fn is_dialog_open(&self, dialog_type: DialogType) -> bool {
        self.dialog_states
            .get(&dialog_type)
            .copied()
            .unwrap_or(false)
    }

    /// Open a dialog
    pub fn open_dialog(&mut self, dialog_type: DialogType) {
        let dialog_type = if dialog_type == DialogType::DirectoriesPaths {
            DialogType::Directories
        } else {
            dialog_type
        };

        if dialog_type == DialogType::Directories && !self.is_dialog_open(dialog_type) {
            self.directories_dialog.reset();
        }
        self.dialog_states.insert(dialog_type, true);
    }

    /// Close a dialog
    pub fn close_dialog(&mut self, dialog_type: DialogType) {
        if self
            .dialog_states
            .insert(dialog_type, false)
            .unwrap_or(false)
        {
            if dialog_type == DialogType::Directories {
                self.directories_dialog.reset();
            }
            // Dialog was actually open, trigger callback
            if let Some(ref callback) = self.on_dialog_closed {
                callback(dialog_type, false);
            }
        }
    }

    /// Set dialog state
    pub fn set_dialog_state(&mut self, dialog_type: DialogType, state: bool) {
        let was_open = self
            .dialog_states
            .insert(dialog_type, state)
            .unwrap_or(false);

        if dialog_type == DialogType::Directories && was_open != state {
            self.directories_dialog.reset();
        }

        // If dialog was closed, trigger callback
        if was_open
            && !state
            && let Some(ref callback) = self.on_dialog_closed
        {
            callback(dialog_type, false);
        }
    }

    /// Set MAME finder data
    pub fn set_found_mame_executables(&mut self, executables: Vec<FoundMame>) {
        self.found_mame_executables = executables;
    }

    /// Get MAME finder data
    pub fn get_found_mame_executables(&self) -> &[FoundMame] {
        &self.found_mame_executables
    }

    /// Set game properties dialog
    pub fn set_game_properties_dialog(&mut self, dialog: Option<GamePropertiesDialog>) {
        self.game_properties_dialog = dialog;
    }

    /// Set advanced MAME settings dialog
    pub fn set_advanced_mame_settings_dialog(
        &mut self,
        dialog: Option<AdvancedMameSettingsDialog>,
    ) {
        self.advanced_mame_settings_dialog = dialog;
    }

    /// Get ROM verify dialog reference
    pub fn rom_verify_dialog(&mut self) -> &mut RomVerifyDialog {
        &mut self.rom_verify_dialog
    }

    /// Get verification manager reference
    pub fn verification_manager(&self) -> Arc<VerificationManager> {
        self.rom_verify_dialog.verification_manager()
    }

    /// Render all open dialogs
    pub fn render_dialogs(
        &mut self,
        ctx: &egui::Context,
        config: &mut AppConfig,
        games: &[Game],
        selected_game: Option<usize>,
        category_manager: Option<&filters::CategoryManager>,
        need_reload_after_dialog: &mut bool,
    ) -> Vec<DialogAction> {
        let mut actions = Vec::new();

        // Directories Dialog
        if self.is_dialog_open(DialogType::Directories) {
            let changed = self.directories_dialog.show(
                ctx,
                config,
                self.dialog_states
                    .get_mut(&DialogType::Directories)
                    .unwrap(),
            );

            // Check if dialog was closed
            if !self.is_dialog_open(DialogType::Directories) {
                // Always save config when dialog is closed
                actions.push(DialogAction::SaveConfig);

                if changed {
                    *need_reload_after_dialog = true;
                    if config.catver_ini_path.is_some() {
                        actions.push(DialogAction::ReloadCategories);
                    }
                }
            }

            if !self.is_dialog_open(DialogType::Directories) && *need_reload_after_dialog {
                actions.push(DialogAction::OnDirectoriesChanged);
                *need_reload_after_dialog = false;
            }
        }

        // Preferences Dialog
        if self.is_dialog_open(DialogType::Preferences) {
            let outcome = PreferencesDialog::show_transactional(
                ctx,
                &mut config.preferences,
                &mut config.theme,
                self.dialog_states
                    .get_mut(&DialogType::Preferences)
                    .unwrap(),
                config.catver_ini_path.is_some(),
            );

            if outcome == PreferencesOutcome::Saved {
                actions.push(DialogAction::SaveConfig);
            }
        }

        // ROM Info Dialog
        if self.is_dialog_open(DialogType::RomInfo)
            && let Some(idx) = selected_game
            && let Some(game) = games.get(idx)
        {
            let verification = self
                .rom_verify_dialog
                .verification_manager()
                .get_result(&game.name);
            RomInfoDialog::show_with_verification(
                ctx,
                game,
                verification.as_ref(),
                self.dialog_states.get_mut(&DialogType::RomInfo).unwrap(),
            );
        }

        // About Dialog
        if self.is_dialog_open(DialogType::About) {
            self.render_about_dialog(ctx);
        }

        // Hidden Categories Dialog
        if self.is_dialog_open(DialogType::HiddenCategories) {
            let prev_hidden = config.hidden_categories.clone();
            HiddenCategoriesDialog::show(
                ctx,
                &mut config.hidden_categories,
                category_manager,
                self.dialog_states
                    .get_mut(&DialogType::HiddenCategories)
                    .unwrap(),
            );
            if config.hidden_categories != prev_hidden {
                actions.push(DialogAction::FiltersChanged);
                actions.push(DialogAction::SaveConfig);
            }
        }

        // MAME Finder Dialog
        if self.is_dialog_open(DialogType::MameFinder) {
            if !self.found_mame_executables.is_empty() {
                match MameFinderDialog::show_selection_dialog_action(
                    ctx,
                    &self.found_mame_executables,
                    config,
                    self.dialog_states.get_mut(&DialogType::MameFinder).unwrap(),
                ) {
                    MameSelectionAction::Selected => {
                        actions.push(DialogAction::SaveConfig);
                        actions.push(DialogAction::StartInitialLoad);
                    }
                    MameSelectionAction::BrowseManually => {
                        self.open_dialog(DialogType::ManualMame);
                    }
                    MameSelectionAction::Closed | MameSelectionAction::Pending => {}
                }
            } else {
                // No MAME found, show manual selection
                self.close_dialog(DialogType::MameFinder);
                self.open_dialog(DialogType::ManualMame);
            }
        }

        // Manual MAME Dialog
        if self.is_dialog_open(DialogType::ManualMame)
            && MameFinderDialog::show_manual_selection_dialog(
                ctx,
                config,
                self.dialog_states.get_mut(&DialogType::ManualMame).unwrap(),
            )
        {
            actions.push(DialogAction::SaveConfig);
            actions.push(DialogAction::StartInitialLoad);
        }

        // ROM Verification Dialog
        if self.rom_verify_dialog.is_open() {
            self.rom_verify_dialog.show_window(ctx, config, games);
        }

        // Game Properties Dialog
        if self.is_dialog_open(DialogType::GameProperties)
            && let Some(dialog) = &mut self.game_properties_dialog
            && dialog.show(
                ctx,
                self.dialog_states
                    .get_mut(&DialogType::GameProperties)
                    .unwrap(),
                config,
            )
        {
            // Properties were applied
            actions.push(DialogAction::SaveConfig);
        }

        // Advanced MAME Settings Dialog
        if self.is_dialog_open(DialogType::AdvancedMameSettings)
            && let Some(dialog) = &mut self.advanced_mame_settings_dialog
            && dialog.show(
                ctx,
                self.dialog_states
                    .get_mut(&DialogType::AdvancedMameSettings)
                    .unwrap(),
                config,
            )
        {
            // Settings were applied
            actions.push(DialogAction::SaveConfig);
        }

        actions
    }

    fn render_about_dialog(&mut self, ctx: &egui::Context) {
        egui::Window::new("About MAMEUIx")
            .open(self.dialog_states.get_mut(&DialogType::About).unwrap())
            .fixed_size([440.0, 90.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label("A Modern MAME Frontend with enhanced features");
                    ui.add_space(10.0);
                    ui.label("Built with Rust and egui");
                });
            });
    }

    /// Initialize MAME finder dialog
    pub fn initialize_mame_finder(&mut self, config: &AppConfig) -> bool {
        if config.mame_executables.is_empty() {
            log::info!("First launch detected - searching for MAME executables...");
            let found_mames = MameFinderDialog::find_mame_executables();

            if !found_mames.is_empty() {
                log::info!("Found {} MAME executable(s)", found_mames.len());
                for mame in &found_mames {
                    log::debug!("  - {} ({})", mame.path, mame.version);
                }
                self.set_found_mame_executables(found_mames);
                self.open_dialog(DialogType::MameFinder);
                return true;
            } else {
                log::info!("No MAME executables found in standard locations");
                self.open_dialog(DialogType::ManualMame);
                return true;
            }
        }
        false
    }

    /// Close all dialogs
    pub fn close_all_dialogs(&mut self) {
        for dialog_type in [
            DialogType::Directories,
            DialogType::DirectoriesPaths,
            DialogType::Preferences,
            DialogType::RomInfo,
            DialogType::About,
            DialogType::HiddenCategories,
            DialogType::MameFinder,
            DialogType::ManualMame,
            DialogType::GameProperties,
            DialogType::AdvancedMameSettings,
        ] {
            self.close_dialog(dialog_type);
        }
        // self.rom_verify_dialog.close(); // Commented out as close method doesn't exist
    }
}

impl Default for DialogManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_text_center_in_shape(shape: &egui::epaint::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == text => {
                Some(t.pos + egui::vec2(6.0, 6.0))
            }
            egui::epaint::Shape::Vec(children) => children
                .iter()
                .find_map(|c| find_text_center_in_shape(c, text)),
            _ => None,
        }
    }

    fn find_text_center(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        output
            .shapes
            .iter()
            .find_map(|c| find_text_center_in_shape(&c.shape, text))
    }

    fn find_window_close_center(output: &egui::FullOutput) -> Option<egui::Pos2> {
        fn collect_rects(shape: &egui::epaint::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::epaint::Shape::Rect(r)
                    if r.rect.width() > 200.0 && r.rect.height() > 120.0 =>
                {
                    out.push(r.rect);
                }
                egui::epaint::Shape::Vec(children) => {
                    for c in children {
                        collect_rects(c, out);
                    }
                }
                _ => {}
            }
        }
        let mut rects = Vec::new();
        for c in &output.shapes {
            collect_rects(&c.shape, &mut rects);
        }
        rects
            .into_iter()
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .map(|w| egui::pos2(w.max.x - 14.0, w.min.y + 14.0))
    }

    fn run_render(
        mgr: &mut DialogManager,
        ctx: &egui::Context,
        config: &mut AppConfig,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Vec<DialogAction>) {
        let mut actions = Vec::new();
        let mut need_reload = false;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1280.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                actions = mgr.render_dialogs(ctx, config, &[], None, None, &mut need_reload);
            },
        );
        (out, actions)
    }

    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn preferences_cancel_does_not_emit_save_config_and_ok_does() {
        let ctx = egui::Context::default();
        let mut config = AppConfig::default();
        let mut mgr = DialogManager::new();
        mgr.open_dialog(DialogType::Preferences);

        let _ = run_render(&mut mgr, &ctx, &mut config, vec![]);
        let (out, actions) = run_render(&mut mgr, &ctx, &mut config, vec![]);
        assert!(actions.is_empty());

        let cancel_pos = find_text_center(&out, "Cancel").expect("Cancel button");
        let (_, cancel_actions) = run_render(&mut mgr, &ctx, &mut config, click_events(cancel_pos));
        assert!(
            cancel_actions.is_empty(),
            "Cancel must not emit SaveConfig, got {:?}",
            cancel_actions
        );
        assert!(!mgr.is_dialog_open(DialogType::Preferences));

        mgr.open_dialog(DialogType::Preferences);
        let _ = run_render(&mut mgr, &ctx, &mut config, vec![]);
        let (out2, _) = run_render(&mut mgr, &ctx, &mut config, vec![]);
        let ok_pos = find_text_center(&out2, "OK").expect("OK button");
        let (_, ok_actions) = run_render(&mut mgr, &ctx, &mut config, click_events(ok_pos));
        assert!(
            ok_actions
                .iter()
                .any(|a| matches!(a, DialogAction::SaveConfig))
        );
    }

    #[test]
    fn mame_finder_x_close_does_not_force_manual_mame() {
        let ctx = egui::Context::default();
        let mut config = AppConfig::default();
        let mut mgr = DialogManager::new();
        mgr.set_found_mame_executables(vec![FoundMame {
            path: "/usr/bin/mame".to_string(),
            version: "0.289".to_string(),
            game_count: 48000,
        }]);
        mgr.open_dialog(DialogType::MameFinder);

        let _ = run_render(&mut mgr, &ctx, &mut config, vec![]);
        let (out, _) = run_render(&mut mgr, &ctx, &mut config, vec![]);
        let x_pos = find_window_close_center(&out).expect("Window close button");
        let (_, actions) = run_render(&mut mgr, &ctx, &mut config, click_events(x_pos));

        assert!(actions.is_empty());
        assert!(!mgr.is_dialog_open(DialogType::MameFinder));
        assert!(
            !mgr.is_dialog_open(DialogType::ManualMame),
            "Closing MameFinder with X must NOT open ManualMame"
        );
    }
}
