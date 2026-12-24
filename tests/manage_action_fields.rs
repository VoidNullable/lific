//! LIF-587 through the binary: `lific tool call` refuses a check result sent
//! with add_check, writes nothing, and records it through action='record'.

use std::path::Path;
use std::time::Duration;

use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

fn lific(dir: &Path) -> assert_cmd::Command {
    let mut command = cargo_bin_cmd!("lific");
    command
        .current_dir(dir)
        .timeout(Duration::from_secs(20))
        .env("NO_COLOR", "1")
        // Never look up the operator's login token in the system keyring.
        .env("LIFIC_API_KEY", "unused-contract-test-key");
    for name in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "APPDATA",
        "LOCALAPPDATA",
    ] {
        command.env(name, dir);
    }
    command
}

#[test]
fn tool_call_refuses_a_result_on_add_check_and_records_it_with_record() {
    let tmp = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    lific(tmp.path())
        .args(["--json", "init", "--here", "--no-service"])
        .args(["--auth-mode", "login-free", "--name", "Ada"])
        .assert()
        .success();
    let call = |args: &[&str]| lific(tmp.path()).args(["tool", "call"]).args(args).assert();
    call(&[
        "manage_resource",
        "resource_type=project",
        "action=create",
        "name=App",
        "identifier=APP",
    ])
    .success();
    call(&[
        "manage_milestone",
        "action=create",
        "project=APP",
        "title=Pilot",
    ])
    .success();

    let db = rusqlite::Connection::open(tmp.path().join("lific.db")).unwrap();
    let written = || -> (i64, i64, i64, i64) {
        db.query_row(
            "SELECT (SELECT COUNT(*) FROM milestone_checks),
                    (SELECT COUNT(*) FROM milestone_check_results),
                    (SELECT COUNT(*) FROM audit_log),
                    (SELECT COUNT(*) FROM op_keys)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap()
    };
    let before = written();
    let add = [
        "manage_milestone",
        "action=add_check",
        "identifier=APP-MS-1",
        "title=Works",
        "op_key=k1",
    ];
    call(&[&add[..], &["result=passed", "note=Seen"]].concat())
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "action='add_check' does not take result or note, so nothing was changed. \
             For result and note, use action=record.",
        ));
    assert_eq!(written(), before);

    call(&add)
        .success()
        .stdout(predicate::str::contains("Added check APP-MS-1-C1"));
    call(&[
        "manage_milestone",
        "action=record",
        "identifier=APP-MS-1",
        "check=C1",
        "result=passed",
        "note=Seen",
    ])
    .success()
    .stdout(predicate::str::contains("Recorded passed for APP-MS-1-C1"));
    let after = written();
    assert_eq!((after.0, after.1), (before.0 + 1, before.1 + 1));
}
