use crate::machine::{CoreError, MachineMetadata};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

/// The IEEE CRC-32 that ROM lists and save states use. Every ROM byte goes
/// through it at start-up and every state twice, so it uses the processor's
/// own instructions for it.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

/// Compute FIPS 180-4 SHA-1 digest in pure Rust (zero C/OpenSSL dependencies).
pub fn sha1_bytes(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.as_chunks::<64>().0 {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

pub fn sha1_hex(data: &[u8]) -> String {
    let digest = sha1_bytes(data);
    let mut s = String::with_capacity(40);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// How an individual ROM chip maps into its target memory region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RomLoadMode {
    /// Contiguous bytes `region[offset .. offset + size]`.
    Linear,
    /// `ROM_LOAD16_BYTE`: writes 1 byte every 2 bytes (`region[offset + i * 2] = rom[i]`).
    Load16Byte,
    /// Two equal halves of an interleaved chip can drive separate banks.
    Load16ByteContinue { second_offset: usize },
    /// One byte per 32-bit bus word, used by early Neo Geo prototypes.
    Load32Byte,
    /// `ROM_LOAD16_WORD_SWAP`: copies `size` bytes at `offset` swapping each 16-bit pair.
    Load16WordSwap,
    /// Word-swapped chip with its first half at `offset` and the rest
    /// continued at zero (two equal halves, e.g. Neo Geo 201-P1).
    Load16WordSwapContinue,
    /// `ROM_LOAD32_WORD_SWAP`: swap each byte pair and place it in one 32-bit word lane.
    Load32WordSwap,
    /// `ROM_LOAD64_WORD`: writes 16-bit words every 8 bytes (`stripe * 8 + lane_offset`),
    /// preserving raw byte pair order `[rom[2*i], rom[2*i + 1]]` within the 64-bit GFX stripe.
    Load64Word,
    /// `ROM_LOAD64_BYTE`: writes 1 byte every 8 bytes (`stripe * 8 + lane_offset`).
    Load64Byte,
}

/// Metadata for a single ROM chip inside a MAME ROM set.
#[derive(Debug, Clone, Copy)]
pub struct RomEntry {
    pub name: &'static str,
    pub region: &'static str,
    pub offset: usize,
    pub size: usize,
    pub crc32: u32,
    pub sha1: Option<&'static str>,
    pub mode: RomLoadMode,
    pub optional: bool,
}

/// Assembled memory regions loaded for an emulated machine.
#[derive(Debug, Default, Clone)]
pub struct LoadedRomSet {
    pub regions: HashMap<String, Vec<u8>>,
}

impl LoadedRomSet {
    pub fn region(&self, name: &str) -> Option<&[u8]> {
        self.regions.get(name).map(Vec::as_slice)
    }

    pub fn take_region(&mut self, name: &str) -> Option<Vec<u8>> {
        self.regions.remove(name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomAuditStatus {
    Ok,
    ChecksumMismatch { expected_crc: u32, actual_crc: u32 },
    SizeMismatch { expected: usize, actual: usize },
    Sha1Mismatch,
    Missing,
    OptionalMissing,
}

#[derive(Debug, Clone)]
pub struct RomAuditEntry {
    pub name: String,
    pub status: RomAuditStatus,
}

#[derive(Debug, Clone)]
pub struct RomAuditReport {
    pub machine: String,
    pub entries: Vec<RomAuditEntry>,
}

impl RomAuditReport {
    pub fn is_ok(&self) -> bool {
        self.entries.iter().all(|e| {
            matches!(
                e.status,
                RomAuditStatus::Ok | RomAuditStatus::OptionalMissing
            )
        })
    }
}

/// Searches MAME-style `-rompath` directories (both `.zip` sets and extracted directories),
/// matching by CRC or filename and requiring size and every declared digest to agree.
#[derive(Debug, Clone)]
pub struct RomSetLoader {
    search_dirs: Vec<PathBuf>,
}

// Resolving a self-contained clone and subsequently mapping its bytes may
// consult the same chip several times. Hash its immutable contents only once.
#[derive(Debug, PartialEq)]
struct RomBlob {
    name: String,
    crc: u32,
    data: Vec<u8>,
    sha1: std::cell::OnceCell<String>,
}

impl RomBlob {
    fn new(name: String, data: Vec<u8>) -> Self {
        Self {
            name,
            crc: crc32_ieee(&data),
            data,
            sha1: Default::default(),
        }
    }
}

// Clones and parents can use the same filename for different revisions. Keep
// searching after a mismatch in case another archive holds the correct chip.
fn resolve_chip<'a>(blobs: &'a [RomBlob], rom: &RomEntry) -> Result<&'a RomBlob, RomAuditStatus> {
    let mut mismatch = None;
    for blob @ RomBlob {
        name,
        crc,
        data,
        sha1,
    } in blobs
    {
        if !name.eq_ignore_ascii_case(rom.name) && (rom.crc32 == 0 || *crc != rom.crc32) {
            continue;
        }
        let status = if data.len() != rom.size {
            RomAuditStatus::SizeMismatch {
                expected: rom.size,
                actual: data.len(),
            }
        } else if rom.crc32 != 0 && *crc != rom.crc32 {
            RomAuditStatus::ChecksumMismatch {
                expected_crc: rom.crc32,
                actual_crc: *crc,
            }
        } else if let Some(expected) = rom.sha1
            && !sha1
                .get_or_init(|| sha1_hex(data))
                .eq_ignore_ascii_case(expected)
        {
            RomAuditStatus::Sha1Mismatch
        } else {
            return Ok(blob);
        };
        mismatch.get_or_insert(status);
    }
    Err(mismatch.unwrap_or(if rom.optional {
        RomAuditStatus::OptionalMissing
    } else {
        RomAuditStatus::Missing
    }))
}

fn verified_blob<'a>(
    blobs: &'a [RomBlob],
    machine: &str,
    rom: &RomEntry,
) -> Result<Option<&'a RomBlob>, CoreError> {
    let reason = match resolve_chip(blobs, rom) {
        Ok(blob) => return Ok(Some(blob)),
        Err(RomAuditStatus::Missing | RomAuditStatus::OptionalMissing) => return Ok(None),
        Err(RomAuditStatus::SizeMismatch { expected, actual }) => {
            format!("expected {expected} bytes, got {actual}")
        }
        Err(RomAuditStatus::ChecksumMismatch {
            expected_crc,
            actual_crc,
        }) => format!("expected CRC {expected_crc:08x}, got {actual_crc:08x}"),
        Err(RomAuditStatus::Sha1Mismatch) => {
            format!("SHA-1 mismatch, expected {}", rom.sha1.unwrap_or_default())
        }
        Err(RomAuditStatus::Ok) => unreachable!(),
    };
    Err(CoreError::InvalidRom {
        machine: machine.to_string(),
        rom: rom.name.to_string(),
        reason,
    })
}

impl RomSetLoader {
    pub fn new(search_dirs: Vec<PathBuf>) -> Self {
        Self { search_dirs }
    }

    /// Parse a MAME `-rompath` string (supports both `;` and `:` path separators on Linux).
    pub fn from_rompath_str(rompath: &str) -> Self {
        let dirs = rompath
            .split([';', ':'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        Self::new(dirs)
    }

    pub fn search_dirs(&self) -> &[PathBuf] {
        &self.search_dirs
    }

    /// Collect all raw files from candidate archives/folders (`short_name`, `clone_of`, `rom_of`).
    fn collect_candidate_blobs(&self, meta: &MachineMetadata) -> Vec<RomBlob> {
        let mut set_names = vec![meta.short_name];
        if let Some(parent) = meta.clone_of
            && !set_names.contains(&parent)
        {
            set_names.push(parent);
        }
        if let Some(bios) = meta.rom_of
            && !set_names.contains(&bios)
        {
            set_names.push(bios);
        }

        let mut blobs = Vec::new();
        for set_name in set_names {
            for dir in &self.search_dirs {
                let zip_path = dir.join(format!("{set_name}.zip"));
                if zip_path.is_file()
                    && let Ok(file) = File::open(&zip_path)
                    && let Ok(mut archive) = ZipArchive::new(file)
                {
                    for idx in 0..archive.len() {
                        if let Ok(mut entry) = archive.by_index(idx)
                            && entry.is_file()
                        {
                            // Non-merged sets often contain dozens of unused BIOS
                            // revisions. Skip unrelated files before decompressing them.
                            // Always verify bytes actually read, including renamed chips.
                            // A name that can't be read leaves the checksum to go by.
                            let path = entry.name().unwrap_or_default();
                            let name = Path::new(&*path)
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&path);
                            if !meta.roms.iter().any(|r| {
                                r.name.eq_ignore_ascii_case(name)
                                    || (r.crc32 != 0 && r.crc32 == entry.crc32())
                            }) {
                                continue;
                            }
                            let fname = name.to_ascii_lowercase();
                            let mut buf = Vec::with_capacity(entry.size().min(1 << 20) as usize);
                            if entry.read_to_end(&mut buf).is_ok() {
                                blobs.push(RomBlob::new(fname, buf));
                            }
                        }
                    }
                }

                let unpacked_dir = dir.join(set_name);
                if unpacked_dir.is_dir()
                    && let Ok(read_dir) = std::fs::read_dir(&unpacked_dir)
                {
                    for entry in read_dir.flatten() {
                        let p = entry.path();
                        if p.is_file()
                            && let Ok(buf) = std::fs::read(&p)
                        {
                            let fname = p
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or_default()
                                .to_ascii_lowercase();
                            blobs.push(RomBlob::new(fname, buf));
                        }
                    }
                }
            }
            // A self-contained clone needs no parent or BIOS archives.
            // Only short-circuit when all chips have already been verified.
            if meta.roms.iter().all(|r| resolve_chip(&blobs, r).is_ok()) {
                break;
            }
        }
        blobs
    }

    /// Whether there is an archive or an unpacked chip of `meta` itself. The
    /// sets it shares chips with don't count.
    pub fn has_own(&self, meta: &MachineMetadata) -> bool {
        self.search_dirs.iter().any(|dir| {
            let folder = dir.join(meta.short_name);
            dir.join(format!("{}.zip", meta.short_name)).is_file()
                || meta.roms.iter().any(|r| folder.join(r.name).is_file())
        })
    }

    /// Whether every required chip is listed in the archives or folders of
    /// `meta`. Reads archive indexes only. A damaged file can still fail to load.
    pub fn has_all(&self, meta: &MachineMetadata) -> bool {
        let mut wanted: Vec<_> = meta.roms.iter().filter(|r| !r.optional).collect();
        let sets = [Some(meta.short_name), meta.clone_of, meta.rom_of];
        for set in sets.into_iter().flatten() {
            for dir in &self.search_dirs {
                if wanted.is_empty() {
                    return true;
                }
                if let Ok(file) = File::open(dir.join(format!("{set}.zip")))
                    && let Ok(mut archive) = ZipArchive::new(std::io::BufReader::new(file))
                {
                    let listed: Vec<_> = (0..archive.len())
                        .filter_map(|i| archive.by_index_raw(i).ok().map(|e| (e.crc32(), e.size())))
                        .collect();
                    wanted.retain(|r| {
                        !listed.iter().any(|&(crc, size)| {
                            size == r.size as u64 && (r.crc32 == 0 || crc == r.crc32)
                        })
                    });
                }
                wanted.retain(|r| {
                    !std::fs::metadata(dir.join(set).join(r.name))
                        .is_ok_and(|f| f.len() == r.size as u64)
                });
            }
        }
        wanted.is_empty()
    }

    /// Audit a machine's ROM set without instantiating the hardware driver.
    pub fn audit(&self, meta: &MachineMetadata) -> RomAuditReport {
        if meta.is_synthetic_demo {
            return RomAuditReport {
                machine: meta.short_name.to_string(),
                entries: Vec::new(),
            };
        }
        let blobs = self.collect_candidate_blobs(meta);
        let mut entries = Vec::with_capacity(meta.roms.len());

        for rom in meta.roms {
            let status = resolve_chip(&blobs, rom)
                .err()
                .unwrap_or(RomAuditStatus::Ok);
            entries.push(RomAuditEntry {
                name: rom.name.to_string(),
                status,
            });
        }

        RomAuditReport {
            machine: meta.short_name.to_string(),
            entries,
        }
    }

    /// Load and interleave all ROM regions defined by `meta`.
    pub fn load(&self, meta: &MachineMetadata) -> Result<LoadedRomSet, CoreError> {
        self.load_verified(meta)
    }

    /// Require exact chip lengths and all declared checksums before mapping bytes.
    /// Filenames are only hints when a CRC is available.
    pub fn load_verified(&self, meta: &MachineMetadata) -> Result<LoadedRomSet, CoreError> {
        let blobs = self.collect_candidate_blobs(meta);
        let mut regions: HashMap<String, Vec<u8>> = HashMap::new();

        // Pre-size each region according to the maximum address span required by its ROM chips.
        for rom in meta.roms {
            let end = match rom.mode {
                RomLoadMode::Linear | RomLoadMode::Load16WordSwap => rom.offset + rom.size,
                RomLoadMode::Load16WordSwapContinue => rom.offset + rom.size / 2,
                RomLoadMode::Load16Byte => (rom.offset & !1) + rom.size * 2,
                RomLoadMode::Load16ByteContinue { second_offset } => {
                    (rom.offset.max(second_offset) & !1) + rom.size
                }
                RomLoadMode::Load32Byte => (rom.offset & !3) + rom.size * 4,
                RomLoadMode::Load32WordSwap => (rom.offset & !3) + (rom.size / 2) * 4,
                RomLoadMode::Load64Word => (rom.offset & !7) + (rom.size / 2) * 8,
                RomLoadMode::Load64Byte => (rom.offset & !7) + rom.size * 8,
            };
            let entry = regions.entry(rom.region.to_string()).or_default();
            if entry.len() < end {
                entry.resize(end, 0);
            }
        }

        for rom in meta.roms {
            let found = verified_blob(&blobs, meta.short_name, rom)?;
            let Some(RomBlob { data: raw, .. }) = found else {
                if rom.optional {
                    continue;
                }
                return Err(CoreError::MissingRom {
                    machine: meta.short_name.to_string(),
                    rom: rom.name.to_string(),
                    crc: rom.crc32,
                });
            };

            let dst = regions
                .get_mut(rom.region)
                .expect("region pre-allocated above");
            apply_load_mode(dst, rom.offset, raw, rom.mode);
        }

        Ok(LoadedRomSet { regions })
    }

    /// Inspect the raw filenames & sizes inside `<short_name>.zip` across `search_dirs`
    /// This inspection API does not validate ROM contents or infer a driver.
    pub fn load_raw_zip_entries(
        &self,
        set_name: &str,
    ) -> Result<Vec<(String, Vec<u8>)>, CoreError> {
        for dir in &self.search_dirs {
            let zip_path = dir.join(format!("{set_name}.zip"));
            if zip_path.is_file() {
                let file = File::open(&zip_path)?;
                let mut archive =
                    ZipArchive::new(file).map_err(|e| CoreError::Zip(e.to_string()))?;
                let mut out = Vec::with_capacity(archive.len());
                for idx in 0..archive.len() {
                    let mut entry = archive
                        .by_index(idx)
                        .map_err(|e| CoreError::Zip(e.to_string()))?;
                    if entry.is_file() {
                        let mut buf = Vec::with_capacity(entry.size() as usize);
                        entry.read_to_end(&mut buf)?;
                        let path = entry.name().unwrap_or_default();
                        let fname = Path::new(&*path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&path)
                            .to_ascii_lowercase();
                        out.push((fname, buf));
                    }
                }
                return Ok(out);
            }
        }
        Err(CoreError::UnsupportedMachine(set_name.to_string()))
    }
}

pub fn apply_load_mode(dst: &mut [u8], offset: usize, src: &[u8], mode: RomLoadMode) {
    match mode {
        RomLoadMode::Linear => {
            dst[offset..offset + src.len()].copy_from_slice(src);
        }
        RomLoadMode::Load16Byte => {
            for (i, &b) in src.iter().enumerate() {
                let idx = offset + i * 2;
                if idx < dst.len() {
                    dst[idx] = b;
                }
            }
        }
        RomLoadMode::Load16ByteContinue { second_offset } => {
            let (first, second) = src.split_at(src.len() / 2);
            apply_load_mode(dst, offset, first, RomLoadMode::Load16Byte);
            apply_load_mode(dst, second_offset, second, RomLoadMode::Load16Byte);
        }
        RomLoadMode::Load32Byte => {
            for (dst, byte) in dst.iter_mut().skip(offset).step_by(4).zip(src) {
                *dst = *byte;
            }
        }
        RomLoadMode::Load16WordSwapContinue => {
            let (high, low) = src.split_at(src.len() / 2);
            apply_load_mode(dst, offset, high, RomLoadMode::Load16WordSwap);
            apply_load_mode(dst, 0, low, RomLoadMode::Load16WordSwap);
        }
        RomLoadMode::Load16WordSwap => {
            for (i, pair) in src.chunks(2).enumerate() {
                let idx = offset + i * 2;
                if pair.len() == 2 && idx + 1 < dst.len() {
                    dst[idx] = pair[1];
                    dst[idx + 1] = pair[0];
                } else if pair.len() == 1 && idx < dst.len() {
                    dst[idx] = pair[0];
                }
            }
        }
        RomLoadMode::Load32WordSwap => {
            for (i, pair) in src.as_chunks::<2>().0.iter().enumerate() {
                let idx = offset + i * 4;
                if idx + 1 < dst.len() {
                    dst[idx] = pair[1];
                    dst[idx + 1] = pair[0];
                }
            }
        }
        RomLoadMode::Load64Word => {
            for (i, pair) in src.as_chunks::<2>().0.iter().enumerate() {
                let idx = offset + i * 8;
                if idx + 1 < dst.len() {
                    dst[idx] = pair[0];
                    dst[idx + 1] = pair[1];
                }
            }
        }
        RomLoadMode::Load64Byte => {
            for (i, &b) in src.iter().enumerate() {
                let idx = offset + i * 8;
                if idx < dst.len() {
                    dst[idx] = b;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_banks_and_prototype_byte_lanes_leave_holes_intact() {
        let mut dst = [0; 12];
        for lane in 0..2 {
            apply_load_mode(
                &mut dst,
                lane,
                &[1, 2, 3, 4],
                RomLoadMode::Load16ByteContinue {
                    second_offset: 8 + lane,
                },
            );
        }
        assert_eq!(dst, [1, 1, 2, 2, 0, 0, 0, 0, 3, 3, 4, 4]);
        let mut dst = [0; 8];
        for lane in [0, 2, 1, 3] {
            apply_load_mode(
                &mut dst,
                lane,
                &[lane as u8, lane as u8 + 4],
                RomLoadMode::Load32Byte,
            );
        }
        assert_eq!(dst, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn word_swapped_continuation_maps_first_half_above_second() {
        let mut rom = [0; 8];
        apply_load_mode(
            &mut rom,
            4,
            &[0, 1, 2, 3, 4, 5, 6, 7],
            RomLoadMode::Load16WordSwapContinue,
        );
        assert_eq!(rom, [5, 4, 7, 6, 1, 0, 3, 2]);
    }

    #[test]
    fn crc32_and_sha1_match_standard_vectors() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn interleave_and_word_swap_modes() {
        let mut dst = [0u8; 8];
        apply_load_mode(&mut dst, 0, &[0x11, 0x22], RomLoadMode::Load16Byte);
        apply_load_mode(&mut dst, 1, &[0xAA, 0xBB], RomLoadMode::Load16Byte);
        assert_eq!(&dst[..4], &[0x11, 0xAA, 0x22, 0xBB]);

        let mut swapped = [0u8; 4];
        apply_load_mode(
            &mut swapped,
            0,
            &[0x10, 0x00, 0x00, 0xF3],
            RomLoadMode::Load16WordSwap,
        );
        assert_eq!(&swapped, &[0x00, 0x10, 0xF3, 0x00]);
    }

    #[test]
    fn two_swapped_word_lanes_per_32_bit_stripe() {
        let mut dst = [0; 12];
        let mode = RomLoadMode::Load32WordSwap;
        apply_load_mode(&mut dst, 4, &[1, 2, 3, 4], mode);
        apply_load_mode(&mut dst, 6, &[5, 6, 7, 8], mode);
        assert_eq!(dst, [0, 0, 0, 0, 2, 1, 6, 5, 4, 3, 8, 7]);
    }

    #[test]
    fn audit_and_load_reject_identically_named_corrupt_files() {
        let root = std::env::temp_dir().join(format!("rmame-test-rom-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let set = root.join("test");
        std::fs::create_dir(&set).unwrap();
        let loader = RomSetLoader::new(vec![root.clone()]);
        let meta = MachineMetadata {
            short_name: "test",
            description: "test",
            year: "",
            manufacturer: "",
            platform: crate::PlatformKind::NeoGeo,
            clone_of: None,
            rom_of: None,
            screen_width: 1,
            screen_height: 1,
            refresh_hz: 60.0,
            is_bios: false,
            is_synthetic_demo: false,
            roms: &[RomEntry {
                name: "chip.bin",
                region: "p",
                offset: 0,
                size: 3,
                crc32: 0x352441c2,
                sha1: Some("a9993e364706816aba3e25717850c26c9cd0d89d"),
                mode: RomLoadMode::Linear,
                optional: false,
            }],
        };
        for bytes in [b"ab".as_slice(), b"abcd", b"bad"] {
            std::fs::write(set.join("chip.bin"), bytes).unwrap();
            assert!(!loader.audit(&meta).is_ok());
            assert!(matches!(
                loader.load(&meta),
                Err(CoreError::InvalidRom { .. })
            ));
        }
        std::fs::write(set.join("renamed.bin"), b"abc").unwrap();
        assert!(loader.audit(&meta).is_ok());
        assert_eq!(
            loader.load(&meta).unwrap().region("p"),
            Some(b"abc".as_slice())
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn verified_match_requires_exact_size_and_declared_digests() {
        let mut rom = RomEntry {
            name: "program.bin",
            region: "maincpu",
            offset: 0,
            size: 3,
            crc32: crc32_ieee(b"abc"),
            sha1: Some("a9993e364706816aba3e25717850c26c9cd0d89d"),
            mode: RomLoadMode::Linear,
            optional: false,
        };
        let blob = |name: &str, data: &[u8]| RomBlob::new(name.to_owned(), data.to_vec());
        for data in [b"ab".as_slice(), b"abcd", b"bad"] {
            assert!(matches!(
                verified_blob(&[blob(rom.name, data)], "demo", &rom),
                Err(CoreError::InvalidRom { .. })
            ));
        }
        let chips = [blob(rom.name, b"bad"), blob("renamed.bin", b"abc")];
        assert_eq!(
            verified_blob(&chips, "demo", &rom).unwrap(),
            Some(&chips[1])
        );
        rom.sha1 = Some("da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert!(matches!(
            verified_blob(&chips[1..], "demo", &rom),
            Err(CoreError::InvalidRom { .. })
        ));
        assert!(verified_blob(&[], "demo", &rom).unwrap().is_none());
    }
}
