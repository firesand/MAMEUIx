use super::super::fonts;
use super::super::state::{DetailTab, RedesignState};
use super::super::tokens::RedesignTokens;
use super::super::widgets::{accent_button, card_frame, secondary_button, status_dot, text_link};
use crate::app::MameApp;
use crate::models::{AppConfig, Game, GameIndex, GameStats, RomStatus};
use crate::ui::components::rom_info::RomInfoDialog;
use crate::ui::panels::artwork_loader::{ArtworkLoader, ArtworkType};
use eframe::egui;
use std::path::{Path, PathBuf};

const NARROW_BREAKPOINT: f32 = 720.0;
const MEDIA_RAIL_WIDTH: f32 = 340.0;
const CONTENT_GAP: f32 = 20.0;
const THUMBNAIL_GAP: f32 = 10.0;

pub struct DetailAction {
    pub back: bool,
    pub play: bool,
    pub toggle_favorite: bool,
    pub verify: bool,
    pub open_properties: bool,
    pub launch_software: Option<String>,
}

pub fn show(ui: &mut egui::Ui, app: &mut MameApp, state: &mut RedesignState) -> DetailAction {
    let mut action = DetailAction {
        back: false,
        play: false,
        toggle_favorite: false,
        verify: false,
        open_properties: false,
        launch_software: None,
    };

    let Some(idx) = state.detail_game_index else {
        state.back_to_library();
        return action;
    };
    let Some(game) = app.games.get(idx).cloned() else {
        state.back_to_library();
        return action;
    };
    if game.software_lists.is_empty() && state.detail_tab == DetailTab::SoftwareLists {
        state.detail_tab = DetailTab::Overview;
    }
    let narrow = ui.available_width() < NARROW_BREAKPOINT;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            super::library::show_launch_error_banner(ui, app);

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(RedesignTokens::PAGE_PADDING);
                if text_link(
                    ui,
                    "← LIBRARY",
                    fonts::semibold(12.0),
                    RedesignTokens::TEXT_SECONDARY,
                )
                .clicked()
                {
                    action.back = true;
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(RedesignTokens::PAGE_PADDING);
                let available_width = ui.available_width().max(0.0);
                let hero_width = (available_width - RedesignTokens::PAGE_PADDING).max(0.0);
                show_hero_artwork(ui, app, state, &game, hero_width);
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(RedesignTokens::PAGE_PADDING);
                if narrow {
                    let content_width =
                        (ui.available_width() - RedesignTokens::PAGE_PADDING).max(0.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(content_width, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            show_title(ui, &game);
                            ui.add_space(10.0);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center)
                                    .with_main_wrap(true),
                                |ui| {
                                    show_actions(
                                        ui,
                                        &mut action,
                                        app.config.favorite_games.contains(&game.name),
                                    );
                                },
                            );
                        },
                    );
                } else {
                    show_title(ui, &game);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(RedesignTokens::PAGE_PADDING);
                        show_actions(
                            ui,
                            &mut action,
                            app.config.favorite_games.contains(&game.name),
                        );
                    });
                }
            });

            ui.add_space(12.0);
            show_detail_tabs(ui, state, !game.software_lists.is_empty());

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(RedesignTokens::PAGE_PADDING);
                let total_w = ui.available_width() - RedesignTokens::PAGE_PADDING;
                ui.allocate_ui_with_layout(
                    egui::vec2(total_w.max(0.0), 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| match state.detail_tab {
                        DetailTab::Overview => {
                            show_overview_tab(ui, app, state, &game, narrow);
                        }
                        DetailTab::Hardware => {
                            show_hardware_tab(ui, app, &game, &mut action, narrow);
                        }
                        DetailTab::SoftwareLists => {
                            show_software_lists_tab(ui, app, state, &game, &mut action);
                        }
                    },
                );
            });
            ui.add_space(32.0);
        });

    action
}

fn show_detail_tabs(ui: &mut egui::Ui, state: &mut RedesignState, has_software_lists: bool) {
    ui.horizontal(|ui| {
        ui.add_space(RedesignTokens::PAGE_PADDING);
        ui.spacing_mut().item_spacing.x = 8.0;

        let tabs: &[(DetailTab, &str, f32)] = if has_software_lists {
            &[
                (DetailTab::Overview, "Overview", 84.0),
                (DetailTab::Hardware, "Hardware", 86.0),
                (DetailTab::SoftwareLists, "Software Lists", 116.0),
            ]
        } else {
            &[
                (DetailTab::Overview, "Overview", 84.0),
                (DetailTab::Hardware, "Hardware", 86.0),
            ]
        };

        for &(tab, label, min_w) in tabs {
            let selected = state.detail_tab == tab;
            let mut btn = egui::Button::new(
                egui::RichText::new(label)
                    .font(fonts::semibold(12.5))
                    .color(if selected {
                        RedesignTokens::TEXT_BRIGHT
                    } else {
                        RedesignTokens::TEXT_SECONDARY
                    }),
            )
            .min_size(egui::vec2(min_w, 28.0))
            .selected(selected)
            .corner_radius(egui::CornerRadius::same(RedesignTokens::RADIUS_MD));
            if selected {
                btn = btn.stroke(egui::Stroke::new(1.0_f32, RedesignTokens::ACCENT));
            }
            if ui.add(btn).clicked() {
                state.detail_tab = tab;
            }
        }
    });
}

fn show_overview_tab(
    ui: &mut egui::Ui,
    app: &mut MameApp,
    state: &mut RedesignState,
    game: &Game,
    narrow: bool,
) {
    if narrow {
        show_info_card(ui, app, game, true);
        ui.add_space(CONTENT_GAP);

        let rail_width = ui.available_width().clamp(0.0, MEDIA_RAIL_WIDTH);
        ui.allocate_ui_with_layout(
            egui::vec2(rail_width, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| show_media_rail(ui, app, state, game, rail_width),
        );
        ui.add_space(CONTENT_GAP);
        show_history_card(ui, app, game, true);
    } else {
        ui.horizontal_top(|ui| {
            let left_w = (ui.available_width() - MEDIA_RAIL_WIDTH - CONTENT_GAP).max(280.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| show_info_card(ui, app, game, false),
            );

            ui.add_space(CONTENT_GAP);
            ui.allocate_ui_with_layout(
                egui::vec2(MEDIA_RAIL_WIDTH, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| show_media_rail(ui, app, state, game, MEDIA_RAIL_WIDTH),
            );
        });
        ui.add_space(16.0);
        show_history_card(ui, app, game, false);
    }
}

fn show_hardware_tab(
    ui: &mut egui::Ui,
    app: &MameApp,
    game: &Game,
    action: &mut DetailAction,
    narrow: bool,
) {
    let label_width = if narrow {
        adaptive_info_label_width(ui.available_width())
    } else {
        150.0
    };

    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("HARDWARE & DISPLAY SPECS")
                    .font(fonts::bold(11.0))
                    .color(RedesignTokens::TEXT_FAINT)
                    .extra_letter_spacing(0.8),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, "⚙ Edit Properties").clicked() {
                    action.open_properties = true;
                }
            });
        });
        ui.add_space(8.0);

        info_row(ui, "Driver", &game.driver, label_width);
        info_row(ui, "Driver status", &game.driver_status, label_width);
        if let Some(rom_of) = &game.rom_of {
            info_row(ui, "ROM of", rom_of, label_width);
        }
        info_row(ui, "CPUs", &RomInfoDialog::format_cpus(game), label_width);
        info_row(
            ui,
            "Audio chips",
            &RomInfoDialog::format_audio_chips(game),
            label_width,
        );
        info_row(
            ui,
            "Displays",
            &RomInfoDialog::format_displays(game),
            label_width,
        );
        info_row(
            ui,
            "Disks / CHDs",
            &RomInfoDialog::format_disks(game),
            label_width,
        );
        info_row(
            ui,
            "Software lists",
            &RomInfoDialog::format_software_lists(game),
            label_width,
        );

        let effective_props = app
            .config
            .game_properties
            .get(&game.name)
            .unwrap_or(&app.config.default_game_properties);
        let custom_args = effective_props.to_mame_args().join(" ");
        let scope = if app.config.game_properties.contains_key(&game.name) {
            "Per-game override"
        } else {
            "Global default"
        };
        info_row(ui, "Launch profile", scope, label_width);
        info_row(
            ui,
            "MAME flags",
            if custom_args.is_empty() {
                "Default"
            } else {
                &custom_args
            },
            label_width,
        );
    });
}

fn show_software_lists_tab(
    ui: &mut egui::Ui,
    app: &mut MameApp,
    state: &mut RedesignState,
    game: &Game,
    action: &mut DetailAction,
) {
    let resolved_hash = resolve_hash_path(&app.config);
    if let Some(ref hash_path) = resolved_hash {
        app.software_list_panel.ensure_loaded_for_paths(
            hash_path,
            &app.config.software_rom_paths,
            ui.ctx(),
        );
    }

    card_frame().show(ui, |ui| {
        let Some(hash_path) = resolved_hash else {
            ui.label(
                egui::RichText::new("No MAME hash directory found")
                    .font(fonts::semibold(14.0))
                    .color(RedesignTokens::TEXT_BRIGHT),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!(
                    "Configure Hash XML in Settings → Directories (expected lists: {}).",
                    game.software_lists.join(", ")
                ))
                .size(12.0)
                .color(RedesignTokens::TEXT_MUTED),
            );
            return;
        };

        let entries = app
            .software_list_panel
            .entries_for_lists(&game.software_lists);
        let query = state.software_search_buf.trim().to_lowercase();
        let filtered_entries: Vec<_> = entries
            .into_iter()
            .filter(|e| {
                query.is_empty()
                    || e.name.to_lowercase().contains(&query)
                    || e.description.to_lowercase().contains(&query)
                    || e.publisher.to_lowercase().contains(&query)
                    || e.list_name.to_lowercase().contains(&query)
            })
            .collect();

        if let Some(first) = filtered_entries.first() {
            let current_valid = state.selected_software.as_ref().is_some_and(|(l, n)| {
                filtered_entries
                    .iter()
                    .any(|e| e.list_name == *l && e.name == *n)
            });
            if !current_valid {
                state.selected_software = Some((first.list_name.clone(), first.name.clone()));
            }
        } else {
            state.selected_software = None;
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.software_search_buf)
                    .desired_width(180.0)
                    .hint_text("Filter software…"),
            );
            let launch_enabled = state.selected_software.is_some();
            if ui
                .add_enabled_ui(launch_enabled, |ui| accent_button(ui, "▶ Launch Software"))
                .inner
                .clicked()
                && let Some((_, sw_name)) = &state.selected_software
            {
                action.launch_software = Some(sw_name.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} items · {}",
                        filtered_entries.len(),
                        hash_path.display()
                    ))
                    .size(11.0)
                    .color(RedesignTokens::TEXT_MUTED),
                );
            });
        });

        ui.add_space(10.0);

        if app.software_list_panel.is_loading() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading software lists…");
            });
            return;
        }

        if let Some(err) = app.software_list_panel.error() {
            ui.colored_label(RedesignTokens::STATUS_MISSING, err);
            return;
        }

        if filtered_entries.is_empty() {
            ui.label(
                egui::RichText::new("No matching software entries found.")
                    .size(12.0)
                    .color(RedesignTokens::TEXT_MUTED),
            );
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt(("detail_sw_scroll", &game.name))
            .max_height(360.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for entry in &filtered_entries {
                    let selected = state
                        .selected_software
                        .as_ref()
                        .is_some_and(|(l, n)| l == &entry.list_name && n == &entry.name);
                    let fill = if selected {
                        RedesignTokens::BG_RAISED
                    } else {
                        RedesignTokens::BG_SURFACE
                    };
                    let stroke = if selected {
                        egui::Stroke::new(1.0_f32, RedesignTokens::ACCENT)
                    } else {
                        egui::Stroke::new(1.0_f32, RedesignTokens::BORDER)
                    };
                    let resp = egui::Frame::new()
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(egui::CornerRadius::same(RedesignTokens::RADIUS_MD))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&entry.description)
                                        .font(fonts::semibold(13.0))
                                        .color(RedesignTokens::TEXT_BRIGHT),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} · {} · {}",
                                                entry.list_name, entry.name, entry.year
                                            ))
                                            .monospace()
                                            .size(11.0)
                                            .color(RedesignTokens::TEXT_MUTED),
                                        );
                                    },
                                );
                            });
                            if !entry.publisher.is_empty() {
                                ui.label(
                                    egui::RichText::new(&entry.publisher)
                                        .size(11.5)
                                        .color(RedesignTokens::TEXT_SECONDARY),
                                );
                            }
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        state.selected_software =
                            Some((entry.list_name.clone(), entry.name.clone()));
                    }
                    if resp.double_clicked() {
                        state.selected_software =
                            Some((entry.list_name.clone(), entry.name.clone()));
                        action.launch_software = Some(entry.name.clone());
                    }
                    ui.add_space(4.0);
                }
            });
    });
}

pub(crate) fn resolve_hash_path(config: &AppConfig) -> Option<PathBuf> {
    if let Some(ref hash_path) = config.hash_path
        && hash_path.is_dir()
    {
        return Some(hash_path.clone());
    }

    if let Some(mame) = config.mame_executables.get(config.selected_mame_index)
        && let Some(mame_dir) = Path::new(&mame.path).parent()
    {
        let sibling_hash = mame_dir.join("hash");
        if sibling_hash.is_dir() {
            return Some(sibling_hash);
        }
    }

    for candidate in ["/usr/share/mame/hash", "/usr/local/share/mame/hash"] {
        let p = PathBuf::from(candidate);
        if p.is_dir() {
            return Some(p);
        }
    }

    None
}

fn show_title(ui: &mut egui::Ui, game: &Game) {
    ui.vertical(|ui| {
        ui.label(
            egui::RichText::new(&game.description)
                .font(fonts::bold(26.0))
                .color(RedesignTokens::TEXT_BRIGHT),
        );
        ui.label(
            egui::RichText::new(format!(
                "{} · {} · {}",
                game.manufacturer, game.year, game.category
            ))
            .font(fonts::regular(13.0))
            .color(RedesignTokens::TEXT_SECONDARY),
        );
    });
}

fn show_actions(ui: &mut egui::Ui, action: &mut DetailAction, is_favorite: bool) {
    if accent_button(ui, "▶ PLAY").clicked() {
        action.play = true;
    }
    ui.add_space(10.0);
    let star = if is_favorite { "★" } else { "☆" };
    let star_color = if is_favorite {
        RedesignTokens::STATUS_WARN
    } else {
        RedesignTokens::STAR_INACTIVE
    };
    if ui
        .add_sized(
            [40.0, 40.0],
            egui::Button::new(
                egui::RichText::new(star)
                    .font(fonts::regular(16.0))
                    .color(star_color),
            ),
        )
        .clicked()
    {
        action.toggle_favorite = true;
    }
    ui.add_space(10.0);
    if secondary_button(ui, "Verify ROM").clicked() {
        action.verify = true;
    }
    ui.add_space(10.0);
    if secondary_button(ui, "⚙ Properties").clicked() {
        action.open_properties = true;
    }
}

pub(crate) fn format_play_time(total_secs: u32) -> String {
    if total_secs == 0 {
        return "0s".to_string();
    }
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

pub(crate) fn detail_stats_summary(
    game: &Game,
    stats: Option<&GameStats>,
) -> (u32, String, String) {
    let play_count = stats.map_or(game.play_count, |s| s.play_count);
    let play_time = format_play_time(stats.map_or(0, |s| s.total_play_time));
    let last_played = stats
        .and_then(|s| s.last_played.as_deref())
        .map(|s| s.split('T').next().unwrap_or(s).to_string())
        .unwrap_or_else(|| "Never".to_string());
    (play_count, play_time, last_played)
}

pub(crate) fn resolve_clone_summary(
    games: &[Game],
    game_index: Option<&GameIndex>,
    game: &Game,
) -> Option<(&'static str, String)> {
    if game.is_clone {
        if let Some(parent) = &game.parent {
            let parent_idx = game_index
                .and_then(|gi| gi.get_game_index(parent))
                .or_else(|| games.iter().position(|g| &g.name == parent));
            let parent_title = parent_idx
                .and_then(|idx| games.get(idx))
                .map(|g| g.description.as_str())
                .unwrap_or(parent.as_str());
            return Some(("Clone of", format!("{parent} — {parent_title}")));
        }
    } else {
        let clones = if let Some(gi) = game_index {
            gi.clone_count(&game.name)
        } else {
            games
                .iter()
                .filter(|g| g.parent.as_deref() == Some(game.name.as_str()))
                .count()
        };
        if clones > 0 {
            return Some(("Clones", format!("{clones} sets in collection")));
        }
    }
    None
}

fn show_info_card(ui: &mut egui::Ui, app: &MameApp, game: &Game, narrow: bool) {
    card_frame().show(ui, |ui| {
        let label_width = if narrow {
            adaptive_info_label_width(ui.available_width())
        } else {
            140.0
        };

        info_row(ui, "ROM set", &format!("{}.zip", game.name), label_width);
        info_row_status(ui, "Status", game.status, label_width);
        if let Some((label, value)) =
            resolve_clone_summary(&app.games, app.game_index_manager.game_index.as_ref(), game)
        {
            info_row(ui, label, &value, label_width);
        }
        if let Some(rom_of) = &game.rom_of
            && game.parent.as_deref() != Some(rom_of.as_str())
        {
            info_row(ui, "ROM of", rom_of, label_width);
        }
        info_row(ui, "Driver", &game.driver, label_width);
        info_row(ui, "Driver status", &game.driver_status, label_width);
        info_row(ui, "Category", &game.category, label_width);

        let (play_count, play_time, last_played) =
            detail_stats_summary(game, app.config.game_stats.get(&game.name));
        info_row(ui, "Play count", &play_count.to_string(), label_width);
        info_row(ui, "Play time", &play_time, label_width);
        info_row(ui, "Last played", &last_played, label_width);

        if !game.cpus.is_empty() {
            info_row(ui, "CPU", &RomInfoDialog::format_cpus(game), label_width);
        }
        if !game.audio_chips.is_empty() {
            info_row(
                ui,
                "Sound",
                &RomInfoDialog::format_audio_chips(game),
                label_width,
            );
        }
        if !game.displays.is_empty() {
            info_row(
                ui,
                "Display",
                &RomInfoDialog::format_displays(game),
                label_width,
            );
        }
        if !game.required_disks.is_empty() || !game.optional_disks.is_empty() || game.requires_chd {
            info_row(
                ui,
                "Disks / CHDs",
                &RomInfoDialog::format_disks(game),
                label_width,
            );
        }
        if !game.software_lists.is_empty() {
            info_row(
                ui,
                "Software lists",
                &RomInfoDialog::format_software_lists(game),
                label_width,
            );
        }
    });
}

fn show_history_card(ui: &mut egui::Ui, app: &mut MameApp, game: &Game, narrow: bool) {
    card_frame().show(ui, |ui| {
        ui.label(
            egui::RichText::new("HISTORY")
                .font(fonts::bold(11.0))
                .color(RedesignTokens::TEXT_FAINT)
                .extra_letter_spacing(0.8),
        );
        ui.add_space(8.0);
        app.history_panel.set_selected_game(
            Some(game.name.clone()),
            Some(game.name.clone()),
            &app.config,
        );
        let min_body_height = if narrow { 240.0 } else { 360.0 };
        app.history_panel.show_redesign_reader(ui, min_body_height);
    });
}

fn adaptive_info_label_width(available_width: f32) -> f32 {
    let available_width = available_width.max(0.0);
    (available_width * 0.36)
        .clamp(72.0, 140.0)
        .min(available_width * 0.5)
}

fn info_row(ui: &mut egui::Ui, label: &str, value: &str, label_width: f32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(label_width, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .font(fonts::regular(13.0))
                        .color(RedesignTokens::TEXT_MUTED),
                );
            },
        );
        ui.add(
            egui::Label::new(
                egui::RichText::new(value)
                    .font(fonts::medium(13.0))
                    .color(RedesignTokens::TEXT_PRIMARY),
            )
            .wrap(),
        );
    });
    ui.separator();
}

fn info_row_status(ui: &mut egui::Ui, label: &str, status: RomStatus, label_width: f32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(label_width, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .size(13.0)
                        .color(RedesignTokens::TEXT_MUTED),
                );
            },
        );
        ui.horizontal(|ui| {
            status_dot(ui, RedesignTokens::status_color(status));
            ui.label(
                egui::RichText::new(RedesignTokens::status_label(status))
                    .font(fonts::medium(13.0))
                    .color(RedesignTokens::status_color(status)),
            );
        });
    });
    ui.separator();
}

fn show_hero_artwork(
    ui: &mut egui::Ui,
    app: &MameApp,
    state: &mut RedesignState,
    game: &Game,
    width: f32,
) {
    let texture = load_game_artwork(
        ui.ctx(),
        &mut state.artwork_loader,
        game,
        &[
            ArtworkType::Marquee,
            ArtworkType::Title,
            ArtworkType::Screenshot,
        ],
        &app.config,
    );
    artwork_box(ui, "Artwork", egui::vec2(width, 230.0), texture);
}

fn show_media_rail(
    ui: &mut egui::Ui,
    app: &MameApp,
    state: &mut RedesignState,
    game: &Game,
    width: f32,
) {
    let snapshot = load_game_artwork(
        ui.ctx(),
        &mut state.artwork_loader,
        game,
        &[ArtworkType::Screenshot],
        &app.config,
    );
    artwork_box(ui, "Snapshot", egui::vec2(width, width * 0.75), snapshot);
    ui.add_space(THUMBNAIL_GAP);
    ui.horizontal(|ui| {
        let gap = THUMBNAIL_GAP.min(width / 2.0).max(0.0);
        ui.spacing_mut().item_spacing.x = gap;
        let thumbnail_width = ((width - 2.0 * gap) / 3.0).max(0.0);
        for (label, artwork_type) in [
            ("Flyer", ArtworkType::Flyer),
            ("Cabinet", ArtworkType::Cabinet),
            ("PCB", ArtworkType::Pcb),
        ] {
            let texture = load_game_artwork(
                ui.ctx(),
                &mut state.artwork_loader,
                game,
                &[artwork_type],
                &app.config,
            );
            artwork_box(
                ui,
                label,
                egui::vec2(thumbnail_width, thumbnail_width * 0.75),
                texture,
            );
        }
    });
}

fn load_game_artwork(
    ctx: &egui::Context,
    loader: &mut ArtworkLoader,
    game: &Game,
    artwork_types: &[ArtworkType],
    config: &AppConfig,
) -> Option<egui::TextureHandle> {
    for rom_name in game_artwork_candidates(game) {
        for &artwork_type in artwork_types {
            if let Some(texture) = loader.load_artwork(ctx, rom_name, artwork_type, config) {
                return Some(texture);
            }
            // Wait for the answer before settling for the next choice, so
            // that a lesser image does not flash up first.
            if loader.is_loading(rom_name, artwork_type) {
                return None;
            }
        }
    }
    None
}

fn game_artwork_candidates(game: &Game) -> Vec<&str> {
    let mut candidates = vec![game.name.as_str()];
    if let Some(parent) = game.parent.as_deref()
        && parent != game.name
    {
        candidates.push(parent);
    }
    candidates
}

fn artwork_box(
    ui: &mut egui::Ui,
    label: &str,
    size: egui::Vec2,
    texture: Option<egui::TextureHandle>,
) {
    let size = egui::vec2(size.x.max(0.0), size.y.max(0.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(RedesignTokens::RADIUS_LG),
        RedesignTokens::BG_SURFACE,
    );
    if let Some(texture) = texture {
        paint_contained_image(ui, rect, &texture);
    } else {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            fonts::regular(12.0),
            RedesignTokens::TEXT_FAINT,
        );
    }
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(RedesignTokens::RADIUS_LG),
        egui::Stroke::new(1.0_f32, RedesignTokens::BORDER_STRONG),
        egui::StrokeKind::Inside,
    );
}

fn paint_contained_image(ui: &egui::Ui, rect: egui::Rect, texture: &egui::TextureHandle) {
    let texture_size = texture.size_vec2();
    if texture_size.x <= 0.0 || texture_size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0
    {
        return;
    }

    let scale = (rect.width() / texture_size.x).min(rect.height() / texture_size.y);
    let image_size = texture_size * scale;
    let image_rect = egui::Rect::from_center_size(rect.center(), image_size);
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter()
        .image(texture.id(), image_rect, uv, egui::Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ChipInfo, DisplayInfo, MameExecutable};
    use std::collections::HashSet;

    #[test]
    fn detail_reads_real_game_stats_and_formats_play_time() {
        let game = Game {
            name: "pacman".to_string(),
            play_count: 0,
            ..Default::default()
        };
        let stats = GameStats {
            play_count: 7,
            last_played: Some("2026-12-04T10:15:00Z".to_string()),
            total_play_time: 3725,
        };
        let (count, time, last) = detail_stats_summary(&game, Some(&stats));
        assert_eq!(count, 7);
        assert_eq!(time, "1h 2m");
        assert_eq!(last, "2026-12-04");

        let (zero_count, zero_time, zero_last) = detail_stats_summary(&game, None);
        assert_eq!(zero_count, 0);
        assert_eq!(zero_time, "0s");
        assert_eq!(zero_last, "Never");
    }

    #[test]
    fn detail_uses_o1_game_index_for_parent_and_clone_counts() {
        let games = vec![
            Game {
                name: "puckman".to_string(),
                description: "Puck Man (Japan)".to_string(),
                ..Default::default()
            },
            Game {
                name: "pacman".to_string(),
                description: "Pac-Man (Midway)".to_string(),
                is_clone: true,
                parent: Some("puckman".to_string()),
                ..Default::default()
            },
        ];
        let index = GameIndex::build_from_slice(&games, HashSet::new());

        assert_eq!(
            resolve_clone_summary(&games, Some(&index), &games[0]),
            Some(("Clones", "1 sets in collection".to_string()))
        );
        assert_eq!(
            resolve_clone_summary(&games, Some(&index), &games[1]),
            Some(("Clone of", "puckman — Puck Man (Japan)".to_string()))
        );
    }

    #[test]
    fn resolve_hash_path_prefers_configured_or_mame_sibling_hash() {
        let temp = tempfile::tempdir().unwrap();
        let hash_dir = temp.path().join("hash");
        std::fs::create_dir_all(&hash_dir).unwrap();
        let mame_bin = temp.path().join("mame");
        std::fs::write(&mame_bin, b"").unwrap();

        let mut config = AppConfig {
            hash_path: Some(hash_dir.clone()),
            ..Default::default()
        };
        assert_eq!(resolve_hash_path(&config), Some(hash_dir.clone()));

        config.hash_path = None;
        config.mame_executables = vec![MameExecutable {
            name: "MAME".to_string(),
            path: mame_bin.display().to_string(),
            version: "0.289".to_string(),
            total_games: 1,
            working_games: 1,
        }];
        config.selected_mame_index = 0;
        assert_eq!(resolve_hash_path(&config), Some(hash_dir));
    }

    #[test]
    fn detail_formats_real_hardware_and_display_specs() {
        let game = Game {
            name: "pacman".to_string(),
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
                clock: None,
            }],
            displays: vec![DisplayInfo {
                tag: "screen".to_string(),
                display_type: "raster".to_string(),
                rotate: 90,
                width: Some(224),
                height: Some(288),
                refresh: Some(60.606061),
            }],
            software_lists: vec!["a2600".to_string()],
            ..Default::default()
        };

        assert!(RomInfoDialog::format_cpus(&game).contains("Zilog Z80"));
        assert!(RomInfoDialog::format_audio_chips(&game).contains("Namco WSG"));
        assert!(RomInfoDialog::format_displays(&game).contains("224 × 288"));
        assert_eq!(RomInfoDialog::format_software_lists(&game), "a2600");
    }

    #[test]
    fn detail_hero_artwork_falls_back_to_title_when_marquee_is_absent() {
        use std::io::Write;
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().unwrap();
        let titles_zip = dir.path().join("titles.zip");
        let snap_zip = dir.path().join("snap.zip");
        for (zip_path, dim, rgba) in [
            (&titles_zip, 4_u32, [235_u8, 30, 30, 255]),
            (&snap_zip, 8_u32, [20_u8, 220, 220, 255]),
        ] {
            let f = std::fs::File::create(zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            w.start_file("pacman.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            let mut img = image::RgbaImage::new(dim, dim);
            for p in img.pixels_mut() {
                *p = image::Rgba(rgba);
            }
            let mut cursor = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut cursor, image::ImageFormat::Png)
                .unwrap();
            w.write_all(cursor.get_ref()).unwrap();
            w.finish().unwrap();
        }

        let cfg = AppConfig {
            marquee_path: None,
            title_path: Some(titles_zip),
            snap_path: Some(snap_zip),
            ..Default::default()
        };

        let app = MameApp::build_app(cfg, Some(crate::models::UiShellMode::RedesignPreview));
        let mut state = RedesignState::default();
        let game = Game {
            name: "pacman".to_string(),
            description: "Pac-Man".to_string(),
            ..Default::default()
        };

        let ctx = egui::Context::default();
        RedesignTokens::install_fonts(&ctx);
        RedesignTokens::apply(&ctx);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show_hero_artwork(ui, &app, &mut state, &game, 640.0);
                    });
                },
            );
            if state
                .artwork_loader
                .load_artwork(&ctx, "pacman", ArtworkType::Title, &app.config)
                .is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        // Marquee is absent, so hero artwork selection must resolve to Title (4x4), not Screenshot (8x8).
        let hero = load_game_artwork(
            &ctx,
            &mut state.artwork_loader,
            &game,
            &[
                ArtworkType::Marquee,
                ArtworkType::Title,
                ArtworkType::Screenshot,
            ],
            &app.config,
        )
        .expect("expected hero texture");
        assert_eq!(hero.size(), [4, 4]);
        let title_tex = state
            .artwork_loader
            .load_artwork(&ctx, "pacman", ArtworkType::Title, &app.config)
            .expect("expected Title texture in cache when marquee_path is None");
        assert_eq!(title_tex.size(), [4, 4]);
    }
}
