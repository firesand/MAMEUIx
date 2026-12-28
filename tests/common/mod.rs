#![allow(dead_code)]

use std::collections::HashSet;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgba, RgbaImage};
use quick_xml::Reader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use tempfile::TempDir;
use zip::CompressionMethod;
use zip::ZipArchive;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

static NEXT_DISPLAY_OFFSET: AtomicU32 = AtomicU32::new(0);
static NEXT_SCRIPT_SEQ: AtomicU64 = AtomicU64::new(0);

/// Returns the repository root (`CARGO_MANIFEST_DIR`).
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Returns the compiled `mameuix` binary path produced by Cargo.
pub fn mameuix_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mameuix"))
}

/// Whether the source is a Git checkout. An archive of it, as distributions
/// build, is not. In a linked worktree `.git` is a file.
pub fn is_git_checkout() -> bool {
    repo_root().join(".git").exists()
}

/// Runs `git ls-files -- <pathspec>` in `repo_root()` and returns non-empty lines.
pub fn git_ls_files(pathspec: &str) -> io::Result<Vec<String>> {
    let output = Command::new("git")
        .current_dir(repo_root())
        .args(["ls-files", "--", pathspec])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git ls-files failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect())
}

/// System-installed MAME binary and shared asset directories, when present.
#[derive(Debug, Clone)]
pub struct SystemMame {
    pub bin: PathBuf,
    pub share_dir: PathBuf,
    pub bgfx_chains_dir: PathBuf,
    pub hash_dir: PathBuf,
}

/// Auto-detects a local MAME installation and its `/usr/share/mame` assets.
pub fn find_system_mame() -> Option<SystemMame> {
    let mut bin_candidates = vec![
        PathBuf::from("/usr/bin/mame"),
        PathBuf::from("/usr/games/mame"),
        PathBuf::from("/usr/local/bin/mame"),
        PathBuf::from("/usr/local/games/mame"),
    ];
    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            bin_candidates.push(dir.join("mame"));
        }
    }

    let bin = bin_candidates
        .into_iter()
        .find(|p| p.is_file() && is_executable(p))?;

    let share_candidates = [
        PathBuf::from("/usr/share/mame"),
        PathBuf::from("/usr/share/games/mame"),
        PathBuf::from("/usr/local/share/mame"),
    ];
    let share_dir = share_candidates
        .into_iter()
        .find(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from("/usr/share/mame"));

    let bgfx_chains_dir = share_dir.join("bgfx").join("chains");
    let hash_dir = share_dir.join("hash");

    Some(SystemMame {
        bin,
        share_dir,
        bgfx_chains_dir,
        hash_dir,
    })
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Result returned by [`IsolatedEnv::run_mameuix_brief`].
#[derive(Debug)]
pub struct BriefRunResult {
    pub exited_early: bool,
    pub status: Option<ExitStatus>,
    pub stdout: String,
    pub stderr: String,
}

/// RAII wrapper for a live `mameuix` child process spawned under Xvfb.
pub struct ManagedMameuix {
    child: Child,
}

impl ManagedMameuix {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    /// Waits up to `timeout` for the process to exit on its own (e.g., after `WM_DELETE_WINDOW`).
    /// Falls back to `SIGTERM`, then `SIGKILL` if still alive, and returns collected output.
    pub fn wait_or_terminate(mut self, timeout: Duration) -> io::Result<BriefRunResult> {
        let start = Instant::now();
        let mut exited_early = false;
        let mut status = None;

        while start.elapsed() < timeout {
            if let Some(st) = self.child.try_wait()? {
                exited_early = true;
                status = Some(st);
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }

        if status.is_none() {
            send_sigterm(self.child.id());
            let term_start = Instant::now();
            while term_start.elapsed() < Duration::from_millis(750) {
                if let Some(st) = self.child.try_wait()? {
                    status = Some(st);
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
        }

        if status.is_none() {
            let _ = self.child.kill();
            status = Some(self.child.wait()?);
        }

        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(mut out) = self.child.stdout.take() {
            let _ = out.read_to_string(&mut stdout);
        }
        if let Some(mut err) = self.child.stderr.take() {
            let _ = err.read_to_string(&mut stderr);
        }

        Ok(BriefRunResult {
            exited_early,
            status,
            stdout,
            stderr,
        })
    }
}

impl Drop for ManagedMameuix {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            send_sigterm(self.child.id());
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(300) {
                if let Ok(Some(_)) = self.child.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn send_sigterm(pid: u32) {
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Fully isolated temporary filesystem & XDG environment for a single opaque-box test.
pub struct IsolatedEnv {
    _root: TempDir,
    root_path: PathBuf,
    home_dir: PathBuf,
    config_home: PathBuf,
    cache_home: PathBuf,
    data_home: PathBuf,
    mame_bin_dir: PathBuf,
    roms_dir: PathBuf,
    extra_roms_dir: PathBuf,
    software_roms_dir: PathBuf,
    assets_dir: PathBuf,
}

impl IsolatedEnv {
    pub fn new() -> io::Result<Self> {
        let root = TempDir::new()?;
        let root_path = root.path().to_path_buf();
        let home_dir = root_path.join("home");
        let config_home = root_path.join("config");
        let cache_home = root_path.join("cache");
        let data_home = root_path.join("data");
        let mame_bin_dir = root_path.join("mame_bin");
        let roms_dir = root_path.join("roms");
        let extra_roms_dir = root_path.join("extra_roms");
        let software_roms_dir = root_path.join("software_roms");
        let assets_dir = root_path.join("assets");

        let dirs_to_create = [
            home_dir.join(".mame"),
            home_dir.join(".local").join("bin"),
            config_home.join("mameuix"),
            cache_home.join("mameuix"),
            data_home.clone(),
            mame_bin_dir.clone(),
            roms_dir.clone(),
            extra_roms_dir.clone(),
            software_roms_dir.clone(),
            assets_dir.join("snap"),
            assets_dir.join("titles"),
            assets_dir.join("flyers"),
            assets_dir.join("cabinets"),
            assets_dir.join("marquees"),
            assets_dir.join("pcbs"),
            assets_dir.join("icons"),
            assets_dir.join("artwork"),
            assets_dir.join("hash"),
            assets_dir.join("ini"),
            assets_dir.join("bgfx").join("chains"),
            assets_dir.join("dats"),
        ];

        for dir in dirs_to_create {
            fs::create_dir_all(dir)?;
        }

        Ok(Self {
            _root: root,
            root_path,
            home_dir,
            config_home,
            cache_home,
            data_home,
            mame_bin_dir,
            roms_dir,
            extra_roms_dir,
            software_roms_dir,
            assets_dir,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root_path
    }

    pub fn home_dir(&self) -> &Path {
        &self.home_dir
    }

    pub fn config_home(&self) -> &Path {
        &self.config_home
    }

    pub fn cache_home(&self) -> &Path {
        &self.cache_home
    }

    pub fn data_home(&self) -> &Path {
        &self.data_home
    }

    pub fn mame_bin_dir(&self) -> &Path {
        &self.mame_bin_dir
    }

    pub fn roms_dir(&self) -> &Path {
        &self.roms_dir
    }

    pub fn extra_roms_dir(&self) -> &Path {
        &self.extra_roms_dir
    }

    pub fn software_roms_dir(&self) -> &Path {
        &self.software_roms_dir
    }

    pub fn assets_dir(&self) -> &Path {
        &self.assets_dir
    }

    pub fn snap_dir(&self) -> PathBuf {
        self.assets_dir.join("snap")
    }

    pub fn titles_dir(&self) -> PathBuf {
        self.assets_dir.join("titles")
    }

    pub fn flyers_dir(&self) -> PathBuf {
        self.assets_dir.join("flyers")
    }

    pub fn cabinets_dir(&self) -> PathBuf {
        self.assets_dir.join("cabinets")
    }

    pub fn marquees_dir(&self) -> PathBuf {
        self.assets_dir.join("marquees")
    }

    pub fn pcbs_dir(&self) -> PathBuf {
        self.assets_dir.join("pcbs")
    }

    pub fn icons_dir(&self) -> PathBuf {
        self.assets_dir.join("icons")
    }

    pub fn artwork_dir(&self) -> PathBuf {
        self.assets_dir.join("artwork")
    }

    pub fn hash_dir(&self) -> PathBuf {
        self.assets_dir.join("hash")
    }

    pub fn ini_dir(&self) -> PathBuf {
        self.assets_dir.join("ini")
    }

    pub fn bgfx_dir(&self) -> PathBuf {
        self.assets_dir.join("bgfx")
    }

    pub fn bgfx_chains_dir(&self) -> PathBuf {
        self.assets_dir.join("bgfx").join("chains")
    }

    pub fn dats_dir(&self) -> PathBuf {
        self.assets_dir.join("dats")
    }

    pub fn mameuix_config_dir(&self) -> PathBuf {
        self.config_home.join("mameuix")
    }

    pub fn config_toml_path(&self) -> PathBuf {
        self.mameuix_config_dir().join("config.toml")
    }

    pub fn mameuix_cache_dir(&self) -> PathBuf {
        self.cache_home.join("mameuix")
    }

    pub fn write_config_toml(&self, content: &str) -> io::Result<PathBuf> {
        let path = self.config_toml_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content)?;
        Ok(path)
    }

    pub fn read_config_toml(&self) -> io::Result<String> {
        fs::read_to_string(self.config_toml_path())
    }

    pub fn parse_config_toml(&self) -> Result<toml::Table, Box<dyn std::error::Error>> {
        let content = self.read_config_toml()?;
        let table = toml::from_str::<toml::Table>(&content)?;
        Ok(table)
    }

    /// Applies isolated `HOME`, XDG directories, and sanitized `PATH` to a child command.
    pub fn apply_isolation(&self, cmd: &mut Command) {
        let local_bin = self.home_dir.join(".local").join("bin");
        let isolated_path = format!(
            "{}:{}:/usr/bin:/bin",
            self.mame_bin_dir.display(),
            local_bin.display()
        );
        cmd.env("HOME", &self.home_dir)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_CACHE_HOME", &self.cache_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .env("PATH", isolated_path);
    }

    /// Builds a `mameuix` command with all display server environment variables stripped.
    pub fn mameuix_command_no_display(&self) -> Command {
        let mut cmd = Command::new(mameuix_bin());
        self.apply_isolation(&mut cmd);
        cmd.env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("XDG_SESSION_TYPE");
        cmd
    }

    /// Builds a `mameuix` command bound to the provided `XvfbGuard` using software OpenGL.
    pub fn mameuix_command_with_xvfb(&self, xvfb: &XvfbGuard) -> Command {
        let mut cmd = Command::new(mameuix_bin());
        self.apply_isolation(&mut cmd);
        cmd.env("DISPLAY", xvfb.display())
            .env("XDG_SESSION_TYPE", "x11")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .env("WINIT_UNIX_BACKEND", "x11")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET");
        cmd
    }

    /// Spawns `mameuix` under Xvfb and returns an RAII guard for interactive X11 driving.
    pub fn spawn_mameuix_with_xvfb(
        &self,
        xvfb: &XvfbGuard,
        args: &[&str],
    ) -> io::Result<ManagedMameuix> {
        let mut cmd = self.mameuix_command_with_xvfb(xvfb);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = cmd.spawn()?;
        Ok(ManagedMameuix { child })
    }

    /// Runs `mameuix` under Xvfb for at most `duration`, then terminates it cleanly.
    pub fn run_mameuix_brief(
        &self,
        xvfb: &XvfbGuard,
        args: &[&str],
        duration: Duration,
    ) -> io::Result<BriefRunResult> {
        let mut managed = self.spawn_mameuix_with_xvfb(xvfb, args)?;
        let start = Instant::now();
        let mut exited_early = false;
        let mut status = None;

        while start.elapsed() < duration {
            if let Some(st) = managed.child.try_wait()? {
                exited_early = true;
                status = Some(st);
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }

        if status.is_none() {
            send_sigterm(managed.child.id());
            let term_start = Instant::now();
            while term_start.elapsed() < Duration::from_millis(500) {
                if let Some(st) = managed.child.try_wait()? {
                    status = Some(st);
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }

        if status.is_none() {
            let _ = managed.child.kill();
            status = Some(managed.child.wait()?);
        }

        let mut stdout = String::new();
        let mut stderr = String::new();
        if let Some(mut out) = managed.child.stdout.take() {
            let _ = out.read_to_string(&mut stdout);
        }
        if let Some(mut err) = managed.child.stderr.take() {
            let _ = err.read_to_string(&mut stderr);
        }

        Ok(BriefRunResult {
            exited_early,
            status,
            stdout,
            stderr,
        })
    }
}

/// RAII Xvfb server guard with PID-unique + atomic display allocation and `SIGTERM` cleanup.
pub struct XvfbGuard {
    child: Child,
    display: String,
    display_num: u32,
}

impl XvfbGuard {
    /// Starts an isolated `Xvfb` instance, or returns `Ok(None)` if `/usr/bin/Xvfb` is absent.
    pub fn try_start() -> io::Result<Option<Self>> {
        let xvfb_bin = Path::new("/usr/bin/Xvfb");
        if !xvfb_bin.exists() {
            return Ok(None);
        }

        let pid_base = 100 + (std::process::id() % 40) * 10;
        let mut last_err = io::Error::other("failed to start Xvfb");

        for _attempt in 0..8 {
            let offset = NEXT_DISPLAY_OFFSET.fetch_add(1, Ordering::Relaxed);
            let display_num = 100 + ((pid_base - 100 + offset) % 850);
            let lock_path = PathBuf::from(format!("/tmp/.X{display_num}-lock"));
            let socket_path = PathBuf::from(format!("/tmp/.X11-unix/X{display_num}"));

            if lock_path.exists() || socket_path.exists() {
                continue;
            }

            let display = format!(":{display_num}");
            let mut child = Command::new(xvfb_bin)
                .args([&display, "-screen", "0", "1280x800x24", "-nolisten", "tcp"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()?;

            // Another test process may pick the same number at the same moment;
            // the lock file names the server that really owns the display.
            let server = child.id().to_string();
            let owns_display =
                || fs::read_to_string(&lock_path).is_ok_and(|pid| pid.trim() == server);

            let start = Instant::now();
            let mut ready = false;
            while start.elapsed() < Duration::from_secs(5) {
                if let Some(status) = child.try_wait()? {
                    let mut err_buf = String::new();
                    if let Some(mut err) = child.stderr.take() {
                        let _ = err.read_to_string(&mut err_buf);
                    }
                    last_err = io::Error::other(format!(
                        "Xvfb {display} exited early ({status}): {err_buf}"
                    ));
                    ready = false;
                    break;
                }
                if owns_display()
                    && socket_path.exists()
                    && UnixStream::connect(&socket_path).is_ok()
                {
                    ready = true;
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }

            if ready {
                return Ok(Some(Self {
                    child,
                    display,
                    display_num,
                }));
            }

            let owned = owns_display();
            let _ = child.kill();
            let _ = child.wait();
            if owned {
                let _ = fs::remove_file(&lock_path);
                let _ = fs::remove_file(&socket_path);
            }
        }

        Err(last_err)
    }

    pub fn display(&self) -> &str {
        &self.display
    }

    pub fn display_num(&self) -> u32 {
        self.display_num
    }
}

impl Drop for XvfbGuard {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            send_sigterm(self.child.id());
            let start = Instant::now();
            let mut exited = false;
            while start.elapsed() < Duration::from_millis(500) {
                if let Ok(Some(_)) = self.child.try_wait() {
                    exited = true;
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if !exited {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
        let _ = fs::remove_file(format!("/tmp/.X{}-lock", self.display_num));
        let _ = fs::remove_file(format!("/tmp/.X11-unix/X{}", self.display_num));
    }
}

/// X11 driver wrapping `python3` `Xlib` + `Xlib.ext.xtest` and `/usr/bin/import`.
pub struct X11Driver {
    display: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl X11Driver {
    pub fn new(xvfb: &XvfbGuard) -> Self {
        Self {
            display: xvfb.display().to_string(),
        }
    }

    pub fn is_available() -> bool {
        if !Path::new("/usr/bin/python3").exists() {
            return false;
        }
        Command::new("/usr/bin/python3")
            .args(["-c", "import Xlib.display, Xlib.ext.xtest, Xlib.XK"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn run_python(&self, script: &str, args: &[&str]) -> io::Result<Output> {
        Command::new("/usr/bin/python3")
            .env("DISPLAY", &self.display)
            .arg("-c")
            .arg(script)
            .args(args)
            .output()
    }

    /// Waits for a mapped X11 window whose `WM_NAME` or `_NET_WM_NAME` contains `title_substr`.
    pub fn wait_for_window(
        &self,
        title_substr: &str,
        timeout: Duration,
    ) -> io::Result<Option<u64>> {
        let script = r#"
import sys, time
from Xlib import display, X, Xatom
from Xlib.ext import xtest

d = display.Display()
root = d.screen().root
net_wm_name = d.intern_atom('_NET_WM_NAME')
utf8_string = d.intern_atom('UTF8_STRING')
target = sys.argv[1]
deadline = time.monotonic() + float(sys.argv[2])

def get_title(win):
    try:
        prop = win.get_full_property(net_wm_name, utf8_string)
        if prop and prop.value:
            val = prop.value
            if isinstance(val, bytes):
                return val.decode('utf-8', 'replace')
            return str(val)
    except Exception:
        pass
    try:
        name = win.get_wm_name()
        if name:
            return str(name)
    except Exception:
        pass
    return ""

def find_win(win):
    try:
        attrs = win.get_attributes()
        if attrs.map_state == X.IsViewable:
            title = get_title(win)
            if target in title:
                return win.id
        for child in win.query_tree().children:
            res = find_win(child)
            if res is not None:
                return res
    except Exception:
        pass
    return None

while time.monotonic() < deadline:
    wid = find_win(root)
    if wid is not None:
        # The pointer starts mid-screen, where it would highlight a game row in
        # some screenshots and not in others. Park it on the window's top edge.
        win = d.create_resource_object('window', wid)
        geom = win.get_geometry()
        at = win.translate_coords(root, 0, 0)
        xtest.fake_input(d, X.MotionNotify, x=geom.width // 2 - at.x, y=2 - at.y)
        d.sync()
        print(wid)
        sys.exit(0)
    time.sleep(0.05)

sys.exit(1)
"#;
        let secs = format!("{:.3}", timeout.as_secs_f64());
        let output = self.run_python(script, &[title_substr, &secs])?;
        if !output.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let wid = s
            .parse::<u64>()
            .map_err(|e| io::Error::other(format!("invalid wid '{s}': {e}")))?;
        Ok(Some(wid))
    }

    pub fn get_geometry(&self, wid: u64) -> io::Result<WindowGeometry> {
        let script = r#"
import sys
from Xlib import display

d = display.Display()
win = d.create_resource_object('window', int(sys.argv[1]))
geom = win.get_geometry()
coords = win.translate_coords(d.screen().root, 0, 0)
print(f"{-coords.x} {-coords.y} {geom.width} {geom.height}")
"#;
        let wid_s = wid.to_string();
        let output = self.run_python(script, &[&wid_s])?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "get_geometry failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let parts: Vec<&str> = text.split_whitespace().collect();
        if parts.len() != 4 {
            return Err(io::Error::other(format!(
                "unexpected geometry output: {text}"
            )));
        }
        Ok(WindowGeometry {
            x: parts[0].parse().map_err(io::Error::other)?,
            y: parts[1].parse().map_err(io::Error::other)?,
            width: parts[2].parse().map_err(io::Error::other)?,
            height: parts[3].parse().map_err(io::Error::other)?,
        })
    }

    pub fn send_wm_delete(&self, wid: u64) -> io::Result<()> {
        let script = r#"
import sys
from Xlib import display, protocol, X

d = display.Display()
win = d.create_resource_object('window', int(sys.argv[1]))
wm_protocols = d.intern_atom('WM_PROTOCOLS')
wm_delete = d.intern_atom('WM_DELETE_WINDOW')
ev = protocol.event.ClientMessage(
    window=win,
    client_type=wm_protocols,
    data=(32, [wm_delete, X.CurrentTime, 0, 0, 0])
)
win.send_event(ev, event_mask=X.NoEventMask)
d.flush()
d.sync()
"#;
        let wid_s = wid.to_string();
        let output = self.run_python(script, &[&wid_s])?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "send_wm_delete failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(())
    }

    /// Sends a sequence of key actions to the target window.
    /// Supported tokens: `"ctrl+f"`, `"Return"`, `"Escape"`, `"Down"`, `"Up"`, `"Page_Down"`, `"Space"`, `"Tab"`.
    pub fn send_keys(&self, wid: u64, keys: &[&str]) -> io::Result<()> {
        let script = r#"
import sys, time
from Xlib import display, X, XK
from Xlib.ext import xtest

d = display.Display()
win = d.create_resource_object('window', int(sys.argv[1]))
try:
    win.set_input_focus(X.RevertToParent, X.CurrentTime)
    d.sync()
except Exception:
    pass

SPECIAL = {
    "return": "Return",
    "enter": "Return",
    "escape": "Escape",
    "esc": "Escape",
    "down": "Down",
    "up": "Up",
    "left": "Left",
    "right": "Right",
    "page_down": "Page_Down",
    "pagedown": "Page_Down",
    "page_up": "Page_Up",
    "space": "space",
    "tab": "Tab",
    "backspace": "BackSpace",
}

def press_keysym(name):
    ks = XK.string_to_keysym(name)
    if ks == 0:
        return
    kc = d.keysym_to_keycode(ks)
    if kc == 0:
        return
    xtest.fake_input(d, X.KeyPress, kc)
    d.sync()
    xtest.fake_input(d, X.KeyRelease, kc)
    d.sync()

for tok in sys.argv[2:]:
    parts = tok.split("+")
    mods = []
    key = parts[-1]
    for m in parts[:-1]:
        ml = m.lower()
        if ml in ("ctrl", "control"):
            mods.append(d.keysym_to_keycode(XK.string_to_keysym("Control_L")))
        elif ml == "shift":
            mods.append(d.keysym_to_keycode(XK.string_to_keysym("Shift_L")))
        elif ml == "alt":
            mods.append(d.keysym_to_keycode(XK.string_to_keysym("Alt_L")))
    for mkc in mods:
        if mkc:
            xtest.fake_input(d, X.KeyPress, mkc)
    d.sync()
    sym_name = SPECIAL.get(key.lower(), key)
    press_keysym(sym_name)
    for mkc in reversed(mods):
        if mkc:
            xtest.fake_input(d, X.KeyRelease, mkc)
    d.sync()
    time.sleep(0.03)
"#;
        let wid_s = wid.to_string();
        let mut args = vec![wid_s.as_str()];
        args.extend_from_slice(keys);
        let output = self.run_python(script, &args)?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "send_keys failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(())
    }

    /// Types literal ASCII text into the focused window via `Xlib.ext.xtest`.
    pub fn type_text(&self, wid: u64, text: &str) -> io::Result<()> {
        let script = r#"
import sys, time
from Xlib import display, X, XK
from Xlib.ext import xtest

d = display.Display()
win = d.create_resource_object('window', int(sys.argv[1]))
try:
    win.set_input_focus(X.RevertToParent, X.CurrentTime)
    d.sync()
except Exception:
    pass

CHAR_MAP = {
    ' ': ('space', False),
    '-': ('minus', False),
    '_': ('underscore', True),
    '.': ('period', False),
    ',': ('comma', False),
    '*': ('asterisk', True),
    '[': ('bracketleft', False),
    ']': ('bracketright', False),
    '(': ('parenleft', True),
    ')': ('parenright', True),
    '/': ('slash', False),
    ':': ('colon', True),
    ';': ('semicolon', False),
    '"': ('quotedbl', True),
    '\'': ('apostrophe', False),
    '&': ('ampersand', True),
    '<': ('less', False),
    '>': ('greater', True),
    '!': ('exclam', True),
    '@': ('at', True),
    '#': ('numbersign', True),
    '$': ('dollar', True),
    '%': ('percent', True),
    '^': ('asciicircum', True),
    '+': ('plus', True),
    '=': ('equal', False),
    '\\': ('backslash', False),
    '|': ('bar', True),
    '?': ('question', True),
    '~': ('asciitilde', True),
    '`': ('grave', False),
    '{': ('braceleft', True),
    '}': ('braceright', True),
}

shift_kc = d.keysym_to_keycode(XK.string_to_keysym("Shift_L"))

for ch in sys.argv[2]:
    if ch in CHAR_MAP:
        sym_name, need_shift = CHAR_MAP[ch]
    elif 'A' <= ch <= 'Z':
        sym_name, need_shift = ch, True
    else:
        sym_name, need_shift = ch, False
    ks = XK.string_to_keysym(sym_name)
    if ks == 0:
        continue
    kc = d.keysym_to_keycode(ks)
    if kc == 0:
        continue
    unshifted_ks = d.keycode_to_keysym(kc, 0)
    shifted_ks = d.keycode_to_keysym(kc, 1)
    if unshifted_ks == ks:
        need_shift = False
    elif shifted_ks == ks:
        need_shift = True
    if need_shift and shift_kc:
        xtest.fake_input(d, X.KeyPress, shift_kc)
        d.sync()
    xtest.fake_input(d, X.KeyPress, kc)
    d.sync()
    xtest.fake_input(d, X.KeyRelease, kc)
    d.sync()
    if need_shift and shift_kc:
        xtest.fake_input(d, X.KeyRelease, shift_kc)
        d.sync()
    time.sleep(0.015)
"#;
        let wid_s = wid.to_string();
        let output = self.run_python(script, &[&wid_s, text])?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "type_text failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(())
    }

    pub fn click_at(&self, wid: u64, rel_x: i32, rel_y: i32) -> io::Result<()> {
        let script = r#"
import sys, time
from Xlib import display, X
from Xlib.ext import xtest

d = display.Display()
win = d.create_resource_object('window', int(sys.argv[1]))
geom = win.translate_coords(d.screen().root, 0, 0)
rx = -geom.x + int(sys.argv[2])
ry = -geom.y + int(sys.argv[3])
xtest.fake_input(d, X.MotionNotify, x=rx, y=ry)
d.sync()
time.sleep(0.02)
xtest.fake_input(d, X.ButtonPress, 1)
d.sync()
time.sleep(0.02)
xtest.fake_input(d, X.ButtonRelease, 1)
d.sync()
"#;
        let wid_s = wid.to_string();
        let x_s = rel_x.to_string();
        let y_s = rel_y.to_string();
        let output = self.run_python(script, &[&wid_s, &x_s, &y_s])?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "click_at failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(())
    }

    /// Captures the X11 window framebuffer via `/usr/bin/import` into an `RgbaImage`.
    pub fn capture_window_rgba(&self, wid: u64) -> io::Result<RgbaImage> {
        let import_bin = Path::new("/usr/bin/import");
        if !import_bin.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "/usr/bin/import not installed",
            ));
        }
        let wid_hex = format!("0x{wid:x}");
        let output = Command::new(import_bin)
            .env("DISPLAY", &self.display)
            .args(["-window", &wid_hex, "png:-"])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "import failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let img = image::load_from_memory_with_format(&output.stdout, ImageFormat::Png)
            .map_err(io::Error::other)?;
        Ok(img.to_rgba8())
    }
}

/// Reads `utime + stime` CPU clock ticks for `pid` from `/proc/<pid>/stat`.
pub fn proc_cpu_ticks(pid: u32) -> io::Result<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let rparen = stat
        .rfind(')')
        .ok_or_else(|| io::Error::other("malformed /proc/pid/stat"))?;
    let rest: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
    // Fields after ')': index 0 is state (field 3), utime is field 14 (index 11), stime is field 15 (index 12).
    if rest.len() <= 12 {
        return Err(io::Error::other("short /proc/pid/stat"));
    }
    let utime: u64 = rest[11].parse().map_err(io::Error::other)?;
    let stime: u64 = rest[12].parse().map_err(io::Error::other)?;
    Ok(utime + stime)
}

/// Reads `VmRSS` in KiB for `pid` from `/proc/<pid>/status`.
pub fn proc_vm_rss_kb(pid: u32) -> io::Result<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status"))?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb = rest
                .split_whitespace()
                .next()
                .ok_or_else(|| io::Error::other("missing VmRSS value"))?
                .parse::<u64>()
                .map_err(io::Error::other)?;
            return Ok(kb);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "VmRSS line not found",
    ))
}

/// Counts zombie (`Z`) child processes whose PPID equals `parent_pid`.
pub fn count_defunct_children(parent_pid: u32) -> io::Result<usize> {
    let mut count = 0usize;
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some(rparen) = stat.rfind(')') else {
            continue;
        };
        let rest: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
        if rest.len() >= 2 && rest[0] == "Z" && rest[1].parse::<u32>().ok() == Some(parent_pid) {
            count += 1;
        }
    }
    Ok(count)
}

pub fn pixel_luma(px: Rgba<u8>) -> u8 {
    let r = u32::from(px[0]);
    let g = u32::from(px[1]);
    let b = u32::from(px[2]);
    ((299 * r + 587 * g + 114 * b) / 1000) as u8
}

pub fn image_is_non_uniform(img: &RgbaImage) -> bool {
    let Some(first) = img.pixels().next().copied() else {
        return false;
    };
    img.pixels().any(|&p| p != first)
}

pub fn image_has_pixel(img: &RgbaImage, pred: impl Fn(Rgba<u8>) -> bool) -> bool {
    img.pixels().copied().any(pred)
}

pub fn image_median_luma(img: &RgbaImage) -> u8 {
    let mut lumas: Vec<u8> = img.pixels().step_by(4).map(|&p| pixel_luma(p)).collect();
    if lumas.is_empty() {
        return 0;
    }
    lumas.sort_unstable();
    lumas[lumas.len() / 2]
}

pub fn image_median_rgb_in_rect(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32) -> [u8; 3] {
    let max_x = (x + w).min(img.width());
    let max_y = (y + h).min(img.height());
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for py in (y.min(max_y)..max_y).step_by(2) {
        for px in (x.min(max_x)..max_x).step_by(2) {
            let p = img.get_pixel(px, py);
            rs.push(p[0]);
            gs.push(p[1]);
            bs.push(p[2]);
        }
    }
    if rs.is_empty() {
        return [0, 0, 0];
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    [rs[rs.len() / 2], gs[gs.len() / 2], bs[bs.len() / 2]]
}

pub fn image_rect_diff_count(
    a: &RgbaImage,
    b: &RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    threshold: u8,
) -> usize {
    let max_x = (x + w).min(a.width()).min(b.width());
    let max_y = (y + h).min(a.height()).min(b.height());
    let mut diff = 0usize;
    for py in y.min(max_y)..max_y {
        for px in x.min(max_x)..max_x {
            let pa = a.get_pixel(px, py);
            let pb = b.get_pixel(px, py);
            if pa[0].abs_diff(pb[0]) > threshold
                || pa[1].abs_diff(pb[1]) > threshold
                || pa[2].abs_diff(pb[2]) > threshold
            {
                diff += 1;
            }
        }
    }
    diff
}

/// Structured record of one mock MAME process invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockInvocation {
    pub cwd: String,
    pub args: Vec<String>,
}

fn posix_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Writes an executable script atomically via an external `/bin/sh` child so the
/// Rust test process never opens the target (or temp) file with `O_WRONLY`,
/// preventing Linux `ETXTBSY` (`os error 26`) when sibling test threads `fork()`.
pub fn write_executable_script(path: &Path, content: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("script");
    let seq = NEXT_SCRIPT_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg("cat > \"$1\" && chmod 755 \"$1\" && mv -f \"$1\" \"$2\"")
        .arg("sh")
        .arg(&tmp_path)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    let write_res = {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing stdin pipe for /bin/sh script writer"))?;
        stdin.write_all(content.as_bytes())
    };
    if let Err(err) = write_res {
        let _ = child.wait();
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let output = child.wait_with_output()?;
    if !output.status.success() {
        let _ = fs::remove_file(&tmp_path);
        return Err(io::Error::other(format!(
            "executable script writer failed for {} ({}): {}",
            path.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

/// Builder for deterministic POSIX mock MAME executables with sibling payload files.
#[derive(Debug, Clone)]
pub struct MockMameBuilder {
    name: String,
    version: String,
    listxml: String,
    verifyroms_stdout: String,
    verifyroms_stderr: String,
    verifyroms_exit: i32,
    verifyroms_sleep_ms: u64,
    showconfig_stdout: String,
    showplugins_stdout: String,
    showconfig_sleep_ms: u64,
    launch_exit: i32,
    launch_stderr: String,
    launch_sleep_ms: u64,
}

impl Default for MockMameBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl MockMameBuilder {
    pub fn new() -> Self {
        Self {
            name: "mame".to_string(),
            version: "0.289 (mock)".to_string(),
            listxml: FixtureFactory::sample_listxml().to_string(),
            verifyroms_stdout: "romset pacman is good\n1 romsets found, 1 were OK.\n".to_string(),
            verifyroms_stderr: String::new(),
            verifyroms_exit: 0,
            verifyroms_sleep_ms: 0,
            showconfig_stdout: "# mock mame config\n".to_string(),
            showplugins_stdout: "cheat\tCheat plugin\n".to_string(),
            showconfig_sleep_ms: 0,
            launch_exit: 0,
            launch_stderr: String::new(),
            launch_sleep_ms: 0,
        }
    }

    pub fn with_name(mut self, name: &str) -> Self {
        self.name = name.to_string();
        self
    }

    pub fn with_version(mut self, version: &str) -> Self {
        self.version = version.to_string();
        self
    }

    /// Machines that list no media get a ROM, as MAME has for the games they
    /// stand for: MAMEUIx hides systems that need none by default.
    pub fn with_listxml(mut self, xml: &str) -> Self {
        let mut listed = String::with_capacity(xml.len());
        for (i, machine) in xml.split("<machine ").enumerate() {
            if i > 0 {
                listed.push_str("<machine ");
            }
            match machine.split_once('>') {
                Some((attributes, body))
                    if i > 0 && !body.contains("<rom ") && !body.contains("<disk ") =>
                {
                    listed.push_str(attributes);
                    listed.push_str("><rom name=\"program.bin\" size=\"1\"/>");
                    listed.push_str(body);
                }
                _ => listed.push_str(machine),
            }
        }
        let xml = listed.as_str();
        self.listxml = xml.to_string();
        self
    }

    pub fn with_verifyroms(mut self, stdout: &str, stderr: &str, exit_code: i32) -> Self {
        self.verifyroms_stdout = stdout.to_string();
        self.verifyroms_stderr = stderr.to_string();
        self.verifyroms_exit = exit_code;
        self
    }

    pub fn with_verifyroms_sleep_ms(mut self, ms: u64) -> Self {
        self.verifyroms_sleep_ms = ms;
        self
    }

    pub fn with_showconfig(mut self, stdout: &str) -> Self {
        self.showconfig_stdout = stdout.to_string();
        self
    }

    pub fn with_showplugins(mut self, stdout: &str) -> Self {
        self.showplugins_stdout = stdout.to_string();
        self
    }

    pub fn with_showconfig_sleep_ms(mut self, ms: u64) -> Self {
        self.showconfig_sleep_ms = ms;
        self
    }

    pub fn with_launch_behavior(mut self, exit_code: i32, stderr: &str, sleep_ms: u64) -> Self {
        self.launch_exit = exit_code;
        self.launch_stderr = stderr.to_string();
        self.launch_sleep_ms = sleep_ms;
        self
    }

    pub fn build_in(&self, dir: &Path) -> io::Result<MockMameHandle> {
        fs::create_dir_all(dir)?;
        let bin_path = dir.join(&self.name);
        let prefix = format!("{}.", self.name);

        let version_path = dir.join(format!("{prefix}version"));
        let listxml_path = dir.join(format!("{prefix}listxml"));
        let verify_out_path = dir.join(format!("{prefix}verify.out"));
        let verify_err_path = dir.join(format!("{prefix}verify.err"));
        let verify_rc_path = dir.join(format!("{prefix}verify.rc"));
        let verify_sleep_path = dir.join(format!("{prefix}verify.sleep"));
        let showconfig_path = dir.join(format!("{prefix}showconfig"));
        let showplugins_path = dir.join(format!("{prefix}showplugins"));
        let showconfig_sleep_path = dir.join(format!("{prefix}showconfig.sleep"));
        let launch_err_path = dir.join(format!("{prefix}launch.err"));
        let launch_rc_path = dir.join(format!("{prefix}launch.rc"));
        let launch_sleep_path = dir.join(format!("{prefix}launch.sleep"));
        let log_path = dir.join(format!("{prefix}invocations.log"));
        let lock_path = dir.join(format!("{prefix}invocations.log.lock"));

        if lock_path.is_dir() {
            let _ = fs::remove_dir_all(&lock_path);
        } else if lock_path.exists() {
            let _ = fs::remove_file(&lock_path);
        }

        let fmt_sleep = |ms: u64| -> String {
            if ms > 0 {
                format!("{:.3}", ms as f64 / 1000.0)
            } else {
                String::new()
            }
        };

        fs::write(&version_path, format!("{}\n", self.version.trim_end()))?;
        fs::write(&listxml_path, &self.listxml)?;
        fs::write(&verify_out_path, &self.verifyroms_stdout)?;
        fs::write(&verify_err_path, &self.verifyroms_stderr)?;
        fs::write(&verify_rc_path, self.verifyroms_exit.to_string())?;
        fs::write(&verify_sleep_path, fmt_sleep(self.verifyroms_sleep_ms))?;
        fs::write(&showconfig_path, &self.showconfig_stdout)?;
        fs::write(&showplugins_path, &self.showplugins_stdout)?;
        fs::write(&showconfig_sleep_path, fmt_sleep(self.showconfig_sleep_ms))?;
        fs::write(&launch_err_path, &self.launch_stderr)?;
        fs::write(&launch_rc_path, self.launch_exit.to_string())?;
        fs::write(&launch_sleep_path, fmt_sleep(self.launch_sleep_ms))?;
        if !log_path.exists() {
            fs::write(&log_path, "")?;
        }

        let base_dir_q = posix_single_quote(&dir.display().to_string());
        let prefix_q = posix_single_quote(&prefix);
        let script = format!(
            r#"#!/bin/sh
BASE_DIR={base_dir_q}
PREFIX={prefix_q}
BASE="${{BASE_DIR}}/${{PREFIX}}"
LOG_FILE="${{BASE}}invocations.log"
NL='
'
ENTRY="BEGIN${{NL}}CWD:${{PWD}}${{NL}}"
for a in "$@"; do
  ENTRY="${{ENTRY}}ARG:${{a}}${{NL}}"
done
ENTRY="${{ENTRY}}END${{NL}}"

LOCK_PATH="${{LOG_FILE}}.lock"
if command -v flock >/dev/null 2>&1; then
  flock -x "$LOCK_PATH" sh -c 'printf "%s" "$1" >> "$2"' _ "$ENTRY" "$LOG_FILE"
else
  LOCK_HELD=0
  cleanup_lock() {{
    if [ "$LOCK_HELD" = "1" ]; then
      rmdir "$LOCK_PATH" 2>/dev/null || true
      LOCK_HELD=0
    fi
  }}
  trap cleanup_lock EXIT INT TERM
  RETRIES=0
  while ! mkdir "$LOCK_PATH" 2>/dev/null; do
    RETRIES=$((RETRIES + 1))
    if [ "$RETRIES" -ge 200 ]; then
      rmdir "$LOCK_PATH" 2>/dev/null || rm -rf "$LOCK_PATH" 2>/dev/null || true
      RETRIES=0
    fi
    sleep 0.01 2>/dev/null || :
  done
  LOCK_HELD=1
  printf '%s' "$ENTRY" >> "$LOG_FILE"
  cleanup_lock
  trap - EXIT INT TERM
fi

MODE="launch"
for a in "$@"; do
  case "$a" in
    -version) MODE="version"; break ;;
    -listxml) MODE="listxml"; break ;;
    -verifyroms) MODE="verifyroms"; break ;;
    -validate) MODE="validate"; break ;;
    -showconfig) MODE="showconfig"; break ;;
    -showplugins) MODE="showplugins"; break ;;
  esac
done

case "$MODE" in
  version)
    cat "${{BASE}}version"
    exit 0
    ;;
  listxml)
    cat "${{BASE}}listxml"
    exit 0
    ;;
  verifyroms)
    cat "${{BASE}}verify.out"
    cat "${{BASE}}verify.err" >&2
    SLEEP_VAL="$(cat "${{BASE}}verify.sleep")"
    if [ -n "$SLEEP_VAL" ]; then
      sleep "$SLEEP_VAL"
    fi
    exit "$(cat "${{BASE}}verify.rc")"
    ;;
  validate)
    exit 0
    ;;
  showconfig)
    SLEEP_VAL="$(cat "${{BASE}}showconfig.sleep")"
    if [ -z "$SLEEP_VAL" ]; then
      SLEEP_VAL="$(cat "${{BASE}}launch.sleep")"
    fi
    if [ -n "$SLEEP_VAL" ]; then
      sleep "$SLEEP_VAL"
    fi
    cat "${{BASE}}showconfig"
    exit 0
    ;;
  showplugins)
    SLEEP_VAL="$(cat "${{BASE}}showconfig.sleep")"
    if [ -z "$SLEEP_VAL" ]; then
      SLEEP_VAL="$(cat "${{BASE}}launch.sleep")"
    fi
    if [ -n "$SLEEP_VAL" ]; then
      sleep "$SLEEP_VAL"
    fi
    cat "${{BASE}}showplugins"
    exit 0
    ;;
  launch)
    SLEEP_VAL="$(cat "${{BASE}}launch.sleep")"
    if [ -n "$SLEEP_VAL" ]; then
      sleep "$SLEEP_VAL"
    fi
    cat "${{BASE}}launch.err" >&2
    exit "$(cat "${{BASE}}launch.rc")"
    ;;
esac
"#,
            base_dir_q = base_dir_q,
            prefix_q = prefix_q
        );

        write_executable_script(&bin_path, &script)?;

        Ok(MockMameHandle { bin_path, log_path })
    }
}

/// Handle to a materialized mock MAME script and its invocation log.
#[derive(Debug, Clone)]
pub struct MockMameHandle {
    bin_path: PathBuf,
    log_path: PathBuf,
}

impl MockMameHandle {
    pub fn path(&self) -> &Path {
        &self.bin_path
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    pub fn clear_log(&self) -> io::Result<()> {
        fs::write(&self.log_path, "")
    }

    /// Reads structured invocations (`cwd` + `Vec<String>` preserving spaces inside args).
    pub fn read_structured_invocations(&self) -> io::Result<Vec<MockInvocation>> {
        let raw = fs::read_to_string(&self.log_path)?;
        let mut out = Vec::new();
        let mut current: Option<MockInvocation> = None;

        for line in raw.lines() {
            if line == "BEGIN" {
                current = Some(MockInvocation {
                    cwd: String::new(),
                    args: Vec::new(),
                });
            } else if let Some(cwd) = line.strip_prefix("CWD:") {
                if let Some(inv) = current.as_mut() {
                    inv.cwd = cwd.to_string();
                }
            } else if let Some(arg) = line.strip_prefix("ARG:") {
                if let Some(inv) = current.as_mut() {
                    inv.args.push(arg.to_string());
                }
            } else if line == "END"
                && let Some(inv) = current.take()
            {
                out.push(inv);
            }
        }
        Ok(out)
    }

    /// Returns flattened command strings (`"<args joined>"`) for concise assertions.
    pub fn read_invocations(&self) -> io::Result<Vec<String>> {
        Ok(self
            .read_structured_invocations()?
            .into_iter()
            .map(|inv| inv.args.join(" "))
            .collect())
    }
}

/// Stateless helpers for creating synthetic ROMs, CHDs, images, ZIPs, XMLs, INIs, DATs, and TOML.
pub struct FixtureFactory;

impl FixtureFactory {
    pub fn minimal_png_bytes(rgba: [u8; 4]) -> Vec<u8> {
        Self::solid_png_bytes(1, 1, rgba)
    }

    pub fn solid_png_bytes(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(width, height, Rgba(rgba));
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .expect("PNG encoding of RGBA buffer must succeed");
        buf
    }

    pub fn minimal_ico_bytes(rgba: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(1, 1, Rgba(rgba));
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Ico)
            .expect("ICO encoding of 1x1 RGBA buffer must succeed");
        buf
    }

    pub fn write_zip(
        path: &Path,
        entries: &[(&str, &[u8])],
        method: CompressionMethod,
    ) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = fs::File::create(path)?;
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(method);
        for (name, data) in entries {
            writer
                .start_file(*name, options)
                .map_err(io::Error::other)?;
            writer.write_all(data)?;
        }
        writer.finish().map_err(io::Error::other)?;
        Ok(())
    }

    pub fn read_zip_entries(path: &Path) -> io::Result<HashSet<String>> {
        let file = fs::File::open(path)?;
        let archive = ZipArchive::new(file).map_err(io::Error::other)?;
        let names = archive.file_names();
        names
            .map(|name| name.map(|name| name.into_owned()).map_err(io::Error::other))
            .collect()
    }

    pub fn write_dummy_rom_zip(
        dir: &Path,
        set_name: &str,
        files: &[(&str, &[u8])],
    ) -> io::Result<PathBuf> {
        let path = dir.join(format!("{set_name}.zip"));
        Self::write_zip(&path, files, CompressionMethod::Stored)?;
        Ok(path)
    }

    pub fn write_unpacked_rom_dir(
        dir: &Path,
        set_name: &str,
        files: &[(&str, &[u8])],
    ) -> io::Result<PathBuf> {
        let set_dir = dir.join(set_name);
        fs::create_dir_all(&set_dir)?;
        for (rel, data) in files {
            let target = set_dir.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(target, data)?;
        }
        Ok(set_dir)
    }

    pub fn write_dummy_chd(
        dir: &Path,
        subdir: Option<&str>,
        chd_name: &str,
    ) -> io::Result<PathBuf> {
        let base = match subdir {
            Some(sub) => dir.join(sub),
            None => dir.to_path_buf(),
        };
        fs::create_dir_all(&base)?;
        let chd_path = base.join(format!("{chd_name}.chd"));
        // Standard MAME CHD v5 magic prefix + 64-byte dummy payload.
        let mut bytes = b"MComprHD\0\0\0\0".to_vec();
        bytes.resize(64, 0u8);
        fs::write(&chd_path, bytes)?;
        Ok(chd_path)
    }

    pub fn sample_listxml() -> &'static str {
        r#"<?xml version="1.0"?>
<mame build="0.289 (mock)">
  <machine name="puckman" sourcefile="namco/pacman.cpp">
    <description>Puck Man (Japan set 1)</description>
    <year>1980</year>
    <manufacturer>Namco</manufacturer>
    <rom name="pm1_prg1.6e" size="4096" crc="fee263b3"/>
    <chip type="cpu" tag="maincpu" name="Zilog Z80" clock="3072000"/>
    <chip type="audio" tag="namco" name="Namco 3-channel WSG"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good" emulation="good" savestate="supported"/>
  </machine>
  <machine name="pacman" sourcefile="namco/pacman.cpp" cloneof="puckman" romof="puckman">
    <description>Pac-Man (Midway)</description>
    <year>1980</year>
    <manufacturer>Namco (Midway license)</manufacturer>
    <rom name="pacman.6e" size="4096" crc="c1e6ab10"/>
    <chip type="cpu" tag="maincpu" name="Zilog Z80 &quot;Custom&quot;" clock="3072000"/>
    <chip type="audio" tag="namco" name="Namco WSG"/>
    <display tag="screen" type="raster" rotate="90" width="224" height="288" refresh="60.606061"/>
    <driver status="good" emulation="good" savestate="supported"/>
  </machine>
  <machine name="kinst" sourcefile="midway/kinst.cpp">
    <description>Killer Instinct (v1.5d)</description>
    <year>1994</year>
    <manufacturer>Rare</manufacturer>
    <rom name="u98-l15d.bin" size="524288" crc="11223344"/>
    <disk name="kinst" sha1="0123456789abcdef0123456789abcdef01234567"/>
    <chip type="cpu" tag="maincpu" name="MIPS R4600" clock="100000000"/>
    <driver status="good" emulation="good" savestate="unsupported"/>
  </machine>
  <machine name="cubeqst" sourcefile="cinematronics/cubeqst.cpp">
    <description>Cube Quest</description>
    <year>1983</year>
    <manufacturer>Simutrek</manufacturer>
    <rom name="cubeqst.bin" size="4096" crc="55667788"/>
    <disk name="cubeqst_opt" optional="yes" sha1="fedcba9876543210fedcba9876543210fedcba98"/>
    <driver status="imperfect" emulation="good"/>
  </machine>
  <machine name="bm3" sourcefile="konami/bm3.cpp">
    <description>Beatmania III</description>
    <year>2000</year>
    <manufacturer>Konami</manufacturer>
    <rom name="bm3.bin" size="4096" crc="99aabbcc"/>
    <disk name="gc97201" sha1="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"/>
    <disk name="gc97202" sha1="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"/>
    <device type="harddisk"/>
    <driver status="preliminary" emulation="preliminary"/>
  </machine>
  <machine name="a2600" sourcefile="atari/a2600.cpp">
    <description>Atari 2600 (NTSC)</description>
    <year>1977</year>
    <manufacturer>Atari</manufacturer>
    <rom name="tia.bin" size="2048" crc="12341234"/>
    <softwarelist name="a2600" status="original"/>
    <driver status="good" emulation="good"/>
  </machine>
</mame>
"#
    }

    pub fn sample_catver_ini() -> &'static str {
        "[FOLDER_SETTINGS]\nRootFolderIcon mame\n\n[Category]\npuckman=Maze / Collect\npacman=Maze / Collect\nkinst=Fighter / Versus\n\n[VerAdded]\npacman=0.1\n\n[ROOT_FOLDER]\n"
    }

    pub fn sample_history_xml() -> &'static str {
        r#"<?xml version="1.0" encoding="utf-8"?>
<history version="2.89">
  <entry>
    <systems>
      <system name="pacman"/>
      <system name="puckman"/>
    </systems>
    <text>Namco &amp; Midway's &lt;classic&gt; &quot;Pac-Man&quot; &#39;80&#x27;s arcade hit.
-CONTRIBUTE-
This footer line should be stripped after -CONTRIBUTE-.</text>
  </entry>
</history>
"#
    }

    pub fn sample_mameinfo_dat() -> &'static str {
        "$info=sf2,sf2ce\n$bio\nStreet Fighter II entry.\n$end\n$info=sf\n$mame\nOriginal Street Fighter entry.\n$end\n"
    }

    pub fn sample_hardware_ini() -> &'static str {
        "[FOLDER_SETTINGS]\nRootFolderIcon mame\n\n[ROOT_FOLDER]\n[Zilog Z80]\npacman\npuckman\n"
    }

    pub fn sample_software_list_xml() -> &'static str {
        r#"<?xml version="1.0"?>
<softwarelist name="a2600" description="Atari 2600 cartridges">
  <software name="combat">
    <description>Combat &amp; Tank-Plus</description>
    <year>1977</year>
    <publisher>Atari</publisher>
    <part name="cart" interface="a2600_cart">
      <dataarea name="rom" size="2048">
        <rom name="combat.bin" size="2048" crc="11112222"/>
      </dataarea>
    </part>
  </software>
  <software name="combata" cloneof="combat" supported="partial">
    <description>Combat (Alt)</description>
    <year>1977</year>
    <publisher>Atari</publisher>
    <part name="cart" interface="a2600_cart">
      <dataarea name="rom" size="2048">
        <rom name="combata.bin" size="2048" crc="33334444"/>
      </dataarea>
    </part>
  </software>
</softwarelist>
"#
    }

    pub fn sample_logiqx_dat_xml() -> &'static str {
        r#"<?xml version="1.0"?>
<datafile>
  <header>
    <name>Logiqx Sample</name>
  </header>
  <machine name="not_a_softwarelist">
    <description>Logiqx Entry</description>
  </machine>
</datafile>
"#
    }

    pub fn sample_bgfx_chain_json(name: &str) -> String {
        format!(
            r#"{{
  "name": "{name}",
  "author": "test",
  "passes": []
}}
"#
        )
    }

    /// Strips `//` line comments and `/* ... */` block comments from JSONC files (like MAME BGFX chains)
    /// while preserving comment-like sequences inside JSON string literals.
    pub fn strip_json_comments(input: &str) -> String {
        let bytes = input.as_bytes();
        let mut out = String::with_capacity(input.len());
        let mut i = 0usize;
        let mut in_string = false;
        let mut escaped = false;

        while i < bytes.len() {
            let b = bytes[i];
            if in_string {
                let ch = input[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }

            if b == b'"' {
                in_string = true;
                out.push('"');
                i += 1;
                continue;
            }

            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }

            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }

            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    /// Parses text content inside `<target_tag>...</target_tag>` using `quick-xml 0.38`
    /// (`Event::Text`, `Event::CData`, and `Event::GeneralRef`).
    pub fn parse_xml_text_with_entities(
        xml: &str,
        target_tag: &str,
    ) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(false);

        let mut results = Vec::new();
        let mut current: Option<String> = None;

        loop {
            match reader.read_event()? {
                Event::Start(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    if name == target_tag {
                        current = Some(String::new());
                    }
                }
                Event::Text(e) => {
                    if let Some(buf) = current.as_mut() {
                        buf.push_str(&e.decode()?);
                    }
                }
                Event::CData(e) => {
                    if let Some(buf) = current.as_mut() {
                        buf.push_str(&e.decode()?);
                    }
                }
                Event::GeneralRef(e) => {
                    if let Some(buf) = current.as_mut() {
                        if let Some(ch) = e.resolve_char_ref()? {
                            buf.push(ch);
                        } else {
                            let name = e.decode()?;
                            if let Some(resolved) = resolve_predefined_entity(&name) {
                                buf.push_str(resolved);
                            } else {
                                buf.push('&');
                                buf.push_str(&name);
                                buf.push(';');
                            }
                        }
                    }
                }
                Event::End(e) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    if name == target_tag
                        && let Some(buf) = current.take()
                    {
                        results.push(buf.trim().to_string());
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }

        Ok(results)
    }

    pub fn wait_for_file(path: &Path, timeout: Duration) -> bool {
        Self::wait_until(timeout, Duration::from_millis(20), || path.exists())
    }

    pub fn wait_until<F>(timeout: Duration, poll: Duration, mut pred: F) -> bool
    where
        F: FnMut() -> bool,
    {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            thread::sleep(poll);
        }
        pred()
    }

    /// Serializes a `toml::Table` to valid TOML, panicking only on internal serialization failure.
    pub fn toml_table_to_string(table: &toml::Table) -> String {
        toml::to_string_pretty(table).expect("toml::Table serialization must succeed")
    }

    /// Builds a minimal `config.toml` pointing to `mock_mame` and `env.roms_dir()`.
    pub fn base_config_table(env: &IsolatedEnv, mock_mame: &Path) -> toml::Table {
        let mut root = toml::Table::new();
        let mut exec = toml::Table::new();
        exec.insert("name".into(), toml::Value::String("Mock MAME".into()));
        exec.insert(
            "path".into(),
            toml::Value::String(mock_mame.display().to_string()),
        );
        exec.insert("version".into(), toml::Value::String("0.289 (mock)".into()));
        exec.insert("total_games".into(), toml::Value::Integer(0));
        exec.insert("working_games".into(), toml::Value::Integer(0));

        root.insert(
            "mame_executables".into(),
            toml::Value::Array(vec![toml::Value::Table(exec)]),
        );
        root.insert("selected_mame_index".into(), toml::Value::Integer(0));
        root.insert(
            "rom_paths".into(),
            toml::Value::Array(vec![toml::Value::String(
                env.roms_dir().display().to_string(),
            )]),
        );
        root
    }
}
