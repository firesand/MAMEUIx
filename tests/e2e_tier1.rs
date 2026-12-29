mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use quick_xml::Reader;
use quick_xml::events::Event;
use zip::CompressionMethod;

use common::{
    FixtureFactory, IsolatedEnv, MockMameBuilder, MockMameHandle, X11Driver, XvfbGuard,
    count_defunct_children, find_system_mame, git_ls_files, image_has_pixel, image_is_non_uniform,
    image_median_luma, image_median_rgb_in_rect, image_rect_diff_count, is_git_checkout,
    pixel_luma, proc_cpu_ticks, proc_vm_rss_kb, repo_root,
};

fn require_xvfb_and_x11() -> Option<(XvfbGuard, X11Driver)> {
    let xvfb = XvfbGuard::try_start().expect("XvfbGuard::try_start")?;
    if !X11Driver::is_available() {
        eprintln!("SKIP: python3 Xlib/XTest unavailable");
        return None;
    }
    let driver = X11Driver::new(&xvfb);
    Some((xvfb, driver))
}

fn wait_close_gracefully(
    driver: &X11Driver,
    wid: u64,
    managed: common::ManagedMameuix,
) -> common::BriefRunResult {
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

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read_dir src");
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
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

fn unfocus_search_via_neutral_topbar(driver: &X11Driver, wid: u64) {
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let neutral_x = (geom.width as i32 / 2).clamp(500, 750);
    driver
        .click_at(wid, neutral_x, 26)
        .expect("click neutral topbar to unfocus search");
    thread::sleep(Duration::from_millis(80));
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
    // Click Row 0 Title cell in Redesign library_table (unfocuses search TextEdit
    // without typing a trailing space and opens Detail cleanly).
    driver
        .click_at(wid, 450, 109)
        .expect("click first result row to open Detail");
    thread::sleep(Duration::from_millis(350));
}

fn open_detail_clone_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
    // Click Row 1 Title cell (auto-expanded clone beneath promoted parent Row 0).
    driver
        .click_at(wid, 450, 153)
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
    // In LegacyClassic (mame_app.rs:722-728), `Up` from None clamps to filtered[0],
    // then clicking the toolbar "▶ Play" button (68, 61) launches selected_game.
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
) -> Vec<common::MockInvocation> {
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
// F1: Repo, Dependencies & Packaging Hygiene (t1_f01_01 .. t1_f01_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f01_01_cargo_permissions_and_removed_crates() {
    let root = repo_root();
    let cargo_toml_path = root.join("Cargo.toml");
    let cargo_lock_path = root.join("Cargo.lock");

    let mode = fs::metadata(&cargo_toml_path)
        .expect("stat Cargo.toml")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o644, "Cargo.toml mode must be 0644, found {mode:o}");

    let removed_crates = [
        "naga",
        "glsl-lang",
        "glslang",
        "lazy_static",
        "num_cpus",
        "tantivy",
    ];

    let cargo_toml_raw = fs::read_to_string(&cargo_toml_path).expect("read Cargo.toml");
    let cargo_toml: toml::Table = toml::from_str(&cargo_toml_raw).expect("parse Cargo.toml");
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(deps) = cargo_toml.get(section).and_then(|v| v.as_table()) {
            for crate_name in removed_crates {
                assert!(
                    !deps.contains_key(crate_name),
                    "Cargo.toml [{section}] must not contain removed crate '{crate_name}'"
                );
            }
        }
    }

    let lockfile_forbidden = ["glsl-lang", "glslang", "lazy_static", "num_cpus", "tantivy"];
    let cargo_lock_raw = fs::read_to_string(&cargo_lock_path).expect("read Cargo.lock");
    let cargo_lock: toml::Table = toml::from_str(&cargo_lock_raw).expect("parse Cargo.lock");
    if let Some(pkgs) = cargo_lock.get("package").and_then(|v| v.as_array()) {
        for pkg in pkgs {
            if let Some(name) = pkg.get("name").and_then(|v| v.as_str()) {
                assert!(
                    !lockfile_forbidden.contains(&name),
                    "Cargo.lock must not contain removed crate '{name}'"
                );
            }
        }
    }

    // Verify none of the 6 removed crates (including `naga`, which may linger in
    // Cargo.lock solely via eframe's disabled optional egui-wgpu feature) exist
    // in mameuix's active dependency graph across all targets.
    let tree_out = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args([
            "tree", "--locked", "--target", "all", "-p", "mameuix", "--prefix", "none",
        ])
        .output()
        .expect("run cargo tree");
    assert!(
        tree_out.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&tree_out.stderr)
    );
    let tree_stdout = String::from_utf8_lossy(&tree_out.stdout);
    for line in tree_stdout.lines() {
        if let Some(pkg_name) = line.split_whitespace().next() {
            assert!(
                !removed_crates.contains(&pkg_name),
                "active dependency tree must not contain removed crate '{pkg_name}'"
            );
        }
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f01_02_dead_modules_and_duplicate_shaders_removed() {
    let root = repo_root();
    let dead_paths = [
        "src/ui/game_list_category_fix.patch",
        "src/ui/components/directories_paths.rs",
        "src/ui/themes/theme_demo.rs",
        "src/ui/panels/category_fix.rs",
        "src/embedded_shaders",
        "src/utils/ini_utils",
        "src/utils/graphics/shader_manager.rs",
        "src/utils/graphics/enhanced_validator.rs",
        "src/utils/graphics/shader_templates",
    ];
    for rel in dead_paths {
        assert!(
            !root.join(rel).exists(),
            "dead artifact '{rel}' must be removed"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f01_03_manpages_reconciled_and_up_to_date() {
    let root = repo_root();
    let root_man = fs::read(root.join("mameuix.1")).expect("read mameuix.1");
    let debian_man =
        fs::read(root.join("debian").join("mameuix.1")).expect("read debian/mameuix.1");
    assert_eq!(
        root_man, debian_man,
        "mameuix.1 must match debian/mameuix.1 byte-for-byte"
    );

    let text = String::from_utf8(root_man).expect("manpage UTF-8");
    assert!(text.contains("2026"), "manpage must carry 2026 header");
    assert!(
        text.contains("--redesign"),
        "manpage must document --redesign"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f01_04_cfg_untracked_and_pkgbuild_clean() {
    if is_git_checkout() {
        let tracked_cfg = git_ls_files("cfg/").expect("git ls-files cfg/");
        assert!(
            tracked_cfg.is_empty(),
            "cfg/ must have zero git-tracked files, found: {tracked_cfg:?}"
        );
    }

    let pkgbuild = fs::read_to_string(repo_root().join("PKGBUILD")).expect("read PKGBUILD");
    assert!(
        pkgbuild.contains("libxkbcommon"),
        "PKGBUILD must depend on libxkbcommon"
    );
    assert!(
        pkgbuild.contains("wayland"),
        "PKGBUILD must depend on wayland"
    );
    assert!(
        !pkgbuild.contains("cfg/*"),
        "PKGBUILD must not install cfg/*"
    );
    assert!(
        !pkgbuild.contains("cmake"),
        "PKGBUILD must not require cmake"
    );
    assert!(
        !pkgbuild.contains("gcc-c++"),
        "PKGBUILD must not require gcc-c++"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f01_05_ci_all_targets_and_clean_src_logging() {
    let root = repo_root();
    let ci_yml = fs::read_to_string(root.join(".github").join("workflows").join("ci.yml"))
        .expect("read ci.yml");
    assert!(
        ci_yml.contains("cargo clippy") && ci_yml.contains("--all-targets"),
        "ci.yml clippy step must pass --all-targets"
    );
    assert!(
        !ci_yml.contains("cargo test --bin mameuix"),
        "ci.yml must not restrict cargo test to --bin mameuix only"
    );

    let mut rs_files = Vec::new();
    collect_rs_files(&root.join("src"), &mut rs_files);
    assert!(!rs_files.is_empty());

    for path in rs_files {
        let content = fs::read_to_string(&path).expect("read src file");
        assert!(
            !content.contains("#![allow(dead_code)]"),
            "{} must not contain crate/module-level #![allow(dead_code)]",
            path.display()
        );
        let non_test_part = content.split("#[cfg(test)]").next().unwrap_or(&content);
        for (idx, line) in non_test_part.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains("println!(") && !trimmed.contains("eprintln!("),
                "{}:{} still uses println!/eprintln! instead of log macros",
                path.display(),
                idx + 1
            );
        }
    }
}

// ============================================================================
// F2: AppConfig, Legacy Migration, Atomic Save & UI Persistence (t1_f02_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f02_01_fresh_launch_defaults_to_redesign_preview() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let local_bin = env.home_dir().join(".local").join("bin");
    MockMameBuilder::new()
        .build_in(&local_bin)
        .expect("build mock mame in ~/.local/bin");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must appear");
    thread::sleep(Duration::from_millis(300));
    wait_close_gracefully(&driver, wid, managed);

    let cfg = env
        .parse_config_toml()
        .expect("config.toml must be written on exit");
    let ui_shell = cfg
        .get("preferences")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("ui_shell"))
        .and_then(|v| v.as_str());
    assert!(
        matches!(ui_shell, None | Some("RedesignPreview")),
        "fresh launch must default ui_shell to RedesignPreview, got {ui_shell:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f02_02_legacy_v015_config_migrates_cleanly() {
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
    set_table_str(&mut cfg, "filter_settings", "category", "Available");
    set_table_bool(&mut cfg, "filter_settings", "show_favorites_only", true);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write legacy config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(300));
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse migrated config");
    let rom_paths = saved
        .get("rom_paths")
        .and_then(|v| v.as_array())
        .expect("rom_paths array");
    assert!(
        rom_paths
            .iter()
            .any(|v| v.as_str() == Some(extra_rom.as_str())),
        "rom_dirs must migrate into rom_paths: {rom_paths:?}"
    );
    let ui_shell = saved
        .get("preferences")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("ui_shell"))
        .and_then(|v| v.as_str());
    assert_eq!(ui_shell, Some("LegacyClassic"));

    let fs_tbl = saved
        .get("filter_settings")
        .and_then(|v| v.as_table())
        .expect("filter_settings");
    assert_eq!(
        fs_tbl
            .get("availability_filters")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("show_unavailable"))
            .and_then(|v| v.as_bool()),
        Some(false)
    );
    assert_eq!(
        fs_tbl
            .get("other_filters")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("show_favorites"))
            .and_then(|v| v.as_bool()),
        Some(true)
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f02_03_redesign_cli_flag_is_ephemeral_and_preserves_saved_shell() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_bool(&mut cfg, "preferences", "use_dock_layout", false);
    cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    // Baseline LegacyClassic + LightClassic render (bright background)
    let m_leg = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix legacy baseline");
    let wid_leg = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(450));
    let legacy_shot = driver.capture_window_rgba(wid_leg).expect("capture legacy");
    wait_close_gracefully(&driver, wid_leg, m_leg);
    let legacy_luma = image_median_luma(&legacy_shot);
    assert!(
        legacy_luma > 180,
        "expected LightClassic baseline median luma > 180, got {legacy_luma}"
    );

    // Ephemeral --redesign override must render dark Redesign shell without mutating config.toml
    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &["--redesign"])
        .expect("spawn mameuix --redesign");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(450));
    let redesign_shot = driver.capture_window_rgba(wid).expect("capture --redesign");
    wait_close_gracefully(&driver, wid, managed);

    let redesign_luma = image_median_luma(&redesign_shot);
    assert!(
        redesign_luma < 60,
        "expected Redesign dark shell median luma < 60 under --redesign, got {redesign_luma}"
    );
    let diff = image_rect_diff_count(
        &legacy_shot,
        &redesign_shot,
        0,
        0,
        redesign_shot.width(),
        redesign_shot.height(),
        20,
    );
    assert!(
        diff > 1000,
        "--redesign must visibly switch shell from LegacyClassic (diff={diff})"
    );

    let saved = env
        .parse_config_toml()
        .expect("parse config after --redesign");
    assert_eq!(
        saved
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("ui_shell"))
            .and_then(|v| v.as_str()),
        Some("LegacyClassic"),
        "--redesign must NOT overwrite saved ui_shell"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f02_04_atomic_config_save_leaves_no_tmp_file() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "RedesignPreview");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(300));
    wait_close_gracefully(&driver, wid, managed);

    let parsed = env
        .parse_config_toml()
        .expect("saved config.toml must be valid TOML");
    assert!(parsed.contains_key("rom_paths") || parsed.contains_key("mame_executables"));
    let tmp_path = env.mameuix_config_dir().join("config.toml.tmp");
    assert!(
        !tmp_path.exists(),
        "atomic save must leave zero leftover {}",
        tmp_path.display()
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f02_05_window_geometry_and_last_selected_game_persisted() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    cfg.insert("window_width".into(), toml::Value::Float(1024.0));
    cfg.insert("window_height".into(), toml::Value::Float(640.0));
    cfg.insert(
        "last_selected_game".into(),
        toml::Value::String("pacman".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(300));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    assert!(
        (950..=1100).contains(&geom.width) && (580..=720).contains(&geom.height),
        "expected restored ~1024x640 window geometry, got {geom:?}"
    );
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse config");
    assert!(
        saved
            .get("window_width")
            .and_then(|v| v.as_float())
            .is_some()
    );
    assert!(
        saved
            .get("window_height")
            .and_then(|v| v.as_float())
            .is_some()
    );
    assert_eq!(
        saved.get("last_selected_game").and_then(|v| v.as_str()),
        Some("pacman")
    );
}

// ============================================================================
// F3: Theme Colors, Contrast & Premultiplied RGBA Safety (t1_f03_01 .. t1_f03_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f03_01_all_key_themes_render_non_uniform_without_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    for theme in [
        "DarkBlue",
        "ArcadePurple",
        "LightClassic",
        "NeonGreen",
        "MidnightBlack",
        "ModernSpacious",
    ] {
        let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
        cfg.insert("theme".into(), toml::Value::String(theme.into()));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write theme config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("window must map");
        thread::sleep(Duration::from_millis(400));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        assert!(
            image_is_non_uniform(&shot),
            "theme {theme} rendered a uniform blank frame"
        );
        wait_close_gracefully(&driver, wid, managed);
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f03_02_midnight_black_contrast_has_dark_bg_and_bright_fg() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    cfg.insert("theme".into(), toml::Value::String("MidnightBlack".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write MidnightBlack config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(450));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        image_has_pixel(&shot, |p| pixel_luma(p) < 40),
        "MidnightBlack must contain dark background pixels"
    );
    assert!(
        image_has_pixel(&shot, |p| pixel_luma(p) > 180),
        "MidnightBlack must contain bright foreground/text pixels"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f03_03_light_classic_contrast_has_light_bg_and_dark_text() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write LightClassic config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(450));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    wait_close_gracefully(&driver, wid, managed);

    let median = image_median_luma(&shot);
    assert!(
        median > 180,
        "LightClassic median background luma must be bright (> 180), got {median}"
    );
    assert!(
        image_has_pixel(&shot, |p| pixel_luma(p) < 90),
        "LightClassic must contain dark legible text pixels"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f03_04_legacy_game_list_tracks_selected_theme_colors() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut medians = Vec::new();
    for theme in ["LightClassic", "MidnightBlack"] {
        let (env, _mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new(),
            &[("pacman", &[("pacman.6e", b"ROM")])],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        cfg.insert("theme".into(), toml::Value::String(theme.into()));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("window must map");
        thread::sleep(Duration::from_millis(700));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        let central = image_median_rgb_in_rect(
            &shot,
            shot.width() / 3,
            shot.height() / 4,
            shot.width() / 3,
            shot.height() / 2,
        );
        medians.push((theme, central));
        wait_close_gracefully(&driver, wid, managed);
    }

    let light_rgb = medians[0].1;
    let dark_rgb = medians[1].1;
    let light_sum = u16::from(light_rgb[0]) + u16::from(light_rgb[1]) + u16::from(light_rgb[2]);
    let dark_sum = u16::from(dark_rgb[0]) + u16::from(dark_rgb[1]) + u16::from(dark_rgb[2]);
    assert!(
        light_sum > dark_sum + 250,
        "central GameList panel must change with Theme (LightClassic={light_rgb:?}, MidnightBlack={dark_rgb:?})"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f03_05_clone_color_and_theme_roundtrip_in_legacy_dock() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    cfg.insert("theme".into(), toml::Value::String("MidnightBlack".into()));
    set_nested_value(
        &mut cfg,
        &["preferences", "clone_color"],
        toml::Value::Array(vec![
            toml::Value::Float(0.4),
            toml::Value::Float(0.8),
            toml::Value::Float(1.0),
        ]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(500));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    assert!(image_is_non_uniform(&shot));
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse saved config");
    assert_eq!(
        saved.get("theme").and_then(|v| v.as_str()),
        Some("MidnightBlack")
    );
    let clone_color = saved
        .get("preferences")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("clone_color"))
        .and_then(|v| v.as_array())
        .expect("clone_color saved");
    assert_eq!(clone_color.len(), 3);
}

// ============================================================================
// F4: GameProperties::to_mame_args(), PartialEq & split_custom_args (t1_f04_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f04_01_negative_boolean_flags_emitted_when_disabled() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "display", "run_in_window"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "display", "enforce_aspect_ratio"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "sound", "use_samples"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "screen", "sleep_when_idle"],
        toml::Value::Boolean(false),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected pacman launch in mock log");
    let args = &launches[0].args;
    for flag in ["-nowindow", "-nokeepaspect", "-nosamples", "-nosleep"] {
        assert!(args.iter().any(|a| a == flag), "missing {flag} in {args:?}");
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f04_02_fixed_mame0289_flags_and_quoted_custom_args() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "game_name"],
        toml::Value::String("pacman".into()),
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
        &["game_properties", "pacman", "display", "rotation"],
        toml::Value::String("Rotate180".into()),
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
        &[
            "game_properties",
            "pacman",
            "miscellaneous",
            "offscreen_reload",
        ],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "screen", "triple_buffering"],
        toml::Value::Boolean(true),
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
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected pacman launch in mock log");
    let args = &launches[0].args;
    for expected in [
        "-exit_after_playback",
        "-filter",
        "-artwork_crop",
        "-flipx",
        "-flipy",
        "-cheat",
        "dir with space",
    ] {
        assert!(
            args.iter().any(|a| a == expected),
            "missing '{expected}' in {args:?}"
        );
    }
    for forbidden in [
        "-exit_after",
        "-bilinear",
        "-crop",
        "-triplebuffer",
        "-offscreen_reload",
    ] {
        assert!(
            !args.iter().any(|a| a == forbidden),
            "forbidden legacy flag '{forbidden}' in {args:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f04_03_opengl_glsl_and_shader_slot_flags_wired() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "video_mode"],
        toml::Value::String("OpenGL".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "advanced", "enable_glsl"],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "advanced", "glsl_filter"],
        toml::Value::String("Bicubic".into()),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "advanced",
            "force_power_of_two_textures",
        ],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "advanced", "enable_vbo"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "advanced", "enable_pbo"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "advanced", "glsl_shader_mame"],
        toml::Value::Array(vec![toml::Value::String("crt.glsl".into())]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected pacman launch");
    let joined = launches[0].args.join(" ");
    for snippet in [
        "-video opengl",
        "-gl_glsl",
        "-gl_glsl_filter 2",
        "-gl_forcepow2texture",
        "-nogl_vbo",
        "-nogl_pbo",
        "-glsl_shader_mame0 crt.glsl",
    ] {
        assert!(
            joined.contains(snippet),
            "missing '{snippet}' in '{joined}'"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f04_04_sound_and_screen_properties_wired_to_cli() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "display",
            "start_out_maximized",
        ],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "gamma_correction"],
        toml::Value::Float(1.25),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "screen",
            "sync_to_monitor_refresh",
        ],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "screen", "effect"],
        toml::Value::String("scanlines".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "sound_mode"],
        toml::Value::String("PulseAudio".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "audio_latency"],
        toml::Value::Float(2.0),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected pacman launch");
    let args = &launches[0].args;
    let joined = args.join(" ");
    for snippet in [
        "-sound pulse",
        "-audio_latency 2.00",
        "-maximize",
        "-syncrefresh",
        "-effect scanlines",
        "-gamma 1.25",
    ] {
        assert!(
            joined.contains(snippet),
            "missing '{snippet}' in '{joined}'"
        );
    }
    assert!(
        args.windows(2).any(|w| w == ["-audio_latency", "2.00"]),
        "expected exact [\"-audio_latency\", \"2.00\"] args in {args:?}"
    );
}

#[test]
fn t1_f04_05_real_mame_0289_validates_fixed_flags_and_rejects_broken_flags() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");

    let valid_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .args([
            "-exit_after_playback",
            "-filter",
            "-artwork_crop",
            "-flipx",
            "-flipy",
            "-nowindow",
            "-nokeepaspect",
            "-nosamples",
            "-nosleep",
            "-video",
            "opengl",
            "-gl_glsl",
            "-gl_glsl_filter",
            "1",
            "-nogl_vbo",
            "-nogl_pbo",
            "-sound",
            "pulse",
            "-audio_latency",
            "1",
            "-maximize",
            "-syncrefresh",
            "-gamma",
            "1.25",
            "-validate",
            "pacman",
        ])
        .output()
        .expect("run mame -validate with valid flags");
    assert!(
        valid_out.status.success(),
        "real MAME 0.289 rejected valid flags: {}",
        String::from_utf8_lossy(&valid_out.stderr)
    );

    for invalid_flag in [
        "-exit_after",
        "-bilinear",
        "-crop",
        "-triplebuffer",
        "-offscreen_reload",
    ] {
        let bad_out = Command::new(&mame.bin)
            .env("HOME", env.home_dir())
            .args([invalid_flag, "-validate", "pacman"])
            .output()
            .expect("run mame -validate with invalid flag");
        assert!(
            !bad_out.status.success(),
            "expected MAME 0.289 to reject legacy broken flag '{invalid_flag}'"
        );
    }
}

// ============================================================================
// F5: Streaming -listxml Scanner, Extended Game & Disk Cache (t1_f05_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f05_01_streaming_listxml_creates_on_disk_games_cache() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");

    let cache_ok =
        FixtureFactory::wait_until(Duration::from_secs(5), Duration::from_millis(50), || {
            find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1")
                .iter()
                .any(|p| fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
        });
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        cache_ok,
        "expected non-empty games_cache_v1* file in {}",
        env.mameuix_cache_dir().display()
    );
    let invs = mock.read_invocations().expect("read mock log");
    let listxml_count = invs.iter().filter(|l| l.contains("-listxml")).count();
    assert_eq!(
        listxml_count, 1,
        "expected exactly 1 -listxml invocation, got {invs:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f05_02_warm_restart_hits_disk_cache_without_listxml() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    // Cold boot to populate cache
    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("cold boot");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    assert!(FixtureFactory::wait_until(
        Duration::from_secs(5),
        Duration::from_millis(50),
        || !find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1").is_empty(),
    ));
    wait_close_gracefully(&driver, wid, managed);

    mock.clear_log().expect("clear mock log");

    // Warm boot
    let managed2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("warm boot");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(1200));
    wait_close_gracefully(&driver, wid2, managed2);

    let invs = mock.read_invocations().expect("read mock log");
    let listxml_count = invs.iter().filter(|l| l.contains("-listxml")).count();
    assert_eq!(
        listxml_count, 0,
        "warm restart with unchanged MAME must not re-run -listxml: {invs:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f05_03_cache_invalidates_when_catver_or_mame_changes() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(&catver_path, FixtureFactory::sample_catver_ini()).expect("write catver");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("cold boot");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    assert!(FixtureFactory::wait_until(
        Duration::from_secs(5),
        Duration::from_millis(50),
        || !find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1").is_empty(),
    ));
    wait_close_gracefully(&driver, wid, managed);

    mock.clear_log().expect("clear log");
    thread::sleep(Duration::from_millis(1100));
    fs::write(
        &catver_path,
        format!(
            "{}\npuckman=Maze / Updated\n",
            FixtureFactory::sample_catver_ini()
        ),
    )
    .expect("modify catver");

    let managed2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("restart after catver edit");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    let re_invoked =
        FixtureFactory::wait_until(Duration::from_secs(5), Duration::from_millis(50), || {
            mock.read_invocations()
                .map(|v| v.iter().any(|l| l.contains("-listxml")))
                .unwrap_or(false)
        });
    wait_close_gracefully(&driver, wid2, managed2);
    assert!(
        re_invoked,
        "changing catver.ini must invalidate games_cache_v1 and re-run -listxml"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f05_04_optional_and_multi_disk_chd_classification() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            ("cubeqst", &[("cubeqst.bin", b"CUBE")]),
            ("bm3", &[("bm3.bin", b"BM3")]),
        ],
    );
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97201")
        .expect("write 1 of 2 CHDs");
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    // bm3 missing gc97202.chd must be unavailable (cannot launch when show_unavailable=false)
    launch_via_search_and_enter(&driver, wid, "bm3", Duration::from_millis(350));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));

    // cubeqst has optional="yes" CHD -> must be Available and launch
    launch_via_search_and_enter(&driver, wid, "cubeqst", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "cubeqst")),
        "cubeqst with optional CHD must be Available and launchable: {launches:?}"
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "bm3")),
        "bm3 missing 2nd required CHD must NOT be Available: {launches:?}"
    );
}

#[test]
fn t1_f05_05_real_mame_listxml_exposes_chips_displays_disks_and_softwarelists() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .args(["-listxml", "pacman", "kinst", "a2600"])
        .output()
        .expect("run mame -listxml");
    assert!(out.status.success());

    let xml = String::from_utf8_lossy(&out.stdout);
    let mut reader = Reader::from_str(&xml);
    let mut current_machine: Option<String> = None;
    let mut pacman_chip = false;
    let mut pacman_display = false;
    let mut kinst_disk = false;
    let mut a2600_swlist = false;

    loop {
        match reader.read_event().expect("parse -listxml") {
            Event::Start(e) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if tag == "machine"
                    && let Ok(Some(attr)) = e.try_get_attribute("name")
                {
                    current_machine = attr
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .ok()
                        .map(|c| c.into_owned());
                } else {
                    match (current_machine.as_deref(), tag.as_str()) {
                        (Some("pacman"), "chip") => pacman_chip = true,
                        (Some("pacman"), "display") => pacman_display = true,
                        (Some("kinst"), "disk") => kinst_disk = true,
                        (Some("a2600"), "softwarelist") => a2600_swlist = true,
                        _ => {}
                    }
                }
            }
            Event::Empty(e) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match (current_machine.as_deref(), tag.as_str()) {
                    (Some("pacman"), "chip") => pacman_chip = true,
                    (Some("pacman"), "display") => pacman_display = true,
                    (Some("kinst"), "disk") => kinst_disk = true,
                    (Some("a2600"), "softwarelist") => a2600_swlist = true,
                    _ => {}
                }
            }
            Event::End(e) => {
                if e.name().as_ref() == b"machine" {
                    current_machine = None;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    assert!(pacman_chip, "pacman missing <chip> in real -listxml");
    assert!(pacman_display, "pacman missing <display> in real -listxml");
    assert!(kinst_disk, "kinst missing <disk> in real -listxml");
    assert!(
        a2600_swlist,
        "a2600 missing <softwarelist> in real -listxml"
    );
}

// ============================================================================
// F6: HardwareFilter INI & Scoped SearchEngine (t1_f06_01 .. t1_f06_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f06_01_hardware_filter_skips_folder_settings_ini_headers() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    fs::write(
        env.ini_dir().join("cpu.ini"),
        FixtureFactory::sample_hardware_ini(),
    )
    .expect("write cpu.ini");
    cfg.insert(
        "ini_path".into(),
        toml::Value::String(env.ini_dir().display().to_string()),
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");
    set_table_str(
        &mut cfg,
        "filter_settings",
        "search_text",
        "FOLDER_SETTINGS",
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
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    wait_close_gracefully(&driver, wid, managed);

    let no_launch = wait_for_launch_log(&mock, 1, Duration::from_millis(200));
    assert!(
        no_launch.is_empty(),
        "FOLDER_SETTINGS must not match any game: {no_launch:?}"
    );

    // Now verify Zilog Z80 matches pacman
    mock.clear_log().expect("clear log");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Zilog Z80");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Zilog Z80 config");
    let managed2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix 2");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, wid2, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid2, managed2);
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f06_02_manufacturer_search_mode_scopes_only_to_manufacturer() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="a_tribute" sourcefile="bootleg/trib.cpp">
    <description>A Namco 1985 Tribute</description>
    <year>1990</year>
    <manufacturer>Bootleg Corp</manufacturer>
    <driver status="good"/>
  </machine>
  <machine name="z_pac" sourcefile="namco/pac.cpp">
    <description>Z Pac</description>
    <year>1980</year>
    <manufacturer>Namco</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("z_pac", &[("z.bin", b"1")]),
            ("a_tribute", &[("a.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Manufacturer");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Namco");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "z_pac"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "a_tribute"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f06_03_cpu_search_mode_matches_listxml_chip_without_ini() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="a_other" sourcefile="other/a.cpp">
    <description>Alpha 68000</description>
    <year>1989</year>
    <manufacturer>Capcom</manufacturer>
    <chip type="cpu" tag="maincpu" name="Motorola 68000" clock="10000000"/>
    <driver status="good"/>
  </machine>
  <machine name="z_z80" sourcefile="other/z.cpp">
    <description>Zeta Game</description>
    <year>1982</year>
    <manufacturer>Namco</manufacturer>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("z_z80", &[("z.bin", b"1")]),
            ("a_other", &[("a.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Z80");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "z_z80"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f06_04_fulltext_search_exceeds_old_500_doc_limit() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..650 {
        xml.push_str(&format!(
            "  <machine name=\"g{i:03}\" sourcefile=\"s/g.cpp\"><description>Arcade {i:03}</description><year>1985</year><manufacturer>Maker</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(&xml),
        &[("g649", &[("g.bin", b"1")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "FullText");
    set_table_str(&mut cfg, "filter_settings", "search_text", "Arcade 649");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "g649")),
        "650th game must be reachable via FullText search without 500-result truncation"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f06_05_regex_search_valid_matches_and_invalid_pattern_does_not_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Regex");
    set_table_str(&mut cfg, "filter_settings", "search_text", "pac.*man");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );

    // Invalid regex must not crash or panic and must continue rendering cleanly
    set_table_str(&mut cfg, "filter_settings", "search_text", "[unclosed");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write invalid regex config");
    let managed2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix 2");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let shot_invalid = driver
        .capture_window_rgba(wid2)
        .expect("capture invalid regex UI");
    assert!(
        image_is_non_uniform(&shot_invalid),
        "invalid regex UI must render cleanly without blank frame"
    );
    let res2 = wait_close_gracefully(&driver, wid2, managed2);
    assert!(
        !res2.stderr.contains("panicked at"),
        "invalid regex caused panic: {}",
        res2.stderr
    );
    assert!(
        res2.status.map(|s| s.success()).unwrap_or(false),
        "invalid regex exited with failure: {:?}",
        res2.status
    );
}

// ============================================================================
// F7: MameLauncher, Background Watcher & stderr Capture (t1_f07_01 .. t1_f07_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f07_01_game_preferred_mame_overrides_global_selected_index() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let mock0 = MockMameBuilder::new()
        .with_name("mame0")
        .build_in(env.mame_bin_dir())
        .expect("build mame0");
    let mock1 = MockMameBuilder::new()
        .with_name("mame1")
        .build_in(env.mame_bin_dir())
        .expect("build mame1");
    FixtureFactory::write_dummy_rom_zip(env.roms_dir(), "pacman", &[("pacman.6e", b"ROM")])
        .expect("write pacman.zip");

    let mut cfg = FixtureFactory::base_config_table(&env, mock0.path());
    let exec1 = {
        let mut t = toml::Table::new();
        t.insert("name".into(), toml::Value::String("Mock 1".into()));
        t.insert(
            "path".into(),
            toml::Value::String(mock1.path().display().to_string()),
        );
        t.insert("version".into(), toml::Value::String("0.289 (m1)".into()));
        toml::Value::Table(t)
    };
    cfg.get_mut("mame_executables")
        .and_then(|v| v.as_array_mut())
        .expect("mame_executables")
        .push(exec1);
    cfg.insert("selected_mame_index".into(), toml::Value::Integer(0));
    set_nested_value(
        &mut cfg,
        &["game_preferred_mame", "pacman"],
        toml::Value::Integer(1),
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
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches1 = wait_for_launch_log(&mock1, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches1.is_empty(), "mame1 must receive preferred launch");
    let launches0 = wait_for_launch_log(&mock0, 1, Duration::from_millis(100));
    assert!(
        launches0.is_empty(),
        "mame0 must not receive pacman launch: {launches0:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f07_02_per_game_properties_override_default_properties_on_launch() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_nested_value(
        &mut cfg,
        &["default_game_properties", "display", "video_mode"],
        toml::Value::String("Software".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "video_mode"],
        toml::Value::String("OpenGL".into()),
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
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty());
    assert!(launches[0].args.join(" ").contains("-video opengl"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f07_03_play_session_watcher_records_exact_duration_without_idle_inflation() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(0, "", 1500),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(3200));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(2));
    assert!(!launches.is_empty());
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse config");
    let stats = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .expect("expected [game_stats.pacman]");
    assert_eq!(
        stats.get("play_count").and_then(|v| v.as_integer()),
        Some(1)
    );
    assert!(stats.get("last_played").and_then(|v| v.as_str()).is_some());
    let secs = stats
        .get("total_play_time")
        .and_then(|v| v.as_integer())
        .unwrap_or(0);
    assert!(
        (1..=3).contains(&secs),
        "total_play_time must reflect ~1.5s session without idle inflation, got {secs}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f07_04_duplicate_launches_leave_zero_zombie_child_processes() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(0, "", 600),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(150));
    driver
        .send_keys(wid, &["Return"])
        .expect("second launch attempt");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(3));
    thread::sleep(Duration::from_millis(1800));

    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        !launches.is_empty(),
        "expected at least one pacman launch in mock log"
    );
    assert_eq!(
        zombies, 0,
        "expected 0 defunct child processes, found {zombies}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f07_05_mame_nonzero_exit_stderr_surfaced_without_crashing() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(2, "Error: missing rom pacman.6e\n", 50),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
    thread::sleep(Duration::from_millis(700));
    let before = driver
        .capture_window_rgba(wid)
        .expect("capture before launch");
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(700));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    assert!(!launches.is_empty());
    let after = driver
        .capture_window_rgba(wid)
        .expect("capture after failed launch");
    wait_close_gracefully(&driver, wid, managed);

    let diff = image_rect_diff_count(&before, &after, 0, 0, after.width(), after.height(), 15);
    assert!(
        diff > 50,
        "expected UI notification/modal pixel diff after MAME failure, diff={diff}"
    );
}

// ============================================================================
// F8: BGFX Chain Discovery & Merged/Unpacked/CHD ROM Detection (t1_f08_01..05)
// ============================================================================

#[test]
fn t1_f08_01_system_bgfx_chains_json_discovery_contract() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    if !mame.bgfx_chains_dir.is_dir() {
        eprintln!("SKIP: {} missing", mame.bgfx_chains_dir.display());
        return;
    }

    for rel in ["crt-geom.json", "default.json", "xbr/xbr-lv2.json"] {
        let p = mame.bgfx_chains_dir.join(rel);
        let raw = fs::read_to_string(&p)
            .unwrap_or_else(|e| panic!("failed reading {}: {e}", p.display()));
        let cleaned = FixtureFactory::strip_json_comments(&raw);
        let val: serde_json::Value = serde_json::from_str(&cleaned)
            .unwrap_or_else(|e| panic!("failed parsing {}: {e}", p.display()));
        assert!(
            val.get("name").and_then(|v| v.as_str()).is_some(),
            "{} missing string 'name'",
            p.display()
        );
    }

    for non_json in ["README.md", "LICENSE"] {
        let p = mame.bgfx_chains_dir.join(non_json);
        if p.exists() {
            let raw = fs::read_to_string(&p).expect("read non-json");
            assert!(serde_json::from_str::<serde_json::Value>(&raw).is_err());
        }
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f08_02_extra_rom_dirs_scanned_even_when_rom_paths_empty() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    FixtureFactory::write_dummy_rom_zip(env.extra_roms_dir(), "kinst", &[("u98-l15d.bin", b"K")])
        .expect("write kinst.zip in extra_rom_dirs");
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("kinst"), "kinst")
        .expect("write kinst.chd in extra_rom_dirs");

    cfg.insert("rom_paths".into(), toml::Value::Array(vec![]));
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "kinst", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "kinst"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f08_03_unpacked_rom_directory_detected_as_available() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="galaga" sourcefile="namco/galaga.cpp">
    <description>Galaga</description>
    <year>1981</year>
    <manufacturer>Namco</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
    FixtureFactory::write_unpacked_rom_dir(env.roms_dir(), "galaga", &[("galaga.bin", b"GAL")])
        .expect("write unpacked galaga dir");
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "galaga", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "galaga"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f08_04_merged_parent_zip_makes_clone_available() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[(
            "puckman",
            &[("pm1_prg1.6e", b"PARENT"), ("pacman/pacman.6e", b"CLONE")],
        )],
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f08_05_multi_chd_available_only_when_all_required_chds_present() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) =
        setup_mock_env(MockMameBuilder::new(), &[("bm3", &[("bm3.bin", b"BM3")])]);
    let chd1 = FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97201")
        .expect("chd1");
    let chd2 = FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97202")
        .expect("chd2");
    assert!(chd1.exists() && chd2.exists());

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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "bm3", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "bm3"))
    );

    // Remove 2nd CHD -> bm3 must no longer be Available
    fs::remove_file(&chd2).expect("remove gc97202.chd");
    mock.clear_log().expect("clear log");
    let managed2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix 2");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid2, "bm3", Duration::from_millis(400));
    let launches2 = wait_for_launch_log(&mock, 1, Duration::from_millis(250));
    wait_close_gracefully(&driver, wid2, managed2);
    assert!(
        launches2.is_empty(),
        "bm3 missing second CHD must not launch: {launches2:?}"
    );
}

// ============================================================================
// F9: O(1) GameIndex & GameIndexManager Filtering (t1_f09_01 .. t1_f09_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f09_01_5000_parent_clone_catalog_navigates_without_freeze() {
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

    // Warm cache pass
    let warm = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("warm boot");
    let wwid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(12))
        .expect("wait")
        .expect("wid");
    FixtureFactory::wait_until(Duration::from_secs(10), Duration::from_millis(50), || {
        !find_files_with_prefix(&env.mameuix_cache_dir(), "games_cache_v1").is_empty()
    });
    wait_close_gracefully(&driver, wwid, warm);

    let start = Instant::now();
    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("measured boot");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(400));
    driver
        .send_keys(
            wid,
            &[
                "Down", "Down", "Down", "Down", "Down", "Down", "Down", "Down", "Down", "Down",
            ],
        )
        .expect("send 10 Down keys");
    wait_close_gracefully(&driver, wid, managed);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(8),
        "5,000-game warm navigation took too long: {elapsed:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f09_02_others_match_combines_with_and_not_or() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="fav_nochd" sourcefile="a.cpp"><description>Fav NoCHD</description><year>1980</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="chd_nofav" sourcefile="b.cpp"><description>CHD NoFav</description><year>1995</year><manufacturer>M</manufacturer><disk name="d1" sha1="1111111111111111111111111111111111111111"/><driver status="good"/></machine>
  <machine name="fav_chd" sourcefile="c.cpp"><description>Fav With CHD</description><year>1996</year><manufacturer>M</manufacturer><disk name="d2" sha1="2222222222222222222222222222222222222222"/><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("fav_nochd", &[("a.bin", b"1")]),
            ("chd_nofav", &[("b.bin", b"1")]),
            ("fav_chd", &[("c.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    cfg.insert(
        "favorite_games".into(),
        toml::Value::Array(vec![
            toml::Value::String("fav_nochd".into()),
            toml::Value::String("fav_chd".into()),
        ]),
    );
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "fav_chd"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "fav_nochd"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "chd_nofav"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f09_03_hidden_categories_excludes_matching_games() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="quizgame" sourcefile="q.cpp"><description>Quiz Game</description><year>1990</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("quizgame", &[("q.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
        ],
    );
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(
        &catver_path,
        "[Category]\nquizgame=Quiz / Japanese\npacman=Maze / Collect\n",
    )
    .expect("write catver");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    cfg.insert(
        "hidden_categories".into(),
        toml::Value::Array(vec![toml::Value::String("Quiz / Japanese".into())]),
    );
    set_table_bool(&mut cfg, "filter_settings", "apply_hidden_categories", true);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "quizgame", Duration::from_millis(350));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "quizgame"))
    );
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f09_04_catver_category_filter_scopes_game_list() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="sf2" sourcefile="sf2.cpp"><description>Street Fighter II</description><year>1991</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("sf2", &[("sf2.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
        ],
    );
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(
        &catver_path,
        "[Category]\nsf2=Fighter / Versus\npacman=Maze / Collect\n",
    )
    .expect("write catver");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    set_table_str(
        &mut cfg,
        "filter_settings",
        "catver_category",
        "Maze / Collect",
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
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "sf2", Duration::from_millis(300));
    driver.send_keys(wid, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "sf2"))
    );
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f09_05_year_range_and_selected_manufacturers_intersection() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="old_namco" sourcefile="a.cpp"><description>Old Namco</description><year>1978</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="capcom_81" sourcefile="b.cpp"><description>Capcom 81</description><year>1981</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="c.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("old_namco", &[("a.bin", b"1")]),
            ("capcom_81", &[("b.bin", b"1")]),
            ("pacman", &[("c.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "year_from", "1980");
    set_table_str(&mut cfg, "filter_settings", "year_to", "1982");
    set_nested_value(
        &mut cfg,
        &["filter_settings", "selected_manufacturers"],
        toml::Value::Array(vec![toml::Value::String("Namco".into())]),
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
    thread::sleep(Duration::from_millis(800));
    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "old_namco"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "capcom_81"))
    );
}

// ============================================================================
// F10: ROM Verification & CSV/HTML Export Reports (t1_f10_01 .. t1_f10_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f10_01_verification_passes_rompath_including_extra_rom_dirs() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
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
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    // Switch to VERIFICATION tab in Redesign topbar (310, 26) and click right-aligned "▶ Start"
    let geom = driver.get_geometry(wid).expect("get_geometry");
    driver
        .click_at(wid, 310, 26)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(400));
    driver
        .click_at(wid, geom.width as i32 - 65, 104)
        .expect("click Start verification button");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter()
                        .any(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                })
                .unwrap_or(false)
        });
    wait_close_gracefully(&driver, wid, managed);

    assert!(verify_seen, "expected -verifyroms invocation");
    let invs = mock
        .read_structured_invocations()
        .expect("read invocations");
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
}

#[test]
fn t1_f10_02_real_mame_0289_verifyroms_lowercase_and_nonzero_exit() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");

    // Missing ROM
    let missing = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(env.roms_dir())
        .args(["-verifyroms", "pacman"])
        .output()
        .expect("run -verifyroms on empty rompath");
    assert_eq!(
        missing.status.code(),
        Some(2),
        "expected exit 2 on missing romset"
    );
    let combined_missing = format!(
        "{}\n{}",
        String::from_utf8_lossy(&missing.stdout),
        String::from_utf8_lossy(&missing.stderr)
    )
    .to_lowercase();
    assert!(
        combined_missing.contains("not found"),
        "expected lowercase 'not found': {combined_missing}"
    );

    // 1-byte corrupt zip
    FixtureFactory::write_dummy_rom_zip(env.roms_dir(), "pacman", &[("pacman.6e", b"X")])
        .expect("write corrupt pacman.zip");
    let corrupt = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(env.roms_dir())
        .args(["-verifyroms", "pacman"])
        .output()
        .expect("run -verifyroms on corrupt romset");
    assert!(
        !corrupt.status.success(),
        "corrupt romset must fail -verifyroms"
    );
    let combined_corrupt = format!(
        "{}\n{}",
        String::from_utf8_lossy(&corrupt.stdout),
        String::from_utf8_lossy(&corrupt.stderr)
    )
    .to_uppercase();
    assert!(
        combined_corrupt.contains("INCORRECT") || combined_corrupt.contains("NOT FOUND"),
        "expected INCORRECT/NOT FOUND on corrupt zip: {combined_corrupt}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f10_03_single_rom_verify_targets_only_selected_game() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    cfg.insert(
        "last_selected_game".into(),
        toml::Value::String("pacman".into()),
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
    thread::sleep(Duration::from_millis(700));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    open_detail_clone_via_search(&driver, wid, "pacman");
    // Click right-aligned "Verify ROM" button in Detail actions bar
    driver
        .click_at(wid, geom.width as i32 - 215, 360)
        .expect("click Detail Verify ROM button");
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
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        verify_seen,
        "expected single-target '-verifyroms pacman' invocation"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f10_04_streaming_verify_parses_best_available_and_pause_stop_no_deadlock() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_verifyroms(
                "romset pacman is good\nromset puckman [pacman] is best available\n2 romsets found, 2 were OK.\n",
                "",
                0,
            )
            .with_verifyroms_sleep_ms(1500),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
    thread::sleep(Duration::from_millis(700));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    driver
        .click_at(wid, 310, 26)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    let before_verify = driver
        .capture_window_rgba(wid)
        .expect("capture verification before start");

    driver
        .click_at(wid, geom.width as i32 - 65, 104)
        .expect("click Start verification button");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter()
                        .any(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                })
                .unwrap_or(false)
        });
    assert!(verify_seen, "expected -verifyroms invocation in mock log");

    // Allow streamed stdout lines to render while -verifyroms is still sleeping (1.5s)
    thread::sleep(Duration::from_millis(120));

    // Exercise Pause and Stop while verification is active without deadlock
    driver
        .click_at(wid, geom.width as i32 - 163, 104)
        .expect("click Pause button");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, geom.width as i32 - 232, 104)
        .expect("click Stop button");
    thread::sleep(Duration::from_millis(300));

    let after_verify = driver
        .capture_window_rgba(wid)
        .expect("capture verification results");
    wait_close_gracefully(&driver, wid, managed);

    let diff = image_rect_diff_count(&before_verify, &after_verify, 40, 140, 1120, 620, 15);
    assert!(
        diff > 50,
        "expected verification results (incl. best available) to update UI, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f10_05_verification_with_special_chars_in_metadata_renders_cleanly() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="special" sourcefile="s.cpp">
    <description>R&amp;D &lt;Proto&gt; &quot;X&quot;, Inc.</description>
    <year>1985</year>
    <manufacturer>Test, &quot;Mfg&quot;</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml).with_verifyroms(
            "romset special is good\n1 romsets found, 1 were OK.\n",
            "",
            0,
        ),
        &[("special", &[("s.bin", b"1")])],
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
    thread::sleep(Duration::from_millis(700));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    driver
        .click_at(wid, 310, 26)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    // Note: Export CSV/HTML uses native rfd::FileDialog which cannot select a save path purely
    // opaque-box under Xvfb; Tier 5 covers escaped CSV/HTML serialization directly. Here we run
    // verification on the special-character metadata and verify UI renders without panic/errors.
    driver
        .click_at(wid, geom.width as i32 - 65, 104)
        .expect("click Start verification button");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter()
                        .any(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                })
                .unwrap_or(false)
        });
    assert!(
        verify_seen,
        "expected -verifyroms run for special-char catalog"
    );
    thread::sleep(Duration::from_millis(250));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture verification view");
    assert!(image_is_non_uniform(&shot));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));
}

// ============================================================================
// F11: Async IconManager, LRU Eviction & Packed icons.zip (t1_f11_01 .. t1_f11_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f11_01_async_icon_loading_renders_without_blocking_startup() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..50 {
        xml.push_str(&format!(
            "  <machine name=\"g{i:02}\" sourcefile=\"s.cpp\"><description>Game {i:02}</description><year>1984</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    let ico = FixtureFactory::minimal_ico_bytes([255, 40, 40, 255]);
    for i in 0..50 {
        fs::write(env.icons_dir().join(format!("g{i:02}.ico")), &ico).expect("write ico");
    }
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(false));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config without icons");

    let m_no = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn no icons");
    let wid_no = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    let shot_no = driver
        .capture_window_rgba(wid_no)
        .expect("capture without icons");
    wait_close_gracefully(&driver, wid_no, m_no);

    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config with icons");

    let start = Instant::now();
    let m_yes = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn with icons");
    let wid_yes = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "window map blocked by icon IO"
    );
    thread::sleep(Duration::from_millis(900));
    let shot_yes = driver
        .capture_window_rgba(wid_yes)
        .expect("capture with icons");
    wait_close_gracefully(&driver, wid_yes, m_yes);

    let diff = image_rect_diff_count(
        &shot_no,
        &shot_yes,
        0,
        0,
        shot_yes.width(),
        shot_yes.height(),
        15,
    );
    assert!(
        diff > 20,
        "expected rendered icon pixels to differ when show_rom_icons=true"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f11_02_packed_icons_zip_loads_without_loose_ico_files() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let ico = FixtureFactory::minimal_ico_bytes([255, 220, 0, 255]);
    FixtureFactory::write_zip(
        &env.icons_dir().join("icons.zip"),
        &[("pacman.ico", &ico), ("puckman.ico", &ico)],
        CompressionMethod::Deflated,
    )
    .expect("write icons.zip");
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(false));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config without icons");

    let m_off = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn icons off");
    let w_off = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let shot_off = driver
        .capture_window_rgba(w_off)
        .expect("capture icons off");
    wait_close_gracefully(&driver, w_off, m_off);

    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config with icons.zip");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(900));
    let shot_on = driver.capture_window_rgba(wid).expect("capture screenshot");
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));

    let diff = image_rect_diff_count(&shot_off, &shot_on, 250, 80, 140, 400, 15);
    assert!(
        diff > 10,
        "expected icons.zip to render yellow icon pixels in table icon column, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f11_03_missing_icons_do_not_trigger_60fps_repaint_cpu_loop() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..200 {
        xml.push_str(&format!(
            "  <machine name=\"m{i:03}\" sourcefile=\"s.cpp\"><description>MissingIcon {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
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
    // Wait past both initial icon batching and the 3.5s "Games loaded" toast progress animation.
    thread::sleep(Duration::from_millis(4200));

    let t0 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t0");
    thread::sleep(Duration::from_millis(2000));
    let t1 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t1");
    wait_close_gracefully(&driver, wid, managed);

    // At 100Hz USER_HZ, 2s wall = 200 ticks for 100% of 1 core; < 5% CPU is <= 12 ticks.
    let delta = t1.saturating_sub(t0);
    assert!(
        delta <= 25,
        "idle missing-icons CPU ticks over 2s too high ({delta} ticks -> repaint loop suspected)"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f11_04_icon_lru_cache_bounds_memory_during_scrolling() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..150 {
        xml.push_str(&format!(
            "  <machine name=\"ic{i:03}\" sourcefile=\"s.cpp\"><description>IconGame {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    let ico = FixtureFactory::minimal_ico_bytes([40, 120, 240, 255]);
    for i in 0..150 {
        fs::write(env.icons_dir().join(format!("ic{i:03}.ico")), &ico).expect("write ico");
    }
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    cfg.insert("max_cached_icons".into(), toml::Value::Integer(32));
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
    thread::sleep(Duration::from_millis(800));
    for _ in 0..8 {
        driver.send_keys(wid, &["Page_Down"]).expect("scroll");
        thread::sleep(Duration::from_millis(120));
    }
    let rss_kb = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        rss_kb < 600_000,
        "unexpectedly large VmRSS during icon scroll: {rss_kb} KiB"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f11_05_corrupt_ico_and_disabled_icons_cause_zero_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    fs::write(env.icons_dir().join("pacman.ico"), b"NOT_AN_ICO_HEADER").expect("write corrupt ico");
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );

    // First verify corrupt .ico with show_rom_icons=true is handled gracefully without panic
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config with show_rom_icons=true");
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn corrupt ico enabled");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let shot1 = driver
        .capture_window_rgba(w1)
        .expect("capture screenshot 1");
    assert!(image_is_non_uniform(&shot1));
    let res1 = wait_close_gracefully(&driver, w1, m1);
    assert!(
        !res1.stderr.contains("panicked at"),
        "corrupt pacman.ico caused panic with show_rom_icons=true: {}",
        res1.stderr
    );

    // Then verify show_rom_icons=false also runs cleanly
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(false));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config with show_rom_icons=false");
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn icons disabled");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let shot2 = driver
        .capture_window_rgba(w2)
        .expect("capture screenshot 2");
    assert!(image_is_non_uniform(&shot2));
    let res2 = wait_close_gracefully(&driver, w2, m2);
    assert!(!res2.stderr.contains("panicked at"));
}

// ============================================================================
// F12: Async ArtworkLoader, Bounded Cache & Packed Artwork ZIPs (t1_f12_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f12_01_async_snap_png_renders_green_hero_in_detail() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let green = FixtureFactory::solid_png_bytes(64, 64, [0, 235, 0, 255]);
    fs::write(env.snap_dir().join("pacman.png"), green).expect("write pacman.png");
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(700));
    let shot = driver.capture_window_rgba(wid).expect("capture detail");
    wait_close_gracefully(&driver, wid, managed);

    // Check inside Detail hero artwork box (x: 24..700, y: 120..310), disjoint from any top-right toast.
    let hero_has_green = shot.enumerate_pixels().any(|(x, y, p)| {
        (24..700).contains(&x) && (120..310).contains(&y) && p[1] > 180 && p[0] < 60 && p[2] < 60
    });
    assert!(
        hero_has_green,
        "expected bright green snap pixel in Detail hero artwork region"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f12_02_numbered_subdir_snap_selects_highest_numbered_frame() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let pac_dir = env.snap_dir().join("pacman");
    fs::create_dir_all(&pac_dir).expect("create snap/pacman");
    fs::write(
        pac_dir.join("0000.png"),
        FixtureFactory::solid_png_bytes(64, 64, [240, 10, 10, 255]),
    )
    .expect("write 0000.png");
    fs::write(
        pac_dir.join("0001.png"),
        FixtureFactory::solid_png_bytes(64, 64, [10, 20, 240, 255]),
    )
    .expect("write 0001.png");
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(700));
    let shot = driver.capture_window_rgba(wid).expect("capture detail");
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        image_has_pixel(&shot, |p| p[2] > 180 && p[0] < 60),
        "expected highest-numbered 0001.png blue pixels in Detail view"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f12_03_packed_snap_zip_loads_artwork_without_loose_pngs() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let yellow = FixtureFactory::solid_png_bytes(64, 64, [245, 245, 0, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[("pacman.png", &yellow)],
        CompressionMethod::Deflated,
    )
    .expect("write snap.zip");
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(700));
    let shot = driver.capture_window_rgba(wid).expect("capture detail");
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        image_has_pixel(&shot, |p| p[0] > 180 && p[1] > 180 && p[2] < 60),
        "expected yellow packed snap.zip pixels in Detail view"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f12_04_all_six_artwork_categories_load_in_media_rail() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let snap_cyan = FixtureFactory::solid_png_bytes(32, 32, [20, 220, 220, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[("pacman.png", &snap_cyan)],
        CompressionMethod::Stored,
    )
    .expect("write snap.zip");

    let title_red = FixtureFactory::solid_png_bytes(32, 32, [235, 30, 30, 255]);
    let flyer_green = FixtureFactory::solid_png_bytes(32, 32, [30, 235, 30, 255]);
    let cabinet_blue = FixtureFactory::solid_png_bytes(32, 32, [30, 30, 235, 255]);
    let marquee_yellow = FixtureFactory::solid_png_bytes(32, 32, [235, 235, 30, 255]);
    let pcb_magenta = FixtureFactory::solid_png_bytes(32, 32, [235, 30, 235, 255]);

    for (dir, key, bytes) in [
        (env.titles_dir(), "title_path", &title_red),
        (env.flyers_dir(), "flyer_path", &flyer_green),
        (env.cabinets_dir(), "cabinet_path", &cabinet_blue),
        (env.marquees_dir(), "marquee_path", &marquee_yellow),
        (env.pcbs_dir(), "pcb_path", &pcb_magenta),
    ] {
        fs::write(dir.join("pacman.png"), bytes).expect("write artwork png");
        cfg.insert(key.into(), toml::Value::String(dir.display().to_string()));
    }
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(800));
    let shot_top = driver
        .capture_window_rgba(wid)
        .expect("capture detail hero and snapshot");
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
        .expect("capture scrolled detail media rail thumbnails");
    wait_close_gracefully(&driver, wid, managed);

    // Detail hero displays Marquee (yellow) when available; media rail displays Snap (cyan),
    // Flyer (green), Cabinet (blue), and PCB (magenta).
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
            .any(|(x, y, p)| { x > 800 && y > 80 && p[0] < 80 && p[1] > 180 && p[2] < 80 }),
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

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f12_05_rapid_detail_open_close_bounds_artwork_texture_memory() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..100 {
        xml.push_str(&format!(
            "  <machine name=\"art{i:03}\" sourcefile=\"s.cpp\"><description>Art {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    let img = FixtureFactory::solid_png_bytes(128, 128, [120, 40, 200, 255]);
    let mut zip_entries: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..50 {
        zip_entries.push((format!("art{i:03}.png"), img.clone()));
    }
    let refs: Vec<(&str, &[u8])> = zip_entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &refs,
        CompressionMethod::Stored,
    )
    .expect("write snap.zip");
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(env.snap_dir().display().to_string()),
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
    for _ in 0..20 {
        driver
            .send_keys(wid, &["Space", "Escape", "Down"])
            .expect("cycle detail");
        thread::sleep(Duration::from_millis(60));
    }
    let rss_kb = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        rss_kb < 700_000,
        "unexpectedly large VmRSS during rapid artwork cycling: {rss_kb} KiB"
    );
}

// ============================================================================
// F13: Async HistoryPanel, XML Entities & DAT Parsing (t1_f13_01 .. t1_f13_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f13_01_large_10mb_history_xml_loads_async_without_blocking_ui() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let hist_path = env.dats_dir().join("history.xml");
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<history>\n");
    let padding = "A".repeat(1800);
    for i in 0..5500 {
        xml.push_str(&format!(
            "<entry><systems><system name=\"dummy{i}\"/></systems><text>{padding}</text></entry>\n"
        ));
    }
    xml.push_str("<entry><systems><system name=\"pacman\"/></systems><text>Pacman History Loaded</text></entry>\n</history>\n");
    fs::write(&hist_path, xml).expect("write 10MB history.xml");

    // Baseline without history_path
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write baseline config");
    let m0 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn without history");
    let w0 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, w0, "pacman");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w0);
    thread::sleep(Duration::from_millis(250));
    let shot_no_hist = driver
        .capture_window_rgba(w0)
        .expect("capture without history");
    wait_close_gracefully(&driver, w0, m0);

    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write with history");
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn with 10MB history");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, w1, "pacman");
    thread::sleep(Duration::from_millis(900));
    scroll_detail_to_history(&driver, w1);
    thread::sleep(Duration::from_millis(300));
    let shot_hist = driver
        .capture_window_rgba(w1)
        .expect("capture with history");
    driver
        .send_keys(w1, &["Escape"])
        .expect("Esc back to library remains responsive");
    thread::sleep(Duration::from_millis(200));
    wait_close_gracefully(&driver, w1, m1);

    let diff = image_rect_diff_count(
        &shot_no_hist,
        &shot_hist,
        0,
        200,
        shot_hist.width(),
        shot_hist.height() - 220,
        15,
    );
    assert!(diff > 50, "expected async history text to render in Detail");
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f13_02_history_xml_unescapes_generalref_entities_and_strips_contribute() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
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
    open_detail_clone_via_search(&driver, w0, "pacman");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w0);
    thread::sleep(Duration::from_millis(250));
    let shot_base = driver
        .capture_window_rgba(w0)
        .expect("capture baseline detail");
    wait_close_gracefully(&driver, w0, m0);

    let hist_path = env.dats_dir().join("history.xml");
    fs::write(&hist_path, FixtureFactory::sample_history_xml()).expect("write history.xml");
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(450));
    scroll_detail_to_history(&driver, wid);
    thread::sleep(Duration::from_millis(250));
    let shot = driver.capture_window_rgba(wid).expect("capture detail");
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("XML") && !res.stderr.contains("panicked"));

    let diff = image_rect_diff_count(
        &shot_base,
        &shot,
        24,
        240,
        shot.width().saturating_sub(48),
        shot.height().saturating_sub(260),
        15,
    );
    assert!(
        diff > 30,
        "expected unescaped history card pixels to render in Detail, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f13_03_mameinfo_dat_matches_exact_and_comma_separated_info_lists() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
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
    open_detail_via_search(&driver, w0, "sf2ce");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w0);
    thread::sleep(Duration::from_millis(200));
    let base_sf2ce = driver.capture_window_rgba(w0).expect("capture base sf2ce");
    driver.send_keys(w0, &["Escape"]).expect("back to library");
    thread::sleep(Duration::from_millis(200));
    open_detail_via_search(&driver, w0, "sf");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w0);
    thread::sleep(Duration::from_millis(200));
    let base_sf = driver.capture_window_rgba(w0).expect("capture base sf");
    wait_close_gracefully(&driver, w0, m0);

    let dat_path = env.dats_dir().join("mameinfo.dat");
    fs::write(&dat_path, FixtureFactory::sample_mameinfo_dat()).expect("write mameinfo.dat");
    cfg.insert(
        "mameinfo_dat_path".into(),
        toml::Value::String(dat_path.display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "sf2ce");
    thread::sleep(Duration::from_millis(400));
    scroll_detail_to_history(&driver, wid);
    thread::sleep(Duration::from_millis(250));
    let shot_sf2ce = driver
        .capture_window_rgba(wid)
        .expect("capture sf2ce detail");
    driver.send_keys(wid, &["Escape"]).expect("back to library");
    thread::sleep(Duration::from_millis(200));
    open_detail_via_search(&driver, wid, "sf");
    thread::sleep(Duration::from_millis(400));
    scroll_detail_to_history(&driver, wid);
    thread::sleep(Duration::from_millis(250));
    let shot_sf = driver.capture_window_rgba(wid).expect("capture sf detail");
    wait_close_gracefully(&driver, wid, managed);

    let diff_sf2ce = image_rect_diff_count(
        &base_sf2ce,
        &shot_sf2ce,
        24,
        240,
        shot_sf2ce.width().saturating_sub(48),
        shot_sf2ce.height().saturating_sub(260),
        15,
    );
    let diff_sf = image_rect_diff_count(
        &base_sf,
        &shot_sf,
        24,
        240,
        shot_sf.width().saturating_sub(48),
        shot_sf.height().saturating_sub(260),
        15,
    );
    assert!(
        diff_sf2ce > 30,
        "expected comma-separated $info=sf2,sf2ce to render for sf2ce, diff={diff_sf2ce}"
    );
    assert!(
        diff_sf > 30,
        "expected exact $info=sf to render for sf, diff={diff_sf}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f13_04_latin1_dats_load_without_utf8_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let mut latin1_bytes = b"$info=pacman\n$cmd\nCaf\xe9 Move\n$end\n".to_vec();
    let cmd_dat = env.dats_dir().join("command.dat");
    let hiscore_dat = env.dats_dir().join("hiscore.dat");
    let gameinit_dat = env.dats_dir().join("gameinit.dat");
    fs::write(&cmd_dat, &latin1_bytes).expect("write command.dat");
    latin1_bytes.extend_from_slice(b"; \xe9\n");
    fs::write(&hiscore_dat, &latin1_bytes).expect("write hiscore.dat");
    fs::write(&gameinit_dat, &latin1_bytes).expect("write gameinit.dat");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    cfg.insert(
        "command_dat_path".into(),
        toml::Value::String(cmd_dat.display().to_string()),
    );
    cfg.insert(
        "hiscore_dat_path".into(),
        toml::Value::String(hiscore_dat.display().to_string()),
    );
    cfg.insert(
        "gameinit_dat_path".into(),
        toml::Value::String(gameinit_dat.display().to_string()),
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
    thread::sleep(Duration::from_millis(800));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    assert!(image_is_non_uniform(&shot));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f13_05_history_miss_cache_clears_when_history_path_changes() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let h1 = env.dats_dir().join("history_v1.xml");
    let h2 = env.dats_dir().join("history_v2.xml");
    fs::write(&h1, "<?xml version=\"1.0\"?><history></history>").expect("write h1");
    fs::write(&h2, FixtureFactory::sample_history_xml()).expect("write h2");

    cfg.insert(
        "history_path".into(),
        toml::Value::String(h1.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write v1 config");

    let m1 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn v1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, w1, "pacman");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w1);
    thread::sleep(Duration::from_millis(200));
    let shot_v1 = driver.capture_window_rgba(w1).expect("capture v1");
    wait_close_gracefully(&driver, w1, m1);

    cfg.insert(
        "history_path".into(),
        toml::Value::String(h2.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write v2 config");
    let m2 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn v2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, w2, "pacman");
    thread::sleep(Duration::from_millis(450));
    scroll_detail_to_history(&driver, w2);
    thread::sleep(Duration::from_millis(250));
    let shot_v2 = driver.capture_window_rgba(w2).expect("capture v2");
    wait_close_gracefully(&driver, w2, m2);

    let diff = image_rect_diff_count(
        &shot_v1,
        &shot_v2,
        24,
        240,
        shot_v2.width().saturating_sub(48),
        shot_v2.height().saturating_sub(260),
        15,
    );
    assert!(
        diff > 40,
        "expected updated history.xml to render after miss cache invalidation"
    );
}

// ============================================================================
// F14: Software Lists (hash/*.xml) & Launching (t1_f14_01 .. t1_f14_05)
// ============================================================================

#[test]
fn t1_f14_01_system_hash_a2600_xml_parses_software_entries() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let xml_path = mame.hash_dir.join("a2600.xml");
    if !xml_path.is_file() {
        eprintln!("SKIP: {} missing", xml_path.display());
        return;
    }

    let xml = fs::read_to_string(&xml_path).expect("read a2600.xml");
    let mut reader = Reader::from_str(&xml);
    let mut saw_list = false;
    let mut saw_combat = false;
    let mut saw_cart = false;
    let mut saw_cloneof = false;

    loop {
        match reader.read_event().expect("parse a2600.xml") {
            Event::Start(e) | Event::Empty(e) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if tag == "softwarelist"
                    && let Ok(Some(attr)) = e.try_get_attribute("name")
                    && attr
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .ok()
                        .as_deref()
                        == Some("a2600")
                {
                    saw_list = true;
                } else if tag == "software" {
                    if let Ok(Some(attr)) = e.try_get_attribute("name")
                        && attr
                            .decoded_and_normalized_value(
                                quick_xml::XmlVersion::Implicit1_0,
                                reader.decoder(),
                            )
                            .ok()
                            .as_deref()
                            == Some("combat")
                    {
                        saw_combat = true;
                    }
                    if e.try_get_attribute("cloneof").ok().flatten().is_some() {
                        saw_cloneof = true;
                    }
                } else if tag == "part"
                    && let Ok(Some(attr)) = e.try_get_attribute("name")
                    && attr
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .ok()
                        .as_deref()
                        == Some("cart")
                {
                    saw_cart = true;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    assert!(saw_list, "missing <softwarelist name=\"a2600\">");
    assert!(saw_combat, "missing <software name=\"combat\">");
    assert!(saw_cart, "missing <part name=\"cart\">");
    assert!(saw_cloneof, "missing cloneof attribute on software entry");
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f14_02_hash_xml_with_entities_clones_and_supported_status_loads() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("a2600", &[("tia.bin", b"A2600")])],
    );
    fs::write(
        env.hash_dir().join("a2600.xml"),
        FixtureFactory::sample_software_list_xml(),
    )
    .expect("write a2600.xml");
    cfg.insert(
        "hash_path".into(),
        toml::Value::String(env.hash_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "a2600");
    thread::sleep(Duration::from_millis(500));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture a2600 detail");
    assert!(image_is_non_uniform(&shot));
    wait_close_gracefully(&driver, wid, managed);
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f14_03_software_list_launch_passes_software_rom_paths_and_item_name() {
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "a2600");
    thread::sleep(Duration::from_millis(400));
    // Click Software Lists tab below Detail title/actions bar and launch first software row
    driver
        .click_at(wid, 268, 428)
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(wid, 316, 500)
        .expect("click combat Launch button");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected a2600 combat launch");
    let args = &launches[0].args;
    assert!(
        args.iter().any(|a| a == "a2600"),
        "missing system 'a2600' in {args:?}"
    );
    assert!(
        args.iter().any(|a| a == "combat"),
        "missing software 'combat' in {args:?}"
    );
    let joined = args.join(" ");
    assert!(joined.contains(&env.software_roms_dir().display().to_string()));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f14_04_logiqx_datafile_xml_rejected_gracefully_without_crash() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("a2600", &[("tia.bin", b"A2600")])],
    );
    fs::write(
        env.hash_dir().join("a2600.xml"),
        FixtureFactory::sample_logiqx_dat_xml(),
    )
    .expect("write logiqx xml");
    cfg.insert(
        "hash_path".into(),
        toml::Value::String(env.hash_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "a2600");
    thread::sleep(Duration::from_millis(400));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f14_05_system_without_software_lists_renders_clean_detail() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    fs::write(
        env.hash_dir().join("a2600.xml"),
        FixtureFactory::sample_software_list_xml(),
    )
    .expect("write a2600.xml");
    cfg.insert(
        "hash_path".into(),
        toml::Value::String(env.hash_dir().display().to_string()),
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
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(400));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture pacman detail");
    assert!(image_is_non_uniform(&shot));
    wait_close_gracefully(&driver, wid, managed);
}

// ============================================================================
// F15: Dialogs & Shared Notifications (t1_f15_01 .. t1_f15_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f15_01_mame_finder_does_not_spam_version_subprocess_at_60fps() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let mock = MockMameBuilder::new()
        .build_in(&env.home_dir().join(".local").join("bin"))
        .expect("build mock mame in ~/.local/bin");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(2000));
    wait_close_gracefully(&driver, wid, managed);

    let invs = mock.read_invocations().expect("read mock log");
    let version_calls = invs.iter().filter(|l| l.contains("-version")).count();
    assert!(
        version_calls <= 3,
        "MameFinder/ManualPicker must not spam -version per frame (found {version_calls} calls)"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f15_02_closing_mame_finder_does_not_force_manual_dialog_or_pollute_config() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(500));
    driver
        .send_keys(wid, &["Escape"])
        .expect("close MameFinder dialog");
    thread::sleep(Duration::from_millis(300));
    wait_close_gracefully(&driver, wid, managed);

    if env.config_toml_path().exists() {
        let saved = env.parse_config_toml().expect("parse config");
        let execs = saved
            .get("mame_executables")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        // Closing MameFinder without choosing a binary must not auto-populate mame_executables
        assert_eq!(
            execs, 0,
            "unexpected mame_executables after dismissing MameFinder: {saved:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f15_03_toast_notifications_anchor_top_right_and_stack_cleanly() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(2, "Error: toast test\n", 10),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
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
    let before = driver
        .capture_window_rgba(w0)
        .expect("capture before toast");
    wait_close_gracefully(&driver, w0, m0);

    cfg.insert(
        "ini_path".into(),
        toml::Value::String("/nonexistent_ini_dir".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write warning config");
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn with warning");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, w1, "pacman", Duration::from_millis(500));
    let after = driver.capture_window_rgba(w1).expect("capture with toasts");
    wait_close_gracefully(&driver, w1, m1);

    let top_right_diff = image_rect_diff_count(
        &before,
        &after,
        after.width() / 2,
        0,
        after.width() / 2,
        after.height() / 2,
        15,
    );
    assert!(
        top_right_diff > 30,
        "expected RIGHT_TOP toast pixels to appear, diff={top_right_diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f15_04_preferences_dialog_cancel_discards_and_ok_persists_atomically() {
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

    // 1. Open Preferences, toggle "Search for new games at startup", click Cancel -> discarded
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));
    let before = driver
        .capture_window_rgba(w1)
        .expect("capture before Preferences");

    driver.click_at(w1, 130, 20).expect("click Options menu");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(w1, 152, 75)
        .expect("click Preferences item");
    thread::sleep(Duration::from_millis(350));
    let pref_open = driver
        .capture_window_rgba(w1)
        .expect("capture Preferences open");
    let open_diff = image_rect_diff_count(&before, &pref_open, 200, 100, 800, 600, 15);
    assert!(
        open_diff > 500,
        "Preferences dialog must visibly open, diff={open_diff}"
    );

    // Toggle Checkbox 0 (Search for new games at startup) then click Cancel
    driver
        .click_at(w1, 594, 306)
        .expect("toggle search_new_games checkbox");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(w1, 1101, 666)
        .expect("click Preferences Cancel");
    thread::sleep(Duration::from_millis(250));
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
        Some(true),
        "Preferences Cancel must discard modified checkbox state"
    );

    // 2. Re-open Preferences, toggle same checkbox, click OK -> persisted atomically
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));
    driver.click_at(w2, 130, 20).expect("click Options menu");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(w2, 152, 75)
        .expect("click Preferences item");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(w2, 594, 306)
        .expect("toggle search_new_games checkbox");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(w2, 1171, 666)
        .expect("click Preferences OK");
    thread::sleep(Duration::from_millis(250));
    wait_close_gracefully(&driver, w2, m2);

    let after_ok = env.parse_config_toml().expect("parse config after OK");
    assert_eq!(
        after_ok
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("search_new_games"))
            .and_then(|v| v.as_bool()),
        Some(false),
        "Preferences OK must persist modified checkbox state"
    );
    assert!(
        !env.mameuix_config_dir().join("config.toml.tmp").exists(),
        "atomic save must leave zero config.toml.tmp"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f15_05_legacy_plugin_support_info_and_properties_do_not_block_ui() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_showconfig_sleep_ms(1500),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver.send_keys(wid, &["Up"]).expect("select pacman row 0");
    thread::sleep(Duration::from_millis(120));
    let before = driver
        .capture_window_rgba(wid)
        .expect("capture before menu/dialog");

    // Trigger Tools -> Plugin Support Info (which runs a 1.5s mock -showconfig / -showplugins)
    driver.click_at(wid, 186, 20).expect("click Tools menu");
    thread::sleep(Duration::from_millis(250));
    let t_click = Instant::now();
    driver
        .click_at(wid, 254, 119)
        .expect("click Plugin Support Info");

    // Immediately click toolbar "ℹ Properties" button (187, 61) while plugin probe is still sleeping 1.5s
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, 187, 61)
        .expect("click Properties toolbar button");
    thread::sleep(Duration::from_millis(250));
    let prop_shot = driver
        .capture_window_rgba(wid)
        .expect("capture Properties dialog");
    let ui_elapsed = t_click.elapsed();

    // Allow async -showconfig / -showplugins child to finish cleanly before exit
    thread::sleep(Duration::from_millis(1600));
    let after_sleep_shot = driver
        .capture_window_rgba(wid)
        .expect("capture Properties dialog after async plugin probe");
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));

    assert!(
        ui_elapsed < Duration::from_millis(1200),
        "Plugin Support Info blocked UI thread ({ui_elapsed:?} >= 1200ms)"
    );
    // Measure inside centered Properties dialog interior (420, 180, 440, 420), which is
    // disjoint from the Tools dropdown popup so a frozen UI thread cannot pass falsely.
    let diff = image_rect_diff_count(&before, &prop_shot, 420, 180, 440, 420, 15);
    assert!(
        diff > 1000,
        "expected Properties dialog to render immediately inside centered dialog rect (420,180,440,420), diff={diff}"
    );
    let after_diff = image_rect_diff_count(&before, &after_sleep_shot, 420, 180, 440, 420, 15);
    assert!(
        after_diff > 1000,
        "expected Properties dialog to remain open after async plugin probe finished, after_diff={after_diff}"
    );
    let invs = mock.read_structured_invocations().expect("read mock log");
    assert!(
        invs.iter().any(|inv| inv
            .args
            .iter()
            .any(|a| a == "-showconfig" || a == "-showplugins")),
        "expected -showconfig or -showplugins invocation in mock log: {invs:?}"
    );
}

// ============================================================================
// F16: Redesign Library: Sorting, Clones, Filters & Keyboard Nav (t1_f16_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f16_01_redesign_keyboard_navigation_ctrl_f_enter_esc_down() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            ("puckman", &[("pm1_prg1.6e", b"P")]),
            ("pacman", &[("pacman.6e", b"C")]),
        ],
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
    thread::sleep(Duration::from_millis(700));

    driver.send_keys(wid, &["ctrl+f"]).expect("Ctrl+F");
    thread::sleep(Duration::from_millis(120));
    driver.type_text(wid, "pacman").expect("type pacman");
    thread::sleep(Duration::from_millis(450));
    // Unfocus search TextEdit via Tab, open Detail with Space, Esc back, Down, Return to launch
    driver
        .send_keys(wid, &["Tab", "Down", "Space"])
        .expect("Tab/Down/Space open Detail");
    thread::sleep(Duration::from_millis(250));
    driver
        .send_keys(wid, &["Escape", "Down", "Return"])
        .expect("Esc/Down/Return launch");

    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);
    assert!(!launches.is_empty(), "expected keyboard nav launch");
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f16_02_clones_discoverable_in_search_favorites_and_available() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"CLONE_ONLY")])],
    );
    cfg.insert(
        "favorite_games".into(),
        toml::Value::Array(vec![toml::Value::String("pacman".into())]),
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
    set_nested_value(
        &mut cfg,
        &["filter_settings", "other_filters", "show_favorites"],
        toml::Value::Boolean(true),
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
    thread::sleep(Duration::from_millis(800));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman")),
        "available favorite clone 'pacman' must not be hidden in Redesign even when parent 'puckman' is Missing"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f16_03_multi_column_sorting_persisted_and_orders_first_row() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="newer" sourcefile="n.cpp"><description>Alpha Newer</description><year>1999</year><manufacturer>Zeta</manufacturer><driver status="good"/></machine>
  <machine name="older" sourcefile="o.cpp"><description>Zeta Older</description><year>1979</year><manufacturer>Alpha</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[("newer", &[("n.bin", b"1")]), ("older", &[("o.bin", b"1")])],
    );
    cfg.insert("sort_column".into(), toml::Value::String("Year".into()));
    cfg.insert(
        "sort_direction".into(),
        toml::Value::String("Ascending".into()),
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
    thread::sleep(Duration::from_millis(800));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    // Open sorted Row 0 (450, 109) into Detail and click Play
    driver
        .click_at(wid, 450, 109)
        .expect("open first sorted row Detail");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, geom.width as i32 - 65, 360)
        .expect("click Detail PLAY button");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "older")),
        "Year Ascending must place 1979 'older' before 1999 'newer': {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f16_04_collections_recent_and_most_played_filter_accurately() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="galaga" sourcefile="g.cpp"><description>Alpha Never Played</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man Played</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("galaga", &[("g.bin", b"1")]),
            ("pacman", &[("pacman.6e", b"ROM")]),
        ],
    );
    set_nested_value(
        &mut cfg,
        &["game_stats", "pacman", "play_count"],
        toml::Value::Integer(5),
    );
    set_nested_value(
        &mut cfg,
        &["game_stats", "pacman", "last_played"],
        toml::Value::String("2026-12-04T09:00:00Z".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_stats", "pacman", "total_play_time"],
        toml::Value::Integer(120),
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
    let geom = driver.get_geometry(wid).expect("get_geometry");
    let before = driver
        .capture_window_rgba(wid)
        .expect("capture All Games table");

    // In Redesign sidebar (library.rs:335-366), All/Available/Favorites/Missing/Issues occupy
    // rows 0..4 (y ~ 145..294); Recently Played / Most Played sit below Issues at y ~ 330 / 367.
    driver
        .click_at(wid, 110, 330)
        .expect("click Recently Played collection");
    thread::sleep(Duration::from_millis(350));
    let after = driver
        .capture_window_rgba(wid)
        .expect("capture Recently Played collection");
    let table_diff = image_rect_diff_count(&before, &after, 250, 80, 900, 300, 15);
    assert!(
        table_diff > 30,
        "expected Recently Played collection to filter out unplayed 'galaga', table_diff={table_diff}"
    );

    // Launch remaining Row 0 and verify it is pacman (not Alpha Never Played 'galaga')
    driver.click_at(wid, 450, 109).expect("open Row 0 Detail");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, geom.width as i32 - 65, 360)
        .expect("click Detail PLAY button");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "galaga"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f16_05_redesign_manufacturer_and_catver_filters_intersect() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            ("pacman", &[("pacman.6e", b"1")]),
            ("kinst", &[("u98-l15d.bin", b"1")]),
        ],
    );
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(&catver_path, FixtureFactory::sample_catver_ini()).expect("write catver");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );
    set_nested_value(
        &mut cfg,
        &["filter_settings", "selected_manufacturers"],
        toml::Value::Array(vec![toml::Value::String("Namco (Midway license)".into())]),
    );
    set_table_str(
        &mut cfg,
        "filter_settings",
        "catver_category",
        "Maze / Collect",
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
    thread::sleep(Duration::from_millis(800));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    // Promoted parent puckman is Row 0; matching clone pacman is auto-expanded at Row 1 (y=153).
    driver
        .click_at(wid, 450, 153)
        .expect("open filtered clone Row 1 Detail");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, geom.width as i32 - 65, 360)
        .expect("click Detail PLAY button");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "kinst"))
    );
}

// ============================================================================
// F17: Redesign Detail, Properties, Shaders & stderr UI (t1_f17_01 .. t1_f17_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f17_01_detail_renders_real_listxml_chip_and_display_specs() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml_nospec = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp">
    <description>Pac-Man</description>
    <year>1980</year>
    <manufacturer>Namco</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let xml_withspec = r#"<?xml version="1.0"?>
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
</mame>"#;

    // 1. Same game WITHOUT <chip>/<display> metadata
    let (env0, _m0, cfg0) = setup_mock_env(MockMameBuilder::new().with_listxml(xml_nospec), &[]);
    env0.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg0))
        .expect("write nospec config");
    let m0 = env0
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn nospec");
    let w0 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w0, "pacman");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(w0, 160, 428).expect("click Hardware tab");
    thread::sleep(Duration::from_millis(350));
    let shot_nospec = driver
        .capture_window_rgba(w0)
        .expect("capture pacman without specs");
    wait_close_gracefully(&driver, w0, m0);

    // 2. Identical game WITH <chip>/<display> metadata -> any diff proves hardware/display rendering
    let (env1, _m1, cfg1) = setup_mock_env(MockMameBuilder::new().with_listxml(xml_withspec), &[]);
    env1.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg1))
        .expect("write withspec config");
    let m1 = env1
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn withspec");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w1, "pacman");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(w1, 160, 428).expect("click Hardware tab");
    thread::sleep(Duration::from_millis(350));
    let shot_withspec = driver
        .capture_window_rgba(w1)
        .expect("capture pacman with specs");
    wait_close_gracefully(&driver, w1, m1);

    let diff = image_rect_diff_count(
        &shot_nospec,
        &shot_withspec,
        0,
        380,
        shot_withspec.width(),
        shot_withspec.height() - 380,
        15,
    );
    assert!(
        diff > 30,
        "Detail hardware/display specs for identical pacman must render distinct metadata, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f17_02_detail_play_updates_play_count_and_stats_via_watcher() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(0, "", 1100),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
    thread::sleep(Duration::from_millis(700));
    let geom = driver.get_geometry(wid).expect("get_geometry");
    open_detail_clone_via_search(&driver, wid, "pacman");
    driver
        .click_at(wid, geom.width as i32 - 65, 360)
        .expect("click Detail PLAY button");
    thread::sleep(Duration::from_millis(1600));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(2));
    assert!(!launches.is_empty());
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse config");
    let stats = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .expect("expected game_stats.pacman");
    assert_eq!(
        stats.get("play_count").and_then(|v| v.as_integer()),
        Some(1)
    );
    assert!(
        stats
            .get("total_play_time")
            .and_then(|v| v.as_integer())
            .unwrap_or(0)
            >= 1
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f17_03_per_game_properties_override_applies_only_to_configured_game() {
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

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    driver.send_keys(wid, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "galaga", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(launches.len(), 2);
    let pac_args = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "pacman"))
        .unwrap()
        .args
        .join(" ");
    let gal_args = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "galaga"))
        .unwrap()
        .args
        .join(" ");
    assert!(pac_args.contains("-bgfx_screen_chains crt-geom"));
    assert!(!gal_args.contains("crt-geom"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f17_04_bgfx_chain_discovery_and_nested_chain_launch_args() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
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
        &[
            "game_properties",
            "pacman",
            "advanced",
            "bgfx_settings",
            "screen_chains",
        ],
        toml::Value::String("xbr/xbr-lv2".into()),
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
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty());
    let joined = launches[0].args.join(" ");
    assert!(joined.contains("-video bgfx"));
    assert!(joined.contains("-bgfx_screen_chains xbr/xbr-lv2"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f17_05_redesign_surfaces_mame_stderr_error_in_ui() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(6, "Error: invalid option -bogus\n", 50),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
    thread::sleep(Duration::from_millis(700));
    let before = driver.capture_window_rgba(wid).expect("capture before");
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(600));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    assert!(!launches.is_empty());
    let after = driver
        .capture_window_rgba(wid)
        .expect("capture after stderr error");
    wait_close_gracefully(&driver, wid, managed);

    let diff = image_rect_diff_count(&before, &after, 0, 0, after.width(), after.height(), 15);
    assert!(
        diff > 50,
        "expected Redesign UI error banner/modal pixel diff, diff={diff}"
    );
}

// ============================================================================
// F18: Legacy Shells Compatibility (LegacyDock & LegacyClassic) (t1_f18_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f18_01_legacy_dock_renders_and_persists_dock_state_json() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let shot = driver.capture_window_rgba(wid).expect("capture LegacyDock");
    assert!(image_is_non_uniform(&shot));
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse config");
    let dock_json = saved
        .get("dock_state_json")
        .and_then(|v| v.as_str())
        .expect("dock_state_json must be saved on exit in LegacyDock");
    let parsed: serde_json::Value = serde_json::from_str(dock_json).expect("valid dock_state_json");
    assert!(!parsed.is_null());
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f18_02_legacy_classic_table_and_list_view_modes_render_cleanly() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    for view_mode in ["Table", "List"] {
        let (env, _mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new(),
            &[("pacman", &[("pacman.6e", b"ROM")])],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        cfg.insert("view_mode".into(), toml::Value::String(view_mode.into()));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait")
            .expect("wid");
        thread::sleep(Duration::from_millis(600));
        let shot = driver.capture_window_rgba(wid).expect("capture view_mode");
        assert!(
            image_is_non_uniform(&shot),
            "LegacyClassic {view_mode} blank"
        );
        wait_close_gracefully(&driver, wid, managed);
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f18_03_legacy_dock_recovers_gracefully_from_corrupt_dock_state_json() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    cfg.insert(
        "dock_state_json".into(),
        toml::Value::String("{corrupt".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write corrupt dock config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture recovered LegacyDock");
    assert!(image_is_non_uniform(&shot));
    wait_close_gracefully(&driver, wid, managed);

    let saved = env.parse_config_toml().expect("parse config");
    let dock_json = saved
        .get("dock_state_json")
        .and_then(|v| v.as_str())
        .expect("recovered dock_state_json saved");
    assert!(serde_json::from_str::<serde_json::Value>(dock_json).is_ok());
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f18_04_legacy_classic_show_fps_preference_toggles_overlay() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut shots = Vec::new();
    for show_fps in [false, true] {
        let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        set_table_bool(&mut cfg, "preferences", "show_fps", show_fps);
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait")
            .expect("wid");
        thread::sleep(Duration::from_millis(600));
        shots.push(driver.capture_window_rgba(wid).expect("capture"));
        wait_close_gracefully(&driver, wid, managed);
    }

    let diff = image_rect_diff_count(
        &shots[0],
        &shots[1],
        0,
        0,
        shots[1].width(),
        shots[1].height(),
        15,
    );
    assert!(
        diff > 20,
        "show_fps=true must render FPS indicator difference, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t1_f18_05_legacy_classic_handles_empty_catalog_and_single_game_launch() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let empty_xml = "<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\"></mame>\n";
    let (env0, _mock0, mut cfg0) =
        setup_mock_env(MockMameBuilder::new().with_listxml(empty_xml), &[]);
    set_table_str(&mut cfg0, "preferences", "ui_shell", "LegacyClassic");
    env0.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg0))
        .expect("write empty catalog config");

    let m0 = env0
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn empty LegacyClassic");
    let w0 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let res0 = wait_close_gracefully(&driver, w0, m0);
    assert!(!res0.stderr.contains("panicked at"));

    // Single-game LegacyClassic launch + config save
    let single_xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env1, mock1, mut cfg1) = setup_mock_env(
        MockMameBuilder::new().with_listxml(single_xml),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg1, "preferences", "ui_shell", "LegacyClassic");
    env1.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg1))
        .expect("write single game config");

    let m1 = env1
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn 1-game LegacyClassic");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, w1, Duration::from_millis(400));
    let launches = wait_for_launch_log(&mock1, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w1, m1);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
    assert!(env1.parse_config_toml().is_ok());
}
