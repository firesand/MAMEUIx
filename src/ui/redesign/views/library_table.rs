//! Virtual-scrolled game table for the redesign library view.

use super::super::fonts;
use super::super::state::{RedesignCollection, RedesignState, TableRow};
use super::super::tokens::RedesignTokens;
use super::super::widgets::status_dot;
use super::library::LibraryAction;
use crate::app::MameApp;
use crate::models::{Game, GameIndex, GameStats, RomStatus, SortColumn, SortDirection};
use crate::ui::panels::IconManager;
use crate::ui::panels::artwork_loader::ArtworkType;
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

const EXPAND_WIDTH: f32 = 18.0;
const STAR_WIDTH: f32 = 30.0;
const ICON_WIDTH: f32 = 40.0;
const YEAR_WIDTH: f32 = 44.0;
const PLAYS_WIDTH: f32 = 56.0;
const TABLE_COLUMN_GAP: f32 = 10.0;
const TABLE_ROW_HORIZONTAL_PADDING: f32 = 16.0;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum TableMode {
    Full,
    Compact,
    NarrowWithIcon,
    Narrow,
}

#[derive(Clone, Copy)]
enum TableColumn {
    Expand,
    Star,
    Icon,
    Title,
    Manufacturer,
    Year,
    Set,
    PlayCount,
    Status,
}

const FULL_COLUMNS: &[TableColumn] = &[
    TableColumn::Expand,
    TableColumn::Star,
    TableColumn::Icon,
    TableColumn::Title,
    TableColumn::Manufacturer,
    TableColumn::Year,
    TableColumn::Set,
    TableColumn::PlayCount,
    TableColumn::Status,
];
const COMPACT_COLUMNS: &[TableColumn] = &[
    TableColumn::Expand,
    TableColumn::Star,
    TableColumn::Icon,
    TableColumn::Title,
    TableColumn::Year,
    TableColumn::Status,
];
const NARROW_ICON_COLUMNS: &[TableColumn] = &[
    TableColumn::Expand,
    TableColumn::Star,
    TableColumn::Icon,
    TableColumn::Title,
    TableColumn::Status,
];
const NARROW_COLUMNS: &[TableColumn] = &[
    TableColumn::Expand,
    TableColumn::Star,
    TableColumn::Title,
    TableColumn::Status,
];

impl TableMode {
    fn columns(self) -> &'static [TableColumn] {
        match self {
            Self::Full => FULL_COLUMNS,
            Self::Compact => COMPACT_COLUMNS,
            Self::NarrowWithIcon => NARROW_ICON_COLUMNS,
            Self::Narrow => NARROW_COLUMNS,
        }
    }

    fn preferred_content_width(self) -> f32 {
        match self {
            // Fixed columns + the handoff's minimum widths for flexible columns.
            Self::Full => {
                EXPAND_WIDTH
                    + STAR_WIDTH
                    + ICON_WIDTH
                    + 130.0
                    + 80.0
                    + YEAR_WIDTH
                    + 64.0
                    + PLAYS_WIDTH
                    + 96.0
            }
            Self::Compact => EXPAND_WIDTH + STAR_WIDTH + ICON_WIDTH + 130.0 + YEAR_WIDTH + 96.0,
            Self::NarrowWithIcon => EXPAND_WIDTH + STAR_WIDTH + ICON_WIDTH + 110.0 + 80.0,
            Self::Narrow => EXPAND_WIDTH + STAR_WIDTH + 88.0 + 64.0,
        }
    }

    fn minimum_width(self, column: TableColumn) -> f32 {
        match (self, column) {
            (Self::Full | Self::Compact, TableColumn::Title) => 130.0,
            (Self::NarrowWithIcon, TableColumn::Title) => 110.0,
            (Self::Narrow, TableColumn::Title) => 88.0,
            (Self::Full | Self::Compact, TableColumn::Status) => 96.0,
            (Self::NarrowWithIcon, TableColumn::Status) => 80.0,
            (Self::Narrow, TableColumn::Status) => 64.0,
            (_, TableColumn::Manufacturer) => 80.0,
            (_, TableColumn::Set) => 64.0,
            _ => 0.0,
        }
    }
}

struct TableWidths {
    expand: f32,
    star: f32,
    icon: f32,
    title: f32,
    manufacturer: f32,
    year: f32,
    set: f32,
    play_count: f32,
    status: f32,
}

impl TableWidths {
    fn get(&self, column: TableColumn) -> f32 {
        match column {
            TableColumn::Expand => self.expand,
            TableColumn::Star => self.star,
            TableColumn::Icon => self.icon,
            TableColumn::Title => self.title,
            TableColumn::Manufacturer => self.manufacturer,
            TableColumn::Year => self.year,
            TableColumn::Set => self.set,
            TableColumn::PlayCount => self.play_count,
            TableColumn::Status => self.status,
        }
    }
}

fn mode_fits(mode: TableMode, available_width: f32, column_gap: f32, scrollbar: f32) -> bool {
    let gap_count = mode.columns().len().saturating_sub(1) as f32;
    mode.preferred_content_width() + gap_count * column_gap + scrollbar <= available_width
}

fn choose_table_mode(available_width: f32, column_gap: f32, scrollbar: f32) -> TableMode {
    if mode_fits(TableMode::Full, available_width, column_gap, scrollbar) {
        TableMode::Full
    } else if mode_fits(TableMode::Compact, available_width, column_gap, scrollbar) {
        TableMode::Compact
    } else if mode_fits(
        TableMode::NarrowWithIcon,
        available_width,
        column_gap,
        scrollbar,
    ) {
        TableMode::NarrowWithIcon
    } else {
        TableMode::Narrow
    }
}

fn allocate_weighted<const N: usize>(
    available: f32,
    minimums: [f32; N],
    weights: [f32; N],
) -> [f32; N] {
    let available = available.max(0.0);
    let minimum_total: f32 = minimums.iter().sum();
    if available <= minimum_total {
        let scale = if minimum_total > 0.0 {
            available / minimum_total
        } else {
            0.0
        };
        return minimums.map(|minimum| minimum * scale);
    }

    let mut widths = [0.0; N];
    let mut active = [true; N];
    let mut remaining = available;

    loop {
        let active_weight: f32 = (0..N)
            .filter(|&index| active[index])
            .map(|index| weights[index])
            .sum();
        if active_weight <= 0.0 {
            break;
        }

        let mut clamped_any = false;
        for index in 0..N {
            if active[index] && remaining * weights[index] / active_weight < minimums[index] {
                widths[index] = minimums[index];
                remaining -= minimums[index];
                active[index] = false;
                clamped_any = true;
            }
        }

        if !clamped_any {
            for index in 0..N {
                if active[index] {
                    widths[index] = remaining * weights[index] / active_weight;
                }
            }
            break;
        }
    }

    widths
}

fn compute_table_widths(content_width: f32, mode: TableMode) -> TableWidths {
    // Fixed columns keep their handoff sizes while there is enough room. On extremely
    // narrow windows they scale with the flexible minimums so the table never over-allocates.
    let fixed_scale = (content_width / mode.preferred_content_width()).min(1.0);
    let mut widths = TableWidths {
        expand: EXPAND_WIDTH * fixed_scale,
        star: STAR_WIDTH * fixed_scale,
        icon: if matches!(mode, TableMode::Narrow) {
            0.0
        } else {
            ICON_WIDTH * fixed_scale
        },
        title: 0.0,
        manufacturer: 0.0,
        year: if matches!(mode, TableMode::Full | TableMode::Compact) {
            YEAR_WIDTH * fixed_scale
        } else {
            0.0
        },
        set: 0.0,
        play_count: if matches!(mode, TableMode::Full) {
            PLAYS_WIDTH * fixed_scale
        } else {
            0.0
        },
        status: 0.0,
    };
    let fixed_width = widths.expand + widths.star + widths.icon + widths.year + widths.play_count;
    let flexible_width = (content_width - fixed_width).max(0.0);

    match mode {
        TableMode::Full => {
            let [title, manufacturer, set, status] = allocate_weighted(
                flexible_width,
                [130.0, 80.0, 64.0, 96.0],
                [1.5, 1.0, 0.7, 0.8],
            );
            widths.title = title;
            widths.manufacturer = manufacturer;
            widths.set = set;
            widths.status = status;
        }
        TableMode::Compact => {
            let [title, status] = allocate_weighted(flexible_width, [130.0, 96.0], [1.5, 0.8]);
            widths.title = title;
            widths.status = status;
        }
        TableMode::NarrowWithIcon => {
            let [title, status] = allocate_weighted(flexible_width, [110.0, 80.0], [1.5, 0.8]);
            widths.title = title;
            widths.status = status;
        }
        TableMode::Narrow => {
            let [title, status] = allocate_weighted(flexible_width, [88.0, 64.0], [1.5, 0.8]);
            widths.title = title;
            widths.status = status;
        }
    }

    widths
}

fn table_column(column: TableColumn, mode: TableMode, widths: &TableWidths) -> Column {
    let width = widths.get(column);
    match column {
        TableColumn::Expand
        | TableColumn::Star
        | TableColumn::Icon
        | TableColumn::Year
        | TableColumn::PlayCount => Column::exact(width),
        // STATUS is always the final visible column. Let it absorb rounding and
        // small viewport changes so the right edge cannot disappear again.
        TableColumn::Status => Column::remainder()
            .at_least(mode.minimum_width(column).min(width))
            .clip(true),
        TableColumn::Title | TableColumn::Manufacturer | TableColumn::Set => Column::initial(width)
            .at_least(mode.minimum_width(column).min(width))
            .clip(true)
            .resizable(true),
    }
}

fn table_content_width(
    available_width: f32,
    column_count: usize,
    column_gap: f32,
    scrollbar: f32,
) -> f32 {
    let gap_count = column_count.saturating_sub(1) as f32;
    (available_width - gap_count * column_gap - scrollbar).max(0.0)
}

fn header_text(column: TableColumn) -> &'static str {
    match column {
        TableColumn::Expand | TableColumn::Icon => "",
        TableColumn::Star => "★",
        TableColumn::Title => "TITLE",
        TableColumn::Manufacturer => "MANUFACTURER",
        TableColumn::Year => "YEAR",
        TableColumn::Set => "SET",
        TableColumn::PlayCount => "PLAYS",
        TableColumn::Status => "STATUS",
    }
}

fn sortable_column(column: TableColumn) -> Option<SortColumn> {
    match column {
        TableColumn::Title => Some(SortColumn::Name),
        TableColumn::Manufacturer => Some(SortColumn::Manufacturer),
        TableColumn::Year => Some(SortColumn::Year),
        TableColumn::Set => Some(SortColumn::Set),
        TableColumn::PlayCount => Some(SortColumn::PlayCount),
        TableColumn::Status => Some(SortColumn::Status),
        TableColumn::Expand | TableColumn::Star | TableColumn::Icon => None,
    }
}

pub(crate) fn apply_header_sort_click(state: &mut RedesignState, clicked: SortColumn) {
    if is_header_sort_active(state, clicked) {
        state.sort_direction = match state.sort_direction {
            SortDirection::Ascending => SortDirection::Descending,
            SortDirection::Descending => SortDirection::Ascending,
        };
    } else {
        state.sort_column = clicked;
        state.sort_direction = if clicked == SortColumn::PlayCount {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        };
    }
    state.user_sort_override = true;
    state.mark_table_dirty();
}

pub fn show_game_table(
    ui: &mut egui::Ui,
    app: &mut MameApp,
    state: &mut RedesignState,
    action: &mut LibraryAction,
) {
    use crate::models::LoadingStage;

    match app.loading_stage {
        LoadingStage::LoadingMame => {
            loading_message(ui, "Loading MAME database…", true);
            return;
        }
        LoadingStage::ScanningRoms => {
            ui.centered_and_justified(|ui| {
                ui.spinner();
                ui.add_space(8.0);
                let (current, total) = app.loading_progress;
                if total > 0 {
                    ui.add(
                        egui::ProgressBar::new(current as f32 / total as f32)
                            .text(format!("Scanning ROMs {current}/{total}"))
                            .desired_width(320.0),
                    );
                } else {
                    ui.label(msg("Scanning ROM files…"));
                }
            });
            return;
        }
        LoadingStage::Error => {
            loading_message(
                ui,
                "Failed to load games. Check MAME path in Settings → Directories.",
                false,
            );
            return;
        }
        LoadingStage::Idle if app.games.is_empty() => {
            loading_message(ui, "Waiting for MAME configuration…", true);
            return;
        }
        LoadingStage::Complete | LoadingStage::Idle => {}
    }

    if state.table_rows_dirty {
        rebuild_table_rows(app, state);
    }

    if state.table_rows.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(msg("No games match this search or filter."));
        });
        return;
    }

    let scroll_h = ui.available_height().max(120.0);
    let body_h = (scroll_h - RedesignTokens::HEADER_ROW_HEIGHT).max(80.0);

    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(16, 0))
        .show(ui, |ui| {
            let previous_scroll = ui.spacing().scroll;
            let previous_item_spacing = ui.spacing().item_spacing;
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                floating: false,
                bar_width: 10.0,
                ..previous_scroll
            };
            // TableBody adds item_spacing.y to every virtual row. Keep it at
            // zero so ROW_HEIGHT remains the actual 44 px row height; the 1 px
            // divider is painted explicitly below.
            ui.spacing_mut().item_spacing = egui::vec2(TABLE_COLUMN_GAP, 0.0);

            // Body painters are clipped inside the scroll area's content box.
            // Keep the outer painter so row hover can include the frame's 16 px
            // horizontal padding, while the body clip below still constrains Y.
            let table_painter = ui.painter().clone();
            let row_x_range = ui
                .max_rect()
                .expand2(egui::vec2(TABLE_ROW_HORIZONTAL_PADDING, 0.0))
                .x_range();

            let scrollbar = ui.spacing().scroll.allocated_width();
            let available_width = ui.available_width();
            let mode = choose_table_mode(available_width, TABLE_COLUMN_GAP, scrollbar);
            let columns = mode.columns();
            let content_width =
                table_content_width(available_width, columns.len(), TABLE_COLUMN_GAP, scrollbar);
            let widths = compute_table_widths(content_width, mode);
            // TableBuilder owns its resize state. Key it by the current logical
            // width so a window resize recalculates safe proportions, while a
            // user-adjusted layout remains stable for that viewport width.
            let viewport_width_key = available_width.round() as i32;

            let mut table = TableBuilder::new(ui)
                .id_salt(("redesign_game_table", mode, viewport_width_key))
                .striped(false)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .min_scrolled_height(0.0)
                .max_scroll_height(body_h)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .vscroll(true)
                .drag_to_scroll(true);

            if std::mem::take(&mut state.scroll_to_selected_row)
                && let Some(selected_row) = state.selected_row
            {
                table = table.scroll_to_row(selected_row, None);
            }

            for &column in columns {
                table = table.column(table_column(column, mode, &widths));
            }

            let mut clicked_sort: Option<SortColumn> = None;

            table
                .header(RedesignTokens::HEADER_ROW_HEIGHT, |mut header| {
                    for &column in columns {
                        header.col(|ui| {
                            let base_text = header_text(column);
                            if let Some(sort_col) = sortable_column(column) {
                                let is_active = is_header_sort_active(state, sort_col);
                                let label_text = if is_active {
                                    let arrow = match state.sort_direction {
                                        SortDirection::Ascending => "▲",
                                        SortDirection::Descending => "▼",
                                    };
                                    format!("{base_text} {arrow}")
                                } else {
                                    base_text.to_string()
                                };
                                let color = if is_active {
                                    RedesignTokens::ACCENT
                                } else {
                                    RedesignTokens::TEXT_FAINT
                                };
                                let resp = ui.add(
                                    egui::Label::new(header_label_with_color(&label_text, color))
                                        .sense(egui::Sense::click())
                                        .selectable(false),
                                );
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    clicked_sort = Some(sort_col);
                                }
                            } else {
                                ui.label(header_label(base_text));
                            }
                        });
                    }
                })
                .body(|mut body| {
                    let row_count = state.table_rows.len();
                    let body_clip = body.ui_mut().clip_rect();
                    let row_painter = table_painter.with_clip_rect(egui::Rect::from_x_y_ranges(
                        table_painter.clip_rect().x_range(),
                        body_clip.y_range(),
                    ));
                    body.rows(RedesignTokens::ROW_HEIGHT, row_count, |mut row| {
                        let hover_background = row_painter.add(egui::Shape::Noop);
                        // egui_extras remembers row hover from the previous frame.
                        // Disable that delayed paint and use the current response below.
                        row.set_hovered(false);
                        let Some(table_row) = state.table_rows.get(row.index()).cloned() else {
                            return;
                        };
                        render_table_row(
                            &mut row,
                            app,
                            state,
                            action,
                            &table_row,
                            columns,
                            &row_painter,
                            hover_background,
                            row_x_range,
                        );
                    });
                });

            if let Some(sort_col) = clicked_sort {
                apply_header_sort_click(state, sort_col);
                app.config.sort_column = state.sort_column;
                app.config.sort_direction = state.sort_direction;
                if app.config.preferences.auto_save {
                    app.save_config();
                }
            }

            ui.spacing_mut().scroll = previous_scroll;
            ui.spacing_mut().item_spacing = previous_item_spacing;
        });
}

fn loading_message(ui: &mut egui::Ui, text: &str, spinner: bool) {
    ui.centered_and_justified(|ui| {
        if spinner {
            ui.spinner();
            ui.add_space(8.0);
        }
        ui.label(msg(text));
    });
}

fn msg(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .size(13.0)
        .color(RedesignTokens::TEXT_FAINT)
}

fn header_label(text: &str) -> egui::RichText {
    header_label_with_color(text, RedesignTokens::TEXT_FAINT)
}

fn header_label_with_color(text: &str, color: egui::Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(fonts::bold(11.0))
        .color(color)
        .extra_letter_spacing(0.8)
}

fn clipped_label(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) {
    ui.add(egui::Label::new(text).truncate().selectable(false));
}

fn clickable_cell_text(
    ui: &mut egui::Ui,
    text: &str,
    font: egui::FontId,
    idle_color: egui::Color32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        if response.hovered() {
            RedesignTokens::TEXT_BRIGHT
        } else {
            idle_color
        },
    );
    response
}

fn table_row_background_rect(row_rect: egui::Rect, x_range: egui::Rangef) -> egui::Rect {
    egui::Rect::from_x_y_ranges(x_range, row_rect.y_range())
}

pub fn rebuild_table_rows(app: &MameApp, state: &mut RedesignState) {
    let filtered = app.game_index_manager.get_filtered_games();
    let filters_active = !app.config.filter_settings.search_text.is_empty()
        || state.selected_manufacturer.is_some()
        || state.selected_category.is_some()
        || state.year_decade.is_some()
        || state.chd_only;

    state.table_rows = build_table_rows(
        &app.games,
        filtered,
        app.game_index_manager.game_index.as_ref(),
        &state.expanded_parents,
        state.collection,
        &app.config.favorite_games,
        &app.config.game_stats,
        state.sort_column,
        state.sort_direction,
        state.user_sort_override,
        filters_active,
        app.config.filter_settings.hide_romless_systems,
    );
    state.sync_selected_row_with_game(app.selected_game);
    state.table_rows_dirty = false;
}

pub(crate) fn collection_matches_game(
    collection: RedesignCollection,
    game: &Game,
    favorite_games: &HashSet<String>,
    game_stats: &HashMap<String, GameStats>,
) -> bool {
    match collection {
        RedesignCollection::AllGames => true,
        RedesignCollection::Available
        | RedesignCollection::Missing
        | RedesignCollection::Issues => collection.matches_status(game.status),
        RedesignCollection::Favorites => favorite_games.contains(&game.name),
        RedesignCollection::RecentlyPlayed => game_stats
            .get(&game.name)
            .is_some_and(|s| s.play_count > 0 || s.last_played.is_some()),
        RedesignCollection::MostPlayed => {
            game_stats.get(&game.name).is_some_and(|s| s.play_count > 0)
        }
    }
}

fn status_sort_rank(status: RomStatus) -> u8 {
    match status {
        RomStatus::Available => 0,
        RomStatus::ChdRequired => 1,
        RomStatus::ChdMissing => 2,
        RomStatus::Preliminary => 3,
        RomStatus::Incorrect => 4,
        RomStatus::NotWorking => 5,
        RomStatus::Missing => 6,
        RomStatus::Unknown => 7,
    }
}

fn play_count_for(game: &Game, game_stats: &HashMap<String, GameStats>) -> u32 {
    game_stats
        .get(&game.name)
        .map_or(game.play_count, |s| s.play_count)
}

fn last_played_for<'a>(game: &Game, game_stats: &'a HashMap<String, GameStats>) -> &'a str {
    game_stats
        .get(&game.name)
        .and_then(|s| s.last_played.as_deref())
        .unwrap_or("")
}

fn compare_games(
    a: &Game,
    b: &Game,
    sort_column: SortColumn,
    sort_direction: SortDirection,
    game_stats: &HashMap<String, GameStats>,
) -> Ordering {
    let base = match sort_column {
        SortColumn::Name => a
            .description
            .to_lowercase()
            .cmp(&b.description.to_lowercase()),
        SortColumn::Manufacturer => a
            .manufacturer
            .to_lowercase()
            .cmp(&b.manufacturer.to_lowercase()),
        SortColumn::Year => {
            let ay = a.year.trim().parse::<u16>();
            let by = b.year.trim().parse::<u16>();
            match (ay, by) {
                (Ok(ya), Ok(yb)) => ya.cmp(&yb),
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                (Err(_), Err(_)) => a.year.cmp(&b.year),
            }
        }
        SortColumn::Set => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        SortColumn::Status => status_sort_rank(a.status).cmp(&status_sort_rank(b.status)),
        SortColumn::Category => a.category.to_lowercase().cmp(&b.category.to_lowercase()),
        SortColumn::PlayCount => play_count_for(a, game_stats).cmp(&play_count_for(b, game_stats)),
    };
    let ordered = match sort_direction {
        SortDirection::Ascending => base,
        SortDirection::Descending => base.reverse(),
    };
    ordered
        .then_with(|| {
            a.description
                .to_lowercase()
                .cmp(&b.description.to_lowercase())
        })
        .then_with(|| a.name.cmp(&b.name))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn is_header_sort_active(state: &RedesignState, sort_col: SortColumn) -> bool {
    if matches!(
        state.collection,
        RedesignCollection::RecentlyPlayed | RedesignCollection::MostPlayed
    ) && !state.user_sort_override
    {
        return false;
    }
    state.sort_column == sort_col
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_table_rows(
    games: &[Game],
    filtered: &[usize],
    game_index: Option<&GameIndex>,
    expanded_parents: &HashSet<String>,
    collection: RedesignCollection,
    favorite_games: &HashSet<String>,
    game_stats: &HashMap<String, GameStats>,
    sort_column: SortColumn,
    sort_direction: SortDirection,
    user_sorted: bool,
    filters_active: bool,
    hide_romless_systems: bool,
) -> Vec<TableRow> {
    let hidden = |game: &Game| hide_romless_systems && !game.requires_roms;
    // Only build fallback name/clone maps when GameIndex is unavailable (e.g. unit tests).
    let fallback_maps = if game_index.is_none() {
        let mut name_to_idx: HashMap<&str, usize> = HashMap::with_capacity(games.len());
        let mut parent_to_clones: HashMap<&str, Vec<usize>> = HashMap::new();
        for (idx, game) in games.iter().enumerate() {
            name_to_idx.insert(game.name.as_str(), idx);
            if let Some(parent) = game.parent.as_deref()
                && !parent.is_empty()
            {
                parent_to_clones.entry(parent).or_default().push(idx);
            }
        }
        Some((name_to_idx, parent_to_clones))
    } else {
        None
    };

    struct ParentFamily {
        index: usize,
        is_orphan_clone: bool,
        parent_matched: bool,
        matched_clones: Vec<usize>,
    }

    let mut parent_pos: HashMap<usize, usize> = HashMap::new();
    let mut families: Vec<ParentFamily> = Vec::new();
    let mut orphan_clones: Vec<usize> = Vec::new();

    for &idx in filtered {
        let Some(game) = games.get(idx) else {
            continue;
        };
        if hidden(game) || !collection_matches_game(collection, game, favorite_games, game_stats) {
            continue;
        }

        if !game.is_clone {
            if let Some(&pos) = parent_pos.get(&idx) {
                families[pos].parent_matched = true;
            } else {
                parent_pos.insert(idx, families.len());
                families.push(ParentFamily {
                    index: idx,
                    is_orphan_clone: false,
                    parent_matched: true,
                    matched_clones: Vec::new(),
                });
            }
            continue;
        }

        let parent_idx = game.parent.as_deref().and_then(|parent_name| {
            if let Some(gi) = game_index {
                gi.get_game_index(parent_name)
            } else if let Some((ref name_to_idx, _)) = fallback_maps {
                name_to_idx.get(parent_name).copied()
            } else {
                None
            }
        });

        if parent_idx.is_some_and(|p_idx| games.get(p_idx).is_some_and(hidden)) {
            // Some systems with their own media (e.g. FDS) clone a ROM-free
            // system. Keep a matching clone actionable when this filter hides
            // its parent, by giving it a row of its own.
            families.push(ParentFamily {
                index: idx,
                is_orphan_clone: false,
                parent_matched: true,
                matched_clones: Vec::new(),
            });
        } else if let Some(p_idx) = parent_idx {
            if let Some(&pos) = parent_pos.get(&p_idx) {
                if !families[pos].matched_clones.contains(&idx) {
                    families[pos].matched_clones.push(idx);
                }
            } else {
                parent_pos.insert(p_idx, families.len());
                families.push(ParentFamily {
                    index: p_idx,
                    is_orphan_clone: false,
                    parent_matched: false,
                    matched_clones: vec![idx],
                });
            }
        } else {
            orphan_clones.push(idx);
        }
    }

    for idx in orphan_clones {
        families.push(ParentFamily {
            index: idx,
            is_orphan_clone: true,
            parent_matched: true,
            matched_clones: Vec::new(),
        });
    }

    let family_max_plays = |fam: &ParentFamily| -> u32 {
        let parent_plays = games
            .get(fam.index)
            .map_or(0, |g| play_count_for(g, game_stats));
        let clone_max = fam
            .matched_clones
            .iter()
            .filter_map(|&c| games.get(c))
            .map(|g| play_count_for(g, game_stats))
            .max()
            .unwrap_or(0);
        parent_plays.max(clone_max)
    };

    let family_max_last_played = |fam: &ParentFamily| -> &str {
        let mut best = games
            .get(fam.index)
            .map_or("", |g| last_played_for(g, game_stats));
        for &c in &fam.matched_clones {
            if let Some(g) = games.get(c) {
                let lp = last_played_for(g, game_stats);
                if lp > best {
                    best = lp;
                }
            }
        }
        best
    };

    if !user_sorted && collection == RedesignCollection::RecentlyPlayed {
        families.sort_by(|a, b| {
            let lp_cmp = family_max_last_played(b).cmp(family_max_last_played(a));
            let play_cmp = family_max_plays(b).cmp(&family_max_plays(a));
            lp_cmp.then(play_cmp).then_with(|| {
                compare_games(
                    &games[a.index],
                    &games[b.index],
                    SortColumn::Name,
                    SortDirection::Ascending,
                    game_stats,
                )
            })
        });
    } else if !user_sorted && collection == RedesignCollection::MostPlayed {
        families.sort_by(|a, b| {
            let play_cmp = family_max_plays(b).cmp(&family_max_plays(a));
            let lp_cmp = family_max_last_played(b).cmp(family_max_last_played(a));
            play_cmp.then(lp_cmp).then_with(|| {
                compare_games(
                    &games[a.index],
                    &games[b.index],
                    SortColumn::Name,
                    SortDirection::Ascending,
                    game_stats,
                )
            })
        });
    } else {
        families.sort_by(|a, b| {
            if sort_column == SortColumn::PlayCount {
                let cmp = family_max_plays(a).cmp(&family_max_plays(b));
                let directed = match sort_direction {
                    SortDirection::Ascending => cmp,
                    SortDirection::Descending => cmp.reverse(),
                };
                directed.then_with(|| {
                    compare_games(
                        &games[a.index],
                        &games[b.index],
                        SortColumn::Name,
                        SortDirection::Ascending,
                        game_stats,
                    )
                })
            } else {
                compare_games(
                    &games[a.index],
                    &games[b.index],
                    sort_column,
                    sort_direction,
                    game_stats,
                )
            }
        });
    }

    let mut rows = Vec::with_capacity(families.len());
    for fam in families {
        if fam.is_orphan_clone {
            rows.push(TableRow::Clone { index: fam.index });
            continue;
        }

        let parent = &games[fam.index];
        let family_clones: &[usize] = if let Some(gi) = game_index {
            gi.get_clone_indices(&parent.name)
        } else if let Some((_, ref parent_to_clones)) = fallback_maps {
            parent_to_clones
                .get(parent.name.as_str())
                .map(Vec::as_slice)
                .unwrap_or(&[])
        } else {
            &[]
        };
        let all_clones = || {
            family_clones
                .iter()
                .copied()
                .filter(|&clone| games.get(clone).is_some_and(|game| !hidden(game)))
        };

        let clone_count = if !filters_active && collection == RedesignCollection::AllGames {
            all_clones().count()
        } else {
            fam.matched_clones.len()
        };
        rows.push(TableRow::Parent {
            index: fam.index,
            clone_count,
        });

        let manual_expanded = expanded_parents.contains(&parent.name);
        let auto_expand_clones = !fam.parent_matched
            || (matches!(
                collection,
                RedesignCollection::Favorites
                    | RedesignCollection::RecentlyPlayed
                    | RedesignCollection::MostPlayed
            ) && !fam.matched_clones.is_empty());

        if auto_expand_clones || manual_expanded {
            let mut clones_to_emit: Vec<usize> =
                if !filters_active && collection == RedesignCollection::AllGames {
                    all_clones().collect()
                } else {
                    fam.matched_clones
                };

            clones_to_emit.sort_by(|&a, &b| {
                compare_games(
                    &games[a],
                    &games[b],
                    sort_column,
                    sort_direction,
                    game_stats,
                )
            });

            for cidx in clones_to_emit {
                rows.push(TableRow::Clone { index: cidx });
            }
        }
    }

    rows
}

#[allow(clippy::too_many_arguments)]
fn render_table_row(
    row: &mut egui_extras::TableRow<'_, '_>,
    app: &mut MameApp,
    state: &mut RedesignState,
    action: &mut LibraryAction,
    table_row: &TableRow,
    columns: &[TableColumn],
    hover_painter: &egui::Painter,
    hover_background: egui::layers::ShapeIdx,
    row_x_range: egui::Rangef,
) {
    let row_index = row.index();
    let (index, is_clone, clone_count) = match table_row {
        TableRow::Parent { index, clone_count } => (*index, false, *clone_count),
        TableRow::Clone { index } => (*index, true, 0),
    };

    let Some(game) = app.games.get(index).cloned() else {
        return;
    };

    let game_name = game.name.clone();
    let is_selected = state.selected_row == Some(row_index) || app.selected_game == Some(index);
    let mut suppress_row_open = false;
    let mut interactive_child_hovered = false;

    for &column in columns {
        match column {
            TableColumn::Expand => row.col(|ui| {
                if is_clone || clone_count == 0 {
                    return;
                }
                let expanded = state.expanded_parents.contains(&game_name);
                let chevron = if expanded { "▾" } else { "▸" };
                let response = clickable_cell_text(
                    ui,
                    chevron,
                    fonts::regular(10.0),
                    RedesignTokens::TEXT_FAINT,
                );
                interactive_child_hovered |= response.hovered();
                if response.clicked() {
                    suppress_row_open = true;
                    if expanded {
                        state.expanded_parents.remove(&game_name);
                    } else {
                        state.expanded_parents.insert(game_name.clone());
                    }
                    state.mark_table_dirty();
                }
            }),
            TableColumn::Star => row.col(|ui| {
                let is_fav = app.config.favorite_games.contains(&game_name);
                let star = if is_fav { "★" } else { "☆" };
                let color = if is_fav {
                    RedesignTokens::STATUS_WARN
                } else {
                    RedesignTokens::STAR_INACTIVE
                };
                let response = clickable_cell_text(ui, star, fonts::regular(14.0), color);
                interactive_child_hovered |= response.hovered();
                if response.clicked() {
                    suppress_row_open = true;
                    action.toggle_favorite = Some(game_name.clone());
                }
            }),
            TableColumn::Icon => row.col(|ui| {
                let texture = table_icon_texture(ui, app, state, &game);
                paint_table_icon(ui, texture, is_clone);
            }),
            TableColumn::Title => row.col(|ui| {
                let title = if is_clone {
                    format!("↳ {}", game.description)
                } else if clone_count > 0 {
                    format!("{}  ·  {clone_count} clones", game.description)
                } else {
                    game.description.clone()
                };
                clipped_label(
                    ui,
                    egui::RichText::new(title)
                        .font(fonts::semibold(13.0))
                        .color(if is_clone {
                            RedesignTokens::TEXT_SECONDARY
                        } else {
                            RedesignTokens::TEXT_PRIMARY
                        }),
                );
            }),
            TableColumn::Manufacturer => row.col(|ui| {
                clipped_label(
                    ui,
                    egui::RichText::new(&game.manufacturer)
                        .font(fonts::regular(12.0))
                        .color(RedesignTokens::TEXT_SECONDARY),
                );
            }),
            TableColumn::Year => row.col(|ui| {
                clipped_label(
                    ui,
                    egui::RichText::new(&game.year)
                        .font(fonts::regular(12.0))
                        .color(RedesignTokens::TEXT_SECONDARY),
                );
            }),
            TableColumn::Set => row.col(|ui| {
                clipped_label(
                    ui,
                    egui::RichText::new(format!("{}.zip", game.name))
                        .monospace()
                        .size(12.0)
                        .color(RedesignTokens::TEXT_MUTED),
                );
            }),
            TableColumn::PlayCount => row.col(|ui| {
                let plays = play_count_for(&game, &app.config.game_stats);
                clipped_label(
                    ui,
                    egui::RichText::new(plays.to_string())
                        .font(fonts::regular(12.0))
                        .color(if plays > 0 {
                            RedesignTokens::TEXT_PRIMARY
                        } else {
                            RedesignTokens::TEXT_MUTED
                        }),
                );
            }),
            TableColumn::Status => row.col(|ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.set_max_width(ui.available_width());
                    status_dot(ui, RedesignTokens::status_color(game.status));
                    clipped_label(
                        ui,
                        egui::RichText::new(RedesignTokens::status_label(game.status))
                            .font(fonts::regular(12.0))
                            .color(RedesignTokens::TEXT_SECONDARY),
                    );
                });
            }),
        };
    }

    let row_response = row.response();
    let bg_rect = table_row_background_rect(row_response.rect, row_x_range);
    if is_selected {
        hover_painter.set(
            hover_background,
            egui::Shape::rect_filled(bg_rect, egui::CornerRadius::ZERO, RedesignTokens::BG_RAISED),
        );
        let accent_bar =
            egui::Rect::from_min_size(bg_rect.left_top(), egui::vec2(2.0, bg_rect.height()));
        hover_painter.rect_filled(accent_bar, egui::CornerRadius::ZERO, RedesignTokens::ACCENT);
    } else if row_response.hovered() || interactive_child_hovered {
        hover_painter.set(
            hover_background,
            egui::Shape::rect_filled(
                bg_rect,
                egui::CornerRadius::ZERO,
                RedesignTokens::BG_ROW_HOVER,
            ),
        );
    }
    hover_painter.hline(
        row_x_range,
        row_response.rect.bottom() - 0.5,
        egui::Stroke::new(1.0_f32, RedesignTokens::ROW_DIVIDER),
    );
    if row_response.clicked() && !suppress_row_open {
        state.selected_row = Some(row_index);
        action.open_detail = Some(index);
    }
    row_response.context_menu(|ui| {
        let is_fav = app.config.favorite_games.contains(&game_name);
        if ui.button("▶ Play").clicked() {
            state.selected_row = Some(row_index);
            action.play_game = Some(index);
            ui.close();
        }
        if ui.button("ℹ View Details").clicked() {
            state.selected_row = Some(row_index);
            action.open_detail = Some(index);
            ui.close();
        }
        if ui.button("⚙ Game Properties...").clicked() {
            state.selected_row = Some(row_index);
            action.open_properties = Some(index);
            ui.close();
        }
        let fav_label = if is_fav {
            "☆ Remove Favorite"
        } else {
            "★ Add Favorite"
        };
        if ui.button(fav_label).clicked() {
            action.toggle_favorite = Some(game_name.clone());
            ui.close();
        }
        if ui.button("🔍 Verify ROM").clicked() {
            state.selected_row = Some(row_index);
            action.verify_game = Some(index);
            ui.close();
        }
    });
}

pub(crate) fn should_queue_icon_load(icon_manager: &IconManager, rom_name: &str) -> bool {
    !icon_manager.is_icon_missing(rom_name) && !icon_manager.is_icon_pending(rom_name)
}

fn table_icon_texture(
    ui: &mut egui::Ui,
    app: &mut MameApp,
    state: &mut RedesignState,
    game: &Game,
) -> Option<egui::TextureHandle> {
    if app.config.show_rom_icons && app.config.icons_path.is_some() {
        if let Some(texture) = app.icon_manager.rom_icons.get(&game.name).cloned() {
            app.icon_manager.touch_icon(&game.name);
            return Some(texture);
        }

        // Many machines have no icon. One that is known to be missing is not
        // asked for again; only then does a snapshot stand in for it. With
        // on-demand loading turned off there is no icon to wait for.
        if app.config.preferences.performance.enable_lazy_icons
            && !app.icon_manager.is_icon_missing(&game.name)
        {
            if should_queue_icon_load(&app.icon_manager, &game.name) {
                app.queue_icon_load(game.name.clone());
                // A queued icon is started at the beginning of the next frame.
                // Once it is being read, its arrival wakes the window by itself.
                ui.ctx().request_repaint();
            }
            return None;
        }
    }

    load_snapshot_thumbnail(ui.ctx(), state, game, app)
}

fn load_snapshot_thumbnail(
    ctx: &egui::Context,
    state: &mut RedesignState,
    game: &Game,
    app: &MameApp,
) -> Option<egui::TextureHandle> {
    for rom_name in table_artwork_candidates(game) {
        if let Some(texture) =
            state
                .artwork_loader
                .load_artwork(ctx, rom_name, ArtworkType::Screenshot, &app.config)
        {
            return Some(texture);
        }
        // The parent's snapshot is only wanted once the game's own is known
        // to be missing.
        if state
            .artwork_loader
            .is_loading(rom_name, ArtworkType::Screenshot)
        {
            return None;
        }
    }
    None
}

fn table_artwork_candidates(game: &Game) -> Vec<&str> {
    let mut candidates = vec![game.name.as_str()];
    if let Some(parent) = game.parent.as_deref()
        && parent != game.name
    {
        candidates.push(parent);
    }
    candidates
}

fn paint_table_icon(ui: &mut egui::Ui, texture: Option<egui::TextureHandle>, is_clone: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
    let alpha = if is_clone { 0.45 } else { 1.0 };
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(RedesignTokens::RADIUS_SM),
        RedesignTokens::BG_RAISED.linear_multiply(alpha),
    );

    if let Some(texture) = texture {
        paint_contained_icon(ui, rect.shrink(2.0), &texture, alpha);
    }
}

fn paint_contained_icon(
    ui: &egui::Ui,
    rect: egui::Rect,
    texture: &egui::TextureHandle,
    alpha: f32,
) {
    let texture_size = texture.size_vec2();
    if texture_size.x <= 0.0 || texture_size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0
    {
        return;
    }

    let scale = (rect.width() / texture_size.x).min(rect.height() / texture_size.y);
    let image_size = texture_size * scale;
    let image_rect = egui::Rect::from_center_size(rect.center(), image_size);
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter().image(
        texture.id(),
        image_rect,
        uv,
        egui::Color32::WHITE.linear_multiply(alpha),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AppConfig, FilterCategory, FilterSettings, GameIndex, RomStatus};
    use crate::ui::panels::GameIndexManager;

    const SCROLLBAR: f32 = 16.0;

    #[test]
    fn mode_thresholds_keep_required_columns_visible() {
        assert_eq!(
            choose_table_mode(654.0, TABLE_COLUMN_GAP, SCROLLBAR),
            TableMode::Full
        );
        assert_eq!(
            choose_table_mode(653.0, TABLE_COLUMN_GAP, SCROLLBAR),
            TableMode::Compact
        );
        assert_eq!(
            choose_table_mode(423.0, TABLE_COLUMN_GAP, SCROLLBAR),
            TableMode::NarrowWithIcon
        );
        assert_eq!(
            choose_table_mode(333.0, TABLE_COLUMN_GAP, SCROLLBAR),
            TableMode::Narrow
        );
    }

    #[test]
    fn computed_columns_never_exceed_content_budget() {
        for (available, mode) in [
            (900.0, TableMode::Full),
            (500.0, TableMode::Compact),
            (360.0, TableMode::NarrowWithIcon),
            (220.0, TableMode::Narrow),
        ] {
            let columns = mode.columns();
            let content =
                table_content_width(available, columns.len(), TABLE_COLUMN_GAP, SCROLLBAR);
            let widths = compute_table_widths(content, mode);
            let used: f32 = columns.iter().map(|&column| widths.get(column)).sum();
            assert!(
                (used - content).abs() < 0.01,
                "{mode:?} uses {used} from {content}"
            );
        }
    }

    #[test]
    fn hover_background_uses_outer_width_without_changing_row_height() {
        let row_rect = egui::Rect::from_min_size(egui::pos2(24.0, 50.0), egui::vec2(200.0, 44.0));
        let background = table_row_background_rect(row_rect, egui::Rangef::new(8.0, 248.0));

        assert_eq!(background.left(), 8.0);
        assert_eq!(background.right(), 248.0);
        assert_eq!(background.top(), row_rect.top());
        assert_eq!(background.bottom(), row_rect.bottom());
        assert_eq!(background.height(), RedesignTokens::ROW_HEIGHT);
    }

    fn hierarchy_game(name: &str, manufacturer: &str, year: &str, parent: Option<&str>) -> Game {
        Game {
            name: name.to_string(),
            description: name.to_string(),
            manufacturer: manufacturer.to_string(),
            year: year.to_string(),
            driver: "test".to_string(),
            driver_status: "good".to_string(),
            status: RomStatus::Available,
            parent: parent.map(str::to_string),
            category: "Test".to_string(),
            play_count: 0,
            is_clone: parent.is_some(),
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
    fn matching_parent_keeps_all_clones_and_clone_match_promotes_parent_and_expands() {
        let games = vec![
            hierarchy_game("puckman", "Namco", "1980", None),
            hierarchy_game("pacman", "Namco", "1980", Some("puckman")),
        ];
        let index = GameIndex::build_from_slice(&games, HashSet::new());
        let expanded = HashSet::from(["puckman".to_string()]);
        let favs = HashSet::new();
        let stats = HashMap::new();

        // Parent match expanded keeps all clones.
        assert_eq!(
            build_table_rows(
                &games,
                &[0],
                Some(&index),
                &expanded,
                RedesignCollection::AllGames,
                &favs,
                &stats,
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                true
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1,
                },
                TableRow::Clone { index: 1 },
            ]
        );

        // Clone-only match (e.g. searching "pacman") promotes parent and auto-expands matching clone
        // even when expanded_parents is empty.
        assert_eq!(
            build_table_rows(
                &games,
                &[1],
                Some(&index),
                &HashSet::new(),
                RedesignCollection::AllGames,
                &favs,
                &stats,
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                true,
                true
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1,
                },
                TableRow::Clone { index: 1 },
            ]
        );
    }

    #[test]
    fn orphan_clone_without_parent_is_rendered_directly() {
        let games = vec![hierarchy_game("pacman", "Namco", "1980", Some("puckman"))];
        let index = GameIndex::build_from_slice(&games, HashSet::new());
        assert_eq!(
            build_table_rows(
                &games,
                &[0],
                Some(&index),
                &HashSet::new(),
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                true,
                true
            ),
            vec![TableRow::Clone { index: 0 }]
        );
    }

    #[test]
    fn expansion_never_reintroduces_romless_parents_or_clones() {
        let mut games = vec![
            hierarchy_game("media_parent", "Test", "1990", None),
            hierarchy_game("romless_clone", "Test", "1990", Some("media_parent")),
            hierarchy_game("media_clone", "Test", "1990", Some("media_parent")),
            hierarchy_game("romless_parent", "Test", "1990", None),
            hierarchy_game("dependent_clone", "Test", "1990", Some("romless_parent")),
        ];
        games[1].requires_roms = false;
        games[3].requires_roms = false;
        let expanded = HashSet::from(["media_parent".into(), "romless_parent".into()]);
        // Defend even against a stale pre-filtered list containing every row.
        let filtered = [0, 1, 2, 3, 4];
        assert_eq!(
            build_table_rows(
                &games,
                &filtered,
                None,
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                true
            ),
            vec![
                TableRow::Parent {
                    index: 4,
                    clone_count: 0
                },
                TableRow::Parent {
                    index: 0,
                    clone_count: 1
                },
                TableRow::Clone { index: 2 },
            ]
        );
        assert_eq!(
            build_table_rows(
                &games,
                &filtered,
                None,
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                false
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 2
                },
                TableRow::Clone { index: 2 },
                TableRow::Clone { index: 1 },
                TableRow::Parent {
                    index: 3,
                    clone_count: 1
                },
                TableRow::Clone { index: 4 },
            ]
        );
    }

    #[test]
    fn required_clone_is_standalone_only_when_its_romless_parent_is_hidden() {
        let mut games = vec![
            hierarchy_game("famicom", "Nintendo", "1983", None),
            hierarchy_game("fds", "Nintendo", "1986", Some("famicom")),
            hierarchy_game("regular_parent", "Other", "1990", None),
            hierarchy_game("regular_clone", "Nintendo", "1991", Some("regular_parent")),
        ];
        games[0].requires_roms = false;
        let expanded = HashSet::from(["famicom".into()]);
        // Both clones can match a query/manufacturer facet. The one whose parent
        // is excluded by the ROM requirement gets a standalone row, and the
        // other is listed under its parent.
        assert_eq!(
            build_table_rows(
                &games,
                &[1, 3],
                None,
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                true
            ),
            vec![
                TableRow::Parent {
                    index: 1,
                    clone_count: 0
                },
                TableRow::Parent {
                    index: 2,
                    clone_count: 1
                },
                TableRow::Clone { index: 3 },
            ]
        );
        assert_eq!(
            build_table_rows(
                &games,
                &[1, 3],
                None,
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                false
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1
                },
                TableRow::Clone { index: 1 },
                TableRow::Parent {
                    index: 2,
                    clone_count: 1
                },
                TableRow::Clone { index: 3 },
            ]
        );
        assert_eq!(
            build_table_rows(
                &games,
                &[0, 1],
                None,
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                false
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1
                },
                TableRow::Clone { index: 1 },
            ]
        );
        assert_eq!(
            build_table_rows(
                &games,
                &[0, 1],
                None,
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                true
            ),
            vec![TableRow::Parent {
                index: 1,
                clone_count: 0
            }]
        );
    }

    #[test]
    fn manufacturer_and_year_filter_discover_matching_clones_and_promote_parents() {
        let games = vec![
            hierarchy_game("capcom_parent", "Capcom", "1989", None),
            hierarchy_game("bootleg_clone", "Bootleg", "1991", Some("capcom_parent")),
            hierarchy_game("sega_parent", "Sega", "1991", None),
            hierarchy_game("capcom_clone", "Capcom", "1989", Some("sega_parent")),
        ];
        let mut manager = GameIndexManager::new();
        manager.enhanced_search = None;
        manager.game_index = Some(GameIndex::build_from_slice(&games, HashSet::new()));

        let mut filters = FilterSettings {
            year_from: "1980".to_string(),
            year_to: "1989".to_string(),
            ..FilterSettings::default()
        };
        filters.selected_manufacturers.insert("Capcom".to_string());
        manager.update_filtered_games_cache(
            &games,
            FilterCategory::All,
            &filters,
            &HashSet::new(),
            None,
        );

        assert_eq!(manager.get_filtered_games(), &[0, 3]);
        let expanded = HashSet::from(["capcom_parent".to_string()]);
        assert_eq!(
            build_table_rows(
                &games,
                manager.get_filtered_games(),
                manager.game_index.as_ref(),
                &expanded,
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                true,
                true
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 0,
                },
                TableRow::Parent {
                    index: 2,
                    clone_count: 1,
                },
                TableRow::Clone { index: 3 },
            ]
        );
    }

    #[test]
    fn clone_favorites_available_recently_and_most_played_collections_work() {
        let mut games = vec![
            hierarchy_game("puckman", "Namco", "1980", None),
            hierarchy_game("pacman", "Namco", "1980", Some("puckman")),
            hierarchy_game("galaga", "Namco", "1981", None),
        ];
        games[0].status = RomStatus::Missing;
        games[1].status = RomStatus::Available;
        games[2].status = RomStatus::Available;

        let index = GameIndex::build_from_slice(&games, HashSet::new());
        let favs = HashSet::from(["pacman".to_string()]);
        let mut stats = HashMap::new();
        stats.insert(
            "pacman".to_string(),
            GameStats {
                play_count: 3,
                last_played: Some("2026-12-04T10:00:00Z".to_string()),
                total_play_time: 120,
            },
        );
        stats.insert(
            "galaga".to_string(),
            GameStats {
                play_count: 5,
                last_played: Some("2026-12-03T10:00:00Z".to_string()),
                total_play_time: 240,
            },
        );
        let filtered = [0, 1, 2];

        // Available promotes puckman because pacman is Available.
        let avail_rows = build_table_rows(
            &games,
            &filtered,
            Some(&index),
            &HashSet::new(),
            RedesignCollection::Available,
            &favs,
            &stats,
            SortColumn::Name,
            SortDirection::Ascending,
            false,
            false,
            true,
        );
        assert!(avail_rows.contains(&TableRow::Parent {
            index: 0,
            clone_count: 1
        }));
        assert!(avail_rows.contains(&TableRow::Clone { index: 1 }));

        // Favorites discovers starred clone pacman.
        let fav_rows = build_table_rows(
            &games,
            &filtered,
            Some(&index),
            &HashSet::new(),
            RedesignCollection::Favorites,
            &favs,
            &stats,
            SortColumn::Name,
            SortDirection::Ascending,
            false,
            false,
            true,
        );
        assert_eq!(
            fav_rows,
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1,
                },
                TableRow::Clone { index: 1 },
            ]
        );

        // RecentlyPlayed orders pacman (Dec 4) before galaga (Dec 3).
        let recent_rows = build_table_rows(
            &games,
            &filtered,
            Some(&index),
            &HashSet::new(),
            RedesignCollection::RecentlyPlayed,
            &favs,
            &stats,
            SortColumn::Name,
            SortDirection::Ascending,
            false,
            false,
            true,
        );
        assert_eq!(
            recent_rows,
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1,
                },
                TableRow::Clone { index: 1 },
                TableRow::Parent {
                    index: 2,
                    clone_count: 0,
                },
            ]
        );

        // MostPlayed orders galaga (5 plays) before puckman/pacman (3 plays).
        let most_rows = build_table_rows(
            &games,
            &filtered,
            Some(&index),
            &HashSet::new(),
            RedesignCollection::MostPlayed,
            &favs,
            &stats,
            SortColumn::Name,
            SortDirection::Ascending,
            false,
            false,
            true,
        );
        assert_eq!(
            most_rows,
            vec![
                TableRow::Parent {
                    index: 2,
                    clone_count: 0,
                },
                TableRow::Parent {
                    index: 0,
                    clone_count: 1,
                },
                TableRow::Clone { index: 1 },
            ]
        );
    }

    #[test]
    fn clickable_sort_columns_order_parents_cleanly_in_both_directions() {
        let mut games = vec![
            hierarchy_game("z_rom", "Namco", "1982", None),
            hierarchy_game("a_rom", "Capcom", "1991", None),
            hierarchy_game("m_rom", "Atari", "1979", None),
        ];
        games[0].description = "Zeta".to_string();
        games[0].status = RomStatus::Missing;
        games[1].description = "Alpha".to_string();
        games[1].status = RomStatus::Available;
        games[2].description = "Midway".to_string();
        games[2].status = RomStatus::Incorrect;

        let mut stats = HashMap::new();
        stats.insert(
            "z_rom".to_string(),
            GameStats {
                play_count: 10,
                ..Default::default()
            },
        );
        stats.insert(
            "m_rom".to_string(),
            GameStats {
                play_count: 2,
                ..Default::default()
            },
        );

        let index = GameIndex::build_from_slice(&games, HashSet::new());
        let filtered = [0, 1, 2];

        let order_for = |col: SortColumn, dir: SortDirection| -> Vec<usize> {
            build_table_rows(
                &games,
                &filtered,
                Some(&index),
                &HashSet::new(),
                RedesignCollection::AllGames,
                &HashSet::new(),
                &stats,
                col,
                dir,
                true,
                false,
                true,
            )
            .into_iter()
            .map(|r| r.game_index())
            .collect()
        };

        assert_eq!(
            order_for(SortColumn::Name, SortDirection::Ascending),
            vec![1, 2, 0]
        );
        assert_eq!(
            order_for(SortColumn::Name, SortDirection::Descending),
            vec![0, 2, 1]
        );
        assert_eq!(
            order_for(SortColumn::Manufacturer, SortDirection::Ascending),
            vec![2, 1, 0]
        );
        assert_eq!(
            order_for(SortColumn::Year, SortDirection::Ascending),
            vec![2, 0, 1]
        );
        assert_eq!(
            order_for(SortColumn::Set, SortDirection::Ascending),
            vec![1, 2, 0]
        );
        assert_eq!(
            order_for(SortColumn::Status, SortDirection::Ascending),
            vec![1, 2, 0]
        );
        assert_eq!(
            order_for(SortColumn::PlayCount, SortDirection::Descending),
            vec![0, 2, 1]
        );
    }

    #[test]
    fn a_search_that_only_matches_a_clone_lists_it_under_its_parent() {
        let games = vec![
            hierarchy_game("bublbobl", "Taito", "1986", None),
            hierarchy_game("bublcave", "bootleg", "2012", Some("bublbobl")),
            hierarchy_game("ddonpach", "Cave", "1997", None),
            hierarchy_game("ddonpachj", "Cave", "1997", Some("ddonpach")),
        ];
        let mut manager = GameIndexManager::new();
        manager.enhanced_search = None;
        manager.game_index = Some(GameIndex::build_from_slice(&games, HashSet::new()));
        manager.set_search_all_fields(true);
        let filters = FilterSettings {
            search_text: "cave".to_string(),
            ..FilterSettings::default()
        };
        manager.update_filtered_games_cache(
            &games,
            FilterCategory::All,
            &filters,
            &HashSet::new(),
            None,
        );

        // The search finds the clone by its set name. Its parent does not
        // match, but is listed all the same, opened at the clone that does.
        assert_eq!(manager.get_filtered_games(), &[1, 2, 3]);
        assert_eq!(
            build_table_rows(
                &games,
                manager.get_filtered_games(),
                manager.game_index.as_ref(),
                &HashSet::new(),
                RedesignCollection::AllGames,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                true,
                true,
            ),
            vec![
                TableRow::Parent {
                    index: 0,
                    clone_count: 1,
                },
                TableRow::Clone { index: 1 },
                TableRow::Parent {
                    index: 2,
                    clone_count: 1,
                },
            ]
        );
    }

    #[test]
    fn missing_and_issue_rows_follow_the_sidebar_status_predicates() {
        let mut games = vec![
            hierarchy_game("missing", "Test", "1980", None),
            hierarchy_game("chd_missing", "Test", "1981", None),
            hierarchy_game("chd_required", "Test", "1982", None),
            hierarchy_game("available", "Test", "1983", None),
        ];
        games[0].status = RomStatus::Missing;
        games[1].status = RomStatus::ChdMissing;
        games[2].status = RomStatus::ChdRequired;
        let filtered = [0, 1, 2, 3];

        assert_eq!(
            build_table_rows(
                &games,
                &filtered,
                None,
                &HashSet::new(),
                RedesignCollection::Missing,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                true
            ),
            vec![TableRow::Parent {
                index: 0,
                clone_count: 0,
            }]
        );
        assert_eq!(
            build_table_rows(
                &games,
                &filtered,
                None,
                &HashSet::new(),
                RedesignCollection::Issues,
                &HashSet::new(),
                &HashMap::new(),
                SortColumn::Name,
                SortDirection::Ascending,
                false,
                false,
                true
            ),
            vec![
                TableRow::Parent {
                    index: 1,
                    clone_count: 0,
                },
                TableRow::Parent {
                    index: 2,
                    clone_count: 0,
                },
            ]
        );
    }

    #[test]
    fn b5_missing_and_pending_icons_are_not_requeued_or_repainted() {
        let config = AppConfig::default();
        let mut icon_manager = IconManager::new(&config);

        assert!(should_queue_icon_load(&icon_manager, "pacman"));

        icon_manager.missing_icons.insert("pacman".to_string());
        assert!(!should_queue_icon_load(&icon_manager, "pacman"));

        icon_manager.queue_icon_load("galaga".to_string(), true);
        assert!(icon_manager.is_icon_pending("galaga"));
        assert!(!should_queue_icon_load(&icon_manager, "galaga"));
    }

    #[test]
    fn collection_default_sort_suppresses_title_header_arrow_and_parent_only_favorites_hide_dead_chevron()
     {
        // 1. In RecentlyPlayed/MostPlayed with user_sort_override=false, header active indicator must be false.
        let mut state = RedesignState::default();
        for col in [
            RedesignCollection::RecentlyPlayed,
            RedesignCollection::MostPlayed,
        ] {
            state.collection = col;
            state.user_sort_override = false;
            assert!(!is_header_sort_active(&state, SortColumn::Name));

            state.user_sort_override = true;
            assert!(is_header_sort_active(&state, SortColumn::Name));
        }

        // 2. When parent is favorited and its clone is not, Favorites rows must not advertise a dead chevron.
        let games = vec![
            hierarchy_game("pacman", "Namco", "1980", None),
            hierarchy_game("puckman", "Namco", "1980", Some("pacman")),
        ];
        let favs = HashSet::from(["pacman".to_string()]);
        let index = GameIndex::build_from_slice(&games, favs.clone());
        let rows = build_table_rows(
            &games,
            &[0],
            Some(&index),
            &HashSet::from(["pacman".to_string()]),
            RedesignCollection::Favorites,
            &favs,
            &HashMap::new(),
            SortColumn::Name,
            SortDirection::Ascending,
            false,
            false,
            true,
        );
        assert_eq!(rows.len(), 1);
        match &rows[0] {
            TableRow::Parent { clone_count, .. } => assert_eq!(*clone_count, 0),
            other => panic!("expected Parent row, got {other:?}"),
        }
    }

    #[test]
    fn header_sort_click_in_recent_or_most_played_uses_initial_direction_first() {
        for collection in [
            RedesignCollection::RecentlyPlayed,
            RedesignCollection::MostPlayed,
        ] {
            let mut state = RedesignState::default();
            state.collection = collection;
            state.user_sort_override = false;
            state.sort_column = SortColumn::Name;
            state.sort_direction = SortDirection::Ascending;

            // First click on un-highlighted TITLE must sort Ascending (not flip hidden direction to Descending).
            apply_header_sort_click(&mut state, SortColumn::Name);
            assert!(state.user_sort_override);
            assert_eq!(state.sort_column, SortColumn::Name);
            assert_eq!(state.sort_direction, SortDirection::Ascending);

            // Second click on now-active TITLE flips Ascending -> Descending.
            apply_header_sort_click(&mut state, SortColumn::Name);
            assert_eq!(state.sort_direction, SortDirection::Descending);

            // Reset to un-highlighted state with PlayCount pre-selected: first click on PLAYS -> Descending.
            state.user_sort_override = false;
            state.sort_column = SortColumn::PlayCount;
            state.sort_direction = SortDirection::Descending;
            apply_header_sort_click(&mut state, SortColumn::PlayCount);
            assert!(state.user_sort_override);
            assert_eq!(state.sort_direction, SortDirection::Descending);
        }
    }
}
