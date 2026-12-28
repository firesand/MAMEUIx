use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Fingerprint of the loaded category file for cache invalidation
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategorySourceMetadata {
    pub source_path: PathBuf,
    pub source_size: u64,
    pub source_mtime_secs: u64,
    pub source_mtime_nanos: u32,
}

/// Sections of a folder-format file that configure a frontend's folder tree
/// rather than list games.
const FOLDER_SETTINGS_SECTIONS: [&str; 2] = ["FOLDER_SETTINGS", "ROOT_FOLDER"];

/// Loads game categories from a `catver.ini` file, or from a folder-format
/// file such as the `category.ini` distributed with the MAME EXTRAs.
#[derive(Clone, Debug)]
pub struct CategoryLoader {
    pub categories: HashMap<String, String>,
    source_metadata: Option<CategorySourceMetadata>,
}

impl CategoryLoader {
    /// Creates a new CategoryLoader and loads categories from the specified file
    pub fn new(catver_path: &Path) -> Result<Self, std::io::Error> {
        if !catver_path.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("catver.ini not found at: {:?}", catver_path),
            ));
        }
        let metadata = std::fs::metadata(catver_path)?;
        let (source_mtime_secs, source_mtime_nanos) = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()))
            .unwrap_or((0, 0));

        // These files are not always valid UTF-8; a stray byte must not cost
        // every category.
        let bytes = std::fs::read(catver_path)?;
        Ok(Self {
            categories: parse_categories(&String::from_utf8_lossy(&bytes)),
            source_metadata: Some(CategorySourceMetadata {
                source_path: catver_path.to_path_buf(),
                source_size: metadata.len(),
                source_mtime_secs,
                source_mtime_nanos,
            }),
        })
    }

    /// Returns fingerprint metadata for the loaded category file
    pub fn source_metadata(&self) -> Option<&CategorySourceMetadata> {
        self.source_metadata.as_ref()
    }

    /// Gets the category for a game by its name (case-insensitive)
    pub fn get_category(&self, game_name: &str) -> Option<&str> {
        self.categories
            .get(&game_name.to_lowercase())
            .map(|s| s.as_str())
    }

    /// Gets the category for a game, trying both the game name and its parent name
    /// This is useful for clones where the parent ROM has the category defined
    pub fn get_category_with_parent(
        &self,
        game_name: &str,
        parent_name: Option<&str>,
    ) -> Option<&str> {
        // First try the game name
        if let Some(category) = self.get_category(game_name) {
            return Some(category);
        }

        // If not found and we have a parent, try the parent name
        if let Some(parent) = parent_name
            && let Some(category) = self.get_category(parent)
        {
            return Some(category);
        }

        None
    }

    /// Returns the number of loaded categories
    pub fn len(&self) -> usize {
        self.categories.len()
    }

    /// Returns true if no categories are loaded
    pub fn is_empty(&self) -> bool {
        self.categories.is_empty()
    }
}

/// Read the category of each game from either file format.
///
/// `catver.ini` has a `[Category]` section of `game=Category` lines. A
/// folder-format file instead has one section per category, named after it,
/// that lists its games one to a line. A `game=Category` line wins when a file
/// has both.
fn parse_categories(text: &str) -> HashMap<String, String> {
    let mut categories = HashMap::new();
    let mut listed = HashMap::new();
    let mut section: Option<&str> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = Some(name);
            continue;
        }
        match (section, trimmed.split_once('=')) {
            (Some("Category"), Some((game, category))) => {
                // Lowercase keys make the lookup case-insensitive.
                categories.insert(game.trim().to_lowercase(), category.trim().to_string());
            }
            (Some(category), None) if !FOLDER_SETTINGS_SECTIONS.contains(&category) => {
                listed
                    .entry(trimmed.to_lowercase())
                    .or_insert_with(|| category.to_string());
            }
            _ => {}
        }
    }

    for (game, category) in listed {
        categories.entry(game).or_insert(category);
    }
    categories
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_load_categories() {
        // Create a temporary catver.ini file
        let mut temp_file = NamedTempFile::new().unwrap();
        writeln!(temp_file, "[FOLDER_SETTINGS]").unwrap();
        writeln!(temp_file, "RootFolderIcon mame").unwrap();
        writeln!(temp_file).unwrap();
        writeln!(temp_file, "[Category]").unwrap();
        writeln!(temp_file, "1942=Shooter / Flying Vertical").unwrap();
        writeln!(temp_file, "pacman=Maze / Collect").unwrap();
        writeln!(temp_file, "sf2=Fighter / Versus").unwrap();
        writeln!(temp_file).unwrap();
        writeln!(temp_file, "[ROOT_FOLDER]").unwrap();
        temp_file.flush().unwrap();

        // Load categories
        let loader = CategoryLoader::new(temp_file.path()).unwrap();

        // Test loaded categories
        assert_eq!(loader.len(), 3);
        assert_eq!(
            loader.get_category("1942"),
            Some("Shooter / Flying Vertical")
        );
        assert_eq!(loader.get_category("pacman"), Some("Maze / Collect"));
        assert_eq!(loader.get_category("sf2"), Some("Fighter / Versus"));
        assert_eq!(loader.get_category("unknown"), None);

        let meta = loader.source_metadata().unwrap();
        assert_eq!(meta.source_path, temp_file.path());
        assert!(meta.source_size > 0);
    }

    #[test]
    fn folder_format_lists_each_game_under_its_category() {
        // The layout of category.ini in the MAME EXTRAs, CRLF line ends included.
        let categories = parse_categories(
            "[FOLDER_SETTINGS]\r\nRootFolderIcon mame\r\nSubFolderIcon folder\r\n\r\n\
             ;; CATEGORY.ini 0.289 / 21-Aug-26 / MAME 0.289 ;;\r\n\r\n\
             [ROOT_FOLDER]\r\n\r\n\
             [Arcade / Fortune Teller]\r\nhkuranai\r\n\r\n\
             [Maze / Collect]\r\npacman\r\nPuckMan\r\n\r\n\
             [Fighter / Versus]\r\nsf2\r\n",
        );
        assert_eq!(categories.len(), 4);
        assert_eq!(categories["hkuranai"], "Arcade / Fortune Teller");
        assert_eq!(categories["pacman"], "Maze / Collect");
        assert_eq!(categories["puckman"], "Maze / Collect");
        assert_eq!(categories["sf2"], "Fighter / Versus");
        // The folder settings are not games.
        assert!(!categories.contains_key("rootfoldericon mame"));
    }

    #[test]
    fn a_category_assignment_wins_over_a_folder_listing() {
        let categories = parse_categories(
            "[Maze]\npacman\ngalaga\n\n\
             [Category]\npacman=Maze / Collect\n\n\
             [VerAdded]\npacman=0.26\ngalaga=0.26\n",
        );
        assert_eq!(categories["pacman"], "Maze / Collect");
        assert_eq!(categories["galaga"], "Maze");
        assert_eq!(categories.len(), 2);
    }

    #[test]
    fn a_file_with_a_stray_byte_still_loads() {
        let mut temp_file = NamedTempFile::new().unwrap();
        temp_file
            .write_all(b"[Maze / Collect]\npacman\n\xFFbroken\n[Fighter / Versus]\nsf2\n")
            .unwrap();
        temp_file.flush().unwrap();
        let loader = CategoryLoader::new(temp_file.path()).unwrap();
        assert_eq!(loader.get_category("pacman"), Some("Maze / Collect"));
        assert_eq!(loader.get_category("sf2"), Some("Fighter / Versus"));
    }

    #[test]
    #[ignore = "set MAMEUIX_TEST_EXTRAS to a MAME EXTRAs folder"]
    fn extras_category_ini_assigns_a_category_to_known_games() {
        let extras = std::path::PathBuf::from(
            std::env::var("MAMEUIX_TEST_EXTRAS").expect("set MAMEUIX_TEST_EXTRAS"),
        );
        let loader = CategoryLoader::new(&extras.join("folders").join("category.ini")).unwrap();
        assert!(loader.len() > 40_000, "{} games", loader.len());
        assert_eq!(loader.get_category("pacman"), Some("Maze / Collect"));
        assert_eq!(loader.get_category("sf2"), Some("Fighter / Versus"));
    }

    #[test]
    fn test_missing_file() {
        let err = CategoryLoader::new(Path::new("/nonexistent/catver.ini")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn test_real_catver_file() {
        // Test with the actual catver.ini file if it exists
        let catver_path = Path::new("pS_CatVer_277/catver.ini");
        if catver_path.exists() {
            match CategoryLoader::new(catver_path) {
                Ok(loader) => {
                    // Test some known games
                    assert_eq!(
                        loader.get_category("1942"),
                        Some("Shooter / Flying Vertical")
                    );
                    assert_eq!(loader.get_category("pacman"), Some("Maze / Collect"));
                    assert_eq!(loader.get_category("sf2"), Some("Fighter / Versus"));

                    // Test that we have a reasonable number of categories
                    assert!(
                        loader.len() > 1000,
                        "Expected many categories, got {}",
                        loader.len()
                    );
                }
                Err(e) => {
                    panic!("Failed to load real catver.ini: {}", e);
                }
            }
        }
    }
}
