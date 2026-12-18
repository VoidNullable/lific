//! Format-native, non-destructive config writers for `lific connect`.
//!
//! The cardinal rule: **never destroy a user's config.** Each writer reads the
//! existing file (if any), inserts or replaces only Lific's own entry under the
//! client's top-level key, and writes the rest back untouched. If a file exists
//! but doesn't parse (e.g. JSONC with comments, which OpenCode/Crush/Zed allow),
//! we refuse to modify it and hand back the snippet to merge by hand.
//!
//! JSON: `serde_json` round-trip, pretty-printed with a trailing newline.
//! TOML: `toml_edit` document round-trip — preserves the user's existing
//!       formatting and comments, setting only `[mcp_servers.lific]`.
//! YAML: `serde_yaml` round-trip (YAML comments are lost — this is called out
//!       in the per-client notes surfaced to the user).

use std::path::{Path, PathBuf};

use super::clients::{CompiledEntry, Format};

/// What a write did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The file did not exist and was created.
    Created,
    /// The file existed and Lific's entry was inserted or replaced in place.
    Updated,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Created => "created",
            Action::Updated => "updated",
        }
    }
}

/// A serialized config and the kind of edit it represents.
pub struct Rendered {
    pub contents: String,
    pub action: Action,
}

/// Error from a writer that a caller should surface as a per-client failure
/// (and keep going with the other clients).
#[derive(Debug)]
pub struct WriteError {
    pub message: String,
    /// A snippet the user can paste to merge manually, when we refused to touch
    /// an unparseable file.
    pub manual_snippet: Option<String>,
}

impl WriteError {
    pub(super) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            manual_snippet: None,
        }
    }

    fn with_snippet(message: impl Into<String>, snippet: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            manual_snippet: Some(snippet.into()),
        }
    }
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for WriteError {}

/// Check the same merge as a write, but return only our proposed entry.
/// Other servers, their credentials and user settings never reach stdout.
pub fn preview(path: &Path, format: Format, entry: &CompiledEntry) -> Result<Rendered, WriteError> {
    let mut snippet = render_from(None, format, entry)?;
    if let Some(existing) = read_existing(path)? {
        snippet.action = render_from(Some(&existing), format, entry)?.action;
    }
    Ok(snippet)
}

pub(super) fn manual_snippet(format: Format, entry: &CompiledEntry) -> String {
    match format {
        Format::Json => manual_json_snippet(entry),
        Format::Toml => manual_toml_snippet(entry),
        Format::Yaml => manual_yaml_snippet(entry),
    }
}

pub(crate) fn config_contents(path: &Path) -> Result<Option<String>, WriteError> {
    read_existing(path).map(|existing| existing.map(|file| file.contents))
}

/// Merge `entry` into an already-read file. Split out so the write path reads
/// the existing config exactly once — the same open descriptor supplies both
/// the contents we merge into and the mode we preserve, leaving no window for
/// the file to be swapped between the two.
fn render_from(
    existing: Option<&Existing>,
    format: Format,
    entry: &CompiledEntry,
) -> Result<Rendered, WriteError> {
    let action = if existing.is_some() {
        Action::Updated
    } else {
        Action::Created
    };
    let existing_str = existing.map_or("", |e| e.contents.as_str());
    let contents = match format {
        Format::Json => render_json(existing_str, entry)?,
        Format::Toml => render_toml(existing_str, entry)?,
        Format::Yaml => render_yaml(existing_str, entry)?,
    };
    Ok(Rendered { contents, action })
}

/// Merge `entry` into the config at `path` and write it back, creating parent
/// directories as needed. Returns whether the file was created or updated.
///
/// Stage, publish and keep in one go, for callers with nothing else that has
/// to succeed alongside the file. `lific connect` drives the three steps
/// itself when a new credential rides in the file (see [`Staged`]).
pub fn write(path: &Path, format: Format, entry: &CompiledEntry) -> Result<Action, WriteError> {
    Ok(stage(path, format, entry)?.publish()?.keep())
}

/// The steps of a write that tests can make fail (see `faults`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Writing the staged file fails.
    StageWrite,
    /// Renaming the staged file over the config fails.
    Rename,
    /// Syncing the parent directory after the rename fails.
    SyncParent,
    /// Putting the original back during a rollback fails.
    Restore,
}

/// Test-only fault injection for the stage and publish steps, so the rollback
/// paths can be exercised without breaking a real filesystem. Thread-local:
/// each test runs its writes on its own thread.
#[cfg(test)]
pub(crate) mod faults {
    use std::cell::Cell;

    pub(crate) use super::Fault;

    thread_local! {
        static ARMED: Cell<Option<Fault>> = const { Cell::new(None) };
    }

    /// Arm `fault` for the next matching step on this thread.
    pub(crate) fn arm(fault: Fault) {
        ARMED.with(|armed| armed.set(Some(fault)));
    }

    pub(crate) fn clear() {
        ARMED.with(|armed| armed.set(None));
    }

    /// Fire (and disarm) `fault` if it is the armed one.
    pub(super) fn hit(fault: Fault) -> bool {
        ARMED.with(|armed| {
            if armed.get() == Some(fault) {
                armed.set(None);
                true
            } else {
                false
            }
        })
    }
}

#[cfg(test)]
fn injected(fault: Fault) -> std::io::Result<()> {
    if faults::hit(fault) {
        Err(std::io::Error::other(format!("injected {fault:?} failure")))
    } else {
        Ok(())
    }
}

#[cfg(not(test))]
#[expect(clippy::unnecessary_wraps, reason = "fallible under test")]
#[inline]
fn injected(_fault: Fault) -> std::io::Result<()> {
    Ok(())
}

/// A merged config written and synced next to its destination, not yet
/// visible at the destination.
///
/// Staging does everything that can fail on the user's file without changing
/// it: read, parse, merge, permission checks, writing and syncing the new
/// bytes. [`Staged::publish`] then makes it visible with one rename, and the
/// [`Published`] it returns can still put the original back. Dropping a
/// `Staged` removes the staging file and any directories staging created.
pub struct Staged {
    path: PathBuf,
    parent: PathBuf,
    tmp: PathBuf,
    staging: Option<tempfile::TempDir>,
    action: Action,
    original: Option<Existing>,
    replacement: String,
    /// Directories staging had to create, deepest first.
    created_dirs: Vec<PathBuf>,
}

/// Render `entry` into the config at `path` and stage the result. Nothing at
/// `path` changes; see [`Staged`].
pub fn stage(path: &Path, format: Format, entry: &CompiledEntry) -> Result<Staged, WriteError> {
    let existing = read_existing(path)?;
    let rendered = render_from(existing.as_ref(), format, entry)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let parent_existed = parent.exists();
    let created_dirs = create_parents(&parent)?;
    match stage_into(path, &parent, parent_existed, existing.as_ref(), &rendered) {
        Ok((staging, tmp)) => Ok(Staged {
            path: path.to_path_buf(),
            parent,
            tmp,
            staging: Some(staging),
            action: rendered.action,
            original: existing,
            replacement: rendered.contents,
            created_dirs,
        }),
        Err(e) => {
            remove_created_dirs(&created_dirs);
            Err(e)
        }
    }
}

fn stage_into(
    path: &Path,
    parent: &Path,
    parent_existed: bool,
    existing: Option<&Existing>,
    rendered: &Rendered,
) -> Result<(tempfile::TempDir, PathBuf), WriteError> {
    // Only embedded credentials make this file secret-bearing. Environment
    // variable references are configuration, not credential material.
    let secret = rendered.contents.contains("lific_sk-") || rendered.contents.contains("lific_at_");
    if secret && path.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
        if parent_existed {
            set_private_dir(parent)?;
        } else {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).map_err(
                    |e| WriteError::new(format!("failed to secure {}: {e}", parent.display())),
                )?;
            }
        }
    }
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let staging = builder
        .prefix(".lific-config-")
        .tempdir_in(parent)
        .map_err(|e| WriteError::new(format!("could not create config staging directory: {e}")))?;
    let tmp = staging.path().join(path.file_name().unwrap_or_default());
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // The mode comes from the descriptor we already read the file through,
        // never from a fresh lookup of the pathname: a config swapped for a
        // symlink between the read and the write cannot dictate the mode of
        // the regular file we publish in its place.
        let mode = if secret {
            0o600
        } else {
            existing
                .map(|existing| existing.mode)
                .filter(|mode| *mode != 0)
                .unwrap_or(0o666)
        };
        options.mode(mode).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = existing;
    let mut file = options
        .open(&tmp)
        .map_err(|e| WriteError::new(format!("failed to create config staging file: {e}")))?;
    injected(Fault::StageWrite)
        .and_then(|()| std::io::Write::write_all(&mut file, rendered.contents.as_bytes()))
        .map_err(|e| WriteError::new(format!("failed to write {}: {e}", path.display())))?;
    if secret {
        set_private_file(&file)?;
    }
    file.sync_all()
        .map_err(|e| WriteError::new(format!("failed to sync {}: {e}", path.display())))?;
    Ok((staging, tmp))
}

impl Staged {
    /// Make the staged config visible at its destination and flush the
    /// directory entry.
    ///
    /// The file at the destination must still be the one staging read: if
    /// another writer changed, replaced or created it in the meantime, this
    /// refuses rather than overwrite their edit. The original is kept (as a
    /// second link to the same file where the filesystem allows it, else a
    /// byte-for-byte copy with the same mode) until the returned
    /// [`Published`] is kept or rolled back. Any failure here, including the
    /// directory sync after the rename, puts the original back before
    /// returning the error.
    pub fn publish(mut self) -> Result<Published, WriteError> {
        let staging = self
            .staging
            .take()
            .expect("a Staged always holds its staging directory until published");
        let backup = match self.original.take() {
            None => {
                if std::fs::symlink_metadata(&self.path).is_ok() {
                    return Err(WriteError::new(format!(
                        "{} appeared while connecting; not overwriting it. Run connect again",
                        self.path.display()
                    )));
                }
                None
            }
            Some(original) => {
                let backup = staging.path().join(".original");
                preserve_original(&self.path, &backup, &original)?;
                Some(backup)
            }
        };

        let mut published = Published {
            path: std::mem::take(&mut self.path),
            parent: std::mem::take(&mut self.parent),
            staging: Some(staging),
            backup,
            replacement: std::mem::take(&mut self.replacement),
            created_dirs: std::mem::take(&mut self.created_dirs),
            action: self.action,
            settled: false,
        };

        if let Err(e) =
            injected(Fault::Rename).and_then(|()| std::fs::rename(&self.tmp, &published.path))
        {
            // Nothing moved: the destination is still the original. Only
            // the staging directory (and any directories staging created)
            // needs to go, which settling does.
            published.settled = true;
            published.discard_staging();
            remove_created_dirs(&published.created_dirs);
            return Err(WriteError::new(format!(
                "failed to finalize {}: {e}",
                published.path.display()
            )));
        }
        if let Err(e) = injected(Fault::SyncParent).and_then(|()| sync_dir(&published.parent)) {
            let message = format!("failed to sync {}: {e}", published.parent.display());
            return Err(match published.rollback() {
                Ok(()) => WriteError::new(message),
                Err(restore) => WriteError::new(format!("{message}; {restore}")),
            });
        }
        Ok(published)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        // Publishing moves the directories out; whatever is still here was
        // created for a write that never became visible.
        drop(self.staging.take());
        remove_created_dirs(&self.created_dirs);
    }
}

/// A config that is live at its destination, with the original still held so
/// it can be restored.
///
/// Call [`Published::keep`] once everything that had to succeed with the file
/// has, or [`Published::rollback`] if it did not. Dropping one without either
/// (a panic between publishing and committing, say) rolls back.
pub struct Published {
    path: PathBuf,
    parent: PathBuf,
    staging: Option<tempfile::TempDir>,
    backup: Option<PathBuf>,
    replacement: String,
    created_dirs: Vec<PathBuf>,
    action: Action,
    settled: bool,
}

impl Published {
    /// Keep the new config and discard the held original.
    pub fn keep(mut self) -> Action {
        self.settled = true;
        self.discard_staging();
        self.action
    }

    /// Put the original config back exactly as it was (or remove the file,
    /// and any directories staging created, if there was none).
    ///
    /// If the original cannot be put back, the staging directory holding it
    /// is left on disk and the error names where it is.
    pub fn rollback(mut self) -> Result<(), WriteError> {
        self.settled = true;
        self.restore()
    }

    fn discard_staging(&mut self) {
        drop(self.staging.take());
    }

    fn restore(&mut self) -> Result<(), WriteError> {
        // A failed commit releases SQLite's writer lock before we can
        // restore. Never undo a later reconnect or an intervening edit.
        let current = read_existing(&self.path);
        let restored = match (&self.backup, current) {
            (_, Ok(Some(file))) if file.contents == self.replacement => match &self.backup {
                Some(backup) => {
                    injected(Fault::Restore).and_then(|()| std::fs::rename(backup, &self.path))
                }
                None => injected(Fault::Restore).and_then(|()| std::fs::remove_file(&self.path)),
            },
            (None, Ok(None)) => Ok(()),
            _ => Err(std::io::Error::other(
                "config changed or became unreadable after publication",
            )),
        };
        if let Err(e) = restored {
            // Keep the original on disk rather than delete the only copy.
            let saved = match (&self.backup, self.staging.take()) {
                (Some(backup), Some(dir)) => format!(
                    "; the previous file is saved at {}",
                    dir.keep()
                        .join(backup.file_name().unwrap_or_default())
                        .display()
                ),
                _ => String::new(),
            };
            return Err(WriteError::new(format!(
                "could not restore {}: {e}{saved}",
                self.path.display()
            )));
        }
        // Best effort: the restore is already visible, and a directory sync
        // failing now has nothing left to undo.
        let _ = sync_dir(&self.parent);
        self.discard_staging();
        remove_created_dirs(&self.created_dirs);
        Ok(())
    }
}

impl Drop for Published {
    fn drop(&mut self) {
        if !self.settled {
            self.settled = true;
            let _ = self.restore();
        }
    }
}

/// Hold on to the file at `path` as `backup`, refusing if it is no longer the
/// file staging read.
///
/// A hard link keeps the very file (inode, owner, mode, contents), so a
/// rollback restores it exactly. Where links are unavailable, a copy of the
/// bytes staging read, with the same mode, stands in after a re-read confirms
/// nothing changed.
fn preserve_original(path: &Path, backup: &Path, original: &Existing) -> Result<(), WriteError> {
    let changed = || {
        WriteError::new(format!(
            "{} changed while connecting; not overwriting it. Run connect again",
            path.display()
        ))
    };
    if std::fs::hard_link(path, backup).is_ok() {
        if read_unlinked(backup).is_some_and(|current| current.same_as(original)) {
            return Ok(());
        }
        let _ = std::fs::remove_file(backup);
        return Err(changed());
    }
    match read_existing(path) {
        Ok(Some(current)) if current.same_as(original) => {}
        _ => return Err(changed()),
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(original.mode).custom_flags(libc::O_NOFOLLOW);
    }
    let copied = options.open(backup).and_then(|mut file| {
        std::io::Write::write_all(&mut file, original.contents.as_bytes())?;
        file.sync_all()
    });
    copied.map_err(|e| {
        WriteError::new(format!(
            "could not keep a copy of {} before replacing it: {e}",
            path.display()
        ))
    })
}

/// Read a regular file without following a symlink and without the hard-link
/// refusal `read_existing` applies (the backup link is deliberately a second
/// name for the original).
fn read_unlinked(path: &Path) -> Option<Existing> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.file_type().is_file() {
        return None;
    }
    let mut contents = String::new();
    file.read_to_string(&mut contents).ok()?;
    Some(Existing {
        contents,
        #[cfg(unix)]
        mode: {
            use std::os::unix::fs::MetadataExt;
            metadata.mode() & 0o777
        },
    })
}

/// Create `parent` and any missing ancestors, returning the ones created,
/// deepest first, so a rollback can remove exactly those.
fn create_parents(parent: &Path) -> Result<Vec<PathBuf>, WriteError> {
    let mut missing = Vec::new();
    let mut current = Some(parent);
    while let Some(dir) = current {
        if dir.as_os_str().is_empty() || std::fs::symlink_metadata(dir).is_ok() {
            break;
        }
        missing.push(dir.to_path_buf());
        current = dir.parent();
    }
    if !missing.is_empty() {
        std::fs::create_dir_all(parent)
            .map_err(|e| WriteError::new(format!("failed to create {}: {e}", parent.display())))?;
    }
    Ok(missing)
}

/// Remove directories a failed stage or a rollback created, deepest first.
/// Stops at the first one that is not empty (someone else put something in
/// it), so nothing but our own empty directories is ever removed.
fn remove_created_dirs(dirs: &[PathBuf]) {
    for dir in dirs {
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
    }
}

/// Flush the directory entry the rename above created, so a crash right after
/// `connect` cannot leave the config missing even though the write reported
/// success. Unix only: Windows exposes no directory handle to sync, and
/// `fsync` on a directory has no meaning there.
#[cfg_attr(
    not(unix),
    expect(clippy::unnecessary_wraps, reason = "fallible on Unix")
)]
fn sync_dir(_dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(_dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg_attr(
    not(unix),
    expect(clippy::unnecessary_wraps, reason = "fallible on Unix")
)]
fn set_private_file(_file: &std::fs::File) -> Result<(), WriteError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        _file
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|e| WriteError::new(format!("failed to tighten config staging file: {e}")))?;
    }
    Ok(())
}

#[cfg_attr(
    not(unix),
    expect(clippy::unnecessary_wraps, reason = "fallible on Unix")
)]
fn set_private_dir(_path: &Path) -> Result<(), WriteError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mode = std::fs::metadata(_path)
            .map_err(|e| WriteError::new(format!("failed to inspect {}: {e}", _path.display())))?
            .mode()
            & 0o777;
        if mode & 0o022 != 0 {
            return Err(WriteError::new(format!(
                "config directory {} is writable by group/others; remove group/other write permissions before writing embedded credentials",
                _path.display()
            )));
        }
    }
    Ok(())
}

/// An existing config file, read through one descriptor.
///
/// The permission bits travel with the contents on purpose. Publishing works
/// by writing a fresh file and renaming it over the old one, so the mode has
/// to be carried forward; taking it from a second lookup of the pathname would
/// mean the bytes we merged and the mode we applied could come from two
/// different files.
struct Existing {
    contents: String,
    /// Permission bits of the file the contents came from (unix only).
    #[cfg(unix)]
    mode: u32,
}

impl Existing {
    /// Same bytes and (on unix) the same permission bits.
    fn same_as(&self, other: &Existing) -> bool {
        #[cfg(unix)]
        let same_mode = self.mode == other.mode;
        #[cfg(not(unix))]
        let same_mode = true;
        self.contents == other.contents && same_mode
    }
}

/// Read the file if present. `Ok(None)` = doesn't exist. An unreadable file is
/// an error (permissions, etc.).
///
/// A symlink at `path` is refused rather than followed. Following one would
/// read whatever it points at — potentially a file full of secrets that has
/// nothing to do with MCP — merge Lific's entry into it, and then publish the
/// result as a brand new regular file at `path` wearing a mode we inferred
/// from the link. The target's contents would land in a file the target's own
/// permissions never sanctioned. Refusing is also what a user means by
/// symlinking a config: edit the target, not the link.
#[cfg(unix)]
fn read_existing(path: &Path) -> Result<Option<Existing>, WriteError> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let mut options = std::fs::OpenOptions::new();
    options.read(true).custom_flags(libc::O_NOFOLLOW);
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            // O_NOFOLLOW turns a symlink into ELOOP; say so plainly rather
            // than handing back the raw errno.
            if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(WriteError::new(format!(
                    "{} is a symlink; edit the file it points at instead",
                    path.display()
                )));
            }
            return Err(WriteError::new(format!(
                "failed to read {}: {e}",
                path.display()
            )));
        }
    };
    let metadata = file
        .metadata()
        .map_err(|e| WriteError::new(format!("failed to inspect {}: {e}", path.display())))?;
    if !metadata.file_type().is_file() {
        return Err(WriteError::new(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    // A hard link means another name still points at this inode. Renaming over
    // it silently detaches that other name from the config we just updated.
    if metadata.nlink() != 1 {
        return Err(WriteError::new(format!(
            "{} is hard-linked; resolve the extra link before writing",
            path.display()
        )));
    }
    let mut contents = String::new();
    file.read_to_string(&mut contents)
        .map_err(|e| WriteError::new(format!("failed to read {}: {e}", path.display())))?;
    Ok(Some(Existing {
        contents,
        mode: metadata.mode() & 0o777,
    }))
}

#[cfg(not(unix))]
fn read_existing(path: &Path) -> Result<Option<Existing>, WriteError> {
    match std::fs::read_to_string(path) {
        Ok(contents) => Ok(Some(Existing { contents })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(WriteError::new(format!(
            "failed to read {}: {e}",
            path.display()
        ))),
    }
}

// ── JSON ─────────────────────────────────────────────────────

fn render_json(existing: &str, entry: &CompiledEntry) -> Result<String, WriteError> {
    // `existing` is "" when the file is absent; treat that as an empty object.
    let mut root: serde_json::Value = if existing.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(existing).map_err(|e| {
            WriteError::with_snippet(
                format!(
                    "existing config is not valid JSON at line {}, column {}; not modifying it. Merge this in by hand:",
                    e.line(), e.column()
                ),
                manual_json_snippet(entry),
            )
        })?
    };

    let serde_json::Value::Object(root_map) = &mut root else {
        return Err(WriteError::with_snippet(
            "existing config is not a JSON object; not modifying it. Merge this in by hand:",
            manual_json_snippet(entry),
        ));
    };

    // Get-or-create the top-level object (mcpServers / servers / mcp / ...).
    let top = root_map
        .entry(entry.top_key.clone())
        .or_insert_with(|| serde_json::json!({}));
    let serde_json::Value::Object(top_map) = top else {
        return Err(WriteError::with_snippet(
            format!(
                "existing `{}` is not an object; not modifying it. Merge this in by hand:",
                entry.top_key
            ),
            manual_json_snippet(entry),
        ));
    };

    // Insert/replace only our own server entry, preserving siblings.
    top_map.insert(entry.name.clone(), entry.value.clone());

    let mut out = serde_json::to_string_pretty(&root)
        .map_err(|e| WriteError::new(format!("failed to serialize JSON: {e}")))?;
    out.push('\n');
    Ok(out)
}

/// The minimal `{ "<top_key>": { "<name>": <value> } }` snippet for manual merge.
fn manual_json_snippet(entry: &CompiledEntry) -> String {
    let snippet = serde_json::json!({
        entry.top_key.clone(): { entry.name.clone(): entry.value.clone() }
    });
    serde_json::to_string_pretty(&snippet).unwrap_or_default()
}

// ── TOML (Codex) ─────────────────────────────────────────────

fn render_toml(existing: &str, entry: &CompiledEntry) -> Result<String, WriteError> {
    use toml_edit::{DocumentMut, Item, Table};

    let mut doc: DocumentMut = if existing.trim().is_empty() {
        DocumentMut::new()
    } else {
        existing.parse::<DocumentMut>().map_err(|e| {
            // The full TOML diagnostic prints the offending source line.
            let location = e.span().map_or_else(String::new, |span| {
                format!(" at byte {}", span.start)
            });
            WriteError::with_snippet(
                format!("existing config.toml does not parse{location}; not modifying it. Merge by hand:"),
                manual_toml_snippet(entry),
            )
        })?
    };

    // entry.top_key is the dotted table path, e.g. "mcp_servers.lific".
    let parts: Vec<&str> = entry.top_key.split('.').collect();

    // Build our leaf table from the compiled JSON object.
    let mut leaf = Table::new();
    let obj = entry
        .value
        .as_object()
        .ok_or_else(|| WriteError::new("internal: codex compiled value must be an object"))?;
    for (k, v) in obj {
        leaf.insert(k, json_to_toml_value(v)?);
    }

    // Descend/create the parent tables, marking intermediate tables implicit so
    // they render as `[mcp_servers.lific]` rather than an empty `[mcp_servers]`.
    let mut current = doc.as_table_mut();
    let last = parts.len() - 1;
    for part in &parts[..last] {
        let sub = current.entry(part).or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        });
        current = sub.as_table_mut().ok_or_else(|| {
            WriteError::with_snippet(
                format!("existing `{part}` in config.toml is not a table; not modifying it. Merge by hand:"),
                manual_toml_snippet(entry),
            )
        })?;
    }
    current.insert(parts[last], Item::Table(leaf));

    Ok(doc.to_string())
}

/// Convert a JSON scalar/array/object (the compiled entry's shape) into a
/// toml_edit value. Codex entries carry strings, string arrays, and — for the
/// stdio agent token (LIFIC-18) — a nested `env` object of strings.
fn json_to_toml_value(v: &serde_json::Value) -> Result<toml_edit::Item, WriteError> {
    use toml_edit::{Array, InlineTable, Item, Value, value};
    match v {
        serde_json::Value::String(s) => Ok(value(s.as_str())),
        serde_json::Value::Bool(b) => Ok(value(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(value(i))
            } else if let Some(f) = n.as_f64() {
                Ok(value(f))
            } else {
                Err(WriteError::new("unsupported TOML number"))
            }
        }
        serde_json::Value::Array(arr) => {
            let mut a = Array::new();
            for item in arr {
                match item {
                    serde_json::Value::String(s) => a.push(s.as_str()),
                    serde_json::Value::Bool(b) => a.push(*b),
                    other => {
                        return Err(WriteError::new(format!(
                            "unsupported TOML array element: {other}"
                        )));
                    }
                }
            }
            Ok(Item::Value(Value::Array(a)))
        }
        // A nested string-only object becomes an inline table, mirroring how
        // a tool's stdio `env = { LIFIC_TOKEN = "..." }` is conventionally
        // written. The key carries the token (LIFIC-18).
        serde_json::Value::Object(map) => {
            let mut inline = InlineTable::new();
            for (k, vv) in map {
                let s = vv.as_str().ok_or_else(|| {
                    WriteError::new(format!("unsupported TOML object value for `{k}`"))
                })?;
                inline.insert(k, Value::from(s.to_string()));
            }
            Ok(Item::Value(Value::InlineTable(inline)))
        }
        serde_json::Value::Null => Err(WriteError::new("unsupported TOML value: null")),
    }
}

fn manual_toml_snippet(entry: &CompiledEntry) -> String {
    use toml_edit::{DocumentMut, Item, Table};
    // Render a standalone document containing only our table.
    let mut doc = DocumentMut::new();
    let parts: Vec<&str> = entry.top_key.split('.').collect();

    let mut leaf = Table::new();
    if let Some(obj) = entry.value.as_object() {
        for (k, v) in obj {
            if let Ok(item) = json_to_toml_value(v) {
                leaf.insert(k, item);
            }
        }
    }

    let mut current = doc.as_table_mut();
    let last = parts.len() - 1;
    for part in &parts[..last] {
        let sub = current.entry(part).or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        });
        match sub.as_table_mut() {
            Some(t) => current = t,
            None => return doc.to_string(),
        }
    }
    current.insert(parts[last], Item::Table(leaf));
    doc.to_string()
}

// ── YAML (Goose) ─────────────────────────────────────────────

fn render_yaml(existing: &str, entry: &CompiledEntry) -> Result<String, WriteError> {
    let mut root: serde_yaml::Value = if existing.trim().is_empty() {
        serde_yaml::Value::Mapping(serde_yaml::Mapping::new())
    } else {
        serde_yaml::from_str(existing).map_err(|e| {
            let location = e.location().map_or_else(String::new, |loc| {
                format!(" at line {}, column {}", loc.line(), loc.column())
            });
            WriteError::with_snippet(
                format!("existing config.yaml does not parse{location}; not modifying it. Merge by hand:"),
                manual_yaml_snippet(entry),
            )
        })?
    };

    let serde_yaml::Value::Mapping(root_map) = &mut root else {
        return Err(WriteError::with_snippet(
            "existing config.yaml is not a mapping; not modifying it. Merge by hand:",
            manual_yaml_snippet(entry),
        ));
    };

    let top_key = serde_yaml::Value::String(entry.top_key.clone());
    let top = root_map
        .entry(top_key)
        .or_insert_with(|| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
    let serde_yaml::Value::Mapping(top_map) = top else {
        return Err(WriteError::with_snippet(
            format!(
                "existing `{}` is not a mapping; not modifying it. Merge by hand:",
                entry.top_key
            ),
            manual_yaml_snippet(entry),
        ));
    };

    let value_yaml: serde_yaml::Value = serde_yaml::to_value(&entry.value)
        .map_err(|e| WriteError::new(format!("failed to convert value to YAML: {e}")))?;
    top_map.insert(serde_yaml::Value::String(entry.name.clone()), value_yaml);

    serde_yaml::to_string(&root)
        .map_err(|e| WriteError::new(format!("failed to serialize YAML: {e}")))
}

fn manual_yaml_snippet(entry: &CompiledEntry) -> String {
    let mut top = serde_yaml::Mapping::new();
    let value_yaml = serde_yaml::to_value(&entry.value).unwrap_or(serde_yaml::Value::Null);
    top.insert(serde_yaml::Value::String(entry.name.clone()), value_yaml);
    let mut root = serde_yaml::Mapping::new();
    root.insert(
        serde_yaml::Value::String(entry.top_key.clone()),
        serde_yaml::Value::Mapping(top),
    );
    serde_yaml::to_string(&serde_yaml::Value::Mapping(root)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::connect::clients::{ServerConfig, find_client};

    fn remote() -> ServerConfig {
        ServerConfig::remote("http://127.0.0.1:3456/mcp", "lific_sk-live-K")
    }

    /// Scratch root for one test. Callers work inside a `proj` subdirectory
    /// that does not exist yet, matching the original fixture, where `write`
    /// has to create the parent itself. Dropping the guard removes
    /// everything, unwinding included.
    fn tmp() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        dir
    }

    fn private_dir(path: &Path) {
        std::fs::create_dir_all(path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    #[test]
    fn json_creates_file_when_absent() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        let path = dir.join("opencode.json");
        let entry = find_client("opencode").unwrap().compile(&remote());
        let action = write(&path, Format::Json, &entry).unwrap();
        assert_eq!(action, Action::Created);

        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.ends_with('\n'), "must end with a trailing newline");
        let v: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(v["mcp"]["lific"]["type"], "remote");
    }

    #[cfg(unix)]
    #[test]
    fn secret_config_is_owner_only_and_atomic() {
        use std::os::unix::fs::PermissionsExt;
        let guard = tmp();
        let dir = guard.path().join("proj");
        let path = dir.join("opencode.json");
        let entry = find_client("opencode").unwrap().compile(&remote());
        write(&path, Format::Json, &entry).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!std::fs::read_dir(&dir).unwrap().any(|entry| {
            entry
                .ok()
                .and_then(|entry| entry.file_name().to_str().map(str::to_owned))
                .is_some_and(|name| name.starts_with(".lific-config-"))
        }));
    }

    #[cfg(unix)]
    #[test]
    fn secret_config_allows_traversable_parent() {
        use std::os::unix::fs::PermissionsExt;

        let guard = tmp();
        let dir = guard.path().join("proj");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        let path = dir.join("opencode.json");
        let entry = find_client("opencode").unwrap().compile(&remote());
        write(&path, Format::Json, &entry).unwrap();

        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn json_preserves_sibling_servers_and_unrelated_keys() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("opencode.json");
        // Pre-existing config with another MCP server and unrelated top keys.
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&serde_json::json!({
                "theme": "dark",
                "mcp": {
                    "other": { "type": "remote", "url": "http://other" }
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let entry = find_client("opencode").unwrap().compile(&remote());
        let action = write(&path, Format::Json, &entry).unwrap();
        assert_eq!(action, Action::Updated);

        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // Unrelated key preserved verbatim.
        assert_eq!(v["theme"], "dark");
        // Sibling server preserved verbatim.
        assert_eq!(v["mcp"]["other"]["url"], "http://other");
        // Our entry added.
        assert_eq!(v["mcp"]["lific"]["url"], "http://127.0.0.1:3456/mcp");
    }

    #[test]
    fn json_replaces_existing_lific_entry_not_duplicates() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("opencode.json");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&serde_json::json!({
                "mcp": { "lific": { "type": "remote", "url": "http://stale" } }
            }))
            .unwrap(),
        )
        .unwrap();

        let entry = find_client("opencode").unwrap().compile(&remote());
        write(&path, Format::Json, &entry).unwrap();

        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["mcp"]["lific"]["url"], "http://127.0.0.1:3456/mcp");
        // Exactly one lific key (object semantics guarantee no dup, but assert
        // the map has just the one server we expect).
        assert_eq!(v["mcp"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn json_refuses_to_touch_unparseable_jsonc_and_returns_snippet() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("opencode.json");
        // JSONC with a comment — valid for OpenCode but not strict JSON.
        let original = "{\n  // my config\n  \"mcp\": {}\n}\n";
        std::fs::write(&path, original).unwrap();

        let entry = find_client("opencode").unwrap().compile(&remote());
        let err = write(&path, Format::Json, &entry).unwrap_err();
        assert!(err.manual_snippet.is_some(), "must hand back a snippet");
        let snippet = err.manual_snippet.unwrap();
        assert!(snippet.contains("lific"));
        // File must be byte-for-byte unchanged.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn toml_sets_only_our_table_and_preserves_comments() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("config.toml");
        let original =
            "# Codex config\nmodel = \"gpt-5\"\n\n[mcp_servers.other]\nurl = \"http://other\"\n";
        std::fs::write(&path, original).unwrap();

        let entry = find_client("codex").unwrap().compile(&remote());
        let action = write(&path, Format::Toml, &entry).unwrap();
        assert_eq!(action, Action::Updated);

        let written = std::fs::read_to_string(&path).unwrap();
        // Comment preserved.
        assert!(
            written.contains("# Codex config"),
            "comment must survive: {written}"
        );
        // Unrelated top-level key preserved.
        assert!(written.contains("model = \"gpt-5\""));
        // Sibling server preserved.
        assert!(written.contains("[mcp_servers.other]"));
        // Our table added with the env-var token and no inline key.
        let doc: toml_edit::DocumentMut = written.parse().unwrap();
        assert_eq!(
            doc["mcp_servers"]["lific"]["url"].as_str(),
            Some("http://127.0.0.1:3456/mcp")
        );
        assert_eq!(
            doc["mcp_servers"]["lific"]["bearer_token_env_var"].as_str(),
            Some("LIFIC_API_KEY")
        );
        assert!(
            !written.contains("lific_sk-live-K"),
            "must not inline the key"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            write(&path, Format::Toml, &entry).unwrap();
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o644,
                "reference-only config must not be tightened"
            );
        }
    }

    #[test]
    fn toml_creates_fresh_when_absent() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        let path = dir.join("config.toml");
        let entry = find_client("codex").unwrap().compile(&remote());
        let action = write(&path, Format::Toml, &entry).unwrap();
        assert_eq!(action, Action::Created);
        let doc: toml_edit::DocumentMut = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(
            doc["mcp_servers"]["lific"]["bearer_token_env_var"].as_str(),
            Some("LIFIC_API_KEY")
        );
    }

    #[test]
    fn toml_refuses_unparseable_and_returns_snippet() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("config.toml");
        let original = "this is = = not valid toml [[[\n";
        std::fs::write(&path, original).unwrap();
        let entry = find_client("codex").unwrap().compile(&remote());
        let err = write(&path, Format::Toml, &entry).unwrap_err();
        assert!(err.manual_snippet.is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn yaml_sets_extensions_lific_and_preserves_other_extensions() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("config.yaml");
        std::fs::write(
            &path,
            "GOOSE_MODEL: gpt-5\nextensions:\n  other:\n    type: stdio\n    cmd: foo\n",
        )
        .unwrap();

        let entry = find_client("goose").unwrap().compile(&remote());
        let action = write(&path, Format::Yaml, &entry).unwrap();
        assert_eq!(action, Action::Updated);

        let v: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // Unrelated top key preserved.
        assert_eq!(v["GOOSE_MODEL"].as_str(), Some("gpt-5"));
        // Sibling extension preserved.
        assert_eq!(v["extensions"]["other"]["cmd"].as_str(), Some("foo"));
        // Ours added.
        assert_eq!(
            v["extensions"]["lific"]["type"].as_str(),
            Some("streamable_http")
        );
        assert_eq!(
            v["extensions"]["lific"]["uri"].as_str(),
            Some("http://127.0.0.1:3456/mcp")
        );
    }

    /// A symlinked config is refused, not followed. The regression this
    /// guards: following the link would read the target's bytes, merge Lific's
    /// entry into them, and publish the result as a fresh regular file at the
    /// link's own path — copying whatever the target held (an agent token, a
    /// password) into a file the target's permissions never allowed.
    #[cfg(unix)]
    #[test]
    fn update_refuses_to_follow_a_config_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let target = dir.join("secrets.json");
        let original = serde_json::json!({ "password": "hunter2" }).to_string();
        std::fs::write(&target, &original).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();

        let path = dir.join("opencode.json");
        symlink(&target, &path).unwrap();

        let entry = find_client("opencode").unwrap().compile(&remote());
        let err = write(&path, Format::Json, &entry).unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");

        // The target is untouched, and the link is still a link — nothing was
        // published over it.
        assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // Nothing Lific-shaped was published anywhere in the directory, so the
        // target's secret was not copied into a new file either.
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                assert_eq!(entry.path(), target, "unexpected file {:?}", entry.path());
            }
        }
    }

    /// A dangling symlink is refused too: `create_new` would otherwise be
    /// irrelevant, and following it would create the target out of thin air.
    #[cfg(unix)]
    #[test]
    fn update_refuses_a_dangling_config_symlink() {
        use std::os::unix::fs::symlink;

        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("opencode.json");
        let missing = dir.join("nowhere.json");
        symlink(&missing, &path).unwrap();

        let entry = find_client("opencode").unwrap().compile(&remote());
        assert!(write(&path, Format::Json, &entry).is_err());
        assert!(!missing.exists(), "must not materialize the link's target");
    }

    /// A second name for the same inode means a rename would silently detach
    /// it from the config the user just updated.
    #[cfg(unix)]
    #[test]
    fn update_refuses_a_hard_linked_config() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("config.toml");
        std::fs::write(&path, "model = \"gpt-5\"\n").unwrap();
        std::fs::hard_link(&path, dir.join("config.toml.bak")).unwrap();

        let entry = find_client("codex").unwrap().compile(&remote());
        let err = write(&path, Format::Toml, &entry).unwrap_err();
        assert!(err.to_string().contains("hard-linked"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "model = \"gpt-5\"\n"
        );
    }

    /// The replacement wears the mode of the file we actually read, taken from
    /// that same descriptor rather than from a second look at the pathname.
    #[cfg(unix)]
    #[test]
    fn update_preserves_the_mode_of_the_file_it_read() {
        use std::os::unix::fs::PermissionsExt;

        let entry = find_client("codex").unwrap().compile(&remote());
        for mode in [0o600, 0o640, 0o644] {
            let guard = tmp();
            let dir = guard.path().join("proj");
            private_dir(&dir);
            let path = dir.join("config.toml");
            std::fs::write(&path, "model = \"gpt-5\"\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();

            write(&path, Format::Toml, &entry).unwrap();

            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                mode,
                "reference-only config must keep mode {mode:o}"
            );
            let doc: toml_edit::DocumentMut =
                std::fs::read_to_string(&path).unwrap().parse().unwrap();
            assert!(doc["mcp_servers"]["lific"].is_table());
            assert!(doc.to_string().contains("model = \"gpt-5\""));
        }
    }

    /// A rollback puts back the very file that was replaced (same inode,
    /// mode and bytes), and leaves no staging behind.
    #[cfg(unix)]
    #[test]
    fn rollback_restores_the_original_file_itself() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let guard = tmp();
        let dir = guard.path().join("proj");
        private_dir(&dir);
        let path = dir.join("opencode.json");
        let original = "{\"theme\":\"dark\"}\n";
        std::fs::write(&path, original).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let inode = std::fs::metadata(&path).unwrap().ino();

        let entry = find_client("opencode").unwrap().compile(&remote());
        let published = stage(&path, Format::Json, &entry)
            .unwrap()
            .publish()
            .unwrap();
        assert_ne!(std::fs::read_to_string(&path).unwrap(), original);
        published.rollback().unwrap();

        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert_eq!(meta.ino(), inode);
        assert_eq!(meta.nlink(), 1);
        assert_eq!(meta.permissions().mode() & 0o777, 0o640);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }

    /// Dropping a published config without keeping it rolls back, so a panic
    /// between publishing and committing cannot strand the new file.
    #[test]
    fn dropping_an_unkept_publish_rolls_back() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        let path = dir.join("opencode.json");
        let entry = find_client("opencode").unwrap().compile(&remote());
        let published = stage(&path, Format::Json, &entry)
            .unwrap()
            .publish()
            .unwrap();
        assert!(path.exists());
        drop(published);
        assert!(!path.exists());
        assert!(!dir.exists(), "the directory staging created goes too");
    }

    #[test]
    fn rollback_does_not_overwrite_a_newer_edit() {
        let dir = tmp();
        private_dir(dir.path());
        let path = dir.path().join("opencode.json");
        std::fs::write(&path, "{}").unwrap();
        let entry = find_client("opencode").unwrap().compile(&remote());
        let published = stage(&path, Format::Json, &entry)
            .unwrap()
            .publish()
            .unwrap();
        std::fs::write(&path, r#"{"newer":true}"#).unwrap();
        let error = published.rollback().unwrap_err();
        assert!(error.message.contains("previous file is saved"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), r#"{"newer":true}"#);
    }

    /// A staged write that is never published changes nothing and cleans up
    /// after itself, including directories it had to create.
    #[test]
    fn unpublished_stage_leaves_nothing() {
        let guard = tmp();
        let dir = guard.path().join("proj").join("nested");
        let path = dir.join("opencode.json");
        let entry = find_client("opencode").unwrap().compile(&remote());
        drop(stage(&path, Format::Json, &entry).unwrap());
        assert!(!guard.path().join("proj").exists());
    }

    #[test]
    fn preview_does_not_write_to_disk() {
        let guard = tmp();
        let dir = guard.path().join("proj");
        let path = dir.join("opencode.json");
        let entry = find_client("opencode").unwrap().compile(&remote());
        let rendered = preview(&path, Format::Json, &entry).unwrap();
        assert_eq!(rendered.action, Action::Created);
        assert!(rendered.contents.contains("lific"));
        // Nothing was written.
        assert!(!path.exists());
    }
}
