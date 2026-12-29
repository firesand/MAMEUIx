// src/ui/icon_manager.rs
// Icon management module - handles loading, caching, and displaying game icons
// THREAD POOL VERSION: Uses rayon thread pool for parallel non-blocking icon loading

use super::icon_performance_monitor::IconPerformanceMonitor;
use crate::models::{AppConfig, IconInfo};
use crate::utils::zip_pack::PackedFolder;
use eframe::egui;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// No icon file is larger than this. Reading one is given up.
pub const MAX_ICON_BYTES: usize = 16 * 1024 * 1024;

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
    /// Icons being read, with the generation they were asked for in.
    in_flight: HashSet<(u64, String)>,
    generation: u64,
    /// The icons folder and icon size that the cache was filled with.
    load_settings: Option<(Option<PathBuf>, u32)>,
    /// Where the icons are: `<game>.ico` files in a folder, or the `icons.zip`
    /// of the MAME EXTRAs. Shared by the loading threads, which open the pack
    /// once.
    icon_source: Option<Arc<PackedFolder>>,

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
            load_settings: None,
            icon_source: None,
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
            && !self.is_in_flight(&rom_name)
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

    /// Whether this icon is being read now.
    fn is_in_flight(&self, rom_name: &str) -> bool {
        self.in_flight
            .contains(&(self.generation, rom_name.to_string()))
    }

    /// Check whether an icon is queued or currently loading in the background
    pub fn is_icon_pending(&self, rom_name: &str) -> bool {
        if self.is_in_flight(rom_name) {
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
        // Icons from another folder, or of another size, are of no use.
        let settings = (config.icons_path.clone(), config.icon_size);
        if self
            .load_settings
            .as_ref()
            .is_some_and(|old| old != &settings)
        {
            self.clear_cache();
        }
        self.load_settings = Some(settings);

        // Process any results already delivered by background threads
        self.process_icon_results(ctx);

        if !config.show_rom_icons || config.icons_path.is_none() {
            return;
        }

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

        // Collect icons to load from queue. What waits stays in the queue, so a
        // slow drive never has more reads to finish than there are threads.
        let free_threads = self
            .max_concurrent_loads
            .saturating_sub(self.in_flight.len());
        let max_per_frame = max_per_frame.min(free_threads);
        let mut icons_to_load = Vec::new();
        if let Ok(mut queue) = self.icon_load_queue.lock() {
            while icons_to_load.len() < max_per_frame {
                if let Some(rom_name) = queue.pop_front() {
                    if !self.rom_icons.contains_key(&rom_name)
                        && !self.missing_icons.contains(&rom_name)
                        && !self.is_in_flight(&rom_name)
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

        let source = Arc::clone(
            self.icon_source
                .get_or_insert_with(|| Arc::new(PackedFolder::new(icons_path, &["icons"]))),
        );
        let max_side = ctx.input(|i| i.max_texture_side).max(1) as u32;
        let icon_size = config.icon_size.clamp(1, max_side);
        let generation = self.generation;

        for rom_name in icons_to_load {
            let key = (generation, rom_name.clone());
            if !self.in_flight.insert(key.clone()) {
                continue;
            }
            let source = Arc::clone(&source);
            let tx = tx.clone();
            let ctx = ctx.clone();
            let load_icon = move || {
                let start_time = Instant::now();
                // A loose .ico file in the folder, or the entry in the pack.
                let ico_bytes = source
                    .read(&format!("{rom_name}.ico"))
                    .filter(|bytes| bytes.len() <= MAX_ICON_BYTES);
                let result =
                    Self::decode_ico_bytes(rom_name, ico_bytes, icon_size, generation, start_time);
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            };
            if let Some(pool) = &self.thread_pool {
                pool.spawn(load_icon);
            } else if let Err(err) = std::thread::Builder::new()
                .name("icon-loader-fallback".to_string())
                .spawn(load_icon)
            {
                self.in_flight.remove(&key);
                log::warn!("Failed to start icon loader: {err}");
            }
        }
    }

    /// Process results from background icon loading threads
    fn process_icon_results(&mut self, ctx: &egui::Context) {
        let max_side = ctx.input(|i| i.max_texture_side).max(1);
        if let Some(ref rx) = self.icon_results_rx {
            while let Ok(result) = rx.try_recv() {
                self.in_flight
                    .remove(&(result.generation, result.rom_name.clone()));
                if result.generation != self.generation {
                    continue;
                }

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
        // Old loads still count toward the limit until they finish, but their
        // results are not used.
        self.generation = self.generation.wrapping_add(1);
        self.rom_icons.clear();
        self.icon_info.clear();
        self.missing_icons.clear();
        // A pack in use is closed once its last reader is done.
        self.icon_source = None;
        if let Ok(mut queue) = self.icon_load_queue.lock() {
            queue.clear();
        }
    }

    /// Remove a specific icon from cache
    pub fn remove_from_cache(&mut self, rom_name: &str) {
        self.rom_icons.remove(rom_name);
        self.icon_info.remove(rom_name);
        self.missing_icons.remove(rom_name);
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
    use std::fs::File;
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

    /// Keep the window running until every icon is loaded or known missing.
    fn load_all(manager: &mut IconManager, config: &AppConfig, games: &[&str]) {
        let ctx = egui::Context::default();
        for game in games {
            manager.queue_icon_load(game.to_string(), true);
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while games.iter().any(|game| manager.is_icon_pending(game)) && Instant::now() < deadline {
            manager.process_icon_queue(&ctx, config, 60.0);
            std::thread::sleep(Duration::from_millis(1));
        }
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

        let config = AppConfig {
            show_rom_icons: true,
            icons_path: Some(dir.path().to_path_buf()),
            icon_size: 24,
            ..Default::default()
        };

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
        let config = AppConfig {
            max_cached_icons: 2,
            ..Default::default()
        };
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

        let config = AppConfig {
            icons_path: Some(zip_path),
            ..Default::default()
        };
        let mut manager = IconManager::new(&config);
        load_all(&mut manager, &config, &["mspacman"]);
        assert!(manager.rom_icons.contains_key("mspacman"));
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
        manager.in_flight.insert((1, "pacman".to_string()));
        manager.in_flight.insert((1, "galaga".to_string()));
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
            let target = MAX_ICON_BYTES as u64 + 1024;
            while written < target {
                let chunk = ((target - written) as usize).min(zeros.len());
                writer.write_all(&zeros[..chunk]).unwrap();
                written += chunk as u64;
            }
            writer.finish().unwrap();
        }

        let config = AppConfig {
            show_rom_icons: true,
            icons_path: Some(dir.path().to_path_buf()),
            icon_size: 24,
            ..Default::default()
        };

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

        manager.in_flight.insert((0, "oversized".to_string()));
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

        let config = AppConfig {
            show_rom_icons: true,
            icons_path: Some(dir.path().to_path_buf()),
            icon_size: 24,
            ..Default::default()
        };

        let mut manager = IconManager::new(&config);
        load_all(&mut manager, &config, &["valid_🦀", "missing_rom"]);

        assert!(manager.rom_icons.contains_key("valid_🦀"));
        assert!(manager.is_icon_missing("missing_rom"));
        assert!(!manager.is_icon_pending("missing_rom"));
    }

    #[cfg(unix)]
    #[test]
    fn slow_icon_read_does_not_block_ui_or_duplicate_work() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("slow.ico");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let (release_tx, release_rx) = mpsc::channel();
        let writer = std::thread::spawn(move || {
            // A synchronous UI loader cannot signal us until this timeout expires.
            let released_by_ui = release_rx.recv_timeout(Duration::from_secs(3)).is_ok();
            std::fs::write(fifo, b"invalid icon").unwrap();
            released_by_ui
        });
        let config = AppConfig {
            icons_path: Some(dir.path().to_path_buf()),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut manager = IconManager::new(&config);
        manager.max_concurrent_loads = 1;
        manager.queue_icon_load("slow".into(), true);
        manager.queue_icon_load("next".into(), true);
        manager.process_icon_queue(&ctx, &config, 60.0);
        manager.queue_icon_load("slow".into(), true);
        manager.process_icon_queue(&ctx, &config, 60.0);
        let pending = manager.in_flight.len();
        let queued = manager.icon_load_queue.lock().unwrap().len();
        let _ = release_tx.send(());
        assert!(
            writer.join().unwrap(),
            "UI waited for the blocking file read"
        );
        assert_eq!(pending, 1, "more than one load was scheduled");
        assert_eq!(queued, 1, "in-flight icon was queued a second time");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !manager.in_flight.is_empty() && Instant::now() < deadline {
            manager.process_icon_results(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(manager.in_flight.is_empty());
        assert!(manager.is_icon_missing("slow"));
    }

    #[test]
    fn icons_are_read_from_the_pack_in_the_configured_folder() {
        let mut icon = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(16, 16)
            .write_to(&mut icon, image::ImageFormat::Ico)
            .unwrap();
        // The folder of the MAME EXTRAs, where icons come as `icons.zip`.
        let extras = tempfile::tempdir().unwrap();
        let mut writer =
            zip::ZipWriter::new(std::fs::File::create(extras.path().join("icons.zip")).unwrap());
        writer
            .start_file("pacman.ico", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(icon.get_ref()).unwrap();
        writer.finish().unwrap();

        let config = AppConfig {
            icons_path: Some(extras.path().to_path_buf()),
            ..Default::default()
        };
        let mut manager = IconManager::new(&config);
        load_all(&mut manager, &config, &["pacman", "galaga"]);

        assert_eq!(
            manager.rom_icons["pacman"].size(),
            [config.icon_size as usize; 2]
        );
        assert!(!manager.is_icon_missing("pacman"));
        // Most packs lack an icon for some machines; that is remembered.
        assert!(manager.is_icon_missing("galaga"));
        assert!(!manager.is_icon_pending("galaga"));
    }

    #[test]
    fn clearing_cache_rejects_old_worker_results() {
        let mut manager = IconManager::new(&AppConfig::default());
        let generation = manager.generation;
        manager.in_flight.insert((generation, "old".into()));
        manager.clear_cache();
        manager
            .icon_results_tx
            .as_ref()
            .unwrap()
            .send(IconLoadResult {
                generation,
                rom_name: "old".into(),
                icon_data: Some(vec![255; 4]),
                width: 1,
                height: 1,
                load_time: None,
                success: true,
            })
            .unwrap();
        manager.process_icon_results(&egui::Context::default());
        assert!(manager.rom_icons.is_empty());
        assert!(manager.icon_info.is_empty());
        assert!(manager.in_flight.is_empty());
    }

    #[test]
    fn another_icon_size_or_folder_loads_the_icons_again() {
        let small = TempDir::new().unwrap();
        std::fs::write(small.path().join("pacman.ico"), make_ico_bytes([9; 4])).unwrap();
        let mut config = AppConfig {
            icons_path: Some(small.path().to_path_buf()),
            icon_size: 24,
            ..Default::default()
        };
        let mut manager = IconManager::new(&config);
        load_all(&mut manager, &config, &["pacman", "galaga"]);
        assert_eq!(manager.rom_icons["pacman"].size(), [24; 2]);
        assert!(manager.is_icon_missing("galaga"));

        config.icon_size = 48;
        manager.process_icon_queue(&egui::Context::default(), &config, 60.0);
        load_all(&mut manager, &config, &["pacman"]);
        assert_eq!(manager.rom_icons["pacman"].size(), [48; 2]);

        let other = TempDir::new().unwrap();
        std::fs::write(other.path().join("galaga.ico"), make_ico_bytes([9; 4])).unwrap();
        config.icons_path = Some(other.path().to_path_buf());
        manager.process_icon_queue(&egui::Context::default(), &config, 60.0);
        load_all(&mut manager, &config, &["pacman", "galaga"]);
        assert!(manager.is_icon_missing("pacman"));
        assert!(manager.rom_icons.contains_key("galaga"));
    }
}
