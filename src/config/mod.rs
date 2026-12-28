//! Loading and saving the application configuration.
//!
//! One rule governs this module: a stored file that could not be used exactly
//! as it was written is never replaced until a copy of it has been kept. A
//! file from another version, a hand edit or a damaged file therefore costs
//! the user at most the settings this version cannot read, and those remain
//! in the copy.

use crate::models::{AppConfig, UiShellMode};
use anyhow::{Context, Result};
use std::borrow::Cow;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

const CONFIG_FILE: &str = "config.toml";

/// Prefix of the copies kept beside the configuration file.
const BACKUP_PREFIX: &str = "config.toml.backup-";

/// Text parsed, in bytes, while looking for the readable start of a damaged
/// file. Each attempt parses what is left, so this bounds the time a hopeless
/// file can cost at startup whatever its size.
const PREFIX_PARSE_BUDGET: usize = 64 * 1024 * 1024;

/// Names tried for a copy made within one second of another.
const BACKUP_NAME_ATTEMPTS: u32 = 100;

/// Settings that moved. Their values are taken over when the file is read, so
/// they are neither unknown nor lost.
const MOVED: [&str; 5] = [
    "rom_dirs",
    ".screen.frame_skipping",
    ".miscellaneous.bilinear",
    ".miscellaneous.update_pause",
    ".miscellaneous.switch_resolutions_to_fit",
];

/// Most setting names listed in a notice before the rest are counted.
const NOTICE_LIST_LIMIT: usize = 5;

/// The configuration the application starts with.
pub struct LoadedConfig {
    pub config: AppConfig,
    /// What the user should know when the stored file could not be used
    /// exactly as it was written.
    pub notice: Option<String>,
}

pub fn load_config() -> LoadedConfig {
    match config_path() {
        Ok(path) => load_config_from_path(&path),
        Err(error) => LoadedConfig {
            config: AppConfig::default(),
            notice: Some(format!("{error}. Default settings are in use.")),
        },
    }
}

pub fn save_config(config: &AppConfig) -> Result<()> {
    save_config_to_path(config, &config_path()?)
}

/// Tests get a folder of their own. Some save as the running program does, and
/// must never replace the settings of whoever runs them.
#[cfg(test)]
fn config_path() -> Result<PathBuf> {
    thread_local! {
        static OWN: tempfile::TempDir = tempfile::tempdir().unwrap();
    }
    Ok(OWN.with(|folder| folder.path().join(CONFIG_FILE)))
}

#[cfg(not(test))]
fn config_path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("The configuration directory could not be determined")?
        .join("mameuix")
        .join(CONFIG_FILE))
}

pub fn load_config_from_path(path: &Path) -> LoadedConfig {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return LoadedConfig {
                config: AppConfig::default(),
                notice: None,
            };
        }
        Err(error) => {
            // The file exists but cannot be read. Move it aside so that the
            // next save cannot replace it with default settings.
            let kept = set_aside(path);
            return LoadedConfig {
                config: AppConfig::default(),
                notice: Some(format!(
                    "{CONFIG_FILE} could not be read ({error}), so default settings are in use. {}",
                    describe_copy(&kept, "The file was moved to")
                )),
            };
        }
    };

    let contents = String::from_utf8_lossy(&bytes);
    let invalid_text = matches!(contents, Cow::Owned(_));
    let parsed = parse_config(&contents);
    if !invalid_text && parsed.is_exact() {
        return LoadedConfig {
            config: parsed.config,
            notice: None,
        };
    }

    // Keep the copy now, before anything can save over the original.
    let kept = keep_copy(path, &bytes);
    let mut notice = Vec::new();
    if parsed.damaged {
        notice.push(format!(
            "{CONFIG_FILE} is damaged. Settings stored before the damage were kept \
             and the rest were reset to their defaults."
        ));
    } else if invalid_text {
        notice.push(format!(
            "{CONFIG_FILE} contained text that is not valid UTF-8."
        ));
    }
    if !parsed.reset.is_empty() {
        notice.push(format!(
            "These settings could not be read and were reset to their defaults: {}.",
            list(&parsed.reset)
        ));
    }
    if !parsed.unknown.is_empty() {
        notice.push(format!(
            "These settings are not known to this version and will be dropped \
             when settings are next saved: {}.",
            list(&parsed.unknown)
        ));
    }
    notice.push(describe_copy(&kept, "The file as it was found is kept as"));
    LoadedConfig {
        config: parsed.config,
        notice: Some(notice.join(" ")),
    }
}

/// The result of reading the text of a configuration file.
struct Parsed {
    config: AppConfig,
    /// The text stops being valid TOML at some point.
    damaged: bool,
    /// Settings reset to their defaults because this version cannot read them.
    reset: Vec<String>,
    /// Settings this version does not know; the next save drops them.
    unknown: Vec<String>,
}

impl Parsed {
    /// Whether saving the configuration again would lose nothing.
    fn is_exact(&self) -> bool {
        !self.damaged && self.reset.is_empty() && self.unknown.is_empty()
    }
}

fn parse_config(contents: &str) -> Parsed {
    let (table, damaged) = match toml::from_str::<Table>(contents) {
        Ok(table) => (table, false),
        Err(error) => (readable_prefix(contents, &error, PREFIX_PARSE_BUDGET), true),
    };

    let mut reset = Vec::new();
    let mut nothing_recovered = false;
    let strict = if damaged {
        table.clone().try_into::<AppConfig>()
    } else {
        toml::from_str::<AppConfig>(contents)
    };
    let mut config = strict.unwrap_or_else(|_| {
        let kept = keep_readable(&table, &mut Vec::new(), &mut reset);
        // Each kept setting was read on its own. Should they still not read
        // together, nothing can be trusted; the copy keeps what was stored.
        kept.try_into::<AppConfig>().unwrap_or_else(|_| {
            nothing_recovered = true;
            reset = vec!["every setting".to_string()];
            AppConfig::default()
        })
    });

    config.migrate_legacy_fields();

    // Files written before the shell choice existed only say whether the dock
    // layout was in use. Both are stored near the end of the file, beyond most
    // damage, so they are looked for in the text.
    let written = |setting: &str| contents.lines().any(|line| line.trim() == setting);
    let shell = [
        (
            "ui_shell = \"RedesignPreview\"",
            UiShellMode::RedesignPreview,
        ),
        ("ui_shell = \"LegacyClassic\"", UiShellMode::LegacyClassic),
        ("ui_shell = \"LegacyDock\"", UiShellMode::LegacyDock),
        ("use_dock_layout = true", UiShellMode::LegacyDock),
        ("use_dock_layout = false", UiShellMode::LegacyClassic),
    ]
    .into_iter()
    .find(|(setting, _)| written(setting));
    if let Some((_, shell)) = shell
        && (damaged || !contents.contains("ui_shell"))
    {
        config.preferences.ui_shell = shell;
    }
    config.preferences.sync_legacy_layout_flag();

    let unknown = if nothing_recovered {
        Vec::new()
    } else {
        unknown_settings(&table, &config, &reset)
    };
    Parsed {
        config,
        damaged,
        reset,
        unknown,
    }
}

/// The settings stored before the point where the text stops being valid TOML.
fn readable_prefix(contents: &str, error: &toml::de::Error, mut budget: usize) -> Table {
    // Cut at the damage, back to the end of the previous complete line. A file
    // cut short by an interrupted write is recovered up to its last full line.
    // Damage inside a list that spans several lines only shows at the end of
    // the text, so the cut then steps back a line at a time until the list's
    // first line is gone.
    let mut end = contents.len();
    let mut error = error.span();
    loop {
        let mut damage = error.map_or(end, |span| span.start.min(end));
        while !contents.is_char_boundary(damage) {
            damage -= 1;
        }
        let line_start = |position: usize| {
            contents[..position]
                .rfind('\n')
                .map_or(0, |newline| newline + 1)
        };
        let cut = line_start(damage);
        // A cut that removes nothing means the damage is at the very end:
        // drop the last line instead.
        end = if cut < end {
            cut
        } else {
            line_start(end.saturating_sub(1))
        };
        if end == 0 || end > budget {
            break;
        }
        budget -= end;
        match toml::from_str::<Table>(&contents[..end]) {
            Ok(table) => return table,
            Err(next) => error = next.span(),
        }
    }

    // Otherwise keep the top-level settings, which are written before the
    // first table and usually survive damage further down.
    let end = [
        "\n[filter_settings]",
        "\n[game_stats",
        "\n[default_game_properties",
    ]
    .into_iter()
    .find_map(|marker| contents.find(marker))
    .unwrap_or(contents.len());
    toml::from_str::<Table>(&contents[..end]).unwrap_or_default()
}

/// Keep every setting this version can read. Each one is tested on its own,
/// with all others at their defaults, so a single unreadable value cannot take
/// the rest of the file with it. Names of dropped settings go to `reset`.
fn keep_readable(table: &Table, path: &mut Vec<String>, reset: &mut Vec<String>) -> Table {
    let mut kept = Table::new();
    for (key, value) in table {
        path.push(key.clone());
        if reads_alone(path, value.clone()) {
            kept.insert(key.clone(), value.clone());
        } else {
            let reset_before = reset.len();
            // Look inside for the part that is still readable.
            let narrowed = match value {
                Value::Table(inner) => Some(Value::Table(keep_readable(inner, path, reset))),
                Value::Array(items) => {
                    reset.push(path.join("."));
                    Some(Value::Array(
                        items
                            .iter()
                            .filter(|item| reads_alone(path, Value::Array(vec![(*item).clone()])))
                            .cloned()
                            .collect(),
                    ))
                }
                _ => None,
            };
            match narrowed {
                Some(narrowed) if reads_alone(path, narrowed.clone()) => {
                    kept.insert(key.clone(), narrowed);
                }
                // Nothing inside can be kept, for example a table where a
                // plain value belongs: the whole setting is reset.
                _ => {
                    reset.truncate(reset_before);
                    reset.push(path.join("."));
                }
            }
        }
        path.pop();
    }
    kept
}

/// Whether `value` at `path` can be read with every other setting left out.
fn reads_alone(path: &[String], value: Value) -> bool {
    let nested = path.iter().rev().fold(value, |value, key| {
        let mut table = Table::new();
        table.insert(key.clone(), value);
        Value::Table(table)
    });
    nested.try_into::<AppConfig>().is_ok()
}

/// Settings in the file that this version would not write back: the ones it
/// does not know. A setting that was reset is reported as such, not here.
fn unknown_settings(table: &Table, config: &AppConfig, reset: &[String]) -> Vec<String> {
    let Ok(written) = Table::try_from(config) else {
        return Vec::new();
    };
    let mut unknown = Vec::new();
    collect_unknown(
        &Value::Table(table.clone()),
        &Value::Table(written),
        &mut Vec::new(),
        reset,
        &mut unknown,
    );
    unknown
}

fn collect_unknown(
    stored: &Value,
    written: &Value,
    path: &mut Vec<String>,
    reset: &[String],
    unknown: &mut Vec<String>,
) {
    match (stored, written) {
        (Value::Table(stored), Value::Table(written)) => {
            for (key, value) in stored {
                path.push(key.clone());
                let name = path.join(".");
                let moved = MOVED.iter().any(|end| name == *end || name.ends_with(end));
                if !moved && !reset.contains(&name) {
                    match written.get(key) {
                        Some(written) => collect_unknown(value, written, path, reset, unknown),
                        // A known setting that is unset is left out when
                        // saving, so an empty value is not a sign of an
                        // unknown one.
                        None if is_empty(value) => {}
                        None => unknown.push(name),
                    }
                }
                path.pop();
            }
        }
        (Value::Array(stored), Value::Array(written)) => {
            for (stored, written) in stored.iter().zip(written) {
                collect_unknown(stored, written, path, reset, unknown);
            }
        }
        _ => {}
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Table(table) => table.is_empty(),
        _ => false,
    }
}

/// Name a few settings and count the rest.
fn list(names: &[String]) -> String {
    let shown = names
        .iter()
        .take(NOTICE_LIST_LIMIT)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    match names.len().saturating_sub(NOTICE_LIST_LIMIT) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

fn describe_copy(kept: &io::Result<PathBuf>, kept_as: &str) -> String {
    match kept {
        Ok(path) => format!(
            "{kept_as} {}.",
            path.file_name()
                .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy())
        ),
        Err(error) => format!("A copy of the file could not be kept ({error})."),
    }
}

/// Keep `bytes`, the configuration file as it was found, beside it. A copy is
/// never overwritten, and an identical one from an earlier start is reused.
fn keep_copy(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let directory = path.parent().unwrap_or(Path::new("."));
    for entry in fs::read_dir(directory)?.flatten() {
        let is_backup = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(BACKUP_PREFIX));
        if is_backup && fs::read(entry.path()).is_ok_and(|existing| existing == bytes) {
            return Ok(entry.path());
        }
    }
    let (copy, mut file) = create_backup_file(directory)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(copy)
}

/// Move a file that cannot be read out of the way of the next save.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let directory = path.parent().unwrap_or(Path::new("."));
    let stamp = backup_stamp();
    for attempt in 0..BACKUP_NAME_ATTEMPTS {
        let copy = directory.join(backup_name(&stamp, attempt));
        // Renaming replaces an existing file, so only a free name is used.
        if fs::symlink_metadata(&copy).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
            fs::rename(path, &copy)?;
            return Ok(copy);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Create a new, uniquely named backup file in `directory`.
fn create_backup_file(directory: &Path) -> io::Result<(PathBuf, File)> {
    let stamp = backup_stamp();
    let mut attempt = 0;
    loop {
        let candidate = directory.join(backup_name(&stamp, attempt));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && attempt + 1 < BACKUP_NAME_ATTEMPTS =>
            {
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// The current UTC time as `YYYYMMDD-HHMMSS`.
fn backup_stamp() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

fn backup_name(stamp: &str, attempt: u32) -> String {
    match attempt {
        0 => format!("{BACKUP_PREFIX}{stamp}"),
        _ => format!("{BACKUP_PREFIX}{stamp}-{attempt}"),
    }
}

pub fn save_config_to_path(config: &AppConfig, path: &Path) -> Result<()> {
    let contents = toml::to_string_pretty(config)?;
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    // Write through a symbolic link, as dotfile managers set up, instead of
    // replacing the link with a regular file.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    write_atomically(&target, contents.as_bytes())
        .with_context(|| format!("Failed to write {}", target.display()))
}

/// Replace `target` with `contents` so that it always holds either the old or
/// the new contents in full, whatever interrupts the write.
fn write_atomically(target: &Path, contents: &[u8]) -> io::Result<()> {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp-{}", std::process::id()));
    let temporary = target.with_file_name(name);

    let written = (|| {
        let mut file = File::create(&temporary)?;
        file.write_all(contents)?;
        // The data must be on disk before the rename gives it the real name;
        // otherwise a power loss can leave an empty file there.
        file.sync_all()?;
        // Keep the permissions the user gave the file. Not every file system
        // records them, so failing to copy them must not fail the save.
        if let Ok(metadata) = fs::metadata(target) {
            let _ = fs::set_permissions(&temporary, metadata.permissions());
        }
        fs::rename(&temporary, target)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::game_properties::{Resolution, ScreenSelection, VideoMode};
    use crate::models::{GameStats, MameExecutable, Theme};

    /// A configuration with user data in every kind of place it can live.
    fn rich_config() -> AppConfig {
        let mut config = AppConfig {
            mame_executables: ["/usr/bin/mame", "/opt/mame/mame"]
                .into_iter()
                .map(|path| MameExecutable {
                    name: "MAME".into(),
                    path: path.into(),
                    version: "0.289".into(),
                    total_games: 48_000,
                    working_games: 40_000,
                })
                .collect(),
            rom_paths: vec!["/collection/arcade".into(), "/collection/more".into()],
            theme: Theme::RetroAmber,
            icon_size: 48,
            ..Default::default()
        };
        config
            .favorite_games
            .extend(["pacman".into(), "galaga".into()]);
        config.hidden_categories.insert("Mahjong".into());
        config.game_stats.insert(
            "pacman".into(),
            GameStats {
                play_count: 3,
                last_played: Some("2026-12-05T01:25:02Z".into()),
                total_play_time: 5400,
            },
        );
        config.filter_settings.search_text = "Pac".into();
        config.preferences.show_fps = true;
        config.preferences.ui_shell = UiShellMode::LegacyClassic;
        config.preferences.use_dock_layout = false;

        let misc = &mut config.default_game_properties.miscellaneous;
        misc.screen_number = ScreenSelection::Screen(2);
        misc.resolution = Resolution::Custom(640, 480);
        misc.aspect_ratio = (16, 9);

        let mut pacman = config.default_game_properties.clone();
        pacman.display.video_mode = VideoMode::BGFX;
        pacman.sound.volume_attenuation = -6;
        pacman.miscellaneous.custom_args = "-bench 60".into();
        config.game_properties.insert("pacman".into(), pacman);
        let mut galaga = config.default_game_properties.clone();
        galaga.miscellaneous.custom_args = "-nothrottle".into();
        config.game_properties.insert("galaga".into(), galaga);
        config
    }

    /// The configuration as a table that compares equal for equal settings.
    /// Sets are stored as arrays in no particular order, so those are sorted.
    fn canonical(config: &AppConfig) -> Table {
        let mut table = Table::try_from(config).unwrap();
        for path in [
            &["favorite_games"][..],
            &["hidden_categories"],
            &["filter_settings", "selected_manufacturers"],
        ] {
            let (last, parents) = path.split_last().unwrap();
            if let Some(Value::Array(items)) = at(&mut table, parents).get_mut(*last) {
                items.sort_by_key(|item| item.as_str().unwrap().to_string());
            }
        }
        table
    }

    fn at<'a>(table: &'a mut Table, path: &[&str]) -> &'a mut Table {
        path.iter().fold(table, |table, key| {
            table.get_mut(*key).unwrap().as_table_mut().unwrap()
        })
    }

    fn first<'a>(table: &'a mut Table, path: &[&str], array: &str) -> &'a mut Table {
        at(table, path)
            .get_mut(array)
            .unwrap()
            .as_array_mut()
            .unwrap()[0]
            .as_table_mut()
            .unwrap()
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    #[test]
    fn a_file_from_an_older_version_loads_without_loss() {
        // Each removal stands for a setting added after the file was written.
        fn remove_newer_settings(table: &mut Table) {
            table.remove("icon_size");
            table.remove("column_widths");
            at(table, &["default_game_properties", "display"]).remove("throttle");
            at(table, &["default_game_properties", "miscellaneous"])
                .remove("switch_resolutions_to_fit");
            at(table, &["game_properties", "pacman"]).remove("osd_options");
            at(table, &["game_properties", "galaga", "screen"]).remove("frame_skipping");
            at(table, &["preferences"]).remove("performance");
            at(table, &["filter_settings"]).remove("search_mode");
            first(table, &[], "mame_executables").remove("version");
            first(table, &["graphics_config"], "presets").remove("bgfx_options");
        }

        let config = rich_config();
        let mut stored = canonical(&config);
        remove_newer_settings(&mut stored);
        let parsed = parse_config(&toml::to_string(&stored).unwrap());
        assert!(parsed.is_exact());
        assert_eq!(parsed.reset, Vec::<String>::new());

        // Everything that was stored is unchanged.
        let mut loaded = canonical(&parsed.config);
        remove_newer_settings(&mut loaded);
        assert_eq!(loaded, stored);
        // What was not stored has the value of a new installation.
        let defaults = AppConfig::default();
        assert_eq!(parsed.config.icon_size, defaults.icon_size);
        assert_eq!(
            parsed.config.default_game_properties.display.throttle,
            defaults.default_game_properties.display.throttle
        );
        assert_eq!(parsed.config.mame_executables[0].version, "");
        assert_eq!(parsed.config.mame_executables[0].path, "/usr/bin/mame");
    }

    #[test]
    fn an_unreadable_value_resets_only_itself() {
        let config = rich_config();
        let mut stored = canonical(&config);
        // A value of another version, a mistyped value, an unknown variant of
        // an enum that carries data, a tuple of the wrong length, a table
        // where a plain value belongs, a plain value where a table belongs,
        // and one unusable entry in a list.
        stored.insert("theme".into(), "NoSuchTheme".into());
        stored.insert("icon_size".into(), "huge".into());
        stored.insert("sort_column".into(), Value::Table(Table::new()));
        stored.insert("column_widths".into(), "wide".into());
        at(&mut stored, &["game_properties", "pacman", "display"])
            .insert("video_mode".into(), "Quantum".into());
        let misc = at(&mut stored, &["default_game_properties", "miscellaneous"]);
        let mut hologram = Table::new();
        hologram.insert("Hologram".into(), 1.into());
        misc.insert("screen_number".into(), Value::Table(hologram));
        misc.insert("aspect_ratio".into(), Value::Array(vec![16.into()]));
        stored
            .get_mut("mame_executables")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push("not an executable".into());

        let parsed = parse_config(&toml::to_string(&stored).unwrap());
        assert!(!parsed.damaged);
        assert_eq!(parsed.unknown, Vec::<String>::new());
        assert_eq!(
            sorted(parsed.reset),
            [
                "column_widths",
                "default_game_properties.miscellaneous.aspect_ratio",
                "default_game_properties.miscellaneous.screen_number",
                "game_properties.pacman.display.video_mode",
                "icon_size",
                "mame_executables",
                "sort_column",
                "theme",
            ]
        );

        // Only those settings changed: put the original values back and the
        // configuration is the one that was stored.
        let defaults = AppConfig::default();
        let loaded = &parsed.config;
        assert_eq!(loaded.theme, defaults.theme);
        assert_eq!(loaded.icon_size, defaults.icon_size);
        assert_eq!(loaded.mame_executables.len(), 2);
        assert_eq!(
            loaded.game_properties["pacman"].display.video_mode,
            defaults.default_game_properties.display.video_mode
        );
        let mut restored = loaded.clone();
        restored.theme = config.theme.clone();
        restored.icon_size = config.icon_size;
        restored
            .game_properties
            .get_mut("pacman")
            .unwrap()
            .display
            .video_mode = VideoMode::BGFX;
        restored.default_game_properties.miscellaneous.screen_number = ScreenSelection::Screen(2);
        restored.default_game_properties.miscellaneous.aspect_ratio = (16, 9);
        assert_eq!(canonical(&restored), canonical(&config));
    }

    #[test]
    fn one_unreadable_value_shared_by_many_games_keeps_the_rest_of_each() {
        let mut config = rich_config();
        let template = config.game_properties["pacman"].clone();
        for index in 0..300 {
            config
                .game_properties
                .insert(format!("game{index:03}"), template.clone());
        }
        let mut stored = canonical(&config);
        for (_, game) in at(&mut stored, &["game_properties"]).iter_mut() {
            at(game.as_table_mut().unwrap(), &["sound"]).insert("sound_mode".into(), "Tube".into());
        }

        let parsed = parse_config(&toml::to_string(&stored).unwrap());
        assert_eq!(parsed.reset.len(), 302);
        assert!(
            parsed
                .reset
                .iter()
                .all(|name| name.ends_with(".sound.sound_mode"))
        );
        assert_eq!(parsed.config.game_properties.len(), 302);
        for (name, game) in &parsed.config.game_properties {
            let stored = &config.game_properties[name];
            assert_eq!(
                game.sound.volume_attenuation,
                stored.sound.volume_attenuation
            );
            assert_eq!(
                game.miscellaneous.custom_args,
                stored.miscellaneous.custom_args
            );
            assert_eq!(game.display.video_mode, stored.display.video_mode);
        }
        assert_eq!(parsed.config.favorite_games, config.favorite_games);
    }

    #[test]
    fn a_file_cut_short_keeps_what_was_written_before_the_cut() {
        let config = rich_config();
        let text = toml::to_string_pretty(&config).unwrap();
        // Cut in the middle of a line of the last table, as an interrupted
        // write would.
        let last_table = text.rfind("\n[preferences").unwrap();
        let cut = last_table + text[last_table..].find(" = ").unwrap() + 2;
        let parsed = parse_config(&text[..cut]);

        assert!(parsed.damaged);
        assert_eq!(parsed.reset, Vec::<String>::new());
        let loaded = &parsed.config;
        assert_eq!(loaded.favorite_games, config.favorite_games);
        assert_eq!(loaded.rom_paths, config.rom_paths);
        assert_eq!(loaded.game_stats["pacman"].total_play_time, 5400);
        assert_eq!(
            loaded.game_properties["pacman"].sound.volume_attenuation,
            -6
        );
        assert_eq!(loaded.theme, Theme::RetroAmber);
    }

    #[test]
    fn a_file_cut_short_inside_a_list_keeps_what_was_written_before_the_list() {
        let mut config = rich_config();
        config.selected_mame_index = 1;
        let text = toml::to_string_pretty(&config).unwrap();

        // Inside a list of the last table: everything before it survives.
        let opening = "lightgun_mappings = [\n";
        let cut = text.rfind(opening).unwrap() + opening.len();
        let parsed = parse_config(&text[..cut + 8]);
        assert!(parsed.damaged);
        assert_eq!(parsed.config.favorite_games, config.favorite_games);
        assert_eq!(parsed.config.rom_paths, config.rom_paths);
        assert_eq!(parsed.config.game_stats["pacman"].total_play_time, 5400);

        // Inside a list among the first settings: only what precedes it does.
        let first_path = "\"/collection/arcade\",\n";
        let cut = text.find(first_path).unwrap() + first_path.len();
        let parsed = parse_config(&text[..cut]);
        assert!(parsed.damaged);
        assert_eq!(parsed.config.selected_mame_index, 1);
        assert_eq!(parsed.config.rom_paths, AppConfig::default().rom_paths);
    }

    #[test]
    fn damage_too_long_to_step_past_still_leaves_the_first_settings() {
        let config = rich_config();
        let text = toml::to_string_pretty(&config).unwrap();
        let damaged = format!("{text}\n[broken]\nlist = [\n{}", "1,\n".repeat(50));
        let error = toml::from_str::<Table>(&damaged).unwrap_err();

        // With room to step back past the unterminated list, all of it is read.
        let table = readable_prefix(&damaged, &error, PREFIX_PARSE_BUDGET);
        assert!(table.contains_key("game_stats"));
        assert_eq!(table["broken"], Value::Table(Table::new()));

        // Without it, the settings written before the first table remain.
        let table = readable_prefix(&damaged, &error, 10 * damaged.len());
        assert!(!table.contains_key("game_stats"));
        let recovered: AppConfig = table.try_into().unwrap();
        assert_eq!(recovered.rom_paths, config.rom_paths);
        assert_eq!(recovered.favorite_games, config.favorite_games);
        assert_eq!(recovered.theme, Theme::RetroAmber);
    }

    #[test]
    fn interface_size_defaults_to_normal_and_stays_within_bounds() {
        use crate::models::{UI_SCALE_MAX, UI_SCALE_MIN};

        // A file written before the setting existed.
        let mut stored = canonical(&rich_config());
        at(&mut stored, &["preferences"]).remove("ui_scale");
        let parsed = parse_config(&toml::to_string(&stored).unwrap());
        assert!(parsed.is_exact());
        assert_eq!(parsed.config.preferences.ui_scale, 1.0);

        for (written, used) in [
            (1.5, 1.5),
            (9.0, UI_SCALE_MAX),
            (0.1, UI_SCALE_MIN),
            (-3.0, UI_SCALE_MIN),
            (f64::NAN, 1.0),
        ] {
            at(&mut stored, &["preferences"]).insert("ui_scale".into(), written.into());
            let parsed = parse_config(&toml::to_string(&stored).unwrap());
            assert_eq!(
                parsed.config.preferences.clamped_ui_scale(),
                used,
                "{written}"
            );
        }
    }

    #[test]
    fn a_file_without_a_shell_choice_follows_the_dock_layout_flag() {
        for (dock_layout, shell) in [
            (false, UiShellMode::LegacyClassic),
            (true, UiShellMode::LegacyDock),
        ] {
            let mut stored = canonical(&rich_config());
            let preferences = at(&mut stored, &["preferences"]);
            preferences.remove("ui_shell");
            preferences.insert("use_dock_layout".into(), dock_layout.into());
            let parsed = parse_config(&toml::to_string(&stored).unwrap());
            assert!(parsed.is_exact());
            assert_eq!(parsed.config.preferences.ui_shell, shell);
            assert!(parsed.config.preferences.show_fps);
        }
    }

    #[test]
    fn settings_of_another_version_are_named_and_the_known_ones_kept() {
        let config = rich_config();
        let mut stored = canonical(&config);
        stored.insert("last_cabinet".into(), "pacman".into());
        stored.insert("window_opacity".into(), true.into());
        at(&mut stored, &["preferences"]).insert("future_flag".into(), 3.into());
        at(&mut stored, &["game_properties", "pacman", "display"])
            .insert("hdr".into(), true.into());
        // A known setting that is merely unset is not a sign of another version.
        stored.insert("extra_rom_dirs".into(), Value::Array(Vec::new()));

        let parsed = parse_config(&toml::to_string(&stored).unwrap());
        assert!(!parsed.damaged);
        assert_eq!(parsed.reset, Vec::<String>::new());
        assert_eq!(
            sorted(parsed.unknown),
            [
                "game_properties.pacman.display.hdr",
                "last_cabinet",
                "preferences.future_flag",
                "window_opacity",
            ]
        );
        assert_eq!(canonical(&parsed.config), canonical(&config));
    }

    fn files_in(directory: &Path) -> Vec<String> {
        sorted(
            fs::read_dir(directory)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect(),
        )
    }

    #[test]
    fn a_file_that_cannot_be_used_exactly_is_copied_before_anything_replaces_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(CONFIG_FILE);
        let mut stored = canonical(&rich_config());
        stored.insert("theme".into(), "NoSuchTheme".into());
        stored.insert("window_opacity".into(), true.into());
        let original = toml::to_string(&stored).unwrap();
        fs::write(&path, &original).unwrap();

        let loaded = load_config_from_path(&path);
        let notice = loaded.notice.expect("the user must be told");
        assert!(
            notice.contains("reset to their defaults: theme."),
            "{notice}"
        );
        assert!(notice.contains("next saved: window_opacity."), "{notice}");
        // Loading leaves the file alone and keeps one copy of it.
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        let files = files_in(directory.path());
        assert_eq!(files.len(), 2, "{files:?}");
        let copy = directory.path().join(&files[1]);
        assert!(files[1].starts_with(BACKUP_PREFIX));
        assert!(notice.contains(&files[1]), "{notice}");
        assert_eq!(fs::read_to_string(&copy).unwrap(), original);

        // Starting again without saving does not pile up identical copies.
        assert!(load_config_from_path(&path).notice.is_some());
        assert_eq!(files_in(directory.path()), files);

        // Saving replaces the file; the copy still holds what was found.
        save_config_to_path(&loaded.config, &path).unwrap();
        assert_ne!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(fs::read_to_string(&copy).unwrap(), original);
        assert_eq!(files_in(directory.path()), files);
        let reloaded = load_config_from_path(&path);
        assert_eq!(reloaded.notice, None);
        assert_eq!(canonical(&reloaded.config), canonical(&loaded.config));
    }

    #[test]
    fn a_missing_file_gives_default_settings_without_a_notice() {
        let directory = tempfile::tempdir().unwrap();
        let loaded = load_config_from_path(&directory.path().join(CONFIG_FILE));
        assert_eq!(loaded.notice, None);
        assert_eq!(canonical(&loaded.config), canonical(&AppConfig::default()));
        assert_eq!(files_in(directory.path()), Vec::<String>::new());
    }

    #[test]
    fn text_that_is_not_utf8_is_kept_as_found() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(CONFIG_FILE);
        let mut bytes = toml::to_string(&canonical(&rich_config()))
            .unwrap()
            .into_bytes();
        let position = bytes.windows(3).position(|text| text == b"Pac").unwrap();
        bytes[position] = 0xFF;
        fs::write(&path, &bytes).unwrap();

        let loaded = load_config_from_path(&path);
        let notice = loaded.notice.unwrap();
        assert!(notice.contains("not valid UTF-8"), "{notice}");
        assert_eq!(loaded.config.favorite_games.len(), 2);
        let files = files_in(directory.path());
        assert_eq!(files.len(), 2, "{files:?}");
        assert_eq!(fs::read(directory.path().join(&files[1])).unwrap(), bytes);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_moved_aside() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(CONFIG_FILE);
        // A directory in place of the file cannot be read, whoever runs the
        // test, and stands for any file the application may not read.
        fs::create_dir(&path).unwrap();
        fs::write(path.join("contents"), "kept").unwrap();

        let loaded = load_config_from_path(&path);
        let notice = loaded.notice.unwrap();
        assert!(notice.contains("could not be read"), "{notice}");
        assert!(!path.exists());
        let files = files_in(directory.path());
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].starts_with(BACKUP_PREFIX));
        assert!(notice.contains(&files[0]), "{notice}");
        assert_eq!(
            fs::read_to_string(directory.path().join(&files[0]).join("contents")).unwrap(),
            "kept"
        );

        // The next save writes a new file instead of failing.
        save_config_to_path(&loaded.config, &path).unwrap();
        assert_eq!(load_config_from_path(&path).notice, None);
    }

    #[test]
    fn saving_replaces_the_file_whole_and_leaves_nothing_behind() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join(CONFIG_FILE);
        let config = rich_config();
        save_config_to_path(&config, &path).unwrap();
        save_config_to_path(&config, &path).unwrap();
        assert_eq!(files_in(path.parent().unwrap()), [CONFIG_FILE]);

        let loaded = load_config_from_path(&path);
        assert_eq!(loaded.notice, None);
        assert_eq!(canonical(&loaded.config), canonical(&config));
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_a_symbolic_link_and_the_permissions_of_its_target() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let dotfiles = directory.path().join("dotfiles");
        let config_home = directory.path().join("config");
        fs::create_dir_all(&dotfiles).unwrap();
        fs::create_dir_all(&config_home).unwrap();
        let target = dotfiles.join("mameuix.toml");
        let path = config_home.join(CONFIG_FILE);
        fs::write(&target, "").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();

        let config = rich_config();
        save_config_to_path(&config, &path).unwrap();

        assert!(
            fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(files_in(&dotfiles), ["mameuix.toml"]);
        assert_eq!(files_in(&config_home), [CONFIG_FILE]);
        assert_eq!(
            canonical(&load_config_from_path(&path).config),
            canonical(&config)
        );
    }

    #[test]
    fn missing_and_minimal_configs_default_to_redesign_preview() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does_not_exist.toml");
        let cfg = load_config_from_path(&missing).config;
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::RedesignPreview);
        assert!(!cfg.preferences.use_dock_layout);

        let minimal = dir.path().join("minimal.toml");
        fs::write(&minimal, "selected_mame_index = 0\n").unwrap();
        let cfg = load_config_from_path(&minimal).config;
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::RedesignPreview);

        let partial_prefs = dir.path().join("partial_prefs.toml");
        fs::write(&partial_prefs, "[preferences]\nlanguage = \"English\"\n").unwrap();
        let cfg = load_config_from_path(&partial_prefs).config;
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::RedesignPreview);
    }

    #[test]
    fn legacy_config_with_duplicate_and_unknown_keys_migrates_cleanly() {
        let dir = tempfile::tempdir().unwrap();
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
        fs::write(&path, legacy_toml).unwrap();

        let cfg = load_config_from_path(&path).config;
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
        fs::write(&dock_path, "[preferences]\nuse_dock_layout = true\n").unwrap();
        let dock_cfg = load_config_from_path(&dock_path).config;
        assert_eq!(dock_cfg.preferences.ui_shell, UiShellMode::LegacyDock);
    }

    #[test]
    fn atomic_save_round_trips_ui_state_and_leaves_no_tmp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");

        let mut cfg = AppConfig {
            theme: Theme::MidnightBlack,
            window_width: Some(1440.0),
            window_height: Some(900.0),
            window_maximized: true,
            dock_state_json: Some("{\"tabs\":[\"games\"]}".to_string()),
            last_selected_game: Some("pacman".to_string()),
            ..Default::default()
        };
        cfg.rom_paths.push(PathBuf::from("/roms/mame"));

        save_config_to_path(&cfg, &path).unwrap();

        assert!(path.exists());
        assert!(!path.with_extension("toml.tmp").exists());

        let saved_text = fs::read_to_string(&path).unwrap();
        assert!(!saved_text.contains("rom_dirs"));
        assert!(!saved_text.contains("bilinear ="));
        assert!(!saved_text.contains("update_pause ="));
        assert!(!saved_text.contains("switch_resolutions_to_fit ="));
        assert!(!saved_text.contains("frame_skipping"));

        let reloaded = load_config_from_path(&path).config;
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dock_synced.toml");
        fs::write(
            &path,
            "[preferences]\nui_shell = \"LegacyDock\"\nuse_dock_layout = false\n",
        )
        .unwrap();

        let cfg = load_config_from_path(&path).config;
        assert_eq!(cfg.preferences.ui_shell, UiShellMode::LegacyDock);
        assert!(cfg.preferences.use_dock_layout);
    }

    #[test]
    fn tests_never_touch_the_real_settings() {
        save_config(&rich_config()).unwrap();
        assert!(load_config().config.game_stats.contains_key("pacman"));
        let real = dirs::config_dir().unwrap();
        assert!(!config_path().unwrap().starts_with(real));
    }

    #[test]
    fn a_broken_last_line_costs_no_statistics() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(CONFIG_FILE);
        let mut config = rich_config();
        config.last_selected_game = Some("ket".into());
        config.game_stats.get_mut("pacman").unwrap().play_count = 177;
        let text = toml::to_string_pretty(&config).unwrap();
        let broken = format!("{text}\nbroken = oops\n");
        fs::write(&path, &broken).unwrap();

        let loaded = load_config_from_path(&path);
        assert!(loaded.notice.unwrap().contains("is damaged"));
        save_config_to_path(&loaded.config, &path).unwrap();
        let again = load_config_from_path(&path).config;
        assert_eq!(again.game_stats["pacman"].play_count, 177);
        assert_eq!(again.last_selected_game.as_deref(), Some("ket"));
        let kept = files_in(directory.path());
        assert_eq!(
            fs::read_to_string(directory.path().join(&kept[1])).unwrap(),
            broken
        );
    }

    #[test]
    fn settings_that_moved_are_taken_over_without_a_notice() {
        let text = "rom_dirs = [\"/roms\"]\n\
                    [default_game_properties.miscellaneous]\nbilinear = true\n\
                    [default_game_properties.screen.frame_skipping]\nautomatic = true\n";
        let parsed = parse_config(text);
        assert!(parsed.is_exact(), "{:?}", parsed.unknown);
        assert_eq!(parsed.config.rom_paths, [PathBuf::from("/roms")]);
    }
}
