mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use zip::CompressionMethod;

use common::{
    BriefRunResult, FixtureFactory, IsolatedEnv, ManagedMameuix, MockInvocation, MockMameBuilder,
    MockMameHandle, X11Driver, XvfbGuard, count_defunct_children, find_system_mame,
    image_has_pixel, image_is_non_uniform, image_median_luma, image_median_rgb_in_rect,
    image_rect_diff_count, pixel_luma, proc_cpu_ticks, proc_vm_rss_kb, repo_root,
};

type RomFileSpec<'a> = (&'a str, &'a [u8]);
type RomSetSpec<'a> = (&'a str, &'a [RomFileSpec<'a>]);

// Proven 1200x800 / 1280x800 X11 coordinates calibrated against MAMEUIx shells.
const TOPBAR_VERIFICATION_TAB: (i32, i32) = (310, 26);
const TOPBAR_SETTINGS_TAB: (i32, i32) = (415, 26);
const TOPBAR_LIBRARY_TAB: (i32, i32) = (195, 26);
const REDESIGN_ROW0_TITLE: (i32, i32) = (450, 109);
const REDESIGN_ROW1_TITLE: (i32, i32) = (450, 153);
const REDESIGN_SIDEBAR_ISSUES: (i32, i32) = (110, 294);
const REDESIGN_SIDEBAR_RECENTLY_PLAYED: (i32, i32) = (110, 330);
const REDESIGN_SIDEBAR_MOST_PLAYED: (i32, i32) = (110, 367);
const REDESIGN_SETTINGS_SHADERS_ROW: (i32, i32) = (110, 185);
const REDESIGN_DETAIL_HARDWARE_TAB: (i32, i32) = (160, 428);
const REDESIGN_DETAIL_SW_LIST_TAB: (i32, i32) = (268, 428);
const REDESIGN_DETAIL_SW_LAUNCH_BTN: (i32, i32) = (316, 500);
const REDESIGN_DETAIL_PLAY_OFFSET_RIGHT: i32 = 65;
const REDESIGN_DETAIL_PLAY_Y: i32 = 370;
const REDESIGN_VERIFY_START_OFFSET_RIGHT: i32 = 65;
const REDESIGN_VERIFY_START_Y: i32 = 104;
const LEGACY_MENU_GAME: (i32, i32) = (73, 20);
const LEGACY_MENU_GAME_ROM_INFO: (i32, i32) = (112, 91);
const LEGACY_MENU_OPTIONS: (i32, i32) = (130, 20);
const LEGACY_MENU_OPTIONS_PREFERENCES: (i32, i32) = (152, 75);
const LEGACY_MENU_OPTIONS_ADV_MAME: (i32, i32) = (190, 102);
const LEGACY_MENU_OPTIONS_ADV_MAME_OPEN: (i32, i32) = (430, 102);
const LEGACY_MENU_OPTIONS_FIND_MAME: (i32, i32) = (200, 147);
const LEGACY_MENU_TOOLS: (i32, i32) = (186, 20);
const LEGACY_MENU_TOOLS_VERIFY_SELECTED: (i32, i32) = (260, 75);
const LEGACY_PREFS_SEARCH_NEW_GAMES_CB: (i32, i32) = (594, 306);
const LEGACY_PREFS_CANCEL_BTN: (i32, i32) = (1101, 666);
const LEGACY_PREFS_OK_BTN: (i32, i32) = (1171, 666);
const LEGACY_MAME_FINDER_CLOSE_X: (i32, i32) = (923, 133);
const LEGACY_ADV_SETTINGS_CANCEL_BTN: (i32, i32) = (1076, 716);
const LEGACY_ROM_INFO_CLOSE_X: (i32, i32) = (782, 133);

fn require_xvfb_and_x11() -> Option<(XvfbGuard, X11Driver)> {
    let xvfb = XvfbGuard::try_start().expect("XvfbGuard::try_start")?;
    if !X11Driver::is_available() {
        eprintln!("SKIP: python3 Xlib/XTest unavailable");
        return None;
    }
    let driver = X11Driver::new(&xvfb);
    Some((xvfb, driver))
}

fn wait_close_gracefully(driver: &X11Driver, wid: u64, managed: ManagedMameuix) -> BriefRunResult {
    driver.send_wm_delete(wid).expect("send_wm_delete");
    let res = managed
        .wait_or_terminate(Duration::from_secs(5))
        .expect("wait_or_terminate");
    assert!(
        res.exited_early,
        "expected MAMEUIx to close gracefully on WM_DELETE_WINDOW (stderr: {})",
        res.stderr
    );
    res
}

fn setup_mock_env(
    builder: MockMameBuilder,
    roms: &[RomSetSpec<'_>],
) -> (IsolatedEnv, MockMameHandle, toml::Table) {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let mock = builder
        .build_in(env.mame_bin_dir())
        .expect("build mock mame");
    for (set_name, files) in roms {
        FixtureFactory::write_dummy_rom_zip(env.roms_dir(), set_name, files)
            .expect("write dummy rom zip");
    }
    let cfg = FixtureFactory::base_config_table(&env, mock.path());
    (env, mock, cfg)
}

fn set_table_str(root: &mut toml::Table, section: &str, key: &str, val: &str) {
    let tbl = root
        .entry(section)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .expect("section must be TOML table");
    tbl.insert(key.into(), toml::Value::String(val.into()));
}

fn set_table_bool(root: &mut toml::Table, section: &str, key: &str, val: bool) {
    let tbl = root
        .entry(section)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .expect("section must be TOML table");
    tbl.insert(key.into(), toml::Value::Boolean(val));
}

fn set_nested_value(root: &mut toml::Table, path: &[&str], val: toml::Value) {
    assert!(!path.is_empty());
    let mut cur = root;
    for seg in &path[..path.len() - 1] {
        cur = cur
            .entry(*seg)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
            .expect("intermediate path must be TOML table");
    }
    cur.insert(path[path.len() - 1].into(), val);
}

fn add_mame_executable(cfg: &mut toml::Table, name: &str, path: &Path, version: &str) {
    let mut exec = toml::Table::new();
    exec.insert("name".into(), toml::Value::String(name.into()));
    exec.insert(
        "path".into(),
        toml::Value::String(path.display().to_string()),
    );
    exec.insert("version".into(), toml::Value::String(version.into()));
    exec.insert("total_games".into(), toml::Value::Integer(0));
    exec.insert("working_games".into(), toml::Value::Integer(0));

    let arr = cfg
        .entry("mame_executables")
        .or_insert_with(|| toml::Value::Array(Vec::new()))
        .as_array_mut()
        .expect("mame_executables must be TOML array");
    arr.push(toml::Value::Table(exec));
}

fn standalone_pacman_xml() -> &'static str {
    r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man (Midway)</description>
    <year>1980</year>
    <manufacturer>Namco (Midway license)</manufacturer>
    <rom name="pacman.6e" size="4096" crc="c1e6ab10"/>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <chip type="audio" tag="namco" name="Namco WSG"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good" emulation="good" savestate="supported"/>
  </machine>
</mame>"#
}

fn unfocus_search_via_neutral_topbar(driver: &X11Driver, wid: u64) {
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let neutral_x = (geom.width as i32 / 2).clamp(500, 750);
    driver
        .click_at(wid, neutral_x, 26)
        .expect("click neutral topbar to unfocus search");
    thread::sleep(Duration::from_millis(80));
}

fn focus_and_replace_search(driver: &X11Driver, wid: u64, query: &str) {
    driver.send_keys(wid, &["ctrl+f"]).expect("send Ctrl+F");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear existing search text");
    thread::sleep(Duration::from_millis(50));
    driver.type_text(wid, query).expect("type search query");
    thread::sleep(Duration::from_millis(450));
}

fn launch_via_search_and_enter(
    driver: &X11Driver,
    wid: u64,
    query: &str,
    wait_after_enter: Duration,
) {
    focus_and_replace_search(driver, wid, query);
    unfocus_search_via_neutral_topbar(driver, wid);
    driver
        .send_keys(wid, &["Down", "Return"])
        .expect("send Down/Return to select and launch");
    thread::sleep(wait_after_enter);
}

fn launch_clone_via_search_and_enter(
    driver: &X11Driver,
    wid: u64,
    query: &str,
    wait_after_enter: Duration,
) {
    focus_and_replace_search(driver, wid, query);
    unfocus_search_via_neutral_topbar(driver, wid);
    driver
        .send_keys(wid, &["Down", "Down", "Return"])
        .expect("send Down/Down/Return to select expanded clone row and launch");
    thread::sleep(wait_after_enter);
}

fn open_detail_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
    driver
        .click_at(wid, REDESIGN_ROW0_TITLE.0, REDESIGN_ROW0_TITLE.1)
        .expect("click first result row to open Detail");
    thread::sleep(Duration::from_millis(350));
}

fn open_detail_clone_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
    driver
        .click_at(wid, REDESIGN_ROW1_TITLE.0, REDESIGN_ROW1_TITLE.1)
        .expect("click expanded clone row (Row 1) to open Detail");
    thread::sleep(Duration::from_millis(350));
}

fn scroll_detail_to_history(driver: &X11Driver, wid: u64) {
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let scroll_x = geom.width as i32 - 2;
    let scroll_bottom_y = geom.height as i32 - 40;
    driver
        .click_at(wid, scroll_x, scroll_bottom_y)
        .expect("hover/click detail scrollbar bottom");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, scroll_x, scroll_bottom_y)
        .expect("click expanded detail scrollbar bottom");
    thread::sleep(Duration::from_millis(250));
}

fn launch_legacy_classic_first_row(driver: &X11Driver, wid: u64, wait_after: Duration) {
    driver
        .send_keys(wid, &["Up"])
        .expect("select first row in LegacyClassic");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, 68, 61)
        .expect("click LegacyClassic toolbar Play button");
    thread::sleep(wait_after);
}

fn find_files_with_prefix(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(prefix))
                .unwrap_or(false)
        })
        .collect()
}

fn wait_for_launch_log(
    mock: &MockMameHandle,
    min_launches: usize,
    timeout: Duration,
) -> Vec<MockInvocation> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(invs) = mock.read_structured_invocations() {
            let launches: Vec<_> = invs
                .into_iter()
                .filter(|inv| {
                    !inv.args.iter().any(|a| {
                        matches!(
                            a.as_str(),
                            "-version"
                                | "-listxml"
                                | "-verifyroms"
                                | "-validate"
                                | "-showconfig"
                                | "-showplugins"
                        )
                    })
                })
                .collect();
            if launches.len() >= min_launches {
                return launches;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Vec::new()
}

fn wait_for_verify_log(mock: &MockMameHandle, timeout: Duration) -> Vec<MockInvocation> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(invs) = mock.read_structured_invocations() {
            let verifies: Vec<_> = invs
                .into_iter()
                .filter(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                .collect();
            if !verifies.is_empty() {
                return verifies;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Vec::new()
}

fn wait_for_games_cache(env: &IsolatedEnv, timeout: Duration) -> bool {
    FixtureFactory::wait_until(timeout, Duration::from_millis(50), || {
        find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1")
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| !n.contains(".tmp"))
                    .unwrap_or(false)
            })
            .any(|p| fs::metadata(&p).map(|m| m.len() > 20).unwrap_or(false))
    })
}

fn right_aligned_x(driver: &X11Driver, wid: u64, offset_from_right: i32) -> i32 {
    let geom = driver.get_geometry(wid).expect("get_geometry");
    (geom.width as i32 - offset_from_right).max(16)
}

// ============================================================================
// Tier 3 Pairwise Cross-Feature Tests (t3_p01 .. t3_p36)
// ============================================================================

/// P1 (F2 x F16): Fresh Redesign default persists last_selected_game and window geometry.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p01_fresh_redesign_persists_last_selected_and_window_size() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            ("puckman", &[("pm1_prg1.6e", b"P")]),
            ("pacman", &[("pacman.6e", b"C")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write minimal fresh config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn fresh mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(800));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture fresh frame");
    let median = image_median_luma(&shot);
    assert!(
        median < 60,
        "fresh boot must render dark RedesignPreview shell (luma < 60), got {median}"
    );

    open_detail_via_search(&driver, wid, "Puck Man");
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse config after exit");
    let ui_shell = saved
        .get("preferences")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("ui_shell"))
        .and_then(|v| v.as_str());
    assert!(
        matches!(ui_shell, None | Some("RedesignPreview")),
        "expected RedesignPreview default ui_shell, got {ui_shell:?}"
    );
    assert_eq!(
        saved.get("last_selected_game").and_then(|v| v.as_str()),
        Some("puckman"),
        "expected last_selected_game == 'puckman'"
    );
    assert!(
        saved
            .get("window_width")
            .and_then(|v| v.as_float())
            .is_some(),
        "window_width must be persisted"
    );
    assert!(
        saved
            .get("window_height")
            .and_then(|v| v.as_float())
            .is_some(),
        "window_height must be persisted"
    );

    // Override persisted window geometry and verify restoration on restart.
    cfg = saved;
    cfg.insert("window_width".into(), toml::Value::Float(1000.0));
    cfg.insert("window_height".into(), toml::Value::Float(620.0));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write resized config");

    let managed2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn resized mameuix");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window 2 must map");
    thread::sleep(Duration::from_millis(450));
    let geom2 = driver.get_geometry(wid2).expect("get_geometry");
    wait_close_gracefully(&driver, wid2, managed2);
    assert!(
        (940..=1060).contains(&geom2.width) && (560..=680).contains(&geom2.height),
        "expected restored ~1000x620 geometry, got {geom2:?}"
    );
}

/// P2 (F2 x F18): Legacy config migration preserves shell while --redesign remains ephemeral.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p02_legacy_migration_and_ephemeral_redesign_flag() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let extra_rom = env.extra_roms_dir().display().to_string();
    cfg.remove("rom_paths");
    cfg.insert(
        "rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(extra_rom.clone())]),
    );
    set_table_bool(&mut cfg, "preferences", "use_dock_layout", false);
    cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
    set_table_str(&mut cfg, "filter_settings", "category", "Available");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write legacy config");

    let m_redesign = env
        .spawn_mameuix_with_xvfb(&xvfb, &["--redesign"])
        .expect("spawn with --redesign");
    let w_redesign = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(550));
    let redesign_shot = driver
        .capture_window_rgba(w_redesign)
        .expect("capture --redesign frame");
    wait_close_gracefully(&driver, w_redesign, m_redesign);

    let redesign_luma = image_median_luma(&redesign_shot);
    assert!(
        redesign_luma < 60,
        "--redesign must render dark Redesign shell (luma < 60), got {redesign_luma}"
    );

    let after_redesign = env.parse_config_toml().expect("parse migrated config");
    assert_eq!(
        after_redesign
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("ui_shell"))
            .and_then(|v| v.as_str()),
        Some("LegacyClassic"),
        "--redesign must preserve migrated LegacyClassic ui_shell"
    );
    let migrated_paths = after_redesign
        .get("rom_paths")
        .and_then(|v| v.as_array())
        .expect("migrated rom_paths");
    assert!(
        migrated_paths
            .iter()
            .any(|v| v.as_str() == Some(extra_rom.as_str())),
        "rom_dirs must migrate into rom_paths: {migrated_paths:?}"
    );

    let m_legacy = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn normal legacy");
    let w_legacy = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(550));
    let legacy_shot = driver
        .capture_window_rgba(w_legacy)
        .expect("capture LegacyClassic frame");
    wait_close_gracefully(&driver, w_legacy, m_legacy);

    let legacy_luma = image_median_luma(&legacy_shot);
    assert!(
        legacy_luma > 180,
        "subsequent normal launch must restore bright LegacyClassic/LightClassic (luma > 180), got {legacy_luma}"
    );
    let diff = image_rect_diff_count(
        &redesign_shot,
        &legacy_shot,
        0,
        0,
        redesign_shot.width().min(legacy_shot.width()),
        redesign_shot.height().min(legacy_shot.height()),
        20,
    );
    assert!(
        diff > 1000,
        "expected large visual diff between shells (diff={diff})"
    );
}

/// P3 (F4 x F7): Per-game GameProperties, quoted custom_args, and game_preferred_mame launch.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p03_per_game_props_quoted_args_and_preferred_mame_launch() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock0, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_name("mame0")
            .with_listxml(standalone_pacman_xml()),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    let mock1 = MockMameBuilder::new()
        .with_name("mame1")
        .with_listxml(standalone_pacman_xml())
        .build_in(env.mame_bin_dir())
        .expect("build mame1");
    add_mame_executable(&mut cfg, "Preferred MAME 1", mock1.path(), "0.289 (m1)");

    set_nested_value(
        &mut cfg,
        &["game_preferred_mame", "pacman"],
        toml::Value::Integer(1),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "rotation"],
        toml::Value::String("Rotate180".into()),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "display",
            "use_bilinear_filtering",
        ],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "miscellaneous", "exit_after"],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "miscellaneous", "crop"],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "sound_mode"],
        toml::Value::String("PulseAudio".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "audio_latency"],
        toml::Value::Float(1.5),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "miscellaneous", "custom_args"],
        toml::Value::String("-cheat -rompath \"dir with space\"".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    launch_clone_via_search_and_enter(&driver, wid, "Pac-Man", Duration::from_millis(500));

    let launches1 = wait_for_launch_log(&mock1, 1, Duration::from_secs(4));
    let launches0 = wait_for_launch_log(&mock0, 1, Duration::from_millis(150));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches0.is_empty(),
        "default mame0 must NOT be invoked when game_preferred_mame=1: {launches0:?}"
    );
    assert_eq!(launches1.len(), 1, "expected 1 launch on preferred mame1");
    let args = &launches1[0].args;

    for required in [
        "-flipx",
        "-flipy",
        "-filter",
        "-artwork_crop",
        "-exit_after_playback",
        "-cheat",
        "dir with space",
    ] {
        assert!(
            args.iter().any(|a| a == required),
            "missing expected flag/token '{required}' in {args:?}"
        );
    }
    let sound_pos = args
        .iter()
        .position(|a| a == "-sound")
        .expect("-sound flag");
    assert_eq!(args.get(sound_pos + 1).map(String::as_str), Some("pulse"));
    let lat_pos = args
        .iter()
        .position(|a| a == "-audio_latency")
        .expect("-audio_latency flag");
    assert!(
        args.get(lat_pos + 1)
            .is_some_and(|v| v == "1.50" || v == "1.5"),
        "expected -audio_latency 1.50, got {:?}",
        args.get(lat_pos + 1)
    );
    assert!(
        !args
            .iter()
            .any(|a| a == "-triplebuffer" || a == "-offscreen_reload"),
        "forbidden legacy/Windows flags leaked on Linux: {args:?}"
    );

    if let Some(sys_mame) = find_system_mame() {
        let out = Command::new(&sys_mame.bin)
            .env("HOME", env.home_dir())
            .args([
                "-flipx",
                "-flipy",
                "-filter",
                "-artwork_crop",
                "-exit_after_playback",
                "-sound",
                "pulse",
                "-audio_latency",
                "1.50",
                "-cheat",
                "-validate",
                "pacman",
            ])
            .output()
            .expect("validate flags against system MAME");
        assert!(
            out.status.success(),
            "system MAME -validate failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// P4 (F5 x F8): -listxml romof, multi-disk CHDs, and optional CHD detection in rom_utils.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p04_listxml_romof_multi_disk_and_optional_chd_rom_utils() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            (
                "puckman",
                &[("pm1_prg1.6e", b"P"), ("pacman/pacman.6e", b"C")],
            ),
            ("cubeqst", &[("cubeqst.bin", b"Q")]),
            ("bm3", &[("bm3.bin", b"B")]),
        ],
    );
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97201")
        .expect("write first bm3 chd");

    cfg.insert(
        "extra_rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.extra_roms_dir().display().to_string(),
        )]),
    );
    cfg.insert("assume_merged_sets".into(), toml::Value::Boolean(true));
    set_nested_value(
        &mut cfg,
        &[
            "filter_settings",
            "availability_filters",
            "show_unavailable",
        ],
        toml::Value::Boolean(false),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 1");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(850));

    launch_clone_via_search_and_enter(&driver, wid, "Pac-Man", Duration::from_millis(450));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "Cube Quest", Duration::from_millis(450));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "Beatmania", Duration::from_millis(350));

    let launches1 = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches1
            .iter()
            .any(|i| i.args.iter().any(|a| a == "pacman")),
        "merged clone pacman must be available & launchable: {launches1:?}"
    );
    assert!(
        launches1
            .iter()
            .any(|i| i.args.iter().any(|a| a == "cubeqst")),
        "cubeqst with optional CHD absent must still be available: {launches1:?}"
    );
    assert!(
        !launches1.iter().any(|i| i.args.iter().any(|a| a == "bm3")),
        "bm3 missing 2nd required CHD must NOT be available: {launches1:?}"
    );

    // Add second required CHD and verify bm3 now becomes Available and launches.
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97202")
        .expect("write second bm3 chd");
    mock.clear_log().expect("clear mock log");

    let managed2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 2");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(850));
    launch_via_search_and_enter(&driver, wid2, "Beatmania", Duration::from_millis(500));
    let launches2 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid2, managed2);
    assert!(
        launches2.iter().any(|i| i.args.iter().any(|a| a == "bm3")),
        "bm3 with both required CHDs must launch: {launches2:?}"
    );
}

/// P5 (F5 x F9): catver.ini parent category fallback interacts with hidden and selected category filters.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p05_catver_parent_fallback_with_hidden_and_category_filters() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="puckman" sourcefile="p.cpp"><description>Puck Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" cloneof="puckman" romof="puckman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="quizgame" sourcefile="q.cpp"><description>Quiz Game</description><year>1990</year><manufacturer>Maker</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("puckman", &[("pm.bin", b"1")]),
            ("pacman", &[("pac.bin", b"1")]),
            ("quizgame", &[("q.bin", b"1")]),
        ],
    );
    let catver = env.dats_dir().join("catver.ini");
    // Omit pacman intentionally to exercise parent category fallback from puckman.
    fs::write(
        &catver,
        "[Category]\npuckman=Maze / Collect\nquizgame=Quiz / Japanese\n",
    )
    .expect("write catver.ini");

    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver.display().to_string()),
    );
    cfg.insert(
        "hidden_categories".into(),
        toml::Value::Array(vec![toml::Value::String("Quiz / Japanese".into())]),
    );
    set_table_bool(&mut cfg, "filter_settings", "apply_hidden_categories", true);
    set_table_str(
        &mut cfg,
        "filter_settings",
        "catver_category",
        "Maze / Collect",
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    launch_via_search_and_enter(&driver, wid, "Quiz Game", Duration::from_millis(300));
    driver.send_keys(wid, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_clone_via_search_and_enter(&driver, wid, "Pac-Man", Duration::from_millis(500));

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        !launches
            .iter()
            .any(|i| i.args.iter().any(|a| a == "quizgame")),
        "hidden category game must be blocked"
    );
    assert!(
        launches
            .iter()
            .any(|i| i.args.iter().any(|a| a == "pacman")),
        "clone 'pacman' must inherit parent 'puckman' Maze / Collect category"
    );
}

/// P6 (F5 x F6): -listxml chip metadata powers Cpu/Sound searches while cpu.ini skips INI folder headers.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p06_listxml_chip_metadata_and_hardware_ini_folder_skip_search() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp">
    <description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <chip type="audio" tag="namco" name="Namco WSG"/>
    <driver status="good"/>
  </machine>
  <machine name="sf2" sourcefile="sf2.cpp">
    <description>Street Fighter II</description><year>1991</year><manufacturer>Capcom</manufacturer>
    <chip type="cpu" tag="maincpu" name="Motorola 68000" clock="10000000"/>
    <chip type="audio" tag="ymsnd" name="YM2151"/>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("pacman", &[("pac.bin", b"1")]),
            ("sf2", &[("sf2.bin", b"1")]),
        ],
    );

    // 1. Cpu search without cpu.ini -> falls back to Game.cpus ("Zilog Z80").
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Zilog Z80");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Cpu search config");

    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, w1, Duration::from_millis(450));
    let launches1 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w1, m1);
    assert!(
        launches1
            .iter()
            .any(|i| i.args.iter().any(|a| a == "pacman"))
    );
    assert!(!launches1.iter().any(|i| i.args.iter().any(|a| a == "sf2")));

    // 2. Sound search -> matches YM2151 on sf2.
    mock.clear_log().expect("clear log");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Sound");
    set_table_str(&mut cfg, "filter_settings", "search_text", "YM2151");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Sound search config");

    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, w2, Duration::from_millis(450));
    let launches2 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);
    assert!(launches2.iter().any(|i| i.args.iter().any(|a| a == "sf2")));

    // 3. Add cpu.ini with [FOLDER_SETTINGS] header; searching "FOLDER_SETTINGS" must match 0 games.
    mock.clear_log().expect("clear log");
    fs::write(
        env.ini_dir().join("cpu.ini"),
        FixtureFactory::sample_hardware_ini(),
    )
    .expect("write cpu.ini");
    cfg.insert(
        "ini_path".into(),
        toml::Value::String(env.ini_dir().display().to_string()),
    );
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");
    set_table_str(
        &mut cfg,
        "filter_settings",
        "search_text",
        "FOLDER_SETTINGS",
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write INI folder skip config");

    let m3 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 3");
    let w3 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, w3, Duration::from_millis(350));
    let launches3 = wait_for_launch_log(&mock, 1, Duration::from_millis(200));
    wait_close_gracefully(&driver, w3, m3);
    assert!(
        launches3.is_empty(),
        "[FOLDER_SETTINGS] must be skipped as hardware INI section header: {launches3:?}"
    );
}

/// P7 (F6 x F9): Scoped SearchMode::Manufacturer intersects with AND-combined OtherFilters.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p07_search_mode_manufacturer_intersects_other_filters_and() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="cap_fav_chd" sourcefile="a.cpp"><description>Alpha Game</description><year>1995</year><manufacturer>Capcom</manufacturer><disk name="d1" sha1="1111111111111111111111111111111111111111"/><driver status="good"/></machine>
  <machine name="cap_fav_nochd" sourcefile="b.cpp"><description>Capcom Fav NoCHD</description><year>1991</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="cap_nofav_chd" sourcefile="c.cpp"><description>Capcom NoFav CHD</description><year>1996</year><manufacturer>Capcom</manufacturer><disk name="d2" sha1="2222222222222222222222222222222222222222"/><driver status="good"/></machine>
  <machine name="namco_fav_chd" sourcefile="d.cpp"><description>Capcom Tribute</description><year>1997</year><manufacturer>Namco</manufacturer><disk name="d3" sha1="3333333333333333333333333333333333333333"/><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("cap_fav_chd", &[("a.bin", b"1")]),
            ("cap_fav_nochd", &[("b.bin", b"1")]),
            ("cap_nofav_chd", &[("c.bin", b"1")]),
            ("namco_fav_chd", &[("d.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    cfg.insert(
        "favorite_games".into(),
        toml::Value::Array(vec![
            toml::Value::String("cap_fav_chd".into()),
            toml::Value::String("cap_fav_nochd".into()),
            toml::Value::String("namco_fav_chd".into()),
        ]),
    );
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Manufacturer");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Capcom");
    set_nested_value(
        &mut cfg,
        &["filter_settings", "other_filters", "show_favorites"],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["filter_settings", "other_filters", "show_chd_games"],
        toml::Value::Boolean(true),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(450));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(launches.len(), 1, "expected exactly 1 launch: {launches:?}");
    assert!(launches[0].args.iter().any(|a| a == "cap_fav_chd"));
}

/// P8 (F6 x F16): Clone-aware search promotes parent and expands matching clone in Redesign.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p08_clone_aware_search_promotes_parent_and_expands_clone() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="a_other" sourcefile="a.cpp"><description>AAA First Alphabetical</description><year>1980</year><manufacturer>Other</manufacturer><driver status="good"/></machine>
  <machine name="puckman" sourcefile="p.cpp"><description>Puck Man (Japan)</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" cloneof="puckman" romof="puckman" sourcefile="p.cpp"><description>Pac-Man (Midway)</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("a_other", &[("a.bin", b"1")]),
            ("puckman", &[("pm.bin", b"1")]),
            ("pacman", &[("pac.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    focus_and_replace_search(&driver, wid, "Pac-Man");
    // Navigate past promoted parent row (puckman) to auto-expanded clone row (pacman).
    unfocus_search_via_neutral_topbar(&driver, wid);
    driver
        .send_keys(wid, &["Down", "Down", "Return"])
        .expect("select expanded clone row and launch");

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));
    open_detail_clone_via_search(&driver, wid, "Pac-Man");
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|i| i.args.iter().any(|a| a == "pacman")),
        "clone-aware search + expansion must allow launching 'pacman': {launches:?}"
    );
    assert!(
        !launches
            .iter()
            .any(|i| i.args.iter().any(|a| a == "a_other")),
        "filtered-out 'a_other' must never launch"
    );
    let saved = env.parse_config_toml().expect("parse config");
    assert_eq!(
        saved.get("last_selected_game").and_then(|v| v.as_str()),
        Some("pacman"),
        "clicking expanded Row 1 clone must open pacman Detail"
    );
}

/// P9 (F7 x F16): Background session watcher updates play_count, Recently Played, and Most Played.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p09_session_watcher_updates_play_count_recent_and_most_played() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="galaga" sourcefile="g.cpp"><description>Alpha Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(xml)
            .with_launch_behavior(0, "", 1200),
        &[
            ("galaga", &[("g.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    launch_via_search_and_enter(&driver, wid, "Pac-Man", Duration::from_millis(2500));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(200));

    let before_recent = driver.capture_window_rgba(wid).expect("capture All Games");
    driver
        .click_at(
            wid,
            REDESIGN_SIDEBAR_RECENTLY_PLAYED.0,
            REDESIGN_SIDEBAR_RECENTLY_PLAYED.1,
        )
        .expect("click Recently Played");
    thread::sleep(Duration::from_millis(350));
    let after_recent = driver
        .capture_window_rgba(wid)
        .expect("capture Recently Played");
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let recent_diff = image_rect_diff_count(
        &before_recent,
        &after_recent,
        240,
        70,
        geom.width.saturating_sub(260),
        320,
        15,
    );
    assert!(
        recent_diff > 30,
        "Recently Played must filter out unplayed galaga, diff={recent_diff}"
    );

    driver
        .click_at(
            wid,
            REDESIGN_SIDEBAR_MOST_PLAYED.0,
            REDESIGN_SIDEBAR_MOST_PLAYED.1,
        )
        .expect("click Most Played");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(wid, REDESIGN_ROW0_TITLE.0, REDESIGN_ROW0_TITLE.1)
        .expect("open Row 0 Detail");
    thread::sleep(Duration::from_millis(350));
    let play_x = right_aligned_x(&driver, wid, REDESIGN_DETAIL_PLAY_OFFSET_RIGHT);
    driver
        .click_at(wid, play_x, REDESIGN_DETAIL_PLAY_Y)
        .expect("click Detail PLAY");
    thread::sleep(Duration::from_millis(1800));

    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(
        launches.len(),
        2,
        "expected 2 launches of pacman: {launches:?}"
    );
    assert!(
        launches
            .iter()
            .all(|i| i.args.iter().any(|a| a == "pacman")),
        "Most Played Row 0 must be pacman, not galaga: {launches:?}"
    );

    let saved = env.parse_config_toml().expect("parse config");
    let stats = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .expect("game_stats.pacman must be saved");
    assert_eq!(
        stats.get("play_count").and_then(|v| v.as_integer()),
        Some(2)
    );
    assert!(
        stats
            .get("total_play_time")
            .and_then(|v| v.as_integer())
            .unwrap_or(0)
            >= 2
    );
}

/// P10 (F7 x F17): Mock MAME crash stderr surfaces in Redesign Detail without inflating stats or zombies.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p10_mock_mame_crash_stderr_surfaces_in_detail_without_corrupting_stats() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(standalone_pacman_xml())
            .with_launch_behavior(2, "Error: missing rom pacman.6e\n", 100),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    open_detail_via_search(&driver, wid, "Pac-Man");
    let before = driver
        .capture_window_rgba(wid)
        .expect("capture Detail before crash");

    let play_x = right_aligned_x(&driver, wid, REDESIGN_DETAIL_PLAY_OFFSET_RIGHT);
    driver
        .click_at(wid, play_x, REDESIGN_DETAIL_PLAY_Y)
        .expect("click Detail PLAY");
    thread::sleep(Duration::from_millis(700));

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(3));
    assert_eq!(launches.len(), 1);
    let after = driver
        .capture_window_rgba(wid)
        .expect("capture Detail after crash");
    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(
        zombies, 0,
        "crashed MAME child must not become defunct zombie"
    );
    let diff = image_rect_diff_count(&before, &after, 0, 0, after.width(), after.height(), 15);
    assert!(
        diff > 50,
        "expected stderr error banner/modal diff in Detail view, diff={diff}"
    );

    let saved = env.parse_config_toml().expect("parse config");
    if let Some(stats) = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
    {
        let total = stats
            .get("total_play_time")
            .and_then(|v| v.as_integer())
            .unwrap_or(0);
        assert!(
            total <= 1,
            "crashed 100ms run must not inflate play time: {total}"
        );
    }
}

/// P11 (F8 x F4): Discovered BGFX chain renders in Settings->Shaders, maps to MAME args, and validates.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p11_discovered_bgfx_chain_to_mame_args_and_real_mame_validate() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(standalone_pacman_xml()),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    let xbr_dir = env.bgfx_chains_dir().join("xbr");
    fs::create_dir_all(&xbr_dir).expect("create xbr dir");
    fs::write(
        xbr_dir.join("super-xbr-2p.json"),
        FixtureFactory::sample_bgfx_chain_json("super-xbr-2p"),
    )
    .expect("write chain json");

    cfg.insert(
        "bgfx_path".into(),
        toml::Value::String(env.bgfx_dir().display().to_string()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "video_mode"],
        toml::Value::String("BGFX".into()),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "advanced",
            "bgfx_settings",
            "screen_chains",
        ],
        toml::Value::String("xbr/super-xbr-2p".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver
        .click_at(wid, TOPBAR_SETTINGS_TAB.0, TOPBAR_SETTINGS_TAB.1)
        .expect("click SETTINGS tab");
    thread::sleep(Duration::from_millis(300));
    let before_shaders = driver
        .capture_window_rgba(wid)
        .expect("capture Settings -> Directories view");
    driver
        .click_at(
            wid,
            REDESIGN_SETTINGS_SHADERS_ROW.0,
            REDESIGN_SETTINGS_SHADERS_ROW.1,
        )
        .expect("click Shaders sidebar row");
    thread::sleep(Duration::from_millis(300));
    let shaders_shot = driver
        .capture_window_rgba(wid)
        .expect("capture Shaders view");
    assert!(image_is_non_uniform(&shaders_shot));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let shaders_diff = image_rect_diff_count(
        &before_shaders,
        &shaders_shot,
        220,
        66,
        geom.width.saturating_sub(240),
        geom.height.saturating_sub(90),
        15,
    );
    assert!(
        shaders_diff > 500,
        "Settings -> Shaders must visually replace Directories pane (diff={shaders_diff})"
    );

    driver
        .click_at(wid, TOPBAR_LIBRARY_TAB.0, TOPBAR_LIBRARY_TAB.1)
        .expect("return to LIBRARY tab");
    thread::sleep(Duration::from_millis(300));
    launch_via_search_and_enter(&driver, wid, "Pac-Man", Duration::from_millis(500));

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));

    assert_eq!(launches.len(), 1);
    let args = &launches[0].args;
    let video_idx = args
        .iter()
        .position(|a| a == "-video")
        .expect("-video flag");
    assert_eq!(args.get(video_idx + 1).map(String::as_str), Some("bgfx"));
    let chain_idx = args
        .iter()
        .position(|a| a == "-bgfx_screen_chains")
        .expect("-bgfx_screen_chains flag");
    assert_eq!(
        args.get(chain_idx + 1).map(String::as_str),
        Some("xbr/super-xbr-2p")
    );

    if let Some(sys_mame) = find_system_mame() {
        let out = Command::new(&sys_mame.bin)
            .env("HOME", env.home_dir())
            .arg("-video")
            .arg("bgfx")
            .arg("-bgfx_path")
            .arg(sys_mame.share_dir.join("bgfx"))
            .args([
                "-bgfx_screen_chains",
                "xbr/super-xbr-2p",
                "-validate",
                "pacman",
            ])
            .output()
            .expect("validate BGFX args on system MAME");
        assert!(
            out.status.success(),
            "system MAME BGFX validation failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// P12 (F8 x F14): Software ROM paths and hash/a2600.xml power Atari 2600 combat cartridge launch.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p12_software_rom_paths_and_a2600_combat_launch() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("a2600", &[("tia.bin", b"A2600")])],
    );
    let hash_target = env.hash_dir().join("a2600.xml");
    if let Some(sys_mame) = find_system_mame()
        && sys_mame.hash_dir.join("a2600.xml").is_file()
    {
        fs::copy(sys_mame.hash_dir.join("a2600.xml"), &hash_target).expect("copy system a2600.xml");
    } else {
        fs::write(&hash_target, FixtureFactory::sample_software_list_xml())
            .expect("write synthetic a2600.xml");
    }
    FixtureFactory::write_dummy_rom_zip(
        &env.software_roms_dir().join("a2600"),
        "combat",
        &[("combat.bin", b"CART")],
    )
    .expect("write combat.zip");

    cfg.insert(
        "hash_path".into(),
        toml::Value::String(env.hash_dir().display().to_string()),
    );
    cfg.insert(
        "software_rom_paths".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.software_roms_dir().display().to_string(),
        )]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    open_detail_via_search(&driver, wid, "Atari 2600");
    driver
        .click_at(
            wid,
            REDESIGN_DETAIL_SW_LIST_TAB.0,
            REDESIGN_DETAIL_SW_LIST_TAB.1,
        )
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(
            wid,
            REDESIGN_DETAIL_SW_LAUNCH_BTN.0,
            REDESIGN_DETAIL_SW_LAUNCH_BTN.1,
        )
        .expect("click combat Launch button");

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected a2600 software launch");
    let args = &launches[0].args;
    assert!(
        args.iter().any(|a| a == "a2600"),
        "missing a2600 in {args:?}"
    );
    let rp_idx = args
        .iter()
        .position(|a| a == "-rompath")
        .expect("-rompath arg");
    assert!(
        args[rp_idx + 1].contains(&env.software_roms_dir().display().to_string()),
        "-rompath must include software_roms_dir: {}",
        args[rp_idx + 1]
    );
    assert!(
        args.iter().any(|a| !a.starts_with('-') && a != "a2600"),
        "expected software cart argument alongside a2600 in {args:?}"
    );
}

/// P13 (F10 x F1): Streaming verification generation sync leaves zero idle frame-cloning CPU spin.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p13_streaming_verify_generation_sync_without_frame_cloning_spin() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..1000 {
        xml.push_str(&format!(
            "  <machine name=\"g{i:04}\" sourcefile=\"s.cpp\"><description>Game {i:04}</description><year>1985</year><manufacturer>Maker</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(&xml).with_verifyroms(
            "romset g0000 is good\n1 romsets found, 1 were OK.\n",
            "",
            0,
        ),
        &[],
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(false));
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(10))
        .expect("wait")
        .expect("wid");
    assert!(
        wait_for_games_cache(&env, Duration::from_secs(8)),
        "expected 1000-game cache to finish writing"
    );
    thread::sleep(Duration::from_millis(250));

    driver
        .click_at(wid, TOPBAR_VERIFICATION_TAB.0, TOPBAR_VERIFICATION_TAB.1)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    let start_x = right_aligned_x(&driver, wid, REDESIGN_VERIFY_START_OFFSET_RIGHT);
    driver
        .click_at(wid, start_x, REDESIGN_VERIFY_START_Y)
        .expect("click Start verification");
    let verifies = wait_for_verify_log(&mock, Duration::from_secs(4));
    assert!(!verifies.is_empty(), "expected -verifyroms invocation");

    thread::sleep(Duration::from_millis(1500));
    let t0 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t0");
    thread::sleep(Duration::from_millis(2000));
    let t1 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t1");
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture verification");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    let delta = t1.saturating_sub(t0);
    assert!(
        delta <= 30,
        "post-verification idle CPU ticks too high ({delta} > 30)"
    );
}

/// P14 (F10 x F16): Verification results update Redesign Issues collection and Status view cleanly.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p14_verification_results_update_redesign_issues_and_status_sort() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="good_rom" sourcefile="g.cpp"><description>Alpha Good</description><year>1985</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="bad_rom" sourcefile="b.cpp"><description>Beta Bad</description><year>1986</year><manufacturer>M</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml).with_verifyroms(
            "romset good_rom is good\nromset bad_rom is bad\n",
            "",
            2,
        ),
        &[
            ("good_rom", &[("g.bin", b"1")]),
            ("bad_rom", &[("b.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));

    driver
        .click_at(wid, TOPBAR_LIBRARY_TAB.0, TOPBAR_LIBRARY_TAB.1)
        .expect("ensure Library");
    thread::sleep(Duration::from_millis(200));
    let before_lib = driver
        .capture_window_rgba(wid)
        .expect("capture Library before");

    driver
        .click_at(wid, TOPBAR_VERIFICATION_TAB.0, TOPBAR_VERIFICATION_TAB.1)
        .expect("click VERIFICATION");
    thread::sleep(Duration::from_millis(300));
    let start_x = right_aligned_x(&driver, wid, REDESIGN_VERIFY_START_OFFSET_RIGHT);
    driver
        .click_at(wid, start_x, REDESIGN_VERIFY_START_Y)
        .expect("click Start");
    assert!(!wait_for_verify_log(&mock, Duration::from_secs(4)).is_empty());
    thread::sleep(Duration::from_millis(600));

    driver
        .click_at(wid, TOPBAR_LIBRARY_TAB.0, TOPBAR_LIBRARY_TAB.1)
        .expect("switch back to LIBRARY");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, REDESIGN_SIDEBAR_ISSUES.0, REDESIGN_SIDEBAR_ISSUES.1)
        .expect("click Issues collection");
    thread::sleep(Duration::from_millis(350));
    let after_issues = driver.capture_window_rgba(wid).expect("capture Issues");

    let geom = driver.get_geometry(wid).expect("get_geometry");
    let diff = image_rect_diff_count(
        &before_lib,
        &after_issues,
        240,
        70,
        geom.width.saturating_sub(260),
        300,
        15,
    );
    assert!(
        diff > 30,
        "verification failures must update Redesign Issues collection view, diff={diff}"
    );

    // Selecting remaining Row 0 (bad_rom) in Detail must not panic.
    driver
        .click_at(wid, REDESIGN_ROW0_TITLE.0, REDESIGN_ROW0_TITLE.1)
        .expect("open bad_rom Detail");
    thread::sleep(Duration::from_millis(250));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));
}

/// P15 (F10 x F18): Legacy Tools -> Verify Selected ROM targets only selected game without Pause/Stop deadlock.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p15_legacy_tools_verify_selected_rom_and_pause_stop_close() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha_game" sourcefile="a.cpp"><description>Alpha Game</description><year>1980</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="zeta_game" sourcefile="z.cpp"><description>Zeta Game</description><year>1981</year><manufacturer>M</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(xml)
            .with_verifyroms("romset alpha_game is good\n", "", 0)
            .with_verifyroms_sleep_ms(1200),
        &[("alpha_game", &[("a.bin", b"1")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    driver
        .send_keys(wid, &["Up"])
        .expect("select Row 0 alpha_game");
    thread::sleep(Duration::from_millis(120));

    driver
        .click_at(wid, LEGACY_MENU_TOOLS.0, LEGACY_MENU_TOOLS.1)
        .expect("click Tools menu");
    thread::sleep(Duration::from_millis(220));
    driver
        .click_at(
            wid,
            LEGACY_MENU_TOOLS_VERIFY_SELECTED.0,
            LEGACY_MENU_TOOLS_VERIFY_SELECTED.1,
        )
        .expect("click Verify Selected ROM");

    let verifies = wait_for_verify_log(&mock, Duration::from_secs(4));
    assert!(!verifies.is_empty(), "expected -verifyroms invocation");
    assert!(
        verifies[0].args.iter().any(|a| a == "alpha_game")
            && !verifies[0].args.iter().any(|a| a == "zeta_game"),
        "Verify Selected ROM must target ONLY selected alpha_game: {:?}",
        verifies[0].args
    );

    thread::sleep(Duration::from_millis(200));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));
}

/// P16 (F11 x F16): Packed icons.zip renders present icons while 95 missing ICOs quiesce repaints.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p16_icons_zip_plus_missing_icos_quiesces_redesign_repaints() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..100 {
        xml.push_str(&format!(
            "  <machine name=\"g{i:03}\" sourcefile=\"s.cpp\"><description>Game {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    let ico = FixtureFactory::minimal_ico_bytes([255, 210, 0, 255]);
    FixtureFactory::write_zip(
        &env.icons_dir().join("icons.zip"),
        &[
            ("g000.ico", &ico),
            ("g001.ico", &ico),
            ("g002.ico", &ico),
            ("g003.ico", &ico),
            ("g004.ico", &ico),
        ],
        CompressionMethod::Deflated,
    )
    .expect("write partial icons.zip");
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(false));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config without icons");

    let m_off = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn off");
    let w_off = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    let shot_off = driver
        .capture_window_rgba(w_off)
        .expect("capture icons off");
    wait_close_gracefully(&driver, w_off, m_off);

    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config with icons.zip");

    let m_on = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn on");
    let pid = m_on.pid();
    let w_on = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    // Wait past both initial icon batching and the 3.5s "Games loaded" toast progress animation.
    thread::sleep(Duration::from_millis(4200));
    let shot_on = driver.capture_window_rgba(w_on).expect("capture icons on");

    let t0 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t0");
    thread::sleep(Duration::from_millis(2000));
    let t1 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t1");
    wait_close_gracefully(&driver, w_on, m_on);

    let delta = t1.saturating_sub(t0);
    assert!(
        delta <= 25,
        "95 missing icons must not cause 60fps repaint spin ({delta} ticks)"
    );
    let diff = image_rect_diff_count(&shot_off, &shot_on, 240, 80, 160, 220, 15);
    assert!(
        diff > 10,
        "present icons in icons.zip must render in table icon column, diff={diff}"
    );
}

/// P17 (F12 x F17): Packed artwork ZIP archives render all 6 categories in Detail media rail.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p17_packed_snap_zip_and_multi_artwork_detail_rail() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(standalone_pacman_xml()),
        &[],
    );
    let archives = [
        (
            env.snap_dir().join("snap.zip"),
            "snap_path",
            [20, 220, 220, 255],
        ),
        (
            env.titles_dir().join("titles.zip"),
            "title_path",
            [235, 30, 30, 255],
        ),
        (
            env.flyers_dir().join("flyers.zip"),
            "flyer_path",
            [30, 235, 30, 255],
        ),
        (
            env.cabinets_dir().join("cabinets.zip"),
            "cabinet_path",
            [30, 30, 235, 255],
        ),
        (
            env.marquees_dir().join("marquees.zip"),
            "marquee_path",
            [235, 235, 30, 255],
        ),
        (
            env.pcbs_dir().join("pcbs.zip"),
            "pcb_path",
            [235, 30, 235, 255],
        ),
    ];
    for (zip_path, cfg_key, rgba) in archives {
        let png = FixtureFactory::solid_png_bytes(32, 32, rgba);
        FixtureFactory::write_zip(
            &zip_path,
            &[("pacman.png", &png)],
            CompressionMethod::Deflated,
        )
        .expect("write packed artwork zip");
        cfg.insert(
            cfg_key.into(),
            toml::Value::String(zip_path.parent().unwrap().display().to_string()),
        );
    }
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "Pac-Man");
    thread::sleep(Duration::from_millis(800));
    let shot_top = driver
        .capture_window_rgba(wid)
        .expect("capture Detail hero and snapshot");
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let scroll_x = geom.width as i32 - 2;
    driver
        .click_at(wid, scroll_x, geom.height as i32 / 2)
        .expect("hover/click detail scrollbar mid");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, scroll_x, geom.height as i32 / 2)
        .expect("scroll detail to media rail thumbnails");
    thread::sleep(Duration::from_millis(300));
    let shot_rail = driver
        .capture_window_rgba(wid)
        .expect("capture scrolled Detail media rail thumbnails");
    let rss_kb = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
    wait_close_gracefully(&driver, wid, managed);

    assert!(rss_kb < 700_000, "unexpectedly large VmRSS: {rss_kb} KiB");
    assert!(
        shot_top.enumerate_pixels().any(|(x, y, p)| {
            (24..700).contains(&x)
                && (120..310).contains(&y)
                && p[0] > 180
                && p[1] > 180
                && p[2] < 80
        }),
        "expected marquee yellow hero pixels"
    );
    assert!(
        image_has_pixel(&shot_top, |p| p[0] < 80 && p[1] > 170 && p[2] > 170),
        "expected snap cyan pixels"
    );
    assert!(
        shot_rail
            .enumerate_pixels()
            .any(|(x, y, p)| { x > 800 && y > 200 && p[0] < 80 && p[1] > 180 && p[2] < 80 }),
        "expected flyer green pixels in media rail"
    );
    assert!(
        image_has_pixel(&shot_rail, |p| p[0] < 80 && p[1] < 80 && p[2] > 180),
        "expected cabinet blue pixels"
    );
    assert!(
        image_has_pixel(&shot_rail, |p| p[0] > 180 && p[1] < 80 && p[2] > 180),
        "expected pcb magenta pixels"
    );
}

/// P18 (F12 x F13): Changing snap/history paths invalidates artwork and history caches cleanly.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p18_directory_change_clears_artwork_and_history_caches() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(standalone_pacman_xml()),
        &[],
    );
    let snap_v1 = env.root().join("snap_v1");
    let snap_v2 = env.root().join("snap_v2");
    fs::create_dir_all(&snap_v1).expect("mkdir snap_v1");
    fs::create_dir_all(&snap_v2).expect("mkdir snap_v2");
    fs::write(
        snap_v1.join("pacman.png"),
        FixtureFactory::solid_png_bytes(64, 64, [235, 20, 20, 255]),
    )
    .expect("write v1 snap");
    fs::write(
        snap_v2.join("pacman.png"),
        FixtureFactory::solid_png_bytes(64, 64, [20, 235, 20, 255]),
    )
    .expect("write v2 snap");

    let hist_v1 = env.dats_dir().join("history_v1.xml");
    let hist_v2 = env.dats_dir().join("history_v2.xml");
    fs::write(&hist_v1, "<?xml version=\"1.0\"?><history></history>").expect("write h1");
    fs::write(&hist_v2, FixtureFactory::sample_history_xml()).expect("write h2");

    cfg.insert(
        "snap_path".into(),
        toml::Value::String(snap_v1.display().to_string()),
    );
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_v1.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write v1 config");

    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn v1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w1, "Pac-Man");
    thread::sleep(Duration::from_millis(550));
    scroll_detail_to_history(&driver, w1);
    let shot_hist_v1 = driver.capture_window_rgba(w1).expect("capture v1 history");
    wait_close_gracefully(&driver, w1, m1);

    cfg.insert(
        "snap_path".into(),
        toml::Value::String(snap_v2.display().to_string()),
    );
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_v2.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write v2 config");

    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn v2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w2, "Pac-Man");
    thread::sleep(Duration::from_millis(700));
    let geom2 = driver.get_geometry(w2).expect("get_geometry");
    let shot_top_v2 = driver.capture_window_rgba(w2).expect("capture v2 top");
    scroll_detail_to_history(&driver, w2);
    thread::sleep(Duration::from_millis(150));
    let shot_hist_v2 = driver.capture_window_rgba(w2).expect("capture v2 history");
    wait_close_gracefully(&driver, w2, m2);

    assert!(
        shot_top_v2.enumerate_pixels().any(|(x, y, p)| {
            (24..700).contains(&x)
                && (120..310).contains(&y)
                && p[1] > 180
                && p[0] < 60
                && p[2] < 60
        }),
        "expected updated green hero snap pixel inside Detail hero bounds"
    );
    let hist_diff = image_rect_diff_count(
        &shot_hist_v1,
        &shot_hist_v2,
        24,
        280,
        750_u32.min(geom2.width.min(shot_hist_v2.width()).saturating_sub(48)),
        geom2.height.min(shot_hist_v2.height()).saturating_sub(300),
        15,
    );
    assert!(
        hist_diff > 30,
        "expected updated history card diff after history_path change, hist_diff={hist_diff}"
    );
}

/// P19 (F13 x F17): history.xml GeneralRef entities & mameinfo.dat $info matching render in Detail.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p19_history_xml_entities_and_mameinfo_dat_in_detail_reader() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="sf" sourcefile="sf.cpp"><description>Street Fighter</description><year>1987</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="sf2ce" sourcefile="sf2.cpp"><description>Street Fighter II CE</description><year>1992</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write baseline config");

    let m0 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn baseline");
    let w0 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let geom = driver.get_geometry(w0).expect("get_geometry");
    let scroll_x = geom.width as i32 - 2;
    let scroll_bottom_y = geom.height as i32 - 40;
    let mut base_shots = Vec::new();
    for (idx, game) in ["Pac-Man", "Street Fighter", "Street Fighter II CE"]
        .iter()
        .enumerate()
    {
        open_detail_via_search(&driver, w0, game);
        thread::sleep(Duration::from_millis(250));
        driver
            .click_at(w0, scroll_x, scroll_bottom_y)
            .expect("hover/click detail scrollbar bottom");
        thread::sleep(Duration::from_millis(120));
        driver
            .click_at(w0, scroll_x, scroll_bottom_y)
            .expect("click expanded detail scrollbar bottom");
        thread::sleep(Duration::from_millis(250));
        if idx >= 1 {
            // Switch to MAME Info tab inside HISTORY card for sf / sf2ce (mameinfo.dat entries).
            driver.click_at(w0, 165, 258).expect("click MAME Info tab");
            thread::sleep(Duration::from_millis(200));
        }
        base_shots.push(driver.capture_window_rgba(w0).expect("capture base detail"));
        driver.send_keys(w0, &["Escape"]).expect("back to library");
        thread::sleep(Duration::from_millis(150));
        driver.send_keys(w0, &["Escape"]).expect("clear search");
        thread::sleep(Duration::from_millis(180));
    }
    wait_close_gracefully(&driver, w0, m0);

    let hist_path = env.dats_dir().join("history.xml");
    let dat_path = env.dats_dir().join("mameinfo.dat");
    fs::write(&hist_path, FixtureFactory::sample_history_xml()).expect("write history.xml");
    fs::write(&dat_path, FixtureFactory::sample_mameinfo_dat()).expect("write mameinfo.dat");
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
    );
    cfg.insert(
        "mameinfo_dat_path".into(),
        toml::Value::String(dat_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write dat config");

    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn with dats");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    let geom = driver.get_geometry(w1).expect("get_geometry");
    let mut dat_shots = Vec::new();
    for (idx, game) in ["Pac-Man", "Street Fighter", "Street Fighter II CE"]
        .iter()
        .enumerate()
    {
        open_detail_via_search(&driver, w1, game);
        thread::sleep(Duration::from_millis(250));
        driver
            .click_at(w1, scroll_x, scroll_bottom_y)
            .expect("hover/click detail scrollbar bottom");
        thread::sleep(Duration::from_millis(120));
        driver
            .click_at(w1, scroll_x, scroll_bottom_y)
            .expect("click expanded detail scrollbar bottom");
        thread::sleep(Duration::from_millis(350));
        if idx >= 1 {
            driver.click_at(w1, 165, 258).expect("click MAME Info tab");
            thread::sleep(Duration::from_millis(200));
        }
        dat_shots.push(driver.capture_window_rgba(w1).expect("capture dat detail"));
        driver.send_keys(w1, &["Escape"]).expect("back to library");
        thread::sleep(Duration::from_millis(150));
        driver.send_keys(w1, &["Escape"]).expect("clear search");
        thread::sleep(Duration::from_millis(180));
    }
    let res = wait_close_gracefully(&driver, w1, m1);
    assert!(!res.stderr.contains("panicked at"));

    for (idx, game) in ["pacman", "sf", "sf2ce"].iter().enumerate() {
        let diff = image_rect_diff_count(
            &base_shots[idx],
            &dat_shots[idx],
            24,
            280,
            geom.width.min(dat_shots[idx].width()).saturating_sub(48),
            geom.height.min(dat_shots[idx].height()).saturating_sub(300),
            15,
        );
        assert!(diff > 30, "expected reader diff for {game}, diff={diff}");
    }
}

/// P20 (F14 x F17): Software list XML populates Redesign Detail Software Lists tab and launches item.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p20_software_list_xml_populates_detail_tab_and_launches() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("a2600", &[("tia.bin", b"A2600")])],
    );
    fs::write(
        env.hash_dir().join("a2600.xml"),
        FixtureFactory::sample_software_list_xml(),
    )
    .expect("write a2600.xml");
    FixtureFactory::write_dummy_rom_zip(
        &env.software_roms_dir().join("a2600"),
        "combat",
        &[("combat.bin", b"CART")],
    )
    .expect("write combat.zip");
    cfg.insert(
        "hash_path".into(),
        toml::Value::String(env.hash_dir().display().to_string()),
    );
    cfg.insert(
        "software_rom_paths".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.software_roms_dir().display().to_string(),
        )]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    open_detail_via_search(&driver, wid, "Atari 2600");
    let before_tab = driver
        .capture_window_rgba(wid)
        .expect("capture Detail overview");
    driver
        .click_at(
            wid,
            REDESIGN_DETAIL_SW_LIST_TAB.0,
            REDESIGN_DETAIL_SW_LIST_TAB.1,
        )
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(350));
    let after_tab = driver
        .capture_window_rgba(wid)
        .expect("capture Software Lists tab");
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let tab_diff = image_rect_diff_count(
        &before_tab,
        &after_tab,
        0,
        380,
        geom.width.min(after_tab.width()),
        geom.height.min(after_tab.height()).saturating_sub(380),
        15,
    );
    assert!(
        tab_diff > 30,
        "Software Lists tab must render entries, diff={tab_diff}"
    );

    driver
        .click_at(
            wid,
            REDESIGN_DETAIL_SW_LAUNCH_BTN.0,
            REDESIGN_DETAIL_SW_LAUNCH_BTN.1,
        )
        .expect("launch combat");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty());
    assert!(launches[0].args.iter().any(|a| a == "a2600"));
    assert!(launches[0].args.iter().any(|a| a == "combat"));
}

/// P21 (F3 x F18): MidnightBlack and LightClassic maintain proper contrast in LegacyClassic GameList.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p21_midnight_black_and_light_classic_in_legacy_game_list() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut medians = Vec::new();
    for theme in ["MidnightBlack", "LightClassic"] {
        let (env, _mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new(),
            &[("pacman", &[("pacman.6e", b"ROM")])],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        cfg.insert("theme".into(), toml::Value::String(theme.into()));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write theme config");

        let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait")
            .expect("wid");
        thread::sleep(Duration::from_millis(700));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        let central = image_median_rgb_in_rect(
            &shot,
            shot.width() / 3,
            shot.height() / 4,
            shot.width() / 3,
            shot.height() / 2,
        );
        wait_close_gracefully(&driver, wid, managed);

        if theme == "MidnightBlack" {
            assert!(image_has_pixel(&shot, |p| pixel_luma(p) < 40));
            assert!(image_has_pixel(&shot, |p| pixel_luma(p) > 180));
        } else {
            assert!(image_median_luma(&shot) > 180);
            assert!(image_has_pixel(&shot, |p| pixel_luma(p) < 90));
        }
        medians.push(central);
    }

    let dark_sum = u16::from(medians[0][0]) + u16::from(medians[0][1]) + u16::from(medians[0][2]);
    let light_sum = u16::from(medians[1][0]) + u16::from(medians[1][1]) + u16::from(medians[1][2]);
    assert!(
        light_sum > dark_sum + 250,
        "LightClassic central list must be brighter than MidnightBlack: dark={:?} light={:?}",
        medians[0],
        medians[1]
    );
}

/// P22 (F15 x F2): PreferencesDialog Cancel discards edits while OK writes config.toml atomically.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p22_preferences_dialog_cancel_vs_ok_atomic_config() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    set_table_bool(&mut cfg, "preferences", "search_new_games", true);
    cfg.insert("theme".into(), toml::Value::String("DarkBlue".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    // 1. Open Preferences, toggle checkbox, click Cancel -> dialog closes & config untouched.
    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));
    let before = driver
        .capture_window_rgba(w1)
        .expect("capture before dialog");
    let geom1 = driver.get_geometry(w1).expect("get_geometry 1");
    driver
        .click_at(w1, LEGACY_MENU_OPTIONS.0, LEGACY_MENU_OPTIONS.1)
        .expect("click Options");
    thread::sleep(Duration::from_millis(220));
    driver
        .click_at(
            w1,
            LEGACY_MENU_OPTIONS_PREFERENCES.0,
            LEGACY_MENU_OPTIONS_PREFERENCES.1,
        )
        .expect("click Preferences");
    thread::sleep(Duration::from_millis(350));
    let open_shot1 = driver.capture_window_rgba(w1).expect("capture dialog open");
    let open_diff1 = image_rect_diff_count(
        &before,
        &open_shot1,
        100,
        80,
        geom1.width.saturating_sub(200),
        geom1.height.saturating_sub(160),
        15,
    );
    assert!(
        open_diff1 > 500,
        "Preferences dialog must open, diff={open_diff1}"
    );
    driver
        .click_at(
            w1,
            LEGACY_PREFS_SEARCH_NEW_GAMES_CB.0,
            LEGACY_PREFS_SEARCH_NEW_GAMES_CB.1,
        )
        .expect("toggle checkbox");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(w1, LEGACY_PREFS_CANCEL_BTN.0, LEGACY_PREFS_CANCEL_BTN.1)
        .expect("click Cancel");
    thread::sleep(Duration::from_millis(250));
    let after_cancel_shot = driver
        .capture_window_rgba(w1)
        .expect("capture after Cancel");
    let cancel_diff = image_rect_diff_count(
        &before,
        &after_cancel_shot,
        100,
        80,
        geom1.width.saturating_sub(200),
        geom1.height.saturating_sub(160),
        15,
    );
    assert!(
        cancel_diff < 500,
        "Preferences dialog must close on Cancel, diff={cancel_diff}"
    );
    wait_close_gracefully(&driver, w1, m1);

    let after_cancel = env.parse_config_toml().expect("parse config after Cancel");
    assert_eq!(
        after_cancel.get("theme").and_then(|v| v.as_str()),
        Some("DarkBlue")
    );
    assert_eq!(
        after_cancel
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("search_new_games"))
            .and_then(|v| v.as_bool()),
        Some(true)
    );

    // 2. Open Preferences, toggle checkbox, click OK -> dialog closes & persisted atomically.
    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));
    let before2 = driver
        .capture_window_rgba(w2)
        .expect("capture before dialog 2");
    let geom2 = driver.get_geometry(w2).expect("get_geometry 2");
    driver
        .click_at(w2, LEGACY_MENU_OPTIONS.0, LEGACY_MENU_OPTIONS.1)
        .expect("click Options");
    thread::sleep(Duration::from_millis(220));
    driver
        .click_at(
            w2,
            LEGACY_MENU_OPTIONS_PREFERENCES.0,
            LEGACY_MENU_OPTIONS_PREFERENCES.1,
        )
        .expect("click Preferences");
    thread::sleep(Duration::from_millis(350));
    let open_shot2 = driver
        .capture_window_rgba(w2)
        .expect("capture dialog 2 open");
    let open_diff2 = image_rect_diff_count(
        &before2,
        &open_shot2,
        100,
        80,
        geom2.width.saturating_sub(200),
        geom2.height.saturating_sub(160),
        15,
    );
    assert!(
        open_diff2 > 500,
        "Preferences dialog must open on second launch, diff={open_diff2}"
    );
    driver
        .click_at(
            w2,
            LEGACY_PREFS_SEARCH_NEW_GAMES_CB.0,
            LEGACY_PREFS_SEARCH_NEW_GAMES_CB.1,
        )
        .expect("toggle checkbox");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(w2, LEGACY_PREFS_OK_BTN.0, LEGACY_PREFS_OK_BTN.1)
        .expect("click OK");
    thread::sleep(Duration::from_millis(250));
    let after_ok_shot = driver.capture_window_rgba(w2).expect("capture after OK");
    let ok_close_diff = image_rect_diff_count(
        &open_shot2,
        &after_ok_shot,
        100,
        80,
        geom2.width.saturating_sub(200),
        geom2.height.saturating_sub(160),
        15,
    );
    assert!(
        ok_close_diff > 5000,
        "Preferences dialog must close on OK, diff_vs_open={ok_close_diff}"
    );
    wait_close_gracefully(&driver, w2, m2);

    let after_ok = env.parse_config_toml().expect("parse config after OK");
    assert_eq!(
        after_ok
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("search_new_games"))
            .and_then(|v| v.as_bool()),
        Some(false)
    );
    assert!(!env.mameuix_config_dir().join("config.toml.tmp").exists());
}

/// P23 (F15 x F5): Switching MAME executable revalidates cleanly without -version spam and rebuilds games cache.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p23_mame_finder_switch_revalidates_and_invalidates_games_cache() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml0 = "<?xml version=\"1.0\"?><mame build=\"0.289 (m0)\"><machine name=\"puckman\" sourcefile=\"p.cpp\"><description>Puck Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status=\"good\"/></machine></mame>";
    let xml1 = "<?xml version=\"1.0\"?><mame build=\"0.289 (m1)\"><machine name=\"galaga\" sourcefile=\"g.cpp\"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status=\"good\"/></machine></mame>";

    let (env, mock0, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml0), &[]);
    let local_bin = env.home_dir().join(".local").join("bin");
    let mock1 = MockMameBuilder::new()
        .with_name("mame")
        .with_version("0.289 (m1)")
        .with_listxml(xml1)
        .build_in(&local_bin)
        .expect("build mame1 in ~/.local/bin");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write initial config with mame0");

    // 1. Warm cache for mame0 (puckman).
    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    assert!(wait_for_games_cache(&env, Duration::from_secs(6)));

    // Open Options -> Find MAME Executables without clicking native rfd file dialog.
    driver
        .click_at(w1, LEGACY_MENU_OPTIONS.0, LEGACY_MENU_OPTIONS.1)
        .expect("click Options");
    thread::sleep(Duration::from_millis(220));
    driver
        .click_at(
            w1,
            LEGACY_MENU_OPTIONS_FIND_MAME.0,
            LEGACY_MENU_OPTIONS_FIND_MAME.1,
        )
        .expect("click Find MAME Executables");
    thread::sleep(Duration::from_millis(600));
    driver
        .click_at(
            w1,
            LEGACY_MAME_FINDER_CLOSE_X.0,
            LEGACY_MAME_FINDER_CLOSE_X.1,
        )
        .expect("close MameFinderDialog via X");
    thread::sleep(Duration::from_millis(200));
    wait_close_gracefully(&driver, w1, m1);

    let m0_listxml = mock0
        .read_structured_invocations()
        .expect("read m0 log")
        .into_iter()
        .filter(|i| i.args.iter().any(|a| a == "-listxml"))
        .count();
    assert_eq!(m0_listxml, 1, "expected 1 -listxml on mame0");

    // 2. Switch selected MAME to mame1 (~/.local/bin/mame) and verify cache invalidates & rebuilds via mame1 -listxml.
    let m1_ver_calls = mock1
        .read_structured_invocations()
        .expect("read m1 log")
        .into_iter()
        .filter(|i| i.args.iter().any(|a| a == "-version"))
        .count();
    assert!(
        m1_ver_calls <= 2,
        "MameFinder must not spam -version ({m1_ver_calls} calls)"
    );
    mock1.clear_log().expect("clear m1 log");

    add_mame_executable(&mut cfg, "Local Bin MAME", mock1.path(), "0.289 (m1)");
    cfg.insert("selected_mame_index".into(), toml::Value::Integer(1));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write switched config");

    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    let rebuilt =
        FixtureFactory::wait_until(Duration::from_secs(6), Duration::from_millis(50), || {
            mock1
                .read_structured_invocations()
                .map(|invs| invs.iter().any(|i| i.args.iter().any(|a| a == "-listxml")))
                .unwrap_or(false)
        });
    wait_close_gracefully(&driver, w2, m2);
    assert!(
        rebuilt,
        "switching selected MAME binary must invalidate disk cache and re-run -listxml on mame1"
    );
}

/// P24 (F9 x F16): O(1) GameIndex drives 5,000-game Redesign navigation and clone expansion under 8s.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p24_o1_clone_index_drives_5000_game_redesign_sidebar_and_expand() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for p in 0..1000 {
        xml.push_str(&format!(
            "  <machine name=\"p{p:04}\" sourcefile=\"s/p.cpp\"><description>Parent {p:04}</description><year>1985</year><manufacturer>Maker</manufacturer><driver status=\"good\"/></machine>\n"
        ));
        for c in 0..4 {
            xml.push_str(&format!(
                "  <machine name=\"p{p:04}_c{c}\" cloneof=\"p{p:04}\" romof=\"p{p:04}\" sourcefile=\"s/p.cpp\"><description>Clone {p:04}-{c}</description><year>1985</year><manufacturer>Maker</manufacturer><driver status=\"good\"/></machine>\n"
            ));
        }
    }
    xml.push_str("</mame>\n");

    let (env, _mock, cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let warm = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("warm boot");
    let wwid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(12))
        .expect("wait")
        .expect("wid");
    assert!(wait_for_games_cache(&env, Duration::from_secs(10)));
    wait_close_gracefully(&driver, wwid, warm);

    let start = Instant::now();
    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("measured boot");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(450));
    driver
        .send_keys(
            wid,
            &[
                "Down", "Down", "Down", "Down", "Down", "Down", "Down", "Down", "Down", "Down",
                "Space", "Escape",
            ],
        )
        .expect("navigate 10 rows and expand/close");
    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    wait_close_gracefully(&driver, wid, managed);
    let elapsed = start.elapsed();

    assert_eq!(zombies, 0);
    assert!(
        elapsed < Duration::from_secs(8),
        "5,000-game warm Redesign run took too long: {elapsed:?}"
    );
}

/// P25 (F4 x F15): GameProperties PartialEq in AdvancedMameSettingsDialog preserves clean Cancel and persists edits.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p25_game_properties_partial_eq_in_advanced_mame_settings() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write baseline config");

    // 1. Open Advanced MAME Settings and close without changes -> config unchanged.
    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));
    let before = driver
        .capture_window_rgba(w1)
        .expect("capture before dialog");
    driver
        .click_at(w1, LEGACY_MENU_OPTIONS.0, LEGACY_MENU_OPTIONS.1)
        .expect("click Options");
    thread::sleep(Duration::from_millis(220));
    driver
        .click_at(
            w1,
            LEGACY_MENU_OPTIONS_ADV_MAME.0,
            LEGACY_MENU_OPTIONS_ADV_MAME.1,
        )
        .expect("hover Advanced MAME Settings");
    thread::sleep(Duration::from_millis(220));
    driver
        .click_at(
            w1,
            LEGACY_MENU_OPTIONS_ADV_MAME_OPEN.0,
            LEGACY_MENU_OPTIONS_ADV_MAME_OPEN.1,
        )
        .expect("open Advanced MAME Settings");
    thread::sleep(Duration::from_millis(350));
    let open_shot = driver.capture_window_rgba(w1).expect("capture dialog open");
    let geom = driver.get_geometry(w1).expect("get_geometry");
    let open_diff = image_rect_diff_count(
        &before,
        &open_shot,
        100,
        80,
        geom.width.saturating_sub(200),
        geom.height.saturating_sub(160),
        15,
    );
    assert!(
        open_diff > 500,
        "Advanced MAME Settings dialog must open, diff={open_diff}"
    );
    driver
        .click_at(
            w1,
            LEGACY_ADV_SETTINGS_CANCEL_BTN.0,
            LEGACY_ADV_SETTINGS_CANCEL_BTN.1,
        )
        .expect("cancel AdvancedMameSettingsDialog via Cancel button");
    thread::sleep(Duration::from_millis(200));
    let after_cancel_shot = driver
        .capture_window_rgba(w1)
        .expect("capture after Cancel");
    let cancel_diff = image_rect_diff_count(
        &before,
        &after_cancel_shot,
        100,
        80,
        geom.width.saturating_sub(200),
        geom.height.saturating_sub(160),
        15,
    );
    assert!(
        cancel_diff < 500,
        "Advanced MAME Settings dialog must close on Cancel, diff={cancel_diff}"
    );
    wait_close_gracefully(&driver, w1, m1);

    let after_cancel = env.parse_config_toml().expect("parse config after Cancel");
    assert!(
        after_cancel
            .get("default_game_properties")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("miscellaneous"))
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("custom_args"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
    );

    // 2. Persist default_game_properties audio_latency & custom_args -> verify emitted on launch.
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "sound", "audio_latency"],
        toml::Value::Float(2.0),
    );
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "miscellaneous", "custom_args"],
        toml::Value::String("-nosleep -cheat".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write edited config");

    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, w2, Duration::from_millis(450));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);

    assert_eq!(launches.len(), 1);
    let args = &launches[0].args;
    assert!(args.iter().any(|a| a == "-audio_latency"));
    assert!(args.iter().any(|a| a == "-cheat"));
}

/// P26 (F16 x F17): Redesign keyboard navigation opens Detail with Space, returns via Esc preserving selection, and launches via Enter.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p26_redesign_keyboard_nav_through_detail_and_back_preserves_selection() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha" sourcefile="a.cpp"><description>Alpha First</description><year>1980</year><manufacturer>A</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="zebra" sourcefile="z.cpp"><description>Zebra Last</description><year>1982</year><manufacturer>Z</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("alpha", &[("a.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
            ("zebra", &[("z.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));

    focus_and_replace_search(&driver, wid, "Pac-Man");
    unfocus_search_via_neutral_topbar(&driver, wid);
    driver
        .send_keys(wid, &["Down", "Space"])
        .expect("open Detail via Space");
    thread::sleep(Duration::from_millis(350));
    let detail_shot = driver.capture_window_rgba(wid).expect("capture Detail");
    assert!(image_is_non_uniform(&detail_shot));

    driver
        .send_keys(wid, &["Escape"])
        .expect("Esc back to Library preserving selection");
    thread::sleep(Duration::from_millis(250));
    driver
        .send_keys(wid, &["Return"])
        .expect("launch preserved selection with Enter");

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|i| i.args.iter().any(|a| a == "pacman")),
        "expected pacman to launch after Esc->Return: {launches:?}"
    );
    assert!(!launches.iter().any(|i| i.args.iter().any(|a| a == "alpha")));
}

/// P27 (F9 x F18): LegacyClassic filtering matches identically across Table and List view modes.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p27_legacy_sidebar_and_filters_match_across_table_and_list_views() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="cap_nofav" sourcefile="a.cpp"><description>Alpha Capcom NoFav</description><year>1990</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="cap_fav" sourcefile="b.cpp"><description>Capcom Favorite</description><year>1991</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="nam_fav" sourcefile="c.cpp"><description>Namco Favorite</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    for view_mode in ["Table", "List"] {
        let (env, mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new().with_listxml(xml),
            &[
                ("cap_nofav", &[("a.bin", b"1")]),
                ("cap_fav", &[("b.bin", b"1")]),
                ("nam_fav", &[("c.bin", b"1")]),
            ],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        cfg.insert("view_mode".into(), toml::Value::String(view_mode.into()));
        cfg.insert(
            "favorite_games".into(),
            toml::Value::Array(vec![
                toml::Value::String("cap_fav".into()),
                toml::Value::String("nam_fav".into()),
            ]),
        );
        set_table_str(&mut cfg, "filter_settings", "search_mode", "Manufacturer");
        set_table_str(&mut cfg, "filter_settings", "search_text", "Capcom");
        set_nested_value(
            &mut cfg,
            &["filter_settings", "other_filters", "show_favorites"],
            toml::Value::Boolean(true),
        );
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait")
            .expect("wid");
        thread::sleep(Duration::from_millis(750));
        let shot = driver.capture_window_rgba(wid).expect("capture view");
        assert!(image_is_non_uniform(&shot));
        launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(450));
        let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
        wait_close_gracefully(&driver, wid, managed);

        assert!(
            launches
                .iter()
                .any(|i| i.args.iter().any(|a| a == "cap_fav")),
            "view_mode={view_mode} must match and launch cap_fav: {launches:?}"
        );
        assert!(
            !launches
                .iter()
                .any(|i| i.args.iter().any(|a| a == "cap_nofav" || a == "nam_fav")),
            "view_mode={view_mode} leaked excluded game: {launches:?}"
        );
    }
}

/// P28 (F10 x F8): Real /usr/bin/mame -verifyroms across joined rom_paths + extra_rom_dirs.
#[test]
fn t3_p28_real_mame_verifyroms_across_rompath_and_extra_rom_dirs() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");

    FixtureFactory::write_dummy_rom_zip(env.roms_dir(), "pacman", &[("pacman.6e", b"CORRUPT")])
        .expect("write corrupt pacman.zip");
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("kinst"), "kinst")
        .expect("write dummy kinst.chd");

    let joined_rompath = std::env::join_paths([env.roms_dir(), env.extra_roms_dir()])
        .expect("join roms_dir and extra_roms_dir");

    // 1. Corrupt pacman.zip -> exit 2, lowercase output reports missing/incorrect, never "is good".
    let pac = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(&joined_rompath)
        .args(["-verifyroms", "pacman"])
        .output()
        .expect("run real mame -verifyroms pacman");
    assert_eq!(pac.status.code(), Some(2), "corrupt pacman must exit 2");
    let pac_text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&pac.stdout),
        String::from_utf8_lossy(&pac.stderr)
    )
    .to_lowercase();
    assert!(
        pac_text.contains("not found") || pac_text.contains("incorrect"),
        "expected not found/incorrect for corrupt pacman: {pac_text}"
    );
    assert!(!pac_text.contains("is good"));

    // 2. Absent known ROM (galaga) -> exit 2, lowercase "not found".
    let galaga = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(&joined_rompath)
        .args(["-verifyroms", "galaga"])
        .output()
        .expect("run real mame -verifyroms galaga");
    assert_eq!(galaga.status.code(), Some(2), "absent galaga must exit 2");
    let galaga_text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&galaga.stdout),
        String::from_utf8_lossy(&galaga.stderr)
    )
    .to_lowercase();
    assert!(
        galaga_text.contains("not found"),
        "expected lowercase 'not found' for absent galaga: {galaga_text}"
    );

    // 3. Unknown system missing_xyz -> non-zero exit (5), no false-positive pass.
    let unknown = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(&joined_rompath)
        .args(["-verifyroms", "missing_xyz"])
        .output()
        .expect("run real mame -verifyroms missing_xyz");
    assert!(!unknown.status.success());
    let unknown_text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&unknown.stdout),
        String::from_utf8_lossy(&unknown.stderr)
    )
    .to_lowercase();
    assert!(
        unknown_text.contains("no matching systems") || unknown_text.contains("not found"),
        "unexpected missing_xyz output: {unknown_text}"
    );
    assert!(!unknown_text.contains("is good"));

    // 4. kinst with only dummy CHD in extra_roms_dir and missing ROM zip -> exit 2, never "is good".
    let kinst = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(&joined_rompath)
        .args(["-verifyroms", "kinst"])
        .output()
        .expect("run real mame -verifyroms kinst");
    assert_eq!(kinst.status.code(), Some(2), "incomplete kinst must exit 2");
    let kinst_text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&kinst.stdout),
        String::from_utf8_lossy(&kinst.stderr)
    )
    .to_lowercase();
    assert!(
        kinst_text.contains("not found") || kinst_text.contains("incorrect"),
        "expected not found/incorrect for incomplete kinst: {kinst_text}"
    );
    assert!(!kinst_text.contains("is good"));
}

/// P29 (F5 x F17): Extended -listxml CPU/Audio/Display metadata renders in both Redesign Detail and Legacy ROM Info.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p29_extended_listxml_metadata_renders_in_detail_and_rom_info() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml_empty = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let xml_rich = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <chip type="cpu" tag="subcpu" name="Motorola 68000" clock="10000000"/>
    <chip type="audio" tag="ym" name="YM2151"/>
    <chip type="audio" tag="oki" name="OKIM6295"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good"/>
  </machine>
</mame>"#;

    // Redesign Detail comparison.
    let mut detail_shots = Vec::new();
    for xml in [xml_empty, xml_rich] {
        let (env, _mock, cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");
        let m = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait")
            .expect("wid");
        thread::sleep(Duration::from_millis(700));
        open_detail_via_search(&driver, wid, "Pac-Man");
        thread::sleep(Duration::from_millis(250));
        driver
            .click_at(
                wid,
                REDESIGN_DETAIL_HARDWARE_TAB.0,
                REDESIGN_DETAIL_HARDWARE_TAB.1,
            )
            .expect("click Hardware tab");
        thread::sleep(Duration::from_millis(350));
        detail_shots.push(driver.capture_window_rgba(wid).expect("capture detail"));
        wait_close_gracefully(&driver, wid, m);
    }
    let detail_diff = image_rect_diff_count(
        &detail_shots[0],
        &detail_shots[1],
        0,
        380,
        detail_shots[1].width(),
        detail_shots[1].height().saturating_sub(380),
        15,
    );
    assert!(
        detail_diff > 30,
        "Redesign Detail must render distinct extended metadata, diff={detail_diff}"
    );

    // LegacyClassic Game -> ROM Info comparison.
    let mut rominfo_shots = Vec::new();
    for xml in [xml_empty, xml_rich] {
        let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        // The "Games loaded" pop-up would push the dialog down while it shows.
        set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write legacy config");
        let m = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn legacy");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait")
            .expect("wid");
        thread::sleep(Duration::from_millis(700));
        driver.send_keys(wid, &["Up"]).expect("select pacman");
        thread::sleep(Duration::from_millis(120));
        driver
            .click_at(wid, LEGACY_MENU_GAME.0, LEGACY_MENU_GAME.1)
            .expect("click Game menu");
        thread::sleep(Duration::from_millis(200));
        driver
            .click_at(
                wid,
                LEGACY_MENU_GAME_ROM_INFO.0,
                LEGACY_MENU_GAME_ROM_INFO.1,
            )
            .expect("click ROM Info");
        thread::sleep(Duration::from_millis(350));
        rominfo_shots.push(driver.capture_window_rgba(wid).expect("capture ROM Info"));
        driver
            .click_at(wid, LEGACY_ROM_INFO_CLOSE_X.0, LEGACY_ROM_INFO_CLOSE_X.1)
            .expect("close RomInfoDialog via X");
        thread::sleep(Duration::from_millis(150));
        wait_close_gracefully(&driver, wid, m);
    }
    let rominfo_diff =
        image_rect_diff_count(&rominfo_shots[0], &rominfo_shots[1], 250, 140, 700, 500, 15);
    assert!(
        rominfo_diff > 30,
        "Legacy ROM Info dialog must render distinct extended metadata, diff={rominfo_diff}"
    );
}

/// P30 (F2 x F10): rom_paths + software_rom_paths + extra_rom_dirs are all joined into -rompath for -verifyroms.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p30_rom_paths_and_extra_rom_dirs_joined_in_verifyroms() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    cfg.insert(
        "rom_paths".into(),
        toml::Value::Array(vec![
            toml::Value::String(env.roms_dir().display().to_string()),
            toml::Value::String(env.software_roms_dir().display().to_string()),
        ]),
    );
    cfg.insert(
        "extra_rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.extra_roms_dir().display().to_string(),
        )]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver
        .click_at(wid, TOPBAR_VERIFICATION_TAB.0, TOPBAR_VERIFICATION_TAB.1)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    let start_x = right_aligned_x(&driver, wid, REDESIGN_VERIFY_START_OFFSET_RIGHT);
    driver
        .click_at(wid, start_x, REDESIGN_VERIFY_START_Y)
        .expect("click Start");

    let verifies = wait_for_verify_log(&mock, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!verifies.is_empty());
    let args = &verifies[0].args;
    let rp_idx = args
        .iter()
        .position(|a| a == "-rompath")
        .expect("-rompath arg");
    let rp_val = &args[rp_idx + 1];
    assert!(rp_val.contains(&env.roms_dir().display().to_string()));
    assert!(rp_val.contains(&env.extra_roms_dir().display().to_string()));
    assert!(rp_val.contains(&env.software_roms_dir().display().to_string()));
}

/// P31 (F11 x F12): Packed icons.zip (250 ICOs) + snap.zip (250 PNGs) stay within LRU memory bounds.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p31_packed_icons_and_snap_zip_stay_within_lru_memory_bounds() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..250 {
        xml.push_str(&format!(
            "  <machine name=\"p{i:03}\" sourcefile=\"s.cpp\"><description>Packed {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    let ico = FixtureFactory::minimal_ico_bytes([40, 200, 255, 255]);
    let png = FixtureFactory::solid_png_bytes(64, 64, [200, 80, 120, 255]);
    let ico_entries: Vec<(String, Vec<u8>)> = (0..250)
        .map(|i| (format!("p{i:03}.ico"), ico.clone()))
        .collect();
    let png_entries: Vec<(String, Vec<u8>)> = (0..250)
        .map(|i| (format!("p{i:03}.png"), png.clone()))
        .collect();
    let ico_refs: Vec<(&str, &[u8])> = ico_entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let png_refs: Vec<(&str, &[u8])> = png_entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();

    FixtureFactory::write_zip(
        &env.icons_dir().join("icons.zip"),
        &ico_refs,
        CompressionMethod::Stored,
    )
    .expect("write icons.zip");
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &png_refs,
        CompressionMethod::Stored,
    )
    .expect("write snap.zip");

    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    cfg.insert("max_cached_icons".into(), toml::Value::Integer(32));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    for _ in 0..12 {
        driver.send_keys(wid, &["Page_Down"]).expect("scroll");
        thread::sleep(Duration::from_millis(80));
    }
    for _ in 0..10 {
        driver
            .send_keys(wid, &["Space", "Escape", "Down"])
            .expect("open/close Detail");
        thread::sleep(Duration::from_millis(70));
    }
    let rss_kb = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert_eq!(zombies, 0);
    assert!(!res.stderr.contains("panicked at"));
    assert!(
        rss_kb < 700_000,
        "RSS exceeded LRU memory bound during packed icon+snap scroll: {rss_kb} KiB"
    );
}

/// P32 (F15 x F7): Rapid failed launches emit multiple RIGHT_TOP toasts stacking top-down cleanly.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p32_rapid_toasts_stack_top_down_from_right_top() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(standalone_pacman_xml())
            .with_launch_behavior(2, "Error: toast1\n", 20),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", true);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write toast config");

    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn toasts");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    // Filter "Pac-Man" and select Row 0 before capturing `before`, then let any startup toast expire.
    focus_and_replace_search(&driver, w1, "Pac-Man");
    unfocus_search_via_neutral_topbar(&driver, w1);
    driver
        .send_keys(w1, &["Down"])
        .expect("select pacman Row 0");
    thread::sleep(Duration::from_millis(4000));
    let before = driver
        .capture_window_rgba(w1)
        .expect("capture filtered pre-toast frame");

    // Trigger two rapid failing launches without altering filter/selection.
    driver
        .send_keys(w1, &["Return"])
        .expect("first rapid launch");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(w1, &["Return"])
        .expect("second rapid launch");
    thread::sleep(Duration::from_millis(350));
    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(2));
    assert_eq!(launches.len(), 2, "expected 2 failed launch invocations");
    let geom = driver.get_geometry(w1).expect("get_geometry");
    let after = driver
        .capture_window_rgba(w1)
        .expect("capture stacked toasts");
    wait_close_gracefully(&driver, w1, m1);

    let toast_x = geom.width.saturating_sub(380);
    let toast_w = 380.min(geom.width);
    let top_right_diff = image_rect_diff_count(
        &before,
        &after,
        toast_x,
        12,
        toast_w,
        68.min(geom.height.saturating_sub(12)),
        15,
    );
    let stack_band_diff = image_rect_diff_count(
        &before,
        &after,
        toast_x,
        80,
        toast_w,
        160.min(geom.height.saturating_sub(80)),
        15,
    );
    assert!(
        top_right_diff > 30,
        "expected RIGHT_TOP toast diff (y=12..80), got {top_right_diff}"
    );
    assert!(
        stack_band_diff > 20,
        "expected stacked vertical toast band diff (y=80..240), got {stack_band_diff}"
    );
}

/// P33 (F6 x F16): Redesign Manufacturer + Category + Decade + Search intersect accurately.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p33_redesign_manufacturer_category_decade_search_intersection() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pac_80" sourcefile="a.cpp"><description>Pac 80</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="gal_81" sourcefile="b.cpp"><description>Galaga 81</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="dk_81" sourcefile="c.cpp"><description>Donkey Kong 81</description><year>1981</year><manufacturer>Nintendo</manufacturer><driver status="good"/></machine>
  <machine name="pac_90" sourcefile="d.cpp"><description>Pac 90</description><year>1990</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("pac_80", &[("a.bin", b"1")]),
            ("gal_81", &[("b.bin", b"1")]),
            ("dk_81", &[("c.bin", b"1")]),
            ("pac_90", &[("d.bin", b"1")]),
        ],
    );
    let catver = env.dats_dir().join("catver.ini");
    fs::write(
        &catver,
        "[Category]\npac_80=Maze / Collect\ngal_81=Shooter / Gallery\ndk_81=Platform / Run Jump\npac_90=Maze / Collect\n",
    )
    .expect("write catver.ini");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver.display().to_string()),
    );
    set_nested_value(
        &mut cfg,
        &["filter_settings", "selected_manufacturers"],
        toml::Value::Array(vec![toml::Value::String("Namco".into())]),
    );
    set_table_str(
        &mut cfg,
        "filter_settings",
        "catver_category",
        "Maze / Collect",
    );
    set_table_str(&mut cfg, "filter_settings", "year_from", "1980");
    set_table_str(&mut cfg, "filter_settings", "year_to", "1989");
    set_table_str(&mut cfg, "filter_settings", "search_text", "pac");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    driver
        .click_at(wid, REDESIGN_ROW0_TITLE.0, REDESIGN_ROW0_TITLE.1)
        .expect("open filtered Row 0 Detail");
    thread::sleep(Duration::from_millis(350));
    let play_x = right_aligned_x(&driver, wid, REDESIGN_DETAIL_PLAY_OFFSET_RIGHT);
    driver
        .click_at(wid, play_x, REDESIGN_DETAIL_PLAY_Y)
        .expect("click Detail PLAY");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(launches.len(), 1);
    assert!(launches[0].args.iter().any(|a| a == "pac_80"));
}

/// P34 (F2 x F17): Per-game Properties BGFX override persists to config.toml and reloads isolated from sibling games.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p34_redesign_properties_editor_saves_bgfx_and_reloads() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="galaga" sourcefile="g.cpp"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("pacman", &[("p.bin", b"1")]),
            ("galaga", &[("g.bin", b"1")]),
        ],
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "video_mode"],
        toml::Value::String("BGFX".into()),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "advanced",
            "bgfx_settings",
            "screen_chains",
        ],
        toml::Value::String("crt-geom".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    // 1. Open Detail on pacman and close cleanly -> verify [game_properties.pacman] persists across save.
    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    open_detail_via_search(&driver, w1, "Pac-Man");
    wait_close_gracefully(&driver, w1, m1);

    let saved = env.parse_config_toml().expect("parse config");
    let pac_props = saved
        .get("game_properties")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .expect("saved game_properties.pacman");
    assert_eq!(
        pac_props
            .get("display")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("video_mode"))
            .and_then(|v| v.as_str()),
        Some("BGFX")
    );
    assert_eq!(
        pac_props
            .get("advanced")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("bgfx_settings"))
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("screen_chains"))
            .and_then(|v| v.as_str()),
        Some("crt-geom")
    );

    // 2. Restart cleanly, launch both pacman and galaga -> BGFX override must apply ONLY to pacman.
    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    launch_via_search_and_enter(&driver, w2, "Pac-Man", Duration::from_millis(450));
    driver.send_keys(w2, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, w2, "Galaga", Duration::from_millis(450));
    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);

    assert_eq!(launches.len(), 2);
    let pac_args = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "pacman"))
        .expect("pacman launch")
        .args
        .join(" ");
    let gal_args = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "galaga"))
        .expect("galaga launch")
        .args
        .join(" ");
    assert!(pac_args.contains("-video bgfx"));
    assert!(pac_args.contains("-bgfx_screen_chains crt-geom"));
    assert!(!gal_args.contains("crt-geom"));
}

/// P35 (F13 x F18): LegacyDock History tab indexes 5MB history.xml asynchronously without UI freeze.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p35_legacy_dock_history_tab_updates_async_without_blocking() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="galaga" sourcefile="g.cpp"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
    let hist_path = env.dats_dir().join("history.xml");
    let mut hist_xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<history>\n");
    let pad = "H".repeat(1600);
    for i in 0..3200 {
        hist_xml.push_str(&format!(
            "<entry><systems><system name=\"pad{i}\"/></systems><text>{pad}</text></entry>\n"
        ));
    }
    hist_xml.push_str(
        "<entry><systems><system name=\"pacman\"/></systems><text>Pac-Man LegacyDock History</text></entry>\n</history>\n",
    );
    fs::write(&hist_path, hist_xml).expect("write 5MB history.xml");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    let geom = driver.get_geometry(wid).expect("get_geometry");
    // Click right-hand History dock tab (avoiding top toolbar y=0..63 and tab close `×` at x=1033..1044).
    let history_tab_x = (geom.width as i32 * 83) / 100;
    driver
        .click_at(wid, history_tab_x, 88)
        .expect("click History dock tab");
    thread::sleep(Duration::from_millis(250));

    // Select Row 0 (galaga), then Down to Row 1 (pacman, which has history) so async indexing starts.
    driver.send_keys(wid, &["Up"]).expect("select galaga");
    thread::sleep(Duration::from_millis(150));
    driver.send_keys(wid, &["Down"]).expect("select pacman");
    assert!(
        driver.get_geometry(wid).is_ok(),
        "LegacyDock UI must remain responsive immediately while history.xml indexes"
    );

    // Poll 500ms CPU windows up to 6s until background history.xml indexing settles (<= 25 ticks).
    let settle_deadline = Instant::now() + Duration::from_secs(6);
    let mut settled = false;
    while Instant::now() < settle_deadline {
        let t0 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t0");
        thread::sleep(Duration::from_millis(500));
        let t1 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t1");
        if t1.saturating_sub(t0) <= 25 {
            settled = true;
            break;
        }
    }

    // Capture pacman once indexed history text is rendered, then switch Up to galaga and capture.
    let shot_pacman = driver
        .capture_window_rgba(wid)
        .expect("capture pacman dock");
    driver.send_keys(wid, &["Up"]).expect("switch to galaga");
    thread::sleep(Duration::from_millis(500));
    let shot_galaga = driver
        .capture_window_rgba(wid)
        .expect("capture galaga dock");

    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        settled,
        "LegacyDock async history indexing must settle within 6s (<= 25 CPU ticks per 500ms)"
    );
    let right_x = (geom.width * 70) / 100;
    let diff = image_rect_diff_count(
        &shot_galaga,
        &shot_pacman,
        right_x,
        40,
        geom.width.saturating_sub(right_x),
        geom.height.saturating_sub(60),
        15,
    );
    assert!(
        diff > 20,
        "expected LegacyDock History pane to update between galaga and pacman, diff={diff}"
    );
}

/// P36 (F5 x F1): Corrupt/mismatched disk cache triggers automatic -listxml rebuild and valid cache rewrite.
#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t3_p36_cache_schema_mismatch_triggers_automatic_rebuild() {
    assert!(
        repo_root().join("src").join("lib.rs").is_file(),
        "src/lib.rs must exist per R3 library crate layout"
    );
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let cache_dir = env.mameuix_cache_dir();
    fs::create_dir_all(&cache_dir).expect("mkdir cache_dir");
    fs::write(cache_dir.join("games_cache_v1.bin"), b"BAD_SCHEMA_V0")
        .expect("write corrupt bin cache");
    fs::write(
        cache_dir.join("games_cache_v1.json"),
        r#"{"schema_version": 0, "games": []}"#,
    )
    .expect("write mismatched json cache");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    let rebuilt =
        FixtureFactory::wait_until(Duration::from_secs(6), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| invs.iter().any(|i| i.args.iter().any(|a| a == "-listxml")))
                .unwrap_or(false)
        });
    assert!(wait_for_games_cache(&env, Duration::from_secs(6)));
    let shot = driver.capture_window_rgba(wid).expect("capture rebuilt UI");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    assert!(
        rebuilt,
        "schema mismatch in games_cache_v1 must trigger -listxml rebuild"
    );
    let listxml_count = mock
        .read_structured_invocations()
        .expect("read mock log")
        .into_iter()
        .filter(|i| i.args.iter().any(|a| a == "-listxml"))
        .count();
    assert_eq!(listxml_count, 1, "expected exactly 1 -listxml rebuild");
    let cache_files = find_files_with_prefix(&cache_dir, "games_cache_v1");
    assert!(
        cache_files
            .iter()
            .any(|p| fs::metadata(p).map(|m| m.len() > 50).unwrap_or(false)),
        "expected rebuilt games_cache_v1* > 50 bytes: {cache_files:?}"
    );
}
