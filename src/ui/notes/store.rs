//! The store in the window: the tree walk, the disk poll, the autosave, and
//! its conflict handling.

use crate::notes_store as notes_core;
use crate::tags::{TagScan, scan_scope as scan_tags};
use gpui::{Context, Window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::util::{collect_folder_counts, collect_note_items, count_notes, poll_wanted, same_tree};
use super::{AUTOSAVE_DELAY, NotesPage, NoticeKind, resolve_store_path};

impl NotesPage {
    /// The folder the tree, the editor and every write are scoped to.
    ///
    /// A window always has a store: `--store`, the remembered one or
    /// [`crate::paths::default_store_root`] is created at launch, so this is a
    /// path and never a capability the app lacks. The pinned repo narrows it;
    /// everything else reads the store root.
    pub(super) fn notes_root(&self) -> PathBuf {
        // the pinned scope decides — repo-scoped when launch or the up button
        // set one, whole-store otherwise
        match &self.notes_scope {
            Some(repo) => notes_core::repo_notes_root(&self.store_root, repo),
            None => self.store_root.clone(),
        }
    }

    /// Expands the tree folders down to `path`, so a note reached without the
    /// tree (a launch argument, a link) still shows where it lives.
    pub(super) fn expand_to(&mut self, path: &Path) {
        let root = self.notes_root();
        for parent in path.ancestors().skip(1) {
            if parent.starts_with(&root) {
                self.expanded.insert(parent.to_path_buf());
            }
            if parent.parent().is_none() {
                break;
            }
        }
    }

    /// Stores the tree's expanded folders in the prefs, relative to the store
    /// root so a moved store keeps them.
    pub(super) fn remember_expanded(&mut self) {
        self.prefs.expanded = self
            .expanded
            .iter()
            .filter_map(|path| path.strip_prefix(&self.store_root).ok())
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .collect();
        self.prefs.save();
    }

    pub(super) fn reload_tree(&mut self, cx: &mut Context<Self>) {
        let root = self.notes_root();
        // keyed by PathBuf: to_str() collapses non-UTF-8 roots to "" and
        // would re-walk the tree every frame
        if self.tree_loaded_for.as_ref() != Some(&root) {
            // A walk for this root is already on its way: wait for it rather
            // than reading the store a second time on the frame's own thread.
            if self
                .tree_walk_pending
                .as_ref()
                .is_some_and(|(pending_root, _)| pending_root == &root)
            {
                return;
            }
            if !self.tree_ever_loaded {
                self.sync_tree_loads += 1;
                let tree = notes_core::load_tree(&root);
                self.adopt_tree(root, tree, cx);
                return;
            }
            // A scope change after the opening frame walks off the UI thread,
            // like every other store walk; the old rows stay until it lands.
            self.refresh_tree(&root, cx);
        }
    }

    /// Installs a freshly walked tree: the rows, the flat note paths the head
    /// counts without re-walking, and the wikilink names the editor needs.
    ///
    /// The walk comes back in the store's own order (folders first, then
    /// names); the window's chosen order is applied here once, so every path
    /// that installs a tree — a create, a delete, the poll, a scope change —
    /// draws in the same order without re-reading the disk.
    pub(super) fn adopt_tree(
        &mut self,
        root: PathBuf,
        tree: Vec<Arc<notes_core::NotesTreeItem>>,
        cx: &mut Context<Self>,
    ) {
        let sorted = notes_core::sort_tree(&tree, self.note_sort());
        self.adopt_tree_sorted(root, sorted, cx);
    }

    /// [`Self::adopt_tree`] for a tree that is already sorted — the sort
    /// control's own path, which re-sorts the tree in hand rather than walking
    /// the store again.
    pub(super) fn adopt_tree_sorted(
        &mut self,
        root: PathBuf,
        tree: Vec<Arc<notes_core::NotesTreeItem>>,
        cx: &mut Context<Self>,
    ) {
        let mut folder_counts = HashMap::new();
        collect_folder_counts(&tree, &mut folder_counts);
        let note_count = count_notes(&tree);
        self.tree = Arc::new(tree);
        self.folder_counts = Arc::new(folder_counts);
        self.note_count = note_count;
        self.tree_loaded_for = Some(root);
        self.tree_ever_loaded = true;
        self.note_names_stale = true;
        self.rebuild_filtered_tree();
        // the tree moved, so the tags may have too: the scan rides the walk's
        // own occasion instead of a timer, and the poll installs a tree only
        // when `same_tree` says it changed
        self.refresh_tags(cx);
    }

    /// The window's chosen order, from the prefs' string. The prefs sanitize
    /// it on load, so an unknown spelling cannot reach this.
    pub(super) fn note_sort(&self) -> notes_core::NoteSort {
        notes_core::NoteSort::from_key(&self.prefs.sort)
    }

    /// The tree the list draws: `self.tree` with the chip row's tag filter
    /// applied, `Arc` clones all the way down.
    ///
    /// The filter is a view, not a rewrite: `self.tree` stays the store's own
    /// tree, so the cursor, the pins, quick open and the editor keep reading
    /// what is actually on disk. A note survives only when it declares the
    /// selected tag, and a folder only when one of its descendants does — a
    /// folder band with nothing under it is not a row.
    pub(super) fn rebuild_filtered_tree(&mut self) {
        let Some(tag) = self.tag_filter.clone() else {
            self.filtered_tree = self.tree.clone();
            self.rebuild_membership();
            return;
        };
        let scan = &self.tag_scan;
        fn prune(
            scan: &TagScan,
            items: &[Arc<notes_core::NotesTreeItem>],
            tag: &str,
        ) -> Vec<Arc<notes_core::NotesTreeItem>> {
            let mut kept = Vec::new();
            for item in items {
                if item.is_folder {
                    let children = prune(scan, &item.children, tag);
                    if children.is_empty() {
                        continue;
                    }
                    kept.push(Arc::new(notes_core::NotesTreeItem {
                        name: item.name.clone(),
                        full_path: item.full_path.clone(),
                        is_folder: true,
                        is_asset: false,
                        modified: item.modified,
                        children,
                    }));
                } else if item.is_asset {
                    // assets carry no tags, so a tag filter hides them the same
                    // way it hides an untagged note (and with them an asset-only
                    // folder, whose pruned children are empty)
                    continue;
                } else if scan.declares(&item.full_path, tag) {
                    kept.push(item.clone());
                }
            }
            kept
        }
        self.filtered_tree = Arc::new(prune(scan, &self.tree, &tag));
        self.rebuild_membership();
    }

    /// Rebuilds the drawn tree's note-path set — the one place the membership
    /// test reads. Called from every install and every filter change, never
    /// from the frame: `pinned_rows` and `filtered_counts` are membership
    /// tests and they run per frame.
    fn rebuild_membership(&mut self) {
        let mut items = HashMap::new();
        collect_note_items(&self.filtered_tree, &mut items);
        let mut membership = std::collections::HashSet::with_capacity(items.len());
        membership.extend(items.keys().cloned());
        self.note_items = Arc::new(items);
        self.note_membership = Arc::new(membership);
        self.note_membership_builds += 1;
    }

    /// The drawn tree, already filtered — a refcount bump per frame.
    pub(super) fn drawn_tree(&self) -> Arc<Vec<Arc<notes_core::NotesTreeItem>>> {
        self.filtered_tree.clone()
    }

    /// The chip row's selection: the same tag again clears it. A cursor on a
    /// row the new filter hides is dropped — a filtered-out row is not a
    /// cursor stop, the same rule a pin whose note is gone follows.
    pub(super) fn set_tag_filter(&mut self, tag: Option<String>, cx: &mut Context<Self>) {
        if self.tag_filter == tag {
            return;
        }
        self.tag_filter = tag;
        self.rebuild_filtered_tree();
        self.prune_tree_cursor();
        cx.notify();
    }

    /// The sort control: the prefs write through, and the tree in hand is
    /// re-sorted — both orders are total, so this is the same answer a fresh
    /// walk would give, without paying for one.
    pub(super) fn set_note_sort(&mut self, sort: notes_core::NoteSort, cx: &mut Context<Self>) {
        if self.note_sort() == sort {
            return;
        }
        self.prefs.sort = sort.key().to_string();
        self.prefs.save();
        let sorted = notes_core::sort_tree(&self.tree, sort);
        // `adopt_tree` would re-walk the tags as well; a re-sort moved no
        // file, so the scan in hand is still right
        let root = self.tree_loaded_for.clone();
        let mut folder_counts = HashMap::new();
        collect_folder_counts(&sorted, &mut folder_counts);
        let note_count = count_notes(&sorted);
        self.tree = Arc::new(sorted);
        self.folder_counts = Arc::new(folder_counts);
        self.note_count = note_count;
        self.tree_loaded_for = root;
        self.note_names_stale = true;
        self.rebuild_filtered_tree();
        cx.notify();
    }

    pub(super) fn adopt_tree_empty(&mut self, cx: &mut Context<Self>) {
        self.tree = Arc::new(Vec::new());
        self.folder_counts = Arc::new(HashMap::new());
        self.note_count = 0;
        self.tree_loaded_for = None;
        self.note_names_stale = true;
        self.rebuild_filtered_tree();
        self.refresh_tags(cx);
    }

    /// Reloads the tree after a create, a delete or a move, whatever the
    /// scope.
    ///
    /// The walk runs on the background executor, like every other whole-store
    /// walk in this app: `refresh_tree` used to pay a `load_tree` inside the
    /// caller's frame — a dialog's callback, a drop, a delete — so a large
    /// store hitched on the keystroke that confirmed the action. It shares
    /// `refresh_generation` with the disk poll, so whichever walk started last
    /// is the one installed: a slow earlier walk cannot land over a newer tree.
    ///
    /// The call still returns immediately, and the tree it installs is the
    /// tree it installed *when the walk ran*: a caller that mutates the store
    /// and then calls this sees the mutation one frame later, which is the
    /// same contract the poll and the titlebar refresh have.
    pub(super) fn refresh_tree(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.walk_tree(root.to_path_buf(), None, cx);
    }

    /// The one background tree walk: a create/delete/move's reload, and the
    /// poll's quiet reconcile, both land through here. `same_tree` is the
    /// quiet path's gate — an unchanged store installs nothing and repaints
    /// nothing — and `refresh_generation` is the shared "newest walk wins"
    /// guard, so a slow walk started earlier cannot install over a newer one.
    fn walk_tree(
        &mut self,
        root: PathBuf,
        quiet: Option<Arc<Vec<Arc<notes_core::NotesTreeItem>>>>,
        cx: &mut Context<Self>,
    ) {
        self.refresh_generation += 1;
        let generation = self.refresh_generation;
        self.tree_walk_pending = Some((root.clone(), generation));
        self.note_names_stale = true;
        let walk_root = root.clone();
        cx.spawn(async move |this, cx| {
            let tree = cx
                .background_executor()
                .spawn(async move { notes_core::load_tree(&walk_root) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                if this.tree_walk_pending.as_ref().is_some_and(
                    |(pending_root, pending_generation)| {
                        pending_root == &root && *pending_generation == generation
                    },
                ) {
                    this.tree_walk_pending = None;
                }
                if this.refresh_generation != generation {
                    return;
                }
                // the scope can have moved while the walk ran; a tree walked
                // for another root is not installed
                if this.notes_root() != root {
                    return;
                }
                // a quiet poll installs only a tree that actually moved: the
                // walked names, folders and stamps are what the rows draw, so
                // an unchanged store must not repaint
                if quiet.is_some_and(|before| same_tree(&before, &tree)) {
                    return;
                }
                this.adopt_tree(root, tree, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Rebuilds the tag scan off the render path: the chips need every note's
    /// tags, and reading a store of notes inside a frame is a visible hitch
    /// (the same reason the tree's walk is a background job). Bumped by every
    /// install, so an older scan that lands late is dropped.
    ///
    /// It rides the tree's own occasions — an install, a scope change — and
    /// never a timer: an unchanged store's poll installs nothing, so it costs
    /// no walk either.
    pub(super) fn refresh_tags(&mut self, cx: &mut Context<Self>) {
        let scope = self.notes_root();
        self.tag_generation += 1;
        let generation = self.tag_generation;
        cx.spawn(async move |this, cx| {
            let scan = cx
                .background_executor()
                .spawn(async move { scan_tags(&scope) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                // the scope can have moved while the scan ran; a scan of
                // another root must not filter this list
                if this.tag_generation != generation {
                    return;
                }
                this.tag_scan = Arc::new(scan);
                // a tag that left the store takes its selection with it, or
                // the list would stay empty with no chip to clear it
                let stale = this
                    .tag_filter
                    .as_deref()
                    .is_some_and(|tag| this.tag_scan.count_of(tag) == 0);
                if stale {
                    this.tag_filter = None;
                }
                this.rebuild_filtered_tree();
                this.prune_tree_cursor();
                cx.notify();
            });
        })
        .detach();
    }

    /// Re-reads the tree and reconciles the open note with the disk. Called by
    /// the titlebar refresh button and by window activation, so a note another
    /// app created or removed never waits for a scope change. A clean buffer
    /// follows the disk; a dirty one becomes a conflict instead of being
    /// overwritten by the next autosave.
    ///
    /// The walk itself runs on the background executor: a store of thousands
    /// of notes costs a full `read_dir` tree, and paying it inside a frame is
    /// a visible hitch on every activation. The window's own work stays here
    /// (this rev does not service cross-thread channel wakeups on foreground
    /// tasks, so a `spawn_in` that needs the window is not an option): the
    /// walked tree lands on a later frame, and the reconcile of the open note
    /// runs against the tree already in hand.
    pub(crate) fn refresh_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_from_disk_inner(window, cx, false);
    }

    /// The poll's entry: the same reconcile as activation and the refresh
    /// button, but quiet — a store that did not change must not repaint, and
    /// a note that did not change must not re-read. A file another program
    /// writes appears within one poll interval without the user leaving and
    /// coming back to the window.
    ///
    /// A dirty buffer still becomes a conflict here: the external write is
    /// real whether the user saw it, and the alternative is autosave
    /// overwriting it a second later.
    pub(super) fn poll_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // a window nobody is showing has no reader: the visibility observer
        // catches it up on the frame it comes back, so skipping here hides no
        // change that would ever be looked at
        if !poll_wanted(self.window_visible) {
            return;
        }
        // the file dialog (or any modal card) is not a moment to swap the
        // tree under the pointer
        if self.prompt.is_some()
            || self.palette_open
            // the picker's rows are the tree's folders and its selection is a
            // row index: a poll that installs a tree mid-card moves the folder
            // out from under the key the user pressed Enter on
            || self.folder_picker.is_some()
            || self.trash_open
            || self.recovery_open
            || self.shortcut_open
            || self.search_results_open
            || self.asset_preview.is_some()
        {
            return;
        }
        // a save this debounce still owes the disk must land first, or the
        // poll reads our own pending write as someone else's edit
        if self.save_pending(cx) {
            return;
        }
        self.refresh_from_disk_inner(window, cx, true);
    }

    /// Whether the autosave debounce still owes the disk a write: the buffer
    /// differs from what was last read or written, so the idle second has not
    /// run yet. Reconcile must wait for that write — reading our own pending
    /// edit back as someone else's would raise a conflict over a keystroke.
    pub(super) fn save_pending(&self, cx: &Context<Self>) -> bool {
        if self.conflict || self.open_note.is_none() {
            return false;
        }
        self.editor.read(cx).value().as_ref() != self.saved_text.as_str()
    }

    pub(super) fn refresh_from_disk_inner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        quiet: bool,
    ) {
        let root = self.notes_root();
        // the poll rides the same background walk as a create's reload; a
        // quiet one installs only a tree that actually moved
        let before = quiet.then(|| self.tree.clone());
        self.walk_tree(root, before, cx);

        let Some(path) = self.open_note.clone() else {
            if !quiet {
                self.set_note_window_title(window);
                cx.notify();
            }
            return;
        };
        let disk = notes_core::note_meta(&path);
        let clean = !self.conflict
            && !self.conflicts.contains(&path)
            && self.editor.read(cx).value().as_ref() == self.saved_text.as_str();
        // what a quiet poll is allowed to repaint for
        let mut reloaded = false;
        let mut became_conflict = false;
        match (disk, self.saved_meta) {
            (None, _) => {
                if !self.conflict {
                    self.conflict = true;
                    became_conflict = true;
                    self.conflicts.insert(path.clone());
                    self.notice(
                        cx,
                        NoticeKind::Error,
                        &format!("{} was deleted on disk", path.display()),
                    );
                }
            }
            (Some(meta), saved) if Some(meta) != saved => {
                if clean {
                    // the stat above said the file moved; the reload reads the
                    // text and its own metadata in one pair (stat first), so
                    // the new baseline describes the bytes it installed rather
                    // than whatever the file looked like a syscall earlier
                    match notes_core::read_with_meta(&path) {
                        Ok((text, fresh)) => {
                            self.saved_text = text.clone();
                            self.saved_meta = Some(fresh);
                            self.dirty.remove(&path);
                            self.conflicts.remove(&path);
                            self.conflict = false;
                            self.editor
                                .update(cx, |state, cx| state.set_value(text, window, cx));
                            self.cancel_link_completion(cx);
                            self.cancel_slash_menu(cx);
                            reloaded = true;
                            self.notice(cx, NoticeKind::Info, "note reloaded from disk");
                        }
                        Err(err) => self.notice(
                            cx,
                            NoticeKind::Error,
                            &format!("cannot reload {}: {err}", path.display()),
                        ),
                    }
                } else if !self.conflict {
                    self.conflict = true;
                    became_conflict = true;
                    self.conflicts.insert(path.clone());
                    self.notice(
                        cx,
                        NoticeKind::Error,
                        &format!(
                            "{} changed on disk; the unsaved buffer was kept",
                            path.display()
                        ),
                    );
                }
            }
            _ => {}
        }
        self.sync_active_tab();
        // a quiet poll repaints only on a real change: the tree moved, the
        // open note reloaded, or a conflict started
        if !quiet || reloaded || became_conflict {
            self.set_note_window_title(window);
            cx.notify();
        }
    }

    pub(super) fn schedule_store_path(&mut self, cx: &mut Context<Self>) {
        if self.store_pinned {
            return;
        }
        self.store_path_generation += 1;
        let generation = self.store_path_generation;
        let requested = resolve_store_path(self.store_path_input.read(cx).value().trim());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                if this.store_path_generation == generation {
                    this.store_path_pending = Some(requested);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn apply_store_path(
        &mut self,
        requested: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if requested == self.store_root {
            return;
        }
        if let Err(err) = std::fs::create_dir_all(&requested) {
            let current = self.store_root.display().to_string();
            self.store_path_input
                .update(cx, |field, cx| field.set_value(current, window, cx));
            self.notice(
                cx,
                NoticeKind::Error,
                &format!("cannot use that store: {err}"),
            );
            return;
        }
        self.flush_saves(cx);
        self.cancel_ai_rewrite(cx);
        self.store_root = requested.clone();
        self.notes_scope = None;
        self.prefs.notes_scope = None;
        self.prefs.store_path = Some(requested.display().to_string());
        self.prefs.open_note = None;
        self.prefs.open_tabs = Vec::new();
        self.prefs
            .recent
            .retain(|relative| requested.join(relative).is_file());
        self.prefs
            .pinned
            .retain(|relative| requested.join(relative).is_file());
        self.rebuild_pinned_set();
        // the remembered folders belong to the store being left behind: saved
        // after the clear below, they would rejoin onto the new root
        self.prefs.expanded.clear();
        self.prefs.save();
        self.open_tabs.clear();
        self.active_tab = 0;
        self.tab_menu = None;
        self.history.clear();
        self.closed_tabs.clear();
        self.history_index = 0;
        self.open_note = None;
        self.saved_text.clear();
        self.saved_meta = None;
        self.conflict = false;
        self.dirty.clear();
        self.conflicts.clear();
        self.tree_cursor = None;
        self.expanded.clear();
        self.adopt_tree_empty(cx);
        self.clear_search(window, cx);
        self.search_all_notes = true;
        self.search_results_open = false;
        self.palette_open = false;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.asset_preview = None;
        self.trash_empty_armed = false;
        self.close_shortcuts(window, cx);
        self.context_open = false;
        self.find_open = false;
        self.editor
            .update(cx, |editor, cx| editor.set_value("", window, cx));
        let display = requested.display().to_string();
        self.store_path_input
            .update(cx, |field, cx| field.set_value(display, window, cx));
        self.refresh_tree(&requested, cx);
        self.set_note_window_title(window);
        self.notice(cx, NoticeKind::Info, "notes store changed");
        cx.notify();
    }

    /// Writes the open note now. The autosave debounce calls this a second
    /// after the last edit; Ctrl+S (kept for muscle memory) calls it at once.
    /// An already-saved buffer is not rewritten, and a buffer whose file
    /// changed on disk is parked for Reload / Overwrite instead (audit A1).
    pub(super) fn save_current(&mut self, cx: &mut Context<Self>) {
        if self.conflict {
            return;
        }
        if !self.is_dirty(cx) {
            return;
        }
        let Some(path) = self.open_note.clone() else {
            return;
        };
        let text = self.editor.read(cx).value().to_string();
        match Self::write_checked(&path, &text, self.saved_meta) {
            Ok(true) => {
                self.adopt_saved(&path, text);
                tracing::info!("saved {}", path.display());
            }
            Ok(false) => {
                self.park_conflict(path.clone(), text);
                self.notice(
                    cx,
                    NoticeKind::Error,
                    &format!(
                        "{} changed on disk; choose Reload or Overwrite",
                        path.display()
                    ),
                );
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("note save failed: {err}")),
        }
        self.sync_active_tab();
        cx.notify();
    }

    /// Re-arms the autosave: the editor's Change event bumps the epoch, and
    /// only the task from the last edit still holding it writes the note —
    /// a burst of typing saves once, a second after it stops. `set_value`
    /// emits Change too, but an untouched buffer has nothing to write.
    pub(super) fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        // an unresolved conflict pauses autosave until the user picks a side
        if self.conflict || !self.is_dirty(cx) {
            return;
        }
        self.save_epoch += 1;
        let epoch = self.save_epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.save_epoch == epoch {
                    this.save_current(cx);
                }
            });
        })
        .detach();
    }

    /// Writes every unsaved buffer now: the open note's, then any parked by
    /// an earlier failed save. A conflicted buffer goes to a recovery copy,
    /// never over the note it no longer matches. The close button and app
    /// quit call this, so the debounce never eats an edit.
    pub(super) fn flush_saves(&mut self, cx: &mut Context<Self>) {
        let open = self.open_note.clone();
        if let Some(path) = open.clone() {
            let text = self.editor.read(cx).value().to_string();
            if self.conflict || self.conflicts.contains(&path) {
                if Self::park_recovery(&path, &text).is_ok() {
                    self.dirty.remove(&path);
                    self.conflicts.remove(&path);
                    self.conflict = false;
                }
            } else if text != self.saved_text {
                // the quit flush is a write like any other: an external edit
                // that landed since the last autosave must not be clobbered
                match Self::write_checked(&path, &text, self.saved_meta) {
                    Ok(true) => {
                        tracing::info!("saved {}", path.display());
                        self.saved_text = text;
                        self.saved_meta = notes_core::note_meta(&path);
                        self.dirty.remove(&path);
                        self.conflicts.remove(&path);
                    }
                    Ok(false) => {
                        if Self::park_recovery(&path, &text).is_ok() {
                            self.conflict = true;
                            self.conflicts.insert(path);
                        }
                    }
                    Err(err) => {
                        tracing::warn!("could not save {} on exit: {err}", path.display());
                        // a failed exit write must not lose the text either:
                        // keep a recovery copy, and keep the buffer in `dirty`
                        // if even that fails
                        if Self::park_recovery(&path, &text).is_ok() {
                            self.dirty.remove(&path);
                            self.conflicts.remove(&path);
                        }
                    }
                }
            } else {
                self.dirty.remove(&path);
                self.conflicts.remove(&path);
            }
        }
        let parked: Vec<(PathBuf, String)> = self
            .dirty
            .iter()
            .map(|(path, text)| (path.clone(), text.clone()))
            .collect();
        for (path, text) in parked {
            if open.as_ref() == Some(&path) {
                // the open note (and its conflict copy) was handled above
                continue;
            }
            if self.conflicts.contains(&path) {
                if Self::park_recovery(&path, &text).is_ok() {
                    self.dirty.remove(&path);
                    self.conflicts.remove(&path);
                }
            } else {
                match notes_core::write_note(&path, &text) {
                    Ok(()) => {
                        self.dirty.remove(&path);
                        self.conflicts.remove(&path);
                    }
                    Err(err) => {
                        tracing::warn!("could not save {} on exit: {err}", path.display());
                        if Self::park_recovery(&path, &text).is_ok() {
                            self.dirty.remove(&path);
                            self.conflicts.remove(&path);
                        }
                    }
                }
            }
        }
        self.sync_active_tab();
    }
}
