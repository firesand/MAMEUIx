//! Files for many games kept either loose in a folder or together in one zip.
//!
//! The MAME EXTRAs distribute each kind of artwork as a single archive, such
//! as `snap.zip` with a `<game>.png` for every machine. Reading one image must
//! not mean opening a multi-gigabyte archive again, so a pack is opened once
//! and then answers lookups by name.
//!
//! Everything here touches the disk and belongs on a background thread: on a
//! busy drive, opening a pack can take seconds.

use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use zip::ZipArchive;

/// Largest entry read from a pack. Artwork is a few megabytes at most; the
/// limit keeps a damaged or hostile archive from exhausting memory.
const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// One zip archive that is read entry by entry and never extracted.
pub struct ZipPack {
    archive: Mutex<ZipArchive<BufReader<File>>>,
}

impl ZipPack {
    pub fn open(path: &Path) -> zip::result::ZipResult<Self> {
        let archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
        Ok(Self {
            archive: Mutex::new(archive),
        })
    }

    /// The contents of the entry named exactly `name`, if there is one.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let mut archive = self.archive.lock().unwrap_or_else(PoisonError::into_inner);
        let index = archive.index_for_name(name)?;
        let entry = archive.by_index(index).ok()?;
        if entry.size() > MAX_ENTRY_BYTES {
            return None;
        }
        // The declared size is not trusted: the read itself is capped.
        let mut bytes = Vec::new();
        entry
            .take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() as u64 <= MAX_ENTRY_BYTES).then_some(bytes)
    }
}

/// A configured location for one kind of file: a folder of loose files, a
/// pack, or a folder that holds the pack.
///
/// Three ways of pointing at a pack are accepted, with `snap` standing for the
/// pack's conventional name:
/// - the archive itself, `.../snap.zip`;
/// - the folder the archive is in, `.../EXTRAs`, which holds `snap.zip`;
/// - the folder it would be extracted to, `.../snap`, beside `snap.zip`.
pub struct PackedFolder {
    path: PathBuf,
    pack_name: &'static str,
    pack: OnceLock<Option<(PathBuf, ZipPack)>>,
}

impl PackedFolder {
    /// `pack_name` is the conventional name of the pack without `.zip`.
    pub fn new(path: PathBuf, pack_name: &'static str) -> Self {
        Self {
            path,
            pack_name,
            pack: OnceLock::new(),
        }
    }

    /// The pack in use, if this location has one. The first call opens it.
    pub fn pack_path(&self) -> Option<&Path> {
        self.pack().map(|(path, _)| path.as_path())
    }

    /// Read `file_name` from the folder if it is there as a loose file,
    /// otherwise from the pack.
    pub fn read(&self, file_name: &str) -> Option<Vec<u8>> {
        if self.path.is_dir()
            && let Ok(bytes) = std::fs::read(self.path.join(file_name))
        {
            return Some(bytes);
        }
        self.pack()?.1.read(file_name)
    }

    fn pack(&self) -> Option<&(PathBuf, ZipPack)> {
        self.pack
            .get_or_init(|| {
                let path = self.find_pack()?;
                match ZipPack::open(&path) {
                    Ok(pack) => Some((path, pack)),
                    Err(error) => {
                        eprintln!("Could not open {}: {error}", path.display());
                        None
                    }
                }
            })
            .as_ref()
    }

    fn find_pack(&self) -> Option<PathBuf> {
        if self.path.is_file() {
            return Some(self.path.clone());
        }
        if self.path.is_dir() {
            let inside = self.path.join(format!("{}.zip", self.pack_name));
            return inside.is_file().then_some(inside);
        }
        let mut beside = OsString::from(self.path.as_os_str());
        beside.push(".zip");
        let beside = PathBuf::from(beside);
        beside.is_file().then_some(beside)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_pack(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(contents).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn a_pack_answers_by_exact_entry_name() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("snap.zip");
        write_pack(
            &path,
            &[("pacman.png", b"pacman"), ("mspacman.png", b"mspacman")],
        );
        let pack = ZipPack::open(&path).unwrap();
        // Repeated reads use the archive that is already open.
        for _ in 0..2 {
            assert_eq!(pack.read("pacman.png").as_deref(), Some(&b"pacman"[..]));
            assert_eq!(pack.read("mspacman.png").as_deref(), Some(&b"mspacman"[..]));
        }
        // A name that merely contains another is not a match.
        assert_eq!(pack.read("pac.png"), None);
        assert_eq!(pack.read("pacman.jpg"), None);
    }

    #[test]
    fn a_pack_is_found_by_its_file_its_folder_or_its_extraction_folder() {
        let temp = tempfile::tempdir().unwrap();
        let pack_path = temp.path().join("snap.zip");
        write_pack(&pack_path, &[("pacman.png", b"packed")]);

        for location in [
            pack_path.clone(),
            temp.path().to_path_buf(),
            temp.path().join("snap"),
        ] {
            let folder = PackedFolder::new(location.clone(), "snap");
            assert_eq!(
                folder.pack_path(),
                Some(pack_path.as_path()),
                "{location:?}"
            );
            assert_eq!(
                folder.read("pacman.png").as_deref(),
                Some(&b"packed"[..]),
                "{location:?}"
            );
            assert_eq!(folder.read("galaga.png"), None, "{location:?}");
        }

        // Another kind of artwork in the same folder has no pack there.
        let titles = PackedFolder::new(temp.path().to_path_buf(), "titles");
        assert_eq!(titles.pack_path(), None);
        assert_eq!(titles.read("pacman.png"), None);
    }

    #[test]
    fn a_loose_file_in_the_folder_is_preferred_to_the_pack() {
        let temp = tempfile::tempdir().unwrap();
        write_pack(
            &temp.path().join("icons.zip"),
            &[("pacman.ico", b"packed"), ("galaga.ico", b"packed")],
        );
        std::fs::write(temp.path().join("pacman.ico"), b"loose").unwrap();
        let folder = PackedFolder::new(temp.path().to_path_buf(), "icons");
        assert_eq!(folder.read("pacman.ico").as_deref(), Some(&b"loose"[..]));
        assert_eq!(folder.read("galaga.ico").as_deref(), Some(&b"packed"[..]));
    }

    #[test]
    fn a_file_that_is_not_an_archive_is_no_pack() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("snap.zip");
        std::fs::write(&path, b"not a zip archive").unwrap();
        let folder = PackedFolder::new(path, "snap");
        assert_eq!(folder.pack_path(), None);
        assert_eq!(folder.read("pacman.png"), None);
    }

    #[test]
    #[ignore = "set MAMEUIX_TEST_EXTRAS to a MAME EXTRAs folder"]
    fn extras_packs_open_and_hold_known_games() {
        let extras =
            PathBuf::from(std::env::var("MAMEUIX_TEST_EXTRAS").expect("set MAMEUIX_TEST_EXTRAS"));
        // flyers.zip is the large one that needs the ZIP64 format.
        for (pack_name, entry) in [
            ("snap", "pacman.png"),
            ("titles", "pacman.png"),
            ("flyers", "pacman.png"),
            ("icons", "005.ico"),
        ] {
            let started = std::time::Instant::now();
            let folder = PackedFolder::new(extras.clone(), pack_name);
            assert!(folder.pack_path().is_some(), "{pack_name}");
            let opened = started.elapsed();
            let bytes = folder
                .read(entry)
                .unwrap_or_else(|| panic!("{pack_name}/{entry}"));
            println!(
                "{pack_name}.zip: opened in {opened:?}, {entry} is {} bytes, read in {:?}",
                bytes.len(),
                started.elapsed() - opened
            );
            assert!(
                image::load_from_memory(&bytes).is_ok(),
                "{pack_name}/{entry}"
            );
        }
    }
}
