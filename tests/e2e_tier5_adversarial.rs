use eframe::egui;
use mameuix::config::load_config_from_path;
use mameuix::mame::{GameScanner, launch_game_monitored};
use mameuix::models::{
    AppConfig, ChipInfo, DisplayInfo, FilterCategory, FilterSettings, Game, GameIndex,
    GameProperties, MameExecutable, RomStatus, RotationMode, SearchMode, SoundMode,
    VerificationStatus,
};
use mameuix::ui::components::rom_verify::{ExportFormat, RomVerifyDialog};
use mameuix::ui::panels::GameIndexManager;
use mameuix::ui::panels::artwork_loader::{ArtworkLoader, ArtworkType};
use mameuix::ui::panels::history_panel::{HistoryPanel, index_dat_file, index_history_xml};
use mameuix::ui::panels::icon_manager::IconManager;
use mameuix::utils::hardware_filter::HardwareFilter;
use mameuix::utils::zip_pack::MAX_ENTRY_BYTES;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn write_atomic_sh(path: &Path, body: &str) {
    let tmp = path.with_extension("sh.tmp");
    let mut child = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg("cat > \"$1\" && chmod 755 \"$1\" && mv -f \"$1\" \"$2\"")
        .arg("sh")
        .arg(&tmp)
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn atomic script writer");
    child
        .stdin
        .take()
        .expect("script writer stdin")
        .write_all(body.as_bytes())
        .expect("write script body");
    assert!(child.wait().expect("wait script writer").success());
}

fn png_bytes(rgba: [u8; 4]) -> Vec<u8> {
    let mut img = image::RgbaImage::new(2, 2);
    for p in img.pixels_mut() {
        *p = image::Rgba(rgba);
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .expect("encode png");
    cursor.into_inner()
}

#[test]
fn t5_salvage_config_clamps_negative_selected_mame_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("corrupt.toml");
    std::fs::write(
        &path,
        "selected_mame_index = -5\n[filter_settings]\n[broken",
    )
    .unwrap();
    let cfg = load_config_from_path(&path).config;
    assert_eq!(cfg.selected_mame_index, 0);
}

#[test]
fn t5_rom_verify_csv_newlines_formula_neutralization_and_html_utf8_meta() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("mock_mame.sh");
    let body = "#!/bin/sh\necho 'pacman : +bad.rom (10 bytes) - NOT FOUND'\necho 'romset =CMD(\"calc\") is bad'\nexit 2\n";
    write_atomic_sh(&script, body);

    let mut cfg = AppConfig::default();
    cfg.mame_executables.push(MameExecutable {
        name: "Mock".into(),
        path: script.to_string_lossy().into_owned(),
        version: "0.289".into(),
        ..Default::default()
    });
    let game = Game {
        name: "=CMD(\"calc\")".into(),
        description: "Pac-Man\nLine2, \"Pro\"".into(),
        ..Default::default()
    };

    let mut dialog = RomVerifyDialog::default();
    dialog.open();
    dialog.start_verification_game(&cfg, &game);
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && dialog.is_verifying() {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            dialog.show_window(ctx, &cfg, &[]);
        });
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!dialog.is_verifying());

    let csv = dialog.generate_csv_report();
    assert!(csv.contains("\"Pac-Man\nLine2, \"\"Pro\"\"\""));
    assert!(csv.contains("\"'=CMD(\"\"calc\"\")\""));
    assert!(!csv.contains("\"=CMD"));
    assert!(!csv.contains("\"+bad.rom"));

    let html = dialog.generate_html_report();
    assert!(
        html.to_ascii_lowercase()
            .contains("<meta charset=\"utf-8\">")
    );

    // Write failure must surface an error on the dialog state rather than silently dropping it.
    dialog.set_export_format(ExportFormat::CSV);
    let bad_export_path = dir.path().join("nonexistent_subdir").join("report.csv");
    assert!(dialog.write_report_to_path(&bad_export_path).is_err());
    assert!(dialog.export_error().is_some());
}

#[test]
fn t5_artwork_loader_supports_direct_titles_zip_path() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("titles.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        w.start_file("pacman.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(&png_bytes([220, 40, 40, 255])).unwrap();
        w.finish().unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.title_path = Some(zip_path);
    let mut loader = ArtworkLoader::new();
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut loaded = None;
    while Instant::now() < deadline {
        loaded = loader.load_artwork(&ctx, "pacman", ArtworkType::Title, &cfg);
        if loaded.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        loaded.is_some(),
        "expected direct titles.zip path to load Title artwork"
    );
}

#[test]
fn t5_artwork_loader_rejects_oversized_zip_entry() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("snap.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        w.start_file("pacman.png", opts).unwrap();
        let zeros = vec![0u8; 1024 * 1024];
        let mut written = 0u64;
        let target = MAX_ENTRY_BYTES + 1024;
        while written < target {
            let chunk = ((target - written) as usize).min(zeros.len());
            w.write_all(&zeros[..chunk]).unwrap();
            written += chunk as u64;
        }
        w.finish().unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.snap_path = Some(zip_path);
    let mut loader = ArtworkLoader::new();
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let tex = loader.load_artwork(&ctx, "pacman", ArtworkType::Screenshot, &cfg);
        assert!(tex.is_none(), "oversized zip entry must never decode");
        if loader.is_missed("pacman", ArtworkType::Screenshot) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        loader.is_missed("pacman", ArtworkType::Screenshot),
        "expected oversized zip entry to be rejected and recorded as missed"
    );
}

#[test]
fn t5_game_properties_to_mame_args_edge_cases() {
    let mut props = GameProperties::default();
    props.display.run_in_window = false;
    props.display.enforce_aspect_ratio = false;
    props.display.rotation = RotationMode::Rotate180;
    props.screen.triple_buffering = true;
    props.screen.sleep_when_idle = false;
    props.sound.use_samples = false;
    props.miscellaneous.custom_args =
        r#"-cheatpath "dir with spaces" -msg \"escaped\" -unclosed "dangling arg"#.to_string();

    for (mode, expected_pair) in [
        (SoundMode::SDL, ("-sound", "sdl")),
        (SoundMode::PortAudio, ("-sound", "portaudio")),
        (SoundMode::PulseAudio, ("-sound", "pulse")),
        (SoundMode::None, ("-sound", "none")),
    ] {
        props.sound.sound_mode = mode;
        let args = props.to_mame_args();

        // Negative boolean flags when turned off
        assert!(args.contains(&"-nowindow".to_string()));
        assert!(args.contains(&"-nokeepaspect".to_string()));
        assert!(args.contains(&"-nosamples".to_string()));
        assert!(args.contains(&"-nosleep".to_string()));

        // Rotate180 maps to -flipx -flipy
        assert!(args.contains(&"-flipx".to_string()));
        assert!(args.contains(&"-flipy".to_string()));
        assert!(!args.contains(&"-ror".to_string()));
        assert!(!args.contains(&"-rol".to_string()));

        // SoundMode mapping
        assert!(
            args.windows(2)
                .any(|w| w[0] == expected_pair.0 && w[1] == expected_pair.1),
            "expected {expected_pair:?} in {args:?}"
        );

        // Windows-only -triplebuffer gating
        if cfg!(target_os = "windows") {
            assert!(args.contains(&"-triplebuffer".to_string()));
        } else {
            assert!(!args.contains(&"-triplebuffer".to_string()));
        }

        // Custom args quoting including unclosed trailing quote
        assert!(args.contains(&"dir with spaces".to_string()));
        assert!(args.contains(&"\"escaped\"".to_string()));
        assert!(args.contains(&"dangling arg".to_string()));
    }
}

#[test]
fn t5_game_index_o1_clones_and_manager_and_filters_hidden_categories_search_scoping() {
    let mut g0 = Game {
        name: "puckman".into(),
        description: "Puck Man".into(),
        manufacturer: "Namco".into(),
        year: "1980".into(),
        driver_status: "good".into(),
        status: RomStatus::Available,
        category: "Maze".into(),
        cpus: vec![ChipInfo {
            chip_type: "cpu".into(),
            tag: "maincpu".into(),
            name: "Zilog Z80".into(),
            clock: Some(3_072_000),
        }],
        audio_chips: vec![ChipInfo {
            chip_type: "audio".into(),
            tag: "namco".into(),
            name: "Namco WSG".into(),
            clock: None,
        }],
        displays: vec![DisplayInfo {
            tag: "screen".into(),
            display_type: "raster".into(),
            rotate: 90,
            width: Some(224),
            height: Some(288),
            refresh: Some(60.0),
        }],
        ..Default::default()
    };
    g0.requires_chd = true;

    let mut g1 = Game {
        name: "pacman".into(),
        description: "Pac-Man".into(),
        manufacturer: "Midway".into(),
        year: "1980".into(),
        driver_status: "good".into(),
        status: RomStatus::Available,
        is_clone: true,
        parent: Some("puckman".into()),
        category: "Maze".into(),
        ..Default::default()
    };
    g1.requires_chd = true;

    let mut g2 = Game {
        name: "poker99".into(),
        description: "Poker 99".into(),
        manufacturer: "Atari".into(),
        year: "1999".into(),
        driver_status: "good".into(),
        status: RomStatus::Available,
        category: "Casino".into(),
        ..Default::default()
    };
    g2.requires_chd = false;

    let games = vec![g0, g1, g2];
    let favorites = HashSet::from(["puckman".to_string(), "poker99".to_string()]);
    let hidden = HashSet::from(["Casino".to_string()]);

    let index = GameIndex::build_from_slice(&games, favorites.clone());
    assert!(index.has_clones("puckman"));
    assert_eq!(index.get_clone_indices("puckman"), &[1]);
    assert_eq!(index.get_clones("puckman"), vec![1]);
    assert!(!index.has_clones("poker99"));

    let mut manager = GameIndexManager::new();
    manager.build_game_index(&games, &favorites);

    // 1. AND-combined OtherFilters (favorites + parents_only + chd) + hidden_categories
    let mut filters = FilterSettings {
        apply_hidden_categories: true,
        ..FilterSettings::default()
    };
    filters.other_filters.show_favorites = true;
    filters.other_filters.show_parents_only = true;
    filters.other_filters.show_chd_games = true;
    manager.mark_cache_dirty();
    manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
    assert_eq!(manager.get_filtered_games(), &[0]);

    // Turning off other_filters leaves Casino hidden when apply_hidden_categories=true
    filters.other_filters = Default::default();
    manager.mark_cache_dirty();
    manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
    assert_eq!(manager.get_filtered_games(), &[0, 1]);

    // Disabling apply_hidden_categories exposes Casino game without hitting stale cache
    filters.apply_hidden_categories = false;
    manager.mark_cache_dirty();
    manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
    assert_eq!(manager.get_filtered_games(), &[0, 1, 2]);

    // 2. Scoped SearchModes
    let cases = [
        (SearchMode::Manufacturer, "Midway", vec![1]),
        (SearchMode::Year, "1999", vec![2]),
        (SearchMode::RomFileName, "puckman", vec![0]),
        (SearchMode::Cpu, "Z80", vec![0]),
        (SearchMode::Device, "raster", vec![0]),
        (SearchMode::Sound, "WSG", vec![0]),
        (SearchMode::Regex, "^Pac-", vec![1]),
    ];
    for (mode, query, expected) in cases {
        filters.search_mode = mode;
        filters.search_text = query.to_string();
        manager.mark_cache_dirty();
        manager.update_filtered_games_cache(&games, FilterCategory::All, &filters, &hidden, None);
        assert_eq!(
            manager.get_filtered_games(),
            expected.as_slice(),
            "search mode {:?} query {:?}",
            filters.search_mode,
            query
        );
    }
}

#[test]
fn t5_history_panel_general_ref_entities_and_exact_comma_info_matching() {
    let dir = tempfile::tempdir().unwrap();
    let history_xml = dir.path().join("history.xml");
    let mameinfo_dat = dir.path().join("mameinfo.dat");

    std::fs::write(
        &history_xml,
        r#"<?xml version="1.0"?>
<history>
  <entry>
    <systems><system name="pacman"/></systems>
    <text>Namco &amp; Midway &lt;1980&gt; &quot;Arcades&quot; &#39;Hit&#39; &#x26; Classic
-CONTRIBUTE- ignored tail</text>
  </entry>
</history>"#,
    )
    .unwrap();

    std::fs::write(
        &mameinfo_dat,
        "$info=pacman,puckman\n$mame\nOriginal yellow dot-eater.\n$end\n",
    )
    .unwrap();

    let hist_archive = index_history_xml(&history_xml).unwrap();
    let hist_entry = hist_archive.get("pacman").expect("pacman history");
    assert!(hist_entry.contains("Namco & Midway <1980> \"Arcades\" 'Hit' & Classic"));
    assert!(!hist_entry.contains("ignored tail"));

    let dat_archive = index_dat_file(&mameinfo_dat).unwrap();
    assert!(dat_archive.get("pacman").is_some());
    assert!(dat_archive.get("puckman").is_some());
    assert!(
        dat_archive.get("pac").is_none(),
        "prefix 'pac' must not match '$info=pacman,puckman'"
    );

    let mut cfg = AppConfig::default();
    cfg.history_path = Some(history_xml);
    cfg.mameinfo_dat_path = Some(mameinfo_dat);
    let mut panel = HistoryPanel::new();
    let ctx = egui::Context::default();
    panel.set_selected_game(
        Some("Pac-Man".to_string()),
        Some("pacman".to_string()),
        &cfg,
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                panel.show_redesign_reader(ui, 160.0);
            });
        });
        if !panel.history_text().is_empty() && !panel.mameinfo_text().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        panel
            .history_text()
            .contains("Namco & Midway <1980> \"Arcades\" 'Hit' & Classic")
    );
    assert!(panel.mameinfo_text().contains("Original yellow dot-eater."));
}

#[test]
fn t5_hardware_filter_skips_ini_headers_and_scanner_parses_multi_disk_optional_chd() {
    let dir = tempfile::tempdir().unwrap();
    let cpu_ini = dir.path().join("cpu.ini");
    std::fs::write(
        &cpu_ini,
        "[FOLDER_SETTINGS]\nRootFolderIcon mame\npacman\n[ROOT_FOLDER]\ngalaga\n[Z80]\npacman\n",
    )
    .unwrap();

    let hw = HardwareFilter::load_from_ini_files(Some(&cpu_ini), None, None).unwrap();
    assert_eq!(hw.cpu_count(), 1);
    assert!(hw.game_uses_cpu("pacman", "z80"));
    assert!(!hw.game_uses_cpu("galaga", "ROOT_FOLDER"));

    let mock_mame = dir.path().join("mock_mame.sh");
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="optchd" sourcefile="test.cpp">
    <description>Optional CHD Game</description>
    <year>1995</year>
    <manufacturer>Test</manufacturer>
    <disk name="opt_a" optional="yes"/>
    <disk name="opt_b" optional="yes"/>
    <driver status="good"/>
  </machine>
  <machine name="reqchd" sourcefile="test.cpp">
    <description>Required CHD Game</description>
    <year>1996</year>
    <manufacturer>Test</manufacturer>
    <disk name="opt_part" optional="yes"/>
    <disk name="req_part"/>
    <driver status="good"/>
  </machine>
</mame>"#;
    let body = format!("#!/bin/sh\ncat <<'EOF'\n{xml}\nEOF\n");
    write_atomic_sh(&mock_mame, &body);

    let scanner =
        GameScanner::new(&mock_mame.to_string_lossy()).with_cache_dir(dir.path().join("cache"));
    let games = scanner.scan_games_with_options(true).unwrap();
    assert_eq!(games.len(), 2);

    let opt = games.iter().find(|g| g.name == "optchd").unwrap();
    assert!(!opt.requires_chd);
    assert_eq!(opt.optional_disks, vec!["opt_a", "opt_b"]);
    assert!(opt.required_disks.is_empty());

    let req = games.iter().find(|g| g.name == "reqchd").unwrap();
    assert!(req.requires_chd);
    assert_eq!(req.optional_disks, vec!["opt_part"]);
    assert_eq!(req.required_disks, vec!["req_part"]);
}

#[test]
fn t5_mame_launcher_game_preferred_mame_and_stderr_capture() {
    let dir = tempfile::tempdir().unwrap();
    let default_mame = dir.path().join("mame_default.sh");
    let preferred_mame = dir.path().join("mame_preferred.sh");
    let args_log = dir.path().join("preferred_args.log");

    write_atomic_sh(&default_mame, "#!/bin/sh\necho 'wrong mame' >&2\nexit 9\n");
    write_atomic_sh(
        &preferred_mame,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\necho 'missing chd file xyz.chd' >&2\nexit 3\n",
            args_log.display()
        ),
    );

    let mut cfg = AppConfig::default();
    cfg.mame_executables = vec![
        MameExecutable {
            name: "Default".into(),
            path: default_mame.to_string_lossy().into_owned(),
            version: "0.289".into(),
            ..Default::default()
        },
        MameExecutable {
            name: "Preferred".into(),
            path: preferred_mame.to_string_lossy().into_owned(),
            version: "0.289".into(),
            ..Default::default()
        },
    ];
    cfg.selected_mame_index = 0;
    cfg.game_preferred_mame.insert("pacman".to_string(), 1);

    let (tx, rx) = mpsc::channel();
    let report = move |exit| tx.send(exit).unwrap();
    launch_game_monitored("pacman", Some("cart1"), &cfg, report).expect("spawn preferred mame");
    let ended = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("receive session end");

    assert_eq!(ended.rom_name, "pacman");
    let reason = ended.failure_reason().expect("a failed run");
    assert!(reason.starts_with("MAME exited with code 3"), "{reason}");
    assert!(reason.contains("missing chd file xyz.chd"), "{reason}");
    let logged = std::fs::read_to_string(&args_log).unwrap();
    assert!(logged.lines().any(|l| l == "pacman"));
    assert!(logged.lines().any(|l| l == "cart1"));
}

#[test]
fn t5_artwork_loader_downscales_oversized_dimensions_without_panic() {
    let dir = tempfile::tempdir().unwrap();
    let snap_dir = dir.path().join("snap");
    std::fs::create_dir_all(&snap_dir).unwrap();

    // Create a valid 3000x3000 PNG (> egui default max_texture_side == 2048).
    let img = image::RgbaImage::from_pixel(3000, 3000, image::Rgba([20, 140, 220, 255]));
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .expect("encode 3000x3000 png");
    std::fs::write(snap_dir.join("pacman.png"), cursor.into_inner()).unwrap();

    let mut cfg = AppConfig::default();
    cfg.snap_path = Some(snap_dir);
    let mut loader = ArtworkLoader::new();
    let ctx = egui::Context::default();
    let max_side = ctx.input(|i| i.max_texture_side);
    assert_eq!(max_side, 2048);

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut loaded = None;
    while Instant::now() < deadline {
        loaded = loader.load_artwork(&ctx, "pacman", ArtworkType::Screenshot, &cfg);
        if loaded.is_some() {
            break;
        }
        assert!(
            !loader.is_missed("pacman", ArtworkType::Screenshot),
            "valid 3000x3000 PNG should downscale rather than fail"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    let tex = loaded.expect("oversized artwork should downscale and load without panic");
    let size = tex.size();
    assert!(size[0] >= 1 && size[0] <= max_side);
    assert!(size[1] >= 1 && size[1] <= max_side);
}

#[test]
fn t5_artwork_loader_rejects_oversized_per_game_zip_entry() {
    let dir = tempfile::tempdir().unwrap();
    let snap_dir = dir.path().join("snap");
    std::fs::create_dir_all(&snap_dir).unwrap();

    // Create a valid 4x4 BMP payload padded past MAX_ENTRY_BYTES inside <snap_path>/pacman.zip.
    let bmp_img = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
    let mut bmp_cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(bmp_img)
        .write_to(&mut bmp_cursor, image::ImageFormat::Bmp)
        .expect("encode bmp");
    let bmp_header_and_pixels = bmp_cursor.into_inner();

    let zip_path = snap_dir.join("pacman.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        w.start_file("pacman.bmp", opts).unwrap();
        w.write_all(&bmp_header_and_pixels).unwrap();
        let zeros = vec![0u8; 1024 * 1024];
        let mut written = bmp_header_and_pixels.len() as u64;
        let target = MAX_ENTRY_BYTES + 1024;
        while written < target {
            let chunk = ((target - written) as usize).min(zeros.len());
            w.write_all(&zeros[..chunk]).unwrap();
            written += chunk as u64;
        }
        w.finish().unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.snap_path = Some(snap_dir);
    let mut loader = ArtworkLoader::new();
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let tex = loader.load_artwork(&ctx, "pacman", ArtworkType::Screenshot, &cfg);
        assert!(
            tex.is_none(),
            "oversized per-game zip entry must not decode"
        );
        if loader.is_missed("pacman", ArtworkType::Screenshot) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        loader.is_missed("pacman", ArtworkType::Screenshot),
        "expected oversized per-game zip entry to be rejected and recorded as missed"
    );
}

#[test]
fn t5_icon_manager_rejects_oversized_icons_zip_entry() {
    let dir = tempfile::tempdir().unwrap();
    let icons_dir = dir.path().join("icons");
    std::fs::create_dir_all(&icons_dir).unwrap();

    // Create a valid 16x16 ICO payload padded past MAX_ENTRY_BYTES inside icons.zip.
    let ico_img = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 220, 80, 255]));
    let mut ico_cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(ico_img)
        .write_to(&mut ico_cursor, image::ImageFormat::Ico)
        .expect("encode ico");
    let ico_bytes = ico_cursor.into_inner();

    let zip_path = icons_dir.join("icons.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        w.start_file("pacman.ico", opts).unwrap();
        w.write_all(&ico_bytes).unwrap();
        let zeros = vec![0u8; 1024 * 1024];
        let mut written = ico_bytes.len() as u64;
        let target = MAX_ENTRY_BYTES + 1024;
        while written < target {
            let chunk = ((target - written) as usize).min(zeros.len());
            w.write_all(&zeros[..chunk]).unwrap();
            written += chunk as u64;
        }
        w.finish().unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.show_rom_icons = true;
    cfg.icons_path = Some(icons_dir);
    cfg.icon_size = 24;

    let mut manager = IconManager::new(&cfg);
    let ctx = egui::Context::default();
    manager.queue_icon_load("pacman".to_string(), true);

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        manager.process_icon_queue(&ctx, &cfg, 60.0);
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
fn t5_icon_manager_handles_non_ascii_non_ico_entries_in_icons_zip_without_panic() {
    let dir = tempfile::tempdir().unwrap();
    let icons_dir = dir.path().join("icons");
    std::fs::create_dir_all(&icons_dir).unwrap();

    let ico_img = image::RgbaImage::from_pixel(16, 16, image::Rgba([40, 180, 240, 255]));
    let mut ico_cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(ico_img)
        .write_to(&mut ico_cursor, image::ImageFormat::Ico)
        .expect("encode ico");
    let ico_bytes = ico_cursor.into_inner();

    let zip_path = icons_dir.join("icons.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("日本語", opts).unwrap();
        w.write_all(b"readme").unwrap();
        w.start_file("dir/🦀ab", opts).unwrap();
        w.write_all(b"metadata").unwrap();
        w.start_file("valid_🦀.ico", opts).unwrap();
        w.write_all(&ico_bytes).unwrap();
        w.finish().unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.show_rom_icons = true;
    cfg.icons_path = Some(icons_dir);
    cfg.icon_size = 24;

    let mut manager = IconManager::new(&cfg);
    let ctx = egui::Context::default();
    manager.queue_icon_load("valid_🦀".to_string(), true);
    manager.queue_icon_load("missing_rom".to_string(), true);

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        manager.process_icon_queue(&ctx, &cfg, 60.0);
        if manager.rom_icons.contains_key("valid_🦀") && manager.is_icon_missing("missing_rom") {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    assert!(manager.rom_icons.contains_key("valid_🦀"));
    assert!(manager.is_icon_missing("missing_rom"));
    assert!(!manager.is_icon_pending("missing_rom"));
}

#[test]
fn t5_rom_verify_streaming_handles_non_ascii_output_without_panic_or_hang() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("mock_mame.sh");
    // "日本語テスト: pacman" has byte 7 inside '語' (bytes 6..9), triggering the old slice panic.
    let body = "#!/bin/sh\nprintf '日本語テスト: pacman\\n'\nprintf '🦀🦀🦀\\n'\nprintf 'romset pacman is good\\n'\nprintf '1 romsets found, 1 were OK.\\n' >&2\nexit 2\n";
    write_atomic_sh(&script, body);

    let mut cfg = AppConfig::default();
    cfg.mame_executables.push(MameExecutable {
        name: "Mock".into(),
        path: script.to_string_lossy().into_owned(),
        version: "0.289".into(),
        ..Default::default()
    });
    cfg.rom_paths = vec![dir.path().to_path_buf()];

    let games = vec![
        Game {
            name: "pacman".into(),
            description: "Pac-Man".into(),
            ..Default::default()
        },
        Game {
            name: "galaga".into(),
            description: "Galaga".into(),
            ..Default::default()
        },
    ];

    let mut dialog = RomVerifyDialog::default();
    dialog.open();
    dialog.start_verification_all(&cfg, &games);

    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && dialog.is_verifying() {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            dialog.show_window(ctx, &cfg, &games);
        });
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(
        !dialog.is_verifying(),
        "verification must complete cleanly without panicking or wedging is_verifying"
    );
    let mgr = dialog.verification_manager();
    assert_eq!(
        mgr.get_verification_status("pacman"),
        VerificationStatus::Verified
    );
    assert_eq!(
        mgr.get_verification_status("galaga"),
        VerificationStatus::NotFound
    );
}
