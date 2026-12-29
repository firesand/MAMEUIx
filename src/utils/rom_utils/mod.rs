// src/utils/rom_utils/mod.rs
use crate::models::{Game, RomStatus};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use zip::ZipArchive;

#[derive(Debug, Clone)]
enum RomSource {
    Zip(PathBuf),
    SevenZip,
    UnpackedDir(PathBuf),
}

impl RomSource {
    fn priority(&self) -> u8 {
        match self {
            RomSource::Zip(_) => 3,
            RomSource::SevenZip => 2,
            RomSource::UnpackedDir(_) => 1,
        }
    }
}

pub struct RomLoader {
    rom_dirs: Vec<PathBuf>,
    assume_merged_sets: bool,
}

impl RomLoader {
    pub fn new(rom_dirs: Vec<PathBuf>) -> Self {
        Self {
            rom_dirs,
            assume_merged_sets: false,
        }
    }

    pub fn with_assume_merged_sets(mut self, assume_merged: bool) -> Self {
        self.assume_merged_sets = assume_merged;
        self
    }

    /// Load ROMs by scanning directories and matching against MAME metadata
    pub fn load_roms(&self, metadata: HashMap<String, Game>) -> Vec<Game> {
        self.match_roms_with_progress::<fn(usize, usize)>(metadata, None)
    }

    /// Load ROMs with progress callback for UI reporting
    pub fn load_roms_with_progress<F>(
        &self,
        metadata: HashMap<String, Game>,
        mut progress_callback: F,
    ) -> Vec<Game>
    where
        F: FnMut(usize, usize) + Send,
    {
        self.match_roms_with_progress(metadata, Some(&mut progress_callback))
    }

    fn match_roms_with_progress<F>(
        &self,
        metadata: HashMap<String, Game>,
        mut progress_callback: Option<&mut F>,
    ) -> Vec<Game>
    where
        F: FnMut(usize, usize) + Send,
    {
        if let Some(cb) = progress_callback.as_deref_mut() {
            let total_estimate = self.estimate_total_files();
            cb(0, total_estimate);
        }

        let (available_roms, available_chds) =
            self.scan_rom_sources(progress_callback.as_deref_mut());

        let mut zip_subdir_cache: HashMap<PathBuf, Option<HashSet<String>>> = HashMap::new();
        let total_games = metadata.len();
        let mut games = Vec::with_capacity(total_games);
        let mut processed = 0usize;

        for (game_name, mut game) in metadata {
            let rom_key = game_name.to_lowercase();
            let has_rom = available_roms.contains_key(&rom_key)
                || (self.assume_merged_sets
                    && self.has_merged_parent_rom(
                        &game,
                        &rom_key,
                        &available_roms,
                        &mut zip_subdir_cache,
                    ));

            game.status = if has_rom {
                Self::resolve_chd_status(&game, &available_chds)
            } else {
                RomStatus::Missing
            };

            games.push(game);

            processed += 1;
            if processed.is_multiple_of(1000)
                && let Some(cb) = progress_callback.as_deref_mut()
            {
                cb(processed, total_games);
            }
        }

        if let Some(cb) = progress_callback {
            cb(total_games, total_games);
        }

        games.sort_by(|a, b| a.description.cmp(&b.description));
        games
    }

    fn resolve_chd_status(game: &Game, available_chds: &HashMap<String, PathBuf>) -> RomStatus {
        if !game.required_disks.is_empty() {
            let all_present = game
                .required_disks
                .iter()
                .all(|disk| available_chds.contains_key(&disk.to_lowercase()));
            if all_present {
                RomStatus::Available
            } else {
                RomStatus::ChdMissing
            }
        } else if game.requires_chd {
            if let Some(chd_name) = &game.chd_name {
                if available_chds.contains_key(&chd_name.to_lowercase()) {
                    RomStatus::Available
                } else {
                    RomStatus::ChdMissing
                }
            } else {
                RomStatus::ChdRequired
            }
        } else {
            RomStatus::Available
        }
    }

    fn has_merged_parent_rom(
        &self,
        game: &Game,
        clone_key: &str,
        available_roms: &HashMap<String, RomSource>,
        zip_subdir_cache: &mut HashMap<PathBuf, Option<HashSet<String>>>,
    ) -> bool {
        let mut parent_candidates: Vec<&str> = Vec::with_capacity(2);
        if let Some(parent) = game.parent.as_deref()
            && !parent.is_empty()
            && !parent.eq_ignore_ascii_case(&game.name)
        {
            parent_candidates.push(parent);
        }
        if let Some(rom_of) = game.rom_of.as_deref()
            && !rom_of.is_empty()
            && !rom_of.eq_ignore_ascii_case(&game.name)
            && !parent_candidates
                .iter()
                .any(|p| p.eq_ignore_ascii_case(rom_of))
        {
            parent_candidates.push(rom_of);
        }

        for parent_name in parent_candidates {
            let parent_key = parent_name.to_lowercase();
            let Some(source) = available_roms.get(&parent_key) else {
                continue;
            };

            match source {
                RomSource::Zip(zip_path) => {
                    let subdirs = zip_subdir_cache
                        .entry(zip_path.clone())
                        .or_insert_with(|| Self::read_zip_clone_subdirs(zip_path));
                    if subdirs.as_ref().is_some_and(|set| set.contains(clone_key)) {
                        return true;
                    }
                }
                RomSource::UnpackedDir(parent_dir) => {
                    if Self::has_unpacked_clone_subdir(parent_dir, clone_key) {
                        return true;
                    }
                }
                RomSource::SevenZip => {
                    if game.is_clone || game.parent.is_some() {
                        return true;
                    }
                }
            }
        }

        false
    }

    fn read_zip_clone_subdirs(zip_path: &Path) -> Option<HashSet<String>> {
        let file = File::open(zip_path).ok()?;
        let archive = ZipArchive::new(BufReader::new(file)).ok()?;
        let mut subdirs = HashSet::new();
        // A name that can't be read is no clone folder.
        for name in archive.file_names().flatten() {
            let normalized = name.trim_start_matches("./").replace('\\', "/");
            if let Some((first, rest)) = normalized.split_once('/')
                && !first.is_empty()
                && !rest.is_empty()
            {
                subdirs.insert(first.to_lowercase());
            }
        }
        Some(subdirs)
    }

    fn has_unpacked_clone_subdir(parent_dir: &Path, clone_key: &str) -> bool {
        let Ok(entries) = std::fs::read_dir(parent_dir) else {
            return false;
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_dir()
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_lowercase() == clone_key)
                && Self::is_unpacked_rom_dir(&path)
            {
                return true;
            }
        }
        false
    }

    fn scan_rom_sources<F>(
        &self,
        mut progress_callback: Option<&mut F>,
    ) -> (HashMap<String, RomSource>, HashMap<String, PathBuf>)
    where
        F: FnMut(usize, usize) + Send,
    {
        let mut available_roms: HashMap<String, RomSource> = HashMap::new();
        let mut available_chds: HashMap<String, PathBuf> = HashMap::new();
        let mut scanned_entries = 0usize;

        for rom_dir in &self.rom_dirs {
            if !rom_dir.exists() || !rom_dir.is_dir() {
                continue;
            }

            for entry in WalkDir::new(rom_dir)
                .max_depth(3)
                .follow_links(true)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                let path = entry.path();

                if entry.depth() == 1 && path.is_dir() {
                    if Self::is_unpacked_rom_dir(path)
                        && let Some(dir_name) = path.file_name().and_then(|n| n.to_str())
                    {
                        Self::insert_rom_source(
                            &mut available_roms,
                            dir_name.to_lowercase(),
                            RomSource::UnpackedDir(path.to_path_buf()),
                        );
                    }
                    continue;
                }

                if !path.is_file() {
                    continue;
                }

                scanned_entries += 1;
                if scanned_entries.is_multiple_of(100)
                    && let Some(cb) = progress_callback.as_deref_mut()
                {
                    cb(scanned_entries, 0);
                }

                let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                    continue;
                };
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };

                let ext_lower = ext.to_ascii_lowercase();
                let key = stem.to_lowercase();
                match ext_lower.as_str() {
                    "chd" => {
                        available_chds.insert(key, path.to_path_buf());
                    }
                    "zip" => {
                        Self::insert_rom_source(
                            &mut available_roms,
                            key,
                            RomSource::Zip(path.to_path_buf()),
                        );
                    }
                    "7z" => {
                        Self::insert_rom_source(&mut available_roms, key, RomSource::SevenZip);
                    }
                    _ => {}
                }
            }
        }

        (available_roms, available_chds)
    }

    fn insert_rom_source(map: &mut HashMap<String, RomSource>, key: String, candidate: RomSource) {
        match map.get(&key) {
            Some(existing) if existing.priority() >= candidate.priority() => {}
            _ => {
                map.insert(key, candidate);
            }
        }
    }

    fn is_unpacked_rom_dir(dir: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.filter_map(|e| e.ok()).any(|entry| {
            let p = entry.path();
            if !p.is_file() {
                return false;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            !matches!(ext.as_deref(), Some("chd" | "zip" | "7z"))
        })
    }

    fn estimate_total_files(&self) -> usize {
        let mut estimate = 0;

        for rom_dir in &self.rom_dirs {
            if rom_dir.exists()
                && rom_dir.is_dir()
                && let Ok(entries) = std::fs::read_dir(rom_dir)
            {
                estimate += entries.count() * 2;
            }
        }

        estimate.max(1000)
    }
}

/// Debug helper for analyzing ROM directories
pub fn debug_rom_directories(rom_dirs: &[PathBuf]) {
    log::info!("=== ROM Directory Analysis ===");

    for (idx, dir) in rom_dirs.iter().enumerate() {
        log::info!("Directory {}: {}", idx + 1, dir.display());

        if !dir.exists() {
            log::error!("  Directory does not exist: {}", dir.display());
            continue;
        }

        if !dir.is_dir() {
            log::error!("  Path is not a directory: {}", dir.display());
            continue;
        }

        let mut extension_counts: HashMap<String, usize> = HashMap::new();
        let mut total_files = 0;
        let mut total_size = 0u64;

        for entry in WalkDir::new(dir)
            .max_depth(2)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_file() {
                total_files += 1;

                if let Ok(metadata) = entry.metadata() {
                    total_size += metadata.len();
                }

                if let Some(ext) = entry.path().extension() {
                    if let Some(ext_str) = ext.to_str() {
                        *extension_counts.entry(ext_str.to_lowercase()).or_insert(0) += 1;
                    }
                } else {
                    *extension_counts
                        .entry("(no extension)".to_string())
                        .or_insert(0) += 1;
                }
            }
        }

        log::info!(
            "  Total files: {}, Total size: {:.2} GB",
            total_files,
            total_size as f64 / 1_073_741_824.0
        );

        let mut ext_vec: Vec<_> = extension_counts.iter().collect();
        ext_vec.sort_by(|a, b| b.1.cmp(a.1));

        for (ext, count) in ext_vec.iter().take(10) {
            log::debug!("    .{}: {} files", ext, count);
        }

        let rom_count = extension_counts.get("zip").unwrap_or(&0)
            + extension_counts.get("7z").unwrap_or(&0)
            + extension_counts.get("chd").unwrap_or(&0);

        log::info!("  Likely ROM files: {}", rom_count);

        if rom_count == 0 {
            log::warn!("  No common ROM file types found (.zip, .7z, or .chd)");
        }
    }

    log::info!("=== End of ROM Directory Analysis ===");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;
    use zip::CompressionMethod;
    use zip::write::SimpleFileOptions;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, data) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    fn make_game(name: &str) -> Game {
        Game {
            name: name.to_string(),
            description: name.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn unpacked_rom_dir_detected_while_chd_only_dir_stays_missing() {
        let dir = TempDir::new().unwrap();

        // Unpacked ROM folder
        let galaga_dir = dir.path().join("galaga");
        std::fs::create_dir_all(&galaga_dir).unwrap();
        std::fs::write(galaga_dir.join("galaga.bin"), b"GAL").unwrap();

        // CHD-only folder without bm3.zip
        let bm3_dir = dir.path().join("bm3");
        std::fs::create_dir_all(&bm3_dir).unwrap();
        std::fs::write(bm3_dir.join("gc97201.chd"), b"MComprHD").unwrap();

        let mut meta = HashMap::new();
        meta.insert("galaga".to_string(), make_game("galaga"));
        let mut bm3 = make_game("bm3");
        bm3.requires_chd = true;
        bm3.required_disks = vec!["gc97201".to_string()];
        meta.insert("bm3".to_string(), bm3);

        let loader = RomLoader::new(vec![dir.path().to_path_buf()]);
        let loaded = loader.load_roms(meta);

        let galaga = loaded.iter().find(|g| g.name == "galaga").unwrap();
        assert_eq!(galaga.status, RomStatus::Available);

        let bm3_out = loaded.iter().find(|g| g.name == "bm3").unwrap();
        assert_eq!(bm3_out.status, RomStatus::Missing);
    }

    #[test]
    fn merged_parent_zip_makes_clone_available_when_enabled() {
        let dir = TempDir::new().unwrap();
        write_zip(
            &dir.path().join("puckman.zip"),
            &[("pm1_prg1.6e", b"PARENT"), ("pacman/pacman.6e", b"CLONE")],
        );

        let mut meta = HashMap::new();
        meta.insert("puckman".to_string(), make_game("puckman"));
        let mut pacman = make_game("pacman");
        pacman.parent = Some("puckman".to_string());
        pacman.rom_of = Some("puckman".to_string());
        pacman.is_clone = true;
        meta.insert("pacman".to_string(), pacman);

        let split_loader = RomLoader::new(vec![dir.path().to_path_buf()]);
        let split_games = split_loader.load_roms(meta.clone());
        assert_eq!(
            split_games
                .iter()
                .find(|g| g.name == "pacman")
                .unwrap()
                .status,
            RomStatus::Missing
        );

        let merged_loader =
            RomLoader::new(vec![dir.path().to_path_buf()]).with_assume_merged_sets(true);
        let merged_games = merged_loader.load_roms(meta.clone());
        assert_eq!(
            merged_games
                .iter()
                .find(|g| g.name == "pacman")
                .unwrap()
                .status,
            RomStatus::Available
        );

        // Unpacked merged parent folder (<parent>/<clone>/rom.bin) + 7z merged parent
        let unpacked_dir = TempDir::new().unwrap();
        let puckman_unpacked = unpacked_dir.path().join("puckman");
        std::fs::create_dir_all(puckman_unpacked.join("pacman")).unwrap();
        std::fs::write(puckman_unpacked.join("pm1.6e"), b"P").unwrap();
        std::fs::write(puckman_unpacked.join("pacman").join("pacman.6e"), b"C").unwrap();

        let unpacked_merged =
            RomLoader::new(vec![unpacked_dir.path().to_path_buf()]).with_assume_merged_sets(true);
        let unpacked_out = unpacked_merged.load_roms(meta.clone());
        assert_eq!(
            unpacked_out
                .iter()
                .find(|g| g.name == "pacman")
                .unwrap()
                .status,
            RomStatus::Available
        );

        let sevenzip_dir = TempDir::new().unwrap();
        std::fs::write(sevenzip_dir.path().join("puckman.7z"), b"7z").unwrap();
        let sevenzip_merged =
            RomLoader::new(vec![sevenzip_dir.path().to_path_buf()]).with_assume_merged_sets(true);
        let sevenzip_out = sevenzip_merged.load_roms(meta);
        assert_eq!(
            sevenzip_out
                .iter()
                .find(|g| g.name == "pacman")
                .unwrap()
                .status,
            RomStatus::Available
        );
    }

    #[test]
    fn multi_chd_requires_all_disks_and_optional_disks_do_not_fail() {
        let dir = TempDir::new().unwrap();
        write_zip(&dir.path().join("bm3.zip"), &[("bm3.bin", b"BM3")]);
        write_zip(&dir.path().join("cubeqst.zip"), &[("cq.bin", b"CQ")]);

        let bm3_dir = dir.path().join("bm3");
        std::fs::create_dir_all(&bm3_dir).unwrap();
        std::fs::write(bm3_dir.join("gc97201.chd"), b"CHD1").unwrap();

        let mut meta = HashMap::new();
        let mut bm3 = make_game("bm3");
        bm3.requires_chd = true;
        bm3.chd_name = Some("gc97201".to_string());
        bm3.required_disks = vec!["gc97201".to_string(), "gc97202".to_string()];
        meta.insert("bm3".to_string(), bm3);

        let mut cubeqst = make_game("cubeqst");
        cubeqst.requires_chd = false;
        cubeqst.optional_disks = vec!["cubeqst".to_string()];
        meta.insert("cubeqst".to_string(), cubeqst);

        let loader = RomLoader::new(vec![dir.path().to_path_buf()]);

        // Missing second CHD -> ChdMissing; optional disk -> Available
        let partial = loader.load_roms(meta.clone());
        assert_eq!(
            partial.iter().find(|g| g.name == "bm3").unwrap().status,
            RomStatus::ChdMissing
        );
        assert_eq!(
            partial.iter().find(|g| g.name == "cubeqst").unwrap().status,
            RomStatus::Available
        );

        // Add second CHD -> Available
        std::fs::write(bm3_dir.join("gc97202.chd"), b"CHD2").unwrap();
        let complete = loader.load_roms(meta);
        assert_eq!(
            complete.iter().find(|g| g.name == "bm3").unwrap().status,
            RomStatus::Available
        );
    }
}
