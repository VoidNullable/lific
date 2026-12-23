use std::process::Command;

/// Runs `start` as far as its runtime. The database's directory does not
/// exist, so a start that gets past the runtime is refused right after it.
fn start_with_worker_threads(value: &str) -> String {
    let dir = tempfile::tempdir().expect("scratch directory");
    let database = dir.path().join("missing").join("lific.db");
    let output = Command::new(env!("CARGO_BIN_EXE_lific"))
        .env("TOKIO_WORKER_THREADS", value)
        .current_dir(dir.path())
        .arg("--db")
        .arg(&database)
        .args(["start", "--init-if-missing"])
        .output()
        .expect("run lific start subprocess");
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn tokio_worker_thread_override_and_validation_are_preserved() {
    for value in ["1", "2"] {
        let stderr = start_with_worker_threads(value);
        assert!(
            stderr.contains("its parent directory"),
            "supported TOKIO_WORKER_THREADS={value} should get past the runtime: {stderr}"
        );
    }

    for value in ["0", "not-a-number"] {
        let stderr = start_with_worker_threads(value);
        assert!(
            stderr.contains("TOKIO_WORKER_THREADS"),
            "Tokio should report the invalid override {value}, got: {stderr}"
        );
    }
}

#[test]
fn commands_that_serve_nothing_start_no_worker_threads() {
    let output = Command::new(env!("CARGO_BIN_EXE_lific"))
        .env("TOKIO_WORKER_THREADS", "0")
        .args(["completion", "bash"])
        .output()
        .expect("run lific completion subprocess");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
