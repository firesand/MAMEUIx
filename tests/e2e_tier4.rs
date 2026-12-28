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
    image_has_pixel, image_is_non_uniform, image_median_luma, image_rect_diff_count, pixel_luma,
    proc_cpu_ticks, proc_vm_rss_kb,
};

const TOPBAR_LIBRARY: (i32, i32) = (195, 26);
const TOPBAR_VERIFICATION: (i32, i32) = (310, 26);
const TOPBAR_SETTINGS: (i32, i32) = (410, 26);

const SIDEBAR_AVAILABLE: (i32, i32) = (110, 182);
const SIDEBAR_FAVORITES: (i32, i32) = (110, 219);
const SIDEBAR_MISSING: (i32, i32) = (110, 256);
const SIDEBAR_ISSUES: (i32, i32) = (110, 294);
const SIDEBAR_RECENTLY_PLAYED: (i32, i32) = (110, 330);
const SIDEBAR_MOST_PLAYED: (i32, i32) = (110, 367);

const TABLE_ROW0_EXPAND: (i32, i32) = (261, 109);
const TABLE_ROW0_TITLE: (i32, i32) = (450, 109);
const TABLE_ROW1_TITLE: (i32, i32) = (450, 153);

const DETAIL_FAVORITE_STAR_OFFSET_RIGHT: i32 = 145;
const DETAIL_PLAY_OFFSET_RIGHT: i32 = 65;
const DETAIL_ACTION_Y: i32 = 370;
const DETAIL_SWLIST_TAB: (i32, i32) = (268, 428);
const DETAIL_SWLIST_LAUNCH: (i32, i32) = (316, 500);

const VERIFY_START_OFFSET_RIGHT: i32 = 65;
const VERIFY_PAUSE_OFFSET_RIGHT: i32 = 163;
const VERIFY_STOP_OFFSET_RIGHT: i32 = 232;
const VERIFY_ACTIONS_Y: i32 = 104;
const VERIFY_SHOW_ONLY_ISSUES: (i32, i32) = (90, 290);

const SETTINGS_SHADERS_ROW: (i32, i32) = (110, 185);

const LEGACY_GAME_MENU: (i32, i32) = (73, 20);
const LEGACY_GAME_ROM_INFO: (i32, i32) = (112, 91);
const LEGACY_OPTIONS_MENU: (i32, i32) = (130, 20);
const LEGACY_OPTIONS_PREFS: (i32, i32) = (152, 75);
const LEGACY_TOOLS_MENU: (i32, i32) = (186, 20);
const LEGACY_TOOLS_VERIFY_SELECTED: (i32, i32) = (260, 75);
const LEGACY_TOOLS_PLUGIN_INFO: (i32, i32) = (254, 119);
const LEGACY_ROM_INFO_CLOSE_X: (i32, i32) = (490, 140);
const PREFS_SEARCH_NEW_CHECKBOX: (i32, i32) = (594, 306);
const PREFS_CANCEL_BTN: (i32, i32) = (1101, 666);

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

type RomFileSpec<'a> = (&'a str, &'a [u8]);
type RomSetSpec<'a> = (&'a str, &'a [RomFileSpec<'a>]);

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
        .expect("send Down/Down/Return to select clone Row 1 and launch");
    thread::sleep(wait_after_enter);
}

fn open_detail_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
    driver
        .click_at(wid, TABLE_ROW0_TITLE.0, TABLE_ROW0_TITLE.1)
        .expect("click first result row to open Detail");
    thread::sleep(Duration::from_millis(350));
}

fn open_detail_clone_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
    driver
        .click_at(wid, TABLE_ROW1_TITLE.0, TABLE_ROW1_TITLE.1)
        .expect("click clone Row 1 to open Detail");
    thread::sleep(Duration::from_millis(350));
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
                .map(|n| n.starts_with(prefix) && !n.contains(".tmp.") && !n.ends_with(".tmp"))
                .unwrap_or(false)
        })
        .collect()
}

fn right_aligned_x(driver: &X11Driver, wid: u64, offset_from_right: i32) -> i32 {
    let geom = driver.get_geometry(wid).expect("get_geometry");
    (geom.width as i32 - offset_from_right).max(16)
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

// ============================================================================
// W1: Fresh First Launch -> Discovery -> Streaming -listxml -> Warm Cache
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w01_fresh_first_launch_discovery_streaming_listxml_and_warm_cache_restart() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let local_bin = env.home_dir().join(".local").join("bin");
    let rich_xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man (Midway)</description>
    <year>1980</year>
    <manufacturer>Namco (Midway license)</manufacturer>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good"/>
  </machine>
  <machine name="kinst" sourcefile="midway/kinst.cpp">
    <description>Killer Instinct</description>
    <year>1994</year>
    <manufacturer>Rare / Midway</manufacturer>
    <disk name="kinst" sha1="1111111111111111111111111111111111111111"/>
    <driver status="good"/>
  </machine>
</mame>"#;
    let mock = MockMameBuilder::new()
        .with_listxml(rich_xml)
        .build_in(&local_bin)
        .expect("build mock mame in ~/.local/bin");

    // Step 1: Fresh launch with empty XDG_CONFIG_HOME & XDG_CACHE_HOME
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn fresh launch");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("fresh window must map");
    thread::sleep(Duration::from_millis(1600));
    let fresh_shot = driver.capture_window_rgba(w1).expect("capture fresh shell");
    assert!(
        image_is_non_uniform(&fresh_shot),
        "fresh shell must not render uniform frame"
    );
    let fresh_luma = image_median_luma(&fresh_shot);
    assert!(
        fresh_luma < 70,
        "fresh launch must default to dark RedesignPreview shell (luma={fresh_luma})"
    );
    driver
        .click_at(w1, 843, 81)
        .expect("dismiss MameFinderDialog via X close button");
    thread::sleep(Duration::from_millis(250));
    let finder_closed_shot = driver
        .capture_window_rgba(w1)
        .expect("capture after MameFinderDialog X close");
    let finder_close_diff =
        image_rect_diff_count(&fresh_shot, &finder_closed_shot, 250, 65, 620, 380, 15);
    assert!(
        finder_close_diff > 1000,
        "clicking MameFinderDialog X at (843, 81) must close dialog cleanly, diff={finder_close_diff}"
    );
    let res1 = wait_close_gracefully(&driver, w1, m1);
    assert!(!res1.stderr.contains("panicked at"));

    let invs1 = mock.read_invocations().expect("read step 1 mock log");
    let version_calls = invs1.iter().filter(|l| l.contains("-version")).count();
    assert!(
        (1..=3).contains(&version_calls),
        "MameFinder must discover ~/.local/bin/mame once without 60fps spam (found {version_calls})"
    );
    assert!(
        env.config_toml_path().exists(),
        "on_exit must write config.toml on shutdown"
    );
    assert!(
        !env.mameuix_config_dir().join("config.toml.tmp").exists(),
        "atomic save on_exit must not leave config.toml.tmp"
    );
    let step1_cfg = env
        .parse_config_toml()
        .expect("parse config.toml written by on_exit");
    let ui_shell_val = step1_cfg
        .get("preferences")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("ui_shell"));
    assert!(
        ui_shell_val.is_none() || ui_shell_val.and_then(|v| v.as_str()) == Some("RedesignPreview"),
        "fresh shutdown config.toml must have preferences.ui_shell = \"RedesignPreview\" (or absent), got {ui_shell_val:?}"
    );
    let mame_execs = step1_cfg.get("mame_executables");
    assert!(
        mame_execs.is_none()
            || mame_execs
                .and_then(|v| v.as_array())
                .is_some_and(|arr| arr.is_empty()),
        "dismissing MameFinderDialog via X without selecting an executable must leave mame_executables absent or empty, got {mame_execs:?}"
    );

    // Prepare ROMs, snap.zip, and catver.ini for Step 2 cold streaming -listxml
    FixtureFactory::write_dummy_rom_zip(env.roms_dir(), "pacman", &[("pacman.6e", b"ROM")])
        .expect("write pacman.zip");
    let cyan_png = FixtureFactory::solid_png_bytes(48, 48, [15, 220, 220, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[("pacman.png", &cyan_png)],
        CompressionMethod::Deflated,
    )
    .expect("write snap.zip");
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(&catver_path, FixtureFactory::sample_catver_ini()).expect("write catver.ini");

    let mut cfg = FixtureFactory::base_config_table(&env, mock.path());
    cfg.insert(
        "extra_rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.extra_roms_dir().display().to_string(),
        )]),
    );
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
    );
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write cold boot config");
    mock.clear_log().expect("clear mock log before cold boot");

    // Step 2: Cold streaming -listxml + cache creation
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn cold boot");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("cold window must map");
    let cache_created =
        FixtureFactory::wait_until(Duration::from_secs(6), Duration::from_millis(50), || {
            find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1")
                .iter()
                .any(|p| fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
        });
    assert!(
        cache_created,
        "cold boot must create non-empty games_cache_v1* in {}",
        env.mameuix_cache_dir().display()
    );
    open_detail_via_search(&driver, w2, "Pac-Man");
    thread::sleep(Duration::from_millis(500));
    wait_close_gracefully(&driver, w2, m2);

    let invs2 = mock.read_invocations().expect("read cold boot log");
    let cold_listxml = invs2.iter().filter(|l| l.contains("-listxml")).count();
    assert_eq!(
        cold_listxml, 1,
        "cold boot must invoke -listxml exactly once: {invs2:?}"
    );

    let cache_files = find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1");
    let cache_mtime_before = fs::metadata(&cache_files[0])
        .expect("stat cache file")
        .modified()
        .expect("cache mtime");

    // Step 3: Warm restart hits disk cache without -listxml
    mock.clear_log().expect("clear log before warm boot");
    let m3 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn warm boot");
    let w3 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("warm window must map");
    thread::sleep(Duration::from_millis(650));
    launch_via_search_and_enter(&driver, w3, "Pac-Man", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w3, m3);

    let invs3 = mock.read_invocations().expect("read warm boot log");
    let warm_listxml = invs3.iter().filter(|l| l.contains("-listxml")).count();
    assert_eq!(
        warm_listxml, 0,
        "warm restart must hit games_cache_v1 without -listxml: {invs3:?}"
    );
    let cache_mtime_after = fs::metadata(&cache_files[0])
        .expect("stat cache file after warm boot")
        .modified()
        .expect("cache mtime after");
    assert_eq!(
        cache_mtime_before, cache_mtime_after,
        "warm cache mtime must remain unchanged"
    );
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman")),
        "expected pacman launch from cached catalog: {launches:?}"
    );
    assert!(
        !env.mameuix_config_dir().join("config.toml.tmp").exists(),
        "atomic save must not leave config.toml.tmp"
    );
}

// ============================================================================
// W2: Legacy User Upgrade & --redesign Ephemeral Session Preservation
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w02_legacy_upgrade_and_ephemeral_redesign_session_preservation() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            ("puckman", &[("pm1_prg1.6e", b"PARENT")]),
            ("pacman", &[("pacman.6e", b"CLONE")]),
        ],
    );
    let roms_dir_str = env.roms_dir().display().to_string();
    cfg.remove("rom_paths");
    cfg.insert(
        "rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(roms_dir_str.clone())]),
    );
    cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
    set_table_bool(&mut cfg, "preferences", "use_dock_layout", false);
    set_table_str(&mut cfg, "filter_settings", "category", "Available");
    set_nested_value(
        &mut cfg,
        &["game_stats", "puckman", "play_count"],
        toml::Value::Integer(7),
    );
    set_nested_value(
        &mut cfg,
        &["game_stats", "puckman", "total_play_time"],
        toml::Value::Integer(420),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write legacy v0.1.5 config");

    // Step 1: Launch with ephemeral --redesign flag and favorite pacman
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &["--redesign"])
        .expect("spawn --redesign");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("window must map");
    thread::sleep(Duration::from_millis(650));
    let redesign_shot = driver.capture_window_rgba(w1).expect("capture --redesign");
    let redesign_luma = image_median_luma(&redesign_shot);
    assert!(
        redesign_luma < 70,
        "expected dark Redesign shell under --redesign, got luma={redesign_luma}"
    );
    open_detail_clone_via_search(&driver, w1, "Pac-Man");
    driver
        .click_at(
            w1,
            right_aligned_x(&driver, w1, DETAIL_FAVORITE_STAR_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("toggle Detail Favorite star");
    thread::sleep(Duration::from_millis(250));
    wait_close_gracefully(&driver, w1, m1);

    // Step 2: Inspect persisted config.toml
    let saved = env.parse_config_toml().expect("parse upgraded config");
    assert_eq!(
        saved
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("ui_shell"))
            .and_then(|v| v.as_str()),
        Some("LegacyClassic"),
        "--redesign must preserve migrated LegacyClassic ui_shell"
    );
    let rom_paths = saved
        .get("rom_paths")
        .and_then(|v| v.as_array())
        .expect("migrated rom_paths");
    assert!(
        rom_paths
            .iter()
            .any(|v| v.as_str() == Some(roms_dir_str.as_str())),
        "rom_dirs must migrate into rom_paths: {rom_paths:?}"
    );
    assert_eq!(
        saved
            .get("filter_settings")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("availability_filters"))
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("show_unavailable"))
            .and_then(|v| v.as_bool()),
        Some(false),
        "category=Available must migrate to show_unavailable=false"
    );
    let favs = saved
        .get("favorite_games")
        .and_then(|v| v.as_array())
        .expect("favorite_games array");
    assert!(
        favs.iter().any(|v| v.as_str() == Some("pacman")),
        "expected pacman in favorite_games: {favs:?}"
    );
    let puck_stats = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("puckman"))
        .and_then(|v| v.as_table())
        .expect("preserved puckman game_stats");
    assert_eq!(
        puck_stats.get("play_count").and_then(|v| v.as_integer()),
        Some(7)
    );
    assert_eq!(
        puck_stats
            .get("total_play_time")
            .and_then(|v| v.as_integer()),
        Some(420)
    );

    // Step 3: Relaunch without --redesign -> LegacyClassic + LightClassic renders bright
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn normal relaunch");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("legacy window must map");
    thread::sleep(Duration::from_millis(650));
    let legacy_shot = driver
        .capture_window_rgba(w2)
        .expect("capture LegacyClassic");
    wait_close_gracefully(&driver, w2, m2);

    let legacy_luma = image_median_luma(&legacy_shot);
    assert!(
        legacy_luma > 180,
        "expected bright LightClassic LegacyClassic shell without --redesign, got luma={legacy_luma}"
    );
    let diff = image_rect_diff_count(
        &redesign_shot,
        &legacy_shot,
        0,
        0,
        legacy_shot.width(),
        legacy_shot.height(),
        20,
    );
    assert!(
        diff > 1000,
        "expected major visual difference between --redesign and LegacyClassic, diff={diff}"
    );
}

// ============================================================================
// W3: Large-Catalog Performance & Async Media Stress (5,000+ Games)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w03_large_catalog_5000_games_async_media_stress() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for p in 0..1000 {
        xml.push_str(&format!(
            "  <machine name=\"p{p:04}\" sourcefile=\"s/p.cpp\"><description>Parent {p:04}</description><year>1985</year><manufacturer>Maker</manufacturer><chip type=\"cpu\" tag=\"maincpu\" name=\"Zilog Z80\" clock=\"3072000\"/><driver status=\"good\"/></machine>\n"
        ));
        for c in 0..4 {
            xml.push_str(&format!(
                "  <machine name=\"p{p:04}_c{c}\" cloneof=\"p{p:04}\" romof=\"p{p:04}\" sourcefile=\"s/p.cpp\"><description>Clone {p:04}-{c}</description><year>1985</year><manufacturer>Maker</manufacturer><chip type=\"cpu\" tag=\"maincpu\" name=\"Zilog Z80\" clock=\"3072000\"/><driver status=\"good\"/></machine>\n"
            ));
        }
    }
    for d in 0..20 {
        xml.push_str(&format!(
            "  <machine name=\"chd{d:02}\" sourcefile=\"s/c.cpp\"><description>CHD Game {d:02}</description><year>1996</year><manufacturer>Maker</manufacturer><disk name=\"d{d:02}\" sha1=\"1111111111111111111111111111111111111111\"/><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(&xml),
        &[
            ("p0499_c0", &[("r.bin", b"1")]),
            ("p0999", &[("r.bin", b"1")]),
            ("p0999_c2", &[("r.bin", b"1")]),
            ("p0999_c3", &[("r.bin", b"1")]),
        ],
    );

    let ico = FixtureFactory::minimal_ico_bytes([255, 200, 30, 255]);
    let icon_entries: Vec<(String, Vec<u8>)> = (0..500)
        .map(|i| (format!("p{i:04}.ico"), ico.clone()))
        .collect();
    let icon_refs: Vec<(&str, &[u8])> = icon_entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    FixtureFactory::write_zip(
        &env.icons_dir().join("icons.zip"),
        &icon_refs,
        CompressionMethod::Stored,
    )
    .expect("write 500-icon icons.zip");

    let snap_png = FixtureFactory::solid_png_bytes(64, 64, [20, 220, 220, 255]);
    let snap_entries: Vec<(String, Vec<u8>)> = (0..200)
        .map(|i| (format!("p{i:04}.png"), snap_png.clone()))
        .collect();
    let snap_refs: Vec<(&str, &[u8])> = snap_entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &snap_refs,
        CompressionMethod::Stored,
    )
    .expect("write 200-snap snap.zip");

    let hist_path = env.dats_dir().join("history.xml");
    let mut hist_xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<history>\n");
    let pad = "H".repeat(1700);
    for i in 0..3000 {
        hist_xml.push_str(&format!(
            "<entry><systems><system name=\"h{i:04}\"/></systems><text>{pad}</text></entry>\n"
        ));
    }
    hist_xml.push_str(
        "<entry><systems><system name=\"p0000\"/></systems><text>Large Catalog History Loaded</text></entry>\n</history>\n",
    );
    assert!(hist_xml.len() > 5_000_000, "history.xml must be > 5MB");
    fs::write(&hist_path, hist_xml).expect("write ~5MB history.xml");

    let dat_path = env.dats_dir().join("mameinfo.dat");
    fs::write(
        &dat_path,
        "$info=p0000,p0000_c0\n$mame\nDriver note for p0000\n$end\n",
    )
    .expect("write mameinfo.dat");

    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
    );
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
    );
    cfg.insert(
        "mameinfo_dat_path".into(),
        toml::Value::String(dat_path.display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    cfg.insert("max_cached_icons".into(), toml::Value::Integer(64));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write stress config");

    // Step 1: Cold pass to populate games_cache_v1*
    let m_cold = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("cold boot");
    let w_cold = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(15))
        .expect("wait")
        .expect("cold window");
    let cached =
        FixtureFactory::wait_until(Duration::from_secs(15), Duration::from_millis(50), || {
            find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1")
                .iter()
                .any(|p| fs::metadata(p).map(|m| m.len() > 20).unwrap_or(false))
        });
    assert!(cached, "expected 5,020-game cache to populate");
    wait_close_gracefully(&driver, w_cold, m_cold);

    // Step 2: Warm Redesign stress pass
    mock.clear_log().expect("clear log");
    let m_warm = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("warm stress boot");
    let pid = m_warm.pid();
    let w_warm = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(10))
        .expect("wait")
        .expect("warm window");
    thread::sleep(Duration::from_millis(700));

    // Expand Row 0 clones
    driver
        .click_at(w_warm, TABLE_ROW0_EXPAND.0, TABLE_ROW0_EXPAND.1)
        .expect("expand Row 0 clones");
    thread::sleep(Duration::from_millis(150));

    // Search and launch clone p0499_c0 (Row 1 under promoted parent p0499)
    launch_clone_via_search_and_enter(&driver, w_warm, "0499-0", Duration::from_millis(450));
    let clone_launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    assert!(
        clone_launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "p0499_c0")),
        "clone search must launch p0499_c0: {clone_launches:?}"
    );
    driver.send_keys(w_warm, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(200));

    // Open p0000 Detail (async snap + 5MB history + mameinfo), then Esc back
    open_detail_via_search(&driver, w_warm, "Parent 0000");
    thread::sleep(Duration::from_millis(650));
    let detail_shot = driver
        .capture_window_rgba(w_warm)
        .expect("capture p0000 detail");
    assert!(image_is_non_uniform(&detail_shot));
    driver
        .send_keys(w_warm, &["Escape"])
        .expect("Esc back to Library");
    thread::sleep(Duration::from_millis(150));
    driver
        .send_keys(w_warm, &["Escape"])
        .expect("clear search for scroll");
    thread::sleep(Duration::from_millis(200));

    // Scroll into missing-icon region (p0500+) and verify zero repaint CPU spin + bounded RSS
    for _ in 0..10 {
        driver.send_keys(w_warm, &["Page_Down"]).expect("Page_Down");
        thread::sleep(Duration::from_millis(80));
    }
    thread::sleep(Duration::from_millis(1000));
    let t0 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t0");
    thread::sleep(Duration::from_millis(2000));
    let t1 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t1");
    let rss_kb = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    let res_warm = wait_close_gracefully(&driver, w_warm, m_warm);
    assert!(!res_warm.stderr.contains("panicked at"));

    let cpu_delta = t1.saturating_sub(t0);
    assert!(
        cpu_delta <= 35,
        "missing-ico scroll CPU delta over 2s too high ({cpu_delta} ticks)"
    );
    assert!(
        rss_kb < 700_000,
        "VmRSS exceeded 700,000 KiB bound under stress: {rss_kb} KiB"
    );
    assert_eq!(
        zombies, 0,
        "expected 0 defunct child processes, got {zombies}"
    );

    // Step 3: LegacyClassic scoped searches (FullText > 500 cap, Regex, Cpu)
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "FullText");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Parent 0999");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write FullText config");
    mock.clear_log().expect("clear log");
    let m_ft = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn FullText");
    let w_ft = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    launch_legacy_classic_first_row(&driver, w_ft, Duration::from_millis(400));
    let ft_launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w_ft, m_ft);
    assert!(
        ft_launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "p0999")),
        "FullText must reach p0999 beyond 500-doc cap: {ft_launches:?}"
    );

    set_table_str(&mut cfg, "filter_settings", "search_mode", "Regex");
    set_table_str(&mut cfg, "filter_settings", "search_text", "p0999_c[23]");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Regex config");
    mock.clear_log().expect("clear log");
    let m_rx = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn Regex");
    let w_rx = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    launch_legacy_classic_first_row(&driver, w_rx, Duration::from_millis(400));
    let rx_launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w_rx, m_rx);
    assert!(
        rx_launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "p0999_c2" || a == "p0999_c3")),
        "Regex search must match p0999_c[23]: {rx_launches:?}"
    );

    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Zilog Z80");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Cpu config");
    let m_cpu = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn Cpu");
    let w_cpu = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let cpu_shot = driver
        .capture_window_rgba(w_cpu)
        .expect("capture Cpu search");
    assert!(image_is_non_uniform(&cpu_shot));
    let res_cpu = wait_close_gracefully(&driver, w_cpu, m_cpu);
    assert!(!res_cpu.stderr.contains("panicked at"));
}

// ============================================================================
// W4: Full Library Verification Audit & Special-Char Safety
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w04_full_library_verification_audit_and_report_safety() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="badcrc" sourcefile="b.cpp"><description>Bad CRC</description><year>1981</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="missing_set" sourcefile="m.cpp"><description>Missing Set</description><year>1982</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="kinst" sourcefile="k.cpp"><description>Killer Instinct</description><year>1994</year><manufacturer>Rare</manufacturer><disk name="kinst" sha1="1111111111111111111111111111111111111111"/><driver status="good"/></machine>
  <machine name="cubeqst" sourcefile="c.cpp"><description>Cube Quest</description><year>1983</year><manufacturer>Simutrek</manufacturer><disk name="cubeqst" sha1="2222222222222222222222222222222222222222" optional="yes"/><driver status="good"/></machine>
  <machine name="bm3" sourcefile="bm.cpp"><description>Beatmania 3rd</description><year>1998</year><manufacturer>Konami</manufacturer><disk name="gc97201" sha1="3333333333333333333333333333333333333333"/><disk name="gc97202" sha1="4444444444444444444444444444444444444444"/><driver status="good"/></machine>
  <machine name="special" sourcefile="s.cpp"><description>R&amp;D &lt;Proto&gt; &quot;X&quot;, Inc.</description><year>1985</year><manufacturer>Test, &quot;Mfg&quot;</manufacturer><driver status="good"/></machine>
</mame>"#;
    let verify_stdout = concat!(
        "romset pacman is good\n",
        "romset badcrc is bad\n",
        "romset cubeqst is good\n",
        "romset special is good\n",
        "romset kinst not found\n",
        "romset bm3 not found\n",
    );
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(xml)
            .with_verifyroms(verify_stdout, "", 2)
            .with_verifyroms_sleep_ms(1200),
        &[
            ("pacman", &[("pacman.6e", b"GOOD")]),
            ("badcrc", &[("bad.bin", b"BAD")]),
            ("kinst", &[("u98-l15d.bin", b"K")]),
            ("cubeqst", &[("cubeqst.bin", b"C")]),
            ("bm3", &[("bm3.bin", b"B")]),
            ("special", &[("s.bin", b"S")]),
        ],
    );
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97201")
        .expect("write 1 of 2 bm3 CHDs");
    cfg.insert(
        "extra_rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.extra_roms_dir().display().to_string(),
        )]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("window must map");
    thread::sleep(Duration::from_millis(700));

    // Step 1: Verification tab -> Start -> wait for completion
    driver
        .click_at(wid, TOPBAR_VERIFICATION.0, TOPBAR_VERIFICATION.1)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    let before_verify = driver
        .capture_window_rgba(wid)
        .expect("capture before verification");

    driver
        .click_at(
            wid,
            right_aligned_x(&driver, wid, VERIFY_START_OFFSET_RIGHT),
            VERIFY_ACTIONS_Y,
        )
        .expect("click Start verification");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter()
                        .any(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                })
                .unwrap_or(false)
        });
    assert!(verify_seen, "expected -verifyroms invocation");
    thread::sleep(Duration::from_millis(1600));
    let after_verify = driver
        .capture_window_rgba(wid)
        .expect("capture after verification");

    let invs = mock.read_structured_invocations().expect("read mock log");
    let v_inv = invs
        .iter()
        .find(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
        .expect("-verifyroms invocation");
    let rp_idx = v_inv
        .args
        .iter()
        .position(|a| a == "-rompath")
        .expect("-rompath must be passed to -verifyroms");
    let rp_val = &v_inv.args[rp_idx + 1];
    assert!(rp_val.contains(&env.roms_dir().display().to_string()));
    assert!(rp_val.contains(&env.extra_roms_dir().display().to_string()));

    let verify_diff = image_rect_diff_count(&before_verify, &after_verify, 40, 140, 1120, 620, 15);
    assert!(
        verify_diff > 100,
        "expected verification results UI diff > 100, got {verify_diff}"
    );

    // Step 2: Toggle "Show only issues"
    driver
        .click_at(wid, VERIFY_SHOW_ONLY_ISSUES.0, VERIFY_SHOW_ONLY_ISSUES.1)
        .expect("toggle Show only issues");
    thread::sleep(Duration::from_millis(300));
    let issues_only_shot = driver
        .capture_window_rgba(wid)
        .expect("capture Show only issues");
    let filter_diff =
        image_rect_diff_count(&after_verify, &issues_only_shot, 40, 240, 1120, 520, 15);
    assert!(
        filter_diff > 20,
        "toggling Show only issues must update visible verification rows, diff={filter_diff}"
    );

    // Step 3: Return to Library and cycle Available / Missing / Issues collections
    // (must run BEFORE Restart -> Pause -> Stop clears <64-entry verification_manager)
    driver
        .click_at(wid, TOPBAR_LIBRARY.0, TOPBAR_LIBRARY.1)
        .expect("click LIBRARY tab");
    thread::sleep(Duration::from_millis(350));
    let lib_shot = driver.capture_window_rgba(wid).expect("capture library");
    driver
        .click_at(wid, SIDEBAR_AVAILABLE.0, SIDEBAR_AVAILABLE.1)
        .expect("click Available");
    thread::sleep(Duration::from_millis(200));
    driver
        .click_at(wid, SIDEBAR_MISSING.0, SIDEBAR_MISSING.1)
        .expect("click Missing");
    thread::sleep(Duration::from_millis(200));
    driver
        .click_at(wid, SIDEBAR_ISSUES.0, SIDEBAR_ISSUES.1)
        .expect("click Issues");
    thread::sleep(Duration::from_millis(250));
    let issues_lib_shot = driver
        .capture_window_rgba(wid)
        .expect("capture Library Issues");
    assert!(image_is_non_uniform(&issues_lib_shot));
    let lib_diff = image_rect_diff_count(&lib_shot, &issues_lib_shot, 250, 80, 900, 500, 15);
    assert!(
        lib_diff > 20,
        "Library Issues collection should reflect synced verification status, diff={lib_diff}"
    );
    // Prove Issues is non-empty by opening Row 0 Detail and returning via Escape
    driver
        .click_at(wid, TABLE_ROW0_TITLE.0, TABLE_ROW0_TITLE.1)
        .expect("click first Issues row to prove non-empty");
    thread::sleep(Duration::from_millis(300));
    let issue_detail_shot = driver
        .capture_window_rgba(wid)
        .expect("capture Issues Detail view");
    let issue_detail_diff =
        image_rect_diff_count(&issues_lib_shot, &issue_detail_shot, 250, 60, 850, 320, 15);
    assert!(
        issue_detail_diff > 200,
        "Issues collection must be non-empty and open Detail on Row 0 click, diff={issue_detail_diff}"
    );
    driver
        .send_keys(wid, &["Escape"])
        .expect("Escape back from Issues Detail");
    thread::sleep(Duration::from_millis(150));

    // Step 4: Verification -> Restart -> Pause -> Stop while mock sleeps 1.2s (must not deadlock)
    // Note: Do not click native rfd Export CSV/HTML under Xvfb (ashpd portal cannot select path opaque-box).
    driver
        .click_at(wid, TOPBAR_VERIFICATION.0, TOPBAR_VERIFICATION.1)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(
            wid,
            right_aligned_x(&driver, wid, VERIFY_START_OFFSET_RIGHT),
            VERIFY_ACTIONS_Y,
        )
        .expect("click Restart verification");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(
            wid,
            right_aligned_x(&driver, wid, VERIFY_PAUSE_OFFSET_RIGHT),
            VERIFY_ACTIONS_Y,
        )
        .expect("click Pause");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(
            wid,
            right_aligned_x(&driver, wid, VERIFY_STOP_OFFSET_RIGHT),
            VERIFY_ACTIONS_Y,
        )
        .expect("click Stop");
    thread::sleep(Duration::from_millis(300));

    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(
        !res.stderr.contains("panicked at"),
        "unexpected panic in special-char/verification workflow: {}",
        res.stderr
    );
}

// ============================================================================
// W5: Per-Game Customization, BGFX Shader Selection & Mock MAME Play Session
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w05_per_game_customization_bgfx_shader_and_play_session() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man</description>
    <year>1980</year>
    <manufacturer>Namco</manufacturer>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <chip type="audio" tag="namco" name="Namco WSG"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good"/>
  </machine>
  <machine name="galaga" sourcefile="namco/galaga.cpp">
    <description>Galaga</description>
    <year>1981</year>
    <manufacturer>Namco</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(xml)
            .with_launch_behavior(0, "", 1200),
        &[
            ("pacman", &[("pacman.6e", b"PAC")]),
            ("galaga", &[("galaga.bin", b"GAL")]),
        ],
    );
    fs::write(
        env.bgfx_chains_dir().join("crt-geom.json"),
        FixtureFactory::sample_bgfx_chain_json("CRT-Geom"),
    )
    .expect("write crt-geom.json");
    let xbr_dir = env.bgfx_chains_dir().join("xbr");
    fs::create_dir_all(&xbr_dir).expect("create bgfx xbr dir");
    fs::write(
        xbr_dir.join("xbr-lv2.json"),
        FixtureFactory::sample_bgfx_chain_json("xBR-lv2"),
    )
    .expect("write xbr-lv2.json");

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
        &["game_properties", "pacman", "display", "rotation"],
        toml::Value::String("Rotate180".into()),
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
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "miscellaneous", "custom_args"],
        toml::Value::String("-cheat -rompath \"dir with space\"".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn m1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    // Step 1: Open SETTINGS -> Shaders to verify real BGFX chain discovery renders cleanly
    driver
        .click_at(w1, TOPBAR_SETTINGS.0, TOPBAR_SETTINGS.1)
        .expect("click SETTINGS tab");
    thread::sleep(Duration::from_millis(300));
    let dirs_shot = driver
        .capture_window_rgba(w1)
        .expect("capture Directories view before Shaders");
    driver
        .click_at(w1, SETTINGS_SHADERS_ROW.0, SETTINGS_SHADERS_ROW.1)
        .expect("click Shaders sidebar row");
    thread::sleep(Duration::from_millis(300));
    let shaders_shot = driver.capture_window_rgba(w1).expect("capture Shaders");
    assert!(image_is_non_uniform(&shaders_shot));
    let geom = driver.get_geometry(w1).expect("get_geometry");
    let shaders_diff = image_rect_diff_count(
        &dirs_shot,
        &shaders_shot,
        250,
        60,
        geom.width.saturating_sub(260),
        geom.height.saturating_sub(80),
        15,
    );
    assert!(
        shaders_diff > 500,
        "Settings -> Shaders must visually replace Directories pane (diff={shaders_diff})"
    );

    // Step 2: Return to LIBRARY, open pacman Detail (standalone in t4_w05), click PLAY
    driver
        .click_at(w1, TOPBAR_LIBRARY.0, TOPBAR_LIBRARY.1)
        .expect("click LIBRARY tab");
    thread::sleep(Duration::from_millis(300));
    open_detail_via_search(&driver, w1, "Pac-Man");
    let detail_shot = driver
        .capture_window_rgba(w1)
        .expect("capture pacman Detail");
    assert!(image_is_non_uniform(&detail_shot));
    driver
        .click_at(
            w1,
            right_aligned_x(&driver, w1, DETAIL_PLAY_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("click Detail PLAY");
    thread::sleep(Duration::from_millis(1800));

    // Step 3: Return to Library and launch galaga to verify per-game property isolation
    driver.send_keys(w1, &["Escape"]).expect("Esc to Library");
    thread::sleep(Duration::from_millis(200));
    driver.send_keys(w1, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, w1, "Galaga", Duration::from_millis(1600));
    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    driver.send_keys(w1, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));
    let res1 = wait_close_gracefully(&driver, w1, m1);
    assert!(!res1.stderr.contains("panicked at"));

    let pac_inv = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "pacman"))
        .expect("expected pacman launch");
    let gal_inv = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "galaga"))
        .expect("expected galaga launch");
    for expected in [
        "-video",
        "bgfx",
        "-bgfx_screen_chains",
        "crt-geom",
        "-flipx",
        "-flipy",
        "-cheat",
        "dir with space",
    ] {
        assert!(
            pac_inv.args.iter().any(|a| a == expected),
            "missing '{expected}' in pacman args: {:?}",
            pac_inv.args
        );
    }
    for forbidden in [
        "-triplebuffer",
        "-offscreen_reload",
        "-exit_after",
        "-bilinear",
        "-crop",
    ] {
        assert!(
            !pac_inv.args.iter().any(|a| a == forbidden),
            "forbidden flag '{forbidden}' in {:?}",
            pac_inv.args
        );
    }
    assert!(
        !gal_inv.args.iter().any(|a| a == "crt-geom"),
        "galaga must not inherit pacman's BGFX chain: {:?}",
        gal_inv.args
    );

    // Step 4: Cross-validate fixed flags with real /usr/bin/mame if installed
    if let Some(mame) = find_system_mame() {
        let mut cmd = Command::new(&mame.bin);
        cmd.env("HOME", env.home_dir());
        let sys_bgfx = mame.share_dir.join("bgfx");
        if sys_bgfx.is_dir() {
            cmd.arg("-bgfx_path").arg(&sys_bgfx);
        }
        let val_out = cmd
            .args([
                "-video",
                "bgfx",
                "-bgfx_screen_chains",
                "crt-geom",
                "-flipx",
                "-flipy",
                "-cheat",
                "-validate",
                "pacman",
            ])
            .output()
            .expect("run real mame -validate pacman");
        assert!(
            val_out.status.success(),
            "real MAME rejected generated flags: {}",
            String::from_utf8_lossy(&val_out.stderr)
        );
    }

    // Verify play_count and total_play_time persisted
    let saved = env.parse_config_toml().expect("parse config");
    let pac_stats = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .expect("game_stats.pacman");
    assert_eq!(
        pac_stats.get("play_count").and_then(|v| v.as_integer()),
        Some(1)
    );
    let play_secs = pac_stats
        .get("total_play_time")
        .and_then(|v| v.as_integer())
        .unwrap_or(0);
    assert!(
        (1..=3).contains(&play_secs),
        "expected total_play_time in 1..=3s, got {play_secs}"
    );

    // Step 5: Relaunch and verify Recently Played & Most Played collections
    mock.clear_log().expect("clear log");
    // Give pacman a higher play_count vs galaga to distinguish Most Played deterministically
    let mut cfg2 = env.parse_config_toml().expect("reload config");
    set_nested_value(
        &mut cfg2,
        &["game_stats", "pacman", "play_count"],
        toml::Value::Integer(5),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg2))
        .expect("write updated stats");

    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn m2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let all_shot = driver.capture_window_rgba(w2).expect("capture All Games");
    driver
        .click_at(w2, SIDEBAR_RECENTLY_PLAYED.0, SIDEBAR_RECENTLY_PLAYED.1)
        .expect("click Recently Played");
    thread::sleep(Duration::from_millis(300));
    let recent_shot = driver
        .capture_window_rgba(w2)
        .expect("capture Recently Played");
    assert!(image_is_non_uniform(&recent_shot));
    driver
        .click_at(w2, SIDEBAR_MOST_PLAYED.0, SIDEBAR_MOST_PLAYED.1)
        .expect("click Most Played");
    thread::sleep(Duration::from_millis(300));
    let most_shot = driver.capture_window_rgba(w2).expect("capture Most Played");
    let diff = image_rect_diff_count(&all_shot, &most_shot, 250, 80, 900, 300, 15);
    assert!(diff > 10 || image_is_non_uniform(&most_shot));

    driver
        .click_at(w2, TABLE_ROW0_TITLE.0, TABLE_ROW0_TITLE.1)
        .expect("open top Most Played Row 0 Detail");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(
            w2,
            right_aligned_x(&driver, w2, DETAIL_PLAY_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("launch top Most Played game");
    let most_launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);

    assert!(
        most_launches
            .iter()
            .any(|i| i.args.iter().any(|a| a == "pacman")),
        "expected Most Played Row 0 to launch pacman: {most_launches:?}"
    );
}

// ============================================================================
// W6: Software List Discovery (hash/*.xml) & System + Cartridge Launch
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w06_software_list_discovery_and_system_cartridge_launch() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(0, "", 200),
        &[
            ("a2600", &[("tia.bin", b"A2600")]),
            ("pacman", &[("pacman.6e", b"ROM")]),
        ],
    );
    fs::write(
        env.hash_dir().join("a2600.xml"),
        FixtureFactory::sample_software_list_xml(),
    )
    .expect("write a2600.xml");
    fs::write(
        env.hash_dir().join("bad_logiqx.xml"),
        FixtureFactory::sample_logiqx_dat_xml(),
    )
    .expect("write negative bad_logiqx.xml");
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    open_detail_via_search(&driver, wid, "Atari 2600");
    driver
        .click_at(wid, DETAIL_SWLIST_TAB.0, DETAIL_SWLIST_TAB.1)
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(wid, DETAIL_SWLIST_LAUNCH.0, DETAIL_SWLIST_LAUNCH.1)
        .expect("click combat Launch button");

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    thread::sleep(Duration::from_millis(600));
    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(
        !res.stderr.contains("panicked at"),
        "Logiqx/software list workflow panicked: {}",
        res.stderr
    );
    assert_eq!(zombies, 0, "expected 0 defunct children, found {zombies}");

    assert!(!launches.is_empty(), "expected a2600 combat launch");
    let args = &launches[0].args;
    assert!(
        args.iter().any(|a| a == "a2600"),
        "missing a2600 in {args:?}"
    );
    assert!(
        args.iter().any(|a| a == "combat"),
        "missing combat in {args:?}"
    );
    assert!(
        args.join(" ")
            .contains(&env.software_roms_dir().display().to_string()),
        "missing software_roms_dir in -rompath: {args:?}"
    );

    let saved = env.parse_config_toml().expect("parse config");
    let a2600_plays = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("a2600"))
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("play_count"))
        .and_then(|v| v.as_integer());
    assert_eq!(
        a2600_plays,
        Some(1),
        "expected game_stats.a2600.play_count == 1"
    );
}

// ============================================================================
// W7: Merged ROM Sets, Unpacked Folders & Multi-CHD Verification
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w07_merged_roms_unpacked_folders_and_multi_chd_verification() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = format!(
        "{}\n  <machine name=\"galaga\" sourcefile=\"namco/galaga.cpp\"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status=\"good\"/></machine>\n</mame>\n",
        FixtureFactory::sample_listxml()
            .trim_end()
            .trim_end_matches("</mame>")
    );
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(&xml),
        &[
            (
                "puckman",
                &[("pm1_prg1.6e", b"PARENT"), ("pacman/pacman.6e", b"CLONE")],
            ),
            ("kinst", &[("u98-l15d.bin", b"KINST")]),
            ("cubeqst", &[("cubeqst.bin", b"CUBE")]),
            ("bm3", &[("bm3.bin", b"BM3")]),
        ],
    );
    FixtureFactory::write_unpacked_rom_dir(env.roms_dir(), "galaga", &[("galaga.bin", b"GAL")])
        .expect("write unpacked galaga");
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("kinst"), "kinst")
        .expect("write kinst.chd");
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97201")
        .expect("write 1 of 2 bm3 CHDs");

    cfg.insert("assume_merged_sets".into(), toml::Value::Boolean(true));
    cfg.insert(
        "extra_rom_dirs".into(),
        toml::Value::Array(vec![toml::Value::String(
            env.extra_roms_dir().display().to_string(),
        )]),
    );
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

    // Pass 1: puckman, pacman, galaga, kinst, cubeqst Available; bm3 ChdMissing
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    for (target, query) in [
        ("puckman", "Puck Man"),
        ("pacman", "Pac-Man"),
        ("galaga", "Galaga"),
        ("kinst", "Killer Instinct"),
        ("cubeqst", "Cube Quest"),
        ("bm3", "Beatmania"),
    ] {
        if target == "pacman" {
            launch_clone_via_search_and_enter(&driver, w1, query, Duration::from_millis(400));
        } else {
            launch_via_search_and_enter(&driver, w1, query, Duration::from_millis(400));
        }
        driver.send_keys(w1, &["Escape"]).expect("clear search");
        thread::sleep(Duration::from_millis(150));
    }
    let launches1 = wait_for_launch_log(&mock, 5, Duration::from_secs(4));
    wait_close_gracefully(&driver, w1, m1);

    for available in ["puckman", "pacman", "galaga", "kinst", "cubeqst"] {
        assert!(
            launches1
                .iter()
                .any(|inv| inv.args.iter().any(|a| a == available)),
            "expected '{available}' to be Available and launchable: {launches1:?}"
        );
    }
    assert!(
        !launches1
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "bm3")),
        "bm3 missing gc97202.chd must NOT launch when show_unavailable=false: {launches1:?}"
    );

    // Pass 2: Add missing 2nd CHD -> bm3 becomes Available and launches cleanly
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97202")
        .expect("write 2nd bm3 CHD");
    mock.clear_log().expect("clear log");
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, w2, "Beatmania", Duration::from_millis(500));
    let launches2 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);

    assert!(
        launches2
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "bm3")),
        "bm3 with both required CHDs must become Available and launch: {launches2:?}"
    );
}

// ============================================================================
// W8: Clone-Aware Discovery, Keyboard-Only Workflow & Multi-Filter Narrowing
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w08_clone_aware_discovery_keyboard_workflow_and_multi_filter() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="puckman" sourcefile="namco/pacman.cpp"><description>Puck Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" cloneof="puckman" romof="puckman" sourcefile="namco/pacman.cpp"><description>Pac-Man (Midway)</description><year>1980</year><manufacturer>Namco (Midway license)</manufacturer><driver status="good"/></machine>
  <machine name="galaga" sourcefile="namco/galaga.cpp"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="sf2" sourcefile="capcom/cps1.cpp"><description>Street Fighter II</description><year>1991</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="kinst" sourcefile="midway/kinst.cpp"><description>Killer Instinct</description><year>1994</year><manufacturer>Rare</manufacturer><disk name="kinst" sha1="1111111111111111111111111111111111111111"/><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("puckman", &[("pm1_prg1.6e", b"P")]),
            ("pacman", &[("pacman.6e", b"C")]),
            ("galaga", &[("g.bin", b"G")]),
            ("sf2", &[("sf2.bin", b"S")]),
            ("kinst", &[("k.bin", b"K")]),
        ],
    );
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(
        &catver_path,
        "[Category]\npuckman=Maze / Collect\ngalaga=Shooter\nsf2=Fighter / Versus\nkinst=Fighter / Versus\n",
    )
    .expect("write catver.ini");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    // Step 1: Pure keyboard workflow Ctrl+F -> "Pac-Man" -> Tab/Down/Space (Detail) -> Esc -> Return
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    driver.send_keys(w1, &["ctrl+f"]).expect("Ctrl+F");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(w1, &["ctrl+a", "BackSpace"])
        .expect("clear existing search text");
    thread::sleep(Duration::from_millis(50));
    driver.type_text(w1, "Pac-Man").expect("type Pac-Man");
    thread::sleep(Duration::from_millis(450));
    driver
        .send_keys(w1, &["Tab"])
        .expect("unfocus search via Tab");
    thread::sleep(Duration::from_millis(150));
    driver
        .send_keys(w1, &["Down", "Space"])
        .expect("open promoted clone/parent Detail via Space");
    thread::sleep(Duration::from_millis(300));
    let detail_shot = driver.capture_window_rgba(w1).expect("capture Detail");
    assert!(image_is_non_uniform(&detail_shot));
    driver
        .send_keys(w1, &["Escape", "Return"])
        .expect("Esc back to Library and launch");
    let launches1 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    driver.send_keys(w1, &["Escape"]).expect("clear search");
    wait_close_gracefully(&driver, w1, m1);
    assert!(
        launches1
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "puckman" || a == "pacman")),
        "expected keyboard workflow to discover and launch puckman/pacman: {launches1:?}"
    );

    // Step 2: Multi-filter narrowing (Namco + Maze / Collect + 1980s) + Favorite star -> Favorites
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
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write multi-filter config");
    mock.clear_log().expect("clear log");

    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    driver
        .send_keys(w2, &["Down", "Space"])
        .expect("open filtered Detail via Down/Space");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(
            w2,
            right_aligned_x(&driver, w2, DETAIL_FAVORITE_STAR_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("favorite filtered game");
    thread::sleep(Duration::from_millis(200));
    driver
        .send_keys(w2, &["Escape"])
        .expect("Esc back to Library");
    thread::sleep(Duration::from_millis(200));
    driver
        .click_at(w2, SIDEBAR_FAVORITES.0, SIDEBAR_FAVORITES.1)
        .expect("click Favorites collection");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(w2, TABLE_ROW0_TITLE.0, TABLE_ROW0_TITLE.1)
        .expect("open Favorite Row 0");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(
            w2,
            right_aligned_x(&driver, w2, DETAIL_PLAY_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("launch Favorite Row 0");

    let launches2 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);

    assert!(
        launches2
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "puckman" || a == "pacman")),
        "multi-filter must retain puckman/pacman: {launches2:?}"
    );
    for excluded in ["galaga", "sf2", "kinst"] {
        assert!(
            !launches2
                .iter()
                .any(|inv| inv.args.iter().any(|a| a == excluded)),
            "multi-filter must exclude '{excluded}': {launches2:?}"
        );
    }
    let saved = env.parse_config_toml().expect("parse saved config");
    let favs = saved
        .get("favorite_games")
        .and_then(|v| v.as_array())
        .expect("favorite_games saved");
    assert!(
        !favs.is_empty(),
        "expected favorite_games to persist after toggling star"
    );
}

// ============================================================================
// W9: MAME Crash stderr Surfacing & Recovery + Directory Cache Invalidation
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w09_mame_crash_stderr_surfacing_and_cache_invalidation() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let standalone_pacman_xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man (Midway)</description>
    <year>1980</year>
    <manufacturer>Namco (Midway license)</manufacturer>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(standalone_pacman_xml)
            .with_launch_behavior(2, "Fatal Error: romset pacman not found\n", 50),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    let hist_v1 = env.dats_dir().join("history_v1.xml");
    let hist_v2 = env.dats_dir().join("history_v2.xml");
    fs::write(&hist_v1, "<?xml version=\"1.0\"?><history></history>").expect("write h1");
    fs::write(&hist_v2, FixtureFactory::sample_history_xml()).expect("write h2");

    let snap_v1 = env.root().join("snap_v1");
    let snap_v2 = env.root().join("snap_v2");
    fs::create_dir_all(&snap_v1).expect("mkdir snap_v1");
    fs::create_dir_all(&snap_v2).expect("mkdir snap_v2");
    let cyan = FixtureFactory::solid_png_bytes(64, 64, [15, 225, 225, 255]);
    FixtureFactory::write_zip(
        &snap_v2.join("snap.zip"),
        &[("pacman.png", &cyan)],
        CompressionMethod::Deflated,
    )
    .expect("write snap_v2/snap.zip");

    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_v1.display().to_string()),
    );
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(snap_v1.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write v1 config");

    // Step 1: Open pacman Detail, let startup toast expire (~4.0s), then click PLAY for crashing MAME
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w1, "Pac-Man");
    thread::sleep(Duration::from_millis(4000));
    let geom = driver.get_geometry(w1).expect("get_geometry");
    let before_crash = driver
        .capture_window_rgba(w1)
        .expect("capture Detail before crash");
    driver
        .click_at(
            w1,
            right_aligned_x(&driver, w1, DETAIL_PLAY_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("click Detail PLAY for crashing MAME");
    thread::sleep(Duration::from_millis(650));
    let crash_launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    assert!(!crash_launches.is_empty(), "expected crashing MAME launch");
    let after_crash = driver
        .capture_window_rgba(w1)
        .expect("capture Detail after crash");
    let res1 = wait_close_gracefully(&driver, w1, m1);
    assert!(!res1.stderr.contains("panicked at"));

    let toast_x = geom.width.saturating_sub(420);
    let toast_diff = image_rect_diff_count(
        &before_crash,
        &after_crash,
        toast_x,
        12,
        420.min(geom.width),
        228.min(geom.height.saturating_sub(12)),
        15,
    );
    let modal_diff = image_rect_diff_count(
        &before_crash,
        &after_crash,
        260,
        120,
        geom.width.saturating_sub(520),
        210.min(geom.height.saturating_sub(120)),
        15,
    );
    assert!(
        toast_diff > 30 || modal_diff > 50,
        "MAME crash stderr must surface visible UI toast (RIGHT_TOP diff={toast_diff}) or modal/banner (center diff={modal_diff})"
    );
    assert!(
        !find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1").is_empty(),
        "expected games_cache_v1* after pass 1"
    );

    // Step 2: Update history_v2 + snap_v2 + overwrite mock binary with updated 0.290 healthy mock
    thread::sleep(Duration::from_millis(1100));
    let mock2 = MockMameBuilder::new()
        .with_listxml(standalone_pacman_xml)
        .with_version("0.290 (updated)")
        .with_launch_behavior(0, "", 1100)
        .build_in(env.mame_bin_dir())
        .expect("overwrite mock binary");
    assert_eq!(mock2.path(), mock.path());
    mock2.clear_log().expect("clear log");

    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_v2.display().to_string()),
    );
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(snap_v2.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write v2 config");

    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    let re_scanned =
        FixtureFactory::wait_until(Duration::from_secs(5), Duration::from_millis(50), || {
            mock2
                .read_invocations()
                .map(|v| v.iter().any(|l| l.contains("-listxml")))
                .unwrap_or(false)
        });
    assert!(
        re_scanned,
        "updated MAME binary must invalidate games_cache_v1 and re-run -listxml"
    );

    open_detail_via_search(&driver, w2, "Pac-Man");
    thread::sleep(Duration::from_millis(750));
    let detail_v2 = driver.capture_window_rgba(w2).expect("capture v2 Detail");
    assert!(
        image_has_pixel(&detail_v2, |p| p[0] < 80 && p[1] > 170 && p[2] > 170),
        "expected cyan snap_v2/snap.zip artwork after cache invalidation"
    );

    driver
        .click_at(
            w2,
            right_aligned_x(&driver, w2, DETAIL_PLAY_OFFSET_RIGHT),
            DETAIL_ACTION_Y,
        )
        .expect("launch recovered pacman");
    thread::sleep(Duration::from_millis(1700));
    let rec_launches = wait_for_launch_log(&mock2, 1, Duration::from_secs(3));
    assert!(!rec_launches.is_empty(), "expected healthy recovery launch");
    let res2 = wait_close_gracefully(&driver, w2, m2);
    assert!(!res2.stderr.contains("panicked at"));

    let saved = env.parse_config_toml().expect("parse config");
    let play_count = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("play_count"))
        .and_then(|v| v.as_integer());
    assert_eq!(
        play_count,
        Some(1),
        "expected healthy recovery play_count == 1"
    );
}

// ============================================================================
// W10: Legacy Shells (LegacyDock & LegacyClassic) Full Regression Journey
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t4_w10_legacy_shells_dock_and_classic_full_regression_journey() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/><driver status="good"/></machine>
  <machine name="quizgame" sourcefile="quiz.cpp"><description>Quiz Game</description><year>1990</year><manufacturer>M</manufacturer><chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/><driver status="good"/></machine>
  <machine name="sf2" sourcefile="capcom/cps1.cpp"><description>Street Fighter II</description><year>1991</year><manufacturer>Capcom</manufacturer><chip type="cpu" tag="maincpu" name="Motorola 68000" clock="10000000"/><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(xml)
            .with_showconfig_sleep_ms(1500),
        &[
            ("pacman", &[("pacman.6e", b"ROM")]),
            ("quizgame", &[("q.bin", b"ROM")]),
            ("sf2", &[("s.bin", b"ROM")]),
        ],
    );
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(
        &catver_path,
        "[Category]\npacman=Maze / Collect\nquizgame=Quiz / Japanese\nsf2=Fighter / Versus\n",
    )
    .expect("write catver.ini");
    fs::write(
        env.ini_dir().join("cpu.ini"),
        FixtureFactory::sample_hardware_ini(),
    )
    .expect("write cpu.ini");
    let hist_path = env.dats_dir().join("history.xml");
    fs::write(&hist_path, FixtureFactory::sample_history_xml()).expect("write history.xml");
    let snap_png = FixtureFactory::solid_png_bytes(48, 48, [40, 200, 90, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[("pacman.png", &snap_png)],
        CompressionMethod::Deflated,
    )
    .expect("write snap.zip");

    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    cfg.insert(
        "ini_path".into(),
        toml::Value::String(env.ini_dir().display().to_string()),
    );
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
    );
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
    );
    cfg.insert(
        "hidden_categories".into(),
        toml::Value::Array(vec![toml::Value::String("Quiz / Japanese".into())]),
    );
    set_table_bool(&mut cfg, "filter_settings", "apply_hidden_categories", true);

    // Step 1: LegacyDock + MidnightBlack -> contrast check + dock_state_json
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    cfg.insert("theme".into(), toml::Value::String("MidnightBlack".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write LegacyDock config");

    let m_dock = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn LegacyDock");
    let w_dock = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));
    let dock_shot = driver
        .capture_window_rgba(w_dock)
        .expect("capture LegacyDock");
    assert!(
        image_has_pixel(&dock_shot, |p| pixel_luma(p) < 40),
        "MidnightBlack LegacyDock must have dark bg pixels"
    );
    assert!(
        image_has_pixel(&dock_shot, |p| pixel_luma(p) > 180),
        "MidnightBlack LegacyDock must have bright fg pixels"
    );
    wait_close_gracefully(&driver, w_dock, m_dock);

    let dock_saved = env.parse_config_toml().expect("parse LegacyDock config");
    let dock_json = dock_saved
        .get("dock_state_json")
        .and_then(|v| v.as_str())
        .expect("dock_state_json must persist on exit");
    assert!(
        serde_json::from_str::<serde_json::Value>(dock_json).is_ok(),
        "dock_state_json must be valid JSON"
    );

    // Step 2: LegacyClassic + LightClassic + show_fps + Cpu("Zilog Z80")
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    set_table_bool(&mut cfg, "preferences", "show_fps", true);
    set_table_bool(&mut cfg, "preferences", "search_new_games", true);
    cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Zilog Z80");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write LegacyClassic config");
    mock.clear_log().expect("clear log");

    let m_cls = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn LegacyClassic");
    let w_cls = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(750));
    let before = driver
        .capture_window_rgba(w_cls)
        .expect("capture LegacyClassic");
    let light_luma = image_median_luma(&before);
    assert!(
        light_luma > 180,
        "LightClassic LegacyClassic median luma must be > 180, got {light_luma}"
    );
    assert!(
        image_has_pixel(&before, |p| pixel_luma(p) < 90),
        "LightClassic must have dark legible text"
    );

    // Options -> Preferences -> toggle checkbox -> Cancel
    driver
        .click_at(w_cls, LEGACY_OPTIONS_MENU.0, LEGACY_OPTIONS_MENU.1)
        .expect("click Options menu");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(w_cls, LEGACY_OPTIONS_PREFS.0, LEGACY_OPTIONS_PREFS.1)
        .expect("click Preferences item");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(
            w_cls,
            PREFS_SEARCH_NEW_CHECKBOX.0,
            PREFS_SEARCH_NEW_CHECKBOX.1,
        )
        .expect("toggle checkbox");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(w_cls, PREFS_CANCEL_BTN.0, PREFS_CANCEL_BTN.1)
        .expect("click Preferences Cancel");
    thread::sleep(Duration::from_millis(250));
    let after_prefs_cancel = driver
        .capture_window_rgba(w_cls)
        .expect("capture after Preferences Cancel");
    let prefs_cancel_diff = image_rect_diff_count(
        &before,
        &after_prefs_cancel,
        100,
        80,
        before.width().saturating_sub(200),
        before.height().saturating_sub(160),
        15,
    );
    assert!(
        prefs_cancel_diff < 500,
        "PreferencesDialog Cancel at {:?} must close dialog cleanly, diff={prefs_cancel_diff}",
        PREFS_CANCEL_BTN
    );

    // Select first filtered row (must be pacman; quizgame hidden, sf2 68000 excluded)
    driver.send_keys(w_cls, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(120));

    // Tools -> Plugin Support Info (1.5s sleep) -> immediate Game -> ROM Info...
    driver
        .click_at(w_cls, LEGACY_TOOLS_MENU.0, LEGACY_TOOLS_MENU.1)
        .expect("click Tools menu");
    thread::sleep(Duration::from_millis(250));
    let t_click = Instant::now();
    driver
        .click_at(
            w_cls,
            LEGACY_TOOLS_PLUGIN_INFO.0,
            LEGACY_TOOLS_PLUGIN_INFO.1,
        )
        .expect("click Plugin Support Info");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(w_cls, LEGACY_GAME_MENU.0, LEGACY_GAME_MENU.1)
        .expect("click Game menu");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(w_cls, LEGACY_GAME_ROM_INFO.0, LEGACY_GAME_ROM_INFO.1)
        .expect("click ROM Info...");
    thread::sleep(Duration::from_millis(250));
    let prop_shot = driver
        .capture_window_rgba(w_cls)
        .expect("capture RomInfoDialog");
    let ui_elapsed = t_click.elapsed();
    assert!(
        ui_elapsed < Duration::from_millis(1200),
        "Plugin Support Info blocked UI ({ui_elapsed:?})"
    );
    let prop_diff = image_rect_diff_count(&before, &prop_shot, 420, 180, 440, 420, 15);
    assert!(
        prop_diff > 1000,
        "expected RomInfoDialog interior diff > 1000, got {prop_diff}"
    );
    thread::sleep(Duration::from_millis(1500));
    driver
        .click_at(w_cls, LEGACY_ROM_INFO_CLOSE_X.0, LEGACY_ROM_INFO_CLOSE_X.1)
        .expect("close RomInfoDialog via X button");
    thread::sleep(Duration::from_millis(250));
    let after_prop_close = driver
        .capture_window_rgba(w_cls)
        .expect("capture after closing RomInfoDialog");
    let prop_close_diff =
        image_rect_diff_count(&prop_shot, &after_prop_close, 420, 180, 320, 420, 15);
    assert!(
        prop_close_diff > 1000,
        "clicking RomInfoDialog X at {:?} must close dialog cleanly, diff={prop_close_diff}",
        LEGACY_ROM_INFO_CLOSE_X
    );

    // Tools -> Verify Selected ROM -> targets only pacman
    driver
        .click_at(w_cls, LEGACY_TOOLS_MENU.0, LEGACY_TOOLS_MENU.1)
        .expect("click Tools menu");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(
            w_cls,
            LEGACY_TOOLS_VERIFY_SELECTED.0,
            LEGACY_TOOLS_VERIFY_SELECTED.1,
        )
        .expect("click Verify Selected ROM");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter().any(|inv| {
                        inv.args.iter().any(|a| a == "-verifyroms")
                            && inv.args.iter().any(|a| a == "pacman")
                    })
                })
                .unwrap_or(false)
        });
    let res_cls = wait_close_gracefully(&driver, w_cls, m_cls);
    assert!(!res_cls.stderr.contains("panicked at"));
    assert!(
        verify_seen,
        "Tools -> Verify Selected ROM must target only filtered 'pacman'"
    );

    let final_cfg = env.parse_config_toml().expect("parse final config");
    assert_eq!(
        final_cfg
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("search_new_games"))
            .and_then(|v| v.as_bool()),
        Some(true),
        "Preferences Cancel must discard checkbox modification"
    );
    assert!(
        final_cfg
            .get("window_width")
            .and_then(|v| v.as_float())
            .is_some(),
        "window_width must persist on exit"
    );
    assert!(
        final_cfg
            .get("window_height")
            .and_then(|v| v.as_float())
            .is_some(),
        "window_height must persist on exit"
    );
    assert!(
        !env.mameuix_config_dir().join("config.toml.tmp").exists(),
        "atomic save must leave zero config.toml.tmp"
    );
}
