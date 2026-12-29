mod common;

use std::io::{BufRead, BufReader, ErrorKind};
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use image::ImageFormat;
use quick_xml::Reader;
use quick_xml::events::Event;
use zip::CompressionMethod;

use common::{
    FixtureFactory, IsolatedEnv, MockMameBuilder, X11Driver, XvfbGuard, count_defunct_children,
    find_system_mame, git_ls_files, image_is_non_uniform, is_git_checkout, mameuix_bin,
    proc_cpu_ticks, proc_vm_rss_kb, repo_root, write_executable_script,
};

#[test]
fn self_test_repo_root_and_git_ls_files() {
    let root = repo_root();
    assert!(
        root.join("Cargo.toml").is_file(),
        "Cargo.toml missing at repo_root {}",
        root.display()
    );
    let bin = mameuix_bin();
    assert!(
        bin.is_file(),
        "compiled mameuix binary missing at {}",
        bin.display()
    );

    if is_git_checkout() {
        let tracked = git_ls_files("Cargo.toml").expect("git ls-files Cargo.toml");
        assert_eq!(tracked, vec!["Cargo.toml".to_string()]);
    }
}

#[test]
fn self_test_isolated_env_directories_and_toml_roundtrip() {
    let root_path_after_drop = {
        let env = IsolatedEnv::new().expect("IsolatedEnv::new");
        assert!(env.home_dir().join(".mame").is_dir());
        assert!(env.home_dir().join(".local").join("bin").is_dir());
        assert!(env.mameuix_config_dir().is_dir());
        assert!(env.mameuix_cache_dir().is_dir());
        assert!(env.data_home().is_dir());
        assert!(env.mame_bin_dir().is_dir());
        assert!(env.roms_dir().is_dir());
        assert!(env.extra_roms_dir().is_dir());
        assert!(env.software_roms_dir().is_dir());
        assert!(env.bgfx_chains_dir().is_dir());
        assert!(env.hash_dir().is_dir());
        assert!(env.ini_dir().is_dir());

        let mut table = toml::Table::new();
        table.insert("selected_mame_index".into(), toml::Value::Integer(0));
        let mut prefs = toml::Table::new();
        prefs.insert(
            "ui_shell".into(),
            toml::Value::String("RedesignPreview".into()),
        );
        table.insert("preferences".into(), toml::Value::Table(prefs));

        let serialized = toml::to_string_pretty(&table).expect("serialize toml::Table");
        let cfg_path = env
            .write_config_toml(&serialized)
            .expect("write_config_toml");
        assert_eq!(cfg_path, env.config_toml_path());

        let parsed = env.parse_config_toml().expect("parse_config_toml");
        assert_eq!(
            parsed
                .get("preferences")
                .and_then(|v| v.as_table())
                .and_then(|t| t.get("ui_shell"))
                .and_then(|v| v.as_str()),
            Some("RedesignPreview")
        );

        env.root().to_path_buf()
    };

    assert!(
        !root_path_after_drop.exists(),
        "IsolatedEnv TempDir leaked at {}",
        root_path_after_drop.display()
    );
}

#[test]
fn self_test_mock_mame_builder_version_listxml_verifyroms_and_launch_log() {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let handle = MockMameBuilder::new()
        .with_name("mock_mame")
        .with_version("0.289 (custom-mock)")
        .with_verifyroms(
            "romset pacman is good\n1 romsets found, 1 were OK.\n",
            "",
            0,
        )
        .with_launch_behavior(2, "Error: simulated launch stderr\n", 10)
        .build_in(env.mame_bin_dir())
        .expect("build mock mame");

    let run = |args: &[&str]| {
        let mut cmd = Command::new(handle.path());
        env.apply_isolation(&mut cmd);
        cmd.current_dir(env.root())
            .args(args)
            .output()
            .expect("run mock mame")
    };

    let out_ver = run(&["-version"]);
    assert!(out_ver.status.success());
    assert!(String::from_utf8_lossy(&out_ver.stdout).contains("0.289 (custom-mock)"));

    let out_xml = run(&["-listxml"]);
    assert!(out_xml.status.success());
    assert!(String::from_utf8_lossy(&out_xml.stdout).contains("<machine name=\"pacman\""));

    let out_verify = run(&["-rompath", "/tmp/roms", "-verifyroms", "pacman"]);
    assert!(out_verify.status.success());
    assert!(String::from_utf8_lossy(&out_verify.stdout).contains("romset pacman is good"));

    let out_launch = run(&["pacman", "-window", "-rompath", "dir with space"]);
    assert_eq!(out_launch.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out_launch.stderr).contains("simulated launch stderr"));

    let flat = handle.read_invocations().expect("read_invocations");
    assert_eq!(flat.len(), 4);

    let structured = handle
        .read_structured_invocations()
        .expect("read_structured_invocations");
    assert_eq!(structured.len(), 4);
    assert_eq!(structured[0].args, vec!["-version"]);
    assert_eq!(structured[1].args, vec!["-listxml"]);
    assert_eq!(
        structured[2].args,
        vec!["-rompath", "/tmp/roms", "-verifyroms", "pacman"]
    );
    assert_eq!(
        structured[3].args,
        vec!["pacman", "-window", "-rompath", "dir with space"]
    );
    assert_eq!(structured[3].cwd, env.root().display().to_string());
}

#[test]
fn self_test_mock_mame_concurrent_invocations_and_quoted_paths() {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let tricky_dir = env.mame_bin_dir().join(r#"dir"quote's"#);
    let handle = MockMameBuilder::new()
        .with_name("mock_conc")
        .build_in(&tricky_dir)
        .expect("build mock mame in quoted path");

    let bin_path = handle.path().to_path_buf();
    let work_dir = env.root().to_path_buf();
    let mut joins = Vec::new();
    for t in 0..8 {
        let bin = bin_path.clone();
        let cwd = work_dir.clone();
        joins.push(std::thread::spawn(move || {
            for c in 0..5 {
                let tag = format!("t{t}_c{c}");
                let out = Command::new(&bin)
                    .current_dir(&cwd)
                    .args(["-verifyroms", &tag, "a \"b\" c"])
                    .output()
                    .expect("run concurrent mock mame");
                assert!(
                    out.status.success(),
                    "mock mame failed in tricky dir: {out:?}"
                );
            }
        }));
    }
    for j in joins {
        j.join().expect("thread join");
    }

    let structured = handle
        .read_structured_invocations()
        .expect("read_structured_invocations");
    assert_eq!(
        structured.len(),
        40,
        "expected all 8x5=40 concurrent invocations, got {}",
        structured.len()
    );
    for inv in &structured {
        assert_eq!(inv.args.len(), 3, "malformed invocation args: {inv:?}");
        assert_eq!(inv.args[0], "-verifyroms");
        assert_eq!(inv.args[2], "a \"b\" c");
    }
}

#[test]
fn self_test_fixture_factory_png_ico_and_zip_roundtrip() {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let png = FixtureFactory::minimal_png_bytes([10, 220, 30, 255]);
    let ico = FixtureFactory::minimal_ico_bytes([240, 180, 20, 255]);

    let decoded_png = image::load_from_memory(&png).expect("decode generated PNG");
    assert_eq!(decoded_png.width(), 1);
    assert_eq!(decoded_png.height(), 1);

    let decoded_ico =
        image::load_from_memory_with_format(&ico, ImageFormat::Ico).expect("decode generated ICO");
    assert_eq!(decoded_ico.width(), 1);
    assert_eq!(decoded_ico.height(), 1);

    let icons_zip = env.icons_dir().join("icons.zip");
    FixtureFactory::write_zip(
        &icons_zip,
        &[("pacman.ico", &ico)],
        CompressionMethod::Deflated,
    )
    .expect("write icons.zip");
    let icon_entries = FixtureFactory::read_zip_entries(&icons_zip).expect("read icons.zip");
    assert!(icon_entries.contains("pacman.ico"));

    let snap_zip = env.snap_dir().join("snap.zip");
    FixtureFactory::write_zip(
        &snap_zip,
        &[("pacman.png", &png)],
        CompressionMethod::Stored,
    )
    .expect("write snap.zip");
    let snap_entries = FixtureFactory::read_zip_entries(&snap_zip).expect("read snap.zip");
    assert!(snap_entries.contains("pacman.png"));

    let rom_zip =
        FixtureFactory::write_dummy_rom_zip(env.roms_dir(), "pacman", &[("pacman.6e", b"ROMDATA")])
            .expect("write pacman.zip");
    let rom_entries = FixtureFactory::read_zip_entries(&rom_zip).expect("read pacman.zip");
    assert!(rom_entries.contains("pacman.6e"));
}

#[test]
fn self_test_fixture_factory_xml_entities_and_synthetic_dats() {
    let listxml_cpu_names = FixtureFactory::parse_xml_text_with_entities(
        FixtureFactory::sample_listxml(),
        "description",
    )
    .expect("parse sample_listxml descriptions");
    assert!(listxml_cpu_names.iter().any(|d| d == "Pac-Man (Midway)"));

    let history_texts =
        FixtureFactory::parse_xml_text_with_entities(FixtureFactory::sample_history_xml(), "text")
            .expect("parse sample_history_xml with GeneralRef");
    assert_eq!(history_texts.len(), 1);
    assert!(
        history_texts[0].contains("Namco & Midway's <classic> \"Pac-Man\" '80's"),
        "decoded history text was: {}",
        history_texts[0]
    );
    assert!(history_texts[0].contains("-CONTRIBUTE-"));

    let sw_descriptions = FixtureFactory::parse_xml_text_with_entities(
        FixtureFactory::sample_software_list_xml(),
        "description",
    )
    .expect("parse sample_software_list_xml");
    assert!(sw_descriptions.iter().any(|d| d == "Combat & Tank-Plus"));

    let bgfx_raw = FixtureFactory::sample_bgfx_chain_json("crt-test");
    let bgfx_val: serde_json::Value =
        serde_json::from_str(&bgfx_raw).expect("parse sample_bgfx_chain_json");
    assert_eq!(
        bgfx_val.get("name").and_then(|v| v.as_str()),
        Some("crt-test")
    );
}

#[test]
fn self_test_mameuix_no_display_exits_cleanly_without_writing_config() {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let output = env
        .mameuix_command_no_display()
        .output()
        .expect("run mameuix without display");

    assert!(
        !output.status.success(),
        "expected non-zero exit without DISPLAY/WAYLAND_DISPLAY, got {:?}",
        output.status
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("DISPLAY")
            || combined.contains("WAYLAND_DISPLAY")
            || combined.contains("display")
            || combined.contains("Failed to run app"),
        "expected display failure message, got: {combined}"
    );
    assert!(
        !env.config_toml_path().exists(),
        "config.toml must not be written when display initialization fails"
    );
}

#[test]
fn self_test_xvfb_guard_and_isolated_mameuix_startup() {
    let Some(xvfb) = XvfbGuard::try_start().expect("XvfbGuard::try_start") else {
        eprintln!("SKIP: /usr/bin/Xvfb not installed in environment");
        return;
    };

    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let mock = MockMameBuilder::new()
        .build_in(env.mame_bin_dir())
        .expect("build mock mame");
    let cfg = FixtureFactory::base_config_table(&env, mock.path());
    env.write_config_toml(&FixtureFactory::toml_table_to_string(&cfg))
        .expect("write isolated config.toml");

    if X11Driver::is_available() {
        let managed = env
            .spawn_mameuix_with_xvfb(&xvfb, &[])
            .expect("spawn mameuix under Xvfb");
        let pid = managed.pid();
        let driver = X11Driver::new(&xvfb);
        let wid = driver
            .wait_for_window("MAMEUIx", Duration::from_secs(8))
            .expect("wait_for_window")
            .expect("MAMEUIx window must map under Xvfb");

        let geom = driver.get_geometry(wid).expect("get_geometry");
        assert!(
            geom.width >= 400 && geom.height >= 300,
            "unexpected geometry: {geom:?}"
        );

        let _ticks = proc_cpu_ticks(pid).expect("proc_cpu_ticks");
        let rss = proc_vm_rss_kb(pid).expect("proc_vm_rss_kb");
        assert!(rss > 0, "expected non-zero VmRSS");
        let _defunct = count_defunct_children(pid).expect("count_defunct_children");

        if std::path::Path::new("/usr/bin/import").exists() {
            let shot = driver
                .capture_window_rgba(wid)
                .expect("capture_window_rgba");
            assert!(shot.width() > 0 && shot.height() > 0);
            assert!(
                image_is_non_uniform(&shot),
                "captured MAMEUIx window must not be a uniform solid color"
            );
        }

        driver.send_wm_delete(wid).expect("send_wm_delete");
        let res = managed
            .wait_or_terminate(Duration::from_secs(4))
            .expect("wait_or_terminate");
        assert!(
            res.exited_early,
            "expected MAMEUIx to close gracefully on WM_DELETE_WINDOW (stderr: {})",
            res.stderr
        );
    } else {
        let res = env
            .run_mameuix_brief(&xvfb, &[], Duration::from_millis(1200))
            .expect("run_mameuix_brief");
        assert!(
            !res.exited_early,
            "mameuix exited unexpectedly early ({:?}): {}",
            res.status, res.stderr
        );
    }
}

#[test]
fn self_test_system_mame_0289_version_verifyroms_and_listxml_probe() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME binary not found");
        return;
    };
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");

    let ver_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-version")
        .output()
        .expect("run system mame -version");
    assert!(ver_out.status.success());
    let ver_str = String::from_utf8_lossy(&ver_out.stdout);
    assert!(
        ver_str.contains("0.289") || !ver_str.trim().is_empty(),
        "unexpected -version output: {ver_str}"
    );

    let verify_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .arg("-rompath")
        .arg(env.roms_dir())
        .args(["-verifyroms", "pacman"])
        .output()
        .expect("run system mame -verifyroms pacman");
    assert!(!verify_out.status.success());
    let verify_combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&verify_out.stdout),
        String::from_utf8_lossy(&verify_out.stderr)
    )
    .to_lowercase();
    assert!(
        verify_combined.contains("not found"),
        "expected lowercase 'not found' in verify output: {verify_combined}"
    );

    let validate_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .args(["-validate", "pacman"])
        .output()
        .expect("run system mame -validate pacman");
    assert!(
        validate_out.status.success(),
        "mame -validate pacman failed: {}",
        String::from_utf8_lossy(&validate_out.stderr)
    );

    let xml_out = Command::new(&mame.bin)
        .env("HOME", env.home_dir())
        .args(["-listxml", "pacman"])
        .output()
        .expect("run system mame -listxml pacman");
    assert!(xml_out.status.success());
    let xml_str = String::from_utf8_lossy(&xml_out.stdout);
    assert!(xml_str.contains("<machine name=\"pacman\""));
}

#[test]
fn self_test_system_mame_share_bgfx_and_hash_assets() {
    let Some(mame) = find_system_mame() else {
        eprintln!("SKIP: system MAME not found");
        return;
    };

    if !mame.bgfx_chains_dir.is_dir() || !mame.hash_dir.is_dir() {
        eprintln!(
            "SKIP: system MAME share directories missing ({} / {})",
            mame.bgfx_chains_dir.display(),
            mame.hash_dir.display()
        );
        return;
    }

    for rel in ["crt-geom.json", "xbr/xbr-lv2.json"] {
        let path = mame.bgfx_chains_dir.join(rel);
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed reading {}: {e}", path.display()));
        let stripped = FixtureFactory::strip_json_comments(&raw);
        let val: serde_json::Value = serde_json::from_str(&stripped)
            .unwrap_or_else(|e| panic!("failed parsing {} as JSONC: {e}", path.display()));
        assert!(
            val.get("name").and_then(|v| v.as_str()).is_some(),
            "BGFX chain {} missing string 'name' key",
            path.display()
        );
    }

    let a2600_path = mame.hash_dir.join("a2600.xml");
    let a2600_xml =
        std::fs::read_to_string(&a2600_path).expect("read /usr/share/mame/hash/a2600.xml");
    let mut reader = Reader::from_str(&a2600_xml);
    let mut saw_softwarelist = false;
    let mut saw_combat = false;
    loop {
        match reader.read_event().expect("read a2600.xml event") {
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
                    saw_softwarelist = true;
                } else if tag == "software"
                    && let Ok(Some(attr)) = e.try_get_attribute("name")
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
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert!(
        saw_softwarelist,
        "a2600.xml missing <softwarelist name=\"a2600\">"
    );
    assert!(saw_combat, "a2600.xml missing <software name=\"combat\">");
}

#[test]
fn self_test_mock_mame_stale_lock_recovery_and_verify_showconfig_sleep() {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let handle = MockMameBuilder::new()
        .with_name("mock_lock")
        .with_verifyroms("romset pacman is good\n", "", 0)
        .with_verifyroms_sleep_ms(120)
        .with_showconfig_sleep_ms(120)
        .build_in(env.mame_bin_dir())
        .expect("build mock mame");

    // Simulate a stale .lock directory left behind before invocation
    let lock_path = env.mame_bin_dir().join("mock_lock.invocations.log.lock");
    std::fs::create_dir_all(&lock_path).expect("create stale lock dir");

    let t_ver = Instant::now();
    let out_ver = Command::new(handle.path())
        .current_dir(env.root())
        .arg("-version")
        .output()
        .expect("run mock_lock -version with stale lock");
    assert!(out_ver.status.success(), "mock_lock -version failed");
    assert!(
        t_ver.elapsed() < Duration::from_secs(3),
        "mock_lock hung on stale lock: {:?}",
        t_ver.elapsed()
    );

    // Rebuild in same dir should clean pre-existing .lock dir/file
    std::fs::create_dir_all(&lock_path).expect("recreate stale lock dir");
    let handle = MockMameBuilder::new()
        .with_name("mock_lock")
        .with_verifyroms("romset pacman is good\n", "", 0)
        .with_verifyroms_sleep_ms(120)
        .with_showconfig_sleep_ms(120)
        .build_in(env.mame_bin_dir())
        .expect("rebuild mock mame");
    assert!(
        !lock_path.exists(),
        "build_in should remove pre-existing lock path"
    );

    let t_verify = Instant::now();
    let out_verify = Command::new(handle.path())
        .current_dir(env.root())
        .args(["-verifyroms", "pacman"])
        .output()
        .expect("run mock_lock -verifyroms");
    assert!(out_verify.status.success());
    assert!(
        t_verify.elapsed() >= Duration::from_millis(100),
        "expected -verifyroms to sleep >=100ms, got {:?}",
        t_verify.elapsed()
    );

    let t_showcfg = Instant::now();
    let out_showcfg = Command::new(handle.path())
        .current_dir(env.root())
        .arg("-showconfig")
        .output()
        .expect("run mock_lock -showconfig");
    assert!(out_showcfg.status.success());
    assert!(
        t_showcfg.elapsed() >= Duration::from_millis(100),
        "expected -showconfig to sleep >=100ms, got {:?}",
        t_showcfg.elapsed()
    );
}

#[test]
fn self_test_x11_type_text_all_chars_including_angle_brackets() {
    let Some(xvfb) = XvfbGuard::try_start().expect("XvfbGuard::try_start") else {
        eprintln!("SKIP: /usr/bin/Xvfb not installed");
        return;
    };
    if !X11Driver::is_available() {
        eprintln!("SKIP: python3-xlib not installed");
        return;
    }

    let listener = r#"
import sys, time
from Xlib import display, X, XK

d = display.Display()
root = d.screen().root
win = root.create_window(10, 10, 200, 100, 0, X.CopyFromParent, X.InputOutput,
                         X.CopyFromParent,
                         event_mask=X.KeyPressMask | X.StructureNotifyMask,
                         background_pixel=d.screen().white_pixel)
win.map()
d.sync()
while True:
    ev = d.next_event()
    if ev.type == X.MapNotify:
        break
print(f"WID:{win.id}", flush=True)

decoded = []
deadline = time.monotonic() + 10.0
while time.monotonic() < deadline:
    if d.pending_events() == 0:
        time.sleep(0.01)
        continue
    ev = d.next_event()
    if ev.type != X.KeyPress:
        continue
    idx = 1 if (ev.state & X.ShiftMask) else 0
    ks = d.keycode_to_keysym(ev.detail, idx)
    if ks == 0 and idx == 1:
        ks = d.keycode_to_keysym(ev.detail, 0)
    if ks == XK.XK_Return:
        break
    if ks in (XK.XK_Shift_L, XK.XK_Shift_R, XK.XK_Control_L, XK.XK_Control_R):
        continue
    s = XK.keysym_to_string(ks)
    if s:
        decoded.append(s)

print("DECODED:" + "".join(decoded), flush=True)
win.destroy()
d.sync()
d.close()
"#;

    let mut child = Command::new("/usr/bin/python3")
        .env("DISPLAY", xvfb.display())
        .args(["-c", listener])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn X11 key listener");

    let stdout = child.stdout.take().expect("listener stdout");
    let mut reader = BufReader::new(stdout);
    let mut wid_line = String::new();
    reader.read_line(&mut wid_line).expect("read WID line");
    let wid: u64 = wid_line
        .trim()
        .strip_prefix("WID:")
        .expect("expected WID:<id> prefix")
        .parse()
        .expect("parse WID");

    let driver = X11Driver::new(&xvfb);
    let payload = "azAZ09 -_.,*[]()/:;\"'&<>!@#$%^+=\\|?~`{}";
    driver.type_text(wid, payload).expect("type_text payload");
    driver
        .send_keys(wid, &["Return"])
        .expect("send Return sentinel");

    let mut decoded_line = String::new();
    reader
        .read_line(&mut decoded_line)
        .expect("read DECODED line");
    let status = child.wait().expect("wait X11 listener");
    assert!(status.success(), "X11 listener exited with {status}");

    let decoded = decoded_line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("DECODED:")
        .unwrap_or_else(|| panic!("unexpected listener output: {decoded_line:?}"));
    assert_eq!(
        decoded, payload,
        "type_text roundtrip mismatch (expected {payload:?}, got {decoded:?})"
    );
}

#[test]
fn self_test_write_executable_script_concurrent_stress_zero_etxtbsy() {
    let env = IsolatedEnv::new().expect("IsolatedEnv::new");
    let shared_script = env.mame_bin_dir().join("shared_stress.sh");
    write_executable_script(&shared_script, "#!/bin/sh\necho shared\n")
        .expect("seed shared_stress.sh");

    let shared_mock_dir = env.root().join("shared_mock_dir");
    let shared_mock = MockMameBuilder::new()
        .with_name("shared_mock")
        .with_version("0.289 (shared-stress)")
        .build_in(&shared_mock_dir)
        .expect("seed shared_mock");
    let shared_mock_path = shared_mock.path().to_path_buf();

    let threads = 16usize;
    let iters = 15usize;
    let barrier = Arc::new(Barrier::new(threads));
    let mut joins = Vec::with_capacity(threads);

    let assert_no_etxtbsy = |ctx: &str, res: std::io::Result<std::process::Output>| match res {
        Ok(out) => out,
        Err(err) => {
            let is_etxtbsy =
                err.kind() == ErrorKind::ExecutableFileBusy || err.raw_os_error() == Some(26);
            panic!(
                "{ctx}: spawn/exec failed (etxtbsy={is_etxtbsy}, kind={:?}, raw={:?}): {err}",
                err.kind(),
                err.raw_os_error()
            );
        }
    };

    for t in 0..threads {
        let barrier = Arc::clone(&barrier);
        let bin_dir = env.mame_bin_dir().to_path_buf();
        let work_dir = env.root().to_path_buf();
        let shared_script = shared_script.clone();
        let shared_mock_dir = shared_mock_dir.clone();
        let shared_mock_path = shared_mock_path.clone();

        joins.push(std::thread::spawn(move || {
            barrier.wait();
            for i in 0..iters {
                // 1. Unique script path written and immediately executed under concurrent forks.
                let unique_script = bin_dir.join(format!("unique_stress_{t}_{i}.sh"));
                let expected_tag = format!("u_{t}_{i}");
                write_executable_script(
                    &unique_script,
                    &format!("#!/bin/sh\necho {expected_tag}\n"),
                )
                .expect("write unique stress script");
                let out_unique = assert_no_etxtbsy(
                    "unique script exec",
                    Command::new(&unique_script).current_dir(&work_dir).output(),
                );
                assert!(
                    out_unique.status.success(),
                    "unique script failed: {out_unique:?}"
                );
                assert_eq!(
                    String::from_utf8_lossy(&out_unique.stdout).trim(),
                    expected_tag
                );

                // 2. Shared script path overwritten atomically while sibling threads exec it.
                write_executable_script(&shared_script, "#!/bin/sh\necho shared\n")
                    .expect("overwrite shared stress script");
                let out_shared = assert_no_etxtbsy(
                    "shared script exec",
                    Command::new(&shared_script).current_dir(&work_dir).output(),
                );
                assert!(
                    out_shared.status.success(),
                    "shared script failed: {out_shared:?}"
                );
                assert_eq!(String::from_utf8_lossy(&out_shared.stdout).trim(), "shared");

                // 3. MockMameBuilder::build_in on unique & shared paths while siblings fork/exec.
                if i % 3 == 0 {
                    let unique_ver = format!("0.289 (stress-{t}-{i})");
                    let handle = MockMameBuilder::new()
                        .with_name(&format!("mock_stress_{t}_{i}"))
                        .with_version(&unique_ver)
                        .build_in(&bin_dir)
                        .expect("build unique mock");
                    let out_mock = assert_no_etxtbsy(
                        "unique mock exec",
                        Command::new(handle.path())
                            .current_dir(&work_dir)
                            .arg("-version")
                            .output(),
                    );
                    assert!(
                        out_mock.status.success(),
                        "unique mock failed: {out_mock:?}"
                    );
                    assert!(
                        String::from_utf8_lossy(&out_mock.stdout).contains(&unique_ver),
                        "unexpected unique mock stdout: {}",
                        String::from_utf8_lossy(&out_mock.stdout)
                    );

                    MockMameBuilder::new()
                        .with_name("shared_mock")
                        .with_version("0.289 (shared-stress)")
                        .build_in(&shared_mock_dir)
                        .expect("rebuild shared mock");
                    let out_shared_mock = assert_no_etxtbsy(
                        "shared mock exec",
                        Command::new(&shared_mock_path)
                            .current_dir(&work_dir)
                            .arg("-version")
                            .output(),
                    );
                    assert!(
                        out_shared_mock.status.success(),
                        "shared mock failed: {out_shared_mock:?}"
                    );
                }
            }
        }));
    }

    for j in joins {
        j.join().expect("stress worker thread panicked");
    }
}
