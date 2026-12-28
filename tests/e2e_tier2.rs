mod common;

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage};
use zip::CompressionMethod;

use common::{
    BriefRunResult, FixtureFactory, IsolatedEnv, ManagedMameuix, MockInvocation, MockMameBuilder,
    MockMameHandle, X11Driver, XvfbGuard, count_defunct_children, find_system_mame,
    image_has_pixel, image_is_non_uniform, image_median_luma, image_median_rgb_in_rect,
    image_rect_diff_count, pixel_luma, proc_cpu_ticks, proc_vm_rss_kb, repo_root,
    write_executable_script,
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
    let mut cfg = FixtureFactory::base_config_table(&env, mock.path());
    // Pin deterministic 1200x800 viewport geometry across setup_mock_env tests so
    // calibrated coordinates stay independent of M4's 1280x720 fresh-config default.
    cfg.insert("window_width".into(), toml::Value::Float(1200.0));
    cfg.insert("window_height".into(), toml::Value::Float(800.0));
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
    thread::sleep(Duration::from_millis(250));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear retained search query");
    thread::sleep(Duration::from_millis(100));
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
        .send_keys(wid, &["Down"])
        .expect("send Down to select first row");
    thread::sleep(Duration::from_millis(80));
    driver
        .send_keys(wid, &["Return"])
        .expect("send Return to launch selected row");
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
        .send_keys(wid, &["Down"])
        .expect("send Down to select promoted parent Row 0");
    thread::sleep(Duration::from_millis(80));
    driver
        .send_keys(wid, &["Down"])
        .expect("send Down to select expanded clone Row 1");
    thread::sleep(Duration::from_millis(80));
    driver
        .send_keys(wid, &["Return"])
        .expect("send Return to launch expanded clone Row 1");
    thread::sleep(wait_after_enter);
}

fn open_detail_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
    driver
        .click_at(wid, 450, 109)
        .expect("click first result row to open Detail");
    thread::sleep(Duration::from_millis(350));
}

fn open_detail_clone_via_search(driver: &X11Driver, wid: u64, query: &str) {
    focus_and_replace_search(driver, wid, query);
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
    driver
        .send_keys(wid, &["Up"])
        .expect("select first row in LegacyClassic");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, 68, 61)
        .expect("click LegacyClassic toolbar Play button");
    thread::sleep(wait_after);
}

fn trigger_legacy_preferences_save(driver: &X11Driver, wid: u64) {
    // Toggle LegacyClassic toolbar List -> Table view to trigger save_config()
    // cleanly at y=50 (independent of dialog height) while keeping ViewMode::Table.
    driver
        .click_at(wid, 447, 61)
        .expect("click List view toggle");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(wid, 358, 61)
        .expect("click Table view toggle");
    thread::sleep(Duration::from_millis(200));
}

fn image_has_pixel_in_rect(
    img: &RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    pred: impl Fn(Rgba<u8>) -> bool,
) -> bool {
    let x_end = (x + w).min(img.width());
    let y_end = (y + h).min(img.height());
    for py in y.min(img.height())..y_end {
        for px in x.min(img.width())..x_end {
            if pred(*img.get_pixel(px, py)) {
                return true;
            }
        }
    }
    false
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

fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> io::Result<Output> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let mut out_pipe = child.stdout.take().expect("stdout piped");
    let mut err_pipe = child.stderr.take().expect("stderr piped");

    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });

    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("command timed out after {timeout:?}"),
            ));
        }
        thread::sleep(Duration::from_millis(25));
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn bump_file_mtime_and_size(path: &Path, suffix: &[u8]) -> io::Result<()> {
    thread::sleep(Duration::from_millis(1100));
    let mut bytes = fs::read(path)?;
    bytes.extend_from_slice(suffix);
    fs::write(path, bytes)
}

// ============================================================================
// F1: Repo, Dependencies & Packaging Hygiene (t2_f01_01 .. t2_f01_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f01_01_ci_workflow_runs_all_targets_with_deny_warnings() {
    let ci_path = repo_root().join(".github").join("workflows").join("ci.yml");
    let ci_yml = fs::read_to_string(&ci_path).expect("read .github/workflows/ci.yml");

    assert!(
        ci_yml.contains("cargo clippy"),
        "ci.yml missing cargo clippy"
    );
    assert!(
        ci_yml.contains("--all-targets"),
        "ci.yml clippy missing --all-targets"
    );
    assert!(
        ci_yml.contains("-D warnings"),
        "ci.yml clippy missing -D warnings"
    );
    assert!(
        !ci_yml.contains("cargo test --bin mameuix"),
        "ci.yml must not restrict cargo test to --bin mameuix"
    );
    assert!(
        ci_yml.contains("libxkbcommon-dev"),
        "ci.yml missing libxkbcommon-dev"
    );
    assert!(
        ci_yml.contains("libwayland-dev"),
        "ci.yml missing libwayland-dev"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f01_02_cargo_clippy_all_targets_zero_warnings() {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(repo_root()).args([
        "clippy",
        "--all-targets",
        "--locked",
        "--offline",
        "--no-deps",
        "--",
        "-D",
        "warnings",
    ]);
    let output = run_command_with_timeout(&mut cmd, Duration::from_secs(60))
        .expect("run cargo clippy --all-targets");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "cargo clippy --all-targets failed ({}): {stderr}",
        output.status
    );
    assert!(
        !stderr
            .lines()
            .any(|l| l.starts_with("error:") || l.starts_with("warning:")),
        "cargo clippy emitted errors/warnings:\n{stderr}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f01_03_cargo_tree_zero_glslang_or_tantivy() {
    let mut tree_cmd = Command::new("cargo");
    tree_cmd.current_dir(repo_root()).args([
        "tree",
        "--locked",
        "--offline",
        "-e",
        "normal,dev,build",
    ]);
    let out =
        run_command_with_timeout(&mut tree_cmd, Duration::from_secs(15)).expect("run cargo tree");
    assert!(
        out.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.trim().is_empty(),
        "cargo tree output unexpectedly empty"
    );

    let forbidden = [
        "glslang",
        "naga",
        "glsl-lang",
        "lazy_static",
        "num_cpus",
        "tantivy",
    ];
    for line in stdout.lines() {
        for crate_name in forbidden {
            let needle = format!("{crate_name} v");
            let is_crate_token =
                line.split_whitespace().any(|tok| tok == crate_name) && line.contains(&needle);
            assert!(
                !is_crate_token,
                "removed crate '{crate_name}' still present in cargo tree line: {line}"
            );
        }
    }

    for pkg in ["glslang", "tantivy"] {
        let mut inv_cmd = Command::new("cargo");
        inv_cmd.current_dir(repo_root()).args([
            "tree",
            "--locked",
            "--offline",
            "-e",
            "normal,dev,build",
            "-i",
            pkg,
        ]);
        let inv_out = run_command_with_timeout(&mut inv_cmd, Duration::from_secs(15))
            .expect("run cargo tree -i");
        assert!(
            !inv_out.status.success(),
            "cargo tree -i {pkg} succeeded unexpectedly: {}",
            String::from_utf8_lossy(&inv_out.stdout)
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f01_04_zero_println_or_eprintln_in_runtime_src() {
    let mut files = Vec::new();
    collect_rs_files(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty());

    for path in files {
        let content = fs::read_to_string(&path).expect("read src file");
        let non_test = content.split("#[cfg(test)]").next().unwrap_or(&content);
        for (idx, line) in non_test.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains("println!(") && !trimmed.contains("eprintln!("),
                "{}:{} contains println!/eprintln!: {trimmed}",
                path.display(),
                idx + 1
            );
        }
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f01_05_no_allow_dead_code_in_src_or_tier_tests() {
    let root = repo_root();
    let mut files = Vec::new();
    collect_rs_files(&root.join("src"), &mut files);
    for rel in [
        "tests/e2e_harness_self_test.rs",
        "tests/e2e_tier1.rs",
        "tests/e2e_tier2.rs",
    ] {
        let p = root.join(rel);
        if p.exists() {
            files.push(p);
        }
    }

    let needle = concat!("#![allow(", "dead_code)]");
    for path in files {
        let content = fs::read_to_string(&path).expect("read source file");
        for (idx, line) in content.lines().enumerate() {
            assert!(
                !line.trim_start().starts_with(needle),
                "{}:{} must not contain {needle}",
                path.display(),
                idx + 1
            );
        }
    }
}

// ============================================================================
// F2: AppConfig, Legacy Migration, Atomic Save & UI Persistence (t2_f02_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f02_01_corrupted_filter_settings_salvages_paths_executables_and_ui_shell() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, _) = setup_mock_env(MockMameBuilder::new(), &[]);
    let roms_s = env.roms_dir().display().to_string();
    let snap_s = env.snap_dir().display().to_string();
    let mock_s = mock.path().display().to_string();

    let corrupt_toml = format!(
        r#"selected_mame_index = 0
rom_paths = ["{roms_s}"]
snap_path = "{snap_s}"

[[mame_executables]]
name = "Mock MAME"
path = "{mock_s}"
version = "0.289 (mock)"
total_games = 0
working_games = 0

[filter_settings]
broken = [unterminated

[preferences]
ui_shell = "LegacyClassic"
"#
    );
    env.write_config_toml(&corrupt_toml)
        .expect("write corrupted config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(450));
    trigger_legacy_preferences_save(&driver, wid);
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(
        !res.stderr.contains("panicked at"),
        "corrupt config triggered panic: {}",
        res.stderr
    );

    let saved = env.parse_config_toml().expect("salvaged config must parse");
    let rom_paths = saved
        .get("rom_paths")
        .and_then(|v| v.as_array())
        .expect("rom_paths preserved");
    assert!(
        rom_paths
            .iter()
            .any(|v| v.as_str() == Some(roms_s.as_str()))
    );
    assert_eq!(
        saved.get("snap_path").and_then(|v| v.as_str()),
        Some(snap_s.as_str())
    );
    let exec_path = saved
        .get("mame_executables")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("path"))
        .and_then(|v| v.as_str());
    assert_eq!(exec_path, Some(mock_s.as_str()));
    let ui_shell = saved
        .get("preferences")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("ui_shell"))
        .and_then(|v| v.as_str());
    assert_eq!(ui_shell, Some("LegacyClassic"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f02_02_redesign_flag_on_legacy_dock_renders_redesign_without_mutating_config() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    set_table_bool(&mut cfg, "preferences", "use_dock_layout", true);
    cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write LegacyDock config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &["--redesign"])
        .expect("spawn mameuix --redesign");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(500));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    wait_close_gracefully(&driver, wid, managed);

    let luma = image_median_luma(&shot);
    assert!(
        luma < 70,
        "expected dark Redesign shell under --redesign, got median luma {luma}"
    );
    let saved = env
        .parse_config_toml()
        .expect("parse config after --redesign");
    let prefs = saved
        .get("preferences")
        .and_then(|v| v.as_table())
        .expect("preferences");
    assert_eq!(
        prefs.get("ui_shell").and_then(|v| v.as_str()),
        Some("LegacyDock")
    );
    assert_eq!(
        prefs.get("use_dock_layout").and_then(|v| v.as_bool()),
        Some(true)
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f02_03_atomic_save_ignores_stale_tmp_and_leaves_no_tmp_file() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    let before = FixtureFactory::toml_table_to_string(&cfg);
    env.write_config_toml(&before).expect("write config");
    let tmp_path = env.mameuix_config_dir().join("config.toml.tmp");
    fs::write(&tmp_path, b"CORRUPT_LEFTOVER").expect("write stale config.toml.tmp");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(450));
    trigger_legacy_preferences_save(&driver, wid);
    wait_close_gracefully(&driver, wid, managed);

    // Each save writes its own temporary file, so a leftover does no harm.
    let after = fs::read_to_string(env.mameuix_config_dir().join("config.toml")).expect("config");
    assert_ne!(after, before, "Preferences OK must save the settings");
    assert!(!after.contains("CORRUPT_LEFTOVER"));
    let leftovers: Vec<_> = fs::read_dir(env.mameuix_config_dir())
        .expect("read config folder")
        .map(|entry| entry.expect("entry").file_name())
        .filter(|name| name != "config.toml.tmp" && name.to_string_lossy().contains(".tmp"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "a save left files behind: {leftovers:?}"
    );
    let saved = env
        .parse_config_toml()
        .expect("config.toml must parse cleanly");
    assert!(saved.contains_key("rom_paths"));
    assert!(saved.contains_key("mame_executables"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f02_04_unknown_toml_keys_and_missing_optionals_deserialize_via_serde_default() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, _) = setup_mock_env(MockMameBuilder::new(), &[]);
    let toml_with_unknowns = format!(
        r#"future_key = 42
rom_paths = ["{}"]

[[mame_executables]]
name = "Mock MAME"
path = "{}"
version = "0.289 (mock)"

[preferences]
unknown_pref = true

[filter_settings]
unknown_filter = "x"

[default_game_properties.miscellaneous]
unknown_misc = "y"

[game_stats.pacman]
unknown_stat = 9
play_count = 1
"#,
        env.roms_dir().display(),
        mock.path().display()
    );
    env.write_config_toml(&toml_with_unknowns)
        .expect("write forward-compat config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("window must map");
    thread::sleep(Duration::from_millis(400));
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(
        !res.stderr.contains("panicked at"),
        "stderr: {}",
        res.stderr
    );
    assert!(res.status.map(|s| s.success()).unwrap_or(false));

    let saved = env.parse_config_toml().expect("parse config");
    assert!(
        saved
            .get("mame_executables")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false)
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f02_05_empty_and_nonexistent_config_return_clean_default() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    // Subcase A: nonexistent config.toml
    let env_a = IsolatedEnv::new().expect("IsolatedEnv A");
    MockMameBuilder::new()
        .build_in(&env_a.home_dir().join(".local").join("bin"))
        .expect("build mock");
    let m_a = env_a
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn nonexistent config");
    let w_a = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(450));
    let shot_a = driver.capture_window_rgba(w_a).expect("capture A");
    assert!(image_is_non_uniform(&shot_a));
    let res_a = wait_close_gracefully(&driver, w_a, m_a);
    assert!(!res_a.stderr.contains("panicked at"));
    if env_a.config_toml_path().exists() {
        let saved_a = env_a.parse_config_toml().expect("parse saved A");
        let shell_a = saved_a
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("ui_shell"))
            .and_then(|v| v.as_str());
        assert!(matches!(shell_a, None | Some("RedesignPreview")));
    }

    // Subcase B: 0-byte empty config.toml
    let env_b = IsolatedEnv::new().expect("IsolatedEnv B");
    MockMameBuilder::new()
        .build_in(&env_b.home_dir().join(".local").join("bin"))
        .expect("build mock B");
    env_b.write_config_toml("").expect("write empty config");
    let m_b = env_b
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn empty config");
    let w_b = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(450));
    let shot_b = driver.capture_window_rgba(w_b).expect("capture B");
    assert!(image_is_non_uniform(&shot_b));
    let res_b = wait_close_gracefully(&driver, w_b, m_b);
    assert!(!res_b.stderr.contains("panicked at"));
    if env_b.config_toml_path().exists() {
        let saved_b = env_b.parse_config_toml().expect("parse saved B");
        let shell_b = saved_b
            .get("preferences")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("ui_shell"))
            .and_then(|v| v.as_str());
        assert!(matches!(shell_b, None | Some("RedesignPreview")));
    }
}

// ============================================================================
// F3: Theme Colors, Contrast & Premultiplied RGBA Safety (t2_f03_01 .. 05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f03_01_zero_from_rgba_premultiplied_calls_in_src() {
    let mut files = Vec::new();
    collect_rs_files(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty());

    for path in files {
        let content = fs::read_to_string(&path).expect("read src file");
        let non_test = content.split("#[cfg(test)]").next().unwrap_or(&content);
        for (idx, line) in non_test.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains("from_rgba_premultiplied("),
                "{}:{} uses from_rgba_premultiplied(: {trimmed}",
                path.display(),
                idx + 1
            );
        }
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f03_02_light_classic_contrast_dark_text_on_light_bg_in_table_and_list() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    for view_mode in ["Table", "List"] {
        let (env, _mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new(),
            &[("pacman", &[("pacman.6e", b"ROM")])],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        cfg.insert("theme".into(), toml::Value::String("LightClassic".into()));
        cfg.insert("view_mode".into(), toml::Value::String(view_mode.into()));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn LightClassic");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(600));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        wait_close_gracefully(&driver, wid, managed);

        let median = image_median_luma(&shot);
        assert!(
            median > 180,
            "LightClassic {view_mode} median luma must be > 180, got {median}"
        );
        assert!(
            image_has_pixel(&shot, |p| pixel_luma(p) < 85),
            "LightClassic {view_mode} must render dark legible text"
        );
        let central = image_median_rgb_in_rect(
            &shot,
            shot.width() / 3,
            shot.height() / 4,
            shot.width() / 3,
            shot.height() / 2,
        );
        assert!(
            central[0] > 200 && central[1] > 200 && central[2] > 200,
            "LightClassic {view_mode} central list bg must be bright, got {central:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f03_03_legacy_game_list_and_list_view_respect_distinct_themes() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    for view_mode in ["Table", "List"] {
        let mut central_by_theme = Vec::new();
        for theme in ["OceanBlue", "RetroAmber"] {
            let (env, _mock, mut cfg) = setup_mock_env(
                MockMameBuilder::new(),
                &[("pacman", &[("pacman.6e", b"ROM")])],
            );
            set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
            cfg.insert("theme".into(), toml::Value::String(theme.into()));
            cfg.insert("view_mode".into(), toml::Value::String(view_mode.into()));
            env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
                .expect("write config");

            let managed = env
                .spawn_mameuix_with_xvfb(&xvfb, &[])
                .expect("spawn mameuix");
            let wid = driver
                .wait_for_window("MAMEUIx", Duration::from_secs(8))
                .expect("wait_for_window")
                .expect("wid");
            thread::sleep(Duration::from_millis(650));
            let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
            let central = image_median_rgb_in_rect(
                &shot,
                shot.width() / 3,
                shot.height() / 4,
                shot.width() / 3,
                shot.height() / 2,
            );
            central_by_theme.push((theme, central));
            wait_close_gracefully(&driver, wid, managed);
        }

        let ocean = central_by_theme[0].1;
        let amber = central_by_theme[1].1;
        assert!(
            ocean[2] > ocean[0].saturating_add(15),
            "{view_mode} OceanBlue central list must be blue-tinted, got {ocean:?}"
        );
        assert!(
            amber[0] > amber[2].saturating_add(15),
            "{view_mode} RetroAmber central list must be amber/red-tinted, got {amber:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f03_04_all_eleven_themes_render_bounded_colors_without_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    let themes = [
        "DarkBlue",
        "DarkGrey",
        "ArcadePurple",
        "LightClassic",
        "NeonGreen",
        "SunsetOrange",
        "OceanBlue",
        "MidnightBlack",
        "ForestGreen",
        "RetroAmber",
        "ModernSpacious",
    ];
    for theme in themes {
        let (env, _mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new(),
            &[("pacman", &[("pacman.6e", b"ROM")])],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        cfg.insert("theme".into(), toml::Value::String(theme.into()));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write theme config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn theme");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(450));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        let res = wait_close_gracefully(&driver, wid, managed);

        assert!(!res.stderr.contains("panicked at"), "{theme} panicked");
        assert!(image_is_non_uniform(&shot), "{theme} rendered uniform");
        assert!(
            image_has_pixel(&shot, |p| pixel_luma(p) < 120),
            "{theme} missing dark/mid pixels"
        );
        assert!(
            image_has_pixel(&shot, |p| pixel_luma(p) > 140),
            "{theme} missing bright/text pixels"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f03_05_unknown_theme_name_falls_back_safely_without_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    cfg.insert("theme".into(), toml::Value::String("InvalidTheme99".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write invalid theme config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(450));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    trigger_legacy_preferences_save(&driver, wid);
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    let saved = env.parse_config_toml().expect("parse config");
    let saved_theme = saved.get("theme").and_then(|v| v.as_str());
    assert_ne!(
        saved_theme,
        Some("InvalidTheme99"),
        "invalid theme name should recover to a valid theme"
    );
}

// ============================================================================
// F4: GameProperties::to_mame_args(), PartialEq & split_custom_args (t2_f04)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f04_01_negative_overrides_and_linux_platform_exclusions_on_launch() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "display", "run_in_window"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "display",
            "start_out_maximized",
        ],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "display",
            "enforce_aspect_ratio",
        ],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "display",
            "use_non_integer_scaling",
        ],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "display",
            "use_bilinear_filtering",
        ],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "screen", "sleep_when_idle"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "screen", "triple_buffering"],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "use_samples"],
        toml::Value::Boolean(false),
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
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected pacman launch");
    let args = &launches[0].args;
    for flag in [
        "-nowindow",
        "-nomaximize",
        "-nokeepaspect",
        "-nounevenstretch",
        "-nofilter",
        "-nosleep",
        "-nosamples",
    ] {
        assert!(args.iter().any(|a| a == flag), "missing {flag} in {args:?}");
    }
    #[cfg(not(target_os = "windows"))]
    {
        assert!(
            !args.iter().any(|a| a == "-triplebuffer"),
            "unexpected -triplebuffer on Linux: {args:?}"
        );
        assert!(
            !args.iter().any(|a| a == "-offscreen_reload"),
            "unexpected -offscreen_reload: {args:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f04_02_nested_game_properties_sections_and_partial_eq_preserve_overrides() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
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
        &["game_properties", "pacman", "advanced", "enable_vbo"],
        toml::Value::Boolean(false),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sdl_options", "show_video_fps"],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "pacman",
            "osd_options",
            "background_input",
        ],
        toml::Value::Boolean(true),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "sound_mode"],
        toml::Value::String("PortAudio".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "sound", "audio_latency"],
        toml::Value::Float(1.75),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "screen", "effect"],
        toml::Value::String("scanlines".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "pacman", "miscellaneous", "custom_args"],
        toml::Value::String("-verbose".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty(), "expected pacman launch");
    let joined = launches[0].args.join(" ");
    for snippet in [
        "-sound portaudio",
        "-audio_latency 1.75",
        "-effect scanlines",
        "-sdlvideofps",
        "-background_input",
        "-verbose",
    ] {
        assert!(
            joined.contains(snippet),
            "missing '{snippet}' in '{joined}'"
        );
    }

    let saved = env.parse_config_toml().expect("parse config");
    let pac_props = saved
        .get("game_properties")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .expect("game_properties.pacman must remain preserved");
    assert_eq!(
        pac_props
            .get("sdl_options")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("show_video_fps"))
            .and_then(|v| v.as_bool()),
        Some(true)
    );
}

#[test]
fn t2_f04_03_real_mame_0289_rejects_triplebuffer_offscreen_reload_and_b2_flags_with_rc6() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");

    for forbidden in [
        "-triplebuffer",
        "-offscreen_reload",
        "-exit_after",
        "-bilinear",
        "-crop",
    ] {
        let out = Command::new(&mame.bin)
            .env("HOME", env.home_dir())
            .args([forbidden, "-validate", "pacman"])
            .output()
            .expect("run mame -validate with forbidden flag");
        assert_eq!(
            out.status.code(),
            Some(6),
            "expected rc=6 for {forbidden}, got {:?}",
            out.status.code()
        );
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .to_lowercase();
        assert!(
            combined.contains("unknown option"),
            "expected 'unknown option' for {forbidden}: {combined}"
        );
    }

    let valid = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .args([
            "-nowindow",
            "-nomaximize",
            "-nokeepaspect",
            "-nounevenstretch",
            "-nofilter",
            "-nosleep",
            "-nosamples",
            "-sound",
            "portaudio",
            "-audio_latency",
            "1.75",
            "-validate",
            "pacman",
        ])
        .output()
        .expect("run mame -validate with valid Linux-safe flags");
    assert!(
        valid.status.success(),
        "real MAME 0.289 rejected valid Linux-safe flags: {}",
        String::from_utf8_lossy(&valid.stderr)
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f04_04_unclosed_quotes_and_trailing_backslash_in_custom_args_handled_cleanly() {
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
        &["game_properties", "pacman", "miscellaneous", "custom_args"],
        toml::Value::String("-cheat \"unclosed trailing\\".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "galaga", "miscellaneous", "custom_args"],
        toml::Value::String("-verbose 'single_unclosed trailing_bs\\".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(450));
    driver.send_keys(wid, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "galaga", Duration::from_millis(450));
    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert_eq!(launches.len(), 2, "expected both launches: {launches:?}");
    let pac = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "pacman"))
        .expect("pacman launch");
    let gal = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "galaga"))
        .expect("galaga launch");
    assert!(pac.args.iter().any(|a| a == "-cheat"));
    assert!(gal.args.iter().any(|a| a == "-verbose"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f04_05_video_mode_auto_and_bgfx_default_chain_omit_cli_flags() {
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
        toml::Value::String("Auto".into()),
    );
    set_nested_value(
        &mut cfg,
        &["game_properties", "galaga", "display", "video_mode"],
        toml::Value::String("BGFX".into()),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "galaga",
            "advanced",
            "bgfx_settings",
            "screen_chains",
        ],
        toml::Value::String("default".into()),
    );
    set_nested_value(
        &mut cfg,
        &[
            "game_properties",
            "galaga",
            "advanced",
            "bgfx_settings",
            "backend",
        ],
        toml::Value::String("Auto".into()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(450));
    driver.send_keys(wid, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "galaga", Duration::from_millis(450));
    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(launches.len(), 2);
    let pac = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "pacman"))
        .expect("pacman launch");
    let gal = launches
        .iter()
        .find(|i| i.args.iter().any(|a| a == "galaga"))
        .expect("galaga launch");
    assert!(!pac.args.iter().any(|a| a == "-video"));
    assert!(!pac.args.iter().any(|a| a == "-bgfx_screen_chains"));
    assert!(gal.args.windows(2).any(|w| w == ["-video", "bgfx"]));
    assert!(!gal.args.iter().any(|a| a == "-bgfx_screen_chains"));
    assert!(!gal.args.iter().any(|a| a == "-bgfx_backend"));
}

// ============================================================================
// F5: Streaming -listxml Scanner, Extended Game & Disk Cache (t2_f05_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f05_01_optional_disk_chd_not_classified_as_chd_missing() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("cubeqst", &[("cubeqst.bin", b"CUBE")])],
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "cubeqst", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "cubeqst")),
        "cubeqst with optional CHD must be Available and launchable: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f05_02_device_harddisk_without_disk_element_not_classified_as_chd_missing() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="hdd_only" sourcefile="test.cpp">
    <description>HDD Device Only</description>
    <year>1995</year>
    <manufacturer>Test</manufacturer>
    <device type="harddisk"><extension name="chd"/></device>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[("hdd_only", &[("hdd.bin", b"1")])],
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "hdd_only", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "hdd_only")),
        "hdd_only without <disk> element must be Available: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f05_03_cache_invalidates_when_mame_binary_mtime_and_size_change() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("cold boot");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    let cache_created =
        FixtureFactory::wait_until(Duration::from_secs(5), Duration::from_millis(50), || {
            env.mameuix_cache_dir().join("games_cache_v1.zip").exists()
        });
    wait_close_gracefully(&driver, wid, managed);
    assert!(cache_created, "cold boot must populate games_cache_v1");

    mock.clear_log().expect("clear log");
    bump_file_mtime_and_size(mock.path(), b"\n# cache_invalidate\n")
        .expect("bump mock binary mtime and size");
    let listxml_file = env.mame_bin_dir().join("mame.listxml");
    let updated_xml = FixtureFactory::sample_listxml().replace(
        "</mame>",
        "  <machine name=\"newgame\" sourcefile=\"n.cpp\"><description>New Game</description><year>1988</year><manufacturer>Test</manufacturer><driver status=\"good\"/></machine>\n</mame>",
    );
    fs::write(&listxml_file, updated_xml).expect("update listxml payload");

    let managed2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("warm boot after mame change");
    let wid2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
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
        "changing mock MAME binary mtime/size must invalidate cache and re-run -listxml"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f05_04_corrupted_games_cache_falls_back_to_streaming_rescan() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");
    let cache_zip = env.mameuix_cache_dir().join("games_cache_v1.zip");
    fs::write(&cache_zip, b"CORRUPT_ZIP_DATA").expect("write corrupt cache zip");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    let recovered =
        FixtureFactory::wait_until(Duration::from_secs(6), Duration::from_millis(50), || {
            mock.read_invocations()
                .map(|v| v.iter().any(|l| l.contains("-listxml")))
                .unwrap_or(false)
                && FixtureFactory::read_zip_entries(&cache_zip)
                    .map(|entries| entries.contains("games_cache_v1.json"))
                    .unwrap_or(false)
        });
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        recovered,
        "corrupted games_cache_v1.zip must trigger streaming -listxml rescan and rewrite valid zip"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f05_05_catver_non_category_sections_never_leak_into_categories() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    let catver_path = env.dats_dir().join("catver.ini");
    fs::write(
        &catver_path,
        "[FOLDER_SETTINGS]\nRootFolderIcon mame\n[Category]\npacman=Maze / Collect\n[VerAdded]\npacman=0.1\n[ROOT_FOLDER]\npacman=Leaked\n",
    )
    .expect("write catver.ini");
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(catver_path.display().to_string()),
    );

    // Pass 1: leaked [VerAdded] value must NOT match pacman
    set_table_str(&mut cfg, "filter_settings", "catver_category", "0.1");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write pass 1 config");
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_clone_via_search_and_enter(&driver, w1, "pacman", Duration::from_millis(300));
    wait_close_gracefully(&driver, w1, m1);
    let no_launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
    assert!(
        no_launches.is_empty(),
        "[VerAdded] leaked into categories: {no_launches:?}"
    );

    // Pass 2: real [Category] value must match pacman
    mock.clear_log().expect("clear log");
    set_table_str(
        &mut cfg,
        "filter_settings",
        "catver_category",
        "Maze / Collect",
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write pass 2 config");
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_clone_via_search_and_enter(&driver, w2, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

// ============================================================================
// F6: HardwareFilter INI & Scoped SearchEngine (t2_f06_01 .. t2_f06_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f06_01_hardware_filter_skips_folder_settings_root_folder_and_icon_directives() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    let ini_content = "[FOLDER_SETTINGS]\nRootFolderIcon mame\nSubFolderIcon folder\n[ROOT_FOLDER]\npacman\n[Zilog Z80]\nRootFolderIcon mame\npacman\n";
    for fname in ["cpu.ini", "device.ini", "sound.ini"] {
        fs::write(env.ini_dir().join(fname), ini_content).expect("write hardware ini");
    }
    cfg.insert(
        "ini_path".into(),
        toml::Value::String(env.ini_dir().display().to_string()),
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "Cpu");

    for bogus_query in ["RootFolderIcon", "FOLDER_SETTINGS", "ROOT_FOLDER"] {
        mock.clear_log().expect("clear log");
        set_table_str(&mut cfg, "filter_settings", "search_text", bogus_query);
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");
        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(700));
        launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(300));
        wait_close_gracefully(&driver, wid, managed);
        let launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
        assert!(
            launches.is_empty(),
            "directive '{bogus_query}' must not match any game: {launches:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f06_02_manufacturer_search_mode_excludes_title_containing_manufacturer_name() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="museum" sourcefile="m.cpp">
    <description>Namco Museum Vol. 1</description>
    <year>1995</year>
    <manufacturer>Bandai</manufacturer>
    <driver status="good"/>
  </machine>
  <machine name="pacman" sourcefile="p.cpp">
    <description>Pac-Man</description>
    <year>1980</year>
    <manufacturer>Namco</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("museum", &[("m.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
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
        .expect("wait_for_window")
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
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "museum"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f06_03_invalid_regex_patterns_degrade_gracefully_without_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    for pat in ["[unclosed", "(unbalanced", "*leading_star", "(?P<bad"] {
        let (env, _mock, mut cfg) = setup_mock_env(
            MockMameBuilder::new(),
            &[("pacman", &[("pacman.6e", b"ROM")])],
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
        set_table_str(&mut cfg, "filter_settings", "search_mode", "Regex");
        set_table_str(&mut cfg, "filter_settings", "search_text", pat);
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(500));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        let res = wait_close_gracefully(&driver, wid, managed);

        assert!(image_is_non_uniform(&shot), "blank frame on regex {pat}");
        assert!(
            !res.stderr.contains("panicked at"),
            "regex {pat} panicked: {}",
            res.stderr
        );
        assert!(res.status.map(|s| s.success()).unwrap_or(false));
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f06_04_clearing_search_query_restores_full_candidate_set() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha" sourcefile="a.cpp"><description>Alpha</description><year>1980</year><manufacturer>Test</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("alpha", &[("a.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver.send_keys(wid, &["ctrl+f"]).expect("Ctrl+F");
    thread::sleep(Duration::from_millis(120));
    driver.type_text(wid, "pacman").expect("type pacman");
    thread::sleep(Duration::from_millis(450));
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(450));
    driver.click_at(wid, 450, 109).expect("open restored Row 0");
    thread::sleep(Duration::from_millis(350));
    driver.click_at(wid, 1135, 370).expect("click Detail PLAY");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "alpha")),
        "clearing search via Esc must restore 'alpha' at Row 0: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f06_05_sidebar_search_mode_switch_invalidates_cached_search_immediately() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="a_mfr" sourcefile="a.cpp"><description>Alpha</description><year>1980</year><manufacturer>TargetCo</manufacturer><driver status="good"/></machine>
  <machine name="b_title" sourcefile="b.cpp"><description>TargetCo Racer</description><year>1981</year><manufacturer>OtherCo</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("a_mfr", &[("a.bin", b"1")]),
            ("b_title", &[("b.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    set_table_str(&mut cfg, "filter_settings", "search_mode", "GameTitle");
    set_table_str(&mut cfg, "filter_settings", "search_text", "TargetCo");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    // Open Sidebar Search Mode ComboBox (148, 235) and select Manufacturer (104, 386)
    driver
        .click_at(wid, 148, 235)
        .expect("open search_mode_combo");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 104, 386)
        .expect("select Manufacturer mode");
    thread::sleep(Duration::from_millis(350));

    launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(450));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "a_mfr")),
        "switching search_mode to Manufacturer must immediately match a_mfr: {launches:?}"
    );
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "b_title")),
        "stale GameTitle match b_title must be invalidated: {launches:?}"
    );
}

// ============================================================================
// F7: MameLauncher, Background Watcher & stderr Capture (t2_f07_01 .. t2_f07_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f07_01_duplicate_launch_does_not_drop_or_zombie_first_child() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(0, "", 800),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(100));
    driver
        .send_keys(wid, &["Return"])
        .expect("second launch attempt");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(3));
    thread::sleep(Duration::from_millis(1800));
    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty());
    assert_eq!(zombies, 0, "expected 0 defunct children, found {zombies}");
    assert!(!res.stderr.contains("panicked at"));
    let saved = env.parse_config_toml().expect("parse config");
    let play_count = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("play_count"))
        .and_then(|v| v.as_integer())
        .unwrap_or(0);
    assert!(
        play_count >= 1,
        "expected play_count >= 1, got {play_count}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f07_02_idle_ui_frames_do_not_inflate_total_play_time() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(0, "", 1000),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(1500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(2));
    assert!(!launches.is_empty());

    // Keep UI active with harmless clicks for ~3.5s after MAME exits
    for _ in 0..7 {
        driver.click_at(wid, 194, 26).expect("click LIBRARY header");
        thread::sleep(Duration::from_millis(500));
    }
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
    let total_secs = stats
        .get("total_play_time")
        .and_then(|v| v.as_integer())
        .unwrap_or(-1);
    assert!(
        (1..=2).contains(&total_secs),
        "total_play_time must be 1..=2s without idle UI inflation, got {total_secs}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f07_03_missing_mame_binary_returns_err_and_surfaces_ui_error() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    let mut bad_exec = toml::Table::new();
    bad_exec.insert("name".into(), toml::Value::String("Missing MAME".into()));
    bad_exec.insert(
        "path".into(),
        toml::Value::String("/nonexistent/mame_missing".into()),
    );
    bad_exec.insert("version".into(), toml::Value::String("0.0".into()));
    cfg.get_mut("mame_executables")
        .and_then(|v| v.as_array_mut())
        .expect("mame_executables")
        .push(toml::Value::Table(bad_exec));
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let before = driver.capture_window_rgba(wid).expect("capture before");
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let after = driver.capture_window_rgba(wid).expect("capture after");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    let diff = image_rect_diff_count(&before, &after, 0, 0, after.width(), after.height(), 15);
    assert!(
        diff > 30,
        "expected UI error notification on missing MAME binary, diff={diff}"
    );
    let saved = env.parse_config_toml().expect("parse config");
    let pac_stats = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"));
    assert!(
        pac_stats.is_none(),
        "failed launch on missing MAME must not record game_stats: {pac_stats:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f07_04_nonzero_exit_captures_and_surfaces_stderr() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(
            2,
            "Fatal: missing romset\nAdditional diagnostic line\n",
            50,
        ),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let before = driver.capture_window_rgba(wid).expect("capture before");
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(600));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    let after = driver.capture_window_rgba(wid).expect("capture after");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!launches.is_empty());
    assert!(!res.stderr.contains("panicked at"));
    let diff = image_rect_diff_count(&before, &after, 0, 0, after.width(), after.height(), 15);
    assert!(diff > 50, "expected stderr diagnostic UI diff, diff={diff}");
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f07_05_out_of_bounds_game_preferred_mame_falls_back_to_selected_index() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    cfg.insert("selected_mame_index".into(), toml::Value::Integer(0));
    set_nested_value(
        &mut cfg,
        &["game_preferred_mame", "pacman"],
        toml::Value::Integer(99),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman")),
        "out-of-bounds game_preferred_mame must fall back to selected_mame_index=0"
    );
}

// ============================================================================
// F8: BGFX Chain Discovery & Merged/Unpacked/CHD ROM Detection (t2_f08_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f08_01_bgfx_discovery_ignores_non_json_and_malformed_json() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    // Baseline run with an empty bgfx/chains directory
    let (env_empty, _mock_empty, mut cfg_empty) = setup_mock_env(MockMameBuilder::new(), &[]);
    cfg_empty.insert(
        "bgfx_path".into(),
        toml::Value::String(env_empty.bgfx_dir().display().to_string()),
    );
    env_empty
        .write_config_toml(&FixtureFactory::toml_table_to_string(&cfg_empty))
        .expect("write baseline config");

    let m_empty = env_empty
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn baseline mameuix");
    let w_empty = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    driver
        .click_at(w_empty, 414, 26)
        .expect("click SETTINGS tab");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(w_empty, 110, 215)
        .expect("click Shaders section");
    thread::sleep(Duration::from_millis(350));
    let shot_empty = driver
        .capture_window_rgba(w_empty)
        .expect("capture empty Shaders");
    wait_close_gracefully(&driver, w_empty, m_empty);

    // Populated run with valid chains alongside non-JSON and malformed JSON files
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let chains = env.bgfx_chains_dir();
    fs::write(
        chains.join("crt-geom.json"),
        FixtureFactory::sample_bgfx_chain_json("CRT Geom"),
    )
    .expect("write crt-geom.json");
    let xbr = chains.join("xbr");
    fs::create_dir_all(&xbr).expect("create xbr dir");
    fs::write(
        xbr.join("xbr-lv2.json"),
        FixtureFactory::sample_bgfx_chain_json("xBR-lv2"),
    )
    .expect("write xbr-lv2.json");
    fs::write(chains.join("README.md"), "# BGFX Chains\n").expect("write README.md");
    fs::write(chains.join("LICENSE"), "BSD-3-Clause\n").expect("write LICENSE");
    fs::write(chains.join("broken.json"), b"{corrupt_json").expect("write broken.json");
    cfg.insert(
        "bgfx_path".into(),
        toml::Value::String(env.bgfx_dir().display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    driver.click_at(wid, 414, 26).expect("click SETTINGS tab");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(wid, 110, 215)
        .expect("click Shaders section");
    thread::sleep(Duration::from_millis(350));
    let shot = driver.capture_window_rgba(wid).expect("capture Shaders");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(image_is_non_uniform(&shot));
    let list_diff = image_rect_diff_count(&shot_empty, &shot, 260, 80, 900, 680, 15);
    assert!(
        list_diff > 30,
        "Settings -> Shaders must visibly list discovered crt-geom & xbr-lv2 chains vs empty bgfx/chains (diff={list_diff})"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f08_02_multi_chd_with_one_of_two_present_marks_chd_missing() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) =
        setup_mock_env(MockMameBuilder::new(), &[("bm3", &[("bm3.bin", b"BM3")])]);
    FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("bm3"), "gc97201")
        .expect("write only first of two CHDs");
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "bm3", Duration::from_millis(350));
    wait_close_gracefully(&driver, wid, managed);

    let launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
    assert!(
        launches.is_empty(),
        "bm3 with only 1 of 2 CHDs must be ChdMissing and excluded when show_unavailable=false: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f08_03_empty_rom_paths_with_nonempty_extra_rom_dirs_loads_and_scans() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    for shell in ["RedesignPreview", "LegacyClassic"] {
        let (env, mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
        FixtureFactory::write_dummy_rom_zip(
            env.extra_roms_dir(),
            "kinst",
            &[("u98-l15d.bin", b"K")],
        )
        .expect("write kinst.zip");
        FixtureFactory::write_dummy_chd(env.extra_roms_dir(), Some("kinst"), "kinst")
            .expect("write kinst.chd");
        cfg.insert("rom_paths".into(), toml::Value::Array(vec![]));
        cfg.insert(
            "extra_rom_dirs".into(),
            toml::Value::Array(vec![toml::Value::String(
                env.extra_roms_dir().display().to_string(),
            )]),
        );
        set_table_str(&mut cfg, "preferences", "ui_shell", shell);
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
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(800));
        if shell == "RedesignPreview" {
            launch_via_search_and_enter(&driver, wid, "kinst", Duration::from_millis(500));
        } else {
            driver.click_at(wid, 120, 147).expect("focus Legacy search");
            thread::sleep(Duration::from_millis(100));
            driver
                .type_text(wid, "Killer Instinct")
                .expect("type Killer Instinct");
            thread::sleep(Duration::from_millis(450));
            driver
                .click_at(wid, 640, 123)
                .expect("unfocus Legacy search");
            thread::sleep(Duration::from_millis(100));
            launch_legacy_classic_first_row(&driver, wid, Duration::from_millis(500));
        }
        let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
        wait_close_gracefully(&driver, wid, managed);
        assert!(
            launches
                .iter()
                .any(|inv| inv.args.iter().any(|a| a == "kinst")),
            "kinst in extra_rom_dirs must load and scan in {shell}: {launches:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f08_04_empty_unpacked_folder_not_marked_available() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="galaga" sourcefile="g.cpp"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
    fs::create_dir_all(env.roms_dir().join("pacman")).expect("empty pacman dir");
    fs::create_dir_all(env.roms_dir().join("galaga").join("empty_sub"))
        .expect("empty nested galaga dir");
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(300));
    driver.send_keys(wid, &["Escape"]).expect("clear");
    thread::sleep(Duration::from_millis(150));
    launch_via_search_and_enter(&driver, wid, "galaga", Duration::from_millis(300));
    wait_close_gracefully(&driver, wid, managed);

    let launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
    assert!(
        launches.is_empty(),
        "empty unpacked ROM directories must not mark sets Available: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f08_05_nonexistent_rom_dir_in_rom_paths_skipped_gracefully() {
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
            toml::Value::String("/nonexistent/missing_mount".into()),
            toml::Value::String(env.roms_dir().display().to_string()),
        ]),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_clone_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

// ============================================================================
// F9: O(1) GameIndex & GameIndexManager Filtering (t2_f09_01 .. t2_f09_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f09_01_other_filters_and_logic_excludes_non_chd_favorites_and_clones() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="fav_nochd" sourcefile="a.cpp"><description>Fav NoCHD</description><year>1980</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="chd_nofav" sourcefile="b.cpp"><description>CHD NoFav</description><year>1995</year><manufacturer>M</manufacturer><disk name="d1" sha1="1111111111111111111111111111111111111111"/><driver status="good"/></machine>
  <machine name="fav_chd" sourcefile="c.cpp"><description>Fav With CHD</description><year>1996</year><manufacturer>M</manufacturer><disk name="d2" sha1="2222222222222222222222222222222222222222"/><driver status="good"/></machine>
  <machine name="fav_chd_clone" cloneof="fav_chd" romof="fav_chd" sourcefile="c.cpp"><description>Fav With CHD Clone</description><year>1996</year><manufacturer>M</manufacturer><disk name="d2" sha1="2222222222222222222222222222222222222222"/><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("fav_nochd", &[("a.bin", b"1")]),
            ("chd_nofav", &[("b.bin", b"1")]),
            ("fav_chd", &[("c.bin", b"1")]),
            ("fav_chd_clone", &[("c.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    cfg.insert(
        "favorite_games".into(),
        toml::Value::Array(vec![
            toml::Value::String("fav_nochd".into()),
            toml::Value::String("fav_chd".into()),
            toml::Value::String("fav_chd_clone".into()),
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
    set_nested_value(
        &mut cfg,
        &["filter_settings", "other_filters", "show_parents_only"],
        toml::Value::Boolean(true),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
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
    assert!(
        !launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "fav_chd_clone"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f09_02_disabling_apply_hidden_categories_restores_hidden_games() {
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

    // Pass 1: apply_hidden_categories = true excludes quizgame
    set_table_bool(&mut cfg, "filter_settings", "apply_hidden_categories", true);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write pass 1 config");
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, w1, "quizgame", Duration::from_millis(300));
    wait_close_gracefully(&driver, w1, m1);
    let no_launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
    assert!(
        no_launches.is_empty(),
        "hidden category game should not launch"
    );

    // Pass 2: apply_hidden_categories = false restores quizgame
    mock.clear_log().expect("clear log");
    set_table_bool(
        &mut cfg,
        "filter_settings",
        "apply_hidden_categories",
        false,
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write pass 2 config");
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    launch_via_search_and_enter(&driver, w2, "quizgame", Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "quizgame"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f09_03_incomplete_year_bound_stays_open_and_unknown_year_excluded_when_valid() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="g_unk" sourcefile="u.cpp"><description>000 Unknown</description><year>????</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="g1980" sourcefile="a.cpp"><description>Game 1980</description><year>1980</year><manufacturer>M</manufacturer><driver status="good"/></machine>
  <machine name="g1995" sourcefile="b.cpp"><description>Game 1995</description><year>1995</year><manufacturer>M</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("g_unk", &[("u.bin", b"1")]),
            ("g1980", &[("a.bin", b"1")]),
            ("g1995", &[("b.bin", b"1")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");

    // Pass 1: incomplete year_from = "19" keeps "????" visible (sorts first as "000 Unknown")
    set_table_str(&mut cfg, "filter_settings", "year_from", "19");
    set_table_str(&mut cfg, "filter_settings", "year_to", "");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write pass 1 config");
    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 1");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, w1, Duration::from_millis(400));
    let launches1 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w1, m1);
    assert!(
        launches1
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "g_unk")),
        "incomplete year bound '19' must keep g_unk visible: {launches1:?}"
    );

    // Pass 2: valid 4-digit range 1980..=1989 excludes "????" and "1995", leaving g1980 first
    mock.clear_log().expect("clear log");
    set_table_str(&mut cfg, "filter_settings", "year_from", "1980");
    set_table_str(&mut cfg, "filter_settings", "year_to", "1989");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write pass 2 config");
    let m2 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn pass 2");
    let w2 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    launch_legacy_classic_first_row(&driver, w2, Duration::from_millis(400));
    let launches2 = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, w2, m2);
    assert!(
        launches2
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "g1980")),
        "valid year range 1980..1989 must exclude g_unk and select g1980: {launches2:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f09_04_unknown_game_names_and_empty_favorites_handle_cleanly() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    cfg.insert(
        "favorite_games".into(),
        toml::Value::Array(vec![toml::Value::String("nonexistent_rom_xyz".into())]),
    );
    cfg.insert(
        "last_selected_game".into(),
        toml::Value::String("nonexistent_parent".into()),
    );
    cfg.insert(
        "selected_rom".into(),
        toml::Value::String("ghost_rom".into()),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f09_05_zero_duplicate_game_collections_and_bounded_memory_on_5000_games() {
    let root = repo_root();
    let app_src = fs::read_to_string(root.join("src/app/mame_app.rs")).expect("read mame_app.rs");
    assert!(
        !app_src.contains("game_metadata:"),
        "MameApp must not keep duplicate game_metadata copy"
    );
    let idx_mgr_src = fs::read_to_string(root.join("src/ui/panels/game_index_manager.rs"))
        .expect("read game_index_manager.rs");
    assert!(
        idx_mgr_src.contains("GameIndex::build_from_slice")
            || !fs::read_to_string(root.join("src/models/mod.rs"))
                .expect("read models/mod.rs")
                .contains("pub games: Vec<Game>"),
        "GameIndex must use slice-backed index lookups without cloning Vec<Game>"
    );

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
        .expect("wait_for_window")
        .expect("wid");
    FixtureFactory::wait_until(Duration::from_secs(10), Duration::from_millis(50), || {
        env.mameuix_cache_dir().join("games_cache_v1.zip").exists()
    });
    wait_close_gracefully(&driver, wwid, warm);

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("measured boot");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let rss_kb = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        rss_kb < 500_000,
        "5,000-game warm boot VmRSS {rss_kb} KiB exceeded 500_000 KiB budget"
    );
}

// ============================================================================
// F10: ROM Verification & CSV/HTML Export Reports (t2_f10_01 .. t2_f10_05)
// ============================================================================

#[test]
fn t2_f10_01_real_mame_0289_not_found_stderr_and_unknown_system_exit_codes() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");

    let missing_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(env.root().join("nonexistent_roms"))
        .args(["-verifyroms", "pacman"])
        .output()
        .expect("run mame -verifyroms pacman on nonexistent rompath");
    assert_eq!(
        missing_out.status.code(),
        Some(2),
        "expected exit code 2 for missing romset, got {:?}",
        missing_out.status.code()
    );
    let stdout_missing = String::from_utf8_lossy(&missing_out.stdout).to_lowercase();
    let stderr_missing = String::from_utf8_lossy(&missing_out.stderr).to_lowercase();
    assert!(
        stderr_missing.contains("romset \"pacman\" not found!"),
        "expected lowercase 'romset \"pacman\" not found!' on stderr, got: {stderr_missing}"
    );
    assert!(
        !stdout_missing.contains("is good") && !stdout_missing.contains("is best available"),
        "unexpected pass phrase in stdout: {stdout_missing}"
    );

    let unknown_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(env.roms_dir())
        .args(["-verifyroms", "bogus_nonexistent_set_xyz"])
        .output()
        .expect("run mame -verifyroms on bogus set");
    assert_eq!(
        unknown_out.status.code(),
        Some(5),
        "expected exit code 5 for unknown system, got {:?}",
        unknown_out.status.code()
    );
    let combined_unknown = format!(
        "{}\n{}",
        String::from_utf8_lossy(&unknown_out.stdout),
        String::from_utf8_lossy(&unknown_out.stderr)
    )
    .to_lowercase();
    assert!(
        combined_unknown.contains("no matching systems found"),
        "expected 'no matching systems found' for unknown system: {combined_unknown}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f10_02_mameuix_not_found_stderr_and_is_bad_incorrect_never_mark_passed() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_verifyroms(
            "puckman : pm1_prg1.6e (2048 bytes) - INCORRECT LENGTH: 1 bytes\npuckman : pm1_prg2.6k (2048 bytes) - NOT FOUND\nromset puckman is bad\n",
            "romset \"pacman\" not found!\n2 romsets found, 0 were OK.\n",
            2,
        ),
        &[],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver
        .click_at(wid, 302, 26)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    let before = driver
        .capture_window_rgba(wid)
        .expect("capture before verify");
    driver
        .click_at(wid, 1135, 104)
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
    thread::sleep(Duration::from_millis(400));
    let after = driver
        .capture_window_rgba(wid)
        .expect("capture after verify");
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));

    let diff = image_rect_diff_count(&before, &after, 40, 140, 1120, 620, 15);
    assert!(diff > 50, "expected verification table update, diff={diff}");

    // Ensure no green "Passed" status dots appear in the results table (y=310..700)
    let mut green_in_rows = false;
    for y in 310..700.min(after.height()) {
        for x in 40..1160.min(after.width()) {
            let p = *after.get_pixel(x, y);
            if p[1] > 180 && p[0] < 80 && p[2] < 80 {
                green_in_rows = true;
                break;
            }
        }
        if green_in_rows {
            break;
        }
    }
    assert!(
        !green_in_rows,
        "bad/not-found romsets must never render green Passed status in results table"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f10_03_pause_and_stop_during_active_verify_exits_without_deadlock() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_verifyroms("romset pacman is good\n", "", 0)
            .with_verifyroms_sleep_ms(5000),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver
        .click_at(wid, 302, 26)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(300));
    driver.click_at(wid, 1135, 104).expect("click Start");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter()
                        .any(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                })
                .unwrap_or(false)
        });
    assert!(verify_seen, "expected active -verifyroms");

    thread::sleep(Duration::from_millis(150));
    driver.click_at(wid, 1025, 104).expect("Pause");
    thread::sleep(Duration::from_millis(150));
    driver.click_at(wid, 1025, 104).expect("Resume");
    thread::sleep(Duration::from_millis(100));
    driver.click_at(wid, 1025, 104).expect("Pause again");
    thread::sleep(Duration::from_millis(150));
    driver.click_at(wid, 945, 104).expect("Stop while paused");
    thread::sleep(Duration::from_millis(300));

    let zombies = count_defunct_children(pid).expect("count_defunct_children");
    let res = wait_close_gracefully(&driver, wid, managed);
    assert!(!res.stderr.contains("panicked at"));
    assert_eq!(
        zombies, 0,
        "expected 0 defunct children after Pause+Stop, found {zombies}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f10_04_warning_label_for_no_good_dump_and_empty_catalog_saturating_sub() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    // Part A: Empty catalog must not underflow saturating_sub
    let empty_xml = "<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\"></mame>\n";
    let (env_a, _mock_a, cfg_a) =
        setup_mock_env(MockMameBuilder::new().with_listxml(empty_xml), &[]);
    env_a
        .write_config_toml(&FixtureFactory::toml_table_to_string(&cfg_a))
        .expect("write empty config");
    let m_a = env_a.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn A");
    let w_a = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    driver.click_at(w_a, 302, 26).expect("VERIFICATION A");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(w_a, 1135, 104).expect("Start A");
    thread::sleep(Duration::from_millis(400));
    let res_a = wait_close_gracefully(&driver, w_a, m_a);
    assert!(!res_a.stderr.contains("panicked at"));
    assert!(res_a.status.map(|s| s.success()).unwrap_or(false));

    // Part B: Warning status for NO GOOD DUMP KNOWN + extra files
    let warn_xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alfaskop4101" sourcefile="a.cpp"><description>Alfaskop 4101</description><year>1980</year><manufacturer>Test</manufacturer><driver status="good"/></machine>
  <machine name="extrarom" sourcefile="e.cpp"><description>Extra ROM</description><year>1982</year><manufacturer>Test</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env_b, mock_b, cfg_b) = setup_mock_env(
        MockMameBuilder::new()
            .with_listxml(warn_xml)
            .with_verifyroms(
                "alfaskop4101: a.bin (2048 bytes) - NOT FOUND - NO GOOD DUMP KNOWN\nromset alfaskop4101 is best available\nextrarom: extra.rom - FOUND (extra)\nromset extrarom is good\n2 romsets found, 2 were OK.\n",
                "",
                0,
            ),
        &[],
    );
    env_b
        .write_config_toml(&FixtureFactory::toml_table_to_string(&cfg_b))
        .expect("write warn config");
    let m_b = env_b.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn B");
    let w_b = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver.click_at(w_b, 302, 26).expect("VERIFICATION B");
    thread::sleep(Duration::from_millis(300));
    driver.click_at(w_b, 1135, 104).expect("Start B");
    FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
        mock_b
            .read_structured_invocations()
            .map(|invs| {
                invs.iter()
                    .any(|i| i.args.iter().any(|a| a == "-verifyroms"))
            })
            .unwrap_or(false)
    });
    thread::sleep(Duration::from_millis(600));
    let shot_b = driver.capture_window_rgba(w_b).expect("capture B");
    let res_b = wait_close_gracefully(&driver, w_b, m_b);

    assert!(!res_b.stderr.contains("panicked at"));
    assert!(
        image_has_pixel(&shot_b, |p| p[0] > 180 && p[1] > 120 && p[2] < 100),
        "expected amber STATUS_WARN Warning pixels in Verification view"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f10_05_special_chars_quotes_commas_newlines_script_in_verification_ui() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="xss_set" sourcefile="x.cpp">
    <description>Evil &quot;Quote&quot;, Comma&#10;Line2 &lt;script&gt;alert(1)&lt;/script&gt; &amp; Co.</description>
    <year>1985</year>
    <manufacturer>=CMD|'/C calc'!A0</manufacturer>
    <driver status="good"/>
  </machine>
  <machine name="ok_set" sourcefile="o.cpp">
    <description>Safe Set</description>
    <year>1986</year>
    <manufacturer>Test</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml).with_verifyroms(
            "xss_set : bad\"file,<script>.bin (16 bytes) - INCORRECT LENGTH: 1 bytes\nxss_set : miss'file&1.rom - NOT FOUND\nromset xss_set is bad\nromset ok_set is good\n",
            "",
            2,
        ),
        &[("ok_set", &[("o.bin", b"1")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver
        .click_at(wid, 302, 26)
        .expect("click VERIFICATION tab");
    thread::sleep(Duration::from_millis(350));
    // Note: Do not click Export CSV/HTML here because rfd::FileDialog::save_file() blocks under Xvfb.
    driver.click_at(wid, 1135, 104).expect("click Start");
    let verify_seen =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            mock.read_structured_invocations()
                .map(|invs| {
                    invs.iter()
                        .any(|inv| inv.args.iter().any(|a| a == "-verifyroms"))
                })
                .unwrap_or(false)
        });
    assert!(verify_seen, "expected -verifyroms run");
    thread::sleep(Duration::from_millis(350));
    let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
}

// ============================================================================
// F11: Async IconManager, LRU Eviction & Packed icons.zip (t2_f11_01 .. 05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f11_01_missing_ico_zero_continuous_repaint_loop() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..100 {
        xml.push_str(&format!(
            "  <machine name=\"m{i:03}\" sourcefile=\"s.cpp\"><description>Missing {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));

    for icons_dir in [env.icons_dir(), env.root().join("no_icons_dir")] {
        cfg.insert(
            "icons_path".into(),
            toml::Value::String(icons_dir.display().to_string()),
        );
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let pid = managed.pid();
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        // Wait past the 3.5s "Games loaded" toast progress animation so full-window shots & CPU ticks are truly idle.
        thread::sleep(Duration::from_millis(4200));
        let shot_a = driver.capture_window_rgba(wid).expect("capture a");
        thread::sleep(Duration::from_millis(600));
        let shot_b = driver.capture_window_rgba(wid).expect("capture b");
        let t0 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t0");
        thread::sleep(Duration::from_millis(2000));
        let t1 = proc_cpu_ticks(pid).expect("proc_cpu_ticks t1");
        wait_close_gracefully(&driver, wid, managed);

        let pixel_diff =
            image_rect_diff_count(&shot_a, &shot_b, 0, 0, shot_b.width(), shot_b.height(), 5);
        assert_eq!(
            pixel_diff, 0,
            "idle missing icons must not keep repainting ({pixel_diff} diff pixels)"
        );
        let cpu_delta = t1.saturating_sub(t0);
        assert!(
            cpu_delta <= 25,
            "idle missing-icons CPU delta too high: {cpu_delta} ticks"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f11_02_missing_icons_never_evicted_or_retried_after_lru_churn() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..120 {
        xml.push_str(&format!(
            "  <machine name=\"ic{i:03}\" sourcefile=\"s.cpp\"><description>Icon {i:03}</description><year>1985</year><manufacturer>M</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(&xml), &[]);
    let ico = FixtureFactory::minimal_ico_bytes([20, 200, 220, 255]);
    fs::write(env.icons_dir().join("ic000.ico"), &ico).expect("write ic000.ico");
    fs::write(env.icons_dir().join("ic119.ico"), &ico).expect("write ic119.ico");
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(env.icons_dir().display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    cfg.insert("max_cached_icons".into(), toml::Value::Integer(1));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    for _ in 0..6 {
        driver.send_keys(wid, &["Page_Down"]).expect("Page_Down");
        thread::sleep(Duration::from_millis(120));
    }
    for _ in 0..6 {
        driver.send_keys(wid, &["Page_Up"]).expect("Page_Up");
        thread::sleep(Duration::from_millis(120));
    }
    thread::sleep(Duration::from_millis(1000));
    let t0 = proc_cpu_ticks(pid).expect("t0");
    thread::sleep(Duration::from_millis(2000));
    let t1 = proc_cpu_ticks(pid).expect("t1");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        t1.saturating_sub(t0) <= 25,
        "missing icons must not retry after LRU churn (ticks={})",
        t1.saturating_sub(t0)
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f11_03_corrupt_ico_bytes_and_corrupt_icons_zip_handled_without_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    // Subcase A: corrupt icons.zip
    let (env_a, _mock_a, mut cfg_a) = setup_mock_env(MockMameBuilder::new(), &[]);
    fs::write(
        env_a.icons_dir().join("icons.zip"),
        b"PK\x03\x04CORRUPT_ZIP_PAYLOAD",
    )
    .expect("write corrupt icons.zip");
    cfg_a.insert(
        "icons_path".into(),
        toml::Value::String(env_a.icons_dir().display().to_string()),
    );
    cfg_a.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env_a
        .write_config_toml(&FixtureFactory::toml_table_to_string(&cfg_a))
        .expect("write config A");
    let m_a = env_a.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn A");
    let pid_a = m_a.pid();
    let w_a = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    // Wait past the 3.5s "Games loaded" toast progress animation before sampling idle CPU ticks.
    thread::sleep(Duration::from_millis(4200));
    let t0_a = proc_cpu_ticks(pid_a).expect("t0 A");
    thread::sleep(Duration::from_millis(1500));
    let t1_a = proc_cpu_ticks(pid_a).expect("t1 A");
    let res_a = wait_close_gracefully(&driver, w_a, m_a);
    assert!(!res_a.stderr.contains("panicked at"));
    assert!(res_a.status.map(|s| s.success()).unwrap_or(false));
    assert!(t1_a.saturating_sub(t0_a) <= 20);

    // Subcase B: valid icons.zip with one corrupt .ico and one valid yellow .ico
    let (env_b, _mock_b, mut cfg_b) = setup_mock_env(MockMameBuilder::new(), &[]);
    let yellow_ico = FixtureFactory::minimal_ico_bytes([255, 220, 0, 255]);
    FixtureFactory::write_zip(
        &env_b.icons_dir().join("icons.zip"),
        &[
            ("pacman.ico", b"BAD_ICO_HEADER"),
            ("puckman.ico", &yellow_ico),
        ],
        CompressionMethod::Deflated,
    )
    .expect("write mixed icons.zip");
    cfg_b.insert(
        "icons_path".into(),
        toml::Value::String(env_b.icons_dir().display().to_string()),
    );
    cfg_b.insert("show_rom_icons".into(), toml::Value::Boolean(false));
    env_b
        .write_config_toml(&FixtureFactory::toml_table_to_string(&cfg_b))
        .expect("write baseline off config");
    let m_off = env_b
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn off");
    let w_off = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let shot_off = driver.capture_window_rgba(w_off).expect("capture off");
    wait_close_gracefully(&driver, w_off, m_off);

    cfg_b.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env_b
        .write_config_toml(&FixtureFactory::toml_table_to_string(&cfg_b))
        .expect("write on config");
    let m_on = env_b.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn on");
    let pid_on = m_on.pid();
    let w_on = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    // Wait past the 3.5s "Games loaded" toast progress animation before capturing and sampling idle CPU ticks.
    thread::sleep(Duration::from_millis(4200));
    let shot_on = driver.capture_window_rgba(w_on).expect("capture on");
    let t0_b = proc_cpu_ticks(pid_on).expect("t0 B");
    thread::sleep(Duration::from_millis(1500));
    let t1_b = proc_cpu_ticks(pid_on).expect("t1 B");
    let res_b = wait_close_gracefully(&driver, w_on, m_on);

    assert!(!res_b.stderr.contains("panicked at"));
    assert!(t1_b.saturating_sub(t0_b) <= 20);
    let diff = image_rect_diff_count(&shot_off, &shot_on, 250, 80, 140, 400, 15);
    assert!(
        diff > 10,
        "expected valid puckman.ico to render alongside corrupt pacman.ico, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f11_04_clear_cache_resets_icons_and_missing_icons_on_icons_path_change() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let icons_empty = env.root().join("icons_empty");
    let icons_magenta = env.root().join("icons_magenta");
    fs::create_dir_all(&icons_empty).expect("mkdir icons_empty");
    fs::create_dir_all(&icons_magenta).expect("mkdir icons_magenta");
    let magenta_ico = FixtureFactory::minimal_ico_bytes([240, 20, 240, 255]);
    fs::write(icons_magenta.join("pacman.ico"), &magenta_ico).expect("write pacman.ico");
    fs::write(icons_magenta.join("puckman.ico"), &magenta_ico).expect("write puckman.ico");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    cfg.insert(
        "icons_path".into(),
        toml::Value::String(icons_empty.display().to_string()),
    );
    cfg.insert("show_rom_icons".into(), toml::Value::Boolean(true));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));
    let shot_empty = driver
        .capture_window_rgba(wid)
        .expect("capture empty icons");
    assert!(
        !image_has_pixel(&shot_empty, |p| p[0] > 180 && p[1] < 60 && p[2] > 180),
        "baseline empty icons dir must not contain magenta icon pixels"
    );

    // Edit Icons path in-process via Options -> Directories & Paths -> Support Files -> Icons
    driver.click_at(wid, 130, 20).expect("click Options");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 190, 47)
        .expect("click Directories & Paths");
    thread::sleep(Duration::from_millis(350));
    driver.click_at(wid, 319, 349).expect("click Support Files");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 1180, 672)
        .expect("scroll Support Files to bottom");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 706, 644)
        .expect("focus Icons TextEdit");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear Icons path");
    driver
        .type_text(wid, &icons_magenta.display().to_string())
        .expect("type icons_magenta path");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(wid, 1156, 683)
        .expect("click Directories OK");
    thread::sleep(Duration::from_millis(1000));

    let shot_loaded = driver
        .capture_window_rgba(wid)
        .expect("capture loaded magenta icons");
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        image_has_pixel(&shot_loaded, |p| p[0] > 180 && p[1] < 60 && p[2] > 180),
        "changing icons_path in-process must clear missing_icons and load magenta icons"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f11_05_show_rom_icons_false_skips_icon_queue_in_redesign_and_legacy() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    for shell in ["RedesignPreview", "LegacyClassic"] {
        let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
        let magenta = FixtureFactory::minimal_ico_bytes([245, 10, 245, 255]);
        fs::write(env.icons_dir().join("pacman.ico"), &magenta).expect("write pacman.ico");
        fs::write(env.icons_dir().join("puckman.ico"), &magenta).expect("write puckman.ico");
        FixtureFactory::write_zip(
            &env.icons_dir().join("icons.zip"),
            &[("pacman.ico", &magenta), ("puckman.ico", &magenta)],
            CompressionMethod::Stored,
        )
        .expect("write icons.zip");

        set_table_str(&mut cfg, "preferences", "ui_shell", shell);
        cfg.insert(
            "icons_path".into(),
            toml::Value::String(env.icons_dir().display().to_string()),
        );
        cfg.insert("show_rom_icons".into(), toml::Value::Boolean(false));
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(800));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        let res = wait_close_gracefully(&driver, wid, managed);

        assert!(!res.stderr.contains("panicked at"));
        assert!(
            !image_has_pixel(&shot, |p| p[0] > 200 && p[1] < 50 && p[2] > 200),
            "{shell} rendered magenta icons despite show_rom_icons=false"
        );
    }
}

// ============================================================================
// F12: Async ArtworkLoader, Bounded Cache & Packed Artwork ZIPs (t2_f12_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f12_01_missing_artwork_cached_in_miss_cache_no_repeat_io_or_repaint() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let green = FixtureFactory::solid_png_bytes(32, 32, [0, 220, 0, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[("galaga.png", &green)],
        CompressionMethod::Stored,
    )
    .expect("write snap.zip without pacman");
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(1500));

    let shot_a = driver.capture_window_rgba(wid).expect("capture a");
    thread::sleep(Duration::from_millis(600));
    let shot_b = driver.capture_window_rgba(wid).expect("capture b");
    let t0 = proc_cpu_ticks(pid).expect("t0");
    thread::sleep(Duration::from_millis(2000));
    let t1 = proc_cpu_ticks(pid).expect("t1");
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(
        image_rect_diff_count(&shot_a, &shot_b, 0, 0, shot_b.width(), shot_b.height(), 5),
        0
    );
    assert!(
        t1.saturating_sub(t0) <= 25,
        "missing artwork triggered continuous polling (ticks={})",
        t1.saturating_sub(t0)
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f12_02_corrupt_image_bytes_in_snap_zip_handled_gracefully() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let green = FixtureFactory::solid_png_bytes(64, 64, [0, 230, 0, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[
            ("pacman.png", b"\x89PNG\r\n\x1a\nCORRUPT_IHDR_BYTES"),
            ("puckman.png", &green),
        ],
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(700));
    let shot_corrupt = driver.capture_window_rgba(wid).expect("capture corrupt");
    driver.send_keys(wid, &["Escape"]).expect("back to Library");
    thread::sleep(Duration::from_millis(250));
    open_detail_via_search(&driver, wid, "Puck Man");
    thread::sleep(Duration::from_millis(700));
    let shot_valid = driver.capture_window_rgba(wid).expect("capture valid");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(image_is_non_uniform(&shot_corrupt));
    assert!(
        image_has_pixel(&shot_valid, |p| p[1] > 180 && p[0] < 60 && p[2] < 60),
        "valid puckman.png in same snap.zip must still decode and render green"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f12_03_directories_changed_invalidates_stale_artwork_and_zip_index() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let pacman_xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="namco/pacman.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, _mock, mut cfg) =
        setup_mock_env(MockMameBuilder::new().with_listxml(pacman_xml), &[]);
    let snap_v1 = env.root().join("snap_v1");
    let snap_v2 = env.root().join("snap_v2");
    FixtureFactory::write_zip(
        &snap_v1.join("snap.zip"),
        &[(
            "pacman.png",
            &FixtureFactory::solid_png_bytes(64, 64, [240, 20, 20, 255]),
        )],
        CompressionMethod::Stored,
    )
    .expect("write snap_v1");
    FixtureFactory::write_zip(
        &snap_v2.join("snap.zip"),
        &[(
            "pacman.png",
            &FixtureFactory::solid_png_bytes(64, 64, [20, 230, 230, 255]),
        )],
        CompressionMethod::Stored,
    )
    .expect("write snap_v2");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    cfg.insert(
        "snap_path".into(),
        toml::Value::String(snap_v1.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver.send_keys(wid, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(700));
    let shot_v1 = driver.capture_window_rgba(wid).expect("capture v1");
    assert!(
        image_has_pixel_in_rect(&shot_v1, 850, 40, 340, 350, |p| {
            p[0] > 180 && p[1] < 60 && p[2] < 60
        }),
        "v1 must show red artwork in right-side Artwork panel"
    );
    assert!(
        !image_has_pixel_in_rect(&shot_v1, 850, 40, 340, 350, |p| {
            p[0] < 60 && p[1] > 180 && p[2] > 180
        }),
        "v1 must not show cyan in right-side Artwork panel yet"
    );

    driver.click_at(wid, 130, 20).expect("Options");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 190, 47).expect("Directories & Paths");
    thread::sleep(Duration::from_millis(350));
    driver.click_at(wid, 319, 349).expect("Support Files");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 706, 468).expect("focus Snap TextEdit");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear Snap");
    driver
        .type_text(wid, &snap_v2.display().to_string())
        .expect("type snap_v2");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(wid, 1156, 683)
        .expect("click Directories OK");
    thread::sleep(Duration::from_millis(400));
    let mut shot_v2 = None;
    let loaded_v2 =
        FixtureFactory::wait_until(Duration::from_secs(6), Duration::from_millis(200), || {
            driver.send_keys(wid, &["Up"]).expect("re-select pacman");
            thread::sleep(Duration::from_millis(100));
            let shot = driver.capture_window_rgba(wid).expect("capture v2");
            let ready = image_has_pixel_in_rect(&shot, 850, 40, 340, 350, |p| {
                p[0] < 60 && p[1] > 180 && p[2] > 180
            });
            shot_v2 = Some(shot);
            ready
        });
    let shot_v2 = shot_v2.unwrap_or_else(|| driver.capture_window_rgba(wid).expect("capture v2"));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        loaded_v2
            && image_has_pixel_in_rect(&shot_v2, 850, 40, 340, 350, |p| {
                p[0] < 60 && p[1] > 180 && p[2] > 180
            }),
        "snap_v2 cyan artwork must load in right-side Artwork panel after Directories OK invalidates stale texture & zip index"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f12_04_nonexistent_artwork_directories_short_circuit_to_miss_cache() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let missing_art = env.root().join("missing_art_xyz").display().to_string();
    for key in [
        "snap_path",
        "title_path",
        "flyer_path",
        "cabinet_path",
        "marquee_path",
        "pcb_path",
    ] {
        cfg.insert(key.into(), toml::Value::String(missing_art.clone()));
    }
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "pacman");
    // Ensure >4.2s elapsed past window open (700ms + search + 2500ms) so the 3.5s "Games loaded" toast has expired.
    thread::sleep(Duration::from_millis(2500));
    let t0 = proc_cpu_ticks(pid).expect("t0");
    thread::sleep(Duration::from_millis(1500));
    let t1 = proc_cpu_ticks(pid).expect("t1");
    let shot = driver.capture_window_rgba(wid).expect("capture shot");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
    assert!(t1.saturating_sub(t0) <= 20);
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f12_05_off_thread_large_artwork_decode_does_not_block_ui_frame() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let huge_green = FixtureFactory::solid_png_bytes(2048, 2048, [0, 225, 0, 255]);
    FixtureFactory::write_zip(
        &env.snap_dir().join("snap.zip"),
        &[("pacman.png", &huge_green)],
        CompressionMethod::Deflated,
    )
    .expect("write huge snap.zip");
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    let nav_start = Instant::now();
    thread::sleep(Duration::from_millis(50));
    driver.send_keys(wid, &["Escape"]).expect("Esc");
    driver
        .click_at(wid, 302, 26)
        .expect("click VERIFICATION tab");
    let nav_elapsed = nav_start.elapsed();
    assert!(
        nav_elapsed < Duration::from_millis(600),
        "UI navigation stalled during large artwork decode: {nav_elapsed:?}"
    );

    driver.click_at(wid, 194, 26).expect("return to LIBRARY");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(wid, 450, 153)
        .expect("re-open pacman Detail");
    thread::sleep(Duration::from_millis(1500));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture large decoded png");
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        image_has_pixel(&shot, |p| p[1] > 180 && p[0] < 60 && p[2] < 60),
        "expected decoded green pixels from 2048x2048 pacman.png"
    );
}

// ============================================================================
// F13: Async HistoryPanel, XML Entities & DAT Parsing (t2_f13_01 .. 05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f13_01_mameinfo_dat_info_sf_does_not_collide_with_sf2() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="sf" sourcefile="sf.cpp"><description>Street Fighter</description><year>1987</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
  <machine name="sf2" sourcefile="sf2.cpp"><description>Street Fighter II</description><year>1991</year><manufacturer>Capcom</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write baseline config");

    // Baseline without mameinfo.dat
    let m0 = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn base");
    let w0 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w0, "sf");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w0);
    driver.click_at(w0, 165, 258).expect("MAME Info tab");
    thread::sleep(Duration::from_millis(400));
    let base_sf = driver.capture_window_rgba(w0).expect("capture base sf");
    driver.send_keys(w0, &["Escape"]).expect("back to Library");
    thread::sleep(Duration::from_millis(250));
    open_detail_via_search(&driver, w0, "sf2");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w0);
    driver.click_at(w0, 165, 258).expect("MAME Info tab");
    thread::sleep(Duration::from_millis(400));
    let base_sf2 = driver.capture_window_rgba(w0).expect("capture base sf2");
    wait_close_gracefully(&driver, w0, m0);

    // With mameinfo.dat containing ONLY $info=sf2
    let dat_path = env.dats_dir().join("mameinfo.dat");
    fs::write(&dat_path, "$info=sf2\n$mame\nSF2 EXCLUSIVE DATA\n$end\n")
        .expect("write mameinfo.dat");
    cfg.insert(
        "mameinfo_dat_path".into(),
        toml::Value::String(dat_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write dat config");

    let m1 = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn with dat");
    let w1 = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w1, "sf");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w1);
    driver.click_at(w1, 165, 258).expect("MAME Info tab");
    thread::sleep(Duration::from_millis(700));
    let with_dat_sf = driver.capture_window_rgba(w1).expect("capture with dat sf");
    driver.send_keys(w1, &["Escape"]).expect("back to Library");
    thread::sleep(Duration::from_millis(250));
    open_detail_via_search(&driver, w1, "sf2");
    thread::sleep(Duration::from_millis(300));
    scroll_detail_to_history(&driver, w1);
    driver.click_at(w1, 165, 258).expect("MAME Info tab");
    thread::sleep(Duration::from_millis(700));
    let with_dat_sf2 = driver
        .capture_window_rgba(w1)
        .expect("capture with dat sf2");
    wait_close_gracefully(&driver, w1, m1);

    let sf_diff = image_rect_diff_count(
        &base_sf,
        &with_dat_sf,
        24,
        240,
        with_dat_sf.width().saturating_sub(48),
        with_dat_sf.height().saturating_sub(260),
        15,
    );
    let sf2_diff = image_rect_diff_count(
        &base_sf2,
        &with_dat_sf2,
        24,
        240,
        with_dat_sf2.width().saturating_sub(48),
        with_dat_sf2.height().saturating_sub(260),
        15,
    );
    assert!(
        sf_diff <= 10,
        "$info=sf2 must NOT collide with sf (sf_diff={sf_diff})"
    );
    assert!(
        sf2_diff > 30,
        "$info=sf2 must render for sf2 (sf2_diff={sf2_diff})"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f13_02_history_xml_misses_cached_no_repeat_parse_on_reselect() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml_games = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="galaga" sourcefile="g.cpp"><description>Galaga</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml_games), &[]);
    let hist_path = env.dats_dir().join("history.xml");
    let mut hist = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<history>\n");
    let pad = "B".repeat(1800);
    for i in 0..6500 {
        hist.push_str(&format!(
            "<entry><systems><system name=\"dummy{i}\"/></systems><text>{pad}</text></entry>\n"
        ));
    }
    hist.push_str("<entry><systems><system name=\"puckman\"/></systems><text>Puckman only</text></entry>\n</history>\n");
    fs::write(&hist_path, hist).expect("write ~12MB history.xml");
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist_path.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let pid = managed.pid();
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(1500));

    let cycle_start = Instant::now();
    for _ in 0..3 {
        driver.send_keys(wid, &["Escape"]).expect("back to Library");
        thread::sleep(Duration::from_millis(250));
        open_detail_via_search(&driver, wid, "galaga");
        driver.send_keys(wid, &["Escape"]).expect("back to Library");
        thread::sleep(Duration::from_millis(250));
        open_detail_via_search(&driver, wid, "pacman");
    }
    let cycle_elapsed = cycle_start.elapsed();
    let t0 = proc_cpu_ticks(pid).expect("t0");
    thread::sleep(Duration::from_millis(1500));
    let t1 = proc_cpu_ticks(pid).expect("t1");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        cycle_elapsed < Duration::from_secs(15),
        "re-selecting missed history entries took too long: {cycle_elapsed:?}"
    );
    assert!(t1.saturating_sub(t0) <= 25);
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f13_03_directory_change_clears_history_cache_and_reloads_updated_dat() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let h1 = env.dats_dir().join("history_v1.xml");
    let h2 = env.dats_dir().join("history_v2.xml");
    fs::write(
        &h1,
        "<?xml version=\"1.0\"?><history><entry><systems><system name=\"galaga\"/></systems><text>Galaga only</text></entry></history>",
    )
    .expect("write h1");
    fs::write(&h2, FixtureFactory::sample_history_xml()).expect("write h2");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    cfg.insert(
        "history_path".into(),
        toml::Value::String(h1.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver.click_at(wid, 120, 147).expect("focus Legacy search");
    thread::sleep(Duration::from_millis(100));
    driver.type_text(wid, "Pac-Man").expect("filter to Pac-Man");
    thread::sleep(Duration::from_millis(450));
    driver
        .click_at(wid, 640, 123)
        .expect("unfocus Legacy search");
    thread::sleep(Duration::from_millis(100));
    driver.send_keys(wid, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(700));
    let shot_v1 = driver.capture_window_rgba(wid).expect("capture v1");

    driver.click_at(wid, 130, 20).expect("Options");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 190, 47).expect("Directories & Paths");
    thread::sleep(Duration::from_millis(350));
    driver.click_at(wid, 319, 401).expect("INI & DAT Files");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 706, 558)
        .expect("focus History TextEdit");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear History");
    driver
        .type_text(wid, &h2.display().to_string())
        .expect("type h2");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(wid, 1156, 683)
        .expect("click Directories OK");
    thread::sleep(Duration::from_millis(1200));
    driver.send_keys(wid, &["Up"]).expect("re-select pacman");
    thread::sleep(Duration::from_millis(700));
    let shot_v2 = driver.capture_window_rgba(wid).expect("capture v2");
    wait_close_gracefully(&driver, wid, managed);

    let diff = image_rect_diff_count(&shot_v1, &shot_v2, 850, 400, 350, 360, 15);
    assert!(
        diff > 30,
        "in-process history_path change must clear miss cache and reload history_v2.xml, diff={diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f13_04_malformed_history_xml_and_invalid_utf8_dat_bytes_do_not_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let hist = env.dats_dir().join("history.xml");
    let dat = env.dats_dir().join("mameinfo.dat");
    fs::write(
        &hist,
        "<?xml version=\"1.0\"?><history><entry><systems><system name=\"pacman\"/></systems><text>Broken &amp; <unclosed",
    )
    .expect("write malformed history.xml");
    fs::write(&dat, b"$info=pacman\n$mame\n\xff\xfeCaf\xe9 \x80\n$end\n")
        .expect("write invalid UTF-8 dat");
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist.display().to_string()),
    );
    cfg.insert(
        "mameinfo_dat_path".into(),
        toml::Value::String(dat.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(800));
    scroll_detail_to_history(&driver, wid);
    driver.click_at(wid, 165, 258).expect("click MAME Info tab");
    thread::sleep(Duration::from_millis(300));
    let shot = driver.capture_window_rgba(wid).expect("capture shot");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f13_05_zip_suffix_stripped_and_nonexistent_dat_paths_do_not_stall() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let hist = env.dats_dir().join("history.xml");
    fs::write(&hist, FixtureFactory::sample_history_xml()).expect("write history.xml");

    // Baseline RedesignPreview Detail without history_path
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write baseline Redesign config");
    let m_base = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn Redesign baseline");
    let w_base = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, w_base, "pacman");
    thread::sleep(Duration::from_millis(350));
    scroll_detail_to_history(&driver, w_base);
    thread::sleep(Duration::from_millis(250));
    let shot_no_hist = driver
        .capture_window_rgba(w_base)
        .expect("capture Detail without history_path");
    wait_close_gracefully(&driver, w_base, m_base);

    // Populated config with history_path, nonexistent DATs, and .zip-suffixed ROM names
    cfg.insert(
        "history_path".into(),
        toml::Value::String(hist.display().to_string()),
    );
    for missing_key in [
        "mameinfo_dat_path",
        "command_dat_path",
        "hiscore_dat_path",
        "gameinit_dat_path",
    ] {
        cfg.insert(
            missing_key.into(),
            toml::Value::String(
                env.root()
                    .join(format!("missing_{missing_key}.dat"))
                    .display()
                    .to_string(),
            ),
        );
    }
    cfg.insert(
        "selected_rom".into(),
        toml::Value::String("pacman.zip".into()),
    );
    cfg.insert(
        "last_selected_game".into(),
        toml::Value::String("pacman.zip".into()),
    );

    // RedesignPreview Detail with history_path + nonexistent DATs must render pacman history
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Redesign config with history_path");
    let m_redesign = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn Redesign with history");
    let w_redesign = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, w_redesign, "pacman");
    thread::sleep(Duration::from_millis(550));
    scroll_detail_to_history(&driver, w_redesign);
    thread::sleep(Duration::from_millis(300));
    let shot_with_hist = driver
        .capture_window_rgba(w_redesign)
        .expect("capture Detail with history_path");
    let res_redesign = wait_close_gracefully(&driver, w_redesign, m_redesign);

    assert!(!res_redesign.stderr.contains("panicked at"));
    assert!(res_redesign.status.map(|s| s.success()).unwrap_or(false));
    let hist_diff = image_rect_diff_count(
        &shot_no_hist,
        &shot_with_hist,
        24,
        240,
        shot_with_hist.width().saturating_sub(48),
        shot_with_hist.height().saturating_sub(260),
        15,
    );
    assert!(
        hist_diff > 30,
        "Detail History card must render pacman history instead of stalling on nonexistent DATs (diff={hist_diff})"
    );

    // LegacyDock with selected_rom/last_selected_game = "pacman.zip" and nonexistent DATs
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write LegacyDock config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn LegacyDock");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(900));
    let shot_dock = driver.capture_window_rgba(wid).expect("capture LegacyDock");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot_dock));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
}

// ============================================================================
// F14: Software Lists (hash/*.xml) & Launching (t2_f14_01 .. t2_f14_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f14_01_logiqx_datafile_xml_rejected_cleanly_in_legacy_and_redesign() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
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

    // LegacyDock
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write LegacyDock config");
    let m_dock = env.spawn_mameuix_with_xvfb(&xvfb, &[]).expect("spawn dock");
    let w_dock = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let shot_dock = driver.capture_window_rgba(w_dock).expect("capture dock");
    let res_dock = wait_close_gracefully(&driver, w_dock, m_dock);
    assert!(image_is_non_uniform(&shot_dock));
    assert!(!res_dock.stderr.contains("panicked at"));

    // RedesignPreview
    set_table_str(&mut cfg, "preferences", "ui_shell", "RedesignPreview");
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write Redesign config");
    let m_red = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn redesign");
    let w_red = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, w_red, "a2600");
    thread::sleep(Duration::from_millis(300));
    driver
        .click_at(w_red, 268, 428)
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(200));
    driver.click_at(w_red, 316, 500).expect("click empty slot");
    let res_red = wait_close_gracefully(&driver, w_red, m_red);

    assert!(!res_red.stderr.contains("panicked at"));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
    assert!(
        launches.is_empty(),
        "Logiqx <datafile> must not yield launchable software"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f14_02_non_xml_files_in_hash_dir_ignored_without_error() {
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
    fs::write(env.hash_dir().join("README.md"), "# Hash docs\n").expect("write README.md");
    fs::write(env.hash_dir().join("a5200.hsi"), b"\x00\xffBINARY").expect("write a5200.hsi");
    fs::write(env.hash_dir().join("notes.txt"), "notes\n").expect("write notes.txt");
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "a2600");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, 268, 428)
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(300));
    driver.click_at(wid, 316, 500).expect("click combat Launch");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        launches.iter().any(|inv| {
            inv.args.iter().any(|a| a == "a2600") && inv.args.iter().any(|a| a == "combat")
        }),
        "expected a2600 combat launch despite non-XML files in hash/: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f14_03_invalid_or_missing_hash_path_handled_gracefully() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("a2600", &[("tia.bin", b"A2600")])],
    );
    let empty_file = env.dats_dir().join("empty.txt");
    fs::write(&empty_file, b"").expect("write empty.txt");

    for bad_path in [env.root().join("nonexistent_hash_dir"), empty_file] {
        cfg.insert(
            "hash_path".into(),
            toml::Value::String(bad_path.display().to_string()),
        );
        for shell in ["LegacyDock", "RedesignPreview"] {
            set_table_str(&mut cfg, "preferences", "ui_shell", shell);
            env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
                .expect("write config");
            let managed = env
                .spawn_mameuix_with_xvfb(&xvfb, &[])
                .expect("spawn mameuix");
            let wid = driver
                .wait_for_window("MAMEUIx", Duration::from_secs(8))
                .expect("wait_for_window")
                .expect("wid");
            thread::sleep(Duration::from_millis(600));
            if shell == "RedesignPreview" {
                open_detail_via_search(&driver, wid, "a2600");
                thread::sleep(Duration::from_millis(300));
            }
            let shot = driver.capture_window_rgba(wid).expect("capture shot");
            let res = wait_close_gracefully(&driver, wid, managed);
            assert!(image_is_non_uniform(&shot));
            assert!(!res.stderr.contains("panicked at"));
            assert!(res.status.map(|s| s.success()).unwrap_or(false));
        }
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f14_04_malformed_xml_in_hash_dir_collects_error_without_aborting_valid_xml() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("a2600", &[("tia.bin", b"A2600")])],
    );
    fs::write(
        env.hash_dir().join("000_broken.xml"),
        "<?xml version=\"1.0\"?><softwarelist name=\"broken\"><software name=\"bad\"><description>Truncated",
    )
    .expect("write 000_broken.xml");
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "a2600");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, 268, 428)
        .expect("click Software Lists tab");
    thread::sleep(Duration::from_millis(300));
    driver.click_at(wid, 316, 500).expect("click combat Launch");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        launches.iter().any(|inv| {
            inv.args.iter().any(|a| a == "a2600") && inv.args.iter().any(|a| a == "combat")
        }),
        "000_broken.xml must not abort scanning valid a2600.xml: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f14_05_system_with_empty_software_lists_hides_or_disables_software_tab() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "a2600");
    thread::sleep(Duration::from_millis(400));
    let shot_a2600 = driver
        .capture_window_rgba(wid)
        .expect("capture a2600 detail");

    driver.send_keys(wid, &["Escape"]).expect("back to library");
    thread::sleep(Duration::from_millis(250));
    open_detail_via_search(&driver, wid, "pacman");
    thread::sleep(Duration::from_millis(400));
    let shot_pacman = driver
        .capture_window_rgba(wid)
        .expect("capture pacman detail");
    driver
        .click_at(wid, 268, 428)
        .expect("click where tab would be");
    thread::sleep(Duration::from_millis(150));
    driver
        .click_at(wid, 316, 500)
        .expect("click where launch would be");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_millis(150));
    assert!(
        launches.is_empty(),
        "pacman has no software lists to launch"
    );
    let tab_diff = image_rect_diff_count(&shot_a2600, &shot_pacman, 24, 390, 500, 60, 15);
    assert!(
        tab_diff > 20,
        "Detail tab area must differ between a2600 (has software lists) and pacman (none), diff={tab_diff}"
    );
}

// ============================================================================
// F15: Dialogs & Shared Notifications (t2_f15_01 .. t2_f15_05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f15_01_closing_mame_finder_with_x_does_not_open_manual_mame() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    MockMameBuilder::new()
        .build_in(&env.home_dir().join(".local").join("bin"))
        .expect("build mock mame");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(600));
    let shot_open = driver
        .capture_window_rgba(wid)
        .expect("capture open MameFinder");

    driver
        .click_at(wid, 843, 81)
        .expect("click MameFinder titlebar X");
    thread::sleep(Duration::from_millis(400));
    let shot_closed = driver.capture_window_rgba(wid).expect("capture after X");
    thread::sleep(Duration::from_millis(400));
    let shot_steady = driver.capture_window_rgba(wid).expect("capture steady");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    let closed_diff = image_rect_diff_count(&shot_open, &shot_closed, 250, 70, 620, 260, 15);
    assert!(
        closed_diff > 500,
        "clicking MameFinder X must close MameFinder dialog (diff={closed_diff})"
    );
    let steady_diff = image_rect_diff_count(&shot_closed, &shot_steady, 250, 250, 560, 320, 15);
    assert!(
        steady_diff <= 300,
        "closing MameFinder with X must NOT open ManualMame (steady_diff={steady_diff})"
    );
    let non_spinner_diff =
        image_rect_diff_count(&shot_closed, &shot_steady, 350, 260, 340, 280, 15);
    assert!(
        non_spinner_diff <= 20,
        "non-spinner ManualMame bounds must remain idle after closing MameFinder (non_spinner_diff={non_spinner_diff})"
    );
    if env.config_toml_path().exists() {
        let saved = env.parse_config_toml().expect("parse config");
        let exec_len = saved
            .get("mame_executables")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        assert_eq!(
            exec_len, 0,
            "closing MameFinder must leave 0 mame_executables"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f15_02_manual_mame_dialog_rejects_nonexistent_and_non_mame_paths() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let not_mame = env.mame_bin_dir().join("not_mame");
    write_executable_script(&not_mame, "#!/bin/sh\necho \"not mame\" >&2\nexit 1\n")
        .expect("write not_mame");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    // Open ManualMame via MameFinder's "Browse Manually..." button
    driver
        .click_at(wid, 442, 288)
        .expect("click Browse Manually...");
    thread::sleep(Duration::from_millis(450));

    driver
        .click_at(wid, 451, 448)
        .expect("focus ManualMame Path TextEdit");
    thread::sleep(Duration::from_millis(150));
    driver
        .type_text(wid, "/nonexistent/bogus_mame")
        .expect("type nonexistent path");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 281, 632)
        .expect("click OK on nonexistent path");
    thread::sleep(Duration::from_millis(250));

    driver
        .click_at(wid, 451, 448)
        .expect("focus Path TextEdit again");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear Path");
    thread::sleep(Duration::from_millis(80));
    driver
        .type_text(wid, &not_mame.display().to_string())
        .expect("type not_mame path");
    let mut shot_err = driver
        .capture_window_rgba(wid)
        .expect("capture error label");
    let has_red =
        FixtureFactory::wait_until(Duration::from_secs(3), Duration::from_millis(100), || {
            shot_err = driver
                .capture_window_rgba(wid)
                .expect("capture error label");
            image_has_pixel(&shot_err, |p| p[0] > 180 && p[1] < 80 && p[2] < 80)
        });
    driver
        .click_at(wid, 281, 632)
        .expect("click OK on not_mame");
    thread::sleep(Duration::from_millis(200));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        has_red && image_has_pixel(&shot_err, |p| p[0] > 180 && p[1] < 80 && p[2] < 80),
        "ManualMame must display red error for non-MAME executable"
    );
    if env.config_toml_path().exists() {
        let saved = env.parse_config_toml().expect("parse config");
        let exec_len = saved
            .get("mame_executables")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        assert_eq!(
            exec_len, 0,
            "invalid MAME must not be saved into mame_executables"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f15_03_preferences_dialog_wires_window_width_fullscreen_vsync_confirm_exit() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    set_table_bool(&mut cfg, "preferences", "confirm_exit", false);
    set_table_bool(&mut cfg, "preferences", "fullscreen", false);
    set_table_bool(&mut cfg, "preferences", "vsync", true);
    set_nested_value(
        &mut cfg,
        &["preferences", "window_width"],
        toml::Value::Float(1200.0),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(650));

    driver.click_at(wid, 130, 20).expect("click Options");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 152, 75).expect("click Preferences");
    thread::sleep(Duration::from_millis(350));

    // Toggle "Confirm before exiting" on General tab
    driver.click_at(wid, 581, 447).expect("toggle confirm_exit");
    thread::sleep(Duration::from_millis(150));

    // Switch to Display tab and toggle fullscreen, vsync, and Window Width
    driver
        .click_at(wid, 424, 297)
        .expect("click Display section");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 580, 608).expect("toggle fullscreen");
    thread::sleep(Duration::from_millis(120));
    driver.click_at(wid, 580, 637).expect("toggle vsync");
    thread::sleep(Duration::from_millis(120));
    driver
        .click_at(wid, 709, 672)
        .expect("click Window Width DragValue");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a"])
        .expect("select Window Width");
    driver.type_text(wid, "1360").expect("type 1360");
    driver.send_keys(wid, &["Return"]).expect("commit 1360");
    thread::sleep(Duration::from_millis(150));

    driver
        .click_at(wid, 1156, 747)
        .expect("click Preferences OK");

    // Wait for config.toml persistence BEFORE closing so any confirm_exit modal cannot block reading saved TOML.
    let persisted =
        FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(50), || {
            env.parse_config_toml()
                .ok()
                .and_then(|t| t.get("preferences").and_then(|v| v.as_table()).cloned())
                .and_then(|p| p.get("confirm_exit").and_then(|v| v.as_bool()))
                == Some(true)
        });
    let saved = env
        .parse_config_toml()
        .expect("parse saved config after OK");

    let _ = driver.send_wm_delete(wid);
    let res = managed
        .wait_or_terminate(Duration::from_secs(3))
        .expect("wait_or_terminate");
    assert!(!res.stderr.contains("panicked at"));

    assert!(
        persisted,
        "Preferences OK must persist confirm_exit=true immediately: {saved:?}"
    );
    let prefs = saved
        .get("preferences")
        .and_then(|v| v.as_table())
        .expect("preferences");
    assert_eq!(
        prefs.get("confirm_exit").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        prefs.get("fullscreen").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(prefs.get("vsync").and_then(|v| v.as_bool()), Some(false));
    let width = prefs
        .get("window_width")
        .and_then(|v| v.as_float())
        .unwrap_or(1200.0);
    assert!(
        (width - 1200.0).abs() > 1.0,
        "expected Window Width to update from 1200.0, got {width}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f15_04_legacy_rom_verify_dialog_x_close_button_closes_window() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    let shot_base = driver.capture_window_rgba(wid).expect("capture base");

    driver.click_at(wid, 186, 20).expect("click Tools");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 248, 47)
        .expect("click ROM Verification");
    thread::sleep(Duration::from_millis(350));
    let shot_open = driver.capture_window_rgba(wid).expect("capture open");

    driver
        .click_at(wid, 1164, 193)
        .expect("click RomVerifyDialog × close button");
    thread::sleep(Duration::from_millis(300));
    let shot_closed = driver.capture_window_rgba(wid).expect("capture closed");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    let open_diff = image_rect_diff_count(&shot_base, &shot_open, 280, 120, 800, 560, 15);
    assert!(
        open_diff > 500,
        "RomVerifyDialog must visibly open, open_diff={open_diff}"
    );
    let close_diff = image_rect_diff_count(&shot_base, &shot_closed, 280, 120, 800, 560, 15);
    assert!(
        close_diff < 100,
        "RomVerifyDialog × button must close dialog, close_diff={close_diff}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f15_05_show_plugin_info_runs_async_and_surfaces_ui_result() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new()
            .with_showconfig_sleep_ms(1200)
            .with_showconfig("pluginspath /mock/plugins\nplugins 1\n"),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver.send_keys(wid, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(120));

    driver.click_at(wid, 186, 20).expect("click Tools");
    thread::sleep(Duration::from_millis(250));
    let t0 = Instant::now();
    driver
        .click_at(wid, 254, 119)
        .expect("click Plugin Support Info");
    thread::sleep(Duration::from_millis(100));
    let shot_during = driver
        .capture_window_rgba(wid)
        .expect("capture during probe");
    driver
        .click_at(wid, 187, 61)
        .expect("click Properties immediately");
    let ui_elapsed = t0.elapsed();

    thread::sleep(Duration::from_millis(1500));
    let shot_after = driver
        .capture_window_rgba(wid)
        .expect("capture after probe");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        ui_elapsed < Duration::from_millis(900),
        "show_plugin_info blocked UI thread ({ui_elapsed:?})"
    );
    let invs = mock.read_structured_invocations().expect("read mock log");
    assert!(
        invs.iter().any(|inv| inv
            .args
            .iter()
            .any(|a| a == "-showconfig" || a == "-showplugins")),
        "expected -showconfig or -showplugins invocation: {invs:?}"
    );
    let diff = image_rect_diff_count(
        &shot_during,
        &shot_after,
        0,
        0,
        shot_after.width(),
        shot_after.height(),
        15,
    );
    assert!(
        diff > 30,
        "expected UI update after async plugin info finished, diff={diff}"
    );
}

// ============================================================================
// F16: Redesign Library: Sorting, Clones, Filters & Keyboard Nav (t2_f16)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f16_01_clone_only_favorites_and_available_visible_when_parent_missing() {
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
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(800));

    // Available collection (110, 182)
    driver.click_at(wid, 110, 182).expect("click Available");
    thread::sleep(Duration::from_millis(450));
    driver
        .click_at(wid, 450, 153)
        .expect("open Row 1 clone Detail");
    thread::sleep(Duration::from_millis(450));
    driver.click_at(wid, 1135, 370).expect("click PLAY");
    thread::sleep(Duration::from_millis(350));
    driver.click_at(wid, 55, 72).expect("back to LIBRARY");
    thread::sleep(Duration::from_millis(350));

    // Favorites collection (110, 219)
    driver.click_at(wid, 110, 219).expect("click Favorites");
    thread::sleep(Duration::from_millis(450));
    driver
        .click_at(wid, 450, 153)
        .expect("open Row 1 clone Detail");
    thread::sleep(Duration::from_millis(450));
    driver.click_at(wid, 1135, 370).expect("click PLAY");

    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(
        launches.len(),
        2,
        "expected 2 pacman launches: {launches:?}"
    );
    assert!(
        launches
            .iter()
            .all(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f16_02_rapid_up_down_clamps_at_bounds_and_empty_table_no_panic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha" sourcefile="a.cpp"><description>Alpha Game</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="zeta" sourcefile="z.cpp"><description>Zeta Game</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[("alpha", &[("a.bin", b"1")]), ("zeta", &[("z.bin", b"1")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    // Empty filtered table bounds check
    driver.send_keys(wid, &["ctrl+f"]).expect("Ctrl+F");
    thread::sleep(Duration::from_millis(120));
    driver
        .type_text(wid, "zzzz_empty")
        .expect("type empty query");
    thread::sleep(Duration::from_millis(450));
    unfocus_search_via_neutral_topbar(&driver, wid);
    driver
        .send_keys(
            wid,
            &["Down", "Down", "Down", "Up", "Up", "Up", "Space", "Return"],
        )
        .expect("nav on 0-row table");
    thread::sleep(Duration::from_millis(200));

    // Restore full 2-row table and clamp Up -> alpha, Down -> zeta
    driver.send_keys(wid, &["Escape"]).expect("clear search");
    thread::sleep(Duration::from_millis(400));
    unfocus_search_via_neutral_topbar(&driver, wid);
    driver
        .send_keys(wid, &["Up", "Up", "Up", "Up", "Return"])
        .expect("clamp to row 0 and launch");
    thread::sleep(Duration::from_millis(300));
    driver
        .send_keys(wid, &["Down", "Down", "Down", "Down", "Return"])
        .expect("clamp to last row and launch");

    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
    assert_eq!(
        launches.len(),
        2,
        "expected 2 clamped launches: {launches:?}"
    );
    assert!(launches[0].args.iter().any(|a| a == "alpha"));
    assert!(launches[1].args.iter().any(|a| a == "zeta"));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f16_03_redesign_arrow_navigation_does_not_double_trigger_legacy_nav() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha" sourcefile="a.cpp"><description>Alpha</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="beta" sourcefile="b.cpp"><description>Beta</description><year>1981</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="gamma" sourcefile="g.cpp"><description>Gamma</description><year>1982</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("alpha", &[("a.bin", b"1")]),
            ("beta", &[("b.bin", b"1")]),
            ("gamma", &[("g.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver.send_keys(wid, &["Down"]).expect("step 1 to alpha");
    thread::sleep(Duration::from_millis(80));
    driver.send_keys(wid, &["Down"]).expect("step 2 to beta");
    thread::sleep(Duration::from_millis(80));
    driver.send_keys(wid, &["Return"]).expect("launch beta");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    assert_eq!(launches.len(), 1);
    assert!(
        launches[0].args.iter().any(|a| a == "beta"),
        "expected exact single-step arrow nav to land on 'beta' (not skip to 'gamma'): {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f16_04_esc_from_detail_preserves_active_search_query() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha" sourcefile="a.cpp"><description>Alpha</description><year>1980</year><manufacturer>Test</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="zeta" sourcefile="z.cpp"><description>Zeta</description><year>1982</year><manufacturer>Test</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("alpha", &[("a.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
            ("zeta", &[("z.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    open_detail_via_search(&driver, wid, "pacman");
    let shot_detail = driver.capture_window_rgba(wid).expect("capture Detail");
    driver
        .send_keys(wid, &["Escape"])
        .expect("Esc back from Detail");
    thread::sleep(Duration::from_millis(250));
    let shot_lib = driver.capture_window_rgba(wid).expect("capture Library");

    unfocus_search_via_neutral_topbar(&driver, wid);
    driver
        .send_keys(wid, &["Down", "Return"])
        .expect("launch preserved top filtered row");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    let back_diff = image_rect_diff_count(
        &shot_detail,
        &shot_lib,
        0,
        60,
        shot_lib.width(),
        shot_lib.height() - 60,
        15,
    );
    assert!(
        back_diff > 500,
        "Esc must return from Detail to Library, back_diff={back_diff}"
    );
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman")),
        "Esc from Detail must preserve active 'pacman' search query: {launches:?}"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f16_05_ctrl_f_on_verification_and_settings_switches_to_search_safely() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="alpha" sourcefile="a.cpp"><description>Alpha</description><year>1980</year><manufacturer>Test</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
        &[
            ("alpha", &[("a.bin", b"1")]),
            ("pacman", &[("p.bin", b"1")]),
        ],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver.click_at(wid, 302, 26).expect("VERIFICATION");
    thread::sleep(Duration::from_millis(350));
    launch_via_search_and_enter(&driver, wid, "pacman", Duration::from_millis(450));

    driver.click_at(wid, 414, 26).expect("SETTINGS");
    thread::sleep(Duration::from_millis(350));
    driver
        .send_keys(wid, &["ctrl+f"])
        .expect("Ctrl+F from SETTINGS");
    thread::sleep(Duration::from_millis(250));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear search from SETTINGS");
    thread::sleep(Duration::from_millis(120));
    driver.type_text(wid, "alpha").expect("type alpha");
    thread::sleep(Duration::from_millis(450));
    unfocus_search_via_neutral_topbar(&driver, wid);
    driver.send_keys(wid, &["Down"]).expect("select alpha");
    thread::sleep(Duration::from_millis(80));
    driver.send_keys(wid, &["Return"]).expect("launch alpha");

    let launches = wait_for_launch_log(&mock, 2, Duration::from_secs(4));
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "pacman"))
    );
    assert!(
        launches
            .iter()
            .any(|inv| inv.args.iter().any(|a| a == "alpha"))
    );
}

// ============================================================================
// F17: Redesign Detail, Properties, Shaders & stderr UI (t2_f17_01 .. 05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f17_01_mame_launch_failure_surfaces_stderr_and_keeps_stats_accurate() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, cfg) = setup_mock_env(
        MockMameBuilder::new().with_launch_behavior(
            2,
            "Error: required rom pacman.6e missing\nFatal error\n",
            50,
        ),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_clone_via_search(&driver, wid, "pacman");
    let before = driver
        .capture_window_rgba(wid)
        .expect("capture Detail before PLAY");
    driver.click_at(wid, 1135, 370).expect("click Detail PLAY");
    thread::sleep(Duration::from_millis(500));
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(3));
    let after = driver
        .capture_window_rgba(wid)
        .expect("capture Detail after error");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert_eq!(launches.len(), 1);
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
    let diff = image_rect_diff_count(&before, &after, 0, 0, after.width(), after.height(), 15);
    assert!(
        diff > 50,
        "expected stderr UI toast/modal diff in Detail, diff={diff}"
    );

    let saved = env
        .parse_config_toml()
        .expect("parse config after failed launch");
    if let Some(pacman_stats) = saved
        .get("game_stats")
        .and_then(|v| v.as_table())
        .and_then(|t| t.get("pacman"))
        .and_then(|v| v.as_table())
    {
        let play_count = pacman_stats
            .get("play_count")
            .and_then(|v| v.as_integer())
            .unwrap_or(0);
        let total_play_time = pacman_stats
            .get("total_play_time")
            .and_then(|v| v.as_integer())
            .unwrap_or(0);
        assert_eq!(
            play_count, 0,
            "failed MAME launch must not record play_count: {pacman_stats:?}"
        );
        assert_eq!(
            total_play_time, 0,
            "failed MAME launch must not inflate total_play_time: {pacman_stats:?}"
        );
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f17_02_empty_cpus_and_displays_render_graceful_fallback_in_detail() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="nospec" sourcefile="test.cpp">
    <description>No Hardware Tags</description>
    <year>1982</year>
    <manufacturer>Test</manufacturer>
    <driver status="good"/>
  </machine>
</mame>"#;
    let (env, _mock, cfg) = setup_mock_env(MockMameBuilder::new().with_listxml(xml), &[]);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    open_detail_via_search(&driver, wid, "nospec");
    thread::sleep(Duration::from_millis(400));
    let shot = driver
        .capture_window_rgba(wid)
        .expect("capture nospec Detail");
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f17_03_changing_catver_or_history_path_invalidates_history_panel_cache() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    let h1 = env.dats_dir().join("history_v1.xml");
    let h2 = env.dats_dir().join("history_v2.xml");
    let c1 = env.dats_dir().join("catver_v1.ini");
    let c2 = env.dats_dir().join("catver_v2.ini");
    fs::write(&h1, "<?xml version=\"1.0\"?><history></history>").expect("write h1");
    fs::write(&h2, FixtureFactory::sample_history_xml()).expect("write h2");
    fs::write(&c1, "[Category]\npacman=Puzzle\n").expect("write c1");
    fs::write(&c2, "[Category]\npacman=Maze / Updated\n").expect("write c2");

    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    cfg.insert(
        "history_path".into(),
        toml::Value::String(h1.display().to_string()),
    );
    cfg.insert(
        "catver_ini_path".into(),
        toml::Value::String(c1.display().to_string()),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));
    driver.click_at(wid, 120, 147).expect("focus Legacy search");
    thread::sleep(Duration::from_millis(100));
    driver.type_text(wid, "Pac-Man").expect("filter to Pac-Man");
    thread::sleep(Duration::from_millis(450));
    driver
        .click_at(wid, 640, 123)
        .expect("unfocus Legacy search");
    thread::sleep(Duration::from_millis(100));
    driver.send_keys(wid, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(700));
    let shot_before = driver.capture_window_rgba(wid).expect("capture before");

    driver.click_at(wid, 130, 20).expect("Options");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 190, 47).expect("Directories & Paths");
    thread::sleep(Duration::from_millis(350));
    driver.click_at(wid, 319, 401).expect("INI & DAT Files");
    thread::sleep(Duration::from_millis(250));

    driver.click_at(wid, 706, 387).expect("focus Catver INI");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear Catver");
    driver
        .type_text(wid, &c2.display().to_string())
        .expect("type c2");

    driver.click_at(wid, 706, 558).expect("focus History");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear History");
    driver
        .type_text(wid, &h2.display().to_string())
        .expect("type h2");
    thread::sleep(Duration::from_millis(150));

    driver
        .click_at(wid, 1156, 683)
        .expect("click Directories OK");
    thread::sleep(Duration::from_millis(1200));
    driver.send_keys(wid, &["Up"]).expect("re-select pacman");
    thread::sleep(Duration::from_millis(700));
    let shot_after = driver.capture_window_rgba(wid).expect("capture after");
    wait_close_gracefully(&driver, wid, managed);

    let diff = image_rect_diff_count(&shot_before, &shot_after, 850, 400, 350, 360, 15);
    assert!(
        diff > 30,
        "changing catver/history paths must invalidate HistoryPanel cache, diff={diff}"
    );
    let saved = env.parse_config_toml().expect("parse config");
    assert_eq!(
        saved.get("history_path").and_then(|v| v.as_str()),
        Some(h2.display().to_string().as_str())
    );
    assert_eq!(
        saved.get("catver_ini_path").and_then(|v| v.as_str()),
        Some(c2.display().to_string().as_str())
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f17_04_revalidating_invalid_mame_path_shows_error_without_corrupting_entry() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    set_nested_value(
        &mut cfg,
        &["mame_executables"],
        toml::Value::Array(vec![{
            let mut t = toml::Table::new();
            t.insert("name".into(), toml::Value::String("Mock MAME".into()));
            t.insert(
                "path".into(),
                toml::Value::String(mock.path().display().to_string()),
            );
            t.insert("version".into(), toml::Value::String("0.289 (mock)".into()));
            t.insert("total_games".into(), toml::Value::Integer(6));
            t.insert("working_games".into(), toml::Value::Integer(6));
            toml::Value::Table(t)
        }]),
    );
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver.click_at(wid, 130, 20).expect("Options");
    thread::sleep(Duration::from_millis(250));
    driver.click_at(wid, 190, 47).expect("Directories & Paths");
    thread::sleep(Duration::from_millis(350));
    driver
        .click_at(wid, 719, 409)
        .expect("focus MAME Path TextEdit");
    thread::sleep(Duration::from_millis(120));
    driver
        .send_keys(wid, &["ctrl+a", "BackSpace"])
        .expect("clear MAME Path");
    driver
        .type_text(wid, "/nonexistent/broken_mame")
        .expect("type broken mame");
    thread::sleep(Duration::from_millis(150));
    driver.click_at(wid, 1042, 415).expect("click Validate");
    thread::sleep(Duration::from_millis(300));
    let shot_err = driver
        .capture_window_rgba(wid)
        .expect("capture validation error");
    driver
        .click_at(wid, 1088, 683)
        .expect("click Directories Cancel");
    thread::sleep(Duration::from_millis(250));
    wait_close_gracefully(&driver, wid, managed);

    assert!(
        image_has_pixel(&shot_err, |p| p[0] > 180 && p[1] < 90 && p[2] < 90),
        "revalidating nonexistent MAME path must show red error"
    );
    let saved = env.parse_config_toml().expect("parse config");
    let exe = saved
        .get("mame_executables")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_table())
        .expect("mame_executables[0]");
    assert_eq!(
        exe.get("path").and_then(|v| v.as_str()),
        Some(mock.path().display().to_string().as_str())
    );
    assert_eq!(
        exe.get("version").and_then(|v| v.as_str()),
        Some("0.289 (mock)")
    );
    assert_eq!(exe.get("total_games").and_then(|v| v.as_integer()), Some(6));
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f17_05_detail_back_button_and_esc_preserve_selection_and_scroll() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\">\n");
    for i in 0..60 {
        let name = format!("g{i:02}");
        xml.push_str(&format!(
            "  <machine name=\"{name}\" sourcefile=\"s.cpp\"><description>Game {i:02}</description><year>1985</year><manufacturer>Test</manufacturer><driver status=\"good\"/></machine>\n"
        ));
    }
    xml.push_str("</mame>\n");

    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let mock = MockMameBuilder::new()
        .with_listxml(&xml)
        .build_in(env.mame_bin_dir())
        .expect("build mock");
    for i in 0..60 {
        let name = format!("g{i:02}");
        FixtureFactory::write_dummy_rom_zip(env.roms_dir(), &name, &[("r.bin", b"1")])
            .expect("write dummy rom zip");
    }
    let cfg = FixtureFactory::base_config_table(&env, mock.path());
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    let win_ready_at = Instant::now();
    thread::sleep(Duration::from_millis(800));

    for _ in 0..25 {
        driver.send_keys(wid, &["Down"]).expect("Down");
        thread::sleep(Duration::from_millis(25));
    }

    let capture_settled_table = |min_settle: Duration, label: &str| -> RgbaImage {
        thread::sleep(min_settle);
        let mut prev = driver.capture_window_rgba(wid).expect(label);
        let deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            thread::sleep(Duration::from_millis(100));
            let curr = driver.capture_window_rgba(wid).expect(label);
            if image_rect_diff_count(&prev, &curr, 250, 80, 900, 680, 15) < 20
                || Instant::now() >= deadline
            {
                return curr;
            }
            prev = curr;
        }
    };

    // Wait past the 3.5s "Games loaded" startup toast so it cannot expire mid-comparison.
    if let Some(remaining) = Duration::from_millis(3900).checked_sub(win_ready_at.elapsed()) {
        thread::sleep(remaining);
    }
    // Wake eframe at the settled scroll offset so TableRow::response().rect
    // catches up and move the pointer out of the table area.
    thread::sleep(Duration::from_millis(300));
    unfocus_search_via_neutral_topbar(&driver, wid);
    let shot_mid = capture_settled_table(Duration::from_millis(200), "capture scrolled table");

    driver
        .send_keys(wid, &["Space"])
        .expect("open Detail via Space");
    thread::sleep(Duration::from_millis(300));
    driver.click_at(wid, 55, 72).expect("click <- LIBRARY");
    let shot_after_back = capture_settled_table(Duration::from_millis(600), "capture after Back");

    driver
        .send_keys(wid, &["Space"])
        .expect("re-open Detail via Space");
    thread::sleep(Duration::from_millis(300));
    driver
        .send_keys(wid, &["Escape"])
        .expect("close Detail via Esc");
    let shot_after_esc = capture_settled_table(Duration::from_millis(600), "capture after Esc");

    driver
        .send_keys(wid, &["Return"])
        .expect("launch preserved selection");
    let launches = wait_for_launch_log(&mock, 1, Duration::from_secs(4));
    wait_close_gracefully(&driver, wid, managed);

    let back_diff = image_rect_diff_count(&shot_mid, &shot_after_back, 250, 80, 900, 680, 15);
    let esc_diff = image_rect_diff_count(&shot_mid, &shot_after_esc, 250, 80, 900, 680, 15);
    assert!(
        back_diff < 200,
        "Back button must preserve scroll & selection, back_diff={back_diff}"
    );
    assert!(
        esc_diff < 200,
        "Esc must preserve scroll & selection, esc_diff={esc_diff}"
    );
    assert_eq!(launches.len(), 1);
    assert!(
        !launches[0].args.iter().any(|a| a == "g00"),
        "preserved row must not reset to top g00: {launches:?}"
    );
}

// ============================================================================
// F18: Legacy Shells Compatibility (LegacyDock & LegacyClassic) (t2_f18_01..05)
// ============================================================================

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f18_01_legacy_table_and_list_survive_theme_and_filter_changes() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[
            ("pacman", &[("pacman.6e", b"P")]),
            ("kinst", &[("u98-l15d.bin", b"K")]),
            ("a2600", &[("tia.bin", b"A")]),
        ],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    cfg.insert("view_mode".into(), toml::Value::String("Table".into()));
    cfg.insert("theme".into(), toml::Value::String("DarkBlue".into()));
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    let mut shot_dark_table = None;
    let dark_ready =
        FixtureFactory::wait_until(Duration::from_secs(5), Duration::from_millis(100), || {
            let shot = driver.capture_window_rgba(wid).expect("capture dark table");
            let ok = image_is_non_uniform(&shot) && image_median_luma(&shot) < 100;
            shot_dark_table = Some(shot);
            ok
        });
    assert!(dark_ready, "dark table initial frame must settle");
    thread::sleep(Duration::from_millis(250));
    let shot_dark_table = driver.capture_window_rgba(wid).expect("capture dark table");

    driver
        .click_at(wid, 447, 61)
        .expect("click List view toggle");
    let mut shot_dark_list = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(3), Duration::from_millis(100), || {
        let shot = driver.capture_window_rgba(wid).expect("capture dark list");
        let changed = image_rect_diff_count(&shot_dark_table, &shot, 280, 80, 560, 660, 15) > 50;
        shot_dark_list = Some(shot);
        changed
    });
    let shot_dark_list = shot_dark_list
        .unwrap_or_else(|| driver.capture_window_rgba(wid).expect("capture dark list"));

    driver.click_at(wid, 130, 20).expect("Options");
    let mut after_options = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(3), Duration::from_millis(100), || {
        let shot = driver
            .capture_window_rgba(wid)
            .expect("capture options menu");
        let opened = image_rect_diff_count(&shot_dark_list, &shot, 90, 22, 220, 160, 15) > 50;
        after_options = Some(shot);
        opened
    });
    let after_options = after_options.unwrap_or_else(|| {
        driver
            .capture_window_rgba(wid)
            .expect("capture options menu")
    });

    driver.click_at(wid, 152, 75).expect("Preferences");
    let mut after_prefs = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(100), || {
        let shot = driver
            .capture_window_rgba(wid)
            .expect("capture preferences");
        let opened = image_rect_diff_count(&after_options, &shot, 380, 140, 550, 450, 15) > 200;
        after_prefs = Some(shot);
        opened
    });
    let after_prefs = after_prefs.unwrap_or_else(|| {
        driver
            .capture_window_rgba(wid)
            .expect("capture preferences")
    });

    driver.click_at(wid, 424, 297).expect("Display section");
    let mut after_display = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(3), Duration::from_millis(100), || {
        let shot = driver
            .capture_window_rgba(wid)
            .expect("capture display tab");
        let switched = image_rect_diff_count(&after_prefs, &shot, 520, 120, 550, 450, 15) > 100;
        after_display = Some(shot);
        switched
    });
    let after_display = after_display.unwrap_or_else(|| {
        driver
            .capture_window_rgba(wid)
            .expect("capture display tab")
    });

    driver
        .click_at(wid, 1178, 688)
        .expect("scroll Display to Themes");
    let mut after_scroll = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(3), Duration::from_millis(100), || {
        let shot = driver
            .capture_window_rgba(wid)
            .expect("capture display scroll");
        let scrolled = image_rect_diff_count(&after_display, &shot, 520, 160, 550, 460, 15) > 100;
        after_scroll = Some(shot);
        scrolled
    });
    let after_scroll = after_scroll.unwrap_or_else(|| {
        driver
            .capture_window_rgba(wid)
            .expect("capture display scroll")
    });

    driver
        .click_at(wid, 628, 585)
        .expect("select Light Classic");
    let mut after_theme = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(3), Duration::from_millis(100), || {
        let shot = driver
            .capture_window_rgba(wid)
            .expect("capture light classic preview");
        let applied = image_rect_diff_count(&after_scroll, &shot, 10, 80, 140, 500, 20) > 100
            || image_median_luma(&shot) > 120;
        after_theme = Some(shot);
        applied
    });
    let after_theme = after_theme.unwrap_or_else(|| {
        driver
            .capture_window_rgba(wid)
            .expect("capture light classic preview")
    });

    driver
        .click_at(wid, 1156, 747)
        .expect("click Preferences OK");
    let mut shot_light_list = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(100), || {
        let shot = driver.capture_window_rgba(wid).expect("capture light list");
        let closed = image_rect_diff_count(&after_theme, &shot, 400, 200, 400, 350, 15) > 100
            && image_median_luma(&shot) > 180;
        shot_light_list = Some(shot);
        closed
    });
    let shot_light_list = shot_light_list
        .unwrap_or_else(|| driver.capture_window_rgba(wid).expect("capture light list"));

    driver
        .click_at(wid, 358, 61)
        .expect("click Table view toggle");
    let mut shot_light_table = None;
    let _ = FixtureFactory::wait_until(Duration::from_secs(4), Duration::from_millis(100), || {
        let shot = driver
            .capture_window_rgba(wid)
            .expect("capture light table");
        let switched = image_rect_diff_count(&shot_light_list, &shot, 280, 80, 560, 660, 15) > 50
            && image_median_luma(&shot) > 180;
        shot_light_table = Some(shot);
        switched
    });
    let shot_light_table = shot_light_table.unwrap_or_else(|| {
        driver
            .capture_window_rgba(wid)
            .expect("capture light table")
    });
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(!res.stderr.contains("panicked at"));
    for (label, s) in [
        ("dark_table", &shot_dark_table),
        ("dark_list", &shot_dark_list),
        ("light_list", &shot_light_list),
        ("light_table", &shot_light_table),
    ] {
        assert!(image_is_non_uniform(s), "{label} rendered blank");
    }
    assert!(image_median_luma(&shot_dark_table) < 100);
    assert!(image_median_luma(&shot_light_table) > 180);

    let saved = env.parse_config_toml().expect("parse config");
    assert_eq!(
        saved.get("view_mode").and_then(|v| v.as_str()),
        Some("Table")
    );
    assert_eq!(
        saved.get("theme").and_then(|v| v.as_str()),
        Some("LightClassic")
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f18_02_empty_games_renders_cleanly_in_legacy_dock_and_classic() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let empty_xml = "<?xml version=\"1.0\"?>\n<mame build=\"0.289 (mock)\"></mame>\n";

    for shell in ["LegacyClassic", "LegacyDock"] {
        let (env, _mock, mut cfg) =
            setup_mock_env(MockMameBuilder::new().with_listxml(empty_xml), &[]);
        set_table_str(&mut cfg, "preferences", "ui_shell", shell);
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write empty catalog config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(700));
        driver
            .send_keys(wid, &["Down", "Up", "Page_Down", "Page_Up", "Return"])
            .expect("send nav keys on empty catalog");
        thread::sleep(Duration::from_millis(200));
        let shot = driver.capture_window_rgba(wid).expect("capture screenshot");
        let res = wait_close_gracefully(&driver, wid, managed);

        assert!(image_is_non_uniform(&shot), "{shell} empty render blank");
        assert!(!res.stderr.contains("panicked at"));
        assert!(res.status.map(|s| s.success()).unwrap_or(false));
    }
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f18_03_legacy_tools_verify_selected_rom_targets_only_selected_game() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let xml = r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="puckman" sourcefile="p.cpp"><description>Alpha Puck</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
  <machine name="pacman" sourcefile="p.cpp"><description>Pac-Man</description><year>1980</year><manufacturer>Namco</manufacturer><driver status="good"/></machine>
</mame>"#;
    let (env, mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new().with_listxml(xml),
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
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    driver.click_at(wid, 120, 147).expect("focus Legacy search");
    thread::sleep(Duration::from_millis(100));
    driver.type_text(wid, "Pac-Man").expect("filter to Pac-Man");
    thread::sleep(Duration::from_millis(450));
    driver
        .click_at(wid, 640, 123)
        .expect("unfocus Legacy search");
    thread::sleep(Duration::from_millis(100));
    driver.send_keys(wid, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(150));

    driver.click_at(wid, 186, 20).expect("click Tools");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 260, 75)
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
    wait_close_gracefully(&driver, wid, managed);
    assert!(
        verify_seen,
        "Legacy Tools -> Verify Selected ROM must invoke '-verifyroms pacman'"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f18_04_legacy_game_properties_and_advanced_settings_no_partialeq_drift() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };
    let (env, _mock, mut cfg) = setup_mock_env(
        MockMameBuilder::new(),
        &[("pacman", &[("pacman.6e", b"ROM")])],
    );
    set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyClassic");
    // The "Games loaded" pop-up would push the dialog down while it shows.
    set_table_bool(&mut cfg, "preferences", "enable_toast_notifications", false);
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write config");

    let managed = env
        .spawn_mameuix_with_xvfb(&xvfb, &[])
        .expect("spawn mameuix");
    let wid = driver
        .wait_for_window("MAMEUIx", Duration::from_secs(8))
        .expect("wait_for_window")
        .expect("wid");
    thread::sleep(Duration::from_millis(700));

    // Open toolbar Properties dialog, verify it renders without panic, and close cleanly
    driver.send_keys(wid, &["Up"]).expect("select pacman");
    thread::sleep(Duration::from_millis(150));
    let before_prop = driver
        .capture_window_rgba(wid)
        .expect("capture before Properties");
    driver
        .click_at(wid, 187, 61)
        .expect("click Properties toolbar button");
    thread::sleep(Duration::from_millis(300));
    let prop_open = driver
        .capture_window_rgba(wid)
        .expect("capture Properties dialog");
    let prop_diff = image_rect_diff_count(&before_prop, &prop_open, 350, 150, 500, 420, 15);
    assert!(
        prop_diff > 300,
        "Properties dialog must render visibly, prop_diff={prop_diff}"
    );
    // Cancel must close it without saving [game_properties.pacman].
    driver
        .click_at(wid, 426, 668)
        .expect("click Cancel in Properties");
    thread::sleep(Duration::from_millis(300));
    let prop_closed = driver
        .capture_window_rgba(wid)
        .expect("capture after Properties Cancel");
    let left = image_rect_diff_count(&before_prop, &prop_closed, 350, 150, 500, 420, 15);
    assert!(left < 200, "Cancel must close Properties, left={left}");

    // Open Options -> Advanced MAME Settings -> Advanced MAME Settings and click Cancel
    driver.click_at(wid, 130, 20).expect("Options");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 190, 102)
        .expect("open Advanced MAME Settings submenu");
    thread::sleep(Duration::from_millis(250));
    driver
        .click_at(wid, 430, 102)
        .expect("click Advanced MAME Settings");
    thread::sleep(Duration::from_millis(400));
    let shot_adv = driver
        .capture_window_rgba(wid)
        .expect("capture Advanced MAME Settings");
    let adv_diff = image_rect_diff_count(&prop_closed, &shot_adv, 350, 150, 500, 420, 15);
    assert!(
        adv_diff > 300,
        "Advanced MAME Settings must open, adv_diff={adv_diff}"
    );
    driver
        .click_at(wid, 1002, 795)
        .expect("click Advanced Cancel");
    thread::sleep(Duration::from_millis(300));
    let adv_closed = driver
        .capture_window_rgba(wid)
        .expect("capture after Advanced Cancel");
    let left = image_rect_diff_count(&prop_closed, &adv_closed, 350, 150, 500, 420, 15);
    assert!(
        left < 200,
        "Cancel must close Advanced MAME Settings, left={left}"
    );
    let res = wait_close_gracefully(&driver, wid, managed);

    assert!(image_is_non_uniform(&shot_adv));
    assert!(!res.stderr.contains("panicked at"));
    assert!(res.status.map(|s| s.success()).unwrap_or(false));
    let saved = env.parse_config_toml().expect("parse config");
    assert!(
        saved
            .get("game_properties")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("pacman"))
            .is_none(),
        "cancelling Properties must not persist game_properties.pacman"
    );
}

#[test]
#[ignore = "E2E suite - enabled in Final Milestone"]
fn t2_f18_05_corrupt_and_empty_dock_state_json_falls_back_gracefully() {
    let Some((xvfb, driver)) = require_xvfb_and_x11() else {
        return;
    };

    for bad_dock in ["", "null", "{\"main_surface\": [broken"] {
        let (env, _mock, mut cfg) = setup_mock_env(MockMameBuilder::new(), &[]);
        set_table_str(&mut cfg, "preferences", "ui_shell", "LegacyDock");
        cfg.insert(
            "dock_state_json".into(),
            toml::Value::String(bad_dock.into()),
        );
        env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
            .expect("write config");

        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn LegacyDock");
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("wid");
        thread::sleep(Duration::from_millis(600));
        let shot = driver.capture_window_rgba(wid).expect("capture LegacyDock");
        let res = wait_close_gracefully(&driver, wid, managed);

        assert!(
            image_is_non_uniform(&shot),
            "blank LegacyDock for {bad_dock:?}"
        );
        assert!(!res.stderr.contains("panicked at"));
        assert!(res.status.map(|s| s.success()).unwrap_or(false));
        let saved = env.parse_config_toml().expect("parse config");
        let dock_json = saved
            .get("dock_state_json")
            .and_then(|v| v.as_str())
            .expect("dock_state_json must be saved");
        let parsed: serde_json::Value =
            serde_json::from_str(dock_json).expect("saved dock_state_json must be valid JSON");
        assert!(
            !parsed.is_null(),
            "recovered dock_state_json must not remain null"
        );
    }
}
