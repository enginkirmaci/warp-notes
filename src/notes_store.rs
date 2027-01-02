//! The per-repo notes store: one subfolder per repository under
//! `<store root>/projects` (default store `~/notes`), markdown files only.
//! Tree loading and CRUD
//! with sanitized names; the read/search half and the name sanitizer are the
//! platform kit's (`warpui_kit_platform::notes`, shared with
//! warp-station-core over the same on-disk format), the markdown editing ops
//! live in warpui-kit-markdown.

use crate::paths::default_store_root;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The order the tree draws in. `Name` is the walk's own order (folders first,
/// then notes, each by name); `Modified` puts the newest note on top. Both are
/// total — the name is the tie-break — so re-sorting a tree already in hand
/// gives the same answer a fresh walk would, which is what lets a sort change
/// skip the disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteSort {
    #[default]
    Name,
    Modified,
}

impl NoteSort {
    /// The prefs' spelling; anything else is the name order.
    pub fn from_key(key: &str) -> Self {
        match key {
            "modified" => Self::Modified,
            _ => Self::Name,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Modified => "modified",
        }
    }
}

pub const SEARCH_FILE_CAP: usize = 2000;

/// The kit's content cap: a note over this is never read for a match. Mirrored
/// here so the app can say when the cap hid a note — the kit owns the search,
/// but its budget is silent, and a silent cap reads as "no more matches".
pub const SEARCH_CONTENT_CAP_BYTES: u64 = 2 * 1024 * 1024;

// the shared read/search layer, kept reachable under this module's names
pub use warpui_kit_platform::notes::{NotesSearchHit, repo_notes_root, sanitize_entry_name};

/// One entry of the notes tree. Children are `Arc`s: the UI flattens the
/// visible rows on every render, and a collapsed 2000-note store must copy
/// pointers there, not every name and path. `Arc` rather than `Rc` because
/// the tree is now walked on the background executor (window activation and
/// quick open), and a `Send` walk needs a `Send` tree.
#[derive(Clone, Debug)]
pub struct NotesTreeItem {
    pub name: String,
    pub full_path: PathBuf,
    pub is_folder: bool,
    /// A supported image file the tree draws as a read-only asset row.
    pub is_asset: bool,
    /// The file's last write, read once while the tree is walking: the list's
    /// row stamp reads this instead of stat-ing every visible row per frame.
    pub modified: Option<std::time::SystemTime>,
    pub children: Vec<Arc<NotesTreeItem>>,
}

/// Whether `path` is a supported image asset: its extension is one the image
/// clipboard can copy.
pub fn is_asset_path(path: &Path) -> bool {
    crate::image_clipboard::format_for_path(path).is_some()
}

pub fn resolve_store_root(configured: &str) -> PathBuf {
    warpui_kit_platform::notes::resolve_store_root(configured, &default_store_root())
}

/// Resolve a `--note` launch argument (an absolute path — Warp Station passes
/// the note it wants opened — or one relative to the store root) to a note
/// path, which must stay contained like every other store path. Relative
/// paths may not traverse with `..`: a not-yet-existing target canonicalizes
/// nowhere, so lexical containment alone cannot catch it.
pub fn resolve_note_in_store(store_root: &Path, requested: &Path) -> anyhow::Result<PathBuf> {
    if requested
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        anyhow::bail!("the --note path must not traverse outside the store");
    }
    let resolved = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        store_root.join(requested.to_string_lossy().trim_start_matches(['/', '\\']))
    };
    ensure_under_root(store_root, &resolved)?;
    Ok(resolved)
}

pub fn load_tree(repo_notes_root: &Path) -> Vec<Arc<NotesTreeItem>> {
    if !repo_notes_root.is_dir() {
        return Vec::new();
    }
    load_directory(repo_notes_root)
}

/// The tree in the order the list draws it: folders always before notes,
/// folders by name, and notes by name or newest-first.
///
/// Children are `Arc` clones, so this is one pass of pointer bumps per level,
/// not a copy of every name and path. The comparators are total and stable —
/// a case-insensitive name is the tie-break on both orders — so sorting a tree
/// that is already sorted agrees with sorting the walk's raw answer, and a
/// sort change never has to re-read the disk. A note with no readable stamp
/// sorts last among notes: it cannot claim to be the newest.
pub fn sort_tree(items: &[Arc<NotesTreeItem>], sort: NoteSort) -> Vec<Arc<NotesTreeItem>> {
    let mut sorted: Vec<Arc<NotesTreeItem>> = items
        .iter()
        .map(|item| {
            if !item.is_folder || item.children.is_empty() {
                return item.clone();
            }
            Arc::new(NotesTreeItem {
                name: item.name.clone(),
                full_path: item.full_path.clone(),
                is_folder: true,
                is_asset: false,
                modified: item.modified,
                children: sort_tree(&item.children, sort),
            })
        })
        .collect();
    sorted.sort_by(|left, right| {
        let rank = |item: &NotesTreeItem| {
            if item.is_folder {
                0u8
            } else if item.is_asset {
                2
            } else {
                1
            }
        };
        match rank(left).cmp(&rank(right)) {
            std::cmp::Ordering::Equal => {
                if left.is_folder || left.is_asset {
                    name_order(left, right)
                } else {
                    match sort {
                        NoteSort::Name => name_order(left, right),
                        NoteSort::Modified => modified_order(left, right),
                    }
                }
            }
            other => other,
        }
    });
    sorted
}

/// Case-insensitive by name, with the exact name as the tie-break so two
/// spellings of one name cannot swap places between walks.
fn name_order(left: &NotesTreeItem, right: &NotesTreeItem) -> std::cmp::Ordering {
    left.name
        .to_lowercase()
        .cmp(&right.name.to_lowercase())
        .then_with(|| left.name.cmp(&right.name))
}

/// Newest first; a note with no stamp after every note that has one, and the
/// name order whenever the two agree.
fn modified_order(left: &NotesTreeItem, right: &NotesTreeItem) -> std::cmp::Ordering {
    match (left.modified, right.modified) {
        (Some(left_modified), Some(right_modified)) => right_modified
            .cmp(&left_modified)
            .then_with(|| name_order(left, right)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => name_order(left, right),
    }
}

fn load_directory(directory: &Path) -> Vec<Arc<NotesTreeItem>> {
    let mut folders = Vec::new();
    let mut notes = Vec::new();
    let mut assets = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut sorted: Vec<_> = entries.flatten().collect();
    sorted.sort_by_key(|e| e.file_name());
    for entry in sorted {
        let name = entry.file_name().to_string_lossy().to_string();
        // a dot FOLDER is the store's own hidden business (`<store>/.warp-notes`
        // carries the trash), and no walker descends into one. A dot file is a
        // note like any other: search matches it by name, so the tree must
        // draw it too.
        if name.starts_with('.') && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => folders.push(Arc::new(NotesTreeItem {
                children: load_directory(&entry.path()),
                name,
                full_path: entry.path(),
                is_folder: true,
                is_asset: false,
                modified: entry.metadata().ok().and_then(|meta| meta.modified().ok()),
            })),
            Ok(_) if name.to_lowercase().ends_with(".md") => notes.push(Arc::new(NotesTreeItem {
                name,
                full_path: entry.path(),
                is_folder: false,
                is_asset: false,
                modified: entry.metadata().ok().and_then(|meta| meta.modified().ok()),
                children: Vec::new(),
            })),
            Ok(_) if is_asset_path(&entry.path()) => assets.push(Arc::new(NotesTreeItem {
                name,
                full_path: entry.path(),
                is_folder: false,
                is_asset: true,
                modified: entry.metadata().ok().and_then(|meta| meta.modified().ok()),
                children: Vec::new(),
            })),
            _ => {}
        }
    }
    folders.sort_by_key(|a| a.name.to_lowercase());
    notes.sort_by_key(|a| a.name.to_lowercase());
    assets.sort_by_key(|a| a.name.to_lowercase());
    folders.into_iter().chain(notes).chain(assets).collect()
}

pub fn read_note(path: &Path) -> anyhow::Result<String> {
    Ok(std::fs::read_to_string(path)?)
}

/// A note's text and the on-disk identity of exactly that text.
///
/// `stat` runs *before* the read, on the same open handle the text comes from,
/// so the metadata describes the bytes the caller holds. Reading first and
/// stat-ing afterwards is the inversion that lets the next autosave overwrite
/// an external edit: the file changes between the two calls, the metadata
/// names the newer file while the text is the older one, and `write_checked`
/// sees a matching baseline and writes over the edit.
///
/// The handle is opened once, so a file replaced between two syscalls cannot
/// give the text and the metadata two different files (on Unix the open file
/// description survives a rename over the path).
pub fn read_with_meta(path: &Path) -> anyhow::Result<(String, FileMeta)> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok((
        text,
        FileMeta {
            modified: meta.modified().ok(),
            len: meta.len(),
        },
    ))
}

/// The on-disk identity of a note at the last read or write: enough to tell
/// an external edit from our own write without hashing the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileMeta {
    pub modified: Option<std::time::SystemTime>,
    pub len: u64,
}

/// Current metadata for `path`; None when the file is missing or unreadable.
pub fn note_meta(path: &Path) -> Option<FileMeta> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileMeta {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

/// What to do before writing an open note, from the editor's dirty flag and
/// the metadata captured when the note was last read or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveDecision {
    /// Nothing changed since the last save.
    NothingToDo,
    /// The disk still matches the baseline: the write is safe.
    Write,
    /// The file changed (or vanished) underneath us: never overwrite blind.
    ChangedOnDisk,
}

/// The conflict policy, isolated so it is unit-testable: a note we have no
/// baseline for is written (we cannot know better), a clean buffer never
/// writes, and a dirty buffer writes only while the file still matches the
/// metadata our text was based on.
pub fn save_decision(dirty: bool, disk: Option<FileMeta>, saved: Option<FileMeta>) -> SaveDecision {
    if !dirty {
        return SaveDecision::NothingToDo;
    }
    match saved {
        Some(saved) if disk != Some(saved) => SaveDecision::ChangedOnDisk,
        _ => SaveDecision::Write,
    }
}

/// BOM-less UTF-8 — a BOM shows up as stray bytes in git diffs.
pub fn write_note(path: &Path, content: &str) -> anyhow::Result<()> {
    crate::atomic_write::write_atomically(path, content)
}

pub fn create_note(repo_notes_root: &Path, parent: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let file_name = sanitize_entry_name(name, true)
        .ok_or_else(|| anyhow::anyhow!("The note name is empty."))?;
    ensure_under_root(repo_notes_root, parent)?;
    std::fs::create_dir_all(parent)?;
    let path = parent.join(&file_name);
    // A collision is reported in the same voice as create_folder's, naming
    // the name that will actually land: sanitizing turns "New/Note" into
    // "New-Note.md", so "File exists (os error 17)" names nothing the user
    // typed. The check is a probe, not a claim — `create_new` below still
    // decides, and keeps two windows creating the same note honest.
    if path.exists() {
        return Err(anyhow::anyhow!("'{file_name}' already exists."));
    }
    if let Err(err) = std::fs::File::create_new(&path) {
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(anyhow::anyhow!("'{file_name}' already exists."));
        }
        return Err(err.into());
    }
    Ok(path)
}

/// Saves pasted clipboard image bytes as `<folder>/assets/paste-<local
/// datetime>-<4 hex>.<ext>` and returns the path relative to the note's
/// folder for the markdown ref (forward slashes, so the link works on every
/// platform). `File::create_new` makes the write exclusive: a same-second
/// second paste retries with fresh randomness instead of clobbering.
pub fn insert_image_asset(folder: &Path, ext: &str, bytes: &[u8]) -> std::io::Result<String> {
    if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid image extension",
        ));
    }
    use std::io::Write as _;
    let assets = folder.join("assets");
    std::fs::create_dir_all(&assets)?;
    for _ in 0..8 {
        let rand = paste_rand16();
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let name = format!("paste-{stamp}-{rand:04x}.{ext}");
        match std::fs::File::create_new(assets.join(&name)) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                return Ok(format!("assets/{name}"));
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no unique asset name found",
    ))
}

/// Four hex digits of per-call entropy — `RandomState` seeds are random per
/// instance, so no `rand` dependency and same-second pastes still differ.
pub(crate) fn paste_rand16() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0),
    );
    hasher.finish() as u16
}

pub fn create_folder(repo_notes_root: &Path, parent: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let folder_name = sanitize_entry_name(name, false)
        .ok_or_else(|| anyhow::anyhow!("The folder name is empty."))?;
    ensure_under_root(repo_notes_root, parent)?;
    let path = parent.join(&folder_name);
    if path.exists() {
        return Err(anyhow::anyhow!("'{folder_name}' already exists."));
    }
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// Renames one note or folder in place. Notes keep their `.md` extension;
/// folders keep none. The target directory is the scope root, so a repo-scoped
/// window cannot rename a note into another repo. A case-only rename on
/// Windows goes through a temporary name because the target already "exists".
pub fn rename_entry(scope_root: &Path, target: &Path, new_name: &str) -> anyhow::Result<PathBuf> {
    ensure_under_root(scope_root, target)?;
    if target == scope_root {
        anyhow::bail!("the notes root cannot be renamed");
    }
    let is_folder = target.is_dir();
    let file_name = sanitize_entry_name(new_name, !is_folder)
        .ok_or_else(|| anyhow::anyhow!("The name is empty."))?;
    let parent = target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("the entry has no parent"))?;
    let destination = parent.join(&file_name);
    ensure_under_root(scope_root, &destination)?;
    if destination == target {
        return Ok(target.to_path_buf());
    }
    if destination.exists() {
        // Windows treats a case-only change as an existing target; allow it
        // only when both paths resolve to the same file, through a temp hop.
        let same = target
            .canonicalize()
            .ok()
            .zip(destination.canonicalize().ok())
            .is_some_and(|(left, right)| left == right);
        if !same {
            anyhow::bail!("'{file_name}' already exists");
        }
        let temporary = parent.join(format!(".warp-rename-{:04x}", paste_rand16()));
        std::fs::rename(target, &temporary)?;
        if let Err(err) = std::fs::rename(&temporary, &destination) {
            let _ = std::fs::rename(&temporary, target);
            return Err(err.into());
        }
    } else {
        std::fs::rename(target, &destination)?;
    }
    Ok(destination)
}

/// Moves one note or folder under another folder in the same scope root.
/// Moving a folder into itself or a descendant is refused before the rename,
/// as is every existing target.
pub fn move_entry(scope_root: &Path, target: &Path, new_parent: &Path) -> anyhow::Result<PathBuf> {
    ensure_under_root(scope_root, target)?;
    ensure_under_root(scope_root, new_parent)?;
    if !new_parent.is_dir() {
        anyhow::bail!("the destination folder does not exist");
    }
    if target.is_dir() {
        let target_canon = target
            .canonicalize()
            .map_err(|err| anyhow::anyhow!("cannot resolve the folder: {err}"))?;
        let parent_canon = new_parent
            .canonicalize()
            .map_err(|err| anyhow::anyhow!("cannot resolve the destination: {err}"))?;
        if parent_canon.starts_with(&target_canon) {
            anyhow::bail!("a folder cannot be moved into itself");
        }
    }
    let file_name = target
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("the entry has no name"))?;
    let destination = new_parent.join(file_name);
    ensure_under_root(scope_root, &destination)?;
    if destination == target {
        return Ok(target.to_path_buf());
    }
    if destination.exists() {
        anyhow::bail!("'{}' already exists", destination.display());
    }
    std::fs::rename(target, &destination)?;
    Ok(destination)
}

/// Copies one note next to itself as `<stem> copy.md`, then `copy 2`, and so
/// on. The write is exclusive, so another process cannot claim the same name
/// between the probe and the copy.
pub fn duplicate_note(scope_root: &Path, source: &Path) -> anyhow::Result<PathBuf> {
    ensure_under_root(scope_root, source)?;
    if !source.is_file() {
        anyhow::bail!("only a note can be duplicated");
    }
    let parent = source
        .parent()
        .ok_or_else(|| anyhow::anyhow!("the note has no parent"))?;
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .ok_or_else(|| anyhow::anyhow!("the note has no usable name"))?;
    let bytes = std::fs::read(source)?;
    use std::io::Write as _;
    for version in 1..=1000 {
        let name = if version == 1 {
            format!("{stem} copy.md")
        } else {
            format!("{stem} copy {version}.md")
        };
        let candidate = parent.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(&bytes)?;
                return Ok(candidate);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.into()),
        }
    }
    anyhow::bail!("no unique copy name was found")
}

/// A search's hits. The report is the only walker: a bare hit list is its
/// `.hits`, so the two entry points cannot drift into two scanners.
pub fn search(repo_notes_root: &Path, term: &str) -> Vec<NotesSearchHit> {
    search_report(repo_notes_root, term).hits
}

/// A search's hits and whether a cap cut the answer short: the results head
/// states a capped answer instead of letting it read as the whole store.
#[derive(Clone, Debug, Default)]
pub struct SearchReport {
    pub hits: Vec<NotesSearchHit>,
    /// The 2000-file budget was spent with note files still unvisited.
    pub capped: bool,
}

/// [`search`] with the caps' verdict, from **one** store walk — and the only
/// walker either entry point uses.
///
/// The walk this replaces ran twice: once inside the kit's search (which reads
/// files) and once more, metadata-only, to decide whether a cap hid anything.
/// On the store the search is for — thousands of notes — that was two full
/// `read_dir` trees per keystroke, and the second one existed only to repeat a
/// budget the first had already spent. Here the walk collects the note files
/// under the search's own caps, and the content scan runs over that list, so
/// the hits and the verdict are two readings of one traversal and cannot
/// disagree about what was scanned.
///
/// The caps are the kit's, byte for byte: the 2000-file budget counts scanned
/// notes and stops the walk the moment it *has* them, and a note over
/// [`SEARCH_CONTENT_CAP_BYTES`] whose name does not match is never read and
/// marks the answer capped.
pub fn search_report(repo_notes_root: &Path, term: &str) -> SearchReport {
    let mut report = SearchReport::default();
    if !repo_notes_root.is_dir() || term.trim().is_empty() {
        return report;
    }
    let term = term.trim();
    let lowered_term = term.to_lowercase();
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(repo_notes_root.to_path_buf());
    let mut visited = 0usize;
    // The cap is reported only when an *unread* markdown note proves something
    // was hidden: a store with exactly `SEARCH_FILE_CAP` notes plus an empty
    // folder was read whole, so reaching the budget alone is not a cap.
    'walk: while let Some(current) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    // every walker skips dot directories; the store's own
                    // hidden folder carries the Trash, not notes
                    if !name.starts_with('.') {
                        queue.push_back(entry.path());
                    }
                }
                Ok(_) if name.to_lowercase().ends_with(".md") => {
                    if visited >= SEARCH_FILE_CAP {
                        report.capped = true;
                        break 'walk;
                    }
                    visited += 1;
                    let path = entry.path();
                    // the kit's order: a name match is a hit on its own, and
                    // only a note that must be read for its body can be a
                    // content-cap casualty
                    let name_match = name.to_lowercase().contains(&lowered_term);
                    if name_match {
                        report.hits.push(NotesSearchHit {
                            title: name
                                .trim_end_matches(".md")
                                .trim_end_matches(".MD")
                                .to_string(),
                            excerpt: String::new(),
                            relative: path
                                .strip_prefix(repo_notes_root)
                                .map(|p| p.to_string_lossy().to_string())
                                .unwrap_or_default(),
                            path,
                        });
                        continue;
                    }
                    if std::fs::metadata(&path)
                        .is_ok_and(|meta| meta.len() > SEARCH_CONTENT_CAP_BYTES)
                    {
                        report.capped = true;
                        continue;
                    }
                    if let Some(excerpt) = read_excerpt_for(&path, term) {
                        report.hits.push(NotesSearchHit {
                            title: name
                                .trim_end_matches(".md")
                                .trim_end_matches(".MD")
                                .to_string(),
                            relative: path
                                .strip_prefix(repo_notes_root)
                                .map(|p| p.to_string_lossy().to_string())
                                .unwrap_or_default(),
                            excerpt,
                            path,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    report
}

/// The kit's excerpt rule, over a file the caller has already budgeted: the
/// first line carrying `term`, case-insensitive, clipped around the match and
/// on the original line's character boundaries. `None` when the note's body
/// does not carry the term.
fn read_excerpt_for(path: &Path, term: &str) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let lowered_term = term.to_lowercase();
    for raw_line in content.lines() {
        let line: String = raw_line.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(index) = line.to_lowercase().find(&lowered_term) else {
            continue;
        };
        // the offset was found in the lowercased copy, whose byte length can
        // differ (İ U+0130 lowercases to 3 bytes) and even exceed the original
        // line — clamp it, then walk back onto the original line's char
        // boundaries before slicing
        let mut start = index.saturating_sub(40).min(line.len());
        while start > 0 && !line.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = (start + 160).min(line.len());
        while end < line.len() && !line.is_char_boundary(end) {
            end += 1;
        }
        let mut excerpt = String::new();
        if start > 0 {
            excerpt.push('…');
        }
        excerpt.push_str(&line[start..end]);
        if end < line.len() {
            excerpt.push('…');
        }
        return Some(excerpt);
    }
    None
}

/// canonicalize() fails for the not-yet-created parent chains create_note /
/// create_folder validate, and on Windows it returns `\\?\`-prefixed verbatim
/// paths — normalize both sides to plain paths and compare components
/// (case-insensitively on Windows) so mixed forms still pass containment.
///
/// The fallback is the **last line of defence**, so it refuses what it cannot
/// resolve rather than trusting the string: with canonicalization unavailable,
/// `.../notes/../outside` still *lexically* starts with `.../notes`, and the
/// component comparison would wave it through. A `.` is harmless but equally
/// unreduced, so both traversal components are refused — a resolved path can
/// never contain either. Every caller builds names through
/// [`sanitize_entry_name`] today; this is what keeps the guarantee if one ever
/// stops.
pub(crate) fn ensure_under_root(root: &Path, target: &Path) -> anyhow::Result<()> {
    let canonical_root = root.canonicalize();
    // Resolve the deepest part of `target` that exists, so a not-yet-created
    // child of a symlinked store root still compares against the *resolved*
    // root, and a symlinked folder inside the store that points out resolves
    // to where a write would actually land.
    let canonical_target = resolve_for_containment(target)?;
    let root = plain_path(canonical_root.unwrap_or_else(|_| root.to_path_buf()));
    let target = plain_path(canonical_target);
    let contained = if cfg!(windows) {
        let fold = |p: &Path| -> Vec<String> {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                .collect()
        };
        fold(&target).starts_with(&fold(&root))
    } else {
        target.starts_with(&root)
    };
    if contained {
        Ok(())
    } else {
        Err(anyhow::anyhow!("the path escapes the notes store"))
    }
}

/// What `target` resolves to for a containment check.
///
/// An existing target canonicalizes whole. A missing target resolves its
/// deepest existing ancestor and appends the remaining components: that is
/// the path a create would really write through a symlinked folder. A `..`
/// or `.` in the unresolved tail cannot be trusted — only canonicalization
/// can prove where it lands — so it is refused. Without any resolvable
/// ancestor the lexical path stands, and the comparison against the absolute
/// root refuses it (a relative target is never inside an absolute store).
fn resolve_for_containment(target: &Path) -> anyhow::Result<PathBuf> {
    if let Ok(canonical) = target.canonicalize() {
        return Ok(canonical);
    }
    if has_traversal(target) {
        return Err(anyhow::anyhow!(
            "the path names a parent or current directory, which cannot be contained"
        ));
    }
    if target.is_relative() {
        return Ok(target.to_path_buf());
    }
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = target.to_path_buf();
    loop {
        if let Some(name) = cursor.file_name() {
            missing.push(name.to_os_string());
        } else {
            return Ok(target.to_path_buf());
        }
        let Some(parent) = cursor.parent() else {
            return Ok(target.to_path_buf());
        };
        if let Ok(canonical) = parent.canonicalize() {
            let mut resolved = canonical;
            for part in missing.iter().rev() {
                resolved.push(part);
            }
            return Ok(resolved);
        }
        cursor = parent.to_path_buf();
    }
}

/// Whether `path` names `.` or `..` anywhere in it.
fn has_traversal(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    })
}

fn plain_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    let plain = text
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| text.strip_prefix(r"\\?\").map(str::to_string));
    match plain {
        Some(plain) => PathBuf::from(plain),
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "{prefix}-{}-{:04x}",
            std::process::id(),
            paste_rand16()
        ))
    }

    #[test]
    fn save_decision_never_overwrites_a_changed_file() {
        let before = FileMeta {
            modified: None,
            len: 10,
        };
        let after = FileMeta {
            modified: None,
            len: 11,
        };
        assert_eq!(
            save_decision(false, Some(before), Some(before)),
            SaveDecision::NothingToDo
        );
        assert_eq!(
            save_decision(true, Some(before), Some(before)),
            SaveDecision::Write
        );
        assert_eq!(
            save_decision(true, Some(after), Some(before)),
            SaveDecision::ChangedOnDisk
        );
        // deleted underneath the editor: do not recreate it silently
        assert_eq!(
            save_decision(true, None, Some(before)),
            SaveDecision::ChangedOnDisk
        );
        // no baseline (metadata unreadable) leaves the old write-through
        assert_eq!(save_decision(true, Some(before), None), SaveDecision::Write);
    }

    /// The baseline read and the stat are one pair, stat first: the metadata
    /// must describe the text the buffer was seeded from. A read-then-stat pair
    /// hands `write_checked` a baseline of the *newer* file while the buffer
    /// holds the older text, which is exactly how the first autosave
    /// overwrites an external edit.
    #[test]
    fn the_baseline_pairs_the_text_with_its_own_metadata() {
        let root = scratch("warp-notes-read-meta");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let note = root.join("note.md");
        std::fs::write(&note, "first text\n").unwrap();

        let (text, meta) = read_with_meta(&note).unwrap();
        assert_eq!(text, "first text\n");
        assert_eq!(
            meta,
            note_meta(&note).unwrap(),
            "the returned meta is the file's own"
        );
        assert_eq!(meta.len, text.len() as u64);

        // the external edit lands after the read: the baseline the caller now
        // holds no longer matches the disk, so `write_checked`'s decision is a
        // conflict rather than a write
        std::fs::write(&note, "second text, longer\n").unwrap();
        assert_eq!(
            save_decision(true, note_meta(&note), Some(meta)),
            SaveDecision::ChangedOnDisk,
            "a buffer seeded before the edit cannot be saved over it"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The sort is a total order over a tree already in hand: folders lead in
    /// both orders, notes flip between name and newest-first, and a note with
    /// no stamp can never outrank one that has it.
    #[test]
    fn sort_tree_orders_folders_then_notes_by_the_chosen_key() {
        let epoch = std::time::SystemTime::UNIX_EPOCH;
        let stamp = |secs: u64| epoch + std::time::Duration::from_secs(secs);
        let note = |name: &str, secs: Option<u64>| {
            Arc::new(NotesTreeItem {
                name: name.into(),
                full_path: PathBuf::from(format!("/tree/{name}")),
                is_folder: false,
                is_asset: false,
                modified: secs.map(stamp),
                children: Vec::new(),
            })
        };
        let folder = |name: &str, children: Vec<Arc<NotesTreeItem>>| {
            Arc::new(NotesTreeItem {
                name: name.into(),
                full_path: PathBuf::from(format!("/tree/{name}")),
                is_folder: true,
                is_asset: false,
                modified: Some(stamp(9_999)),
                children,
            })
        };
        let tree = vec![
            note("b.md", Some(100)),
            folder(
                "Zeta",
                vec![note("old.md", Some(10)), note("new.md", Some(500))],
            ),
            note("A.md", Some(300)),
            folder("alpha", Vec::new()),
            note("undated.md", None),
            // a case twin: the exact name is the tie-break, so the order is
            // total and two walks cannot disagree
            note("B.md", Some(100)),
        ];

        let names = |items: &[Arc<NotesTreeItem>]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };

        let by_name = sort_tree(&tree, NoteSort::Name);
        assert_eq!(
            names(&by_name),
            vec!["alpha", "Zeta", "A.md", "B.md", "b.md", "undated.md"],
            "folders lead, each group by name; the exact name breaks the case tie"
        );
        assert_eq!(
            names(&by_name[1].children),
            vec!["new.md", "old.md"],
            "children are sorted too"
        );

        let by_modified = sort_tree(&tree, NoteSort::Modified);
        assert_eq!(
            names(&by_modified),
            vec!["alpha", "Zeta", "A.md", "B.md", "b.md", "undated.md"],
            "folders keep the name order, notes go newest first"
        );
        assert_eq!(
            names(&by_modified[1].children),
            vec!["new.md", "old.md"],
            "a folder's children follow the same key"
        );

        // re-sorting the sorted answer is the same answer: a sort change
        // needs no second walk
        assert_eq!(
            names(&sort_tree(&by_modified, NoteSort::Modified)),
            names(&by_modified)
        );
        assert_eq!(names(&sort_tree(&by_name, NoteSort::Name)), names(&by_name));
        // and the other way round is the other order, not a subset of it
        assert_eq!(
            names(&sort_tree(&by_name, NoteSort::Modified)),
            names(&by_modified)
        );
    }

    /// A note with no stamp is last among notes: it cannot claim to be newest.
    #[test]
    fn undated_notes_sort_after_dated_ones_in_either_input_order() {
        let note = |name: &str, secs: Option<u64>| {
            Arc::new(NotesTreeItem {
                name: name.into(),
                full_path: PathBuf::from(format!("/tree/{name}")),
                is_folder: false,
                is_asset: false,
                modified: secs.map(|secs| {
                    std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs)
                }),
                children: Vec::new(),
            })
        };
        for tree in [
            vec![note("none.md", None), note("some.md", Some(1))],
            vec![note("some.md", Some(1)), note("none.md", None)],
        ] {
            let sorted = sort_tree(&tree, NoteSort::Modified);
            assert_eq!(sorted[0].name, "some.md");
            assert_eq!(sorted[1].name, "none.md");
        }
    }

    /// Supported image files become asset rows after notes; other files and
    /// dot-directories stay ignored, and the asset order never follows the
    /// note sort key.
    #[test]
    fn load_tree_lists_supported_assets_after_notes() {
        let root = scratch("warp-notes-asset-tree");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::create_dir_all(root.join(".warp-notes")).unwrap();
        std::fs::write(root.join("alpha.md"), "# Alpha\n").unwrap();
        std::fs::write(root.join(".hidden.md"), "# Hidden\n").unwrap();
        std::fs::write(root.join("scratch.txt"), "not a note or image\n").unwrap();
        std::fs::write(root.join("README"), "extensionless\n").unwrap();
        std::fs::write(root.join(".warp-notes/secret.png"), b"hidden").unwrap();
        std::fs::write(root.join("assets/shot.png"), b"png").unwrap();
        std::fs::write(root.join("assets/pic.jpg"), b"jpg").unwrap();
        std::fs::write(root.join("assets/vector.SVG"), b"svg").unwrap();
        std::fs::write(root.join("assets/notes.md"), "# Nested note\n").unwrap();
        std::fs::write(root.join("assets/skip.txt"), "skipped").unwrap();
        std::fs::write(root.join("assets/noext"), "skipped").unwrap();

        let raw = load_tree(&root);
        let names = |items: &[Arc<NotesTreeItem>]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };
        let by_name = sort_tree(&raw, NoteSort::Name);
        assert_eq!(
            names(&by_name),
            vec!["assets", ".hidden.md", "alpha.md"],
            "folders first, notes next, and unsupported files ignored"
        );
        assert!(by_name[0].is_folder && !by_name[0].is_asset);
        assert!(!by_name[1].is_folder && !by_name[1].is_asset);
        let assets = &by_name[0].children;
        assert_eq!(
            names(assets),
            vec!["notes.md", "pic.jpg", "shot.png", "vector.SVG"],
            "notes lead assets; assets are case-insensitive by name"
        );
        assert!(
            !assets[0].is_asset,
            "a markdown file inside assets is a note"
        );
        assert!(assets[1].is_asset && assets[2].is_asset && assets[3].is_asset);
        assert!(
            assets.iter().all(|item| item.children.is_empty()),
            "asset rows are leaves"
        );

        let by_modified = sort_tree(&raw, NoteSort::Modified);
        let modified_assets = &by_modified[0].children;
        assert_eq!(
            names(modified_assets),
            vec!["notes.md", "pic.jpg", "shot.png", "vector.SVG"],
            "assets are unaffected by newest-first"
        );
        assert!(modified_assets[1].is_asset);

        assert!(is_asset_path(Path::new("assets/shot.PNG")));
        assert!(is_asset_path(Path::new("dcim/photo.JPEG")));
        assert!(!is_asset_path(Path::new("assets/notes.md")));
        assert!(!is_asset_path(Path::new("assets/skip.txt")));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tree_load_and_search_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("dt-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("My Repo");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        // the store's hidden app folder (the trash lives inside it) is a dot
        // directory and stays out of the tree
        std::fs::create_dir_all(root.join(".warp-notes/trash")).unwrap();
        std::fs::write(root.join("alpha.md"), "# Title\n\nhello needle here\n").unwrap();
        std::fs::write(root.join("sub/beta.md"), "nothing relevant\n").unwrap();
        std::fs::write(root.join(".hidden.md"), "needle").unwrap();

        let tree = load_tree(&root);
        // the dot note draws like search already finds it; only dot folders
        // are skipped
        assert_eq!(tree.len(), 3);
        assert!(tree[0].is_folder && tree[0].name == "sub");
        assert_eq!(tree[1].name, ".hidden.md");
        assert_eq!(tree[2].name, "alpha.md");

        // hidden FILES match by name (only dot-DIRECTORIES are skipped)
        let hits = search(&root, "needle");
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|h| h.excerpt.contains("needle")));

        let note = create_note(&root, &root, "New/Note").unwrap();
        assert!(note.to_string_lossy().ends_with("New-Note.md"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn plain_path_strips_windows_verbatim_prefixes() {
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\C:\Users\e\notes")),
            PathBuf::from(r"C:\Users\e\notes")
        );
        assert_eq!(
            plain_path(PathBuf::from(r"\\?\UNC\server\share\notes")),
            PathBuf::from(r"\\server\share\notes")
        );
        assert_eq!(
            plain_path(PathBuf::from("/home/e/notes")),
            PathBuf::from("/home/e/notes")
        );
    }

    #[test]
    fn insert_image_asset_writes_distinct_files() {
        const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
        let tmp = std::env::temp_dir().join(format!("dt-notes-asset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let folder = tmp.join("alpha");
        std::fs::create_dir_all(&folder).unwrap();

        let first = insert_image_asset(&folder, "png", PNG_MAGIC).unwrap();
        // the ref is relative with forward slashes — a markdown link
        assert!(
            first.starts_with("assets/paste-") && first.ends_with(".png"),
            "{first}"
        );
        assert!(!first.contains('\\'), "{first}");
        let name = first
            .trim_start_matches("assets/paste-")
            .trim_end_matches(".png");
        let parts: Vec<&str> = name.split('-').collect();
        assert_eq!(parts.len(), 3, "date-time-rand: {first}");
        assert_eq!(
            (parts[0].len(), parts[1].len(), parts[2].len()),
            (8, 6, 4),
            "{first}"
        );
        assert!(parts[2].chars().all(|c| c.is_ascii_hexdigit()), "{first}");

        let written = std::fs::read(folder.join(&first)).unwrap();
        assert_eq!(written, PNG_MAGIC, "bytes land on disk unchanged");

        let second = insert_image_asset(&folder, "png", b"other").unwrap();
        assert_ne!(first, second, "same-second pastes must not collide");

        assert!(insert_image_asset(&folder, "bad/ext", b"").is_err());
        assert!(insert_image_asset(&folder, "", b"").is_err());
        assert_eq!(std::fs::read_dir(folder.join("assets")).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The kit's search caps at 2000 files and 2 MB a note; the report says
    /// when either hid something, because a silent cap reads as "no more".
    #[test]
    fn the_search_report_marks_a_capped_answer() {
        let root = scratch("warp-notes-search-cap");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("plain.md"), "nothing here\n").unwrap();
        std::fs::write(root.join("match.md"), "a needle here\n").unwrap();

        let fitted = search_report(&root, "needle");
        assert_eq!(fitted.hits.len(), 1);
        assert!(!fitted.capped, "two notes fit the budget");

        // a note over the content cap is never read for a match; the head
        // must know the answer is partial
        let big = root.join("huge.md");
        let mut body = String::from("needle\n");
        body.push_str(&"x".repeat(2 * 1024 * 1024));
        std::fs::write(&big, body).unwrap();
        let report = search_report(&root, "needle");
        assert!(
            report.hits.iter().all(|hit| hit.path != big),
            "the oversized note is not matched"
        );
        assert!(report.capped, "the content cap is reported");

        // a name match on an oversized note is a hit, and not a cap: the kit
        // never reads that file, so nothing was hidden by its size
        let named = search_report(&root, "huge");
        assert_eq!(named.hits.len(), 1);
        assert!(!named.capped, "a note matched by name is not a size cap");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The verdict's budget is the kit's, counted the kit's way: the walk
    /// stops as soon as it *has* `SEARCH_FILE_CAP` notes, so a store holding
    /// notes past that budget is capped even when no extra note was ever
    /// visited. A verdict that only fired on a 2001st visit read a truncated
    /// answer as the whole store.
    #[test]
    fn the_search_report_counts_the_budget_the_way_the_kit_spends_it() {
        let root = scratch("warp-notes-search-budget");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for index in 0..SEARCH_FILE_CAP {
            std::fs::write(root.join(format!("n{index:04}.md")), "plain\n").unwrap();
        }
        // a folder that holds no note must not turn "read every note" into
        // "something was hidden": reaching the budget is only a cap when an
        // unread markdown file is actually there
        std::fs::create_dir_all(root.join("empty-folder")).unwrap();
        let exact = search_report(&root, "needle");
        assert!(
            !exact.capped,
            "a store of exactly the budget was read whole"
        );

        std::fs::write(root.join("one-more.md"), "the needle is here\n").unwrap();
        let over = search_report(&root, "needle");
        assert!(
            over.capped,
            "a store with notes past the budget did not read them all"
        );
        assert!(
            over.hits.len() < SEARCH_FILE_CAP,
            "the budget bounds what the search read, so a store exactly over it \
             cannot report every note: {} hits",
            over.hits.len()
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A symlink named `.md` must not bypass the content cap: the link's own
    /// metadata is tiny, while reading through it reaches an oversized file.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_note_does_not_bypass_the_content_cap() {
        use std::os::unix::fs::symlink;

        let root = scratch("warp-notes-search-symlink-cap");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let outside = std::env::temp_dir().join(format!(
            "warp-notes-symlink-target-{}.md",
            std::process::id()
        ));
        let mut body = String::from("needle\n");
        body.push_str(&"x".repeat(2 * 1024 * 1024));
        std::fs::write(&outside, body).unwrap();
        symlink(&outside, root.join("linked.md")).unwrap();

        let report = search_report(&root, "needle");
        assert!(report.capped, "the followed size exceeds the content cap");
        assert!(
            report
                .hits
                .iter()
                .all(|hit| hit.path.file_name() != Some(std::ffi::OsStr::new("linked.md"))),
            "the oversized target is not read for a match"
        );
        let scan = crate::tags::scan_scope(&root);
        assert!(scan.capped, "the tag scan applies the same cap");
        assert!(scan.by_path.is_empty());

        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A sanitized-name collision names the name that will land, not
    /// "File exists (os error 17)": the two halves must agree, so the
    /// sanitizer's rewrite is in the sentence the user reads.
    #[test]
    fn create_note_names_the_sanitized_collision() {
        let root = scratch("warp-notes-collide");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let created = create_note(&root, &root, "New/Note").unwrap();
        assert_eq!(created, root.join("New-Note.md"));

        // the same typed name sanitizes to the same file: the error quotes
        // the landed name, and never the raw OS error the old path leaked
        let err = create_note(&root, &root, "New/Note")
            .unwrap_err()
            .to_string();
        assert_eq!(err, "'New-Note.md' already exists.");
        assert!(!err.contains("os error"), "{err}");

        // a caller that already sanitized is just as clear
        let err = create_note(&root, &root, "New-Note.md")
            .unwrap_err()
            .to_string();
        assert_eq!(err, "'New-Note.md' already exists.");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_note_accepts_verbatim_root_with_new_parent() {
        // root canonicalized (verbatim on Windows), parent not yet on disk
        let tmp = std::env::temp_dir().join(format!("dt-notes-verbatim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("Repo");
        std::fs::create_dir_all(&root).unwrap();
        let canonical_root = root.canonicalize().unwrap();
        let parent = root.join("New Folder");
        create_note(&canonical_root, &parent, "note").unwrap();
        assert!(parent.join("note.md").is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn containment_rejects_escapes() {
        let tmp = std::env::temp_dir().join(format!("dt-notes-contain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("store");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(tmp.join("outside")).unwrap();
        assert!(ensure_under_root(&root, &tmp.join("outside")).is_err());
        assert!(ensure_under_root(&root, root.parent().unwrap()).is_err());
        assert!(ensure_under_root(&root, &root).is_ok());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The canonicalize-failure fallback is the last line of defence, so it
    /// must not compare unnormalised components.
    ///
    /// `.../store/../outside` lexically starts with `.../store`, so a fallback
    /// that only folded components would contain it — the `..` is what makes it
    /// escape, and only resolving the path reveals that. The parent that does
    /// not exist keeps canonicalization failing, which is exactly the branch
    /// a caller reaches when it names a folder it is about to create.
    #[test]
    fn containment_rejects_traversal_when_canonicalization_fails() {
        let tmp = std::env::temp_dir().join(format!("dt-notes-trav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("store");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(tmp.join("outside")).unwrap();

        // a target that cannot canonicalize, whose `..` steps out of the store
        let escaping = root.join("not-yet-created").join("../..").join("outside");
        assert!(
            escaping.canonicalize().is_err(),
            "the fixture must not resolve"
        );
        let error = ensure_under_root(&root, &escaping).expect_err("the `..` is refused");
        assert!(
            error.to_string().contains("parent or current directory"),
            "the refusal names what it will not trust: {error}"
        );

        // A leading `.` is refused on the same branch: `components()` folds an
        // *interior* `.` away, but a leading one survives as `CurDir`, and a
        // relative target can never be contained by an absolute store anyway.
        let dotted = Path::new("./note.md");
        assert!(
            dotted.canonicalize().is_err(),
            "the fixture must not resolve"
        );
        let error = ensure_under_root(&root, dotted).expect_err("a `.` is refused");
        assert!(
            error.to_string().contains("parent or current directory"),
            "{error}"
        );

        // and a plain not-yet-created path is still inside: the guard must not
        // refuse the ordinary create it exists to allow
        let inside = root.join("not-yet-created");
        assert!(inside.canonicalize().is_err());
        ensure_under_root(&root, &inside).expect("a new child of the store is contained");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A store root that is itself a symlink still contains its
    /// not-yet-existing children, and a symlinked folder inside the store
    /// cannot carry a create out of it.
    #[cfg(unix)]
    #[test]
    fn containment_follows_a_symlinked_root_and_refuses_a_symlinked_ancestor() {
        use std::os::unix::fs::symlink;

        let tmp = std::env::temp_dir().join(format!("dt-notes-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let real = tmp.join("real-store");
        std::fs::create_dir_all(&real).unwrap();
        let linked_root = tmp.join("notes");
        symlink(&real, &linked_root).unwrap();

        let created = create_note(&linked_root, &linked_root.join("new-folder"), "note").unwrap();
        assert_eq!(created, linked_root.join("new-folder/note.md"));
        assert!(real.join("new-folder/note.md").is_file());

        std::fs::write(real.join("alpha.md"), "alpha").unwrap();
        let renamed = rename_entry(&linked_root, &linked_root.join("alpha.md"), "Beta").unwrap();
        assert_eq!(renamed, linked_root.join("Beta.md"));
        assert!(real.join("Beta.md").is_file());

        let outside = tmp.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, real.join("escape")).unwrap();
        let error = ensure_under_root(&linked_root, &linked_root.join("escape/new/note.md"))
            .expect_err("a symlinked folder must not write outside the store");
        assert!(error.to_string().contains("escapes"), "{error}");
        let error = create_note(&linked_root, &linked_root.join("escape/new"), "note")
            .expect_err("the create must fail before touching the outside folder");
        assert!(error.to_string().contains("escapes"), "{error}");
        assert!(!outside.join("new").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rename_entry_keeps_note_extension_and_refuses_overwrite() {
        let root = scratch("warp-notes-rename");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("alpha.md"), "alpha").unwrap();
        std::fs::write(root.join("beta.md"), "beta").unwrap();
        std::fs::create_dir_all(root.join("folder")).unwrap();

        let renamed = rename_entry(&root, &root.join("alpha.md"), "Gamma").unwrap();
        assert_eq!(renamed, root.join("Gamma.md"));
        assert_eq!(std::fs::read_to_string(&renamed).unwrap(), "alpha");
        assert!(!root.join("alpha.md").exists());
        assert!(rename_entry(&root, &renamed, "beta").is_err());

        let folder = rename_entry(&root, &root.join("folder"), "Renamed").unwrap();
        assert_eq!(folder, root.join("Renamed"));
        assert!(folder.is_dir());

        let outside = scratch("warp-notes-rename-outside");
        assert!(rename_entry(&root, &outside, "escape").is_err());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn move_entry_refuses_a_folder_into_itself() {
        let root = scratch("warp-notes-move");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/sub")).unwrap();
        std::fs::write(root.join("a/note.md"), "note").unwrap();

        assert!(move_entry(&root, &root.join("a"), &root.join("a/sub")).is_err());
        let moved = move_entry(&root, &root.join("a/note.md"), &root.join("a/sub")).unwrap();
        assert_eq!(moved, root.join("a/sub/note.md"));
        assert_eq!(std::fs::read_to_string(&moved).unwrap(), "note");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_note_names_are_unique_and_leave_the_original() {
        let root = scratch("warp-notes-copy");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::write(root.join("a/note.md"), "body").unwrap();

        let first = duplicate_note(&root, &root.join("a/note.md")).unwrap();
        let second = duplicate_note(&root, &root.join("a/note.md")).unwrap();
        assert_eq!(first, root.join("a/note copy.md"));
        assert_eq!(second, root.join("a/note copy 2.md"));
        assert_eq!(std::fs::read_to_string(first).unwrap(), "body");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "body");
        assert_eq!(
            std::fs::read_to_string(root.join("a/note.md")).unwrap(),
            "body"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_note_rejects_traversal_and_joins_relative() {
        let root = std::env::temp_dir().join(format!("dt-notes-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(resolve_note_in_store(&root, Path::new("../escape.md")).is_err());
        // a not-yet-existing absolute path with .. must not pass lexically
        assert!(
            resolve_note_in_store(&root, &root.join("..").join("escape.md")).is_err(),
            "lexical containment missed a .. escape"
        );
        assert_eq!(
            resolve_note_in_store(&root, Path::new("a/b.md")).unwrap(),
            root.join("a/b.md")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
