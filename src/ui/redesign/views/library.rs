use super::super::fonts;
use super::super::state::{RedesignCollection, RedesignState, YearDecade};
use super::super::tokens::RedesignTokens;
use super::super::widgets::{
    checkbox_row, collapsible_header, collection_dot, secondary_button, section_header,
    sidebar_row, text_link,
};
use crate::app::MameApp;
use crate::models::{FilterSettings, SearchMode, StatusFilter};
use crate::ui::panels::sidebar::romless_filter_checkbox;
use eframe::egui;
use std::collections::HashMap;

/// What the search box covers, shown while it is empty.
const SEARCH_HINT: &str = "Search title, maker, year or set…";
const SEARCH_HINT_WITH_SHORTCUT: &str = "Search title, maker, year or set…  (Ctrl+F)";

pub struct LibraryAction {
    pub open_detail: Option<usize>,
    pub play_game: Option<usize>,
    pub open_properties: Option<usize>,
    pub verify_game: Option<usize>,
    pub toggle_favorite: Option<String>,
    pub filters_changed: bool,
}

pub fn show(ctx: &egui::Context, app: &mut MameApp, state: &mut RedesignState) -> LibraryAction {
    let mut action = LibraryAction {
        open_detail: None,
        play_game: None,
        open_properties: None,
        verify_game: None,
        toggle_favorite: None,
        filters_changed: false,
    };
    let old_hide_romless = app.config.filter_settings.hide_romless_systems;

    state.ensure_filters_initialized(
        &app.config.filter_settings,
        app.config.sort_column,
        app.config.sort_direction,
    );
    // The option can change in the other shell while this view is inactive.
    if state.sidebar_stats.hide_romless_systems != app.config.filter_settings.hide_romless_systems {
        state.mark_sidebar_stats_dirty();
        state.mark_table_dirty();
        app.game_index_manager.mark_cache_dirty();
    }
    state.ensure_search_buf(&app.config.filter_settings.search_text);
    apply_search_debounce(ctx, app, state, &mut action);

    let narrow = ctx.available_rect().width() < 720.0;
    if !narrow || state.narrow_sidebar_open {
        let sidebar_width = if narrow {
            (ctx.available_rect().width() * 0.42).clamp(200.0, RedesignTokens::SIDEBAR_WIDTH)
        } else {
            RedesignTokens::SIDEBAR_WIDTH
        };
        egui::SidePanel::left("redesign_sidebar")
            .exact_width(sidebar_width)
            .frame(
                egui::Frame::new()
                    .fill(RedesignTokens::BG_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, RedesignTokens::BORDER))
                    .inner_margin(0.0),
            )
            .show(ctx, |ui| {
                show_sidebar(ui, app, state, &mut action);
            });
    }

    if app.config.filter_settings.hide_romless_systems != old_hide_romless {
        action.filters_changed = true;
        app.game_index_manager.mark_cache_dirty();
        app.game_list.invalidate_cache();
        app.game_list_view.invalidate_cache();
        state.mark_table_dirty();
        state.mark_sidebar_stats_dirty();
        app.save_config();
        ctx.request_repaint();
    }

    sync_filters_to_config(app, state, &mut action);

    if action.filters_changed || app.game_index_manager.is_cache_dirty() {
        app.update_filtered_games_cache();
        state.mark_table_dirty();
    }

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(RedesignTokens::BG_ROOT)
                .inner_margin(0.0),
        )
        .show(ctx, |ui| {
            show_launch_error_banner(ui, app);
            if narrow {
                show_compact_toolbar(ui, state);
            }
            super::library_table::show_game_table(ui, app, state, &mut action);
        });

    action
}

pub(crate) fn show_launch_error_banner(ui: &mut egui::Ui, app: &mut MameApp) {
    let Some((rom_name, err_text)) = app.last_launch_error.clone() else {
        return;
    };

    let mut dismiss = false;
    egui::Frame::new()
        .fill(RedesignTokens::BG_SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, RedesignTokens::STATUS_MISSING))
        .corner_radius(egui::CornerRadius::same(RedesignTokens::RADIUS_MD))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .outer_margin(egui::Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("MAME launch failed ({rom_name})"))
                        .font(fonts::bold(13.0))
                        .color(RedesignTokens::STATUS_MISSING),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, "Dismiss").clicked() {
                        dismiss = true;
                    }
                });
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt(("redesign_launch_error_scroll", &rom_name))
                .max_height(84.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&err_text)
                                .monospace()
                                .size(11.5)
                                .color(RedesignTokens::TEXT_SECONDARY),
                        )
                        .wrap(),
                    );
                });
        });

    if dismiss {
        app.last_launch_error = None;
    }
}

fn show_compact_toolbar(ui: &mut egui::Ui, state: &mut RedesignState) {
    egui::Frame::new()
        .fill(RedesignTokens::BG_PANEL)
        .stroke(egui::Stroke::new(1.0_f32, RedesignTokens::BORDER))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let label = if state.narrow_sidebar_open {
                    "× Filters"
                } else {
                    "☰ Filters"
                };
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(label)
                                .font(fonts::semibold(12.0))
                                .color(RedesignTokens::TEXT_PRIMARY),
                        )
                        .selected(state.narrow_sidebar_open),
                    )
                    .clicked()
                {
                    state.narrow_sidebar_open = !state.narrow_sidebar_open;
                }

                let search_width = ui.available_width().max(100.0);
                let search = ui.add_sized(
                    [search_width, 28.0],
                    egui::TextEdit::singleline(&mut state.search_text_buf)
                        .hint_text(SEARCH_HINT)
                        .font(egui::TextStyle::Body),
                );
                focus_search_if_requested(&search, state);
                if search.changed() {
                    state.search_debounce_deadline = Some(ui.input(|i| i.time) + 0.25);
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(250));
                }
            });
        });
}

fn focus_search_if_requested(search: &egui::Response, state: &mut RedesignState) {
    if state.take_search_focus_request() {
        search.request_focus();
    }
}

fn apply_search_debounce(
    ctx: &egui::Context,
    app: &mut MameApp,
    state: &mut RedesignState,
    action: &mut LibraryAction,
) {
    let Some(deadline) = state.search_debounce_deadline else {
        return;
    };
    let now = ctx.input(|i| i.time);
    if now < deadline {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        return;
    }
    state.search_debounce_deadline = None;
    if app.config.filter_settings.search_text != state.search_text_buf {
        app.config.filter_settings.search_text = state.search_text_buf.clone();
        app.game_index_manager.mark_cache_dirty();
        app.game_list.invalidate_cache();
        app.game_list_view.invalidate_cache();
        state.mark_table_dirty();
        action.filters_changed = true;
    }
}

pub(crate) fn sync_filters_to_config(
    app: &mut MameApp,
    state: &mut RedesignState,
    action: &mut LibraryAction,
) {
    let fs = &mut app.config.filter_settings;

    let old_search = fs.search_text.clone();
    let old_chd = fs.other_filters.show_chd_games;
    let old_mfr = fs.manufacturer.clone();
    let old_selected_mfrs = fs.selected_manufacturers.clone();
    let old_cat = fs.catver_category.clone();
    let old_year_from = fs.year_from.clone();
    let old_year_to = fs.year_to.clone();
    let old_fav = fs.other_filters.show_favorites;
    let old_show_avail = fs.availability_filters.show_available;
    let old_show_unavail = fs.availability_filters.show_unavailable;
    let hidden_filters_changed = normalize_hidden_redesign_filters(fs);

    fs.other_filters.show_chd_games = state.chd_only;
    fs.catver_category = state.selected_category.clone();

    sync_manufacturer_and_year(
        fs,
        state.selected_manufacturer.as_deref(),
        state.year_decade,
    );

    apply_collection(fs, state.collection);

    if old_search != fs.search_text
        || old_chd != fs.other_filters.show_chd_games
        || old_mfr != fs.manufacturer
        || old_selected_mfrs != fs.selected_manufacturers
        || old_cat != fs.catver_category
        || old_year_from != fs.year_from
        || old_year_to != fs.year_to
        || old_fav != fs.other_filters.show_favorites
        || old_show_avail != fs.availability_filters.show_available
        || old_show_unavail != fs.availability_filters.show_unavailable
        || hidden_filters_changed
    {
        action.filters_changed = true;
        app.game_index_manager.mark_cache_dirty();
        app.game_list.invalidate_cache();
    }

    let collection = state.collection;
    let chd_only = state.chd_only;
    let manufacturer = state.selected_manufacturer.clone();
    let category = state.selected_category.clone();
    let year_decade = state.year_decade;
    let search_text = fs.search_text.clone();
    let sort_column = state.sort_column;
    let sort_direction = state.sort_direction;
    state.mark_filters_synced(
        collection,
        chd_only,
        &manufacturer,
        &category,
        year_decade,
        &search_text,
        sort_column,
        sort_direction,
    );
}

/// The redesign exposes one search box, collection, CHD, manufacturer, catver
/// category, and decade controls. Clear legacy-only predicates so they cannot
/// silently constrain the visible redesign library. The search box covers
/// title, set name, manufacturer and year; that wider scope comes from the
/// shell in use and is not stored.
fn normalize_hidden_redesign_filters(fs: &mut FilterSettings) -> bool {
    let title_search = matches!(
        fs.search_mode,
        SearchMode::GameTitle | SearchMode::TitleOrRom
    );
    let changed = !title_search
        || !fs.cpu_filter.is_empty()
        || !fs.device_filter.is_empty()
        || !fs.sound_filter.is_empty()
        || fs.show_favorites_only
        || fs.status_filter != StatusFilter::All
        || !fs.status_filters.show_working
        || !fs.status_filters.show_not_working
        || fs.other_filters.show_parents_only;

    if !title_search {
        fs.search_mode = SearchMode::GameTitle;
    }
    fs.cpu_filter.clear();
    fs.device_filter.clear();
    fs.sound_filter.clear();
    fs.show_favorites_only = false;
    fs.status_filter = StatusFilter::All;
    fs.status_filters.show_working = true;
    fs.status_filters.show_not_working = true;
    fs.other_filters.show_parents_only = false;

    changed
}

fn sync_manufacturer_and_year(
    fs: &mut FilterSettings,
    manufacturer: Option<&str>,
    year_decade: Option<YearDecade>,
) {
    fs.manufacturer = manufacturer.unwrap_or_default().to_string();
    fs.selected_manufacturers.clear();
    if let Some(manufacturer) = manufacturer {
        fs.selected_manufacturers.insert(manufacturer.to_string());
    }

    if let Some(decade) = year_decade {
        let (from, to) = decade.range();
        fs.year_from = from.to_string();
        fs.year_to = to.to_string();
    } else {
        // Redesign exposes decade selection only, so do not retain an invisible
        // legacy year range after its visible selection has been cleared.
        fs.year_from.clear();
        fs.year_to.clear();
    }
}

fn apply_collection(fs: &mut FilterSettings, collection: RedesignCollection) {
    fs.availability_filters.show_available = true;
    fs.availability_filters.show_unavailable = true;
    fs.other_filters.show_favorites = false;

    match collection {
        RedesignCollection::AllGames
        | RedesignCollection::RecentlyPlayed
        | RedesignCollection::MostPlayed => {}
        RedesignCollection::Available => {
            fs.availability_filters.show_unavailable = false;
        }
        RedesignCollection::Favorites => {
            fs.other_filters.show_favorites = true;
        }
        RedesignCollection::Missing | RedesignCollection::Issues => {
            // Broad pre-filter only. The table applies the collection's exact
            // ROM-status predicate after the shared filters and search.
            fs.availability_filters.show_available = false;
        }
    }
}

fn show_sidebar(
    ui: &mut egui::Ui,
    app: &mut MameApp,
    state: &mut RedesignState,
    action: &mut LibraryAction,
) {
    if state.sidebar_stats_dirty || state.sidebar_stats.games_len != app.games.len() {
        rebuild_sidebar_stats(app, state);
    }
    let sidebar = state.sidebar_stats.clone();

    ui.vertical(|ui| {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let search = ui.add(
                egui::TextEdit::singleline(&mut state.search_text_buf)
                    .desired_width(ui.available_width() - 24.0)
                    .hint_text(SEARCH_HINT_WITH_SHORTCUT)
                    .font(egui::TextStyle::Body),
            );
            focus_search_if_requested(&search, state);
            if search.changed() {
                state.search_debounce_deadline = Some(ui.input(|i| i.time) + 0.25);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            }
        });
        ui.add_space(10.0);

        let footer_height = 52.0;
        let scroll_height = (ui.available_height() - footer_height).max(0.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), scroll_height),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(scroll_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        section_header(ui, "COLLECTIONS");
                        ui.add_space(4.0);
                        for (collection, label, dot_color, count) in [
                            (
                                RedesignCollection::AllGames,
                                "All Games",
                                RedesignTokens::STATUS_NEUTRAL,
                                sidebar.all,
                            ),
                            (
                                RedesignCollection::Available,
                                "Available",
                                RedesignTokens::STATUS_OK,
                                sidebar.available,
                            ),
                            (
                                RedesignCollection::Favorites,
                                "Favorites",
                                RedesignTokens::STATUS_WARN,
                                sidebar.favorites,
                            ),
                            (
                                RedesignCollection::Missing,
                                "Missing",
                                RedesignTokens::STATUS_MISSING,
                                sidebar.missing,
                            ),
                            (
                                RedesignCollection::Issues,
                                "Issues",
                                RedesignTokens::STATUS_WARN,
                                sidebar.issues,
                            ),
                            (
                                RedesignCollection::RecentlyPlayed,
                                "Recently Played",
                                RedesignTokens::ACCENT,
                                sidebar.recently_played,
                            ),
                            (
                                RedesignCollection::MostPlayed,
                                "Most Played",
                                RedesignTokens::STATUS_OK,
                                sidebar.most_played,
                            ),
                        ] {
                            let selected = state.collection == collection;
                            let row = sidebar_row(ui, selected, |ui| {
                                ui.horizontal(|ui| {
                                    collection_dot(ui, dot_color);
                                    ui.label(
                                        egui::RichText::new(label).font(fonts::medium(12.5)).color(
                                            if selected {
                                                RedesignTokens::TEXT_BRIGHT
                                            } else {
                                                RedesignTokens::TEXT_SECONDARY
                                            },
                                        ),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format!("{count}"))
                                                    .size(11.0)
                                                    .color(RedesignTokens::TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                            });
                            if row.clicked() {
                                state.collection = collection;
                                state.user_sort_override = false;
                                action.filters_changed = true;
                                state.mark_table_dirty();
                            }
                        }

                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            section_header(ui, "FILTERS");
                            let has_filters = state.selected_manufacturer.is_some()
                                || state.selected_category.is_some()
                                || state.year_decade.is_some()
                                || state.chd_only
                                || app.config.filter_settings.hide_romless_systems;
                            if has_filters {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if text_link(
                                            ui,
                                            "× Clear",
                                            fonts::semibold(11.0),
                                            RedesignTokens::STATUS_NEUTRAL,
                                        )
                                        .clicked()
                                        {
                                            state.selected_manufacturer = None;
                                            state.selected_category = None;
                                            state.year_decade = None;
                                            state.chd_only = false;
                                            app.config.filter_settings.hide_romless_systems = false;
                                            action.filters_changed = true;
                                        }
                                    },
                                );
                            }
                        });
                        ui.add_space(4.0);

                        if romless_filter_checkbox(ui, &mut app.config.filter_settings).changed() {
                            action.filters_changed = true;
                        }
                        ui.add_space(4.0);

                        let chd_count = sidebar.chd_count;
                        if checkbox_row(ui, &mut state.chd_only, "CHD games only", Some(chd_count))
                            .clicked()
                        {
                            action.filters_changed = true;
                        }

                        // Searchable Manufacturer filter
                        ui.add_space(8.0);
                        let mfr_hint = state.selected_manufacturer.as_deref();
                        if collapsible_header(
                            ui,
                            "MANUFACTURER",
                            &mut state.manufacturer_open,
                            mfr_hint,
                        )
                        .clicked()
                        {
                            state.manufacturer_open = !state.manufacturer_open;
                        }
                        if state.manufacturer_open {
                            show_searchable_facet_list(
                                ui,
                                "mfr_filter",
                                &sidebar.manufacturers,
                                &mut state.manufacturer_search_buf,
                                "Filter manufacturers…",
                                &mut state.selected_manufacturer,
                                action,
                            );
                        }

                        // Searchable Category (catver.ini) filter
                        if !sidebar.categories.is_empty() || app.config.catver_ini_path.is_some() {
                            ui.add_space(8.0);
                            let cat_hint = state.selected_category.as_deref();
                            if collapsible_header(
                                ui,
                                "CATEGORY",
                                &mut state.category_open,
                                cat_hint,
                            )
                            .clicked()
                            {
                                state.category_open = !state.category_open;
                            }
                            if state.category_open {
                                show_searchable_facet_list(
                                    ui,
                                    "cat_filter",
                                    &sidebar.categories,
                                    &mut state.category_search_buf,
                                    "Filter categories…",
                                    &mut state.selected_category,
                                    action,
                                );
                            }
                        }

                        ui.add_space(8.0);
                        let year_hint = state.year_decade.map(|d| d.label());
                        if collapsible_header(
                            ui,
                            "YEAR",
                            &mut state.year_open,
                            year_hint.as_deref(),
                        )
                        .clicked()
                        {
                            state.year_open = !state.year_open;
                        }
                        if state.year_open {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for decade in &sidebar.decades {
                                    let selected = state.year_decade == Some(*decade);
                                    let mut button = egui::Button::new(
                                        egui::RichText::new(decade.label())
                                            .font(fonts::medium(12.0))
                                            .color(if selected {
                                                RedesignTokens::TEXT_BRIGHT
                                            } else {
                                                RedesignTokens::TEXT_SECONDARY
                                            }),
                                    )
                                    .selected(selected)
                                    .corner_radius(egui::CornerRadius::same(
                                        RedesignTokens::RADIUS_MD,
                                    ));
                                    if selected {
                                        button = button.stroke(egui::Stroke::new(
                                            1.0_f32,
                                            RedesignTokens::ACCENT,
                                        ));
                                    }
                                    if ui.add(button).clicked() {
                                        state.year_decade =
                                            if selected { None } else { Some(*decade) };
                                        action.filters_changed = true;
                                    }
                                }
                            });
                        }
                    });
            },
        );

        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), footer_height),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.separator();
                ui.add_space(6.0);
                let cat_status = if app.config.catver_ini_path.is_some() {
                    format!("catver.ini ({})", sidebar.categories.len())
                } else {
                    "catver.ini not set".to_string()
                };
                ui.label(
                    egui::RichText::new(format!("{cat_status} · {} sets", sidebar.all))
                        .size(11.0)
                        .color(RedesignTokens::TEXT_FAINT)
                        .line_height(Some(17.0)),
                );
                ui.add_space(8.0);
            },
        );
    });
}

fn show_searchable_facet_list(
    ui: &mut egui::Ui,
    id_salt: &str,
    items: &[(String, usize)],
    search_buf: &mut String,
    hint: &str,
    selected_value: &mut Option<String>,
    action: &mut LibraryAction,
) {
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::singleline(search_buf)
            .desired_width((ui.available_width() - 8.0).max(80.0))
            .hint_text(hint)
            .font(egui::TextStyle::Small),
    );
    ui.add_space(4.0);

    let query = search_buf.trim().to_lowercase();
    let filtered: Vec<&(String, usize)> = items
        .iter()
        .filter(|(name, _)| query.is_empty() || name.to_lowercase().contains(&query))
        .collect();

    if filtered.is_empty() {
        ui.label(
            egui::RichText::new("No matching entries")
                .size(11.0)
                .color(RedesignTokens::TEXT_FAINT),
        );
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt((id_salt, "scroll"))
        .max_height(200.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (name, count) in filtered {
                let selected = selected_value.as_deref() == Some(name.as_str());
                let row = sidebar_row(ui, selected, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{count}"))
                                .font(fonts::regular(11.0))
                                .color(RedesignTokens::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(name).font(fonts::medium(12.5)).color(
                                        if selected {
                                            RedesignTokens::TEXT_BRIGHT
                                        } else {
                                            RedesignTokens::TEXT_SECONDARY
                                        },
                                    ),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        });
                    });
                });
                if row.clicked() {
                    if selected {
                        *selected_value = None;
                    } else {
                        *selected_value = Some(name.clone());
                    }
                    action.filters_changed = true;
                }
            }
        });
}

struct CollectionCounts {
    all: usize,
    available: usize,
    favorites: usize,
    missing: usize,
    issues: usize,
    recently_played: usize,
    most_played: usize,
}

fn rebuild_sidebar_stats(app: &MameApp, state: &mut RedesignState) {
    let counts = collection_counts(app);
    let mut mfr_counts: HashMap<String, usize> = HashMap::new();
    let mut cat_counts: HashMap<String, usize> = HashMap::new();
    let mut chd_count = 0usize;

    for g in &app.games {
        if !app
            .config
            .filter_settings
            .rom_requirement_matches(g.requires_roms)
        {
            continue;
        }
        if g.requires_chd {
            chd_count += 1;
        }
        if !g.manufacturer.is_empty() {
            *mfr_counts.entry(g.manufacturer.clone()).or_default() += 1;
        }
        if !g.category.is_empty() {
            *cat_counts.entry(g.category.clone()).or_default() += 1;
        }
    }

    let mut manufacturers: Vec<_> = mfr_counts.into_iter().collect();
    manufacturers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut categories: Vec<_> = cat_counts.into_iter().collect();
    categories.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    state.sidebar_stats = super::super::state::SidebarStats {
        all: counts.all,
        available: counts.available,
        favorites: counts.favorites,
        missing: counts.missing,
        issues: counts.issues,
        recently_played: counts.recently_played,
        most_played: counts.most_played,
        chd_count,
        manufacturers,
        categories,
        decades: YearDecade::FILTER_CHOICES.to_vec(),
        games_len: app.games.len(),
        hide_romless_systems: app.config.filter_settings.hide_romless_systems,
    };
    state.sidebar_stats_dirty = false;
}

fn collection_counts(app: &MameApp) -> CollectionCounts {
    let mut counts = CollectionCounts {
        all: 0,
        available: 0,
        favorites: 0,
        missing: 0,
        issues: 0,
        recently_played: 0,
        most_played: 0,
    };
    for game in &app.games {
        if !app
            .config
            .filter_settings
            .rom_requirement_matches(game.requires_roms)
        {
            continue;
        }
        counts.all += 1;
        counts.available += usize::from(RedesignCollection::Available.matches_status(game.status));
        counts.favorites += usize::from(app.config.favorite_games.contains(&game.name));
        counts.missing += usize::from(RedesignCollection::Missing.matches_status(game.status));
        counts.issues += usize::from(RedesignCollection::Issues.matches_status(game.status));
        if let Some(stats) = app.config.game_stats.get(&game.name) {
            counts.recently_played +=
                usize::from(stats.play_count > 0 || stats.last_played.is_some());
            counts.most_played += usize::from(stats.play_count > 0);
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{SortColumn, SortDirection};

    #[test]
    fn pending_search_focus_is_applied_to_the_rendered_text_edit() {
        let ctx = egui::Context::default();
        let mut state = RedesignState::default();
        state.request_search_focus();
        let mut focused = false;

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let search = ui.add(egui::TextEdit::singleline(&mut state.search_text_buf));
                focus_search_if_requested(&search, &mut state);
                focused = ui.memory(|memory| memory.has_focus(search.id));
            });
        });

        assert!(focused);
        assert!(!state.search_focus_requested);
    }

    #[test]
    fn manufacturer_category_and_decade_filters_sync_and_hydrate_cleanly() {
        let mut filters = FilterSettings::default();
        let eighties = YearDecade::from_year(1985).expect("valid year");
        let mut state = RedesignState::default();
        state.selected_manufacturer = Some("Capcom".to_string());
        state.selected_category = Some("Maze / Collect".to_string());

        sync_manufacturer_and_year(
            &mut filters,
            state.selected_manufacturer.as_deref(),
            Some(eighties),
        );
        filters.catver_category = state.selected_category.clone();

        assert_eq!(filters.manufacturer, "Capcom");
        assert!(filters.selected_manufacturers.contains("Capcom"));
        assert_eq!(filters.catver_category.as_deref(), Some("Maze / Collect"));
        assert_eq!(filters.year_from, "1980");
        assert_eq!(filters.year_to, "1989");

        // Hydrating a fresh RedesignState from config FilterSettings preserves pre-configured filters.
        let mut hydrated = RedesignState::default();
        hydrated.ensure_filters_initialized(&filters, SortColumn::Year, SortDirection::Descending);
        assert_eq!(hydrated.selected_manufacturer.as_deref(), Some("Capcom"));
        assert_eq!(
            hydrated.selected_category.as_deref(),
            Some("Maze / Collect")
        );
        assert_eq!(hydrated.year_decade, Some(eighties));
        assert_eq!(hydrated.sort_column, SortColumn::Year);
        assert_eq!(hydrated.sort_direction, SortDirection::Descending);

        sync_manufacturer_and_year(&mut filters, None, None);
        assert!(filters.manufacturer.is_empty());
        assert!(filters.selected_manufacturers.is_empty());
        assert!(filters.year_from.is_empty());
        assert!(filters.year_to.is_empty());
    }

    #[test]
    fn legacy_only_filters_are_cleared_while_catver_category_is_preserved() {
        let mut filters = FilterSettings {
            search_mode: SearchMode::Cpu,
            catver_category: Some("Fighter".to_string()),
            cpu_filter: "Z80".to_string(),
            device_filter: "screen".to_string(),
            sound_filter: "YM2151".to_string(),
            show_favorites_only: true,
            status_filter: StatusFilter::NotWorkingOnly,
            ..Default::default()
        };
        filters.status_filters.show_working = false;
        filters.other_filters.show_parents_only = true;

        assert!(normalize_hidden_redesign_filters(&mut filters));
        assert_eq!(filters.search_mode, SearchMode::GameTitle);
        assert_eq!(filters.catver_category.as_deref(), Some("Fighter"));
        assert!(filters.cpu_filter.is_empty());
        assert!(filters.device_filter.is_empty());
        assert!(filters.sound_filter.is_empty());
        assert!(!filters.show_favorites_only);
        assert_eq!(filters.status_filter, StatusFilter::All);
        assert!(filters.status_filters.show_working);
        assert!(filters.status_filters.show_not_working);
        assert!(!filters.other_filters.show_parents_only);
    }

    #[test]
    fn default_filters_need_no_hidden_redesign_normalization() {
        let mut filters = FilterSettings::default();
        assert!(!normalize_hidden_redesign_filters(&mut filters));
    }

    #[test]
    fn manufacturer_category_decade_and_search_intersect_via_game_index_manager() {
        use crate::models::{FilterCategory, Game, GameIndex};
        use crate::ui::panels::GameIndexManager;
        use std::collections::HashSet;

        let mut g1 = Game {
            name: "pac_80".to_string(),
            description: "Pac 80".to_string(),
            manufacturer: "Namco".to_string(),
            year: "1980".to_string(),
            category: "Maze / Collect".to_string(),
            ..Default::default()
        };
        g1.driver_status = "good".to_string();
        let mut g2 = g1.clone();
        g2.name = "gal_81".to_string();
        g2.description = "Galaga 81".to_string();
        g2.year = "1981".to_string();
        g2.category = "Shooter / Gallery".to_string();
        let mut g3 = g1.clone();
        g3.name = "pac_90".to_string();
        g3.description = "Pac 90".to_string();
        g3.year = "1990".to_string();

        let games = vec![g1, g2, g3];
        let mut manager = GameIndexManager::new();
        manager.enhanced_search = None;
        manager.game_index = Some(GameIndex::build_from_slice(&games, HashSet::new()));

        let mut filters = FilterSettings {
            search_text: "pac".to_string(),
            search_mode: SearchMode::TitleOrRom,
            catver_category: Some("Maze / Collect".to_string()),
            ..FilterSettings::default()
        };
        let eighties = YearDecade::from_year(1980).unwrap();
        sync_manufacturer_and_year(&mut filters, Some("Namco"), Some(eighties));
        assert!(!normalize_hidden_redesign_filters(&mut filters));

        manager.update_filtered_games_cache(
            &games,
            FilterCategory::All,
            &filters,
            &HashSet::new(),
            None,
        );
        assert_eq!(manager.get_filtered_games(), &[0]);
    }
}
