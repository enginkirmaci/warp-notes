//! The Notes window: the shell's rail, note tree list and one live editor in
//! the detail pane. Per-repo markdown notes — Markdown renders in place while
//! typing: source syntax stays hidden until the caret touches it, task
//! checkboxes toggle on click, Enter continues lists, links open, and the
//! format bar drives the pure markdown editing ops. Dirty in-memory buffers
//! survive navigation, and search is capped.

use crate::notes_store as notes_core;
use crate::tags::TagScan;
use crate::theme;
use crate::ui::settings::SettingsSection;
use crate::ui_prefs::UiPrefs;
use gpui::prelude::*;
use gpui::{
    Bounds, Context, Entity, MouseButton, Pixels, ScrollHandle, ScrollStrategy,
    UniformListScrollHandle, Window, div,
};
use gpui_kit::component::input::{InputEvent, InputState};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use warpui_kit_core::{about, motion, pane_nav};
use warpui_kit_markdown::{LiveEditorEvent, LiveEditorState};

mod ai;
mod asset_preview;
mod commands;
mod dialogs;
mod editor;
mod image_menu;
mod link_completion;
mod notices;
mod palette;
mod probe;
mod recovery;
mod slash_menu;
mod store;
mod tabs;
mod templates;
mod titlebar;
mod trash;
mod tree;
mod util;

use commands::CommandPaletteMode;
use dialogs::{EDITOR_SHORTCUTS, PromptState, RowMenu, TREE_SHORTCUTS, TabMenu, WRITING_SHORTCUTS};
use editor::{Backlink, ContextTab, FormatStateCache, Heading, InsertMenu, TextStats};
use image_menu::ImageMenu;
use link_completion::{
    LinkCompletionAccept, LinkCompletionDismiss, LinkCompletionDown, LinkCompletionUp,
};
use palette::{FOLDER_PICKER_ROW_PAD, FolderPicker, PALETTE_ROW_PAD, PaletteItem};
use slash_menu::{SlashMenuAccept, SlashMenuDismiss, SlashMenuDown, SlashMenuUp};
use templates::{CreateMenu, TemplateMenu};
use titlebar::{Notice, OpenTab, collect_note_names};
use tree::ListScope;

pub use tree::{MAX_PINS, TREE_ROW_HEIGHT};

// Ctrl+F: open the editor's find bar (bound in main.rs).
gpui::actions!(warp_notes, [OpenFind]);

/// The splitter between the list and the detail.
const SPLITTER_WIDTH: f32 = 4.;

/// How long the editor stays idle before a note saves itself. Long enough
/// that a burst of typing writes once, short enough that a crash or a yanked
/// power cord loses at most the last second.
const AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_secs(1);

/// How often the store is re-walked for edits made outside this window. A
/// poll, not a filesystem watch: the app has no watcher crate, and a notes
/// store changes on human time. Two seconds is under the time it takes to
/// alt-tab to an editor, save and look back. The poll is cheap because the
/// walk is the only I/O and an unchanged tree installs nothing (see
/// `same_tree`), so it neither repaints nor fights the autosave (it stands
/// down while a save is pending).
const DISK_POLL: std::time::Duration = std::time::Duration::from_secs(2);

/// The rail's sections.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Section {
    Notes,
    About,
    Settings,
}

/// The launch configuration the CLI parsed: the store root (Warp Station
/// passes the resolved `notes_store_path`; standalone defaults to ~/notes),
/// an optional pinned repo scope (that repo's folder under `projects/`), an
/// optional note to open right away, and whether the launch asked for the
/// whole store outright (`--root`).
#[derive(Clone, Debug, Default)]
pub struct Launch {
    pub store_root: Option<PathBuf>,
    pub repo_scope: Option<String>,
    pub open_note: Option<PathBuf>,
    /// Open the whole store, overriding both a `--repo` pin and the scope the
    /// last window remembered. Warp Station's titlebar sends this.
    pub whole_store: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoticeKind {
    Info,
    Error,
}

/// An info toast leaves on its own; an error stays longer and carries a close.
fn notice_ttl(kind: NoticeKind) -> std::time::Duration {
    std::time::Duration::from_secs(match kind {
        NoticeKind::Info => 4,
        NoticeKind::Error => 8,
    })
}

/// The folder-picker row's height, `scaled` with the app's text size so the
/// list's uniform-row maths and the drawn row cannot disagree.
pub fn folder_picker_row_height() -> f32 {
    theme::scaled(warpui_kit_core::fonts::font_body() * 1.6 + FOLDER_PICKER_ROW_PAD)
}

/// The quick-open row's height: both text lines at their natural leading plus
/// the slack above. `scaled` so it follows the app's text-size setting.
pub fn palette_row_height() -> f32 {
    theme::scaled(
        warpui_kit_core::fonts::font_body() * 1.6
            + warpui_kit_core::fonts::font_meta() * 1.6
            + PALETTE_ROW_PAD,
    )
}

/// The shared card's content: the three groups the window's handlers answer
/// to.
/// The rows live here once, next to the constants the reports and the probe
/// check. A field-local key map (find, quick open, prompt) keeps its own keys
/// in its element, so the sheet stays the window's map.
fn shortcut_groups() -> Vec<warpui_kit_core::shortcuts::Group> {
    [
        ("Tree", TREE_SHORTCUTS),
        ("Editor", EDITOR_SHORTCUTS),
        ("Writing", WRITING_SHORTCUTS),
    ]
    .into_iter()
    .map(|(title, rows)| {
        warpui_kit_core::shortcuts::Group::new(
            title,
            rows.iter()
                .map(|(keys, label)| ((*keys).into(), (*label).into()))
                .collect(),
        )
    })
    .collect()
}

pub struct NotesPage {
    /// The notes store root: --store when given, else ~/notes.
    pub(crate) store_root: PathBuf,
    /// True when the launch passed `--store` (Warp Station or CLI); the
    /// settings row is read-only then because the next launch wins.
    pub(crate) store_pinned: bool,
    pub(crate) store_path_input: Entity<InputState>,
    store_path_generation: u32,
    /// A debounced store-path edit waiting for the next render, where the
    /// window is available to rebuild the shell.
    store_path_pending: Option<PathBuf>,
    /// The tree's pinned scope: None roots at the whole notes store, Some at
    /// one repo's folder under `projects/`. Fixed after launch except through
    /// the titlebar's up button.
    notes_scope: Option<String>,
    /// The rail's open section: the tree + editor, About or Settings.
    section: Section,
    /// About: which suite member the detail shows; Notes until another is
    /// picked.
    pub(crate) about_selected: warpui_kit_core::about::AppId,
    /// The installed members the About list renders: this app is seeded in the
    /// constructor, the siblings land from one background scan, and a real
    /// switch into About starts another.
    pub(crate) about_members: Vec<warpui_kit_core::about::Member>,
    /// A background About scan is in flight: a section switch does not start a
    /// second one while the first is still probing.
    about_scanning: bool,
    /// The license card is up over the About section.
    pub(crate) about_license_open: bool,
    /// The license document, built the first time the card opens: read-only
    /// markdown, so the GPL reads as prose and its text is selectable.
    pub(crate) about_license: Option<gpui::Entity<warpui_kit_markdown::LiveEditorState>>,
    /// The Settings section's own section: General or Appearance.
    pub(crate) settings_section: SettingsSection,
    /// The remembered window bits: list width and reduce motion.
    pub(crate) prefs: UiPrefs,
    /// Ctrl+\ and the title bar's toggle hide the list pane.
    list_visible: bool,
    /// The list pane's scope: the tree, or the pinned notes.
    list_scope: ListScope,
    /// active list resize: (start pointer x, start list width); shared with
    /// the paint-phase listener registration because window.on_mouse_event
    /// may only be called during paint in this gpui rev
    splitter_drag: Rc<Cell<Option<(Pixels, f32)>>>,
    /// The tree list's scroll handle. The wheel barrier reads the offsets so
    /// it consumes only the events the list actually answers — the outer
    /// scrollable must not also scroll on the same event.
    tree_scroll: UniformListScrollHandle,
    /// The pinned list's scroll handle: it is a plain scroll column, not a
    /// `uniform_list`, so the cursor asks it for the row it stepped onto.
    pinned_scroll: ScrollHandle,
    /// The tree's keyboard focus and selected row, separate from the open
    /// note: moving the cursor does not replace the editor.
    tree_focus: gpui::FocusHandle,
    /// Mirrors `tree_focus`: the cursor row dims when the editor, a field or
    /// another pane owns the keys.
    tree_focused: bool,
    tree_cursor: Option<PathBuf>,
    /// The pinned scope's own focus and emphasis. The two scopes are two
    /// lists over one pane, so each owns the keys while it is drawn and the
    /// cursor only reads as armed in the scope that has them.
    pinned_focus: gpui::FocusHandle,
    pinned_focused: bool,
    /// The list head's own focus: the chip row and the order control live
    /// above the rows, and a keyboard user could not reach them while the
    /// tree owned every key. `Alt+T` lands here, the arrows walk the chips,
    /// and `Enter` picks the armed one — the same loop the rows use, one
    /// surface up.
    tag_focus: gpui::FocusHandle,
    /// Which chip the arrows are on, among the drawn chips: `None` is the
    /// "All tags" chip, `Some(tag)` one of the tag chips. Kept apart from
    /// `tag_filter`, which is what the list is actually narrowed to: moving
    /// the cursor must not filter anything until Enter says so, exactly like
    /// a tree cursor that does not open the note it lands on.
    tag_cursor: Option<String>,
    /// The window root's focus, so global keys work before a note is open.
    page_focus: gpui::FocusHandle,
    /// The settings pane's scroll handle, same job as `tree_scroll`.
    pub(crate) settings_scroll: ScrollHandle,
    /// The loaded tree behind an `Arc`: every editor keystroke re-renders the
    /// page, and the rebuild must not deep-clone the whole tree per frame.
    /// `Arc` rather than `Rc` because the walk itself runs on the background
    /// executor.
    tree: Arc<Vec<Arc<notes_core::NotesTreeItem>>>,
    /// The drawn tree's note paths as a set, built with the tree and the
    /// filtered view. The pinned rows and the filtered counts are membership
    /// tests, and they run on every frame: asking the tree by walking it is
    /// `O(notes)` allocations per frame, and `O(pins × notes)` while a tag
    /// filter is on.
    note_membership: Arc<HashSet<PathBuf>>,
    /// The filtered tree's note items by path, built beside the membership
    /// set: the pinned rows draw from this map instead of searching the tree
    /// for each row on every frame.
    note_items: Arc<HashMap<PathBuf, Arc<notes_core::NotesTreeItem>>>,
    /// The pins as absolute store paths, rebuilt when the list moves or the
    /// store changes so a row's star reads a set lookup, not a scan.
    pinned_set: Arc<HashSet<PathBuf>>,
    /// How many times `note_membership` was rebuilt. This is instrumentation
    /// for the headless probe (an integration test builds this crate without
    /// `cfg(test)`, so a test-only field would not exist there): the probe
    /// reads it around a repaint, which is what makes "the per-frame path
    /// reads the cache" an assertion instead of a claim.
    note_membership_builds: usize,
    /// How many notes each folder holds, at any depth, counted once with the
    /// tree. A folder band prints this on every frame, and the recursive
    /// count over a 2000-note folder is the length of the store.
    folder_counts: Arc<HashMap<PathBuf, usize>>,
    /// How many notes the store's tree holds, folders excluded. The membership
    /// set is the *drawn* view's paths, so the head's "N notes" cannot be its
    /// length while a chip narrows the list.
    note_count: usize,
    /// The tags the store's notes declare, read off the background executor
    /// when the tree is replaced or the scope moves. Shared through an `Arc`
    /// because the row filter asks it per drawn row.
    tag_scan: Arc<TagScan>,
    /// Bumped by every tag rebuild, so a scan that lands after the scope moved
    /// (or after a newer one started) is dropped instead of filtering this
    /// window by another store's tags.
    tag_generation: u32,
    /// The chip row's selection. Per window and never persisted: two windows
    /// over one store are allowed to look at different tags.
    tag_filter: Option<String>,
    /// `tree` with `tag_filter` applied, cached: the row filter is asked per
    /// drawn row and the whole tree is pruned per frame otherwise. Rebuilt by
    /// every install, every chip press and every scan that lands.
    filtered_tree: Arc<Vec<Arc<notes_core::NotesTreeItem>>>,
    tree_loaded_for: Option<PathBuf>,
    /// The first tree load is synchronous so the opening frame already has
    /// rows; after that a scope change walks on the background executor.
    tree_ever_loaded: bool,
    /// The (root, generation) of a tree walk in flight. `reload_tree` checks
    /// it before starting another for the same root, so a scope change does
    /// not pay a synchronous walk plus a duplicate background one.
    tree_walk_pending: Option<(PathBuf, u32)>,
    /// How many tree reads ran on the frame's own thread. The opening frame
    /// does one; a scope change must walk in the background instead.
    sync_tree_loads: usize,
    /// Bumped by every activation/titlebar refresh, so only the last walk's
    /// answer is installed and a scope change meanwhile drops the older one.
    refresh_generation: u32,
    /// The tree changed: the editor's wikilinks need the new note names.
    note_names_stale: bool,
    /// The note titles the `[[` picker filters against, rebuilt with the
    /// editor's note-name set whenever the tree moves.
    link_candidates: Vec<PaletteItem>,
    /// An open `[[target` at the caret: its opening byte, the typed query
    /// (the selection resets when this changes), and the escape suppression
    /// that keeps one dismissed link from popping back up on the next key.
    link_completion_anchor: Option<usize>,
    link_completion_suppressed: Option<usize>,
    link_completion_query: String,
    link_completion_selected: usize,
    /// The `/` command menu: the slash byte at column 0 of a normal line, the
    /// query typed after it, the Escape suppression that keeps one dismissed
    /// token from reopening, and the selected row.
    slash_menu_anchor: Option<usize>,
    slash_menu_suppressed: Option<usize>,
    slash_menu_query: String,
    slash_menu_selected: usize,
    /// The caret at the last text change while the token was active. A
    /// move-only caret change can narrow the filter query without shortening
    /// the token; accepting still removes slash..typed_end.
    slash_menu_typed_end: Option<usize>,
    /// The slash list's scroll handle: the catalog is longer than the card's
    /// row cap, so the selected row has to be kept in view.
    slash_menu_scroll: UniformListScrollHandle,
    /// Bumped by every rename's link pass. The pass walks the whole scope on
    /// the background executor; only the newest one may report, so a second
    /// rename never lands the first one's count over it.
    link_rewrite_generation: u32,
    /// The rename whose link pass is in flight: its noun ("note"/"folder") is
    /// what the toast is worded with when the pass lands, so the message that
    /// reports the count is the rename's own and not a second toast.
    rename_pending: Option<String>,
    expanded: std::collections::HashSet<PathBuf>,
    open_note: Option<PathBuf>,
    /// Open tabs. The active tab mirrors `open_note`, `saved_text`,
    /// `saved_meta` and `conflict`; the others keep their own baseline. The
    /// strip is persisted in `UiPrefs.open_tabs` and restored on bare/`--root`
    /// launches.
    open_tabs: Vec<OpenTab>,
    active_tab: usize,
    /// The paths of the tabs this window closed, newest first, capped at
    /// `CLOSED_TAB_CAP` — what `Ctrl+Shift+T` reopens. Paths only: the text
    /// belongs to the tab that closed, and a reopened note reads the disk fresh,
    /// so an edit made meanwhile is not quietly overwritten with a stale buffer.
    /// Per window and never persisted (unlike `open_tabs`): one window's
    /// closed-tab history is not another window's, and reopening a closed tab
    /// after a relaunch is not promised.
    closed_tabs: Vec<PathBuf>,
    /// Back/forward history over the open sequence (Alt+Left/Right).
    history: Vec<PathBuf>,
    history_index: usize,
    /// Unsaved note contents by path — navigation never loses an edit.
    dirty: HashMap<PathBuf, String>,
    /// The on-disk contents of the open note; comparing against the editor
    /// makes the unsaved marker follow every keystroke.
    saved_text: String,
    /// The on-disk identity at the last read or write. A write whose file no
    /// longer matches this is a conflict, not a save.
    saved_meta: Option<notes_core::FileMeta>,
    /// The open note changed on disk: autosave is paused and the editor head
    /// offers Reload / Overwrite.
    conflict: bool,
    /// Every path whose parked buffer conflicted with the disk, so reopening
    /// it keeps the conflict instead of autosaving the parked text.
    conflicts: HashSet<PathBuf>,
    /// The status bar's word/char/line counts and the editor revision they
    /// were computed from: the scan is the length of the note, and the bar
    /// re-renders on every caret move.
    text_stats: TextStats,
    stats_revision: Option<u64>,
    /// The toolbar's block state, keyed by the open note, the editor revision
    /// and the selected range — see `FormatStateCache`.
    format_state_cache: FormatStateCache,
    /// The head's "Edited 5m" label and when it was read: a `stat` syscall
    /// per frame is not worth a string that changes once a minute.
    age_cache: Option<(PathBuf, String, std::time::Instant)>,
    /// The title bar search field's painted box (x, width), captured during
    /// paint: the results popup hangs off it, and the field is not at the
    /// window's centre (the brand and app links sit to its left).
    search_field_box: Rc<Cell<Option<(f32, f32)>>>,
    /// The `#notes-live` editor box painted this frame, for hit-testing a
    /// rendered image against the editor column geometry.
    live_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    search: Entity<InputState>,
    search_hits: Vec<notes_core::NotesSearchHit>,
    /// Whether a cap (the 2000-file budget or the 2 MB-per-note content cap)
    /// cut the last search short, so the results head states it instead of
    /// implying the whole store was read.
    search_capped: bool,
    /// The search popup's keyboard selection.
    search_selected: usize,
    /// Search every note in the store, or only the pinned repo's tree.
    search_all_notes: bool,
    /// The full results view opened from the popup or Ctrl+Shift+F.
    search_results_open: bool,
    /// The right-hand Outline/Backlinks panel.
    context_open: bool,
    context_tab: ContextTab,
    outline_cache: Option<(u64, Vec<Heading>)>,
    backlinks: Vec<Backlink>,
    /// The backlinks scan stopped at its cap: the panel prints the count it
    /// could not show instead of clipping the list silently.
    backlinks_capped: bool,
    backlinks_for: Option<String>,
    backlinks_generation: u32,
    backlinks_building: bool,
    /// Debounce sequence; a keystroke invalidates any in-flight search.
    search_generation: u32,
    /// A store search is in flight: the title bar's activity chip counts it
    /// with the other background jobs.
    search_running: bool,
    /// The title bar's running panel is open: every live job, in start order.
    /// Closed by a press outside, Escape, or the last job finishing.
    running_open: bool,
    /// The OS title the last frame set, so an unchanged activity string does
    /// not touch the window again.
    window_title: String,
    /// A retry frame was asked for while the answer is unknown.
    zoom_retry: bool,
    /// Ctrl+F in the editor: the find bar, its byte ranges and the current hit.
    find_open: bool,
    find: Entity<InputState>,
    find_hits: Vec<std::ops::Range<usize>>,
    find_index: usize,
    /// The editor revision (and note) `find_hits` was computed from. An edit,
    /// a format-bar op, an Undo or a reload moves the revision, so the next
    /// frame recomputes the hits instead of walking byte ranges into text
    /// that no longer exists. `None` means "not computed for this note yet".
    find_revision: Option<u64>,
    /// The note `find_hits` belongs to: switching notes drops the hits rather
    /// than highlighting the new note's bytes at the old note's offsets.
    find_note: Option<PathBuf>,
    /// The shortcut sheet is up.
    shortcut_open: bool,
    /// The sheet card's focus, tracked by the card: opening it takes the
    /// keyboard off the tree/editor underneath.
    shortcut_focus: gpui::FocusHandle,
    /// The focusable panes on screen this frame, left to right, for the
    /// `Tab`/`Shift+Tab` pane moves. Cleared at the top of the page render.
    pane_nav: Rc<pane_nav::PaneNav>,
    /// The live markdown editor.
    editor: Entity<LiveEditorState>,
    /// The debounced autosave: every edit bumps this, and only the task from
    /// the last edit still holding the epoch writes the note.
    save_epoch: u64,
    /// The "+ note" create form (name + optional folder).
    create_open: bool,
    create_name: Entity<InputState>,
    create_folder: Entity<InputState>,
    /// The template the open create form renders into the new note: set by
    /// "New from template", cleared by every path that opens the form itself.
    create_template: Option<PathBuf>,
    /// The rename / new-folder prompt's field and target.
    prompt: Option<PromptState>,
    prompt_input: Entity<InputState>,
    /// The keyboard-first "Move to folder…" card: every folder of the scope,
    /// filtered as it is typed.
    folder_picker: Option<FolderPicker>,
    folder_picker_input: Entity<InputState>,
    folder_picker_selected: usize,
    /// The picker list's scroll handle: the selection's row is kept in view so
    /// a folder past the tenth is reachable by keyboard alone.
    folder_picker_scroll: UniformListScrollHandle,
    /// The row action menu, anchored where the pointer opened it.
    row_menu: Option<RowMenu>,
    /// The template list, anchored where the row menu it came from was.
    template_menu: Option<TemplateMenu>,
    /// The list head's `+` menu.
    create_menu: Option<CreateMenu>,
    /// The tab strip's right-click menu, anchored where the pointer opened it
    /// on one tab.
    tab_menu: Option<TabMenu>,
    /// The toolbar's Ekle menu: where the insert door was pressed, and the
    /// note it was opened on. A popover, not a card: it takes no focus.
    insert_menu: Option<InsertMenu>,
    /// The rendered image's right-click menu, anchored at the pointer.
    image_menu: Option<ImageMenu>,
    /// The Trash dialog: list, restore, empty.
    trash_open: bool,
    /// The Trash card's own focus, so Escape reaches its handler: a card with
    /// no focus handle never sees the key, and its rows keep it after a restore.
    trash_focus: gpui::FocusHandle,
    /// The Recovered buffers card: the conflicts the app parked in its own
    /// settings folder, so a rescue no longer depends on finding a log line.
    recovery_open: bool,
    /// Its own focus, like the Trash card's: Escape must reach the card.
    recovery_focus: gpui::FocusHandle,
    /// The parked buffer the card is showing read-only, with the editor that
    /// holds its text. Opening one never writes to a note, so this is the
    /// whole "open" verb: show it, let the user copy it.
    /// The open preview: the note's name for the header (the file name is the
    /// id folder's business, not the user's), and the read-only document.
    recovery_preview: Option<(String, gpui::Entity<warpui_kit_markdown::LiveEditorState>)>,
    /// The asset preview card opened from an image row, and its own focus so
    /// Escape reaches the card. Opening it never moves the open note.
    asset_preview: Option<asset_preview::AssetPreview>,
    asset_preview_focus: gpui::FocusHandle,
    /// The row waiting on its second Delete. The card is the modal here, so
    /// its own toast would draw under the scrim; a confirm in the row is the
    /// surface the user can actually reach.
    recovery_confirm: Option<PathBuf>,
    /// Empty Trash is armed, not done: the first press only asks. The confirm
    /// is this bool, and it is cleared by the second press, Escape, a press
    /// elsewhere in the card, and the card's own close paths, so a reopened
    /// card never inherits an old arm.
    trash_empty_armed: bool,
    /// Ctrl+Shift+P: the curated command palette, and whether it is showing
    /// the command list or the "New from template…" list.
    command_palette_open: bool,
    /// The explicit "Rewrite selection with Agent" action: passive install
    /// availability, at most one request, and a read-only fallback.
    ai_rewrite: ai::RewriteState,
    command_input: Entity<InputState>,
    command_selected: usize,
    command_scroll: UniformListScrollHandle,
    command_mode: CommandPaletteMode,
    /// The templates read when "New from template…" opens the second list,
    /// so a frame never walks the template folder.
    command_templates: Vec<crate::templates::Template>,
    /// Ctrl+P quick open over the whole store.
    palette_open: bool,
    /// Bumped by every open, so a walk that lands after the card closed (or
    /// reopened) is dropped instead of filling the wrong list.
    palette_generation: u32,
    /// How many store searches have actually reached the background walk.
    /// A keystroke inside the debounce must not count: the generation is
    /// re-checked after the timer, and this is the number the probe reads to
    /// prove the walk it superseded never ran.
    search_walks: usize,
    palette_input: Entity<InputState>,
    palette_items: Vec<PaletteItem>,
    palette_selected: usize,
    /// The typed list's scroll handle: the card keeps the selection's row in
    /// view, so a match past the twelfth is reachable by keyboard alone.
    palette_scroll: UniformListScrollHandle,
    /// Full search results list scroll, so the arrow keys keep the selected
    /// row in view.
    search_scroll: ScrollHandle,
    /// The transient toast: save/create/delete outcomes, bottom right.
    notice: Option<Notice>,
    /// The next toast's sequence number.
    notice_seq: u64,
    /// Whether the window holds the OS focus, as the activation observer last
    /// saw it. `None` is "no tick yet", which the desktop gate reads as
    /// focused: a launch that starts visible must not rain bubbles.
    window_focused: Option<bool>,
    /// Whether the compositor is presenting this window at all, as the
    /// visibility observer last said. A hidden window (minimised, or on a
    /// workspace that is not shown) has nothing to keep current: the poll
    /// stands down and the first frame after it comes back reconciles once,
    /// so an unseen window does not walk the store every two seconds.
    /// `None` before the first report reads as visible, because a launch that
    /// starts on screen must not skip its first poll.
    window_visible: Option<bool>,
    /// The desktop mirror's dedup memory: one app-wide gate, so a burst of
    /// identical errors stays one bubble.
    notify_dedup: crate::notify::Dedup,
    /// A left press landed on the titlebar background; the first move turns
    /// it into a window drag (Linux/macOS — Windows uses the HTCAPTION path).
    titlebar_should_move: bool,
}

pub(crate) fn resolve_store_path(raw: &str) -> PathBuf {
    let raw = raw.trim();
    if raw.is_empty() {
        return crate::paths::default_store_root();
    }
    let expanded = if raw == "~" {
        warpui_kit_platform::paths::home()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        warpui_kit_platform::paths::home().join(rest)
    } else {
        PathBuf::from(raw)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        std::path::absolute(&expanded).unwrap_or(expanded)
    }
}

impl NotesPage {
    pub fn new(launch: Launch, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut prefs = UiPrefs::load();
        let store_pinned = launch.store_root.is_some();
        let launched_store = launch.store_root.clone();
        let store_root = match launch.store_root {
            Some(root) => root,
            None => prefs
                .store_path
                .as_deref()
                .map(PathBuf::from)
                .unwrap_or_else(crate::paths::default_store_root),
        };
        let store_root = if store_root.is_absolute() {
            store_root
        } else {
            std::path::absolute(&store_root).unwrap_or(store_root)
        };
        // Whether the store existed before this launch created it decides if
        // it may be remembered: a typo in a shortcut must not create a folder
        // and then repoint every later bare launch at it.
        let store_existed = store_root.is_dir();
        let _ = std::fs::create_dir_all(&store_root);
        // `--store` wins for this window, and is remembered for the next bare
        // launch too: Warp Station passes its own notes_store_path on every
        // big-screen launch, so writing it here changes nothing for that
        // door, while a standalone window (a desktop entry, a terminal) no
        // longer falls back to ~/notes after one `--store`. Only a directory
        // that exists is remembered — a typo in a shortcut must not silently
        // repoint every later launch.
        if launched_store.is_some()
            && store_existed
            && prefs.store_path.as_deref() != Some(store_root.to_string_lossy().as_ref())
        {
            prefs.store_path = Some(store_root.display().to_string());
            prefs.save();
        }
        crate::trash::purge_trash(&store_root, crate::trash::MAX_AGE);
        // the same pass for the conflicted buffers this app parks in its own
        // folder: a crash loop must not fill the settings folder either
        crate::recovery::purge(&crate::paths::AppPaths::config_dir());
        let store_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(store_root.display().to_string())
                .placeholder(crate::paths::default_store_root().display().to_string())
        });
        // a --repo launch pins the scope for the next bare launch too, so the
        // window reopens where the last session was; --root cleared the
        // remembered pin above and nothing here may put it back
        if !launch.whole_store
            && let Some(repo) = launch.repo_scope.as_ref()
            && prefs.notes_scope.as_deref() != Some(repo.as_str())
        {
            prefs.notes_scope = Some(repo.clone());
            prefs.save();
        }
        let notes_scope = launch.repo_scope.clone();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search all notes…"));
        let editor = cx.new(|cx| LiveEditorState::new(window, cx).placeholder("# Title"));
        // Must follow the editor's own bindings for the `LiveEditor` context:
        // at equal depth the later registration is what claims the key, and
        // the picker propagates whenever it has nothing to accept.
        link_completion::ensure_keys_bound(cx);
        // after the link picker's: the slash keys run first while the slash
        // menu has rows and propagate to the link picker or the editor
        slash_menu::ensure_keys_bound(cx);
        let editor_focus = editor.read(cx).focus_handle().clone();
        cx.on_blur(&editor_focus, window, |this, _, cx| {
            this.cancel_link_completion(cx);
            this.cancel_slash_menu(cx);
        })
        .detach();
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find in note…"));
        cx.subscribe(&find, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.run_find(field.read(cx).value().to_string(), cx);
            }
        })
        .detach();
        let create_name = cx.new(|cx| InputState::new(window, cx).placeholder("New note name"));
        let create_folder =
            cx.new(|cx| InputState::new(window, cx).placeholder("Folder (optional)"));
        let prompt_input = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        let palette_input = cx.new(|cx| InputState::new(window, cx).placeholder("Open a note…"));
        let command_input = cx.new(|cx| InputState::new(window, cx).placeholder("Run a command…"));
        let folder_picker_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter folders…"));
        cx.subscribe(&folder_picker_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                // a new filter is a new list: the selection returns to the top
                // and the list scrolls with it, or a kept offset would hide
                // the row the keys are on
                this.folder_picker_selected = 0;
                this.folder_picker_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&palette_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.palette_selected = 0;
                // the selection went back to the top, so the list must too:
                // a kept offset would leave the new first row above the fold
                this.palette_scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&command_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.command_selected = 0;
                // a new query is a new list: its first row is what Enter
                // would run, so the scroll offset returns with the selection
                this.command_scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&store_path_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_store_path(cx);
            }
        })
        .detach();
        cx.subscribe(&search, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.run_search(field.read(cx).value().to_string(), cx);
            }
        })
        .detach();
        // rendered links lead out of the editor: the browser, or another note;
        // an edit re-arms the autosave debounce
        cx.subscribe_in(
            &editor,
            window,
            |this, _, event: &LiveEditorEvent, window, cx| match event {
                LiveEditorEvent::OpenUrl(url) => cx.open_url(url),
                LiveEditorEvent::OpenNote(target) => this.follow_link(target, window, cx),
                LiveEditorEvent::Change => {
                    this.schedule_autosave(cx);
                    this.observe_ai_undo(cx);
                    this.observe_link_completion(cx);
                    this.observe_slash_menu(cx);
                }
            },
        )
        .detach();
        // the status strip and unsaved marker follow every keystroke and
        // every caret move
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        // the remembered bits: the layout, and the motion choice (applied
        // before the first frame so nothing animates that should not)
        // --root asks for the whole store outright: it beats a --repo pin and
        // the remembered one, and dropping the pin keeps the next bare launch
        // at the root too
        if launch.whole_store && prefs.notes_scope.take().is_some() {
            prefs.save();
        }
        // the setting or the desktop's own preference, whichever asks first
        motion::set_reduced(prefs.reduce_motion || motion::system_prefers_reduced());
        // E2E hook: WARP_NOTES_PAGE=settings opens the rail's Settings section
        // on launch (the probes drive surfaces the pointer cannot reach
        // without taking the human's screen); otherwise the rail opens where
        // the last session left it
        let section = match std::env::var("WARP_NOTES_PAGE").as_deref() {
            Ok("settings") => Section::Settings,
            Ok("about") => Section::About,
            _ => match prefs.section.as_str() {
                "settings" => Section::Settings,
                "about" => Section::About,
                _ => Section::Notes,
            },
        };
        let settings_section = match prefs.settings_section.as_str() {
            "appearance" => SettingsSection::Appearance,
            _ => SettingsSection::General,
        };
        // a --root launch opens the whole store; otherwise a --repo pin wins
        // over the scope the last session reached, and the tree reopens the
        // folders it had, still under this store root
        let notes_scope = if launch.whole_store {
            None
        } else {
            match notes_scope {
                Some(repo) => Some(repo),
                None => prefs.notes_scope.clone(),
            }
        };
        let expanded = prefs
            .expanded
            .iter()
            .map(|relative| store_root.join(relative.replace('\\', "/")))
            .collect();
        let list_visible = prefs.list_visible;
        let tree_focus = cx.focus_handle();
        // the list head's own focus, beside the two lists it heads: the chips
        // and the order control are their own surface, so they get their own
        // handle rather than borrowing the tree's (which would make Alt+T
        // indistinguishable from clicking a row)
        // the chip row's handle: no callback, because this gpui's focus
        // listeners fire from the frame's focus-path bookkeeping and the row
        // is judged by `is_focused` at draw time instead. One source of truth,
        // and it cannot lag the frame it is read in.
        let tag_focus = cx.focus_handle();
        cx.on_focus(&tree_focus, window, |this, _, cx| {
            this.tree_focused = true;
            cx.notify();
        })
        .detach();
        cx.on_blur(&tree_focus, window, |this, _, cx| {
            this.tree_focused = false;
            cx.notify();
        })
        .detach();
        // the pinned scope mirrors the tree's emphasis: one surface is two
        // lists, and only the drawn one may look armed
        let pinned_focus = cx.focus_handle();
        cx.on_focus(&pinned_focus, window, |this, _, cx| {
            this.pinned_focused = true;
            cx.notify();
        })
        .detach();
        cx.on_blur(&pinned_focus, window, |this, _, cx| {
            this.pinned_focused = false;
            cx.notify();
        })
        .detach();
        let shortcut_focus = cx.focus_handle();
        // E2E hook: WARP_NOTES_SHORTCUTS=1 opens the keyboard sheet on launch
        // (a hidden window takes no pointer, so a capture needs the card to
        // open itself). Read once here, like WARP_NOTES_PAGE.
        let shortcut_open = matches!(std::env::var("WARP_NOTES_SHORTCUTS").as_deref(), Ok("1"));
        let mut page = Self {
            store_root,
            store_pinned,
            store_path_input,
            store_path_generation: 0,
            store_path_pending: None,
            notes_scope,
            section,
            about_selected: about::AppId::Notes,
            about_members: vec![warpui_kit_core::about::current_member(
                about::AppId::Notes,
                &warpui_kit_core::build_info!(),
            )],
            about_scanning: false,
            about_license_open: false,
            about_license: None,
            settings_section,
            prefs,
            list_visible,
            list_scope: ListScope::All,
            splitter_drag: Rc::new(Cell::new(None)),
            tree_scroll: UniformListScrollHandle::default(),
            pinned_scroll: ScrollHandle::default(),
            tree_focus,
            tree_focused: false,
            tree_cursor: None,
            pinned_focus,
            pinned_focused: false,
            tag_focus,
            tag_cursor: None,
            page_focus: cx.focus_handle(),
            settings_scroll: ScrollHandle::default(),
            tree: Arc::new(Vec::new()),
            note_membership: Arc::new(HashSet::new()),
            note_items: Arc::new(HashMap::new()),
            pinned_set: Arc::new(HashSet::new()),
            note_membership_builds: 0,
            folder_counts: Arc::new(HashMap::new()),
            note_count: 0,
            tag_scan: Arc::new(TagScan::default()),
            tag_generation: 0,
            tag_filter: None,
            filtered_tree: Arc::new(Vec::new()),
            tree_loaded_for: None,
            tree_ever_loaded: false,
            tree_walk_pending: None,
            sync_tree_loads: 0,
            refresh_generation: 0,
            note_names_stale: true,
            link_candidates: Vec::new(),
            link_completion_anchor: None,
            link_completion_suppressed: None,
            link_completion_query: String::new(),
            link_completion_selected: 0,
            slash_menu_anchor: None,
            slash_menu_suppressed: None,
            slash_menu_query: String::new(),
            slash_menu_selected: 0,
            slash_menu_typed_end: None,
            slash_menu_scroll: UniformListScrollHandle::default(),
            link_rewrite_generation: 0,
            rename_pending: None,
            expanded,
            open_note: None,
            open_tabs: Vec::new(),
            active_tab: 0,
            closed_tabs: Vec::new(),
            history: Vec::new(),
            history_index: 0,
            dirty: HashMap::new(),
            saved_text: String::new(),
            saved_meta: None,
            conflict: false,
            conflicts: HashSet::new(),
            text_stats: TextStats::default(),
            stats_revision: None,
            format_state_cache: FormatStateCache::default(),
            age_cache: None,
            search_field_box: Rc::new(Cell::new(None)),
            live_bounds: Rc::new(Cell::new(None)),
            search,
            search_hits: Vec::new(),
            search_capped: false,
            search_selected: 0,
            search_all_notes: true,
            search_results_open: false,
            context_open: false,
            context_tab: ContextTab::Outline,
            outline_cache: None,
            backlinks: Vec::new(),
            backlinks_capped: false,
            backlinks_for: None,
            backlinks_generation: 0,
            backlinks_building: false,
            search_generation: 0,
            search_running: false,
            running_open: false,
            window_title: String::new(),
            zoom_retry: false,
            find_open: false,
            find,
            find_hits: Vec::new(),
            find_index: 0,
            find_revision: None,
            find_note: None,
            shortcut_open,
            shortcut_focus,
            pane_nav: Rc::new(pane_nav::PaneNav::new()),
            editor,
            save_epoch: 0,
            create_open: false,
            create_name,
            create_folder,
            create_template: None,
            prompt: None,
            prompt_input,
            folder_picker: None,
            folder_picker_input,
            folder_picker_selected: 0,
            folder_picker_scroll: UniformListScrollHandle::default(),
            row_menu: None,
            template_menu: None,
            create_menu: None,
            tab_menu: None,
            insert_menu: None,
            image_menu: None,
            trash_open: false,
            trash_focus: cx.focus_handle(),
            recovery_open: false,
            recovery_focus: cx.focus_handle(),
            recovery_preview: None,
            recovery_confirm: None,
            asset_preview: None,
            asset_preview_focus: cx.focus_handle(),
            trash_empty_armed: false,
            command_palette_open: false,
            ai_rewrite: ai::RewriteState::default(),
            command_input,
            command_selected: 0,
            command_scroll: UniformListScrollHandle::default(),
            command_mode: CommandPaletteMode::Commands,
            command_templates: Vec::new(),
            palette_open: false,
            palette_generation: 0,
            search_walks: 0,
            palette_input,
            palette_items: Vec::new(),
            palette_selected: 0,
            palette_scroll: UniformListScrollHandle::default(),
            search_scroll: ScrollHandle::default(),
            notice: None,
            notice_seq: 0,
            window_focused: None,
            window_visible: None,
            notify_dedup: crate::notify::Dedup::default(),
            titlebar_should_move: false,
        };
        // A store that moved or lost files must not leave dead quick-open
        // rows; the lists are store-relative, so prune before the first open.
        let recent_before = page.prefs.recent.clone();
        let pinned_before = page.prefs.pinned.clone();
        page.prefs
            .recent
            .retain(|relative| page.store_root.join(relative).is_file());
        page.prefs
            .pinned
            .retain(|relative| page.store_root.join(relative).is_file());
        if page.prefs.recent != recent_before || page.prefs.pinned != pinned_before {
            page.prefs.save();
        }
        page.rebuild_pinned_set();
        // --note: the requested note opens right away, tree expanded to it.
        // Contained like every other store path — a stray --note must not
        // reach (or on save, overwrite) a file outside the store.
        let restore_tab_strip = launch.open_note.is_none() && launch.repo_scope.is_none();
        if let Some(path) = launch.open_note {
            // A relative --note is store-relative by contract; with --repo
            // pinned, the natural reading is inside that repo's folder, so
            // try it first when the file is there (`--repo demo --note
            // hello.md` used to fail because it resolved at the store root).
            let path = if path.is_relative() {
                page.notes_scope
                    .as_deref()
                    .map(|repo| notes_core::repo_notes_root(&page.store_root, repo).join(&path))
                    .filter(|candidate| candidate.is_file())
                    .unwrap_or(path)
            } else {
                path
            };
            match notes_core::resolve_note_in_store(&page.store_root, &path) {
                Ok(path) => {
                    page.expand_to(&path);
                    page.open_note(path, window, cx);
                }
                Err(err) => page.notice(
                    cx,
                    NoticeKind::Error,
                    &format!("cannot open {}: {err}", path.display()),
                ),
            }
        } else if restore_tab_strip && page.restore_open_tabs(window, cx) {
            // the whole saved strip came back, with its active tab loaded
        } else if let Some(relative) = page.prefs.open_note.clone() {
            // no note named on the command line: the last session's open note
            // comes back, so a restart continues where the user left off. A
            // note deleted since is simply skipped.
            if let Ok(path) =
                notes_core::resolve_note_in_store(&page.store_root, Path::new(&relative))
                && path.is_file()
            {
                page.expand_to(&path);
                page.open_note(path, window, cx);
            }
        }
        // quitting or closing the window must not wait out the autosave
        // debounce: the buffers land on disk before the app goes away
        cx.on_app_quit(|this, cx| {
            this.cancel_ai_rewrite(cx);
            this.flush_saves(cx);
            async {}
        })
        .detach();
        // a window that comes back from another app must see notes created or
        // removed outside it, and an externally edited open note must not be
        // overwritten by the next autosave
        cx.observe_window_activation(window, |this, window, cx| {
            // the desktop mirror reads the same tick instead of a second
            // observer or a timer: the gate only needs "is the window away"
            this.window_focused = Some(window.is_window_active());
            if window.is_window_active() {
                this.refresh_ai_availability(cx);
                this.refresh_from_disk(window, cx);
            }
        })
        .detach();
        // A hidden window has no reader, so its poll costs a store walk for
        // nobody: the visibility is the right signal, not the focus, because a
        // window on a workspace that is not shown is unfocused *and*
        // unpresented, and only the second one means "do not bother". The
        // catch-up lands on the frame the window comes back on, so a note
        // written while it was away is there by the time it is looked at.
        cx.observe_window_visibility(window, |this, visibility, window, cx| {
            let visible = visibility.is_visible();
            let came_back = this.window_visible == Some(false) && visible;
            this.window_visible = Some(visible);
            if came_back {
                this.refresh_from_disk(window, cx);
            }
        })
        .detach();
        // ...and so does a window that never goes away: an editor beside it
        // writes a note and the row appears within one poll, without the user
        // alt-tabbing out and back. The loop takes the window because the
        // reconcile reloads the live editor; `update_in` fails once the window
        // is gone, which is what ends the loop.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(DISK_POLL).await;
                if this
                    .update_in(cx, |this, window, cx| {
                        // the window's own rect rides the store's interval
                        // instead of a timer of its own; a modal card does not
                        // stand it down, because the sample writes only when
                        // the rect moved and a card never moves the window
                        this.track_bounds(window);
                        this.poll_disk(window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        page.set_note_window_title(window);
        page.refresh_ai_availability(cx);
        if page.shortcut_open {
            // the card owns the keys from the first frame, over whatever the
            // launch opened underneath
            window.focus(&page.shortcut_focus, cx);
        } else if page.open_note.is_none() {
            window.focus(&page.page_focus, cx);
        }
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |page, cx| {
                page.flush_saves(cx);
                // the poll's last sample is up to one interval old, and the
                // close is the moment the rect is final
                page.track_bounds(window);
            });
            true
        });
        // the About list is seeded with this app above. The installed siblings
        // are only probed when About is actually reached — a launch that starts
        // there (the remembered section, or the capture hook) probes now
        // because no rail press will; every other launch waits for the switch
        // into About. Each probe is a real `<binary> --version` process, and
        // paying for it on every start is how a sibling's window used to flash
        // for anyone who never opened the screen.
        if page.section == Section::About {
            page.refresh_about_members(cx);
        }
        page
    }
}

impl Render for NotesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        // the panes register themselves from the render that draws them; the
        // order starts empty so a hidden pane is not a Tab stop this frame
        self.pane_nav.begin_frame();
        // the OS title: the running jobs when any (the same words the title
        // bar's chip shows), else the open note's name. It is a string, so the
        // state is written, never animated. Recomputing every frame is what
        // re-titles the window when a job starts or lands: those setters only
        // flip a flag and notify, and this is the draw that follows.
        let title = self.note_window_title();
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        if let Some(requested) = self.store_path_pending.take() {
            self.apply_store_path(requested, window, cx);
        }
        // the find bar's count and byte ranges before anything draws them:
        // an edit since the last frame recomputes them here, so Enter always
        // walks matches of the text on screen
        self.keep_find_current(cx);
        self.reload_tree(cx);
        if std::mem::take(&mut self.note_names_stale) {
            let mut names = Vec::new();
            collect_note_names(&self.tree, &mut names);
            self.editor
                .update(cx, |state, cx| state.set_note_names(names, cx));
            self.cache_link_candidates();
        }
        let page_focus = self.page_focus.clone();
        let mut root = div()
            .id("notes-page")
            .role(gpui::Role::Application)
            .aria_label("Warp Notes")
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(theme::background())
            .track_focus(&page_focus)
            // any press outside the running panel takes it down; the chip and
            // the panel itself stop the press from reaching this handler
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.running_open {
                        this.running_open = false;
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let modifiers = event.keystroke.modifiers;
                let control = modifiers.control;
                let key = event.keystroke.key.as_str();
                // `?` and Ctrl+/ are the sheet. Ctrl+/ stays global (it is
                // the chord the app has always answered); a bare `?` would be
                // typing in a field or the editor, so it only opens when no
                // text surface owns the keys.
                let in_field = window
                    .context_stack()
                    .iter()
                    .any(|context| context.contains("Input"));
                let help_key = !modifiers.alt
                    && !modifiers.platform
                    && (event.keystroke.key_char.as_deref() == Some("?")
                        || key == "?"
                        || (key == "/" && (modifiers.shift || control)));
                let overlay = this.overlay_owns_screen();
                if help_key && (control || !in_field) && (!overlay || this.shortcut_open) {
                    if this.shortcut_open {
                        this.close_shortcuts(window, cx);
                    } else {
                        this.open_shortcuts(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                // The card owns the keyboard while it is up: no list cursor,
                // no editor key and no global chord behind it. Escape is the
                // one key it answers besides the help chord.
                if this.shortcut_open {
                    if key == "escape" {
                        this.close_shortcuts(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                // A card or menu above the page owns the screen: its own
                // handler saw the key first, and an unhandled chord must not
                // run behind it. Escape is the one fallback the root answers.
                if overlay {
                    if key == "escape" {
                        this.close_top_overlay(window, cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                if control && event.keystroke.key == "s" {
                    this.save_current(cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "n" {
                    this.open_create_form(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "\\" {
                    this.toggle_list(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "k" {
                    // the design's Ctrl+K: the title bar's search field.
                    // Inside the editor this chord never arrives — the kit
                    // binds it to InsertLink in the editor's own context, and
                    // a binding beats a key handler — so the field's keycap
                    // advertises Ctrl+Shift+K instead and this branch keeps
                    // the plain chord for everywhere else. The shift chord
                    // lands here too: nothing in the editor's key context
                    // binds it, so the key reaches this handler and one
                    // branch serves both, which is why the sheet, the keycap
                    // and this code cannot disagree.
                    this.focus_search(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "p" {
                    if event.keystroke.modifiers.shift {
                        this.open_command_palette(window, cx);
                    } else {
                        this.open_palette(window, cx);
                    }
                    cx.stop_propagation();
                } else if control && event.keystroke.modifiers.shift && event.keystroke.key == "f" {
                    this.open_search_results(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.modifiers.shift && event.keystroke.key == "e" {
                    // the way back from the editor lands on the list that is
                    // drawn, not on the tree the Pinned scope replaced — and
                    // reveals the list rather than focusing a hidden pane
                    this.focus_list(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.modifiers.shift && event.keystroke.key == "b" {
                    this.toggle_context_panel(cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "w" {
                    if !this.open_tabs.is_empty() {
                        this.close_tab(this.active_tab, window, cx);
                    }
                    cx.stop_propagation();
                } else if control && event.keystroke.modifiers.shift && event.keystroke.key == "t" {
                    // the undo for Ctrl+W: nothing in the editor's key context
                    // binds Ctrl+Shift+T, so the chord reaches this handler
                    // from the editor too, which is why it lives here with the
                    // other window chords rather than in main.rs
                    this.reopen_closed_tab(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "tab" {
                    let len = this.open_tabs.len();
                    if len > 1 {
                        let step = if event.keystroke.modifiers.shift {
                            len - 1
                        } else {
                            1
                        };
                        this.activate_tab((this.active_tab + step) % len, window, cx);
                    }
                    cx.stop_propagation();
                } else if control
                    && event
                        .keystroke
                        .key
                        .parse::<usize>()
                        .is_ok_and(|digit| (1..=9).contains(&digit))
                {
                    if let Ok(digit) = event.keystroke.key.parse::<usize>()
                        && digit <= this.open_tabs.len()
                    {
                        this.activate_tab(digit - 1, window, cx);
                    }
                    cx.stop_propagation();
                } else if event.keystroke.modifiers.alt
                    && matches!(event.keystroke.key.as_str(), "left" | "right")
                {
                    let delta = if event.keystroke.key == "left" { -1 } else { 1 };
                    this.go_history(delta, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.modifiers.alt && event.keystroke.key == "t" {
                    // the list head's chips are above the rows, out of the
                    // Tab order the two panes define; this chord is how a
                    // keyboard user reaches them without a pointer
                    this.focus_tag_chips(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.modifiers.alt && event.keystroke.key == "s" {
                    // and the order control beside them: two choices, one
                    // toggle, so no menu is worth opening for it
                    let next = match this.note_sort() {
                        notes_core::NoteSort::Name => notes_core::NoteSort::Modified,
                        notes_core::NoteSort::Modified => notes_core::NoteSort::Name,
                    };
                    this.set_note_sort(next, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "," {
                    this.set_section(
                        match this.section {
                            Section::Settings => Section::Notes,
                            Section::Notes | Section::About => Section::Settings,
                        },
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "f" && this.open_note.is_some() {
                    this.find_open = true;
                    this.find.update(cx, |field, cx| field.focus(window, cx));
                    let term = this.find.read(cx).value().to_string();
                    this.run_find(term, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.about_license_open {
                    this.about_license_open = false;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.find_open {
                    this.close_find(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.create_open {
                    // the form's own handler answers this first; this is the
                    // fallback for a press that reached the page root instead
                    this.close_create_form(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.tab_menu.is_some() {
                    this.tab_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.row_menu.is_some() {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.template_menu.is_some() {
                    this.template_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.create_menu.is_some() {
                    this.create_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.insert_menu.is_some() {
                    // a popover, not a card: close it and put the keyboard back
                    // in the note the insert door belongs to
                    this.close_insert_menu(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.image_menu.is_some() {
                    this.close_image_menu(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.running_open {
                    this.running_open = false;
                    cx.notify();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape"
                    && !this.search.read(cx).value().trim().is_empty()
                {
                    // The results popup hangs under the search field and stays
                    // visible when the caret moves to the editor; Escape from
                    // there clears it like the field's own Escape does.
                    this.clear_search(window, cx);
                    cx.stop_propagation();
                }
            }))
            // the keybinding path: the action fires even where a focused
            // editor swallows the key event itself
            .on_action(cx.listener(|this, _: &OpenFind, window, cx| {
                if this.open_note.is_some() {
                    this.find_open = true;
                    this.find.update(cx, |field, cx| field.focus(window, cx));
                    let term = this.find.read(cx).value().to_string();
                    this.run_find(term, cx);
                    cx.notify();
                }
            }))
            // The `[[` picker claims the editor's keys only while it has a
            // row to move or accept. Propagating puts the editor's own Enter,
            // Tab, Escape and arrow actions back in line, so an ordinary
            // note still behaves exactly as the kit bound it.
            .on_action(cx.listener(|this, _: &LinkCompletionUp, _window, cx| {
                if !this.link_completion_up(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &LinkCompletionDown, _window, cx| {
                if !this.link_completion_down(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &LinkCompletionAccept, window, cx| {
                if !this.link_completion_accept(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &LinkCompletionDismiss, _window, cx| {
                if !this.link_completion_dismiss(cx) {
                    cx.propagate();
                }
            }))
            // The `/` menu claims the same keys only while it has rows; a
            // handler that finds nothing propagates, so the link picker and
            // then the editor's own keys stay in line.
            .on_action(cx.listener(|this, _: &SlashMenuUp, _window, cx| {
                if !this.slash_menu_up(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SlashMenuDown, _window, cx| {
                if !this.slash_menu_down(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SlashMenuAccept, window, cx| {
                if !this.slash_menu_accept(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SlashMenuDismiss, _window, cx| {
                if !this.slash_menu_dismiss(cx) {
                    cx.propagate();
                }
            }))
            .child(self.render_titlebar(window, cx))
            .child(
                div()
                    .id("notes-body")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .child(self.render_rail(cx))
                    .child(self.render_body(window, cx)),
            )
            .relative();
        // The inline `[[` picker hangs over the editor but under the modal
        // layer and the row menus added below.
        if let Some(popup) = self.render_link_completion(window, cx) {
            root = root.child(popup);
        }
        // the `/` menu hangs at the caret like the `[[` picker; it is a
        // non-modal popover and yields to any modal card above the page
        if let Some(popup) = self.render_slash_menu(window, cx) {
            root = root.child(popup);
        }
        // the search results float over the panes, under the title bar field
        if !self.search_results_open
            && let Some(popup) = self.render_search_popup(window, cx)
        {
            root = root.child(popup);
        }
        // the running panel hangs under the title bar's chip, above the panes
        if let Some(panel) = self.render_running_panel() {
            root = root.child(panel);
        }
        // A toast belongs above every modal card's scrim, but under a popover
        // menu: a bottom-right toast must never cover the menu item the user
        // is clicking. When a card is up it is painted at the end of the
        // root instead; otherwise the original layer stays where it was.
        let modal_layer = self.overlay_owns_screen();
        if !modal_layer && let Some(toasts) = self.render_toasts(cx) {
            root = root.child(toasts);
        }
        if let Some(menu) = self.row_menu.clone() {
            root = root.child(self.render_row_menu(cx, menu));
        }
        if let Some(menu) = self.template_menu {
            root = root.child(self.render_template_menu(cx, menu));
        }
        if let Some(menu) = self.create_menu {
            root = root.child(self.render_create_menu(cx, menu));
        }
        if let Some(menu) = self.tab_menu
            && menu.index < self.open_tabs.len()
        {
            root = root.child(self.render_tab_menu(cx, menu));
        }
        // The Ekle menu hangs off the toolbar. It closes with the note it was
        // opened on, with an editor state that moved underneath it (typing,
        // a caret move, or the editor's own Escape collapsing a selection),
        // and when a modal card above the page dismisses it (the card owns the
        // keyboard, so the door must not wait behind the card). A state-change
        // close leaves focus alone: the editor already has the keyboard.
        if let Some(menu) = self.insert_menu.clone() {
            if self.section == Section::Notes
                && self.insert_menu_current(&menu, cx)
                && !self.overlay_owns_screen()
            {
                root = root.child(self.render_insert_menu(cx, menu));
            } else {
                self.insert_menu = None;
            }
        }
        if let Some(menu) = self.image_menu.clone() {
            if self.image_menu_current(&menu, cx) && !self.overlay_owns_screen() {
                root = root.child(self.render_image_menu(cx, menu));
            } else {
                self.image_menu = None;
            }
        }
        if let Some(prompt) = self.prompt.clone() {
            root = root.child(self.render_prompt(window, cx, prompt));
        }
        if self.folder_picker.is_some() {
            root = root.child(self.render_folder_picker(window, cx));
        }
        if self.trash_open {
            root = root.child(self.render_trash_dialog(cx));
        }
        if self.recovery_open {
            root = root.child(self.render_recovery_card(cx));
        }
        if self.shortcut_open {
            root = root.child(self.render_shortcuts(cx));
        }
        if self.palette_open {
            root = root.child(self.render_palette(window, cx));
        }
        if self.command_palette_open {
            root = root.child(self.render_command_palette(window, cx));
        }
        if self.search_results_open {
            root = root.child(self.render_search_results(window, cx));
        }
        if self.about_license_open {
            let editor = self.about_license.get_or_insert_with(|| {
                warpui_kit_markdown::read_only_document(
                    crate::ui::about::LICENSE.into(),
                    window,
                    cx,
                )
            });
            let body = warpui_kit_markdown::render_read_only_document_in_card(editor, cx);
            root = root.child(warpui_kit_core::about::license_dialog(
                "about-license",
                "GNU General Public License v3.0",
                body,
                cx.listener(|this, _, window, cx| {
                    this.about_license_open = false;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            ));
        }
        if self.asset_preview.is_some() {
            root = root.child(self.render_asset_preview(cx));
        }
        // With a card up, the toast layer paints after it: an error raised
        // from a dialog that stays open must show above its scrim, and its
        // Undo stays clickable instead of sitting under an occluding card.
        if modal_layer && let Some(toasts) = self.render_toasts(cx) {
            root = root.child(toasts);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::palette::{PaletteItem, fuzzy_score, order_palette_items};
    use super::titlebar::match_ranges;
    use super::util::{map_caret, rewrite_links_in_text, splice_links};
    use std::path::PathBuf;

    #[test]
    fn the_shortcut_sheet_carries_the_tree_editor_and_writing_groups() {
        let groups = super::shortcut_groups();
        assert_eq!(groups.len(), 3, "the three groups the handlers serve");
        assert_eq!(groups[0].title.as_ref(), "Tree");
        assert_eq!(groups[1].title.as_ref(), "Editor");
        assert_eq!(groups[2].title.as_ref(), "Writing");
        for group in &groups {
            let mut seen = std::collections::HashSet::new();
            for (keys, label) in &group.rows {
                assert!(!keys.is_empty(), "{}: a row needs a key", group.title);
                assert!(!label.is_empty(), "{}: {keys} needs a label", group.title);
                assert!(
                    seen.insert(keys.to_string()),
                    "{} repeats {keys}",
                    group.title
                );
            }
        }
        let keys = |group: usize| {
            groups[group]
                .rows
                .iter()
                .map(|(keys, _)| keys.to_string())
                .collect::<Vec<_>>()
        };
        let tree = keys(0);
        // Tab is the tree's pane move; arrows stay the tree's own.
        assert!(tree.iter().any(|key| key == "Tab"));
        assert!(tree.iter().any(|key| key == "Left / Right"));
        // The editor keeps Tab/Shift+Tab, so Ctrl+Shift+E is the way back.
        let editor = keys(1);
        assert!(editor.iter().any(|key| key == "Ctrl+Shift+Tab"));
        assert!(editor.iter().any(|key| key == "? / Ctrl+/"));
        assert!(editor.iter().any(|key| key == "Ctrl+F"));
        assert!(editor.iter().any(|key| key == "Ctrl+Shift+P"));
        // Search is the shift chord here: the plain Ctrl+K is the editor's
        // InsertLink, which the Writing group names instead.
        assert!(editor.iter().any(|key| key == "Ctrl+Shift+K"));
        assert!(!editor.iter().any(|key| key == "Ctrl+K"));
        // The undo for Ctrl+W: closing a tab is only cheap to try because the
        // strip can take it back.
        assert!(editor.iter().any(|key| key == "Ctrl+W"));
        assert!(editor.iter().any(|key| key == "Ctrl+Shift+T"));
        let writing = keys(2);
        assert!(writing.iter().any(|key| key == "Ctrl+K"));
        assert!(writing.iter().any(|key| key == "Tab / Shift+Tab"));
    }

    #[test]
    fn quick_open_orders_pinned_then_recent_then_the_rest() {
        let item = |relative: &str| PaletteItem {
            path: PathBuf::from(relative),
            title: relative.to_string(),
            relative: relative.to_string(),
        };
        let ordered = order_palette_items(
            vec![item("a.md"), item("b.md"), item("c.md"), item("d.md")],
            &["c.md".to_string()],
            &[
                "b.md".to_string(),
                "c.md".to_string(),
                "missing.md".to_string(),
            ],
        );
        let relatives: Vec<&str> = ordered.iter().map(|item| item.relative.as_str()).collect();
        assert_eq!(
            relatives,
            vec!["c.md", "b.md", "a.md", "d.md"],
            "pinned first, then recent, then the rest; c.md appears once"
        );
    }

    #[test]
    fn fuzzy_score_prefers_prefix_and_boundary_matches() {
        let exact = fuzzy_score("note", "note.md").unwrap();
        let mid = fuzzy_score("note", "denote.md").unwrap();
        assert!(exact > mid, "a prefix outranks a mid-word hit");
        assert!(fuzzy_score("pn", "projects/note.md").is_some());
        assert!(fuzzy_score("NOTE", "projects/note.md").is_some());
        assert!(fuzzy_score("zzz", "projects/note.md").is_none());
    }

    #[test]
    fn the_scorer_reports_the_spans_it_matched() {
        let (_, spans) =
            super::palette::fuzzy_score_spans("task", "task.md").expect("a prefix match");
        assert_eq!(
            spans,
            vec![0..4],
            "a contiguous match is one marked run, not four"
        );
        assert_eq!(&"task.md"[spans[0].clone()], "task", "the span's own bytes");

        // a scattered subsequence marks each matched character separately, so
        // the row shows why "pn" found "projects/note.md"
        let (_, scattered) = super::palette::fuzzy_score_spans("pn", "projects/note.md")
            .expect("a subsequence match");
        let marked: Vec<&str> = scattered
            .iter()
            .map(|span| &"projects/note.md"[span.clone()])
            .collect();
        assert_eq!(marked, vec!["p", "n"]);

        // the empty query marks nothing, and a miss reports nothing at all
        assert_eq!(
            super::palette::fuzzy_score_spans("", "task.md").map(|(_, spans)| spans),
            Some(Vec::new())
        );
        assert!(super::palette::fuzzy_score_spans("zzz", "task.md").is_none());
    }

    #[test]
    fn outline_headings_carry_their_byte_offsets() {
        let headings = super::editor::headings_for("# Note\n\n## Section\n");
        assert_eq!(headings[0].label, "Note");
        assert_eq!(headings[0].byte, 2);
        assert_eq!(headings[1].level, 2);
        assert_eq!(
            &"# Note\n\n## Section\n"[headings[1].byte..][..7],
            "Section"
        );
    }

    /// The link pass reads the parser's objects and splices only the target
    /// text: an alias, a heading suffix and the sentence around it survive.
    #[test]
    fn a_rename_rewrites_only_the_link_target() {
        let stems: std::collections::HashSet<String> =
            ["alpha", "beta"].into_iter().map(str::to_string).collect();
        let text = "See [[alpha]] and [[alpha|the first]] and [[alpha#Notes]]. \n\
                    Also [[alpha ^block]] and [[ALPHA]].\n";
        let (rewritten, count) = rewrite_links_in_text(text, "alpha", "gamma", false, &stems);
        assert_eq!(count, 5, "every spelling of the old name");
        assert_eq!(
            rewritten,
            "See [[gamma]] and [[gamma|the first]] and [[gamma#Notes]]. \n\
             Also [[gamma ^block]] and [[gamma]].\n"
        );
    }

    /// A target the editor cannot resolve is not a link to the renamed note:
    /// the pass leaves it exactly as the author wrote it.
    #[test]
    fn a_link_that_already_fails_to_resolve_is_left_alone() {
        let stems: std::collections::HashSet<String> =
            ["alpha"].into_iter().map(str::to_string).collect();
        let (rewritten, count) = rewrite_links_in_text(
            "[[missing]] and [[alphabet]]",
            "alpha",
            "gamma",
            false,
            &stems,
        );
        assert_eq!(count, 0);
        assert_eq!(rewritten, "[[missing]] and [[alphabet]]");
    }

    /// A path-qualified link keeps its folder part; renaming the folder moves
    /// the links that named a note inside it.
    #[test]
    fn a_folder_rename_moves_the_prefix_of_the_links_under_it() {
        let stems: std::collections::HashSet<String> =
            ["alpha", "plan"].into_iter().map(str::to_string).collect();
        let (rewritten, count) =
            rewrite_links_in_text("[[alpha/plan]] and [[plan]]", "alpha", "beta", true, &stems);
        assert_eq!(count, 1);
        assert_eq!(rewritten, "[[beta/plan]] and [[plan]]");
        let (rewritten, count) = rewrite_links_in_text(
            "[[alpha/plan]]",
            "alpha/plan",
            "alpha/roadmap",
            false,
            &stems,
        );
        assert_eq!(count, 1);
        assert_eq!(rewritten, "[[alpha/roadmap]]");
    }

    /// The caret follows the splices it sits after, and lands at the end of a
    /// target it sat inside — the editor clamps the rest.
    #[test]
    fn the_caret_survives_a_link_rewrite() {
        let edits = vec![(4..9, "gamma".to_string())];
        assert_eq!(super::util::map_caret(3, &edits), 3);
        assert_eq!(map_caret(6, &edits), 9);
        assert_eq!(map_caret(12, &edits), 12);
        assert_eq!(
            splice_links("[[alpha]]!", &[(2..7, "gamma".to_string())]),
            "[[gamma]]!"
        );
    }

    #[test]
    fn search_highlight_ranges_cover_every_match() {
        assert_eq!(
            match_ranges("a needle and needle", "needle"),
            vec![2..8, 13..19]
        );
        assert!(match_ranges("no match", "needle").is_empty());
        assert!(
            match_ranges("İstanbul", "i").is_empty(),
            "unsafe offsets are dropped"
        );
    }
}
