//! The store's Trash: one hidden folder under the store root, no manifest.
//!
//! Layout:
//! `<store>/.warp-notes/trash/<deleted-epoch-ms>-<4hex>/path` holds the
//! original store-relative path as text, and `payload` is the moved file or
//! folder. The id carries the deletion time, so purge is a prefix parse and a
//! restore never guesses where the entry came from. The folder is hidden and
//! every walker skips dot directories, including Warp Station's search.
//!
//! Emptying does not delete: the entries move, ids and all, under one
//! `emptied-<epoch-ms>` batch folder beside them, and the Undo toast puts the
//! batch back. A batch's id does not parse as an entry, so it is never listed
//! in the dialog; purge treats the batch like any other aged entry, so the
//! holding area still empties on the same 30-day policy.
//!
//! Trash is intentionally store-root-scoped even when the window is pinned to
//! one repo: the containment check must accept `<store>/.warp-notes/trash`,
//! which is outside `<store>/projects/<repo>`.

use crate::notes_store::{ensure_under_root, paste_rand16};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const APP_DIR: &str = ".warp-notes";
const TRASH_DIR: &str = "trash";
const PATH_FILE: &str = "path";
const PAYLOAD: &str = "payload";
/// The prefix of an emptied batch folder: `emptied-<epoch-ms>`. An entry id is
/// `<epoch-ms>-<4hex>`, so the two never parse as each other.
const EMPTIED_PREFIX: &str = "emptied-";

/// The app's Trash retention: an entry older than this is purged on launch.
pub const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// One Empty Trash press: the entries it parked, and the folder that holds
/// them until the Undo toast is dismissed or purge takes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptiedBatch {
    pub id: String,
    pub entries: Vec<TrashEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    pub id: String,
    pub path: PathBuf,
    pub deleted_at_ms: u128,
}

impl TrashEntry {
    /// The store-relative path as the UI and the path file spell it.
    pub fn relative(&self) -> String {
        self.path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// A short age for the Trash dialog: "just now", "5m ago", "2h ago", "3d ago".
pub fn age_label(deleted_at_ms: u128, now_ms: u128) -> String {
    let seconds = now_ms.saturating_sub(deleted_at_ms) / 1000;
    match seconds {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86_399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|age| age.as_millis())
        .unwrap_or(0)
}

fn trash_root(store_root: &Path) -> PathBuf {
    store_root.join(APP_DIR).join(TRASH_DIR)
}

fn path_from_text(text: &str) -> PathBuf {
    text.split('/').filter(|part| !part.is_empty()).collect()
}

/// The deletion stamp an entry's `<epoch>-<hex>` id carries; `None` for a
/// batch folder or anything else this app did not write as an entry.
fn entry_epoch(id: &str) -> Option<u128> {
    id.split_once('-')
        .and_then(|(stamp, _)| stamp.parse::<u128>().ok())
}

/// The stamp an emptied batch folder's `emptied-<epoch>` name carries.
fn batch_epoch(id: &str) -> Option<u128> {
    id.strip_prefix(EMPTIED_PREFIX)?.parse().ok()
}

/// One entry folder as `trash_entry` wrote it, or `None` while it is still
/// incomplete (a crash between the `path` file and the payload).
fn entry_at(dir: &Path, id: String) -> Option<TrashEntry> {
    let deleted_at_ms = entry_epoch(&id)?;
    let path_text = std::fs::read_to_string(dir.join(PATH_FILE)).ok()?;
    if !dir.join(PAYLOAD).exists() {
        return None;
    }
    Some(TrashEntry {
        id,
        path: path_from_text(&path_text),
        deleted_at_ms,
    })
}

/// Moves `target` into the store's Trash. The store root is deliberately a
/// separate argument from the tree's scope root: a repo-scoped window can
/// still delete a note without the trash folder failing containment.
pub fn trash_entry(store_root: &Path, target: &Path) -> anyhow::Result<TrashEntry> {
    ensure_under_root(store_root, target)?;
    if target == store_root {
        anyhow::bail!("the notes root cannot be moved to Trash");
    }
    let relative = relative_to_store(store_root, target)?;
    if relative
        .components()
        .next()
        .is_some_and(|part| part.as_os_str() == APP_DIR)
    {
        anyhow::bail!("the app's own folder cannot be moved to Trash");
    }

    let now = now_millis();
    let root = trash_root(store_root);
    std::fs::create_dir_all(&root)?;
    let id = loop {
        let candidate = format!("{now}-{:04x}", paste_rand16());
        if !root.join(&candidate).exists() {
            break candidate;
        }
    };
    let dir = root.join(&id);
    std::fs::create_dir_all(&dir)?;
    let path_text = relative.to_string_lossy().replace('\\', "/");
    if let Err(err) = std::fs::write(dir.join(PATH_FILE), &path_text) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(err.into());
    }
    if let Err(err) = std::fs::rename(target, dir.join(PAYLOAD)) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(err.into());
    }
    Ok(TrashEntry {
        id,
        path: relative,
        deleted_at_ms: now,
    })
}

/// Every complete entry, newest first. An id whose path file or payload is
/// missing is not listed; purge leaves it alone rather than deleting by guess.
/// An emptied batch is not an entry: its id is not an epoch-and-hex stamp, so
/// `entry_at` skips it and the dialog never lists the holding area.
pub fn list_trash(store_root: &Path) -> Vec<TrashEntry> {
    let Ok(entries) = std::fs::read_dir(trash_root(store_root)) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        if let Some(found_entry) = entry_at(&entry.path(), id) {
            found.push(found_entry);
        }
    }
    found.sort_by_key(|entry| std::cmp::Reverse(entry.deleted_at_ms));
    found
}

/// Puts the entry back where it came from. A collision keeps both sides: the
/// restored copy takes a ` (restored)` suffix instead of replacing the live
/// file.
pub fn restore_entry(store_root: &Path, entry: &TrashEntry) -> anyhow::Result<PathBuf> {
    let dir = trash_root(store_root).join(&entry.id);
    let payload = dir.join(PAYLOAD);
    if !payload.exists() {
        anyhow::bail!("the Trash entry is missing its payload");
    }
    let relative = &entry.path;
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        anyhow::bail!("the Trash entry points outside the store");
    }
    let original_target = store_root.join(relative);
    ensure_under_root(store_root, &original_target)?;
    if let Some(parent) = original_target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let target = if payload.is_file() {
        // the name is claimed with `create_new`, so the probe and the write
        // cannot disagree even when another window restores at the same moment
        let target = unique_restore_path(&original_target)?;
        // the name was claimed with an empty `create_new`; the restore is a
        // write into that claim, so a concurrent file can never be the target
        if let Err(err) = std::fs::copy(&payload, &target) {
            // nothing arrived at the target: drop the empty claim so the name
            // the user will see is not a zero-byte file
            let _ = std::fs::remove_file(&target);
            return Err(err.into());
        }
        // The copy landed. A payload that cannot then be removed leaves the
        // entry's own copy behind, which the purge will age out; that is a
        // tidiness problem. Deleting the *restored* file because of it was a
        // data problem: the note had already left the Trash, so the caller
        // reported a failed restore while the user's text was gone from both
        // places. The restored copy stays, and the Trash entry is retired
        // below either way.
        if let Err(err) = std::fs::remove_file(&payload) {
            tracing::warn!(
                "restored {} but could not retire its payload {}: {err}",
                target.display(),
                payload.display()
            );
        }
        target
    } else {
        // A folder's rename has no exclusive claim: an occupied name is tried
        // as the next ` (restored N)`, and a name another window took between
        // the probe and the rename is skipped rather than turned into a
        // permanent failure. A folder is never restored over an existing one.
        let mut version = 0usize;
        loop {
            let candidate = if version == 0 {
                original_target.clone()
            } else {
                suffixed_path(&original_target, Some(version))
            };
            if !candidate.exists() {
                match std::fs::rename(&payload, &candidate) {
                    Ok(()) => break candidate,
                    Err(err) => {
                        if candidate.exists() && version < 1000 {
                            version += 1;
                            continue;
                        }
                        return Err(err.into());
                    }
                }
            }
            if version >= 1000 {
                anyhow::bail!("no free name was found to restore into");
            }
            version += 1;
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    Ok(target)
}

/// Removes entries older than `max_age`. The caller decides the policy (the
/// app uses 30 days); the function is pure apart from the filesystem so the
/// clock can be pinned in a probe.
pub fn purge_trash(store_root: &Path, max_age: Duration) {
    purge_trash_at(store_root, now_millis(), max_age);
}

fn purge_trash_at(store_root: &Path, now_ms: u128, max_age: Duration) {
    let Ok(entries) = std::fs::read_dir(trash_root(store_root)) else {
        return;
    };
    let max_age_ms = max_age.as_millis();
    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        // a batch folder ages from the press that emptied it, so the holding
        // area follows the same 30-day policy as an entry
        let Some(deleted_at_ms) = batch_epoch(&id).or_else(|| entry_epoch(&id)) else {
            continue;
        };
        if now_ms.saturating_sub(deleted_at_ms) > max_age_ms {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Empty Trash: every entry moves, ids and all, under one
/// `emptied-<epoch-ms>` batch folder instead of being deleted. The folders are
/// only renamed, so a batch costs one `read_dir` and one `rename` per entry,
/// and the Undo toast can put the whole press back. An entry that will not move
/// is left where it is and reported, so a partial empty never lies about what
/// it kept.
pub fn empty_trash(store_root: &Path) -> anyhow::Result<EmptiedBatch> {
    empty_trash_at(store_root, now_millis())
}

fn empty_trash_at(store_root: &Path, now_ms: u128) -> anyhow::Result<EmptiedBatch> {
    let root = trash_root(store_root);
    let entries = list_trash(store_root);
    let batch_id = format!("{EMPTIED_PREFIX}{now_ms}");
    if entries.is_empty() {
        return Ok(EmptiedBatch {
            id: batch_id,
            entries: Vec::new(),
        });
    }
    let batch = root.join(&batch_id);
    std::fs::create_dir_all(&batch)?;
    let mut moved = Vec::with_capacity(entries.len());
    for entry in entries {
        match std::fs::rename(root.join(&entry.id), batch.join(&entry.id)) {
            Ok(()) => moved.push(entry),
            Err(err) => tracing::warn!("could not park {} in the emptied batch: {err}", entry.id),
        }
    }
    if moved.is_empty() {
        // never leave an empty batch folder behind for an empty press; `remove_dir`
        // refuses a non-empty folder, so a half-finished rename is never deleted
        let _ = std::fs::remove_dir(&batch);
    }
    Ok(EmptiedBatch {
        id: batch_id,
        entries: moved,
    })
}

/// Puts an emptied batch back among the live entries, so `list_trash` and
/// `restore_entry` see it again. Returns the entries that landed; one whose
/// folder would not move stays parked and is counted out.
pub fn restore_emptied(store_root: &Path, batch: &EmptiedBatch) -> Vec<TrashEntry> {
    let root = trash_root(store_root);
    let parked = root.join(&batch.id);
    let mut back = Vec::new();
    for entry in &batch.entries {
        if std::fs::rename(parked.join(&entry.id), root.join(&entry.id)).is_ok() {
            back.push(entry.clone());
        }
    }
    // an empty batch folder is the press's leftover, not an entry. `remove_dir`
    // refuses a non-empty folder, so an entry that would not move back stays
    // parked instead of being deleted with its batch.
    let _ = std::fs::remove_dir(&parked);
    back
}

fn relative_to_store(store_root: &Path, target: &Path) -> anyhow::Result<PathBuf> {
    if let Ok(relative) = target.strip_prefix(store_root)
        && !relative.as_os_str().is_empty()
    {
        return Ok(relative.to_path_buf());
    }
    let root = store_root.canonicalize()?;
    let target = target.canonicalize()?;
    let relative = target
        .strip_prefix(&root)
        .map_err(|_| anyhow::anyhow!("the path escapes the notes store"))?;
    Ok(relative.to_path_buf())
}

/// The path a restored file may land on without destroying a live file.
///
/// The file is written through an exclusive `create_new`: the first name the
/// filesystem accepts is the one used, so the probe and the write cannot
/// disagree even when another window is restoring the same entry at the same
/// moment. Running out of names is an error, never a reused path — the entry
/// stays in the Trash and the toast says why, which is the only safe answer
/// when every spelling a restore could take is occupied.
fn unique_restore_path(target: &Path) -> anyhow::Result<PathBuf> {
    // a file: the first name `create_new` accepts is the one the copy then
    // fills, so the probe and the write cannot disagree — not with this
    // process, and not with a second window restoring the same entry. The
    // original name is tried first, then ` (restored)`, then ` (restored 2)`
    // and on; running out is an error, never a name already rejected.
    if claim_file(target) {
        return Ok(target.to_path_buf());
    }
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let stem = target
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "restored".into());
    let extension = target
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    for version in 1..=1000 {
        let suffix = if version == 1 {
            " (restored)".to_string()
        } else {
            format!(" (restored {version})")
        };
        let candidate = parent.join(format!("{stem}{suffix}{extension}"));
        if claim_file(&candidate) {
            return Ok(candidate);
        }
    }
    anyhow::bail!("no free name was found to restore into")
}

/// Claims `path` for a file restore: true when this call created the (empty)
/// file, false when the name was already taken.
fn claim_file(path: &Path) -> bool {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(file) => {
            drop(file);
            true
        }
        Err(_) => false,
    }
}

/// The ` (restored N)` name beside `target`, for the folder case where the
/// filesystem's own `rename` still refuses an occupied path.
fn suffixed_path(target: &Path, version: Option<usize>) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let stem = target
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "restored".into());
    let extension = target
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let suffix = match version {
        None | Some(1) => " (restored)".to_string(),
        Some(version) => format!(" (restored {version})"),
    };
    parent.join(format!("{stem}{suffix}{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "{prefix}-{}-{:04x}",
            std::process::id(),
            paste_rand16()
        ))
    }

    fn seed_note(root: &Path) -> PathBuf {
        let note = root.join("projects/alpha/note.md");
        std::fs::create_dir_all(note.parent().unwrap()).unwrap();
        std::fs::write(&note, "body").unwrap();
        note
    }

    fn batch_folder(root: &Path, id: &str) -> PathBuf {
        root.join(APP_DIR).join(TRASH_DIR).join(id)
    }

    #[test]
    fn trash_restore_round_trip() {
        let root = scratch("warp-notes-trash");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);

        let entry = trash_entry(&root, &note).unwrap();
        assert!(!note.exists(), "the live copy is gone");
        assert_eq!(entry.relative(), "projects/alpha/note.md");
        let listed = list_trash(&root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, entry.path);

        let restored = restore_entry(&root, &entry).unwrap();
        assert_eq!(restored, note);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "body");
        assert!(list_trash(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A restore whose payload cannot be retired still leaves the note
    /// restored.
    ///
    /// The old path chained `copy(..).and_then(|_| remove_file(payload))` and,
    /// on any error, deleted the freshly restored copy. When the copy had
    /// already landed and only the payload removal failed — a file held open,
    /// a read-only Trash directory — the note existed nowhere: gone from the
    /// Trash entry the caller was told had failed, and re-deleted from the
    /// store. The restored file now stays, and only a copy failure is an
    /// error.
    #[cfg(unix)]
    #[test]
    fn a_restore_keeps_the_note_when_the_payload_cannot_be_removed() {
        use std::os::unix::fs::PermissionsExt;

        let root = scratch("warp-notes-trash-payload-locked");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        let entry = trash_entry(&root, &note).unwrap();

        // make the entry's own directory unwritable so `remove_file` fails
        // while `copy` out of it still works
        let dir = batch_folder(&root, &entry.id);
        let read_only = std::fs::Permissions::from_mode(0o555);
        std::fs::set_permissions(&dir, read_only).unwrap();

        let restored = restore_entry(&root, &entry);

        // restore the mode first so the assertions can read and clean up even
        // if the call below is the one that fails
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

        let restored = restored.expect("the copy landed, so the restore succeeded");
        assert_eq!(
            std::fs::read_to_string(&restored).unwrap(),
            "body",
            "the note's text survives a payload that could not be retired"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trash_accepts_a_note_below_projects_while_the_store_is_root() {
        // The UI passes the store root even when the tree is repo-scoped; the
        // nested target must still pass containment and land in Trash.
        let root = scratch("warp-notes-trash-scope");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        assert!(trash_entry(&root, &note).is_ok());
        assert!(list_trash(&root).len() == 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_keeps_both_sides_on_a_collision() {
        let root = scratch("warp-notes-trash-collision");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        let entry = trash_entry(&root, &note).unwrap();
        std::fs::write(&note, "new live body").unwrap();

        let restored = restore_entry(&root, &entry).unwrap();
        assert_eq!(restored, root.join("projects/alpha/note (restored).md"));
        assert_eq!(std::fs::read_to_string(note).unwrap(), "new live body");
        assert_eq!(std::fs::read_to_string(restored).unwrap(), "body");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder restore tries every ` (restored N)` name, not just the first:
    /// a second collision must not turn into a permanent failure while the
    /// next free name sits empty beside it.
    #[test]
    fn a_folder_restore_uses_the_next_free_restored_name() {
        let root = scratch("warp-notes-trash-folder-collision");
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("projects/alpha/archive");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("inside.md"), "body").unwrap();
        let entry = trash_entry(&root, &folder).unwrap();

        // the old name and the first suffix are both live folders now
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("inside.md"), "live").unwrap();
        let first = root.join("projects/alpha/archive (restored)");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::write(first.join("inside.md"), "older restored").unwrap();

        let restored = restore_entry(&root, &entry).unwrap();
        assert_eq!(restored, root.join("projects/alpha/archive (restored 2)"));
        assert_eq!(
            std::fs::read_to_string(restored.join("inside.md")).unwrap(),
            "body"
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("inside.md")).unwrap(),
            "live"
        );
        assert_eq!(
            std::fs::read_to_string(first.join("inside.md")).unwrap(),
            "older restored"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn purge_keeps_recent_entries_and_drops_old_ones() {
        let root = scratch("warp-notes-trash-purge");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        let entry = trash_entry(&root, &note).unwrap();
        let now = now_millis();
        let day = 24 * 60 * 60 * 1000;

        purge_trash_at(&root, now + day, Duration::from_secs(30 * 24 * 60 * 60));
        assert_eq!(list_trash(&root).len(), 1, "a recent entry survives");

        purge_trash_at(
            &root,
            now + 31 * day,
            Duration::from_secs(30 * 24 * 60 * 60),
        );
        assert!(list_trash(&root).is_empty(), "a 31-day entry is gone");
        assert!(!root.join(APP_DIR).join(TRASH_DIR).join(entry.id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trash_refuses_the_store_root_and_the_app_folder() {
        let root = scratch("warp-notes-trash-refuse");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(APP_DIR)).unwrap();
        assert!(trash_entry(&root, &root).is_err());
        assert!(trash_entry(&root, &root.join(APP_DIR)).is_err());
        let outside = scratch("warp-notes-trash-outside");
        std::fs::write(&outside, "x").unwrap();
        assert!(trash_entry(&root, &outside).is_err());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn empty_trash_removes_every_entry() {
        let root = scratch("warp-notes-trash-empty");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        let _ = trash_entry(&root, &note).unwrap();
        let batch = empty_trash(&root).unwrap();
        assert_eq!(batch.entries.len(), 1);
        assert!(list_trash(&root).is_empty());
        assert!(
            batch_folder(&root, &batch.id).is_dir(),
            "the press parked it"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_emptied_batch_is_never_listed_and_restores_whole() {
        let root = scratch("warp-notes-trash-batch");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        let other = root.join("projects/alpha/other.md");
        std::fs::write(&other, "other body").unwrap();
        let _ = trash_entry(&root, &note).unwrap();
        let _ = trash_entry(&root, &other).unwrap();

        let batch = empty_trash_at(&root, 1_700_000_000_000).unwrap();
        assert_eq!(batch.entries.len(), 2);
        assert_eq!(batch.id, "emptied-1700000000000");
        assert!(
            list_trash(&root).is_empty(),
            "a batch folder does not parse as an entry"
        );

        let back = restore_emptied(&root, &batch);
        assert_eq!(back.len(), 2);
        assert_eq!(list_trash(&root).len(), 2, "the entries are live again");
        let listed = list_trash(&root);
        for entry in &listed {
            assert!(restore_entry(&root, entry).is_ok());
        }
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "body");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "other body");
        assert!(!batch_folder(&root, &batch.id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn purge_ages_an_emptied_batch_like_an_entry() {
        let root = scratch("warp-notes-trash-batch-purge");
        let _ = std::fs::remove_dir_all(&root);
        let note = seed_note(&root);
        let _ = trash_entry(&root, &note).unwrap();
        let empty_at = 1_700_000_000_000u128;
        let batch = empty_trash_at(&root, empty_at).unwrap();
        let day = 24 * 60 * 60 * 1000;
        let max = Duration::from_secs(30 * 24 * 60 * 60);

        purge_trash_at(&root, empty_at + day, max);
        assert!(
            batch_folder(&root, &batch.id).is_dir(),
            "a recent press holds"
        );

        purge_trash_at(&root, empty_at + 31 * day, max);
        assert!(
            !batch_folder(&root, &batch.id).exists(),
            "the holding area follows the same 30-day policy"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn emptying_an_empty_trash_leaves_no_batch_folder() {
        let root = scratch("warp-notes-trash-batch-empty");
        let _ = std::fs::remove_dir_all(&root);
        let batch = empty_trash(&root).unwrap();
        assert!(batch.entries.is_empty());
        assert!(!batch_folder(&root, &batch.id).exists());
        assert!(list_trash(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A restore whose every ` (restored N)` name is taken must never reuse a
    /// name it already rejected: the note is the user's only copy, and a
    /// `rename` onto an occupied path destroys what was there.
    #[test]
    fn a_restore_never_overwrites_a_live_note() {
        let root = scratch("warp-notes-trash-restore-collision");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("notes")).unwrap();
        let note = root.join("notes/note.md");
        std::fs::write(&note, "the live note").unwrap();
        let entry = trash_entry(&root, &note).unwrap();

        // the original path and every ` (restored N)` name a restore could
        // pick, each occupied by a live note of its own
        std::fs::write(&note, "the note written since the trashing").unwrap();
        let mut taken = vec![note.clone()];
        for version in 1..=1000 {
            let suffix = if version == 1 {
                " (restored)".to_string()
            } else {
                format!(" (restored {version})")
            };
            let path = root.join(format!("notes/note{suffix}.md"));
            std::fs::write(&path, "a live note this restore must not touch").unwrap();
            taken.push(path);
        }

        // every spelling is taken, so the restore refuses: an error the card
        // can report is the only safe answer, and it must leave the entry in
        // the Trash so the user can free a name and try again
        let err = restore_entry(&root, &entry).unwrap_err().to_string();
        assert!(err.contains("no free name"), "the refusal says why: {err}");
        assert!(
            list_trash(&root).iter().any(|listed| listed.id == entry.id),
            "the refused entry is still in the Trash"
        );
        // the note that was trashed is the one at the original path; every
        // other name held a live note this restore had to leave alone
        assert_eq!(
            std::fs::read_to_string(&taken[0]).unwrap(),
            "the note written since the trashing",
            "the original path keeps its own body"
        );
        for path in &taken[1..] {
            assert_eq!(
                std::fs::read_to_string(path).unwrap(),
                "a live note this restore must not touch",
                "a live note was overwritten: {}",
                path.display()
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
