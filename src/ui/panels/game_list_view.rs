// src/ui/panels/game_list_view.rs
// Modern list view implementation matching the mockup design

use crate::models::{
    FilterCategory, FilterSettings, Game, GameIndex, GameListColors, RomSetType, RomStatus,
    SortColumn,
};
use crate::ui::panels::game_list::{
    contrast_text_colors, ensure_contrast, is_light_color, resolve_clone_text_color,
};
use crate::utils::hardware_filter::HardwareFilter;
use eframe::egui;
use egui::{Color32, FontId, RichText, Sense, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// Animation state for smooth transitions
pub struct AnimationState {
    start_time: Instant,
    duration: f32,
}

impl AnimationState {
    fn is_finished(&self) -> bool {
        self.start_time.elapsed().as_secs_f32() >= self.duration
    }
}

/// State management for the list view
#[derive(Default)]
pub struct ListViewState {
    expansion_animations: HashMap<String, AnimationState>,
    hovered_item: Option<String>,
}

/// Modern list view widget for games
pub struct GameListView {
    state: ListViewState,

    // Caching
    filtered_indices_cache: Vec<usize>,
    pub scroll_to_row: Option<usize>,
    cache_valid: bool,
    last_filter_hash: u64,
    last_search_text: String,

    // Sorting
    sort_column: SortColumn,
    sort_ascending: bool,

    // Clone text color override
    clone_color: Option<[f32; 3]>,
}

impl GameListView {
    pub fn new() -> Self {
        Self {
            state: ListViewState::default(),
            filtered_indices_cache: Vec::new(),
            scroll_to_row: None,
            cache_valid: false,
            last_filter_hash: 0,
            last_search_text: String::new(),
            sort_column: SortColumn::Name,
            sort_ascending: true,
            clone_color: None,
        }
    }

    pub fn set_clone_color(&mut self, color: Option<[f32; 3]>) {
        self.clone_color = color;
    }

    pub fn invalidate_cache(&mut self) {
        self.cache_valid = false;
    }

    pub fn row_count(&self) -> usize {
        self.filtered_indices_cache.len()
    }

    pub fn game_idx_at_row(&self, row: usize) -> Option<usize> {
        self.filtered_indices_cache.get(row).copied()
    }

    pub fn row_for_game_idx(&self, game_idx: usize) -> Option<usize> {
        self.filtered_indices_cache
            .iter()
            .position(|&idx| idx == game_idx)
    }

    /// Main show function - renders the list view
    pub fn show(
        &mut self,
        ui: &mut Ui,
        games: &[Game],
        filters: &FilterSettings,
        selected: &mut Option<usize>,
        expanded_parents: &mut HashMap<String, bool>,
        favorites: &HashSet<String>,
        icons: &mut HashMap<String, egui::TextureHandle>,
        show_icons: bool,
        _icon_size: u32,
        game_index: Option<&GameIndex>,
        category: FilterCategory,
        _column_widths: &mut crate::models::ColumnWidths,
        _visible_columns: &crate::models::VisibleColumns,
        default_icon: Option<&egui::TextureHandle>,
        game_stats: &HashMap<String, crate::models::GameStats>,
        hardware_filter: Option<&HardwareFilter>, // Placeholder for hardware filter
        _has_catver: bool,
        pre_filtered_indices: Option<&[usize]>,
        theme_colors: Option<&GameListColors>,
    ) -> (bool, Option<String>, bool) {
        let mut double_clicked = false;
        let mut favorite_toggled = None;
        let mut properties_requested = false;

        let colors = theme_colors.cloned().unwrap_or_default();
        let (_, secondary_text) = contrast_text_colors(colors.row_bg_even);

        // Apply theme-aware widget fills
        ui.style_mut().visuals.widgets.noninteractive.bg_fill = colors.header_bg;
        ui.style_mut().visuals.widgets.inactive.bg_fill = colors.row_bg_even;
        ui.style_mut().visuals.widgets.hovered.bg_fill = colors.row_bg_odd;
        ui.style_mut().animation_time = 0.15;

        // Check if filter changed
        let current_filter_hash =
            self.calculate_filter_hash(filters, favorites, expanded_parents, category);

        if current_filter_hash != self.last_filter_hash
            || filters.search_text != self.last_search_text
        {
            self.cache_valid = false;
            self.last_filter_hash = current_filter_hash;
            self.last_search_text = filters.search_text.clone();
        }

        // Update cache if needed
        if !self.cache_valid {
            self.update_cache(
                games,
                filters,
                favorites,
                expanded_parents,
                game_index,
                category,
                hardware_filter,
                pre_filtered_indices,
            );
        }

        let filtered_count = self.filtered_indices_cache.len();
        let total_count = games.len();

        // Games count - show filtered vs total
        ui.horizontal(|ui| {
            if filtered_count < total_count {
                ui.label(
                    RichText::new(format!(
                        "Showing {} of {} games",
                        filtered_count, total_count
                    ))
                    .size(12.0)
                    .color(secondary_text),
                );
            } else {
                ui.label(
                    RichText::new(format!("Showing {} games", total_count))
                        .size(12.0)
                        .color(secondary_text),
                );
            }
        });

        ui.add_space(8.0);

        // Clean up finished animations
        self.state
            .expansion_animations
            .retain(|_, anim| !anim.is_finished());

        // Request repaint if animations are running
        if !self.state.expansion_animations.is_empty() {
            ui.ctx().request_repaint();
        }

        // Virtual scrolling implementation
        let item_height = 80.0; // Height of each item including spacing
        let clone_item_height = 64.0; // Height of clone items

        // Main scroll area with virtual scrolling
        let mut scroll_target = self.scroll_to_row.take();
        egui::ScrollArea::vertical()
            .id_salt("game_list_view_scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show_rows(
                ui,
                item_height,
                self.filtered_indices_cache.len(),
                |ui, row_range| {
                    if let Some(target_row) = scroll_target.take() {
                        let y = target_row as f32 * item_height;
                        ui.scroll_to_rect(
                            egui::Rect::from_min_size(
                                egui::pos2(0.0, y),
                                egui::vec2(1.0, item_height),
                            ),
                            Some(egui::Align::Center),
                        );
                    }

                    let available_width = ui.available_width();

                    // Only render visible items
                    for row in row_range {
                        if let Some(&game_idx) = self.filtered_indices_cache.get(row)
                            && let Some(game) = games.get(game_idx)
                        {
                            // Allocate space for the item
                            let (rect, _response) = ui.allocate_exact_size(
                                Vec2::new(available_width, item_height - 8.0),
                                Sense::hover(),
                            );

                            // Only render if visible
                            if ui.is_rect_visible(rect) {
                                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                                    let (clicked, fav_toggled, props_requested) = self
                                        .render_game_item(
                                            ui,
                                            game,
                                            game_idx,
                                            row,
                                            games,
                                            selected,
                                            expanded_parents,
                                            favorites,
                                            icons,
                                            show_icons,
                                            game_index,
                                            default_icon,
                                            game_stats,
                                            &colors,
                                        );

                                    if clicked {
                                        double_clicked = true;
                                    }
                                    if let Some(name) = fav_toggled {
                                        favorite_toggled = Some(name);
                                    }
                                    if props_requested {
                                        properties_requested = true;
                                    }
                                });

                                // Show clones if expanded (inline, not in virtual scroll)
                                let is_expanded =
                                    expanded_parents.get(&game.name).copied().unwrap_or(false)
                                        || filters.auto_expand_clones;
                                if is_expanded
                                    && !game.is_clone
                                    && let Some(index) = game_index
                                {
                                    for &clone_idx in index.get_clone_indices(&game.name) {
                                        if let Some(clone_game) = games.get(clone_idx) {
                                            // Allocate space for clone
                                            let (clone_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(available_width, clone_item_height),
                                                Sense::hover(),
                                            );

                                            if ui.is_rect_visible(clone_rect) {
                                                ui.scope_builder(
                                                    egui::UiBuilder::new().max_rect(clone_rect),
                                                    |ui| {
                                                        let (
                                                            clone_clicked,
                                                            clone_fav_toggled,
                                                            clone_props_requested,
                                                        ) = self.render_clone_item(
                                                            ui,
                                                            clone_game,
                                                            clone_idx,
                                                            selected,
                                                            favorites,
                                                            icons,
                                                            show_icons,
                                                            default_icon,
                                                            &colors,
                                                        );

                                                        if clone_clicked {
                                                            double_clicked = true;
                                                        }
                                                        if let Some(name) = clone_fav_toggled {
                                                            favorite_toggled = Some(name);
                                                        }
                                                        if clone_props_requested {
                                                            properties_requested = true;
                                                        }
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            }

                            ui.add_space(8.0);
                        }
                    }
                },
            );

        (double_clicked, favorite_toggled, properties_requested)
    }

    /// Render a single game item
    #[allow(clippy::too_many_arguments)]
    fn render_game_item(
        &mut self,
        ui: &mut Ui,
        game: &Game,
        game_idx: usize,
        row_idx: usize,
        _games: &[Game],
        selected: &mut Option<usize>,
        expanded_parents: &mut HashMap<String, bool>,
        favorites: &HashSet<String>,
        icons: &HashMap<String, egui::TextureHandle>,
        show_icons: bool,
        game_index: Option<&GameIndex>,
        default_icon: Option<&egui::TextureHandle>,
        _game_stats: &HashMap<String, crate::models::GameStats>,
        colors: &GameListColors,
    ) -> (bool, Option<String>, bool) {
        let mut double_clicked = false;
        let mut favorite_toggled = None;
        let mut properties_requested = false;

        let is_expanded = expanded_parents.get(&game.name).copied().unwrap_or(false);
        let is_hovered = self.state.hovered_item.as_ref() == Some(&game.name);
        let is_selected = selected.is_some_and(|s| s == game_idx);
        let is_favorite = favorites.contains(&game.name);

        let available_width = ui.available_width();
        let item_height = 72.0;

        let clone_count = game_index.map_or(0, |index| index.clone_count(&game.name));

        let card_bg = if is_selected {
            colors.row_bg_selected
        } else if row_idx.is_multiple_of(2) {
            colors.row_bg_even
        } else {
            colors.row_bg_odd
        };
        let (primary_text, secondary_text) = contrast_text_colors(card_bg);
        let title_color = if game.is_clone {
            resolve_clone_text_color(self.clone_color, colors, card_bg)
        } else {
            primary_text
        };

        let border_color = if is_selected {
            Color32::from_rgb(74, 158, 255)
        } else {
            Color32::from_rgb(
                colors.row_separator.r(),
                colors.row_separator.g(),
                colors.row_separator.b(),
            )
            .gamma_multiply(0.35)
        };

        // Create frame for the game item
        let frame = egui::Frame::NONE
            .fill(card_bg)
            .stroke(egui::Stroke::new(1.0_f32, border_color))
            .corner_radius(8.0)
            .shadow(if is_hovered || is_selected {
                egui::epaint::Shadow {
                    offset: [0, 2],
                    blur: 4,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
                }
            } else {
                egui::epaint::Shadow::default()
            });

        // Make the entire frame interactive
        let _frame_response = frame.show(ui, |ui| {
            let item_response = ui.allocate_response(
                Vec2::new(available_width - 16.0, item_height),
                Sense::click(),
            );
            if is_hovered {
                ui.painter()
                    .rect_filled(item_response.rect, 8.0, colors.row_bg_hover);
            }

            // Draw content on top of the interactive area
            ui.scope_builder(egui::UiBuilder::new().max_rect(item_response.rect), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);

                    let arrow_width = 24.0;
                    let arrow_rect = ui.allocate_space(Vec2::new(arrow_width, 20.0)).1;

                    if clone_count > 0 && !game.is_clone {
                        let arrow = if is_expanded { "▼" } else { "▶" };
                        let arrow_response = ui
                            .scope_builder(egui::UiBuilder::new().max_rect(arrow_rect), |ui| {
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(arrow).color(secondary_text).size(14.0),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE)
                                    .small(),
                                )
                            })
                            .inner;

                        if arrow_response.clicked() {
                            expanded_parents.insert(game.name.clone(), !is_expanded);
                            self.invalidate_cache();
                        }
                    }

                    ui.add_space(8.0);

                    // Fixed size game preview box
                    let preview_size = Vec2::new(64.0, 48.0);
                    let preview_rect = ui.allocate_space(preview_size).1;

                    ui.painter()
                        .rect_filled(preview_rect, 4.0, colors.header_bg);

                    if show_icons {
                        if let Some(texture) = icons.get(&game.name).or(default_icon) {
                            ui.scope_builder(egui::UiBuilder::new().max_rect(preview_rect), |ui| {
                                ui.centered_and_justified(|ui| {
                                    ui.add(
                                        egui::Image::new(texture)
                                            .fit_to_exact_size(Vec2::new(56.0, 40.0))
                                            .corner_radius(4.0),
                                    );
                                });
                            });
                        } else {
                            ui.painter().text(
                                preview_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "🎮",
                                FontId::proportional(24.0),
                                primary_text,
                            );
                        }
                    } else {
                        ui.painter().text(
                            preview_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "🎮",
                            FontId::proportional(24.0),
                            primary_text,
                        );
                    }

                    ui.add_space(16.0);

                    // Game info
                    ui.vertical(|ui| {
                        ui.add_space(10.0);

                        // Game name with parent badge
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&game.description)
                                    .size(16.0)
                                    .color(title_color)
                                    .strong(),
                            );

                            if clone_count > 0 && !game.is_clone {
                                ui.add_space(8.0);
                                let badge_bg = Color32::from_rgb(42, 63, 95);
                                egui::Frame::NONE
                                    .fill(badge_bg)
                                    .corner_radius(4.0)
                                    .inner_margin(6.0)
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("PARENT")
                                                .size(10.0)
                                                .color(Color32::from_rgb(255, 255, 255))
                                                .strong(),
                                        );
                                    });
                            }
                        });

                        // Manufacturer, year, category info
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{} • {}", game.manufacturer, game.year))
                                    .size(13.0)
                                    .color(secondary_text),
                            );
                            if !game.category.is_empty() {
                                ui.label(
                                    RichText::new(format!(" • {}", game.category))
                                        .size(13.0)
                                        .color(secondary_text),
                                );
                            }
                        });
                    });

                    // Right side badges and buttons
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(16.0);

                        if clone_count > 0 && !game.is_clone {
                            self.render_clone_badge(ui, clone_count, card_bg);
                            ui.add_space(8.0);
                        }

                        self.render_status_badge(ui, game, card_bg);
                        ui.add_space(8.0);

                        let star = if is_favorite { "★" } else { "☆" };
                        let star_color = if is_favorite {
                            colors.favorite_active
                        } else {
                            ensure_contrast(colors.favorite_inactive, card_bg)
                        };

                        let star_response = ui.add(
                            egui::Button::new(RichText::new(star).color(star_color).size(18.0))
                                .fill(Color32::TRANSPARENT)
                                .stroke(egui::Stroke::NONE),
                        );

                        if star_response.clicked() {
                            favorite_toggled = Some(game.name.clone());
                        }
                    });
                });
            });

            if item_response.clicked() {
                *selected = Some(game_idx);
            }

            if item_response.double_clicked() {
                double_clicked = true;
            }

            if item_response.hovered() {
                self.state.hovered_item = Some(game.name.clone());
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            } else if self.state.hovered_item == Some(game.name.clone()) {
                self.state.hovered_item = None;
            }

            item_response.context_menu(|ui| {
                ui.style_mut().spacing.item_spacing = egui::vec2(8.0, 4.0);

                if ui.button("🎮 Play Game").clicked() {
                    double_clicked = true;
                    ui.close();
                }

                ui.separator();

                if ui.button("⚙️ Properties...").clicked() {
                    properties_requested = true;
                    ui.close();
                }

                let star_text = if is_favorite {
                    "★ Remove from Favorites"
                } else {
                    "☆ Add to Favorites"
                };

                if ui.button(star_text).clicked() {
                    favorite_toggled = Some(game.name.clone());
                    ui.close();
                }
            });

            item_response
        });

        (double_clicked, favorite_toggled, properties_requested)
    }

    /// Render a clone item
    #[allow(clippy::too_many_arguments)]
    fn render_clone_item(
        &mut self,
        ui: &mut Ui,
        clone: &Game,
        clone_idx: usize,
        selected: &mut Option<usize>,
        favorites: &HashSet<String>,
        icons: &HashMap<String, egui::TextureHandle>,
        show_icons: bool,
        default_icon: Option<&egui::TextureHandle>,
        colors: &GameListColors,
    ) -> (bool, Option<String>, bool) {
        let mut double_clicked = false;
        let mut favorite_toggled = None;
        let mut properties_requested = false;

        let is_hovered = self.state.hovered_item.as_ref() == Some(&clone.name);
        let is_selected = selected.is_some_and(|s| s == clone_idx);
        let is_favorite = favorites.contains(&clone.name);

        let card_bg = if is_selected {
            colors.row_bg_selected
        } else {
            colors.row_bg_odd
        };
        let (primary_text, secondary_text) = contrast_text_colors(card_bg);
        let clone_title_color = resolve_clone_text_color(self.clone_color, colors, card_bg);

        // Clone item with indentation
        ui.horizontal(|ui| {
            ui.add_space(40.0); // Indent for clone

            let frame = egui::Frame::NONE
                .fill(card_bg)
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if is_selected {
                        Color32::from_rgb(74, 158, 255)
                    } else {
                        Color32::from_rgb(
                            colors.row_separator.r(),
                            colors.row_separator.g(),
                            colors.row_separator.b(),
                        )
                        .gamma_multiply(0.35)
                    },
                ))
                .corner_radius(6.0)
                .inner_margin(8.0);

            frame.show(ui, |ui| {
                let response =
                    ui.allocate_response(Vec2::new(ui.available_width(), 56.0), Sense::click());
                if is_hovered {
                    ui.painter()
                        .rect_filled(response.rect, 6.0, colors.row_bg_hover);
                }

                if response.clicked() {
                    *selected = Some(clone_idx);
                }

                if response.double_clicked() {
                    double_clicked = true;
                }

                if response.hovered() {
                    self.state.hovered_item = Some(clone.name.clone());
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }

                response.context_menu(|ui| {
                    if ui.button("🎮 Play Clone").clicked() {
                        double_clicked = true;
                        ui.close();
                    }

                    ui.separator();

                    if ui.button("⚙️ Properties...").clicked() {
                        properties_requested = true;
                        ui.close();
                    }
                });

                ui.scope_builder(egui::UiBuilder::new().max_rect(response.rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.add_space(32.0);

                        let icon_size = Vec2::new(64.0, 48.0);
                        let icon_rect = ui.allocate_space(icon_size).1;

                        ui.painter().rect_filled(icon_rect, 4.0, colors.header_bg);

                        if show_icons {
                            if let Some(texture) = icons.get(&clone.name).or(default_icon) {
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(icon_rect),
                                    |ui| {
                                        ui.centered_and_justified(|ui| {
                                            ui.add(
                                                egui::Image::new(texture)
                                                    .fit_to_exact_size(Vec2::new(56.0, 40.0))
                                                    .corner_radius(4.0),
                                            );
                                        });
                                    },
                                );
                            } else {
                                ui.painter().text(
                                    icon_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "🎯",
                                    FontId::proportional(20.0),
                                    primary_text,
                                );
                            }
                        } else {
                            ui.painter().text(
                                icon_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "🎯",
                                FontId::proportional(20.0),
                                primary_text,
                            );
                        }

                        ui.add_space(16.0);

                        // Clone info
                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(&clone.description)
                                    .size(14.0)
                                    .color(clone_title_color),
                            );

                            ui.label(
                                RichText::new(format!("Clone • {} • {}", clone.year, clone.name))
                                    .size(12.0)
                                    .color(secondary_text),
                            );
                        });

                        // Right side
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(8.0);

                            let star = if is_favorite { "★" } else { "☆" };
                            let star_color = if is_favorite {
                                colors.favorite_active
                            } else {
                                ensure_contrast(colors.favorite_inactive, card_bg)
                            };

                            let star_response = ui.add(
                                egui::Button::new(RichText::new(star).color(star_color).size(16.0))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE),
                            );

                            if star_response.clicked() {
                                favorite_toggled = Some(clone.name.clone());
                            }
                        });
                    });
                });
            });
        });

        (double_clicked, favorite_toggled, properties_requested)
    }

    /// Render status badge
    fn render_status_badge(&self, ui: &mut Ui, game: &Game, card_bg: Color32) {
        let light = is_light_color(card_bg);
        let (text, bg_color, text_color) = match game.driver_status.as_str() {
            "good" => (
                "WORKING",
                Color32::from_rgba_unmultiplied(39, 201, 63, if light { 70 } else { 51 }),
                if light {
                    Color32::from_rgb(12, 96, 30)
                } else {
                    Color32::from_rgb(255, 255, 255)
                },
            ),
            "imperfect" => (
                "ISSUES",
                Color32::from_rgba_unmultiplied(255, 189, 46, if light { 85 } else { 51 }),
                if light {
                    Color32::from_rgb(110, 72, 0)
                } else {
                    Color32::from_rgb(255, 255, 255)
                },
            ),
            _ => (
                "NOT WORKING",
                Color32::from_rgba_unmultiplied(255, 95, 86, if light { 70 } else { 51 }),
                if light {
                    Color32::from_rgb(145, 24, 24)
                } else {
                    Color32::from_rgb(255, 255, 255)
                },
            ),
        };

        egui::Frame::NONE
            .fill(bg_color)
            .corner_radius(6.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(RichText::new(text).size(11.0).color(text_color).strong());
            });
    }

    /// Render clone count badge
    fn render_clone_badge(&self, ui: &mut Ui, count: usize, card_bg: Color32) {
        let light = is_light_color(card_bg);
        let text_color = if light {
            Color32::from_rgb(20, 70, 145)
        } else {
            Color32::from_rgb(255, 255, 255)
        };
        egui::Frame::NONE
            .fill(Color32::from_rgba_unmultiplied(
                74,
                158,
                255,
                if light { 70 } else { 51 },
            ))
            .corner_radius(6.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{} versions", count))
                        .size(12.0)
                        .color(text_color)
                        .strong(),
                );
            });
    }

    /// Update cache with filtered games
    fn update_cache(
        &mut self,
        games: &[Game],
        filters: &FilterSettings,
        favorites: &HashSet<String>,
        _expanded_parents: &HashMap<String, bool>,
        game_index: Option<&GameIndex>,
        category: FilterCategory,
        hardware_filter: Option<&HardwareFilter>, // Placeholder for hardware filter
        pre_filtered_indices: Option<&[usize]>,
    ) {
        let start = Instant::now();

        // Step 1: Get filtered game indices
        let mut filtered_indices = if let Some(pre_filtered) = pre_filtered_indices {
            pre_filtered.to_vec()
        } else if let Some(index) = game_index {
            self.filter_with_index(games, filters, favorites, index, category, hardware_filter)
        } else {
            self.filter_manual(games, filters, favorites, category, hardware_filter)
        };

        // Re-apply manufacturer filter (pre_filtered may lag one frame; also covers cache misses)
        if !filters.selected_manufacturers.is_empty() {
            filtered_indices.retain(|&idx| {
                games
                    .get(idx)
                    .is_some_and(|game| filters.manufacturer_matches(&game.manufacturer))
            });
        }

        // Step 1.5: Apply ROM set type specific filtering to prevent duplicates
        filtered_indices =
            self.apply_rom_set_filtering(games, filtered_indices, filters, game_index);

        self.filtered_indices_cache = filtered_indices;

        // Step 2: Apply sorting to the filtered indices
        self.apply_sorting(games);

        self.cache_valid = true;

        let elapsed = start.elapsed();
        if elapsed.as_millis() > 500 {
            log::warn!(
                "Cache update took {}ms for {} games",
                elapsed.as_millis(),
                self.filtered_indices_cache.len()
            );
        }
    }

    /// Apply sorting to the filtered indices
    fn apply_sorting(&mut self, games: &[Game]) {
        let sort_column = self.sort_column;
        let sort_ascending = self.sort_ascending;

        self.filtered_indices_cache.sort_by(|&a, &b| {
            let game_a = &games[a];
            let game_b = &games[b];

            let ordering = match sort_column {
                SortColumn::Name => game_a.description.cmp(&game_b.description),
                SortColumn::Manufacturer => game_a.manufacturer.cmp(&game_b.manufacturer),
                SortColumn::Year => game_a.year.cmp(&game_b.year),
                SortColumn::Status => game_a.status.description().cmp(game_b.status.description()),
                SortColumn::Category => game_a.category.cmp(&game_b.category),
                SortColumn::Set => game_a.name.cmp(&game_b.name),
                SortColumn::PlayCount => game_a.play_count.cmp(&game_b.play_count),
            };

            if sort_ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }

    /// Fast filtering using GameIndex with new multi-selection filters
    fn filter_with_index(
        &self,
        games: &[Game],
        filters: &FilterSettings,
        favorites: &HashSet<String>,
        _index: &GameIndex,
        _category: FilterCategory,
        hardware_filter: Option<&HardwareFilter>,
    ) -> Vec<usize> {
        // Start with all games
        let mut result: Vec<usize> = (0..games.len()).collect();

        // Apply new multi-selection filters
        result = self.apply_categorized_filters(games, filters, favorites, hardware_filter, result);

        // Apply catver category filter if set
        if let Some(ref catver_category) = filters.catver_category {
            result.retain(|&idx| {
                if let Some(game) = games.get(idx) {
                    &game.category == catver_category
                } else {
                    false
                }
            });
        }

        // Apply text search last
        if !filters.search_text.is_empty() {
            let search_lower = filters.search_text.to_lowercase();
            let (compiled_regex, fuzzy_matcher) = Self::compile_search_matchers(filters);

            // Use parallel search for large datasets
            if result.len() > 1000 {
                use rayon::prelude::*;
                result = result
                    .into_par_iter()
                    .filter(|&idx| {
                        games.get(idx).is_some_and(|game| {
                            Self::matches_search_fallback(
                                game,
                                &filters.search_text,
                                &search_lower,
                                &filters.search_mode,
                                hardware_filter,
                                compiled_regex.as_ref(),
                                fuzzy_matcher.as_ref(),
                            )
                        })
                    })
                    .collect();
            } else {
                result.retain(|&idx| {
                    games.get(idx).is_some_and(|game| {
                        Self::matches_search_fallback(
                            game,
                            &filters.search_text,
                            &search_lower,
                            &filters.search_mode,
                            hardware_filter,
                            compiled_regex.as_ref(),
                            fuzzy_matcher.as_ref(),
                        )
                    })
                });
            }
        }

        result
    }

    pub(crate) fn compile_search_matchers(
        filters: &FilterSettings,
    ) -> (
        Option<regex::Regex>,
        Option<fuzzy_matcher::skim::SkimMatcherV2>,
    ) {
        let compiled_regex = if matches!(
            filters.search_mode,
            crate::models::filters::SearchMode::Regex
        ) && !filters.search_text.is_empty()
        {
            regex::RegexBuilder::new(&filters.search_text)
                .case_insensitive(true)
                .build()
                .ok()
        } else {
            None
        };
        let fuzzy_matcher = if matches!(
            filters.search_mode,
            crate::models::filters::SearchMode::FuzzySearch
        ) && !filters.search_text.is_empty()
        {
            Some(fuzzy_matcher::skim::SkimMatcherV2::default())
        } else {
            None
        };
        (compiled_regex, fuzzy_matcher)
    }

    pub(crate) fn matches_search_fallback(
        game: &Game,
        search_raw: &str,
        search_lower: &str,
        search_mode: &crate::models::filters::SearchMode,
        hardware_filter: Option<&HardwareFilter>,
        compiled_regex: Option<&regex::Regex>,
        fuzzy_matcher: Option<&fuzzy_matcher::skim::SkimMatcherV2>,
    ) -> bool {
        use crate::models::filters::SearchMode;
        use fuzzy_matcher::FuzzyMatcher;
        match search_mode {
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
            SearchMode::FuzzySearch => fuzzy_matcher.is_some_and(|matcher| {
                matcher.fuzzy_match(&game.description, search_raw).is_some()
                    || matcher.fuzzy_match(&game.name, search_raw).is_some()
            }),
            SearchMode::FullText => search_lower.split_whitespace().all(|term| {
                game.description.to_lowercase().contains(term)
                    || game.name.to_lowercase().contains(term)
                    || game.manufacturer.to_lowercase().contains(term)
                    || game.year.to_lowercase().contains(term)
                    || game.category.to_lowercase().contains(term)
            }),
            SearchMode::Regex => compiled_regex.is_some_and(|re| {
                re.is_match(&game.description)
                    || re.is_match(&game.name)
                    || re.is_match(&game.manufacturer)
            }),
        }
    }

    /// Apply the new categorized multi-selection filters
    fn apply_categorized_filters(
        &self,
        games: &[Game],
        filters: &FilterSettings,
        favorites: &HashSet<String>,
        hardware_filter: Option<&HardwareFilter>,
        indices: Vec<usize>,
    ) -> Vec<usize> {
        let hardware_fields_active = !filters.cpu_filter.is_empty()
            || !filters.device_filter.is_empty()
            || !filters.sound_filter.is_empty();

        indices
            .into_iter()
            .filter(|&idx| {
                if let Some(game) = games.get(idx) {
                    // AVAILABILITY check (OR within category)
                    let availability_match = {
                        let avail = &filters.availability_filters;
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

                    // AND logic between categories
                    availability_match
                        && status_match
                        && others_match
                        && hardware_match
                        && filters.manufacturer_matches(&game.manufacturer)
                        && filters.year_matches(&game.year)
                } else {
                    false
                }
            })
            .collect()
    }

    /// Apply ROM set type specific filtering to prevent duplicates
    fn apply_rom_set_filtering(
        &self,
        games: &[Game],
        mut filtered_indices: Vec<usize>,
        filters: &FilterSettings,
        game_index: Option<&GameIndex>,
    ) -> Vec<usize> {
        // Special handling for "All Games" filter with auto expand clones
        // When auto expand is enabled, we want to show parent games and their clones
        // but avoid showing standalone clones (clones without parents in the list)

        if filters.auto_expand_clones {
            // For auto expand mode, we need to:
            // 1. Keep all parent games
            // 2. Keep clones that have their parent in the filtered list
            // 3. Remove standalone clones (clones whose parent is not in the list)

            let parent_names: HashSet<String> = filtered_indices
                .iter()
                .filter_map(|&idx| {
                    if let Some(game) = games.get(idx) {
                        if !game.is_clone {
                            Some(game.name.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                })
                .collect();

            // Keep parent games and clones that have their parent in the list
            filtered_indices.retain(|&idx| {
                if let Some(game) = games.get(idx) {
                    if !game.is_clone {
                        // Always keep parent games
                        true
                    } else {
                        // For clones, check if their parent is in the list
                        if let Some(index) = game_index {
                            // Find the parent of this clone
                            if let Some(parent_name) = self.get_parent_name(games, game, index) {
                                parent_names.contains(&parent_name)
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                } else {
                    false
                }
            });
        } else {
            // Standard ROM set type filtering
            match filters.rom_set_type {
                RomSetType::NonMerged => {
                    // For non-merged sets, show only parent games to avoid duplicates
                    // unless user explicitly wants to see clones
                    if !filters.show_clones_in_split {
                        filtered_indices.retain(|&idx| {
                            if let Some(game) = games.get(idx) {
                                !game.is_clone
                            } else {
                                false
                            }
                        });
                    }
                }
                RomSetType::Split => {
                    // For split sets, show parent games and optionally clones
                    if !filters.show_clones_in_split {
                        filtered_indices.retain(|&idx| {
                            if let Some(game) = games.get(idx) {
                                !game.is_clone
                            } else {
                                false
                            }
                        });
                    }
                }
                RomSetType::Merged => {
                    // For merged sets, show only parent games (clones are merged into parent)
                    filtered_indices.retain(|&idx| {
                        if let Some(game) = games.get(idx) {
                            !game.is_clone
                        } else {
                            false
                        }
                    });
                }
                RomSetType::Unknown => {
                    // If type is unknown, try to detect based on clone ratio
                    let total_games = filtered_indices.len();
                    let clone_count = filtered_indices
                        .iter()
                        .filter(|&&idx| {
                            if let Some(game) = games.get(idx) {
                                game.is_clone
                            } else {
                                false
                            }
                        })
                        .count();

                    let clone_ratio = if total_games > 0 {
                        clone_count as f64 / total_games as f64
                    } else {
                        0.0
                    };

                    // If more than 30% are clones, likely non-merged or split set
                    if clone_ratio > 0.3 && !filters.show_clones_in_split {
                        filtered_indices.retain(|&idx| {
                            if let Some(game) = games.get(idx) {
                                !game.is_clone
                            } else {
                                false
                            }
                        });
                    }
                }
            }
        }

        // Remove duplicates based on game name (but preserve parent/clone relationships)
        let mut seen_names = std::collections::HashSet::new();
        filtered_indices.retain(|&idx| {
            if let Some(game) = games.get(idx) {
                seen_names.insert(game.name.clone())
            } else {
                false
            }
        });

        filtered_indices
    }

    /// Helper function to get parent name for a clone game
    fn get_parent_name(
        &self,
        _games: &[Game],
        clone_game: &Game,
        _index: &GameIndex,
    ) -> Option<String> {
        // Use the parent field directly from the Game struct
        clone_game.parent.clone()
    }

    /// Manual filtering fallback (without GameIndex) with new multi-selection filters
    fn filter_manual(
        &self,
        games: &[Game],
        filters: &FilterSettings,
        favorites: &HashSet<String>,
        _category: FilterCategory,
        hardware_filter: Option<&HardwareFilter>,
    ) -> Vec<usize> {
        let search_lower = filters.search_text.to_lowercase();
        let (compiled_regex, fuzzy_matcher) = Self::compile_search_matchers(filters);

        games
            .iter()
            .enumerate()
            .filter(|(idx, game)| {
                // Apply new categorized filters
                let indices = vec![*idx];
                let filtered = self.apply_categorized_filters(
                    games,
                    filters,
                    favorites,
                    hardware_filter,
                    indices,
                );
                if filtered.is_empty() {
                    return false;
                }

                // Apply catver category filter if set
                if let Some(ref catver_category) = filters.catver_category
                    && &game.category != catver_category
                {
                    return false;
                }

                // Search filter
                if !search_lower.is_empty()
                    && !Self::matches_search_fallback(
                        game,
                        &filters.search_text,
                        &search_lower,
                        &filters.search_mode,
                        hardware_filter,
                        compiled_regex.as_ref(),
                        fuzzy_matcher.as_ref(),
                    )
                {
                    return false;
                }

                true
            })
            .map(|(idx, _)| idx)
            .collect()
    }

    /// Calculate hash for cache invalidation
    fn calculate_filter_hash(
        &self,
        filters: &FilterSettings,
        favorites: &HashSet<String>,
        expanded: &HashMap<String, bool>,
        category: FilterCategory,
    ) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();

        // Hash all filter state
        category.hash(&mut hasher);
        filters.show_favorites_only.hash(&mut hasher);

        // Hash AVAILABILITY filters
        filters
            .availability_filters
            .show_available
            .hash(&mut hasher);
        filters
            .availability_filters
            .show_unavailable
            .hash(&mut hasher);

        // Hash STATUS filters
        filters.status_filters.show_working.hash(&mut hasher);
        filters.status_filters.show_not_working.hash(&mut hasher);

        // Hash OTHERS filters
        filters.other_filters.show_favorites.hash(&mut hasher);
        filters.other_filters.show_parents_only.hash(&mut hasher);
        filters.other_filters.show_chd_games.hash(&mut hasher);

        // Hash year range, search mode, and hidden category flag
        filters.year_from.hash(&mut hasher);
        filters.year_to.hash(&mut hasher);
        std::mem::discriminant(&filters.search_mode).hash(&mut hasher);
        filters.apply_hidden_categories.hash(&mut hasher);

        // Hash catver category filter - CRITICAL for cache invalidation
        if let Some(ref catver_category) = filters.catver_category {
            catver_category.hash(&mut hasher);
        } else {
            // Hash None state to distinguish from Some("")
            "NONE".hash(&mut hasher);
        }

        // Hash favorites and expanded contents (order-independent) so swaps invalidate cache
        let mut favs: Vec<_> = favorites.iter().collect();
        favs.sort_unstable();
        favs.len().hash(&mut hasher);
        for fav in favs {
            fav.hash(&mut hasher);
        }
        let mut exp: Vec<_> = expanded
            .iter()
            .filter_map(|(k, v)| (*v).then_some(k))
            .collect();
        exp.sort_unstable();
        exp.len().hash(&mut hasher);
        for parent in exp {
            parent.hash(&mut hasher);
        }

        // Hash sort state
        self.sort_column.hash(&mut hasher);
        self.sort_ascending.hash(&mut hasher);

        // Hash ROM set type and related settings
        filters.rom_set_type.hash(&mut hasher);
        filters.show_clones_in_split.hash(&mut hasher);
        filters.auto_expand_clones.hash(&mut hasher);

        filters.cpu_filter.hash(&mut hasher);
        filters.device_filter.hash(&mut hasher);
        filters.sound_filter.hash(&mut hasher);
        let mut manufacturers: Vec<_> = filters.selected_manufacturers.iter().collect();
        manufacturers.sort();
        for m in manufacturers {
            m.hash(&mut hasher);
        }

        hasher.finish()
    }
}

impl Default for GameListView {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ChipInfo, SearchMode};

    fn sample_game(name: &str, desc: &str, year: &str) -> Game {
        Game {
            name: name.to_string(),
            description: desc.to_string(),
            year: year.to_string(),
            driver_status: "good".to_string(),
            status: RomStatus::Available,
            ..Default::default()
        }
    }

    #[test]
    fn list_view_fallback_ands_others_and_applies_year_and_chips() {
        let mut g1 = sample_game("fav_chd", "Fav CHD", "1996");
        g1.requires_chd = true;
        g1.cpus.push(ChipInfo {
            chip_type: "cpu".to_string(),
            tag: "maincpu".to_string(),
            name: "Zilog Z80".to_string(),
            clock: None,
        });
        let g2 = sample_game("fav_only", "Fav Only", "1982");
        let games = vec![g1, g2];

        let mut favs = HashSet::new();
        favs.insert("fav_chd".to_string());
        favs.insert("fav_only".to_string());

        let mut filters = FilterSettings::default();
        filters.other_filters.show_favorites = true;
        filters.other_filters.show_chd_games = true;
        filters.year_from = "1990".to_string();
        filters.year_to = "1999".to_string();
        filters.search_mode = SearchMode::Cpu;
        filters.search_text = "z80".to_string();

        let mut view = GameListView::new();
        view.set_clone_color(Some([0.2, 0.4, 0.8]));
        assert_eq!(view.clone_color, Some([0.2, 0.4, 0.8]));

        let idx = GameIndex::build_from_slice(&games, favs.clone());
        let res = view.filter_with_index(&games, &filters, &favs, &idx, FilterCategory::All, None);
        assert_eq!(res, vec![0]);

        let manual = view.filter_manual(&games, &filters, &favs, FilterCategory::All, None);
        assert_eq!(manual, vec![0]);
    }
}
