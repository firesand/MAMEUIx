//! The bundled Rust emulator has its own commands and reports what it can do
//! as `rmame-catalog` lines. Everything that differs from MAME is here.
use crate::models::AppConfig;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// Recognised by file name, so no extra process starts before a game does.
pub fn is_rmame(path: impl AsRef<Path>) -> bool {
    path.as_ref()
        .file_stem()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name == "rmame" || name.starts_with("rmame-"))
}

/// `rmame games all --json`, read with [`rmame_catalog::read`].
pub const LIST_GAMES: [&str; 3] = ["games", "all", "--json"];

/// The number of sets a build describes, from the first line of its catalog.
pub fn count_games(path: &str) -> Option<usize> {
    let output = Command::new(path).args(LIST_GAMES).output().ok()?;
    let (header, _) = rmame_catalog::read(&output.stdout[..]).ok()?;
    Some(header.games)
}

/// Check one set, or all of them. Each output line is a [`rmame_catalog::Check`].
pub fn check_command(path: &str, rompath: Option<&OsStr>, set: Option<&str>) -> Command {
    let mut cmd = Command::new(path);
    cmd.arg("check").args(set).arg("--json");
    if let Some(folders) = rompath {
        cmd.arg("--roms").arg(folders);
    }
    cmd
}

/// Pass on the choices rmame has too. The rest keep its own settings.
pub fn launch_command(path: &str, set: &str, rompath: &str, config: &AppConfig) -> Command {
    let mut cmd = Command::new(path);
    cmd.arg(set);
    if !rompath.is_empty() {
        cmd.arg("--roms").arg(rompath);
    }
    if let Some(folder) = &config.state_path {
        cmd.arg("--saves").arg(folder);
    }
    let chosen = config.game_properties.get(set);
    let default = Some(&config.default_game_properties);
    let props = chosen.or(default.filter(|_| !config.preferences.use_mame_defaults));
    if let Some(p) = props {
        if !p.display.run_in_window {
            cmd.args(["--fullscreen", "yes"]);
        }
        let decibels = f32::from(p.sound.volume_attenuation);
        if decibels < 0.0 {
            let percent = 100.0 * 10f32.powf(decibels / 20.0);
            cmd.args(["--volume", &format!("{percent:.0}")]);
        }
        if p.sound.sound_mode == crate::models::SoundMode::None {
            cmd.arg("--mute");
        }
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(cmd: &Command) -> Vec<String> {
        cmd.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn only_the_rust_emulator_gets_its_own_commands() {
        assert!(is_rmame("/opt/games/rmame") && is_rmame("rmame.exe") && is_rmame("rmame-0.2"));
        assert!(!is_rmame("/usr/bin/mame") && !is_rmame("/home/rmame/mame") && !is_rmame(""));
    }

    #[test]
    fn launching_uses_plain_settings_and_no_mame_options() {
        let mut config = AppConfig::default();
        config.state_path = Some("/saves".into());
        config.preferences.use_mame_defaults = true;
        let plain = launch_command("rmame", "ket", "/a;/b", &config);
        assert_eq!(
            args(&plain),
            ["ket", "--roms", "/a;/b", "--saves", "/saves"]
        );

        let mut props = crate::models::GameProperties::default();
        props.display.run_in_window = false;
        props.sound.volume_attenuation = -6;
        config.game_properties.insert("ket".into(), props);
        let tuned = args(&launch_command("rmame", "ket", "", &config));
        assert_eq!(tuned[3..], ["--fullscreen", "yes", "--volume", "50"]);
    }

    #[test]
    fn checking_names_the_set_and_the_folders() {
        let one = check_command("rmame", Some(OsStr::new("/a;/b")), Some("ket"));
        assert_eq!(args(&one), ["check", "ket", "--json", "--roms", "/a;/b"]);
        assert_eq!(
            args(&check_command("rmame", None, None)),
            ["check", "--json"]
        );
    }
}
