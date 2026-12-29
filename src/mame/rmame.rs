//! The bundled Rust emulator has its own commands and reports what it can do
//! as `rmame-catalog` lines. Everything that differs from MAME is here.
use crate::models::AppConfig;
use std::collections::HashSet;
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

fn list_games(cmd: &mut Command) -> Result<Vec<rmame_catalog::Game>, String> {
    let output = cmd.output().map_err(|e| format!("Cannot run: {e}"))?;
    let (_, games) = rmame_catalog::read(&output.stdout[..]).map_err(|why| {
        let said = String::from_utf8_lossy(&output.stderr);
        let why = said.lines().next().map_or(why, str::to_string);
        format!("This rmame doesn't fit this MAMEUIx, use the one that came with it ({why})")
    })?;
    Ok(games)
}

/// The number of sets a build describes. An error if it is one that MAMEUIx
/// can't work with.
pub fn count_games(path: &str) -> Result<usize, String> {
    list_games(Command::new(path).args(LIST_GAMES)).map(|games| games.len())
}

/// The sets whose files are all there. Without `rompath` these are the folders
/// in rmame's own settings, as for a launch.
pub fn ready_sets(path: &str, rompath: &OsStr) -> Result<HashSet<String>, String> {
    let mut cmd = Command::new(path);
    cmd.args(LIST_GAMES);
    if !rompath.is_empty() {
        cmd.arg("--roms").arg(rompath);
    }
    let games = list_games(&mut cmd)?;
    let ready = games.into_iter().filter(|g| g.ready == Some(true));
    Ok(ready.map(|g| g.id).collect())
}

/// Check one set, or all of them. Each output line is a [`rmame_catalog::Check`].
pub fn check_command(path: &str, rompath: &OsStr, set: Option<&str>) -> Command {
    let mut cmd = Command::new(path);
    cmd.arg("check").args(set).arg("--json");
    if !rompath.is_empty() {
        cmd.arg("--roms").arg(rompath);
    }
    cmd
}

/// Pass on the choices rmame has too. The rest keep its own settings.
pub fn launch_command(path: &str, set: &str, rompath: &OsStr, config: &AppConfig) -> Command {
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
            // Loudness in rmame follows the square of the percentage.
            let percent = 100.0 * 10f32.powf(decibels / 40.0);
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
        let mut config = AppConfig {
            state_path: Some("/saves".into()),
            ..Default::default()
        };
        config.preferences.use_mame_defaults = true;
        let plain = launch_command("rmame", "ket", OsStr::new("/a;/b"), &config);
        assert_eq!(
            args(&plain),
            ["ket", "--roms", "/a;/b", "--saves", "/saves"]
        );

        let mut props = crate::models::GameProperties::default();
        props.display.run_in_window = false;
        props.sound.volume_attenuation = -6;
        config.game_properties.insert("ket".into(), props);
        let tuned = args(&launch_command("rmame", "ket", OsStr::new(""), &config));
        assert_eq!(tuned[3..], ["--fullscreen", "yes", "--volume", "71"]);
        let level = 20.0 * (0.71f32 * 0.71).log10();
        assert!((level + 6.0).abs() < 0.1, "{level}");
    }

    #[cfg(unix)]
    #[test]
    fn a_player_is_asked_what_it_can_start() {
        let dir = tempfile::tempdir().unwrap();
        let player = dir.path().join("rmame");
        let path = player.to_str().unwrap();
        let write = |body: &str| {
            crate::testing::write_executable_script(&player, &format!("#!/bin/sh\n{body}"))
        };

        let game = |id: &str, ready: bool| {
            format!(
                r#"{{"id":"{id}","title":"","year":"","maker":"","board":"","support":"playable","ready":{ready}}}"#
            )
        };
        let games = [game("ket", true), game("espgal", false)].join("\n");
        let list = format!(
            r#"{{"kind":"{}","format":{},"version":"rmame 1","games":2}}"#,
            rmame_catalog::Header::KIND,
            rmame_catalog::FORMAT
        );
        write(&format!(
            "[ \"$*\" = 'games all --json --roms /a;/b' ] && echo nothing && exit\ncat <<'E'\n{list}\n{games}\nE"
        ));
        assert_eq!(count_games(path), Ok(2));
        let ready = |folders: &str| ready_sets(path, OsStr::new(folders));
        assert_eq!(ready("").unwrap(), ["ket".to_string()].into());
        // The folders reach the player.
        assert!(ready("/a;/b").is_err());

        for body in [
            "echo 'rmame: unknown command games' >&2\nexit 1".to_string(),
            format!("echo '{}'", list.replace("format\":", "format\":9")),
            format!("echo '{list}'"),
        ] {
            write(&body);
            let err = count_games(path).unwrap_err();
            assert!(err.contains("doesn't fit this MAMEUIx"), "{err}");
        }
    }

    #[test]
    fn checking_names_the_set_and_the_folders() {
        let one = check_command("rmame", OsStr::new("/a;/b"), Some("ket"));
        assert_eq!(args(&one), ["check", "ket", "--json", "--roms", "/a;/b"]);
        assert_eq!(
            args(&check_command("rmame", OsStr::new(""), None)),
            ["check", "--json"]
        );
    }
}
