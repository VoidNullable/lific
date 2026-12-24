/// `lific mcp` and the CLI write to the database a running server has open.
/// SQLite before 3.51.3 can corrupt it when two of them write or checkpoint at
/// the same instant: https://sqlite.org/wal.html#walresetbug
#[test]
fn bundled_sqlite_has_the_wal_reset_fix() {
    assert!(
        rusqlite::version_number() >= 3_051_003,
        "bundled SQLite is {}, which can corrupt a database that two processes write to",
        rusqlite::version()
    );
}
