//! Executables that a test writes and then runs.
//!
//! A process that another thread starts holds a copy of every descriptor of this process until it
//! execs. Linux refuses to run a file that is open for writing, so a test that writes an
//! executable itself can then fail with `Text file busy` (ETXTBSY). Here a child process writes
//! the file, so this process never holds a write descriptor on it.

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// Writes `text` to `path` with mode 755.
pub fn write_executable(path: &Path, text: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start the writer of an executable");
    // The pipe closes at the end of this statement, which ends `cat`.
    writer
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(text.as_bytes())
        .expect("send the executable");
    let status = writer.wait().expect("wait for the writer");
    assert!(
        status.success(),
        "writing {} failed: {status}",
        path.display()
    );
}
