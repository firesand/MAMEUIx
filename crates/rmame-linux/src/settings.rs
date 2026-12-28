//! The few things worth choosing. One name works everywhere: a line in the
//! settings file, `rmame set NAME VALUE`, or `--NAME VALUE` for a single run.
use anyhow::{Context, Result, bail, ensure};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picture {
    /// A cabinet's tube: beam lines, phosphor stripes and a little glow.
    Crt,
    /// Even, hard-edged pixels.
    Sharp,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    pub roms: String,
    pub picture: Picture,
    pub square_pixels: bool,
    pub fullscreen: bool,
    pub volume: u8,
    pub run_ahead: u8,
    pub saves: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            roms: String::new(),
            picture: Picture::Crt,
            square_pixels: false,
            fullscreen: false,
            volume: 100,
            run_ahead: 0,
            saves: None,
        }
    }
}

/// Name, accepted values and meaning, in the order they are shown.
pub(crate) const HELP: [(&str, &str, &str); 7] = [
    ("roms", "FOLDER[;FOLDER]", "where your game files are"),
    (
        "picture",
        "crt | sharp",
        "arcade monitor, or plain pixels (F4 switches)",
    ),
    (
        "shape",
        "monitor | square",
        "4:3 like the cabinet, or square pixels",
    ),
    (
        "fullscreen",
        "yes | no",
        "start in full screen (F11 switches)",
    ),
    ("volume", "0-100", "sound level"),
    (
        "run-ahead",
        "0-3",
        "hide frames of the game's own input delay",
    ),
    ("saves", "FOLDER", "where quick saves go"),
];

pub(crate) fn is_name(name: &str) -> bool {
    HELP.iter().any(|(n, ..)| *n == name)
}

impl Settings {
    pub fn apply(&mut self, name: &str, value: &str) -> Result<()> {
        let number = |max: u8| -> Result<u8> {
            let n = value.parse().ok().filter(|&n| n <= max);
            n.with_context(|| format!("{name} goes from 0 to {max}, not {value:?}"))
        };
        match (name, value) {
            ("roms", _) => self.roms = value.into(),
            ("picture", "crt") => self.picture = Picture::Crt,
            ("picture", "sharp") => self.picture = Picture::Sharp,
            ("shape", "monitor") => self.square_pixels = false,
            ("shape", "square") => self.square_pixels = true,
            ("fullscreen", "yes") => self.fullscreen = true,
            ("fullscreen", "no") => self.fullscreen = false,
            ("volume", _) => self.volume = number(100)?,
            ("run-ahead", _) => self.run_ahead = number(3)?,
            ("saves", _) => self.saves = (!value.is_empty()).then(|| value.into()),
            _ => match HELP.iter().find(|(n, ..)| *n == name) {
                Some((_, values, _)) => bail!("{name} is {values}, not {value:?}"),
                None => {
                    let names = HELP.map(|(n, ..)| n).join(", ");
                    bail!("there is no setting {name:?}, only {names}")
                }
            },
        }
        Ok(())
    }

    fn value(&self, name: &str) -> String {
        match name {
            "roms" => self.roms.clone(),
            "picture" if self.picture == Picture::Crt => "crt".into(),
            "picture" => "sharp".into(),
            "shape" if self.square_pixels => "square".into(),
            "shape" => "monitor".into(),
            "fullscreen" if self.fullscreen => "yes".into(),
            "fullscreen" => "no".into(),
            "volume" => self.volume.to_string(),
            "run-ahead" => self.run_ahead.to_string(),
            "saves" => self
                .saves
                .as_ref()
                .map_or(String::new(), |p| p.display().to_string()),
            _ => unreachable!("every name in HELP has a value"),
        }
    }

    /// A bad line is reported and skipped, so a typo never stops a game.
    fn read(text: &str) -> (Self, Vec<String>) {
        let mut settings = Self::default();
        let mut problems = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let result = line
                .split_once('=')
                .with_context(|| format!("{line:?} is not NAME = VALUE"))
                .and_then(|(name, value)| settings.apply(name.trim(), value.trim()));
            problems.extend(result.err().map(|e| e.to_string()));
        }
        (settings, problems)
    }

    fn write(&self) -> String {
        let default = Self::default();
        let mut text = String::new();
        for (name, values, meaning) in HELP {
            let value = self.value(name);
            // Untouched settings stay as comments and keep following defaults.
            let mark = if value == default.value(name) {
                "# "
            } else {
                ""
            };
            text += &format!("# {meaning}: {values}\n{mark}{name} = {value}\n\n");
        }
        text
    }

    pub fn load() -> Self {
        let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return Self::default();
        };
        let (settings, problems) = Self::read(&text);
        for p in problems {
            eprintln!("Settings: {p}");
        }
        settings
    }

    pub fn show(&self) -> String {
        let mut text = String::new();
        for (name, values, meaning) in HELP {
            let value = self.value(name);
            // Folder names can be long, so values stand at the end.
            text += &format!("{name:<11} {values:<17} {meaning}\n{:<11} {value}\n\n", "");
        }
        text
    }
}

pub(crate) fn path() -> Option<PathBuf> {
    let set = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|h| h.join(".config")))?;
    Some(base.join("rmame/settings"))
}

/// Change one setting for good. `default` restores what rmame ships with.
pub(crate) fn store(name: &str, value: &str) -> Result<PathBuf> {
    let path = path().context("no home folder to keep settings in")?;
    let mut settings = Settings::load();
    if value == "default" {
        ensure!(is_name(name), "there is no setting {name:?}");
        settings.apply(name, &Settings::default().value(name))?;
    } else {
        settings.apply(name, value)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::create_dir_all(path.parent().context("invalid settings path")?)?;
    std::fs::write(&temp, settings.write())
        .and_then(|()| std::fs::rename(&temp, &path))
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_survives_the_file() {
        let mut s = Settings::default();
        for (name, value) in [
            ("roms", "/a b/roms;/bios = here"),
            ("picture", "sharp"),
            ("shape", "square"),
            ("fullscreen", "yes"),
            ("volume", "35"),
            ("run-ahead", "2"),
            ("saves", "/saves"),
        ] {
            s.apply(name, value).unwrap();
            assert_eq!(s.value(name), value);
            assert_ne!(Settings::default().value(name), value);
        }
        assert_eq!(Settings::read(&s.write()), (s, vec![]));
        let plain = Settings::default();
        assert!(
            plain
                .write()
                .lines()
                .all(|l| l.is_empty() || l.starts_with('#'))
        );
        assert_eq!(Settings::read(&plain.write()), (plain, vec![]));
    }

    #[test]
    fn a_bad_line_is_reported_and_the_rest_still_counts() {
        let (s, problems) = Settings::read("volume = 900\nnonsense\ncolour = red\npicture = sharp");
        assert_eq!(problems.len(), 3);
        assert_eq!((s.volume, s.picture), (100, Picture::Sharp));
        assert!(problems[0].contains("0 to 100"));
        let err = Settings::default().apply("picture", "vhs").unwrap_err();
        assert_eq!(err.to_string(), r#"picture is crt | sharp, not "vhs""#);
    }
}
