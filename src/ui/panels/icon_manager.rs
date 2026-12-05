// src/ui/icon_manager.rs
// Icon management module - handles loading, caching, and displaying game icons
// THREAD POOL VERSION: Uses rayon thread pool for parallel icon loading

use super::icon_performance_monitor::IconPerformanceMonitor;
use crate::models::{AppConfig, IconInfo};
use crate::utils::zip_pack::PackedFolder;
use eframe::egui;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

// Icon loading result from background thread
#[derive(Debug)]
pub struct IconLoadResult {
    generation: u64,
    rom_name: String,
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
    pub icon_info: HashMap<String, IconInfo>,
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
    in_flight: HashSet<(u64, String)>,
    generation: u64,
    load_settings: Option<(Option<PathBuf>, u32)>,
    // Where the icons are: `<game>.ico` files in a folder, or the `icons.zip`
    // of the MAME EXTRAs. Shared by the loading threads, which open the pack
    // once.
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
            last_icon_cleanup: Instant::now(),
            icon_results_rx: Some(rx),
            icon_results_tx: Some(tx),
            max_cached_icons: config.max_cached_icons,
            icon_lifetime: 300,                           // 5 minutes default
            max_concurrent_loads: num_cpus::get().min(8), // Use CPU cores, max 8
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
        let size = icon_size as usize;
        let pixels = vec![80u8; size * size * 4];

        let color_image = egui::ColorImage::from_rgba_unmultiplied([size, size], &pixels);

        self.default_icon_texture =
            Some(ctx.load_texture("default_icon", color_image, egui::TextureOptions::default()));
    }

    /// Queue an icon for loading (lazy loading)
    pub fn queue_icon_load(&mut self, rom_name: String, enable_lazy_icons: bool) {
        if enable_lazy_icons
            && !self.rom_icons.contains_key(&rom_name)
            && !self.icon_info.contains_key(&rom_name)
            && !self
                .in_flight
                .contains(&(self.generation, rom_name.clone()))
        {
            // Check if already in queue
            if let Ok(mut queue) = self.icon_load_queue.lock()
                && !queue.contains(&rom_name)
            {
                queue.push_back(rom_name);
            }
        }
    }

    /// Whether loading this icon was tried and it does not exist.
    pub fn is_known_missing(&self, rom_name: &str) -> bool {
        self.icon_info
            .get(rom_name)
            .is_some_and(|info| !info.loaded)
    }

    /// Whether this icon is being read now.
    pub fn is_in_flight(&self, rom_name: &str) -> bool {
        self.in_flight
            .contains(&(self.generation, rom_name.to_string()))
    }

    /// Load icon from file system (thread-safe version)
    fn load_icon_from_file_threaded(
        generation: u64,
        rom_name: String,
        source: &PackedFolder,
        icon_size: u32,
    ) -> IconLoadResult {
        let start_time = Instant::now();
        // A loose .ico file in the folder, or the entry of that name in the pack.
        if let Some(ico_data) = source.read(&format!("{rom_name}.ico"))
            && let Ok(image) =
                image::load_from_memory_with_format(&ico_data, image::ImageFormat::Ico)
        {
            // Convert to RGBA8
            let rgba_image = image.to_rgba8();

            // Resize to configured icon size if needed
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

            let load_time = start_time.elapsed();
            return IconLoadResult {
                generation,
                rom_name,
                icon_data: Some(pixels),
                width,
                height,
                load_time: Some(load_time),
                success: true,
            };
        }

        // Return empty result if loading failed
        let load_time = start_time.elapsed();
        IconLoadResult {
            generation,
            rom_name,
            icon_data: None,
            width: 0,
            height: 0,
            load_time: Some(load_time),
            success: false,
        }
    }

    /// Process the icon loading queue with thread pool
    pub fn process_icon_queue(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
        current_fps: f32,
    ) {
        let settings = (config.icons_path.clone(), config.icon_size);
        if self
            .load_settings
            .as_ref()
            .is_some_and(|old| old != &settings)
        {
            self.clear_cache();
            // The old location's pack is closed once its last reader is done.
            self.icon_source = None;
        }
        self.load_settings = Some(settings);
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

        // Collect icons to load from queue
        let mut icons_to_load = Vec::new();
        if let Ok(mut queue) = self.icon_load_queue.lock() {
            let capacity = self
                .max_concurrent_loads
                .saturating_sub(self.in_flight.len());
            for _ in 0..max_per_frame.min(capacity) {
                if let Some(rom_name) = queue.pop_front() {
                    // Skip if already loaded
                    if !self.rom_icons.contains_key(&rom_name)
                        && !self.icon_info.contains_key(&rom_name)
                        && !self
                            .in_flight
                            .contains(&(self.generation, rom_name.clone()))
                    {
                        icons_to_load.push(rom_name);
                    }
                } else {
                    break;
                }
            }
        }

        // Process icons in parallel using rayon thread pool
        if !icons_to_load.is_empty() {
            self.process_icons_parallel(icons_to_load, config, ctx);
        }

        // Process results from background threads
        self.process_icon_results(ctx);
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
                println!(
                    "Icon loading thread pool initialized with {} threads",
                    self.max_concurrent_loads
                );
            }
            Err(err) => {
                eprintln!("Failed to initialize icon loading thread pool: {err}");
            }
        }

        self.thread_pool_initialized = true;
    }

    /// Process icons in parallel using rayon
    fn process_icons_parallel(
        &mut self,
        icons_to_load: Vec<String>,
        config: &AppConfig,
        ctx: &egui::Context,
    ) {
        // Get icons path
        let icons_path = if let Some(path) = &config.icons_path {
            path.clone()
        } else {
            return; // No icons path configured
        };

        let icon_size = config.icon_size;
        let source = Arc::clone(
            self.icon_source
                .get_or_insert_with(|| Arc::new(PackedFolder::new(icons_path, "icons"))),
        );
        let tx = if let Some(tx) = &self.icon_results_tx {
            tx.clone()
        } else {
            return;
        };

        for rom_name in icons_to_load {
            let key = (self.generation, rom_name.clone());
            if self.in_flight.len() >= self.max_concurrent_loads
                || !self.in_flight.insert(key.clone())
            {
                continue;
            }
            let generation = self.generation;
            let source = Arc::clone(&source);
            let tx = tx.clone();
            let ctx = ctx.clone();
            let load_icon = move || {
                let result =
                    Self::load_icon_from_file_threaded(generation, rom_name, &source, icon_size);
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
                eprintln!("Failed to start icon loader: {err}");
            }
        }
    }

    /// Process results from background icon loading threads
    fn process_icon_results(&mut self, ctx: &egui::Context) {
        if let Some(ref rx) = self.icon_results_rx {
            // Process all available results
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
                    // Create egui ColorImage from loaded data
                    let size = [result.width as usize, result.height as usize];
                    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &icon_data);

                    // Create texture
                    let texture = ctx.load_texture(
                        format!("icon_{}", result.rom_name),
                        color_image,
                        egui::TextureOptions::default(),
                    );

                    // Store in cache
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
                    // Mark as failed to avoid retrying
                    self.icon_info.insert(
                        result.rom_name.clone(),
                        IconInfo {
                            path: result.rom_name,
                            loaded: false,
                            last_accessed: Instant::now(),
                        },
                    );
                }
            }
        }
    }

    /// Get an icon for a ROM, with fallback to default
    pub fn get_rom_icon(&mut self, rom_name: &str) -> Option<egui::TextureHandle> {
        // Update last accessed time
        if let Some(info) = self.icon_info.get_mut(rom_name) {
            info.last_accessed = Instant::now();
        }

        // Return cached icon or default
        self.rom_icons
            .get(rom_name)
            .cloned()
            .or_else(|| self.default_icon_texture.clone())
    }

    /// Clean up old icons to free memory
    pub fn cleanup_old_icons(&mut self) {
        let now = Instant::now();
        let mut to_remove = Vec::new();

        // Find icons that are too old
        for (rom_name, info) in &self.icon_info {
            if now.duration_since(info.last_accessed).as_secs() > self.icon_lifetime {
                to_remove.push(rom_name.clone());
            }
        }

        // Remove old icons
        for rom_name in to_remove {
            self.rom_icons.remove(&rom_name);
            self.icon_info.remove(&rom_name);
        }

        // If we still have too many icons, remove the least recently used
        if self.rom_icons.len() > self.max_cached_icons {
            let mut icon_ages: Vec<_> = self
                .icon_info
                .iter()
                .map(|(name, info)| (name.clone(), info.last_accessed))
                .collect();

            icon_ages.sort_by_key(|a| a.1);

            let to_remove_count = self.rom_icons.len() - self.max_cached_icons;
            for (rom_name, _) in icon_ages.iter().take(to_remove_count) {
                self.rom_icons.remove(rom_name);
                self.icon_info.remove(rom_name);
            }
        }

        self.last_icon_cleanup = now;
    }

    /// Clear all cached icons
    pub fn clear_cache(&mut self) {
        // Old workers still count toward the concurrency limit until they finish,
        // but their results must not repopulate a cache for different settings.
        self.generation = self.generation.wrapping_add(1);
        self.rom_icons.clear();
        self.icon_info.clear();
        if let Ok(mut queue) = self.icon_load_queue.lock() {
            queue.clear();
        }
    }

    /// Remove a specific icon from cache
    pub fn remove_from_cache(&mut self, rom_name: &str) {
        self.rom_icons.remove(rom_name);
        self.icon_info.remove(rom_name);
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
        assert!(!manager.icon_info["slow"].loaded);
    }

    #[test]
    fn icons_are_read_from_the_pack_in_the_configured_folder() {
        use std::io::Write;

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
        let ctx = egui::Context::default();
        let mut manager = IconManager::new(&config);
        manager.queue_icon_load("pacman".into(), true);
        manager.queue_icon_load("galaga".into(), true);
        manager.process_icon_queue(&ctx, &config, 60.0);
        let deadline = Instant::now() + Duration::from_secs(30);
        while manager.icon_info.len() < 2 && Instant::now() < deadline {
            manager.process_icon_results(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(
            manager.rom_icons["pacman"].size(),
            [config.icon_size as usize; 2]
        );
        assert!(!manager.is_known_missing("pacman"));
        // Most packs lack an icon for some machines; that is remembered.
        assert!(manager.is_known_missing("galaga"));
        assert!(!manager.is_in_flight("galaga"));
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
}
