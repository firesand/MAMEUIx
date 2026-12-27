// src/ui/icon_manager.rs
// Icon management module - handles loading, caching, and displaying game icons
// THREAD POOL VERSION: Uses rayon thread pool for parallel non-blocking icon loading

use super::icon_performance_monitor::IconPerformanceMonitor;
use crate::models::{AppConfig, IconInfo};
use eframe::egui;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};
use zip::ZipArchive;

pub const MAX_ICON_ZIP_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

// Icon loading result from background thread
#[derive(Debug)]
pub struct IconLoadResult {
    rom_name: String,
    generation: u64,
    icon_data: Option<Vec<u8>>,
    width: u32,
    height: u32,
    load_time: Option<Duration>,
    success: bool,
}

#[derive(Clone, Debug)]
struct IconsZipIndex {
    zip_path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    /// Lowercase ROM stem -> exact ZIP entry path
    entries: Arc<HashMap<String, String>>,
}

pub struct IconManager {
    // Icon storage
    pub rom_icons: HashMap<String, egui::TextureHandle>,
    pub default_icon_texture: Option<egui::TextureHandle>,

    // Thread pool based loading
    pub icon_load_queue: Arc<Mutex<VecDeque<String>>>,
    /// Metadata ONLY for loaded icons currently stored in `rom_icons`
    pub icon_info: HashMap<String, IconInfo>,
    /// ROM names known to have no available icon (never retried, never pollute LRU)
    pub missing_icons: HashSet<String>,
    pub last_icon_cleanup: Instant,

    // Thread pool results
    pub icon_results_rx: Option<mpsc::Receiver<IconLoadResult>>,
    pub icon_results_tx: Option<mpsc::Sender<IconLoadResult>>,

    // Performance settings
    pub max_cached_icons: usize,
    pub icon_lifetime: u64, // seconds
    pub max_concurrent_loads: usize,

    // Thread pool state
    pub thread_pool_initialized: bool,
    thread_pool: Option<rayon::ThreadPool>,

    // Async state tracking
    in_flight: HashSet<String>,
    generation: u64,
    last_icons_path: Option<PathBuf>,
    zip_index_cache: Option<IconsZipIndex>,

    // Performance monitoring
    pub performance_monitor: IconPerformanceMonitor,
}

impl IconManager {
    pub fn new(config: &AppConfig) -> Self {
        let (tx, rx) = mpsc::channel();

        Self {
            rom_icons: HashMap::new(),
            default_icon_texture: None,
            icon_load_queue: Arc::new(Mutex::new(VecDeque::new())),
            icon_info: HashMap::new(),
            missing_icons: HashSet::new(),
            last_icon_cleanup: Instant::now(),
            icon_results_rx: Some(rx),
            icon_results_tx: Some(tx),
            max_cached_icons: config.max_cached_icons,
            icon_lifetime: 300, // 5 minutes default
            max_concurrent_loads: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .min(8), // Use CPU cores, max 8
            thread_pool_initialized: false,
            thread_pool: None,
            in_flight: HashSet::new(),
            generation: 0,
            last_icons_path: config.icons_path.clone(),
            zip_index_cache: None,
            performance_monitor: IconPerformanceMonitor::new(),
        }
    }

    /// Initialize the default icon texture
    pub fn init_default_icon(&mut self, ctx: &egui::Context, icon_size: u32) {
        let max_side = ctx.input(|i| i.max_texture_side).max(1) as u32;
        let size = icon_size.clamp(1, max_side) as usize;
        let pixels = vec![80u8; size * size * 4];

        let color_image = egui::ColorImage::from_rgba_unmultiplied([size, size], &pixels);

        self.default_icon_texture =
            Some(ctx.load_texture("default_icon", color_image, egui::TextureOptions::default()));
    }

    /// Queue an icon for loading (lazy loading)
    pub fn queue_icon_load(&mut self, rom_name: String, enable_lazy_icons: bool) {
        if enable_lazy_icons
            && !self.rom_icons.contains_key(&rom_name)
            && !self.missing_icons.contains(&rom_name)
            && !self.in_flight.contains(&rom_name)
        {
            // Check if already in queue
            if let Ok(mut queue) = self.icon_load_queue.lock()
                && !queue.contains(&rom_name)
            {
                queue.push_back(rom_name);
            }
        }
    }

    /// Check whether an icon is already known to be missing
    pub fn is_icon_missing(&self, rom_name: &str) -> bool {
        self.missing_icons.contains(rom_name)
    }

    /// Check whether an icon is queued or currently loading in the background
    pub fn is_icon_pending(&self, rom_name: &str) -> bool {
        if self.in_flight.contains(rom_name) {
            return true;
        }
        if let Ok(queue) = self.icon_load_queue.lock() {
            return queue.iter().any(|name| name == rom_name);
        }
        false
    }

    /// Update `last_accessed` timestamp for a loaded icon
    pub fn touch_icon(&mut self, rom_name: &str) {
        if let Some(info) = self.icon_info.get_mut(rom_name) {
            info.last_accessed = Instant::now();
        } else if self.rom_icons.contains_key(rom_name) {
            self.icon_info.insert(
                rom_name.to_string(),
                IconInfo {
                    path: rom_name.to_string(),
                    loaded: true,
                    last_accessed: Instant::now(),
                },
            );
        }
    }

    fn resolve_icons_zip_path(icons_path: &Path) -> Option<PathBuf> {
        if icons_path.is_file()
            && icons_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            return Some(icons_path.to_path_buf());
        }

        if icons_path.is_dir() {
            let packed = icons_path.join("icons.zip");
            if packed.is_file() {
                return Some(packed);
            }
        } else if icons_path.extension().is_none() {
            let sibling = icons_path.with_extension("zip");
            if sibling.is_file() {
                return Some(sibling);
            }
        }

        None
    }

    fn build_icons_zip_index(zip_path: &Path) -> Option<IconsZipIndex> {
        let meta = std::fs::metadata(zip_path).ok()?;
        let len = meta.len();
        let modified = meta.modified().ok();

        let file = File::open(zip_path).ok()?;
        let archive = ZipArchive::new(BufReader::new(file)).ok()?;

        let mut entries = HashMap::new();
        for entry_name in archive.file_names() {
            let normalized = entry_name.replace('\\', "/");
            if normalized.ends_with('/') {
                continue;
            }
            let file_name = normalized.rsplit('/').next().unwrap_or(&normalized);
            if let Some(ext_start) = file_name.len().checked_sub(4)
                && ext_start > 0
                && let (Some(stem_raw), Some(ext)) =
                    (file_name.get(..ext_start), file_name.get(ext_start..))
                && ext.eq_ignore_ascii_case(".ico")
            {
                let stem = stem_raw.to_lowercase();
                // Prefer top-level entry if duplicate stems exist, otherwise keep first
                entries
                    .entry(stem)
                    .or_insert_with(|| entry_name.to_string());
            }
        }

        Some(IconsZipIndex {
            zip_path: zip_path.to_path_buf(),
            len,
            modified,
            entries: Arc::new(entries),
        })
    }

    fn get_or_build_zip_index(&mut self, icons_path: &Path) -> Option<IconsZipIndex> {
        let zip_path = Self::resolve_icons_zip_path(icons_path)?;
        let meta = std::fs::metadata(&zip_path).ok()?;
        let len = meta.len();
        let modified = meta.modified().ok();

        if let Some(cached) = &self.zip_index_cache
            && cached.zip_path == zip_path
            && cached.len == len
            && cached.modified == modified
        {
            return Some(cached.clone());
        }

        let built = Self::build_icons_zip_index(&zip_path)?;
        self.zip_index_cache = Some(built.clone());
        Some(built)
    }

    fn read_bounded_icon_zip_entry(
        entry: zip::read::ZipFile<'_, BufReader<File>>,
        zip_path: &Path,
        entry_name: &str,
    ) -> Option<Vec<u8>> {
        let declared_size = entry.size();
        if declared_size > MAX_ICON_ZIP_ENTRY_BYTES {
            log::warn!(
                "Skipping oversized icon ZIP entry '{}' in {:?} ({} bytes > {} byte cap)",
                entry_name,
                zip_path,
                declared_size,
                MAX_ICON_ZIP_ENTRY_BYTES
            );
            return None;
        }
        let mut buf = Vec::with_capacity(declared_size as usize);
        let mut limited = entry.take(MAX_ICON_ZIP_ENTRY_BYTES + 1);
        limited.read_to_end(&mut buf).ok()?;
        if buf.len() as u64 > MAX_ICON_ZIP_ENTRY_BYTES {
            log::warn!(
                "Skipping oversized icon ZIP entry '{}' in {:?} (decompressed size exceeded {} byte cap)",
                entry_name,
                zip_path,
                MAX_ICON_ZIP_ENTRY_BYTES
            );
            return None;
        }
        Some(buf)
    }

    /// Decode raw ICO bytes into resized RGBA8 image data
    fn decode_ico_bytes(
        rom_name: String,
        ico_bytes: Option<Vec<u8>>,
        icon_size: u32,
        generation: u64,
        start_time: Instant,
    ) -> IconLoadResult {
        let icon_size = icon_size.max(1);
        if let Some(ico_data) = ico_bytes
            && let Ok(image) =
                image::load_from_memory_with_format(&ico_data, image::ImageFormat::Ico)
        {
            let rgba_image = image.to_rgba8();
            let resized = if rgba_image.width() != icon_size || rgba_image.height() != icon_size {
                image::imageops::resize(
                    &rgba_image,
                    icon_size,
                    icon_size,
                    image::imageops::FilterType::Lanczos3,
                )
            } else {
                rgba_image
            };

            let width = resized.width();
            let height = resized.height();
            let pixels = resized.into_raw();

            return IconLoadResult {
                rom_name,
                generation,
                icon_data: Some(pixels),
                width,
                height,
                load_time: Some(start_time.elapsed()),
                success: true,
            };
        }

        IconLoadResult {
            rom_name,
            generation,
            icon_data: None,
            width: 0,
            height: 0,
            load_time: Some(start_time.elapsed()),
            success: false,
        }
    }

    /// Process the icon loading queue with thread pool (non-blocking)
    pub fn process_icon_queue(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
        current_fps: f32,
    ) {
        if !config.show_rom_icons {
            return;
        }

        // Invalidate miss cache if configured icons_path changed
        if self.last_icons_path != config.icons_path {
            self.last_icons_path = config.icons_path.clone();
            self.missing_icons.clear();
            self.zip_index_cache = None;
        }

        // Process any results already delivered by background threads
        self.process_icon_results(ctx);

        // Initialize thread pool if needed
        if !self.thread_pool_initialized {
            self.initialize_thread_pool(config);
        }

        // Adaptive loading based on current FPS
        let max_per_frame = if current_fps < 25.0 {
            1
        } else if current_fps < 40.0 {
            3
        } else if current_fps < 50.0 {
            5
        } else {
            8
        };

        // Collect icons to load from queue
        let mut icons_to_load = Vec::new();
        if let Ok(mut queue) = self.icon_load_queue.lock() {
            while icons_to_load.len() < max_per_frame {
                if let Some(rom_name) = queue.pop_front() {
                    if !self.rom_icons.contains_key(&rom_name)
                        && !self.missing_icons.contains(&rom_name)
                        && !self.in_flight.contains(&rom_name)
                    {
                        icons_to_load.push(rom_name);
                    }
                } else {
                    break;
                }
            }
        }

        // Spawn non-blocking background batch if there are icons to load
        if !icons_to_load.is_empty() {
            self.process_icons_parallel(ctx, icons_to_load, config);
        }
    }

    /// Initialize the thread pool for icon loading
    fn initialize_thread_pool(&mut self, _config: &AppConfig) {
        match rayon::ThreadPoolBuilder::new()
            .num_threads(self.max_concurrent_loads)
            .thread_name(|i| format!("icon-loader-{}", i))
            .build()
        {
            Ok(pool) => {
                self.thread_pool = Some(pool);
                log::debug!(
                    "Icon loading thread pool initialized with {} threads",
                    self.max_concurrent_loads
                );
            }
            Err(err) => {
                log::warn!("Failed to initialize icon loading thread pool: {err}");
            }
        }

        self.thread_pool_initialized = true;
    }

    /// Spawn icons to load asynchronously on the rayon thread pool
    fn process_icons_parallel(
        &mut self,
        ctx: &egui::Context,
        icons_to_load: Vec<String>,
        config: &AppConfig,
    ) {
        let Some(icons_path) = config.icons_path.clone() else {
            return;
        };

        let Some(tx) = self.icon_results_tx.as_ref().cloned() else {
            return;
        };

        let zip_index = self.get_or_build_zip_index(&icons_path);
        if !icons_path.exists() && zip_index.is_none() {
            for rom_name in icons_to_load {
                self.missing_icons.insert(rom_name);
            }
            return;
        }

        for rom_name in &icons_to_load {
            self.in_flight.insert(rom_name.clone());
        }

        let max_side = ctx.input(|i| i.max_texture_side).max(1) as u32;
        let icon_size = config.icon_size.clamp(1, max_side);
        let generation = self.generation;
        let ctx_clone = ctx.clone();

        let job = move || {
            let start_time = Instant::now();
            let mut archive: Option<ZipArchive<BufReader<File>>> = None;
            let mut archive_open_failed = false;

            let raw_items: Vec<(String, Option<Vec<u8>>)> = icons_to_load
                .into_iter()
                .map(|rom_name| {
                    // 1. Try loose .ico file first (when icons_path is a directory)
                    if icons_path.is_dir() {
                        let ico_path = icons_path.join(format!("{}.ico", rom_name));
                        if ico_path.is_file()
                            && let Ok(bytes) = std::fs::read(&ico_path)
                        {
                            return (rom_name, Some(bytes));
                        }
                    }

                    // 2. Fallback to packed icons.zip using cached central-directory index
                    if let Some(ref z_idx) = zip_index
                        && let Some(entry_name) = z_idx.entries.get(&rom_name.to_lowercase())
                    {
                        if archive.is_none()
                            && !archive_open_failed
                            && let Ok(file) = File::open(&z_idx.zip_path)
                        {
                            match ZipArchive::new(BufReader::new(file)) {
                                Ok(z) => archive = Some(z),
                                Err(_) => archive_open_failed = true,
                            }
                        } else if archive.is_none() {
                            archive_open_failed = true;
                        }

                        if let Some(ref mut z) = archive
                            && let Ok(entry) = z.by_name(entry_name)
                            && let Some(buf) = Self::read_bounded_icon_zip_entry(
                                entry,
                                &z_idx.zip_path,
                                entry_name,
                            )
                        {
                            return (rom_name, Some(buf));
                        }
                    }

                    (rom_name, None)
                })
                .collect();

            raw_items.into_par_iter().for_each(|(rom_name, ico_bytes)| {
                let result =
                    Self::decode_ico_bytes(rom_name, ico_bytes, icon_size, generation, start_time);
                let _ = tx.send(result);
            });

            ctx_clone.request_repaint();
        };

        if let Some(pool) = &self.thread_pool {
            pool.spawn(job);
        } else {
            std::thread::spawn(job);
        }
    }

    /// Process results from background icon loading threads
    fn process_icon_results(&mut self, ctx: &egui::Context) {
        let max_side = ctx.input(|i| i.max_texture_side).max(1);
        if let Some(ref rx) = self.icon_results_rx {
            while let Ok(result) = rx.try_recv() {
                if result.generation != self.generation {
                    continue;
                }

                self.in_flight.remove(&result.rom_name);

                // Record performance metrics
                if let Some(load_time) = result.load_time {
                    self.performance_monitor
                        .record_load(load_time, result.width, result.success);
                }

                if let Some(icon_data) = result.icon_data {
                    let w = result.width as usize;
                    let h = result.height as usize;
                    let expected_len = w.checked_mul(h).and_then(|n| n.checked_mul(4));
                    if w == 0
                        || h == 0
                        || w > max_side
                        || h > max_side
                        || expected_len != Some(icon_data.len())
                    {
                        log::warn!(
                            "Rejecting invalid/oversized icon '{}' ({}x{}, {} bytes; max_texture_side={})",
                            result.rom_name,
                            result.width,
                            result.height,
                            icon_data.len(),
                            max_side
                        );
                        self.icon_info.remove(&result.rom_name);
                        self.missing_icons.insert(result.rom_name);
                        continue;
                    }

                    let color_image = egui::ColorImage::from_rgba_unmultiplied([w, h], &icon_data);

                    let texture = ctx.load_texture(
                        format!("icon_{}", result.rom_name),
                        color_image,
                        egui::TextureOptions::default(),
                    );

                    self.missing_icons.remove(&result.rom_name);
                    self.rom_icons.insert(result.rom_name.clone(), texture);
                    self.icon_info.insert(
                        result.rom_name.clone(),
                        IconInfo {
                            path: result.rom_name,
                            loaded: true,
                            last_accessed: Instant::now(),
                        },
                    );
                } else {
                    // Separate missing icons from loaded icon_info so LRU eviction never wastes slots
                    self.icon_info.remove(&result.rom_name);
                    self.missing_icons.insert(result.rom_name);
                }
            }
        }

        self.evict_lru_if_needed();
    }

    fn evict_lru_if_needed(&mut self) {
        if self.rom_icons.len() <= self.max_cached_icons {
            return;
        }

        let now = Instant::now();
        let mut loaded_ages: Vec<(String, Instant)> = self
            .rom_icons
            .keys()
            .map(|name| {
                let ts = self
                    .icon_info
                    .get(name)
                    .map(|info| info.last_accessed)
                    .unwrap_or(now);
                (name.clone(), ts)
            })
            .collect();

        loaded_ages.sort_by_key(|(_, ts)| *ts);

        let to_remove_count = self.rom_icons.len() - self.max_cached_icons;
        for (rom_name, _) in loaded_ages.iter().take(to_remove_count) {
            self.rom_icons.remove(rom_name);
            self.icon_info.remove(rom_name);
        }
    }

    /// Get an icon for a ROM, updating its LRU timestamp, with fallback to default
    pub fn get_rom_icon(&mut self, rom_name: &str) -> Option<egui::TextureHandle> {
        self.touch_icon(rom_name);

        self.rom_icons
            .get(rom_name)
            .cloned()
            .or_else(|| self.default_icon_texture.clone())
    }

    /// Clean up old loaded icons to free memory (missing_icons are preserved separately)
    pub fn cleanup_old_icons(&mut self) {
        let now = Instant::now();

        // Keep icon_info strictly synchronized with loaded textures in rom_icons
        self.icon_info
            .retain(|name, _| self.rom_icons.contains_key(name));

        let expired: Vec<String> = self
            .rom_icons
            .keys()
            .filter(|name| {
                self.icon_info.get(*name).is_some_and(|info| {
                    now.duration_since(info.last_accessed).as_secs() > self.icon_lifetime
                })
            })
            .cloned()
            .collect();

        for rom_name in expired {
            self.rom_icons.remove(&rom_name);
            self.icon_info.remove(&rom_name);
        }

        self.evict_lru_if_needed();
        self.last_icon_cleanup = now;
    }

    /// Clear all cached icons
    pub fn clear_cache(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.rom_icons.clear();
        self.icon_info.clear();
        self.missing_icons.clear();
        self.in_flight.clear();
        self.zip_index_cache = None;
        if let Ok(mut queue) = self.icon_load_queue.lock() {
            queue.clear();
        }
    }

    /// Remove a specific icon from cache
    pub fn remove_from_cache(&mut self, rom_name: &str) {
        self.rom_icons.remove(rom_name);
        self.icon_info.remove(rom_name);
        self.missing_icons.remove(rom_name);
        self.in_flight.remove(rom_name);
    }

    /// Get cache statistics
    pub fn get_cache_stats(&self) -> (usize, usize, usize) {
        let queue_size = if let Ok(queue) = self.icon_load_queue.lock() {
            queue.len()
        } else {
            0
        };

        (self.rom_icons.len(), queue_size, self.icon_info.len())
    }

    /// Check if cleanup is needed
    pub fn needs_cleanup(&self) -> bool {
        let now = Instant::now();
        now.duration_since(self.last_icon_cleanup).as_secs() > 60 // Clean up every minute
    }

    /// Get thread pool statistics
    pub fn get_thread_pool_stats(&self) -> (usize, bool) {
        (self.max_concurrent_loads, self.thread_pool_initialized)
    }

    /// Get performance statistics
    pub fn get_performance_stats(&self) -> String {
        self.performance_monitor.get_performance_summary()
    }

    /// Get performance monitor reference
    pub fn get_performance_monitor(&self) -> &IconPerformanceMonitor {
        &self.performance_monitor
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageFormat, Rgba};
    use std::io::Write;
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;

    fn make_ico_bytes(color: [u8; 4]) -> Vec<u8> {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(16, 16, |_, _| Rgba(color));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, ImageFormat::Ico)
            .expect("encode ico");
        cursor.into_inner()
    }

    fn make_dummy_texture(ctx: &egui::Context, name: &str) -> egui::TextureHandle {
        let image = egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]);
        ctx.load_texture(name, image, egui::TextureOptions::default())
    }

    #[test]
    fn pool_spawn_is_nonblocking_and_loads_loose_and_zip_icons() {
        let dir = TempDir::new().unwrap();
        let loose_bytes = make_ico_bytes([255, 0, 0, 255]);
        std::fs::write(dir.path().join("pacman.ico"), &loose_bytes).unwrap();

        let zip_path = dir.path().join("icons.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("icons/Galaga.ico", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(&make_ico_bytes([0, 255, 0, 255])).unwrap();
            writer.finish().unwrap();
        }

        let mut config = AppConfig::default();
        config.show_rom_icons = true;
        config.icons_path = Some(dir.path().to_path_buf());
        config.icon_size = 24;

        let mut manager = IconManager::new(&config);
        let ctx = egui::Context::default();

        manager.queue_icon_load("pacman".to_string(), true);
        manager.queue_icon_load("galaga".to_string(), true);
        manager.queue_icon_load("nonexistent_rom".to_string(), true);

        // First call spawns background workers and returns without blocking
        manager.process_icon_queue(&ctx, &config, 60.0);

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            manager.process_icon_queue(&ctx, &config, 60.0);
            if manager.rom_icons.contains_key("pacman")
                && manager.rom_icons.contains_key("galaga")
                && manager.is_icon_missing("nonexistent_rom")
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(manager.rom_icons.contains_key("pacman"));
        assert!(manager.rom_icons.contains_key("galaga"));
        assert!(manager.is_icon_missing("nonexistent_rom"));
        assert!(!manager.is_icon_pending("nonexistent_rom"));
        assert!(!manager.icon_info.contains_key("nonexistent_rom"));

        // Re-queuing missing icon is a no-op
        manager.queue_icon_load("nonexistent_rom".to_string(), true);
        assert_eq!(manager.get_cache_stats().1, 0);
    }

    #[test]
    fn missing_icons_are_separated_and_lru_evicts_least_recently_accessed_loaded_icons() {
        let mut config = AppConfig::default();
        config.max_cached_icons = 2;
        let mut manager = IconManager::new(&config);
        let ctx = egui::Context::default();

        // Populate missing icons with older timestamps in spirit
        manager.missing_icons.insert("missing_1".to_string());
        manager.missing_icons.insert("missing_2".to_string());

        let base = Instant::now();
        manager
            .rom_icons
            .insert("a".to_string(), make_dummy_texture(&ctx, "a"));
        manager.icon_info.insert(
            "a".to_string(),
            IconInfo {
                path: "a".to_string(),
                loaded: true,
                last_accessed: base - Duration::from_secs(20),
            },
        );
        manager
            .rom_icons
            .insert("b".to_string(), make_dummy_texture(&ctx, "b"));
        manager.icon_info.insert(
            "b".to_string(),
            IconInfo {
                path: "b".to_string(),
                loaded: true,
                last_accessed: base - Duration::from_secs(10),
            },
        );

        // Touch "a" via get_rom_icon so "b" becomes the least-recently-used loaded icon
        std::thread::sleep(Duration::from_millis(5));
        assert!(manager.get_rom_icon("a").is_some());

        // Insert "c" (3 loaded > max_cached_icons=2)
        manager
            .rom_icons
            .insert("c".to_string(), make_dummy_texture(&ctx, "c"));
        manager.icon_info.insert(
            "c".to_string(),
            IconInfo {
                path: "c".to_string(),
                loaded: true,
                last_accessed: Instant::now(),
            },
        );

        manager.cleanup_old_icons();

        assert_eq!(manager.rom_icons.len(), 2);
        assert!(manager.rom_icons.contains_key("a"));
        assert!(manager.rom_icons.contains_key("c"));
        assert!(!manager.rom_icons.contains_key("b"));
        assert!(manager.is_icon_missing("missing_1"));
        assert!(manager.is_icon_missing("missing_2"));
    }

    #[test]
    fn icons_zip_index_resolves_direct_zip_path_and_nested_entries() {
        let dir = TempDir::new().unwrap();
        let zip_path = dir.path().join("custom_icons.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("sub/folder/MSPACMAN.ICO", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(&make_ico_bytes([0, 0, 255, 255])).unwrap();
            writer.finish().unwrap();
        }

        let mut config = AppConfig::default();
        config.icons_path = Some(zip_path.clone());
        let mut manager = IconManager::new(&config);
        let idx = manager.get_or_build_zip_index(&zip_path).unwrap();
        assert_eq!(
            idx.entries.get("mspacman").map(String::as_str),
            Some("sub/folder/MSPACMAN.ICO")
        );
    }

    #[test]
    fn stale_generation_result_is_discarded_without_clearing_newer_in_flight() {
        let config = AppConfig::default();
        let mut manager = IconManager::new(&config);
        let ctx = egui::Context::default();

        // Advance generation (simulating clear_cache() while a generation-0 load is still running)
        manager.clear_cache();
        assert_eq!(manager.generation, 1);

        // Simulate an active generation-1 load in flight for both a hit and a miss key
        manager.in_flight.insert("pacman".to_string());
        manager.in_flight.insert("galaga".to_string());
        assert!(manager.is_icon_pending("pacman"));
        assert!(manager.is_icon_pending("galaga"));

        // Deliver stale generation-0 results (both loaded pixel data and a miss)
        let tx = manager.icon_results_tx.as_ref().unwrap().clone();
        tx.send(IconLoadResult {
            rom_name: "pacman".to_string(),
            generation: 0,
            icon_data: Some(vec![255; 16]),
            width: 2,
            height: 2,
            load_time: Some(Duration::from_millis(1)),
            success: true,
        })
        .unwrap();
        tx.send(IconLoadResult {
            rom_name: "galaga".to_string(),
            generation: 0,
            icon_data: None,
            width: 0,
            height: 0,
            load_time: Some(Duration::from_millis(1)),
            success: false,
        })
        .unwrap();

        manager.process_icon_results(&ctx);

        // Stale generation-0 results must be discarded without clearing active generation-1 in_flight
        assert!(manager.is_icon_pending("pacman"));
        assert!(manager.is_icon_pending("galaga"));
        assert!(!manager.rom_icons.contains_key("pacman"));
        assert!(!manager.is_icon_missing("galaga"));

        // When the matching generation-1 result arrives, in_flight clears and texture is stored
        tx.send(IconLoadResult {
            rom_name: "pacman".to_string(),
            generation: 1,
            icon_data: Some(vec![255; 16]),
            width: 2,
            height: 2,
            load_time: Some(Duration::from_millis(1)),
            success: true,
        })
        .unwrap();
        manager.process_icon_results(&ctx);

        assert!(!manager.is_icon_pending("pacman"));
        assert!(manager.rom_icons.contains_key("pacman"));
        assert!(manager.is_icon_pending("galaga"));
    }

    #[test]
    fn oversized_icons_zip_entry_is_rejected_and_marked_missing() {
        let dir = TempDir::new().unwrap();
        let zip_path = dir.path().join("icons.zip");
        let valid_ico = make_ico_bytes([255, 200, 0, 255]);
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .large_file(true);
            writer.start_file("pacman.ico", opts).unwrap();
            writer.write_all(&valid_ico).unwrap();
            let zeros = vec![0u8; 1024 * 1024];
            let mut written = valid_ico.len() as u64;
            let target = MAX_ICON_ZIP_ENTRY_BYTES + 1024;
            while written < target {
                let chunk = ((target - written) as usize).min(zeros.len());
                writer.write_all(&zeros[..chunk]).unwrap();
                written += chunk as u64;
            }
            writer.finish().unwrap();
        }

        let mut config = AppConfig::default();
        config.show_rom_icons = true;
        config.icons_path = Some(dir.path().to_path_buf());
        config.icon_size = 24;

        let mut manager = IconManager::new(&config);
        let ctx = egui::Context::default();
        manager.queue_icon_load("pacman".to_string(), true);

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            manager.process_icon_queue(&ctx, &config, 60.0);
            if manager.is_icon_missing("pacman") && !manager.is_icon_pending("pacman") {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        assert!(!manager.rom_icons.contains_key("pacman"));
        assert!(manager.is_icon_missing("pacman"));
        assert!(!manager.is_icon_pending("pacman"));
    }

    #[test]
    fn oversized_icon_result_dimensions_do_not_panic_and_mark_missing() {
        let config = AppConfig::default();
        let mut manager = IconManager::new(&config);
        let ctx = egui::Context::default();
        let max_side = ctx.input(|i| i.max_texture_side).max(1) as u32;

        manager.in_flight.insert("oversized".to_string());
        let tx = manager.icon_results_tx.as_ref().unwrap().clone();
        tx.send(IconLoadResult {
            rom_name: "oversized".to_string(),
            generation: 0,
            icon_data: Some(vec![255; (max_side as usize + 1) * 4]),
            width: max_side + 1,
            height: 1,
            load_time: Some(Duration::from_millis(1)),
            success: true,
        })
        .unwrap();

        manager.process_icon_results(&ctx);

        assert!(!manager.is_icon_pending("oversized"));
        assert!(!manager.rom_icons.contains_key("oversized"));
        assert!(manager.is_icon_missing("oversized"));
    }

    #[test]
    fn icons_zip_index_handles_non_ascii_non_ico_entries_without_panic() {
        let dir = TempDir::new().unwrap();
        let zip_path = dir.path().join("icons.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            // 9 bytes ("日本語"): len - 4 == 5 falls inside '本' (bytes 3..6)
            writer
                .start_file("日本語", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"not an icon").unwrap();
            // Basename "🦀ab" (6 bytes): len - 4 == 2 falls inside '🦀' (bytes 0..4)
            writer
                .start_file("dir/🦀ab", SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"still not an icon").unwrap();
            writer
                .start_file("valid_🦀.ico", SimpleFileOptions::default())
                .unwrap();
            writer
                .write_all(&make_ico_bytes([10, 200, 90, 255]))
                .unwrap();
            writer.finish().unwrap();
        }

        let mut config = AppConfig::default();
        config.show_rom_icons = true;
        config.icons_path = Some(dir.path().to_path_buf());
        config.icon_size = 24;

        let mut manager = IconManager::new(&config);
        let idx = manager
            .get_or_build_zip_index(dir.path())
            .expect("icons.zip index should build without panicking");
        assert_eq!(
            idx.entries.get("valid_🦀").map(String::as_str),
            Some("valid_🦀.ico")
        );
        assert_eq!(idx.entries.len(), 1);

        let ctx = egui::Context::default();
        manager.queue_icon_load("valid_🦀".to_string(), true);
        manager.queue_icon_load("missing_rom".to_string(), true);

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            manager.process_icon_queue(&ctx, &config, 60.0);
            if manager.rom_icons.contains_key("valid_🦀") && manager.is_icon_missing("missing_rom")
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(manager.rom_icons.contains_key("valid_🦀"));
        assert!(manager.is_icon_missing("missing_rom"));
        assert!(!manager.is_icon_pending("missing_rom"));
    }
}
