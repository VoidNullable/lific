//! Exercise the CLI entry point, including config resolution and database
//! startup. No process here should be able to read a developer's clients.
use std::fs;
use std::path::Path;
use std::process::Command;

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lific"));
    cmd.current_dir(dir)
        .env_remove("LIFIC_URL")
        .env_remove("LIFIC_API_KEY")
        .env_remove("LIFIC_TOKEN")
        .env("LIFIC_CONNECT_HOME", dir)
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("APPDATA", dir)
        .env("XDG_CONFIG_HOME", dir)
        .arg("--config")
        .arg(dir.join("lific.toml"))
        .arg("--db")
        .arg(dir.join("lific.db"))
        .arg("--json");
    cmd
}

fn instance() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let output = command(dir.path())
        .args([
            "init",
            "--no-service",
            "--name",
            "Maya",
            "--auth-mode",
            "login-free",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    dir
}

#[test]
fn preview_never_migrates_or_creates_sidecars_even_when_selection_fails() {
    let dir = instance();
    let path = dir.path();
    let db = path.join("lific.db");
    // Undo migration 084, leaving a database that normal startup would
    // upgrade. Include the file mode in the check: db::open secures it.
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "DROP TRIGGER audit_feature_icon;
             ALTER TABLE features DROP COLUMN emoji;
             DELETE FROM _migrations WHERE version = 84;",
        )
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&db, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let names = || {
        let mut names: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = names();
    let bytes = fs::read(&db).unwrap();
    let mode = fs::metadata(&db).unwrap().permissions();
    for (client, valid) in [("opencode", true), ("unknown-client", false)] {
        let output = command(path)
            .args([
                "connect",
                "--scope",
                "project",
                "--client",
                client,
                "--stdio",
                "--yes",
                "--dry-run",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), valid);
        assert_eq!(names(), before, "created a config, AGENTS.md or a sidecar");
        assert!(fs::read(&db).unwrap() == bytes, "preview changed the DB");
        assert_eq!(fs::metadata(&db).unwrap().permissions(), mode);
    }
}
