//! The headless probe surface: read-only accessors over the page's state,
//! filled by `NotesPage::new` and read by tests/.

use crate::notes_store as notes_core;
use gpui::Focusable;
use gpui::{App, Context, Entity, Window};
use gpui_kit::component::input::InputState;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use warpui_kit_markdown::LiveEditorState;
use warpui_kit_platform::ai_action::Availability;

use super::NotesPage;
use super::dialogs::PromptKind;
use super::tree::ListScope;
use super::util::collect_note_paths;

pub(super) fn find_tree_item(
    items: &[Arc<notes_core::NotesTreeItem>],
    path: &Path,
) -> Option<Arc<notes_core::NotesTreeItem>> {
    for item in items {
        if item.full_path == path {
            return Some(item.clone());
        }
        if item.is_folder
            && let Some(found) = find_tree_item(&item.children, path)
        {
            return Some(found);
        }
    }
    None
}

impl NotesPage {
    /// The editor's current buffer — for headless probes.
    #[doc(hidden)]
    pub fn editor_value(&self, cx: &gpui::App) -> String {
        self.editor.read(cx).value().to_string()
    }

    /// The editor's selection — for headless probes (find).
    #[doc(hidden)]
    pub fn editor_selected_range(&self, cx: &gpui::App) -> std::ops::Range<usize> {
        self.editor.read(cx).selected_range()
    }

    /// The dirty state of the open note — for headless probes.
    #[doc(hidden)]
    pub fn is_dirty(&self, cx: &gpui::App) -> bool {
        self.open_note.is_some()
            && self.editor.read(cx).value().as_ref() != self.saved_text.as_str()
    }

    /// The toast's text — for headless probes (the row verbs word it).
    #[doc(hidden)]
    pub fn notice_text_for_probe(&self) -> Option<String> {
        self.notice.as_ref().map(|notice| notice.text.clone())
    }

    /// Sets the cached Agent availability outright for a headless probe.
    #[doc(hidden)]
    pub fn set_ai_availability_for_probe(&mut self, availability: Availability) {
        self.ai_set_availability_for_probe(availability);
    }

    /// Re-runs the passive install check off the UI thread.
    #[doc(hidden)]
    pub fn refresh_ai_availability_for_probe(&mut self, cx: &mut Context<Self>) {
        self.ai_refresh_availability_for_probe(cx);
    }

    /// Whether an explicit rewrite is currently in flight.
    #[doc(hidden)]
    pub fn ai_rewrite_in_flight_for_probe(&self) -> bool {
        self.ai_in_flight_for_probe()
    }

    /// The read-only fallback's `(reason, text)` when one is showing.
    #[doc(hidden)]
    pub fn ai_rewrite_fallback_for_probe(&self) -> Option<(String, String)> {
        self.ai_fallback_for_probe()
    }

    /// Whether the just-applied rewrite is still waiting for an immediate
    /// undo (a contentless `undone` usage line).
    #[doc(hidden)]
    pub fn has_ai_undo_watch_for_probe(&self) -> bool {
        self.ai_undo_watch_for_probe()
    }

    /// The command palette's current rows: `(label, enabled, reason)`.
    #[doc(hidden)]
    pub fn command_palette_states_for_probe(
        &self,
        cx: &gpui::App,
    ) -> Vec<(String, bool, Option<&'static str>)> {
        self.command_states_for_probe(cx)
    }

    /// Starts a pending rewrite without the Agent runner (race/cancel probes).
    #[doc(hidden)]
    pub fn start_ai_rewrite_for_probe(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.ai_start_rewrite_for_probe(window, cx)
    }

    /// Completes the probe-started rewrite with `text`.
    #[doc(hidden)]
    pub fn complete_ai_rewrite_for_probe(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai_complete_rewrite_for_probe(text, window, cx);
    }

    /// The pinned notes, in pin order — for the probe that proves a full pin
    /// list refuses the new pin instead of evicting the oldest one.
    #[doc(hidden)]
    pub fn pinned_for_probe(&self) -> Vec<String> {
        self.prefs.pinned.clone()
    }

    /// Sets the pin list outright — the probe's way to reach the cap without
    /// pressing 200 times.
    #[doc(hidden)]
    pub fn set_pinned_for_probe(&mut self, pinned: Vec<String>) {
        self.prefs.pinned = pinned;
        self.rebuild_pinned_set();
    }

    /// The search field — for headless probes (typing a term).
    #[doc(hidden)]
    pub fn search_handle(&self) -> &Entity<InputState> {
        &self.search
    }

    /// The search field's focus handle — for probes that prove which chord
    /// really reached the field (the input widget keeps its own handle
    /// private, and `Entity::focus_handle` needs an `&App` the render path
    /// does not have).
    #[doc(hidden)]
    pub fn search_focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    /// Kicks the page's real (debounced) search — for the probe that proves a
    /// keystroke inside the 180 ms window cancels the walk it superseded.
    #[doc(hidden)]
    pub fn run_debounced_search_for_probe(&mut self, term: String, cx: &mut Context<Self>) {
        self.run_search(term, cx);
    }

    /// How many searches reached the background walk — for the debounce
    /// probe, which proves a superseded keystroke never walks the store.
    #[doc(hidden)]
    pub fn search_walks_for_probe(&self) -> usize {
        self.search_walks
    }

    /// Runs the page's search synchronously — for headless probes, which
    /// cannot wait out the field's 180 ms debounce on a real timer.
    #[doc(hidden)]
    pub fn run_search_for_probe(&mut self, term: String, cx: &mut Context<Self>) {
        let root = if self.search_covers_all_notes() {
            self.store_root.clone()
        } else {
            self.notes_root()
        };
        let report = Some(notes_core::search_report(&root, &term));
        self.search_hits = report
            .as_ref()
            .map(|report| report.hits.clone())
            .unwrap_or_default();
        self.search_capped = report.is_some_and(|report| report.capped);
        cx.notify();
    }

    /// Opens the full results view — for headless probes, which reach the
    /// card through the Ctrl+Shift+F handler but have no field to type in.
    #[doc(hidden)]
    pub fn open_search_results_for_probe(&mut self, cx: &mut Context<Self>) {
        self.search_results_open = true;
        self.search_selected = 0;
        self.palette_open = false;
        self.trash_open = false;
        self.trash_empty_armed = false;
        cx.notify();
    }

    /// Marks the store search as in flight (or landed) without running it —
    /// for headless probes that assert what the window says while a job runs.
    /// The real walk waits on a 180 ms timer before it starts and lands in
    /// one parked step, so a probe has no frame in which to observe it; the
    /// flag is the same one `run_search` sets, which is all the activity line
    /// reads.
    #[doc(hidden)]
    pub fn set_search_running_for_probe(&mut self, running: bool, cx: &mut Context<Self>) {
        self.search_running = running;
        cx.notify();
    }

    /// How many results the last search produced — for headless probes.
    #[doc(hidden)]
    pub fn search_hit_count(&self, _cx: &gpui::App) -> usize {
        self.search_hits.len()
    }

    /// The status bar's counts and the revision they were computed from — for
    /// headless probes (the cache must not recompute per frame).
    #[doc(hidden)]
    pub fn text_stats(&self) -> (usize, usize, usize, Option<u64>) {
        (
            self.text_stats.words,
            self.text_stats.chars,
            self.text_stats.lines,
            self.stats_revision,
        )
    }

    /// The editor entity — for headless probes (caret, layout hit-testing).
    #[doc(hidden)]
    pub fn editor_handle(&self) -> &Entity<LiveEditorState> {
        &self.editor
    }

    /// The prompt's field — for headless probes (rename/move/new-folder).
    #[doc(hidden)]
    pub fn prompt_input_handle(&self) -> &Entity<InputState> {
        &self.prompt_input
    }

    /// The path the editor is showing — for headless probes.
    #[doc(hidden)]
    pub fn open_note_path(&self) -> Option<PathBuf> {
        self.open_note.clone()
    }

    /// The buffers parked in this window (the `dirty` map's paths) — for the
    /// Trash probe, which proves a conflicted buffer was handed to a recovery
    /// copy before its note left the store.
    #[doc(hidden)]
    pub fn parked_buffers_for_probe(&self) -> Vec<PathBuf> {
        self.dirty.keys().cloned().collect()
    }

    /// The paths this window has recorded as conflicted — for the same probe.
    #[doc(hidden)]
    pub fn conflicts_for_probe(&self) -> Vec<PathBuf> {
        self.conflicts.iter().cloned().collect()
    }

    /// The tree's focus handle — for headless keyboard probes.
    #[doc(hidden)]
    pub fn tree_focus_handle(&self) -> gpui::FocusHandle {
        self.tree_focus.clone()
    }

    /// The page root's focus handle — for the sheet's focus-return probe.
    #[doc(hidden)]
    pub fn page_focus_handle(&self) -> gpui::FocusHandle {
        self.page_focus.clone()
    }

    /// The sheet card's focus handle — for the focus-guard probe.
    #[doc(hidden)]
    pub fn shortcut_focus_handle(&self) -> gpui::FocusHandle {
        self.shortcut_focus.clone()
    }

    /// Whether the tree currently owns the keyboard, for the focus-emphasis
    /// probe.
    #[doc(hidden)]
    pub fn tree_focused_for_probe(&self) -> bool {
        self.tree_focused
    }

    /// The selected tree row — for headless keyboard probes.
    #[doc(hidden)]
    pub fn tree_cursor_for_probe(&self) -> Option<PathBuf> {
        self.tree_cursor.clone()
    }

    /// The tree's scroll offset — for the keyboard probe that checks a
    /// stepped row is brought into view.
    #[doc(hidden)]
    pub fn tree_scroll_offset_for_probe(&self) -> gpui::Point<gpui::Pixels> {
        self.tree_scroll.0.borrow().base_handle.offset()
    }

    /// The list head's live counts — for headless head probes.
    #[doc(hidden)]
    pub fn list_summary_for_probe(&self) -> String {
        self.summary_text()
    }

    /// The tree's order — for the sort probe.
    #[doc(hidden)]
    pub fn note_sort_for_probe(&self) -> &'static str {
        self.note_sort().key()
    }

    /// The chip row's selection — for the tag probes.
    #[doc(hidden)]
    pub fn tag_filter_for_probe(&self) -> Option<String> {
        self.tag_filter.clone()
    }

    /// The tags the installed scan found — for the tag probes, which cannot
    /// wait out the background walk on a real timer.
    #[doc(hidden)]
    pub fn tag_counts_for_probe(&self) -> Vec<(String, usize)> {
        self.tag_scan.counts.clone()
    }

    /// Whether the installed scan was cut short — for the cap probe.
    #[doc(hidden)]
    pub fn tag_scan_capped_for_probe(&self) -> bool {
        self.tag_scan.capped
    }

    /// The note rows the drawn tree holds, in draw order — for the sort and
    /// filter probes, which read names rather than pixels.
    #[doc(hidden)]
    pub fn drawn_note_rows_for_probe(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        collect_note_paths(&self.drawn_tree(), &mut paths);
        paths
    }

    /// The rows the drawn tree holds, folders included, in draw order.
    #[doc(hidden)]
    pub fn drawn_rows_for_probe(&self) -> Vec<(PathBuf, bool)> {
        let mut rows = Vec::new();
        let tree = self.drawn_tree();
        self.visible_tree_rows(&tree, 0, &mut rows);
        rows.into_iter()
            .map(|(item, _)| (item.full_path.clone(), item.is_folder))
            .collect()
    }

    /// The visible rows with their kind ("folder", "note" or "asset"), in
    /// draw order — for the asset probes that check ordering and exclusion.
    #[doc(hidden)]
    pub fn drawn_row_kinds_for_probe(&self) -> Vec<(PathBuf, &'static str)> {
        let mut rows = Vec::new();
        let tree = self.drawn_tree();
        self.visible_tree_rows(&tree, 0, &mut rows);
        rows.into_iter()
            .map(|(item, _)| {
                let kind = if item.is_folder {
                    "folder"
                } else if item.is_asset {
                    "asset"
                } else {
                    "note"
                };
                (item.full_path.clone(), kind)
            })
            .collect()
    }

    /// The asset path the preview card is showing, if any.
    #[doc(hidden)]
    pub fn asset_preview_path_for_probe(&self) -> Option<PathBuf> {
        self.asset_preview
            .as_ref()
            .map(|preview| preview.path.clone())
    }

    /// The pinned rows the drawn list actually shows, in pin order — a pin
    /// whose note is not in `note_membership` (an asset, a deleted note, a
    /// hidden filter) has no row.
    #[doc(hidden)]
    pub fn pinned_rows_for_probe(&self) -> Vec<PathBuf> {
        self.pinned_rows()
    }

    /// The preview card's in-card error message, when the file could not be
    /// read or decoded.
    #[doc(hidden)]
    pub fn asset_preview_error_for_probe(&self) -> Option<String> {
        self.asset_preview
            .as_ref()
            .and_then(|preview| preview.error.clone())
    }

    /// The chip row's focus handle: the probe asks the window whether the
    /// keys really went there, which is the same question the row's own
    /// emphasis asks at draw time.
    #[doc(hidden)]
    pub fn tag_focus_handle(&self) -> gpui::FocusHandle {
        self.tag_focus.clone()
    }

    /// Which chip the arrows are on, `None` for "All tags" — for the same
    /// probe, which proves the cursor and the filter are separate state.
    #[doc(hidden)]
    pub fn tag_cursor_for_probe(&self) -> Option<String> {
        self.tag_cursor.clone()
    }

    /// Picks a chip the way its click does — for probes with no pointer
    /// reach into the row (and for the persists-to-prefs assertion).
    #[doc(hidden)]
    pub fn set_tag_filter_for_probe(&mut self, tag: Option<String>, cx: &mut Context<Self>) {
        self.set_tag_filter(tag, cx);
    }

    /// Which list scope is showing: "all" or "pinned".
    #[doc(hidden)]
    pub fn list_scope_for_probe(&self) -> &'static str {
        match self.list_scope {
            ListScope::All => "all",
            ListScope::Pinned => "pinned",
        }
    }

    /// The pinned list's focus handle — for the pinned keyboard probe.
    #[doc(hidden)]
    pub fn pinned_focus_handle(&self) -> gpui::FocusHandle {
        self.pinned_focus.clone()
    }

    /// Whether the drawn list owns the keys — the tree in the All scope, the
    /// pinned list in the Pinned one.
    #[doc(hidden)]
    pub fn list_focused_for_probe(&self) -> bool {
        self.list_focused()
    }

    /// Runs the activation/titlebar refresh — for the counts probe, which
    /// needs to see the synchronous half of it before the executor drains.
    #[doc(hidden)]
    pub fn refresh_from_disk_for_probe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_from_disk(window, cx);
    }

    /// The identity of the installed tree — the poll probe compares it
    /// across a poll that found nothing, so a no-op walk must not re-install.
    #[doc(hidden)]
    pub fn tree_identity_for_probe(&self) -> usize {
        Arc::as_ptr(&self.tree) as usize
    }

    /// Every note path the installed tree holds, folders excluded — the
    /// counts probe reads them to prove a refresh did not walk the store
    /// inside its own frame. Sorted, so it is a stable comparison and a stable
    /// answer for the callers that only need "is this note in the tree".
    #[doc(hidden)]
    pub fn note_paths_for_probe(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self.note_membership.iter().cloned().collect();
        paths.sort();
        paths
    }

    /// The drawn tree's note-path set, as the per-frame membership tests read
    /// it — for the probe that proves those tests do not rebuild it.
    #[doc(hidden)]
    pub fn note_membership_for_probe(&self) -> std::collections::HashSet<PathBuf> {
        self.note_membership.as_ref().clone()
    }

    /// How many times the drawn tree's membership set has been built. The
    /// probe reads it around a repaint: a frame that re-walks the tree to test
    /// membership moves this, a frame that reads the cache does not.
    #[doc(hidden)]
    pub fn note_membership_builds_for_probe(&self) -> usize {
        self.note_membership_builds
    }

    /// What the drawn tree holds, counted by walking it: the probe's own
    /// second opinion, so a cache that is merely *used* is also *right*.
    #[doc(hidden)]
    pub fn drawn_note_count_by_walk_for_probe(&self) -> usize {
        let mut paths = Vec::new();
        collect_note_paths(&self.drawn_tree(), &mut paths);
        paths.len()
    }

    /// How many note-path walks this thread has run. The probe subtracts two
    /// readings around a repaint: the head's counts and the pinned rows must
    /// not flatten the tree for a membership test.
    #[doc(hidden)]
    pub fn note_path_walks_for_probe(&self) -> usize {
        super::util::note_path_walks()
    }

    /// How many tree reads happened synchronously on the UI thread.
    #[doc(hidden)]
    pub fn sync_tree_loads_for_probe(&self) -> usize {
        self.sync_tree_loads
    }

    /// The pinned list's scroll offset — for the scroll-into-view probe.
    #[doc(hidden)]
    pub fn pinned_scroll_offset_for_probe(&self) -> gpui::Point<gpui::Pixels> {
        self.pinned_scroll.offset()
    }

    /// The find bar's match count — for the stale-count probe.
    #[doc(hidden)]
    pub fn find_hit_count_for_probe(&self) -> usize {
        self.find_hits.len()
    }

    /// The find bar's field — for the probe that types a term into it.
    #[doc(hidden)]
    pub fn find_input_handle(&self) -> Entity<InputState> {
        self.find.clone()
    }

    /// Renames `target` to `name` through the same prompt the row menu opens,
    /// without the menu: a probe needs the rename to land while another
    /// surface (the find bar) still holds the keyboard, and a pointer press
    /// would hand it back first.
    #[doc(hidden)]
    pub fn rename_through_prompt_for_probe(
        &mut self,
        target: PathBuf,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_prompt(PromptKind::Rename, target, window, cx);
        self.prompt_input.update(cx, |field, cx| {
            field.set_value(name.to_string(), window, cx)
        });
        self.confirm_prompt(window, cx);
    }

    /// How many notes a folder in the tree holds — for headless band probes.
    #[doc(hidden)]
    pub fn band_count_for_probe(&self, folder: &str) -> Option<usize> {
        fn find<'a>(
            items: &'a [Arc<notes_core::NotesTreeItem>],
            folder: &str,
        ) -> Option<&'a notes_core::NotesTreeItem> {
            for item in items {
                if item.is_folder && item.name == folder {
                    return Some(item);
                }
                if let Some(found) = find(&item.children, folder) {
                    return Some(found);
                }
            }
            None
        }
        // the count follows the filter: a band in a filtered list prints the
        // number of notes that actually draw under it
        let tree = self.drawn_tree();
        find(&tree, folder).and_then(|item| {
            if self.tag_filter.is_some() {
                let mut paths = Vec::new();
                collect_note_paths(&item.children, &mut paths);
                Some(paths.len())
            } else {
                self.folder_counts.get(&item.full_path).copied()
            }
        })
    }

    /// The search popup's selected row — for headless arrow-key probes.
    #[doc(hidden)]
    pub fn search_selected_for_probe(&self) -> usize {
        self.search_selected
    }

    /// The full results list's scroll offset — for the arrow-key probe.
    #[doc(hidden)]
    pub fn search_scroll_offset_for_probe(&self) -> gpui::Point<gpui::Pixels> {
        self.search_scroll.offset()
    }

    /// The quick-open filter field — for headless palette probes.
    #[doc(hidden)]
    pub fn palette_input_handle(&self) -> &Entity<InputState> {
        &self.palette_input
    }

    /// Every row the card would list for the current query, unclipped — for
    /// the probe that proves a match past the twelfth is reachable.
    #[doc(hidden)]
    /// The name the open recovery preview is showing — for the probe that
    /// proves the header names the note, not the parked file.
    #[doc(hidden)]
    pub fn recovery_preview_name_for_probe(&self) -> Option<String> {
        self.recovery_preview.as_ref().map(|(name, _)| name.clone())
    }

    pub fn palette_rows_for_probe(&self, cx: &App) -> Vec<PathBuf> {
        self.palette_rows(cx)
            .into_iter()
            .map(|item| item.path)
            .collect()
    }

    /// The selected row's index, and how many rows the card holds — for the
    /// probe that walks the selection past the first screenful.
    #[doc(hidden)]
    pub fn palette_selected_for_probe(&self) -> usize {
        self.palette_selected
    }

    /// The typed list's scroll offset — for the probe that checks a stepped
    /// row is actually brought into view, not just selected.
    #[doc(hidden)]
    pub fn palette_scroll_offset_for_probe(&self) -> gpui::Point<gpui::Pixels> {
        self.palette_scroll.0.borrow().base_handle.offset()
    }

    /// The folder picker's filter field — for the probe that types a filter.
    #[doc(hidden)]
    pub fn folder_picker_input_handle(&self) -> &Entity<InputState> {
        &self.folder_picker_input
    }

    /// Every folder row the picker would list for the current filter,
    /// unclipped — for the probe that checks the list is the real tree.
    #[doc(hidden)]
    pub fn folder_picker_rows_for_probe(&self, cx: &App) -> Vec<PathBuf> {
        self.folder_picker_matches(cx)
    }

    /// The picker's selected row index — for the probe that walks the list.
    #[doc(hidden)]
    pub fn folder_picker_selected_for_probe(&self) -> usize {
        self.folder_picker_selected
    }

    /// The picker list's scroll offset — for the probe that checks a stepped
    /// row is actually brought into view, not just selected.
    #[doc(hidden)]
    pub fn folder_picker_scroll_offset_for_probe(&self) -> gpui::Point<gpui::Pixels> {
        self.folder_picker_scroll.0.borrow().base_handle.offset()
    }

    /// The settled repo scope — for headless scope-drop probes.
    #[doc(hidden)]
    pub fn notes_scope_for_probe(&self) -> Option<String> {
        self.notes_scope.clone()
    }

    /// The open tab paths — for headless tab/history probes.
    #[doc(hidden)]
    pub fn tab_paths_for_probe(&self) -> Vec<PathBuf> {
        self.open_tabs.iter().map(|tab| tab.path.clone()).collect()
    }

    #[doc(hidden)]
    pub fn active_tab_for_probe(&self) -> usize {
        self.active_tab
    }

    /// The closed-tab stack, newest first — for the reopen probe.
    #[doc(hidden)]
    pub fn closed_tabs_for_probe(&self) -> Vec<PathBuf> {
        self.closed_tabs.clone()
    }

    /// Which open tabs are previews — for headless tab probes.
    #[doc(hidden)]
    pub fn preview_tabs_for_probe(&self) -> Vec<bool> {
        self.open_tabs.iter().map(|tab| tab.preview).collect()
    }

    /// The store root the page is currently using.
    #[doc(hidden)]
    pub fn store_root_for_probe(&self) -> PathBuf {
        self.store_root.clone()
    }

    /// Switches the store through the settings path, for store-switch probes.
    #[doc(hidden)]
    pub fn apply_store_path_for_probe(
        &mut self,
        path: PathBuf,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.apply_store_path(path, window, cx);
    }

    /// The editable store field.
    #[doc(hidden)]
    pub fn store_path_input_handle(&self) -> &Entity<InputState> {
        &self.store_path_input
    }

    /// The create form's name field, so a probe types into it by handle
    /// instead of hunting the frame.
    #[doc(hidden)]
    pub fn create_name_input_handle(&self) -> &Entity<InputState> {
        &self.create_name
    }

    /// The create form's folder field: the prefill Ctrl+N leaves is read here.
    #[doc(hidden)]
    pub fn create_folder_input_handle(&self) -> &Entity<InputState> {
        &self.create_folder
    }
}
