// src/ui/dialogs/directories.rs
use crate::models::{AppConfig, MameExecutable};
use crate::ui::components::mame_finder::MameFinderDialog;
use crate::ui::components::steam_ui::SteamUi;
use eframe::egui;
use std::path::{Path, PathBuf};

// Smart directory memory categories
const CATEGORY_ROM: &str = "rom_directories";
const CATEGORY_SAMPLE: &str = "sample_directories";
const CATEGORY_ARTWORK: &str = "artwork_extra";
const CATEGORY_SUPPORT_FILES: &str = "support_files";
const CATEGORY_DAT_FILES: &str = "dat_files";
const CATEGORY_INTERNAL_FOLDERS: &str = "internal_folders";
const CATEGORY_SOFTWARE_LISTS: &str = "software_lists";

// Structure to collect directory updates for smart memory
#[derive(Default)]
struct DirectoryUpdates {
    updates: Vec<(String, PathBuf)>,
}

impl DirectoryUpdates {
    fn add_update(&mut self, category: &str, path: &Path) {
        if let Some(parent) = path.parent() {
            self.updates
                .push((category.to_string(), parent.to_path_buf()));
        }
    }

    fn apply_to_config(&self, config: &mut AppConfig) {
        for (category, path) in &self.updates {
            config
                .last_directories
                .insert(category.clone(), path.clone());
        }
    }
}

/// DirectoriesDialog menangani konfigurasi berbagai file path
/// Versi ini melacak perubahan dan memberitahu main window saat reload diperlukan
#[derive(Default)]
pub struct DirectoriesDialog {
    original: Option<AppConfig>,
    draft: Option<AppConfig>,
    // Each draft row retains its original index even when its path is edited.
    executable_origins: Vec<Option<usize>>,
    dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseAction {
    Commit,
    Discard,
}

impl DirectoriesDialog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Discard any in-progress edit session.
    pub fn reset(&mut self) {
        self.original = None;
        self.draft = None;
        self.executable_origins.clear();
        self.dirty = false;
    }

    fn begin_session(&mut self, config: &AppConfig) {
        self.original = Some(config.clone());
        self.draft = Some(config.clone());
        self.executable_origins = (0..config.mame_executables.len()).map(Some).collect();
        self.dirty = false;
    }

    fn executable_paths_equal(left: &[MameExecutable], right: &[MameExecutable]) -> bool {
        left.len() == right.len()
            && left
                .iter()
                .zip(right)
                .all(|(left, right)| left.path == right.path)
    }

    fn executables_equal(left: &[MameExecutable], right: &[MameExecutable]) -> bool {
        left.len() == right.len()
            && left.iter().zip(right).all(|(left, right)| {
                left.name == right.name
                    && left.path == right.path
                    && left.version == right.version
                    && left.total_games == right.total_games
                    && left.working_games == right.working_games
            })
    }

    /// Compare only values edited by this dialog. Smart-directory memory is
    /// persisted on OK, but does not require a game/category reload by itself.
    fn relevant_settings_changed(original: &AppConfig, draft: &AppConfig) -> bool {
        !Self::executable_paths_equal(&original.mame_executables, &draft.mame_executables)
            || original.rom_paths != draft.rom_paths
            || original.software_rom_paths != draft.software_rom_paths
            || original.hash_path != draft.hash_path
            || original.sw_path != draft.sw_path
            || original.artwork_path != draft.artwork_path
            || original.snap_path != draft.snap_path
            || original.cabinet_path != draft.cabinet_path
            || original.title_path != draft.title_path
            || original.flyer_path != draft.flyer_path
            || original.marquee_path != draft.marquee_path
            || original.cheats_path != draft.cheats_path
            || original.icons_path != draft.icons_path
            || original.catver_ini_path != draft.catver_ini_path
            || original.history_path != draft.history_path
            || original.mameinfo_dat_path != draft.mameinfo_dat_path
            || original.hiscore_dat_path != draft.hiscore_dat_path
            || original.gameinit_dat_path != draft.gameinit_dat_path
            || original.command_dat_path != draft.command_dat_path
            || original.cfg_path != draft.cfg_path
            || original.nvram_path != draft.nvram_path
            || original.input_path != draft.input_path
            || original.state_path != draft.state_path
            || original.diff_path != draft.diff_path
            || original.comment_path != draft.comment_path
    }

    fn owned_settings_changed(original: &AppConfig, draft: &AppConfig) -> bool {
        Self::relevant_settings_changed(original, draft)
            || !Self::executables_equal(&original.mame_executables, &draft.mame_executables)
            || original.last_directories != draft.last_directories
    }

    /// Commit only settings owned by this dialog so unrelated configuration
    /// changes made while it is open cannot be overwritten by an old snapshot.
    fn commit_draft(
        config: &mut AppConfig,
        draft: AppConfig,
        executable_origins: &[Option<usize>],
    ) {
        if !Self::executable_paths_equal(&config.mame_executables, &draft.mame_executables) {
            let remap = |old_index| {
                executable_origins
                    .iter()
                    .position(|origin| *origin == Some(old_index))
            };
            // Keep the active executable by identity. If it was removed, use
            // the first remaining entry (or the empty-list sentinel zero).
            config.selected_mame_index = remap(config.selected_mame_index).unwrap_or(0);
            config.game_preferred_mame.retain(|_, index| {
                if let Some(new_index) = remap(*index) {
                    *index = new_index;
                    true
                } else {
                    false
                }
            });
        }
        config.mame_executables = draft.mame_executables;
        config.rom_paths = draft.rom_paths;
        config.software_rom_paths = draft.software_rom_paths;
        config.hash_path = draft.hash_path;
        config.sw_path = draft.sw_path;
        config.artwork_path = draft.artwork_path;
        config.snap_path = draft.snap_path;
        config.cabinet_path = draft.cabinet_path;
        config.title_path = draft.title_path;
        config.flyer_path = draft.flyer_path;
        config.marquee_path = draft.marquee_path;
        config.cheats_path = draft.cheats_path;
        config.icons_path = draft.icons_path;
        config.catver_ini_path = draft.catver_ini_path;
        config.history_path = draft.history_path;
        config.mameinfo_dat_path = draft.mameinfo_dat_path;
        config.hiscore_dat_path = draft.hiscore_dat_path;
        config.gameinit_dat_path = draft.gameinit_dat_path;
        config.command_dat_path = draft.command_dat_path;
        config.cfg_path = draft.cfg_path;
        config.nvram_path = draft.nvram_path;
        config.input_path = draft.input_path;
        config.state_path = draft.state_path;
        config.diff_path = draft.diff_path;
        config.comment_path = draft.comment_path;
        config.last_directories = draft.last_directories;
    }

    // Helper function to create option groups matching HTML style
    fn render_option_group(
        ui: &mut egui::Ui,
        title: Option<&str>,
        content: impl FnOnce(&mut egui::Ui),
    ) {
        SteamUi::panel(ui, |ui| {
            ui.set_width(ui.available_width());

            if let Some(title) = title {
                ui.label(SteamUi::section_title(title));
                ui.add_space(12.0);
            }

            content(ui);
        });
    }

    fn scroll_content<R>(
        ui: &mut egui::Ui,
        height: f32,
        content: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        egui::ScrollArea::vertical()
            .id_salt(ui.id().with("steam_scroll"))
            .auto_shrink([false, false])
            .max_height(height.max(48.0))
            .show(ui, content)
            .inner
    }

    fn compact_sidebar_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
        let width = ui.available_width().max(100.0);
        let fill = if selected {
            SteamUi::ACCENT_DARK
        } else {
            egui::Color32::TRANSPARENT
        };
        let text_color = if selected {
            egui::Color32::WHITE
        } else {
            SteamUi::TEXT_SECONDARY
        };
        ui.add_sized(
            [width, 26.0],
            egui::Button::new(
                egui::RichText::new(label)
                    .size(12.5)
                    .strong()
                    .color(text_color),
            )
            .fill(fill)
            .stroke(if selected {
                egui::Stroke::new(1.0_f32, SteamUi::ACCENT)
            } else {
                egui::Stroke::NONE
            }),
        )
    }

    /// Menampilkan dialog konfigurasi directories utama
    /// Mengembalikan true jika ada perubahan yang memerlukan reload
    pub fn show(&mut self, ctx: &egui::Context, config: &mut AppConfig, open: &mut bool) -> bool {
        if self.draft.is_none() || self.original.is_none() {
            self.begin_session(config);
        }

        let mut close_action = None;
        let mut edited_this_frame = false;
        let mut directory_updates = DirectoryUpdates::default();
        let original = self.original.as_ref().expect("session was initialized");
        let draft = self.draft.as_mut().expect("session was initialized");
        let executable_origins = &mut self.executable_origins;

        // Take snapshot of last_directories for read operations
        let last_directories_snapshot = draft.last_directories.clone();

        let previous_style = (*ctx.style()).clone();
        SteamUi::apply(ctx);

        let screen_rect = ctx.screen_rect();
        let avail_rect = ctx.available_rect();
        // Keep modal dialog within full screen horizontally (covering side panels like
        // Legacy left/right panes without breaking 1200x800 coordinates) while staying
        // strictly between top and bottom chrome bars vertically.
        let dialog_bounds = egui::Rect::from_x_y_ranges(
            screen_rect.x_range(),
            avail_rect.top().max(screen_rect.top())..=avail_rect.bottom().min(screen_rect.bottom()),
        );
        let tight_width = dialog_bounds.width() <= 1000.0;
        let tight_height = dialog_bounds.height() <= 540.0;
        let max_win_width = (dialog_bounds.width() - 32.0).max(320.0);
        let height_margin = if tight_height { 48.0 } else { 96.0 };
        let max_win_height = (dialog_bounds.height() - height_margin).max(220.0);
        let default_win_width = 980.0_f32.min(max_win_width);
        let default_win_height = 760.0_f32.min(max_win_height);
        let min_win_width = if tight_width {
            max_win_width
        } else {
            860.0_f32.min(max_win_width)
        };
        let min_win_height = if tight_height {
            max_win_height.min(360.0)
        } else {
            560.0_f32.min(max_win_height)
        };

        let mut window = egui::Window::new("Directories & Paths")
            .default_size([default_win_width, default_win_height])
            .min_size([min_win_width, min_win_height])
            .max_height(max_win_height)
            .frame(SteamUi::window_frame())
            .resizable(true)
            .open(open);
        if tight_width || tight_height {
            window = window.constrain_to(dialog_bounds).max_width(max_win_width);
        }
        window.show(ctx, |ui| {
                let show_dirty_notice = Self::relevant_settings_changed(original, draft)
                    || Self::owned_settings_changed(original, draft)
                    || self.dirty;
                let footer_reserve = if tight_width || tight_height {
                    SteamUi::FOOTER_HEIGHT + 24.0 + if show_dirty_notice { 62.0 } else { 0.0 }
                } else {
                    SteamUi::FOOTER_HEIGHT + 16.0 + if show_dirty_notice { 42.0 } else { 0.0 }
                };
                let body_height = (ui.available_height() - footer_reserve).max(96.0);

                // Tab state
                let mut selected_tab = ui.data_mut(|d| d.get_temp::<usize>(ui.id()).unwrap_or(0));

                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), body_height),
                    egui::Layout::left_to_right(egui::Align::TOP),
                    |ui| {
                        let sidebar_width = if tight_width { 172.0 } else { 236.0 };
                        SteamUi::sidebar_column(ui, sidebar_width, body_height, |ui| {
                            if tight_height {
                                ui.spacing_mut().item_spacing.y = 4.0;
                            }
                            ui.label(SteamUi::section_title("Sections"));
                            ui.add_space(if tight_height { 4.0 } else { 10.0 });

                            let categories = [
                                ("MAME Paths", 0),
                                ("Software Lists", 1),
                                ("Support Files", 2),
                                ("INI & DAT Files", 3),
                                ("Internal Folders", 4),
                            ];

                            egui::ScrollArea::vertical()
                                .id_salt("directories_sidebar_scroll")
                                .max_height(ui.available_height())
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for (label, idx) in categories {
                                        let resp = if tight_height {
                                            Self::compact_sidebar_button(
                                                ui,
                                                label,
                                                selected_tab == idx,
                                            )
                                        } else {
                                            SteamUi::sidebar_button(ui, label, selected_tab == idx)
                                        };
                                        if resp.clicked() {
                                            selected_tab = idx;
                                        }
                                        ui.add_space(if tight_height { 2.0 } else { 6.0 });
                                    }
                                });
                        });

                        ui.add_space(SteamUi::COLUMN_GAP);

                        SteamUi::content_column(ui, body_height, |ui| {
                            match selected_tab {
                                0 => {
                                    SteamUi::page_header(
                                        ui,
                                        "MAME Paths",
                                        "Configure MAME executable and ROM directories",
                                    );
                                    let scroll_height = ui.available_height();
                                    Self::scroll_content(ui, scroll_height, |ui| {
                                        Self::render_option_group(
                                            ui,
                                            Some("MAME Executables"),
                                            |ui| {
                                                ui.label(SteamUi::muted(
                                                    "These are the MAME emulator programs that will run your games",
                                                ));
                                                ui.add_space(8.0);
                                                if Self::executable_list(
                                                    ui,
                                                    &mut draft.mame_executables,
                                                    executable_origins,
                                                    "mame_exe",
                                                    tight_width,
                                                ) {
                                                    edited_this_frame = true;
                                                }
                                            },
                                        );
                                        ui.add_space(SteamUi::SECTION_GAP);
                                        Self::render_option_group(
                                            ui,
                                            Some("ROM Directories"),
                                            |ui| {
                                                ui.label(SteamUi::muted(
                                                    "Folders containing your game ROM files",
                                                ));
                                                ui.add_space(8.0);
                                                if Self::path_list(
                                                    ui,
                                                    &mut draft.rom_paths,
                                                    "roms",
                                                    &last_directories_snapshot,
                                                    &mut directory_updates,
                                                    tight_width,
                                                ) {
                                                    edited_this_frame = true;
                                                }
                                            },
                                        );
                                    });
                                }
                                1 => {
                                    SteamUi::page_header(
                                        ui,
                                        "Software Lists",
                                        "Configure MAME software-list definitions and media paths",
                                    );
                                    let scroll_height = ui.available_height();
                                    Self::scroll_content(ui, scroll_height, |ui| {
                                        Self::render_option_group(
                                            ui,
                                            Some("Software-list Database"),
                                            |ui| {
                                                ui.label(SteamUi::muted(
                                                    "Folder containing MAME hash XML files such as a2600.xml, nes.xml, and msx1_cart.xml",
                                                ));
                                                ui.add_space(8.0);
                                                if Self::optional_path_field(
                                                    ui,
                                                    "Hash XML Directory",
                                                    "Software-list definition files used to build the Software Lists table",
                                                    &mut draft.hash_path,
                                                    &last_directories_snapshot,
                                                    CATEGORY_SOFTWARE_LISTS,
                                                    &mut directory_updates,
                                                    tight_width,
                                                ) {
                                                    edited_this_frame = true;
                                                }
                                            },
                                        );

                                        ui.add_space(SteamUi::SECTION_GAP);

                                        Self::render_option_group(
                                            ui,
                                            Some("Software-list ROMs"),
                                            |ui| {
                                                ui.label(SteamUi::muted(
                                                    "Root folders for split software-list sets, usually containing subfolders named after software lists such as a2600, nes, or apple2_flop_orig",
                                                ));
                                                ui.add_space(8.0);
                                                if Self::path_list(
                                                    ui,
                                                    &mut draft.software_rom_paths,
                                                    "software_roms",
                                                    &last_directories_snapshot,
                                                    &mut directory_updates,
                                                    tight_width,
                                                ) {
                                                    edited_this_frame = true;
                                                }
                                            },
                                        );

                                        ui.add_space(SteamUi::SECTION_GAP);

                                        Self::render_option_group(
                                            ui,
                                            Some("Loose Software"),
                                            |ui| {
                                                ui.label(SteamUi::muted(
                                                    "Folder containing loose software media used by MAME through -swpath",
                                                ));
                                                ui.add_space(8.0);
                                                if Self::optional_path_field(
                                                    ui,
                                                    "Software Media Directory",
                                                    "Loose cartridge, disk, cassette, or other software media files",
                                                    &mut draft.sw_path,
                                                    &last_directories_snapshot,
                                                    CATEGORY_SOFTWARE_LISTS,
                                                    &mut directory_updates,
                                                    tight_width,
                                                ) {
                                                    edited_this_frame = true;
                                                }
                                            },
                                        );
                                    });
                                }
                                2 => {
                                    SteamUi::page_header(
                                        ui,
                                        "Support Files",
                                        "Artwork, cheats, icons, and other MAME support files",
                                    );
                                    let scroll_height = ui.available_height();
                                    Self::scroll_content(ui, scroll_height, |ui| {
                                        if Self::optional_path_field(
                                            ui,
                                            "Artwork",
                                            "Game artwork files",
                                            &mut draft.artwork_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Snap",
                                            "Game screenshots",
                                            &mut draft.snap_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Cabinet",
                                            "Cabinet artwork",
                                            &mut draft.cabinet_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Title",
                                            "Title screens",
                                            &mut draft.title_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Flyer",
                                            "Promotional flyers",
                                            &mut draft.flyer_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Marquees",
                                            "Marquee artwork",
                                            &mut draft.marquee_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Cheats",
                                            "Cheat files",
                                            &mut draft.cheats_path,
                                            &last_directories_snapshot,
                                            CATEGORY_SUPPORT_FILES,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Icons",
                                            "Game icon files",
                                            &mut draft.icons_path,
                                            &last_directories_snapshot,
                                            CATEGORY_ARTWORK,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                    });
                                }
                                3 => {
                                    SteamUi::page_header(
                                        ui,
                                        "INI & DAT Files",
                                        "Category, history, and other MAME data files",
                                    );
                                    let scroll_height = ui.available_height();
                                    Self::scroll_content(ui, scroll_height, |ui| {
                                        ui.push_id("catver_section", |ui| {
                                            ui.label(
                                                egui::RichText::new("Category Support").size(16.0).strong(),
                                            );
                                            ui.colored_label(
                                                SteamUi::WARNING,
                                                "A catver.ini or category.ini file is required to display game categories",
                                            );
                                            if Self::optional_file_field(
                                                ui,
                                                "Catver INI",
                                                "Game category information (catver.ini or category.ini)",
                                                &mut draft.catver_ini_path,
                                                Some(&["ini"]),
                                                &last_directories_snapshot,
                                                CATEGORY_DAT_FILES,
                                                &mut directory_updates,
                                                tight_width,
                                            ) {
                                                edited_this_frame = true;
                                            }
                                        });
                                        ui.add_space(20.0);
                                        ui.separator();
                                        ui.add_space(10.0);
                                        if Self::optional_file_field(
                                            ui,
                                            "History",
                                            "Game history information",
                                            &mut draft.history_path,
                                            Some(&["xml"]),
                                            &last_directories_snapshot,
                                            CATEGORY_DAT_FILES,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_file_field(
                                            ui,
                                            "MAME Info DAT",
                                            "Detailed game information",
                                            &mut draft.mameinfo_dat_path,
                                            Some(&["dat"]),
                                            &last_directories_snapshot,
                                            CATEGORY_DAT_FILES,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_file_field(
                                            ui,
                                            "High Score DAT",
                                            "High score information",
                                            &mut draft.hiscore_dat_path,
                                            Some(&["dat"]),
                                            &last_directories_snapshot,
                                            CATEGORY_DAT_FILES,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_file_field(
                                            ui,
                                            "Game Init DAT",
                                            "Game initialization data",
                                            &mut draft.gameinit_dat_path,
                                            Some(&["dat"]),
                                            &last_directories_snapshot,
                                            CATEGORY_DAT_FILES,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_file_field(
                                            ui,
                                            "Command DAT",
                                            "Game command information",
                                            &mut draft.command_dat_path,
                                            Some(&["dat"]),
                                            &last_directories_snapshot,
                                            CATEGORY_DAT_FILES,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                    });
                                }
                                4 => {
                                    SteamUi::page_header(
                                        ui,
                                        "Internal Folders",
                                        "MAME folders for config, saves, and other runtime data",
                                    );
                                    let scroll_height = ui.available_height();
                                    Self::scroll_content(ui, scroll_height, |ui| {
                                        ui.colored_label(
                                            SteamUi::WARNING,
                                            "These folders override MAME defaults for configuration, high scores, save states, etc.",
                                        );
                                        ui.add_space(12.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Configuration Files (cfg)",
                                            "MAME configuration files directory",
                                            &mut draft.cfg_path,
                                            &last_directories_snapshot,
                                            CATEGORY_INTERNAL_FOLDERS,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "NVRAM",
                                            "Non-volatile RAM directory",
                                            &mut draft.nvram_path,
                                            &last_directories_snapshot,
                                            CATEGORY_INTERNAL_FOLDERS,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Input Configuration (input)",
                                            "Input configuration files directory",
                                            &mut draft.input_path,
                                            &last_directories_snapshot,
                                            CATEGORY_INTERNAL_FOLDERS,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Save States (state)",
                                            "Save state files directory",
                                            &mut draft.state_path,
                                            &last_directories_snapshot,
                                            CATEGORY_INTERNAL_FOLDERS,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Hard Disk Diffs (diff)",
                                            "Hard disk diff files directory",
                                            &mut draft.diff_path,
                                            &last_directories_snapshot,
                                            CATEGORY_INTERNAL_FOLDERS,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                        ui.add_space(10.0);
                                        if Self::optional_path_field(
                                            ui,
                                            "Comment Files (comment)",
                                            "Comment files directory",
                                            &mut draft.comment_path,
                                            &last_directories_snapshot,
                                            CATEGORY_INTERNAL_FOLDERS,
                                            &mut directory_updates,
                                            tight_width,
                                        ) {
                                            edited_this_frame = true;
                                        }
                                    });
                                }
                                _ => {}
                            }
                        });
                    },
                );

                ui.data_mut(|d| d.insert_temp(ui.id(), selected_tab));

                ui.add_space(12.0);
                ui.separator();

                // Dialog buttons at bottom
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui.button("OK").clicked() {
                            close_action = Some(CloseAction::Commit);
                        }

                        if ui.button("Cancel").clicked() {
                            close_action = Some(CloseAction::Discard);
                        }
                    },
                );

                // Tampilkan catatan jika ada perubahan
                if Self::relevant_settings_changed(original, draft) {
                    ui.separator();
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Changes detected - games will be reloaded when you click OK",
                            )
                            .color(SteamUi::WARNING),
                        )
                        .wrap(),
                    );
                } else if Self::owned_settings_changed(original, draft) || edited_this_frame {
                    ui.separator();
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Changes detected - settings will be saved when you click OK",
                            )
                            .color(SteamUi::WARNING),
                        )
                        .wrap(),
                    );
                }
            });

        ctx.set_style(previous_style);

        directory_updates.apply_to_config(draft);
        let reload_required = Self::relevant_settings_changed(original, draft);
        let dirty = Self::owned_settings_changed(original, draft);
        self.dirty = dirty;
        if edited_this_frame {
            ctx.request_repaint();
        }

        if close_action.is_some() {
            *open = false;
        }

        match close_action {
            Some(CloseAction::Commit) => {
                let had_changes = self.dirty;
                let draft = self.draft.take().expect("session was initialized");
                if had_changes {
                    Self::commit_draft(config, draft, &self.executable_origins);
                }
                self.original = None;
                self.dirty = false;
                reload_required
            }
            Some(CloseAction::Discard) => {
                self.reset();
                false
            }
            None if !*open => {
                // Closing through the window title-bar is equivalent to Cancel.
                self.reset();
                false
            }
            None => false,
        }
    }

    /// Handle MAME executables - return true jika dimodifikasi
    fn executable_list(
        ui: &mut egui::Ui,
        executables: &mut Vec<MameExecutable>,
        executable_origins: &mut Vec<Option<usize>>,
        _id: &str,
        compact_width: bool,
    ) -> bool {
        let mut modified = false;

        // Gunakan sebagian besar ruang yang tersedia untuk scroll area
        let scroll_height = ui.available_height() * 0.8; // Gunakan 80% dari ruang yang tersedia

        egui::ScrollArea::vertical()
            .max_height(scroll_height)
            .show(ui, |ui| {
                ui.add_space(20.0);
                let mut to_remove = None;

                for (idx, exe) in executables.iter_mut().enumerate() {
                    SteamUi::inset_panel(ui, |ui| {
                        // Field nama
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Name:").size(15.0));
                            let clamp_to_available =
                                compact_width || ui.ctx().screen_rect().width() < 1100.0;
                            let name_width = if clamp_to_available {
                                (ui.available_width() - 20.0)
                                    .clamp(60.0, 280.0)
                                    .min(ui.available_width().max(40.0))
                            } else {
                                ui.style().spacing.text_edit_width
                            };
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut exe.name)
                                        .desired_width(name_width),
                                )
                                .changed()
                            {
                                modified = true;
                            }
                        });

                        // Field path dengan validasi
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Path:").size(15.0));
                            let path_exists = std::path::Path::new(&exe.path).exists();
                            let clamp_to_available =
                                compact_width || ui.ctx().screen_rect().width() < 1100.0;
                            let path_width = if clamp_to_available {
                                (ui.available_width() - 210.0)
                                    .clamp(60.0, 350.0)
                                    .min(ui.available_width().max(40.0))
                            } else {
                                350.0
                            };

                            let response = ui.add(
                                egui::TextEdit::singleline(&mut exe.path)
                                    .desired_width(path_width)
                                    .text_color(if path_exists {
                                        ui.style().visuals.text_color()
                                    } else {
                                        egui::Color32::RED
                                    }),
                            );

                            if response.changed() {
                                modified = true;
                            }

                            // Browse button
                            if ui.button("Browse...").clicked() {
                                let file_dialog =
                                    rfd::FileDialog::new().set_title("Select MAME Executable");

                                // Konfigurasi berdasarkan OS
                                let file_dialog = if cfg!(target_os = "windows") {
                                    file_dialog
                                        .add_filter("Executable files", &["exe", "EXE"])
                                        .add_filter("All files", &["*"])
                                } else {
                                    file_dialog.add_filter("All files", &["*"])
                                };

                                // Set starting directory
                                let file_dialog = if !exe.path.is_empty() {
                                    if let Some(parent) = std::path::Path::new(&exe.path).parent() {
                                        file_dialog.set_directory(parent)
                                    } else {
                                        file_dialog
                                    }
                                } else if cfg!(any(
                                    target_os = "linux",
                                    target_os = "freebsd",
                                    target_os = "dragonfly",
                                    target_os = "netbsd",
                                    target_os = "openbsd"
                                )) {
                                    file_dialog
                                        .set_directory(MameFinderDialog::unix_browse_directory())
                                } else {
                                    file_dialog
                                };

                                if let Some(path) = file_dialog.pick_file() {
                                    exe.path = MameFinderDialog::resolve_executable_path(
                                        &path.display().to_string(),
                                    );
                                    modified = true;
                                }
                            }

                            // Validate button
                            if ui.button("Validate").clicked() {
                                ui.ctx().request_repaint();
                                match Self::validate_mame_executable(&exe.path) {
                                    Ok((version, game_count)) => {
                                        exe.version = version;
                                        exe.total_games = game_count;
                                        exe.working_games = game_count; // Perkiraan
                                        modified = true;
                                    }
                                    Err(err) => {
                                        exe.version = format!("Error: {}", err);
                                        exe.total_games = 0;
                                        exe.working_games = 0;
                                        modified = true;
                                    }
                                }
                            }
                        });

                        // Display versi dan jumlah game
                        ui.horizontal(|ui| {
                            if exe.version.starts_with("Error:") {
                                ui.colored_label(SteamUi::DANGER, &exe.version);
                            } else {
                                ui.label(
                                    egui::RichText::new(format!("Version: {}", exe.version))
                                        .size(14.0),
                                );
                                if exe.total_games > 0 {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Games: {} ({} working)",
                                            exe.total_games, exe.working_games
                                        ))
                                        .size(14.0),
                                    );
                                }
                            }
                        });

                        // Remove button
                        if ui.button("🗑 Remove").clicked() {
                            to_remove = Some(idx);
                            modified = true;
                        }
                    });
                }

                if let Some(idx) = to_remove {
                    executables.remove(idx);
                    executable_origins.remove(idx);
                }

                ui.add_space(30.0);
            });

        // Add button
        if ui.button("➕ Add MAME Executable").clicked() {
            executable_origins.push(None);
            executables.push(MameExecutable {
                name: "New MAME".to_string(),
                path: String::new(),
                version: "Not validated".to_string(),
                total_games: 0,
                working_games: 0,
            });
            modified = true;
        }

        modified
    }

    /// Validasi MAME executable - versi lebih permisif
    fn validate_mame_executable(path: &str) -> Result<(String, usize), String> {
        MameFinderDialog::validate_mame_executable(path)
    }

    /// Handle path lists - return true jika dimodifikasi
    /// PERBAIKAN: Menghindari move error dengan careful borrowing
    fn path_list(
        ui: &mut egui::Ui,
        paths: &mut Vec<PathBuf>,
        id: &str,
        last_directories: &std::collections::HashMap<String, PathBuf>,
        updates: &mut DirectoryUpdates,
        compact_width: bool,
    ) -> bool {
        let mut modified = false;
        let scroll_id = format!("path_scroll_{}", id);

        // Gunakan sebagian besar ruang yang tersedia untuk scroll area
        let scroll_height = ui.available_height() * 0.8; // Gunakan 80% dari ruang yang tersedia

        egui::ScrollArea::vertical()
            .id_salt(scroll_id)
            .max_height(scroll_height)
            .show(ui, |ui| {
                ui.add_space(20.0);
                let mut to_remove = None;

                for (idx, path) in paths.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let mut path_str = path.display().to_string();
                        let path_exists = path.exists() && path.is_dir();

                        // Simpan apakah path kosong sebelum edit
                        let was_empty = path_str.is_empty();
                        let clamp_to_available =
                            compact_width || ui.ctx().screen_rect().width() < 1100.0;
                        let desired_width = if clamp_to_available {
                            (ui.available_width() - 265.0)
                                .clamp(60.0, 400.0)
                                .min(ui.available_width().max(40.0))
                        } else {
                            400.0
                        };

                        // Field path yang bisa diedit
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut path_str)
                                .desired_width(desired_width)
                                .text_color(if path_exists {
                                    ui.style().visuals.text_color()
                                } else {
                                    egui::Color32::RED
                                }),
                        );

                        if response.changed() {
                            // Update path dari string yang diedit
                            *path = PathBuf::from(&path_str); // Gunakan reference untuk hindari move
                            modified = true;
                        }

                        // Tampilkan info tentang directory
                        // PERBAIKAN: Gunakan reference ke path, bukan move
                        if path_exists {
                            // Gunakan &**path untuk mendapat &Path dari &mut PathBuf
                            if let Ok(entries) = std::fs::read_dir(&**path) {
                                let rom_count = entries
                                    .filter_map(|e| e.ok())
                                    .filter(|e| {
                                        e.path()
                                            .extension()
                                            .and_then(|ext| ext.to_str())
                                            .map(|ext| ext.eq_ignore_ascii_case("zip"))
                                            .unwrap_or(false)
                                    })
                                    .count();
                                ui.label(
                                    egui::RichText::new(format!("({} .zip files)", rom_count))
                                        .size(14.0),
                                );
                            }
                        } else if !was_empty && !path_str.is_empty() {
                            // Gunakan path_str yang tidak di-move
                            ui.colored_label(SteamUi::DANGER, "(not found)");
                        }

                        // Browse button
                        if ui.button("Browse...").clicked() {
                            // Determine category for smart directory memory
                            let category = match id {
                                "roms" => CATEGORY_ROM,
                                "samples" => CATEGORY_SAMPLE,
                                "software_roms" => CATEGORY_SOFTWARE_LISTS,
                                _ => CATEGORY_ROM, // Default fallback
                            };

                            let mut dialog = rfd::FileDialog::new().set_title(format!(
                                "Select {} Directory",
                                match id {
                                    "roms" => "ROM",
                                    "samples" => "Sample",
                                    "software_roms" => "Software-list ROM",
                                    _ => "Directory",
                                }
                            ));

                            // Set starting directory based on smart memory
                            if let Some(last_dir) = last_directories.get(category) {
                                dialog = dialog.set_directory(last_dir);
                            }

                            if let Some(folder) = dialog.pick_folder() {
                                // Save directory for smart memory
                                updates.add_update(category, &folder);
                                *path = folder;
                                modified = true;
                            }
                        }

                        // Remove button
                        if ui.button("🗑").clicked() {
                            to_remove = Some(idx);
                            modified = true;
                        }
                    });
                }

                if let Some(idx) = to_remove {
                    paths.remove(idx);
                }

                ui.add_space(30.0);
            });

        // Add button
        if ui
            .button(format!(
                "➕ Add {}",
                match id {
                    "roms" => "ROM Directory",
                    "samples" => "Sample Directory",
                    "software_roms" => "Software-list ROM Directory",
                    _ => "Directory",
                }
            ))
            .clicked()
        {
            paths.push(PathBuf::new());
            modified = true;
        }

        modified
    }

    /// Handle optional single path field - returns true if modified
    #[allow(clippy::too_many_arguments)]
    fn optional_path_field(
        ui: &mut egui::Ui,
        label: &str,
        description: &str,
        path: &mut Option<PathBuf>,
        last_directories: &std::collections::HashMap<String, PathBuf>,
        category: &str,
        updates: &mut DirectoryUpdates,
        compact_width: bool,
    ) -> bool {
        let mut modified = false;

        SteamUi::inset_panel(ui, |ui| {
            ui.label(egui::RichText::new(label).size(15.0).strong());
            ui.label(SteamUi::subtitle(description));
            ui.add_space(8.0); // Increased spacing

            ui.horizontal(|ui| {
                let mut path_str = path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let path_exists = path
                    .as_ref()
                    .map(|p| p.exists() && p.is_dir())
                    .unwrap_or(false);

                // Determine text color before creating the TextEdit
                let text_color = if path_str.is_empty() || path_exists {
                    ui.style().visuals.text_color()
                } else {
                    egui::Color32::RED
                };
                let clamp_to_available = compact_width || ui.ctx().screen_rect().width() < 1100.0;
                let desired_width = if clamp_to_available {
                    let trailing_reserve = if path.is_some() { 260.0 } else { 115.0 };
                    (ui.available_width() - trailing_reserve)
                        .clamp(60.0, 450.0)
                        .min(ui.available_width().max(40.0))
                } else {
                    450.0
                };

                // Field path yang bisa diedit
                let response = ui.add(
                    egui::TextEdit::singleline(&mut path_str)
                        .desired_width(desired_width)
                        .text_color(text_color),
                );

                if response.changed() {
                    if path_str.is_empty() {
                        *path = None;
                    } else {
                        *path = Some(PathBuf::from(&path_str));
                    }
                    modified = true;
                }

                // Browse button
                if ui.button("Browse...").clicked() {
                    let mut dialog =
                        rfd::FileDialog::new().set_title(format!("Select {} Directory", label));

                    // Set starting directory based on smart memory
                    if let Some(last_dir) = last_directories.get(category) {
                        dialog = dialog.set_directory(last_dir);
                    }

                    if let Some(folder) = dialog.pick_folder() {
                        // Save directory for smart memory
                        updates.add_update(category, &folder);
                        *path = Some(folder);
                        modified = true;
                    }
                }

                // Clear button
                if path.is_some() && ui.button("Clear").clicked() {
                    *path = None;
                    modified = true;
                }

                // Show status
                if !path_str.is_empty() {
                    if path_exists {
                        ui.colored_label(SteamUi::SUCCESS, "OK");
                    } else {
                        ui.colored_label(SteamUi::DANGER, "Not found");
                    }
                }
            });
        });

        modified
    }

    /// Handle optional single file field - returns true if modified
    #[allow(clippy::too_many_arguments)]
    fn optional_file_field(
        ui: &mut egui::Ui,
        label: &str,
        description: &str,
        path: &mut Option<PathBuf>,
        extensions: Option<&[&str]>,
        last_directories: &std::collections::HashMap<String, PathBuf>,
        category: &str,
        updates: &mut DirectoryUpdates,
        compact_width: bool,
    ) -> bool {
        let mut modified = false;

        SteamUi::inset_panel(ui, |ui| {
            ui.label(egui::RichText::new(label).size(15.0).strong());
            ui.label(SteamUi::subtitle(description));
            ui.add_space(8.0); // Increased spacing

            ui.horizontal(|ui| {
                let mut path_str = path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let path_exists = path
                    .as_ref()
                    .map(|p| p.exists() && p.is_file())
                    .unwrap_or(false);

                // Determine text color before creating the TextEdit
                let text_color = if path_str.is_empty() || path_exists {
                    ui.style().visuals.text_color()
                } else {
                    egui::Color32::RED
                };
                let clamp_to_available = compact_width || ui.ctx().screen_rect().width() < 1100.0;
                let desired_width = if clamp_to_available {
                    let trailing_reserve = if path.is_some() { 260.0 } else { 115.0 };
                    (ui.available_width() - trailing_reserve)
                        .clamp(60.0, 450.0)
                        .min(ui.available_width().max(40.0))
                } else {
                    450.0
                };

                // Field path yang bisa diedit
                let response = ui.add(
                    egui::TextEdit::singleline(&mut path_str)
                        .desired_width(desired_width)
                        .text_color(text_color),
                );

                if response.changed() {
                    if path_str.is_empty() {
                        *path = None;
                    } else {
                        *path = Some(PathBuf::from(&path_str));
                    }
                    modified = true;
                }

                // Browse button
                if ui.button("Browse...").clicked() {
                    let mut dialog =
                        rfd::FileDialog::new().set_title(format!("Select {} File", label));

                    // Add file filters if extensions are provided
                    if let Some(exts) = extensions {
                        let filter_name = if exts.len() == 1 {
                            format!("{} files", exts[0].to_uppercase())
                        } else {
                            "Supported files".to_string()
                        };
                        dialog = dialog.add_filter(&filter_name, exts);
                        dialog = dialog.add_filter("All files", &["*"]);
                    }

                    // Set starting directory based on smart memory or existing path
                    if let Some(last_dir) = last_directories.get(category) {
                        dialog = dialog.set_directory(last_dir);
                    } else if let Some(existing_path) = path.as_ref()
                        && let Some(parent) = existing_path.parent()
                    {
                        dialog = dialog.set_directory(parent);
                    }

                    if let Some(file) = dialog.pick_file() {
                        // Save directory for smart memory
                        updates.add_update(category, &file);
                        *path = Some(file);
                        modified = true;
                    }
                }

                // Clear button
                if path.is_some() && ui.button("Clear").clicked() {
                    *path = None;
                    modified = true;
                }

                // Show status
                if !path_str.is_empty() {
                    if path_exists {
                        ui.colored_label(SteamUi::SUCCESS, "OK");
                    } else {
                        ui.colored_label(SteamUi::DANGER, "Not found");
                    }
                }
            });
        });

        modified
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn executable(path: &str) -> MameExecutable {
        MameExecutable {
            name: "MAME".to_string(),
            path: path.to_string(),
            version: "0.280".to_string(),
            total_games: 1,
            working_games: 1,
        }
    }

    #[test]
    fn relevant_change_detection_checks_values_not_only_list_lengths() {
        let mut original = AppConfig::default();
        original.rom_paths.push(PathBuf::from("/roms/old"));
        original.mame_executables.push(executable("/usr/bin/mame"));

        let mut changed_path = original.clone();
        changed_path.rom_paths[0] = PathBuf::from("/roms/new");
        assert!(DirectoriesDialog::relevant_settings_changed(
            &original,
            &changed_path
        ));

        let mut changed_executable = original.clone();
        changed_executable.mame_executables[0].path = "/usr/local/bin/mame".to_string();
        assert!(DirectoriesDialog::relevant_settings_changed(
            &original,
            &changed_executable
        ));

        let mut display_metadata_only = original.clone();
        display_metadata_only.mame_executables[0].name = "Arcade MAME".to_string();
        display_metadata_only.mame_executables[0].version = "0.281".to_string();
        display_metadata_only.mame_executables[0].total_games = 2;
        assert!(!DirectoriesDialog::relevant_settings_changed(
            &original,
            &display_metadata_only
        ));
        assert!(DirectoriesDialog::owned_settings_changed(
            &original,
            &display_metadata_only
        ));
    }

    #[test]
    fn smart_directory_memory_alone_does_not_request_reload() {
        let original = AppConfig::default();
        let mut draft = original.clone();
        draft
            .last_directories
            .insert(CATEGORY_ROM.to_string(), PathBuf::from("/home/user/roms"));

        assert!(!DirectoriesDialog::relevant_settings_changed(
            &original, &draft
        ));
        assert!(DirectoriesDialog::owned_settings_changed(&original, &draft));
    }

    #[test]
    fn commit_updates_owned_paths_without_overwriting_unrelated_config() {
        let original = AppConfig::default();
        let mut draft = original.clone();
        draft.rom_paths.push(PathBuf::from("/games/roms"));
        draft
            .last_directories
            .insert(CATEGORY_ROM.to_string(), PathBuf::from("/games"));

        let mut live = original;
        live.selected_mame_index = 7;
        DirectoriesDialog::commit_draft(&mut live, draft, &[]);

        assert_eq!(live.rom_paths, vec![PathBuf::from("/games/roms")]);
        assert_eq!(
            live.last_directories.get(CATEGORY_ROM),
            Some(&PathBuf::from("/games"))
        );
        assert_eq!(live.selected_mame_index, 7);
    }

    #[test]
    fn removing_an_earlier_executable_preserves_active_and_preferred_identity() {
        let mut live = AppConfig {
            mame_executables: vec![executable("/a"), executable("/b"), executable("/c")],
            selected_mame_index: 1,
            ..AppConfig::default()
        };
        live.game_preferred_mame.insert("game_b".into(), 1);
        live.game_preferred_mame.insert("game_c".into(), 2);
        live.game_preferred_mame.insert("game_a".into(), 0);
        let mut draft = live.clone();
        draft.mame_executables.remove(0);
        // Editing the surviving path in the same session must not lose its identity.
        draft.mame_executables[0].path = "/b-updated".into();

        DirectoriesDialog::commit_draft(&mut live, draft, &[Some(1), Some(2)]);

        assert_eq!(live.selected_mame_index, 0);
        assert_eq!(
            live.mame_executables[live.selected_mame_index].path,
            "/b-updated"
        );
        assert_eq!(live.game_preferred_mame.get("game_b"), Some(&0));
        assert_eq!(live.game_preferred_mame.get("game_c"), Some(&1));
        assert!(!live.game_preferred_mame.contains_key("game_a"));
    }

    #[test]
    fn removing_active_or_all_executables_uses_a_valid_fallback() {
        let mut live = AppConfig {
            mame_executables: vec![executable("/a"), executable("/b")],
            selected_mame_index: 1,
            ..AppConfig::default()
        };
        let mut draft = live.clone();
        draft.mame_executables.remove(1);
        DirectoriesDialog::commit_draft(&mut live, draft, &[Some(0)]);
        assert_eq!(live.selected_mame_index, 0);
        assert_eq!(live.mame_executables[0].path, "/a");

        let mut draft = live.clone();
        draft.mame_executables.clear();
        DirectoriesDialog::commit_draft(&mut live, draft, &[]);
        assert_eq!(live.selected_mame_index, 0);
        assert!(live.mame_executables.is_empty());
    }

    #[test]
    fn committing_tracks_a_live_selection_change_during_the_dialog() {
        let mut live = AppConfig {
            mame_executables: vec![executable("/a"), executable("/b"), executable("/c")],
            ..AppConfig::default()
        };
        let mut draft = live.clone();
        draft.mame_executables.remove(0);
        live.selected_mame_index = 2;

        DirectoriesDialog::commit_draft(&mut live, draft, &[Some(1), Some(2)]);

        assert_eq!(live.selected_mame_index, 1);
        assert_eq!(live.mame_executables[1].path, "/c");
    }

    #[test]
    fn reset_discards_the_persistent_draft() {
        let config = AppConfig::default();
        let mut dialog = DirectoriesDialog::new();
        dialog.begin_session(&config);
        dialog
            .draft
            .as_mut()
            .expect("draft should exist")
            .rom_paths
            .push(PathBuf::from("/discarded"));
        dialog.dirty = true;

        dialog.reset();

        assert!(dialog.original.is_none());
        assert!(dialog.draft.is_none());
        assert!(!dialog.dirty);
        assert!(config.rom_paths.is_empty());
    }

    fn find_text_rect_in_shape(
        shape: &egui::epaint::Shape,
        predicate: &dyn Fn(&str) -> bool,
    ) -> Option<egui::Rect> {
        match shape {
            egui::epaint::Shape::Text(t) if predicate(t.galley.text()) => {
                Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
            }
            egui::epaint::Shape::Vec(children) => children
                .iter()
                .find_map(|c| find_text_rect_in_shape(c, predicate)),
            _ => None,
        }
    }

    fn find_text_rect(
        output: &egui::FullOutput,
        predicate: &dyn Fn(&str) -> bool,
    ) -> Option<egui::Rect> {
        output
            .shapes
            .iter()
            .find_map(|c| find_text_rect_in_shape(&c.shape, predicate))
    }

    fn find_text_rect_with_clip(
        output: &egui::FullOutput,
        predicate: &dyn Fn(&str) -> bool,
    ) -> Option<(egui::Rect, egui::Rect)> {
        output
            .shapes
            .iter()
            .find_map(|c| find_text_rect_in_shape(&c.shape, predicate).map(|r| (r, c.clip_rect)))
    }

    #[test]
    fn directories_footer_and_dirty_notice_fit_inside_1280x720_and_1200x800_with_legacy_chrome() {
        for (vw, vh) in [(1280.0_f32, 720.0_f32), (1200.0_f32, 800.0_f32)] {
            let ctx = egui::Context::default();
            let mut config = AppConfig::default();
            let mut dialog = DirectoriesDialog::new();
            let mut open = true;

            let run_step = |ctx: &egui::Context,
                            dialog: &mut DirectoriesDialog,
                            config: &mut AppConfig,
                            open: &mut bool,
                            events: Vec<egui::Event>|
             -> (egui::FullOutput, bool) {
                let mut changed = false;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::pos2(0.0, 0.0),
                            egui::vec2(vw, vh),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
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
                        changed = dialog.show(ctx, config, open);
                    },
                );
                (out, changed)
            };

            let (mut out, _) = run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
            for _ in 0..2 {
                (out, _) = run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
            }

            // Switch to "INI & DAT Files" tab.
            let ini_tab = find_text_rect(&out, &|s| s == "INI & DAT Files")
                .expect("INI & DAT Files tab must be rendered")
                .center();
            let _ = run_step(
                &ctx,
                &mut dialog,
                &mut config,
                &mut open,
                vec![
                    egui::Event::PointerMoved(ini_tab),
                    egui::Event::PointerButton {
                        pos: ini_tab,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: ini_tab,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            for _ in 0..2 {
                (out, _) = run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
            }

            let workspace_bottom = vh - 40.0;
            for label in ["OK", "Cancel"] {
                let rect = find_text_rect(&out, &|s| s == label).unwrap_or_else(|| {
                    panic!("clean footer button '{label}' must be rendered at {vw}x{vh}")
                });
                assert!(
                    rect.top() > 74.0 && rect.bottom() < workspace_bottom,
                    "clean footer button '{label}' ({rect:?}) overflows {vw}x{vh} legacy workspace (74..{workspace_bottom})"
                );
            }

            // Click into the "Catver INI" TextEdit (just below the "Game category information (catver.ini or category.ini)" subtitle)
            // and type a path so "Changes detected" banner appears in the footer.
            let catver_sub = find_text_rect(&out, &|s| {
                s == "Game category information (catver.ini or category.ini)"
            })
            .expect("Catver INI subtitle must be rendered");
            let text_pos = egui::pos2(catver_sub.left() + 40.0, catver_sub.bottom() + 20.0);
            let _ = run_step(
                &ctx,
                &mut dialog,
                &mut config,
                &mut open,
                vec![
                    egui::Event::PointerMoved(text_pos),
                    egui::Event::PointerButton {
                        pos: text_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: text_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::Text("/tmp/catver.ini".to_string()),
                ],
            );
            for _ in 0..2 {
                (out, _) = run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
            }

            let debug_rects: Vec<_> = [
                "INI & DAT Files",
                "OK",
                "Cancel",
                "Changes detected - games will be reloaded when you click OK",
            ]
            .into_iter()
            .map(|label| {
                let rect = find_text_rect(&out, &|s| s == label)
                    .unwrap_or_else(|| panic!("control '{label}' must be rendered at {vw}x{vh}"));
                (label, rect)
            })
            .collect();
            for &(label, rect) in &debug_rects {
                assert!(
                    rect.top() > 74.0 && rect.bottom() < workspace_bottom,
                    "control '{label}' ({rect:?}) overflows {vw}x{vh} legacy workspace (74..{workspace_bottom}); all={debug_rects:?}"
                );
                assert!(
                    rect.left() >= 0.0 && rect.right() <= vw,
                    "control '{label}' ({rect:?}) overflows {vw}x{vh} horizontally; all={debug_rects:?}"
                );
            }

            // Clicking OK commits the change and closes the dialog.
            let ok_pos = find_text_rect(&out, &|s| s == "OK")
                .expect("OK button must be rendered")
                .center();
            let (_, changed) = run_step(
                &ctx,
                &mut dialog,
                &mut config,
                &mut open,
                vec![
                    egui::Event::PointerMoved(ok_pos),
                    egui::Event::PointerButton {
                        pos: ok_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: ok_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            assert!(!open, "OK must close DirectoriesDialog at {vw}x{vh}");
            assert!(changed, "OK must report reload required at {vw}x{vh}");
            assert_eq!(
                config.catver_ini_path,
                Some(PathBuf::from("/tmp/catver.ini"))
            );
        }
    }

    #[test]
    fn directories_all_tabs_fit_viewports_clean_and_dirty() {
        let tabs = [
            "MAME Paths",
            "Software Lists",
            "Support Files",
            "INI & DAT Files",
            "Internal Folders",
        ];

        for (vw, vh) in [
            (1280.0_f32, 720.0_f32),
            (1200.0_f32, 800.0_f32),
            (1024.0_f32, 700.0_f32),
            (1024.0_f32, 655.0_f32),
            (1024.0_f32, 600.0_f32),
            (1000.0_f32, 655.0_f32),
            (1000.0_f32, 600.0_f32),
            (980.0_f32, 600.0_f32),
            (960.0_f32, 655.0_f32),
            (950.0_f32, 600.0_f32),
            (901.0_f32, 655.0_f32),
            (901.0_f32, 600.0_f32),
            (900.0_f32, 600.0_f32),
            (800.0_f32, 600.0_f32),
            (800.0_f32, 580.0_f32),
            (720.0_f32, 540.0_f32),
        ] {
            for side_panels in [true, false] {
                for populated in [false, true] {
                    for dirty in [false, true] {
                        let ctx = egui::Context::default();
                        let mut config = AppConfig::default();
                        if populated {
                            config.mame_executables.push(executable("/mock/mame"));
                            config.rom_paths.push(PathBuf::from("/mock/roms"));
                            config.hash_path = Some(PathBuf::from("/mock/hash"));
                            config
                                .software_rom_paths
                                .push(PathBuf::from("/mock/software_roms"));
                            config.sw_path = Some(PathBuf::from("/mock/sw"));
                            config.artwork_path = Some(PathBuf::from("/mock/artwork"));
                            config.snap_path = Some(PathBuf::from("/mock/snap"));
                            config.catver_ini_path = Some(PathBuf::from("/mock/catver.ini"));
                            config.history_path = Some(PathBuf::from("/mock/history.xml"));
                            config.cfg_path = Some(PathBuf::from("/mock/cfg"));
                        }
                        let mut dialog = DirectoriesDialog::new();
                        dialog.begin_session(&config);
                        if dirty && let Some(draft) = dialog.draft.as_mut() {
                            draft.catver_ini_path = Some(PathBuf::from("/mock/catver_edited.ini"));
                            draft.mame_executables.push(executable("/mock/mame_new"));
                        }
                        let mut open = true;

                        let run_step = |ctx: &egui::Context,
                                        dialog: &mut DirectoriesDialog,
                                        config: &mut AppConfig,
                                        open: &mut bool,
                                        events: Vec<egui::Event>|
                         -> (egui::FullOutput, bool) {
                            let mut changed = false;
                            let out = ctx.run(
                                egui::RawInput {
                                    screen_rect: Some(egui::Rect::from_min_size(
                                        egui::pos2(0.0, 0.0),
                                        egui::vec2(vw, vh),
                                    )),
                                    events,
                                    ..Default::default()
                                },
                                |ctx| {
                                    egui::TopBottomPanel::top("test_menu_toolbar")
                                        .exact_height(74.0)
                                        .show(ctx, |_| {});
                                    if side_panels {
                                        egui::SidePanel::left("test_left")
                                            .exact_width(280.0)
                                            .show(ctx, |_| {});
                                        egui::SidePanel::right("test_right")
                                            .exact_width(350.0)
                                            .show(ctx, |_| {});
                                    }
                                    egui::TopBottomPanel::bottom("test_status")
                                        .exact_height(40.0)
                                        .show(ctx, |_| {});
                                    changed = dialog.show(ctx, config, open);
                                },
                            );
                            (out, changed)
                        };

                        let (mut out, _) =
                            run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
                        for _ in 0..2 {
                            (out, _) =
                                run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
                        }

                        let workspace_bottom = vh - 40.0;
                        for tab_label in tabs {
                            let tab_pos = find_text_rect(&out, &|s| s == tab_label)
                                .unwrap_or_else(|| {
                                    panic!(
                                        "sidebar tab '{tab_label}' must be rendered at {vw}x{vh} (side_panels={side_panels}, populated={populated}, dirty={dirty})"
                                    )
                                })
                                .center();
                            let _ = run_step(
                                &ctx,
                                &mut dialog,
                                &mut config,
                                &mut open,
                                vec![
                                    egui::Event::PointerMoved(tab_pos),
                                    egui::Event::PointerButton {
                                        pos: tab_pos,
                                        button: egui::PointerButton::Primary,
                                        pressed: true,
                                        modifiers: egui::Modifiers::NONE,
                                    },
                                    egui::Event::PointerButton {
                                        pos: tab_pos,
                                        button: egui::PointerButton::Primary,
                                        pressed: false,
                                        modifiers: egui::Modifiers::NONE,
                                    },
                                ],
                            );
                            for _ in 0..2 {
                                (out, _) =
                                    run_step(&ctx, &mut dialog, &mut config, &mut open, Vec::new());
                            }

                            for label in ["OK", "Cancel"] {
                                let (rect, clip_rect) = find_text_rect_with_clip(&out, &|s| s == label)
                                    .unwrap_or_else(|| {
                                        panic!(
                                            "button '{label}' must be rendered on tab '{tab_label}' at {vw}x{vh} (side_panels={side_panels}, populated={populated}, dirty={dirty})"
                                        )
                                    });
                                assert!(
                                    rect.top() >= 74.0 && rect.bottom() <= workspace_bottom,
                                    "button '{label}' ({rect:?}) overflows vertically on tab '{tab_label}' at {vw}x{vh} (74..{workspace_bottom}, side_panels={side_panels}, populated={populated}, dirty={dirty})"
                                );
                                assert!(
                                    rect.left() >= 0.0 && rect.right() <= vw,
                                    "button '{label}' ({rect:?}) overflows horizontally on tab '{tab_label}' at {vw}x{vh} (0..{vw}, side_panels={side_panels}, populated={populated}, dirty={dirty})"
                                );
                                assert!(
                                    rect.left() >= clip_rect.left() - 0.5
                                        && rect.right() <= clip_rect.right() + 0.5
                                        && rect.top() >= clip_rect.top() - 0.5
                                        && rect.bottom() <= clip_rect.bottom() + 0.5,
                                    "button '{label}' ({rect:?}) clipped by {clip_rect:?} on tab '{tab_label}' at {vw}x{vh} (side_panels={side_panels}, populated={populated}, dirty={dirty})"
                                );
                            }

                            if dirty {
                                let notice =
                                    "Changes detected - games will be reloaded when you click OK";
                                let rect = find_text_rect(&out, &|s| s == notice).unwrap_or_else(|| {
                                    panic!(
                                        "dirty notice must be rendered on tab '{tab_label}' at {vw}x{vh} (side_panels={side_panels}, populated={populated})"
                                    )
                                });
                                assert!(
                                    rect.top() >= 74.0 && rect.bottom() <= workspace_bottom,
                                    "dirty notice ({rect:?}) overflows vertically on tab '{tab_label}' at {vw}x{vh} (74..{workspace_bottom}, side_panels={side_panels}, populated={populated})"
                                );
                                assert!(
                                    rect.left() >= 0.0 && rect.right() <= vw,
                                    "dirty notice ({rect:?}) overflows horizontally on tab '{tab_label}' at {vw}x{vh} (0..{vw}, side_panels={side_panels}, populated={populated})"
                                );
                            }
                        }

                        if dirty {
                            let ok_pos = find_text_rect(&out, &|s| s == "OK")
                                .expect("OK button must be rendered for commit")
                                .center();
                            let (_, changed) = run_step(
                                &ctx,
                                &mut dialog,
                                &mut config,
                                &mut open,
                                vec![
                                    egui::Event::PointerMoved(ok_pos),
                                    egui::Event::PointerButton {
                                        pos: ok_pos,
                                        button: egui::PointerButton::Primary,
                                        pressed: true,
                                        modifiers: egui::Modifiers::NONE,
                                    },
                                    egui::Event::PointerButton {
                                        pos: ok_pos,
                                        button: egui::PointerButton::Primary,
                                        pressed: false,
                                        modifiers: egui::Modifiers::NONE,
                                    },
                                ],
                            );
                            assert!(
                                !open,
                                "OK click must close dialog at {vw}x{vh} (side_panels={side_panels}, populated={populated})"
                            );
                            assert!(
                                changed,
                                "OK click must report reload at {vw}x{vh} (side_panels={side_panels}, populated={populated})"
                            );
                            assert_eq!(
                                config.catver_ini_path,
                                Some(PathBuf::from("/mock/catver_edited.ini"))
                            );
                        }
                    }
                }
            }
        }
    }
}
