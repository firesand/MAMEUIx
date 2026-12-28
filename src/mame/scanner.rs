// src/mame/scanner.rs
use crate::mame::CategoryLoader;
use crate::models::{ChipInfo, DisplayInfo, Game, RomSetType};
use anyhow::{Context, Result};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const CACHE_SCHEMA_VERSION: u32 = 1;
const CACHE_ARCHIVE_NAME: &str = "games_cache_v1.zip";
const CACHE_JSON_ENTRY: &str = "games_cache_v1.json";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize)]
struct GamesCacheV1 {
    schema_version: u32,
    mame_path: String,
    mame_size: u64,
    mame_mtime_secs: u64,
    mame_mtime_nanos: u32,
    catver_path: Option<PathBuf>,
    catver_size: u64,
    catver_mtime_secs: u64,
    catver_mtime_nanos: u32,
    games: Vec<Game>,
}

#[derive(Default)]
struct ParsedMachine {
    name: Option<String>,
    description: Option<String>,
    year: Option<String>,
    manufacturer: Option<String>,
    parent: Option<String>,
    rom_of: Option<String>,
    source_file: Option<String>,
    driver_name: Option<String>,
    driver_status: Option<String>,
    category: Option<String>,
    is_device: bool,
    is_bios: bool,
    cpus: Vec<ChipInfo>,
    audio_chips: Vec<ChipInfo>,
    displays: Vec<DisplayInfo>,
    required_disks: Vec<String>,
    optional_disks: Vec<String>,
    software_lists: Vec<String>,
}

pub struct GameScanner {
    mame_path: String,
    category_loader: Option<CategoryLoader>,
    catver_path: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
}

impl GameScanner {
    pub fn new(mame_path: &str) -> Self {
        Self {
            mame_path: mame_path.to_string(),
            category_loader: None,
            catver_path: None,
            cache_dir: None,
        }
    }

    /// Set the category loader for this scanner
    pub fn with_category_loader(mut self, loader: CategoryLoader) -> Self {
        self.category_loader = Some(loader);
        self
    }

    /// Set explicit `catver.ini` path for cache invalidation
    pub fn with_catver_path(mut self, path: Option<PathBuf>) -> Self {
        self.catver_path = path;
        self
    }

    /// Override cache directory (primarily for tests)
    pub fn with_cache_dir(mut self, dir: PathBuf) -> Self {
        self.cache_dir = Some(dir);
        self
    }

    /// Scan games from MAME using `-listxml` with automatic disk caching
    pub fn scan_games(&self) -> Result<Vec<Game>> {
        self.scan_games_with_options(false)
    }

    /// Scan games from MAME, optionally bypassing the on-disk cache
    pub fn scan_games_with_options(&self, force_rescan: bool) -> Result<Vec<Game>> {
        let mame_path_ref = Path::new(&self.mame_path);
        if !mame_path_ref.exists() {
            return Err(anyhow::anyhow!(
                "MAME executable not found at: {}",
                self.mame_path
            ));
        }

        let (mame_size, mame_mtime_secs, mame_mtime_nanos) = file_fingerprint(mame_path_ref)?;
        let (catver_path, catver_size, catver_mtime_secs, catver_mtime_nanos) =
            self.resolve_catver_fingerprint();

        let cache_file = self.cache_file_path();
        if !force_rescan
            && let Some(ref path) = cache_file
            && let Some(cached) = self.try_load_cache(
                path,
                mame_size,
                mame_mtime_secs,
                mame_mtime_nanos,
                &catver_path,
                catver_size,
                catver_mtime_secs,
                catver_mtime_nanos,
            )
        {
            return Ok(cached);
        }

        // MAME streams XML straight into quick_xml::Reader. rmame prints its catalog.
        let rmame = super::rmame::is_rmame(&self.mame_path);
        let list: &[&str] = if rmame {
            &super::rmame::LIST_GAMES
        } else {
            &["-listxml"]
        };
        let mut child = Command::new(&self.mame_path)
            .args(list)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to execute MAME")?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("Failed to capture the game list"))?;
        let stderr = child.stderr.take();

        let stderr_handle = std::thread::spawn(move || {
            let mut buf = String::new();
            if let Some(mut err) = stderr {
                let _ = err.read_to_string(&mut buf);
            }
            buf
        });

        let buf_reader = BufReader::with_capacity(256 * 1024, stdout);
        let parse_result = if rmame {
            self.parse_catalog(buf_reader)
        } else {
            self.parse_xml_reader(buf_reader)
        };

        let status = child.wait().context("Failed to wait for the game list")?;
        let stderr_text = stderr_handle.join().unwrap_or_default();

        if !status.success() {
            return Err(anyhow::anyhow!("Listing games failed: {}", stderr_text));
        }

        let games = parse_result?;

        if let Some(ref path) = cache_file {
            let payload = GamesCacheV1 {
                schema_version: CACHE_SCHEMA_VERSION,
                mame_path: self.mame_path.clone(),
                mame_size,
                mame_mtime_secs,
                mame_mtime_nanos,
                catver_path,
                catver_size,
                catver_mtime_secs,
                catver_mtime_nanos,
                games: games.clone(),
            };
            let _ = self.write_cache_atomic(path, &payload);
        }

        Ok(games)
    }

    fn cache_file_path(&self) -> Option<PathBuf> {
        self.cache_dir
            .clone()
            .or_else(|| dirs::cache_dir().map(|d| d.join("mameuix")))
            .map(|dir| dir.join(CACHE_ARCHIVE_NAME))
    }

    fn resolve_catver_fingerprint(&self) -> (Option<PathBuf>, u64, u64, u32) {
        if let Some(ref path) = self.catver_path {
            if let Ok((size, secs, nanos)) = file_fingerprint(path) {
                return (Some(path.clone()), size, secs, nanos);
            }
            return (Some(path.clone()), 0, 0, 0);
        }

        if let Some(meta) = self
            .category_loader
            .as_ref()
            .and_then(CategoryLoader::source_metadata)
        {
            return (
                Some(meta.source_path.clone()),
                meta.source_size,
                meta.source_mtime_secs,
                meta.source_mtime_nanos,
            );
        }

        (None, 0, 0, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_load_cache(
        &self,
        cache_path: &Path,
        mame_size: u64,
        mame_mtime_secs: u64,
        mame_mtime_nanos: u32,
        catver_path: &Option<PathBuf>,
        catver_size: u64,
        catver_mtime_secs: u64,
        catver_mtime_nanos: u32,
    ) -> Option<Vec<Game>> {
        let file = File::open(cache_path).ok()?;
        let mut archive = ZipArchive::new(BufReader::new(file)).ok()?;
        let entry = archive.by_name(CACHE_JSON_ENTRY).ok()?;
        let payload: GamesCacheV1 = serde_json::from_reader(BufReader::new(entry)).ok()?;

        if payload.schema_version != CACHE_SCHEMA_VERSION {
            return None;
        }
        if payload.mame_path != self.mame_path
            || payload.mame_size != mame_size
            || payload.mame_mtime_secs != mame_mtime_secs
            || payload.mame_mtime_nanos != mame_mtime_nanos
        {
            return None;
        }
        if &payload.catver_path != catver_path
            || payload.catver_size != catver_size
            || payload.catver_mtime_secs != catver_mtime_secs
            || payload.catver_mtime_nanos != catver_mtime_nanos
        {
            return None;
        }

        Some(payload.games)
    }

    fn write_cache_atomic(&self, cache_path: &Path, payload: &GamesCacheV1) -> Result<()> {
        let parent = cache_path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Invalid cache path"))?;
        fs::create_dir_all(parent)?;

        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!("{CACHE_ARCHIVE_NAME}.tmp.{}.{}", std::process::id(), seq);
        let tmp_path = parent.join(tmp_name);

        let write_result = (|| -> Result<()> {
            let file = File::create(&tmp_path)?;
            let buf_writer = BufWriter::new(file);
            let mut zip = ZipWriter::new(buf_writer);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file(CACHE_JSON_ENTRY, options)?;
            let mut entry_writer = BufWriter::new(&mut zip);
            serde_json::to_writer(&mut entry_writer, payload)?;
            entry_writer
                .into_inner()
                .map_err(|e| anyhow::anyhow!("Cache entry flush error: {e}"))?;
            let buf_writer = zip.finish()?;
            let file = buf_writer
                .into_inner()
                .map_err(|e| anyhow::anyhow!("Cache flush error: {e}"))?;
            let _ = file.sync_all();
            drop(file);
            fs::rename(&tmp_path, cache_path)?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }

        write_result
    }

    /// Read the catalog printed by `rmame games all --json`.
    fn parse_catalog(&self, reader: impl BufRead) -> Result<Vec<Game>> {
        use rmame_catalog::Support;
        let (_, games) = rmame_catalog::read(reader).map_err(anyhow::Error::msg)?;
        let chips = |kind: &str, chips: Vec<rmame_catalog::Chip>| {
            let info = chips.into_iter().map(|c| ChipInfo {
                chip_type: kind.into(),
                tag: c.role,
                name: c.name,
                clock: Some(c.hz.into()),
            });
            info.collect::<Vec<_>>()
        };
        let games = games.into_iter().filter_map(|g| {
            let status = match g.support {
                Support::Playable | Support::System => "good",
                Support::Partial => "imperfect",
                Support::BootOnly | Support::Blocked | Support::RomsOnly => "preliminary",
            };
            self.game_from_machine(ParsedMachine {
                name: Some(g.id),
                description: Some(g.title),
                year: Some(g.year),
                manufacturer: Some(g.maker),
                rom_of: g.parent.clone(),
                parent: g.parent,
                source_file: Some(g.board),
                driver_status: Some(status.into()),
                is_bios: g.support == Support::System,
                cpus: chips("cpu", g.processors),
                audio_chips: chips("audio", g.sound),
                displays: g
                    .displays
                    .into_iter()
                    .map(|d| DisplayInfo {
                        tag: String::new(),
                        display_type: "raster".into(),
                        rotate: d.rotation,
                        width: Some(d.width),
                        height: Some(d.height),
                        refresh: Some(d.refresh_hz),
                    })
                    .collect(),
                ..Default::default()
            })
        });
        Ok(games.collect())
    }

    /// Parse MAME `-listxml` output from a string (convenience wrapper around `parse_xml_reader`)
    pub fn parse_xml(&self, xml_str: &str) -> Result<Vec<Game>> {
        self.parse_xml_reader(Cursor::new(xml_str.as_bytes()))
    }

    /// Stream-parse MAME `-listxml` output from any `BufRead` source
    pub fn parse_xml_reader<R: BufRead>(&self, reader: R) -> Result<Vec<Game>> {
        let mut games = Vec::new();
        let mut xml_reader = Reader::from_reader(reader);

        let mut buf = Vec::new();
        let mut current_machine: Option<ParsedMachine> = None;

        loop {
            match xml_reader.read_event_into(&mut buf)? {
                Event::Start(event) if event.name().as_ref() == b"machine" => {
                    current_machine = Some(Self::machine_from_start(&event, &xml_reader)?);
                }
                Event::Start(event) => {
                    if let Some(machine) = current_machine.as_mut() {
                        match event.name().as_ref() {
                            b"description" => {
                                machine.description =
                                    Some(Self::read_text_unescaped(&mut xml_reader, event.name())?);
                            }
                            b"year" => {
                                machine.year =
                                    Some(Self::read_text_unescaped(&mut xml_reader, event.name())?);
                            }
                            b"manufacturer" => {
                                machine.manufacturer =
                                    Some(Self::read_text_unescaped(&mut xml_reader, event.name())?);
                            }
                            b"category" => {
                                machine.category =
                                    Some(Self::read_text_unescaped(&mut xml_reader, event.name())?);
                            }
                            b"driver" => Self::read_driver_attrs(machine, &event, &xml_reader)?,
                            b"disk" => Self::read_disk_attrs(machine, &event, &xml_reader)?,
                            b"chip" => Self::read_chip_attrs(machine, &event, &xml_reader)?,
                            b"display" => Self::read_display_attrs(machine, &event, &xml_reader)?,
                            b"softwarelist" => {
                                Self::read_softwarelist_attrs(machine, &event, &xml_reader)?;
                            }
                            _ => {}
                        }
                    }
                }
                Event::Empty(event) => {
                    if let Some(machine) = current_machine.as_mut() {
                        match event.name().as_ref() {
                            b"driver" => Self::read_driver_attrs(machine, &event, &xml_reader)?,
                            b"disk" => Self::read_disk_attrs(machine, &event, &xml_reader)?,
                            b"chip" => Self::read_chip_attrs(machine, &event, &xml_reader)?,
                            b"display" => Self::read_display_attrs(machine, &event, &xml_reader)?,
                            b"softwarelist" => {
                                Self::read_softwarelist_attrs(machine, &event, &xml_reader)?;
                            }
                            _ => {}
                        }
                    }
                }
                Event::End(event) if event.name().as_ref() == b"machine" => {
                    if let Some(machine) = current_machine.take()
                        && let Some(game) = self.game_from_machine(machine)
                    {
                        games.push(game);
                    }
                }
                Event::Eof => break,
                _ => {}
            }

            buf.clear();
        }

        Ok(games)
    }

    fn machine_from_start<R: BufRead>(
        event: &BytesStart<'_>,
        reader: &Reader<R>,
    ) -> Result<ParsedMachine> {
        Ok(ParsedMachine {
            name: Self::xml_attr(event, b"name", reader)?,
            parent: Self::xml_attr(event, b"cloneof", reader)?,
            rom_of: Self::xml_attr(event, b"romof", reader)?,
            source_file: Self::xml_attr(event, b"sourcefile", reader)?,
            is_device: Self::xml_attr(event, b"isdevice", reader)?.as_deref() == Some("yes"),
            is_bios: Self::xml_attr(event, b"isbios", reader)?.as_deref() == Some("yes"),
            ..Default::default()
        })
    }

    fn read_driver_attrs<R: BufRead>(
        machine: &mut ParsedMachine,
        event: &BytesStart<'_>,
        reader: &Reader<R>,
    ) -> Result<()> {
        if let Some(status) = Self::xml_attr(event, b"status", reader)? {
            machine.driver_status = Some(status);
        }
        if let Some(name) = Self::xml_attr(event, b"name", reader)? {
            machine.driver_name = Some(name);
        }
        Ok(())
    }

    fn read_disk_attrs<R: BufRead>(
        machine: &mut ParsedMachine,
        event: &BytesStart<'_>,
        reader: &Reader<R>,
    ) -> Result<()> {
        let Some(disk_name) = Self::xml_attr(event, b"name", reader)? else {
            return Ok(());
        };
        if disk_name.is_empty() {
            return Ok(());
        }

        let is_optional = Self::xml_attr(event, b"optional", reader)?.as_deref() == Some("yes");
        if is_optional {
            if !machine.optional_disks.contains(&disk_name) {
                machine.optional_disks.push(disk_name);
            }
        } else if !machine.required_disks.contains(&disk_name) {
            machine.required_disks.push(disk_name);
        }
        Ok(())
    }

    fn read_chip_attrs<R: BufRead>(
        machine: &mut ParsedMachine,
        event: &BytesStart<'_>,
        reader: &Reader<R>,
    ) -> Result<()> {
        let Some(chip_type) = Self::xml_attr(event, b"type", reader)? else {
            return Ok(());
        };
        let Some(name) = Self::xml_attr(event, b"name", reader)? else {
            return Ok(());
        };
        let tag = Self::xml_attr(event, b"tag", reader)?.unwrap_or_default();
        let clock = Self::xml_attr(event, b"clock", reader)?.and_then(|s| s.parse::<u64>().ok());

        let chip = ChipInfo {
            chip_type: chip_type.clone(),
            tag,
            name,
            clock,
        };

        match chip_type.as_str() {
            "cpu" => machine.cpus.push(chip),
            "audio" => machine.audio_chips.push(chip),
            _ => {}
        }

        Ok(())
    }

    fn read_display_attrs<R: BufRead>(
        machine: &mut ParsedMachine,
        event: &BytesStart<'_>,
        reader: &Reader<R>,
    ) -> Result<()> {
        let display_type =
            Self::xml_attr(event, b"type", reader)?.unwrap_or_else(|| "unknown".to_string());
        let tag = Self::xml_attr(event, b"tag", reader)?.unwrap_or_default();
        let rotate = Self::xml_attr(event, b"rotate", reader)?
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let width = Self::xml_attr(event, b"width", reader)?.and_then(|s| s.parse::<u32>().ok());
        let height = Self::xml_attr(event, b"height", reader)?.and_then(|s| s.parse::<u32>().ok());
        let refresh =
            Self::xml_attr(event, b"refresh", reader)?.and_then(|s| s.parse::<f64>().ok());

        machine.displays.push(DisplayInfo {
            tag,
            display_type,
            rotate,
            width,
            height,
            refresh,
        });

        Ok(())
    }

    fn read_softwarelist_attrs<R: BufRead>(
        machine: &mut ParsedMachine,
        event: &BytesStart<'_>,
        reader: &Reader<R>,
    ) -> Result<()> {
        if let Some(name) = Self::xml_attr(event, b"name", reader)?
            && !name.is_empty()
            && !machine.software_lists.contains(&name)
        {
            machine.software_lists.push(name);
        }
        Ok(())
    }

    fn xml_attr<R: BufRead>(
        event: &BytesStart<'_>,
        key: &[u8],
        reader: &Reader<R>,
    ) -> Result<Option<String>> {
        for attr in event.attributes().with_checks(false) {
            let attr = attr?;
            if attr.key.as_ref() == key {
                return Ok(Some(
                    attr.decode_and_unescape_value(reader.decoder())?
                        .into_owned(),
                ));
            }
        }
        Ok(None)
    }

    fn read_text_unescaped<R: BufRead>(
        reader: &mut Reader<R>,
        end: quick_xml::name::QName<'_>,
    ) -> Result<String> {
        let mut inner_buf = Vec::new();
        let mut out = String::new();
        let end_bytes = end.into_inner().to_vec();
        let mut depth = 1usize;

        loop {
            match reader.read_event_into(&mut inner_buf)? {
                Event::Start(_) => depth += 1,
                Event::End(e) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && e.name().as_ref() == end_bytes.as_slice() {
                        break;
                    }
                }
                Event::Text(t) => {
                    let decoded = reader.decoder().decode(t.as_ref())?;
                    out.push_str(&decoded);
                }
                Event::CData(c) => {
                    let decoded = reader.decoder().decode(c.as_ref())?;
                    out.push_str(&decoded);
                }
                Event::GeneralRef(r) => {
                    if let Some(ch) = r.resolve_char_ref()? {
                        out.push(ch);
                    } else {
                        let entity_name = reader.decoder().decode(r.as_ref())?;
                        if let Some(resolved) = quick_xml::escape::resolve_xml_entity(&entity_name)
                        {
                            out.push_str(resolved);
                        } else {
                            out.push('&');
                            out.push_str(&entity_name);
                            out.push(';');
                        }
                    }
                }
                Event::Eof => break,
                _ => {}
            }
            inner_buf.clear();
        }

        Ok(out.trim().to_string())
    }

    fn game_from_machine(&self, machine: ParsedMachine) -> Option<Game> {
        let name = machine.name?;
        let description = machine.description.unwrap_or_else(|| name.clone());
        let year = machine.year.unwrap_or_else(|| "????".to_string());
        let manufacturer = machine
            .manufacturer
            .unwrap_or_else(|| "Unknown".to_string());
        let source_file = machine.source_file.unwrap_or_else(|| "unknown".to_string());
        let parent = machine.parent;

        let requires_chd = !machine.required_disks.is_empty();
        let chd_name = machine.required_disks.first().cloned();

        Some(Game {
            name: name.clone(),
            description: description.clone(),
            manufacturer,
            year,
            driver: machine.driver_name.unwrap_or_else(|| {
                source_file
                    .trim_end_matches(".cpp")
                    .trim_end_matches(".c")
                    .to_string()
            }),
            driver_status: machine
                .driver_status
                .unwrap_or_else(|| "unknown".to_string()),
            status: crate::models::RomStatus::Unknown,
            parent: parent.clone(),
            category: self.category_for_game(
                &name,
                parent.as_deref(),
                machine.category.as_deref(),
                &description,
            ),
            play_count: 0,
            is_clone: parent.is_some(),
            is_device: machine.is_device,
            is_bios: machine.is_bios,
            controls: String::new(),
            requires_chd,
            chd_name,
            verification_status: None,
            cpus: machine.cpus,
            audio_chips: machine.audio_chips,
            displays: machine.displays,
            required_disks: machine.required_disks,
            optional_disks: machine.optional_disks,
            software_lists: machine.software_lists,
            rom_of: machine.rom_of,
        })
    }

    fn category_for_game(
        &self,
        game_name: &str,
        parent_name: Option<&str>,
        xml_category: Option<&str>,
        description: &str,
    ) -> String {
        if let Some(ref loader) = self.category_loader
            && let Some(category) = loader.get_category_with_parent(game_name, parent_name)
        {
            return category.to_string();
        }

        if let Some(category) = xml_category {
            return category.to_string();
        }

        Self::guess_category_from_description(description).unwrap_or_else(|| "Misc.".to_string())
    }

    fn guess_category_from_description(description: &str) -> Option<String> {
        let description = description.to_lowercase();

        if description.contains("poker") || description.contains("slot") {
            Some("Casino".to_string())
        } else if description.contains("mahjong") {
            Some("Mahjong".to_string())
        } else if description.contains("quiz") {
            Some("Quiz".to_string())
        } else if description.contains("puzzle") {
            Some("Puzzle".to_string())
        } else if description.contains("fighter") || description.contains("boxing") {
            Some("Fighter".to_string())
        } else if description.contains("shoot") || description.contains("gun") {
            Some("Shooter".to_string())
        } else if description.contains("drive") || description.contains("racing") {
            Some("Driving".to_string())
        } else {
            None
        }
    }

    /// Detect ROM set type based on collection analysis
    pub fn detect_rom_set_type(&self, games: &[Game]) -> RomSetType {
        if games.is_empty() {
            return RomSetType::Unknown;
        }

        let total_games = games.len();
        let parent_games = games.iter().filter(|g| !g.is_clone).count();
        let clone_games = total_games - parent_games;
        let clone_ratio = clone_games as f64 / total_games as f64;

        let mut clone_groups: HashMap<String, Vec<String>> = HashMap::new();
        for game in games {
            if game.is_clone
                && let Some(parent) = &game.parent
            {
                clone_groups
                    .entry(parent.clone())
                    .or_default()
                    .push(game.name.clone());
            }
        }

        let avg_clones_per_parent = if !clone_groups.is_empty() {
            clone_groups.values().map(Vec::len).sum::<usize>() as f64 / clone_groups.len() as f64
        } else {
            0.0
        };

        if clone_ratio > 0.4 && avg_clones_per_parent > 2.0 {
            RomSetType::NonMerged
        } else if clone_ratio > 0.2 && avg_clones_per_parent > 1.0 {
            RomSetType::Split
        } else if clone_ratio < 0.1 {
            RomSetType::Merged
        } else {
            RomSetType::Split
        }
    }
}

fn file_fingerprint(path: &Path) -> Result<(u64, u64, u32)> {
    let metadata = fs::metadata(path)?;
    let (secs, nanos) = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0));
    Ok((metadata.len(), secs, nanos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    fn write_mock_mame_script(script_path: &Path, body: &str) {
        let tmp_path = script_path.with_extension("sh.tmp");
        let mut writer = Command::new("/bin/sh")
            .arg("-c")
            .arg("cat > \"$1\" && chmod 755 \"$1\" && mv -f \"$1\" \"$2\"")
            .arg("sh")
            .arg(&tmp_path)
            .arg(script_path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writer
            .stdin
            .take()
            .unwrap()
            .write_all(body.as_bytes())
            .unwrap();
        assert!(writer.wait().unwrap().success());
    }

    #[test]
    fn parses_machine_xml_with_entities_clone_and_chd() {
        let xml = r#"
            <mame>
                <machine name="sf2ce" cloneof="sf2" romof="sf2" sourcefile="cps1.cpp">
                    <description>Street Fighter II&apos;: Champion Edition &amp; Extra</description>
                    <year>1992</year>
                    <manufacturer>Capcom &amp; Co.</manufacturer>
                    <driver status="good" name="cps1"/>
                    <disk name="sf2ce_disk" sha1="abc"/>
                </machine>
                <machine name="tomjerry" sourcefile="tom.cpp">
                    <description>Tom &amp; Jerry</description>
                    <year>1989</year>
                    <manufacturer>Atari</manufacturer>
                    <driver status="good"/>
                </machine>
            </mame>
        "#;

        let scanner = GameScanner::new("mame");
        let games = scanner.parse_xml(xml).unwrap();

        assert_eq!(games.len(), 2);
        let game = &games[0];
        assert_eq!(games[1].description, "Tom & Jerry");
        assert_eq!(game.name, "sf2ce");
        assert_eq!(
            game.description,
            "Street Fighter II': Champion Edition & Extra"
        );
        assert_eq!(game.manufacturer, "Capcom & Co.");
        assert_eq!(game.parent.as_deref(), Some("sf2"));
        assert_eq!(game.rom_of.as_deref(), Some("sf2"));
        assert_eq!(game.driver, "cps1");
        assert_eq!(game.driver_status, "good");
        assert!(game.is_clone);
        assert!(game.requires_chd);
        assert_eq!(game.chd_name.as_deref(), Some("sf2ce_disk"));
        assert_eq!(game.required_disks, vec!["sf2ce_disk"]);
        assert!(game.optional_disks.is_empty());
    }

    #[test]
    fn parses_multi_optional_disks_chips_displays_and_software_lists() {
        let xml = r#"
            <mame>
                <machine name="bm3" sourcefile="konami/bm3.cpp">
                    <description>beatmania III</description>
                    <year>2000</year>
                    <manufacturer>Konami</manufacturer>
                    <disk name="gc97201" sha1="111" optional="no"/>
                    <disk name="gc97202" sha1="222"/>
                    <disk name="gc97201" sha1="111"/>
                    <chip type="cpu" tag="maincpu" name="Pentium III" clock="700000000"/>
                    <chip type="audio" tag="speaker" name="Speaker"/>
                    <display tag="screen" type="raster" rotate="0" width="640" height="480" refresh="60.0"/>
                    <driver status="imperfect"/>
                </machine>
                <machine name="cubeqst" sourcefile="cinemat/cubeqst.cpp">
                    <description>Cube Quest</description>
                    <year>1983</year>
                    <manufacturer>Simutrek</manufacturer>
                    <disk name="cubeqst" sha1="333" optional="yes"/>
                    <display type="vector" refresh="61.5"/>
                    <driver status="good"/>
                </machine>
                <machine name="nes" sourcefile="nintendo/nes.cpp">
                    <description>Nintendo Entertainment System</description>
                    <year>1983</year>
                    <manufacturer>Nintendo</manufacturer>
                    <device type="harddisk"/>
                    <extension name="chd"/>
                    <softwarelist tag="cart" name="nes" status="original"/>
                    <softwarelist tag="famibox" name="famibox" status="compatible"/>
                    <driver status="good"/>
                </machine>
            </mame>
        "#;

        let scanner = GameScanner::new("mame");
        let games = scanner.parse_xml(xml).unwrap();
        assert_eq!(games.len(), 3);

        let bm3 = &games[0];
        assert!(bm3.requires_chd);
        assert_eq!(bm3.chd_name.as_deref(), Some("gc97201"));
        assert_eq!(bm3.required_disks, vec!["gc97201", "gc97202"]);
        assert!(bm3.optional_disks.is_empty());
        assert_eq!(bm3.cpus.len(), 1);
        assert_eq!(bm3.cpus[0].name, "Pentium III");
        assert_eq!(bm3.cpus[0].clock, Some(700_000_000));
        assert_eq!(bm3.audio_chips.len(), 1);
        assert_eq!(bm3.audio_chips[0].name, "Speaker");
        assert_eq!(bm3.audio_chips[0].clock, None);
        assert_eq!(bm3.displays.len(), 1);
        assert_eq!(bm3.displays[0].width, Some(640));
        assert_eq!(bm3.displays[0].height, Some(480));

        let cubeqst = &games[1];
        assert!(!cubeqst.requires_chd);
        assert_eq!(cubeqst.chd_name, None);
        assert!(cubeqst.required_disks.is_empty());
        assert_eq!(cubeqst.optional_disks, vec!["cubeqst"]);
        assert_eq!(cubeqst.displays[0].display_type, "vector");
        assert_eq!(cubeqst.displays[0].width, None);

        let nes = &games[2];
        assert!(!nes.requires_chd);
        assert_eq!(nes.software_lists, vec!["nes", "famibox"]);
    }

    #[test]
    fn disk_cache_hits_and_invalidates_on_mame_catver_and_force_rescan() {
        let dir = TempDir::new().unwrap();
        let cache_dir = dir.path().join("cache");
        let count_file = dir.path().join("invocations.txt");
        let mame_script = dir.path().join("mock_mame.sh");
        let catver_file = dir.path().join("catver.ini");

        fs::write(&catver_file, "[Category]\npacman=Maze\n").unwrap();

        let script_body = format!(
            "#!/bin/sh\necho x >> \"{}\"\ncat <<'EOF'\n<mame><machine name=\"pacman\" sourcefile=\"pac.cpp\"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status=\"good\"/></machine></mame>\nEOF\n",
            count_file.display()
        );
        write_mock_mame_script(&mame_script, &script_body);

        let loader = CategoryLoader::new(&catver_file).unwrap();
        let scanner = GameScanner::new(mame_script.to_str().unwrap())
            .with_category_loader(loader)
            .with_cache_dir(cache_dir.clone());

        // 1. Cold scan spawns mock MAME once
        let g1 = scanner.scan_games().unwrap();
        assert_eq!(g1.len(), 1);
        assert_eq!(g1[0].category, "Maze");
        assert_eq!(fs::read_to_string(&count_file).unwrap().lines().count(), 1);
        assert!(cache_dir.join(CACHE_ARCHIVE_NAME).is_file());

        // 2. Warm scan hits disk cache without spawning mock MAME
        let g2 = scanner.scan_games().unwrap();
        assert_eq!(g2.len(), 1);
        assert_eq!(fs::read_to_string(&count_file).unwrap().lines().count(), 1);

        // 3. force_rescan = true bypasses cache
        let g3 = scanner.scan_games_with_options(true).unwrap();
        assert_eq!(g3.len(), 1);
        assert_eq!(fs::read_to_string(&count_file).unwrap().lines().count(), 2);

        // 4. Changing catver.ini invalidates cache
        {
            let mut f = fs::OpenOptions::new()
                .append(true)
                .open(&catver_file)
                .unwrap();
            writeln!(f, "galaga=Shooter").unwrap();
        }
        let loader2 = CategoryLoader::new(&catver_file).unwrap();
        let scanner2 = GameScanner::new(mame_script.to_str().unwrap())
            .with_category_loader(loader2)
            .with_cache_dir(cache_dir.clone());
        let g4 = scanner2.scan_games().unwrap();
        assert_eq!(g4.len(), 1);
        assert_eq!(fs::read_to_string(&count_file).unwrap().lines().count(), 3);

        // 5. Changing MAME binary size/mtime invalidates cache
        write_mock_mame_script(&mame_script, &format!("{script_body}# touched\n"));
        let g5 = scanner2.scan_games().unwrap();
        assert_eq!(g5.len(), 1);
        assert_eq!(fs::read_to_string(&count_file).unwrap().lines().count(), 4);
    }

    #[test]
    fn rmame_catalog_becomes_the_same_game_list() {
        // Two lines printed by `rmame games all --json`.
        const GAMES: &str = include_str!("../../tests/fixtures/rmame-games.jsonl");
        let dir = TempDir::new().unwrap();
        let program = dir.path().join("rmame");
        let script = format!(
            "#!/bin/sh\n[ \"$*\" = 'games all --json' ] || exit 9\ncat <<'EOF'\n{GAMES}EOF\n"
        );
        write_mock_mame_script(&program, &script);
        let scanner = GameScanner::new(program.to_str().unwrap()).with_cache_dir(dir.path().into());
        let games = scanner.scan_games().unwrap();
        assert_eq!(games.len(), 2);
        let ket = games.iter().find(|g| g.name == "keta").unwrap();
        assert!(ket.is_clone && !ket.is_bios);
        assert_eq!(ket.parent.as_deref(), Some("ket"));
        assert_eq!(
            (ket.driver.as_str(), ket.driver_status.as_str()),
            ("IGS PGM", "good")
        );
        assert_eq!((ket.cpus.len(), ket.audio_chips.len()), (3, 1));
        let d = &ket.displays[0];
        assert_eq!((d.width, d.height, d.rotate), (Some(448), Some(224), 270));
        let kof = games.iter().find(|g| g.name == "kof98").unwrap();
        assert_eq!(kof.driver_status, "preliminary");
        assert_eq!(scanner.scan_games().unwrap().len(), 2);

        write_mock_mame_script(&program, "#!/bin/sh\necho '<mame></mame>'\n");
        assert!(scanner.scan_games().is_err());
    }

    #[test]
    fn streams_real_mame_listxml_and_caches_if_installed() {
        let mame_path = "/usr/bin/mame";
        if !Path::new(mame_path).is_file() {
            return;
        }

        // Fast targeted streaming check on specific machines using parse_xml_reader
        let output = Command::new(mame_path)
            .args(["-listxml", "pacman", "kinst", "cubeqst", "nes"])
            .output()
            .unwrap();
        assert!(output.status.success());

        let scanner = GameScanner::new(mame_path);
        let games = scanner
            .parse_xml_reader(Cursor::new(&output.stdout))
            .unwrap();
        assert!(games.len() >= 4);

        let pacman = games.iter().find(|g| g.name == "pacman").unwrap();
        assert_eq!(pacman.rom_of.as_deref(), Some("puckman"));
        assert!(!pacman.cpus.is_empty());
        assert!(!pacman.displays.is_empty());

        let kinst = games.iter().find(|g| g.name == "kinst").unwrap();
        assert!(kinst.requires_chd);
        assert!(!kinst.required_disks.is_empty());

        let cubeqst = games.iter().find(|g| g.name == "cubeqst").unwrap();
        assert!(!cubeqst.requires_chd);
        assert!(!cubeqst.optional_disks.is_empty());

        let nes = games.iter().find(|g| g.name == "nes").unwrap();
        assert!(!nes.software_lists.is_empty());
    }

    #[test]
    fn read_text_unescaped_handles_stray_end_tag_without_underflow() {
        let xml = b"<wrapper><description>Test </stray></description></wrapper>";
        let mut reader = Reader::from_reader(Cursor::new(&xml[..]));
        reader.config_mut().trim_text(false);
        reader.config_mut().check_end_names = false;
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf).unwrap() {
                Event::Start(e) if e.name().as_ref() == b"description" => {
                    let end = e.to_end().into_owned();
                    let text = GameScanner::read_text_unescaped(&mut reader, end.name()).unwrap();
                    assert_eq!(text, "Test");
                    break;
                }
                Event::Eof => panic!("expected <description>"),
                _ => {}
            }
            buf.clear();
        }
    }

    #[test]
    fn write_cache_atomic_round_trips_4000_games_quickly_with_exact_integrity() {
        let dir = TempDir::new().unwrap();
        let cache_dir = dir.path().join("cache");
        let cache_path = cache_dir.join(CACHE_ARCHIVE_NAME);
        let scanner = GameScanner::new("/mock/mame").with_cache_dir(cache_dir.clone());

        let games: Vec<Game> = (0..4000)
            .map(|i| {
                let is_clone = i % 3 == 0;
                let parent = is_clone.then(|| format!("parent_{}", i - (i % 3) + 1));
                Game {
                    name: format!("game_{i:04}"),
                    description: format!("Synthetic Game {i} & \"Special\""),
                    manufacturer: format!("Maker {}", i % 25),
                    year: format!("{}", 1980 + (i % 40)),
                    driver: format!("drv_{}", i % 50),
                    driver_status: if i % 5 == 0 {
                        "imperfect".to_string()
                    } else {
                        "good".to_string()
                    },
                    status: crate::models::RomStatus::Unknown,
                    parent: parent.clone(),
                    category: format!("Cat {}", i % 10),
                    play_count: i as u32,
                    is_clone,
                    is_device: false,
                    is_bios: i % 100 == 0,
                    controls: "joystick".to_string(),
                    requires_chd: i % 20 == 0,
                    chd_name: (i % 20 == 0).then(|| format!("disk_{i}")),
                    verification_status: None,
                    cpus: vec![ChipInfo {
                        chip_type: "cpu".to_string(),
                        tag: "maincpu".to_string(),
                        name: "Z80".to_string(),
                        clock: Some(3_072_000),
                    }],
                    audio_chips: vec![ChipInfo {
                        chip_type: "audio".to_string(),
                        tag: "sound".to_string(),
                        name: "YM2151".to_string(),
                        clock: Some(3_579_545),
                    }],
                    displays: vec![DisplayInfo {
                        tag: "screen".to_string(),
                        display_type: "raster".to_string(),
                        rotate: 90,
                        width: Some(320),
                        height: Some(240),
                        refresh: Some(60.0),
                    }],
                    required_disks: if i % 20 == 0 {
                        vec![format!("disk_{i}")]
                    } else {
                        Vec::new()
                    },
                    optional_disks: if i % 30 == 0 {
                        vec![format!("opt_{i}")]
                    } else {
                        Vec::new()
                    },
                    software_lists: if i % 50 == 0 {
                        vec![format!("sw_{i}")]
                    } else {
                        Vec::new()
                    },
                    rom_of: parent,
                }
            })
            .collect();

        let payload = GamesCacheV1 {
            schema_version: CACHE_SCHEMA_VERSION,
            mame_path: "/mock/mame".to_string(),
            mame_size: 123_456,
            mame_mtime_secs: 1_700_000_000,
            mame_mtime_nanos: 42,
            catver_path: Some(PathBuf::from("/mock/catver.ini")),
            catver_size: 9_876,
            catver_mtime_secs: 1_700_000_100,
            catver_mtime_nanos: 7,
            games: games.clone(),
        };

        let start = std::time::Instant::now();
        scanner.write_cache_atomic(&cache_path, &payload).unwrap();
        let write_elapsed = start.elapsed();
        assert!(
            write_elapsed < std::time::Duration::from_secs(5),
            "write_cache_atomic took too long: {write_elapsed:?}"
        );
        assert!(cache_path.is_file());

        // Verify no leftover temp files remain in cache_dir
        let entries: Vec<_> = fs::read_dir(&cache_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![CACHE_ARCHIVE_NAME.to_string()]);

        let loaded = scanner
            .try_load_cache(
                &cache_path,
                123_456,
                1_700_000_000,
                42,
                &Some(PathBuf::from("/mock/catver.ini")),
                9_876,
                1_700_000_100,
                7,
            )
            .expect("cache should load cleanly");

        assert_eq!(loaded.len(), games.len());
        for (actual, expected) in loaded.iter().zip(games.iter()) {
            assert_eq!(actual.name, expected.name);
            assert_eq!(actual.description, expected.description);
            assert_eq!(actual.manufacturer, expected.manufacturer);
            assert_eq!(actual.year, expected.year);
            assert_eq!(actual.driver, expected.driver);
            assert_eq!(actual.driver_status, expected.driver_status);
            assert_eq!(actual.status, expected.status);
            assert_eq!(actual.parent, expected.parent);
            assert_eq!(actual.category, expected.category);
            assert_eq!(actual.play_count, expected.play_count);
            assert_eq!(actual.is_clone, expected.is_clone);
            assert_eq!(actual.is_device, expected.is_device);
            assert_eq!(actual.is_bios, expected.is_bios);
            assert_eq!(actual.controls, expected.controls);
            assert_eq!(actual.requires_chd, expected.requires_chd);
            assert_eq!(actual.chd_name, expected.chd_name);
            assert_eq!(actual.verification_status, expected.verification_status);
            assert_eq!(actual.cpus, expected.cpus);
            assert_eq!(actual.audio_chips, expected.audio_chips);
            assert_eq!(actual.displays, expected.displays);
            assert_eq!(actual.required_disks, expected.required_disks);
            assert_eq!(actual.optional_disks, expected.optional_disks);
            assert_eq!(actual.software_lists, expected.software_lists);
            assert_eq!(actual.rom_of, expected.rom_of);
        }
    }
}
