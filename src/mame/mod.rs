mod bgfx;
mod category_loader;
mod launcher;
pub mod rmame;
mod scanner;
mod software_list;

pub use bgfx::{
    BgfxChainInfo, discover_bgfx_chains, discover_bgfx_chains_in_dirs, strip_json_comments,
};
pub use category_loader::{CategoryLoader, CategorySourceMetadata};
pub(crate) use launcher::rom_folders;
pub use launcher::{
    GameSessionEnded, PluginSupport, launch_game, launch_game_watched,
    launch_game_watched_with_repaint, launch_game_with_software, verify_plugin_support,
};
pub use scanner::GameScanner;
pub use software_list::{SoftwareEntry, SoftwareListLoader, SoftwareListSummary};

/// A shell script to stand in for an emulator. Another process writes it, as a
/// file still open for writing anywhere in this one can't be started.
#[cfg(all(test, unix))]
pub(crate) fn write_test_script(path: &std::path::Path, body: &str) {
    use std::io::Write;
    let mut writer = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "cat > \"$1.new\" && chmod 755 \"$1.new\" && mv -f \"$1.new\" \"$1\"",
        ])
        .arg("sh")
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = writer.stdin.take().unwrap();
    input.write_all(b"#!/bin/sh\n").unwrap();
    input.write_all(body.as_bytes()).unwrap();
    drop(input);
    assert!(writer.wait().unwrap().success());
}
