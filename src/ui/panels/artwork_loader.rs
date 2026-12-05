// src/ui/artwork_loader.rs
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub struct ArtworkLoader {
    // Cache loaded textures to avoid reloading
    texture_cache: HashMap<String, egui::TextureHandle>,
    miss_cache: HashSet<String>,
}

impl ArtworkLoader {
    pub fn new() -> Self {
        Self {
            texture_cache: HashMap::new(),
            miss_cache: HashSet::new(),
        }
    }

    /// Load artwork for a game from the specified directory
    pub fn load_artwork(
        &mut self,
        ctx: &egui::Context,
        game_name: &str,
        artwork_type: ArtworkType,
        config: &crate::models::config::AppConfig,
    ) -> Option<egui::TextureHandle> {
        // Generate cache key
        let cache_key = format!("{}-{:?}", game_name, artwork_type);

        // Check cache first
        if let Some(texture) = self.texture_cache.get(&cache_key) {
            return Some(texture.clone());
        }
        if self.miss_cache.contains(&cache_key) {
            return None;
        }

        // Determine which directory to search based on artwork type
        let search_dir = match artwork_type {
            ArtworkType::Screenshot => config.snap_path.as_ref()?,
            ArtworkType::Cabinet => config.cabinet_path.as_ref()?,
            ArtworkType::Marquee => config.marquee_path.as_ref()?,
            ArtworkType::Title => config.title_path.as_ref()?,
            ArtworkType::Flyer => config.flyer_path.as_ref()?,
            ArtworkType::Pcb => config.pcb_path.as_ref()?,
        };

        // Check if the directory exists
        if !search_dir.exists() {
            self.miss_cache.insert(cache_key);
            return None;
        }

        // Try to load the artwork
        if let Some(texture) = self.load_from_directory(ctx, game_name, search_dir, artwork_type) {
            // Cache the texture
            self.texture_cache.insert(cache_key, texture.clone());
            return Some(texture);
        }

        self.miss_cache.insert(cache_key);
        None
    }

    /// Load artwork from a specific directory
    fn load_from_directory(
        &self,
        ctx: &egui::Context,
        game_name: &str,
        dir: &Path,
        artwork_type: ArtworkType,
    ) -> Option<egui::TextureHandle> {
        // The configured path should already point to the correct directory
        // Don't add subdirectories - the user has already configured the full path
        let search_path = dir.to_path_buf();

        // Try to find and load the artwork file
        // First try ZIP file
        let zip_path = search_path.join(format!("{}.zip", game_name));
        if zip_path.exists()
            && let Some(image_data) = self.extract_from_zip(&zip_path, game_name)
        {
            return self.create_texture(ctx, &image_data, game_name);
        }

        // Try common image formats
        for ext in &["png", "jpg", "jpeg", "bmp", "gif"] {
            let image_path = search_path.join(format!("{}.{}", game_name, ext));
            if image_path.exists()
                && let Ok(image_data) = std::fs::read(&image_path)
            {
                return self.create_texture(ctx, &image_data, game_name);
            }
        }

        // For screenshots, also check for subdirectory with game name
        if artwork_type == ArtworkType::Screenshot {
            let game_subdir = search_path.join(game_name);
            if game_subdir.exists() && game_subdir.is_dir() {
                // First try direct game name files in the subdirectory
                for ext in &["png", "jpg", "jpeg", "bmp", "gif"] {
                    let image_path = game_subdir.join(format!("{}.{}", game_name, ext));
                    if image_path.exists()
                        && let Ok(image_data) = std::fs::read(&image_path)
                    {
                        return self.create_texture(ctx, &image_data, game_name);
                    }
                }

                // Look for numbered PNG files (0000.png, 0001.png, etc.)
                if let Ok(entries) = std::fs::read_dir(&game_subdir) {
                    let mut numbered_files: Vec<(u32, std::path::PathBuf)> = Vec::new();

                    for entry in entries.flatten() {
                        if let Some(file_name) = entry.file_name().to_str() {
                            // Check if it matches the pattern 000*.png
                            if file_name.ends_with(".png")
                                && let Some(num_part) = file_name.strip_suffix(".png")
                            {
                                // Try to parse as number (handles 0000, 0001, etc.)
                                if let Ok(num) = num_part.parse::<u32>() {
                                    numbered_files.push((num, entry.path()));
                                }
                            }
                        }
                    }

                    // Sort by number (highest first) and take the first one
                    numbered_files.sort_by_key(|a| std::cmp::Reverse(a.0));

                    if let Some((_num, path)) = numbered_files.first()
                        && let Ok(image_data) = std::fs::read(path)
                    {
                        return self.create_texture(ctx, &image_data, game_name);
                    }
                }
            }
        }

        None
    }

    /// Extract image from ZIP file
    fn extract_from_zip(&self, zip_path: &Path, game_name: &str) -> Option<Vec<u8>> {
        let file = File::open(zip_path).ok()?;
        let mut archive = zip::ZipArchive::new(file).ok()?;

        let archive_len = archive.len();

        // Look for image files in the ZIP
        for i in 0..archive_len {
            if let Ok(mut file) = archive.by_index(i) {
                // An entry whose name cannot be decoded cannot match a game.
                let Ok(file_name) = file.name().map(|name| name.to_lowercase()) else {
                    continue;
                };

                // Check if this is an image file
                if file_name.ends_with(".png")
                    || file_name.ends_with(".jpg")
                    || file_name.ends_with(".jpeg")
                    || file_name.ends_with(".bmp")
                    || file_name.ends_with(".gif")
                {
                    // Some ZIPs might have the game name in the filename
                    if file_name.contains(game_name) ||
                       file_name == format!("{}.png", game_name) ||
                       file_name == format!("{}.jpg", game_name) ||
                       file_name == "0000.png" || // Some ZIPs use 0000.png as the main image
                       archive_len == 1
                    {
                        // If only one file, use it

                        let mut buffer = Vec::new();
                        if file.read_to_end(&mut buffer).is_ok() {
                            return Some(buffer);
                        }
                    }
                }
            }
        }

        None
    }

    /// Create egui texture from image data
    fn create_texture(
        &self,
        ctx: &egui::Context,
        image_data: &[u8],
        name: &str,
    ) -> Option<egui::TextureHandle> {
        // Try to load the image
        let image = image::load_from_memory(image_data).ok()?;

        // Convert to RGBA8
        let rgba_image = image.to_rgba8();
        let size = [rgba_image.width() as usize, rgba_image.height() as usize];
        let pixels = rgba_image.into_raw();

        // Create egui ColorImage
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);

        // Create texture
        Some(ctx.load_texture(name, color_image, egui::TextureOptions::default()))
    }

    /// Clear cache to free memory
    pub fn clear_cache(&mut self) {
        self.texture_cache.clear();
        self.miss_cache.clear();
    }

    /// Remove specific item from cache
    pub fn remove_from_cache(&mut self, game_name: &str, artwork_type: ArtworkType) {
        let cache_key = format!("{}-{:?}", game_name, artwork_type);
        self.texture_cache.remove(&cache_key);
        self.miss_cache.remove(&cache_key);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArtworkType {
    Screenshot,
    Cabinet,
    Marquee,
    Title,
    Flyer,
    Pcb,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn zip_artwork_is_matched_by_entry_name_case_insensitively() {
        let temp = tempfile::tempdir().unwrap();
        let zip_path = temp.path().join("pacman.zip");
        let mut writer = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        writer
            .start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"not an image").unwrap();
        writer
            .start_file("PACMAN.PNG", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"image bytes").unwrap();
        writer.finish().unwrap();

        let loader = ArtworkLoader::new();
        assert_eq!(
            loader.extract_from_zip(&zip_path, "pacman").as_deref(),
            Some(b"image bytes".as_slice())
        );
        // A multi-entry archive must not fall back to an unrelated image.
        assert_eq!(loader.extract_from_zip(&zip_path, "galaga"), None);
    }
}
