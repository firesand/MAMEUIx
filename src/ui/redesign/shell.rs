//! Main entry point for the experimental redesign shell.
//! Completely isolated from legacy UI — toggle via `Preferences → ui_shell`.

use super::state::{
    KeyboardNavKey, LibraryNavOutcome, RedesignNavTab, RedesignScreen, RedesignState,
};
use super::tokens::RedesignTokens;
use super::topbar;
use super::views;
use crate::app::MameApp;
use crate::models::UiShellMode;
use crate::ui::DialogType;
use crate::ui::components::game_properties::GamePropertiesDialog;
use eframe::egui;

#[derive(Default)]
pub struct RedesignShell {
    pub state: RedesignState,
}

impl RedesignShell {
    pub fn show(&mut self, ctx: &egui::Context, app: &mut MameApp) {
        if !self.state.style_applied {
            self.state.previous_style = Some((*ctx.style()).clone());
            RedesignTokens::apply(ctx);
            self.state.style_applied = true;
        }

        self.state.invalidate_on_games_loaded(app.games.len());

        let mame_version = app
            .config
            .mame_executables
            .get(app.config.selected_mame_index)
            .map(|m| m.version.as_str())
            .unwrap_or("—");
        let total = app.games.len();
        let available =
            if !self.state.sidebar_stats_dirty && self.state.sidebar_stats.games_len == total {
                self.state.sidebar_stats.available
            } else {
                app.games
                    .iter()
                    .filter(|g| matches!(g.status, crate::models::RomStatus::Available))
                    .count()
            };

        egui::TopBottomPanel::top("redesign_topbar")
            .exact_height(RedesignTokens::TOP_BAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(RedesignTokens::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, RedesignTokens::BORDER))
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(ctx, |ui| {
                topbar::show_top_bar(ui, &mut self.state, mame_version, total, available);
            });

        let wants_kb_before_views = ctx.wants_keyboard_input();

        match self.state.screen {
            RedesignScreen::Library => {
                let action = views::library::show(ctx, app, &mut self.state);
                if let Some(idx) = action.open_detail {
                    Self::select_and_open_detail(&mut self.state, app, idx);
                }
                if let Some(idx) = action.play_game {
                    app.selected_game = Some(idx);
                    app.launch_game_at_index(idx);
                }
                if let Some(idx) = action.open_properties {
                    app.selected_game = Some(idx);
                    Self::open_properties_for_index(app, idx);
                }
                if let Some(idx) = action.verify_game
                    && let Some(game) = app.games.get(idx)
                {
                    app.selected_game = Some(idx);
                    app.dialog_manager
                        .rom_verify_dialog()
                        .start_verification_game(&app.config, game);
                    self.state.navigate_to(RedesignNavTab::Verification);
                }
                if let Some(name) = action.toggle_favorite {
                    app.toggle_favorite(&name);
                    self.state.mark_sidebar_stats_dirty();
                    self.state.mark_table_dirty();
                }
            }
            RedesignScreen::Detail => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(RedesignTokens::BG_ROOT)
                            .inner_margin(0.0),
                    )
                    .show(ctx, |ui| {
                        let action = views::detail::show(ui, app, &mut self.state);
                        if action.back {
                            self.state.back_to_library();
                        }
                        if action.play
                            && let Some(idx) = self.state.detail_game_index
                        {
                            app.launch_game_at_index(idx);
                        }
                        if let Some(sw_name) = action.launch_software
                            && let Some(idx) = self.state.detail_game_index
                        {
                            app.launch_game_with_software(idx, Some(&sw_name));
                        }
                        if action.toggle_favorite
                            && let Some(idx) = self.state.detail_game_index
                            && let Some(name) = app.games.get(idx).map(|g| g.name.clone())
                        {
                            app.toggle_favorite(&name);
                            self.state.mark_sidebar_stats_dirty();
                            self.state.mark_table_dirty();
                        }
                        if action.open_properties
                            && let Some(idx) = self.state.detail_game_index
                        {
                            Self::open_properties_for_index(app, idx);
                        }
                        if action.verify
                            && let Some(idx) = self.state.detail_game_index
                            && let Some(game) = app.games.get(idx)
                        {
                            app.dialog_manager
                                .rom_verify_dialog()
                                .start_verification_game(&app.config, game);
                            self.state.navigate_to(RedesignNavTab::Verification);
                        }
                    });
            }
            RedesignScreen::Verification => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(RedesignTokens::BG_ROOT)
                            .inner_margin(0.0),
                    )
                    .show(ctx, |ui| {
                        views::verification::show(ui, app);
                    });
            }
            RedesignScreen::Settings => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(RedesignTokens::BG_ROOT)
                            .inner_margin(0.0),
                    )
                    .show(ctx, |ui| {
                        let action = views::settings::show(ui, app, &mut self.state);
                        self.apply_settings_action(ctx, app, &action);
                    });
            }
        }

        self.handle_shortcuts_with_kb(
            ctx,
            app,
            wants_kb_before_views || ctx.wants_keyboard_input(),
        );
    }

    fn apply_redesign_state_for_settings_action(
        &mut self,
        action: &views::settings::SettingsAction,
    ) {
        if action.artwork_changed || action.rescan_needed {
            self.state.artwork_loader.clear_caches();
        }
        if action.force_rescan || action.rescan_needed {
            self.state.mark_sidebar_stats_dirty();
            self.state.mark_table_dirty();
        }
    }

    fn apply_settings_action(
        &mut self,
        ctx: &egui::Context,
        app: &mut MameApp,
        action: &views::settings::SettingsAction,
    ) {
        if action.shell_changed {
            app.clear_runtime_shell_override();
        }
        if action.style_changed && app.active_ui_shell() == UiShellMode::RedesignPreview {
            // Theme cards configure the legacy shell theme. Keep the
            // redesign token palette active until the user leaves it.
            RedesignTokens::apply(ctx);
            app.theme_applied = true;
        }
        if action.artwork_changed {
            app.clear_artwork_caches();
        }
        if action.history_changed {
            app.clear_history_caches();
        }
        self.apply_redesign_state_for_settings_action(action);
        if action.force_rescan {
            app.save_config();
            app.rescan_mame_database();
        } else if action.rescan_needed {
            app.on_directories_changed();
        } else if action.save_config {
            app.save_config();
        }
        if app.active_ui_shell() != UiShellMode::RedesignPreview {
            if let Some(previous_style) = self.state.previous_style.take() {
                ctx.set_style(previous_style);
            }
            app.config.theme.apply(ctx);
            app.theme_applied = true;
            self.state.style_applied = false;
        }
    }

    fn select_and_open_detail(state: &mut RedesignState, app: &mut MameApp, idx: usize) {
        app.selected_game = Some(idx);
        if let Some(name) = app.games.get(idx).map(|g| g.name.clone()) {
            app.config.last_selected_game = Some(name.clone());
            app.config.selected_rom = Some(name);
            if app.config.preferences.auto_save {
                app.save_config();
            }
        }
        state.open_detail(idx);
    }

    fn open_properties_for_index(app: &mut MameApp, idx: usize) {
        if let Some(game) = app.games.get(idx) {
            let dialog = GamePropertiesDialog::new_with_config(Some(game), &app.config);
            app.dialog_manager.set_game_properties_dialog(Some(dialog));
            app.dialog_manager.open_dialog(DialogType::GameProperties);
        }
    }

    #[cfg(test)]
    fn handle_shortcuts(&mut self, ctx: &egui::Context, app: &mut MameApp) {
        let wants_kb = ctx.wants_keyboard_input();
        self.handle_shortcuts_with_kb(ctx, app, wants_kb);
    }

    fn handle_shortcuts_with_kb(&mut self, ctx: &egui::Context, app: &mut MameApp, wants_kb: bool) {
        if app.dialog_manager.is_any_dialog_open() {
            return;
        }

        #[derive(Clone, Copy)]
        enum FrameShortcut {
            Escape,
            Nav(KeyboardNavKey),
        }

        let mut focus_search = false;
        let mut actions: Vec<FrameShortcut> = Vec::new();

        ctx.input(|i| {
            let ctrl_f_event = i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::F,
                        pressed: true,
                        modifiers,
                        ..
                    } if (modifiers.command || modifiers.ctrl) && !modifiers.alt && !modifiers.shift
                )
            });
            if ctrl_f_event || (i.modifiers.command_only() && i.key_pressed(egui::Key::F)) {
                focus_search = true;
                return;
            }

            for event in &i.events {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    continue;
                };
                if modifiers.alt || modifiers.ctrl || modifiers.command {
                    continue;
                }
                if *key == egui::Key::Escape {
                    if !*repeat {
                        actions.push(FrameShortcut::Escape);
                    }
                    continue;
                }
                if wants_kb {
                    continue;
                }
                let nav = match key {
                    egui::Key::ArrowUp => Some(KeyboardNavKey::Up),
                    egui::Key::ArrowDown => Some(KeyboardNavKey::Down),
                    egui::Key::PageUp => Some(KeyboardNavKey::PageUp),
                    egui::Key::PageDown => Some(KeyboardNavKey::PageDown),
                    egui::Key::Enter if !*repeat => Some(KeyboardNavKey::Enter),
                    egui::Key::Space if !*repeat => Some(KeyboardNavKey::Space),
                    _ => None,
                };
                if let Some(nav_key) = nav {
                    actions.push(FrameShortcut::Nav(nav_key));
                }
            }
        });

        if focus_search {
            self.state.request_search_focus();
            self.state.screen = RedesignScreen::Library;
            ctx.request_repaint();
            return;
        }

        for shortcut in actions {
            match shortcut {
                FrameShortcut::Escape => {
                    if self.state.screen == RedesignScreen::Detail {
                        self.state.back_to_library();
                        ctx.request_repaint();
                    } else if self.state.screen == RedesignScreen::Library
                        && !self.state.search_text_buf.is_empty()
                    {
                        self.state.search_text_buf.clear();
                        app.config.filter_settings.search_text.clear();
                        app.game_index_manager.mark_cache_dirty();
                        app.game_list.invalidate_cache();
                        app.game_list_view.invalidate_cache();
                        self.state.search_debounce_deadline = None;
                        self.state.mark_table_dirty();
                        ctx.request_repaint();
                        return;
                    }
                }
                FrameShortcut::Nav(key) => {
                    if self.state.screen != RedesignScreen::Library {
                        continue;
                    }
                    if let Some(outcome) = self
                        .state
                        .apply_library_keyboard_nav(key, app.selected_game)
                    {
                        match outcome {
                            LibraryNavOutcome::SelectionMoved { game_index, .. } => {
                                app.selected_game = Some(game_index);
                                ctx.request_repaint();
                            }
                            LibraryNavOutcome::LaunchGame(game_index) => {
                                app.selected_game = Some(game_index);
                                app.launch_game_at_index(game_index);
                            }
                            LibraryNavOutcome::OpenDetail(game_index) => {
                                Self::select_and_open_detail(&mut self.state, app, game_index);
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::{
        KeyboardNavKey, LibraryNavOutcome, RedesignScreen, RedesignState, TableRow,
    };

    #[test]
    fn keyboard_nav_moves_selection_opens_detail_with_space_and_launches_with_enter() {
        let mut state = RedesignState::default();
        state.table_rows = vec![
            TableRow::Parent {
                index: 0,
                clone_count: 1,
            },
            TableRow::Clone { index: 1 },
            TableRow::Parent {
                index: 2,
                clone_count: 0,
            },
        ];

        // First Down selects row 0 (puckman).
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::Down, None),
            Some(LibraryNavOutcome::SelectionMoved {
                row: 0,
                game_index: 0,
            })
        );
        assert!(state.scroll_to_selected_row);

        // Second Down selects row 1 (clone pacman).
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::Down, Some(0)),
            Some(LibraryNavOutcome::SelectionMoved {
                row: 1,
                game_index: 1,
            })
        );

        // Space opens Detail for row 1 (pacman).
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::Space, Some(1)),
            Some(LibraryNavOutcome::OpenDetail(1))
        );
        state.open_detail(1);
        assert_eq!(state.screen, RedesignScreen::Detail);

        // Esc returns to Library preserving selection (row 1).
        state.back_to_library();
        assert_eq!(state.screen, RedesignScreen::Library);
        assert_eq!(state.selected_row, Some(1));

        // Enter launches preserved selection (pacman).
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::Enter, Some(1)),
            Some(LibraryNavOutcome::LaunchGame(1))
        );

        // Up returns to row 0, PageDown jumps to last row.
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::Up, Some(1)),
            Some(LibraryNavOutcome::SelectionMoved {
                row: 0,
                game_index: 0,
            })
        );
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::PageDown, Some(0)),
            Some(LibraryNavOutcome::SelectionMoved {
                row: 2,
                game_index: 2,
            })
        );
        assert_eq!(
            state.apply_library_keyboard_nav(KeyboardNavKey::PageUp, Some(2)),
            Some(LibraryNavOutcome::SelectionMoved {
                row: 0,
                game_index: 0,
            })
        );
    }

    #[test]
    fn ctrl_f_same_frame_press_and_release_focuses_search() {
        use super::RedesignShell;
        use crate::app::MameApp;
        use crate::models::AppConfig;
        use eframe::egui;

        let ctx = egui::Context::default();
        let mut app = MameApp::build_app(AppConfig::default(), None);
        let mut shell = RedesignShell::default();
        shell.state.screen = RedesignScreen::Settings;

        let raw_input = egui::RawInput {
            events: vec![
                egui::Event::Key {
                    key: egui::Key::F,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                },
                egui::Event::Key {
                    key: egui::Key::F,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            modifiers: egui::Modifiers::NONE,
            ..Default::default()
        };

        let _ = ctx.run(raw_input, |ctx| {
            shell.handle_shortcuts(ctx, &mut app);
        });

        assert!(shell.state.take_search_focus_request());
        assert_eq!(shell.state.screen, RedesignScreen::Library);
    }

    #[test]
    fn escape_only_clears_search_on_library_screen() {
        use super::RedesignShell;
        use crate::app::MameApp;
        use crate::models::AppConfig;
        use eframe::egui;

        let ctx = egui::Context::default();
        let mut app = MameApp::build_app(AppConfig::default(), None);
        let mut shell = RedesignShell::default();
        shell.state.search_text_buf = "pacman".to_string();
        app.config.filter_settings.search_text = "pacman".to_string();

        let esc_input = || egui::RawInput {
            events: vec![
                egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };

        for screen in [RedesignScreen::Settings, RedesignScreen::Verification] {
            shell.state.screen = screen;
            let _ = ctx.run(esc_input(), |ctx| {
                shell.handle_shortcuts(ctx, &mut app);
            });
            assert_eq!(shell.state.search_text_buf, "pacman");
            assert_eq!(app.config.filter_settings.search_text, "pacman");
        }

        shell.state.screen = RedesignScreen::Library;
        let _ = ctx.run(esc_input(), |ctx| {
            shell.handle_shortcuts(ctx, &mut app);
        });
        assert!(shell.state.search_text_buf.is_empty());
        assert!(app.config.filter_settings.search_text.is_empty());
    }

    #[test]
    fn settings_action_clears_redesign_artwork_caches_when_shell_is_taken() {
        use super::super::views::settings::SettingsAction;
        use crate::app::MameApp;
        use crate::models::AppConfig;
        use crate::ui::panels::artwork_loader::ArtworkType;
        use eframe::egui;
        use image::{ImageBuffer, ImageFormat, Rgba};
        use std::time::{Duration, Instant};
        use tempfile::TempDir;

        let tmp = TempDir::new().unwrap();
        let snap_dir = tmp.path().join("snap");
        std::fs::create_dir_all(&snap_dir).unwrap();
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_fn(4, 4, |_, _| Rgba([255, 0, 0, 255]));
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut png_bytes, ImageFormat::Png)
            .unwrap();
        std::fs::write(snap_dir.join("puckman.png"), png_bytes.into_inner()).unwrap();

        let ctx = egui::Context::default();
        let mut app = MameApp::build_app(AppConfig::default(), None);
        // Mirror MameApp::update, which takes `redesign_shell` during `shell.show`.
        let mut shell = app
            .redesign_shell
            .take()
            .expect("redesign_shell should be initialized");
        assert!(app.redesign_shell.is_none());

        let mut missing_cfg = AppConfig::default();
        missing_cfg.snap_path = Some(tmp.path().join("missing_snap"));
        let mut present_cfg = AppConfig::default();
        present_cfg.snap_path = Some(snap_dir.clone());
        present_cfg.cabinet_path = Some(snap_dir.clone());

        let populate_caches = |shell: &mut super::RedesignShell| {
            assert!(
                shell
                    .state
                    .artwork_loader
                    .load_artwork(&ctx, "missing_game", ArtworkType::Screenshot, &missing_cfg)
                    .is_none()
            );
            assert!(
                shell
                    .state
                    .artwork_loader
                    .is_missed("missing_game", ArtworkType::Screenshot)
            );

            let deadline = Instant::now() + Duration::from_secs(5);
            let mut loaded = false;
            while Instant::now() < deadline {
                if shell
                    .state
                    .artwork_loader
                    .load_artwork(&ctx, "puckman", ArtworkType::Cabinet, &present_cfg)
                    .is_some()
                {
                    loaded = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(loaded, "expected sample PNG to decode into texture_cache");
            assert_eq!(shell.state.artwork_loader.cached_texture_count(), 1);
        };

        // 1. artwork_changed clears redesign artwork_loader caches even while app.redesign_shell is None.
        populate_caches(&mut shell);
        shell.apply_settings_action(
            &ctx,
            &mut app,
            &SettingsAction {
                artwork_changed: true,
                ..Default::default()
            },
        );
        assert!(
            !shell
                .state
                .artwork_loader
                .is_missed("missing_game", ArtworkType::Screenshot)
        );
        assert_eq!(shell.state.artwork_loader.cached_texture_count(), 0);

        // 2. rescan_needed also clears redesign artwork_loader caches and marks stats/table dirty.
        populate_caches(&mut shell);
        shell.state.sidebar_stats_dirty = false;
        shell.state.table_rows_dirty = false;
        shell.apply_redesign_state_for_settings_action(&SettingsAction {
            rescan_needed: true,
            ..Default::default()
        });
        assert!(
            !shell
                .state
                .artwork_loader
                .is_missed("missing_game", ArtworkType::Screenshot)
        );
        assert_eq!(shell.state.artwork_loader.cached_texture_count(), 0);
        assert!(shell.state.sidebar_stats_dirty);
        assert!(shell.state.table_rows_dirty);
    }

    #[test]
    fn handle_shortcuts_processes_multiple_ordered_keys_in_single_frame() {
        use super::RedesignShell;
        use crate::app::MameApp;
        use crate::models::{AppConfig, Game};
        use eframe::egui;

        let tap_key = |key: egui::Key| {
            [
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };

        let ctx = egui::Context::default();
        let mut config = AppConfig::default();
        config.preferences.auto_save = false;
        let mut app = MameApp::build_app(config, None);
        app.games = vec![
            Game {
                name: "puckman".to_string(),
                description: "Puck Man".to_string(),
                ..Default::default()
            },
            Game {
                name: "pacman".to_string(),
                description: "Pac-Man".to_string(),
                parent: Some("puckman".to_string()),
                is_clone: true,
                ..Default::default()
            },
        ];

        let mut shell = RedesignShell::default();
        shell.state.screen = RedesignScreen::Library;
        shell.state.table_rows = vec![
            TableRow::Parent {
                index: 0,
                clone_count: 1,
            },
            TableRow::Clone { index: 1 },
        ];
        shell.state.selected_row = None;
        app.selected_game = None;

        // 1. [ArrowDown, ArrowDown, Enter] in a single frame navigates to row 1 (pacman) and launches it.
        let raw_down_down_enter = egui::RawInput {
            events: [
                tap_key(egui::Key::ArrowDown),
                tap_key(egui::Key::ArrowDown),
                tap_key(egui::Key::Enter),
            ]
            .concat(),
            ..Default::default()
        };
        let _ = ctx.run(raw_down_down_enter, |ctx| {
            shell.handle_shortcuts(ctx, &mut app);
        });
        assert_eq!(shell.state.selected_row, Some(1));
        assert_eq!(app.selected_game, Some(1));
        assert_eq!(
            app.last_launch_error.as_ref().map(|(n, _)| n.as_str()),
            Some("pacman")
        );

        // 2. [Space, Enter] in a single frame opens Detail and prevents trailing Enter from launching.
        app.last_launch_error = None;
        shell.state.screen = RedesignScreen::Library;
        shell.state.selected_row = Some(0);
        app.selected_game = Some(0);
        let raw_space_enter = egui::RawInput {
            events: [tap_key(egui::Key::Space), tap_key(egui::Key::Enter)].concat(),
            ..Default::default()
        };
        let _ = ctx.run(raw_space_enter, |ctx| {
            shell.handle_shortcuts(ctx, &mut app);
        });
        assert_eq!(shell.state.screen, RedesignScreen::Detail);
        assert_eq!(shell.state.detail_game_index, Some(0));
        assert!(app.last_launch_error.is_none());

        // 3. [Escape, ArrowDown] from Detail transitions Detail -> Library and moves selection.
        let raw_esc_down = egui::RawInput {
            events: [tap_key(egui::Key::Escape), tap_key(egui::Key::ArrowDown)].concat(),
            ..Default::default()
        };
        let _ = ctx.run(raw_esc_down, |ctx| {
            shell.handle_shortcuts(ctx, &mut app);
        });
        assert_eq!(shell.state.screen, RedesignScreen::Library);
        assert_eq!(shell.state.selected_row, Some(1));
        assert_eq!(app.selected_game, Some(1));

        // 4. [Escape, ArrowDown] on Library with non-empty search clears search and halts stale-table nav.
        shell.state.search_text_buf = "pac".to_string();
        app.config.filter_settings.search_text = "pac".to_string();
        shell.state.selected_row = Some(0);
        app.selected_game = Some(0);
        let raw_esc_clear_down = egui::RawInput {
            events: [tap_key(egui::Key::Escape), tap_key(egui::Key::ArrowDown)].concat(),
            ..Default::default()
        };
        let _ = ctx.run(raw_esc_clear_down, |ctx| {
            shell.handle_shortcuts(ctx, &mut app);
        });
        assert!(shell.state.search_text_buf.is_empty());
        assert!(app.config.filter_settings.search_text.is_empty());
        assert_eq!(shell.state.selected_row, Some(0));
        assert_eq!(app.selected_game, Some(0));
    }

    #[test]
    fn redesign_shell_show_does_not_bypass_wants_kb_on_enter_in_search() {
        use super::RedesignShell;
        use crate::app::MameApp;
        use crate::models::{AppConfig, Game};
        use eframe::egui;

        let tap_key = |key: egui::Key| {
            [
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };

        let ctx = egui::Context::default();
        super::super::fonts::install(&ctx);
        let mut config = AppConfig::default();
        config.preferences.auto_save = false;
        let mut app = MameApp::build_app(config, None);
        app.games = vec![
            Game {
                name: "dkong".to_string(),
                description: "Donkey Kong".to_string(),
                ..Default::default()
            },
            Game {
                name: "galaga".to_string(),
                description: "Galaga".to_string(),
                ..Default::default()
            },
            Game {
                name: "puckman".to_string(),
                description: "Puck Man".to_string(),
                ..Default::default()
            },
            Game {
                name: "pacman".to_string(),
                description: "Pac-Man".to_string(),
                parent: Some("puckman".to_string()),
                is_clone: true,
                ..Default::default()
            },
        ];
        app.build_game_index();
        app.selected_game = Some(0);

        let mut shell = RedesignShell::default();
        let run_shell_frame =
            |shell: &mut RedesignShell, app: &mut MameApp, events: Vec<egui::Event>| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::pos2(0.0, 0.0),
                            egui::vec2(1200.0, 800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| shell.show(ctx, app),
                );
            };

        // Initial frames populate table_rows and select row 0.
        for _ in 0..3 {
            run_shell_frame(&mut shell, &mut app, Vec::new());
        }
        let initial_row = shell.state.selected_row;
        assert!(initial_row.is_some());

        let focus_search = |shell: &mut RedesignShell, app: &mut MameApp| {
            run_shell_frame(
                shell,
                app,
                vec![
                    egui::Event::Key {
                        key: egui::Key::F,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::CTRL,
                    },
                    egui::Event::Key {
                        key: egui::Key::F,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_shell_frame(shell, app, Vec::new());
            assert!(
                ctx.wants_keyboard_input(),
                "search TextEdit must have focus after Ctrl+F"
            );
        };

        // 1. Pressing Enter alone while search TextEdit has focus must NOT launch a game
        //    even though TextEdit::singleline surrenders focus mid-frame.
        focus_search(&mut shell, &mut app);
        run_shell_frame(&mut shell, &mut app, tap_key(egui::Key::Enter).to_vec());
        assert!(
            app.last_launch_error.is_none(),
            "Enter while search TextEdit had focus must not launch: {:?}",
            app.last_launch_error
        );
        assert_eq!(shell.state.screen, RedesignScreen::Library);
        assert_eq!(shell.state.selected_row, initial_row);

        // 2. Pressing [ArrowDown, Space, Enter] in a single frame while search TextEdit
        //    has focus must NOT navigate, open Detail, or launch a game.
        focus_search(&mut shell, &mut app);
        run_shell_frame(
            &mut shell,
            &mut app,
            [
                tap_key(egui::Key::ArrowDown),
                tap_key(egui::Key::Space),
                tap_key(egui::Key::Enter),
            ]
            .concat(),
        );
        assert!(app.last_launch_error.is_none());
        assert_eq!(shell.state.screen, RedesignScreen::Library);
        assert_eq!(shell.state.selected_row, initial_row);

        // 3. Once search is unfocused, Escape (after typing) clears search and subsequent Enter
        //    from Library launches the selected game normally.
        focus_search(&mut shell, &mut app);
        run_shell_frame(
            &mut shell,
            &mut app,
            vec![egui::Event::Text("gal".to_string())],
        );
        assert_eq!(shell.state.search_text_buf, "gal");
        run_shell_frame(&mut shell, &mut app, tap_key(egui::Key::Escape).to_vec());
        run_shell_frame(&mut shell, &mut app, Vec::new());
        assert!(shell.state.search_text_buf.is_empty());
        assert!(!ctx.wants_keyboard_input());

        run_shell_frame(&mut shell, &mut app, tap_key(egui::Key::Enter).to_vec());
        assert!(
            app.last_launch_error.is_some(),
            "Enter after search unfocused must still launch the selected game"
        );
    }
}
