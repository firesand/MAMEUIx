//! Helpers shared by tests.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Write an executable script at `path`.
///
/// The file is written by a child process, never by this one. A descriptor
/// that this process holds open for writing can be inherited by a child that
/// another test forks at that moment, and until that child calls exec, running
/// the script fails with "Text file busy".
#[cfg(unix)]
pub(crate) fn write_executable_script(path: &Path, contents: &str) {
    let mut writer = Command::new("sh")
        .args(["-c", "cat > \"$0\" && chmod 755 \"$0\""])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(contents.as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}
