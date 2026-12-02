//! Recovered buffers: the copies the app parks in its own settings folder when
//! a conflicted buffer has nowhere safe to go.
//!
//! A conflict used to be a `tracing::warn!` and nothing else: the text survived
//! on disk, but no surface named the file, so a user whose note was then
//! overwritten or trashed could not find their words. This module is the pure
//! half of the fix — the listing, the age label and the 30-day purge — and the
//! Settings card is the half that shows it.
//!
//! Layout: `<config_dir>/recovery/<stamp>-<4hex>-<note name>`, written by
//! `NotesPage::park_recovery`. `stamp` is local time as `%Y%m%d-%H%M%S`, so the
//! name carries both the parking time and the note it belongs to. The folder
//! sits beside the Trash but is NOT the Trash: it holds the app's own copies,
//! and deleting one never touches a note in the store.

use std::path::{Path, PathBuf};

/// The folder's retention: a recovery copy older than this is purged on
/// launch, the same 30 days the Trash keeps. Recovery files are the app's own
/// leftovers, so a crash loop cannot fill the disk with them.
pub const MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

/// The recovery folder of an app settings folder. `config_dir()` is that
/// folder, never the store, so a recovery copy can only ever sit here.
pub fn dir(config_dir: &Path) -> PathBuf {
    config_dir.join("recovery")
}

/// One parked buffer. `parked_at` is None when the file name does not parse —
/// a recovery copy the writer did not make (or a truncated name) is still the
/// user's text, so it is listed rather than dropped, with no age claimed for
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryEntry {
    pub path: PathBuf,
    /// The note's own file name, as the writer appended it.
    pub note_name: String,
    /// Whole seconds since the Unix epoch, from the name's `%Y%m%d-%H%M%S`
    /// stamp. `chrono` reads the stamp back as local time, which is how the
    /// writer produced it.
    pub parked_at: Option<i64>,
}

/// Splits `<stamp>-<4hex>-<name>` into the three parts. The stamp is a stamp
/// and the rand is four hex digits; the name is everything after them, so a
/// note called `20260101-120000-abcd-x.md` keeps its own prefix and a name
/// with dashes survives.
fn parse_name(file_name: &str) -> Option<(i64, String)> {
    // the stamp itself carries a dash: `%Y%m%d-%H%M%S` is the first 15 bytes,
    // and nothing after them is structural except the rand's own four digits
    let stamp = file_name.get(..15)?;
    let rest = file_name.get(15..)?.strip_prefix('-')?;
    let parked_at = chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%d-%H%M%S").ok()?;
    let rand_part = rest.get(..4)?;
    if !rand_part.chars().all(|c| c.is_ascii_hexdigit()) || rest.as_bytes().get(4) != Some(&b'-') {
        return None;
    }
    let name = rest.get(5..)?;
    if name.is_empty() {
        return None;
    }
    let local = parked_at
        .and_local_timezone(chrono::Local)
        .single()
        .or_else(|| parked_at.and_local_timezone(chrono::Local).earliest())?;
    Some((local.timestamp(), name.to_string()))
}

/// Every recovery file in `folder`, newest first. A missing folder is an
/// empty list. Directories are not buffers and are skipped.
pub fn list(folder: &Path) -> Vec<RecoveryEntry> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        let parsed = parse_name(&file_name);
        let (parked_at, note_name) = match parsed {
            Some((parked_at, note_name)) => (Some(parked_at), note_name),
            // unparseable still gets a row: its text may be the only copy
            None => (None, file_name),
        };
        found.push(RecoveryEntry {
            path,
            note_name,
            parked_at,
        });
    }
    // newest first, and an unknown age sorts after every dated entry so the
    // rows the user can reason about stay on top
    found.sort_by(|a, b| match (a.parked_at, b.parked_at) {
        (Some(a), Some(b)) => b.cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.note_name.cmp(&b.note_name),
    });
    found
}

/// An age for a card row: "just now", "5m ago", "2h ago", "3d ago". A copy
/// with no stamp says so instead of claiming a time.
pub fn age_label(parked_at: Option<i64>, now: i64) -> String {
    let Some(parked_at) = parked_at else {
        return "unknown age".to_string();
    };
    let seconds = now.saturating_sub(parked_at);
    match seconds {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86_399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

/// Removes recovery files older than `max_age`. A file whose name does not
/// parse has no age to judge, so it is kept: purge may only delete what the
/// writer's own naming says is old.
pub fn purge_older_than(folder: &Path, now: i64, max_age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let max_age_s = max_age.as_secs() as i64;
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        let Some((parked_at, _)) = parse_name(&file_name) else {
            continue;
        };
        if now.saturating_sub(parked_at) > max_age_s {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The launch-time pass: the app's 30-day policy with the clock read here and
/// nowhere else in the module.
pub fn purge(config_dir: &Path) {
    purge_older_than(&dir(config_dir), now_seconds(), MAX_AGE);
}

/// The clock, as the purge and the label callers want it.
pub fn now_seconds() -> i64 {
    chrono::Local::now().timestamp()
}

/// Whether `path` is a file inside the recovery folder: the delete verb takes
/// a path from the card, and the card's list is the only thing that may name
/// one. A path outside the folder is refused, never deleted.
pub fn is_recovery_file(config_dir: &Path, path: &Path) -> bool {
    let folder = dir(config_dir);
    let plain = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let folder = plain(&folder);
    let target = plain(path);
    target != folder && target.starts_with(&folder) && target.is_file()
}

/// Deletes one parked buffer. Refused for anything the recovery folder does
/// not own, so a bad path can never reach a note in the store.
pub fn delete(config_dir: &Path, path: &Path) -> anyhow::Result<()> {
    if !is_recovery_file(config_dir, path) {
        anyhow::bail!("not a recovery file");
    }
    std::fs::remove_file(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{:04x}",
            std::process::id(),
            crate::notes_store::paste_rand16()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn parked(folder: &Path, name: &str, body: &str) -> PathBuf {
        let path = folder.join(name);
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn the_parser_reads_a_name_the_writer_produces() {
        let (stamp, note) =
            parse_name("20260102-030405-0a1b-note.md").expect("the writer's shape parses");
        let expected = chrono::NaiveDateTime::parse_from_str("20260102-030405", "%Y%m%d-%H%M%S")
            .unwrap()
            .and_local_timezone(chrono::Local)
            .earliest()
            .unwrap()
            .timestamp();
        assert_eq!(stamp, expected);
        assert_eq!(note, "note.md");
        // a note whose own name starts with a stamp keeps it: the writer's
        // prefix is fixed-width, so only the leading stamp and the rand are
        // structural
        assert_eq!(
            parse_name("20260102-030405-ffff-20250101-000000-abcd-old.md")
                .expect("the note's own name survives")
                .1,
            "20250101-000000-abcd-old.md"
        );
    }

    #[test]
    fn the_parser_rejects_a_broken_name_and_keeps_it_in_the_list() {
        for broken in [
            "note.md",
            "20260102-030405-note.md",
            "20260102-030405-zzzz-note.md",
            "2026010-030405-0a1b-note.md",
            "20260102-030405-0a1b-",
        ] {
            assert!(parse_name(broken).is_none(), "{broken} must not parse");
        }

        let folder = scratch("warp-notes-recovery-unparseable");
        let good = parked(&folder, "20260102-030405-0a1b-note.md", "good");
        let stray = parked(&folder, "kept-or-dropped.md", "stray");
        let entries = list(&folder);
        assert_eq!(
            entries.len(),
            2,
            "an unparseable file is listed, not dropped"
        );
        let stray_row = entries
            .iter()
            .find(|entry| entry.path == stray)
            .expect("the stray row exists");
        assert_eq!(stray_row.parked_at, None);
        assert_eq!(stray_row.note_name, "kept-or-dropped.md");
        assert!(
            entries
                .iter()
                .find(|entry| entry.path == good)
                .is_some_and(|entry| entry.parked_at.is_some())
        );
        assert_eq!(age_label(None, 0), "unknown age");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_directory_is_not_a_recovery_entry() {
        let folder = scratch("warp-notes-recovery-dir");
        std::fs::create_dir_all(folder.join("20260102-030405-0a1b-folder.md")).unwrap();
        parked(&folder, "20260102-030405-0a1b-note.md", "text");
        assert_eq!(list(&folder).len(), 1, "only the file is a buffer");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_list_is_newest_first_and_a_missing_folder_is_empty() {
        let folder = scratch("warp-notes-recovery-order");
        parked(&folder, "20260101-000000-0001-old.md", "old");
        parked(&folder, "20260103-000000-0003-new.md", "new");
        parked(&folder, "20260102-000000-0002-mid.md", "mid");
        let names: Vec<String> = list(&folder)
            .into_iter()
            .map(|entry| entry.note_name)
            .collect();
        assert_eq!(names, ["new.md", "mid.md", "old.md"]);
        assert!(list(&folder.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn purge_drops_only_what_the_name_says_is_old() {
        let folder = scratch("warp-notes-recovery-purge");
        let old = "20240101-000000-0001-old.md";
        let recent = "20260101-000000-0002-recent.md";
        let stray = "unparseable.md";
        parked(&folder, old, "old");
        parked(&folder, recent, "recent");
        parked(&folder, stray, "stray");

        let now = chrono::NaiveDateTime::parse_from_str("20260102-000000", "%Y%m%d-%H%M%S")
            .unwrap()
            .and_local_timezone(chrono::Local)
            .earliest()
            .unwrap()
            .timestamp();
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        purge_older_than(&folder, now, 30 * day);

        assert!(!folder.join(old).exists(), "a two-year-old copy is gone");
        assert!(folder.join(recent).exists(), "a one-day-old copy survives");
        assert!(
            folder.join(stray).exists(),
            "no stamp, no age, so purge leaves it for the card to delete"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn delete_refuses_anything_outside_the_recovery_folder() {
        let config = scratch("warp-notes-recovery-delete");
        let folder = dir(&config);
        std::fs::create_dir_all(&folder).unwrap();
        let inside = parked(&folder, "20260102-030405-0a1b-note.md", "text");
        let outside = config.join("note.md");
        std::fs::write(&outside, "a real note").unwrap();

        assert!(delete(&config, &outside).is_err(), "a note is not ours");
        assert!(outside.exists());
        assert!(is_recovery_file(&config, &inside));
        delete(&config, &inside).unwrap();
        assert!(!inside.exists(), "a recovery copy is the app's own");
        let _ = std::fs::remove_dir_all(&config);
    }
}
