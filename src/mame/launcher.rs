use crate::models::{AppConfig, GameProperties};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const MAME: &str = "MAME";

/// Bytes of MAME's standard error kept to explain an unsuccessful exit.
const STDERR_TAIL_BYTES: usize = 8 * 1024;

/// How often a watcher checks its MAME process and copies new error output.
const WATCH_INTERVAL: Duration = Duration::from_millis(100);

/// Size at which error output that has already been copied is dropped from
/// the capture file, so a talkative MAME cannot grow it without limit.
const CAPTURE_LIMIT_BYTES: u64 = 1024 * 1024;

/// Distinguishes the capture files of launches made by this process.
static NEXT_CAPTURE_ID: AtomicU64 = AtomicU64::new(0);

/// Longest explanation taken from MAME's output for a notification.
const HEADLINE_MAX_CHARS: usize = 300;

/// The end of one monitored MAME run.
#[derive(Debug)]
pub struct GameExit {
    pub rom_name: String,
    /// What to call the emulator that ran it.
    pub emulator: &'static str,
    /// Time from spawn until the watcher saw MAME exit, within one watch
    /// interval; it does not depend on when the UI next draws.
    pub play_time: Duration,
    status: std::io::Result<ExitStatus>,
    stderr_tail: String,
}

impl GameExit {
    /// Explain an unsuccessful run, in MAME's own words where it gave any.
    /// Returns `None` after a clean exit.
    pub fn failure_reason(&self) -> Option<String> {
        let emulator = self.emulator;
        let summary = match &self.status {
            Ok(status) if status.success() => return None,
            Ok(status) => match status.code() {
                Some(code) => format!("{emulator} exited with code {code}"),
                None => format!("{emulator} was terminated ({status})"),
            },
            Err(error) => format!("Could not wait for {emulator}: {error}"),
        };
        Some(match stderr_headline(&self.stderr_tail) {
            Some(headline) => format!("{summary}: {headline}"),
            None => summary,
        })
    }
}

#[cfg(test)]
impl GameExit {
    /// Build the report of a run that exited with `exit_code`.
    pub(crate) fn for_test(
        rom_name: &str,
        play_time: Duration,
        exit_code: i32,
        stderr_tail: &str,
    ) -> Self {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(exit_code << 8);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(exit_code as u32);
        Self {
            rom_name: rom_name.into(),
            emulator: MAME,
            play_time,
            status: Ok(status),
            stderr_tail: stderr_tail.into(),
        }
    }
}

/// Pick the line of MAME's error output that explains a failure. MAME ends
/// most failures with an `Error:` or `Fatal error:` line, after any warnings
/// and per-file records. An unknown system instead puts the explanation first
/// and follows it with a list of suggestions. rmame puts its name before its own
/// messages, which tells them from those of the sound system.
fn stderr_headline(stderr: &str) -> Option<String> {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let headline = lines
        .iter()
        .rev()
        .find(|line| {
            let line = line.to_ascii_lowercase();
            ["error", "fatal error", "rmame:"]
                .iter()
                .any(|start| line.starts_with(start))
        })
        .or(lines.first())?;
    Some(headline.chars().take(HEADLINE_MAX_CHARS).collect())
}

/// MAME's standard error for one launch, captured in a file.
///
/// A pipe would tie MAME to this application: once its reader is gone, whether
/// through a crash or the user simply closing the window, MAME's next write to
/// standard error kills it with SIGPIPE. A file has no reader to lose and
/// never blocks the writer.
struct ErrorCapture {
    file: File,
    /// Bytes copied since the file was last emptied.
    copied: u64,
    tail: Vec<u8>,
}

impl ErrorCapture {
    /// Create a capture in `dir`, returning it with the handle MAME writes to.
    fn create_in(dir: &Path) -> std::io::Result<(Self, File)> {
        let path = dir.join(format!(
            "mameuix-{}-{}.stderr",
            std::process::id(),
            NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = OpenOptions::new();
        // Append mode keeps MAME writing at the end after the file is emptied.
        options.append(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let writer = options.open(&path)?;
        // A separate open, so reading here never moves MAME's write position.
        let reader = OpenOptions::new().read(true).write(true).open(&path);
        // The open handles keep the data reachable. Unlinking now leaves
        // nothing behind, even if this application exits before MAME does.
        let _ = std::fs::remove_file(&path);
        Ok((
            Self {
                file: reader?,
                copied: 0,
                tail: Vec::new(),
            },
            writer,
        ))
    }

    /// Copy what MAME has written since the last call to `echo`, as an
    /// inherited stream would show it, and keep its last bytes.
    fn copy_new_output(&mut self, echo: &mut impl Write) {
        let mut buffer = [0u8; 8192];
        let reached_end = loop {
            match self.file.read(&mut buffer) {
                Ok(0) => break true,
                Ok(read) => {
                    // A closed or failing echo stream must not stop the copy.
                    let _ = echo.write_all(&buffer[..read]);
                    self.copied += read as u64;
                    self.tail.extend_from_slice(&buffer[..read]);
                    let excess = self.tail.len().saturating_sub(STDERR_TAIL_BYTES);
                    self.tail.drain(..excess);
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break false,
            }
        };
        // Everything written so far has been copied, so it can be dropped.
        // Output MAME writes between the last read and this point is lost.
        if reached_end
            && self.copied >= CAPTURE_LIMIT_BYTES
            && self.file.set_len(0).is_ok()
            && self.file.seek(SeekFrom::Start(0)).is_ok()
        {
            self.copied = 0;
        }
    }
}

/// Launch a game, or an item of a system's software list, and report how it
/// ended. `on_exit` runs on a background
/// thread once MAME has exited, so play time does not depend on when the UI
/// next draws and the caller can wake an idle UI from it.
pub fn launch_game_monitored(
    rom_name: &str,
    software_name: Option<&str>,
    config: &AppConfig,
    on_exit: impl FnOnce(GameExit) + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    let command = build_launch_command(rom_name, software_name, config)?;
    spawn_monitored(
        command,
        rom_name,
        &std::env::temp_dir(),
        std::io::stderr(),
        on_exit,
    )?;
    Ok(())
}

/// Start `command` with its standard error captured under `capture_dir` and
/// copied to `echo`, and hand the result to `on_exit` once it has exited.
fn spawn_monitored(
    mut command: Command,
    rom_name: &str,
    capture_dir: &Path,
    mut echo: impl Write + Send + 'static,
    on_exit: impl FnOnce(GameExit) + Send + 'static,
) -> std::io::Result<()> {
    // Capturing must never prevent a launch. Without it MAME inherits standard
    // error as before and only the explanation of a failure is lost.
    let mut capture = match ErrorCapture::create_in(capture_dir) {
        Ok((capture, writer)) => {
            command.stderr(Stdio::from(writer));
            Some(capture)
        }
        Err(_) => None,
    };
    let emulator = match super::rmame::is_rmame(command.get_program()) {
        true => "rmame",
        false => MAME,
    };
    let mut child = command.spawn()?;
    let started = Instant::now();
    let rom_name = rom_name.to_string();

    thread::spawn(move || {
        let status = loop {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => break Ok(status),
                Err(error) => break Err(error),
            }
            if let Some(capture) = &mut capture {
                capture.copy_new_output(&mut echo);
            }
            thread::sleep(WATCH_INTERVAL);
        };
        let play_time = started.elapsed();
        // MAME has exited, so this pass sees everything it wrote.
        let stderr_tail = capture
            .map(|mut capture| {
                capture.copy_new_output(&mut echo);
                String::from_utf8_lossy(&capture.tail).into_owned()
            })
            .unwrap_or_default();
        on_exit(GameExit {
            rom_name,
            emulator,
            play_time,
            status,
            stderr_tail,
        });
    });
    Ok(())
}

/// The ROM folders for a launch or a check, each one once. Software-list ROM
/// sets are found through rompath too.
pub(crate) fn rom_folders(config: &AppConfig) -> OsString {
    let mut folders: Vec<&OsStr> = Vec::new();
    for path in config
        .rom_paths
        .iter()
        .chain(config.extra_rom_dirs.iter())
        .chain(config.software_rom_paths.iter())
    {
        let folder = path.as_os_str();
        if !folder.is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders.join(OsStr::new(";"))
}

/// Build the complete command line for a game without starting it.
fn build_launch_command(
    rom_name: &str,
    software_name: Option<&str>,
    config: &AppConfig,
) -> Result<Command, String> {
    let mame_idx = config
        .game_preferred_mame
        .get(rom_name)
        .copied()
        .filter(|&idx| idx < config.mame_executables.len())
        .unwrap_or(config.selected_mame_index);

    let mame = config
        .mame_executables
        .get(mame_idx)
        .filter(|exe| !exe.path.trim().is_empty())
        .ok_or_else(|| "No MAME executable configured".to_string())?;

    let mut cmd = Command::new(&mame.path);

    if super::rmame::is_rmame(&mame.path) {
        let folders = rom_folders(config);
        let cmd = super::rmame::launch_command(&mame.path, rom_name, &folders, config);
        return Ok(cmd);
    }
    cmd.args(rom_search_args(config));

    // Add MAME internal directories
    if let Some(cfg_path) = &config.cfg_path {
        cmd.arg("-cfg_directory")
            .arg(cfg_path.to_string_lossy().to_string());
    }

    if let Some(nvram_path) = &config.nvram_path {
        cmd.arg("-nvram_directory")
            .arg(nvram_path.to_string_lossy().to_string());
    }

    if let Some(input_path) = &config.input_path {
        cmd.arg("-input_directory")
            .arg(input_path.to_string_lossy().to_string());
    }

    if let Some(state_path) = &config.state_path {
        cmd.arg("-state_directory")
            .arg(state_path.to_string_lossy().to_string());
    }

    if let Some(diff_path) = &config.diff_path {
        cmd.arg("-diff_directory")
            .arg(diff_path.to_string_lossy().to_string());
    }

    if let Some(comment_path) = &config.comment_path {
        cmd.arg("-comment_directory")
            .arg(comment_path.to_string_lossy().to_string());
    }

    // Apply game properties or honor MAME's own default configuration
    if config.preferences.use_mame_defaults {
        cmd.arg("-readconfig");
        if let Some(props) = config.game_properties.get(rom_name) {
            let mut game_properties = props.clone();
            game_properties.migrate_legacy_fields();
            cmd.args(game_properties.to_mame_args());
        }
    } else {
        let mut game_properties = config
            .game_properties
            .get(rom_name)
            .cloned()
            .unwrap_or_else(|| config.default_game_properties.clone());
        game_properties.migrate_legacy_fields();

        // Apply game properties via unified CLI builder (includes custom_args)
        cmd.args(game_properties.to_mame_args());
    }

    let language = config.preferences.language.trim();
    if !language.is_empty() && !language.eq_ignore_ascii_case("English") {
        cmd.arg("-language").arg(language);
    }

    // BGFX root directory
    if let Some(bgfx_path) = &config.bgfx_path {
        let effective_bgfx = if bgfx_path.file_name().and_then(|n| n.to_str()) == Some("chains")
            && !bgfx_path.join("chains").exists()
        {
            bgfx_path.parent().unwrap_or(bgfx_path.as_path())
        } else {
            bgfx_path.as_path()
        };
        cmd.arg("-bgfx_path")
            .arg(effective_bgfx.to_string_lossy().to_string());
    }

    // Cheats support
    if let Some(cheats_path) = &config.cheats_path
        && cheats_path.exists()
    {
        cmd.arg("-cheat");
        cmd.arg("-cheatpath")
            .arg(cheats_path.to_string_lossy().to_string());
    }

    // Artwork paths
    if let Some(artwork_path) = &config.artwork_path {
        if artwork_path.exists() {
            cmd.arg("-artpath")
                .arg(artwork_path.to_string_lossy().to_string());
        }
    } else if let Some(mame_dir) = Path::new(&mame.path).parent() {
        let artwork_path = mame_dir.join("artwork");
        if artwork_path.exists() {
            cmd.arg("-artpath")
                .arg(artwork_path.to_string_lossy().to_string());
        }
    }

    // Sample paths
    if !config.sample_paths.is_empty() {
        let sample_paths = config
            .sample_paths
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join(";");
        cmd.arg("-samplepath").arg(&sample_paths);
    }

    // Additional MAME Search Paths
    if let Some(ctrlr_path) = &config.ctrlr_path
        && ctrlr_path.exists()
    {
        cmd.arg("-ctrlrpath")
            .arg(ctrlr_path.to_string_lossy().to_string());
    }

    if let Some(crosshair_path) = &config.crosshair_path
        && crosshair_path.exists()
    {
        cmd.arg("-crosshairpath")
            .arg(crosshair_path.to_string_lossy().to_string());
    }

    if let Some(font_path) = &config.font_path
        && font_path.exists()
    {
        cmd.arg("-fontpath")
            .arg(font_path.to_string_lossy().to_string());
    }

    if let Some(plugins_path) = &config.plugins_path
        && plugins_path.exists()
    {
        cmd.arg("-pluginspath")
            .arg(plugins_path.to_string_lossy().to_string());
    }

    if let Some(language_path) = &config.language_path
        && language_path.exists()
    {
        cmd.arg("-languagepath")
            .arg(language_path.to_string_lossy().to_string());
    }

    if let Some(sw_path) = &config.sw_path
        && sw_path.exists()
    {
        cmd.arg("-swpath")
            .arg(sw_path.to_string_lossy().to_string());
    }

    if let Some(hash_path) = &config.hash_path
        && hash_path.exists()
    {
        cmd.arg("-hashpath")
            .arg(hash_path.to_string_lossy().to_string());
    }

    // Positional ROM name and optional software-list item
    cmd.arg(rom_name);
    if let Some(sw) = software_name {
        let trimmed = sw.trim();
        if !trimmed.is_empty() {
            cmd.arg(trimmed);
        }
    }

    Ok(cmd)
}

/// Shared structured ROM/configuration overrides for launch and verification.
/// Keep their order and existence rules identical so both commands select the
/// same collection; unrelated custom launch arguments are deliberately separate.
pub(crate) fn rom_search_args(config: &AppConfig) -> Vec<OsString> {
    let mut args = Vec::new();
    let rom_paths = rom_folders(config);
    if !rom_paths.is_empty() {
        args.extend([OsString::from("-rompath"), rom_paths]);
    }
    for (option, path) in [
        ("-inipath", &config.ini_path),
        ("-homepath", &config.home_path),
    ] {
        if let Some(path) = path
            && path.exists()
        {
            args.extend([OsString::from(option), path.as_os_str().to_owned()]);
        }
    }
    args
}

/// Immutable worker snapshot of the structured paths and the effective custom
/// path/configuration overrides. Per-game properties replace defaults, including
/// when their custom argument string is empty, just as they do in a launch.
pub(crate) struct VerificationSearchPaths {
    configured: Vec<OsString>,
    defaults: Vec<OsString>,
    per_game: HashMap<String, Vec<OsString>>,
}

impl VerificationSearchPaths {
    pub(crate) fn new(config: &AppConfig) -> Self {
        Self {
            configured: rom_search_args(config),
            // A launch leaves these out too when MAME's own settings are used.
            defaults: match config.preferences.use_mame_defaults {
                true => Vec::new(),
                false => verification_custom_args(
                    &config.default_game_properties.miscellaneous.custom_args,
                ),
            },
            per_game: config
                .game_properties
                .iter()
                .map(|(name, properties)| {
                    (
                        name.clone(),
                        verification_custom_args(&properties.miscellaneous.custom_args),
                    )
                })
                .collect(),
        }
    }

    pub(crate) fn for_game(&self, game_name: &str) -> Vec<OsString> {
        let own = self.per_game.get(game_name).unwrap_or(&self.defaults);
        [self.configured.as_slice(), own].concat()
    }

    /// Whether a game is looked for elsewhere than the others.
    pub(crate) fn has_own_paths(&self, game_name: &str) -> bool {
        let own = self.per_game.get(game_name);
        own.is_some_and(|own| *own != self.defaults)
    }

    /// For games without properties of their own.
    pub(crate) fn shared(&self) -> Vec<OsString> {
        [self.configured.as_slice(), &self.defaults].concat()
    }
}

fn verification_custom_args(custom_args: &str) -> Vec<OsString> {
    // Split them as a launch does. Keep every relevant
    // occurrence in original order: MAME resolves aliases and the last option
    // wins. Custom paths, unlike structured INI/home paths, are not gated on
    // existence because the launcher forwards them unconditionally too.
    let mut args = Vec::new();
    let mut tokens = GameProperties::split_custom_args(custom_args).into_iter();
    while let Some(option) = tokens.next() {
        match option.as_str() {
            "-rompath" | "-rp" | "-biospath" | "-bp" | "-inipath" | "-homepath" => {
                args.push(OsString::from(option));
                if let Some(value) = tokens.next() {
                    args.push(OsString::from(value));
                }
            }
            "-readconfig" | "-rc" | "-noreadconfig" | "-norc" => {
                args.push(OsString::from(option));
            }
            // Verification must never inherit actions such as -bench,
            // -autoboot_script, -plugin, -http, or arbitrary launch options.
            _ => {}
        }
    }
    args
}

// Helper function to verify MAME installation supports plugins
pub fn verify_plugin_support(mame_path: &str) -> Result<PluginSupport, String> {
    if super::rmame::is_rmame(mame_path) {
        return Ok(PluginSupport::default());
    }
    match Command::new(mame_path).arg("-showconfig").output() {
        Ok(output) => {
            let config_output = String::from_utf8_lossy(&output.stdout);
            let mut support = PluginSupport::default();

            if config_output
                .lines()
                .any(|line| line.trim().starts_with("plugins") && line.trim().ends_with("1"))
            {
                support.has_plugin_support = true;

                let home_dir = std::env::var("HOME").unwrap_or_default();
                let plugin_ini_path = format!("{}/.mame/plugin.ini", home_dir);

                if let Ok(plugin_ini) = std::fs::read_to_string(&plugin_ini_path) {
                    if plugin_ini.contains("hiscore") {
                        support.hiscore_available = true;
                        support.available_plugins.push("hiscore".to_string());
                    }

                    if plugin_ini.contains("cheat") {
                        support.cheat_available = true;
                        support.available_plugins.push("cheat".to_string());
                    }

                    if plugin_ini.contains("autofire") {
                        support.autofire_available = true;
                        support.available_plugins.push("autofire".to_string());
                    }
                }
            }

            Ok(support)
        }
        Err(e) => Err(format!("Failed to check plugin support: {}", e)),
    }
}

#[derive(Default, Debug)]
pub struct PluginSupport {
    pub has_plugin_support: bool,
    pub hiscore_available: bool,
    pub cheat_available: bool,
    pub autofire_available: bool,
    pub available_plugins: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GameProperties, MameExecutable, VideoMode};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;
    use tempfile::TempDir;

    fn make_config_with_mame(paths: &[&str]) -> AppConfig {
        AppConfig {
            mame_executables: paths
                .iter()
                .enumerate()
                .map(|(i, p)| MameExecutable {
                    name: format!("MAME {i}"),
                    path: (*p).to_string(),
                    version: "0.289".to_string(),
                    ..Default::default()
                })
                .collect(),
            selected_mame_index: 0,
            ..Default::default()
        }
    }

    #[test]
    fn rom_folders_combines_and_deduplicates_preserving_order() {
        let config = AppConfig {
            rom_paths: vec!["/roms/a".into(), "/roms/b".into()],
            extra_rom_dirs: vec!["/roms/b".into(), "/chds".into(), "".into()],
            software_rom_paths: vec!["/soft".into(), "/roms/a".into()],
            ..Default::default()
        };
        assert_eq!(rom_folders(&config), "/roms/a;/roms/b;/chds;/soft");
        assert_eq!(rom_folders(&AppConfig::default()), "");
    }

    #[test]
    fn resolves_preferred_mame_bgfx_path_and_software_arg() {
        let dir = TempDir::new().unwrap();
        let bgfx_chains = dir.path().join("bgfx").join("chains");
        fs::create_dir_all(&bgfx_chains).unwrap();

        let mut cfg = make_config_with_mame(&["/bin/mame0", "/bin/mame1"]);
        cfg.game_preferred_mame.insert("a2600".to_string(), 1);
        cfg.game_preferred_mame.insert("badidx".to_string(), 99);
        cfg.bgfx_path = Some(bgfx_chains);

        let mut props = GameProperties::default();
        props.display.video_mode = VideoMode::BGFX;
        props.advanced.bgfx_settings.screen_chains = "xbr/xbr-lv2".to_string();
        cfg.game_properties.insert("a2600".to_string(), props);

        let cmd = build_launch_command("a2600", Some("combat"), &cfg).unwrap();
        assert_eq!(cmd.get_program(), "/bin/mame1");
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();

        let bgfx_pos = args.iter().position(|a| a == "-bgfx_path").unwrap();
        assert_eq!(
            args[bgfx_pos + 1],
            dir.path().join("bgfx").to_string_lossy()
        );
        assert!(args.windows(2).any(|w| w == ["-video", "bgfx"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-bgfx_screen_chains", "xbr/xbr-lv2"])
        );
        let len = args.len();
        assert_eq!(&args[len - 2..], &["a2600", "combat"]);

        // Out-of-bounds preferred index falls back cleanly to selected_mame_index
        let fallback_cmd = build_launch_command("badidx", None, &cfg).unwrap();
        assert_eq!(fallback_cmd.get_program(), "/bin/mame0");
        let fallback_args: Vec<String> = fallback_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(fallback_args.last().map(String::as_str), Some("badidx"));
    }

    #[cfg(unix)]
    #[test]
    fn monitored_launches_report_their_own_game_error_and_play_time() {
        let dir = TempDir::new().unwrap();
        let script_path = dir.path().join("mock_mame.sh");
        crate::testing::write_executable_script(
            &script_path,
            "#!/bin/sh\necho 'rom missing: pacman.6e' >&2\nsleep 1\nexit 2\n",
        );
        let cfg = make_config_with_mame(&[script_path.to_str().unwrap()]);
        let (tx, rx) = mpsc::channel();
        for (game, software) in [("pacman", None), ("puckman", Some("cart1"))] {
            let tx = tx.clone();
            launch_game_monitored(game, software, &cfg, move |exit| {
                let _ = tx.send(exit);
            })
            .unwrap();
        }

        let mut exits = [0, 1].map(|_| rx.recv_timeout(Duration::from_secs(30)).unwrap());
        exits.sort_by(|a, b| a.rom_name.cmp(&b.rom_name));
        assert_eq!(exits[0].rom_name, "pacman");
        assert_eq!(exits[1].rom_name, "puckman");
        for exit in &exits {
            assert_eq!(
                exit.failure_reason().as_deref(),
                Some("MAME exited with code 2: rom missing: pacman.6e")
            );
            assert!(exit.play_time >= Duration::from_secs(1));
        }
    }

    #[test]
    fn a_failure_of_rmame_is_told_in_its_own_words() {
        let alsa = "ALSA lib pcm_dmix.c:999:(snd_pcm_dmix_open) unable to open slave\n";
        let mut exit = exit_with(&format!("{alsa}rmame: ket: 3 files are missing\n"), 1);
        exit.emulator = "rmame";
        assert_eq!(
            exit.failure_reason().as_deref(),
            Some("rmame exited with code 1: rmame: ket: 3 files are missing")
        );
        // The sound system also says this when a game plays well.
        assert_eq!(exit_with(alsa, 0).failure_reason(), None);
    }

    #[cfg(unix)]
    #[test]
    fn rmame_is_watched_like_mame() {
        let dir = TempDir::new().unwrap();
        let player = dir.path().join("rmame");
        crate::testing::write_executable_script(
            &player,
            "#!/bin/sh\n[ \"$1\" = ket ] && exit\necho \"rmame: no game $1\" >&2\nexit 1\n",
        );
        let cfg = make_config_with_mame(&[player.to_str().unwrap()]);
        let run = |game| {
            let (tx, rx) = mpsc::channel();
            launch_game_monitored(game, None, &cfg, move |exit| {
                let _ = tx.send(exit);
            })
            .unwrap();
            let exit = rx.recv_timeout(Duration::from_secs(30)).unwrap();
            exit.failure_reason()
        };
        assert_eq!(run("ket"), None);
        assert_eq!(
            run("nothing").as_deref(),
            Some("rmame exited with code 1: rmame: no game nothing")
        );
    }

    #[test]
    fn real_mame_validates_bgfx_and_pacman_if_installed() {
        let mame_path = PathBuf::from("/usr/bin/mame");
        let bgfx_path = PathBuf::from("/usr/share/mame/bgfx");
        if !mame_path.is_file() || !bgfx_path.is_dir() {
            return;
        }

        let mut cfg = make_config_with_mame(&["/usr/bin/mame"]);
        cfg.bgfx_path = Some(bgfx_path);
        let mut props = GameProperties::default();
        props.display.video_mode = VideoMode::BGFX;
        props.advanced.bgfx_settings.screen_chains = "xbr/xbr-lv2".to_string();
        cfg.game_properties.insert("pacman".to_string(), props);

        let cmd = build_launch_command("pacman", None, &cfg).unwrap();
        let mut check_cmd = Command::new(cmd.get_program());
        check_cmd.arg("-validate");
        check_cmd.args(cmd.get_args());
        let output = check_cmd.output().unwrap();
        assert!(
            output.status.success(),
            "mame -validate failed: stdout={}, stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn language_and_use_mame_defaults_are_wired_cleanly() {
        let mut cfg = make_config_with_mame(&["/bin/mame"]);
        cfg.default_game_properties.display.video_mode = VideoMode::BGFX;
        cfg.preferences.language = "Japanese".to_string();
        cfg.preferences.use_mame_defaults = true;

        let cmd = build_launch_command("pacman", None, &cfg).unwrap();
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();

        assert!(args.iter().any(|a| a == "-readconfig"));
        assert!(args.windows(2).any(|w| w == ["-language", "Japanese"]));
        // Default properties are skipped when use_mame_defaults=true and no per-game entry exists.
        assert!(!args.windows(2).any(|w| w == ["-video", "bgfx"]));

        // Explicit per-game overrides still apply when configured.
        let mut per_game = GameProperties::default();
        per_game.display.video_mode = VideoMode::OpenGL;
        cfg.game_properties.insert("pacman".to_string(), per_game);
        let override_cmd = build_launch_command("pacman", None, &cfg).unwrap();
        let override_args: Vec<String> = override_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(override_args.windows(2).any(|w| w == ["-video", "opengl"]));
    }
    /// Start a game without monitoring, for tests that drive the child directly.
    fn launch_game(
        rom_name: &str,
        config: &AppConfig,
    ) -> Result<std::process::Child, Box<dyn std::error::Error>> {
        Ok(build_launch_command(rom_name, None, config)?.spawn()?)
    }

    fn exit_with(stderr_tail: &str, code: i32) -> GameExit {
        GameExit::for_test("pacman", Duration::from_secs(1), code, stderr_tail)
    }

    #[test]
    fn failure_reason_quotes_the_line_mame_uses_to_explain_each_failure() {
        // Modelled on MAME 0.289 output for a missing set, an unknown option
        // and an unknown system (exit codes 2, 6 and 5).
        let missing_files = "Warning: -video none doesn't make much sense without -seconds_to_run\n\
            pm1_prg1.6e NOT FOUND (tried in puckman)\n\
            pm1-2.3m NOT FOUND (tried in puckman)\n\
            Fatal error: Required files are missing, the machine cannot be run.\n";
        assert_eq!(
            exit_with(missing_files, 2).failure_reason().as_deref(),
            Some(
                "MAME exited with code 2: Fatal error: Required files are missing, \
                 the machine cannot be run."
            )
        );
        assert_eq!(
            exit_with("Error: unknown option: -bilinear\n", 6)
                .failure_reason()
                .as_deref(),
            Some("MAME exited with code 6: Error: unknown option: -bilinear")
        );
        // The suggestion list must not displace the explanation, even when a
        // suggested title contains the word "error".
        let unknown_system = "Unknown system 'pacmn'\n\n\
            \"pacmn\" approximately matches the following\n\
            supported machines (best match first):\n\n\
            terrorf           Terror Force                              (Sample, 1987)\n\
            pacman            Pac-Man (Midway)                          (Namco, 1980)\n";
        assert_eq!(
            exit_with(unknown_system, 5).failure_reason().as_deref(),
            Some("MAME exited with code 5: Unknown system 'pacmn'")
        );
        assert_eq!(
            exit_with("", 3).failure_reason().as_deref(),
            Some("MAME exited with code 3")
        );
        assert_eq!(exit_with("Warning: ignored\n", 0).failure_reason(), None);
    }

    #[cfg(unix)]
    fn monitored_stub(script: &str) -> GameExit {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("mame-stub");
        crate::testing::write_executable_script(&executable, &format!("#!/bin/sh\n{script}\n"));
        let (tx, rx) = mpsc::channel();
        spawn_monitored(
            Command::new(&executable),
            "pacman",
            temp.path(),
            std::io::sink(),
            move |exit| {
                let _ = tx.send(exit);
            },
        )
        .unwrap();
        rx.recv_timeout(Duration::from_secs(30))
            .expect("the monitored process must report its exit")
    }

    #[cfg(unix)]
    #[test]
    fn monitored_launch_reports_a_rejected_option_with_mames_message() {
        let exit = monitored_stub("echo 'Error: unknown option: -bilinear' >&2; exit 6");
        assert_eq!(exit.rom_name, "pacman");
        assert_eq!(
            exit.failure_reason().as_deref(),
            Some("MAME exited with code 6: Error: unknown option: -bilinear")
        );
    }

    #[cfg(unix)]
    #[test]
    fn monitored_launch_treats_a_clean_exit_as_success_despite_warnings() {
        let exit = monitored_stub("echo 'Warning: something minor' >&2; exit 0");
        assert_eq!(exit.failure_reason(), None);
        assert!(exit.stderr_tail.contains("Warning: something minor"));
    }

    #[cfg(unix)]
    #[test]
    fn monitored_launch_keeps_only_the_end_of_long_error_output() {
        // 4,000 lines of 100 bytes: far more than the tail that is kept.
        let exit = monitored_stub(
            "i=0; while [ $i -lt 4000 ]; do \
             printf '%099d\\n' $i >&2; i=$((i+1)); done; \
             echo 'Fatal error: last line' >&2; exit 3",
        );
        assert!(exit.stderr_tail.len() <= STDERR_TAIL_BYTES);
        assert_eq!(
            exit.failure_reason().as_deref(),
            Some("MAME exited with code 3: Fatal error: last line")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_game_survives_its_error_output_no_longer_being_read() {
        // With a pipe, losing the reader kills the writer with SIGPIPE on its
        // next write to standard error. That happens whenever this application
        // exits first, so the capture must not behave like one.
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("mame-stub");
        crate::testing::write_executable_script(
            &executable,
            "#!/bin/sh\nsleep 0.3\necho 'late warning' >&2\n\
             touch \"$(dirname \"$0\")/survived\"\n",
        );
        let (capture, writer) = ErrorCapture::create_in(temp.path()).unwrap();
        let mut child = Command::new(&executable)
            .stderr(Stdio::from(writer))
            .spawn()
            .unwrap();
        drop(capture);
        assert!(child.wait().unwrap().success());
        assert!(temp.path().join("survived").exists());
    }

    #[test]
    fn error_capture_follows_the_writer_and_stays_bounded() {
        let temp = tempfile::tempdir().unwrap();
        let (mut capture, mut writer) = ErrorCapture::create_in(temp.path()).unwrap();
        // Nothing is left on disk for a later run or a crash to clean up.
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);

        let block = vec![b'x'; 300 * 1024];
        let mut echoed = Vec::new();
        let mut written = 0;
        for _ in 0..8 {
            writer.write_all(&block).unwrap();
            written += block.len();
            capture.copy_new_output(&mut echoed);
            assert!(capture.file.metadata().unwrap().len() < 2 * CAPTURE_LIMIT_BYTES);
        }
        // Output written after the file was emptied is still read in order.
        writer.write_all(b"\nFatal error: last line\n").unwrap();
        written += 24;
        capture.copy_new_output(&mut echoed);

        assert_eq!(echoed.len(), written);
        assert!(capture.tail.len() <= STDERR_TAIL_BYTES);
        assert!(capture.tail.ends_with(b"\nFatal error: last line\n"));
        assert!(capture.file.metadata().unwrap().len() < CAPTURE_LIMIT_BYTES);
    }

    #[test]
    fn renamed_options_use_the_names_mame_accepts() {
        let mut config = AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Test MAME".into(),
                path: "mame".into(),
                version: "test".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let misc = &mut config.default_game_properties.miscellaneous;
        misc.exit_after = true;
        misc.crop = true;
        config
            .default_game_properties
            .display
            .use_bilinear_filtering = true;
        let command = build_launch_command("pacman", None, &config).unwrap();
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        for accepted in ["-exit_after_playback", "-filter", "-artwork_crop"] {
            assert!(args.iter().any(|arg| arg == accepted), "{accepted}");
        }
        for rejected in ["-exit_after", "-bilinear", "-crop"] {
            assert!(!args.iter().any(|arg| arg == rejected), "{rejected}");
        }
    }

    #[test]
    fn search_args_preserve_root_order_and_configuration_overrides() {
        let temp = tempfile::tempdir().unwrap();
        let ini = temp.path().join("ini with spaces");
        let home = temp.path().join("home");
        std::fs::create_dir(&ini).unwrap();
        std::fs::create_dir(&home).unwrap();
        let config = AppConfig {
            rom_paths: vec![
                "/collection/arcade one".into(),
                "/collection/arcade two".into(),
            ],
            extra_rom_dirs: vec!["/collection/extra".into()],
            software_rom_paths: vec!["/collection/software".into()],
            ini_path: Some(ini.clone()),
            home_path: Some(home.clone()),
            ..Default::default()
        };
        assert_eq!(
            rom_search_args(&config),
            vec![
                OsString::from("-rompath"),
                OsString::from(
                    "/collection/arcade one;/collection/arcade two;/collection/extra;/collection/software"
                ),
                OsString::from("-inipath"),
                ini.into_os_string(),
                OsString::from("-homepath"),
                home.into_os_string(),
            ]
        );
    }

    #[test]
    fn absent_search_overrides_preserve_mame_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let config = AppConfig {
            ini_path: Some(temp.path().join("missing")),
            home_path: Some(temp.path().join("also-missing")),
            ..Default::default()
        };
        assert!(rom_search_args(&config).is_empty());
    }

    #[test]
    fn custom_search_overrides_preserve_aliases_order_and_exclude_launch_actions() {
        let args = verification_custom_args(
            "-bench 60 -rompath first -plugin hiscore -rp second -biospath third -bp final \
             -inipath custom-ini -homepath custom-home -readconfig -norc -rc -noreadconfig \
             -autoboot_script boot.lua -http",
        );
        let expected: Vec<OsString> = [
            "-rompath",
            "first",
            "-rp",
            "second",
            "-biospath",
            "third",
            "-bp",
            "final",
            "-inipath",
            "custom-ini",
            "-homepath",
            "custom-home",
            "-readconfig",
            "-norc",
            "-rc",
            "-noreadconfig",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        assert_eq!(args, expected);
    }

    #[test]
    fn search_snapshot_uses_per_game_custom_overrides_without_default_leakage() {
        let mut config = AppConfig {
            rom_paths: vec!["structured".into()],
            ..Default::default()
        };
        config.default_game_properties.miscellaneous.custom_args = "-rp default -norc".into();
        let mut per_game = config.default_game_properties.clone();
        per_game.miscellaneous.custom_args = "-bp game-specific -readconfig -bench 60".into();
        config.game_properties.insert("pacman".into(), per_game);
        config
            .game_properties
            .insert("empty".into(), Default::default());
        let snapshot = VerificationSearchPaths::new(&config);
        // A worker must retain the settings from when it started.
        config.default_game_properties.miscellaneous.custom_args = "-rp changed".into();
        for (name, suffix) in [
            ("pacman", vec!["-bp", "game-specific", "-readconfig"]),
            ("puckman", vec!["-rp", "default", "-norc"]),
            ("empty", vec![]),
        ] {
            let expected: Vec<OsString> = ["-rompath", "structured"]
                .into_iter()
                .chain(suffix)
                .map(OsString::from)
                .collect();
            assert_eq!(snapshot.for_game(name), expected, "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn launch_uses_per_game_arguments_and_falls_back_to_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("mame-stub");
        crate::testing::write_executable_script(
            &executable,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"\n",
        );
        let mut config = AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Test MAME".into(),
                path: executable.to_string_lossy().into_owned(),
                version: "test".into(),
                ..Default::default()
            }],
            rom_paths: vec![temp.path().join("roms with spaces")],
            ..Default::default()
        };
        config.default_game_properties.miscellaneous.custom_args = "-bench 10".into();
        let mut per_game = config.default_game_properties.clone();
        per_game.miscellaneous.custom_args = "-bench 60".into();
        config.game_properties.insert("pacman".into(), per_game);

        for (game, duration) in [("pacman", "60"), ("puckman", "10")] {
            assert!(
                launch_game(game, &config)
                    .unwrap()
                    .wait()
                    .unwrap()
                    .success()
            );
            let captured = std::fs::read_to_string(temp.path().join("args")).unwrap();
            let args: Vec<_> = captured.lines().collect();
            let bench = args.iter().position(|arg| *arg == "-bench").unwrap();
            assert_eq!(args[bench + 1], duration);
            assert_eq!(args.iter().filter(|arg| **arg == "-bench").count(), 1);
            assert_eq!(args.last(), Some(&game));
            let expected_paths: Vec<_> = rom_search_args(&config)
                .into_iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert_eq!(&args[..expected_paths.len()], expected_paths.as_slice());
        }
    }

    #[test]
    #[ignore = "set MAMEUIX_TEST_MAME to an installed MAME executable"]
    fn native_mame_accepts_the_options_of_the_launch_command_line() {
        let executable = std::env::var("MAMEUIX_TEST_MAME").expect("set MAMEUIX_TEST_MAME");
        let mut config = AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Native test MAME".into(),
                path: executable.clone(),
                version: "native".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let misc = &mut config.default_game_properties.miscellaneous;
        misc.exit_after = true;
        misc.crop = true;
        config
            .default_game_properties
            .display
            .use_bilinear_filtering = true;
        let command = build_launch_command("pong", None, &config).unwrap();
        let mut args: Vec<OsString> = command.get_args().map(OsString::from).collect();
        assert_eq!(args.pop(), Some(OsString::from("pong")));
        // A listing verb parses every option and exits without emulating.
        let output = Command::new(&executable)
            .args(&args)
            .args(["-listfull", "pong"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "MAME rejected the launch options: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    #[ignore = "set MAMEUIX_TEST_MAME to an installed MAME executable"]
    fn native_mame_rejected_option_is_reported_with_its_reason() {
        let executable = std::env::var("MAMEUIX_TEST_MAME").expect("set MAMEUIX_TEST_MAME");
        let mut config = AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Native test MAME".into(),
                path: executable,
                version: "native".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        config.default_game_properties.miscellaneous.custom_args =
            "-noreadconfig -mameuix_no_such_option".into();
        let (tx, rx) = mpsc::channel();
        launch_game_monitored("pong", None, &config, move |exit| {
            let _ = tx.send(exit);
        })
        .unwrap();
        let exit = rx
            .recv_timeout(Duration::from_secs(30))
            .expect("MAME must exit and be reported");
        let reason = exit
            .failure_reason()
            .expect("a rejected option must not look like a completed run");
        assert!(
            reason.contains("unknown option: -mameuix_no_such_option"),
            "{reason}"
        );
    }

    #[test]
    #[ignore = "set MAMEUIX_TEST_MAME to an installed MAME executable"]
    fn native_mame_launch_applies_per_game_benchmark_and_exits() {
        let executable = std::env::var("MAMEUIX_TEST_MAME").expect("set MAMEUIX_TEST_MAME");
        let temp = tempfile::tempdir().unwrap();
        let mut config = AppConfig {
            mame_executables: vec![MameExecutable {
                name: "Native test MAME".into(),
                path: executable,
                version: "native".into(),
                ..Default::default()
            }],
            rom_paths: vec![temp.path().join("roms")],
            ini_path: Some(temp.path().join("ini")),
            cfg_path: Some(temp.path().join("cfg")),
            nvram_path: Some(temp.path().join("nvram")),
            input_path: Some(temp.path().join("input")),
            state_path: Some(temp.path().join("state")),
            diff_path: Some(temp.path().join("diff")),
            comment_path: Some(temp.path().join("comment")),
            home_path: Some(temp.path().join("home")),
            ..Default::default()
        };
        for directory in [
            "roms", "ini", "cfg", "nvram", "input", "state", "diff", "comment", "home",
        ] {
            std::fs::create_dir(temp.path().join(directory)).unwrap();
        }
        // Defaults deliberately lack -bench: applying the per-game setting is
        // what makes this real invocation terminate after one emulated second.
        let mut properties = config.default_game_properties.clone();
        properties.miscellaneous.custom_args = "-noreadconfig -bench 1".into();
        config.game_properties.insert("pong".into(), properties);
        let mut child = launch_game("pong", &config).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    assert!(
                        status.success(),
                        "Native MAME benchmark exited with {status}"
                    );
                    break;
                }
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("Native MAME benchmark failed to finish within 20s: {result:?}");
                }
            }
        }
    }
}
