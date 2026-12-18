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

#[test]
fn preview_reports_the_lific_edit_without_printing_secrets_or_sibling_settings() {
    let dir = instance();
    let root = dir.path();
    let client = root.join("opencode.json");
    let contents = r#"{
        "theme": "private-setting",
        "mcp": {
            "lific": {"token": "old-canary"},
            "unrelated": {"headers": {"Authorization": "sibling-canary"}}
        }
    }"#;
    fs::write(&client, contents).unwrap();
    fs::create_dir(root.join(".codex")).unwrap();
    fs::write(
        root.join(".codex/config.toml"),
        "secret = malformed-canary!",
    )
    .unwrap();
    let output = command(root)
        .args([
            "connect",
            "--scope",
            "project",
            "--client",
            "opencode",
            "--client",
            "codex",
            "--url",
            "https://user:password-canary@service.example/mcp?key=query-canary",
            "--key",
            "supplied-canary",
            "--dry-run",
        ])
        .output()
        .unwrap();
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains("canary") && !text.contains("private-setting"));
    }
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        !output.status.success(),
        "a malformed client must be visible to scripts"
    );
    assert_eq!(result["url"], "https://service.example/mcp");
    assert_eq!(result["identity"]["kind"], "provided_key");
    assert_eq!(result["scope"], "project");
    assert_eq!(result["transport"], "remote");
    let row = &result["clients"][0];
    assert_eq!(row["action"], "updated");
    assert!(row["key"].is_null());
    let snippet: serde_json::Value =
        serde_json::from_str(row["contents"].as_str().unwrap()).unwrap();
    assert_eq!(snippet["mcp"].as_object().unwrap().len(), 1);
    assert_eq!(snippet["mcp"]["lific"]["url"], result["url"]);
    assert!(
        result["clients"][1]["error"]
            .as_str()
            .unwrap()
            .contains("config.toml")
    );
    assert_eq!(fs::read_to_string(client).unwrap(), contents);
}
