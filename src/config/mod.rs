use crate::models::AppConfig;
use crate::models::MameExecutable;
use crate::models::UiShellMode;
use anyhow::Result;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn load_config() -> Result<AppConfig> {
    let config_dir = dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!("Failed to get config directory"))?
        .join("mameuix");

    let config_file = config_dir.join("config.toml");
    load_config_from_path(&config_file)
}

pub fn load_config_from_path(config_file: &Path) -> Result<AppConfig> {
    if config_file.exists() {
        let contents = std::fs::read_to_string(config_file)?;
        let mut config = match toml::from_str::<AppConfig>(&contents) {
            Ok(cfg) => cfg,
            Err(e) => {
                log::warn!("config.toml parse failed ({e}). Salvaging paths and MAME settings...");
                salvage_config(&contents)
            }
        };

        config.migrate_legacy_fields();

        // Migrate legacy v0.1.5 `use_dock_layout` ONLY when `[preferences]` exists,
        // `ui_shell` is absent, and `use_dock_layout` is explicitly present.
        if let Ok(table) = toml::from_str::<toml::Table>(&contents)
            && let Some(prefs) = table.get("preferences").and_then(|v| v.as_table())
            && prefs.get("ui_shell").is_none()
            && let Some(use_dock) = prefs.get("use_dock_layout").and_then(|v| v.as_bool())
        {
            config.preferences.ui_shell = if use_dock {
                UiShellMode::LegacyDock
            } else {
                UiShellMode::LegacyClassic
            };
        }

        config.preferences.sync_legacy_layout_flag();

        Ok(config)
    } else {
        Ok(AppConfig::default())
    }
}

/// Recover critical settings when the full config file is corrupted.
fn salvage_config(contents: &str) -> AppConfig {
    let mut config = AppConfig::default();

    // The header (before nested tables) is usually still valid after dedupe damage.
    let header_end = contents
        .find("\n[filter_settings]")
        .or_else(|| contents.find("\n[game_stats"))
        .or_else(|| contents.find("\n[default_game_properties"))
        .unwrap_or(contents.len());
    let header = &contents[..header_end];

    if let Ok(table) = toml::from_str::<toml::Table>(header) {
        if let Some(idx) = table
            .get("selected_mame_index")
            .and_then(|v| v.as_integer())
        {
            config.selected_mame_index = usize::try_from(idx).unwrap_or(0);
        }
        if let Ok(paths) = table
            .get("rom_paths")
            .cloned()
            .unwrap_or(toml::Value::Array(vec![]))
            .try_into::<Vec<PathBuf>>()
        {
            config.rom_paths = paths;
        }
        if let Ok(legacy_dirs) = table
            .get("rom_dirs")
            .cloned()
            .unwrap_or(toml::Value::Array(vec![]))
            .try_into::<Vec<PathBuf>>()
        {
            for dir in legacy_dirs {
                if !config.rom_paths.contains(&dir) {
                    config.rom_paths.push(dir);
                }
            }
        }
        for key in [
            "artwork_path",
            "snap_path",
            "cabinet_path",
            "title_path",
            "flyer_path",
            "marquee_path",
            "pcb_path",
            "icons_path",
            "sw_path",
            "history_path",
            "catver_ini_path",
            "mameinfo_dat_path",
            "gameinit_dat_path",
            "command_dat_path",
        ] {
            if let Some(val) = table.get(key).and_then(|v| v.as_str()) {
                let path: PathBuf = val.into();
                match key {
                    "artwork_path" => config.artwork_path = Some(path),
                    "snap_path" => config.snap_path = Some(path),
                    "cabinet_path" => config.cabinet_path = Some(path),
                    "title_path" => config.title_path = Some(path),
                    "flyer_path" => config.flyer_path = Some(path),
                    "marquee_path" => config.marquee_path = Some(path),
                    "pcb_path" => config.pcb_path = Some(path),
                    "icons_path" => config.icons_path = Some(path),
                    "sw_path" => config.sw_path = Some(path),
                    "history_path" => config.history_path = Some(path),
                    "catver_ini_path" => config.catver_ini_path = Some(path),
                    "mameinfo_dat_path" => config.mameinfo_dat_path = Some(path),
                    "gameinit_dat_path" => config.gameinit_dat_path = Some(path),
                    "command_dat_path" => config.command_dat_path = Some(path),
                    _ => {}
                }
            }
        }
        if let Ok(execs) = table
            .get("mame_executables")
            .cloned()
            .unwrap_or(toml::Value::Array(vec![]))
            .try_into::<Vec<MameExecutable>>()
        {
            config.mame_executables = execs;
        }
    }

    if contents.contains("ui_shell = \"RedesignPreview\"") {
        config.preferences.ui_shell = UiShellMode::RedesignPreview;
    } else if contents.contains("ui_shell = \"LegacyClassic\"") {
        config.preferences.ui_shell = UiShellMode::LegacyClassic;
    } else if contents.contains("ui_shell = \"LegacyDock\"") {
        config.preferences.ui_shell = UiShellMode::LegacyDock;
    } else if contents.contains("use_dock_layout = true") {
        config.preferences.ui_shell = UiShellMode::LegacyDock;
    } else if contents.contains("use_dock_layout = false") {
        config.preferences.ui_shell = UiShellMode::LegacyClassic;
    }

    config
}

pub fn save_config(config: &AppConfig) -> Result<()> {
    let config_dir = dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!("Failed to get config directory"))?
        .join("mameuix");

    let config_file = config_dir.join("config.toml");
    save_config_to_path(config, &config_file)
}

pub fn save_config_to_path(config: &AppConfig, config_file: &Path) -> Result<()> {
    if let Some(parent) = config_file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let contents = toml::to_string_pretty(config)?;
    let tmp_path = config_file.with_extension("toml.tmp");
    {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp_path, config_file)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Theme, UiShellMode};
    use tempfile::TempDir;

    #[test]
    fn missing_and_minimal_configs_default_to_redesign_preview() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("does_not_exist.toml");
        let cfg = load_config_from_path(&missing).unwrap();
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::RedesignPreview);
        assert!(!cfg.preferences.use_dock_layout);

        let minimal = dir.path().join("minimal.toml");
        std::fs::write(&minimal, "selected_mame_index = 0\n").unwrap();
        let cfg = load_config_from_path(&minimal).unwrap();
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::RedesignPreview);

        let partial_prefs = dir.path().join("partial_prefs.toml");
        std::fs::write(&partial_prefs, "[preferences]\nlanguage = \"English\"\n").unwrap();
        let cfg = load_config_from_path(&partial_prefs).unwrap();
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::RedesignPreview);
    }

    #[test]
    fn legacy_config_with_duplicate_and_unknown_keys_migrates_cleanly() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let legacy_toml = r#"
selected_mame_index = 0
rom_dirs = ["/roms/arcade", "/roms/legacy_only"]
rom_paths = ["/roms/arcade", "/roms/chd"]

[filter_settings]
search_text = ""
hide_romless_systems = true

[default_game_properties.display]
use_bilinear_filtering = false
update_main_window_during_pause = false

[default_game_properties.screen.frame_skipping]
automatic = true
draw_every_frame = 2

[default_game_properties.miscellaneous]
bilinear = true
update_pause = true
switch_resolutions_to_fit = true
switchres = false

[preferences]
use_dock_layout = false
"#;
        std::fs::write(&path, legacy_toml).unwrap();

        let cfg = load_config_from_path(&path).unwrap();
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::LegacyClassic);
        assert_eq!(
            cfg.rom_paths,
            vec![
                PathBuf::from("/roms/arcade"),
                PathBuf::from("/roms/chd"),
                PathBuf::from("/roms/legacy_only"),
            ]
        );
        assert!(cfg.default_game_properties.display.use_bilinear_filtering);
        assert!(
            cfg.default_game_properties
                .display
                .update_main_window_during_pause
        );
        assert!(cfg.default_game_properties.miscellaneous.switchres);
        assert!(cfg.default_game_properties.screen.auto_frameskip);

        // Also test explicit legacy dock migration
        let dock_path = dir.path().join("dock.toml");
        std::fs::write(&dock_path, "[preferences]\nuse_dock_layout = true\n").unwrap();
        let dock_cfg = load_config_from_path(&dock_path).unwrap();
        assert_eq!(dock_cfg.preferences.ui_shell, UiShellMode::LegacyDock);
    }

    #[test]
    fn atomic_save_round_trips_ui_state_and_leaves_no_tmp_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nested").join("config.toml");

        let mut cfg = AppConfig::default();
        cfg.theme = Theme::MidnightBlack;
        cfg.window_width = Some(1440.0);
        cfg.window_height = Some(900.0);
        cfg.window_maximized = true;
        cfg.dock_state_json = Some("{\"tabs\":[\"games\"]}".to_string());
        cfg.last_selected_game = Some("pacman".to_string());
        cfg.rom_paths.push(PathBuf::from("/roms/mame"));

        save_config_to_path(&cfg, &path).unwrap();

        assert!(path.exists());
        assert!(!path.with_extension("toml.tmp").exists());

        let saved_text = std::fs::read_to_string(&path).unwrap();
        assert!(!saved_text.contains("rom_dirs"));
        assert!(!saved_text.contains("bilinear ="));
        assert!(!saved_text.contains("update_pause ="));
        assert!(!saved_text.contains("switch_resolutions_to_fit ="));
        assert!(!saved_text.contains("frame_skipping"));

        let reloaded = load_config_from_path(&path).unwrap();
        assert_eq!(reloaded.theme, Theme::MidnightBlack);
        assert_eq!(reloaded.window_width, Some(1440.0));
        assert_eq!(reloaded.window_height, Some(900.0));
        assert!(reloaded.window_maximized);
        assert_eq!(
            reloaded.dock_state_json.as_deref(),
            Some("{\"tabs\":[\"games\"]}")
        );
        assert_eq!(reloaded.last_selected_game.as_deref(), Some("pacman"));
        assert_eq!(reloaded.rom_paths, vec![PathBuf::from("/roms/mame")]);
    }

    #[test]
    fn load_syncs_use_dock_layout_flag_from_ui_shell() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("dock_synced.toml");
        std::fs::write(
            &path,
            "[preferences]\nui_shell = \"LegacyDock\"\nuse_dock_layout = false\n",
        )
        .unwrap();

        let cfg = load_config_from_path(&path).unwrap();
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::LegacyDock);
        assert!(cfg.preferences.use_dock_layout);
    }
}
