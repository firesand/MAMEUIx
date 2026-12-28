//! The one description of a game that rmame writes and frontends read.
//!
//! `rmame games --json` prints a [`Header`] line, then one [`Game`] per line.
//! Readers can stop early, stream it, or cut it with line tools. Fields are
//! only ever added within a format version, and unknown fields are ignored.
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::BufRead;
use std::ops::RangeInclusive;
use std::str::FromStr;

/// Bumped only when an existing field changes its meaning.
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// Always `rmame-catalog`. Lets a reader reject other output at once.
    pub kind: String,
    pub format: u32,
    pub version: String,
    pub games: usize,
}

impl Header {
    pub const KIND: &str = "rmame-catalog";

    pub fn new(version: &str, games: usize) -> Self {
        Self {
            kind: Self::KIND.into(),
            format: FORMAT,
            version: version.into(),
            games,
        }
    }
}

/// How far a set really runs. There is no vague middle grade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Support {
    /// Accepts a credit, starts and responds to the controls.
    Playable,
    /// Runs, but a needed part is missing. The notes name it.
    Partial,
    /// A motherboard without a cartridge, showing its own menu.
    System,
    /// Runs the board's BIOS and stops before the game.
    BootOnly,
    /// Starts but never reaches a game.
    Blocked,
    /// The chips can be checked. Nothing runs.
    RomsOnly,
}

impl Support {
    pub const ALL: [Self; 6] = [
        Self::Playable,
        Self::Partial,
        Self::System,
        Self::BootOnly,
        Self::Blocked,
        Self::RomsOnly,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playable => "playable",
            Self::Partial => "partial",
            Self::System => "system",
            Self::BootOnly => "boot-only",
            Self::Blocked => "blocked",
            Self::RomsOnly => "roms-only",
        }
    }
}

impl fmt::Display for Support {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

impl FromStr for Support {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|x| x.as_str().eq_ignore_ascii_case(s))
            .ok_or_else(|| {
                let names = Self::ALL.map(Self::as_str).join(", ");
                format!("unknown support level {s:?}, use one of: {names}")
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chip {
    pub name: String,
    pub role: String,
    pub hz: u32,
}

/// One physical monitor. The size is the raster before rotation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub width: u32,
    pub height: u32,
    /// Clockwise quarter turns in degrees.
    pub rotation: u16,
    pub refresh_hz: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rom {
    pub name: String,
    pub region: String,
    pub size: usize,
    /// Lowercase hexadecimal, absent when the chip was never dumped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc32: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub year: String,
    pub maker: String,
    pub board: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub support: Support,
    /// MAME's own grade for the same set, where one is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mame: Option<String>,
    /// A repeatable test shows this set doing something here that fails in
    /// MAME. Never inferred from the grades.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub beyond_mame: bool,
    /// Hardware replaced by a model because its contents were never dumped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub simulated: Vec<String>,
    /// What was tested and what is known to be missing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Whether the ROM folders hold every chip. Absent when not looked up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
    #[serde(default)]
    pub displays: Vec<Display>,
    #[serde(default)]
    pub processors: Vec<Chip>,
    #[serde(default)]
    pub sound: Vec<Chip>,
    /// Filled by `rmame show` and `rmame games --roms`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roms: Vec<Rom>,
}

/// One line of `rmame check --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub ok: bool,
    /// None of the set's files were found.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub absent: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Files with the wrong size or contents, each with a reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrong: Vec<String>,
}

/// A search over the catalog. Every condition that is set must hold.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Each word must appear in the id, title, maker, board or year.
    pub words: Vec<String>,
    pub board: Option<String>,
    pub maker: Option<String>,
    pub years: Option<RangeInclusive<u16>>,
    /// Empty accepts every level.
    pub support: Vec<Support>,
    pub beyond_mame: bool,
    pub ready: bool,
    pub parents_only: bool,
}

/// Lowercase letters and digits only, so `dai ou jou` finds `Dai-Ou-Jou`.
fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn holds(field: &str, wanted: &str) -> bool {
    fold(field).contains(&fold(wanted))
}

impl Query {
    pub fn matches(&self, g: &Game) -> bool {
        self.words
            .iter()
            .all(|w| [&g.id, &g.title, &g.maker, &g.board, &g.year].iter().any(|f| holds(f, w)))
            && self.board.as_ref().is_none_or(|b| holds(&g.board, b))
            && self.maker.as_ref().is_none_or(|m| holds(&g.maker, m))
            // Uncertain years such as `199?` or `1995?` never match a range by accident.
            && self
                .years
                .as_ref()
                .is_none_or(|r| g.year.parse().is_ok_and(|y| r.contains(&y)))
            && (self.support.is_empty() || self.support.contains(&g.support))
            && (!self.beyond_mame || g.beyond_mame)
            && (!self.ready || g.ready == Some(true))
            && (!self.parents_only || g.parent.is_none())
    }
}

/// `1995`, `1995-2003`, `1995-` or `-1995`.
pub fn parse_years(s: &str) -> Result<RangeInclusive<u16>, String> {
    let year = |s: &str, open: u16| match s.trim() {
        "" => Ok(open),
        s => s.parse().map_err(|_| format!("invalid year {s:?}")),
    };
    let range = match s.split_once('-') {
        Some((a, b)) => year(a, 0)?..=year(b, u16::MAX)?,
        None if s.trim().is_empty() => return Err("missing year".into()),
        None => year(s, 0)?..=year(s, 0)?,
    };
    if range.is_empty() {
        return Err(format!("the years {s:?} run backwards"));
    }
    Ok(range)
}

/// Read a catalog written by `rmame games --json`.
pub fn read(input: impl BufRead) -> Result<(Header, Vec<Game>), String> {
    let mut lines = input.lines();
    let first = lines
        .next()
        .ok_or("empty catalog")?
        .map_err(|e| e.to_string())?;
    let header: Header =
        serde_json::from_str(&first).map_err(|e| format!("not a catalog ({e})"))?;
    if header.kind != Header::KIND {
        return Err(format!("not a catalog ({})", header.kind));
    }
    if header.format != FORMAT {
        return Err(format!(
            "catalog format {} is not supported, expected {FORMAT}",
            header.format
        ));
    }
    let mut games = Vec::with_capacity(header.games.min(100_000));
    for (n, line) in lines.enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        if !line.trim().is_empty() {
            games.push(serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", n + 2))?);
        }
    }
    // A killed writer must not look like a small collection.
    if games.len() != header.games {
        return Err(format!(
            "catalog ended early, {} of {} games",
            games.len(),
            header.games
        ));
    }
    Ok((header, games))
}

/// Write the format that [`read`] accepts.
pub fn write(
    mut out: impl std::io::Write,
    version: &str,
    games: &[impl std::borrow::Borrow<Game>],
) -> std::io::Result<()> {
    serde_json::to_writer(&mut out, &Header::new(version, games.len()))?;
    out.write_all(b"\n")?;
    for g in games {
        serde_json::to_writer(&mut out, g.borrow())?;
        out.write_all(b"\n")?;
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str, title: &str, year: &str, support: Support, mame: &str) -> Game {
        Game {
            id: id.into(),
            title: title.into(),
            year: year.into(),
            maker: "Cave (AMI license)".into(),
            board: "IGS PGM".into(),
            parent: None,
            support,
            mame: Some(mame.into()),
            beyond_mame: false,
            simulated: vec![],
            notes: String::new(),
            ready: None,
            displays: vec![],
            processors: vec![],
            sound: vec![],
            roms: vec![],
        }
    }

    #[test]
    fn a_catalog_round_trips_and_a_cut_one_is_rejected() {
        let games = [
            game(
                "ket",
                "Ketsui: Kizuna Jigoku Tachi",
                "2002",
                Support::Playable,
                "imperfect",
            ),
            game(
                "ddp2",
                "Bee \"Storm\" <&>\nline",
                "2001",
                Support::BootOnly,
                "imperfect",
            ),
        ];
        let mut out = Vec::new();
        write(&mut out, "test", &games).unwrap();
        assert_eq!(out.iter().filter(|&&b| b == b'\n').count(), 3);
        let (header, back) = read(&out[..]).unwrap();
        assert_eq!((header.games, &back[..]), (2, &games[..]));

        let cut = out.iter().position(|&b| b == b'\n').unwrap() + 1;
        assert!(read(&out[..cut]).unwrap_err().contains("ended early"));
        assert!(read(&b""[..]).is_err());
        assert!(read(&b"<?xml version=\"1.0\"?>\n"[..]).is_err());
        let newer = String::from_utf8(out)
            .unwrap()
            .replace("\"format\":1", "\"format\":2");
        assert!(read(newer.as_bytes()).unwrap_err().contains("format 2"));
    }

    #[test]
    fn readers_ignore_fields_added_later() {
        let mut line =
            serde_json::to_value(game("a", "A", "1999", Support::Partial, "good")).unwrap();
        line["added_later"] = true.into();
        assert!(serde_json::from_value::<Game>(line).is_ok());
    }

    #[test]
    fn words_ignore_case_spacing_and_punctuation() {
        let g = game(
            "ddpdoj",
            "DoDonPachi Dai-Ou-Jou",
            "2002",
            Support::Playable,
            "imperfect",
        );
        let q = |words: &[&str]| Query {
            words: words.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        for hit in [
            &["dai ou jou"][..],
            &["DAIOUJOU"],
            &["cave", "2002"],
            &["pgm"],
            &[],
        ] {
            assert!(q(hit).matches(&g), "{hit:?}");
        }
        assert!(!q(&["cave", "ketsui"]).matches(&g));
    }

    #[test]
    fn filters_combine() {
        let works = Game {
            beyond_mame: true,
            ..game("a", "A", "1997", Support::Playable, "preliminary")
        };
        // MAME's grade alone proves nothing about this player.
        let same = game("b", "B", "1997", Support::Playable, "preliminary");
        let broken = game("c", "C", "199?", Support::RomsOnly, "preliminary");
        let beyond = Query {
            beyond_mame: true,
            ..Default::default()
        };
        assert!(beyond.matches(&works) && !beyond.matches(&same) && !beyond.matches(&broken));
        let years = Query {
            years: Some(parse_years("1995-1999").unwrap()),
            ..Default::default()
        };
        assert!(years.matches(&works) && !years.matches(&broken));
        let ready = Query {
            ready: true,
            ..Default::default()
        };
        assert!(
            !ready.matches(&works)
                && ready.matches(&Game {
                    ready: Some(true),
                    ..works
                })
        );
    }

    #[test]
    fn year_ranges_may_be_open() {
        assert_eq!(parse_years("1995").unwrap(), 1995..=1995);
        assert_eq!(parse_years("-1995").unwrap(), 0..=1995);
        assert_eq!(parse_years("2001-").unwrap(), 2001..=u16::MAX);
        for bad in ["", "x", "2001-1999", "19x-2000"] {
            assert!(parse_years(bad).is_err(), "{bad:?}");
        }
    }
}
