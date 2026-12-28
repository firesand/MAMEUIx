//! Artwork for the selected game: snapshots, titles, cabinets and the rest.
//!
//! Nothing here reads the disk on the UI thread. A request goes to one
//! background thread, which finds the image as a loose file, in an archive
//! for that game, or in a pack of every game's image such as the `snap.zip`
//! of the MAME EXTRAs, decodes it, and wakes the UI when it is ready. Opening
//! a pack on a busy drive can take seconds, and the window stays usable
//! meanwhile.

use crate::models::config::AppConfig;
use crate::utils::zip_pack::{PackedFolder, ZipPack, read_capped};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};

const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];

/// Longest side kept for a piece of artwork. Larger images, such as scanned
/// flyers, are scaled down on the loading thread.
const MAX_ARTWORK_SIDE: usize = 2048;

/// Memory given to decoded artwork. The images shown longest ago are
/// released first.
const TEXTURE_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// Pieces of decoded artwork kept, however small they are.
const MAX_CACHED_TEXTURES: usize = 128;

/// A request stays wanted while it was asked for in one of this many most
/// recent UI passes. One pass of slack covers a request being picked up while
/// the UI is part-way through asking again.
const WANTED_FOR_PASSES: u64 = 2;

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
    const ALL: [Self; 6] = [
        Self::Screenshot,
        Self::Cabinet,
        Self::Marquee,
        Self::Title,
        Self::Flyer,
        Self::Pcb,
    ];

    /// The names a pack of this artwork goes by, without `.zip`. The one the
    /// MAME EXTRAs use is first.
    fn pack_names(self) -> &'static [&'static str] {
        match self {
            Self::Screenshot => &["snap", "snaps", "snapshot", "snapshots"],
            Self::Cabinet => &["cabinets", "cabinet"],
            Self::Marquee => &["marquees", "marquee"],
            Self::Title => &["titles", "title"],
            Self::Flyer => &["flyers", "flyer"],
            Self::Pcb => &["pcb", "pcbs"],
        }
    }

    /// Where the user keeps this artwork, if they have said.
    fn location(self, config: &AppConfig) -> Option<&PathBuf> {
        match self {
            Self::Screenshot => config.snap_path.as_ref(),
            Self::Cabinet => config.cabinet_path.as_ref(),
            Self::Marquee => config.marquee_path.as_ref(),
            Self::Title => config.title_path.as_ref(),
            Self::Flyer => config.flyer_path.as_ref(),
            Self::Pcb => config.pcb_path.as_ref(),
        }
    }
}

fn cache_key(game_name: &str, artwork_type: ArtworkType) -> String {
    format!("{game_name}-{artwork_type:?}")
}

struct CachedTexture {
    handle: egui::TextureHandle,
    /// When it was last asked for, counted in answers given.
    last_used: u64,
}

pub struct ArtworkLoader {
    textures: HashMap<String, CachedTexture>,
    answers: u64,
    texture_bytes: usize,
    texture_budget: usize,
    max_textures: usize,
    /// Artwork known not to exist, so it is not looked for again.
    misses: HashSet<String>,
    /// Artwork asked for and not yet answered.
    pending: HashSet<String>,
    /// The locations the caches above were filled from.
    locations: [Option<PathBuf>; 6],
    /// Separates answers to requests made before the locations changed.
    generation: u64,
    worker: Option<Worker>,
}

impl ArtworkLoader {
    pub fn new() -> Self {
        Self::with_max_cached_textures(MAX_CACHED_TEXTURES)
    }

    pub fn with_max_cached_textures(max_textures: usize) -> Self {
        Self {
            textures: HashMap::new(),
            answers: 0,
            texture_bytes: 0,
            texture_budget: TEXTURE_BUDGET_BYTES,
            max_textures: max_textures.max(1),
            misses: HashSet::new(),
            pending: HashSet::new(),
            locations: Default::default(),
            generation: 0,
            worker: None,
        }
    }

    /// The artwork for a game if it is loaded. Otherwise it is requested, and
    /// the UI is woken when it arrives; `is_loading` tells a request in
    /// progress from artwork that does not exist.
    pub fn load_artwork(
        &mut self,
        ctx: &egui::Context,
        game_name: &str,
        artwork_type: ArtworkType,
        config: &AppConfig,
    ) -> Option<egui::TextureHandle> {
        self.follow_locations(config);
        let pass = ctx.cumulative_pass_nr();
        self.receive_results(ctx, pass);

        let key = cache_key(game_name, artwork_type);
        if let Some(texture) = self.textures.get_mut(&key) {
            self.answers += 1;
            texture.last_used = self.answers;
            return Some(texture.handle.clone());
        }
        if self.misses.contains(&key) {
            return None;
        }
        let location = artwork_type.location(config)?.clone();

        let worker = self
            .worker
            .get_or_insert_with(|| Worker::start(ctx.clone()));
        let mut queue = worker.shared.lock();
        queue.latest_pass = queue.latest_pass.max(pass);
        queue.asked.insert(key.clone(), pass);
        if self.pending.insert(key.clone()) {
            queue.requests.push(Request {
                generation: self.generation,
                key,
                game_name: game_name.to_string(),
                artwork_type,
                location,
                max_side: ctx
                    .input(|input| input.max_texture_side)
                    .min(MAX_ARTWORK_SIDE),
            });
            drop(queue);
            worker.shared.wake.notify_one();
        }
        None
    }

    /// Whether artwork that `load_artwork` did not return is still on its way.
    pub fn is_loading(&self, game_name: &str, artwork_type: ArtworkType) -> bool {
        self.pending.contains(&cache_key(game_name, artwork_type))
    }

    /// Whether this artwork was looked for and does not exist.
    pub fn is_missed(&self, game_name: &str, artwork_type: ArtworkType) -> bool {
        self.misses.contains(&cache_key(game_name, artwork_type))
    }

    pub fn cached_texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Forget everything loaded, including what was found not to exist.
    pub fn clear_cache(&mut self) {
        self.textures.clear();
        self.texture_bytes = 0;
        self.misses.clear();
        self.pending.clear();
        // Answers still on their way belong to the old state.
        self.generation = self.generation.wrapping_add(1);
        if let Some(worker) = &self.worker {
            let mut queue = worker.shared.lock();
            queue.requests.clear();
            queue.asked.clear();
        }
    }

    /// Start afresh when the user points any artwork at another place, so
    /// that artwork missing from the old place is looked for in the new one.
    fn follow_locations(&mut self, config: &AppConfig) {
        let changed = ArtworkType::ALL
            .iter()
            .zip(&self.locations)
            .any(|(artwork_type, known)| artwork_type.location(config) != known.as_ref());
        if changed {
            self.clear_cache();
            self.locations =
                ArtworkType::ALL.map(|artwork_type| artwork_type.location(config).cloned());
        }
    }

    fn receive_results(&mut self, ctx: &egui::Context, pass: u64) {
        let Some(worker) = &self.worker else {
            return;
        };
        let finished: Vec<LoadResult> = worker.results.try_iter().collect();
        {
            // Every pass that asks for artwork is recorded, even when all of
            // it is already loaded: requests for anything else are then stale.
            let mut queue = worker.shared.lock();
            queue.latest_pass = queue.latest_pass.max(pass);
            for result in &finished {
                queue.asked.remove(&result.key);
            }
        }
        for result in finished {
            if result.generation != self.generation {
                continue;
            }
            self.pending.remove(&result.key);
            match result.outcome {
                Outcome::Loaded(image) => self.store(ctx, result.key, image),
                Outcome::Missing => {
                    self.misses.insert(result.key);
                }
                // Not shown any more when its turn came. It is asked for
                // again if it comes back into view.
                Outcome::Dropped => {}
            }
        }
    }

    fn store(&mut self, ctx: &egui::Context, key: String, image: egui::ColorImage) {
        let [width, height] = image.size;
        let max_side = ctx.input(|input| input.max_texture_side);
        if width == 0 || height == 0 || width > max_side || height > max_side {
            log::warn!("Artwork {key} can't be shown: it is {width}x{height}");
            self.misses.insert(key);
            return;
        }
        let bytes = |texture: &egui::TextureHandle| {
            let [width, height] = texture.size();
            width * height * 4
        };
        let handle = ctx.load_texture(key.clone(), image, egui::TextureOptions::default());
        self.answers += 1;
        self.texture_bytes += bytes(&handle);
        let last_used = self.answers;
        let replaced = self
            .textures
            .insert(key, CachedTexture { handle, last_used });
        if let Some(old) = replaced {
            self.texture_bytes -= bytes(&old.handle);
        }

        while self.textures.len() > 1
            && (self.texture_bytes > self.texture_budget || self.textures.len() > self.max_textures)
        {
            let oldest = self.textures.iter().min_by_key(|(_, t)| t.last_used);
            let Some(texture) = oldest
                .map(|(key, _)| key.clone())
                .and_then(|key| self.textures.remove(&key))
            else {
                break;
            };
            self.texture_bytes -= bytes(&texture.handle);
        }
    }
}

impl Default for ArtworkLoader {
    fn default() -> Self {
        Self::new()
    }
}

/// The background thread and the two ways of talking to it.
struct Worker {
    shared: Arc<Shared>,
    results: mpsc::Receiver<LoadResult>,
}

impl Worker {
    fn start(ctx: egui::Context) -> Self {
        let shared = Arc::new(Shared::default());
        let (results_tx, results) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        std::thread::spawn(move || run_worker(&thread_shared, &results_tx, &ctx));
        Self { shared, results }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.wake.notify_one();
    }
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
struct Queue {
    /// Waiting requests, in the order they were first asked for.
    requests: Vec<Request>,
    /// The latest UI pass in which any artwork was asked for.
    latest_pass: u64,
    /// The pass in which each waiting or loading image was last asked for.
    asked: HashMap<String, u64>,
    shutdown: bool,
}

impl Queue {
    /// The next request to serve, and whether anything still shows it.
    ///
    /// What was asked for most recently is what the user is looking at now,
    /// so it goes first; within one pass the order of asking is kept, which
    /// puts the image at the top of a page before those further down.
    fn take_next(&mut self) -> Option<(Request, bool)> {
        let asked_in = |request: &Request| self.asked.get(&request.key).copied().unwrap_or(0);
        let newest = self.requests.iter().map(asked_in).max()?;
        let position = self
            .requests
            .iter()
            .position(|request| asked_in(request) == newest)?;
        let request = self.requests.remove(position);
        // The UI repaints only when something changes, so age is counted in
        // passes that asked for artwork, not in time: an idle window still
        // wants what it last asked for.
        let wanted = newest + WANTED_FOR_PASSES > self.latest_pass;
        Some((request, wanted))
    }
}

struct Request {
    generation: u64,
    key: String,
    game_name: String,
    artwork_type: ArtworkType,
    location: PathBuf,
    max_side: usize,
}

struct LoadResult {
    generation: u64,
    key: String,
    outcome: Outcome,
}

enum Outcome {
    Loaded(egui::ColorImage),
    Missing,
    Dropped,
}

fn run_worker(shared: &Shared, results: &mpsc::Sender<LoadResult>, ctx: &egui::Context) {
    // Each location is examined, and its pack opened, once.
    let mut sources: HashMap<(PathBuf, ArtworkType), PackedFolder> = HashMap::new();
    let mut generation = 0;
    loop {
        let (request, wanted) = {
            let mut queue = shared.lock();
            loop {
                if queue.shutdown {
                    return;
                }
                if let Some(next) = queue.take_next() {
                    break next;
                }
                queue = shared
                    .wake
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };

        if request.generation != generation {
            // The locations changed; packs of the old ones are closed.
            sources.clear();
            generation = request.generation;
        }
        let outcome = if wanted {
            let source = sources
                .entry((request.location.clone(), request.artwork_type))
                .or_insert_with(|| {
                    PackedFolder::new(request.location.clone(), request.artwork_type.pack_names())
                });
            load_image(&request, source)
        } else {
            Outcome::Dropped
        };
        let result = LoadResult {
            generation: request.generation,
            key: request.key,
            outcome,
        };
        if results.send(result).is_err() {
            return;
        }
        // Also after a dropped request: if it is in view after all, the
        // pass this causes asks for it again.
        ctx.request_repaint();
    }
}

fn load_image(request: &Request, source: &PackedFolder) -> Outcome {
    let Some(bytes) = read_artwork(request, source) else {
        return Outcome::Missing;
    };
    let Ok(image) = image::load_from_memory(&bytes) else {
        return Outcome::Missing;
    };
    let side = u32::try_from(request.max_side).unwrap_or(u32::MAX);
    let image = if image.width() > side || image.height() > side {
        image.thumbnail(side, side)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Outcome::Loaded(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

fn read_artwork(request: &Request, source: &PackedFolder) -> Option<Vec<u8>> {
    let game_name = &request.game_name;
    let directory = &request.location;
    let pack = source.pack();

    // In a folder of packs, other archives are packs of other artwork, and
    // some are named like a game (`versus.zip`), so none is opened as one
    // game's archive.
    let archive = directory.join(format!("{game_name}.zip"));
    if pack.is_none()
        && archive.is_file()
        && let Some(bytes) = extract_from_zip(&archive, game_name)
    {
        return Some(bytes);
    }
    for extension in IMAGE_EXTENSIONS {
        if let Ok(bytes) = std::fs::read(directory.join(format!("{game_name}.{extension}"))) {
            return Some(bytes);
        }
    }
    if request.artwork_type == ArtworkType::Screenshot
        && let Some(bytes) = read_snapshot_folder(&directory.join(game_name), game_name)
    {
        return Some(bytes);
    }
    read_from_pack(pack?, game_name, request.artwork_type)
}

/// A pack holds `<game>.png` or, like MAME's own snapshots, a folder for each
/// game.
fn read_from_pack(pack: &ZipPack, game_name: &str, artwork_type: ArtworkType) -> Option<Vec<u8>> {
    let named = |extension| pack.read(&format!("{game_name}.{extension}"));
    if let Some(bytes) = IMAGE_EXTENSIONS.into_iter().find_map(named) {
        return Some(bytes);
    }
    let is_image = |name: &str| {
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        extension.is_some_and(|extension| IMAGE_EXTENSIONS.contains(&extension))
    };
    let images = pack.folder(game_name).iter();
    let mut images = images.filter(|(name, _)| is_image(name));
    let newest = images
        .clone()
        .filter_map(|(name, entry)| Some((snapshot_number(name)?, entry)))
        .max_by_key(|(number, _)| *number)
        .filter(|_| artwork_type == ArtworkType::Screenshot)
        .map(|(_, entry)| entry);
    let entry = newest.or_else(|| images.next().map(|(_, entry)| entry))?;
    pack.read_entry(*entry)
}

/// The number of a snapshot that MAME saved, from its file name.
fn snapshot_number(file_name: &str) -> Option<u32> {
    let (number, extension) = file_name.rsplit_once('.')?;
    let number = number.parse().ok()?;
    extension.eq_ignore_ascii_case("png").then_some(number)
}

/// MAME saves its own snapshots as `<game>/0000.png`, `<game>/0001.png`, ...
fn read_snapshot_folder(folder: &Path, game_name: &str) -> Option<Vec<u8>> {
    for extension in IMAGE_EXTENSIONS {
        if let Ok(bytes) = std::fs::read(folder.join(format!("{game_name}.{extension}"))) {
            return Some(bytes);
        }
    }
    // Otherwise the most recent numbered snapshot.
    let newest = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let number = snapshot_number(entry.file_name().to_str()?)?;
            Some((number, entry.path()))
        })
        .max_by_key(|(number, _)| *number)?;
    std::fs::read(newest.1).ok()
}

/// Find one game's image in an archive made for that game.
fn extract_from_zip(zip_path: &Path, game_name: &str) -> Option<Vec<u8>> {
    let file = File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let archive_len = archive.len();
    let game_name = game_name.to_lowercase();

    for index in 0..archive_len {
        let Ok(file) = archive.by_index(index) else {
            continue;
        };
        // An entry whose name cannot be decoded cannot match a game.
        let Ok(file_name) = file.name().map(|name| name.to_lowercase()) else {
            continue;
        };
        let is_image = IMAGE_EXTENSIONS
            .iter()
            .any(|extension| file_name.ends_with(&format!(".{extension}")));
        // The image may be named after the game, be MAME's first snapshot, or
        // simply be the only file.
        if is_image
            && (file_name.contains(&game_name) || file_name == "0000.png" || archive_len == 1)
            && let Some(bytes) = read_capped(file)
        {
            return Some(bytes);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageFormat, Rgba};
    use std::io::Write;
    use std::time::{Duration, Instant};

    /// A PNG of the given size, as artwork files are.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(width, height)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(contents).unwrap();
        }
        writer.finish().unwrap();
    }

    /// Stands in for the event loop: reports each time the loader wakes it.
    fn context() -> (egui::Context, mpsc::Receiver<()>) {
        let ctx = egui::Context::default();
        let (wake_tx, wake_rx) = mpsc::channel();
        ctx.set_request_repaint_callback(move |_| {
            let _ = wake_tx.send(());
        });
        (ctx, wake_rx)
    }

    /// One UI pass that asks for a game's artwork.
    fn ask(
        ctx: &egui::Context,
        loader: &mut ArtworkLoader,
        game_name: &str,
        artwork_type: ArtworkType,
        config: &AppConfig,
    ) -> Option<egui::TextureHandle> {
        let mut texture = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            texture = loader.load_artwork(ctx, game_name, artwork_type, config);
        });
        texture
    }

    /// Keep asking, as a window showing the game would, until it is answered.
    fn ask_until_answered(
        ctx: &egui::Context,
        wake: &mpsc::Receiver<()>,
        loader: &mut ArtworkLoader,
        game_name: &str,
        artwork_type: ArtworkType,
        config: &AppConfig,
    ) -> Option<egui::TextureHandle> {
        loop {
            let texture = ask(ctx, loader, game_name, artwork_type, config);
            if texture.is_some() || !loader.is_loading(game_name, artwork_type) {
                return texture;
            }
            wake.recv_timeout(Duration::from_secs(30))
                .expect("the loader must wake the window when it has an answer");
        }
    }

    #[test]
    fn the_newest_pass_is_served_first_in_the_order_it_asked() {
        let mut queue = Queue::default();
        for (key, pass) in [
            ("old", 1),
            ("hero", 3),
            ("flyer", 3),
            ("stale", 1),
            ("recent", 2),
        ] {
            queue.asked.insert(key.to_string(), pass);
            queue.requests.push(Request {
                generation: 0,
                key: key.to_string(),
                game_name: key.to_string(),
                artwork_type: ArtworkType::Screenshot,
                location: PathBuf::new(),
                max_side: 0,
            });
        }
        queue.latest_pass = 3;

        let mut served = Vec::new();
        while let Some((request, wanted)) = queue.take_next() {
            served.push((request.key, wanted));
        }
        // Asked for in the latest pass or the one before: still shown.
        // Anything older has been moved past.
        assert_eq!(
            served,
            [
                ("hero".to_string(), true),
                ("flyer".to_string(), true),
                ("recent".to_string(), true),
                ("old".to_string(), false),
                ("stale".to_string(), false),
            ]
        );
    }

    #[test]
    fn artwork_is_read_from_the_pack_in_the_configured_folder() {
        let extras = tempfile::tempdir().unwrap();
        write_zip(
            &extras.path().join("snap.zip"),
            &[("pacman.png", &png(4, 3)), ("galaga.png", &png(2, 2))],
        );
        write_zip(
            &extras.path().join("titles.zip"),
            &[("pacman.png", &png(8, 6))],
        );
        let config = AppConfig {
            snap_path: Some(extras.path().to_path_buf()),
            title_path: Some(extras.path().join("titles.zip")),
            flyer_path: Some(extras.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();

        // The first answer is immediate: nothing yet, and it is on its way.
        assert!(
            ask(
                &ctx,
                &mut loader,
                "pacman",
                ArtworkType::Screenshot,
                &config
            )
            .is_none()
        );
        assert!(loader.is_loading("pacman", ArtworkType::Screenshot));

        let snapshot = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "pacman",
            ArtworkType::Screenshot,
            &config,
        );
        assert_eq!(snapshot.unwrap().size(), [4, 3]);
        let title = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "pacman",
            ArtworkType::Title,
            &config,
        );
        assert_eq!(title.unwrap().size(), [8, 6]);

        // Missing from the pack, and a kind of artwork with no pack there.
        for (game_name, artwork_type) in [
            ("dkong", ArtworkType::Screenshot),
            ("pacman", ArtworkType::Flyer),
        ] {
            let texture =
                ask_until_answered(&ctx, &wake, &mut loader, game_name, artwork_type, &config);
            assert!(texture.is_none(), "{game_name} {artwork_type:?}");
            assert!(!loader.is_loading(game_name, artwork_type));
        }
        // No location configured: nothing to wait for.
        assert!(ask(&ctx, &mut loader, "pacman", ArtworkType::Pcb, &config).is_none());
        assert!(!loader.is_loading("pacman", ArtworkType::Pcb));
    }

    #[test]
    fn a_pack_of_other_artwork_is_never_read_as_one_games_archive() {
        // `versus` is the name of a MAME machine and of an EXTRAs pack.
        let extras = tempfile::tempdir().unwrap();
        write_zip(
            &extras.path().join("snap.zip"),
            &[("pacman.png", &png(4, 3))],
        );
        write_zip(
            &extras.path().join("versus.zip"),
            &[("sf2.png", &png(9, 9))],
        );
        let config = AppConfig {
            snap_path: Some(extras.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();
        let texture = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "versus",
            ArtworkType::Screenshot,
            &config,
        );
        assert!(texture.is_none());
    }

    #[test]
    fn a_folder_without_a_pack_is_searched_for_each_games_own_files() {
        let snaps = tempfile::tempdir().unwrap();
        std::fs::write(snaps.path().join("pacman.png"), png(4, 3)).unwrap();
        write_zip(
            &snaps.path().join("galaga.zip"),
            &[("readme.txt", b"not an image"), ("GALAGA.PNG", &png(5, 5))],
        );
        std::fs::create_dir(snaps.path().join("dkong")).unwrap();
        std::fs::write(snaps.path().join("dkong").join("0000.png"), png(1, 1)).unwrap();
        std::fs::write(snaps.path().join("dkong").join("0002.png"), png(6, 6)).unwrap();
        let config = AppConfig {
            snap_path: Some(snaps.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();
        for (game_name, size) in [("pacman", [4, 3]), ("galaga", [5, 5]), ("dkong", [6, 6])] {
            let texture = ask_until_answered(
                &ctx,
                &wake,
                &mut loader,
                game_name,
                ArtworkType::Screenshot,
                &config,
            );
            assert_eq!(texture.unwrap().size(), size, "{game_name}");
        }
        // An archive of several files does not answer for another game.
        assert!(extract_from_zip(&snaps.path().join("galaga.zip"), "mspacman").is_none());
    }

    #[test]
    fn large_artwork_is_scaled_down_and_memory_is_bounded() {
        let flyers = tempfile::tempdir().unwrap();
        std::fs::write(
            flyers.path().join("big.png"),
            png(MAX_ARTWORK_SIDE as u32 * 2, 100),
        )
        .unwrap();
        for name in ["one", "two", "three"] {
            std::fs::write(flyers.path().join(format!("{name}.png")), png(10, 10)).unwrap();
        }
        let config = AppConfig {
            flyer_path: Some(flyers.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();
        let big = ask_until_answered(&ctx, &wake, &mut loader, "big", ArtworkType::Flyer, &config);
        assert_eq!(big.unwrap().size(), [MAX_ARTWORK_SIDE, 50]);

        // Room for two 10x10 images: loading a third releases the oldest.
        loader.clear_cache();
        loader.texture_budget = 2 * 10 * 10 * 4;
        for name in ["one", "two", "three"] {
            assert!(
                ask_until_answered(&ctx, &wake, &mut loader, name, ArtworkType::Flyer, &config)
                    .is_some()
            );
        }
        assert_eq!(loader.textures.len(), 2);
        assert!(
            !loader
                .textures
                .contains_key(&cache_key("one", ArtworkType::Flyer))
        );
        assert_eq!(loader.texture_bytes, loader.texture_budget);
    }

    #[test]
    fn pointing_artwork_somewhere_else_looks_there_for_what_was_missing() {
        let empty = tempfile::tempdir().unwrap();
        let snaps = tempfile::tempdir().unwrap();
        std::fs::write(snaps.path().join("pacman.png"), png(4, 3)).unwrap();
        let mut config = AppConfig {
            snap_path: Some(empty.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();
        let missing = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "pacman",
            ArtworkType::Screenshot,
            &config,
        );
        assert!(missing.is_none());

        config.snap_path = Some(snaps.path().to_path_buf());
        let found = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "pacman",
            ArtworkType::Screenshot,
            &config,
        );
        assert_eq!(found.unwrap().size(), [4, 3]);
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_read_never_blocks_the_window_and_stale_requests_are_dropped() {
        let snaps = tempfile::tempdir().unwrap();
        // Reading a FIFO blocks until something is written to it: a stand-in
        // for a drive that takes seconds to answer.
        let slow = snaps.path().join("slow.png");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&slow)
                .status()
                .unwrap()
                .success()
        );
        for name in ["second", "third", "fourth"] {
            std::fs::write(snaps.path().join(format!("{name}.png")), png(4, 3)).unwrap();
        }
        let config = AppConfig {
            snap_path: Some(snaps.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();

        // The user moves through four games while the first is still being
        // read. Each pass returns at once.
        let started = std::time::Instant::now();
        assert!(ask(&ctx, &mut loader, "slow", ArtworkType::Screenshot, &config).is_none());
        // The loading thread has taken the request once none is waiting; it
        // is then stuck reading.
        let shared = Arc::clone(&loader.worker.as_ref().unwrap().shared);
        while !shared.lock().requests.is_empty() {
            assert!(started.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(1));
        }
        for name in ["second", "third", "fourth"] {
            assert!(ask(&ctx, &mut loader, name, ArtworkType::Screenshot, &config).is_none());
        }
        assert!(started.elapsed() < Duration::from_secs(30));
        assert_eq!(loader.pending.len(), 4);

        // The drive answers at last. Writing waits for the reader, so it is
        // done on a thread that the test can give up on.
        let (written_tx, written_rx) = mpsc::channel();
        let image = png(2, 2);
        std::thread::spawn(move || {
            std::fs::write(&slow, image).unwrap();
            let _ = written_tx.send(());
        });
        written_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("the loading thread never read the slow file");
        let fourth = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "fourth",
            ArtworkType::Screenshot,
            &config,
        );
        assert_eq!(fourth.unwrap().size(), [4, 3]);

        // What the user moved past is given up, not loaded behind their back,
        // and can be asked for again.
        while !loader.pending.is_empty() {
            wake.recv_timeout(Duration::from_secs(30)).unwrap();
            ask(
                &ctx,
                &mut loader,
                "fourth",
                ArtworkType::Screenshot,
                &config,
            );
        }
        let key = |name| cache_key(name, ArtworkType::Screenshot);
        assert!(!loader.textures.contains_key(&key("second")));
        assert!(!loader.misses.contains(&key("second")));
        let second = ask_until_answered(
            &ctx,
            &wake,
            &mut loader,
            "second",
            ArtworkType::Screenshot,
            &config,
        );
        assert_eq!(second.unwrap().size(), [4, 3]);
    }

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
        let dir = tempfile::tempdir().unwrap();

        // snap.zip with direct entry and nested numbered subdir
        {
            let file = File::create(dir.path().join("snap.zip")).unwrap();
            let mut w = zip::ZipWriter::new(file);
            w.start_file("pacman.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(&make_png_bytes([255, 255, 0, 255])).unwrap();
            w.start_file("galaga/0000.png", zip::write::SimpleFileOptions::default())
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
            w.start_file(entry, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(&make_png_bytes([100, 150, 200, 255])).unwrap();
            w.finish().unwrap();
        }

        let config = AppConfig {
            snap_path: Some(dir.path().to_path_buf()),
            flyer_path: Some(dir.path().to_path_buf()),
            title_path: Some(dir.path().to_path_buf()),
            cabinet_path: Some(dir.path().to_path_buf()),
            marquee_path: Some(dir.path().to_path_buf()),
            pcb_path: Some(dir.path().to_path_buf()),
            ..Default::default()
        };

        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();

        // First call is non-blocking and returns None while queued off-thread
        assert!(
            loader
                .load_artwork(&ctx, "pacman", ArtworkType::Screenshot, &config)
                .is_none()
        );
        assert!(loader.is_loading("pacman", ArtworkType::Screenshot));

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

        // Missing entry is remembered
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

        loader.clear_cache();
        assert_eq!(loader.cached_texture_count(), 0);
        assert!(!loader.is_missed("no_such_rom", ArtworkType::Screenshot));
    }

    #[test]
    fn bounded_lru_evicts_oldest_unused_textures() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(
                dir.path().join(format!("{}.png", name)),
                make_png_bytes([10, 20, 30, 255]),
            )
            .unwrap();
        }

        let config = AppConfig {
            snap_path: Some(dir.path().to_path_buf()),
            ..Default::default()
        };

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
                .textures
                .contains_key(&cache_key("a", ArtworkType::Screenshot))
        );
        assert!(
            loader
                .textures
                .contains_key(&cache_key("c", ArtworkType::Screenshot))
        );
        assert!(
            !loader
                .textures
                .contains_key(&cache_key("b", ArtworkType::Screenshot))
        );
    }

    #[test]
    fn concurrent_multi_category_initialization_loads_all_six_types() {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["marquee", "title", "snap", "flyer", "cabinet", "pcb"] {
            let sub_dir = dir.path().join(sub);
            std::fs::create_dir_all(&sub_dir).unwrap();
            std::fs::write(
                sub_dir.join("pacman.png"),
                make_png_bytes([10, 200, 30, 255]),
            )
            .unwrap();
        }

        let config = AppConfig {
            marquee_path: Some(dir.path().join("marquee")),
            title_path: Some(dir.path().join("title")),
            snap_path: Some(dir.path().join("snap")),
            flyer_path: Some(dir.path().join("flyer")),
            cabinet_path: Some(dir.path().join("cabinet")),
            pcb_path: Some(dir.path().join("pcb")),
            ..Default::default()
        };

        let mut loader = ArtworkLoader::new();
        let ctx = egui::Context::default();

        // Simulate Detail view first frame: queue all 6 ArtworkType categories in the same frame
        // (each transitions its location from None -> Some).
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
            loader.receive_results(&ctx, 0);
            if all_types
                .iter()
                .all(|&t| loader.textures.contains_key(&cache_key("pacman", t)))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        for art_type in all_types {
            assert!(
                !loader.is_loading("pacman", art_type),
                "{:?} should not remain waiting",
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
    fn oversized_non_square_artwork_downscales_preserving_aspect_ratio() {
        let dir = tempfile::tempdir().unwrap();
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(4096, 1024, Rgba([40, 120, 220, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, ImageFormat::Png)
            .unwrap();
        std::fs::write(dir.path().join("wide.png"), cursor.into_inner()).unwrap();

        let config = AppConfig {
            snap_path: Some(dir.path().to_path_buf()),
            ..Default::default()
        };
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

    /// A loader whose answers come from the test.
    fn answered_by_hand() -> (ArtworkLoader, mpsc::Sender<LoadResult>) {
        let (sender, results) = mpsc::channel();
        let mut loader = ArtworkLoader::new();
        loader.worker = Some(Worker {
            shared: Arc::default(),
            results,
        });
        (loader, sender)
    }

    fn answer(game_name: &str, generation: u64, size: Option<[usize; 2]>) -> LoadResult {
        LoadResult {
            generation,
            key: cache_key(game_name, ArtworkType::Screenshot),
            outcome: size.map_or(Outcome::Missing, |size| {
                Outcome::Loaded(egui::ColorImage::filled(size, egui::Color32::WHITE))
            }),
        }
    }

    #[test]
    fn stale_generation_result_is_discarded_without_clearing_newer_in_flight() {
        let ctx = egui::Context::default();
        let (mut loader, sender) = answered_by_hand();
        loader.clear_cache();
        for game in ["pacman", "galaga"] {
            let key = cache_key(game, ArtworkType::Screenshot);
            loader.pending.insert(key);
        }

        // Answers to what was asked before the cache was cleared.
        sender.send(answer("pacman", 0, Some([2, 2]))).unwrap();
        sender.send(answer("galaga", 0, None)).unwrap();
        loader.receive_results(&ctx, 0);
        assert!(loader.is_loading("pacman", ArtworkType::Screenshot));
        assert!(loader.is_loading("galaga", ArtworkType::Screenshot));
        assert_eq!(loader.cached_texture_count(), 0);
        assert!(!loader.is_missed("galaga", ArtworkType::Screenshot));

        sender.send(answer("pacman", 1, Some([2, 2]))).unwrap();
        loader.receive_results(&ctx, 0);
        assert!(!loader.is_loading("pacman", ArtworkType::Screenshot));
        assert_eq!(loader.cached_texture_count(), 1);
        assert!(loader.is_loading("galaga", ArtworkType::Screenshot));
    }

    #[test]
    fn oversized_or_empty_results_are_rejected_without_panic() {
        let ctx = egui::Context::default();
        let (mut loader, sender) = answered_by_hand();
        let max_side = ctx.input(|input| input.max_texture_side);
        for (game, size) in [("oversized", [max_side + 1, 1]), ("zero", [0, 10])] {
            let key = cache_key(game, ArtworkType::Screenshot);
            loader.pending.insert(key);
            sender.send(answer(game, 0, Some(size))).unwrap();
        }
        loader.receive_results(&ctx, 0);
        assert_eq!(loader.cached_texture_count(), 0);
        for game in ["oversized", "zero"] {
            assert!(!loader.is_loading(game, ArtworkType::Screenshot));
            assert!(loader.is_missed(game, ArtworkType::Screenshot));
        }
    }

    #[test]
    fn snapshots_that_mame_saved_beside_a_pack_are_shown() {
        let snaps = tempfile::tempdir().unwrap();
        write_zip(
            &snaps.path().join("snap.zip"),
            &[
                ("pacman.png", &png(4, 3)),
                ("snap/ket/0000.png", &png(1, 1)),
                ("snap/ket/0003.png", &png(3, 3)),
                ("snap/ket/notes.txt", b"text"),
            ],
        );
        std::fs::create_dir(snaps.path().join("dkong")).unwrap();
        std::fs::write(snaps.path().join("dkong/0001.png"), png(6, 6)).unwrap();
        let config = AppConfig {
            snap_path: Some(snaps.path().to_path_buf()),
            ..Default::default()
        };
        let (ctx, wake) = context();
        let mut loader = ArtworkLoader::new();
        for (game_name, size) in [("pacman", [4, 3]), ("dkong", [6, 6]), ("ket", [3, 3])] {
            let kind = ArtworkType::Screenshot;
            let texture = ask_until_answered(&ctx, &wake, &mut loader, game_name, kind, &config);
            assert_eq!(texture.unwrap().size(), size, "{game_name}");
        }
    }
}
