//! The tab strip's state machine: open, close, reopen, history, and the
//! navigation verbs that keep one live buffer per tab.

use crate::notes_store as notes_core;
use gpui::{Context, Window};
use std::path::{Path, PathBuf};

use super::editor::ContextTab;
use super::titlebar::OpenTab;
use super::util::{find_note, rewrite_path, rewrite_pref_list, store_relative};
use super::{NotesPage, NoticeKind};

/// How an open lands in the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpenMode {
    /// A single click in the note list: a preview tab, replaced by the next
    /// single click unless it was kept.
    Preview,
    /// Navigation — quick open, search, a link, history, a launch: it takes
    /// the active tab's slot, the app's one-tab-at-a-time behavior.
    Reuse,
    /// A deliberate new tab: appended after the others, permanently.
    New,
}

/// How many closed tabs one window remembers for `Ctrl+Shift+T`. Ten is a
/// working session's worth of "oops", not a second history: the stack is a
/// small undo for the tab strip, and the oldest entry falling off the bottom is
/// what keeps it from growing without end in a window left open for days.
pub(super) const CLOSED_TAB_CAP: usize = 10;

impl NotesPage {
    pub(crate) fn open_note(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_note_inner(path, window, cx, OpenMode::Reuse, true);
    }

    /// A single click in the note list: the tab is a preview the next click
    /// may take over.
    pub(super) fn open_note_preview(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_note_inner(path, window, cx, OpenMode::Preview, true);
    }

    pub(super) fn open_note_new_tab(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_note_inner(path, window, cx, OpenMode::New, true);
    }

    /// Opens a note in the current tab (or in a new one), records history and
    /// keeps the tab list coherent. A path already open activates its tab.
    pub(super) fn open_note_inner(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        mode: OpenMode,
        record_history: bool,
    ) {
        self.tab_menu = None;
        self.cancel_link_completion(cx);
        self.cancel_slash_menu(cx);
        if let Some(index) = self.open_tabs.iter().position(|tab| tab.path == path) {
            // a deliberate open keeps the tab it lands on
            let mut kept = false;
            if mode != OpenMode::Preview
                && let Some(tab) = self.open_tabs.get_mut(index)
                && tab.preview
            {
                tab.preview = false;
                kept = true;
            }
            if index != self.active_tab {
                self.activate_tab(index, window, cx);
            } else {
                self.editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            }
            if record_history {
                self.push_history(path);
            }
            if kept {
                cx.notify();
            }
            self.sync_open_tabs_pref();
            self.prefs.save();
            return;
        }
        self.save_for_navigation(cx);
        // the text and the metadata come from one pair, stat before read: the
        // baseline has to describe the bytes the buffer was seeded from, or the
        // first autosave sees a matching stamp on a file that moved under it
        let (baseline, meta) = match notes_core::read_with_meta(&path) {
            Ok(pair) => pair,
            Err(err) => {
                self.notice(
                    cx,
                    NoticeKind::Error,
                    &format!("cannot open {}: {err}", path.display()),
                );
                return;
            }
        };
        let content = self
            .dirty
            .get(&path)
            .cloned()
            .unwrap_or_else(|| baseline.clone());
        let conflict = self.conflicts.contains(&path);
        let tab = OpenTab {
            path: path.clone(),
            saved_text: baseline.clone(),
            saved_meta: Some(meta),
            conflict,
            preview: mode == OpenMode::Preview,
            // a fresh tab starts where `set_value` parks it
            caret: 0,
        };
        match mode {
            OpenMode::New => {
                self.open_tabs.push(tab);
                self.active_tab = self.open_tabs.len() - 1;
            }
            OpenMode::Reuse => match self.open_tabs.get_mut(self.active_tab) {
                Some(slot) => *slot = tab,
                None => {
                    self.open_tabs.push(tab);
                    self.active_tab = self.open_tabs.len() - 1;
                }
            },
            OpenMode::Preview => {
                // one preview slot: the active tab when it is a preview, else
                // the tab that already is one, else a fresh tab beside the
                // active one
                let slot = if self
                    .open_tabs
                    .get(self.active_tab)
                    .is_some_and(|tab| tab.preview)
                {
                    Some(self.active_tab)
                } else {
                    self.open_tabs.iter().position(|tab| tab.preview)
                };
                if let Some(index) = slot {
                    self.open_tabs[index] = tab;
                    self.active_tab = index;
                } else if self.open_tabs.is_empty() {
                    self.open_tabs.push(tab);
                    self.active_tab = 0;
                } else {
                    // plant it right after the kept tab, as VS Code does
                    let at = (self.active_tab + 1).min(self.open_tabs.len());
                    self.open_tabs.insert(at, tab);
                    self.active_tab = at;
                }
            }
        }
        self.sync_open_tabs_pref();
        self.remember_open_state(path, baseline, content, Some(meta), conflict, window, cx);
        if record_history {
            self.push_history(self.open_note.clone().unwrap_or_default());
        }
        cx.notify();
    }

    /// A double click on a tab keeps it: it stops being the slot a single
    /// click takes over.
    pub(super) fn keep_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.open_tabs.get_mut(index) else {
            return;
        };
        tab.preview = false;
        self.activate_tab(index, window, cx);
        cx.notify();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the tab baseline, content and metadata travel together"
    )]
    pub(super) fn remember_open_state(
        &mut self,
        path: PathBuf,
        baseline: String,
        content: String,
        meta: Option<notes_core::FileMeta>,
        conflict: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_ai_rewrite(cx);
        self.saved_text = baseline;
        self.saved_meta = meta;
        self.conflict = conflict;
        self.find_open = false;
        self.find_hits.clear();
        self.find_index = 0;
        // the ranges belonged to the note being replaced, even if the bar is
        // reopened on the new one before its first frame
        self.find_revision = None;
        self.find_note = None;
        self.age_cache = None;
        self.outline_cache = None;
        // Only a note the list actually draws becomes the cursor: a note
        // reached from quick open while a tag chip hides it, or opened in the
        // Pinned scope without being pinned, must not arm a tree verb on a
        // row the user cannot see.
        let drawn = match self.list_scope {
            super::tree::ListScope::All => {
                self.tag_filter.is_none() || self.note_membership.contains(&path)
            }
            super::tree::ListScope::Pinned => self.pinned_rows().iter().any(|row| row == &path),
        };
        if drawn {
            self.tree_cursor = Some(path.clone());
        }
        self.open_note = Some(path.clone());
        let folder = path.parent().map(Path::to_path_buf);
        let relative = store_relative(&self.store_root, &path);
        self.prefs.open_note = Some(relative.clone());
        self.prefs.recent.retain(|recent| recent != &relative);
        self.prefs.recent.insert(0, relative);
        self.prefs.recent.truncate(20);
        self.prefs.save();
        self.editor.update(cx, |state, cx| {
            state.set_base_dir(folder, cx);
            state.set_asset_root(Some(self.store_root.clone()), cx);
            state.set_value(content, window, cx);
            state.focus(window, cx);
        });
        self.sync_active_tab();
        if self.context_open && self.context_tab == ContextTab::Links {
            self.refresh_backlinks(cx);
        }
        self.set_note_window_title(window);
    }

    /// Saves the outgoing active tab before navigation. A failed write is
    /// parked; a changed-on-disk write keeps the conflict so the tab can
    /// offer Reload/Overwrite when it comes back.
    pub(super) fn save_for_navigation(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.open_note.clone() else {
            return;
        };
        // the outgoing tab keeps its caret before anything reloads a document
        self.capture_active_tab_caret(cx);
        let text = self.editor.read(cx).value().to_string();
        if text != self.saved_text {
            match Self::write_checked(&current, &text, self.saved_meta) {
                Ok(true) => {
                    self.saved_text = text;
                    self.saved_meta = notes_core::note_meta(&current);
                    self.dirty.remove(&current);
                    self.conflicts.remove(&current);
                    tracing::info!("saved {}", current.display());
                }
                Ok(false) => {
                    self.park_conflict(current.clone(), text);
                    self.notice(
                        cx,
                        NoticeKind::Error,
                        &format!(
                            "{} changed on disk; the unsaved buffer was kept",
                            current.display()
                        ),
                    );
                }
                Err(err) => {
                    self.dirty.insert(current, text);
                    self.notice(cx, NoticeKind::Error, &format!("note save failed: {err}"));
                }
            }
        } else {
            self.dirty.remove(&current);
        }
        self.sync_active_tab();
    }

    pub(super) fn sync_active_tab(&mut self) {
        let Some(path) = self.open_note.clone() else {
            return;
        };
        if let Some(tab) = self.open_tabs.get_mut(self.active_tab) {
            tab.path = path;
            tab.saved_text = self.saved_text.clone();
            tab.saved_meta = self.saved_meta;
            tab.conflict = self.conflict;
        }
    }

    /// Mirrors the live tab strip into the store-relative `open_tabs` pref.
    /// Callers save `prefs` (or ride `remember_open_state`'s save).
    pub(super) fn sync_open_tabs_pref(&mut self) {
        self.prefs.open_tabs = self
            .open_tabs
            .iter()
            .map(|tab| store_relative(&self.store_root, &tab.path))
            .collect();
    }

    /// Rebuilds the saved tab strip from disk for a bare/`--root` launch.
    /// Missing or escaping entries are pruned; the active tab is the saved
    /// `open_note` when it survives, else the last restored tab. Returns
    /// `false` when nothing survived so the caller's single-note fallback
    /// runs instead.
    pub(super) fn restore_open_tabs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut restored: Vec<OpenTab> = Vec::new();
        for relative in &self.prefs.open_tabs {
            let Ok(path) = notes_core::resolve_note_in_store(&self.store_root, Path::new(relative))
            else {
                continue;
            };
            if !path.is_file() || restored.iter().any(|tab| tab.path == path) {
                continue;
            }
            let Ok((baseline, meta)) = notes_core::read_with_meta(&path) else {
                continue;
            };
            restored.push(OpenTab {
                path,
                saved_text: baseline,
                saved_meta: Some(meta),
                conflict: false,
                preview: false,
                caret: 0,
            });
        }
        if restored.is_empty() {
            if !self.prefs.open_tabs.is_empty() {
                self.prefs.open_tabs.clear();
                self.prefs.save();
            }
            return false;
        }
        let active_tab = self
            .prefs
            .open_note
            .as_ref()
            .and_then(|open| {
                restored
                    .iter()
                    .position(|tab| &store_relative(&self.store_root, &tab.path) == open)
            })
            .unwrap_or(restored.len() - 1);
        let active_path = restored[active_tab].path.clone();
        self.open_tabs = restored;
        self.active_tab = active_tab;
        self.sync_open_tabs_pref();
        self.expand_to(&active_path);
        self.load_active_tab(window, cx);
        true
    }

    /// Remembers where the reader left the caret in the outgoing tab. Every
    /// way out of a tab runs through `save_for_navigation`, so this is the
    /// one capture point: a switch, a close, a history walk, or the preview
    /// slot being taken over.
    pub(super) fn capture_active_tab_caret(&mut self, cx: &gpui::App) {
        let caret = self.editor.read(cx).selected_range().end;
        if let Some(tab) = self.open_tabs.get_mut(self.active_tab) {
            tab.caret = caret;
        }
    }

    /// Puts the remembered caret back after `remember_open_state` reloaded the
    /// document. `set_selected_range` clamps the offset to the text (the note
    /// may have changed on disk while the tab was inactive, so a stale byte
    /// offset must never panic) and reveals the caret, which is how the view
    /// follows it without a scroll setter. Undo history and the pixel scroll
    /// are not restored: `set_value` clears both by design (the roadmap's D5
    /// decision), so the caret is what a tab brings back.
    pub(super) fn restore_active_tab_caret(&mut self, caret: usize, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_selected_range(caret..caret, cx));
    }

    pub(super) fn activate_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_menu = None;
        if index >= self.open_tabs.len() || index == self.active_tab {
            return;
        }
        self.save_for_navigation(cx);
        self.active_tab = index;
        self.load_active_tab(window, cx);
        cx.notify();
    }

    pub(super) fn load_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.open_tabs.get(self.active_tab).cloned() else {
            return;
        };
        let mut baseline = tab.saved_text.clone();
        let mut meta = tab.saved_meta;
        let mut conflict = tab.conflict;
        let mut content = self
            .dirty
            .get(&tab.path)
            .cloned()
            .unwrap_or_else(|| baseline.clone());
        // A clean inactive tab follows an external edit when it comes back.
        // The stat runs first and the text after it, from one read: taking the
        // stat from one call and the text from another let a file that changed
        // between them pair an old buffer with a new baseline.
        if !self.dirty.contains_key(&tab.path) && notes_core::note_meta(&tab.path) != meta {
            // the whole pair, from the one read: a stat from here and a text
            // from there can disagree about which file they described
            if let Ok((text, fresh)) = notes_core::read_with_meta(&tab.path) {
                baseline = text.clone();
                meta = Some(fresh);
                conflict = false;
                content = text;
            }
        }
        self.remember_open_state(tab.path, baseline, content, meta, conflict, window, cx);
        // `remember_open_state` replaced the document, which parked the caret
        // at the note start and cleared the history; put the caret the tab was
        // left with back, clamped to whatever the note says now
        self.restore_active_tab_caret(tab.caret, cx);
    }

    pub(super) fn push_history(&mut self, path: PathBuf) {
        if self.history.get(self.history_index) == Some(&path) {
            return;
        }
        self.history.truncate(self.history_index + 1);
        self.history.push(path);
        if self.history.len() > 50 {
            self.history.remove(0);
        }
        self.history_index = self.history.len().saturating_sub(1);
    }

    pub(super) fn clear_active_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_ai_rewrite(cx);
        self.open_note = None;
        self.saved_text.clear();
        self.saved_meta = None;
        self.conflict = false;
        self.find_open = false;
        self.prefs.open_note = None;
        self.prefs.save();
        self.editor
            .update(cx, |editor, cx| editor.set_value("", window, cx));
        self.set_note_window_title(window);
        // the editor is gone from the frame; without a successor the keys go
        // nowhere until the next click (even Ctrl+P/Ctrl+N stop answering)
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// Closes a tab and records it for `Ctrl+Shift+T`.
    ///
    /// Every close lands on the stack — `×`, middle click, the tab menu's
    /// Close, and the tabs that "Close other tabs" / "Close tabs to the right"
    /// take with them — because each of those is the user closing a tab on
    /// purpose, and a chord that only undid one of them would be a promise the
    /// menu breaks. The one close that is *not* a user asking for a tab again
    /// is the Trash: `trash_path` drops the tabs of a note it just deleted in
    /// one retain, never through this function, so a note the user deleted
    /// cannot come back as a tab. The push lives here rather than in
    /// `remove_tab` for exactly that reason: the strip surgery stays reusable,
    /// and "a user asked for this" is the condition for the stack.
    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        if let Some(closed) = self.remove_tab(index, window, cx) {
            self.push_closed_tab(closed);
        }
        cx.notify();
    }

    /// The strip surgery behind `close_tab`: drops the tab, saves or reloads
    /// around it, and hands back the path it closed.
    pub(super) fn remove_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        if index >= self.open_tabs.len() {
            return None;
        }
        let path = self.open_tabs[index].path.clone();
        if index == self.active_tab {
            self.save_for_navigation(cx);
            self.open_tabs.remove(index);
            if self.open_tabs.is_empty() {
                self.clear_active_note(window, cx);
            } else {
                self.active_tab = index.min(self.open_tabs.len() - 1);
                self.load_active_tab(window, cx);
            }
        } else {
            self.open_tabs.remove(index);
            if index < self.active_tab {
                self.active_tab -= 1;
            }
        }
        self.sync_open_tabs_pref();
        self.prefs.save();
        Some(path)
    }

    /// Pushes a closed tab's path, newest first, capped. A path already on the
    /// stack moves back to the top rather than doubling: closing `a`, `b`, `a`
    /// must need one chord per tab, not three presses for two tabs.
    pub(super) fn push_closed_tab(&mut self, path: PathBuf) {
        self.closed_tabs.retain(|closed| closed != &path);
        self.closed_tabs.insert(0, path);
        self.closed_tabs.truncate(CLOSED_TAB_CAP);
    }

    /// `Ctrl+Shift+T`: reopens the newest closed tab, as a kept tab that takes
    /// the focus, and consumes it so a second press restores the one before it
    /// instead of duplicating this one. A note already open just activates —
    /// the app keeps one tab per path, and two strips naming the same note is
    /// two buffers racing to autosave it.
    ///
    /// A path whose file no longer exists is reported in the app's notice voice
    /// and dropped instead of opened. Opening it would end in a raw OS error
    /// from `read_note` ("No such file or directory") that reads as a bug
    /// rather than as "the note is gone", and it would leave an editor holding a
    /// path with no file behind it — a buffer the next autosave would happily
    /// write back. Dropping the entry also stops the chord offering it again.
    pub(super) fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.closed_tabs.first().cloned() else {
            return;
        };
        self.closed_tabs.remove(0);
        // The stack is store-scoped; a path that escaped it (a symlink
        // retargeted since the tab closed) must not be opened as a note.
        let inside = notes_core::ensure_under_root(&self.store_root, &path).is_ok();
        if inside && path.is_file() {
            self.expand_to(&path);
            self.open_note_new_tab(path, window, cx);
        } else {
            self.notice(cx, NoticeKind::Info, "that note is gone");
            cx.notify();
        }
    }

    /// Closes every tab but `keep`, leaving the kept tab active. Activating it
    /// first saves the outgoing buffer through the same path a click does;
    /// every other tab then closes exactly as its own × would.
    pub(super) fn close_other_tabs(
        &mut self,
        keep: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if keep >= self.open_tabs.len() {
            return;
        }
        self.activate_tab(keep, window, cx);
        for index in (0..self.open_tabs.len()).rev() {
            if index != keep {
                self.close_tab(index, window, cx);
            }
        }
    }

    /// Closes the tabs after `index`, from the highest down so the indices
    /// stay valid. When the active tab was among them the right-clicked tab
    /// takes the focus; otherwise the active tab is untouched.
    pub(super) fn close_tabs_to_the_right(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.open_tabs.len() {
            return;
        }
        let active_was_closed = self.active_tab > index;
        for at in (index + 1..self.open_tabs.len()).rev() {
            self.close_tab(at, window, cx);
        }
        if active_was_closed {
            self.activate_tab(index, window, cx);
        }
    }

    pub(super) fn go_history(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.is_empty() {
            return;
        }
        let next = (self.history_index as isize)
            .saturating_add(delta)
            .clamp(0, self.history.len() as isize - 1) as usize;
        if next == self.history_index {
            return;
        }
        let path = self.history[next].clone();
        self.history_index = next;
        self.open_note_inner(path, window, cx, OpenMode::Reuse, false);
    }

    /// A clicked `[[wikilink]]`: the note with that name, next to the open
    /// note first, then anywhere under the notes root. Like Obsidian, a link
    /// to a note that does not exist yet creates it beside the open one.
    pub(super) fn follow_link(
        &mut self,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = target.split(['#', '^']).next().unwrap_or(target).trim();
        if name.is_empty() {
            return;
        }
        let file = if name.ends_with(".md") {
            name.to_string()
        } else {
            format!("{name}.md")
        };
        let sibling = self
            .open_note
            .as_ref()
            .and_then(|note| note.parent())
            .map(|folder| folder.join(&file))
            .filter(|path| path.is_file());
        let found = sibling.or_else(|| {
            let items = notes_core::load_tree(&self.notes_root());
            find_note(&items, &file)
        });
        if let Some(path) = found {
            self.open_note(path, window, cx);
            return;
        }
        let root = self.notes_root();
        let folder = self
            .open_note
            .as_ref()
            .and_then(|note| note.parent())
            .map_or_else(|| root.clone(), Path::to_path_buf);
        let Some(clean) = notes_core::sanitize_entry_name(name, true) else {
            self.notice(cx, NoticeKind::Info, &format!("Not a usable name: {name}"));
            return;
        };
        match notes_core::create_note(&root, &folder, &clean) {
            Ok(path) => {
                self.refresh_tree(&root, cx);
                self.open_note(path, window, cx);
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("note create failed: {err}")),
        }
    }

    pub(super) fn after_path_change(
        &mut self,
        old: &Path,
        new: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // `rewrite_path` answers `new` for the entry itself; splicing an empty
        // relative onto the destination instead left a trailing separator
        // (`archive/note.md/`), which no `stat` resolves — the next store poll
        // read that as "deleted on disk" and raised a conflict over a note the
        // user had just moved.
        if let Some(open) = self.open_note.clone()
            && open.starts_with(old)
        {
            self.cancel_ai_rewrite(cx);
            let updated = rewrite_path(&open, old, new);
            self.open_note = Some(updated.clone());
            self.saved_meta = notes_core::note_meta(&updated);
            self.prefs.open_note = Some(store_relative(&self.store_root, &updated));
            self.editor.update(cx, |state, cx| {
                state.set_base_dir(updated.parent().map(Path::to_path_buf), cx);
            });
            self.set_note_window_title(window);
        }
        for tab in &mut self.open_tabs {
            tab.path = rewrite_path(&tab.path, old, new);
            tab.saved_meta = notes_core::note_meta(&tab.path);
        }
        self.saved_meta = self
            .open_note
            .as_ref()
            .and_then(|path| notes_core::note_meta(path));
        self.dirty = self
            .dirty
            .drain()
            .map(|(path, text)| (rewrite_path(&path, old, new), text))
            .collect();
        self.conflicts = self
            .conflicts
            .drain()
            .map(|path| rewrite_path(&path, old, new))
            .collect();
        self.expanded = self
            .expanded
            .drain()
            .map(|path| rewrite_path(&path, old, new))
            .collect();
        self.tree_cursor = self
            .tree_cursor
            .as_ref()
            .map(|path| rewrite_path(path, old, new));
        // history and the reopen stack carry paths too: a rename/move must
        // not leave Alt+Left or Ctrl+Shift+T pointing at a path that no
        // longer exists. Duplicates can appear when a rewritten entry meets
        // one already in the list; the current history position stays on the
        // same entry.
        let current = self.history_index.min(self.history.len().saturating_sub(1));
        let rewritten_history: Vec<PathBuf> = self
            .history
            .iter()
            .map(|path| rewrite_path(path, old, new))
            .collect();
        let mut history: Vec<PathBuf> = Vec::with_capacity(rewritten_history.len());
        let mut history_index = 0usize;
        for (index, path) in rewritten_history.into_iter().enumerate() {
            if let Some(at) = history.iter().position(|entry| entry == &path) {
                if index == current {
                    history_index = at;
                }
            } else {
                if index == current {
                    history_index = history.len();
                }
                history.push(path);
            }
        }
        self.history = history;
        self.history_index = history_index.min(self.history.len().saturating_sub(1));
        let mut closed_tabs: Vec<PathBuf> = Vec::with_capacity(self.closed_tabs.len());
        for path in self
            .closed_tabs
            .iter()
            .map(|path| rewrite_path(path, old, new))
        {
            if !closed_tabs.contains(&path) {
                closed_tabs.push(path);
            }
        }
        self.closed_tabs = closed_tabs;
        // the find bar's cache is keyed on the open note's path: a rename moves
        // the document to a new path without touching its text, so the key has
        // to move with it or the next frame reads the rename as a note switch
        // and throws away matches that are still on screen
        self.find_note = self
            .find_note
            .as_ref()
            .map(|path| rewrite_path(path, old, new));
        rewrite_pref_list(&mut self.prefs.recent, &self.store_root, old, new);
        rewrite_pref_list(&mut self.prefs.pinned, &self.store_root, old, new);
        self.sync_open_tabs_pref();
        self.rebuild_pinned_set();
        self.prefs.save();
        self.remember_expanded();
        self.age_cache = None;
        self.note_names_stale = true;
        let scope = self.notes_root();
        self.refresh_tree(&scope, cx);
        if self.context_open && self.context_tab == ContextTab::Links {
            self.refresh_backlinks(cx);
        }
        let term = self.search.read(cx).value().trim().to_string();
        if !term.is_empty() {
            self.run_search(term, cx);
        }
        cx.notify();
    }

    pub(super) fn duplicate_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_note.as_ref() == Some(&path) && self.is_dirty(cx) {
            self.save_current(cx);
            if self.conflict {
                self.notice(cx, NoticeKind::Error, "fix the conflict before duplicating");
                return;
            }
        }
        let scope = self.notes_root();
        match notes_core::duplicate_note(&scope, &path) {
            Ok(new_path) => {
                if let Some(parent) = new_path.parent() {
                    self.expanded.insert(parent.to_path_buf());
                    self.remember_expanded();
                }
                self.refresh_tree(&scope, cx);
                self.open_note(new_path, window, cx);
                self.notice(cx, NoticeKind::Info, "note duplicated");
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
    }

    pub(super) fn copy_entry_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let relative = store_relative(&self.store_root, path);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(relative.clone()));
        self.notice(cx, NoticeKind::Info, &format!("copied {relative}"));
    }

    /// The head's two export verbs copy the live buffer, not the file: an
    /// unsaved edit is what the person is looking at. `src/export.rs` owns
    /// the HTML; this only reads the editor and writes the clipboard.
    pub(super) fn copy_open_note(&mut self, as_html: bool, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).value().to_string();
        let title = self
            .open_note
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());
        let payload = if as_html {
            crate::export::to_html(&title, &text)
        } else {
            text
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(payload));
        self.notice(
            cx,
            NoticeKind::Info,
            if as_html {
                "copied as HTML"
            } else {
                "copied as Markdown"
            },
        );
    }

    pub(super) fn new_note_here(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = self.notes_root();
        let folder = if path.is_dir() {
            path
        } else {
            path.parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| scope.clone())
        };
        let relative = folder
            .strip_prefix(&scope)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        self.create_open = true;
        // this is the plain "new note" verb: a template armed by an abandoned
        // "New from template…" must not seed a body the user did not ask for
        // (the same rule `open_create_form` and `close_create_form` keep)
        self.create_template = None;
        self.create_folder
            .update(cx, |field, cx| field.set_value(relative, window, cx));
        self.create_name
            .update(cx, |field, cx| field.focus(window, cx));
        self.row_menu = None;
        cx.notify();
    }
}
