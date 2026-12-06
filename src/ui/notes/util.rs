//! Cross-surface helpers: the wikilink rewrite the rename verbs drive,
//! backlinks, link retargeting, and the path bookkeeping a move rewrites.

use crate::notes_store as notes_core;
use gpui::{Context, Window};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use warpui_kit_markdown::live::InlineObjectKind;
use warpui_kit_markdown::{note_key, parse_document};

use super::NotesPage;
use super::editor::{BACKLINK_CAP, Backlink};

/// What a rename's link pass changed.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LinkRewrite {
    pub(super) updated: usize,
    pub(super) skipped: usize,
}

pub(super) fn collect_note_paths(items: &[Arc<notes_core::NotesTreeItem>], out: &mut Vec<PathBuf>) {
    for item in items {
        if item.is_folder {
            collect_note_paths(&item.children, out);
        } else {
            out.push(item.full_path.clone());
        }
    }
}

/// Every path the tree holds — folders included. The pinned scope draws the
/// notes that are still in the tree, so its row list is a membership test
/// against this rather than a second walk.
pub(super) fn collect_tree_paths(items: &[Arc<notes_core::NotesTreeItem>], out: &mut Vec<PathBuf>) {
    for item in items {
        out.push(item.full_path.clone());
        if item.is_folder {
            collect_tree_paths(&item.children, out);
        }
    }
}

/// Every folder's note count, at any depth, in one pass. The band that prints
/// it is drawn per frame and the recursive count it used to run is the length
/// of the folder — a 2000-note tree paid that per visible band.
pub(super) fn collect_folder_counts(
    items: &[Arc<notes_core::NotesTreeItem>],
    out: &mut HashMap<PathBuf, usize>,
) -> usize {
    let mut total = 0;
    for item in items {
        if item.is_folder {
            let count = collect_folder_counts(&item.children, out);
            out.insert(item.full_path.clone(), count);
            total += count;
        } else {
            total += 1;
        }
    }
    total
}

/// Whether a poll should do anything for this window's visibility state.
///
/// `None` is "the platform has not reported yet", which reads as visible: a
/// launch that starts on screen must not skip its own first poll, and the
/// observer only ever narrows what the loop already believes. A hidden window
/// is the one case where a store walk has no reader, so it is the one case
/// the loop stands down — the observer reconciles once on the frame it comes
/// back, which is why standing down hides nothing.
pub(super) fn poll_wanted(visible: Option<bool>) -> bool {
    visible != Some(false)
}

/// Whether two walks of the same root describe the same store. The poll
/// installs a walked tree only when this says it moved, so an unchanged store
/// costs a `read_dir` per interval and no repaint: the rows draw names,
/// folders and the last-write stamp, and those are exactly what a walk can
/// change. A file touched without changing its length is caught by the
/// modification time, not by content — the read that matters (the open note)
/// has its own metadata check in the reconcile.
pub(super) fn same_tree(
    left: &[Arc<notes_core::NotesTreeItem>],
    right: &[Arc<notes_core::NotesTreeItem>],
) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter().zip(right).all(|(left, right)| {
        left.name == right.name
            && left.full_path == right.full_path
            && left.is_folder == right.is_folder
            && left.modified == right.modified
            && same_tree(&left.children, &right.children)
    })
}

pub(super) fn store_relative(store_root: &Path, path: &Path) -> String {
    path.strip_prefix(store_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(super) fn rewrite_path(path: &Path, old: &Path, new: &Path) -> PathBuf {
    if path == old {
        return new.to_path_buf();
    }
    match path.strip_prefix(old) {
        Ok(relative) => new.join(relative),
        Err(_) => path.to_path_buf(),
    }
}

pub(super) fn rewrite_pref_list(list: &mut [String], store_root: &Path, old: &Path, new: &Path) {
    for entry in list {
        let absolute = store_root.join(&*entry);
        let rewritten = rewrite_path(&absolute, old, new);
        if rewritten != absolute {
            *entry = store_relative(store_root, &rewritten);
        }
    }
}

/// A note's age as the list and the head print it: now, 5m, 2h, 3d.
pub(super) fn age_label(modified: Option<std::time::SystemTime>) -> String {
    modified
        .and_then(|modified| std::time::SystemTime::now().duration_since(modified).ok())
        .map(|age| {
            let elapsed = age.as_secs();
            match elapsed {
                0..=59 => "now".to_string(),
                60..=3599 => format!("{}m", elapsed / 60),
                3600..=86_399 => format!("{}h", elapsed / 3600),
                _ => format!("{}d", elapsed / 86_400),
            }
        })
        .unwrap_or_else(|| "now".to_string())
}

/// The note's age for the head's right side: now, 5m, 2h, 3d.
///
/// `stat` is a syscall, and the head re-renders on every keystroke and every
/// caret move — so the answer is cached per path and recomputed only once the
/// bucket it prints could have changed (a minute for "now", an hour for "5m",
/// a day for "2h"). A miss on a path we just asked about is cached too: the
/// old version re-stat'ed a missing file on every frame.
pub(super) fn edited_age(
    path: &Path,
    cache: &mut Option<(PathBuf, String, std::time::Instant)>,
) -> String {
    const TTL: std::time::Duration = std::time::Duration::from_secs(60);
    if let Some((cached_path, label, at)) = cache
        && cached_path == path
        && at.elapsed() < TTL
    {
        return label.clone();
    }
    let now = std::time::Instant::now();
    let label = age_label(
        std::fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok()),
    );
    *cache = Some((path.to_path_buf(), label.clone(), now));
    label
}

/// Depth-first search of the note tree for a file name, case-insensitive like
/// Obsidian's link resolution.
pub(super) fn find_note(items: &[Arc<notes_core::NotesTreeItem>], file: &str) -> Option<PathBuf> {
    items.iter().find_map(|item| {
        if item.is_folder {
            find_note(&item.children, file)
        } else {
            item.name
                .eq_ignore_ascii_case(file)
                .then(|| item.full_path.clone())
        }
    })
}

/// One note's text with every `[[wikilink]]` that named `old` now naming
/// `new`, and how many links changed.
pub(super) fn rewrite_links_in_text(
    text: &str,
    old: &str,
    new: &str,
    is_folder: bool,
    stems: &HashSet<String>,
) -> (String, usize) {
    let edits = link_edits(text, old, new, is_folder, stems);
    let count = edits.len();
    (splice_links(text, &edits), count)
}

/// One `[[wikilink]]` target rewritten for a rename, or `None` when the link is
/// not about the renamed entry — including a link that already fails to
/// resolve, which is left alone.
///
/// `old` and `new` are scope-relative with `/` separators and no `.md`;
/// `stems` holds every note name of the scope (`note_key`), which is how the
/// editor decides that a link resolves (folders ignored). A note's link keeps
/// its folder part and changes only the trailing stem; a folder's link has the
/// run that named the folder swapped, wherever the author wrote it from.
pub(super) fn retarget_link(
    target: &str,
    old: &str,
    new: &str,
    is_folder: bool,
    stems: &HashSet<String>,
) -> Option<String> {
    let (note_part, suffix) = split_link_suffix(target);
    // a space the author left before the `#`/`^` is part of their sentence and
    // comes back untouched
    let path = note_part.trim_end();
    let gap = &note_part[path.len()..];
    if path.is_empty() {
        return None;
    }
    // `.md` is optional in a link, but a rewrite keeps it when it was written
    let ext = if path.to_ascii_lowercase().ends_with(".md") {
        &path[path.len() - 3..]
    } else {
        ""
    };
    let relative = &path[..path.len() - ext.len()];
    if relative.is_empty() || !stems.contains(&note_key(relative)) {
        return None;
    }
    let segments: Vec<&str> = relative
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let old_segments: Vec<&str> = old.split('/').filter(|s| !s.is_empty()).collect();
    let new_segments: Vec<&str> = new.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() || old_segments.is_empty() || new_segments.is_empty() {
        return None;
    }
    let mut rebuilt: Vec<&str> = segments.clone();
    if is_folder {
        // the folder's links are the ones that *start* with its path: a link
        // that leads with another folder named it from somewhere else, and a
        // prefix it does not lead with was never this folder
        let under = segments.len() > old_segments.len()
            && segments[..old_segments.len()]
                .iter()
                .zip(&old_segments)
                .all(|(left, right)| left.eq_ignore_ascii_case(right));
        if !under {
            return None;
        }
        rebuilt.splice(..old_segments.len(), new_segments.iter().copied());
    } else {
        // only the trailing name changes, so a path-qualified link keeps the
        // folder it named
        let same = segments
            .last()
            .zip(old_segments.last())
            .is_some_and(|(left, right)| left.eq_ignore_ascii_case(right));
        if !same {
            return None;
        }
        let last = new_segments.last()?;
        *rebuilt.last_mut()? = last;
    }
    Some(format!("{}{}{}{}", rebuilt.join("/"), ext, gap, suffix))
}

/// The name a rename gives an entry, as a link spells it: scope-relative, `/`
/// separated, and without the `.md` a link leaves optional. The rename itself
/// refuses a path outside the scope, and so does this. `is_folder` is the
/// entry's kind rather than `path.is_dir()`: the old path is gone by the time
/// the link pass runs, and a folder is free to be named `x.md`.
pub(super) fn link_stem(scope: &Path, path: &Path, is_folder: bool) -> Option<String> {
    let relative = path.strip_prefix(scope).ok()?.to_string_lossy();
    let text = relative.replace('\\', "/");
    if is_folder {
        return Some(text);
    }
    let stem = text
        .rsplit_once('/')
        .map_or(text.as_str(), |(_, name)| name);
    let stem = stem
        .strip_suffix(".md")
        .or_else(|| stem.strip_suffix(".MD"))
        .unwrap_or(stem);
    Some(match text.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{stem}"),
        None => stem.to_string(),
    })
}

/// A `[[wikilink]]` target split into the note part and the `#heading`/
/// `^block` suffix, which a rewrite must leave alone.
pub(super) fn split_link_suffix(target: &str) -> (&str, &str) {
    match target.find(['#', '^']) {
        Some(at) => target.split_at(at),
        None => (target, ""),
    }
}

/// Every `[[wikilink]]` splice that renamed `old` to `new`, as byte range and
/// replacement. The target is spliced by the object's range, so an alias, a
/// `#heading`/`^block` suffix and the surrounding text stay byte-identical:
/// no regex over the file.
pub(super) fn link_edits(
    text: &str,
    old: &str,
    new: &str,
    is_folder: bool,
    stems: &HashSet<String>,
) -> Vec<(std::ops::Range<usize>, String)> {
    let document = parse_document(text);
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for line in &document.lines {
        for object in &line.objects {
            if !matches!(&object.kind, InlineObjectKind::WikiLink { .. }) {
                continue;
            }
            // the object covers `[[…]]`; the target is the part inside
            let start = object.range.start + 2;
            let Some(end) = object.range.end.checked_sub(2) else {
                continue;
            };
            if end <= start {
                continue;
            }
            let Some(inner) = text.get(start..end) else {
                continue;
            };
            // the parser splits the alias at the first `|` and trims the target
            let raw = inner.split('|').next().unwrap_or(inner);
            let core = raw.trim();
            if core.is_empty() {
                continue;
            }
            let Some(rewritten) = retarget_link(core, old, new, is_folder, stems) else {
                continue;
            };
            let offset = start + (raw.len() - raw.trim_start().len());
            edits.push((offset..offset + core.len(), rewritten));
        }
    }
    edits
}

/// `text` with `edits` spliced in, back to front so earlier ranges stay valid.
pub(super) fn splice_links(text: &str, edits: &[(std::ops::Range<usize>, String)]) -> String {
    let mut out = text.to_string();
    for (range, replacement) in edits.iter().rev() {
        out.replace_range(range.clone(), replacement);
    }
    out
}

/// The caret after `edits`: every splice before it moves it by the length
/// difference, and a caret inside a rewritten target parks at its end. The
/// editor clamps whatever comes back, so a stale offset is safe.
pub(super) fn map_caret(caret: usize, edits: &[(std::ops::Range<usize>, String)]) -> usize {
    let mut mapped = caret as isize;
    for (range, replacement) in edits {
        if range.end <= caret {
            mapped += replacement.len() as isize - range.len() as isize;
        } else if range.start < caret {
            mapped = range.start as isize + replacement.len() as isize;
        }
    }
    usize::try_from(mapped.max(0)).unwrap_or(0)
}

/// Every backlink of `target`, and whether the cap hid any: the count is the
/// full number found, not the number returned.
pub(super) fn backlinks_for(
    scope: &Path,
    store_root: &Path,
    target: &str,
    current: &Path,
) -> (Vec<Backlink>, bool) {
    let mut paths = Vec::new();
    collect_note_paths(&notes_core::load_tree(scope), &mut paths);
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    for path in paths {
        if path == current || !seen.insert(path.clone()) {
            continue;
        }
        let Ok(text) = notes_core::read_note(&path) else {
            continue;
        };
        let document = parse_document(&text);
        let linked = document.lines.iter().any(|line| {
            line.objects.iter().any(|object| {
                matches!(&object.kind, InlineObjectKind::WikiLink { target: link }
                    if note_key(link) == target)
            })
        });
        if !linked {
            continue;
        }
        let title = path
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        links.push(Backlink {
            path: path.clone(),
            title,
            relative: store_relative(store_root, &path),
        });
    }
    links.sort_by(|left, right| left.title.cmp(&right.title));
    let capped = links.len() > BACKLINK_CAP;
    links.truncate(BACKLINK_CAP);
    (links, capped)
}

impl NotesPage {
    pub(super) fn open_note_anywhere(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let outside_scope = self
            .notes_root()
            .is_some_and(|scope| !path.starts_with(&scope));
        if outside_scope {
            self.notes_scope = None;
            self.prefs.notes_scope = None;
            self.prefs.save();
            self.tree_loaded_for = None;
        }
        if let Some(scope) = self.notes_root() {
            self.refresh_tree(&scope, cx);
        }
        self.expand_to(&path);
        self.remember_expanded();
        self.open_note(path, window, cx);
    }

    /// The sidebar search: the walk reads up to 2000 note files, so it is
    /// debounced and pushed off the UI thread — a newer keystroke invalidates
    /// whatever is still in flight.
    /// Ctrl+F: every match of the term, case-insensitive when the term is
    /// ASCII (the lowercase copy keeps every byte offset in place), and the
    /// first one selected in the editor.
    pub(super) fn run_find(&mut self, term: String, cx: &mut Context<Self>) {
        self.find_hits.clear();
        self.find_index = 0;
        let text = self.editor.read(cx).value();
        let term = term.trim().to_string();
        if !term.is_empty() && self.open_note.is_some() {
            let (hay, needle) = if term.is_ascii() {
                (text.to_ascii_lowercase(), term.to_ascii_lowercase())
            } else {
                (text.to_string(), term.clone())
            };
            let mut from = 0;
            while let Some(offset) = hay[from..].find(&needle) {
                let start = from + offset;
                self.find_hits.push(start..start + needle.len());
                from = start + needle.len().max(1);
            }
        }
        // the revision these ranges were walked against, and the note they
        // belong to: the frame compares both before trusting the ranges
        self.find_revision = Some(self.editor.read(cx).revision());
        self.find_note = self.open_note.clone();
        self.select_find_hit(cx);
        cx.notify();
    }

    /// Keeps the find bar honest: an edit, a format-bar op, an Undo, a
    /// reload or a note switch moves the document under the ranges `run_find`
    /// walked, and a stale range selects the wrong bytes (or panics on a
    /// boundary that no longer exists). Recomputing against the editor's
    /// revision is a prefix-normalized `find`, so it is paid only when the
    /// document actually changed — not on every caret move.
    pub(super) fn keep_find_current(&mut self, cx: &mut Context<Self>) {
        if !self.find_open {
            return;
        }
        let revision = self.editor.read(cx).revision();
        let note = self.open_note.clone();
        if self.find_revision == Some(revision) && self.find_note == note {
            return;
        }
        // a note switch starts over: the old note's offsets mean nothing here.
        // The bar is closed by every switch anyway (`remember_open_state`),
        // so this is the belt beside that brace — and it must not be reached
        // by a rename, which keeps the document and changes only its path:
        // `after_path_change` rewrites `find_note` with the path, so the
        // guard above still holds for it. Recomputing here is the fallback
        // when it does not, never a reason to throw the matches away.
        if self.find_note != note {
            self.find_hits.clear();
            self.find_index = 0;
            self.find_revision = Some(revision);
            self.find_note = note;
            let term = self.find.read(cx).value().to_string();
            self.run_find(term, cx);
            return;
        }
        let term = self.find.read(cx).value().to_string();
        self.run_find(term, cx);
    }

    /// Puts the editor's selection on the current match, so the note shows
    /// where it is even while the find field keeps the keyboard.
    pub(super) fn select_find_hit(&mut self, cx: &mut Context<Self>) {
        if let Some(range) = self.find_hits.get(self.find_index).cloned() {
            self.editor
                .update(cx, |editor, cx| editor.set_selected_range(range, cx));
        }
    }

    /// Enter and Shift+Enter walk the matches, wrapping at either end.
    pub(super) fn step_find(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.find_hits.is_empty() {
            return;
        }
        let len = self.find_hits.len() as isize;
        self.find_index = (self.find_index as isize + delta).rem_euclid(len) as usize;
        self.select_find_hit(cx);
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        cx.notify();
        let editor = self.editor.clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Rewrites every `[[wikilink]]` the renamed entry owned, across the scope
    /// it was renamed in: the open buffer through the editor (one undoable
    /// edit, so Ctrl+Z brings the old targets back), every other note on disk
    /// — but never over a dirty or conflicted buffer, which is parked until
    /// its own save decides. Mirrors `backlinks_for`'s walk, so the hidden app
    /// folder stays out and the count matches what the Links panel lost.
    pub(super) fn rewrite_links_in_scope(
        &mut self,
        scope: &Path,
        old: &Path,
        new: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LinkRewrite {
        let mut done = LinkRewrite::default();
        // `new` exists, so its kind is the entry's kind: the old path is gone
        let is_folder = new.is_dir();
        let (Some(old_key), Some(new_key)) = (
            link_stem(scope, old, is_folder),
            link_stem(scope, new, is_folder),
        ) else {
            return done;
        };
        let mut paths = Vec::new();
        collect_note_paths(&notes_core::load_tree(scope), &mut paths);
        let mut stems = HashSet::new();
        for path in &paths {
            if let Some(name) = path.file_name() {
                stems.insert(note_key(&name.to_string_lossy()));
            }
        }
        // the renamed note still answers to its old name in this walk: the
        // tree on disk already says `new`, and its old links must resolve
        if let Some(name) = old.file_name() {
            stems.insert(note_key(&name.to_string_lossy()));
        }

        for path in paths {
            let open = self.open_note.as_deref() == Some(path.as_path());
            if open {
                // a conflicted buffer is never written over: its own Reload /
                // Overwrite decides, and the toast says the links wait
                if self.conflict {
                    done.skipped += 1;
                    continue;
                }
                let text = self.editor.read(cx).value().to_string();
                let edits = link_edits(&text, &old_key, &new_key, is_folder, &stems);
                if edits.is_empty() {
                    continue;
                }
                done.updated += edits.len();
                let rewritten = splice_links(&text, &edits);
                let caret = map_caret(self.editor.read(cx).selected_range().end, &edits);
                self.editor.update(cx, |state, cx| {
                    // replace_all keeps the undo stack, unlike set_value
                    state.replace_all(rewritten.as_str(), window, cx);
                    state.set_selected_range(caret..caret, cx);
                });
                // the edit is now the buffer, so the normal save path writes
                // it — the disk never learns the new targets from a blind
                // write, and Ctrl+Z still reaches the old text
                self.save_current(cx);
                continue;
            }
            if self.dirty.contains_key(&path) || self.conflicts.contains(&path) {
                done.skipped += 1;
                continue;
            }
            let Ok(text) = notes_core::read_note(&path) else {
                continue;
            };
            let (rewritten, count) =
                rewrite_links_in_text(&text, &old_key, &new_key, is_folder, &stems);
            if count == 0 {
                continue;
            }
            match notes_core::write_note(&path, &rewritten) {
                Ok(()) => done.updated += count,
                Err(err) => {
                    tracing::warn!("could not rewrite the links in {}: {err}", path.display())
                }
            }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::poll_wanted;

    /// The poll's visibility gate: only a window the compositor is not
    /// presenting stands the loop down. `None` is the launch's first frame,
    /// which must poll like a visible one — otherwise a window that opens on
    /// screen would skip the reconcile that fills it.
    #[test]
    fn only_a_hidden_window_stands_the_poll_down() {
        assert!(
            poll_wanted(None),
            "the first frame polls like a visible one"
        );
        assert!(poll_wanted(Some(true)), "a presented window polls");
        assert!(
            !poll_wanted(Some(false)),
            "a hidden window has no reader to keep current"
        );
    }
}
