//! The Notes window: the shell's rail, note tree list and one live editor in
//! the detail pane. Per-repo markdown notes — Markdown renders in place while
//! typing: source syntax stays hidden until the caret touches it, task
//! checkboxes toggle on click, Enter continues lists, links open, and the
//! format bar drives the pure markdown editing ops. Dirty in-memory buffers
//! survive navigation, and search is capped.

use crate::notes_store as notes_core;
use crate::templates;
use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use crate::ui::settings::SettingsSection;
use crate::ui_prefs::UiPrefs;
use gpui::prelude::*;
use gpui::{
    App, Context, Entity, Focusable as _, FontWeight, MouseButton, Pixels, ScrollEvent,
    ScrollHandle, ScrollStrategy, SharedString, UniformListScrollHandle, WeakEntity, Window,
    WindowControlArea, anchored, canvas, div, point, px, uniform_list,
};
use gpui_kit::component::input::{InputEvent, InputState};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use warpui_kit_core::{about, list_nav, motion, pane_nav, shell};
use warpui_kit_markdown::live::{InlineObjectKind, LiveLineKind};
use warpui_kit_markdown::{
    LiveEditor, LiveEditorEvent, LiveEditorState, apply, note_key, parse_document,
};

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

/// What the list pane shows: the whole tree, or just the pinned notes. Per
/// window, like the tree cursor — two windows do not fight over one scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListScope {
    All,
    Pinned,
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

/// One live job in the title bar's running panel, worded for display. The
/// chip shows the only job's title when one runs; the panel lists every job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunningJob {
    /// Stable id for the row (also the probe selector): "search", "backlinks"
    /// or "about".
    pub key: String,
    /// The one-line phrase, e.g. "Searching" or "Scanning notes".
    pub title: String,
    /// The finer line under the title: what the job walks.
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoticeKind {
    Info,
    Error,
}

#[derive(Clone)]
struct Notice {
    kind: NoticeKind,
    text: String,
    expires: std::time::Instant,
    action: Option<NoticeAction>,
    /// A counter that moves with every new toast: the entrance animation keys
    /// on it, so a second toast plays its own entrance instead of inheriting
    /// the first one's finished animation (which reads as "no animation").
    seq: u64,
}

#[derive(Clone)]
enum NoticeAction {
    UndoTrash {
        entry: crate::trash::TrashEntry,
        reopen: Option<PathBuf>,
    },
    /// The whole Trash was emptied: the toast puts the parked batch back.
    UndoEmptyTrash { batch: crate::trash::EmptiedBatch },
}

/// An info toast leaves on its own; an error stays longer and carries a close.
fn notice_ttl(kind: NoticeKind) -> std::time::Duration {
    std::time::Duration::from_secs(match kind {
        NoticeKind::Info => 4,
        NoticeKind::Error => 8,
    })
}

/// Tooltips always show in the standalone window (DevTools gates its own
/// embedded surfaces by a setting; this app has none).
/// One tree row: fixed, so `uniform_list` can size the whole list.
pub const TREE_ROW_HEIGHT: f32 = 44.;

/// The title bar's search field: the design's `min(460px, 36vw)` measure,
/// fixed so the popup under it can line up with its edges.
const SEARCH_W: f32 = 460.;

/// How many results the popup lists before it says how many are left. A popup
/// is a glance; the tree is the way to everything.
const SEARCH_POPUP_ROWS: usize = 8;

/// The full results view is a list, but a 2000-hit store must not lay out
/// every row at once.
const SEARCH_RESULTS_ROWS: usize = 200;

/// The backlinks scan's cap. A note linked from thousands of notes is a hub,
/// not a page a list can show; the panel says so rather than clipping silently.
const BACKLINK_CAP: usize = 200;

/// The full results head's word when a search cap cut the answer short: one
/// short line, because a capped result that says nothing reads as "this is
/// the whole store".
const CAPPED_SEARCH_LINE: &str = "Search capped: some notes were not read.";

/// The rows the resting quick-open card shows: pinned and recent first, the
/// rest of the store behind a typed query. Twelve stays here on purpose — a
/// resting card is a glance at what you touched last, and the tree is the way
/// through everything. A typed query has no cap: that is where a user is
/// looking for one specific note, so every match has to be reachable.
const PALETTE_RESTING_ROWS: usize = 12;

/// How many quick-open rows fit on screen at once. The typed list holds every
/// match and scrolls; the selection keeps its row in view.
const PALETTE_VISIBLE_ROWS: usize = 10;

/// How many folder-picker rows fit on screen at once. The picker lists every
/// folder of the scope and scrolls; the selection keeps its row in view.
const FOLDER_PICKER_VISIBLE_ROWS: usize = 10;

/// One folder-picker row's height. Unlike a quick-open row it draws one line
/// (the store-relative path), so the height is one text line plus the same
/// slack the palette row needs to keep the line inside its measured box.
const FOLDER_PICKER_ROW_PAD: f32 = 8.;

/// The folder-picker row's height, `scaled` with the app's text size so the
/// list's uniform-row maths and the drawn row cannot disagree.
pub fn folder_picker_row_height() -> f32 {
    theme::scaled(warpui_kit_core::fonts::font_body() * 1.6 + FOLDER_PICKER_ROW_PAD)
}

/// One quick-open row: the title over its store-relative path, two lines, so
/// `uniform_list` can size the whole list from one measured row.
///
/// Every row is laid out into exactly this height. The text style carries no
/// explicit line height, so a `StyledText` measures taller than its font size
/// (ascent + descent + leading); the padding has to cover that difference or
/// the rows overlap — the title of one drawn over the path of the next.
/// `PALETTE_ROW_PAD` is the slack that keeps the two lines inside the row.
const PALETTE_ROW_PAD: f32 = 14.;

/// The quick-open row's height: both text lines at their natural leading plus
/// the slack above. `scaled` so it follows the app's text-size setting.
pub fn palette_row_height() -> f32 {
    theme::scaled(
        warpui_kit_core::fonts::font_body() * 1.6
            + warpui_kit_core::fonts::font_meta() * 1.6
            + PALETTE_ROW_PAD,
    )
}

/// The popup head's shorter form: the popup is one line wide, and its head
/// already carries the hit count.
const CAPPED_SEARCH_WORD: &str = "some notes not read";

const SHOW_TOOLTIPS: bool = true;

/// How many closed tabs one window remembers for `Ctrl+Shift+T`. Ten is a
/// working session's worth of "oops", not a second history: the stack is a
/// small undo for the tab strip, and the oldest entry falling off the bottom is
/// what keeps it from growing without end in a window left open for days.
const CLOSED_TAB_CAP: usize = 10;

/// The tree group: cursor moves, file actions and the list toggle.
const TREE_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Shift+E", "Focus the tree"),
    ("Up / Down", "Move the tree cursor"),
    ("Home / End", "First / last row"),
    ("Left / Right", "Collapse / expand"),
    ("Tab", "Focus the editor"),
    ("Enter", "Open the selected entry"),
    ("F2", "Rename"),
    ("Delete / Backspace", "Move to Trash"),
    ("Ctrl+D", "Duplicate"),
    ("Shift+F10", "Row actions menu"),
    ("Ctrl+N", "New note"),
    ("Ctrl+\\", "Toggle the list"),
];

/// The editor group: quick open, tabs and history, search, and the note
/// itself. The editor keeps `Tab`/`Shift+Tab` for indent/outdent, so the way
/// back to the tree is `Ctrl+Shift+E`. `Ctrl+Shift+K` is the search chord
/// that works with the caret in a note: the editor's own key context binds
/// `Ctrl+K` to InsertLink, and a binding wins over the page's key handler, so
/// the plain chord cannot reach the search field from there.
const EDITOR_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+P", "Quick open"),
    ("Ctrl+Shift+K", "Search notes"),
    ("Ctrl+Shift+F", "Full search results"),
    ("Ctrl+Shift+B", "Outline and links"),
    ("Ctrl+F", "Find in note"),
    ("Ctrl+S", "Save now"),
    ("Ctrl+W", "Close the active tab"),
    ("Ctrl+Shift+T", "Reopen the last closed tab"),
    ("Ctrl+Tab", "Next tab"),
    ("Ctrl+Shift+Tab", "Previous tab"),
    ("Ctrl+1…9", "Jump to a tab"),
    ("Alt+Left / Right", "Back / forward"),
    ("Ctrl+,", "Settings"),
    ("Esc", "Close the open layer"),
    ("? / Ctrl+/", "This cheat sheet"),
];

/// The editor's own keys, live in the note: the markdown shortcuts the kit
/// binds in the editor's key context, plus the indent pair. The sheet lists
/// them here because they are the map a writer reaches for, and because the
/// plain `Ctrl+K` row above is taken by InsertLink — a sheet that hid them
/// would tell the user the wrong story about the keys they just pressed.
const WRITING_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+B", "Bold"),
    ("Ctrl+I", "Italic"),
    ("Ctrl+K", "Insert link"),
    ("Ctrl+L", "Toggle task"),
    ("Ctrl+D", "Delete line"),
    ("Ctrl+Shift+Z", "Redo"),
    ("Tab / Shift+Tab", "Indent / outdent"),
];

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

/// What the status bar counts over the open note. Computed once per document
/// revision, not once per frame: the scan is the length of the note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TextStats {
    words: usize,
    chars: usize,
    lines: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKind {
    Rename,
    NewFolder,
}

impl PromptKind {
    fn title(self) -> &'static str {
        match self {
            PromptKind::Rename => "Rename",
            PromptKind::NewFolder => "New folder",
        }
    }

    fn confirm(self) -> &'static str {
        match self {
            PromptKind::Rename => "Rename",
            PromptKind::NewFolder => "Create folder",
        }
    }
}

#[derive(Clone)]
struct PromptState {
    kind: PromptKind,
    target: PathBuf,
}

#[derive(Clone)]
struct RowMenu {
    path: PathBuf,
    is_folder: bool,
    x: f32,
    y: f32,
}

/// The "Move to folder…" card: the entry being moved, and the scope folder
/// whose descendants it may move into. Its rows are the folders of the tree
/// already in hand, so the card never re-walks the store to fill itself.
#[derive(Clone)]
struct FolderPicker {
    /// The note or folder the row menu asked to move.
    target: PathBuf,
    /// The scope root: the rows are its folders, and it is the entry's
    /// ancestor, so "move back to the top" is a row like any other.
    scope: PathBuf,
}

/// The tab strip's right-click menu, anchored at the pointer on one tab.
#[derive(Clone, Copy)]
struct TabMenu {
    index: usize,
    x: f32,
    y: f32,
}

/// The template picker the row menu's "New from template…" opens: a second
/// card over the same anchor, because the kit's menu row has no submenu.
#[derive(Clone, Copy)]
struct TemplateMenu {
    x: f32,
    y: f32,
}

/// The list head's `+` menu: the two ways to start a note from wherever the
/// list is scoped, anchored at the button. It is not a row menu — there is no
/// row under it — so it carries only the create verbs.
#[derive(Clone, Copy)]
struct CreateMenu {
    x: f32,
    y: f32,
}

#[derive(Clone, Debug)]
struct PaletteItem {
    path: PathBuf,
    title: String,
    relative: String,
}

/// One drawn quick-open row: the note, and the byte ranges of its title and
/// store-relative path that `fuzzy_score_spans` matched. The ranges come from
/// the same walk that ranked the row, so the mark cannot disagree with the
/// order — and an empty query simply marks nothing.
#[derive(Clone, Debug)]
struct PaletteRow {
    item: PaletteItem,
    title_spans: Vec<std::ops::Range<usize>>,
    relative_spans: Vec<std::ops::Range<usize>>,
}

impl PaletteRow {
    fn unmarked(item: PaletteItem) -> Self {
        Self {
            item,
            title_spans: Vec::new(),
            relative_spans: Vec::new(),
        }
    }

    /// The row's two lines with their match ranges marked, in the same
    /// `StyledText` shape `highlighted_excerpt` uses for full-text hits.
    fn marked_text(
        window: &mut Window,
        text: &str,
        spans: &[std::ops::Range<usize>],
        size: f32,
        color: gpui::Rgba,
    ) -> gpui::AnyElement {
        let mut style = window.text_style();
        style.font_size = gpui::AbsoluteLength::Pixels(px(size));
        style.color = color.into();
        // the row is a fixed height: a long path truncates instead of
        // wrapping the list's uniform-row maths
        style.white_space = gpui::WhiteSpace::Nowrap;
        style.text_overflow = Some(gpui::TextOverflow::Truncate("…".into()));
        let highlight = gpui::HighlightStyle {
            background_color: Some(theme::accent_soft().into()),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let highlights: Vec<_> = spans
            .iter()
            .cloned()
            .map(|span| (span, highlight))
            .collect();
        gpui::StyledText::new(text.to_string())
            .with_default_highlights(&style, highlights)
            .into_any_element()
    }
}

#[derive(Clone, Debug)]
struct OpenTab {
    path: PathBuf,
    saved_text: String,
    saved_meta: Option<notes_core::FileMeta>,
    conflict: bool,
    /// VS Code's preview tab: a single click in the list lands here and the
    /// next single click takes the slot over. Opening the tab deliberately
    /// (double click, menu, link, launch) keeps it.
    preview: bool,
    /// The caret this tab was left with, as a byte offset into the note. A
    /// tab switch reloads the document through `set_value`, which parks the
    /// selection at the note start, so the caret is captured on the way out
    /// and put back afterwards. Only the caret travels: `set_value` also
    /// clears the undo stack and returns the viewport to the top, and the kit
    /// exposes no scroll setter, so a tab comes back at its caret rather than
    /// at its pixel scroll or its history (the roadmap's D5 decision).
    caret: usize,
}

/// How an open lands in the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenMode {
    /// A single click in the note list: a preview tab, replaced by the next
    /// single click unless it was kept.
    Preview,
    /// Navigation — quick open, search, a link, history, a launch: it takes
    /// the active tab's slot, the app's one-tab-at-a-time behavior.
    Reuse,
    /// A deliberate new tab: appended after the others, permanently.
    New,
}

/// One tab's strip state, read out before the borrow of `self` ends.
struct TabChip {
    title: String,
    active: bool,
    dirty: bool,
    preview: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContextTab {
    Outline,
    Links,
}

#[derive(Clone, Debug)]
struct Heading {
    level: u8,
    label: String,
    byte: usize,
}

#[derive(Clone, Debug)]
struct Backlink {
    path: PathBuf,
    title: String,
    relative: String,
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
    /// The window root's focus, so global keys work before a note is open.
    page_focus: gpui::FocusHandle,
    /// The settings pane's scroll handle, same job as `tree_scroll`.
    pub(crate) settings_scroll: ScrollHandle,
    /// The loaded tree behind an `Arc`: every editor keystroke re-renders the
    /// page, and the rebuild must not deep-clone the whole tree per frame.
    /// `Arc` rather than `Rc` because the walk itself runs on the background
    /// executor.
    tree: Arc<Vec<Arc<notes_core::NotesTreeItem>>>,
    /// Every note path in `tree`, flattened once when the tree is replaced.
    /// The head's counts and the pinned rows ask this instead of re-walking
    /// the tree per frame.
    note_paths: Arc<Vec<PathBuf>>,
    /// How many notes each folder holds, at any depth, counted once with the
    /// tree. A folder band prints this on every frame, and the recursive
    /// count over a 2000-note folder is the length of the store.
    folder_counts: Arc<HashMap<PathBuf, usize>>,
    tree_loaded_for: Option<PathBuf>,
    /// Bumped by every activation/titlebar refresh, so only the last walk's
    /// answer is installed and a scope change meanwhile drops the older one.
    refresh_generation: u32,
    /// The tree changed: the editor's wikilinks need the new note names.
    note_names_stale: bool,
    expanded: std::collections::HashSet<PathBuf>,
    open_note: Option<PathBuf>,
    /// Per-window tabs. The active tab mirrors `open_note`, `saved_text`,
    /// `saved_meta` and `conflict`; the others keep their own baseline.
    open_tabs: Vec<OpenTab>,
    active_tab: usize,
    /// The paths of the tabs this window closed, newest first, capped at
    /// `CLOSED_TAB_CAP` — what `Ctrl+Shift+T` reopens. Paths only: the text
    /// belongs to the tab that closed, and a reopened note reads the disk fresh,
    /// so an edit made meanwhile is not quietly overwritten with a stale buffer.
    /// Per window and never persisted: the app deliberately does not restore a
    /// tab set across launches (roadmap D1), so one window's closed tab is not
    /// another window's.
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
    /// The head's "Edited 5m" label and when it was read: a `stat` syscall
    /// per frame is not worth a string that changes once a minute.
    age_cache: Option<(PathBuf, String, std::time::Instant)>,
    /// The title bar search field's painted box (x, width), captured during
    /// paint: the results popup hangs off it, and the field is not at the
    /// window's centre (the brand and app links sit to its left).
    search_field_box: Rc<Cell<Option<(f32, f32)>>>,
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
    /// The row waiting on its second Delete. The card is the modal here, so
    /// its own toast would draw under the scrim; a confirm in the row is the
    /// surface the user can actually reach.
    recovery_confirm: Option<PathBuf>,
    /// Empty Trash is armed, not done: the first press only asks. The confirm
    /// is this bool, and it is cleared by the second press, Escape, a press
    /// elsewhere in the card, and the card's own close paths, so a reopened
    /// card never inherits an old arm.
    trash_empty_armed: bool,
    /// Ctrl+P quick open over the whole store.
    palette_open: bool,
    /// Bumped by every open, so a walk that lands after the card closed (or
    /// reopened) is dropped instead of filling the wrong list.
    palette_generation: u32,
    palette_input: Entity<InputState>,
    palette_items: Vec<PaletteItem>,
    palette_selected: usize,
    /// The typed list's scroll handle: the card keeps the selection's row in
    /// view, so a match past the twelfth is reachable by keyboard alone.
    palette_scroll: UniformListScrollHandle,
    /// The transient toast: save/create/delete outcomes, bottom right.
    notice: Option<Notice>,
    /// The next toast's sequence number.
    notice_seq: u64,
    /// A left press landed on the titlebar background; the first move turns
    /// it into a window drag (Linux/macOS — Windows uses the HTCAPTION path).
    titlebar_should_move: bool,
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
        let _ = std::fs::create_dir_all(&store_root);
        // `--store` wins for this window, and is remembered for the next bare
        // launch too: Warp Station passes its own notes_store_path on every
        // big-screen launch, so writing it here changes nothing for that
        // door, while a standalone window (a desktop entry, a terminal) no
        // longer falls back to ~/notes after one `--store`. Only a directory
        // that exists is remembered — a typo in a shortcut must not silently
        // repoint every later launch.
        if launched_store.is_some()
            && store_root.is_dir()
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
                LiveEditorEvent::Change => this.schedule_autosave(cx),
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
            page_focus: cx.focus_handle(),
            settings_scroll: ScrollHandle::default(),
            tree: Arc::new(Vec::new()),
            note_paths: Arc::new(Vec::new()),
            folder_counts: Arc::new(HashMap::new()),
            tree_loaded_for: None,
            refresh_generation: 0,
            note_names_stale: true,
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
            age_cache: None,
            search_field_box: Rc::new(Cell::new(None)),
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
            trash_open: false,
            trash_focus: cx.focus_handle(),
            recovery_open: false,
            recovery_focus: cx.focus_handle(),
            recovery_preview: None,
            recovery_confirm: None,
            trash_empty_armed: false,
            palette_open: false,
            palette_generation: 0,
            palette_input,
            palette_items: Vec::new(),
            palette_selected: 0,
            palette_scroll: UniformListScrollHandle::default(),
            notice: None,
            notice_seq: 0,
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
        // --note: the requested note opens right away, tree expanded to it.
        // Contained like every other store path — a stray --note must not
        // reach (or on save, overwrite) a file outside the store.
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
            this.flush_saves(cx);
            async {}
        })
        .detach();
        // a window that comes back from another app must see notes created or
        // removed outside it, and an externally edited open note must not be
        // overwritten by the next autosave
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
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

    fn notes_root(&self) -> Option<PathBuf> {
        // the pinned scope decides — repo-scoped when launch or the up button
        // set one, whole-store otherwise
        match &self.notes_scope {
            Some(repo) => Some(notes_core::repo_notes_root(&self.store_root, repo)),
            None => Some(self.store_root.clone()),
        }
    }

    /// Expands the tree folders down to `path`, so a note reached without the
    /// tree (a launch argument, a link) still shows where it lives.
    fn expand_to(&mut self, path: &Path) {
        let root = self.notes_root();
        for parent in path.ancestors().skip(1) {
            if let Some(root) = &root
                && parent.starts_with(root)
            {
                self.expanded.insert(parent.to_path_buf());
            }
            if parent.parent().is_none() {
                break;
            }
        }
    }

    /// Stores the tree's expanded folders in the prefs, relative to the store
    /// root so a moved store keeps them.
    fn remember_expanded(&mut self) {
        self.prefs.expanded = self
            .expanded
            .iter()
            .filter_map(|path| path.strip_prefix(&self.store_root).ok())
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .collect();
        self.prefs.save();
    }

    fn reload_tree(&mut self) {
        if let Some(root) = self.notes_root() {
            // keyed by PathBuf: to_str() collapses non-UTF-8 roots to "" and
            // would re-walk the tree every frame
            if self.tree_loaded_for.as_ref() != Some(&root) {
                let tree = notes_core::load_tree(&root);
                self.adopt_tree(root, tree);
            }
        } else {
            self.adopt_tree_empty();
        }
    }

    /// Installs a freshly walked tree: the rows, the flat note paths the head
    /// counts without re-walking, and the wikilink names the editor needs.
    fn adopt_tree(&mut self, root: PathBuf, tree: Vec<Arc<notes_core::NotesTreeItem>>) {
        let mut paths = Vec::new();
        collect_tree_paths(&tree, &mut paths);
        let mut folder_counts = HashMap::new();
        collect_folder_counts(&tree, &mut folder_counts);
        self.tree = Arc::new(tree);
        self.note_paths = Arc::new(paths);
        self.folder_counts = Arc::new(folder_counts);
        self.tree_loaded_for = Some(root);
        self.note_names_stale = true;
    }

    fn adopt_tree_empty(&mut self) {
        self.tree = Arc::new(Vec::new());
        self.note_paths = Arc::new(Vec::new());
        self.folder_counts = Arc::new(HashMap::new());
        self.tree_loaded_for = None;
        self.note_names_stale = true;
    }

    /// Reloads the tree after a create or delete, whatever the scope.
    fn refresh_tree(&mut self, root: &Path) {
        self.adopt_tree(root.to_path_buf(), notes_core::load_tree(root));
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
    fn poll_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the file dialog (or any modal card) is not a moment to swap the
        // tree under the pointer
        if self.prompt.is_some()
            || self.palette_open
            || self.trash_open
            || self.recovery_open
            || self.shortcut_open
            || self.search_results_open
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
    fn save_pending(&self, cx: &Context<Self>) -> bool {
        if self.conflict || self.open_note.is_none() {
            return false;
        }
        self.editor.read(cx).value().as_ref() != self.saved_text.as_str()
    }

    fn refresh_from_disk_inner(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        quiet: bool,
    ) {
        let Some(root) = self.notes_root() else {
            return;
        };
        self.refresh_generation += 1;
        let generation = self.refresh_generation;
        let walk_root = root.clone();
        cx.spawn(async move |this, cx| {
            let tree = cx
                .background_executor()
                .spawn(async move { notes_core::load_tree(&walk_root) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                if this.refresh_generation == generation {
                    // the scope can have moved while the walk ran; a tree
                    // walked for another root is not installed
                    let scoped = this.notes_root().as_ref() == Some(&root);
                    // a quiet poll installs only a tree that actually moved:
                    // the walked names, folders and stamps are what the rows
                    // draw, so an unchanged store must not repaint
                    if scoped && (!quiet || !same_tree(&this.tree, &tree)) {
                        this.adopt_tree(root, tree);
                        cx.notify();
                    }
                }
            });
        })
        .detach();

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
                    match notes_core::read_note(&path) {
                        Ok(text) => {
                            self.saved_text = text.clone();
                            self.saved_meta = Some(meta);
                            self.dirty.remove(&path);
                            self.conflicts.remove(&path);
                            self.conflict = false;
                            self.editor
                                .update(cx, |state, cx| state.set_value(text, window, cx));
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

    fn set_note_window_title(&self, window: &mut Window) {
        window.set_window_title(&self.note_window_title());
    }

    /// The OS title, in the family's order: what runs, else the open note's
    /// name, else the app alone. Activity leads so a truncated taskbar label
    /// still carries it, and it goes through the kit formatter so the wording
    /// cannot drift from every other suite app.
    fn note_window_title(&self) -> String {
        match self.activity() {
            Some(activity) => {
                warpui_kit_core::activity::activity_title("Warp Notes", Some(&activity))
            }
            None => self
                .open_note
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| format!("{} — Warp Notes", name.to_string_lossy()))
                .unwrap_or_else(|| "Warp Notes".to_string()),
        }
    }

    /// Every live background job, in a fixed order: the store search, the
    /// backlinks scan, the About probe. The title bar's chip counts this list
    /// and its panel draws it; one caller owns both so the count and the rows
    /// can never disagree.
    pub(crate) fn running_jobs(&self) -> Vec<RunningJob> {
        let mut jobs = Vec::new();
        if self.search_running {
            jobs.push(RunningJob {
                key: "search".into(),
                title: "Searching".into(),
                detail: Some(
                    if self.search_all_notes {
                        "Every note in the store"
                    } else {
                        "This repository's notes"
                    }
                    .into(),
                ),
            });
        }
        if self.backlinks_building {
            jobs.push(RunningJob {
                key: "backlinks".into(),
                title: "Scanning notes".into(),
                detail: Some("Notes that link to the open one".into()),
            });
        }
        if self.about_scanning {
            jobs.push(RunningJob {
                key: "about".into(),
                title: "Probing".into(),
                detail: Some("The installed suite members".into()),
            });
        }
        jobs
    }

    /// What the title bar says when work runs, from the same list the running
    /// panel draws. An idle window invents no work: the title falls back to
    /// the open note's name.
    pub(crate) fn activity(&self) -> Option<String> {
        match self.running_jobs().as_slice() {
            [] => None,
            [job] => Some(job.title.clone()),
            jobs => Some(format!("{} running", jobs.len())),
        }
    }

    pub(crate) fn open_note(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_note_inner(path, window, cx, OpenMode::Reuse, true);
    }

    /// A single click in the note list: the tab is a preview the next click
    /// may take over.
    fn open_note_preview(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_note_inner(path, window, cx, OpenMode::Preview, true);
    }

    fn open_note_new_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_note_inner(path, window, cx, OpenMode::New, true);
    }

    /// Opens a note in the current tab (or in a new one), records history and
    /// keeps the tab list coherent. A path already open activates its tab.
    fn open_note_inner(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        mode: OpenMode,
        record_history: bool,
    ) {
        self.tab_menu = None;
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
            return;
        }
        self.save_for_navigation(cx);
        let baseline = match notes_core::read_note(&path) {
            Ok(text) => text,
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
        let meta = notes_core::note_meta(&path);
        let conflict = self.conflicts.contains(&path);
        let tab = OpenTab {
            path: path.clone(),
            saved_text: baseline.clone(),
            saved_meta: meta,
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
        self.remember_open_state(path, baseline, content, meta, conflict, window, cx);
        if record_history {
            self.push_history(self.open_note.clone().unwrap_or_default());
        }
        cx.notify();
    }

    /// A double click on a tab keeps it: it stops being the slot a single
    /// click takes over.
    fn keep_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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
    fn remember_open_state(
        &mut self,
        path: PathBuf,
        baseline: String,
        content: String,
        meta: Option<notes_core::FileMeta>,
        conflict: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.tree_cursor = Some(path.clone());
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
    fn save_for_navigation(&mut self, cx: &mut Context<Self>) {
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

    fn sync_active_tab(&mut self) {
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

    /// Remembers where the reader left the caret in the outgoing tab. Every
    /// way out of a tab runs through `save_for_navigation`, so this is the
    /// one capture point: a switch, a close, a history walk, or the preview
    /// slot being taken over.
    fn capture_active_tab_caret(&mut self, cx: &gpui::App) {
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
    fn restore_active_tab_caret(&mut self, caret: usize, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_selected_range(caret..caret, cx));
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        if index >= self.open_tabs.len() || index == self.active_tab {
            return;
        }
        self.save_for_navigation(cx);
        self.active_tab = index;
        self.load_active_tab(window, cx);
        cx.notify();
    }

    fn load_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.open_tabs.get(self.active_tab).cloned() else {
            return;
        };
        let disk = notes_core::note_meta(&tab.path);
        let mut baseline = tab.saved_text.clone();
        let mut meta = tab.saved_meta;
        let mut conflict = tab.conflict;
        let mut content = self
            .dirty
            .get(&tab.path)
            .cloned()
            .unwrap_or_else(|| baseline.clone());
        // A clean inactive tab follows an external edit when it comes back.
        if !self.dirty.contains_key(&tab.path)
            && disk != meta
            && let Ok(text) = notes_core::read_note(&tab.path)
        {
            baseline = text.clone();
            meta = disk;
            conflict = false;
            content = text;
        }
        self.remember_open_state(tab.path, baseline, content, meta, conflict, window, cx);
        // `remember_open_state` replaced the document, which parked the caret
        // at the note start and cleared the history; put the caret the tab was
        // left with back, clamped to whatever the note says now
        self.restore_active_tab_caret(tab.caret, cx);
    }

    fn push_history(&mut self, path: PathBuf) {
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

    fn clear_active_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        if let Some(closed) = self.remove_tab(index, window, cx) {
            self.push_closed_tab(closed);
        }
        cx.notify();
    }

    /// The strip surgery behind `close_tab`: drops the tab, saves or reloads
    /// around it, and hands back the path it closed.
    fn remove_tab(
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
        Some(path)
    }

    /// Pushes a closed tab's path, newest first, capped. A path already on the
    /// stack moves back to the top rather than doubling: closing `a`, `b`, `a`
    /// must need one chord per tab, not three presses for two tabs.
    fn push_closed_tab(&mut self, path: PathBuf) {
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
    fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.closed_tabs.first().cloned() else {
            return;
        };
        self.closed_tabs.remove(0);
        if path.is_file() {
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
    fn close_other_tabs(&mut self, keep: usize, window: &mut Window, cx: &mut Context<Self>) {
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
    fn close_tabs_to_the_right(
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

    fn go_history(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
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

    fn schedule_store_path(&mut self, cx: &mut Context<Self>) {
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
        self.store_root = requested.clone();
        self.notes_scope = None;
        self.prefs.notes_scope = None;
        self.prefs.store_path = Some(requested.display().to_string());
        self.prefs.open_note = None;
        self.prefs
            .recent
            .retain(|relative| requested.join(relative).is_file());
        self.prefs
            .pinned
            .retain(|relative| requested.join(relative).is_file());
        // the remembered folders belong to the store being left behind: saved
        // after the clear below, they would rejoin onto the new root
        self.prefs.expanded.clear();
        self.prefs.save();
        self.open_tabs.clear();
        self.active_tab = 0;
        self.tab_menu = None;
        self.history.clear();
        self.history_index = 0;
        self.open_note = None;
        self.saved_text.clear();
        self.saved_meta = None;
        self.conflict = false;
        self.dirty.clear();
        self.conflicts.clear();
        self.tree_cursor = None;
        self.expanded.clear();
        self.adopt_tree_empty();
        self.search_hits.clear();
        self.search_capped = false;
        self.search
            .update(cx, |field, cx| field.set_value(String::new(), window, cx));
        self.search_results_open = false;
        self.palette_open = false;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.trash_empty_armed = false;
        self.close_shortcuts(window, cx);
        self.context_open = false;
        self.find_open = false;
        self.editor
            .update(cx, |editor, cx| editor.set_value("", window, cx));
        let display = requested.display().to_string();
        self.store_path_input
            .update(cx, |field, cx| field.set_value(display, window, cx));
        self.refresh_tree(&requested);
        self.set_note_window_title(window);
        self.notice(cx, NoticeKind::Info, "notes store changed");
        cx.notify();
    }

    /// Puts the keyboard in the title bar's search field. The one place the
    /// field is focused from, so the plain `Ctrl+K` and the sheet's
    /// `Ctrl+Shift+K` cannot drift apart.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    fn toggle_context_panel(&mut self, cx: &mut Context<Self>) {
        self.context_open = !self.context_open;
        if self.context_open && self.context_tab == ContextTab::Links {
            self.refresh_backlinks(cx);
        }
        cx.notify();
    }

    fn set_context_tab(&mut self, tab: ContextTab, cx: &mut Context<Self>) {
        self.context_tab = tab;
        if tab == ContextTab::Links {
            self.refresh_backlinks(cx);
        }
        cx.notify();
    }

    fn refresh_backlinks(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open_note.clone() else {
            self.backlinks.clear();
            self.backlinks_capped = false;
            self.backlinks_for = None;
            self.backlinks_building = false;
            return;
        };
        let Some(scope) = self.notes_root() else {
            return;
        };
        let Some(name) = open.file_name() else {
            return;
        };
        let target = note_key(&name.to_string_lossy());
        let store_root = self.store_root.clone();
        self.backlinks_generation += 1;
        let generation = self.backlinks_generation;
        self.backlinks_building = true;
        self.backlinks_for = Some(target.clone());
        self.backlinks.clear();
        self.backlinks_capped = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (links, capped) = cx
                .background_executor()
                .spawn(async move { backlinks_for(&scope, &store_root, &target, &open) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                if this.backlinks_generation == generation {
                    this.backlinks = links;
                    this.backlinks_capped = capped;
                    this.backlinks_building = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn outline_headings(&mut self, cx: &mut Context<Self>) -> Vec<Heading> {
        let revision = self.editor.read(cx).revision();
        if let Some((cached, headings)) = &self.outline_cache
            && *cached == revision
        {
            return headings.clone();
        }
        let text = self.editor.read(cx).value();
        let headings = headings_for(&text);
        self.outline_cache = Some((revision, headings.clone()));
        headings
    }

    fn open_note_anywhere(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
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
            self.refresh_tree(&scope);
        }
        self.expand_to(&path);
        self.remember_expanded();
        self.open_note(path, window, cx);
    }

    fn is_pinned(&self, path: &Path) -> bool {
        let relative = store_relative(&self.store_root, path);
        self.prefs.pinned.iter().any(|pinned| pinned == &relative)
    }

    fn toggle_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
        let relative = store_relative(&self.store_root, path);
        if let Some(index) = self
            .prefs
            .pinned
            .iter()
            .position(|pinned| pinned == &relative)
        {
            self.prefs.pinned.remove(index);
            self.notice(cx, NoticeKind::Info, "note unpinned");
        } else {
            self.prefs.pinned.insert(0, relative);
            self.prefs.pinned.truncate(200);
            self.notice(cx, NoticeKind::Info, "note pinned");
        }
        self.prefs.save();
        cx.notify();
    }

    /// Ctrl+P. Quick open reads the whole store, which is wider than the
    /// tree's own scope, so the card seeds itself from the tree already in
    /// hand (a repo-scoped window sees its own notes at once) and the
    /// background walk then lands the whole store. A store of thousands of
    /// notes is never read inside the key press, and typing never waits on
    /// the walk.
    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut seeded = Vec::new();
        if let Some(root) = self.notes_root() {
            collect_palette_items(&self.tree, &root, &mut seeded);
            seeded.sort_by(|left, right| left.relative.cmp(&right.relative));
        }
        self.palette_open = true;
        self.palette_selected = 0;
        // a reopened card starts at the top of a list, not where the last one
        // was left scrolled to
        self.palette_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.palette_items = order_palette_items(seeded, &self.prefs.pinned, &self.prefs.recent);
        self.prompt = None;
        self.row_menu = None;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.trash_empty_armed = false;
        self.close_shortcuts(window, cx);
        self.search_results_open = false;
        self.palette_input.update(cx, |field, cx| {
            field.set_value(String::new(), window, cx);
            field.focus(window, cx);
        });
        self.palette_generation += 1;
        let generation = self.palette_generation;
        let store_root = self.store_root.clone();
        let pinned = self.prefs.pinned.clone();
        let recent = self.prefs.recent.clone();
        cx.spawn(async move |this, cx| {
            let items = cx
                .background_executor()
                .spawn(async move {
                    let mut items = Vec::new();
                    let tree = notes_core::load_tree(&store_root);
                    collect_palette_items(&tree, &store_root, &mut items);
                    items.sort_by(|left, right| left.relative.cmp(&right.relative));
                    items
                })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                // a closed or reopened palette is not the one this answers
                if this.palette_open && this.palette_generation == generation {
                    this.palette_items = order_palette_items(items, &pinned, &recent);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.palette_items.clear();
        if self.open_note.is_some() {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            window.focus(&self.tree_focus, cx);
        }
        cx.notify();
    }

    /// What the card lists right now, and the query that shaped it.
    ///
    /// A typed query is not capped: a user who typed a word is looking for one
    /// note, and the thirteenth match has to be reachable. A resting card
    /// stops at [`PALETTE_RESTING_ROWS`] because it is a glance at what you
    /// touched last — the footer says how many more a query would find.
    fn palette_matches(&self, cx: &App) -> (Vec<PaletteRow>, String) {
        let query = self.palette_input.read(cx).value().trim().to_lowercase();
        if query.is_empty() {
            let rows = self
                .palette_items
                .iter()
                .take(PALETTE_RESTING_ROWS)
                .cloned()
                .map(PaletteRow::unmarked)
                .collect();
            return (rows, query);
        }
        let mut rows: Vec<(i32, PaletteRow)> = Vec::new();
        for item in &self.palette_items {
            // one walk per field: the score and its spans cannot disagree, so
            // the marking always explains the ranking that put the row here
            let title = fuzzy_score_spans(&query, &item.title);
            let relative = fuzzy_score_spans(&query, &item.relative);
            let score = title
                .as_ref()
                .map(|(score, _)| *score)
                .into_iter()
                .chain(relative.as_ref().map(|(score, _)| *score))
                .max();
            let Some(score) = score else {
                continue;
            };
            rows.push((
                score,
                PaletteRow {
                    item: item.clone(),
                    title_spans: title.map(|(_, spans)| spans).unwrap_or_default(),
                    relative_spans: relative.map(|(_, spans)| spans).unwrap_or_default(),
                },
            ));
        }
        rows.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.item.relative.cmp(&right.1.item.relative))
        });
        (rows.into_iter().map(|(_, row)| row).collect(), query)
    }

    fn palette_rows(&self, cx: &App) -> Vec<PaletteItem> {
        self.palette_matches(cx)
            .0
            .into_iter()
            .map(|row| row.item)
            .collect()
    }

    /// Moves the quick-open selection the way every list in the app moves its
    /// cursor — `list_nav::step` over the row count, so arrows clamp and Home
    /// and End reach the ends — and asks the list's scroll handle to keep the
    /// row on screen.
    fn move_palette_selection(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) {
        let count = self.palette_rows(cx).len();
        if count == 0 {
            return;
        }
        let next = list_nav::step(
            Some(self.palette_selected),
            count,
            key,
            PALETTE_VISIBLE_ROWS,
        )
        .unwrap_or(self.palette_selected);
        self.palette_selected = next;
        self.palette_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open_palette_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.palette_rows(cx);
        let index = self.palette_selected.min(rows.len().saturating_sub(1));
        let Some(item) = rows.get(index).cloned() else {
            return;
        };
        self.palette_selected = index;
        self.palette_open = false;
        self.open_note_anywhere(item.path, window, cx);
    }

    fn open_palette_selected_in_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.palette_rows(cx);
        let index = self.palette_selected.min(rows.len().saturating_sub(1));
        let Some(item) = rows.get(index).cloned() else {
            return;
        };
        self.palette_selected = index;
        self.palette_open = false;
        self.open_note_new_tab(item.path, window, cx);
    }

    /// The row menu's "Move to folder…": a keyboard-first card over the
    /// folders the tree already in hand knows about, instead of a free-text
    /// path a typo turns into "folder does not exist".
    fn open_folder_picker(&mut self, target: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.notes_root() else {
            return;
        };
        // the rows come from the tree already in hand: the row menu that opens
        // this card is drawn from that same tree, so there is no second walk
        self.folder_picker = Some(FolderPicker {
            target,
            scope: scope.clone(),
        });
        self.folder_picker_selected = 0;
        self.folder_picker_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.row_menu = None;
        self.prompt = None;
        self.palette_open = false;
        self.folder_picker_input.update(cx, |field, cx| {
            field.set_value(String::new(), window, cx);
            field.focus(window, cx);
        });
        cx.notify();
    }

    fn close_folder_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_picker = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// The picker's rows, in tree order: the scope root first (shown as `/`),
    /// then every folder below it, store-relative. The order is the walk's own
    /// depth-first order, so a folder sits next to its siblings the way the
    /// tree draws them, and the root — "move back to the top" — is always the
    /// first row.
    fn folder_picker_rows(&self) -> Vec<PathBuf> {
        let Some(picker) = self.folder_picker.as_ref() else {
            return Vec::new();
        };
        let mut rows = vec![picker.scope.clone()];
        collect_folder_paths(&self.tree, &mut rows);
        rows
    }

    /// What the card lists right now: the rows, filtered and ranked by the same
    /// [`fuzzy_score_spans`] walk quick open uses — one scorer, so the picker
    /// and the palette cannot disagree about what "matches".
    fn folder_picker_matches(&self, cx: &App) -> Vec<PathBuf> {
        let query = self
            .folder_picker_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let rows = self.folder_picker_rows();
        if query.is_empty() {
            return rows;
        }
        // the row's label is what the user reads and types against, and it is
        // computed once per row: a comparator that re-built it would allocate
        // its way through the sort
        let mut scored: Vec<(i32, String, PathBuf)> = Vec::new();
        for path in rows {
            let label = self.folder_picker_label(&path);
            if let Some((score, _)) = fuzzy_score_spans(&query, &label) {
                scored.push((score, label, path));
            }
        }
        scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        scored.into_iter().map(|(_, _, path)| path).collect()
    }

    /// The row's one line: the store-relative folder path, or `/` for the
    /// scope root itself.
    fn folder_picker_label(&self, path: &Path) -> String {
        let Some(picker) = self.folder_picker.as_ref() else {
            return String::new();
        };
        match path.strip_prefix(&picker.scope) {
            Ok(relative) if relative.as_os_str().is_empty() => "/".to_string(),
            Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
            Err(_) => path.to_string_lossy().replace('\\', "/"),
        }
    }

    /// Moves the picker's selection the way every list in the app moves its
    /// cursor — `list_nav::step` over the row count — and asks the list's
    /// scroll handle to keep the row on screen.
    fn move_folder_picker_selection(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) {
        let count = self.folder_picker_matches(cx).len();
        if count == 0 {
            return;
        }
        let next = list_nav::step(
            Some(self.folder_picker_selected),
            count,
            key,
            FOLDER_PICKER_VISIBLE_ROWS,
        )
        .unwrap_or(self.folder_picker_selected);
        self.folder_picker_selected = next;
        self.folder_picker_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Enter or a press: move the entry into the selected folder through the
    /// same `move_entry` + `after_path_change` pair the prompt used, so tabs,
    /// pins, recent and the editor path keep following the file. The tree
    /// cannot hold a folder inside itself, so the only refusals left are
    /// `move_entry`'s own — an overwrite, or a folder into its descendant.
    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.folder_picker_matches(cx);
        let index = self
            .folder_picker_selected
            .min(rows.len().saturating_sub(1));
        let Some(parent) = rows.get(index).cloned() else {
            return;
        };
        self.folder_picker_selected = index;
        self.pick_folder_path(parent, window, cx);
    }

    /// Writes `text` to `path` only while the file still matches `expected`;
    /// `Ok(false)` means skipped because it changed on disk. No baseline
    /// (metadata unreadable) keeps the old write-through behavior.
    fn write_checked(
        path: &Path,
        text: &str,
        expected: Option<notes_core::FileMeta>,
    ) -> Result<bool, String> {
        let disk = notes_core::note_meta(path);
        if notes_core::save_decision(true, disk, expected)
            == notes_core::SaveDecision::ChangedOnDisk
        {
            return Ok(false);
        }
        notes_core::write_note(path, text).map_err(|err| err.to_string())?;
        Ok(true)
    }

    /// Parks a buffer whose note moved on disk: the text survives navigation
    /// and the quit-time flush, but autosave never writes it over the note.
    fn park_conflict(&mut self, path: PathBuf, text: String) {
        self.dirty.insert(path.clone(), text);
        self.conflicts.insert(path.clone());
        if self.open_note.as_ref() == Some(&path) {
            self.conflict = true;
        }
        self.sync_active_tab();
    }

    /// Adopts a successful write as the new baseline.
    fn adopt_saved(&mut self, path: &Path, text: String) {
        self.saved_text = text;
        self.saved_meta = notes_core::note_meta(path);
        self.dirty.remove(path);
        self.conflicts.remove(path);
        self.conflict = false;
        self.sync_active_tab();
    }

    /// Where a conflicted buffer is kept instead of over its note: the app's
    /// own data folder, not the notes store (a stray recovery file must not
    /// show up as a note).
    fn recovery_path(path: &Path) -> PathBuf {
        let dir = crate::paths::AppPaths::config_dir().join("recovery");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "note.md".into());
        let rand = notes_core::paste_rand16();
        dir.join(format!("{stamp}-{rand:04x}-{name}"))
    }

    fn park_recovery(path: &Path, text: &str) {
        let target = Self::recovery_path(path);
        match notes_core::write_note(&target, text) {
            Ok(()) => tracing::warn!(
                "kept the conflicted buffer for {} at {}",
                path.display(),
                target.display()
            ),
            Err(err) => tracing::warn!("could not keep a recovery copy: {err}"),
        }
    }

    /// A clicked `[[wikilink]]`: the note with that name, next to the open
    /// note first, then anywhere under the notes root. Like Obsidian, a link
    /// to a note that does not exist yet creates it beside the open one.
    fn follow_link(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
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
            let root = self.notes_root()?;
            let items = notes_core::load_tree(&root);
            find_note(&items, &file)
        });
        if let Some(path) = found {
            self.open_note(path, window, cx);
            return;
        }
        let Some(root) = self.notes_root() else {
            return;
        };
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
                self.refresh_tree(&root);
                self.open_note(path, window, cx);
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("note create failed: {err}")),
        }
    }

    /// Writes the open note now. The autosave debounce calls this a second
    /// after the last edit; Ctrl+S (kept for muscle memory) calls it at once.
    /// An already-saved buffer is not rewritten, and a buffer whose file
    /// changed on disk is parked for Reload / Overwrite instead (audit A1).
    fn save_current(&mut self, cx: &mut Context<Self>) {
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
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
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
    fn flush_saves(&mut self, cx: &mut Context<Self>) {
        let open = self.open_note.clone();
        if let Some(path) = open.clone() {
            let text = self.editor.read(cx).value().to_string();
            if self.conflict || self.conflicts.contains(&path) {
                Self::park_recovery(&path, &text);
            } else if text != self.saved_text {
                // the quit flush is a write like any other: an external edit
                // that landed since the last autosave must not be clobbered
                match Self::write_checked(&path, &text, self.saved_meta) {
                    Ok(true) => tracing::info!("saved {}", path.display()),
                    Ok(false) => Self::park_recovery(&path, &text),
                    Err(err) => tracing::warn!("could not save {} on exit: {err}", path.display()),
                }
            }
        }
        for (path, text) in std::mem::take(&mut self.dirty) {
            if open.as_ref() == Some(&path) {
                // the open note (and its conflict copy) was handled above
                continue;
            }
            if self.conflicts.contains(&path) {
                Self::park_recovery(&path, &text);
            } else if let Err(err) = notes_core::write_note(&path, &text) {
                tracing::warn!("could not save {} on exit: {err}", path.display());
            }
        }
        self.sync_active_tab();
    }

    /// The window's rect as the settings file stores it. A maximized or
    /// fullscreen window keeps the box it would come back to, so toggling
    /// fullscreen and quitting does not forget where the window stood.
    fn bounds_rect(window: &Window) -> Option<crate::ui_prefs::WindowBox> {
        use crate::ui_prefs::WindowBox;
        let boxed = match window.window_bounds() {
            gpui::WindowBounds::Windowed(bounds) => bounds,
            gpui::WindowBounds::Maximized(bounds) => bounds,
            gpui::WindowBounds::Fullscreen(bounds) => bounds,
        };
        let boxed = WindowBox {
            x: boxed.origin.x.to_i32(),
            y: boxed.origin.y.to_i32(),
            w: boxed.size.width.to_i32(),
            h: boxed.size.height.to_i32(),
        };
        boxed.sane()
    }

    /// Samples the window's rect on the store loop's interval and writes the
    /// prefs only when it moved: the file is a rewrite, so saving every poll
    /// (let alone every frame) would put the settings doc through hundreds of
    /// atomic replaces for one drag. A drag or a resize therefore lands within
    /// one poll, and the close samples the final rect itself. The prefs are
    /// last-writer-wins across the windows sharing the file, so two windows
    /// each tracking their own rect is the multi-instance answer rather than
    /// an election.
    fn track_bounds(&mut self, window: &Window) {
        let Some(boxed) = Self::bounds_rect(window) else {
            return;
        };
        if self.prefs.window_box == Some(boxed) {
            return;
        }
        self.prefs.window_box = Some(boxed);
        self.prefs.save();
    }

    /// The conflict bar's Reload: drop the local buffer and re-read the note.
    fn reload_conflicted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.open_note.clone() else {
            return;
        };
        match notes_core::read_note(&path) {
            Ok(text) => {
                self.saved_text = text.clone();
                self.saved_meta = notes_core::note_meta(&path);
                self.dirty.remove(&path);
                self.conflicts.remove(&path);
                self.conflict = false;
                self.save_epoch += 1;
                self.editor
                    .update(cx, |state, cx| state.set_value(text.as_str(), window, cx));
                self.notice(cx, NoticeKind::Info, "note reloaded from disk");
            }
            Err(err) => self.notice(
                cx,
                NoticeKind::Error,
                &format!("cannot reload {}: {err}", path.display()),
            ),
        }
        self.sync_active_tab();
        cx.notify();
    }

    /// The conflict bar's Overwrite: the local buffer wins, deliberately.
    fn overwrite_conflicted(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open_note.clone() else {
            return;
        };
        let text = self.editor.read(cx).value().to_string();
        match notes_core::write_note(&path, &text) {
            Ok(()) => {
                self.adopt_saved(&path, text);
                self.notice(cx, NoticeKind::Info, "note overwritten on disk");
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("note save failed: {err}")),
        }
        self.sync_active_tab();
        cx.notify();
    }

    /// The sidebar search: the walk reads up to 2000 note files, so it is
    /// debounced and pushed off the UI thread — a newer keystroke invalidates
    /// whatever is still in flight.
    /// Ctrl+F: every match of the term, case-insensitive when the term is
    /// ASCII (the lowercase copy keeps every byte offset in place), and the
    /// first one selected in the editor.
    fn run_find(&mut self, term: String, cx: &mut Context<Self>) {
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
    fn keep_find_current(&mut self, cx: &mut Context<Self>) {
        if !self.find_open {
            return;
        }
        let revision = self.editor.read(cx).revision();
        let note = self.open_note.clone();
        if self.find_revision == Some(revision) && self.find_note == note {
            return;
        }
        // a note switch starts over: the old note's offsets mean nothing here
        if self.find_note != note {
            self.find_hits.clear();
            self.find_index = 0;
            self.find_revision = Some(revision);
            self.find_note = note;
            return;
        }
        let term = self.find.read(cx).value().to_string();
        self.run_find(term, cx);
    }

    /// Puts the editor's selection on the current match, so the note shows
    /// where it is even while the find field keeps the keyboard.
    fn select_find_hit(&mut self, cx: &mut Context<Self>) {
        if let Some(range) = self.find_hits.get(self.find_index).cloned() {
            self.editor
                .update(cx, |editor, cx| editor.set_selected_range(range, cx));
        }
    }

    /// Enter and Shift+Enter walk the matches, wrapping at either end.
    fn step_find(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.find_hits.is_empty() {
            return;
        }
        let len = self.find_hits.len() as isize;
        self.find_index = (self.find_index as isize + delta).rem_euclid(len) as usize;
        self.select_find_hit(cx);
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        cx.notify();
        let editor = self.editor.clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    }

    fn run_search(&mut self, term: String, cx: &mut Context<Self>) {
        self.search_generation += 1;
        let generation = self.search_generation;
        let term = term.trim().to_string();
        self.search_selected = 0;
        if term.is_empty() {
            self.search_hits.clear();
            self.search_capped = false;
            // a cleared field ends the visible search even if a walk from the
            // previous term is still in flight; its answer is superseded and
            // skipped below
            self.search_running = false;
            cx.notify();
            return;
        }
        let root = if self.search_all_notes {
            self.store_root.clone()
        } else {
            let Some(root) = self.notes_root() else {
                return;
            };
            root
        };
        self.search_running = true;
        // a frame is what moves the chip and the OS title onto the new job
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            let report = cx
                .background_executor()
                .spawn(async move { notes_core::search_report(&root, &term) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                if this.search_generation == generation {
                    this.search_capped = report.capped;
                    this.search_hits = report.hits;
                    this.search_selected = 0;
                    this.search_running = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_search_hit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_search_hit_inner(index, false, window, cx);
    }

    fn open_search_hit_in_new_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search_hit_inner(index, true, window, cx);
    }

    fn open_search_hit_inner(
        &mut self,
        index: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hit) = self.search_hits.get(index).cloned() else {
            return;
        };
        self.search
            .update(cx, |field, cx| field.set_value(String::new(), window, cx));
        self.search_hits.clear();
        self.search_selected = 0;
        self.search_results_open = false;
        if new_tab {
            self.open_note_new_tab(hit.path, window, cx);
        } else {
            self.open_note_anywhere(hit.path, window, cx);
        }
    }

    fn toggle_search_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notes_scope.is_none() {
            return;
        }
        self.search_all_notes = !self.search_all_notes;
        let term = self.search.read(cx).value().to_string();
        self.run_search(term, cx);
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    fn open_search_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).value().trim().is_empty() {
            return;
        }
        self.search_results_open = true;
        self.search_selected = 0;
        self.palette_open = false;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.trash_empty_armed = false;
        self.close_shortcuts(window, cx);
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    fn close_search_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_results_open = false;
        if self.open_note.is_some() {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            window.focus(&self.tree_focus, cx);
        }
        cx.notify();
    }

    fn create_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.notes_root() else {
            return;
        };
        let raw_name = self.create_name.read(cx).value().to_string();
        let raw_folder = self.create_folder.read(cx).value().to_string();
        let Some(name) = notes_core::sanitize_entry_name(raw_name.trim(), true) else {
            self.notice(cx, NoticeKind::Info, "Enter a note name");
            return;
        };
        // optional subfolder under the root (sanitized per segment)
        let mut target = root.clone();
        if !raw_folder.trim().is_empty() {
            for segment in raw_folder.trim().split(['/', '\\']) {
                match notes_core::sanitize_entry_name(segment, false) {
                    Some(clean) => target.push(clean),
                    None => {
                        self.notice(cx, NoticeKind::Info, "Folder name is not usable");
                        return;
                    }
                }
            }
        }
        match notes_core::create_note(&root, &target, &name) {
            Ok(path) => {
                // the template's body lands after the create, so a refused
                // create never writes a file the user did not ask for; a body
                // that cannot be rendered still leaves the empty note the
                // create already made, and says why
                if let Some(template) = self.create_template.take()
                    && let Err(err) = Self::write_template_body(&path, &template)
                {
                    self.notice(
                        cx,
                        NoticeKind::Error,
                        &format!("template not applied: {err}"),
                    );
                }
                self.refresh_tree(&root);
                self.create_open = false;
                self.create_name
                    .update(cx, |f, cx| f.set_value(String::new(), window, cx));
                self.create_folder
                    .update(cx, |f, cx| f.set_value(String::new(), window, cx));
                if let Some(parent) = path.parent() {
                    self.expanded.insert(parent.to_path_buf());
                    self.remember_expanded();
                }
                self.open_note(path, window, cx);
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("note create failed: {err}")),
        }
    }

    /// Renders `template` into the freshly created note at `path`: the title
    /// is the note's stem, and the clock is read once here — the render itself
    /// stays pure.
    fn write_template_body(path: &Path, template: &Path) -> anyhow::Result<()> {
        let body = std::fs::read_to_string(template)?;
        let title = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let (date, time) = templates::today();
        notes_core::write_note(
            path,
            &templates::render_template(&body, &title, &date, &time),
        )
    }

    /// The folder a new note lands in when the form's folder field stays
    /// untouched, relative to the pinned scope: the tree cursor's folder when
    /// it sits on one, else the open note's folder, else the scope root. The
    /// address bar of the create form, in the same units `new_note_here`
    /// writes into it, so Ctrl+N lands where the user is looking instead of
    /// always at the root.
    fn create_folder_prefill(&self) -> String {
        let Some(root) = self.notes_root() else {
            return String::new();
        };
        let folder = self
            .tree_cursor
            .as_ref()
            .filter(|path| path.is_dir())
            .cloned()
            .or_else(|| {
                self.open_note
                    .as_ref()
                    .and_then(|path| path.parent())
                    .map(Path::to_path_buf)
            });
        // a cursor or a note outside the scope cannot be named relative to it
        // and `create_note` refuses to leave the root anyway, so that case
        // falls back to the scope root the empty field already means
        folder
            .and_then(|folder| {
                folder
                    .strip_prefix(&root)
                    .ok()
                    .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            })
            .unwrap_or_default()
    }

    /// Opens the inline create form pre-pointed at [`Self::create_folder_prefill`]:
    /// Ctrl+N and the list head's plus share it, so both start the same form
    /// in the same folder.
    fn open_create_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.create_folder_prefill();
        self.create_open = true;
        self.create_template = None;
        self.create_folder
            .update(cx, |field, cx| field.set_value(folder, window, cx));
        self.create_name
            .update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// The row menu's "New from template…": the same inline form, in the same
    /// folder the plain new note lands in, with the template remembered so
    /// Enter writes its rendered body into the note it creates. A template
    /// that vanished between the menu and the form is reported here, before
    /// the form opens, rather than as an empty note later.
    fn open_create_form_from_template(
        &mut self,
        template: &templates::Template,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !template.path.is_file() {
            self.notice(cx, NoticeKind::Info, "that template is gone");
            return;
        }
        self.open_create_form(window, cx);
        self.create_template = Some(template.path.clone());
        self.create_name.update(cx, |field, cx| {
            field.set_value(template.name.clone(), window, cx);
            // a single-line field parks the caret at the end of a value it is
            // given, so typing would append to the template's name
            // ("meetingStandup"): select it instead, the way a rename prefills
            // its field — the template's name is a suggestion, not a prefix
            field.select_all(window, cx);
        });
        cx.notify();
    }

    /// "Today's note": opens `<scope>/journal/<today>.md`, creating it — from
    /// `daily.md` when the store has one — only when it is not already there.
    /// The existence check comes first, so a second press the same day is a
    /// plain open and never rewrites what the user wrote into the day.
    fn open_todays_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.notes_root() else {
            return;
        };
        let (date, time) = templates::today();
        let path = templates::daily_path(&scope, &date);
        self.row_menu = None;
        self.template_menu = None;
        if !path.is_file() {
            let body = templates::daily_body(&self.store_root, &date, &time);
            if let Some(parent) = path.parent()
                && let Err(err) = std::fs::create_dir_all(parent)
            {
                self.notice(
                    cx,
                    NoticeKind::Error,
                    &format!("cannot create the journal folder: {err}"),
                );
                return;
            }
            if !path.is_file()
                && let Err(err) = notes_core::write_note(&path, &body)
            {
                self.notice(cx, NoticeKind::Error, &format!("daily note failed: {err}"));
                return;
            }
            self.refresh_tree(&scope);
            self.expand_to(&path);
            self.remember_expanded();
        }
        self.open_note(path, window, cx);
    }

    /// Closes the create form and hands the keyboard back to the list it was
    /// opened over: the fields leave the tree with the form, and focus on a
    /// gone element would swallow the next arrow.
    fn close_create_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.create_open = false;
        // an abandoned form must not seed a later note's body
        self.create_template = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// The bottom-right toast: an error stays longer and carries a close
    /// button; a spawned timer hides it so no user action is needed.
    pub(crate) fn notice(&mut self, cx: &mut Context<Self>, kind: NoticeKind, text: &str) {
        self.notice_with_action(cx, kind, text, None);
    }

    fn notice_with_action(
        &mut self,
        cx: &mut Context<Self>,
        kind: NoticeKind,
        text: &str,
        action: Option<NoticeAction>,
    ) {
        let ttl = if action.is_some() {
            std::time::Duration::from_secs(8)
        } else {
            notice_ttl(kind)
        };
        let expires = std::time::Instant::now() + ttl;
        self.notice_seq += 1;
        self.notice = Some(Notice {
            kind,
            text: text.to_string(),
            expires,
            action,
            seq: self.notice_seq,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ttl).await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                // only clear our own toast; a newer one may have replaced it
                if this.notice.as_ref().is_some_and(|n| n.expires == expires) {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Moves a note or folder to Trash. The open buffer (or a buffer inside a
    /// trashed folder) is written or parked as a recovery copy first; a Trash
    /// failure leaves the editor exactly where it was.
    fn trash_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.notes_root() else {
            return;
        };
        self.tab_menu = None;
        let open_before = self.open_note.clone();
        let affected = open_before
            .as_ref()
            .is_some_and(|open| open == &path || open.starts_with(&path));
        if affected && let Some(open) = open_before.clone() {
            let text = self.editor.read(cx).value().to_string();
            if self.conflict || self.conflicts.contains(&open) {
                Self::park_recovery(&open, &text);
            } else if text != self.saved_text {
                match Self::write_checked(&open, &text, self.saved_meta) {
                    Ok(true) => {
                        self.saved_text = text;
                        self.saved_meta = notes_core::note_meta(&open);
                        self.dirty.remove(&open);
                    }
                    Ok(false) => Self::park_recovery(&open, &text),
                    Err(err) => {
                        Self::park_recovery(&open, &text);
                        tracing::warn!("could not save {} before Trash: {err}", open.display());
                    }
                }
            }
        }

        match crate::trash::trash_entry(&self.store_root, &path) {
            Ok(entry) => {
                let removed_active = affected
                    || self
                        .open_tabs
                        .get(self.active_tab)
                        .is_some_and(|tab| tab.path == path || tab.path.starts_with(&path));
                let removed_before = self.open_tabs[..self.active_tab.min(self.open_tabs.len())]
                    .iter()
                    .filter(|tab| tab.path == path || tab.path.starts_with(&path))
                    .count();
                self.open_tabs
                    .retain(|tab| tab.path != path && !tab.path.starts_with(&path));
                self.dirty
                    .retain(|entry, _| entry != &path && !entry.starts_with(&path));
                self.conflicts
                    .retain(|entry| entry != &path && !entry.starts_with(&path));
                if removed_active {
                    if self.open_tabs.is_empty() {
                        self.clear_active_note(window, cx);
                    } else {
                        self.active_tab = self
                            .active_tab
                            .saturating_sub(removed_before)
                            .min(self.open_tabs.len() - 1);
                        self.load_active_tab(window, cx);
                    }
                } else {
                    self.active_tab = self.active_tab.saturating_sub(removed_before);
                    self.set_note_window_title(window);
                }
                self.expanded.retain(|folder| !folder.starts_with(&path));
                if self
                    .tree_cursor
                    .as_ref()
                    .is_some_and(|cursor| cursor == &path || cursor.starts_with(&path))
                {
                    self.tree_cursor = path.parent().map(Path::to_path_buf);
                }
                let relative = store_relative(&self.store_root, &path);
                let under = |entry: &String| {
                    entry == &relative || entry.starts_with(&format!("{relative}/"))
                };
                self.prefs.pinned.retain(|entry| !under(entry));
                self.prefs.recent.retain(|entry| !under(entry));
                self.prefs.save();
                self.remember_expanded();
                self.refresh_tree(&scope);
                self.notice_with_action(
                    cx,
                    NoticeKind::Info,
                    "moved to Trash",
                    Some(NoticeAction::UndoTrash {
                        entry,
                        reopen: affected.then_some(open_before).flatten(),
                    }),
                );
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("Trash failed: {err}")),
        }
        cx.notify();
    }

    fn undo_trash(
        &mut self,
        entry: crate::trash::TrashEntry,
        reopen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::trash::restore_entry(&self.store_root, &entry) {
            Ok(path) => {
                self.reveal_restored(&path, window, cx);
                if let Some(open) = reopen
                    && open.is_file()
                {
                    self.open_note(open, window, cx);
                }
                self.notice(cx, NoticeKind::Info, "restored from Trash");
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("restore failed: {err}")),
        }
        cx.notify();
    }

    fn restore_trash_entry(
        &mut self,
        entry: crate::trash::TrashEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::trash::restore_entry(&self.store_root, &entry) {
            Ok(path) => {
                self.reveal_restored(&path, window, cx);
                self.notice(cx, NoticeKind::Info, "restored from Trash");
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("restore failed: {err}")),
        }
        cx.notify();
    }

    /// Shows a restored path in the tree even when it came back outside the
    /// current repo pin; the pin is dropped so the tree and the path agree.
    fn reveal_restored(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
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
            self.refresh_tree(&scope);
        }
        self.expand_to(path);
        self.remember_expanded();
        self.set_note_window_title(window);
        cx.notify();
    }

    pub(crate) fn open_trash_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.prompt = None;
        self.palette_open = false;
        self.shortcut_open = false;
        self.search_results_open = false;
        self.trash_open = true;
        // a fresh card always starts disarmed, even if the last one was closed
        // with the confirmation showing
        self.trash_empty_armed = false;
        // the card takes the keys, so Escape is its own and a restore does not
        // leave focus on a row that the next frame removes
        window.focus(&self.trash_focus, cx);
        cx.notify();
    }

    /// Closes the Trash card. Every path that hides it comes through here so
    /// the armed confirmation can never outlive the card; disarming here, and
    /// in `open_trash_dialog`, is what makes "reopen and press once" safe.
    fn close_trash_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.trash_open = false;
        self.trash_empty_armed = false;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// The Empty Trash press. The first one only arms: the count is worded into
    /// the label and the button becomes the confirm. The second press parks the
    /// entries in one batch folder and offers the Undo toast, so even the
    /// confirmed press is recoverable for as long as the toast lives.
    ///
    /// The card closes on a confirmed empty: the toast sits under the scrim, so
    /// leaving the card open would put the Undo it just offered out of reach.
    fn press_empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = crate::trash::list_trash(&self.store_root).len();
        if count == 0 {
            self.trash_empty_armed = false;
            self.notice(cx, NoticeKind::Info, "Trash is already empty");
            cx.notify();
            return;
        }
        if !self.trash_empty_armed {
            self.trash_empty_armed = true;
            cx.notify();
            return;
        }
        self.trash_empty_armed = false;
        match crate::trash::empty_trash(&self.store_root) {
            Ok(batch) if batch.entries.is_empty() => {}
            Ok(batch) => {
                // the toast counts what actually moved, not what was listed a
                // frame ago: a note trashed in between must not inflate it
                let text = format!(
                    "{} {} emptied",
                    batch.entries.len(),
                    note_word(batch.entries.len())
                );
                self.notice_with_action(
                    cx,
                    NoticeKind::Info,
                    &text,
                    Some(NoticeAction::UndoEmptyTrash { batch }),
                );
                self.close_trash_dialog(window, cx);
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("empty failed: {err}")),
        }
        // the tree is the same, but a folder row that lost its last note may
        // not be; the card's count is re-read next frame either way
        if let Some(scope) = self.notes_root() {
            self.refresh_tree(&scope);
        }
        cx.notify();
    }

    /// The toast's Undo for an Empty Trash press: the batch's entry folders go
    /// back among the live entries, then each one is restored through the same
    /// `restore_entry` the per-row Restore uses. The count is what landed, so a
    /// partial put-back is reported instead of a flat "restored".
    fn undo_empty_trash(
        &mut self,
        batch: crate::trash::EmptiedBatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = crate::trash::restore_emptied(&self.store_root, &batch);
        let mut restored = 0usize;
        let mut first: Option<PathBuf> = None;
        for entry in &back {
            if let Ok(path) = crate::trash::restore_entry(&self.store_root, entry) {
                restored += 1;
                first.get_or_insert(path);
            }
        }
        if let Some(path) = first {
            self.reveal_restored(&path, window, cx);
        } else if let Some(scope) = self.notes_root() {
            self.refresh_tree(&scope);
        }
        if restored == 0 {
            self.notice(
                cx,
                NoticeKind::Error,
                "the emptied notes could not be restored",
            );
        } else if restored == 1 {
            self.notice(cx, NoticeKind::Info, "restored 1 note from Trash");
        } else {
            self.notice(
                cx,
                NoticeKind::Info,
                &format!("restored {restored} notes from Trash"),
            );
        }
        cx.notify();
    }

    fn open_row_menu(
        &mut self,
        path: PathBuf,
        is_folder: bool,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.row_menu = Some(RowMenu {
            path,
            is_folder,
            x: at.x.as_f32(),
            y: at.y.as_f32(),
        });
        self.template_menu = None;
        self.create_menu = None;
        self.tab_menu = None;
        self.prompt = None;
        cx.notify();
    }

    /// A right-click on a tab opens its menu where the pointer is. The tab
    /// itself is not activated: the menu acts on the tab under the pointer.
    fn open_tab_menu(&mut self, index: usize, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        if index >= self.open_tabs.len() {
            return;
        }
        self.tab_menu = Some(TabMenu {
            index,
            x: at.x.as_f32(),
            y: at.y.as_f32(),
        });
        self.row_menu = None;
        cx.notify();
    }

    fn open_tree_entry(
        &mut self,
        path: PathBuf,
        is_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.row_menu = None;
        self.tree_cursor = Some(path.clone());
        window.focus(&self.tree_focus, cx);
        if is_folder {
            if self.expanded.contains(&path) {
                self.expanded.remove(&path);
            } else {
                self.expanded.insert(path);
            }
            self.remember_expanded();
            cx.notify();
        } else {
            self.open_note(path, window, cx);
        }
    }

    fn start_prompt(
        &mut self,
        kind: PromptKind,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // a window with no scope has no store to rename in; the move prefill
        // that used to read the scope is gone, so only the guard remains
        if self.notes_root().is_none() {
            return;
        }
        let prefill = match kind {
            PromptKind::Rename => {
                if target.is_dir() {
                    target
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default()
                } else {
                    target
                        .file_stem()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default()
                }
            }
            PromptKind::NewFolder => String::new(),
        };
        self.prompt_input.update(cx, |field, cx| {
            field.set_value(prefill, window, cx);
            // a single-line field parks the caret at the end of a value it is
            // given, so typing would append to the name being renamed
            // ("Welcome" + "Readme" = "WelcomeReadme"): select it, the way a
            // rename field is expected to arrive
            field.select_all(window, cx);
            field.focus(window, cx);
        });
        self.prompt = Some(PromptState { kind, target });
        self.row_menu = None;
        self.search_results_open = false;
        cx.notify();
    }

    fn confirm_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let Some(scope) = self.notes_root() else {
            return;
        };
        let value = self.prompt_input.read(cx).value().trim().to_string();
        let outcome = match prompt.kind {
            PromptKind::Rename => {
                notes_core::rename_entry(&scope, &prompt.target, &value).map(|new| (new, None))
            }
            PromptKind::NewFolder => {
                let parent = if prompt.target.is_dir() {
                    prompt.target.clone()
                } else {
                    prompt
                        .target
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| scope.clone())
                };
                notes_core::create_folder(&scope, &parent, &value).map(|new| (new, Some(parent)))
            }
        };
        match outcome {
            Ok((new_path, new_parent)) => {
                self.prompt = None;
                self.restore_focus(window, cx);
                // a prompt here renames or creates: a created folder is
                // revealed under its parent, and a rename moves the open path
                if prompt.kind == PromptKind::NewFolder {
                    if let Some(parent) = new_parent {
                        self.expanded.insert(parent);
                        self.remember_expanded();
                    }
                    self.refresh_tree(&scope);
                } else {
                    self.after_path_change(&prompt.target, &new_path, window, cx);
                }
                // the link pass runs after the path is adopted: the open
                // note's buffer must be written through its *new* path, or a
                // rename of the open note would resurrect the old file
                let links = if prompt.kind == PromptKind::Rename {
                    self.refresh_tree(&scope);
                    self.rewrite_links_in_scope(&scope, &prompt.target, &new_path, window, cx)
                } else {
                    LinkRewrite::default()
                };
                let open_moved = self.open_note.as_deref() == Some(new_path.as_path());
                let toast = match prompt.kind {
                    PromptKind::Rename => {
                        // the old path is gone: the new one's kind is the
                        // entry's, and a folder may be named `x.md`
                        let noun = if new_path.is_dir() { "folder" } else { "note" };
                        let kept = if links.skipped > 0 {
                            format!(
                                " · {} unsaved {} skipped",
                                links.skipped,
                                note_word(links.skipped)
                            )
                        } else {
                            String::new()
                        };
                        // a panel whose open note moved (or whose links
                        // changed under it) re-walks: it listed the old edges
                        if links.updated > 0 || open_moved {
                            self.refresh_backlinks(cx);
                        }
                        format!(
                            "{noun} renamed · {} {} updated{kept}",
                            links.updated,
                            link_word(links.updated),
                        )
                    }
                    PromptKind::NewFolder => "folder created".to_string(),
                };
                self.notice(cx, NoticeKind::Info, &toast);
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
        cx.notify();
    }

    /// Rewrites every `[[wikilink]]` the renamed entry owned, across the scope
    /// it was renamed in: the open buffer through the editor (one undoable
    /// edit, so Ctrl+Z brings the old targets back), every other note on disk
    /// — but never over a dirty or conflicted buffer, which is parked until
    /// its own save decides. Mirrors `backlinks_for`'s walk, so the hidden app
    /// folder stays out and the count matches what the Links panel lost.
    fn rewrite_links_in_scope(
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

    fn after_path_change(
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
        rewrite_pref_list(&mut self.prefs.recent, &self.store_root, old, new);
        rewrite_pref_list(&mut self.prefs.pinned, &self.store_root, old, new);
        self.prefs.save();
        self.remember_expanded();
        self.age_cache = None;
        self.note_names_stale = true;
        if let Some(scope) = self.notes_root() {
            self.refresh_tree(&scope);
        }
        cx.notify();
    }

    fn duplicate_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_note.as_ref() == Some(&path) && self.is_dirty(cx) {
            self.save_current(cx);
            if self.conflict {
                self.notice(cx, NoticeKind::Error, "fix the conflict before duplicating");
                return;
            }
        }
        let Some(scope) = self.notes_root() else {
            return;
        };
        match notes_core::duplicate_note(&scope, &path) {
            Ok(new_path) => {
                if let Some(parent) = new_path.parent() {
                    self.expanded.insert(parent.to_path_buf());
                    self.remember_expanded();
                }
                self.refresh_tree(&scope);
                self.open_note(new_path, window, cx);
                self.notice(cx, NoticeKind::Info, "note duplicated");
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
    }

    fn copy_entry_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let relative = store_relative(&self.store_root, path);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(relative.clone()));
        self.notice(cx, NoticeKind::Info, &format!("copied {relative}"));
    }

    fn new_note_here(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.notes_root() else {
            return;
        };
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
        self.create_folder
            .update(cx, |field, cx| field.set_value(relative, window, cx));
        self.create_name
            .update(cx, |field, cx| field.focus(window, cx));
        self.row_menu = None;
        cx.notify();
    }

    fn apply_format(&mut self, format: &str, window: &mut Window, cx: &mut Context<Self>) {
        // the kit editor owns the selection: read it, apply over the exact
        // range, and restore the op's returned selection
        let text = self.editor.read(cx).value().to_string();
        let range = self.editor.read(cx).selected_range();
        let start_ch = byte_to_char(&text, range.start);
        let end_ch = byte_to_char(&text, range.end);
        let result = apply::markdown_apply(format, &text, start_ch, end_ch - start_ch);
        self.editor.update(cx, |state, cx| {
            // replace_all keeps the undo stack, unlike set_value
            state.replace_all(result.text.as_str(), window, cx);
            let start_b = char_to_byte(&result.text, result.start);
            let end_b = char_to_byte(&result.text, result.start + result.length);
            state.set_selected_range(start_b..end_b, cx);
        });
        cx.notify();
    }

    /// The paste hook on the live editor: a clipboard IMAGE becomes a file
    /// saved next to the open note plus a relative markdown ref inserted at
    /// the caret (the dirty marker flows from the usual buffer comparison).
    /// Text entries win — Windows delivers text+image as one mixed item and
    /// Wayland offers text alongside images — so a real text paste is never
    /// hijacked, and returning `false` lets the editor's own text insertion
    /// run (a no-op for image-only clipboards). A failed save still consumes
    /// the paste: the user asked to paste an image, not to spill its bytes.
    fn paste_from_clipboard(
        page: &WeakEntity<Self>,
        item: &gpui::ClipboardItem,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if item.entries.iter().any(
            |entry| matches!(entry, gpui::ClipboardEntry::String(text) if !text.text.is_empty()),
        ) {
            return false;
        }
        let Some(image) = item.entries.iter().find_map(|entry| match entry {
            gpui::ClipboardEntry::Image(image) => Some(image),
            _ => None,
        }) else {
            return false;
        };
        let Some(page) = page.upgrade() else {
            return false;
        };
        let Some(folder) = page
            .read(cx)
            .open_note
            .as_ref()
            .and_then(|path| path.parent())
            .map(Path::to_path_buf)
        else {
            return false;
        };
        match notes_core::insert_image_asset(&folder, image.format.extension(), &image.bytes) {
            Ok(relative) => {
                let editor = page.read(cx).editor.clone();
                editor.update(cx, |state, cx| {
                    state.insert(format!("![image]({relative})\n"), window, cx);
                });
                true
            }
            Err(err) => {
                page.update(cx, |page, cx| {
                    page.notice(cx, NoticeKind::Error, &format!("image paste failed: {err}"))
                });
                true
            }
        }
    }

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

    /// Runs the page's search synchronously — for headless probes, which
    /// cannot wait out the field's 180 ms debounce on a real timer.
    #[doc(hidden)]
    pub fn run_search_for_probe(&mut self, term: String, cx: &mut Context<Self>) {
        let root = if self.search_all_notes {
            Some(self.store_root.clone())
        } else {
            self.notes_root()
        };
        let report = root.map(|root| notes_core::search_report(&root, &term));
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

    /// The note paths cached with the tree — the counts probe reads them to
    /// prove a refresh did not walk the store inside its own frame.
    #[doc(hidden)]
    pub fn note_paths_for_probe(&self) -> Vec<PathBuf> {
        self.note_paths.as_ref().clone()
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
        find(&self.tree, folder).and_then(|item| self.folder_counts.get(&item.full_path).copied())
    }

    /// The search popup's selected row — for headless arrow-key probes.
    #[doc(hidden)]
    pub fn search_selected_for_probe(&self) -> usize {
        self.search_selected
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

fn byte_to_char(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// Every note's file name in the tree.
fn collect_note_names(items: &[Arc<notes_core::NotesTreeItem>], names: &mut Vec<String>) {
    for item in items {
        if item.is_folder {
            collect_note_names(&item.children, names);
        } else {
            names.push(item.name.clone());
        }
    }
}

fn headings_for(text: &str) -> Vec<Heading> {
    let document = parse_document(text);
    let mut headings = Vec::new();
    for line in &document.lines {
        let LiveLineKind::Heading { level, marker } = &line.kind else {
            continue;
        };
        let start = marker.end;
        let Some(label) = text.get(start..line.range.end) else {
            continue;
        };
        let label = label.trim().trim_end_matches('#').trim();
        if label.is_empty() {
            continue;
        }
        headings.push(Heading {
            level: *level,
            label: label.to_string(),
            byte: start,
        });
    }
    headings
}

fn collect_note_paths(items: &[Arc<notes_core::NotesTreeItem>], out: &mut Vec<PathBuf>) {
    for item in items {
        if item.is_folder {
            collect_note_paths(&item.children, out);
        } else {
            out.push(item.full_path.clone());
        }
    }
}

/// Every folder's note count, at any depth, in one pass. The band that prints
/// it is drawn per frame and the recursive count it used to run is the length
/// of the folder — a 2000-note tree paid that per visible band.
fn collect_folder_counts(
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

/// Whether two walks of the same root describe the same store. The poll
/// installs a walked tree only when this says it moved, so an unchanged store
/// costs a `read_dir` per interval and no repaint: the rows draw names,
/// folders and the last-write stamp, and those are exactly what a walk can
/// change. A file touched without changing its length is caught by the
/// modification time, not by content — the read that matters (the open note)
/// has its own metadata check in the reconcile.
fn same_tree(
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

/// Every path the tree holds — folders included. The pinned scope draws the
/// notes that are still in the tree, so its row list is a membership test
/// against this rather than a second walk.
fn collect_tree_paths(items: &[Arc<notes_core::NotesTreeItem>], out: &mut Vec<PathBuf>) {
    for item in items {
        out.push(item.full_path.clone());
        if item.is_folder {
            collect_tree_paths(&item.children, out);
        }
    }
}

/// [`collect_tree_paths`], folders only, in the same depth-first order: the
/// folder picker's rows. A drawn folder is a folder that exists, so this reads
/// the walk the list already paid for instead of adding a second one — and the
/// scope root is not in `items`, so the caller pushes it first.
fn collect_folder_paths(items: &[Arc<notes_core::NotesTreeItem>], out: &mut Vec<PathBuf>) {
    for item in items {
        if item.is_folder {
            out.push(item.full_path.clone());
            collect_folder_paths(&item.children, out);
        }
    }
}

/// The count's noun: "1 note", "7 notes".
fn note_word(count: usize) -> &'static str {
    if count == 1 { "note" } else { "notes" }
}

/// Empty Trash's armed label: "Empty 1 item?", "Empty 3 items?". The count is
/// in the question, so the second press says what it will take.
fn empty_trash_label(count: usize) -> String {
    format!("Empty {count} item{}?", if count == 1 { "" } else { "s" })
}

/// The count's noun for the rename toast: "1 link", "3 links".
fn link_word(count: usize) -> &'static str {
    if count == 1 { "link" } else { "links" }
}

/// The name a rename gives an entry, as a link spells it: scope-relative, `/`
/// separated, and without the `.md` a link leaves optional. The rename itself
/// refuses a path outside the scope, and so does this. `is_folder` is the
/// entry's kind rather than `path.is_dir()`: the old path is gone by the time
/// the link pass runs, and a folder is free to be named `x.md`.
fn link_stem(scope: &Path, path: &Path, is_folder: bool) -> Option<String> {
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

/// What a rename's link pass changed.
#[derive(Clone, Copy, Debug, Default)]
struct LinkRewrite {
    updated: usize,
    skipped: usize,
}

/// A `[[wikilink]]` target split into the note part and the `#heading`/
/// `^block` suffix, which a rewrite must leave alone.
fn split_link_suffix(target: &str) -> (&str, &str) {
    match target.find(['#', '^']) {
        Some(at) => target.split_at(at),
        None => (target, ""),
    }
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
fn retarget_link(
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

/// Every `[[wikilink]]` splice that renamed `old` to `new`, as byte range and
/// replacement. The target is spliced by the object's range, so an alias, a
/// `#heading`/`^block` suffix and the surrounding text stay byte-identical:
/// no regex over the file.
fn link_edits(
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
fn splice_links(text: &str, edits: &[(std::ops::Range<usize>, String)]) -> String {
    let mut out = text.to_string();
    for (range, replacement) in edits.iter().rev() {
        out.replace_range(range.clone(), replacement);
    }
    out
}

/// The caret after `edits`: every splice before it moves it by the length
/// difference, and a caret inside a rewritten target parks at its end. The
/// editor clamps whatever comes back, so a stale offset is safe.
fn map_caret(caret: usize, edits: &[(std::ops::Range<usize>, String)]) -> usize {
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

/// One note's text with every `[[wikilink]]` that named `old` now naming
/// `new`, and how many links changed.
fn rewrite_links_in_text(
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

/// Every backlink of `target`, and whether the cap hid any: the count is the
/// full number found, not the number returned.
fn backlinks_for(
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

fn collect_palette_items(
    items: &[Arc<notes_core::NotesTreeItem>],
    store_root: &Path,
    out: &mut Vec<PaletteItem>,
) {
    for item in items {
        if item.is_folder {
            collect_palette_items(&item.children, store_root, out);
        } else {
            out.push(PaletteItem {
                path: item.full_path.clone(),
                title: item
                    .name
                    .trim_end_matches(".md")
                    .trim_end_matches(".MD")
                    .to_string(),
                relative: store_relative(store_root, &item.full_path),
            });
        }
    }
}

/// Quick open's empty-query order: pinned notes, then the recent ones, then
/// the rest of the store. A note pinned and opened appears once.
fn order_palette_items(
    items: Vec<PaletteItem>,
    pinned: &[String],
    recent: &[String],
) -> Vec<PaletteItem> {
    let mut slots: Vec<Option<PaletteItem>> = items.into_iter().map(Some).collect();
    let by_relative: HashMap<String, usize> = slots
        .iter()
        .enumerate()
        .filter_map(|(index, item)| item.as_ref().map(|item| (item.relative.clone(), index)))
        .collect();
    let mut ordered = Vec::with_capacity(slots.len());
    for relative in pinned.iter().chain(recent.iter()) {
        if let Some(index) = by_relative.get(relative)
            && let Some(item) = slots[*index].take()
        {
            ordered.push(item);
        }
    }
    for item in slots.into_iter().flatten() {
        ordered.push(item);
    }
    ordered
}

/// The quick-open score, and the byte ranges of `candidate` the score came
/// from — one walk, so the row's marking cannot disagree with the ordering
/// that put it there. A second scorer for the highlight would drift.
///
/// A candidate whose lowercase form changes byte length gets no ranges: the
/// walk indexes the folded string, so those offsets would land on the wrong
/// bytes of the original (the same guard `match_ranges` uses).
fn fuzzy_score_spans(query: &str, candidate: &str) -> Option<(i32, Vec<std::ops::Range<usize>>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let query = query.to_lowercase();
    let folded = candidate.to_lowercase();
    let aligned = folded.len() == candidate.len();
    let mut query_chars = query.chars();
    let mut wanted = query_chars.next()?;
    let mut score = 0i32;
    let mut streak = 0i32;
    let mut matched = 0usize;
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    for (index, (offset, ch)) in folded.char_indices().enumerate() {
        if ch != wanted {
            streak = 0;
            continue;
        }
        score += 10 + streak * 6;
        let boundary = index == 0
            || matches!(
                folded.chars().nth(index.saturating_sub(1)),
                Some('/' | '\\' | ' ' | '_' | '-' | '.')
            );
        if boundary {
            score += 14;
        }
        streak += 1;
        matched += 1;
        if aligned {
            let end = offset + ch.len_utf8();
            // a run of matched characters marks as one span, not three
            match spans.last_mut() {
                Some(last) if last.end == offset => last.end = end,
                _ => spans.push(offset..end),
            }
        }
        let Some(next) = query_chars.next() else {
            break;
        };
        wanted = next;
    }
    if matched == query.chars().count() {
        Some((score - folded.len() as i32 / 8, spans))
    } else {
        None
    }
}

/// The score alone, for callers that only order: the palette wants the spans
/// too, so it calls [`fuzzy_score_spans`] directly. Kept for the scorer's own
/// tests, which read better without destructuring a pair.
#[cfg(test)]
fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    fuzzy_score_spans(query, candidate).map(|(score, _)| score)
}

fn find_tree_item(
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

/// Depth-first search of the note tree for a file name, case-insensitive like
/// Obsidian's link resolution.
fn find_note(items: &[Arc<notes_core::NotesTreeItem>], file: &str) -> Option<PathBuf> {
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

/// The toolbar glyph buttons' spoken names — the visible labels ("B", "H1")
/// are shorthand, not names.
fn format_label(format: &str) -> &'static str {
    match format {
        "bold" => "Bold",
        "italic" => "Italic",
        "strike" => "Strikethrough",
        "code" => "Inline code",
        "link" => "Insert link",
        "h1" => "Heading 1",
        "h2" => "Heading 2",
        "h3" => "Heading 3",
        "bullet" => "Bullet list",
        "numbered" => "Numbered list",
        "task" => "Task list",
        "quote" => "Quote",
        "codeblock" => "Code block",
        "hr" => "Horizontal rule",
        _ => "Format",
    }
}

fn char_to_byte(text: &str, char_ix: usize) -> usize {
    text.char_indices()
        .nth(char_ix)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

/// The note's folder under the store root, compacted to `~/…` when it lives
/// in the home folder. The head shows where the note sits, not its file name
/// again.
fn compact_path(store_root: &Path, path: &Path) -> String {
    let folder = path.parent().unwrap_or(path);
    let display = folder.display().to_string();
    let shown = match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && display.starts_with(&home) => {
            display.replacen(&home, "~", 1)
        }
        _ => display,
    };
    // a store root the app was handed: show it whole, not as the home prefix
    if shown.starts_with('~') || store_root.starts_with(std::env::var("HOME").unwrap_or_default()) {
        shown
    } else {
        folder.display().to_string()
    }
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

fn store_relative(store_root: &Path, path: &Path) -> String {
    path.strip_prefix(store_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|age| age.as_millis())
        .unwrap_or(0)
}

fn rewrite_path(path: &Path, old: &Path, new: &Path) -> PathBuf {
    if path == old {
        return new.to_path_buf();
    }
    match path.strip_prefix(old) {
        Ok(relative) => new.join(relative),
        Err(_) => path.to_path_buf(),
    }
}

fn match_ranges(text: &str, term: &str) -> Vec<std::ops::Range<usize>> {
    if term.is_empty() {
        return Vec::new();
    }
    let lower = text.to_lowercase();
    let term = term.to_lowercase();
    if lower.len() != text.len() {
        // Lowercasing changed the byte length (a non-ASCII case pair), so the
        // offsets would not map back to the original string.
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while let Some(found) = lower[start..].find(&term) {
        let begin = start + found;
        let end = begin + term.len();
        ranges.push(begin..end);
        start = end.max(begin + 1);
    }
    ranges
}

fn highlighted_excerpt(window: &mut Window, text: &str, term: &str) -> gpui::AnyElement {
    let mut style = window.text_style();
    style.font_size = gpui::AbsoluteLength::Pixels(px(theme::font_meta()));
    style.color = theme::text_faint().into();
    let highlight = gpui::HighlightStyle {
        background_color: Some(theme::accent_soft().into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let highlights: Vec<_> = match_ranges(text, term)
        .into_iter()
        .map(|range| (range, highlight))
        .collect();
    gpui::StyledText::new(text.to_string())
        .with_default_highlights(&style, highlights)
        .into_any_element()
}

fn rewrite_pref_list(list: &mut [String], store_root: &Path, old: &Path, new: &Path) {
    for entry in list {
        let absolute = store_root.join(&*entry);
        let rewritten = rewrite_path(&absolute, old, new);
        if rewritten != absolute {
            *entry = store_relative(store_root, &rewritten);
        }
    }
}

fn menu_item(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    keycap: Option<&'static str>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    menu_button(id, label, keycap, false, on_click)
}

fn menu_item_danger(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    keycap: Option<&'static str>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    menu_button(id, label, keycap, true, on_click)
}

/// One row of the row/tab menus: the kit's `controls::menu_row`, so the row
/// takes the family's 32 height, its 3 padding and its truncating label
/// instead of an app-side copy. The row's `id` is the element selector and
/// its keycap carries the kit's `menu-key-<keys>` tag.
fn menu_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    keycap: Option<&'static str>,
    danger: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    warpui_kit_core::controls::menu_row(
        id,
        label,
        keycap.map(SharedString::from),
        danger,
        theme::font_body(),
        on_click,
    )
}

/// The note's age for the head's right side: now, 5m, 2h, 3d.
///
/// `stat` is a syscall, and the head re-renders on every keystroke and every
/// caret move — so the answer is cached per path and recomputed only once the
/// bucket it prints could have changed (a minute for "now", an hour for "5m",
/// a day for "2h"). A miss on a path we just asked about is cached too: the
/// old version re-stat'ed a missing file on every frame.
fn edited_age(path: &Path, cache: &mut Option<(PathBuf, String, std::time::Instant)>) -> String {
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

/// A note's age as the list and the head print it: now, 5m, 2h, 3d.
fn age_label(modified: Option<std::time::SystemTime>) -> String {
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
        self.reload_tree();
        if std::mem::take(&mut self.note_names_stale) {
            let mut names = Vec::new();
            collect_note_names(&self.tree, &mut names);
            self.editor
                .update(cx, |state, cx| state.set_note_names(names, cx));
        }
        // value() hands out a SharedString (a refcount bump); the per-frame
        // work below stays allocation-free on &str so a long note does not
        // re-copy its whole text every keystroke
        let editor_text = self.editor.read(cx).value();
        let dirty = self.open_note.is_some() && editor_text.as_ref() != self.saved_text.as_str();
        let page_focus = self.page_focus.clone();
        let mut root = div()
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
                if help_key && (control || !in_field) {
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
                if control && event.keystroke.key == "s" {
                    this.save_current(cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "n" {
                    this.open_create_form(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.key == "\\" {
                    this.toggle_list(cx);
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
                    this.open_palette(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.modifiers.shift && event.keystroke.key == "f" {
                    this.open_search_results(window, cx);
                    cx.stop_propagation();
                } else if control && event.keystroke.modifiers.shift && event.keystroke.key == "e" {
                    // the way back from the editor lands on the list that is
                    // drawn, not on the tree the Pinned scope replaced
                    let focus = this.list_focus().clone();
                    window.focus(&focus, cx);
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
                } else if control && event.keystroke.key == "," {
                    this.set_section(
                        match this.section {
                            Section::Settings => Section::Notes,
                            Section::Notes | Section::About => Section::Settings,
                        },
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
                } else if event.keystroke.key == "escape" && this.running_open {
                    this.running_open = false;
                    cx.notify();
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
                    .child(self.render_body(dirty, window, cx)),
            )
            .relative();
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
        if let Some(toasts) = self.render_toasts(cx) {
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
        root
    }
}

impl NotesPage {
    /// The list pane's visibility, wherever it is toggled from — the state
    /// and its remembered copy move together.
    fn toggle_list(&mut self, cx: &mut Context<Self>) {
        self.list_visible = !self.list_visible;
        self.prefs.list_visible = self.list_visible;
        self.prefs.save();
        cx.notify();
    }

    /// The rail's open section, remembered so a restart reopens it.
    fn set_section(&mut self, section: Section, cx: &mut Context<Self>) {
        // a real switch into About re-scans; clicking the rail item that is
        // already open must not throw the landed list away
        if section == Section::About && self.section != Section::About {
            self.refresh_about_members(cx);
        }
        // the tab strip only exists in Notes; a menu left over it must not
        // float above Settings or About
        if section != Section::Notes {
            self.tab_menu = None;
        }
        self.section = section;
        self.prefs.section = match section {
            Section::Notes => "notes",
            Section::About => "about",
            Section::Settings => "settings",
        }
        .into();
        self.prefs.save();
        cx.notify();
    }

    /// Re-reads the installed family off the UI thread: `detect_installed`
    /// spawns `<sibling> --version` for every installed app and waits on its
    /// process, so it must never run inside a frame. The seeded row stays on
    /// screen until the answer lands, and a scan already in flight owns the
    /// members it will replace. Entering About is the only caller, besides a
    /// launch that opens on About: a screen nobody visits costs no processes.
    fn refresh_about_members(&mut self, cx: &mut Context<Self>) {
        use warpui_kit_core::about;

        if self.about_scanning {
            return;
        }
        self.about_scanning = true;
        // a frame is what moves the chip and the OS title onto the scan
        cx.notify();
        cx.spawn(async move |this, cx| {
            let build = warpui_kit_core::build_info!();
            let members = cx
                .background_executor()
                .spawn(async move { about::detect_installed(about::AppId::Notes, &build) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                this.about_scanning = false;
                if !members.is_empty() {
                    this.about_members = members;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The rail: the tree and editor's section, with Settings pinned to the
    /// bottom.
    fn render_rail(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let section = self.section;
        shell::rail()
            .debug_selector(|| "notes-rail".into())
            .child(
                shell::rail_item(
                    "rail-notes",
                    "icons/icon-note.svg",
                    "Notes",
                    section == Section::Notes,
                )
                .debug_selector(|| "rail-notes".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_section(Section::Notes, cx);
                })),
            )
            .child(div().flex_1())
            .child(
                shell::rail_item(
                    "rail-about",
                    "icons/icon-about.svg",
                    "About",
                    section == Section::About,
                )
                .debug_selector(|| "rail-about".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_section(Section::About, cx);
                })),
            )
            .child(
                shell::rail_item(
                    "rail-settings",
                    "icons/icon-cog.svg",
                    "Settings",
                    section == Section::Settings,
                )
                .debug_selector(|| "rail-settings".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_section(Section::Settings, cx);
                })),
            )
            .into_any_element()
    }

    /// The strip under the titlebar: the list's own tab, then one per open
    /// note. The family's shape — `shell::tab_strip()` on the window chrome,
    /// the selected tab joining the surface under it.
    fn render_tab_strip(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // the editor's SharedString, not a copy: a long note must not be
        // re-allocated into a String on every frame (the same refcount-only
        // rule the list rows follow)
        let active_text = self.editor.read(cx).value();
        let tabs: Vec<TabChip> = self
            .open_tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let dirty = if index == self.active_tab {
                    active_text.as_ref() != self.saved_text.as_str()
                } else {
                    self.dirty.contains_key(&tab.path) || tab.conflict
                };
                let title = tab
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| "untitled".into());
                TabChip {
                    title,
                    active: index == self.active_tab,
                    dirty,
                    preview: tab.preview,
                }
            })
            .collect();
        let mut strip = shell::tab_strip()
            .id("notes-tab-strip")
            .debug_selector(|| "notes-tab-strip".into())
            .overflow_x_scroll()
            // the list's own tab, as station's "Repositories": it names the
            // pane below and gives the strip a resting selection
            .child(
                shell::strip_tab(
                    "notes-strip-home",
                    "Notes",
                    tabs.is_empty(),
                    theme::surface(),
                )
                .debug_selector(|| "notes-strip-home".into())
                .flex_shrink_0()
                .child(icon(
                    "icons/icon-note.svg",
                    px(theme::icon_small()),
                    theme::text_dim(),
                ))
                .child("Notes")
                .on_click(cx.listener(|this, _, window, cx| {
                    // the strip's home tab names the list pane, whichever
                    // scope it is showing
                    let focus = this.list_focus().clone();
                    window.focus(&focus, cx);
                    cx.notify();
                })),
            );
        for (index, chip) in tabs.iter().enumerate() {
            strip = strip.child(
                shell::strip_tab(
                    SharedString::from(format!("note-tab-{index}")),
                    chip.title.clone(),
                    chip.active,
                    theme::panel(),
                )
                .debug_selector(move || format!("note-tab-{index}"))
                .flex_shrink_0()
                .on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() > 1 {
                            this.keep_tab(index, window, cx);
                        } else {
                            this.activate_tab(index, window, cx);
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab(index, window, cx);
                    }),
                )
                // The menu acts on the tab under the pointer: opening it must
                // not also activate or keep the tab.
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        this.open_tab_menu(index, event.position, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        // a preview tab is italic, as in VS Code
                        .when(chip.preview, |title| title.italic())
                        .child(chip.title.clone()),
                )
                .when(chip.dirty, |tab| {
                    tab.child(
                        div()
                            .flex_shrink_0()
                            .size(px(6.))
                            .rounded_full()
                            .bg(theme::CHANGES),
                    )
                })
                .child(
                    div()
                        .id(("note-tab-close", index as u64))
                        .debug_selector(move || format!("note-tab-close-{index}"))
                        .a11y_button("Close tab")
                        .cursor_pointer()
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .p_0p5()
                        .hover(|close| close.bg(theme::raised()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_tab(index, window, cx);
                        }))
                        .child(icon(
                            "icons/icon-close.svg",
                            px(theme::active_tokens().icon_nano),
                            theme::text_faint(),
                        )),
                ),
            );
        }
        strip = strip.child(
            div()
                .id("notes-tab-new")
                .debug_selector(|| "notes-tab-new".into())
                .a11y_button("New tab")
                .cursor_pointer()
                .flex_shrink_0()
                .size(px(26.))
                .ml_1()
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|button| button.bg(theme::raised()))
                .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx)))
                .child(icon(
                    "icons/icon-plus.svg",
                    px(theme::icon_tiny()),
                    theme::text_muted(),
                )),
        );
        strip.into_any_element()
    }

    fn render_context_panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tab_button = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .a11y_tab(label, active)
                .relative()
                .cursor_pointer()
                .h(px(theme::scaled(32.)))
                .px_2()
                .flex()
                .items_center()
                .text_size(px(theme::font_row_meta()))
                .when(active, |button| {
                    button
                        .text_color(theme::text())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(2.))
                                .child(motion::grow_mark(
                                    SharedString::from(format!("context-tab-mark-{id}")),
                                    theme::accent(),
                                )),
                        )
                })
                .when(!active, |button| {
                    button
                        .text_color(theme::text_dim())
                        .hover(|button| button.text_color(theme::text()))
                })
                .child(label)
        };
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(theme::scaled(36.)))
            .border_b_1()
            .border_color(theme::hairline());
        for tab in [ContextTab::Outline, ContextTab::Links] {
            let (id, label) = match tab {
                ContextTab::Outline => ("context-tab-outline", "Outline"),
                ContextTab::Links => ("context-tab-links", "Links"),
            };
            header = header.child(tab_button(id, label, self.context_tab == tab).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.set_context_tab(tab, cx);
                }),
            ));
        }
        header = header
            .child(div().flex_1())
            .child(
                div()
                    .id("context-refresh")
                    .debug_selector(|| "context-refresh".into())
                    .a11y_button("Refresh panel")
                    .cursor_pointer()
                    .rounded(px(4.))
                    .p_0p5()
                    .hover(|button| button.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.context_tab == ContextTab::Links {
                            this.refresh_backlinks(cx);
                        } else {
                            this.outline_cache = None;
                            cx.notify();
                        }
                    }))
                    .child(icon(
                        "icons/icon-refresh.svg",
                        px(theme::icon_tiny()),
                        theme::text_faint(),
                    )),
            )
            .child(
                div()
                    .id("context-close")
                    .debug_selector(|| "context-close".into())
                    .a11y_button("Close panel")
                    .cursor_pointer()
                    .rounded(px(4.))
                    .p_0p5()
                    .hover(|button| button.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.context_open = false;
                        cx.notify();
                    }))
                    .child(icon(
                        "icons/icon-close.svg",
                        px(theme::icon_tiny()),
                        theme::text_faint(),
                    )),
            );

        let mut list = div()
            .id("context-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2();
        match self.context_tab {
            ContextTab::Outline => {
                let headings = self.outline_headings(cx);
                if headings.is_empty() {
                    list = list.child(
                        div()
                            .px_2()
                            .py_2()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child("No headings."),
                    );
                }
                for (index, heading) in headings.iter().enumerate() {
                    let byte = heading.byte;
                    list = list.child(
                        div()
                            .id(("context-heading", index as u64))
                            .debug_selector(move || format!("context-heading-{index}"))
                            .a11y_button(format!("Jump to {}", heading.label))
                            .cursor_pointer()
                            .rounded(px(4.))
                            .py_0p5()
                            .pl(px(6. + heading.level.saturating_sub(1) as f32 * 10.))
                            .pr_2()
                            .truncate()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_dim())
                            .hover(|row| row.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.editor.update(cx, |editor, cx| {
                                    editor.focus(window, cx);
                                    editor.set_selected_range(byte..byte, cx);
                                });
                                cx.notify();
                            }))
                            .child(heading.label.clone()),
                    );
                }
            }
            ContextTab::Links => {
                if self.backlinks_building {
                    // never motion alone: the scan names itself, the animated
                    // element carries the words in the accessibility tree
                    list = list.child(
                        div()
                            .id("backlinks-scanning")
                            .debug_selector(|| "backlinks-scanning".into())
                            .role(gpui::Role::Status)
                            .aria_label("Scanning notes")
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_2()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(motion::spinner(
                                "backlinks-spinner",
                                "icons/icon-spinner.svg",
                                px(theme::icon_tiny()),
                                theme::accent_ink(),
                            ))
                            .child("Scanning notes…"),
                    );
                } else if self.backlinks.is_empty() {
                    list = list.child(
                        div()
                            .px_2()
                            .py_2()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child("No backlinks."),
                    );
                }
                for (index, link) in self.backlinks.iter().enumerate() {
                    let path = link.path.clone();
                    list = list.child(
                        div()
                            .id(("context-link", index as u64))
                            .debug_selector(move || format!("context-link-{index}"))
                            .a11y_button(format!("Open {}", link.title))
                            .cursor_pointer()
                            .rounded(px(4.))
                            .px_2()
                            .py_1()
                            .flex()
                            .flex_col()
                            .hover(|row| row.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_note_anywhere(path.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(theme::font_body()))
                                    .text_color(theme::text())
                                    .child(link.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(theme::font_meta()))
                                    .text_color(theme::text_faint())
                                    .child(link.relative.clone()),
                            ),
                    );
                }
                // the scan caps at 200 links: say so once at the list's foot
                if self.backlinks_capped {
                    list = list.child(
                        div()
                            .id("backlinks-capped")
                            .debug_selector(|| "backlinks-capped".into())
                            .role(gpui::Role::Status)
                            .px_2()
                            .py_1()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_muted())
                            .child(format!("Showing the first {BACKLINK_CAP} links.")),
                    );
                }
            }
        }

        div()
            .id("notes-context-panel")
            .debug_selector(|| "notes-context-panel".into())
            .w(px(theme::CONTEXT_WIDTH))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(theme::border_light())
            .bg(theme::panel())
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }

    /// Everything right of the rail: the list and the editor (or Settings).
    fn render_body(
        &mut self,
        dirty: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match self.section {
            Section::About => self.render_about(cx),
            Section::Settings => self.render_settings(window, cx),
            Section::Notes => {
                let mut panes = shell::panes().min_w_0();
                if self.list_visible {
                    panes = panes
                        .child(self.render_tree(window, cx))
                        .child(self.render_splitter(cx));
                }
                // the head spans the pane; the text keeps its reading measure
                let head = self
                    .open_note
                    .is_some()
                    .then(|| self.render_editor_head(dirty, cx));
                let body = div()
                    .id("notes-editor-body")
                    .debug_selector(|| "notes-editor-body".into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(px(theme::scaled(shell::READING_WIDTH)))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .when(self.open_note.is_some() && self.conflict, |column| {
                        column.child(self.render_conflict_bar(cx))
                    })
                    .when(self.find_open, |column| {
                        column.child(self.render_find_bar(window, cx))
                    })
                    .child(self.render_editor(cx))
                    .when(self.open_note.is_some(), |column| {
                        column.child(self.render_status_bar(cx))
                    });
                let body_key = SharedString::from(match self.open_note.as_ref() {
                    Some(path) => format!("note-body-{}", path.display()),
                    None => "note-body-empty".to_string(),
                });
                let mut detail = div()
                    .id("notes-detail")
                    .debug_selector(|| "notes-detail".into())
                    .flex()
                    .flex_row()
                    .flex_1()
                    .w_full()
                    .h_full()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("notes-editor-column")
                            .debug_selector(|| "notes-editor-column".into())
                            .flex_1()
                            .flex_shrink(1.)
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .children(head)
                            .child(motion::enter(body_key, body)),
                    );
                if self.context_open {
                    detail = detail.child(self.render_context_panel(window, cx));
                }
                let panes = panes.child(shell::detail_pane().child(detail));
                // titlebar, then the strip over the whole stage, then the two
                // panes — station's stack
                shell::stage()
                    .child(self.render_tab_strip(cx))
                    .child(panes)
                    .into_any_element()
            }
        }
    }

    /// The drag edge between the list and the detail.
    fn render_splitter(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let drag_state = self.splitter_drag.clone();
        let drag_for_paint = self.splitter_drag.clone();
        let weak = cx.weak_entity();
        let width_now = self.prefs.list_width;
        div()
            .id("notes-splitter")
            .relative()
            .w(px(SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(theme::well())
            .cursor_col_resize()
            .hover(|s| s.bg(theme::line_strong()))
            .on_mouse_down(
                MouseButton::Left,
                move |event: &gpui::MouseDownEvent, _, cx| {
                    drag_state.set(Some((event.position.x, width_now)));
                    cx.stop_propagation();
                },
            )
            .child(
                canvas(
                    // this gpui rev: canvas(prepaint, paint) — on_mouse_event
                    // must register from the second closure, prepaint panics
                    // on it
                    |_, _, _| {},
                    move |_, _, window, _| {
                        // registered during paint, as this gpui rev requires
                        if drag_for_paint.get().is_some() {
                            let drag = drag_for_paint.clone();
                            window.on_mouse_event(
                                move |event: &gpui::MouseMoveEvent, phase, _window, cx| {
                                    if phase != gpui::DispatchPhase::Bubble {
                                        return;
                                    }
                                    let Some((start_x, start_width)) = drag.get() else {
                                        return;
                                    };
                                    match event.pressed_button {
                                        Some(MouseButton::Left) => {
                                            let delta = (event.position.x - start_x).as_f32();
                                            if let Some(page) = weak.upgrade() {
                                                page.update(cx, |page, cx| {
                                                    page.prefs.list_width = shell::clamp_list_width(
                                                        start_width + delta,
                                                    );
                                                    cx.notify();
                                                });
                                            }
                                        }
                                        _ => {
                                            drag.set(None);
                                            if let Some(page) = weak.upgrade() {
                                                page.update(cx, |page, _| page.prefs.save());
                                            }
                                            cx.stop_propagation();
                                        }
                                    }
                                },
                            );
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }

    /// The toast stack, bottom right: errors carry a close button and a
    /// danger border; everything leaves on its own. Painted last so it rides
    /// above the tree and the editor.
    fn render_toasts(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if let Some(notice) = &self.notice
            && notice.expires <= std::time::Instant::now()
        {
            self.notice = None;
        }
        let notice = self.notice.clone()?;
        let error = notice.kind == NoticeKind::Error;
        let mut toast = div()
            .id("notes-toast")
            .debug_selector(|| "notes-toast".into())
            .role(gpui::Role::Alert)
            .aria_label(notice.text.clone())
            .occlude()
            .max_w(px(420.))
            .flex()
            .flex_row()
            .items_start()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(if error {
                theme::tint(theme::DANGER)
            } else {
                gpui::Hsla::from(theme::hairline())
            })
            .bg(theme::overlay())
            .shadow_lg()
            .p_2p5()
            .child(icon(
                if error {
                    "icons/icon-alert.svg"
                } else {
                    "icons/icon-info.svg"
                },
                px(theme::icon_small()),
                if error {
                    theme::DANGER
                } else {
                    theme::text_dim()
                },
            ))
            .child(
                div()
                    .min_w_0()
                    .text_size(px(theme::font_body()))
                    .text_color(if error {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(notice.text.clone()),
            );
        if let Some(action) = notice.action.clone() {
            toast = toast.child(
                div()
                    .id("notes-toast-action")
                    .debug_selector(|| "notes-toast-action".into())
                    .a11y_button("Undo")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .px_2()
                    .py_0p5()
                    .text_size(px(theme::font_control()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent_ink())
                    .hover(|style| style.bg(theme::raised()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.notice = None;
                        match action.clone() {
                            NoticeAction::UndoTrash { entry, reopen } => {
                                this.undo_trash(entry, reopen, window, cx);
                            }
                            NoticeAction::UndoEmptyTrash { batch } => {
                                this.undo_empty_trash(batch, window, cx);
                            }
                        }
                    }))
                    .child("Undo"),
            );
        }
        if error {
            toast = toast.child(
                div()
                    .id("notes-toast-close")
                    .a11y_button("Dismiss notification")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .p_0p5()
                    .hover(|s| s.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
                    .child(icon(
                        "icons/icon-close.svg",
                        px(theme::active_tokens().icon_nano),
                        theme::text_faint(),
                    )),
            );
        }
        Some(
            div()
                .absolute()
                .bottom_3()
                .right_3()
                .flex()
                .flex_col()
                .items_end()
                // The animation sets `position: relative` for its rise; it must
                // live INSIDE the absolute layer or the toast joins the root
                // flex column and pushes the whole page up.
                .child(motion::enter(("toast-enter", notice.seq), toast))
                .into_any_element(),
        )
    }

    fn render_row_menu(&mut self, cx: &mut Context<Self>, menu: RowMenu) -> gpui::AnyElement {
        // anchored measures the card and snaps it inside the window, so a
        // menu opened near the bottom edge moves up instead of running past it
        let at = point(px(menu.x), px(menu.y));
        let path = menu.path.clone();
        let is_folder = menu.is_folder;
        let pinned = self.is_pinned(&path);
        // The tree's row keys belong to the All scope: the pinned list is a
        // flat list with no cursor and answers none of them, so its menu
        // prints no keycaps.
        let keycaps = self.list_scope == ListScope::All;
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-row-menu")
            .debug_selector(|| "notes-row-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-menu-open",
                "Open",
                keycaps.then_some("Enter"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.open_tree_entry(path.clone(), is_folder, window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-open-tab",
                "Open in new tab",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.tree_cursor = Some(path.clone());
                        this.open_note_new_tab(path.clone(), window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-rename",
                "Rename…",
                keycaps.then_some("F2"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.start_prompt(PromptKind::Rename, path.clone(), window, cx);
                    }
                }),
            ))
            .when(!is_folder, |card| {
                card.child(menu_item(
                    "notes-menu-duplicate",
                    "Duplicate",
                    keycaps.then_some("Ctrl D"),
                    cx.listener({
                        let path = path.clone();
                        move |this, _, window, cx| {
                            this.row_menu = None;
                            this.duplicate_path(path.clone(), window, cx);
                        }
                    }),
                ))
            })
            .child(menu_item(
                "notes-menu-move",
                "Move to folder…",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.open_folder_picker(path.clone(), window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-new-note",
                "New note here",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.new_note_here(path.clone(), window, cx);
                    }
                }),
            ))
            // the picker is always offered: a store with no templates gets a
            // card that says where they live, which is how a user finds out
            .child(menu_item(
                "notes-menu-new-from-template",
                "New from template…",
                None,
                cx.listener(|this, _, _, cx| {
                    // the picker stands where this menu stood; the two never
                    // draw together
                    this.template_menu = this.row_menu.as_ref().map(|menu| TemplateMenu {
                        x: menu.x,
                        y: menu.y,
                    });
                    this.row_menu = None;
                    cx.notify();
                }),
            ))
            .child(menu_item(
                "notes-menu-todays-note",
                "Today's note",
                None,
                cx.listener(|this, _, window, cx| {
                    this.open_todays_note(window, cx);
                }),
            ))
            .child(menu_item(
                "notes-menu-new-folder",
                "New folder…",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        let target = if is_folder {
                            path.clone()
                        } else {
                            path.parent().map(Path::to_path_buf).unwrap_or(path.clone())
                        };
                        this.start_prompt(PromptKind::NewFolder, target, window, cx);
                    }
                }),
            ))
            .child(div().h(px(1.)).my_1().bg(theme::hairline()))
            .child(menu_item(
                "notes-menu-copy-path",
                "Copy path",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.copy_entry_path(&path, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-pin",
                if pinned { "Unpin note" } else { "Pin note" },
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.toggle_pin(&path, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-trash-dialog",
                "Trash…",
                None,
                cx.listener(|this, _, window, cx| {
                    this.open_trash_dialog(window, cx);
                }),
            ))
            .child(menu_item_danger(
                "notes-menu-trash",
                "Move to Trash",
                keycaps.then_some("Del"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.trash_path(path.clone(), window, cx);
                    }
                }),
            ));
        div()
            .id("notes-row-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .child(
                anchored()
                    .anchor(gpui::Anchor::TopLeft)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .into_any_element()
    }

    /// The template picker: one row per `<store>/.warp-notes/templates/*.md`,
    /// anchored where the row menu it opened from sat. Picking one opens the
    /// create form in the folder the plain new note lands in.
    fn render_template_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: TemplateMenu,
    ) -> gpui::AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let templates = templates::list_templates(&self.store_root);
        let mut card = warpui_kit_core::controls::popover_card()
            .id("notes-template-menu")
            .debug_selector(|| "notes-template-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if templates.is_empty() {
            card = card.child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_dim())
                    .child("No templates yet — add one under .warp-notes/templates"),
            );
        }
        for template in templates {
            // one row per file: the selector carries the stem, so the probe
            // and the user read the same name
            let selector = format!("notes-template-{}", template.name);
            let label = template.name.clone();
            card = card.child(menu_item(
                selector,
                label,
                None,
                cx.listener(move |this, _, window, cx| {
                    this.template_menu = None;
                    this.open_create_form_from_template(&template, window, cx);
                }),
            ));
        }
        div()
            .id("notes-template-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.template_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.template_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .child(
                anchored()
                    .anchor(gpui::Anchor::TopLeft)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .into_any_element()
    }

    /// The list head's `+` menu: the plain form the button beside it already
    /// opens, the template picker, and the day. Both cards the picker needs
    /// stand in the same place, so the menu hands its anchor over.
    fn render_create_menu(&mut self, cx: &mut Context<Self>, menu: CreateMenu) -> gpui::AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-create-menu")
            .debug_selector(|| "notes-create-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-menu-head-new-note",
                "New note…",
                None,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.open_create_form(window, cx);
                }),
            ))
            .child(menu_item(
                "notes-menu-head-new-from-template",
                "New from template…",
                None,
                cx.listener(|this, _, _, cx| {
                    this.template_menu = this.create_menu.as_ref().map(|menu| TemplateMenu {
                        x: menu.x,
                        y: menu.y,
                    });
                    this.create_menu = None;
                    cx.notify();
                }),
            ))
            .child(menu_item(
                "notes-menu-head-todays-note",
                "Today's note",
                None,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.open_todays_note(window, cx);
                }),
            ));
        div()
            .id("notes-create-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .child(
                anchored()
                    .anchor(gpui::Anchor::TopLeft)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .into_any_element()
    }

    /// The tab strip's right-click menu: same popover card and scrim as the
    /// tree row menu, anchored where the pointer opened it.
    fn render_tab_menu(&self, cx: &mut Context<Self>, menu: TabMenu) -> gpui::AnyElement {
        // anchored measures the card and snaps it inside the window, so a tab
        // menu never runs off an edge of a narrow window
        let at = point(px(menu.x), px(menu.y));
        let index = menu.index;
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-tab-menu")
            .debug_selector(|| "notes-tab-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-tab-menu-close",
                "Close",
                Some("Ctrl W"),
                cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_tab(index, window, cx);
                }),
            ))
            .child(menu_item(
                "notes-tab-menu-close-others",
                "Close other tabs",
                None,
                cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_other_tabs(index, window, cx);
                }),
            ))
            .child(menu_item(
                "notes-tab-menu-close-right",
                "Close tabs to the right",
                None,
                cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_tabs_to_the_right(index, window, cx);
                }),
            ));
        div()
            .id("notes-tab-menu-scrim")
            .debug_selector(|| "notes-tab-menu-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.tab_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.tab_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .child(
                anchored()
                    .anchor(gpui::Anchor::TopLeft)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .into_any_element()
    }

    fn render_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        prompt: PromptState,
    ) -> gpui::AnyElement {
        let kind = prompt.kind;
        let hint = match kind {
            PromptKind::Rename => "The name becomes the file name. Notes keep their .md extension.",
            PromptKind::NewFolder => "The folder is created under the selected folder.",
        };
        let card = div()
            .id("notes-prompt-card")
            .debug_selector(|| "notes-prompt-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PROMPT_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    this.confirm_prompt(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" {
                    this.prompt = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .text_size(px(theme::font_brand()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(kind.title()),
            )
            .child(
                div()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_muted())
                    .child(hint),
            )
            .child(warpui_kit_core::field::text(
                "notes-prompt-input",
                &self.prompt_input,
                window,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        div()
                            .id("notes-prompt-cancel")
                            .debug_selector(|| "notes-prompt-cancel".into())
                            .a11y_button("Cancel")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_3()
                            .flex()
                            .items_center()
                            .text_size(px(theme::font_control()))
                            .text_color(theme::text_muted())
                            .hover(|style| style.bg(theme::raised()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt = None;
                                this.restore_focus(window, cx);
                                cx.notify();
                            }))
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("notes-prompt-confirm")
                            .debug_selector(|| "notes-prompt-confirm".into())
                            .a11y_button(kind.confirm())
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_3()
                            .flex()
                            .items_center()
                            .bg(theme::accent())
                            .text_color(theme::on_accent())
                            .text_size(px(theme::font_control()))
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_prompt(window, cx);
                            }))
                            .child(kind.confirm()),
                    ),
            );
        div()
            .id("notes-prompt-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.prompt = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// The "Move to folder…" card: a filter field over the scope's real
    /// folders. It is the palette's shell — a scrim, an occluding card, a
    /// `uniform_list` of rows and the same Home/End capture — because a
    /// keyboard list this app already has should not grow a second dialect.
    fn render_folder_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let rows = self.folder_picker_matches(cx);
        let row_count = rows.len();
        let selected = self.folder_picker_selected.min(row_count.saturating_sub(1));
        self.folder_picker_selected = selected;
        let target = self
            .folder_picker
            .as_ref()
            .map(|picker| picker.target.clone());
        let target_name = target
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let footer = if row_count == 0 {
            "Enter to move · Esc to close · no folders match".to_string()
        } else {
            "Enter to move · Esc to close · ↑↓ Home End to choose".to_string()
        };
        let labels: Vec<String> = rows
            .iter()
            .map(|path| self.folder_picker_label(path))
            .collect();
        // `uniform_list` lays out only the rows on screen: a store with
        // hundreds of folders renders a viewport, and the keyboard scrolls
        // the selection into view.
        let list: gpui::AnyElement = if rows.is_empty() {
            div()
                .px_2()
                .py_4()
                .text_size(px(theme::font_body()))
                .text_color(theme::text_faint())
                .child("No folders.")
                .into_any_element()
        } else {
            let targets = Rc::new(rows);
            let labels = Rc::new(labels);
            let visible = row_count.min(FOLDER_PICKER_VISIBLE_ROWS);
            uniform_list(
                SharedString::from("folder-picker-rows"),
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|index| {
                            this.render_folder_picker_row(
                                &targets[index],
                                &labels[index],
                                index,
                                window,
                                cx,
                            )
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.folder_picker_scroll)
            .h(px(folder_picker_row_height() * visible as f32))
            .flex_shrink_0()
            .debug_selector(|| "folder-picker-rows".into())
            .into_any_element()
        };
        let card = div()
            .id("folder-picker")
            .debug_selector(|| "folder-picker".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PALETTE_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(theme::font_brand()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .truncate()
                            .child(format!("Move {target_name} to…")),
                    )
                    .child(
                        div()
                            .id("folder-picker-close")
                            .debug_selector(|| "folder-picker-close".into())
                            .a11y_button("Cancel")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .px_2()
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .flex()
                            .items_center()
                            .text_size(px(theme::font_control()))
                            .text_color(theme::text_muted())
                            .hover(|style| style.bg(theme::raised()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_folder_picker(window, cx);
                            }))
                            .child("Cancel"),
                    ),
            )
            .child(
                div()
                    // Home/End have to win over the caret: a single-line input
                    // binds both unconditionally and its own handler runs
                    // before any key listener above it, so the capture phase is
                    // the one place a Home moves the row and not the caret.
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveHome, _, cx| {
                            this.move_folder_picker_selection(list_nav::ListKey::Home, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveEnd, _, cx| {
                            this.move_folder_picker_selection(list_nav::ListKey::End, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => this.close_folder_picker(window, cx),
                                "down" => {
                                    this.move_folder_picker_selection(list_nav::ListKey::Down, cx)
                                }
                                "up" => {
                                    this.move_folder_picker_selection(list_nav::ListKey::Up, cx)
                                }
                                "pageup" | "page_up" => {
                                    this.move_folder_picker_selection(list_nav::ListKey::PageUp, cx)
                                }
                                "pagedown" | "page_down" => this
                                    .move_folder_picker_selection(list_nav::ListKey::PageDown, cx),
                                "enter" => this.pick_folder(window, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .child(warpui_kit_core::field::text(
                        "folder-picker-input",
                        &self.folder_picker_input,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("folder-picker-list-box")
                    .debug_selector(|| "folder-picker-list".into())
                    .max_h(px(
                        folder_picker_row_height() * FOLDER_PICKER_VISIBLE_ROWS as f32
                    ))
                    .child(list),
            )
            .child(
                div()
                    .debug_selector(|| "folder-picker-footer".into())
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(footer),
            );
        div()
            .id("folder-picker-scrim")
            .debug_selector(|| "folder-picker-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .px_4()
            .pb_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_folder_picker(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// One folder row: its store-relative path, `/` for the scope root. A
    /// press picks it, the way Enter picks the selected row.
    fn render_folder_picker_row(
        &mut self,
        path: &Path,
        label: &str,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = index == self.folder_picker_selected;
        let path = path.to_path_buf();
        let a11y = format!("Move to {label}");
        div()
            .id(("folder-picker-row", index as u64))
            .debug_selector(move || format!("folder-picker-row-{index}"))
            .a11y_option(a11y, selected)
            .cursor_pointer()
            .rounded(px(6.))
            .px_2()
            .h(px(folder_picker_row_height()))
            .flex()
            .items_center()
            .when(selected, |row| row.bg(theme::raised()))
            .hover(|row| row.bg(theme::raised()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.folder_picker_selected = index;
                this.pick_folder_path(path.clone(), window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .font_family(SharedString::from(theme::code_font()))
                    .text_size(px(theme::font_mono_meta()))
                    .text_color(theme::text_dim())
                    .child(label.to_string()),
            )
            .into_any_element()
    }

    /// A row press: the same move the keyboard's Enter makes, with the index
    /// already set by the row's own handler.
    fn pick_folder_path(&mut self, parent: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.folder_picker.clone() else {
            return;
        };
        // `move_entry` answers `Ok(target)` for an unchanged destination, so a
        // folder picked as its own new home would close the card and claim a
        // move that did not happen. Refuse it here, in the same voice
        // `move_entry` uses for the descendant case.
        if parent == picker.target {
            self.notice(
                cx,
                NoticeKind::Error,
                "a folder cannot be moved into itself",
            );
            return;
        }
        let was_folder = picker.target.is_dir();
        match notes_core::move_entry(&picker.scope, &picker.target, &parent) {
            Ok(new_path) => {
                self.folder_picker = None;
                self.restore_focus(window, cx);
                self.after_path_change(&picker.target, &new_path, window, cx);
                // picking the folder it already lives in is a no-op, not a
                // move: closing quietly beats a toast that claims otherwise
                if new_path != picker.target {
                    self.notice(
                        cx,
                        NoticeKind::Info,
                        if was_folder {
                            "folder moved"
                        } else {
                            "note moved"
                        },
                    );
                }
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
        cx.notify();
    }

    fn render_trash_dialog(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let entries = crate::trash::list_trash(&self.store_root);
        let count = entries.len();
        // the arm draws a different control; the frame is the state
        let armed = self.trash_empty_armed;
        let now = now_ms();
        let mut list = div()
            .id("trash-list")
            .debug_selector(|| "trash-list".into())
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(360.))
            .overflow_y_scroll();
        if entries.is_empty() {
            list = list.child(
                div()
                    .py_4()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_faint())
                    .child("Trash is empty."),
            );
        }
        for (index, entry) in entries.iter().enumerate() {
            let entry = entry.clone();
            let label = entry.relative();
            let age = crate::trash::age_label(entry.deleted_at_ms, now);
            list = list.child(
                div()
                    .id(("trash-row", index as u64))
                    .debug_selector(move || format!("trash-row-{index}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .px_2()
                    .py_1p5()
                    .hover(|style| style.bg(theme::raised()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(SharedString::from(theme::code_font()))
                            .text_size(px(theme::font_mono_meta()))
                            .text_color(theme::text_dim())
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(age),
                    )
                    .child(
                        div()
                            .id(("trash-restore", index as u64))
                            .debug_selector(move || format!("trash-restore-{index}"))
                            .a11y_button("Restore")
                            .cursor_pointer()
                            .flex_shrink_0()
                            .rounded(px(6.))
                            .px_2()
                            .py_0p5()
                            .text_size(px(theme::font_control()))
                            .text_color(theme::accent_ink())
                            .hover(|style| style.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.restore_trash_entry(entry.clone(), window, cx);
                            }))
                            .child("Restore"),
                    ),
            );
        }

        let card = div()
            .id("notes-trash-dialog")
            .debug_selector(|| "notes-trash-dialog".into())
            .role(gpui::Role::Dialog)
            .track_focus(&self.trash_focus)
            .occlude()
            .w(px(theme::TRASH_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            // A press anywhere in the card but on the Empty control disarms the
            // confirmation: the row you were about to act on is the one you
            // pressed, so the arm belongs to the button, not the dialog.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.trash_empty_armed {
                        this.trash_empty_armed = false;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_trash_dialog(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(theme::font_brand()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child("Trash"),
                    )
                    .child(
                        div()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_muted())
                            .child(format!("{count} item(s)")),
                    ),
            )
            .child(
                div()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_muted())
                    .child("Deleted notes stay here for 30 days, then they are purged."),
            )
            .child(list)
            .when(self.trash_empty_armed, |card| {
                // the arm is an instruction, not just a color: the line under
                // the list says how to get out of it
                card.child(
                    div()
                        .id("trash-empty-hint")
                        .debug_selector(|| "trash-empty-hint".into())
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::DANGER)
                        .child(format!(
                            "Press “{}” to confirm. Escape or a press elsewhere cancels.",
                            empty_trash_label(count),
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .id("trash-empty")
                            // the armed state draws a different control, so a
                            // probe (and a screenshot diff) can tell them apart
                            .debug_selector(move || {
                                if armed {
                                    "trash-empty-confirm".into()
                                } else {
                                    "trash-empty".into()
                                }
                            })
                            .a11y_button(if armed {
                                empty_trash_label(count)
                            } else {
                                "Empty Trash".to_string()
                            })
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_3()
                            .flex()
                            .items_center()
                            .text_size(px(theme::font_control()))
                            .text_color(theme::DANGER)
                            // the same tint and height as before; the armed
                            // control fills with it so the second press reads
                            // as the dangerous one, not as a hover
                            .when(armed, |button| {
                                button
                                    .bg(theme::tint(theme::DANGER))
                                    .border_1()
                                    .border_color(theme::DANGER)
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .hover(|style| style.bg(theme::tint(theme::DANGER)))
                            // the press on this control is the arm, not "a
                            // press elsewhere": keep it from disarming itself
                            // on the way to the card's own handler
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.press_empty_trash(window, cx);
                            }))
                            .child(if armed {
                                empty_trash_label(count)
                            } else {
                                "Empty Trash".to_string()
                            }),
                    )
                    .child(
                        div()
                            .id("trash-close")
                            .debug_selector(|| "trash-close".into())
                            .a11y_button("Close Trash")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_3()
                            .flex()
                            .items_center()
                            .bg(theme::accent())
                            .text_color(theme::on_accent())
                            .text_size(px(theme::font_control()))
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_trash_dialog(window, cx);
                            }))
                            .child("Close"),
                    ),
            );
        div()
            .id("notes-trash-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_trash_dialog(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// Opens the keyboard sheet and gives it the keys, so no list or editor
    /// moves under the card.
    fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_open {
            return;
        }
        self.shortcut_open = true;
        window.focus(&self.shortcut_focus, cx);
        cx.notify();
    }

    /// Where this app parks a conflicted buffer: its own settings folder,
    /// beside the settings file, never the store.
    pub(crate) fn recovery_dir(&self) -> PathBuf {
        crate::recovery::dir(&crate::paths::AppPaths::config_dir())
    }

    /// Opens the Recovered buffers card. It comes from Settings, so the other
    /// overlays close and the card takes the keys.
    pub(crate) fn open_recovery_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.prompt = None;
        self.palette_open = false;
        self.shortcut_open = false;
        self.search_results_open = false;
        self.recovery_preview = None;
        self.recovery_confirm = None;
        self.recovery_open = true;
        window.focus(&self.recovery_focus, cx);
        cx.notify();
    }

    /// Closes the card (and its preview) and hands the keys back. The preview
    /// editor would otherwise keep the focus on a surface the next frame
    /// removes.
    fn close_recovery_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recovery_open = false;
        self.recovery_preview = None;
        self.recovery_confirm = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// Shows one parked buffer read-only. It never writes to a note: the
    /// conflicted text is shown so the user can copy it, and "restore into
    /// the note" is deliberately not offered — a copy back into a live note
    /// could clobber a newer edit, which is what parking the buffer was for.
    fn preview_recovery(
        &mut self,
        entry: crate::recovery::RecoveryEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match std::fs::read_to_string(&entry.path) {
            Ok(text) => {
                let editor = warpui_kit_markdown::read_only_document(
                    gpui::SharedString::from(text),
                    window,
                    cx,
                );
                self.recovery_confirm = None;
                // the row's own name, not the file's: the card says "Ideas.md",
                // and a header of `20261202-090000-cd34-Ideas.md` would answer
                // a question the user did not ask
                self.recovery_preview = Some((entry.note_name, editor));
            }
            Err(err) => self.notice(
                cx,
                NoticeKind::Error,
                &format!("could not open the copy: {err}"),
            ),
        }
        cx.notify();
    }

    /// The first Delete: the row asks, the second press deletes. A parked
    /// buffer is the user's text, so no click removes it outright.
    fn ask_delete_recovery(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.recovery_confirm = Some(path);
        cx.notify();
    }

    /// Deletes one parked buffer after the row's confirm. This is the app's
    /// own copy, never a note in the store, so it goes for good — the text it
    /// held was the conflict copy of a note the store still has (or the user
    /// already copied it out of the preview).
    fn delete_recovery(&mut self, entry: crate::recovery::RecoveryEntry, cx: &mut Context<Self>) {
        self.recovery_confirm = None;
        match crate::recovery::delete(&crate::paths::AppPaths::config_dir(), &entry.path) {
            Ok(()) => {
                if self
                    .recovery_preview
                    .as_ref()
                    .is_some_and(|(open, _)| *open == entry.path)
                {
                    self.recovery_preview = None;
                }
                // no toast: the toast layer draws under this card's scrim, so
                // the row leaving the list is the feedback the user can see.
                // An error is the exception worth raising above it.
                tracing::info!("deleted the parked copy of {}", entry.note_name);
            }
            Err(err) => self.notice(
                cx,
                NoticeKind::Error,
                &format!("could not delete it: {err}"),
            ),
        }
        cx.notify();
    }

    /// The Recovered buffers card: one row per parked buffer with its note's
    /// file name, its age and its two verbs. A rescue surface, not a file
    /// manager: no rename, no folder, no path editing.
    fn render_recovery_card(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let config = crate::paths::AppPaths::config_dir();
        let entries = crate::recovery::list(&crate::recovery::dir(&config));
        let count = entries.len();
        let now = crate::recovery::now_seconds();
        let mut list = div()
            .id("recovery-list")
            .debug_selector(|| "recovery-list".into())
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(360.))
            .overflow_y_scroll();
        if entries.is_empty() {
            list = list.child(
                div()
                    .py_4()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_faint())
                    .child("No parked buffers."),
            );
        }
        for (index, entry) in entries.iter().enumerate() {
            let entry = entry.clone();
            let name = entry.note_name.clone();
            let age = crate::recovery::age_label(entry.parked_at, now);
            let open_entry = entry.clone();
            let delete_entry = entry.clone();
            let confirming = self.recovery_confirm.as_ref() == Some(&entry.path);
            let confirm_entry = entry.clone();
            let cancel_path = entry.path.clone();
            list = list.child(
                div()
                    .id(("recovery-row", index as u64))
                    .debug_selector(move || format!("recovery-row-{index}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .px_2()
                    .py_1p5()
                    .hover(|style| style.bg(theme::raised()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(SharedString::from(theme::code_font()))
                            .text_size(px(theme::font_mono_meta()))
                            .text_color(theme::text_dim())
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(age),
                    )
                    .child(
                        div()
                            .id(("recovery-open-one", index as u64))
                            .debug_selector(move || format!("recovery-open-{index}"))
                            .a11y_button("Open the recovered buffer")
                            .cursor_pointer()
                            .flex_shrink_0()
                            .rounded(px(6.))
                            .px_2()
                            .py_0p5()
                            .text_size(px(theme::font_control()))
                            .text_color(theme::accent_ink())
                            .hover(|style| style.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.preview_recovery(open_entry.clone(), window, cx);
                            }))
                            .child("Open"),
                    )
                    .when(confirming, |row| {
                        // the second press is the one that deletes: the verb
                        // says so, and Cancel puts the row back
                        row.child(
                            div()
                                .id(("recovery-delete-yes", index as u64))
                                .debug_selector(move || format!("recovery-delete-yes-{index}"))
                                .a11y_button("Confirm deleting the recovered buffer")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .px_2()
                                .py_0p5()
                                .text_size(px(theme::font_control()))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::DANGER)
                                .hover(|style| style.bg(theme::tint(theme::DANGER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.delete_recovery(confirm_entry.clone(), cx);
                                }))
                                .child("Delete it"),
                        )
                        .child(
                            div()
                                .id(("recovery-delete-cancel", index as u64))
                                .debug_selector(move || format!("recovery-delete-cancel-{index}"))
                                .a11y_button("Keep the recovered buffer")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .px_2()
                                .py_0p5()
                                .text_size(px(theme::font_control()))
                                .text_color(theme::text_dim())
                                .hover(|style| style.bg(theme::raised()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.recovery_confirm.as_ref() == Some(&cancel_path) {
                                        this.recovery_confirm = None;
                                    }
                                    cx.notify();
                                }))
                                .child("Keep"),
                        )
                    })
                    .when(!confirming, |row| {
                        row.child(
                            div()
                                .id(("recovery-delete", index as u64))
                                .debug_selector(move || format!("recovery-delete-{index}"))
                                .a11y_button("Delete the recovered buffer")
                                .cursor_pointer()
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .px_2()
                                .py_0p5()
                                .text_size(px(theme::font_control()))
                                .text_color(theme::DANGER)
                                .hover(|style| style.bg(theme::tint(theme::DANGER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask_delete_recovery(delete_entry.path.clone(), cx);
                                }))
                                .child("Delete"),
                        )
                    }),
            );
        }

        // the preview hangs under the list so the rows stay put while the
        // user copies from the text
        let preview = self.recovery_preview.as_ref().map(|(name, editor)| {
            div()
                .id("recovery-preview")
                .debug_selector(|| "recovery-preview".into())
                .mt_2()
                .pt_2()
                .border_t_1()
                .border_color(theme::hairline())
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_muted())
                        .child(format!("{name} — read-only, select to copy")),
                )
                .child(
                    div()
                        .id("recovery-preview-scroll")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .child(warpui_kit_markdown::render_read_only_document_in_card(
                            editor, cx,
                        )),
                )
        });

        let card = div()
            .id("notes-recovery-dialog")
            .debug_selector(|| "notes-recovery-dialog".into())
            .role(gpui::Role::Dialog)
            .track_focus(&self.recovery_focus)
            .occlude()
            .w(px(theme::TRASH_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_recovery_card(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(theme::font_brand()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child("Recovered buffers"),
                    )
                    .child(
                        div()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_muted())
                            .child(format!("{count} item(s)")),
                    ),
            )
            .child(
                div()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_muted())
                    .child("A conflicted note's text waits here for 30 days, then it is purged."),
            )
            .child(list)
            .when_some(preview, |card, preview| card.child(preview))
            .child(
                div().flex().flex_row().justify_end().gap_2().child(
                    div()
                        .id("recovery-close")
                        .debug_selector(|| "recovery-close".into())
                        .a11y_button("Close Recovered buffers")
                        .cursor_pointer()
                        .rounded(px(6.))
                        .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                        .px_3()
                        .flex()
                        .items_center()
                        .bg(theme::accent())
                        .text_color(theme::on_accent())
                        .text_size(px(theme::font_control()))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|style| style.opacity(0.9))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_recovery_card(window, cx);
                        }))
                        .child("Close"),
                ),
            );
        div()
            .id("notes-recovery-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_recovery_card(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// Hands the keyboard back after a dialog or a menu closes.
    ///
    /// Every one of those cards owns a field or a scrim, so closing it leaves
    /// gpui's focus on an element that is about to be gone: the keys then go
    /// nowhere until the user clicks. The card was opened from the list pane,
    /// so the list it was opened over takes the keys back and the next arrow
    /// moves the cursor again. A window whose list is hidden or is not the
    /// open section has only the page root to return to.
    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_visible && self.section == Section::Notes {
            let focus = self.list_focus().clone();
            window.focus(&focus, cx);
        } else {
            window.focus(&self.page_focus, cx);
        }
    }

    /// The page root keeps the keyboard after the sheet closes: the sheet is
    /// a global reference card, not a list card, so it hands the keys back to
    /// the window root the global chords live on rather than to a pane.
    fn restore_page_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.page_focus, cx);
    }

    /// Closes the sheet and hands the keyboard back; a focused element that
    /// left the tree would otherwise leave the keys dead until the next click.
    fn close_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shortcut_open {
            return;
        }
        self.shortcut_open = false;
        self.restore_page_focus(window, cx);
        cx.notify();
    }

    fn render_shortcuts(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let groups = shortcut_groups();
        let page = cx.entity();
        warpui_kit_core::shortcuts::dialog(
            "shortcut-sheet",
            "Keyboard shortcuts",
            &groups,
            &self.shortcut_focus,
            move |_, window, cx| {
                page.update(cx, |this, cx| this.close_shortcuts(window, cx));
            },
        )
    }

    fn render_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (rows, query) = self.palette_matches(cx);
        let row_count = rows.len();
        let selected = self.palette_selected.min(row_count.saturating_sub(1));
        self.palette_selected = selected;
        // the resting card is capped by design; a typed query is not. The
        // footer has to tell the two apart instead of claiming one thing for
        // both, and `total` is every note this open offered.
        let total = self.palette_items.len();
        let footer = if query.is_empty() {
            if total > row_count {
                format!(
                    "Enter to open · Esc to close · pinned and recent first · \
                     type to search all {total} {}",
                    note_word(total)
                )
            } else {
                "Enter to open · Esc to close · pinned and recent first".to_string()
            }
        } else if row_count == 0 {
            "Enter to open · Esc to close · no notes match".to_string()
        } else {
            format!(
                "Enter to open · Esc to close · {} {} matching \"{query}\"",
                row_count,
                note_word(row_count)
            )
        };
        // `uniform_list` lays out only the rows on screen: a typed query over
        // a big store renders a viewport, not every match, and the keyboard
        // scrolls the selection into view.
        let list: gpui::AnyElement = if rows.is_empty() {
            div()
                .px_2()
                .py_4()
                .text_size(px(theme::font_body()))
                .text_color(theme::text_faint())
                .child("No notes.")
                .into_any_element()
        } else {
            let rows = Rc::new(rows);
            let visible = row_count.min(PALETTE_VISIBLE_ROWS);
            uniform_list(
                SharedString::from("palette-rows"),
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|index| this.render_palette_row(&rows[index], index, window, cx))
                        .collect()
                }),
            )
            .track_scroll(&self.palette_scroll)
            .h(px(palette_row_height() * visible as f32))
            .flex_shrink_0()
            .debug_selector(|| "palette-rows".into())
            .into_any_element()
        };
        let card = div()
            .id("palette-card")
            .debug_selector(|| "palette-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PALETTE_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    // Home/End have to win over the caret: a single-line input
                    // binds both unconditionally (up/down it binds only when
                    // multi-line, which is why those already reached the card)
                    // and its own handler runs before any key listener above
                    // it. An action capture on this wrapper is the one phase
                    // that comes first, and stopping there keeps the caret
                    // still — a Home that moved the caret as well as the row
                    // would be two selections moving at once.
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveHome, _, cx| {
                            this.move_palette_selection(list_nav::ListKey::Home, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveEnd, _, cx| {
                            this.move_palette_selection(list_nav::ListKey::End, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => this.close_palette(window, cx),
                                "down" => this.move_palette_selection(list_nav::ListKey::Down, cx),
                                "up" => this.move_palette_selection(list_nav::ListKey::Up, cx),
                                "pageup" | "page_up" => {
                                    this.move_palette_selection(list_nav::ListKey::PageUp, cx)
                                }
                                "pagedown" | "page_down" => {
                                    this.move_palette_selection(list_nav::ListKey::PageDown, cx)
                                }
                                "enter" => {
                                    if event.keystroke.modifiers.control {
                                        this.open_palette_selected_in_new_tab(window, cx);
                                    } else {
                                        this.open_palette_selected(window, cx);
                                    }
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .child(warpui_kit_core::field::text(
                        "field-palette",
                        &self.palette_input,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("palette-list-box")
                    .debug_selector(|| "palette-list".into())
                    .max_h(px(palette_row_height() * PALETTE_VISIBLE_ROWS as f32))
                    .child(list),
            )
            .child(
                div()
                    .debug_selector(|| "palette-footer".into())
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(footer),
            );
        div()
            .id("palette-scrim")
            .debug_selector(|| "palette-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .px_4()
            .pb_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_palette(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// One quick-open row: the title over its store-relative path, both
    /// marked where the query matched. Two fixed lines, so the list can size
    /// the whole column from one measured row.
    fn render_palette_row(
        &mut self,
        row: &PaletteRow,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = index == self.palette_selected;
        let path = row.item.path.clone();
        let title = PaletteRow::marked_text(
            window,
            &row.item.title,
            &row.title_spans,
            theme::font_body(),
            theme::text(),
        );
        let relative = PaletteRow::marked_text(
            window,
            &row.item.relative,
            &row.relative_spans,
            theme::font_meta(),
            theme::text_faint(),
        );
        let title_selector = format!("palette-row-title-{index}");
        let relative_selector = format!("palette-row-relative-{index}");
        let marked_selector = format!("palette-marked-{index}");
        let a11y = format!("{} — {}", row.item.title, row.item.relative);
        // a mark is painted text, not an element, so a row that has one
        // carries a zero-size marker too: that is what a headless probe (and
        // the next reader) can actually find in the frame
        let marked = !row.title_spans.is_empty() || !row.relative_spans.is_empty();
        div()
            .id(("palette-row", index as u64))
            .debug_selector(move || format!("palette-row-{index}"))
            .a11y_button(a11y)
            .cursor_pointer()
            // the marked marker below is positioned against this row
            .relative()
            .rounded(px(6.))
            .px_2()
            .h(px(palette_row_height()))
            .flex()
            .flex_col()
            .justify_center()
            .when(selected, |row| row.bg(theme::raised()))
            .hover(|row| row.bg(theme::raised()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.palette_selected = index;
                this.open_note_anywhere(path.clone(), window, cx);
                this.palette_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .debug_selector(move || title_selector.clone())
                    .w_full()
                    .min_w_0()
                    .child(title),
            )
            .child(
                div()
                    .debug_selector(move || relative_selector.clone())
                    .w_full()
                    .min_w_0()
                    .child(relative),
            )
            .when(marked, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(0.))
                        .debug_selector(move || marked_selector.clone()),
                )
            })
            .into_any_element()
    }

    fn render_search_results(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let term = self.search.read(cx).value().trim().to_string();
        let hits = self.search_hits.clone();
        let shown = hits.len().min(SEARCH_RESULTS_ROWS);
        let selected = self.search_selected.min(shown.saturating_sub(1));
        let mut list = div()
            .id("search-results-list")
            .debug_selector(|| "search-results-list".into())
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(470.))
            .overflow_y_scroll();
        if hits.is_empty() {
            list = list.child(
                div()
                    .py_4()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_faint())
                    .child("No matches."),
            );
        }
        for (index, hit) in hits.iter().take(shown).enumerate() {
            let path = hit.path.clone();
            let title = hit.title.clone();
            let relative = hit.relative.clone();
            let excerpt = hit.excerpt.clone();
            list = list.child(
                div()
                    .id(("search-result", index as u64))
                    .debug_selector(move || format!("search-result-{index}"))
                    .a11y_button(format!("{} — {}", hit.title, hit.excerpt))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_2()
                    .py_1p5()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(index == selected, |row| row.bg(theme::raised()))
                    .hover(|row| row.bg(theme::raised()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.search
                            .update(cx, |field, cx| field.set_value(String::new(), window, cx));
                        this.search_hits.clear();
                        this.search_selected = 0;
                        this.open_note_anywhere(path.clone(), window, cx);
                        this.search_results_open = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(theme::font_body()))
                                    .text_color(theme::text())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(theme::font_meta()))
                                    .text_color(theme::text_faint())
                                    .child(relative),
                            ),
                    )
                    .child(highlighted_excerpt(window, &excerpt, &term)),
            );
        }
        let scope_label = if self.search_all_notes {
            "All notes".to_string()
        } else {
            self.notes_scope.clone().unwrap_or_else(|| "Repo".into())
        };
        let card = div()
            .id("search-results-card")
            .debug_selector(|| "search-results-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(760.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_search_results(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(theme::font_brand()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(format!("Search: {term}")),
                    )
                    .child(
                        div()
                            .id("search-results-scope")
                            .debug_selector(|| "search-results-scope".into())
                            .a11y_button("Search scope")
                            .cursor_pointer()
                            .rounded(px(4.))
                            .px_1p5()
                            .py_0p5()
                            .bg(theme::raised())
                            .text_size(px(theme::font_micro()))
                            .text_color(theme::text_muted())
                            .hover(|chip| chip.bg(theme::accent_soft()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_search_scope(window, cx);
                            }))
                            .child(scope_label),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(theme::font_meta()))
                                    .text_color(theme::text_faint())
                                    .child(format!("{shown} of {}", hits.len())),
                            )
                            // a capped walk is not an empty one: say so once,
                            // in the head, instead of letting the list read as
                            // the whole store
                            .when(self.search_capped, |head| {
                                head.child(
                                    div()
                                        .id("search-results-capped")
                                        .debug_selector(|| "search-results-capped".into())
                                        .role(gpui::Role::Status)
                                        .text_size(px(theme::font_meta()))
                                        .text_color(theme::text_muted())
                                        .child(CAPPED_SEARCH_LINE),
                                )
                            }),
                    ),
            )
            .child(list)
            .child(
                div().flex().flex_row().justify_end().child(
                    div()
                        .id("search-results-close")
                        .debug_selector(|| "search-results-close".into())
                        .a11y_button("Close results")
                        .cursor_pointer()
                        .rounded(px(6.))
                        .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                        .px_3()
                        .flex()
                        .items_center()
                        .bg(theme::accent())
                        .text_color(theme::on_accent())
                        .text_size(px(theme::font_control()))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|button| button.opacity(0.9))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_search_results(window, cx);
                        }))
                        .child("Close"),
                ),
            );
        div()
            .id("search-results-scrim")
            .debug_selector(|| "search-results-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_search_results(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }
}
impl NotesPage {
    /// The running panel, hanging under the title bar's activity chip: every
    /// live job — the store search, the backlinks scan, the About probe —
    /// with what it walks. Closed by a press outside, Escape, or the last job
    /// finishing.
    fn render_running_panel(&mut self) -> Option<gpui::AnyElement> {
        if !self.running_open {
            return None;
        }
        let jobs = self.running_jobs();
        if jobs.is_empty() {
            // the last job finished while the panel was open: close instead of
            // flashing an empty card
            self.running_open = false;
            return None;
        }
        let count = jobs.len();
        let mut panel = div()
            .id("running-panel")
            .debug_selector(|| "running-panel".into())
            .absolute()
            .top(px(theme::scaled(shell::TITLE_BAR_HEIGHT)))
            .right(px(12.))
            .w(px(380.))
            .occlude()
            .rounded_lg()
            .border_1()
            .border_color(theme::hairline())
            .bg(theme::popup())
            .shadow_lg()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(320.))
            .overflow_y_scroll()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(theme::font_body()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child("Running"),
                    )
                    .child(
                        div()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(if count == 1 {
                                "1 job".to_string()
                            } else {
                                format!("{count} jobs")
                            }),
                    ),
            )
            .child(
                div()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child("In the order they run."),
            );
        for (ix, job) in jobs.into_iter().enumerate() {
            let key = job.key.clone();
            panel = panel.child(
                div()
                    .id(("running-row", ix))
                    .debug_selector(move || format!("running-row-{key}"))
                    .role(gpui::Role::Status)
                    .aria_label(job.title.clone())
                    .flex()
                    .items_start()
                    .gap_2()
                    .rounded(px(4.))
                    .px_1()
                    .py_1()
                    .child(motion::spinner(
                        SharedString::from(format!("running-row-spin-{ix}")),
                        "icons/icon-spinner.svg",
                        px(theme::icon_tiny()),
                        theme::text_muted(),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(theme::font_meta()))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text())
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(job.title),
                            )
                            .when_some(job.detail, |col, detail| {
                                col.child(
                                    div()
                                        .text_size(px(theme::font_meta()))
                                        .text_color(theme::text_faint())
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(detail),
                                )
                            }),
                    ),
            );
        }
        Some(panel.into_any_element())
    }

    /// The floating window paints its own title bar: the window is created
    /// with appears_transparent, so without this strip there is no title,
    /// drag region, or window controls. The shell's bar: the brand mark and
    /// name, the repo-scope chip when launch pinned one, the list toggle,
    /// then the window controls.
    fn render_titlebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        // the platform's flag is not enough on Wayland — see the kit helper
        let maximized = shell::is_window_maximized(window, cx);
        // a floating Wayland surface has no maximize state, so the control is
        // not drawn where it could not act — see the kit helper
        let zoom_available = shell::zoom_control_in_render(window, &mut self.zoom_retry);
        shell::title_bar()
            .px(px(14.))
            // the whole bar drags; the window buttons occlude it from the
            // Windows hit test and stop the press so they stay clickable
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    gpui_kit::base::GlobalState::suppress_text_selection(cx);
                    this.titlebar_should_move = true;
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.titlebar_should_move = false;
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, _| {
                    if this.titlebar_should_move {
                        this.titlebar_should_move = false;
                        // a missed mouse-up (the OS move loop swallowed it)
                        // must not turn a later hover into a drag
                        if event.pressed_button == Some(MouseButton::Left) {
                            window.start_window_move();
                        }
                    }
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, _| {
                this.titlebar_should_move = false;
            }))
            // the left column: the app's own mark and name, then the family's
            // link and the scope chip. It is ONE flexible column so the search
            // field between it and the window controls lands on the window's
            // centre; the right side's flexible spacer does the balancing.
            .child(
                shell::title_bar_left()
                    .debug_selector(|| "notes-titlebar-left".into())
                    // the app's own mark, bare in the accent, then the
                    // family's two-voice wordmark — both from `AppId::Notes`
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(about::glyph(
                                about::AppId::Notes,
                                px(theme::icon_large()),
                                theme::accent_ink(),
                            ))
                            .child(shell::wordmark(about::AppId::Notes)),
                    )
                    .child(shell::bar_separator())
                    // the family: the sibling apps this window can open, right
                    // after its own mark and name
                    .child(
                        shell::app_links().child(
                            shell::app_link(
                                "notes-launch-station",
                                about::AppId::Station,
                                "Open Warp Station",
                            )
                            .on_click(|_, _, _| {
                                // the bundle keeps every binary in one bin/:
                                // resolve the sibling next to this one first,
                                // PATH second, the way the About screen does
                                if let Err(err) = warpui_kit_platform::sibling::open("warp-station")
                                {
                                    tracing::warn!("could not launch warp-station: {err}");
                                }
                            })
                            .when(SHOW_TOOLTIPS, |d| {
                                d.tooltip(crate::ui::tooltip_text("Open Warp Station"))
                            }),
                        ),
                    )
                    .when_some(self.notes_scope.clone(), |row, repo| {
                        row.child(
                            div()
                                .id("notes-scope-chip")
                                .h(px(24.))
                                .px_2p5()
                                .rounded(px(6.))
                                .bg(theme::raised())
                                .flex()
                                .items_center()
                                .text_size(px(theme::font_meta()))
                                .text_color(theme::text_dim())
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .max_w(px(220.))
                                .child(repo),
                        )
                        // up out of the repo's notes folder to the whole store
                        .child(crate::ui::window_button(
                            "notes-up-dir",
                            "icons/icon-arrow-up.svg",
                            "Up to all repositories' notes",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, _, cx| {
                                this.notes_scope = None;
                                this.expanded.clear();
                                // the scope the user reached is the one the
                                // next launch without a --repo pin reopens
                                this.prefs.notes_scope = None;
                                this.remember_expanded();
                                cx.notify();
                            }),
                        ))
                    }),
            )
            // search: the app's one search field, in the title bar over the
            // list it searches. The left column is flexible and the spacer on
            // its right balances it, so the field lands on the window's centre.
            .child({
                let box_slot = self.search_field_box.clone();
                div()
                    .occlude()
                    .flex_shrink_0()
                    .w(px(SEARCH_W))
                    .relative()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // paint-phase capture of the field's box: the results popup
                    // hangs off the real one, not a guessed centre
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, _, _| {
                                box_slot.set(Some((
                                    bounds.origin.x.as_f32(),
                                    bounds.size.width.as_f32(),
                                )));
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        warpui_kit_core::field::boxed(
                            "notes-search-field",
                            &self.search.read(cx).focus_handle(cx),
                            window,
                            warpui_kit_core::field::title_height(),
                        )
                        .child(icon(
                            "icons/icon-search.svg",
                            px(theme::icon_small()),
                            theme::text_muted(),
                        ))
                        .child(warpui_kit_core::field::input(&self.search).cleanable(true))
                        // Shift names the chord that also works with the
                        // caret in a note; the plain one is InsertLink there
                        .child(warpui_kit_core::field::kbd("Ctrl Shift K"))
                        // the results hang under the field, so the keyboard
                        // belongs to the search while it has text
                        .on_key_down(cx.listener(
                            |this, event: &gpui::KeyDownEvent, window, cx| {
                                if this.search_results_open {
                                    match event.keystroke.key.as_str() {
                                        "escape" => this.close_search_results(window, cx),
                                        "down" => {
                                            if !this.search_hits.is_empty() {
                                                let last = this
                                                    .search_hits
                                                    .len()
                                                    .min(SEARCH_RESULTS_ROWS)
                                                    .saturating_sub(1);
                                                this.search_selected =
                                                    (this.search_selected + 1).min(last);
                                                cx.notify();
                                            }
                                        }
                                        "up" => {
                                            this.search_selected =
                                                this.search_selected.saturating_sub(1);
                                            cx.notify();
                                        }
                                        "enter" => {
                                            if event.keystroke.modifiers.control {
                                                this.open_search_hit_in_new_tab(
                                                    this.search_selected,
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                this.open_search_hit(
                                                    this.search_selected,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }
                                        _ => return,
                                    }
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "escape" {
                                    this.search.update(cx, |field, cx| {
                                        field.set_value(String::new(), window, cx)
                                    });
                                    this.search_hits.clear();
                                    this.search_selected = 0;
                                    cx.notify();
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "down" {
                                    if !this.search_hits.is_empty() {
                                        let last = this
                                            .search_hits
                                            .len()
                                            .min(SEARCH_POPUP_ROWS)
                                            .saturating_sub(1);
                                        this.search_selected = (this.search_selected + 1).min(last);
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "up" {
                                    this.search_selected = this.search_selected.saturating_sub(1);
                                    cx.notify();
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "enter" {
                                    if event.keystroke.modifiers.control {
                                        this.open_search_hit_in_new_tab(
                                            this.search_selected,
                                            window,
                                            cx,
                                        );
                                    } else {
                                        this.open_search_hit(this.search_selected, window, cx);
                                    }
                                    cx.stop_propagation();
                                }
                            },
                        )),
                    )
            })
            // the right column: the list toggle, then the window controls. It
            // is flexible and right-aligned so it balances the left column and
            // the search field between them sits on the window's centre.
            .child(
                div()
                    .debug_selector(|| "notes-titlebar-right".into())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .when(self.section == Section::Notes, |row| {
                        row.child(crate::ui::window_button(
                            "notes-back",
                            "icons/icon-arrow-left.svg",
                            "Back",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, window, cx| this.go_history(-1, window, cx)),
                        ))
                        .child(crate::ui::window_button(
                            "notes-forward",
                            "icons/icon-arrow-right.svg",
                            "Forward",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, window, cx| this.go_history(1, window, cx)),
                        ))
                        .child(crate::ui::window_button(
                            "notes-context-toggle",
                            if self.context_open {
                                "icons/icon-panel-right-on.svg"
                            } else {
                                "icons/icon-panel-right-off.svg"
                            },
                            "Outline and links",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, _, cx| this.toggle_context_panel(cx)),
                        ))
                        .child(crate::ui::window_button(
                            "notes-refresh",
                            "icons/icon-refresh.svg",
                            "Refresh notes from disk",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, window, cx| this.refresh_from_disk(window, cx)),
                        ))
                        .child(crate::ui::window_button(
                            "notes-list-toggle",
                            if self.list_visible {
                                "icons/icon-panel-left-on.svg"
                            } else {
                                "icons/icon-panel-left-off.svg"
                            },
                            if self.list_visible {
                                "Hide list"
                            } else {
                                "Show list"
                            },
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, _, cx| this.toggle_list(cx)),
                        ))
                    })
                    // the running jobs, stated at the window level: spinner
                    // and word while work runs, nothing at idle. The bar is
                    // one drag region, so the chip occludes it and stops the
                    // press like the window buttons beside it.
                    .when_some(self.activity(), |row, label| {
                        row.child(
                            div()
                                .id("activity-chip")
                                .debug_selector(|| "activity-chip".into())
                                .a11y_button(format!("{label} — show every running job"))
                                .cursor_pointer()
                                .occlude()
                                .flex_shrink_0()
                                .h(px(28.))
                                .px_2p5()
                                .rounded_full()
                                .bg(theme::panel())
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .text_size(px(theme::font_meta()))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::accent_ink())
                                .whitespace_nowrap()
                                .hover(|s| s.bg(theme::raised()))
                                .when(SHOW_TOOLTIPS, |chip| {
                                    chip.tooltip(crate::ui::tooltip_text("Show every running job"))
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.running_open = !this.running_open;
                                    cx.notify();
                                }))
                                .child(motion::spinner(
                                    "activity-spinner",
                                    "icons/icon-spinner.svg",
                                    px(theme::icon_tiny()),
                                    theme::accent_ink(),
                                ))
                                .child(label),
                        )
                    })
                    .child(shell::bar_separator())
                    .child(
                        shell::window_cluster()
                            .when(shell::minimize_control_visible(), |row| {
                                row.child(crate::ui::window_button(
                                    "notes-minimize",
                                    "icons/icon-window-minimize.svg",
                                    "Minimize",
                                    SHOW_TOOLTIPS,
                                    |_, window, _| window.minimize_window(),
                                ))
                            })
                            .when(zoom_available, |row| {
                                row.child(shell::window_button(
                                    "notes-zoom",
                                    shell::zoom_label(maximized),
                                    SHOW_TOOLTIPS,
                                    shell::zoom_glyph(maximized, theme::text_muted()),
                                    cx.listener(|_, _, window, cx| {
                                        window.zoom_window();
                                        // the compositor toggles asynchronously —
                                        // nudge a re-render so the maximize/restore
                                        // glyph keeps up
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(shell::window_close_button(
                                "notes-close",
                                SHOW_TOOLTIPS,
                                icon(
                                    "icons/icon-window-close.svg",
                                    px(theme::icon_medium()),
                                    theme::text_muted(),
                                )
                                .into_any_element(),
                                // the buffers land on disk before the window goes —
                                // closing is a save point, not a data-loss risk
                                cx.listener(|this, _, window, cx| {
                                    this.flush_saves(cx);
                                    window.remove_window();
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The find bar: the term, the match count, Enter/Shift+Enter to walk the
    /// matches, Escape or × to close. It keeps the keyboard, so the editor's
    /// selection marks the match without stealing the typing.
    fn render_find_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let count = self.find_hits.len();
        let counter = if count == 0 {
            "No matches".to_string()
        } else {
            format!("{}/{}", self.find_index + 1, count)
        };
        div()
            .id("notes-find-bar")
            .debug_selector(|| "notes-find-bar".into())
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_4()
            .pb_2()
            .border_b_1()
            .border_color(theme::border_light())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" => {
                                let delta = if event.keystroke.modifiers.shift {
                                    -1
                                } else {
                                    1
                                };
                                this.step_find(delta, cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                this.close_find(window, cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(warpui_kit_core::field::text(
                        "field-find",
                        &self.find,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(counter),
            )
            .child(
                div()
                    .id("notes-find-close")
                    .a11y_button("Close find")
                    .cursor_pointer()
                    .rounded(px(6.))
                    .size(px(theme::scaled(26.)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                    .child(icon(
                        "icons/icon-close.svg",
                        px(theme::icon_tiny()),
                        theme::text_muted(),
                    )),
            )
            .into_any_element()
    }

    /// The changed-on-disk bar: autosave is paused until the user picks which
    /// copy wins. Reload drops the buffer; Overwrite writes it deliberately.
    fn render_conflict_bar(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let button = |id: &'static str, label: &'static str, color: gpui::Rgba| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .a11y_button(label)
                .cursor_pointer()
                .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                .px_3()
                .rounded(px(6.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .bg(theme::raised())
                .text_size(px(theme::font_control()))
                .text_color(color)
                .hover(|s| s.bg(theme::accent_soft()))
                .child(label)
        };
        div()
            .id("note-conflict")
            .debug_selector(|| "note-conflict".into())
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_2()
            .bg(theme::tint(theme::DANGER))
            .border_b_1()
            .border_color(theme::tint(theme::DANGER))
            .child(
                div()
                    .w_full()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::DANGER)
                    .child("This note changed on disk. Autosave is paused."),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(button("conflict-reload", "Reload", theme::text()).on_click(
                        cx.listener(|this, _, window, cx| this.reload_conflicted(window, cx)),
                    ))
                    .child(
                        button("conflict-overwrite", "Overwrite", theme::DANGER)
                            .on_click(cx.listener(|this, _, _, cx| this.overwrite_conflicted(cx))),
                    ),
            )
            .into_any_element()
    }

    /// The status strip: "N words · N chars · N lines", the unsaved hint,
    /// and "Ln x, Col y".
    ///
    /// The counts scan the whole document, and this bar re-renders on every
    /// caret move and every editor notify — so they are cached against the
    /// editor's revision, which moves only when the text does. Without that,
    /// a long note paid a full pass over its bytes per keystroke.
    fn render_status_bar(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // `stats_revision` is None exactly while no note is open, so opening
        // and closing both invalidate it without a separate flag
        let (line, col) = if self.open_note.is_some() {
            let byte = self.editor.read(cx).selected_range().start;
            self.editor.read(cx).line_col(byte)
        } else {
            (1, 1)
        };
        let revision = self
            .open_note
            .is_some()
            .then(|| self.editor.read(cx).revision());
        if self.stats_revision != revision {
            self.stats_revision = revision;
            self.text_stats = match revision {
                Some(_) => {
                    let text = self.editor.read(cx).value();
                    TextStats {
                        words: text.split_whitespace().count(),
                        chars: text.chars().count(),
                        lines: text.lines().count(),
                    }
                }
                None => TextStats::default(),
            };
        }
        let TextStats {
            words,
            chars,
            lines,
        } = self.text_stats;
        let dirty = self.open_note.is_some() && self.is_dirty(cx);
        let mut strip = div()
            .id("notes-status")
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .py_1p5()
            .border_t_1()
            .border_color(theme::border_light())
            .text_size(px(theme::font_meta()))
            .text_color(theme::text_faint())
            .child(format!("{words} words · {chars} chars · {lines} lines"))
            .child(div().flex_1());
        if self.conflict {
            strip = strip.child(div().text_color(theme::DANGER).child("Changed on disk"));
        } else if dirty {
            // saving is automatic: the mark only says the write is still a
            // second of typing silence away
            strip = strip.child(div().text_color(theme::CHANGES).child("Unsaved"));
        }
        strip
            .child(format!("Ln {line}, Col {col}"))
            .into_any_element()
    }

    /// The list pane: the tree tools over the tree, on the shell's list
    /// surface. Search does not replace the tree — its results are the title
    /// bar's popup — so the list keeps its scroll and selection while typing.
    fn render_tree(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let can_create = self.notes_scope.is_some() || !self.tree.is_empty();
        let (notes_count, pinned_count) = self.list_counts();
        // the left pane of the Tab order, only while the list is drawn: the
        // scope that is on screen is the one on the row
        self.pane_nav.register(self.list_focus());
        let tree_focus = self.tree_focus.clone();
        let tree = shell::list_pane(self.prefs.list_width)
            .id("notes-sidebar")
            .debug_selector(|| "notes-sidebar".into())
            .track_focus(&tree_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_tree_key(event, window, cx);
            }))
            // the head: the live counts, the list's tools, then the scope
            .child(self.render_list_head(notes_count, pinned_count, can_create, cx))
            // inline "new note" form, stacked for the narrow column. Both
            // fields hand Enter up (a single-line input only propagates it),
            // so one handler here makes Enter submit from either of them and
            // Escape back out — the form is the keyboard surface, not a pair
            // of fields the pointer has to leave.
            .when(self.create_open, |card| {
                card.child(
                    div()
                        .id("note-create-form")
                        .debug_selector(|| "note-create-form".into())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .pt_2()
                        .px_3()
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                            if event.keystroke.key == "enter" {
                                this.create_note(window, cx);
                                cx.stop_propagation();
                            } else if event.keystroke.key == "escape" {
                                this.close_create_form(window, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .child(warpui_kit_core::field::text(
                            "field-create_name",
                            &self.create_name,
                            window,
                            cx,
                        ))
                        .child(warpui_kit_core::field::text(
                            "field-create_folder",
                            &self.create_folder,
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .py_1()
                                .child(
                                    div()
                                        .id("note-create-confirm")
                                        .a11y_button("Create note")
                                        .cursor_pointer()
                                        .rounded(px(6.))
                                        .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .text_size(px(theme::font_control()))
                                        .font_weight(FontWeight::MEDIUM)
                                        .bg(theme::accent())
                                        .text_color(theme::on_accent())
                                        .hover(|s| s.opacity(0.9))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_note(window, cx)
                                        }))
                                        .child("Create"),
                                )
                                .child(
                                    div()
                                        .id("note-create-cancel")
                                        .a11y_button("Cancel new note")
                                        .cursor_pointer()
                                        .rounded(px(6.))
                                        .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                                        .px_2p5()
                                        .flex()
                                        .items_center()
                                        .text_size(px(theme::font_control()))
                                        .text_color(theme::text_muted())
                                        .hover(|s| s.bg(theme::raised()))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_create_form(window, cx);
                                        }))
                                        .child("Cancel"),
                                ),
                        ),
                )
            });

        let (list, key) = match self.list_scope {
            ListScope::All => (self.render_tree_list(cx), "notes-list-all"),
            ListScope::Pinned => (self.render_pinned_list(cx), "notes-list-pinned"),
        };
        let list = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(list);
        tree.child(motion::enter(key, list)).into_any_element()
    }

    /// The list pane's keyboard focus this frame: the scope that is drawn.
    fn list_focus(&self) -> &gpui::FocusHandle {
        match self.list_scope {
            ListScope::All => &self.tree_focus,
            ListScope::Pinned => &self.pinned_focus,
        }
    }

    /// Whether the drawn list scope owns the keys. The tree's cursor lives in
    /// both scopes, so its raised emphasis follows whichever list is armed.
    fn list_focused(&self) -> bool {
        match self.list_scope {
            ListScope::All => self.tree_focused,
            ListScope::Pinned => self.pinned_focused,
        }
    }

    /// The list head: the live counts over the list's tools, then the scope —
    /// Warp Station's list-head shape.
    fn render_list_head(
        &mut self,
        notes: usize,
        pinned: usize,
        can_create: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let page = cx.entity();
        let choices = vec![
            warpui_kit_core::settings::Choice::new(
                "all",
                format!("All {notes}"),
                self.list_scope == ListScope::All,
            ),
            warpui_kit_core::settings::Choice::new(
                "pinned",
                format!("Pinned {pinned}"),
                self.list_scope == ListScope::Pinned,
            ),
        ];
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2p5()
            .px_4()
            .pt_3p5()
            .pb_2()
            .border_b_1()
            .border_color(theme::hairline())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .min_h(px(theme::scaled(30.)))
                    .child(
                        div()
                            .id("notes-list-summary")
                            .debug_selector(|| "notes-list-summary".into())
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .flex()
                            .flex_row()
                            .items_center()
                            .text_size(px(theme::font_sub()))
                            .text_color(theme::text_muted())
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(format!("{notes} {}", note_word(notes))),
                            )
                            .child(format!(" · {pinned} pinned")),
                    )
                    .when(can_create, |row| {
                        row.child(
                            div()
                                .id("note-new")
                                .a11y_toggle("New note", self.create_open)
                                .cursor_pointer()
                                .rounded(px(6.))
                                .size(px(theme::scaled(26.)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme::raised()))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    // the toggle opens what Ctrl+N opens: the
                                    // same prefill, the same name field; only
                                    // closing is a bare state flip, since the
                                    // form's fields leave with it
                                    if this.create_open {
                                        this.close_create_form(window, cx);
                                    } else {
                                        this.open_create_form(window, cx);
                                    }
                                }))
                                .child(icon(
                                    "icons/icon-plus.svg",
                                    px(theme::icon_small()),
                                    theme::text_muted(),
                                )),
                        )
                        // the plus keeps its one-click form; the caret beside
                        // it is the other two ways to start a note, so neither
                        // the plain flow nor the menu pays for the other
                        .child(
                            div()
                                .id("note-new-menu")
                                .debug_selector(|| "note-new-menu".into())
                                .a11y_button("New note options")
                                .cursor_pointer()
                                .rounded(px(6.))
                                .size(px(theme::scaled(26.)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme::raised()))
                                .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                                    let position = event.position();
                                    this.row_menu = None;
                                    this.create_menu = Some(CreateMenu {
                                        x: position.x.as_f32(),
                                        y: position.y.as_f32(),
                                    });
                                    cx.notify();
                                }))
                                .child(icon(
                                    "icons/icon-chevron-down.svg",
                                    px(theme::icon_tiny()),
                                    theme::text_muted(),
                                )),
                        )
                    })
                    .child(
                        div()
                            .id("notes-collapse-all")
                            .debug_selector(|| "notes-collapse-all".into())
                            .a11y_button("Collapse all folders")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .size(px(theme::scaled(26.)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(theme::raised()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.expanded.clear();
                                // the fold is part of the remembered shell:
                                // without the save the next launch rejoined
                                // the previous set and re-expanded everything
                                this.remember_expanded();
                                cx.notify();
                            }))
                            .child(icon(
                                "icons/icon-list-bullet.svg",
                                px(theme::icon_small()),
                                theme::text_muted(),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .child(warpui_kit_core::settings::segmented(
                        "notes-list-scope",
                        choices,
                        move |key, window, cx| {
                            let scope = if key.as_ref() == "pinned" {
                                ListScope::Pinned
                            } else {
                                ListScope::All
                            };
                            page.update(cx, |this, cx| {
                                this.set_list_scope(scope, window, cx);
                            });
                        },
                    )),
            )
            .into_any_element()
    }

    /// The pinned scope: the same rows as the tree, flat, newest pin first.
    ///
    /// It is a list like the tree, so it owns the keyboard while it is drawn:
    /// its own focus handle and key map, and the wheel over it scrolls it. A
    /// pin whose note is gone has no row and is not a cursor stop.
    fn render_pinned_list(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let rows = self.pinned_rows();
        let pinned_focus = self.pinned_focus.clone();
        // the pane's own keys: the tree's cursor keys over the flat row list.
        // A key it leaves alone bubbles to the tree pane underneath, whose
        // handler ignores everything in this scope.
        let pane = div()
            .id("notes-pinned-pane")
            .debug_selector(|| "notes-pinned-pane".into())
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .track_focus(&pinned_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_pinned_key(event, window, cx);
            }));
        if rows.is_empty() {
            return pane
                .child(
                    div()
                        .id("notes-pinned-empty")
                        .debug_selector(|| "notes-pinned-empty".into())
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_muted())
                        .child("No pinned notes yet"),
                )
                .into_any_element();
        }
        let editor_text = self.editor.read(cx).value();
        let mut list = div()
            .id("notes-pinned-list")
            .debug_selector(|| "notes-pinned-list".into())
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.pinned_scroll)
            // the pinned list is the list pane's own scrollable while it is
            // drawn: a wheel event that moves it is consumed here, so nothing
            // outside reacts to the same event
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                let handle = this.pinned_scroll.clone();
                let delta = event.delta.pixel_delta(px(20.)).y;
                warpui_kit_core::scroll::consume_wheel_by(&handle, delta, cx);
            }))
            .flex()
            .flex_col();
        for (index, path) in rows.iter().enumerate() {
            if let Some(item) = self.tree_item_for(path) {
                list = list.child(self.render_tree_row(&item, 0, index, editor_text.as_ref(), cx));
            }
        }
        pane.child(list).into_any_element()
    }

    /// What the head prints: "7 notes · 2 pinned".
    fn summary_text(&self) -> String {
        let (notes, pinned) = self.list_counts();
        format!("{notes} {} · {pinned} pinned", note_word(notes))
    }

    /// The list's live counts: every note in the tree, and the pins in scope.
    fn list_counts(&self) -> (usize, usize) {
        (self.note_paths.len(), self.pinned_rows().len())
    }

    /// The pinned notes in the current tree scope, in pin order.
    fn pinned_paths(&self) -> Vec<PathBuf> {
        let scope = self.notes_root();
        self.prefs
            .pinned
            .iter()
            .map(|relative| self.store_root.join(relative))
            .filter(|path| path.is_file())
            .filter(|path| scope.as_ref().is_none_or(|scope| path.starts_with(scope)))
            .collect()
    }

    /// The pinned scope's rows: the pins that actually draw, in pin order.
    /// A pin whose note left the tree has no row, so it must not be a cursor
    /// stop either — the index the cursor keeps is an index into this. The
    /// membership test reads the note paths cached with the tree, not a walk
    /// of it: the list head calls this on every frame.
    fn pinned_rows(&self) -> Vec<PathBuf> {
        self.pinned_paths()
            .into_iter()
            .filter(|path| self.note_paths.contains(path))
            .collect()
    }

    /// Where the cursor sits in the pinned rows, if it is still one of them.
    fn pinned_cursor_index(&self, rows: &[PathBuf]) -> Option<usize> {
        self.tree_cursor
            .as_ref()
            .and_then(|cursor| rows.iter().position(|row| row == cursor))
    }

    /// Moves the pinned list's cursor: the tree's cursor keys over a flat row
    /// list, with the row scrolled into view on every move.
    fn move_pinned_cursor(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) {
        let rows = self.pinned_rows();
        let Some(next) = list_nav::step(
            self.pinned_cursor_index(&rows),
            rows.len(),
            key,
            self.pinned_page_rows(),
        ) else {
            return;
        };
        self.tree_cursor = Some(rows[next].clone());
        self.pinned_scroll.scroll_to_item(next);
        cx.notify();
    }

    /// One page of the pinned list, from its measured row height. Falls back
    /// to the kit's page before the first layout sizes the column.
    fn pinned_page_rows(&self) -> usize {
        let height = self.pinned_scroll.bounds().size.height;
        let row = px(theme::scaled(TREE_ROW_HEIGHT));
        if height > px(0.) && row > px(0.) {
            let rows = (height / row).max(1.) as usize;
            if rows > 0 {
                return rows;
            }
        }
        list_nav::DEFAULT_PAGE
    }

    /// The pinned pane's keys. It is a list, so it carries the same map the
    /// tree does — arrows, Home/End, Page, Enter, F2 and Delete — over its own
    /// flat rows. Tab is not a pane move here: the pinned list is not a
    /// column beside anything, it is the whole list pane.
    fn handle_pinned_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if let Some(list_key) = list_nav::list_key(event) {
            match list_key {
                list_nav::ListKey::Up
                | list_nav::ListKey::Down
                | list_nav::ListKey::Home
                | list_nav::ListKey::End
                | list_nav::ListKey::PageUp
                | list_nav::ListKey::PageDown => self.move_pinned_cursor(list_key, cx),
                list_nav::ListKey::Enter => self.activate_tree_cursor(window, cx),
                // the pinned list is flat: there is no fold to open and no
                // child to step into
                list_nav::ListKey::Left | list_nav::ListKey::Right => return,
                list_nav::ListKey::Menu => {
                    let Some(path) = self.tree_cursor.clone() else {
                        return;
                    };
                    self.open_row_menu(path, false, window.mouse_position(), cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.control && key == "d" {
            if let Some(path) = self.tree_cursor.clone() {
                self.duplicate_path(path, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        match key {
            "f2" => {
                if let Some(path) = self.tree_cursor.clone() {
                    self.start_prompt(PromptKind::Rename, path, window, cx);
                }
            }
            "delete" | "backspace" => {
                if let Some(path) = self.tree_cursor.clone() {
                    self.trash_path(path, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Switch the list's scope; the tree cursor belonged to the old list, and
    /// so did the keys. The drawn scope takes the keyboard, so a scope switch
    /// from the segmented control lands on the list it just revealed instead
    /// of leaving the keys on a hidden one.
    fn set_list_scope(&mut self, scope: ListScope, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_scope == scope {
            return;
        }
        self.list_scope = scope;
        self.tree_cursor = None;
        if self.list_visible {
            match scope {
                ListScope::Pinned => window.focus(&self.pinned_focus, cx),
                ListScope::All => window.focus(&self.tree_focus, cx),
            }
        }
        cx.notify();
    }

    /// The search results, as the design's popup under the title bar field.
    /// Absent while the field is empty; the popup is the only thing a search
    /// draws, so the tree underneath keeps its scroll and selection.
    fn render_search_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        // The field is not at the window's centre — the brand, the app links
        // and the scope chip all sit to its left — so the popup hangs off the
        // field's own painted box rather than a guessed centre. Before the
        // first paint there is no box to hang it from.
        let _ = window;
        let (left, width) = self.search_field_box.get()?;
        let term = self.search.read(cx).value().trim().to_string();
        if term.is_empty() {
            return None;
        }
        let hits = &self.search_hits;
        let scope_label = if self.search_all_notes {
            "All notes".to_string()
        } else {
            self.notes_scope.clone().unwrap_or_else(|| "Repo".into())
        };
        let mut rows = div().flex().flex_col().gap_0p5().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .child(
                    div()
                        .id("search-scope-chip")
                        .debug_selector(|| "search-scope-chip".into())
                        .a11y_button("Search scope")
                        .cursor_pointer()
                        .rounded(px(4.))
                        .px_1p5()
                        .py_0p5()
                        .bg(theme::raised())
                        .text_size(px(theme::font_micro()))
                        .text_color(theme::text_muted())
                        .hover(|chip| chip.bg(theme::accent_soft()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_search_scope(window, cx);
                        }))
                        .child(scope_label),
                )
                .child(
                    div()
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_faint())
                        .child(if self.search_capped {
                            format!("{} hit(s) · {CAPPED_SEARCH_WORD}", hits.len())
                        } else {
                            format!("{} hit(s)", hits.len())
                        }),
                ),
        );
        if hits.is_empty() {
            rows = rows.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_faint())
                    .child("No matches."),
            );
        }
        // a popup is a glance, not a list: the design caps it and the tree
        // stays the way to reach everything
        for (index, hit) in hits.iter().take(SEARCH_POPUP_ROWS).enumerate() {
            let path = hit.path.clone();
            let selected = index == self.search_selected;
            rows = rows.child(
                div()
                    .id(("notes-search-hit", index as u64))
                    .debug_selector({
                        let title = hit.title.clone();
                        move || format!("notes-search-hit-{title}")
                    })
                    .a11y_button(format!("{} — {}", hit.title, hit.excerpt))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_2()
                    .py_1p5()
                    .flex()
                    .flex_col()
                    .when(selected, |row| row.bg(theme::raised()))
                    .hover(|s| s.bg(theme::raised()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.search
                            .update(cx, |field, cx| field.set_value(String::new(), window, cx));
                        this.search_hits.clear();
                        this.search_results_open = false;
                        this.open_note_anywhere(path.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::font_body()))
                            .text_color(theme::text_dim())
                            .child(hit.title.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(hit.excerpt.clone()),
                    ),
            );
        }
        if hits.len() > SEARCH_POPUP_ROWS {
            rows = rows.child(
                div()
                    .id("notes-search-all")
                    .debug_selector(|| "notes-search-all".into())
                    .a11y_button("See all results")
                    .cursor_pointer()
                    .rounded(px(4.))
                    .px_2()
                    .py_1()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::accent_ink())
                    .hover(|row| row.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_search_results(window, cx);
                    }))
                    .child(format!("See all {} results", hits.len())),
            );
        }
        Some(
            div()
                .id("notes-search-popup")
                .debug_selector(|| "notes-search-popup".into())
                .absolute()
                .top(px(theme::scaled(shell::TITLE_BAR_HEIGHT)))
                // under the field it belongs to, from its painted box
                .left(px(left))
                .w(px(width))
                .occlude()
                .rounded_lg()
                .border_1()
                .border_color(theme::hairline())
                .bg(theme::overlay())
                .shadow_lg()
                .p_1()
                .child(rows)
                .into_any_element(),
        )
    }

    /// The tree flattened to what is on screen: one entry per visible row,
    /// with its depth. A note store can hold thousands of notes, and the old
    /// recursion built an element for every one of them on every frame; the
    /// flattened form feeds `uniform_list`, which lays out only the rows in
    /// the viewport.
    fn visible_tree_rows(
        &self,
        items: &[Arc<notes_core::NotesTreeItem>],
        depth: usize,
        out: &mut Vec<(Arc<notes_core::NotesTreeItem>, usize)>,
    ) {
        for item in items {
            let expanded = self.expanded.contains(&item.full_path);
            out.push((item.clone(), depth));
            if item.is_folder && expanded {
                self.visible_tree_rows(&item.children, depth + 1, out);
            }
        }
    }

    fn visible_row_paths(&self) -> Vec<(PathBuf, bool)> {
        let mut rows = Vec::new();
        self.visible_tree_rows(&self.tree, 0, &mut rows);
        rows.into_iter()
            .map(|(item, _)| (item.full_path.clone(), item.is_folder))
            .collect()
    }

    fn tree_item_for(&self, path: &Path) -> Option<Arc<notes_core::NotesTreeItem>> {
        find_tree_item(&self.tree, path)
    }

    fn move_tree_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.visible_row_paths();
        if rows.is_empty() {
            return;
        }
        let Some(current) = self
            .tree_cursor
            .as_ref()
            .and_then(|cursor| rows.iter().position(|(path, _)| path == cursor))
        else {
            let index = if delta < 0 { rows.len() - 1 } else { 0 };
            self.tree_cursor = Some(rows[index].0.clone());
            self.tree_scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
            return;
        };
        let next = (current as isize)
            .saturating_add(delta)
            .clamp(0, rows.len() as isize - 1) as usize;
        self.tree_cursor = Some(rows[next].0.clone());
        self.tree_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn jump_tree_cursor(&mut self, last: bool, cx: &mut Context<Self>) {
        let rows = self.visible_row_paths();
        let index = if last {
            rows.len().saturating_sub(1)
        } else {
            0
        };
        let Some((path, _)) = rows.get(index) else {
            return;
        };
        self.tree_cursor = Some(path.clone());
        self.tree_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// One page of the tree: the rows the viewport currently shows, from the
    /// heights the last layout measured. Falls back to ten rows before the
    /// first layout sizes the list.
    fn tree_page_rows(&self) -> usize {
        let state = self.tree_scroll.0.borrow();
        let max_offset = state.base_handle.max_offset().y;
        if let Some(size) = state.last_item_size {
            let viewport = (size.contents.height - max_offset).max(px(0.));
            if size.item.height > px(0.) {
                let rows = (viewport / size.item.height) as usize;
                if rows > 0 {
                    return rows;
                }
            }
        }
        10
    }

    fn page_tree_cursor(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows = self.tree_page_rows();
        self.move_tree_cursor(
            if down {
                rows as isize
            } else {
                -(rows as isize)
            },
            cx,
        );
    }

    fn collapse_or_parent(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.tree_cursor.clone() else {
            return;
        };
        let is_folder = self.tree_item_for(&path).is_some_and(|item| item.is_folder);
        if is_folder && self.expanded.contains(&path) {
            self.expanded.remove(&path);
            self.remember_expanded();
        } else if let Some(parent) = path.parent()
            && self
                .visible_row_paths()
                .iter()
                .any(|(candidate, _)| candidate == parent)
        {
            self.tree_cursor = Some(parent.to_path_buf());
        }
        cx.notify();
    }

    fn expand_or_child(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.tree_cursor.clone() else {
            return;
        };
        let Some(item) = self.tree_item_for(&path) else {
            return;
        };
        if !item.is_folder {
            return;
        }
        if !self.expanded.contains(&path) {
            self.expanded.insert(path);
            self.remember_expanded();
        } else if let Some(child) = item.children.first() {
            self.tree_cursor = Some(child.full_path.clone());
        }
        cx.notify();
    }

    fn activate_tree_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.tree_cursor.clone() else {
            return;
        };
        let is_folder = self.tree_item_for(&path).is_some_and(|item| item.is_folder);
        self.open_tree_entry(path, is_folder, window, cx);
    }

    fn handle_tree_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        // The tree keeps Left/Right for collapse/expand, so only Tab is a
        // pane move. It is the row start: Shift+Tab goes nowhere, and both
        // are consumed so the key never wanders into a focus chain.
        if key == "tab"
            && let Some(dir) = pane_nav::direction(event)
        {
            if dir == pane_nav::PaneDir::Right {
                let from = self.list_focus().clone();
                self.pane_nav.move_from(&from, dir, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.alt && matches!(key, "left" | "right") {
            let delta = if key == "left" { -1 } else { 1 };
            self.go_history(delta, window, cx);
            cx.stop_propagation();
            return;
        }
        // the pinned scope has its own pane and its own key map: this handler
        // is the tree's, and a key the pinned pane left alone must not move a
        // selection the user cannot see
        if self.list_scope == ListScope::Pinned {
            return;
        }
        if event.keystroke.modifiers.control && key == "d" {
            if let Some(path) = self.tree_cursor.clone() {
                self.duplicate_path(path, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.shift && key == "f10" {
            if let Some(path) = self.tree_cursor.clone() {
                let is_folder = self.tree_item_for(&path).is_some_and(|item| item.is_folder);
                self.open_row_menu(path, is_folder, window.mouse_position(), cx);
            }
            cx.stop_propagation();
            return;
        }
        match key {
            "down" => self.move_tree_cursor(1, cx),
            "up" => self.move_tree_cursor(-1, cx),
            "pageup" => self.page_tree_cursor(false, cx),
            "pagedown" => self.page_tree_cursor(true, cx),
            "home" => self.jump_tree_cursor(false, cx),
            "end" => self.jump_tree_cursor(true, cx),
            "left" => self.collapse_or_parent(cx),
            "right" => self.expand_or_child(cx),
            "enter" => self.activate_tree_cursor(window, cx),
            "f2" => {
                if let Some(path) = self.tree_cursor.clone() {
                    self.start_prompt(PromptKind::Rename, path, window, cx);
                }
            }
            "delete" | "backspace" => {
                if let Some(path) = self.tree_cursor.clone() {
                    self.trash_path(path, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// A row's left inset: one leading icon slot per tree level, so a child
    /// starts exactly under its parent folder's icon instead of a few pixels
    /// left of it.
    fn tree_row_inset(depth: usize) -> gpui::Pixels {
        px(theme::TREE_INSET + depth as f32 * theme::tree_indent())
    }

    /// One row of the file tree: 44 px at the base text size, the selected one
    /// lifted with the accent down its left edge, and a `changes` dot on notes
    /// with unsaved text.
    fn render_tree_row(
        &mut self,
        item: &notes_core::NotesTreeItem,
        depth: usize,
        index: usize,
        editor_text: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if item.is_folder {
            self.render_folder_band(item, depth, index, cx)
        } else {
            self.render_note_row(item, depth, index, editor_text, cx)
        }
    }

    /// A folder's band: chevron, glyph, quiet name, then how many notes it
    /// holds — the tree's version of station's group band.
    fn render_folder_band(
        &mut self,
        item: &notes_core::NotesTreeItem,
        depth: usize,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let expanded = self.expanded.contains(&item.full_path);
        let cursor = self.tree_cursor.as_ref() == Some(&item.full_path);
        let id = gpui::ElementId::NamedInteger(
            SharedString::from(format!("note-item-{}-{}", depth, item.name)),
            index as u64,
        );
        let selector_name = item.name.clone();
        let name_selector = format!("note-name-{}", item.name);
        let actions = self.row_actions(item, index, cx);
        div()
            .id(id)
            .debug_selector(move || format!("note-item-{}", selector_name))
            .a11y_tree_item(item.name.clone(), Some(expanded))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(theme::TREE_ICON_GAP))
            .w_full()
            .h(px(theme::scaled(TREE_ROW_HEIGHT)))
            .pl(Self::tree_row_inset(depth))
            .pr_3()
            .when(cursor && self.list_focused(), |d| d.bg(theme::raised()))
            .hover(|s| s.bg(theme::panel()))
            .on_mouse_down(MouseButton::Right, {
                let path = item.full_path.clone();
                let is_folder = item.is_folder;
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.open_row_menu(path.clone(), is_folder, event.position, cx);
                    cx.stop_propagation();
                })
            })
            .on_click({
                let item = item.clone();
                cx.listener(move |this, _, window, cx| {
                    this.tree_cursor = Some(item.full_path.clone());
                    // the row is drawn in one of two scopes, so it focuses the
                    // list that is actually on screen
                    let focus = this.list_focus().clone();
                    window.focus(&focus, cx);
                    if this.expanded.contains(&item.full_path) {
                        this.expanded.remove(&item.full_path);
                    } else {
                        this.expanded.insert(item.full_path.clone());
                    }
                    this.remember_expanded();
                    cx.notify();
                })
            })
            .child(icon(
                if expanded {
                    "icons/icon-chevron-down.svg"
                } else {
                    "icons/icon-chevron-right.svg"
                },
                px(theme::icon_tiny()),
                theme::text_faint(),
            ))
            .child(icon(
                "icons/icon-folder.svg",
                px(theme::icon_tiny()),
                theme::text_muted(),
            ))
            .child(
                div()
                    .debug_selector(move || name_selector.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(theme::font_sub()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text_dim())
                    .child(item.name.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::font_mono_meta()))
                    .text_color(theme::text_muted())
                    .child(
                        self.folder_counts
                            .get(&item.full_path)
                            .copied()
                            .unwrap_or_default()
                            .to_string(),
                    ),
            )
            .child(actions)
            .into_any_element()
    }

    /// A note's row: the name at name size, its age on the right, the pin when
    /// it has one, and the row's verb — a full-width band.
    fn render_note_row(
        &mut self,
        item: &notes_core::NotesTreeItem,
        depth: usize,
        index: usize,
        editor_text: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = self.open_note.as_ref() == Some(&item.full_path);
        let cursor = self.tree_cursor.as_ref() == Some(&item.full_path);
        let pinned = self.is_pinned(&item.full_path);
        let unsaved = self.dirty.contains_key(&item.full_path)
            || (selected && editor_text != self.saved_text.as_str());
        let age = age_label(item.modified);
        let id = gpui::ElementId::NamedInteger(
            SharedString::from(format!("note-item-{}-{}", depth, item.name)),
            index as u64,
        );
        let selector_name = item.name.clone();
        let name_selector = format!("note-name-{}", item.name);
        let pin_selector = format!("note-pin-{}", item.name);
        let pin_path = item.full_path.clone();
        let actions = self.row_actions(item, index, cx);
        div()
            .id(id)
            .debug_selector(move || format!("note-item-{}", selector_name))
            .a11y_tree_item(item.name.clone(), None)
            .relative()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(theme::TREE_ICON_GAP))
            .w_full()
            .h(px(theme::scaled(TREE_ROW_HEIGHT)))
            .pl(Self::tree_row_inset(depth))
            .pr_3()
            .when(selected, |d| {
                d.bg(theme::raised()).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(3.))
                        .bg(theme::accent()),
                )
            })
            .when(!selected, |d| d.hover(|s| s.bg(theme::panel())))
            .when(cursor && !selected && self.list_focused(), |d| {
                d.bg(theme::raised())
            })
            // A zero-size marker for the focus-emphasis probe: it is in the
            // frame exactly when this cursor row is drawn with the gate open.
            .when(cursor && self.list_focused(), |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(0.))
                        .debug_selector(|| "note-cursor-emphasis".into()),
                )
            })
            .on_mouse_down(MouseButton::Right, {
                let path = item.full_path.clone();
                let is_folder = item.is_folder;
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.open_row_menu(path.clone(), is_folder, event.position, cx);
                    cx.stop_propagation();
                })
            })
            .on_click({
                let item = item.clone();
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    this.tree_cursor = Some(item.full_path.clone());
                    // the row is drawn in one of two scopes, so it focuses the
                    // list that is actually on screen
                    let focus = this.list_focus().clone();
                    window.focus(&focus, cx);
                    if event.click_count() > 1 {
                        // a second click keeps the note, as VS Code's
                        // double click in the explorer does
                        this.open_note_new_tab(item.full_path.clone(), window, cx);
                    } else {
                        this.open_note_preview(item.full_path.clone(), window, cx);
                    }
                    cx.notify();
                })
            })
            .on_mouse_down(MouseButton::Middle, {
                let path = item.full_path.clone();
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.tree_cursor = Some(path.clone());
                    this.open_note_new_tab(path.clone(), window, cx);
                })
            })
            .child(icon(
                "icons/icon-note.svg",
                px(theme::icon_tiny()),
                theme::text_muted(),
            ))
            .child(
                div()
                    .debug_selector(move || name_selector.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(theme::font_name()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(item.name.clone()),
            )
            .when(unsaved, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .size(px(6.))
                        .rounded_full()
                        .bg(theme::CHANGES),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::font_mono_meta()))
                    .text_color(theme::text_muted())
                    .child(age),
            )
            .when(pinned, |row| {
                row.child(
                    div()
                        .id(("note-pin", index as u64))
                        .debug_selector(move || pin_selector.clone())
                        .a11y_button("Unpin note")
                        .cursor_pointer()
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .p_0p5()
                        .hover(|s| s.bg(theme::panel()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_pin(&pin_path, cx);
                        }))
                        .child(icon(
                            "icons/icon-star-filled.svg",
                            px(theme::icon_tiny()),
                            theme::accent_ink(),
                        )),
                )
            })
            .child(actions)
            .into_any_element()
    }

    /// The row's trailing verb: the row menu, quiet until hovered.
    fn row_actions(
        &self,
        item: &notes_core::NotesTreeItem,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let action_selector = format!("note-actions-{}", item.name);
        div()
            .id(("note-actions", index as u64))
            .debug_selector(move || action_selector.clone())
            .a11y_button("Note actions")
            .cursor_pointer()
            .flex_shrink_0()
            .ml_1()
            .rounded(px(6.))
            .p_0p5()
            .opacity(0.55)
            .hover(|style| style.bg(theme::raised()).opacity(1.))
            .on_mouse_down(MouseButton::Left, {
                let path = item.full_path.clone();
                let is_folder = item.is_folder;
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.open_row_menu(path.clone(), is_folder, event.position, cx);
                    cx.stop_propagation();
                })
            })
            .child(icon(
                "icons/icon-more.svg",
                px(theme::icon_tiny()),
                theme::text_faint(),
            ))
            .into_any_element()
    }

    /// The virtualized tree: `uniform_list` renders only the rows the viewport
    /// shows, so a large store costs the same as a small one.
    fn render_tree_list(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let mut rows = Vec::new();
        let tree = self.tree.clone();
        self.visible_tree_rows(&tree, 0, &mut rows);
        // the editor's own handle: comparing a row's unsaved dot needs the
        // text, and a clone here is a refcount bump, not a copy
        let editor_text = self.editor.read(cx).value();
        let count = rows.len();
        uniform_list(
            SharedString::from("notes-tree-rows"),
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|index| {
                        let (item, depth) = &rows[index];
                        this.render_tree_row(item, *depth, index, &editor_text, cx)
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.tree_scroll)
        // the tree is the inner scrollable of the list pane: when a wheel
        // event moves it, it is consumed here, so nothing outside — today or
        // after a later restack — reacts to the same event
        .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
            let handle = this.tree_scroll.0.borrow().base_handle.clone();
            // a `gpui::list` turns a line delta into pixels with 20, not the
            // window's line height; the edge test needs the same basis
            let delta = event.delta.pixel_delta(px(20.)).y;
            warpui_kit_core::scroll::consume_wheel_by(&handle, delta, cx);
        }))
        .flex_1()
        .min_h_0()
        .w_full()
        .debug_selector(|| "notes-tree-rows".into())
        .into_any_element()
    }

    /// The editor's head: the file name in mono, the unsaved mark, Save, and
    /// Move to Trash, over the format bar.
    /// The editor's head: the note's identity, its facts, then the tools —
    /// Warp Station's detail head.
    fn render_editor_head(&mut self, dirty: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        // formatting row: fourteen buttons in four groups — text styles and
        // links; headings; lists and quote; block inserts. Icon buttons where
        // the asset set has a glyph and short text labels for the rest.
        let mut formats = div().flex().flex_row().items_center().gap_0p5();
        let spec: [(&str, &str, Option<&str>, bool); 14] = [
            ("bold", "B", None, false),
            ("italic", "I", None, false),
            ("strike", "S", None, false),
            ("code", "", Some("icons/icon-code.svg"), false),
            ("link", "", Some("icons/icon-link.svg"), false),
            ("h1", "H1", None, true),
            ("h2", "H2", None, false),
            ("h3", "H3", None, false),
            ("bullet", "", Some("icons/icon-list-bullet.svg"), true),
            ("numbered", "", Some("icons/icon-list-ordered.svg"), false),
            ("task", "", Some("icons/icon-task.svg"), false),
            ("quote", "", Some("icons/icon-quote.svg"), false),
            ("codeblock", "", Some("icons/icon-code-block.svg"), true),
            ("hr", "—", None, false),
        ];
        for (format, label, icon_path, separator) in spec {
            if separator {
                formats = formats.child(
                    div()
                        .mx_1()
                        .h(px(theme::scaled(14.)))
                        .w(px(1.))
                        .bg(theme::line_strong()),
                );
            }
            let mut button = div()
                .id(SharedString::from(format!("fmt-{format}")))
                .a11y_button(format_label(format))
                .cursor_pointer()
                .rounded(px(6.))
                .size(px(theme::scaled(26.)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(theme::font_meta()))
                .text_color(theme::text_muted())
                .hover(|s| s.bg(theme::raised()).text_color(theme::text()))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.apply_format(format, window, cx)),
                );
            if let Some(path) = icon_path {
                button = button.child(icon(path, px(theme::icon_tiny()), theme::text_muted()));
            } else {
                button = button.child(label);
            }
            formats = formats.child(button);
        }

        let title = self
            .open_note
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());
        let pin_path = self.open_note.clone();
        let pinned = pin_path.as_deref().is_some_and(|path| self.is_pinned(path));
        let toggle_path = pin_path.clone();
        let verbs_path = pin_path.clone();

        div()
            .id("notes-toolbar")
            .debug_selector(|| "notes-toolbar".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .pt_4()
            .px(px(theme::scaled(shell::DETAIL_PADDING)))
            .pb_2()
            .border_b_1()
            .border_color(theme::hairline())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::scaled(10.)))
                    .min_h(px(theme::scaled(36.)))
                    .child(
                        div()
                            .id("note-pin-toggle")
                            .debug_selector(|| "note-pin-toggle".into())
                            .a11y_toggle(if pinned { "Unpin note" } else { "Pin note" }, pinned)
                            .cursor_pointer()
                            .flex_shrink_0()
                            .size(px(theme::scaled(24.)))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|d| d.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(path) = toggle_path.clone() {
                                    this.toggle_pin(&path, cx);
                                }
                            }))
                            .child(icon(
                                if pinned {
                                    "icons/icon-star-filled.svg"
                                } else {
                                    "icons/icon-star.svg"
                                },
                                px(theme::icon_medium()),
                                if pinned {
                                    theme::accent_ink()
                                } else {
                                    theme::text_muted()
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("note-title")
                            .debug_selector(|| "note-title".into())
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(theme::font_screen_title()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(title),
                    )
                    .when(self.conflict, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(theme::font_meta()))
                                .text_color(theme::DANGER)
                                .child("● changed on disk"),
                        )
                    })
                    .when(dirty && !self.conflict, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(theme::font_meta()))
                                .text_color(theme::CHANGES)
                                .child("● unsaved"),
                        )
                    })
                    .child(
                        warpui_kit_core::controls::icon_button("note-verbs", "Note menu")
                            .debug_selector(|| "note-verbs".into())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    if let Some(path) = verbs_path.clone() {
                                        this.open_row_menu(path, false, event.position, cx);
                                    }
                                    cx.stop_propagation();
                                }),
                            )
                            .child(icon(
                                "icons/icon-more.svg",
                                px(theme::icon_small()),
                                theme::text_dim(),
                            )),
                    ),
            )
            .when_some(self.open_note.clone(), |toolbar, path| {
                let age = edited_age(&path, &mut self.age_cache);
                toolbar.child(
                    div()
                        .mt_1()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(theme::scaled(14.)))
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_dim())
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(SharedString::from(theme::code_font()))
                                .text_size(px(theme::font_mono_meta()))
                                .max_w(px(theme::scaled(theme::NOTE_PATH_MAX_W)))
                                .child(compact_path(&self.store_root, &path)),
                        )
                        .child(format!("Edited {age}")),
                )
            })
            .child(formats)
            .into_any_element()
    }

    /// The live editor at note size; everything else scales from it.
    fn editor_element(&self, cx: &Context<Self>) -> LiveEditor {
        let page = cx.weak_entity();
        LiveEditor::new(&self.editor)
            .aria_label("Note body")
            .text_size(px(theme::font_note()))
            .surface(theme::panel())
            .on_paste(move |item, window, cx| Self::paste_from_clipboard(&page, item, window, cx))
    }

    fn render_editor(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.open_note.is_none() {
            let can_create = self.notes_scope.is_some() || !self.tree.is_empty();
            return div()
                .id("notes-empty")
                .debug_selector(|| "notes-empty".into())
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(icon(
                    "icons/icon-note.svg",
                    px(theme::EMPTY_MARK_ICON),
                    theme::text_faint(),
                ))
                .child(
                    div()
                        .text_size(px(theme::font_heading()))
                        .text_color(theme::text_muted())
                        .child("No note open"),
                )
                .child(
                    div()
                        .text_size(px(theme::font_body()))
                        .text_color(theme::text_faint())
                        .child("Pick one from the tree, or start a new note."),
                )
                .when(can_create, |column| {
                    column.child(
                        div()
                            .id("notes-empty-new")
                            .debug_selector(|| "notes-empty-new".into())
                            .a11y_button("New note")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_4()
                            .mt_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(theme::font_control()))
                            .font_weight(FontWeight::MEDIUM)
                            // the design's plain button: panel fill, control
                            // border — the accent outline was this app's own
                            // invention, and the empty state's one primary is
                            // the New note control in the tree above it
                            .border_1()
                            .border_color(theme::line_strong())
                            .bg(theme::panel())
                            .text_color(theme::text())
                            .hover(|s| s.bg(theme::raised()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_create_form(window, cx);
                            }))
                            .child(icon(
                                "icons/icon-plus.svg",
                                px(theme::icon_tiny()),
                                theme::text_dim(),
                            ))
                            .child("New note"),
                    )
                })
                .into_any_element();
        }
        // the right pane of the Tab order, only while the live editor is
        // drawn (the empty state above has no input to land in)
        let editor_focus = self.editor.read(cx).focus_handle().clone();
        self.pane_nav.register(&editor_focus);
        div()
            .id("notes-live")
            .debug_selector(|| "notes-live".into())
            .flex_1()
            .min_h_0()
            // the editor scrolls on every wheel over its surface (its own
            // handler, scrollbar included) and never chains past its edge —
            // so the event ends here instead of reaching anything outside
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.editor_element(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PaletteItem, fuzzy_score, map_caret, match_ranges, order_palette_items,
        rewrite_links_in_text, splice_links,
    };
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
        let (_, spans) = super::fuzzy_score_spans("task", "task.md").expect("a prefix match");
        assert_eq!(
            spans,
            vec![0..4],
            "a contiguous match is one marked run, not four"
        );
        assert_eq!(&"task.md"[spans[0].clone()], "task", "the span's own bytes");

        // a scattered subsequence marks each matched character separately, so
        // the row shows why "pn" found "projects/note.md"
        let (_, scattered) =
            super::fuzzy_score_spans("pn", "projects/note.md").expect("a subsequence match");
        let marked: Vec<&str> = scattered
            .iter()
            .map(|span| &"projects/note.md"[span.clone()])
            .collect();
        assert_eq!(marked, vec!["p", "n"]);

        // the empty query marks nothing, and a miss reports nothing at all
        assert_eq!(
            super::fuzzy_score_spans("", "task.md").map(|(_, spans)| spans),
            Some(Vec::new())
        );
        assert!(super::fuzzy_score_spans("zzz", "task.md").is_none());
    }

    #[test]
    fn outline_headings_carry_their_byte_offsets() {
        let headings = super::headings_for("# Note\n\n## Section\n");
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
        assert_eq!(super::map_caret(3, &edits), 3);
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
