// src/ui/dialogs/preferences.rs
use crate::models::{Preferences, Theme, UiShellMode};
use crate::ui::components::steam_ui::SteamUi;
use eframe::egui;

#[derive(Default)]
pub struct PreferencesDialog {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesOutcome {
    Open,
    Saved,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PreferencesTab {
    General,
    Display,
}

#[derive(Clone)]
struct PreferencesDraft {
    draft_prefs: Preferences,
    draft_theme: Theme,
    /// The theme in use when the dialog opened.
    original_theme: Theme,
}

impl PreferencesDialog {
    fn draft_id() -> egui::Id {
        egui::Id::new("preferences_dialog_draft")
    }

    /// The other theme picked in the open dialog, and not yet accepted with `OK`.
    pub fn previewed_theme(ctx: &egui::Context) -> Option<Theme> {
        ctx.data(|d| d.get_temp::<PreferencesDraft>(Self::draft_id()))
            .filter(|draft| draft.draft_theme != draft.original_theme)
            .map(|draft| draft.draft_theme)
    }

    /// Display the preferences dialog with tabs (compatibility wrapper).
    pub fn show(
        ctx: &egui::Context,
        prefs: &mut Preferences,
        theme: &mut Theme,
        open: &mut bool,
        has_catver_ini: bool,
    ) {
        let _ = Self::show_transactional(ctx, prefs, theme, open, has_catver_ini);
    }

    /// Transactional preferences dialog: edits a draft and commits ONLY on `OK`.
    /// `Cancel` and window `X` discard all changes. While the dialog is open, the
    /// main window shows the theme picked in it: see [`Self::previewed_theme`].
    pub fn show_transactional(
        ctx: &egui::Context,
        prefs: &mut Preferences,
        theme: &mut Theme,
        open: &mut bool,
        has_catver_ini: bool,
    ) -> PreferencesOutcome {
        let previous_style = (*ctx.style()).clone();
        SteamUi::apply(ctx);

        let tab_id = egui::Id::new("preferences_dialog_state");
        let draft_id = Self::draft_id();

        let mut selected_tab = ctx.data_mut(|d| {
            d.get_temp::<PreferencesTab>(tab_id)
                .unwrap_or(PreferencesTab::General)
        });

        let mut draft = ctx.data_mut(|d| {
            d.get_temp::<PreferencesDraft>(draft_id)
                .unwrap_or_else(|| PreferencesDraft {
                    draft_prefs: prefs.clone(),
                    draft_theme: theme.clone(),
                    original_theme: theme.clone(),
                })
        });

        let mut ok_clicked = false;
        let mut cancel_clicked = false;

        let screen_rect = ctx.screen_rect();
        let avail_rect = ctx.available_rect();
        let max_win_width = (screen_rect.width() - 32.0).max(360.0);
        let max_win_height = (avail_rect.height().min(screen_rect.height()) - 96.0).max(260.0);
        let default_win_width = 860.0_f32.min(max_win_width);
        let default_win_height = 680.0_f32.min(max_win_height);
        let min_win_width = 740.0_f32.min(max_win_width);
        let min_win_height = 560.0_f32.min(max_win_height);

        egui::Window::new("Preferences")
            .default_size([default_win_width, default_win_height])
            .min_size([min_win_width, min_win_height])
            .max_height(max_win_height)
            .frame(SteamUi::window_frame())
            .open(open)
            .show(ctx, |ui| {
                let body_height = (ui.available_height() - SteamUi::FOOTER_HEIGHT).max(180.0);

                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), body_height),
                    egui::Layout::left_to_right(egui::Align::TOP),
                    |ui| {
                        SteamUi::sidebar_column(ui, 208.0, body_height, |ui| {
                            ui.label(SteamUi::section_title("Sections"));
                            ui.add_space(10.0);

                            if SteamUi::sidebar_button(
                                ui,
                                "General",
                                selected_tab == PreferencesTab::General,
                            )
                            .clicked()
                            {
                                selected_tab = PreferencesTab::General;
                                ctx.data_mut(|d| d.insert_temp(tab_id, selected_tab));
                            }
                            ui.add_space(6.0);
                            if SteamUi::sidebar_button(
                                ui,
                                "Display",
                                selected_tab == PreferencesTab::Display,
                            )
                            .clicked()
                            {
                                selected_tab = PreferencesTab::Display;
                                ctx.data_mut(|d| d.insert_temp(tab_id, selected_tab));
                            }
                        });

                        ui.add_space(SteamUi::COLUMN_GAP);

                        SteamUi::content_column(ui, body_height, |ui| match selected_tab {
                            PreferencesTab::General => {
                                SteamUi::page_header(
                                    ui,
                                    "General",
                                    "Startup behavior, game list columns, and language",
                                );
                                let scroll_height = ui.available_height();
                                SteamUi::scroll_content(ui, scroll_height, |ui| {
                                    Self::show_general_tab_static(
                                        ui,
                                        &mut draft.draft_prefs,
                                        has_catver_ini,
                                    );
                                });
                            }
                            PreferencesTab::Display => {
                                SteamUi::page_header(
                                    ui,
                                    "Display",
                                    "Theme, window, notification, and rendering preferences",
                                );
                                let scroll_height = ui.available_height();
                                SteamUi::scroll_content(ui, scroll_height, |ui| {
                                    Self::show_display_tab_static(
                                        ui,
                                        &mut draft.draft_prefs,
                                        &mut draft.draft_theme,
                                        ctx,
                                    );
                                });
                            }
                        });
                    },
                );

                ui.add_space(12.0);
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("OK").clicked() {
                        ok_clicked = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel_clicked = true;
                    }
                });
            });

        // The main window applies the selected theme itself, every frame: the
        // draft one while this dialog is open. The dialog's own style must not
        // leak into it.
        ctx.set_style(previous_style);

        let outcome = if ok_clicked {
            PreferencesOutcome::Saved
        } else if cancel_clicked || !*open {
            PreferencesOutcome::Cancelled
        } else {
            ctx.data_mut(|d| d.insert_temp(draft_id, draft));
            return PreferencesOutcome::Open;
        };
        if ok_clicked {
            // The interface size is not edited here, and may have been changed
            // from the keyboard since the draft was made.
            let ui_scale = prefs.ui_scale;
            *prefs = draft.draft_prefs;
            prefs.ui_scale = ui_scale;
            *theme = draft.draft_theme;
        }
        *open = false;
        ctx.data_mut(|d| d.remove::<PreferencesDraft>(draft_id));
        ctx.request_repaint();
        outcome
    }

    fn show_general_tab_static(ui: &mut egui::Ui, prefs: &mut Preferences, has_catver_ini: bool) {
        // General preferences section
        SteamUi::panel(ui, |ui| {
            ui.label(SteamUi::section_title("General Settings"));
            ui.add_space(4.0);
            ui.checkbox(
                &mut prefs.search_new_games,
                "Search for new games at startup",
            );
            ui.checkbox(
                &mut prefs.version_mismatch_warning,
                "Enable version mismatch warning",
            );
            ui.checkbox(&mut prefs.use_mame_defaults, "Use MAME default options");
            ui.checkbox(
                &mut prefs.joystick_selection,
                "Allow game selection with a joystick",
            );
            ui.checkbox(&mut prefs.auto_save, "Auto-save configuration changes");
            ui.checkbox(&mut prefs.confirm_exit, "Confirm before exiting");
        });

        ui.add_space(SteamUi::SECTION_GAP);

        // Visible columns configuration
        SteamUi::panel(ui, |ui| {
            ui.label(SteamUi::section_title("Visible Columns in Game List"));
            ui.label(SteamUi::subtitle("Choose which columns to display"));
            ui.add_space(8.0);

            // Create two columns for better layout
            ui.columns(2, |columns| {
                // First column
                columns[0].checkbox(&mut prefs.visible_columns.game_name, "Game Name");
                columns[0].checkbox(&mut prefs.visible_columns.play_count, "Play Count");
                columns[0].checkbox(&mut prefs.visible_columns.manufacturer, "Manufacturer");
                columns[0].checkbox(&mut prefs.visible_columns.year, "Year");

                // Second column
                columns[1].checkbox(&mut prefs.visible_columns.driver, "Driver");
                columns[1].checkbox(&mut prefs.visible_columns.driver_status, "Driver Status");

                // Category checkbox - disabled if no catver.ini configured
                columns[1].add_enabled_ui(has_catver_ini, |ui| {
                    ui.checkbox(&mut prefs.visible_columns.category, "Category");
                });

                columns[1].checkbox(&mut prefs.visible_columns.rom, "ROM");
                columns[1].checkbox(&mut prefs.visible_columns.chd, "CHD");
            });

            // Add note about category column requirement
            ui.add_space(5.0);
            if !has_catver_ini {
                ui.colored_label(
                    SteamUi::WARNING,
                    "Category column is disabled. Configure catver.ini in Directories to enable it."
                );
            } else {
                ui.colored_label(
                    SteamUi::SUCCESS,
                    "Category column is available because catver.ini is configured.",
                );
            }
        });

        ui.add_space(12.0);

        // Language selection
        SteamUi::panel(ui, |ui| {
            ui.label(SteamUi::section_title("Language"));
            ui.horizontal(|ui| {
                ui.label("Interface language:");
                egui::ComboBox::from_id_salt("preferences_language")
                    .selected_text(&prefs.language)
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut prefs.language, "English".to_string(), "English");
                        ui.selectable_value(&mut prefs.language, "Spanish".to_string(), "Spanish");
                        ui.selectable_value(&mut prefs.language, "French".to_string(), "French");
                        ui.selectable_value(&mut prefs.language, "German".to_string(), "German");
                        ui.selectable_value(&mut prefs.language, "Italian".to_string(), "Italian");
                        ui.selectable_value(
                            &mut prefs.language,
                            "Japanese".to_string(),
                            "Japanese",
                        );
                    });
            });
        });
    }

    fn show_display_tab_static(
        ui: &mut egui::Ui,
        prefs: &mut Preferences,
        theme: &mut Theme,
        ctx: &egui::Context,
    ) {
        // Display preferences
        SteamUi::panel(ui, |ui| {
            ui.label(SteamUi::section_title("Display Settings"));
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label("Clone color:");
                ui.color_edit_button_rgb(&mut prefs.clone_color);
            });

            ui.checkbox(&mut prefs.show_fps, "Show FPS counter");

            ui.add_space(8.0);
            ui.label(SteamUi::section_title("UI shell"));
            ui.label(SteamUi::subtitle(
                "Choose the interface layout. Redesign preview is experimental — switch back anytime.",
            ));
            for mode in [
                UiShellMode::LegacyDock,
                UiShellMode::LegacyClassic,
                UiShellMode::RedesignPreview,
            ] {
                if ui
                    .radio(prefs.ui_shell == mode, mode.display_name())
                    .clicked()
                {
                    prefs.ui_shell = mode;
                    prefs.use_dock_layout = mode == UiShellMode::LegacyDock;
                }
                ui.label(SteamUi::muted(mode.description()));
            }

            ui.checkbox(
                &mut prefs.enable_toast_notifications,
                "Enable toast notifications",
            );
            ui.checkbox(&mut prefs.fullscreen, "Start in fullscreen mode");
            ui.checkbox(&mut prefs.vsync, "Enable V-Sync");

            ui.horizontal(|ui| {
                ui.label("Window Width:");
                ui.add(
                    egui::DragValue::new(&mut prefs.window_width)
                        .speed(10.0)
                        .range(640.0..=3840.0),
                );
            });

            ui.horizontal(|ui| {
                ui.label("Window Height:");
                ui.add(
                    egui::DragValue::new(&mut prefs.window_height)
                        .speed(10.0)
                        .range(480.0..=2160.0),
                );
            });
        });

        ui.add_space(12.0);

        // Theme selection
        SteamUi::panel(ui, |ui| {
            ui.label(SteamUi::section_title("Theme Selection"));
            ui.label(SteamUi::subtitle("Choose your preferred visual theme"));

            // Show current theme preview
            ui.horizontal(|ui| {
                ui.label("Current theme:");
                ui.colored_label(SteamUi::ACCENT, theme.display_name());
            });

            ui.add_space(5.0);

            // Create a grid layout for theme selection
            ui.columns(2, |columns| {
                let themes = [
                    Theme::ModernSpacious,
                    Theme::DarkBlue,
                    Theme::DarkGrey,
                    Theme::ArcadePurple,
                    Theme::LightClassic,
                    Theme::NeonGreen,
                    Theme::SunsetOrange,
                    Theme::OceanBlue,
                    Theme::MidnightBlack,
                    Theme::ForestGreen,
                    Theme::RetroAmber,
                ];

                for (i, theme_option) in themes.iter().enumerate() {
                    let column = i % 2;
                    let is_selected = *theme_option == *theme;

                    columns[column].horizontal(|ui| {
                        if ui.radio(is_selected, theme_option.display_name()).clicked() {
                            *theme = theme_option.clone();
                            ctx.request_repaint();
                        }
                    });
                }
            });
        });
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
        // Find the small 'X' stroke (two diagonal LineSegment/Path shapes in the top-right title bar)
        let title_y = output.shapes.iter().find_map(|c| {
            fn find_title_y(s: &egui::epaint::Shape) -> Option<f32> {
                match s {
                    egui::epaint::Shape::Text(t) if t.galley.text() == "Preferences" => {
                        Some(t.pos.y)
                    }
                    egui::epaint::Shape::Vec(v) => v.iter().find_map(find_title_y),
                    _ => None,
                }
            }
            find_title_y(&c.shape)
        })?;

        let mut close_xs: Vec<(f32, f32)> = Vec::new();
        fn collect_title_strokes(s: &egui::epaint::Shape, title_y: f32, out: &mut Vec<(f32, f32)>) {
            match s {
                egui::epaint::Shape::LineSegment { points, .. } => {
                    let cy = (points[0].y + points[1].y) * 0.5;
                    let cx = (points[0].x + points[1].x) * 0.5;
                    if (cy - (title_y + 8.0)).abs() < 20.0
                        && (points[0].x - points[1].x).abs() < 20.0
                    {
                        out.push((cx, cy));
                    }
                }
                egui::epaint::Shape::Path(p) if p.points.len() == 2 => {
                    let cy = (p.points[0].y + p.points[1].y) * 0.5;
                    let cx = (p.points[0].x + p.points[1].x) * 0.5;
                    if (cy - (title_y + 8.0)).abs() < 20.0
                        && (p.points[0].x - p.points[1].x).abs() < 20.0
                    {
                        out.push((cx, cy));
                    }
                }
                egui::epaint::Shape::Vec(v) => {
                    for child in v {
                        collect_title_strokes(child, title_y, out);
                    }
                }
                _ => {}
            }
        }
        for c in &output.shapes {
            collect_title_strokes(&c.shape, title_y, &mut close_xs);
        }
        close_xs
            .into_iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(x, y)| egui::pos2(x, y))
    }

    fn run_frames(
        ctx: &egui::Context,
        prefs: &mut Preferences,
        theme: &mut Theme,
        open: &mut bool,
        frames: usize,
    ) -> egui::FullOutput {
        let mut out = egui::FullOutput::default();
        for _ in 0..frames {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1280.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let _ = PreferencesDialog::show_transactional(ctx, prefs, theme, open, false);
                },
            );
        }
        out
    }

    fn click_at(
        ctx: &egui::Context,
        pos: egui::Pos2,
        prefs: &mut Preferences,
        theme: &mut Theme,
        open: &mut bool,
    ) -> PreferencesOutcome {
        let mut outcome = PreferencesOutcome::Open;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1280.0, 900.0),
                )),
                events: vec![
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
                ],
                ..Default::default()
            },
            |ctx| {
                outcome = PreferencesDialog::show_transactional(ctx, prefs, theme, open, false);
            },
        );
        outcome
    }

    #[test]
    fn preferences_draft_cancel_and_x_rollback_without_saving() {
        let ctx = egui::Context::default();
        let mut prefs = Preferences {
            confirm_exit: true,
            ..Default::default()
        };
        let mut theme = Theme::ModernSpacious;
        let mut open = true;

        // Warm up 2 frames so egui::Window finishes auto-layout
        let out = run_frames(&ctx, &mut prefs, &mut theme, &mut open, 2);

        // Toggle "Confirm before exiting" on draft
        let toggle_pos =
            find_text_center(&out, "Confirm before exiting").expect("confirm_exit checkbox");
        let _ = click_at(&ctx, toggle_pos, &mut prefs, &mut theme, &mut open);
        // External prefs must NOT have mutated yet while dialog is open!
        assert!(prefs.confirm_exit);

        // Switch to Display tab, scroll down to Theme Selection, and pick Dark Blue theme
        let display_tab_pos = find_text_center(&out, "Display").expect("Display tab");
        let _ = click_at(&ctx, display_tab_pos, &mut prefs, &mut theme, &mut open);

        let mut out_disp = run_frames(&ctx, &mut prefs, &mut theme, &mut open, 2);
        let content_center = find_text_center(&out_disp, "Display Settings")
            .unwrap_or_else(|| egui::pos2(700.0, 400.0));
        for _ in 0..3 {
            out_disp = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1280.0, 900.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(content_center),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -300.0),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    let _ = PreferencesDialog::show_transactional(
                        ctx, &mut prefs, &mut theme, &mut open, false,
                    );
                },
            );
        }

        // Confirm Theme::ModernSpacious is present in the Display tab selector
        assert!(
            find_text_center(&out_disp, "Modern Spacious").is_some(),
            "Theme::ModernSpacious must be listed in theme selector"
        );
        let dark_blue_pos = find_text_center(&out_disp, "Dark Blue").expect("Dark Blue radio");
        let _ = click_at(&ctx, dark_blue_pos, &mut prefs, &mut theme, &mut open);
        // External theme must NOT have mutated yet!
        assert_eq!(theme, Theme::ModernSpacious);
        // The main window shows it already, and the dialog keeps its own style.
        assert_eq!(
            PreferencesDialog::previewed_theme(&ctx),
            Some(Theme::DarkBlue)
        );

        // Click Cancel -> must rollback without touching prefs or theme
        let cancel_pos = find_text_center(&out_disp, "Cancel").expect("Cancel button");
        let outcome = click_at(&ctx, cancel_pos, &mut prefs, &mut theme, &mut open);
        assert_eq!(outcome, PreferencesOutcome::Cancelled);
        assert!(!open);
        assert!(prefs.confirm_exit);
        assert_eq!(theme, Theme::ModernSpacious);
        assert_eq!(PreferencesDialog::previewed_theme(&ctx), None);

        // Re-open in a clean frame pass, toggle confirm_exit, and click OK -> must commit and return Saved
        let ctx_ok = egui::Context::default();
        open = true;
        let out_gen = run_frames(&ctx_ok, &mut prefs, &mut theme, &mut open, 2);
        let toggle2 =
            find_text_center(&out_gen, "Confirm before exiting").expect("confirm_exit checkbox");
        let _ = click_at(&ctx_ok, toggle2, &mut prefs, &mut theme, &mut open);
        let out_after_toggle = run_frames(&ctx_ok, &mut prefs, &mut theme, &mut open, 2);
        let ok_pos = find_text_center(&out_after_toggle, "OK").expect("OK button");
        let outcome_ok = click_at(&ctx_ok, ok_pos, &mut prefs, &mut theme, &mut open);
        assert_eq!(outcome_ok, PreferencesOutcome::Saved);
        assert!(!open);
        assert!(!prefs.confirm_exit);
    }

    #[test]
    fn preferences_x_close_rolls_back_without_saving() {
        let ctx = egui::Context::default();
        let mut prefs = Preferences {
            confirm_exit: true,
            ..Default::default()
        };
        let mut theme = Theme::DarkBlue;
        let mut open = true;

        let out = run_frames(&ctx, &mut prefs, &mut theme, &mut open, 2);

        let toggle =
            find_text_center(&out, "Confirm before exiting").expect("confirm_exit checkbox");
        let _ = click_at(&ctx, toggle, &mut prefs, &mut theme, &mut open);
        assert!(prefs.confirm_exit);

        let x_pos = find_window_close_center(&out).expect("window close button");
        let outcome = click_at(&ctx, x_pos, &mut prefs, &mut theme, &mut open);
        assert_eq!(outcome, PreferencesOutcome::Cancelled);
        assert!(!open);
        assert!(prefs.confirm_exit);
        assert_eq!(theme, Theme::DarkBlue);
    }

    #[test]
    fn preferences_footer_fits_inside_1280x720_with_legacy_chrome() {
        let ctx = egui::Context::default();
        let mut prefs = Preferences::default();
        let mut theme = Theme::DarkBlue;
        let mut open = true;
        let mut out = egui::FullOutput::default();

        for _ in 0..3 {
            out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1280.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    // Simulate LegacyClassic top menu/toolbar + side panels + bottom status bar panels
                    egui::TopBottomPanel::top("test_menu_toolbar")
                        .exact_height(74.0)
                        .show(ctx, |_| {});
                    egui::SidePanel::left("test_left")
                        .exact_width(280.0)
                        .show(ctx, |_| {});
                    egui::SidePanel::right("test_right")
                        .exact_width(350.0)
                        .show(ctx, |_| {});
                    egui::TopBottomPanel::bottom("test_status")
                        .exact_height(40.0)
                        .show(ctx, |_| {});
                    let _ = PreferencesDialog::show_transactional(
                        ctx, &mut prefs, &mut theme, &mut open, false,
                    );
                },
            );
        }

        for label in ["Search for new games at startup", "OK", "Cancel"] {
            let pos = find_text_center(&out, label)
                .unwrap_or_else(|| panic!("button/control '{label}' must be rendered"));
            assert!(
                pos.y > 74.0 && pos.y < 680.0,
                "footer button '{label}' at y={} overflows 1280x720 legacy workspace (74..680)",
                pos.y
            );
        }
    }
}
