use crate::models::AppConfig;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::Instant;

/// Notification sent when a watched MAME game session exits
#[derive(Debug, Clone)]
pub struct GameSessionEnded {
    pub rom_name: String,
    pub play_time_secs: u64,
    pub exit_code: Option<i32>,
    pub stderr_output: String,
}

/// The ROM folders for a launch. Software-list ROM sets are found through
/// rompath too.
pub(crate) fn rom_folders(config: &AppConfig) -> String {
    let folders = config
        .rom_paths
        .iter()
        .chain(config.extra_rom_dirs.iter())
        .chain(config.software_rom_paths.iter());
    let folders: Vec<_> = folders.map(|p| p.to_string_lossy()).collect();
    folders.join(";")
}

fn build_launch_command(
    rom_name: &str,
    software_name: Option<&str>,
    config: &AppConfig,
) -> Result<Command, String> {
    let mame_idx = config
        .game_preferred_mame
        .get(rom_name)
        .copied()
        .filter(|&idx| idx < config.mame_executables.len())
        .unwrap_or(config.selected_mame_index);

    let mame = config
        .mame_executables
        .get(mame_idx)
        .filter(|exe| !exe.path.trim().is_empty())
        .ok_or_else(|| "No MAME executable configured".to_string())?;

    let mut cmd = Command::new(&mame.path);

    let rom_paths = rom_folders(config);
    if super::rmame::is_rmame(&mame.path) {
        let cmd = super::rmame::launch_command(&mame.path, rom_name, &rom_paths, config);
        return Ok(cmd);
    }
    if !rom_paths.is_empty() {
        cmd.arg("-rompath").arg(&rom_paths);
    }

    // Add MAME internal directories
    if let Some(cfg_path) = &config.cfg_path {
        cmd.arg("-cfg_directory")
            .arg(cfg_path.to_string_lossy().to_string());
    }

    if let Some(nvram_path) = &config.nvram_path {
        cmd.arg("-nvram_directory")
            .arg(nvram_path.to_string_lossy().to_string());
    }

    if let Some(input_path) = &config.input_path {
        cmd.arg("-input_directory")
            .arg(input_path.to_string_lossy().to_string());
    }

    if let Some(state_path) = &config.state_path {
        cmd.arg("-state_directory")
            .arg(state_path.to_string_lossy().to_string());
    }

    if let Some(diff_path) = &config.diff_path {
        cmd.arg("-diff_directory")
            .arg(diff_path.to_string_lossy().to_string());
    }

    if let Some(comment_path) = &config.comment_path {
        cmd.arg("-comment_directory")
            .arg(comment_path.to_string_lossy().to_string());
    }

    // Apply game properties or honor MAME's own default configuration
    if config.preferences.use_mame_defaults {
        cmd.arg("-readconfig");
        if let Some(props) = config.game_properties.get(rom_name) {
            let mut game_properties = props.clone();
            game_properties.migrate_legacy_fields();
            cmd.args(game_properties.to_mame_args());
        }
    } else {
        let mut game_properties = config
            .game_properties
            .get(rom_name)
            .cloned()
            .unwrap_or_else(|| config.default_game_properties.clone());
        game_properties.migrate_legacy_fields();

        // Apply game properties via unified CLI builder (includes custom_args)
        cmd.args(game_properties.to_mame_args());
    }

    let language = config.preferences.language.trim();
    if !language.is_empty() && !language.eq_ignore_ascii_case("English") {
        cmd.arg("-language").arg(language);
    }

    // BGFX root directory
    if let Some(bgfx_path) = &config.bgfx_path {
        let effective_bgfx = if bgfx_path.file_name().and_then(|n| n.to_str()) == Some("chains")
            && !bgfx_path.join("chains").exists()
        {
            bgfx_path.parent().unwrap_or(bgfx_path.as_path())
        } else {
            bgfx_path.as_path()
        };
        cmd.arg("-bgfx_path")
            .arg(effective_bgfx.to_string_lossy().to_string());
    }

    // Cheats support
    if let Some(cheats_path) = &config.cheats_path
        && cheats_path.exists()
    {
        cmd.arg("-cheat");
        cmd.arg("-cheatpath")
            .arg(cheats_path.to_string_lossy().to_string());
    }

    // Artwork paths
    if let Some(artwork_path) = &config.artwork_path {
        if artwork_path.exists() {
            cmd.arg("-artpath")
                .arg(artwork_path.to_string_lossy().to_string());
        }
    } else if let Some(mame_dir) = Path::new(&mame.path).parent() {
        let artwork_path = mame_dir.join("artwork");
        if artwork_path.exists() {
            cmd.arg("-artpath")
                .arg(artwork_path.to_string_lossy().to_string());
        }
    }

    // Sample paths
    if !config.sample_paths.is_empty() {
        let sample_paths = config
            .sample_paths
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join(";");
        cmd.arg("-samplepath").arg(&sample_paths);
    }

    // Additional MAME Search Paths
    if let Some(ctrlr_path) = &config.ctrlr_path
        && ctrlr_path.exists()
    {
        cmd.arg("-ctrlrpath")
            .arg(ctrlr_path.to_string_lossy().to_string());
    }

    if let Some(crosshair_path) = &config.crosshair_path
        && crosshair_path.exists()
    {
        cmd.arg("-crosshairpath")
            .arg(crosshair_path.to_string_lossy().to_string());
    }

    if let Some(font_path) = &config.font_path
        && font_path.exists()
    {
        cmd.arg("-fontpath")
            .arg(font_path.to_string_lossy().to_string());
    }

    if let Some(plugins_path) = &config.plugins_path
        && plugins_path.exists()
    {
        cmd.arg("-pluginspath")
            .arg(plugins_path.to_string_lossy().to_string());
    }

    if let Some(language_path) = &config.language_path
        && language_path.exists()
    {
        cmd.arg("-languagepath")
            .arg(language_path.to_string_lossy().to_string());
    }

    if let Some(sw_path) = &config.sw_path
        && sw_path.exists()
    {
        cmd.arg("-swpath")
            .arg(sw_path.to_string_lossy().to_string());
    }

    if let Some(hash_path) = &config.hash_path
        && hash_path.exists()
    {
        cmd.arg("-hashpath")
            .arg(hash_path.to_string_lossy().to_string());
    }

    if let Some(ini_path) = &config.ini_path
        && ini_path.exists()
    {
        cmd.arg("-inipath")
            .arg(ini_path.to_string_lossy().to_string());
    }

    if let Some(home_path) = &config.home_path
        && home_path.exists()
    {
        cmd.arg("-homepath")
            .arg(home_path.to_string_lossy().to_string());
    }

    // Positional ROM name and optional software-list item
    cmd.arg(rom_name);
    if let Some(sw) = software_name {
        let trimmed = sw.trim();
        if !trimmed.is_empty() {
            cmd.arg(trimmed);
        }
    }

    Ok(cmd)
}

pub fn launch_game(
    rom_name: &str,
    config: &AppConfig,
) -> Result<Child, Box<dyn std::error::Error>> {
    launch_game_with_software(rom_name, None, config)
}

pub fn launch_game_with_software(
    rom_name: &str,
    software_name: Option<&str>,
    config: &AppConfig,
) -> Result<Child, Box<dyn std::error::Error>> {
    let mut cmd =
        build_launch_command(rom_name, software_name, config).map_err(std::io::Error::other)?;
    Ok(cmd.spawn()?)
}

/// Launch MAME in a background-watched session that reaps the child process,
/// measures exact wall-clock play duration, captures stderr, and reports via `tx`.
pub fn launch_game_watched(
    rom_name: &str,
    software_name: Option<&str>,
    config: &AppConfig,
    tx: Sender<GameSessionEnded>,
) -> Result<(), String> {
    launch_game_watched_with_repaint(rom_name, software_name, config, tx, None)
}

/// Variant of [`launch_game_watched`] that optionally wakes an [`eframe::egui::Context`]
/// when the background MAME process exits.
pub fn launch_game_watched_with_repaint(
    rom_name: &str,
    software_name: Option<&str>,
    config: &AppConfig,
    tx: Sender<GameSessionEnded>,
    repaint_ctx: Option<eframe::egui::Context>,
) -> Result<(), String> {
    let mut cmd = build_launch_command(rom_name, software_name, config)?;
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let started = Instant::now();
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn MAME for '{rom_name}': {e}"))?;
    let rom_name_owned = rom_name.to_string();

    std::thread::spawn(move || {
        let (exit_code, stderr_output) = match child.wait_with_output() {
            Ok(output) => (
                output.status.code(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ),
            Err(err) => (None, format!("Failed to wait for MAME process: {err}")),
        };
        let play_time_secs = started.elapsed().as_secs();
        let _ = tx.send(GameSessionEnded {
            rom_name: rom_name_owned,
            play_time_secs,
            exit_code,
            stderr_output,
        });
        if let Some(ctx) = repaint_ctx {
            ctx.request_repaint();
        }
    });

    Ok(())
}

// Helper function to verify MAME installation supports plugins
pub fn verify_plugin_support(mame_path: &str) -> Result<PluginSupport, String> {
    if super::rmame::is_rmame(mame_path) {
        return Ok(PluginSupport::default());
    }
    match Command::new(mame_path).arg("-showconfig").output() {
        Ok(output) => {
            let config_output = String::from_utf8_lossy(&output.stdout);
            let mut support = PluginSupport::default();

            if config_output
                .lines()
                .any(|line| line.trim().starts_with("plugins") && line.trim().ends_with("1"))
            {
                support.has_plugin_support = true;

                let home_dir = std::env::var("HOME").unwrap_or_default();
                let plugin_ini_path = format!("{}/.mame/plugin.ini", home_dir);

                if let Ok(plugin_ini) = std::fs::read_to_string(&plugin_ini_path) {
                    if plugin_ini.contains("hiscore") {
                        support.hiscore_available = true;
                        support.available_plugins.push("hiscore".to_string());
                    }

                    if plugin_ini.contains("cheat") {
                        support.cheat_available = true;
                        support.available_plugins.push("cheat".to_string());
                    }

                    if plugin_ini.contains("autofire") {
                        support.autofire_available = true;
                        support.available_plugins.push("autofire".to_string());
                    }
                }
            }

            Ok(support)
        }
        Err(e) => Err(format!("Failed to check plugin support: {}", e)),
    }
}

#[derive(Default, Debug)]
pub struct PluginSupport {
    pub has_plugin_support: bool,
    pub hiscore_available: bool,
    pub cheat_available: bool,
    pub autofire_available: bool,
    pub available_plugins: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GameProperties, MameExecutable, VideoMode};
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;
    use tempfile::TempDir;

    fn make_config_with_mame(paths: &[&str]) -> AppConfig {
        let mut cfg = AppConfig::default();
        cfg.mame_executables = paths
            .iter()
            .enumerate()
            .map(|(i, p)| MameExecutable {
                name: format!("MAME {i}"),
                path: (*p).to_string(),
                version: "0.289".to_string(),
                ..Default::default()
            })
            .collect();
        cfg.selected_mame_index = 0;
        cfg
    }

    #[test]
    fn resolves_preferred_mame_bgfx_path_and_software_arg() {
        let dir = TempDir::new().unwrap();
        let bgfx_chains = dir.path().join("bgfx").join("chains");
        fs::create_dir_all(&bgfx_chains).unwrap();

        let mut cfg = make_config_with_mame(&["/bin/mame0", "/bin/mame1"]);
        cfg.game_preferred_mame.insert("a2600".to_string(), 1);
        cfg.game_preferred_mame.insert("badidx".to_string(), 99);
        cfg.bgfx_path = Some(bgfx_chains);

        let mut props = GameProperties::default();
        props.display.video_mode = VideoMode::BGFX;
        props.advanced.bgfx_settings.screen_chains = "xbr/xbr-lv2".to_string();
        cfg.game_properties.insert("a2600".to_string(), props);

        let cmd = build_launch_command("a2600", Some("combat"), &cfg).unwrap();
        assert_eq!(cmd.get_program(), "/bin/mame1");
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();

        let bgfx_pos = args.iter().position(|a| a == "-bgfx_path").unwrap();
        assert_eq!(
            args[bgfx_pos + 1],
            dir.path().join("bgfx").to_string_lossy()
        );
        assert!(args.windows(2).any(|w| w == ["-video", "bgfx"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-bgfx_screen_chains", "xbr/xbr-lv2"])
        );
        let len = args.len();
        assert_eq!(&args[len - 2..], &["a2600", "combat"]);

        // Out-of-bounds preferred index falls back cleanly to selected_mame_index
        let fallback_cmd = build_launch_command("badidx", None, &cfg).unwrap();
        assert_eq!(fallback_cmd.get_program(), "/bin/mame0");
        let fallback_args: Vec<String> = fallback_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(fallback_args.last().map(String::as_str), Some("badidx"));
    }

    #[test]
    fn launch_game_watched_captures_exit_stderr_and_duration() {
        let dir = TempDir::new().unwrap();
        let script_path = dir.path().join("mock_mame.sh");
        let tmp_path = dir.path().join("mock_mame.sh.tmp");

        // Write via a child `/bin/sh` process into `.tmp` + `mv -f` so the Rust
        // test process never holds an O_WRONLY fd on the script (preventing
        // ETXTBSY when sibling test threads fork() concurrently).
        let mut writer = Command::new("/bin/sh")
            .arg("-c")
            .arg("cat > \"$1\" && chmod 755 \"$1\" && mv -f \"$1\" \"$2\"")
            .arg("sh")
            .arg(&tmp_path)
            .arg(&script_path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writer
            .stdin
            .take()
            .unwrap()
            .write_all(b"#!/bin/sh\necho 'rom missing: pacman.6e' >&2\nsleep 1\nexit 2\n")
            .unwrap();
        assert!(writer.wait().unwrap().success());

        let cfg = make_config_with_mame(&[script_path.to_str().unwrap()]);
        let (tx, rx) = mpsc::channel();

        launch_game_watched("pacman", None, &cfg, tx.clone()).unwrap();
        launch_game_watched("puckman", Some("cart1"), &cfg, tx).unwrap();

        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let sessions = [first, second];

        assert!(sessions.iter().any(|s| s.rom_name == "pacman"));
        assert!(sessions.iter().any(|s| s.rom_name == "puckman"));
        for s in &sessions {
            assert_eq!(s.exit_code, Some(2));
            assert!(s.stderr_output.contains("rom missing: pacman.6e"));
            assert!(s.play_time_secs >= 1);
        }
    }

    #[test]
    fn real_mame_validates_bgfx_and_pacman_if_installed() {
        let mame_path = PathBuf::from("/usr/bin/mame");
        let bgfx_path = PathBuf::from("/usr/share/mame/bgfx");
        if !mame_path.is_file() || !bgfx_path.is_dir() {
            return;
        }

        let mut cfg = make_config_with_mame(&["/usr/bin/mame"]);
        cfg.bgfx_path = Some(bgfx_path);
        let mut props = GameProperties::default();
        props.display.video_mode = VideoMode::BGFX;
        props.advanced.bgfx_settings.screen_chains = "xbr/xbr-lv2".to_string();
        cfg.game_properties.insert("pacman".to_string(), props);

        let cmd = build_launch_command("pacman", None, &cfg).unwrap();
        let mut check_cmd = Command::new(cmd.get_program());
        check_cmd.arg("-validate");
        check_cmd.args(cmd.get_args());
        let output = check_cmd.output().unwrap();
        assert!(
            output.status.success(),
            "mame -validate failed: stdout={}, stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn language_and_use_mame_defaults_are_wired_cleanly() {
        let mut cfg = make_config_with_mame(&["/bin/mame"]);
        cfg.default_game_properties.display.video_mode = VideoMode::BGFX;
        cfg.preferences.language = "Japanese".to_string();
        cfg.preferences.use_mame_defaults = true;

        let cmd = build_launch_command("pacman", None, &cfg).unwrap();
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();

        assert!(args.iter().any(|a| a == "-readconfig"));
        assert!(args.windows(2).any(|w| w == ["-language", "Japanese"]));
        // Default properties are skipped when use_mame_defaults=true and no per-game entry exists.
        assert!(!args.windows(2).any(|w| w == ["-video", "bgfx"]));

        // Explicit per-game overrides still apply when configured.
        let mut per_game = GameProperties::default();
        per_game.display.video_mode = VideoMode::OpenGL;
        cfg.game_properties.insert("pacman".to_string(), per_game);
        let override_cmd = build_launch_command("pacman", None, &cfg).unwrap();
        let override_args: Vec<String> = override_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(override_args.windows(2).any(|w| w == ["-video", "opengl"]));
    }
}
