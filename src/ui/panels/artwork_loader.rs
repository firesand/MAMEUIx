// src/ui/artwork_loader.rs
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::SystemTime;
use zip::ZipArchive;

const DEFAULT_MAX_CACHED_TEXTURES: usize = 128;
pub const MAX_ARTWORK_ZIP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];

struct CachedTexture {
    handle: egui::TextureHandle,
    last_used: u64,
}

struct DecodedArtwork {
    cache_key: String,
    artwork_type: ArtworkType,
    generation: u64,
    rgba: Option<(u32, u32, Vec<u8>)>,
}

#[derive(Clone, Debug)]
struct CachedZipIndex {
    len: u64,
    modified: Option<SystemTime>,
    /// Lowercase normalized relative path -> exact ZIP entry name
    by_rel_lower: HashMap<String, String>,
    /// Lowercase basename -> exact ZIP entry names
    by_basename_lower: HashMap<String, Vec<String>>,
    /// Lowercase parent folder name -> exact ZIP entry names inside that folder
    by_parent_dir_lower: HashMap<String, Vec<String>>,
}

pub struct ArtworkLoader {
    texture_cache: HashMap<String, CachedTexture>,
    miss_cache: HashSet<String>,
    in_flight: HashSet<String>,
    access_seq: u64,
    max_cached_textures: usize,
    generations: [u64; 6],
    thread_pool: Option<rayon::ThreadPool>,
    result_tx: mpsc::Sender<DecodedArtwork>,
    result_rx: mpsc::Receiver<DecodedArtwork>,
    zip_indexes: Arc<Mutex<HashMap<PathBuf, CachedZipIndex>>>,
    last_search_paths: [Option<PathBuf>; 6],
}

impl ArtworkLoader {
    pub fn new() -> Self {
        Self::with_max_cached_textures(DEFAULT_MAX_CACHED_TEXTURES)
    }

    pub fn with_max_cached_textures(max_cached_textures: usize) -> Self {
        let (result_tx, result_rx) = mpsc::channel();
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(2, 4);
        let thread_pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("artwork-loader-{}", i))
            .build()
            .ok();

        Self {
            texture_cache: HashMap::new(),
            miss_cache: HashSet::new(),
            in_flight: HashSet::new(),
            access_seq: 0,
            max_cached_textures: max_cached_textures.max(1),
            generations: [0; 6],
            thread_pool,
            result_tx,
            result_rx,
            zip_indexes: Arc::new(Mutex::new(HashMap::new())),
            last_search_paths: Default::default(),
        }
    }

    pub fn cached_texture_count(&self) -> usize {
        self.texture_cache.len()
    }

    pub fn is_pending(&self, game_name: &str, artwork_type: ArtworkType) -> bool {
        let cache_key = Self::cache_key(game_name, artwork_type);
        self.in_flight.contains(&cache_key)
    }

    pub fn is_missed(&self, game_name: &str, artwork_type: ArtworkType) -> bool {
        let cache_key = Self::cache_key(game_name, artwork_type);
        self.miss_cache.contains(&cache_key)
    }

    fn cache_key(game_name: &str, artwork_type: ArtworkType) -> String {
        format!("{}-{:?}", game_name, artwork_type)
    }

    fn configured_path(
        artwork_type: ArtworkType,
        config: &crate::models::config::AppConfig,
    ) -> Option<&PathBuf> {
        match artwork_type {
            ArtworkType::Screenshot => config.snap_path.as_ref(),
            ArtworkType::Cabinet => config.cabinet_path.as_ref(),
            ArtworkType::Marquee => config.marquee_path.as_ref(),
            ArtworkType::Title => config.title_path.as_ref(),
            ArtworkType::Flyer => config.flyer_path.as_ref(),
            ArtworkType::Pcb => config.pcb_path.as_ref(),
        }
    }

    fn invalidate_type_if_path_changed(
        &mut self,
        artwork_type: ArtworkType,
        current_path: Option<&PathBuf>,
    ) {
        let idx = artwork_type.as_index();
        if self.last_search_paths[idx].as_ref() != current_path {
            self.last_search_paths[idx] = current_path.cloned();
            let suffix = format!("-{:?}", artwork_type);
            self.miss_cache.retain(|k| !k.ends_with(&suffix));
            self.texture_cache.retain(|k, _| !k.ends_with(&suffix));
            self.in_flight.retain(|k| !k.ends_with(&suffix));
            self.generations[idx] = self.generations[idx].wrapping_add(1);
        }
    }

    fn drain_results(&mut self, ctx: &egui::Context) {
        let max_side = ctx.input(|i| i.max_texture_side).max(1);
        while let Ok(decoded) = self.result_rx.try_recv() {
            if decoded.generation != self.generations[decoded.artwork_type.as_index()] {
                continue;
            }

            self.in_flight.remove(&decoded.cache_key);

            if let Some((width, height, pixels)) = decoded.rgba {
                let w = width as usize;
                let h = height as usize;
                let expected_len = w.checked_mul(h).and_then(|n| n.checked_mul(4));
                if w == 0
                    || h == 0
                    || w > max_side
                    || h > max_side
                    || expected_len != Some(pixels.len())
                {
                    log::warn!(
                        "Rejecting invalid/oversized artwork '{}' ({}x{}, {} bytes; max_texture_side={})",
                        decoded.cache_key,
                        width,
                        height,
                        pixels.len(),
                        max_side
                    );
                    self.miss_cache.insert(decoded.cache_key);
                    continue;
                }
                let color_image = egui::ColorImage::from_rgba_unmultiplied([w, h], &pixels);
                let texture = ctx.load_texture(
                    decoded.cache_key.clone(),
                    color_image,
                    egui::TextureOptions::default(),
                );
                self.miss_cache.remove(&decoded.cache_key);
                self.access_seq = self.access_seq.wrapping_add(1);
                self.texture_cache.insert(
                    decoded.cache_key,
                    CachedTexture {
                        handle: texture,
                        last_used: self.access_seq,
                    },
                );
                self.evict_lru_if_needed();
            } else {
                self.miss_cache.insert(decoded.cache_key);
            }
        }
    }

    fn evict_lru_if_needed(&mut self) {
        while self.texture_cache.len() > self.max_cached_textures {
            let Some(oldest_key) = self
                .texture_cache
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.texture_cache.remove(&oldest_key);
        }
    }

    /// Load artwork for a game asynchronously; returns cached texture immediately if available.
    pub fn load_artwork(
        &mut self,
        ctx: &egui::Context,
        game_name: &str,
        artwork_type: ArtworkType,
        config: &crate::models::config::AppConfig,
    ) -> Option<egui::TextureHandle> {
        let configured = Self::configured_path(artwork_type, config).cloned();
        self.invalidate_type_if_path_changed(artwork_type, configured.as_ref());

        // Drain any completed worker decodes first
        self.drain_results(ctx);

        let cache_key = Self::cache_key(game_name, artwork_type);

        // Cache hit -> bump LRU sequence
        if let Some(entry) = self.texture_cache.get_mut(&cache_key) {
            self.access_seq = self.access_seq.wrapping_add(1);
            entry.last_used = self.access_seq;
            return Some(entry.handle.clone());
        }

        if self.miss_cache.contains(&cache_key) || self.in_flight.contains(&cache_key) {
            return None;
        }

        let search_path = configured?;

        // Check whether either the configured path or a sibling `<dir>.zip` exists
        let packed_candidates = Self::packed_zip_candidates(&search_path, artwork_type);
        if !search_path.exists() && packed_candidates.is_empty() {
            self.miss_cache.insert(cache_key);
            return None;
        }

        self.in_flight.insert(cache_key.clone());

        let tx = self.result_tx.clone();
        let ctx_clone = ctx.clone();
        let game_name_owned = game_name.to_string();
        let generation = self.generations[artwork_type.as_index()];
        let zip_indexes = Arc::clone(&self.zip_indexes);
        let max_side = ctx.input(|i| i.max_texture_side).max(1) as u32;

        let job = move || {
            let rgba = Self::load_and_decode_artwork(
                &game_name_owned,
                &search_path,
                artwork_type,
                &packed_candidates,
                &zip_indexes,
                max_side,
            );
            let _ = tx.send(DecodedArtwork {
                cache_key,
                artwork_type,
                generation,
                rgba,
            });
            ctx_clone.request_repaint();
        };

        if let Some(pool) = &self.thread_pool {
            pool.spawn(job);
        } else {
            std::thread::spawn(job);
        }

        None
    }

    fn packed_zip_names(artwork_type: ArtworkType) -> &'static [&'static str] {
        match artwork_type {
            ArtworkType::Screenshot => &["snap.zip", "snaps.zip", "snapshot.zip", "snapshots.zip"],
            ArtworkType::Title => &["titles.zip", "title.zip"],
            ArtworkType::Flyer => &["flyers.zip", "flyer.zip"],
            ArtworkType::Cabinet => &["cabinet.zip", "cabinets.zip"],
            ArtworkType::Marquee => &["marquee.zip", "marquees.zip"],
            ArtworkType::Pcb => &["pcb.zip", "pcbs.zip"],
        }
    }

    fn packed_zip_candidates(search_path: &Path, artwork_type: ArtworkType) -> Vec<PathBuf> {
        let mut candidates = Vec::new();

        if search_path.is_file()
            && search_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            candidates.push(search_path.to_path_buf());
            return candidates;
        }

        if search_path.is_dir() {
            for zip_name in Self::packed_zip_names(artwork_type) {
                let candidate = search_path.join(zip_name);
                if candidate.is_file() {
                    candidates.push(candidate);
                }
            }
        } else if search_path.extension().is_none() {
            let sibling_zip = search_path.with_extension("zip");
            if sibling_zip.is_file() {
                candidates.push(sibling_zip);
            }
        }

        candidates
    }

    fn is_supported_image_name(name_lower: &str) -> bool {
        IMAGE_EXTENSIONS
            .iter()
            .any(|ext| name_lower.ends_with(&format!(".{}", ext)))
    }

    fn build_zip_index(zip_path: &Path) -> Option<CachedZipIndex> {
        let meta = std::fs::metadata(zip_path).ok()?;
        let len = meta.len();
        let modified = meta.modified().ok();

        let file = File::open(zip_path).ok()?;
        let archive = ZipArchive::new(BufReader::new(file)).ok()?;

        let mut by_rel_lower = HashMap::new();
        let mut by_basename_lower: HashMap<String, Vec<String>> = HashMap::new();
        let mut by_parent_dir_lower: HashMap<String, Vec<String>> = HashMap::new();

        for entry_name in archive.file_names() {
            let normalized = entry_name.replace('\\', "/");
            if normalized.ends_with('/') {
                continue;
            }
            let lower = normalized.to_lowercase();
            if !Self::is_supported_image_name(&lower) {
                continue;
            }

            by_rel_lower
                .entry(lower.clone())
                .or_insert_with(|| entry_name.to_string());

            let parts: Vec<&str> = lower.split('/').collect();
            if let Some(base) = parts.last() {
                by_basename_lower
                    .entry((*base).to_string())
                    .or_default()
                    .push(entry_name.to_string());
            }
            if parts.len() >= 2 {
                let parent_dir = parts[parts.len() - 2];
                if !parent_dir.is_empty() {
                    by_parent_dir_lower
                        .entry(parent_dir.to_string())
                        .or_default()
                        .push(entry_name.to_string());
                }
            }
        }

        Some(CachedZipIndex {
            len,
            modified,
            by_rel_lower,
            by_basename_lower,
            by_parent_dir_lower,
        })
    }

    fn get_or_build_zip_index(
        zip_path: &Path,
        zip_indexes: &Arc<Mutex<HashMap<PathBuf, CachedZipIndex>>>,
    ) -> Option<CachedZipIndex> {
        let meta = std::fs::metadata(zip_path).ok()?;
        let len = meta.len();
        let modified = meta.modified().ok();

        if let Ok(guard) = zip_indexes.lock()
            && let Some(cached) = guard.get(zip_path)
            && cached.len == len
            && cached.modified == modified
        {
            return Some(cached.clone());
        }

        let built = Self::build_zip_index(zip_path)?;
        if let Ok(mut guard) = zip_indexes.lock() {
            guard.insert(zip_path.to_path_buf(), built.clone());
        }
        Some(built)
    }

    fn select_entry_from_packed_index<'a>(
        index: &'a CachedZipIndex,
        game_name: &str,
        artwork_type: ArtworkType,
    ) -> Option<&'a str> {
        let game_lower = game_name.to_lowercase();

        // 1. Direct `<game_name>.<ext>` at root or in any subfolder
        for ext in IMAGE_EXTENSIONS {
            let filename = format!("{}.{}", game_lower, ext);
            if let Some(exact) = index.by_rel_lower.get(&filename) {
                return Some(exact.as_str());
            }
            if let Some(matches) = index.by_basename_lower.get(&filename)
                && let Some(first) = matches.first()
            {
                return Some(first.as_str());
            }
        }

        // 2. Folder `<game_name>/...` (e.g. `pacman/0000.png` or `snap/pacman/0001.png`)
        if let Some(folder_entries) = index.by_parent_dir_lower.get(&game_lower) {
            // Prefer highest numbered snapshot (0000.png, 0001.png, ...) for Screenshots
            if artwork_type == ArtworkType::Screenshot {
                let mut best_numbered: Option<(u32, &str)> = None;
                for entry in folder_entries {
                    let norm = entry.replace('\\', "/");
                    let base = norm.rsplit('/').next().unwrap_or(&norm);
                    if let Some(stem) = base
                        .strip_suffix(".png")
                        .or_else(|| base.strip_suffix(".PNG"))
                        && let Ok(num) = stem.parse::<u32>()
                        && best_numbered.is_none_or(|(best_num, _)| num > best_num)
                    {
                        best_numbered = Some((num, entry.as_str()));
                    }
                }
                if let Some((_, entry)) = best_numbered {
                    return Some(entry);
                }
            }

            if let Some(first) = folder_entries.first() {
                return Some(first.as_str());
            }
        }

        None
    }

    fn read_bounded_zip_entry(
        entry: zip::read::ZipFile<'_, BufReader<File>>,
        zip_path: &Path,
        entry_name: &str,
    ) -> Option<Vec<u8>> {
        let declared_size = entry.size();
        if declared_size > MAX_ARTWORK_ZIP_ENTRY_BYTES {
            log::warn!(
                "Skipping oversized artwork ZIP entry '{}' in {:?} ({} bytes > {} byte cap)",
                entry_name,
                zip_path,
                declared_size,
                MAX_ARTWORK_ZIP_ENTRY_BYTES
            );
            return None;
        }
        let mut buffer = Vec::with_capacity(declared_size as usize);
        let mut limited = entry.take(MAX_ARTWORK_ZIP_ENTRY_BYTES + 1);
        limited.read_to_end(&mut buffer).ok()?;
        if buffer.len() as u64 > MAX_ARTWORK_ZIP_ENTRY_BYTES {
            log::warn!(
                "Skipping oversized artwork ZIP entry '{}' in {:?} (decompressed size exceeded {} byte cap)",
                entry_name,
                zip_path,
                MAX_ARTWORK_ZIP_ENTRY_BYTES
            );
            return None;
        }
        Some(buffer)
    }

    fn read_zip_entry(zip_path: &Path, entry_name: &str) -> Option<Vec<u8>> {
        let file = File::open(zip_path).ok()?;
        let mut archive = ZipArchive::new(BufReader::new(file)).ok()?;
        let entry = archive.by_name(entry_name).ok()?;
        Self::read_bounded_zip_entry(entry, zip_path, entry_name)
    }

    fn load_and_decode_artwork(
        game_name: &str,
        search_path: &Path,
        artwork_type: ArtworkType,
        packed_candidates: &[PathBuf],
        zip_indexes: &Arc<Mutex<HashMap<PathBuf, CachedZipIndex>>>,
        max_side: u32,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let image_bytes = Self::find_image_bytes(
            game_name,
            search_path,
            artwork_type,
            packed_candidates,
            zip_indexes,
        )?;
        let image = image::load_from_memory(&image_bytes).ok()?;
        let max_side = max_side.max(1);
        let orig_w = image.width();
        let orig_h = image.height();
        if orig_w == 0 || orig_h == 0 {
            return None;
        }
        let image = if orig_w > max_side || orig_h > max_side {
            let resized = image.resize(max_side, max_side, image::imageops::FilterType::Triangle);
            if resized.width() == 0 || resized.height() == 0 {
                let scale = (max_side as f64 / orig_w as f64).min(max_side as f64 / orig_h as f64);
                let new_w = ((orig_w as f64 * scale).round() as u32).clamp(1, max_side);
                let new_h = ((orig_h as f64 * scale).round() as u32).clamp(1, max_side);
                image.resize_exact(new_w, new_h, image::imageops::FilterType::Triangle)
            } else {
                resized
            }
        } else {
            image
        };
        let rgba_image = image.to_rgba8();
        let width = rgba_image.width();
        let height = rgba_image.height();
        if width == 0 || height == 0 || width > max_side || height > max_side {
            return None;
        }
        Some((width, height, rgba_image.into_raw()))
    }

    fn find_image_bytes(
        game_name: &str,
        search_path: &Path,
        artwork_type: ArtworkType,
        packed_candidates: &[PathBuf],
        zip_indexes: &Arc<Mutex<HashMap<PathBuf, CachedZipIndex>>>,
    ) -> Option<Vec<u8>> {
        if search_path.is_dir() {
            // 1. Per-game ZIP file `<dir>/<game_name>.zip`
            let zip_path = search_path.join(format!("{}.zip", game_name));
            if zip_path.is_file()
                && let Some(bytes) = Self::extract_from_per_game_zip(&zip_path, game_name)
            {
                return Some(bytes);
            }

            // 2. Loose image files `<dir>/<game_name>.<ext>`
            for ext in IMAGE_EXTENSIONS {
                let image_path = search_path.join(format!("{}.{}", game_name, ext));
                if image_path.is_file()
                    && let Ok(bytes) = std::fs::read(&image_path)
                {
                    return Some(bytes);
                }
            }

            // 3. Screenshot subdirectory `<dir>/<game_name>/...`
            if artwork_type == ArtworkType::Screenshot {
                let game_subdir = search_path.join(game_name);
                if game_subdir.is_dir() {
                    for ext in IMAGE_EXTENSIONS {
                        let image_path = game_subdir.join(format!("{}.{}", game_name, ext));
                        if image_path.is_file()
                            && let Ok(bytes) = std::fs::read(&image_path)
                        {
                            return Some(bytes);
                        }
                    }

                    if let Ok(entries) = std::fs::read_dir(&game_subdir) {
                        let mut numbered_files: Vec<(u32, PathBuf)> = Vec::new();
                        for entry in entries.flatten() {
                            if let Some(file_name) = entry.file_name().to_str()
                                && let Some(num_part) = file_name
                                    .strip_suffix(".png")
                                    .or_else(|| file_name.strip_suffix(".PNG"))
                                && let Ok(num) = num_part.parse::<u32>()
                            {
                                numbered_files.push((num, entry.path()));
                            }
                        }
                        numbered_files.sort_by_key(|a| std::cmp::Reverse(a.0));
                        if let Some((_, path)) = numbered_files.first()
                            && let Ok(bytes) = std::fs::read(path)
                        {
                            return Some(bytes);
                        }
                    }
                }
            }
        }

        // 4. Packed artwork archives (`snap.zip`, `titles.zip`, `flyers.zip`, `cabinet.zip`, etc.)
        for zip_path in packed_candidates {
            if let Some(index) = Self::get_or_build_zip_index(zip_path, zip_indexes)
                && let Some(entry_name) =
                    Self::select_entry_from_packed_index(&index, game_name, artwork_type)
                && let Some(bytes) = Self::read_zip_entry(zip_path, entry_name)
            {
                return Some(bytes);
            }
        }

        None
    }

    /// Extract image from a per-game ZIP file
    fn extract_from_per_game_zip(zip_path: &Path, game_name: &str) -> Option<Vec<u8>> {
        let file = File::open(zip_path).ok()?;
        let mut archive = ZipArchive::new(BufReader::new(file)).ok()?;
        let archive_len = archive.len();
        let game_lower = game_name.to_lowercase();

        for i in 0..archive_len {
            if let Ok(entry) = archive.by_index(i) {
                let entry_name = entry.name().to_string();
                let file_name = entry_name.to_lowercase();
                if Self::is_supported_image_name(&file_name)
                    && (file_name.contains(&game_lower)
                        || file_name == format!("{}.png", game_lower)
                        || file_name == format!("{}.jpg", game_lower)
                        || file_name == "0000.png"
                        || archive_len == 1)
                    && let Some(buffer) = Self::read_bounded_zip_entry(entry, zip_path, &entry_name)
                {
                    return Some(buffer);
                }
            }
        }

        None
    }

    /// Clear cache to free memory
    pub fn clear_cache(&mut self) {
        for generation in &mut self.generations {
            *generation = generation.wrapping_add(1);
        }
        self.texture_cache.clear();
        self.miss_cache.clear();
        self.in_flight.clear();
        if let Ok(mut guard) = self.zip_indexes.lock() {
            guard.clear();
        }
    }

    /// Alias for `clear_cache`
    pub fn clear_caches(&mut self) {
        self.clear_cache();
    }

    /// Remove specific item from cache
    pub fn remove_from_cache(&mut self, game_name: &str, artwork_type: ArtworkType) {
        let cache_key = Self::cache_key(game_name, artwork_type);
        self.texture_cache.remove(&cache_key);
        self.miss_cache.remove(&cache_key);
        self.in_flight.remove(&cache_key);
    }
}

impl Default for ArtworkLoader {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtworkType {
    Screenshot,
    Cabinet,
    Marquee,
    Title,
    Flyer,
    Pcb,
}

impl ArtworkType {
    fn as_index(self) -> usize {
        match self {
            ArtworkType::Screenshot => 0,
            ArtworkType::Cabinet => 1,
            ArtworkType::Marquee => 2,
            ArtworkType::Title => 3,
            ArtworkType::Flyer => 4,
            ArtworkType::Pcb => 5,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::config::AppConfig;
    use image::{ImageBuffer, ImageFormat, Rgba};
    use std::io::Write;
    use std::time::{Duration, Instant};
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;

    fn make_png_bytes(color: [u8; 4]) -> Vec<u8> {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(4, 4, |_, _| Rgba(color));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, ImageFormat::Png)
            .expect("encode png");
        cursor.into_inner()
    }

    fn poll_until_loaded(
        loader: &mut ArtworkLoader,
        ctx: &egui::Context,
        game: &str,
        art_type: ArtworkType,
        config: &AppConfig,
    ) -> Option<egui::TextureHandle> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(tex) = loader.load_artwork(ctx, game, art_type, config) {
                return Some(tex);
            }
            if loader.is_missed(game, art_type) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn async_load_artwork_decodes_loose_and_packed_zips_off_thread() {
        let dir = TempDir::new().unwrap();

        // snap.zip with direct entry and nested numbered subdir
        {
            let file = File::create(dir.path().join("snap.zip")).unwrap();
            let mut w = zip::ZipWriter::new(file);
            w.start_file("pacman.png", SimpleFileOptions::default())
                .unwrap();
            w.write_all(&make_png_bytes([255, 255, 0, 255])).unwrap();
            w.start_file("galaga/0000.png", SimpleFileOptions::default())
                .unwrap();
            w.write_all(&make_png_bytes([0, 0, 255, 255])).unwrap();
            w.finish().unwrap();
        }
        // flyers.zip, titles.zip, cabinet.zip, marquee.zip, pcb.zip
        for (zip_name, entry) in [
            ("flyers.zip", "flyers/pacman.png"),
            ("titles.zip", "pacman.png"),
            ("cabinet.zip", "pacman.png"),
            ("marquee.zip", "pacman.png"),
            ("pcb.zip", "pacman.png"),
        ] {
            let file = File::create(dir.path().join(zip_name)).unwrap();
            let mut w = zip::ZipWriter::new(file);
            w.start_file(entry, SimpleFileOptions::default()).unwrap();
            w.write_all(&make_png_bytes([100, 150, 200, 255])).unwrap();
            w.finish().unwrap();
        }

        let mut config = AppConfig::default();
        config.snap_path = Some(dir.path().to_path_buf());
        config.flyer_path = Some(dir.path().to_path_buf());
        config.title_path = Some(dir.path().to_path_buf());
        config.cabinet_path = Some(dir.path().to_path_buf());
        config.marquee_path = Some(dir.path().to_path_buf());
        config.pcb_path = Some(dir.path().to_path_buf());

        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();

        // First call is non-blocking and returns None while queued off-thread
        assert!(
            loader
                .load_artwork(&ctx, "pacman", ArtworkType::Screenshot, &config)
                .is_none()
        );
        assert!(loader.is_pending("pacman", ArtworkType::Screenshot));

        assert!(
            poll_until_loaded(
                &mut loader,
                &ctx,
                "pacman",
                ArtworkType::Screenshot,
                &config
            )
            .is_some()
        );
        assert!(
            poll_until_loaded(
                &mut loader,
                &ctx,
                "galaga",
                ArtworkType::Screenshot,
                &config
            )
            .is_some()
        );
        for art_type in [
            ArtworkType::Flyer,
            ArtworkType::Title,
            ArtworkType::Cabinet,
            ArtworkType::Marquee,
            ArtworkType::Pcb,
        ] {
            assert!(
                poll_until_loaded(&mut loader, &ctx, "pacman", art_type, &config).is_some(),
                "Expected {:?} to load from packed zip",
                art_type
            );
        }

        // Missing entry is recorded in miss_cache
        assert!(
            poll_until_loaded(
                &mut loader,
                &ctx,
                "no_such_rom",
                ArtworkType::Screenshot,
                &config
            )
            .is_none()
        );
        assert!(loader.is_missed("no_such_rom", ArtworkType::Screenshot));

        loader.clear_caches();
        assert_eq!(loader.cached_texture_count(), 0);
        assert!(!loader.is_missed("no_such_rom", ArtworkType::Screenshot));
    }

    #[test]
    fn bounded_lru_evicts_oldest_unused_textures() {
        let dir = TempDir::new().unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(
                dir.path().join(format!("{}.png", name)),
                make_png_bytes([10, 20, 30, 255]),
            )
            .unwrap();
        }

        let mut config = AppConfig::default();
        config.snap_path = Some(dir.path().to_path_buf());

        let mut loader = ArtworkLoader::with_max_cached_textures(2);
        let ctx = egui::Context::default();

        assert!(
            poll_until_loaded(&mut loader, &ctx, "a", ArtworkType::Screenshot, &config).is_some()
        );
        assert!(
            poll_until_loaded(&mut loader, &ctx, "b", ArtworkType::Screenshot, &config).is_some()
        );
        assert_eq!(loader.cached_texture_count(), 2);

        // Touch "a" so "b" becomes LRU
        assert!(
            loader
                .load_artwork(&ctx, "a", ArtworkType::Screenshot, &config)
                .is_some()
        );

        // Load "c", which must evict "b" while keeping "a" and "c"
        assert!(
            poll_until_loaded(&mut loader, &ctx, "c", ArtworkType::Screenshot, &config).is_some()
        );
        assert_eq!(loader.cached_texture_count(), 2);
        assert!(
            loader
                .texture_cache
                .contains_key(&ArtworkLoader::cache_key("a", ArtworkType::Screenshot))
        );
        assert!(
            loader
                .texture_cache
                .contains_key(&ArtworkLoader::cache_key("c", ArtworkType::Screenshot))
        );
        assert!(
            !loader
                .texture_cache
                .contains_key(&ArtworkLoader::cache_key("b", ArtworkType::Screenshot))
        );
    }

    #[test]
    fn stale_generation_result_is_discarded_without_clearing_newer_in_flight() {
        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();

        // Advance generation (simulating clear_cache() while a generation-0 decode is in flight)
        loader.clear_cache();
        assert_eq!(loader.generations[ArtworkType::Screenshot.as_index()], 1);

        let hit_key = ArtworkLoader::cache_key("pacman", ArtworkType::Screenshot);
        let miss_key = ArtworkLoader::cache_key("galaga", ArtworkType::Screenshot);

        // Simulate active generation-1 in-flight entries
        loader.in_flight.insert(hit_key.clone());
        loader.in_flight.insert(miss_key.clone());
        assert!(loader.is_pending("pacman", ArtworkType::Screenshot));
        assert!(loader.is_pending("galaga", ArtworkType::Screenshot));

        // Deliver stale generation-0 decoded results (one pixel buffer, one miss)
        loader
            .result_tx
            .send(DecodedArtwork {
                cache_key: hit_key.clone(),
                artwork_type: ArtworkType::Screenshot,
                generation: 0,
                rgba: Some((2, 2, vec![255; 16])),
            })
            .unwrap();
        loader
            .result_tx
            .send(DecodedArtwork {
                cache_key: miss_key.clone(),
                artwork_type: ArtworkType::Screenshot,
                generation: 0,
                rgba: None,
            })
            .unwrap();

        loader.drain_results(&ctx);

        // Stale generation-0 results must not clear active generation-1 in_flight guards or populate caches
        assert!(loader.is_pending("pacman", ArtworkType::Screenshot));
        assert!(loader.is_pending("galaga", ArtworkType::Screenshot));
        assert_eq!(loader.cached_texture_count(), 0);
        assert!(!loader.is_missed("galaga", ArtworkType::Screenshot));

        // When the matching generation-1 result arrives, in_flight clears and texture is cached
        loader
            .result_tx
            .send(DecodedArtwork {
                cache_key: hit_key,
                artwork_type: ArtworkType::Screenshot,
                generation: 1,
                rgba: Some((2, 2, vec![255; 16])),
            })
            .unwrap();
        loader.drain_results(&ctx);

        assert!(!loader.is_pending("pacman", ArtworkType::Screenshot));
        assert_eq!(loader.cached_texture_count(), 1);
        assert!(loader.is_pending("galaga", ArtworkType::Screenshot));
    }

    #[test]
    fn concurrent_multi_category_initialization_loads_all_six_types() {
        let dir = TempDir::new().unwrap();
        for sub in ["marquee", "title", "snap", "flyer", "cabinet", "pcb"] {
            let sub_dir = dir.path().join(sub);
            std::fs::create_dir_all(&sub_dir).unwrap();
            std::fs::write(
                sub_dir.join("pacman.png"),
                make_png_bytes([10, 200, 30, 255]),
            )
            .unwrap();
        }

        let mut config = AppConfig::default();
        config.marquee_path = Some(dir.path().join("marquee"));
        config.title_path = Some(dir.path().join("title"));
        config.snap_path = Some(dir.path().join("snap"));
        config.flyer_path = Some(dir.path().join("flyer"));
        config.cabinet_path = Some(dir.path().join("cabinet"));
        config.pcb_path = Some(dir.path().join("pcb"));

        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();

        // Simulate Detail view first frame: queue all 6 ArtworkType categories in the same frame
        // (each transitions last_search_paths[idx] from None -> Some).
        let all_types = [
            ArtworkType::Marquee,
            ArtworkType::Title,
            ArtworkType::Screenshot,
            ArtworkType::Flyer,
            ArtworkType::Cabinet,
            ArtworkType::Pcb,
        ];
        for art_type in all_types {
            assert!(
                loader
                    .load_artwork(&ctx, "pacman", art_type, &config)
                    .is_none()
            );
        }

        // Wait until all 6 worker jobs complete and verify none were dropped by another type's generation bump
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            loader.drain_results(&ctx);
            if all_types.iter().all(|&t| {
                loader
                    .texture_cache
                    .contains_key(&ArtworkLoader::cache_key("pacman", t))
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        for art_type in all_types {
            assert!(
                !loader.is_pending("pacman", art_type),
                "{:?} should not remain stranded in in_flight",
                art_type
            );
            assert!(
                loader
                    .load_artwork(&ctx, "pacman", art_type, &config)
                    .is_some(),
                "{:?} must be loaded and cached after concurrent first-frame init",
                art_type
            );
        }
        assert_eq!(loader.cached_texture_count(), 6);
    }

    #[test]
    fn drain_results_rejects_oversized_or_invalid_dimensions_without_panic() {
        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();
        let max_side = ctx.input(|i| i.max_texture_side).max(1) as u32;

        let oversized_key = ArtworkLoader::cache_key("oversized", ArtworkType::Screenshot);
        let zero_key = ArtworkLoader::cache_key("zero", ArtworkType::Screenshot);
        let bad_len_key = ArtworkLoader::cache_key("badlen", ArtworkType::Screenshot);
        for key in [&oversized_key, &zero_key, &bad_len_key] {
            loader.in_flight.insert(key.clone());
        }

        // Send invalid/oversized results directly (bypassing worker downscale)
        loader
            .result_tx
            .send(DecodedArtwork {
                cache_key: oversized_key,
                artwork_type: ArtworkType::Screenshot,
                generation: 0,
                rgba: Some((max_side + 1, 1, vec![255; (max_side as usize + 1) * 4])),
            })
            .unwrap();
        loader
            .result_tx
            .send(DecodedArtwork {
                cache_key: zero_key,
                artwork_type: ArtworkType::Screenshot,
                generation: 0,
                rgba: Some((0, 10, Vec::new())),
            })
            .unwrap();
        loader
            .result_tx
            .send(DecodedArtwork {
                cache_key: bad_len_key,
                artwork_type: ArtworkType::Screenshot,
                generation: 0,
                rgba: Some((4, 4, vec![255; 8])),
            })
            .unwrap();

        loader.drain_results(&ctx);

        assert_eq!(loader.cached_texture_count(), 0);
        for name in ["oversized", "zero", "badlen"] {
            assert!(!loader.is_pending(name, ArtworkType::Screenshot));
            assert!(loader.is_missed(name, ArtworkType::Screenshot));
        }
    }

    #[test]
    fn oversized_non_square_artwork_downscales_preserving_aspect_ratio() {
        let dir = TempDir::new().unwrap();
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(4096, 1024, Rgba([40, 120, 220, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, ImageFormat::Png)
            .unwrap();
        std::fs::write(dir.path().join("wide.png"), cursor.into_inner()).unwrap();

        let mut config = AppConfig::default();
        config.snap_path = Some(dir.path().to_path_buf());
        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();
        let max_side = ctx.input(|i| i.max_texture_side).max(1);

        let tex = poll_until_loaded(&mut loader, &ctx, "wide", ArtworkType::Screenshot, &config)
            .expect("oversized wide image should downscale and load");
        let size = tex.size();
        assert!(size[0] >= 1 && size[0] <= max_side);
        assert!(size[1] >= 1 && size[1] <= max_side);
        // 4:1 aspect ratio -> max_side x (max_side / 4)
        assert_eq!(size, [max_side, max_side / 4]);
    }
}
