//! A written executable can be run at once while other threads start processes.

use std::process::Command;

use olympus_testkit::executable::write_executable;

#[test]
fn runs_at_once_while_other_threads_start_processes() {
    let dir = tempfile::tempdir().expect("dir");
    std::thread::scope(|scope| {
        for thread in 0..8 {
            let dir = dir.path();
            scope.spawn(move || {
                for round in 0..100 {
                    let path = dir.join(format!("{thread}-{round}"));
                    write_executable(&path, "#!/bin/sh\nexit 0\n");
                    let status = Command::new(&path)
                        .status()
                        .unwrap_or_else(|error| panic!("{thread}-{round}: {error}"));
                    assert!(status.success(), "{thread}-{round}: {status}");
                }
            });
        }
    });
}
