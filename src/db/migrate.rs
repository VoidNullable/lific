use rusqlite::Connection;
use sha2::{Digest, Sha256};
use tracing::info;

/// Migrations are applied in order and tracked in a `_migrations` table.
const MIGRATIONS: &[(i64, &str, &str)] = &[
    (
        1,
        "initial schema",
        include_str!("../../migrations/001_initial.sql"),
    ),
    (
        2,
        "page identifiers",
        include_str!("../../migrations/002_page_identifiers.sql"),
    ),
    (
        3,
        "api keys",
        include_str!("../../migrations/003_api_keys.sql"),
    ),
    (4, "oauth", include_str!("../../migrations/004_oauth.sql")),
    (
        5,
        "users and sessions",
        include_str!("../../migrations/005_users.sql"),
    ),
    (
        6,
        "comments",
        include_str!("../../migrations/006_comments.sql"),
    ),
    (
        7,
        "bot owners",
        include_str!("../../migrations/007_bot_owners.sql"),
    ),
    (
        8,
        "project lead",
        include_str!("../../migrations/008_project_lead.sql"),
    ),
    (
        9,
        "oauth scope",
        include_str!("../../migrations/009_oauth_scope.sql"),
    ),
    (
        10,
        "api key id",
        include_str!("../../migrations/010_api_key_id.sql"),
    ),
    (
        11,
        "default project lead",
        include_str!("../../migrations/011_default_project_lead.sql"),
    ),
    (
        12,
        "page comments",
        include_str!("../../migrations/012_page_comments.sql"),
    ),
    (
        13,
        "page labels",
        include_str!("../../migrations/013_page_labels.sql"),
    ),
    (
        14,
        "oauth user binding",
        include_str!("../../migrations/014_oauth_user_id.sql"),
    ),
    (
        15,
        "module icon",
        include_str!("../../migrations/015_module_icon.sql"),
    ),
    (
        16,
        "page status",
        include_str!("../../migrations/016_page_status.sql"),
    ),
    (
        17,
        "issue activity triggers",
        include_str!("../../migrations/017_issue_activity_triggers.sql"),
    ),
    (
        18,
        "audit log",
        include_str!("../../migrations/018_audit_log.sql"),
    ),
    (19, "plans", include_str!("../../migrations/019_plans.sql")),
    (
        20,
        "plans cascade",
        include_str!("../../migrations/020_plans_cascade.sql"),
    ),
    (
        21,
        "plans audit",
        include_str!("../../migrations/021_plans_audit.sql"),
    ),
    (
        22,
        "page pinned",
        include_str!("../../migrations/022_page_pinned.sql"),
    ),
    (
        23,
        "instance settings",
        include_str!("../../migrations/023_instance_settings.sql"),
    ),
    (
        24,
        "web auto-login",
        include_str!("../../migrations/024_web_auto_login.sql"),
    ),
    (
        25,
        "project sort order",
        include_str!("../../migrations/025_project_sort_order.sql"),
    ),
    (
        26,
        "project members",
        include_str!("../../migrations/026_project_members.sql"),
    ),
    (
        27,
        "authz enforced flag",
        include_str!("../../migrations/027_authz_enforced.sql"),
    ),
    (
        28,
        "project members audit",
        include_str!("../../migrations/028_project_members_audit.sql"),
    ),
    (
        29,
        "saved views",
        include_str!("../../migrations/029_saved_views.sql"),
    ),
    (
        30,
        "oauth device codes",
        include_str!("../../migrations/030_oauth_device_codes.sql"),
    ),
    (
        31,
        "attachments",
        include_str!("../../migrations/031_attachments.sql"),
    ),
    (
        32,
        "comment mentions",
        include_str!("../../migrations/032_comment_mentions.sql"),
    ),
    (
        33,
        "import source markers",
        include_str!("../../migrations/033_import_source.sql"),
    ),
    (
        34,
        "comment search",
        include_str!("../../migrations/034_comment_search.sql"),
    ),
    (
        35,
        "project groups",
        include_str!("../../migrations/035_project_groups.sql"),
    ),
    (
        36,
        "oauth client tool",
        include_str!("../../migrations/036_oauth_client_tool.sql"),
    ),
    (
        37,
        "users tool id",
        include_str!("../../migrations/037_users_tool_id.sql"),
    ),
    (
        38,
        "bot identity unique",
        include_str!("../../migrations/038_bot_identity_unique.sql"),
    ),
    (
        39,
        "project identifier nocase",
        include_str!("../../migrations/039_project_identifier_nocase.sql"),
    ),
    (
        40,
        "user active flag",
        include_str!("../../migrations/040_user_active.sql"),
    ),
    (
        41,
        "attachment metadata",
        include_str!("../../migrations/041_attachment_metadata.sql"),
    ),
    (
        42,
        "attachment search",
        include_str!("../../migrations/042_attachment_search.sql"),
    ),
    (
        43,
        "attachment integrity",
        include_str!("../../migrations/043_attachment_integrity.sql"),
    ),
    (
        44,
        "oauth client indexes",
        include_str!("../../migrations/044_oauth_client_indexes.sql"),
    ),
    (
        45,
        "sync sequence",
        include_str!("../../migrations/045_sync_seq.sql"),
    ),
    (
        46,
        "status transitions",
        include_str!("../../migrations/046_status_transitions.sql"),
    ),
    (
        47,
        "soft delete tombstones",
        include_str!("../../migrations/047_soft_delete.sql"),
    ),
    (
        48,
        "oauth device scope",
        include_str!("../../migrations/048_oauth_device_scope.sql"),
    ),
    (
        49,
        "repo bindings",
        include_str!("../../migrations/049_repo_bindings.sql"),
    ),
    (
        50,
        "project archives",
        include_str!("../../migrations/050_project_archive.sql"),
    ),
    (
        51,
        "public projects",
        include_str!("../../migrations/051_public_projects.sql"),
    ),
    (
        52,
        "user project order",
        include_str!("../../migrations/052_user_project_order.sql"),
    ),
    (
        53,
        "revoke unindexed api keys",
        include_str!("../../migrations/053_revoke_unindexed_api_keys.sql"),
    ),
    (
        54,
        "issue waits",
        include_str!("../../migrations/054_issue_waits.sql"),
    ),
    (
        55,
        "page revisions",
        include_str!("../../migrations/055_page_revisions.sql"),
    ),
    (
        56,
        "comment kind",
        include_str!("../../migrations/056_comment_kind.sql"),
    ),
    (
        57,
        "HWP attachment MIME",
        include_str!("../../migrations/057_hwp_attachment_mime.sql"),
    ),
    (
        58,
        "issue assignees",
        include_str!("../../migrations/058_issue_assignees.sql"),
    ),
    (
        59,
        "archived projects",
        include_str!("../../migrations/059_archived_projects.sql"),
    ),
    (
        60,
        "unescape legacy entities",
        include_str!("../../migrations/060_unescape_legacy_entities.sql"),
    ),
    (
        61,
        "plan steps resolve on cancel",
        include_str!("../../migrations/061_plan_steps_resolve_on_cancel.sql"),
    ),
    (
        62,
        "plans auto complete",
        include_str!("../../migrations/062_plans_auto_complete.sql"),
    ),
    (
        63,
        "page audit diffs",
        include_str!("../../migrations/063_page_audit_diffs.sql"),
    ),
    (
        64,
        "issue aliases",
        include_str!("../../migrations/064_issue_aliases.sql"),
    ),
    (
        65,
        "briefing cursors",
        include_str!("../../migrations/065_briefing_cursors.sql"),
    ),
    (
        66,
        "stale active days",
        include_str!("../../migrations/066_stale_active_days.sql"),
    ),
    (
        67,
        "stale active reset days",
        include_str!("../../migrations/067_stale_active_reset_days.sql"),
    ),
    (
        68,
        "agent reads",
        include_str!("../../migrations/068_agent_reads.sql"),
    ),
    (
        69,
        "upload tickets",
        include_str!("../../migrations/069_upload_tickets.sql"),
    ),
    (
        70,
        "enforce project roles",
        include_str!("../../migrations/070_enforce_project_roles.sql"),
    ),
    (
        71,
        "number high water",
        include_str!("../../migrations/071_number_high_water.sql"),
    ),
    (
        72,
        "decision comments",
        include_str!("../../migrations/072_decision_comments.sql"),
    ),
    (
        73,
        "op keys",
        include_str!("../../migrations/073_op_keys.sql"),
    ),
    (
        74,
        "issue claims",
        include_str!("../../migrations/074_issue_claims.sql"),
    ),
    (
        75,
        "project conventions",
        include_str!("../../migrations/075_project_conventions.sql"),
    ),
    (
        77,
        "database identity",
        include_str!("../../migrations/077_database_identity.sql"),
    ),
    (
        78,
        "project folders",
        include_str!("../../migrations/078_project_folders.sql"),
    ),
    (
        79,
        "webhook subscriptions and deliveries",
        include_str!("../../migrations/079_webhooks.sql"),
    ),
    (
        80,
        "features",
        include_str!("../../migrations/080_features.sql"),
    ),
    (
        81,
        "milestones",
        include_str!("../../migrations/081_milestones.sql"),
    ),
    (
        82,
        "milestone checks",
        include_str!("../../migrations/082_milestone_checks.sql"),
    ),
    (
        83,
        "feature attachments",
        include_str!("../../migrations/083_feature_attachments.sql"),
    ),
    (
        84,
        "feature icons",
        include_str!("../../migrations/084_feature_icons.sql"),
    ),
    (
        85,
        "per-user dock pins",
        include_str!("../../migrations/085_dock_pins.sql"),
    ),
    (
        86,
        "search row lookup",
        include_str!("../../migrations/086_search_row_lookup.sql"),
    ),
    (
        87,
        "status history index",
        include_str!("../../migrations/087_status_history_index.sql"),
    ),
    (
        88,
        "comment time index",
        include_str!("../../migrations/088_comment_time_index.sql"),
    ),
    (
        89,
        "uploaded icons",
        include_str!("../../migrations/089_icons.sql"),
    ),
];

/// The migration whose data step runs in Rust: it rewrites stored page
/// content edits into line diffs (`page_audit::compact`), which SQL alone
/// cannot compute.
const PAGE_AUDIT_DIFF_MIGRATION: i64 = 63;

/// Migrations that rebuild a table other tables reference by foreign key.
///
/// SQLite cannot change a column's collating sequence in place, so those
/// migrations drop and recreate the table. Two connection pragmas have to be
/// set around the rebuild, and neither can be set from inside the migration
/// file itself:
///
/// * `foreign_keys = OFF` — the pragma is a silent no-op inside a transaction
///   (and the migration runs in a savepoint). Without it, `DROP TABLE parent`
///   performs an implicit `DELETE FROM` that fires `ON DELETE CASCADE` and
///   takes every child row with it.
/// * `legacy_alter_table = ON` — otherwise `ALTER TABLE x RENAME TO parent`
///   reparses every trigger in the schema and fails with "error in trigger
///   audit_issues_insert: no such table: main.projects", since the old table
///   is already gone by then. Legacy mode also leaves child `REFERENCES`
///   clauses alone, which is what we want: ids are preserved verbatim.
///
/// This is the standard SQLite table-rebuild procedure. Both pragmas are
/// silent no-ops inside a transaction, and `run` serializes the whole batch
/// under one `BEGIN IMMEDIATE` (see below), so when a rebuild migration is
/// pending the pragmas are set on the connection *before* that transaction
/// and hold for the entire batch. Each migration still runs inside its own
/// savepoint, the rebuild verifies itself with `PRAGMA foreign_key_check`
/// before its savepoint releases, and `run_inner` repeats the check
/// batch-wide before commit to cover every other migration that ran while
/// enforcement was off.
const FK_REBUILD_MIGRATIONS: &[i64] = &[39, 43, 50, 57, 72];

/// Highest migration version this binary knows how to apply. Used by
/// `lific dump`/`restore` (LIF-266) to stamp and gate archives on schema
/// compatibility: an archive whose `schema_version` exceeds this was created
/// by a newer Lific and must not be restored onto an older binary.
pub fn latest_version() -> i64 {
    MIGRATIONS.iter().map(|(v, _, _)| *v).max().unwrap_or(0)
}

/// Integrity digest of a migration's SQL, as stored in `_migrations.checksum`.
///
/// SHA-256 over the migration text with `\r\n` folded to `\n`. The
/// normalization matters because `include_str!` embeds the file's bytes
/// verbatim: a checkout with CRLF line endings (Windows, or `core.autocrlf`)
/// would otherwise produce a different digest for byte-identical SQL and make
/// the same database fail verification depending on which machine built the
/// binary. This is an integrity check against accidentally edited history, not
/// a defense against an attacker who already controls the database file.
fn checksum(sql: &str) -> String {
    // Every open hashes every migration, and looking for the pair costs more
    // than the hash. No file that needs folding is without a `\r`.
    let normalized = if sql.contains('\r') {
        std::borrow::Cow::Owned(sql.replace("\r\n", "\n"))
    } else {
        std::borrow::Cow::Borrowed(sql)
    };
    format!("{:x}", Sha256::digest(normalized.as_bytes()))
}

/// Short form used in operator-facing messages; the full 64 hex characters
/// carry no extra meaning for a human comparing two values.
fn short(digest: &str) -> &str {
    &digest[..digest.len().min(12)]
}

/// Whether this database carries exactly the migrations compiled into this
/// binary, unedited. Only reads, so opening an up-to-date database neither
/// takes the write lock nor waits for it. Every other answer, an error
/// included, is `false` and leaves the verdict to the full run.
fn is_current(conn: &Connection) -> bool {
    let applied = || -> rusqlite::Result<Vec<(i64, Option<String>)>> {
        conn.prepare("SELECT version, checksum FROM _migrations ORDER BY version")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    };
    applied().is_ok_and(|applied| {
        applied.len() == MIGRATIONS.len()
            && applied
                .iter()
                .zip(MIGRATIONS)
                .all(|((version, stored), (known, _, sql))| {
                    version == known && stored.as_deref() == Some(checksum(sql).as_str())
                })
    })
}

/// Ensure the migrations table exists and apply any pending migrations.
pub fn run(conn: &Connection) -> Result<(), crate::error::LificError> {
    if is_current(conn) {
        return Ok(());
    }
    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM _migrations",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let needs_fk_rebuild = MIGRATIONS.iter().any(|(version, _, _)| {
        *version > current_version && FK_REBUILD_MIGRATIONS.contains(version)
    });

    // SQLite ignores PRAGMA foreign_keys changes inside a transaction, so
    // when the batch includes an FK-rebuild migration the connection has to
    // be configured before the serializing transaction below begins. See
    // `FK_REBUILD_MIGRATIONS` for why the rebuild needs these, and note the
    // batch-wide `foreign_key_check` in `run_inner` that compensates for the
    // widened enforcement-off window.
    if needs_fk_rebuild {
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             PRAGMA legacy_alter_table = ON;",
        )?;
    }

    // Serialize migration discovery and application across processes. Without
    // an IMMEDIATE transaction, two fresh connections can observe the same
    // version and both execute the next migration, racing on the migrations
    // table (notably on Windows where test/process startup is more concurrent).
    let transaction_result: Result<(), crate::error::LificError> =
        match conn.execute_batch("BEGIN IMMEDIATE") {
            Ok(()) => match run_inner(conn, needs_fk_rebuild) {
                Ok(()) => conn.execute_batch("COMMIT").map_err(Into::into),
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(error)
                }
            },
            Err(error) => Err(error.into()),
        };

    if needs_fk_rebuild {
        let restore_result = conn
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 PRAGMA legacy_alter_table = OFF;",
            )
            .map_err(Into::into);
        match transaction_result {
            Ok(()) => restore_result,
            Err(error) => {
                let _ = restore_result;
                Err(error)
            }
        }
    } else {
        transaction_result
    }
}

/// Returns true when `PRAGMA foreign_key_check` reports at least one
/// dangling reference. Works inside a transaction (unlike toggling
/// `PRAGMA foreign_keys` itself).
fn has_fk_violations(conn: &Connection) -> Result<bool, crate::error::LificError> {
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let mut rows = stmt.query([])?;
    Ok(rows.next()?.is_some())
}

fn run_inner(conn: &Connection, fk_off: bool) -> Result<(), crate::error::LificError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _migrations (
            version    INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            applied_at TEXT NOT NULL DEFAULT (datetime('now')),
            checksum   TEXT
        );",
    )?;

    // `checksum` post-dates the table, so a database created by an older
    // Lific has the three-column shape and `CREATE TABLE IF NOT EXISTS` above
    // was a no-op for it. Add the column in place; rows keep NULL until the
    // backfill below stamps them.
    let has_checksum: i64 = conn.query_row(
        "SELECT count(*) FROM pragma_table_info('_migrations') WHERE name = 'checksum'",
        [],
        |row| row.get(0),
    )?;
    if has_checksum == 0 {
        conn.execute_batch("ALTER TABLE _migrations ADD COLUMN checksum TEXT;")?;
    }

    let current_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM _migrations",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    // LIF-404: refuse to run against a schema this binary does not know.
    // Deploys swap the binary in place over a live database, so rolling back
    // to an older release points old code at a newer schema. Every migration
    // is already stamped, so the loop below is a no-op and the instance comes
    // up serving (and writing) a schema it was never compiled against.
    let latest = latest_version();
    if current_version > latest {
        return Err(crate::error::LificError::Internal(format!(
            "database schema version {current_version} is newer than this binary supports \
             (it knows migrations up to version {latest}). The database was written by a \
             newer Lific; running this binary against it would read and write an \
             unsupported schema. Use a Lific binary whose schema version is {current_version} \
             or higher, or restore a backup taken before the upgrade."
        )));
    }

    verify_checksums(conn)?;

    for &(version, name, sql) in MIGRATIONS {
        if version > current_version {
            info!(version, name, "applying migration");
            let sp = format!("migrate_v{version}");
            crate::db::queries::savepoint(conn, &sp, || {
                let triggers = if matches!(version, 50 | 72) {
                    suspend_triggers(conn)?
                } else {
                    Vec::new()
                };
                conn.execute_batch(sql)?;
                for sql in triggers {
                    conn.execute_batch(&sql)?;
                }
                if version == PAGE_AUDIT_DIFF_MIGRATION {
                    let rewritten = crate::db::page_audit::compact(conn, None, 0)?;
                    info!(rewritten, "page content audit rows stored as diffs");
                }
                // A rebuild migration ran with enforcement off (see `run`);
                // check it here so an orphaning bug rolls back just this
                // savepoint with an error naming the migration.
                if FK_REBUILD_MIGRATIONS.contains(&version) && has_fk_violations(conn)? {
                    return Err(crate::error::LificError::Internal(format!(
                        "migration {version} ({name}) left dangling foreign key references"
                    )));
                }
                conn.execute(
                    "INSERT INTO _migrations (version, name, checksum) VALUES (?1, ?2, ?3)",
                    rusqlite::params![version, name, checksum(sql)],
                )?;
                Ok(())
            })?;
        }
    }

    // When a rebuild was pending, *every* migration in this batch ran with
    // foreign-key enforcement off, not just the rebuild (the pragma cannot
    // be toggled inside the serializing transaction). The rebuild checked
    // itself above; this sweep catches any other migration that would have
    // violated a constraint, before the batch commits.
    if fk_off && has_fk_violations(conn)? {
        return Err(crate::error::LificError::Internal(
            "migrations left dangling foreign key references".to_string(),
        ));
    }

    if current_version == 0 {
        info!(
            total = MIGRATIONS.len(),
            "database initialized with all migrations"
        );
    } else {
        let applied = MIGRATIONS
            .iter()
            .filter(|(v, _, _)| *v > current_version)
            .count();
        if applied > 0 {
            info!(applied, "new migrations applied");
        }
    }

    Ok(())
}

/// Check every already-applied migration against the SQL compiled into this
/// binary (LIF-415).
///
/// Migration files are history: once applied, their text describes what a
/// database actually went through. Editing one after the fact used to be
/// invisible, because the version is stamped, so the runner skips it and the
/// database quietly diverges from what the source tree claims it is. Storing a
/// digest turns that into a startup failure instead.
///
/// Rows whose checksum is NULL (every row in a database created before the
/// column existed) are backfilled with the current hash rather than treated as
/// a mismatch: there is nothing to compare against, and failing every existing
/// deployment on upgrade would be worse than starting the guarantee from here.
/// Rows for versions this binary doesn't carry are left alone; the
/// downgrade guard in `run` has already rejected the case that matters.
fn verify_checksums(conn: &Connection) -> Result<(), crate::error::LificError> {
    let applied: Vec<(i64, String, Option<String>)> = {
        let mut stmt = conn.prepare("SELECT version, name, checksum FROM _migrations")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let mut backfilled = 0usize;
    for (version, name, stored) in applied {
        let Some(&(_, _, sql)) = MIGRATIONS.iter().find(|(v, _, _)| *v == version) else {
            continue;
        };
        let expected = checksum(sql);
        match stored {
            None => {
                conn.execute(
                    "UPDATE _migrations SET checksum = ?1 WHERE version = ?2",
                    rusqlite::params![expected, version],
                )?;
                backfilled += 1;
            }
            Some(stored) if stored != expected => {
                return Err(crate::error::LificError::Internal(format!(
                    "migration {version} ({name}) has changed since it was applied to this \
                     database: recorded checksum {}, this binary's copy hashes to {}. Applied \
                     migrations are history and must not be edited. Add a new migration \
                     instead, or restore the original file.",
                    short(&stored),
                    short(&expected),
                )));
            }
            Some(_) => {}
        }
    }

    if backfilled > 0 {
        info!(
            backfilled,
            "recorded checksums for migrations applied before checksums existed"
        );
    }

    Ok(())
}

/// Only trusted destination schema is suspended, inside a write transaction.
/// Rollback restores the DDL too. Never call this with archive-supplied SQL.
pub(crate) fn suspend_triggers(conn: &Connection) -> Result<Vec<String>, crate::error::LificError> {
    let mut statement = conn.prepare(
        "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' AND sql IS NOT NULL ORDER BY rowid",
    )?;
    let triggers = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (name, _) in &triggers {
        conn.execute_batch(&format!("DROP TRIGGER \"{}\"", name.replace('"', "\"\"")))?;
    }
    Ok(triggers.into_iter().map(|(_, sql)| sql).collect())
}

/// Bring `conn` to the state a real instance is in just before migration
/// `stop`: every earlier migration applied and stamped, as an older Lific left
/// it. Upgrade tests build their fixtures on top of this.
#[cfg(test)]
pub(crate) fn apply_up_to(conn: &Connection, stop: i64) {
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn.execute_batch(
        "CREATE TABLE _migrations (
            version    INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )
    .unwrap();
    // A table-rebuild migration needs the same two connection pragmas the
    // real runner sets around it (see `FK_REBUILD_MIGRATIONS`); without
    // them the rebuild fails outright, so a fixture that stops past one
    // has to reproduce them.
    let rebuilds = FK_REBUILD_MIGRATIONS.iter().any(|version| *version < stop);
    if rebuilds {
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             PRAGMA legacy_alter_table = ON;",
        )
        .unwrap();
    }
    for &(version, name, sql) in MIGRATIONS {
        if version >= stop {
            break;
        }
        let triggers = if matches!(version, 50 | 72) {
            suspend_triggers(conn).unwrap()
        } else {
            Vec::new()
        };
        conn.execute_batch(sql)
            .unwrap_or_else(|e| panic!("migration {version} ({name}): {e}"));
        for sql in triggers {
            conn.execute_batch(&sql).unwrap();
        }
        if version == PAGE_AUDIT_DIFF_MIGRATION {
            crate::db::page_audit::compact(conn, None, 0).unwrap();
        }
        conn.execute(
            "INSERT INTO _migrations (version, name) VALUES (?1, ?2)",
            rusqlite::params![version, name],
        )
        .unwrap();
    }
    if rebuilds {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA legacy_alter_table = OFF;",
        )
        .unwrap();
    }
}

/// The pre-3.0 shape migration 070 upgrades: two projects, a lead with no
/// membership row, someone who wrote issues, a commenter, a connected
/// tool whose work counts for its owner, an outsider, a deactivated user
/// and an admin. `enforced` is the old `authz_enforced` value.
#[cfg(test)]
pub(crate) fn seed_pre_enforcement_instance(conn: &Connection, enforced: bool) {
    conn.execute(
        "INSERT INTO instance_settings (id, allow_signup, authz_enforced) VALUES (1, 0, ?1)",
        [enforced],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, email, password_hash, display_name, is_admin, is_bot, owner_id, is_active)
         VALUES (1, 'admin',     'admin@t.local',  'x', 'Admin',  1, 0, NULL, 1),
                (2, 'lead',      'lead@t.local',   'x', 'Lead',   0, 0, NULL, 1),
                (3, 'author',    'author@t.local', 'x', 'Author', 0, 0, NULL, 1),
                (4, 'talker',    'talk@t.local',   'x', 'Talker', 0, 0, NULL, 1),
                (5, 'owner',     'owner@t.local',  'x', 'Owner',  0, 0, NULL, 1),
                (6, 'tool-owner','tool@t.local',   'x', 'Tool',   0, 1, 5,    1),
                (7, 'outsider',  'out@t.local',    'x', 'Out',    0, 0, NULL, 1),
                (8, 'gone',      'gone@t.local',   'x', 'Gone',   0, 0, NULL, 0),
                (9, 'watcher',   'watch@t.local',  'x', 'Watch',  0, 0, NULL, 1);
         INSERT INTO projects (id, name, identifier, lead_user_id)
         VALUES (10, 'Legacy', 'LEG', 2), (11, 'Other', 'OTH', NULL);
         INSERT INTO project_members (project_id, user_id, role) VALUES (10, 9, 'viewer');
         INSERT INTO issues (id, project_id, sequence, title) VALUES (100, 10, 1, 'Old work');
         INSERT INTO comments (issue_id, user_id, content) VALUES (100, 4, 'a remark');
         INSERT INTO audit_log (actor_user_id, transport, entity_type, entity_id, project_id, action)
         VALUES (3, 'web', 'issue', 100, 10, 'create'),
                (6, 'mcp', 'page', 1, 10, 'create'),
                (9, 'web', 'issue', 100, 10, 'update'),
                (1, 'web', 'issue', 100, 11, 'create');",
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database in the exact state a real instance is in just before
    /// migration `stop`: every earlier migration applied and stamped. The
    /// pool helpers (`db::open_memory`) always run the full set, so this is
    /// the only way to exercise an upgrade path's data handling.
    pub(super) fn migrated_up_to(stop: i64) -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory db");
        super::apply_up_to(&conn, stop);
        conn
    }

    /// A fresh in-memory database with every migration applied by `run`
    /// itself, which is the state a real instance boots into.
    fn fully_migrated() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory db");
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        run(&conn).expect("initial migration");
        conn
    }

    fn roles(conn: &Connection) -> Vec<(i64, i64, String)> {
        let mut stmt = conn
            .prepare("SELECT project_id, user_id, role FROM project_members ORDER BY 1, 2")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn losses(conn: &Connection) -> Vec<(i64, i64)> {
        let mut stmt = conn
            .prepare("SELECT user_id, project_id FROM authz_upgrade_losses ORDER BY 1, 2")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
        conn.query_row(
            "SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2",
            [table, column],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            > 0
    }

    #[test]
    fn legacy_upgrade_seeds_roles_from_evidence_and_records_who_lost_access() {
        let conn = migrated_up_to(70);
        super::seed_pre_enforcement_instance(&conn, false);
        run(&conn).unwrap();

        assert!(!has_column(&conn, "instance_settings", "authz_enforced"));
        let lead = |u: i64| (10, u, "lead".to_string());
        let maintainer = |u: i64| (10, u, "maintainer".to_string());
        assert_eq!(
            roles(&conn),
            vec![
                lead(2),
                maintainer(3),
                maintainer(4),
                // The tool's page counts for its owner; the tool needs no row.
                maintainer(5),
                // An explicit role someone chose is left alone.
                (10, 9, "viewer".to_string()),
            ]
        );
        // The outsider loses both projects; everyone else loses the project
        // they never wrote in. Admins, tools and deactivated users are absent.
        assert_eq!(
            losses(&conn),
            vec![
                (2, 11),
                (3, 11),
                (4, 11),
                (5, 11),
                (7, 10),
                (7, 11),
                (9, 11)
            ]
        );
    }

    #[test]
    fn an_upgrade_of_a_lead_with_a_lesser_row_makes_them_lead() {
        let conn = migrated_up_to(70);
        super::seed_pre_enforcement_instance(&conn, false);
        conn.execute(
            "INSERT INTO project_members (project_id, user_id, role) VALUES (10, 2, 'viewer')",
            [],
        )
        .unwrap();
        run(&conn).unwrap();
        assert!(roles(&conn).contains(&(10, 2, "lead".to_string())));
    }

    #[test]
    fn an_instance_that_already_enforced_roles_upgrades_untouched() {
        let conn = migrated_up_to(70);
        super::seed_pre_enforcement_instance(&conn, true);
        run(&conn).unwrap();

        assert!(!has_column(&conn, "instance_settings", "authz_enforced"));
        assert_eq!(roles(&conn), vec![(10, 9, "viewer".to_string())]);
        assert!(losses(&conn).is_empty());
    }

    #[test]
    fn number_high_water_upgrade_seeds_tombstones_aliases_and_each_scope() {
        let conn = migrated_up_to(71);
        conn.execute_batch(
            "INSERT INTO projects(id, name, identifier) VALUES (1, 'One', 'ONE'), (2, 'Empty', 'EMPTY');
             INSERT INTO issues(id, project_id, sequence, title) VALUES (1, 1, 3, 'Last issue');
             INSERT INTO issue_aliases(project_id, sequence, issue_id, seq) VALUES (1, 8, 1, 1);
             INSERT INTO pages(project_id, sequence, title) VALUES (1, 5, 'Last page'), (NULL, 7, 'Workspace');
             INSERT INTO plans(project_id, sequence, title) VALUES (1, 6, 'Last plan');
             UPDATE issues SET deleted_at = '2000-01-01';
             UPDATE pages SET deleted_at = '2000-01-01';",
        ).unwrap();
        run(&conn).unwrap();
        crate::db::queries::trash::purge_tombstones(&conn, 30).unwrap();
        conn.execute("DELETE FROM plans", []).unwrap();
        use crate::db::queries::number_sequences::{Entity, next};
        assert_eq!(next(&conn, Some(1), Entity::Issue).unwrap(), 9);
        assert_eq!(next(&conn, Some(1), Entity::Page).unwrap(), 6);
        assert_eq!(next(&conn, Some(1), Entity::Plan).unwrap(), 7);
        assert_eq!(next(&conn, None, Entity::Page).unwrap(), 8);
        assert_eq!(next(&conn, Some(2), Entity::Issue).unwrap(), 1);
        run(&conn).unwrap();
        assert_eq!(next(&conn, Some(1), Entity::Issue).unwrap(), 10);
    }

    #[test]
    fn features_upgrade_adds_nothing_to_existing_work() {
        use crate::db::models::*;
        use crate::db::queries;

        let conn = migrated_up_to(80);
        conn.execute_batch(
            "INSERT INTO projects(id, name, identifier) VALUES (1, 'Shop', 'SHOP');
             INSERT INTO modules(id, project_id, name) VALUES (5, 1, 'Billing');
             INSERT INTO issues(id, project_id, sequence, title, module_id, status, sort_order)
             VALUES (10, 1, 1, 'Retry pays twice', 5, 'todo', 2.0),
                    (11, 1, 2, 'Blocker', NULL, 'active', 1.0);
             INSERT INTO issue_relations(source_id, target_id, relation_type) VALUES (11, 10, 'blocks');
             INSERT INTO plans(id, project_id, sequence, title) VALUES (20, 1, 1, 'Safe retries');
             INSERT INTO plan_steps(plan_id, title, issue_id) VALUES (20, 'Reuse the ID', 10);",
        )
        .unwrap();
        let snapshot = |conn: &Connection| -> Vec<String> {
            conn.prepare(
                "SELECT 'issue ' || id || ' ' || title || ' ' || status || ' ' || COALESCE(module_id, '-')
                        || ' ' || sort_order || ' ' || updated_at FROM issues
                 UNION ALL SELECT 'plan ' || id || ' ' || status || ' ' || updated_at FROM plans
                 UNION ALL SELECT 'step ' || id || ' ' || issue_id || ' ' || done FROM plan_steps
                 UNION ALL SELECT 'rel ' || source_id || ' ' || target_id || ' ' || relation_type FROM issue_relations
                 ORDER BY 1",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
        };
        let before = snapshot(&conn);

        run(&conn).expect("features migration");

        assert_eq!(snapshot(&conn), before);
        let features: i64 = conn
            .query_row(
                "SELECT (SELECT count(*) FROM features) + (SELECT count(*) FROM feature_issues)
                      + (SELECT count(*) FROM feature_plans)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(features, 0, "an upgrade seeds no features");
        let marks: (i64, i64, i64) = conn
            .query_row(
                "SELECT issues, plans, features FROM project_number_sequences WHERE project_id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(marks, (2, 1, 0));
        assert!(!has_fk_violations(&conn).unwrap());

        // The ordinary workflow after the upgrade: file and close an issue.
        let filed = queries::create_issue(
            &conn,
            &CreateIssue {
                project_id: 1,
                title: "One-off fix".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(filed.identifier, "SHOP-3");
        let closed = queries::update_issue(
            &conn,
            filed.id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(closed.status, Status::Done);
        assert_eq!(
            queries::get_issue(&conn, 10).unwrap().blocked_by,
            ["SHOP-2"]
        );

        let feature = queries::features::create_feature(
            &conn,
            &CreateFeature {
                project_id: 1,
                title: "Refunds".into(),
                emoji: None,
                description: String::new(),
                module_id: Some(5),
                issue_ids: vec![10],
                plan_ids: vec![20],
            },
        )
        .unwrap();
        assert_eq!(feature.identifier, "SHOP-FEAT-1");
    }

    #[test]
    fn milestones_upgrade_adds_nothing_to_existing_work() {
        use crate::db::models::*;
        use crate::db::queries;

        let conn = migrated_up_to(81);
        conn.execute_batch(
            "INSERT INTO projects(id, name, identifier) VALUES (1, 'Shop', 'SHOP');
             INSERT INTO issues(id, project_id, sequence, title, status, sort_order)
             VALUES (10, 1, 1, 'Retry pays twice', 'todo', 2.0),
                    (11, 1, 2, 'Blocker', 'active', 1.0);
             INSERT INTO issue_relations(source_id, target_id, relation_type) VALUES (11, 10, 'blocks');
             INSERT INTO plans(id, project_id, sequence, title) VALUES (20, 1, 1, 'Safe retries');
             INSERT INTO plan_steps(plan_id, title, issue_id) VALUES (20, 'Reuse the ID', 10);
             INSERT INTO features(id, project_id, sequence, title) VALUES (30, 1, 1, 'Refunds');
             INSERT INTO feature_issues(feature_id, issue_id) VALUES (30, 10);",
        )
        .unwrap();
        let snapshot = |conn: &Connection| -> Vec<String> {
            conn.prepare(
                "SELECT 'issue ' || id || ' ' || title || ' ' || status || ' ' || sort_order
                        || ' ' || updated_at FROM issues
                 UNION ALL SELECT 'plan ' || id || ' ' || status || ' ' || updated_at FROM plans
                 UNION ALL SELECT 'step ' || id || ' ' || issue_id || ' ' || done FROM plan_steps
                 UNION ALL SELECT 'feature ' || id || ' ' || updated_at FROM features
                 UNION ALL SELECT 'link ' || feature_id || ' ' || issue_id FROM feature_issues
                 UNION ALL SELECT 'rel ' || source_id || ' ' || target_id || ' ' || relation_type FROM issue_relations
                 ORDER BY 1",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
        };
        let before = snapshot(&conn);

        run(&conn).expect("milestones migration");

        assert_eq!(snapshot(&conn), before);
        let seeded: i64 = conn
            .query_row(
                "SELECT (SELECT count(*) FROM milestones) + (SELECT count(*) FROM milestone_issues)
                      + (SELECT count(*) FROM milestone_baseline)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(seeded, 0, "an upgrade seeds no milestones");
        let mark: i64 = conn
            .query_row(
                "SELECT milestones FROM project_number_sequences WHERE project_id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(mark, 0);
        assert!(!has_fk_violations(&conn).unwrap());

        let filed = queries::create_issue(
            &conn,
            &CreateIssue {
                project_id: 1,
                title: "One-off fix".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(filed.identifier, "SHOP-3");
        let closed = queries::update_issue(
            &conn,
            filed.id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(closed.status, Status::Done);
        assert_eq!(
            queries::get_issue(&conn, 10).unwrap().blocked_by,
            ["SHOP-2"]
        );

        let pilot = queries::milestones::create_milestone(
            &conn,
            &CreateMilestone {
                project_id: 1,
                title: "Pilot".into(),
                goal: String::new(),
                start_date: None,
                target_date: None,
                issue_ids: vec![],
                plan_ids: vec![20],
                feature_ids: vec![30],
                checks: vec![],
            },
        )
        .unwrap();
        assert_eq!(pilot.identifier, "SHOP-MS-1");
        assert_eq!(pilot.figures.scope, 1);
        assert_eq!(pilot.figures.blocked, 1);
    }

    #[test]
    fn api_key_upgrade_revokes_only_rows_without_an_indexed_id() {
        let conn = migrated_up_to(53);
        conn.execute_batch(
            "INSERT INTO api_keys(name,key_hash,key_id) VALUES
                ('legacy-null','legacy-hash',NULL),
                ('indexed','legacy-hash','0123456789abcdef0123456789abcdef');",
        )
        .unwrap();

        run(&conn).expect("API-key retirement migration");

        let revoked: bool = conn
            .query_row(
                "SELECT revoked FROM api_keys WHERE name = 'legacy-null'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let indexed_revoked: bool = conn
            .query_row(
                "SELECT revoked FROM api_keys WHERE name = 'indexed'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(revoked, "unindexed legacy keys must be rotated");
        assert!(
            !indexed_revoked,
            "indexed keys remain eligible for migration"
        );
    }

    #[test]
    fn dock_upgrade_leaves_existing_accounts_unset_and_cascades_deletions() {
        let conn = migrated_up_to(85);
        conn.execute_batch(
            "INSERT INTO users(id,username,email,password_hash) VALUES
                (1,'alice','alice@test','hash'), (2,'bob','bob@test','hash');
             INSERT INTO projects(id,name,identifier) VALUES (1,'One','ONE'), (2,'Two','TWO');
             INSERT INTO user_project_order(user_id,project_id,sort_order) VALUES (1,2,0);",
        )
        .unwrap();
        run(&conn).unwrap();
        assert_eq!(count(&conn, "SELECT count(*) FROM user_docks"), 0);
        assert_eq!(count(&conn, "SELECT count(*) FROM user_project_order"), 1);

        conn.execute_batch(
            "INSERT INTO user_docks(user_id) VALUES (1), (2);
             INSERT INTO user_dock_pins(user_id,project_id,sort_order) VALUES
                (1,1,0), (2,1,1), (2,2,0);
             DELETE FROM projects WHERE id = 1;
             DELETE FROM users WHERE id = 2;",
        )
        .unwrap();
        run(&conn).unwrap();
        assert_eq!(count(&conn, "SELECT count(*) FROM user_dock_pins"), 0);
        assert_eq!(count(&conn, "SELECT count(*) FROM user_docks"), 1);
        assert_eq!(count(&conn, "SELECT user_id FROM user_docks"), 1);
        assert!(!has_fk_violations(&conn).unwrap());
    }

    #[test]
    fn project_folders_upgrade_keeps_folders_above_loose_projects() {
        let conn = migrated_up_to(77);
        conn.execute_batch(
            "INSERT INTO users(id,username,email,password_hash) VALUES
                (1,'alice','alice@test','hash'), (2,'bob','bob@test','hash');
             INSERT INTO projects(id,name,identifier,sort_order) VALUES
                (1,'One','ONE',0), (2,'Two','TWO',1), (3,'Three','THREE',2);
             INSERT INTO project_groups(id,user_id,name,sort_order) VALUES
                (10,1,'Work',0), (11,1,'Side',1), (12,2,'Bobs',3),
                (20,2,'Late',2), (21,2,'Early',0), (22,2,'Middle',1);
             INSERT INTO project_group_items(group_id,project_id) VALUES (10,3), (10,2);
             INSERT INTO user_project_order(user_id,project_id,sort_order) VALUES
                (1,3,0), (1,2,1), (1,1,2);",
        )
        .unwrap();
        run(&conn).unwrap();
        use crate::db::models::SidebarItem::{Folder, Project};
        use crate::db::queries::project_groups::layout;
        let alice = layout(&conn, 1, &None).unwrap();
        assert_eq!(
            alice.root,
            [Folder { id: 10 }, Folder { id: 11 }, Project { id: 1 }]
        );
        assert_eq!(
            alice.groups[0].items,
            [Project { id: 3 }, Project { id: 2 }]
        );
        assert!(alice.groups.iter().all(|g| g.parent_id.is_none()));
        let bob = layout(&conn, 2, &None).unwrap();
        // Rank order differs from id order: the shift must keep rank order.
        assert_eq!(
            bob.root,
            [
                Folder { id: 21 },
                Folder { id: 22 },
                Folder { id: 20 },
                Folder { id: 12 },
                Project { id: 1 },
                Project { id: 2 },
                Project { id: 3 }
            ]
        );
        // A deleted parent drops its children to the top level, never with it.
        conn.execute("UPDATE project_groups SET parent_id = 10 WHERE id = 11", [])
            .unwrap();
        conn.execute("DELETE FROM project_groups WHERE id = 10", [])
            .unwrap();
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM project_groups WHERE id = 11 AND parent_id IS NULL"
            ),
            1
        );
        assert!(!has_fk_violations(&conn).unwrap());
    }

    #[test]
    fn user_project_order_upgrade_keeps_legacy_fallback_and_lazily_backfills_on_reorder() {
        let conn = migrated_up_to(52);
        conn.execute_batch(
            "INSERT INTO users(id,username,email,password_hash) VALUES
                (1,'alice','alice@test','hash'), (2,'bob','bob@test','hash');
             INSERT INTO projects(id,name,identifier,sort_order) VALUES
                (1,'Same','ONE',5), (2,'Same','TWO',5), (3,'First','THREE',0);",
        )
        .unwrap();
        run(&conn).unwrap();
        use crate::db::queries::{list_projects_for_user, reorder_projects};
        let ids = |projects: Vec<crate::db::models::Project>| {
            projects.into_iter().map(|p| p.id).collect::<Vec<_>>()
        };
        assert_eq!(count(&conn, "SELECT count(*) FROM user_project_order"), 0);
        assert_eq!(ids(list_projects_for_user(&conn, 1).unwrap()), [3, 1, 2]);
        assert_eq!(ids(list_projects_for_user(&conn, 2).unwrap()), [3, 1, 2]);
        reorder_projects(&conn, 1, &[2], &None).unwrap();
        assert_eq!(ids(list_projects_for_user(&conn, 1).unwrap()), [2, 3, 1]);
        assert_eq!(ids(list_projects_for_user(&conn, 2).unwrap()), [3, 1, 2]);
        assert_eq!(count(&conn, "SELECT count(*) FROM user_project_order"), 3);
        assert_eq!(
            count(&conn, "SELECT count(*) FROM projects WHERE sort_order = 5"),
            2
        );
        assert!(
            conn.execute("INSERT INTO user_project_order VALUES (1, 2, 10)", [])
                .is_err()
        );
        assert!(
            conn.execute("INSERT INTO user_project_order VALUES (999, 2, 10)", [])
                .is_err()
        );
        assert!(
            conn.execute("INSERT INTO user_project_order VALUES (1, 999, 10)", [])
                .is_err()
        );
        run(&conn).unwrap();
        assert_eq!(ids(list_projects_for_user(&conn, 1).unwrap()), [2, 3, 1]);
        conn.execute("DELETE FROM projects WHERE id = 2", [])
            .unwrap();
        assert_eq!(count(&conn, "SELECT count(*) FROM user_project_order"), 2);
        conn.execute("DELETE FROM users WHERE id = 1", []).unwrap();
        assert_eq!(count(&conn, "SELECT count(*) FROM user_project_order"), 0);
        assert!(!has_fk_violations(&conn).unwrap());
    }

    #[test]
    fn project_archive_migration_preserves_populated_comments_and_their_dependents() {
        let conn = migrated_up_to(50);
        conn.execute_batch(
            "INSERT INTO users(id,username,email,password_hash) VALUES(1,'before','before@test','hash');
             INSERT INTO projects(id,name,identifier) VALUES(1,'Before','BEF');
             INSERT INTO issues(id,project_id,sequence,title) VALUES(1,1,1,'Issue');
             INSERT INTO comments(id,issue_id,user_id,content) VALUES(1,1,1,'A preserved comment');
             INSERT INTO comment_mentions(comment_id,user_id) VALUES(1,1);",
        ).unwrap();
        let before: (String, String, i64) = conn
            .query_row(
                "SELECT content,updated_at,seq FROM comments WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        run(&conn).unwrap();
        let after = conn
            .query_row(
                "SELECT content,updated_at,seq FROM comments WHERE id=1",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(before, after);
        assert_eq!(count(&conn, "SELECT count(*) FROM comment_mentions"), 1);
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM search_index WHERE entity_type='comment'"
            ),
            1
        );
        conn.execute("UPDATE comments SET content='Still indexed' WHERE id=1", [])
            .unwrap();
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM search_index WHERE entity_type='comment' AND body='Still indexed'"
            ),
            1
        );
        assert_eq!(
            count(&conn, "SELECT count(*) FROM pragma_foreign_key_check"),
            0
        );
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('idx_comments_issue_live','idx_comments_page_live','idx_comments_deleted_at')"
            ),
            3
        );
    }

    #[test]
    fn project_archive_migration_never_reuses_deleted_comment_ids() {
        for keep_survivor in [false, true] {
            let conn = migrated_up_to(50);
            conn.execute_batch(
                "INSERT INTO users(id,username,email,password_hash) VALUES(1,'owner','owner@test','hash');
                 INSERT INTO projects(id,name,identifier) VALUES(1,'Before','BEF');
                 INSERT INTO issues(id,project_id,sequence,title) VALUES(1,1,1,'Issue');
                 INSERT INTO comments(id,issue_id,user_id,content) VALUES(1,1,1,'Survivor');
                 INSERT INTO comments(id,issue_id,user_id,content) VALUES(42,1,1,'Deleted');
                 DELETE FROM comments WHERE id=42;",
            )
            .unwrap();
            if !keep_survivor {
                conn.execute("DELETE FROM comments", []).unwrap();
            }

            run(&conn).unwrap();
            conn.execute(
                "INSERT INTO comments(issue_id,user_id,content) VALUES(1,1,'New comment')",
                [],
            )
            .unwrap();
            assert_eq!(conn.last_insert_rowid(), 43);
        }
    }

    #[test]
    fn comment_kind_migration_defaults_existing_rows_without_moving_their_seq() {
        let conn = migrated_up_to(56);
        conn.execute_batch(
            "INSERT INTO users(id,username,email,password_hash) VALUES(1,'owner','owner@test','hash');
             INSERT INTO projects(id,name,identifier) VALUES(1,'Before','BEF');
             INSERT INTO issues(id,project_id,sequence,title) VALUES(1,1,1,'Issue');
             INSERT INTO comments(id,issue_id,user_id,content) VALUES(1,1,1,'Existing');",
        )
        .unwrap();
        let seq_before = count(&conn, "SELECT seq FROM comments WHERE id=1");
        run(&conn).unwrap();
        let kind: String = conn
            .query_row("SELECT kind FROM comments WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kind, "comment");
        assert_eq!(
            count(&conn, "SELECT seq FROM comments WHERE id=1"),
            seq_before
        );
        conn.execute(
            "INSERT INTO comments(issue_id,user_id,content,kind) VALUES(1,1,'Tests pass','verification')",
            [],
        )
        .unwrap();
        assert!(
            conn.execute(
                "INSERT INTO comments(issue_id,user_id,content,kind) VALUES(1,1,'x','note')",
                [],
            )
            .is_err(),
            "the CHECK constraint must reject an unknown kind"
        );
    }

    #[test]
    fn decision_migration_preserves_history_mentions_search_and_sync() {
        let conn = migrated_up_to(72);
        conn.execute_batch(
            "INSERT INTO users(id,username,email,password_hash) VALUES(1,'owner','owner@test','hash');
             INSERT INTO projects(id,name,identifier) VALUES(1,'Before','BEF');
             INSERT INTO issues(id,project_id,sequence,title) VALUES(1,1,1,'Issue');
             INSERT INTO comments(id,issue_id,user_id,content,kind) VALUES
               (1,1,1,'Existing searchable decision','comment'),
               (2,1,1,'Tests pass','verification');
             INSERT INTO comment_mentions(comment_id,user_id) VALUES(1,1);
             INSERT INTO comments(id,issue_id,user_id,content) VALUES(90,1,1,'Gone');
             DELETE FROM comments WHERE id=90;",
        ).unwrap();
        let seq = count(&conn, "SELECT seq FROM comments WHERE id=1");
        let audit = count(&conn, "SELECT count(*) FROM audit_log");
        // Later migrations add triggers of their own, so check that every
        // trigger the rebuild suspended came back rather than the total.
        let trigger_names = |conn: &Connection| -> Vec<String> {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type='trigger' ORDER BY name")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let triggers = trigger_names(&conn);
        run(&conn).unwrap();
        assert_eq!(count(&conn, "SELECT seq FROM comments WHERE id=1"), seq);
        assert_eq!(count(&conn, "SELECT count(*) FROM audit_log"), audit);
        assert_eq!(count(&conn, "SELECT count(*) FROM comment_mentions"), 1);
        let after = trigger_names(&conn);
        let missing: Vec<_> = triggers.iter().filter(|t| !after.contains(t)).collect();
        assert!(missing.is_empty(), "triggers lost: {missing:?}");
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM comments WHERE kind='verification'"
            ),
            1
        );
        conn.execute(
            "INSERT INTO comments(issue_id,user_id,content,kind) VALUES(1,1,'Chosen','decision')",
            [],
        )
        .unwrap();
        assert_eq!(conn.last_insert_rowid(), 91);
        assert!(count(&conn, "SELECT seq FROM comments WHERE id=91") > seq);
        assert!(count(&conn, "SELECT count(*) FROM audit_log") > audit);
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM search_index WHERE entity_type='comment' AND body='Chosen'"
            ),
            1
        );
        assert_eq!(count(&conn, "PRAGMA foreign_keys"), 1);
        assert_eq!(
            count(&conn, "SELECT count(*) FROM pragma_foreign_key_check"),
            0
        );
    }

    /// The HWP migration rebuilds `attachments` to widen its MIME CHECK. The
    /// rebuild must carry every column the table has gained since it was
    /// created: the first version dropped `imported_author` (migration 050),
    /// which erased the author of every file that arrived in a project archive.
    #[test]
    fn hwp_mime_rebuild_keeps_attachment_columns_links_and_search() {
        let conn = migrated_up_to(57);
        let sha = "a".repeat(64);
        conn.execute_batch(&format!(
            "INSERT INTO projects(id,name,identifier) VALUES(1,'Before','BEF');
             INSERT INTO issues(id,project_id,sequence,title) VALUES(1,1,1,'Issue');
             INSERT INTO attachments(id,sha256,filename,mime,size_bytes,imported_author)
                 VALUES(7,'{sha}','diagram.png','image/png',10,'ada-lovelace');
             INSERT INTO attachment_links(attachment_id,entity_type,entity_id)
                 VALUES(7,'issue',1);"
        ))
        .unwrap();

        run(&conn).unwrap();

        let author: Option<String> = conn
            .query_row(
                "SELECT imported_author FROM attachments WHERE id=7",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(author.as_deref(), Some("ada-lovelace"));
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM attachment_links WHERE attachment_id=7"
            ),
            1,
            "the rebuild must not cascade-delete links"
        );
        conn.execute(
            "INSERT INTO attachments(sha256,filename,mime,size_bytes)
             VALUES(?1,'report.hwp','application/x-hwp',20)",
            [&sha],
        )
        .expect("the widened CHECK accepts legacy HWP");
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM attachments_fts WHERE attachments_fts MATCH 'report'"
            ),
            1,
            "the search triggers must be recreated"
        );
    }

    fn stored_checksum(conn: &Connection, version: i64) -> Option<String> {
        conn.query_row(
            "SELECT checksum FROM _migrations WHERE version = ?1",
            rusqlite::params![version],
            |row| row.get(0),
        )
        .unwrap()
    }

    // ── LIF-404: downgrade guard ──────────────────────────────────────────

    /// Deploys swap the binary in place, so rolling back to an older release
    /// aims old code at a newer schema. Every migration it knows is already
    /// stamped, so without this guard the runner does nothing and the
    /// instance serves and writes a schema it was never compiled against.
    #[test]
    fn run_refuses_a_database_newer_than_this_binary() {
        let conn = fully_migrated();
        let newer = latest_version() + 1;
        conn.execute(
            "INSERT INTO _migrations (version, name, checksum) VALUES (?1, 'from the future', 'x')",
            rusqlite::params![newer],
        )
        .unwrap();

        let err = run(&conn).expect_err("a newer schema must not be accepted");
        let msg = err.to_string();
        assert!(
            msg.contains(&newer.to_string()) && msg.contains(&latest_version().to_string()),
            "the error must name both versions: {msg}"
        );
        assert!(
            msg.contains("newer than this binary supports"),
            "the error must say what went wrong: {msg}"
        );
    }

    /// The guard only fires on a genuinely newer schema: re-running against a
    /// database this binary produced is the normal startup path.
    #[test]
    fn run_is_idempotent_on_a_database_at_this_binarys_version() {
        let conn = fully_migrated();
        run(&conn).expect("a second run must be a no-op");
        let max: i64 = conn
            .query_row("SELECT MAX(version) FROM _migrations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(max, latest_version());
    }

    /// The read-only shortcut may only vouch for an exact match. Anything
    /// else has to reach the guards and the backfill in the full run.
    #[test]
    fn only_an_exact_match_skips_the_full_run() {
        assert!(!is_current(&Connection::open_in_memory().unwrap()));
        assert!(is_current(&fully_migrated()));
        for edit in [
            "INSERT INTO _migrations (version, name, checksum) VALUES (9999, 'later', 'x')",
            "UPDATE _migrations SET checksum = 'x' WHERE version = 17",
            "UPDATE _migrations SET checksum = NULL WHERE version = 17",
            "UPDATE _migrations SET version = 9999 WHERE version = 17",
            "DELETE FROM _migrations WHERE version = 17",
            "ALTER TABLE _migrations DROP COLUMN checksum",
            "DROP TABLE _migrations",
        ] {
            let conn = fully_migrated();
            conn.execute_batch(edit).unwrap();
            assert!(!is_current(&conn), "{edit}");
        }
    }

    // ── LIF-415: migration checksums ──────────────────────────────────────

    #[test]
    fn every_applied_migration_records_a_checksum() {
        let conn = fully_migrated();
        let missing: i64 = conn
            .query_row(
                "SELECT count(*) FROM _migrations WHERE checksum IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(missing, 0, "every applied migration must be stamped");
        assert_eq!(
            stored_checksum(&conn, 1).as_deref(),
            Some(checksum(MIGRATIONS[0].2).as_str()),
            "the stamp must be the hash of the SQL that ran"
        );
    }

    /// Databases created before the column existed carry the three-column
    /// `_migrations` table and NULL checksums. Upgrading must add the column
    /// and backfill, not fail every existing deployment.
    #[test]
    fn legacy_databases_gain_the_column_and_get_backfilled() {
        let conn = fully_migrated();
        // Rebuild `_migrations` in its pre-checksum, three-column shape with
        // every migration stamped, which is what a live instance looks like
        // just before this upgrade.
        conn.execute_batch(
            "DROP TABLE _migrations;
             CREATE TABLE _migrations (
                 version    INTEGER PRIMARY KEY,
                 name       TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT (datetime('now'))
             );",
        )
        .unwrap();
        for &(version, name, _) in MIGRATIONS {
            conn.execute(
                "INSERT INTO _migrations (version, name) VALUES (?1, ?2)",
                rusqlite::params![version, name],
            )
            .unwrap();
        }

        let has_column: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('_migrations') WHERE name = 'checksum'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            has_column, 0,
            "fixture must start on the pre-checksum shape"
        );

        run(&conn).expect("a legacy database must upgrade cleanly");

        let missing: i64 = conn
            .query_row(
                "SELECT count(*) FROM _migrations WHERE checksum IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(missing, 0, "NULL checksums must be backfilled");
        assert_eq!(
            stored_checksum(&conn, 1).as_deref(),
            Some(checksum(MIGRATIONS[0].2).as_str())
        );
        // And the backfilled stamps hold on the next boot.
        run(&conn).expect("backfilled checksums must verify");
    }

    /// Editing an already-applied migration file is invisible without this:
    /// the version is stamped, so the runner skips it and the database
    /// silently disagrees with the source tree.
    #[test]
    fn run_fails_when_an_applied_migrations_sql_has_changed() {
        let conn = fully_migrated();
        // Stand in for an edited file by recording a different hash than the
        // compiled-in SQL produces.
        conn.execute(
            "UPDATE _migrations SET checksum = ?1 WHERE version = 17",
            rusqlite::params![checksum("-- someone edited this later")],
        )
        .unwrap();

        let err = run(&conn).expect_err("an edited migration must stop startup");
        let msg = err.to_string();
        assert!(
            msg.contains("migration 17 (issue activity triggers)"),
            "the error must name the migration: {msg}"
        );
        assert!(
            msg.contains("has changed since it was applied"),
            "the error must say what went wrong: {msg}"
        );
    }

    /// Line endings are a checkout detail, not a change to the SQL: a CRLF
    /// working copy must not make a database built on LF fail verification.
    #[test]
    fn checksum_ignores_line_ending_style() {
        assert_eq!(
            checksum("CREATE TABLE t (a);\nCREATE INDEX i ON t (a);\n"),
            checksum("CREATE TABLE t (a);\r\nCREATE INDEX i ON t (a);\r\n")
        );
        assert_ne!(checksum("SELECT 1;"), checksum("SELECT 2;"));
    }

    fn identifiers(conn: &Connection) -> Vec<(i64, String)> {
        let mut stmt = conn
            .prepare("SELECT id, identifier FROM projects ORDER BY id")
            .unwrap();
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        rows.collect::<Result<Vec<_>, _>>().unwrap()
    }

    /// LIF-348: migration 039 puts a NOCASE unique index on
    /// `projects.identifier`, so a legacy database holding both `ABCDE` and
    /// `abcde` has to be deduplicated on the way through — and the migration
    /// runs at startup, so a UNIQUE violation here would be an instance that
    /// refuses to boot.
    ///
    /// The two collision groups are the case an earlier `base || rn` scheme
    /// got wrong: `ABCDE`/`abcde` and `ABCDF`/`abcdf` both truncate to
    /// `ABCD2` at the 5-character limit, so the two *generated* names
    /// collided with each other even though neither collided with anything
    /// that already existed. `P1` and `P2` are seeded to push the synthetic
    /// names off their first choice as well.
    #[test]
    fn project_identifier_rebuild_resolves_case_collisions_without_losing_rows() {
        let conn = migrated_up_to(39);
        conn.execute_batch(
            "INSERT INTO projects (id, name, identifier) VALUES
                 (1, 'Upper E',  'ABCDE'),
                 (2, 'Lower E',  'abcde'),
                 (3, 'Upper F',  'ABCDF'),
                 (4, 'Lower F',  'abcdf'),
                 (5, 'Taken P1', 'P1'),
                 (6, 'Taken P2', 'P2'),
                 (7, 'Lific',    'LIF');
             INSERT INTO issues (project_id, sequence, title) VALUES
                 (1, 1, 'keeps its project'),
                 (2, 1, 'renamed project'),
                 (4, 1, 'renamed project'),
                 (7, 1, 'untouched project');
             INSERT INTO modules (project_id, name) VALUES (2, 'a module');",
        )
        .unwrap();

        run(&conn).expect("migration 039 must not abort on case collisions");

        // Oldest row of each group keeps its identifier; the later colliders
        // (ids 2 and 4, ranked k=1 and k=2) land on Q1/Q2 because P1/P2 are
        // already taken.
        assert_eq!(
            identifiers(&conn),
            vec![
                (1, "ABCDE".to_string()),
                (2, "Q1".to_string()),
                (3, "ABCDF".to_string()),
                (4, "Q2".to_string()),
                (5, "P1".to_string()),
                (6, "P2".to_string()),
                (7, "LIF".to_string()),
            ]
        );

        // Nothing was cascaded away by the rebuild's DROP TABLE.
        let issues: i64 = conn
            .query_row("SELECT count(*) FROM issues", [], |row| row.get(0))
            .unwrap();
        let modules: i64 = conn
            .query_row("SELECT count(*) FROM modules", [], |row| row.get(0))
            .unwrap();
        assert_eq!((issues, modules), (4, 1));

        // Identifiers are unique case-insensitively, and lookups now are too.
        let distinct: i64 = conn
            .query_row(
                "SELECT count(DISTINCT lower(identifier)) FROM projects",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(distinct, 7);
        for spelling in ["LIF", "lif", "Lif"] {
            let id: i64 = conn
                .query_row(
                    "SELECT id FROM projects WHERE identifier = ?1",
                    rusqlite::params![spelling],
                    |row| row.get(0),
                )
                .unwrap_or_else(|e| panic!("{spelling} should resolve: {e}"));
            assert_eq!(id, 7);
        }

        // The rebuild's pragmas were restored: enforcement is back on, so a
        // dangling reference is rejected and a delete still cascades.
        let fk_on: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        assert_eq!(fk_on, 1);
        assert!(
            conn.execute(
                "INSERT INTO issues (project_id, sequence, title) VALUES (999, 1, 'orphan')",
                [],
            )
            .is_err(),
            "foreign key enforcement must be restored after the rebuild"
        );
        conn.execute("DELETE FROM projects WHERE id = 2", [])
            .unwrap();
        let issues: i64 = conn
            .query_row("SELECT count(*) FROM issues", [], |row| row.get(0))
            .unwrap();
        let modules: i64 = conn
            .query_row("SELECT count(*) FROM modules", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            (issues, modules),
            (3, 0),
            "ON DELETE CASCADE must still fire"
        );
    }

    /// The happy path: a database with no case collisions passes through the
    /// rebuild with every identifier byte-identical, and the new column
    /// collation makes an existing identifier unrepeatable in any casing.
    #[test]
    fn project_identifier_rebuild_is_a_no_op_without_collisions() {
        let conn = migrated_up_to(39);
        conn.execute_batch(
            "INSERT INTO projects (id, name, identifier, sort_order) VALUES
                 (1, 'Lific', 'LIF', 3),
                 (2, 'Other', 'OTH', 1);",
        )
        .unwrap();

        run(&conn).expect("migration 039");

        assert_eq!(
            identifiers(&conn),
            vec![(1, "LIF".to_string()), (2, "OTH".to_string())]
        );
        let sort_order: i64 = conn
            .query_row("SELECT sort_order FROM projects WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(sort_order, 3, "columns added by later migrations survive");
        assert!(
            conn.execute(
                "INSERT INTO projects (name, identifier) VALUES ('Dup', 'lif')",
                [],
            )
            .is_err(),
            "the unique index must now be case-insensitive"
        );
    }

    // ── migration 044: OAuth client_id indexes ────────────────────────────

    fn index_names(conn: &Connection, table: &str) -> Vec<String> {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'index' AND tbl_name = ?1 AND name IS NOT NULL
                 ORDER BY name",
            )
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![table], |row| row.get(0))
            .unwrap();
        rows.collect::<Result<Vec<String>, _>>().unwrap()
    }

    /// The whole point of the index is that SQLite reaches for it instead of
    /// scanning, so assert against the query planner rather than merely that
    /// a name exists in `sqlite_master`.
    fn query_plan(conn: &Connection, sql: &str) -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows = stmt.query_map([], |row| row.get::<_, String>(3)).unwrap();
        rows.collect::<Result<Vec<String>, _>>().unwrap().join("\n")
    }

    #[test]
    fn oauth_code_and_token_tables_are_indexed_by_client() {
        let conn = fully_migrated();

        assert!(
            index_names(&conn, "oauth_codes").contains(&"idx_oauth_codes_client".to_string()),
            "oauth_codes must be indexed by client_id"
        );
        assert!(
            index_names(&conn, "oauth_tokens").contains(&"idx_oauth_tokens_client".to_string()),
            "oauth_tokens must be indexed by client_id"
        );

        let codes_plan = query_plan(
            &conn,
            "SELECT 1 FROM oauth_codes WHERE client_id = 'some-client'",
        );
        assert!(
            codes_plan.contains("idx_oauth_codes_client"),
            "client_id lookups on oauth_codes must use the index, got: {codes_plan}"
        );
        let tokens_plan = query_plan(
            &conn,
            "SELECT 1 FROM oauth_tokens WHERE client_id = 'some-client'",
        );
        assert!(
            tokens_plan.contains("idx_oauth_tokens_client"),
            "client_id lookups on oauth_tokens must use the index, got: {tokens_plan}"
        );
    }

    /// The registration bounds prune abandoned clients with one correlated
    /// `NOT EXISTS` per table. That is the shape the index exists for, so pin
    /// it: a plan that scans here is the regression.
    #[test]
    fn abandoned_client_cleanup_probes_both_indexes() {
        let conn = fully_migrated();
        let plan = query_plan(
            &conn,
            "SELECT client_id FROM oauth_clients
             WHERE NOT EXISTS (SELECT 1 FROM oauth_codes c WHERE c.client_id = oauth_clients.client_id)
               AND NOT EXISTS (SELECT 1 FROM oauth_tokens t WHERE t.client_id = oauth_clients.client_id)",
        );
        assert!(
            plan.contains("idx_oauth_codes_client") && plan.contains("idx_oauth_tokens_client"),
            "the cleanup sweep must probe both indexes, got: {plan}"
        );
    }

    /// Applying 044 to a live database must be additive: an index is not a
    /// constraint, and a client legitimately holds many codes and tokens.
    #[test]
    fn oauth_client_indexes_apply_to_a_populated_database_without_dropping_rows() {
        let conn = migrated_up_to(44);
        assert!(
            !index_names(&conn, "oauth_codes").contains(&"idx_oauth_codes_client".to_string()),
            "fixture must start before the index exists"
        );
        conn.execute_batch(
            "INSERT INTO oauth_clients (client_id, client_name, redirect_uris)
                 VALUES ('client-a', 'A', '[]'), ('client-b', 'B', '[]');
             INSERT INTO oauth_codes (code, client_id, redirect_uri, code_challenge, expires_at)
                 VALUES ('c1', 'client-a', 'http://x/cb', 'ch', '2030-01-01T00:00:00Z'),
                        ('c2', 'client-a', 'http://x/cb', 'ch', '2030-01-01T00:00:00Z'),
                        ('c3', 'client-b', 'http://x/cb', 'ch', '2030-01-01T00:00:00Z');
             INSERT INTO oauth_tokens (access_token, client_id, expires_at)
                 VALUES ('t1', 'client-a', '2030-01-01T00:00:00Z'),
                        ('t2', 'client-a', '2030-01-01T00:00:00Z');",
        )
        .unwrap();

        run(&conn).expect("migration 044 must apply to a populated database");

        let counts: (i64, i64) = conn
            .query_row(
                "SELECT (SELECT count(*) FROM oauth_codes),
                        (SELECT count(*) FROM oauth_tokens)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (3, 2), "no rows may be lost or deduplicated");
        assert!(index_names(&conn, "oauth_codes").contains(&"idx_oauth_codes_client".to_string()));
        assert!(
            index_names(&conn, "oauth_tokens").contains(&"idx_oauth_tokens_client".to_string())
        );

        // Non-unique: another code for a client that already has two.
        conn.execute(
            "INSERT INTO oauth_codes (code, client_id, redirect_uri, code_challenge, expires_at)
             VALUES ('c4', 'client-a', 'http://x/cb', 'ch', '2030-01-01T00:00:00Z')",
            [],
        )
        .expect("a client may hold many codes");
        conn.execute(
            "INSERT INTO oauth_tokens (access_token, client_id, expires_at)
             VALUES ('t3', 'client-a', '2030-01-01T00:00:00Z')",
            [],
        )
        .expect("a client may hold many tokens");
    }

    // ── migration 045: instance-scoped sync sequence (LIF-436) ────────────
    //
    // These are trigger behaviours, so they are exercised through the query
    // layer against a real pool rather than by poking SQL: the whole point of
    // pushing the counter into SQL is that REST, MCP, the CLI and the
    // importers all get it for free, and a test that hand-writes the UPDATE
    // would prove nothing about that.

    use crate::db::models::{
        CreateIssue, CreatePage, CreateProject, CreateUser, Status, UpdateIssue,
    };
    use crate::db::queries;
    use crate::db::queries::comments::CommentParent;

    fn seq_of(conn: &Connection, table: &str, id: i64) -> i64 {
        conn.query_row(
            &format!("SELECT seq FROM {table} WHERE id = ?1"),
            rusqlite::params![id],
            |row| row.get(0),
        )
        .unwrap_or_else(|e| panic!("{table} {id} must carry a seq: {e}"))
    }

    fn counter(conn: &Connection) -> i64 {
        conn.query_row("SELECT value FROM sync_seq WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// A pool holding one project and one user, which is everything the
    /// three syncable tables need to accept a write.
    fn seq_fixture() -> (crate::db::DbPool, i64, i64) {
        let pool = crate::db::open_memory().expect("test db");
        let (project_id, user_id) = {
            let conn = pool.write().unwrap();
            let project = queries::create_project(
                &conn,
                &CreateProject {
                    name: "Sync".into(),
                    identifier: "SYN".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            let user = queries::users::create_user(
                &conn,
                &CreateUser {
                    username: "ada".into(),
                    email: "ada@test.com".into(),
                    password: "testpassword1".into(),
                    display_name: Some("Ada".into()),
                    is_admin: true,
                    is_bot: false,
                },
            )
            .unwrap();
            (project.id, user.id)
        };
        (pool, project_id, user_id)
    }

    fn new_issue(conn: &Connection, project_id: i64, title: &str, status: Status) -> i64 {
        queries::create_issue(
            conn,
            &CreateIssue {
                project_id,
                title: title.into(),
                status,
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    /// The stamp is an UPDATE on the table being stamped, so migration 045's
    /// correctness rests on SQLite not re-entering the trigger. Recursion is
    /// off by default and nothing in the pool setup turns it on; pin that,
    /// because turning it on elsewhere would make the stamp self-firing.
    #[test]
    fn the_pool_leaves_recursive_triggers_off() {
        let pool = crate::db::open_memory().unwrap();
        let write = pool.write().unwrap();
        assert_eq!(
            count(&write, "PRAGMA recursive_triggers"),
            0,
            "the write connection must not enable recursive triggers"
        );
        drop(write);
        let read = pool.read().unwrap();
        assert_eq!(count(&read, "PRAGMA recursive_triggers"), 0);
    }

    #[test]
    fn every_mutation_advances_an_issues_sequence() {
        let (pool, project_id, _) = seq_fixture();
        let conn = pool.write().unwrap();

        let id = new_issue(&conn, project_id, "One", Status::Todo);
        let created = seq_of(&conn, "issues", id);
        assert!(created > 0, "an insert must stamp a seq, got {created}");
        assert_eq!(created, counter(&conn), "the row carries the latest tick");

        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                title: Some("Two".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let renamed = seq_of(&conn, "issues", id);
        assert!(renamed > created, "{renamed} must be past {created}");

        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(seq_of(&conn, "issues", id) > renamed);
    }

    /// One counter, three tables: a replica ordering by seq gets a single
    /// timeline it can resume from, with no per-table cursors.
    #[test]
    fn writes_to_different_tables_draw_from_one_increasing_sequence() {
        let (pool, project_id, user_id) = seq_fixture();
        let conn = pool.write().unwrap();

        let issue_id = new_issue(&conn, project_id, "Issue", Status::Todo);
        let issue_seq = seq_of(&conn, "issues", issue_id);

        let page_id = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(project_id),
                title: "Page".into(),
                content: "Body".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
        let page_seq = seq_of(&conn, "pages", page_id);
        assert!(
            page_seq > issue_seq,
            "page {page_seq} must land past issue {issue_seq}"
        );

        let comment_id = queries::comments::create_comment(
            &conn,
            CommentParent::Page(page_id),
            user_id,
            "A note",
        )
        .unwrap()
        .id;
        let comment_seq = seq_of(&conn, "comments", comment_id);
        assert!(
            comment_seq > page_seq,
            "comment {comment_seq} must land past page {page_seq}"
        );
    }

    /// Migration 017 treats a new comment as activity on the parent issue and
    /// bumps its updated_at. That UPDATE runs inside a trigger body, where
    /// the issue's own stamp trigger no longer applies, so 045 has to stamp
    /// the seq there by hand. Without this the issue would advertise activity
    /// a seq-based sync could never see.
    #[test]
    fn commenting_advances_both_the_comment_and_its_parent_issue() {
        let (pool, project_id, user_id) = seq_fixture();
        let conn = pool.write().unwrap();

        let issue_id = new_issue(&conn, project_id, "Issue", Status::Todo);
        let before = seq_of(&conn, "issues", issue_id);

        let comment_id = queries::comments::create_comment(
            &conn,
            CommentParent::Issue(issue_id),
            user_id,
            "Looks right to me",
        )
        .unwrap()
        .id;

        let issue_after = seq_of(&conn, "issues", issue_id);
        let comment_seq = seq_of(&conn, "comments", comment_id);
        assert!(
            issue_after > before,
            "the parent issue must advance ({issue_after} is not past {before})"
        );
        assert!(
            comment_seq > before,
            "the comment must be stamped ({comment_seq} is not past {before})"
        );
        assert_ne!(
            issue_after, comment_seq,
            "the counter hands out each value once"
        );

        // The same holds when a comment is edited or removed.
        let edited_from = seq_of(&conn, "issues", issue_id);
        queries::comments::update_comment(&conn, comment_id, "Second thoughts").unwrap();
        assert!(seq_of(&conn, "issues", issue_id) > edited_from);

        let deleted_from = seq_of(&conn, "issues", issue_id);
        queries::comments::delete_comment(&conn, comment_id).unwrap();
        assert!(seq_of(&conn, "issues", issue_id) > deleted_from);
    }

    /// The 018 audit triggers sit on the same tables and fire on the stamp's
    /// UPDATE. They are per-field guarded, so a seq-only write matches none
    /// of them and the log stays exactly as dense as it was before 045.
    #[test]
    fn stamping_a_seq_writes_no_extra_audit_rows() {
        let (pool, project_id, _) = seq_fixture();
        let conn = pool.write().unwrap();

        let id = new_issue(&conn, project_id, "One", Status::Todo);
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM audit_log WHERE entity_type = 'issue'"
            ),
            1,
            "creating an issue is one audit row; the stamp must add none"
        );

        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                title: Some("Two".into()),
                ..Default::default()
            },
        )
        .unwrap();

        let rows: Vec<(String, Option<String>)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT action, field FROM audit_log
                     WHERE entity_type = 'issue' ORDER BY id",
                )
                .unwrap();
            let rows = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap();
            rows.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert_eq!(
            rows,
            vec![
                ("create".to_string(), None),
                ("update".to_string(), Some("title".to_string())),
            ],
            "a title change is one audit row, not one plus a seq stamp"
        );
    }

    /// The stamp's UPDATE fires 001's `issues_au`, which re-indexes the row
    /// FTS-wise. On an INSERT that ran after `issues_ai` had already indexed
    /// it, producing two `search_index` rows and doubled search hits. 045
    /// guards `issues_au` against seq-only writes; this pins it.
    #[test]
    fn a_seq_stamp_does_not_duplicate_the_search_index() {
        let (pool, project_id, user_id) = seq_fixture();
        let conn = pool.write().unwrap();

        let issue_id = new_issue(&conn, project_id, "Findable", Status::Todo);
        let page_id = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(project_id),
                title: "Findable page".into(),
                content: "Body".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
        let comment_id =
            queries::comments::create_comment(&conn, CommentParent::Issue(issue_id), user_id, "Hi")
                .unwrap()
                .id;

        for (entity, id) in [
            ("issue", issue_id),
            ("page", page_id),
            ("comment", comment_id),
        ] {
            let n = count(
                &conn,
                &format!(
                    "SELECT count(*) FROM search_index
                     WHERE entity_type = '{entity}' AND entity_id = {id}"
                ),
            );
            assert_eq!(n, 1, "{entity} {id} must be indexed exactly once");
        }
    }

    /// The backfill is a plain UPDATE, so 001's `issues_updated` /
    /// `pages_updated` and 017's comment bump would have rewritten every
    /// `updated_at` to the migration's own wall clock. Losing the activity
    /// timestamps of an entire tracker to a schema upgrade is not a
    /// recoverable mistake, so this pins both the ordering and the fact that
    /// nothing else moved.
    #[test]
    fn the_backfill_orders_existing_rows_without_touching_updated_at() {
        let conn = migrated_up_to(45);
        // Staging stored state, not replaying history: 017's comment bump
        // would rewrite the parent issue's updated_at to now as the fixture
        // is seeded, which is the very column the assertions below are
        // about. Migration 045 recreates the trigger regardless.
        conn.execute_batch("DROP TRIGGER IF EXISTS comments_bump_issue_ai;")
            .unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, name, identifier) VALUES (1, 'Sync', 'SYN');
             INSERT INTO users (id, username, email, password_hash)
                 VALUES (1, 'ada', 'ada@test.com', 'x');
             INSERT INTO issues (id, project_id, sequence, title, updated_at) VALUES
                 (1, 1, 1, 'older issue', '2026-01-02 00:00:00'),
                 (2, 1, 2, 'newer issue', '2026-01-03 00:00:00');
             INSERT INTO pages (id, project_id, sequence, title, content, updated_at)
                 VALUES (1, 1, 1, 'a page', '', '2026-01-01 00:00:00');
             INSERT INTO comments (id, issue_id, user_id, content, updated_at)
                 VALUES (1, 1, 1, 'a comment', '2026-01-04 00:00:00');",
        )
        .unwrap();

        run(&conn).expect("migration 045 must apply to a populated database");

        // Issues by updated_at, then pages, then comments.
        assert_eq!(seq_of(&conn, "issues", 1), 1);
        assert_eq!(seq_of(&conn, "issues", 2), 2);
        assert_eq!(seq_of(&conn, "pages", 1), 3);
        assert_eq!(seq_of(&conn, "comments", 1), 4);
        assert_eq!(counter(&conn), 4, "the counter resumes past the backfill");

        let stamps: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT 1 AS k, id, updated_at FROM issues
                     UNION ALL SELECT 2, id, updated_at FROM pages
                     UNION ALL SELECT 3, id, updated_at FROM comments
                     ORDER BY k, id",
                )
                .unwrap();
            let rows = stmt.query_map([], |row| row.get(2)).unwrap();
            rows.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert_eq!(
            stamps,
            vec![
                "2026-01-02 00:00:00",
                "2026-01-03 00:00:00",
                "2026-01-01 00:00:00",
                "2026-01-04 00:00:00",
            ],
            "the backfill must not rewrite updated_at"
        );

        // And the counter picks up cleanly from there on the next write.
        conn.execute(
            "INSERT INTO issues (project_id, sequence, title) VALUES (1, 3, 'after')",
            [],
        )
        .unwrap();
        assert_eq!(counter(&conn), 5);
    }

    // ── migration 046: status transitions (LIF-437) ───────────────────────

    /// One `status_transitions` row:
    /// (issue_id, from, to, actor_user_id, transport, seq).
    type Transition = (i64, String, String, Option<i64>, String, Option<i64>);

    fn transitions(conn: &Connection) -> Vec<Transition> {
        let mut stmt = conn
            .prepare(
                "SELECT issue_id, from_status, to_status, actor_user_id, transport, seq
                 FROM status_transitions ORDER BY id",
            )
            .unwrap();
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap();
        rows.collect::<Result<Vec<_>, _>>().unwrap()
    }

    #[test]
    fn a_status_change_records_one_transition() {
        let (pool, project_id, _) = seq_fixture();
        let conn = pool.write().unwrap();
        let id = new_issue(&conn, project_id, "Ship it", Status::Todo);
        let before = seq_of(&conn, "issues", id);

        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                status: Some(Status::Active),
                ..Default::default()
            },
        )
        .unwrap();

        let recorded = transitions(&conn);
        assert_eq!(
            recorded.len(),
            1,
            "one status change, one row: {recorded:?}"
        );
        let (issue_id, from, to, actor_user_id, transport, seq) =
            recorded.into_iter().next().unwrap();
        assert_eq!(issue_id, id);
        assert_eq!(from, "todo");
        assert_eq!(to, "active");
        // Same source the audit log reads: `_actor_state`, which the pool
        // stamps on every `write()`. Nothing set a request actor here, so
        // there is no user and the transport reads as system.
        assert_eq!(actor_user_id, None);
        assert_eq!(transport, "system");
        // The transition sits past the issue's pre-change seq, so a replica
        // whose cursor is exactly that value still picks it up.
        assert!(
            seq.is_some_and(|s| s > before),
            "a transition must land past the issue's previous seq ({before}), got {seq:?}"
        );

        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        let recorded = transitions(&conn);
        assert_eq!(recorded.len(), 2);
        assert_eq!(
            (recorded[1].1.as_str(), recorded[1].2.as_str()),
            ("active", "done")
        );
    }

    #[test]
    fn an_update_that_leaves_status_alone_records_nothing() {
        let (pool, project_id, _) = seq_fixture();
        let conn = pool.write().unwrap();
        let id = new_issue(&conn, project_id, "Ship it", Status::Todo);

        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                title: Some("Ship it soon".into()),
                description: Some("More detail".into()),
                ..Default::default()
            },
        )
        .unwrap();
        // Re-asserting the status it already has is not a transition either.
        queries::update_issue(
            &conn,
            id,
            &UpdateIssue {
                status: Some(Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();

        assert!(
            transitions(&conn).is_empty(),
            "only a real status change is a transition"
        );
    }

    #[test]
    fn creating_an_issue_records_no_transition() {
        let (pool, project_id, _) = seq_fixture();
        let conn = pool.write().unwrap();
        new_issue(&conn, project_id, "Fresh", Status::Todo);
        new_issue(&conn, project_id, "Backlogged", Status::Backlog);

        assert!(
            transitions(&conn).is_empty(),
            "an issue's initial status is not a transition into it"
        );
    }

    // ── migration 047: soft delete + tombstones (LIF-438) ─────────────────
    //
    // Trigger behaviour again, so these run against a real pool through the
    // query layer, for the same reason 045's do.

    /// A database with content, upgraded across 047. The columns are added to
    /// populated tables and every existing row has to come out live: an
    /// upgrade that tombstoned anything would be a silent data loss.
    #[test]
    fn the_migration_leaves_every_existing_row_live() {
        let conn = migrated_up_to(47);
        conn.execute_batch(
            "INSERT INTO projects (id, name, identifier) VALUES (1, 'Sync', 'SYN');
             INSERT INTO users (id, username, email, password_hash)
                 VALUES (1, 'ada', 'ada@test.com', 'x');
             INSERT INTO issues (id, project_id, sequence, title) VALUES (1, 1, 1, 'an issue');
             INSERT INTO pages (id, project_id, sequence, title, content)
                 VALUES (1, 1, 1, 'a page', '');
             INSERT INTO comments (id, issue_id, user_id, content)
                 VALUES (1, 1, 1, 'a comment');",
        )
        .unwrap();

        run(&conn).expect("migration 047 must apply to a populated database");

        for table in ["issues", "pages", "comments"] {
            assert_eq!(
                count(
                    &conn,
                    &format!("SELECT count(*) FROM {table} WHERE deleted_at IS NOT NULL")
                ),
                0,
                "the upgrade must not tombstone existing {table}"
            );
        }
        // And the FTS index the pre-047 triggers built is still intact.
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM search_index WHERE entity_type = 'issue' AND entity_id = 1"
            ),
            1
        );
    }

    /// The whole point of the tombstone: a replica that has seen everything up
    /// to `before` must still be told the row went away.
    #[test]
    fn a_tombstone_lands_past_the_row_it_replaces() {
        let (pool, project_id, user_id) = seq_fixture();
        let conn = pool.write().unwrap();
        let issue_id = new_issue(&conn, project_id, "Doomed", Status::Todo);
        let comment_id =
            queries::comments::create_comment(&conn, CommentParent::Issue(issue_id), user_id, "Hi")
                .unwrap()
                .id;
        let before_issue = seq_of(&conn, "issues", issue_id);
        let before_comment = seq_of(&conn, "comments", comment_id);

        queries::delete_issue(&conn, issue_id).unwrap();

        assert!(seq_of(&conn, "issues", issue_id) > before_issue);
        assert!(
            seq_of(&conn, "comments", comment_id) > before_comment,
            "a cascaded comment is its own event in the stream"
        );
    }

    /// The stamp triggers write `seq` and nothing else, which is exactly the
    /// shape 047's `AFTER UPDATE OF deleted_at` guards must ignore. If they
    /// did not, every mutation of a tombstoned row would log another delete.
    #[test]
    fn a_seq_stamp_is_not_mistaken_for_a_delete_or_a_restore() {
        let (pool, project_id, _) = seq_fixture();
        let conn = pool.write().unwrap();
        let issue_id = new_issue(&conn, project_id, "Noisy", Status::Todo);
        queries::delete_issue(&conn, issue_id).unwrap();

        let lifecycle = |conn: &Connection| {
            count(
                conn,
                &format!(
                    "SELECT count(*) FROM audit_log
                      WHERE entity_type = 'issue' AND entity_id = {issue_id}
                        AND action IN ('delete', 'restore')"
                ),
            )
        };
        assert_eq!(lifecycle(&conn), 1);

        // A bare stamp, the same write the trigger layer performs.
        conn.execute_batch(&format!(
            "UPDATE sync_seq SET value = value + 1 WHERE id = 1;
             UPDATE issues SET seq = (SELECT value FROM sync_seq WHERE id = 1)
              WHERE id = {issue_id};"
        ))
        .unwrap();
        assert_eq!(lifecycle(&conn), 1, "a stamp is not a lifecycle event");
    }
}

#[cfg(test)]
mod page_revisions_tests {
    use super::run;
    use super::tests::migrated_up_to;

    /// LIF-480: pages that exist before migration 055 start their history at
    /// their current version, so since_seq works on them straight away.
    #[test]
    fn page_revisions_upgrade_backfills_each_page_at_its_current_seq() {
        let conn = migrated_up_to(55);
        conn.execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES (1,'P','PRV');
             INSERT INTO pages(id,project_id,sequence,title,content) VALUES (1,1,1,'Doc','before');",
        )
        .unwrap();
        let seq: i64 = conn
            .query_row("SELECT seq FROM pages WHERE id = 1", [], |row| row.get(0))
            .unwrap();

        run(&conn).unwrap();

        let rows = |conn: &rusqlite::Connection| -> Vec<(i64, String)> {
            let mut statement = conn
                .prepare("SELECT seq, content FROM page_revisions WHERE page_id = 1 ORDER BY seq")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(rows(&conn), [(seq, "before".to_string())]);

        conn.execute("UPDATE pages SET content = 'after' WHERE id = 1", [])
            .unwrap();
        let now: i64 = conn
            .query_row("SELECT seq FROM pages WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        // One write can draw more than one seq (the updated_at bump stamps
        // again); the new version starts at the first of them.
        let after = rows(&conn);
        assert_eq!(after.len(), 2);
        assert_eq!(after[0], (seq, "before".to_string()));
        assert_eq!(after[1].1, "after");
        assert!(seq < after[1].0 && after[1].0 <= now);
    }
}

#[cfg(test)]
mod unescape_entities_tests {
    use super::run;
    use super::tests::migrated_up_to;
    use rusqlite::Connection;

    fn names(conn: &Connection, sql: &str) -> Vec<String> {
        let mut statement = conn.prepare(sql).unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn seeded() -> Connection {
        let conn = migrated_up_to(60);
        conn.execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES (1,'P','UNE'), (2,'Q','UNQ');
             INSERT INTO modules(id,project_id,name) VALUES
                 (1,1,'Wallpaper &amp; Polish'),
                 (2,1,'Plain'),
                 (3,1,'Infra &amp; Ops'),
                 (4,1,'infra & ops'),
                 (5,2,'Infra &amp; Ops');
             INSERT INTO folders(id,project_id,name) VALUES (1,1,'Specs &amp; Notes');
             INSERT INTO labels(id,project_id,name) VALUES
                 (1,1,'Q&amp;A'), (2,1,'R&amp;D'), (3,1,'r&d');
             INSERT INTO issues(id,project_id,sequence,title,module_id) VALUES
                 (1,1,1,'Fix &quot;quotes&quot; &amp; it&#39;s &lt;b&gt;',1),
                 (2,1,2,'Leaks &amp;amp; and &amp;lt; in output',NULL),
                 (3,1,3,'Sprite & Position; untouched',NULL);
             INSERT INTO pages(id,project_id,sequence,title,content) VALUES
                 (1,1,1,'Each&lt;T&gt; it&#x27;s','body');",
        )
        .unwrap();
        conn
    }

    /// LIF-476: names and titles stored escaped by old clients decode once,
    /// so a lookup by the real name finds them.
    #[test]
    fn unescape_migration_decodes_names_and_titles_one_level() {
        let conn = seeded();
        run(&conn).unwrap();

        assert_eq!(
            names(&conn, "SELECT name FROM modules ORDER BY id"),
            [
                "Wallpaper & Polish",
                "Plain",
                "Infra &amp; Ops",
                "infra & ops",
                "Infra & Ops"
            ],
            "a decoded name that collides in its project keeps the stored spelling"
        );
        assert_eq!(names(&conn, "SELECT name FROM folders"), ["Specs & Notes"]);
        assert_eq!(
            names(&conn, "SELECT name FROM labels ORDER BY id"),
            ["Q&A", "R&amp;D", "r&d"]
        );
        assert_eq!(
            names(&conn, "SELECT title FROM issues ORDER BY id"),
            [
                "Fix \"quotes\" & it's <b>",
                "Leaks &amp; and &lt; in output",
                "Sprite & Position; untouched"
            ]
        );
        assert_eq!(names(&conn, "SELECT title FROM pages"), ["Each<T> it's"]);

        let module =
            crate::db::queries::resolve_module_name(&conn, 1, "Wallpaper & Polish").unwrap();
        assert_eq!(module, 1);
        assert_eq!(
            names(
                &conn,
                "SELECT title FROM search_index WHERE entity_type = 'page'"
            ),
            ["Each<T> it's"],
            "search indexes the decoded title"
        );
    }

    #[test]
    fn unescape_migration_leaves_unchanged_rows_unwritten() {
        let conn = seeded();
        // Inserted with an explicit timestamp: an UPDATE would be overwritten
        // by the updated_at triggers.
        conn.execute_batch(
            "INSERT INTO modules(id,project_id,name,updated_at) VALUES
                 (6,1,'Tom & Jerry; Co','2000-01-01 00:00:00'),
                 (7,1,'Infra &amp; Ops two','2000-01-01 00:00:00');",
        )
        .unwrap();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
        let untouched_seq = count("SELECT seq FROM issues WHERE id = 3");
        let audit_before = count("SELECT count(*) FROM audit_log");

        run(&conn).unwrap();

        assert_eq!(
            names(&conn, "SELECT updated_at FROM modules WHERE id = 6"),
            ["2000-01-01 00:00:00"],
            "a name with no entity is not rewritten"
        );
        assert_ne!(
            names(&conn, "SELECT updated_at FROM modules WHERE id = 7"),
            ["2000-01-01 00:00:00"],
            "a decoded name is"
        );
        assert_eq!(count("SELECT seq FROM issues WHERE id = 3"), untouched_seq);
        // Three modules, one folder, two issue titles and one page title
        // record an update; labels have no update audit trigger.
        assert_eq!(count("SELECT count(*) FROM audit_log") - audit_before, 7);
    }
}

#[cfg(test)]
mod plan_step_resolution_tests {
    use super::run;
    use super::tests::migrated_up_to;

    fn step_done(conn: &rusqlite::Connection, id: i64) -> i64 {
        conn.query_row("SELECT done FROM plan_steps WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
    }

    /// LIF-485: steps already mirroring a cancelled issue are resolved by the
    /// upgrade, but only in active plans, and the backfill is audited.
    #[test]
    fn upgrade_resolves_steps_of_cancelled_issues_in_active_plans() {
        let conn = migrated_up_to(61);
        conn.execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES (1,'P','PSR');
             INSERT INTO issues(id,project_id,sequence,title,status) VALUES
                 (1,1,1,'dropped','cancelled'),
                 (2,1,2,'open','todo');
             INSERT INTO plans(id,project_id,sequence,title,status) VALUES
                 (1,1,1,'live','active'),
                 (2,1,2,'frozen','archived');
             INSERT INTO plan_steps(id,plan_id,title,issue_id) VALUES
                 (1,1,'cancelled mirror',1),
                 (2,1,'open mirror',2),
                 (3,2,'frozen mirror',1);",
        )
        .unwrap();

        run(&conn).unwrap();

        assert_eq!(step_done(&conn, 1), 1, "cancelled mirror is resolved");
        assert_eq!(step_done(&conn, 2), 0, "open mirror is untouched");
        assert_eq!(step_done(&conn, 3), 0, "archived plans stay frozen");
        let audited: i64 = conn
            .query_row(
                "SELECT count(*) FROM audit_log
                  WHERE entity_type = 'plan_step' AND entity_id = 1
                    AND action = 'auto-complete' AND issue_id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(audited, 1);
    }
}

#[cfg(test)]
mod plan_auto_complete_tests {
    use super::run;
    use super::tests::migrated_up_to;

    /// LIF-493: active plans that are already fully resolved complete on
    /// upgrade, audited; plans with an open step, no steps, or a frozen
    /// status keep their status.
    #[test]
    fn upgrade_completes_fully_resolved_active_plans() {
        let conn = migrated_up_to(62);
        conn.execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES (1,'P','PAC');
             INSERT INTO plans(id,project_id,sequence,title,status) VALUES
                 (1,1,1,'finished','active'),
                 (2,1,2,'open step','active'),
                 (3,1,3,'stepless','active'),
                 (4,1,4,'archived','archived');
             INSERT INTO plan_steps(plan_id,title,done) VALUES
                 (1,'a',1), (1,'b',1),
                 (2,'a',1), (2,'b',0),
                 (4,'a',1);",
        )
        .unwrap();

        run(&conn).unwrap();

        let status = |id: i64| -> String {
            conn.query_row("SELECT status FROM plans WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(status(1), "done");
        assert_eq!(status(2), "active");
        assert_eq!(status(3), "active");
        assert_eq!(status(4), "archived");
        let audited: Vec<i64> = conn
            .prepare(
                "SELECT entity_id FROM audit_log
                  WHERE entity_type = 'plan' AND action = 'auto-complete'",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(audited, [1]);
    }
}

#[cfg(test)]
mod page_audit_diff_tests {
    use super::run;
    use super::tests::migrated_up_to;

    /// LIF-486: existing full-content page edits are rewritten into diffs on
    /// upgrade; every other audit row, title edits on the same page included,
    /// is left exactly as it was.
    #[test]
    fn upgrade_rewrites_stored_page_content_edits_into_diffs() {
        let conn = migrated_up_to(super::PAGE_AUDIT_DIFF_MIGRATION);
        let body: String = (1..=200)
            .map(|n| format!("line {n}\n"))
            .collect::<Vec<_>>()
            .concat();
        conn.execute_batch("INSERT INTO projects(id,name,identifier) VALUES (1,'P','PAD');")
            .unwrap();
        conn.execute(
            "INSERT INTO pages(id,project_id,sequence,title,content) VALUES (1,1,1,'Doc',?1)",
            [&body],
        )
        .unwrap();
        conn.execute(
            "UPDATE pages SET content = ?1, title = 'Doc 2' WHERE id = 1",
            [body.replace("line 100\n", "line one hundred\n")],
        )
        .unwrap();
        let full_size: i64 = conn
            .query_row(
                "SELECT length(old_value) + length(new_value) FROM audit_log WHERE field = 'content'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(full_size > 2 * 1500);
        let untouched =
            |conn: &rusqlite::Connection| -> Vec<(i64, String, Option<String>, Option<String>)> {
                conn.prepare(
                    "SELECT id, action || ':' || COALESCE(field, ''), old_value, new_value
                 FROM audit_log WHERE COALESCE(field, '') NOT IN ('content', 'content_diff')
                 ORDER BY id",
                )
                .unwrap()
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
            };
        let others = untouched(&conn);
        assert!(others.iter().any(|(_, kind, _, _)| kind == "update:title"));

        run(&conn).unwrap();

        let (field, old, new): (String, Option<String>, String) = conn
            .query_row(
                "SELECT field, old_value, new_value FROM audit_log
                 WHERE entity_type = 'page' AND action = 'update'
                   AND field IN ('content', 'content_diff')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(field, "content_diff");
        assert_eq!(old, None);
        assert!(new.contains("-line 100\n+line one hundred\n"), "{new}");
        assert!((new.len() as i64) < full_size / 10, "{new}");
        assert_eq!(untouched(&conn), others);
    }
}
