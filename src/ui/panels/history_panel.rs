// src/ui/history_panel.rs
use crate::models::AppConfig;
use eframe::egui;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};

/// Tab selection for history panel
#[derive(Debug, Clone, Copy, PartialEq)]
enum HistoryTab {
    History,  // history.xml
    MameInfo, // mameinfo.dat
    Other,    // Other DAT files (command, hiscore, gameinit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SourceKind {
    History,
    MameInfo,
    Command,
    Hiscore,
    GameInit,
}

impl SourceKind {
    fn cache_prefix(self) -> &'static str {
        match self {
            SourceKind::History => "history_xml_",
            SourceKind::MameInfo => "mameinfo_",
            SourceKind::Command => "command_",
            SourceKind::Hiscore => "hiscore_",
            SourceKind::GameInit => "gameinit_",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileSignature {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl FileSignature {
    fn from_path(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            path: path.to_path_buf(),
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

/// Shared read-only index for a parsed `history.xml` or MAME `.dat` file.
#[derive(Debug, Clone, Default)]
pub struct IndexedArchive {
    entries: Vec<String>,
    key_to_entry: HashMap<String, usize>,
}

impl IndexedArchive {
    pub fn get(&self, rom_name: &str) -> Option<&str> {
        let key = rom_name.trim().to_lowercase();
        let idx = *self.key_to_entry.get(&key)?;
        self.entries.get(idx).map(String::as_str)
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn key_count(&self) -> usize {
        self.key_to_entry.len()
    }
}

#[derive(Clone)]
struct CachedSource {
    sig: FileSignature,
    archive: Arc<IndexedArchive>,
}

struct IndexBuildResult {
    kind: SourceKind,
    sig: FileSignature,
    generation: u64,
    result: Result<Arc<IndexedArchive>, String>,
}

/// HistoryPanel displays game history and information from various DAT files
pub struct HistoryPanel {
    /// Cache of loaded history data
    history_cache: HashMap<String, String>,
    /// Cache misses too; large DAT files are expensive to scan repeatedly.
    missing_cache: HashSet<String>,
    /// Currently selected game
    current_game: Option<String>,
    /// Normalized ROM name (without `.zip`) for the current game
    current_rom_name: Option<String>,
    /// Cached display text for current game
    current_display_text: String,
    /// Whether we're currently loading data
    is_loading: bool,
    /// Currently selected tab
    selected_tab: HistoryTab,
    /// Whether the user explicitly clicked a tab for the current game
    user_selected_tab: bool,
    /// Separate display texts for each tab
    history_text: String,
    mameinfo_text: String,
    other_text: String,
    /// One-time indexed files keyed by SourceKind and verified by FileSignature
    indexed_sources: HashMap<SourceKind, CachedSource>,
    /// Sources currently indexing in background threads
    pending_sources: HashMap<SourceKind, FileSignature>,
    /// Failed source signatures (avoid respawning on missing/corrupt files until modified)
    failed_sources: HashMap<SourceKind, FileSignature>,
    /// Background indexing channel
    result_tx: mpsc::Sender<IndexBuildResult>,
    result_rx: mpsc::Receiver<IndexBuildResult>,
    /// Generation incremented on clear_cache()
    generation: u64,
    /// Forces re-evaluation on next set_selected_game after clear_cache()
    cache_dirty: bool,
    /// Optional egui context captured during show()/show_redesign_reader() for repaint wakeup
    egui_ctx: Option<egui::Context>,
}

impl HistoryPanel {
    pub fn new() -> Self {
        let (result_tx, result_rx) = mpsc::channel();
        Self {
            history_cache: HashMap::new(),
            missing_cache: HashSet::new(),
            current_game: None,
            current_rom_name: None,
            current_display_text: String::new(),
            is_loading: false,
            selected_tab: HistoryTab::History,
            user_selected_tab: false,
            history_text: String::new(),
            mameinfo_text: String::new(),
            other_text: String::new(),
            indexed_sources: HashMap::new(),
            pending_sources: HashMap::new(),
            failed_sources: HashMap::new(),
            result_tx,
            result_rx,
            generation: 0,
            cache_dirty: false,
            egui_ctx: None,
        }
    }

    /// Update the selected game and trigger background indexing if needed
    pub fn set_selected_game(
        &mut self,
        game_name: Option<String>,
        rom_name: Option<String>,
        config: &AppConfig,
    ) {
        let background_updated = self.poll_background_results();
        let sources_changed = self.sync_and_spawn_sources(config);

        let rom_clean = rom_name.map(|name| {
            name.strip_suffix(".zip")
                .unwrap_or(&name)
                .trim()
                .to_string()
        });

        let game_changed = self.current_game != game_name || self.current_rom_name != rom_clean;
        let selection_changed = game_changed || self.cache_dirty;

        if game_changed {
            self.user_selected_tab = false;
        }

        if selection_changed || background_updated || sources_changed {
            self.current_game = game_name;
            self.current_rom_name = rom_clean;
            self.cache_dirty = false;
            self.refresh_texts();
        }

        self.is_loading = self.current_game.is_some() && !self.pending_sources.is_empty();
    }

    fn sync_and_spawn_sources(&mut self, config: &AppConfig) -> bool {
        let configured: [(SourceKind, Option<&PathBuf>); 5] = [
            (SourceKind::History, config.history_path.as_ref()),
            (SourceKind::MameInfo, config.mameinfo_dat_path.as_ref()),
            (SourceKind::Command, config.command_dat_path.as_ref()),
            (SourceKind::Hiscore, config.hiscore_dat_path.as_ref()),
            (SourceKind::GameInit, config.gameinit_dat_path.as_ref()),
        ];

        let mut changed = false;

        for (kind, path_opt) in configured {
            let current_sig = path_opt.and_then(|p| FileSignature::from_path(p));

            match current_sig {
                None => {
                    if self.indexed_sources.remove(&kind).is_some() {
                        self.invalidate_source_caches(kind);
                        changed = true;
                    }
                    self.pending_sources.remove(&kind);
                    self.failed_sources.remove(&kind);
                }
                Some(sig) => {
                    if self
                        .indexed_sources
                        .get(&kind)
                        .is_some_and(|cached| cached.sig == sig)
                    {
                        continue;
                    }

                    // Configured path/size/mtime changed -> drop stale caches
                    if self.indexed_sources.remove(&kind).is_some() {
                        self.invalidate_source_caches(kind);
                        changed = true;
                    }

                    if self
                        .failed_sources
                        .get(&kind)
                        .is_some_and(|failed_sig| failed_sig == &sig)
                    {
                        continue;
                    }

                    if self
                        .pending_sources
                        .get(&kind)
                        .is_some_and(|pending_sig| pending_sig == &sig)
                    {
                        continue;
                    }

                    // Spawn one-time background indexing task for this source
                    self.invalidate_source_caches(kind);
                    self.failed_sources.remove(&kind);
                    self.pending_sources.insert(kind, sig.clone());

                    let tx = self.result_tx.clone();
                    let generation = self.generation;
                    let ctx_opt = self.egui_ctx.clone();
                    let sig_clone = sig.clone();

                    std::thread::spawn(move || {
                        let parsed = match kind {
                            SourceKind::History => index_history_xml(&sig_clone.path),
                            _ => index_dat_file(&sig_clone.path),
                        };
                        let result = parsed.map(Arc::new);
                        let _ = tx.send(IndexBuildResult {
                            kind,
                            sig: sig_clone,
                            generation,
                            result,
                        });
                        if let Some(ctx) = ctx_opt {
                            ctx.request_repaint();
                        }
                    });

                    changed = true;
                }
            }
        }

        changed
    }

    fn invalidate_source_caches(&mut self, kind: SourceKind) {
        let prefix = kind.cache_prefix();
        self.history_cache.retain(|k, _| !k.starts_with(prefix));
        self.missing_cache.retain(|k| !k.starts_with(prefix));
    }

    fn poll_background_results(&mut self) -> bool {
        let mut updated = false;
        while let Ok(msg) = self.result_rx.try_recv() {
            if msg.generation != self.generation {
                continue;
            }

            // Only apply if it matches the currently pending signature for this source
            let matches_pending = self
                .pending_sources
                .get(&msg.kind)
                .is_some_and(|pending_sig| pending_sig == &msg.sig);

            if !matches_pending {
                continue;
            }

            self.pending_sources.remove(&msg.kind);
            self.invalidate_source_caches(msg.kind);

            match msg.result {
                Ok(archive) => {
                    self.indexed_sources.insert(
                        msg.kind,
                        CachedSource {
                            sig: msg.sig,
                            archive,
                        },
                    );
                }
                Err(err) => {
                    log::warn!("Error indexing {:?}: {}", msg.kind, err);
                    self.failed_sources.insert(msg.kind, msg.sig);
                }
            }
            updated = true;
        }
        updated
    }

    fn lookup_source(&mut self, kind: SourceKind, rom_name: &str) -> Option<String> {
        let cache_key = format!("{}{}", kind.cache_prefix(), rom_name.to_lowercase());
        if let Some(cached) = self.history_cache.get(&cache_key) {
            return Some(cached.clone());
        }
        if self.missing_cache.contains(&cache_key) {
            return None;
        }

        let source = self.indexed_sources.get(&kind)?;
        if let Some(entry_text) = source.archive.get(rom_name) {
            let text = entry_text.to_string();
            self.history_cache.insert(cache_key, text.clone());
            Some(text)
        } else {
            self.missing_cache.insert(cache_key);
            None
        }
    }

    fn refresh_texts(&mut self) {
        self.history_text.clear();
        self.mameinfo_text.clear();
        self.other_text.clear();
        self.current_display_text.clear();

        let Some(rom_name) = self.current_rom_name.clone() else {
            return;
        };
        if rom_name.is_empty() {
            return;
        }

        if let Some(text) = self.lookup_source(SourceKind::History, &rom_name) {
            self.history_text = text;
        }

        if let Some(text) = self.lookup_source(SourceKind::MameInfo, &rom_name) {
            self.mameinfo_text = text;
        }

        let mut other_combined = String::new();
        for (kind, header) in [
            (SourceKind::Command, "=== Commands ==="),
            (SourceKind::Hiscore, "=== High Score Info ==="),
            (SourceKind::GameInit, "=== Game Init Info ==="),
        ] {
            if let Some(text) = self.lookup_source(kind, &rom_name) {
                if !other_combined.is_empty() {
                    other_combined.push_str("\n\n");
                }
                other_combined.push_str(header);
                other_combined.push('\n');
                other_combined.push_str(&text);
            }
        }
        self.other_text = other_combined;

        if !self.user_selected_tab {
            self.selected_tab = if !self.history_text.is_empty() {
                HistoryTab::History
            } else if !self.mameinfo_text.is_empty() {
                HistoryTab::MameInfo
            } else if !self.other_text.is_empty() {
                HistoryTab::Other
            } else {
                HistoryTab::History
            };
        }
    }

    /// Show the history panel
    pub fn show(&mut self, ui: &mut egui::Ui, _config: &AppConfig) {
        self.egui_ctx = Some(ui.ctx().clone());
        if self.poll_background_results() {
            self.refresh_texts();
        }
        self.is_loading = self.current_game.is_some() && !self.pending_sources.is_empty();
        if self.is_loading {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }

        ui.group(|ui| {
            ui.heading("Game Information");
            ui.add_space(8.0); // Add some spacing after heading

            // Add tab selector if a game is selected
            if self.current_game.is_some() && !self.is_loading {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(4.0); // Add left padding
                    if ui
                        .selectable_label(
                            matches!(self.selected_tab, HistoryTab::History),
                            "History",
                        )
                        .clicked()
                    {
                        self.selected_tab = HistoryTab::History;
                        self.user_selected_tab = true;
                    }
                    ui.separator();
                    if ui
                        .selectable_label(
                            matches!(self.selected_tab, HistoryTab::MameInfo),
                            "MAME Info",
                        )
                        .clicked()
                    {
                        self.selected_tab = HistoryTab::MameInfo;
                        self.user_selected_tab = true;
                    }
                    ui.separator();
                    if ui
                        .selectable_label(matches!(self.selected_tab, HistoryTab::Other), "Other")
                        .clicked()
                    {
                        self.selected_tab = HistoryTab::Other;
                        self.user_selected_tab = true;
                    }
                    ui.add_space(4.0); // Add right padding
                });
                ui.separator();
                ui.add_space(4.0); // Add spacing after tabs
            }

            egui::ScrollArea::vertical()
                .auto_shrink([false, true]) // Allow vertical shrinking but not horizontal
                .max_height(ui.available_height() - 50.0) // Use most of available height
                .show(ui, |ui| {
                    if self.is_loading {
                        ui.centered_and_justified(|ui| {
                            ui.label("Loading history data...");
                        });
                    } else if self.current_game.is_some() {
                        // Get the content for the selected tab
                        let content = match self.selected_tab {
                            HistoryTab::History => &self.history_text,
                            HistoryTab::MameInfo => &self.mameinfo_text,
                            HistoryTab::Other => &self.other_text,
                        };

                        if content.is_empty() {
                            match self.selected_tab {
                                HistoryTab::History => {
                                    ui.label("No history information available for this game.");
                                    ui.label("Configure history.xml path in Directories settings.");
                                }
                                HistoryTab::MameInfo => {
                                    ui.label("No MAME info available for this game.");
                                    ui.label(
                                        "Configure mameinfo.dat path in Directories settings.",
                                    );
                                }
                                HistoryTab::Other => {
                                    ui.label("No additional information available for this game.");
                                    ui.label("Configure DAT file paths in Directories settings.");
                                }
                            }
                        } else {
                            ui.add(
                                egui::TextEdit::multiline(&mut content.as_str())
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(20)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(ui.style().visuals.text_color()),
                            );
                        }
                    } else {
                        ui.label("Select a game to view its history and information.");
                    }
                });
        });
    }

    /// Show history in the redesign detail page without nesting another
    /// scrolling text editor inside the page scroll area.
    pub fn show_redesign_reader(&mut self, ui: &mut egui::Ui, min_body_height: f32) {
        self.egui_ctx = Some(ui.ctx().clone());
        if self.poll_background_results() {
            self.refresh_texts();
        }
        self.is_loading = self.current_game.is_some() && !self.pending_sources.is_empty();
        if self.is_loading {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }

        ui.label(egui::RichText::new("Game Information").size(18.0).strong());
        ui.add_space(10.0);

        if self.current_game.is_some() && !self.is_loading {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (tab, label) in [
                    (HistoryTab::History, "History"),
                    (HistoryTab::MameInfo, "MAME Info"),
                    (HistoryTab::Other, "Other"),
                ] {
                    if ui
                        .selectable_label(matches!(self.selected_tab, t if t == tab), label)
                        .clicked()
                    {
                        self.selected_tab = tab;
                        self.user_selected_tab = true;
                    }
                }
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(10.0);
        }

        ui.scope(|ui| {
            ui.set_min_height(min_body_height.max(160.0));
            if self.is_loading {
                ui.centered_and_justified(|ui| {
                    ui.label("Loading history data...");
                });
            } else if self.current_game.is_some() {
                let content = match self.selected_tab {
                    HistoryTab::History => &self.history_text,
                    HistoryTab::MameInfo => &self.mameinfo_text,
                    HistoryTab::Other => &self.other_text,
                };

                if content.is_empty() {
                    match self.selected_tab {
                        HistoryTab::History => {
                            ui.label("No history entry loaded for this set.");
                            ui.label(
                                "Point history.xml in Settings -> Directories to enable game history.",
                            );
                        }
                        HistoryTab::MameInfo => {
                            ui.label("No MAME info loaded for this set.");
                            ui.label(
                                "Point mameinfo.dat in Settings -> Directories to enable MAME info.",
                            );
                        }
                        HistoryTab::Other => {
                            ui.label("No additional DAT information loaded for this set.");
                            ui.label(
                                "Point command.dat, hiscore.dat, or gameinit.dat in Directories.",
                            );
                        }
                    }
                } else {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(content)
                                .monospace()
                                .size(12.0)
                                .color(ui.style().visuals.text_color()),
                        )
                        .wrap(),
                    );
                }
            } else {
                ui.label("Select a game to view its history and information.");
            }
        });
    }

    /// Clear the cache (useful when files are updated)
    pub fn clear_cache(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.history_cache.clear();
        self.missing_cache.clear();
        self.indexed_sources.clear();
        self.pending_sources.clear();
        self.failed_sources.clear();
        self.history_text.clear();
        self.mameinfo_text.clear();
        self.other_text.clear();
        self.current_display_text.clear();
        self.is_loading = false;
        self.cache_dirty = true;
    }

    /// Alias for `clear_cache`
    pub fn clear_caches(&mut self) {
        self.clear_cache();
    }

    pub fn history_text(&self) -> &str {
        &self.history_text
    }

    pub fn mameinfo_text(&self) -> &str {
        &self.mameinfo_text
    }
}

impl Default for HistoryPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Stream-index a `history.xml` file in one pass, properly unescaping `Event::GeneralRef` entities.
pub fn index_history_xml(path: &Path) -> Result<IndexedArchive, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open {:?}: {}", path, e))?;
    let mut reader = Reader::from_reader(BufReader::new(file));
    // Keep trim_text(false) so whitespace around Event::GeneralRef entities (e.g. "A &amp; B") is preserved.
    reader.config_mut().trim_text(false);

    let mut buf = Vec::new();
    let mut entries = Vec::new();
    let mut key_to_entry = HashMap::new();

    let mut in_entry = false;
    let mut in_systems = false;
    let mut in_software = false;
    let mut in_text = false;
    let mut truncated_contribute = false;
    let mut current_keys: Vec<String> = Vec::new();
    let mut entry_text = String::new();

    let append_chunk = |chunk: &str, out: &mut String, truncated: &mut bool| {
        out.push_str(chunk);
        if let Some(pos) = out.find("-CONTRIBUTE-") {
            out.truncate(pos);
            *truncated = true;
        }
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"entry" => {
                    in_entry = true;
                    in_systems = false;
                    in_software = false;
                    in_text = false;
                    truncated_contribute = false;
                    current_keys.clear();
                    entry_text.clear();
                }
                b"systems" if in_entry => {
                    in_systems = true;
                }
                b"software" if in_entry => {
                    in_software = true;
                }
                b"system" if in_systems => {
                    extract_name_attr(e, &reader, &mut current_keys);
                }
                b"item" if in_software => {
                    extract_name_attr(e, &reader, &mut current_keys);
                }
                b"text" if in_entry => {
                    in_text = true;
                    truncated_contribute = false;
                    entry_text.clear();
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"system" if in_systems => {
                    extract_name_attr(e, &reader, &mut current_keys);
                }
                b"item" if in_software => {
                    extract_name_attr(e, &reader, &mut current_keys);
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_text && !truncated_contribute => {
                let text = match reader.decoder().decode(&e) {
                    Ok(cow) => cow.into_owned(),
                    Err(_) => String::from_utf8_lossy(&e).into_owned(),
                };
                append_chunk(&text, &mut entry_text, &mut truncated_contribute);
            }
            Ok(Event::CData(e)) if in_text && !truncated_contribute => {
                let text = match reader.decoder().decode(&e) {
                    Ok(cow) => cow.into_owned(),
                    Err(_) => String::from_utf8_lossy(&e).into_owned(),
                };
                append_chunk(&text, &mut entry_text, &mut truncated_contribute);
            }
            Ok(Event::GeneralRef(r)) if in_text && !truncated_contribute => {
                if let Ok(Some(ch)) = r.resolve_char_ref() {
                    let mut tmp = [0u8; 4];
                    append_chunk(
                        ch.encode_utf8(&mut tmp),
                        &mut entry_text,
                        &mut truncated_contribute,
                    );
                } else {
                    let entity_name = match reader.decoder().decode(r.as_ref()) {
                        Ok(cow) => cow.into_owned(),
                        Err(_) => String::from_utf8_lossy(r.as_ref()).into_owned(),
                    };
                    if let Some(resolved) = quick_xml::escape::resolve_xml_entity(&entity_name) {
                        append_chunk(resolved, &mut entry_text, &mut truncated_contribute);
                    } else {
                        let fallback = format!("&{};", entity_name);
                        append_chunk(&fallback, &mut entry_text, &mut truncated_contribute);
                    }
                }
            }
            Ok(Event::End(ref e)) => match e.name().as_ref() {
                b"systems" => in_systems = false,
                b"software" => in_software = false,
                b"text" if in_text => in_text = false,
                b"entry" if in_entry => {
                    let trimmed = entry_text.trim().to_string();
                    if !current_keys.is_empty() && !trimmed.is_empty() {
                        let entry_idx = entries.len();
                        entries.push(trimmed);
                        for key in current_keys.drain(..) {
                            key_to_entry.entry(key).or_insert(entry_idx);
                        }
                    }
                    in_entry = false;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(format!(
                    "Error parsing history.xml at position {}: {:?}",
                    reader.buffer_position(),
                    e
                ));
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(IndexedArchive {
        entries,
        key_to_entry,
    })
}

fn extract_name_attr<R: std::io::BufRead>(
    e: &quick_xml::events::BytesStart<'_>,
    reader: &Reader<R>,
    keys: &mut Vec<String>,
) {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == b"name" {
            let value = attr
                .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, reader.decoder())
                .map(|v| v.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(&attr.value).into_owned());
            let trimmed = value.trim().to_lowercase();
            if !trimmed.is_empty() {
                keys.push(trimmed);
            }
        }
    }
}

/// Index a MAME DAT file (`mameinfo.dat`, `command.dat`, `hiscore.dat`, `gameinit.dat`, `story.dat`).
pub fn index_dat_file(path: &Path) -> Result<IndexedArchive, String> {
    let bytes = fs::read(path).map_err(|e| format!("Failed to read {:?}: {}", path, e))?;
    let content = String::from_utf8_lossy(&bytes);
    Ok(parse_dat_text(&content))
}

/// Parse MAME DAT text into an `IndexedArchive` with exact comma-separated `$info=` matching.
pub fn parse_dat_text(content: &str) -> IndexedArchive {
    let mut entries = Vec::new();
    let mut key_to_entry = HashMap::new();

    let mut current_keys: Vec<String> = Vec::new();
    let mut current_lines: Vec<String> = Vec::new();

    let flush_entry = |keys: &mut Vec<String>,
                       lines: &mut Vec<String>,
                       entries: &mut Vec<String>,
                       key_to_entry: &mut HashMap<String, usize>| {
        if !keys.is_empty() {
            let joined = lines.join("\n");
            if !joined.is_empty() {
                let entry_idx = entries.len();
                entries.push(joined);
                for key in keys.drain(..) {
                    key_to_entry.entry(key).or_insert(entry_idx);
                }
            } else {
                keys.clear();
            }
        }
        lines.clear();
    };

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();

        if let Some(info_list) = trimmed.strip_prefix("$info=") {
            flush_entry(
                &mut current_keys,
                &mut current_lines,
                &mut entries,
                &mut key_to_entry,
            );
            for token in info_list.split(',') {
                let key = token.trim().to_lowercase();
                if !key.is_empty() {
                    current_keys.push(key);
                }
            }
            continue;
        }

        if current_keys.is_empty() {
            continue;
        }

        if trimmed == "$end" || trimmed.starts_with("$end") {
            flush_entry(
                &mut current_keys,
                &mut current_lines,
                &mut entries,
                &mut key_to_entry,
            );
            continue;
        }

        if trimmed.starts_with('$') {
            // Skip section markers like $mame, $bio, $story, $cmd, $drv
            continue;
        }

        if !trimmed.is_empty() {
            current_lines.push(trimmed.to_string());
        }
    }

    flush_entry(
        &mut current_keys,
        &mut current_lines,
        &mut entries,
        &mut key_to_entry,
    );

    IndexedArchive {
        entries,
        key_to_entry,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn history_xml_unescapes_general_ref_entities_and_caches_misses() {
        let dir = TempDir::new().unwrap();
        let xml_path = dir.path().join("history.xml");
        std::fs::write(
            &xml_path,
            r#"<?xml version="1.0" encoding="utf-8"?>
<history>
  <entry>
    <systems>
      <system name="pacman" />
      <system name="puckman" />
    </systems>
    <text>Namco &amp; Midway &lt;1980&gt; &quot;Classic&quot; &apos;Arcade&apos; &#39;Hit&#39; &#x21;
-CONTRIBUTE-
This part must be truncated.</text>
  </entry>
</history>"#,
        )
        .unwrap();

        let archive = index_history_xml(&xml_path).unwrap();
        let text = archive.get("pacman").expect("pacman entry");
        assert_eq!(text, "Namco & Midway <1980> \"Classic\" 'Arcade' 'Hit' !");
        assert_eq!(archive.get("puckman"), Some(text));
        assert!(archive.get("missing_rom").is_none());

        let config = AppConfig {
            history_path: Some(xml_path),
            ..Default::default()
        };
        let mut panel = HistoryPanel::new();

        // Poll until async indexing finishes
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            panel.set_selected_game(
                Some("missing_rom".into()),
                Some("missing_rom".into()),
                &config,
            );
            if !panel.is_loading {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!panel.is_loading);
        assert!(panel.history_text.is_empty());
        assert!(panel.missing_cache.contains("history_xml_missing_rom"));
    }

    #[test]
    fn dat_parser_matches_exact_comma_separated_info_without_prefix_collision() {
        let dat = "\
$info=sf2,sf2ce,
$mame
Street Fighter II entry
$end

$info=sf
$bio
Original Street Fighter entry
$end

$info=pacman
$story
Pac-Man story entry
$end
";

        let archive = parse_dat_text(dat);
        assert_eq!(archive.get("sf2"), Some("Street Fighter II entry"));
        assert_eq!(archive.get("sf2ce"), Some("Street Fighter II entry"));
        assert_eq!(archive.get("sf"), Some("Original Street Fighter entry"));
        assert_ne!(archive.get("sf"), archive.get("sf2"));
        assert_eq!(archive.get("pacman"), Some("Pac-Man story entry"));
        assert!(archive.get("sf2hf").is_none());
    }

    #[test]
    fn async_indexing_populates_panel_without_blocking_ui_thread() {
        let dir = TempDir::new().unwrap();
        let xml_path = dir.path().join("history.xml");
        let mameinfo_path = dir.path().join("mameinfo.dat");
        let command_path = dir.path().join("command.dat");

        std::fs::write(
            &xml_path,
            r#"<history><entry><systems><system name="galaga"/></systems><text>Galaga &amp; friends</text></entry></history>"#,
        )
        .unwrap();
        std::fs::write(
            &mameinfo_path,
            "$info=galaga,galagao\n$mame\nNamco hardware notes\n$end\n",
        )
        .unwrap();
        std::fs::write(&command_path, "$info=galaga\n$cmd\nFire: Button 1\n$end\n").unwrap();

        let config = AppConfig {
            history_path: Some(xml_path),
            mameinfo_dat_path: Some(mameinfo_path),
            command_dat_path: Some(command_path),
            ..Default::default()
        };

        let mut panel = HistoryPanel::new();
        panel.set_selected_game(Some("Galaga".into()), Some("galaga.zip".into()), &config);
        // Should be non-blocking: immediately enters loading state while threads run
        assert!(panel.is_loading || !panel.history_text.is_empty());

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            panel.set_selected_game(Some("Galaga".into()), Some("galaga.zip".into()), &config);
            if !panel.is_loading {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!panel.is_loading);
        assert_eq!(panel.history_text, "Galaga & friends");
        assert_eq!(panel.mameinfo_text, "Namco hardware notes");
        assert_eq!(panel.other_text, "=== Commands ===\nFire: Button 1");

        panel.clear_caches();
        assert!(panel.history_text.is_empty());
        assert!(panel.indexed_sources.is_empty());
    }

    #[test]
    fn auto_selects_first_populated_tab_when_history_is_empty() {
        let dir = TempDir::new().unwrap();
        let mameinfo_path = dir.path().join("mameinfo.dat");
        std::fs::write(
            &mameinfo_path,
            "$info=sf2,sf2ce\n$mame\nSF2 hardware notes\n$end\n",
        )
        .unwrap();

        let config = AppConfig {
            mameinfo_dat_path: Some(mameinfo_path),
            ..Default::default()
        };

        let mut panel = HistoryPanel::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            panel.set_selected_game(Some("sf2ce".into()), Some("sf2ce".into()), &config);
            if !panel.is_loading {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!panel.is_loading);
        assert!(panel.history_text.is_empty());
        assert_eq!(panel.mameinfo_text, "SF2 hardware notes");
        assert_eq!(panel.selected_tab, HistoryTab::MameInfo);

        // If user explicitly chooses another tab, refresh_texts() preserves it for this game
        panel.selected_tab = HistoryTab::Other;
        panel.user_selected_tab = true;
        panel.refresh_texts();
        assert_eq!(panel.selected_tab, HistoryTab::Other);
    }
}
