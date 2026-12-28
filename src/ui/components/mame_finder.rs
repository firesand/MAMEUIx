use crate::models::config::{AppConfig, MameExecutable};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MameSelectionAction {
    Pending,
    Selected,
    BrowseManually,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ValidationKey {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

type ValidationResult = Result<(String, usize), String>;
type ValidationCacheMap = HashMap<ValidationKey, ValidationResult>;

static VALIDATION_CACHE: LazyLock<Mutex<ValidationCacheMap>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct MameFinderDialog;

#[derive(Clone)]
pub struct FoundMame {
    pub path: String,
    pub version: String,
    pub game_count: usize,
}

impl MameFinderDialog {
    /// Clear the cached `-version` validation results (useful in tests or after reinstalling MAME).
    pub fn clear_validation_cache() {
        if let Ok(mut cache) = VALIDATION_CACHE.lock() {
            cache.clear();
        }
    }

    /// Preferred starting directory for Unix-like desktop file pickers.
    pub fn unix_browse_directory() -> &'static str {
        if Path::new("/usr/games/mame").exists() {
            "/usr/games"
        } else if Path::new("/usr/local/bin/mame").exists() {
            "/usr/local/bin"
        } else if Path::new("/usr/bin/mame").exists() {
            "/usr/bin"
        } else if Path::new("/usr/local/bin").is_dir() {
            "/usr/local/bin"
        } else {
            "/usr"
        }
    }

    /// If the user picks a directory (or a games folder), resolve to the binary inside.
    pub fn resolve_executable_path(path: &str) -> String {
        let candidate = Path::new(path);
        if candidate.is_file() {
            return path.to_string();
        }

        if candidate.is_dir() {
            for name in ["mame", "mame64", "advmame", "sdlmame", "rmame"] {
                let inner = candidate.join(name);
                if inner.is_file() {
                    return inner.display().to_string();
                }
            }
        }

        path.to_string()
    }

    /// MAME under its usual names, with or without a version as in mame0280,
    /// and the Rust emulator that comes with this program.
    fn is_emulator_name(name: &str) -> bool {
        let version = name.strip_prefix("mame");
        version.is_some_and(|v| v.chars().all(|c| c.is_ascii_digit()))
            || matches!(name, "advmame" | "sdlmame")
            || crate::mame::rmame::is_rmame(name)
    }

    /// Search for MAME executables in standard locations
    pub fn find_mame_executables() -> Vec<FoundMame> {
        let mut found_executables = Vec::new();

        // Well-known install locations (Debian/Ubuntu often use /usr/games/mame).
        let known_paths = [
            "/usr/games/mame",
            "/usr/games/mame64",
            "/usr/bin/mame",
            "/usr/bin/mame64",
            "/usr/local/games/mame",
            "/usr/local/bin/mame",
            "/opt/mame/bin/mame",
            "/snap/bin/mame",
        ];

        for path in known_paths {
            if let Ok((version, game_count)) = Self::validate_mame_executable(path) {
                found_executables.push(FoundMame {
                    path: path.to_string(),
                    version,
                    game_count,
                });
            }
        }

        if let Some(path) = Self::find_mame_on_path()
            && let Ok((version, game_count)) = Self::validate_mame_executable(&path)
        {
            found_executables.push(FoundMame {
                path,
                version,
                game_count,
            });
        }

        // Standard search paths for MAME
        let home = std::env::var("HOME").unwrap_or_default();
        let home_local_bin = format!("{}/.local/bin", home);
        let home_bin = format!("{}/bin", home);
        let search_paths = vec![
            "/usr/games",
            "/usr/bin",
            "/usr/local/games",
            "/usr/local/bin",
            "/opt/mame/bin",
            "/snap/bin",
            "/flatpak/bin",
            &home_local_bin,
            &home_bin,
        ];

        for dir in search_paths {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file()
                        && let Some(filename) = path.file_name().and_then(|n| n.to_str())
                        && Self::is_emulator_name(filename)
                        // Verify it's actually MAME by running -version
                        && let Ok((version, game_count)) =
                            Self::validate_mame_executable(path.to_str().unwrap())
                    {
                        found_executables.push(FoundMame {
                            path: path.to_string_lossy().to_string(),
                            version,
                            game_count,
                        });
                    }
                }
            }
        }

        // Remove duplicates based on path
        found_executables.sort_by(|a, b| a.path.cmp(&b.path));
        found_executables.dedup_by(|a, b| a.path == b.path);

        found_executables
    }

    fn find_mame_on_path() -> Option<String> {
        let output = Command::new("sh")
            .arg("-lc")
            .arg("command -v mame 2>/dev/null || command -v mame64 2>/dev/null")
            .output()
            .ok()?;

        if !output.status.success() {
            return None;
        }

        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(path) }
    }

    /// Validate a MAME executable and get its version (cached by `(resolved_path, len, mtime)`)
    pub fn validate_mame_executable(path: &str) -> Result<(String, usize), String> {
        let resolved = Self::resolve_executable_path(path);
        let resolved_path = Path::new(&resolved);
        let meta = std::fs::metadata(resolved_path).map_err(|_| "File not found".to_string())?;
        if !meta.is_file() {
            return Err("File not found".to_string());
        }

        let cache_key = ValidationKey {
            path: resolved_path
                .canonicalize()
                .unwrap_or_else(|_| resolved_path.to_path_buf()),
            len: meta.len(),
            modified: meta.modified().ok(),
        };

        if let Ok(cache) = VALIDATION_CACHE.lock()
            && let Some(cached) = cache.get(&cache_key)
        {
            return cached.clone();
        }

        let result = Self::validate_mame_executable_at(&resolved);
        if let Ok(mut cache) = VALIDATION_CACHE.lock() {
            cache.insert(cache_key, result.clone());
        }
        result
    }

    fn validate_mame_executable_at(path: &str) -> Result<(String, usize), String> {
        if !Path::new(path).exists() {
            return Err("File not found".to_string());
        }

        let output = Command::new(path)
            .arg("-version")
            .output()
            .map_err(|e| format!("Cannot run: {}", e))?;

        if output.status.success() {
            let version_output = String::from_utf8_lossy(&output.stdout);
            let version_line = version_output
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Unknown version");

            let version = version_line.trim().to_string();

            // Estimate game count based on version
            let game_count = if crate::mame::rmame::is_rmame(path) {
                crate::mame::rmame::count_games(path).unwrap_or(0)
            } else if version.contains("0.27") || version.contains("0.28") {
                48000
            } else if version.contains("0.26") {
                45000
            } else if version.contains("0.25") {
                42000
            } else {
                40000
            };

            Ok((version, game_count))
        } else {
            let error = String::from_utf8_lossy(&output.stderr);
            Err(format!(
                "Failed: {}",
                error.lines().next().unwrap_or("Unknown error")
            ))
        }
    }

    /// Show dialog for selecting from multiple found MAME executables (compat wrapper)
    pub fn show_selection_dialog(
        ctx: &egui::Context,
        found_mames: &[FoundMame],
        config: &mut AppConfig,
        open: &mut bool,
    ) -> bool {
        Self::show_selection_dialog_action(ctx, found_mames, config, open)
            == MameSelectionAction::Selected
    }

    /// Show dialog for selecting from multiple found MAME executables, distinguishing `X` close from `Browse Manually...`
    pub fn show_selection_dialog_action(
        ctx: &egui::Context,
        found_mames: &[FoundMame],
        config: &mut AppConfig,
        open: &mut bool,
    ) -> MameSelectionAction {
        let mut selected_idx = ctx.data_mut(|d| {
            d.get_temp::<Option<usize>>(egui::Id::new("selected_mame_idx"))
                .unwrap_or(Some(0))
        });

        let mut action = MameSelectionAction::Pending;
        let mut should_close = false;

        egui::Window::new("MAME Executable Found")
            .default_size([600.0, 400.0])
            .open(open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading("🎮 MAME Executables Detected");
                ui.separator();

                if found_mames.len() == 1 {
                    ui.label("Found 1 MAME executable:");
                } else {
                    ui.label(format!(
                        "Found {} MAME executables. Please select one:",
                        found_mames.len()
                    ));
                }

                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .max_height(250.0)
                    .show(ui, |ui| {
                        for (idx, mame) in found_mames.iter().enumerate() {
                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    let is_selected = selected_idx == Some(idx);
                                    if ui.radio(is_selected, "").clicked() {
                                        selected_idx = Some(idx);
                                        ctx.data_mut(|d| {
                                            d.insert_temp(
                                                egui::Id::new("selected_mame_idx"),
                                                selected_idx,
                                            )
                                        });
                                    }

                                    ui.vertical(|ui| {
                                        ui.label(egui::RichText::new(&mame.path).strong());
                                        ui.label(&mame.version);
                                        ui.label(format!(
                                            "Approximately {} games",
                                            mame.game_count
                                        ));
                                    });
                                });
                            });
                            ui.add_space(5.0);
                        }
                    });

                ui.add_space(10.0);
                ui.separator();

                ui.horizontal(|ui| {
                    if ui.button("Use Selected").clicked()
                        && let Some(idx) = selected_idx
                        && let Some(selected_mame) = found_mames.get(idx)
                    {
                        config.mame_executables.push(MameExecutable {
                            name: format!(
                                "MAME {}",
                                if found_mames.len() > 1 {
                                    format!("#{}", idx + 1)
                                } else {
                                    "".to_string()
                                }
                            )
                            .trim()
                            .to_string(),
                            path: selected_mame.path.clone(),
                            version: selected_mame.version.clone(),
                            total_games: selected_mame.game_count,
                            working_games: (selected_mame.game_count as f32 * 0.8) as usize,
                        });
                        config.selected_mame_index =
                            config.mame_executables.len().saturating_sub(1);
                        action = MameSelectionAction::Selected;
                        should_close = true;
                    }

                    if ui.button("Browse Manually...").clicked() {
                        should_close = true;
                        action = MameSelectionAction::BrowseManually;
                    }

                    if found_mames.len() > 1 && ui.button("Add All").clicked() {
                        let first_added_idx = config.mame_executables.len();
                        for (idx, mame) in found_mames.iter().enumerate() {
                            config.mame_executables.push(MameExecutable {
                                name: format!("MAME #{}", idx + 1),
                                path: mame.path.clone(),
                                version: mame.version.clone(),
                                total_games: mame.game_count,
                                working_games: (mame.game_count as f32 * 0.8) as usize,
                            });
                        }
                        config.selected_mame_index = (first_added_idx + selected_idx.unwrap_or(0))
                            .min(config.mame_executables.len().saturating_sub(1));
                        action = MameSelectionAction::Selected;
                        should_close = true;
                    }
                });
            });

        if should_close {
            *open = false;
        } else if !*open && action == MameSelectionAction::Pending {
            action = MameSelectionAction::Closed;
        }

        action
    }

    /// Show dialog for manual MAME selection when none found
    pub fn show_manual_selection_dialog(
        ctx: &egui::Context,
        config: &mut AppConfig,
        open: &mut bool,
    ) -> bool {
        let mut made_selection = false;
        let mut path_buffer = ctx.data_mut(|d| {
            d.get_temp::<String>(egui::Id::new("manual_mame_path"))
                .unwrap_or_default()
        });
        let mut should_close = false;

        egui::Window::new("MAME Executable Not Found")
            .default_size([500.0, 300.0])
            .open(open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading("🔍 MAME Executable Not Found");
                ui.separator();

                ui.label("No MAME executable was found in the standard locations.");
                ui.label("Please manually select your MAME executable:");

                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label("Path:");
                    let path_exists = Path::new(&path_buffer).exists();
                    let is_empty = path_buffer.is_empty();
                    ui.add(
                        egui::TextEdit::singleline(&mut path_buffer)
                            .desired_width(300.0)
                            .text_color(if path_exists || is_empty {
                                ui.style().visuals.text_color()
                            } else {
                                egui::Color32::RED
                            }),
                    );

                    if ui.button("Browse...").clicked() {
                        let mut dialog = rfd::FileDialog::new().set_title("Select MAME Executable");

                        if cfg!(any(
                            target_os = "linux",
                            target_os = "freebsd",
                            target_os = "dragonfly",
                            target_os = "netbsd",
                            target_os = "openbsd"
                        )) {
                            dialog = dialog.set_directory(Self::unix_browse_directory());
                        }

                        if let Some(path) = dialog.pick_file() {
                            path_buffer =
                                Self::resolve_executable_path(&path.display().to_string());
                        }
                    }
                });

                if !path_buffer.is_empty() && Path::new(&path_buffer).exists() {
                    ui.add_space(10.0);
                    match Self::validate_mame_executable(&path_buffer) {
                        Ok((version, game_count)) => {
                            ui.colored_label(
                                egui::Color32::GREEN,
                                format!("✓ Valid MAME: {}", version),
                            );
                            ui.label(format!("Games: {} (estimated)", game_count));
                        }
                        Err(err) => {
                            ui.colored_label(egui::Color32::RED, format!("✗ {}", err));
                        }
                    }
                }

                ui.add_space(20.0);
                ui.label("Common MAME locations:");
                ui.label("• /usr/games/mame  (Debian/Ubuntu)");
                ui.label("• /usr/bin/mame");
                ui.label("• /usr/local/bin/mame  (BSD/source installs)");
                ui.label("• /snap/bin/mame");

                ui.add_space(10.0);
                ui.separator();

                ui.horizontal(|ui| {
                    ui.add_enabled_ui(
                        !path_buffer.is_empty() && Path::new(&path_buffer).exists(),
                        |ui| {
                            if ui.button("OK").clicked()
                                && let Ok((version, game_count)) =
                                    Self::validate_mame_executable(&path_buffer)
                            {
                                config.mame_executables.push(MameExecutable {
                                    name: "MAME".to_string(),
                                    path: path_buffer.clone(),
                                    version,
                                    total_games: game_count,
                                    working_games: (game_count as f32 * 0.8) as usize,
                                });
                                config.selected_mame_index =
                                    config.mame_executables.len().saturating_sub(1);
                                made_selection = true;
                                should_close = true;
                            }
                        },
                    );

                    if ui.button("Skip").clicked() {
                        should_close = true;
                    }
                });
            });

        if should_close {
            *open = false;
        }

        if *open {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("manual_mame_path"), path_buffer));
        } else {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("manual_mame_path"), String::new()));
        }

        made_selection
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn emulators_are_known_by_name() {
        for name in [
            "mame",
            "mame64",
            "mame0289",
            "sdlmame",
            "rmame",
            "rmame-0.2",
        ] {
            assert!(MameFinderDialog::is_emulator_name(name), "{name}");
        }
        for name in ["mameui", "mame-tools", "rmamer", "game"] {
            assert!(!MameFinderDialog::is_emulator_name(name), "{name}");
        }
    }

    fn write_mock_mame_script(dir: &Path, count_file: &Path, version_str: &str) -> PathBuf {
        let script = dir.join("mock_mame.sh");
        let tmp_script = dir.join("mock_mame.sh.tmp");
        let body = format!(
            "#!/bin/sh\necho x >> \"{}\"\necho \"{}\"\n",
            count_file.display(),
            version_str
        );
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("cat > \"$1\" && chmod 755 \"$1\" && mv -f \"$1\" \"$2\"")
            .arg("sh")
            .arg(&tmp_script)
            .arg(&script)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("spawn atomic mock writer");
        child
            .stdin
            .take()
            .expect("mock writer stdin")
            .write_all(body.as_bytes())
            .expect("write mock script");
        assert!(child.wait().expect("wait mock writer").success());
        script
    }

    fn invocation_count(count_file: &Path) -> usize {
        std::fs::read_to_string(count_file)
            .map(|s| s.lines().count())
            .unwrap_or(0)
    }

    #[test]
    fn manual_mame_dialog_persists_path_buffer_and_caches_validation_by_path_mtime() {
        MameFinderDialog::clear_validation_cache();
        let dir = TempDir::new().unwrap();
        let count_file = dir.path().join("invocations.log");
        let script = write_mock_mame_script(dir.path(), &count_file, "0.289 (mame0289)");
        let script_str = script.to_string_lossy().to_string();

        let ctx = egui::Context::default();
        let mut config = AppConfig::default();
        let mut open = true;

        // Seed manual_mame_path as if typed by user on frame 1
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("manual_mame_path"), script_str.clone()));

        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1024.0, 768.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                MameFinderDialog::show_manual_selection_dialog(ctx, &mut config, &mut open);
            });
        }

        // Persisted across frames
        let persisted = ctx.data_mut(|d| {
            d.get_temp::<String>(egui::Id::new("manual_mame_path"))
                .unwrap_or_default()
        });
        assert_eq!(persisted, script_str);

        // Executed at most ONCE across 3 frames because (path, len, mtime) is cached
        assert_eq!(invocation_count(&count_file), 1);

        // Modifying the binary (size/content changes) invalidates the cache and re-runs once
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_mock_mame_script(dir.path(), &count_file, "0.290 (mame0290-updated)");
        let (ver, _) = MameFinderDialog::validate_mame_executable(&script_str).unwrap();
        assert!(ver.contains("0.290"));
        assert_eq!(invocation_count(&count_file), 2);
    }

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
        // egui::Window draws the title bar close icon near the top-right of the window frame rect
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

    #[test]
    fn mame_finder_sets_selected_index_to_last_and_x_close_does_not_open_manual_mame() {
        MameFinderDialog::clear_validation_cache();
        let mut config = AppConfig::default();
        config.mame_executables.push(MameExecutable {
            name: "Existing MAME".to_string(),
            path: "/old/mame".to_string(),
            version: "0.250".to_string(),
            total_games: 40000,
            working_games: 32000,
        });
        config.selected_mame_index = 0;

        let found = vec![FoundMame {
            path: "/new/mame".to_string(),
            version: "0.289".to_string(),
            game_count: 48000,
        }];

        // Simulate clicking "Use Selected" and verify selected_mame_index = len - 1
        let ctx = egui::Context::default();
        let mut open = true;
        let mut out_sel = egui::FullOutput::default();
        for _ in 0..2 {
            out_sel = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let act = MameFinderDialog::show_selection_dialog_action(
                        ctx,
                        &found,
                        &mut config,
                        &mut open,
                    );
                    assert_eq!(act, MameSelectionAction::Pending);
                },
            );
        }
        let use_selected_pos =
            find_text_center(&out_sel, "Use Selected").expect("Use Selected button rendered");
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1024.0, 768.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(use_selected_pos),
                    egui::Event::PointerButton {
                        pos: use_selected_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: use_selected_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let act = MameFinderDialog::show_selection_dialog_action(
                    ctx,
                    &found,
                    &mut config,
                    &mut open,
                );
                assert_eq!(act, MameSelectionAction::Selected);
                assert!(!open);
            },
        );
        assert_eq!(config.mame_executables.len(), 2);
        assert_eq!(config.selected_mame_index, 1);
        assert_eq!(config.mame_executables[1].path, "/new/mame");

        // Test X close behavior: clicking the close button on Window sets *open = false
        // without clicking Browse Manually, so action must be MameSelectionAction::Closed.
        let ctx_x = egui::Context::default();
        let mut open_x = true;
        let mut first_out = egui::FullOutput::default();
        for _ in 0..2 {
            first_out = ctx_x.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let act = MameFinderDialog::show_selection_dialog_action(
                        ctx,
                        &found,
                        &mut config,
                        &mut open_x,
                    );
                    assert_eq!(act, MameSelectionAction::Pending);
                },
            );
        }
        let click_pos = find_window_close_center(&first_out).expect("Window rect rendered");
        let _ = ctx_x.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1024.0, 768.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let act = MameFinderDialog::show_selection_dialog_action(
                    ctx,
                    &found,
                    &mut config,
                    &mut open_x,
                );
                assert_eq!(act, MameSelectionAction::Closed);
                assert!(!open_x);
            },
        );

        // Verify selected_mame_index points to newly added entry (len - 1) on manual OK
        let dir = TempDir::new().unwrap();
        let count_file = dir.path().join("ok_invocations.log");
        let script = write_mock_mame_script(dir.path(), &count_file, "0.289");
        let script_str = script.to_string_lossy().to_string();
        let ctx_ok = egui::Context::default();
        ctx_ok.data_mut(|d| d.insert_temp(egui::Id::new("manual_mame_path"), script_str.clone()));
        let mut open_ok = true;
        let mut out_ok = egui::FullOutput::default();
        for _ in 0..2 {
            out_ok = ctx_ok.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1024.0, 768.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    MameFinderDialog::show_manual_selection_dialog(ctx, &mut config, &mut open_ok);
                },
            );
        }
        let click_ok = find_text_center(&out_ok, "OK").expect("OK button label rendered");
        let _ = ctx_ok.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1024.0, 768.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(click_ok),
                    egui::Event::PointerButton {
                        pos: click_ok,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: click_ok,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let selected =
                    MameFinderDialog::show_manual_selection_dialog(ctx, &mut config, &mut open_ok);
                assert!(selected);
            },
        );
        assert_eq!(config.mame_executables.len(), 3);
        assert_eq!(config.selected_mame_index, 2);
        assert_eq!(config.mame_executables[2].path, script_str);
    }
}
