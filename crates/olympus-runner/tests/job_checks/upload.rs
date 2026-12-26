//! `olympus-runner report`: candidate code wrote into the workspace, and this container holds
//! the attempt token.

use std::{
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::symlink,
    path::Path,
    sync::{Arc, Mutex},
};

use tempfile::TempDir;

use super::{command, finish, greets, qa_job};

/// Puts something where the report belongs, given the report directory and one outside of it.
type Plant = fn(&Path, &Path);

/// Accepts connections and keeps what they send, so that a test sees whether anything left.
fn listener() -> (String, Arc<Mutex<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let received = Arc::new(Mutex::new(Vec::new()));
    let seen = received.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buffer = [0; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            seen.lock()
                .expect("lock")
                .extend_from_slice(&buffer[..read]);
            let _ = stream.write_all(b"HTTP/1.1 500 No\r\ncontent-length: 0\r\n\r\n");
        }
    });
    (url, received)
}

#[test]
fn linked_report_is_not_uploaded() {
    let secret = "not-a-real-secret-of-the-container";
    let cases: [(&str, Plant); 3] = [
        ("linked file", |report, outside| {
            std::fs::create_dir_all(report).expect("mkdir");
            symlink(
                outside.join("check-report.json"),
                report.join("check-report.json"),
            )
            .expect("link");
        }),
        ("linked directory", |report, outside| {
            symlink(outside, report).expect("link");
        }),
        ("too large", |report, _| {
            std::fs::create_dir_all(report).expect("mkdir");
            let file = std::fs::File::create(report.join("check-report.json")).expect("create");
            file.set_len(8 * 1024 * 1024 + 1).expect("grow");
        }),
    ];
    for (label, plant) in cases {
        let job = qa_job();
        let outside = TempDir::new().expect("outside");
        std::fs::write(outside.path().join("check-report.json"), secret).expect("write");
        plant(&job.dir.path().join("report"), outside.path());
        let envelope = job.envelope(&["true"], &job.tree, 30);
        let token = job.dir.path().join("token");
        std::fs::write(&token, "fake-agent-token-0123456789abcdef").expect("write");
        let (url, received) = listener();
        let args = [
            "report",
            "--envelope",
            &envelope,
            "--workdir",
            job.workdir(),
            "--api-url",
            &url,
            "--token-file",
            token.to_str().expect("utf-8 path"),
        ];
        let output = finish(command(&args).spawn().expect("start the runner"));
        assert!(!output.status.success(), "{label}: {output:?}");
        let logs = String::from_utf8_lossy(&output.stderr);
        assert!(
            !logs.contains("usage:"),
            "{label}: `report` is not a command"
        );
        assert!(received.lock().expect("lock").is_empty(), "{label}: sent");
    }

    // The control: a regular report does leave, so the refusals above are not for another reason.
    let job = qa_job();
    job.report(&[&greets("Passed")], 30);
    let envelope = job.envelope(&["true"], &job.tree, 30);
    let token = job.dir.path().join("token");
    std::fs::write(&token, "fake-agent-token-0123456789abcdef").expect("write");
    let (url, received) = listener();
    let args = [
        "report",
        "--envelope",
        &envelope,
        "--workdir",
        job.workdir(),
        "--api-url",
        &url,
        "--token-file",
        token.to_str().expect("utf-8 path"),
    ];
    finish(command(&args).spawn().expect("start the runner"));
    assert!(!received.lock().expect("lock").is_empty(), "nothing sent");
}
