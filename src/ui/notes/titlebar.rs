//! The window chrome: the title bar and its search, the rail, the tab strip,
//! the body and its splitter, the toasts, and the running-jobs panel.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use gpui::Focusable;
use gpui::prelude::*;
use gpui::{
    Context, FontWeight, MouseButton, SharedString, Window, WindowControlArea, canvas, div, px,
};
use std::path::PathBuf;
use std::sync::Arc;
use warpui_kit_core::{about, motion, shell};

use super::{NotesPage, NoticeKind, SPLITTER_WIDTH, Section};

#[derive(Clone)]
pub(super) struct Notice {
    pub(super) kind: NoticeKind,
    pub(super) text: String,
    pub(super) expires: std::time::Instant,
    pub(super) action: Option<NoticeAction>,
    /// A counter that moves with every new toast: the entrance animation keys
    /// on it, so a second toast plays its own entrance instead of inheriting
    /// the first one's finished animation (which reads as "no animation").
    pub(super) seq: u64,
}

#[derive(Clone)]
pub(super) enum NoticeAction {
    UndoTrash {
        entry: crate::trash::TrashEntry,
        reopen: Option<PathBuf>,
    },
    /// The whole Trash was emptied: the toast puts the parked batch back.
    UndoEmptyTrash { batch: crate::trash::EmptiedBatch },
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

#[derive(Clone, Debug)]
pub(super) struct OpenTab {
    pub(super) path: PathBuf,
    pub(super) saved_text: String,
    pub(super) saved_meta: Option<notes_core::FileMeta>,
    pub(super) conflict: bool,
    /// VS Code's preview tab: a single click in the list lands here and the
    /// next single click takes the slot over. Opening the tab deliberately
    /// (double click, menu, link, launch) keeps it.
    pub(super) preview: bool,
    /// The caret this tab was left with, as a byte offset into the note. A
    /// tab switch reloads the document through `set_value`, which parks the
    /// selection at the note start, so the caret is captured on the way out
    /// and put back afterwards. Only the caret travels: `set_value` also
    /// clears the undo stack and returns the viewport to the top, and the kit
    /// exposes no scroll setter, so a tab comes back at its caret rather than
    /// at its pixel scroll or its history (the roadmap's D5 decision).
    pub(super) caret: usize,
}

/// One tab's strip state, read out before the borrow of `self` ends.
pub(super) struct TabChip {
    pub(super) title: String,
    pub(super) active: bool,
    pub(super) dirty: bool,
    pub(super) preview: bool,
}

/// The title bar's search field: the design's `min(460px, 36vw)` measure,
/// fixed so the popup under it can line up with its edges.
pub(super) const SEARCH_W: f32 = 460.;

/// How many results the popup lists before it says how many are left. A popup
/// is a glance; the tree is the way to everything.
pub(super) const SEARCH_POPUP_ROWS: usize = 8;

/// The full results view is a list, but a 2000-hit store must not lay out
/// every row at once.
pub(super) const SEARCH_RESULTS_ROWS: usize = 200;

/// The full results head's word when a search cap cut the answer short: one
/// short line, because a capped result that says nothing reads as "this is
/// the whole store".
pub(super) const CAPPED_SEARCH_LINE: &str = "Search capped: some notes were not read.";

pub(super) const SHOW_TOOLTIPS: bool = true;

/// The popup head's shorter form: the popup is one line wide, and its head
/// already carries the hit count.
pub(super) const CAPPED_SEARCH_WORD: &str = "some notes not read";

/// The chip row's cap note: one short line, because a capped tag list that
/// said nothing would read as the whole store's tags.
pub(super) const CAPPED_TAGS_LINE: &str = "Tags capped: some notes were not read.";

pub(super) fn highlighted_excerpt(window: &mut Window, text: &str, term: &str) -> gpui::AnyElement {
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

pub(super) fn match_ranges(text: &str, term: &str) -> Vec<std::ops::Range<usize>> {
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

/// Every note's file name in the tree.
pub(super) fn collect_note_names(
    items: &[Arc<notes_core::NotesTreeItem>],
    names: &mut Vec<String>,
) {
    for item in items {
        if item.is_folder {
            collect_note_names(&item.children, names);
        } else {
            names.push(item.name.clone());
        }
    }
}

impl NotesPage {
    pub(super) fn set_note_window_title(&self, window: &mut Window) {
        window.set_window_title(&self.note_window_title());
    }

    /// The OS title, in the family's order: what runs, else the open note's
    /// name, else the app alone. Activity leads so a truncated taskbar label
    /// still carries it, and it goes through the kit formatter so the wording
    /// cannot drift from every other suite app.
    pub(super) fn note_window_title(&self) -> String {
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

    /// Puts the keyboard in the title bar's search field. The one place the
    /// field is focused from, so the plain `Ctrl+K` and the sheet's
    /// `Ctrl+Shift+K` cannot drift apart.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// The window's rect as the settings file stores it. A maximized or
    /// fullscreen window keeps the box it would come back to, so toggling
    /// fullscreen and quitting does not forget where the window stood.
    pub(super) fn bounds_rect(window: &Window) -> Option<crate::ui_prefs::WindowBox> {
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
    pub(super) fn track_bounds(&mut self, window: &Window) {
        let Some(boxed) = Self::bounds_rect(window) else {
            return;
        };
        if self.prefs.window_box == Some(boxed) {
            return;
        }
        self.prefs.window_box = Some(boxed);
        self.prefs.save();
    }

    pub(super) fn run_search(&mut self, term: String, cx: &mut Context<Self>) {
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

    pub(super) fn open_search_hit(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search_hit_inner(index, false, window, cx);
    }

    pub(super) fn open_search_hit_in_new_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search_hit_inner(index, true, window, cx);
    }

    pub(super) fn open_search_hit_inner(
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

    pub(super) fn toggle_search_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notes_scope.is_none() {
            return;
        }
        self.search_all_notes = !self.search_all_notes;
        let term = self.search.read(cx).value().to_string();
        self.run_search(term, cx);
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    pub(super) fn open_search_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn close_search_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_results_open = false;
        if self.open_note.is_some() {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            window.focus(&self.tree_focus, cx);
        }
        cx.notify();
    }

    /// The list pane's visibility, wherever it is toggled from — the state
    /// and its remembered copy move together.
    pub(super) fn toggle_list(&mut self, cx: &mut Context<Self>) {
        self.list_visible = !self.list_visible;
        self.prefs.list_visible = self.list_visible;
        self.prefs.save();
        cx.notify();
    }

    /// The rail's open section, remembered so a restart reopens it.
    pub(super) fn set_section(&mut self, section: Section, cx: &mut Context<Self>) {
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
    pub(super) fn refresh_about_members(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn render_rail(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
    pub(super) fn render_tab_strip(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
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

    /// Everything right of the rail: the list and the editor (or Settings).
    pub(super) fn render_body(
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
    pub(super) fn render_splitter(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
    pub(super) fn render_toasts(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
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

    pub(super) fn render_search_results(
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

    /// The running panel, hanging under the title bar's activity chip: every
    /// live job — the store search, the backlinks scan, the About probe —
    /// with what it walks. Closed by a press outside, Escape, or the last job
    /// finishing.
    pub(super) fn render_running_panel(&mut self) -> Option<gpui::AnyElement> {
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
    pub(super) fn render_titlebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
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

    /// The search results, as the design's popup under the title bar field.
    /// Absent while the field is empty; the popup is the only thing a search
    /// draws, so the tree underneath keeps its scroll and selection.
    pub(super) fn render_search_popup(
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
}
