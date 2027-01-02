//! The list pane: the file tree, the pinned list over it, the list head
//! and its cursor — the one surface that owns the left pane.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use gpui::prelude::*;
use gpui::{
    Context, FontWeight, MouseButton, ScrollEvent, ScrollStrategy, SharedString, Window, div, px,
    uniform_list,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use warpui_kit_core::{list_nav, motion, pane_nav, shell};

use super::dialogs::{PromptKind, note_word};
use super::probe::find_tree_item;
use super::templates::CreateMenu;
use super::titlebar::CAPPED_TAGS_LINE;
use super::util::{age_label, store_relative};
use super::{NotesPage, NoticeKind};

/// What the list pane shows: the whole tree, or just the pinned notes. Per
/// window, like the tree cursor — two windows do not fight over one scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListScope {
    All,
    Pinned,
}

/// Tooltips always show in the standalone window: there is no embedded-
/// surface setting that gates them.
/// One tree row: fixed, so `uniform_list` can size the whole list.
pub const TREE_ROW_HEIGHT: f32 = 44.;

/// How many notes the Pinned scope holds.
///
/// The list is persisted with the window's other remembered bits and drawn in
/// one `uniform_list`, so it is a fixed budget rather than an unbounded
/// history. Reaching it refuses the new pin — naming the note that would have
/// fallen off — instead of dropping the oldest one in silence, which is how
/// search, tags and backlinks already report their own caps.
pub const MAX_PINS: usize = 200;

/// The list head's counts: what the drawn tree holds, the store's total behind
/// it, and the pins in scope — three numbers, because a filtered list must not
/// read as the whole store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ListCounts {
    pub(super) shown: usize,
    pub(super) total: usize,
    pub(super) pinned: usize,
}

/// What a row carries while it is being dragged. The payload is only the
/// entry's path and kind: the drop re-reads the tree, so a drag that outlives
/// a store change moves what is on disk now, not what was on screen when the
/// press started.
pub(super) struct DraggedEntry {
    pub(super) path: PathBuf,
    pub(super) is_folder: bool,
}

/// The chip the pointer carries: the entry's name, so the drag reads as "this
/// note", not as a ghost of the whole row.
struct DragPreview {
    name: String,
    is_folder: bool,
}

impl gpui::Render for DragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::TREE_ICON_GAP))
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(theme::raised())
            .border_1()
            .border_color(theme::line_strong())
            .child(icon(
                if self.is_folder {
                    "icons/icon-folder.svg"
                } else {
                    "icons/icon-note.svg"
                },
                px(theme::icon_tiny()),
                theme::text_muted(),
            ))
            .child(
                div()
                    .text_size(px(theme::font_sub()))
                    .text_color(theme::text())
                    .child(self.name.clone()),
            )
    }
}

impl NotesPage {
    /// What a drop means: the dragged entry moves into `folder` (which is
    /// always a folder row). The tree's own `move_entry` does the work — the
    /// same call the "Move to folder…" card makes — so a drag cannot reach a
    /// move the card would refuse, and a failure is the card's own message.
    ///
    /// A no-op drop (the entry's current parent) says nothing: a toast that
    /// claims a move that did not happen is worse than silence.
    pub(super) fn drop_entry_on_folder(
        &mut self,
        dragged: &DraggedEntry,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = self.notes_root();
        let parent = dragged
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| scope.clone());
        // the drag carried a path, and the payload is re-checked here: the row
        // it came from may be gone by the time the drop lands
        if !dragged.path.exists() {
            self.notice(cx, NoticeKind::Error, "that entry is gone");
            return;
        }
        if parent == folder {
            return;
        }
        match notes_core::move_entry(&scope, &dragged.path, folder) {
            Ok(new_path) => {
                self.after_path_change(&dragged.path, &new_path, window, cx);
                // the folder it landed in has to show it, or the row vanishes
                // into a collapsed band and the drag reads as a delete
                self.expanded.insert(folder.to_path_buf());
                self.remember_expanded();
                self.notice(
                    cx,
                    NoticeKind::Info,
                    if dragged.is_folder {
                        "folder moved"
                    } else {
                        "note moved"
                    },
                );
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
        cx.notify();
    }

    /// Whether `dragged` may land on `folder`: never on itself, never into its
    /// own descendant (a folder cannot hold itself), and never on the folder it
    /// already lives in — that drop would be a silent no-op, so the row does not
    /// even light up for it.
    pub(super) fn accepts_drop(dragged: &DraggedEntry, folder: &Path) -> bool {
        if dragged.path == folder {
            return false;
        }
        if dragged.path.is_dir() && folder.starts_with(&dragged.path) {
            return false;
        }
        dragged.path.parent() != Some(folder)
    }

    pub(super) fn rebuild_pinned_set(&mut self) {
        self.pinned_set = Arc::new(
            self.prefs
                .pinned
                .iter()
                .map(|relative| self.store_root.join(relative))
                .collect(),
        );
    }

    pub(super) fn is_pinned(&self, path: &Path) -> bool {
        self.pinned_set.contains(path)
    }

    pub(super) fn toggle_pin(&mut self, path: &Path, cx: &mut Context<Self>) {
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
            // A full pin list refuses the new pin instead of dropping the
            // oldest one in silence: a pin that disappears on its own reads as
            // a bug, and the note it was on is the one a person would want
            // back. The refusal names that note, so unpinning it is one press
            // away. Search, tags and backlinks all announce their caps the
            // same way; the pins' cap is the list's length, not a walk.
            if let Some(evicted) = pin_cap_overflow(&self.prefs.pinned, MAX_PINS) {
                self.notice(
                    cx,
                    NoticeKind::Info,
                    &format!(
                        "Pin list is full ({MAX_PINS}); unpin {} first",
                        pin_label(evicted)
                    ),
                );
                cx.notify();
                return;
            }
            self.prefs.pinned.insert(0, relative);
            self.notice(cx, NoticeKind::Info, "note pinned");
        }
        self.prefs.save();
        self.rebuild_pinned_set();
        // unpinning the row the Pinned scope's cursor sits on removes that
        // row; a cursor on a row that is gone must not stay armed
        self.prune_tree_cursor();
        cx.notify();
    }

    pub(super) fn open_tree_entry(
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
        } else if notes_core::is_asset_path(&path) {
            self.open_asset_preview(path, window, cx);
        } else {
            self.open_note(path, window, cx);
        }
    }

    /// The row menu's "Open folder": a note reveals its parent, a folder
    /// opens itself, both in the desktop file manager.
    pub(super) fn open_entry_folder(
        &mut self,
        path: &Path,
        is_folder: bool,
        cx: &mut Context<Self>,
    ) {
        let folder = crate::folder::entry_folder(path, is_folder);
        if let Err(err) = crate::folder::open_folder(&folder) {
            self.notice(
                cx,
                NoticeKind::Error,
                &format!("could not open folder: {err}"),
            );
        }
        cx.notify();
    }

    /// The list pane: the tree tools over the tree, on the shell's list
    /// surface. Search does not replace the tree — its results are the title
    /// bar's popup — so the list keeps its scroll and selection while typing.
    pub(super) fn render_tree(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // The launch creates the store root, so there is always somewhere to
        // put a first note — even an empty whole-store window with no repo
        // pin. The old tree-empty guard hid both create controls there.
        let can_create = true;
        let counts = self.list_counts();
        // the left pane of the Tab order, only while the list is drawn: the
        // scope that is on screen is the one on the row
        self.pane_nav.register(self.list_focus());
        let tree_focus = self.tree_focus.clone();
        let tree = shell::list_pane(self.prefs.list_width)
            .id("notes-sidebar")
            .debug_selector(|| "notes-sidebar".into())
            .role(gpui::Role::Tree)
            .aria_label("Notes")
            .track_focus(&tree_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_tree_key(event, window, cx);
            }))
            // the head: the live counts, the list's tools, then the scope
            .child(self.render_list_head(counts, can_create, window, cx))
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
    pub(super) fn list_focus(&self) -> &gpui::FocusHandle {
        match self.list_scope {
            ListScope::All => &self.tree_focus,
            ListScope::Pinned => &self.pinned_focus,
        }
    }

    /// Whether the drawn list scope owns the keys. The tree's cursor lives in
    /// both scopes, so its raised emphasis follows whichever list is armed.
    pub(super) fn list_focused(&self) -> bool {
        match self.list_scope {
            ListScope::All => self.tree_focused,
            ListScope::Pinned => self.pinned_focused,
        }
    }

    /// The list head: the live counts over the list's tools, then the scope —
    /// Warp Station's list-head shape.
    pub(super) fn render_list_head(
        &mut self,
        counts: ListCounts,
        can_create: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let page = cx.entity();
        let choices = vec![
            warpui_kit_core::settings::Choice::new(
                "all",
                format!("All {}", counts.shown),
                self.list_scope == ListScope::All,
            ),
            warpui_kit_core::settings::Choice::new(
                "pinned",
                format!("Pinned {}", counts.pinned),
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
                                    .child(match self.tag_filter.as_deref() {
                                        Some(_) => format!(
                                            "{} of {} {}",
                                            counts.shown,
                                            counts.total,
                                            note_word(counts.total)
                                        ),
                                        None => {
                                            format!("{} {}", counts.shown, note_word(counts.shown))
                                        }
                                    }),
                            )
                            .child(match self.tag_filter.as_deref() {
                                Some(tag) => format!(" · #{tag}"),
                                None => format!(" · {} pinned", counts.pinned),
                            }),
                    )
                    .when(can_create, |row| {
                        row.child(
                            div()
                                .id("note-new")
                                .debug_selector(|| "note-new".into())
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
                                    px(theme::icon_small()),
                                    theme::text_muted(),
                                )),
                        )
                    })
                    // the tree's order: two choices, a click each. It is a
                    // menu-less toggle on purpose — no chord, so nothing can
                    // collide with the editor's kit bindings
                    .child(
                        div()
                            .id("notes-list-sort")
                            .debug_selector(|| "notes-list-sort".into())
                            .role(gpui::Role::Group)
                            .aria_label("Sort the tree")
                            .child(warpui_kit_core::settings::segmented(
                                "notes-list-sort",
                                vec![
                                    warpui_kit_core::settings::Choice::new(
                                        "name",
                                        "A–Z",
                                        self.note_sort() == notes_core::NoteSort::Name,
                                    ),
                                    warpui_kit_core::settings::Choice::new(
                                        "modified",
                                        "Newest",
                                        self.note_sort() == notes_core::NoteSort::Modified,
                                    ),
                                ],
                                {
                                    let page = page.clone();
                                    move |key, _, cx| {
                                        let sort = notes_core::NoteSort::from_key(key.as_ref());
                                        page.update(cx, |this, cx| this.set_note_sort(sort, cx));
                                    }
                                },
                            )),
                    )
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
            .child(self.render_tag_chips(window, cx))
            .into_any_element()
    }

    /// The chips the row draws, "All tags" first: the cursor and the drawn
    /// order are one list, so a chip the arrows step onto is always a chip that
    /// is on screen.
    pub(super) fn tag_chip_rows(&self) -> Vec<Option<String>> {
        let mut rows = vec![None];
        rows.extend(
            self.tag_scan
                .counts
                .iter()
                .map(|(tag, _)| Some(tag.clone())),
        );
        rows
    }

    /// Where the chip cursor sits, as an index into [`Self::tag_chip_rows`].
    /// A tag that left the store (an External edit, a scope change) leaves the
    /// cursor at the top rather than on a row that no longer draws.
    fn tag_cursor_index(&self, rows: &[Option<String>]) -> usize {
        self.tag_cursor
            .as_ref()
            .and_then(|cursor| rows.iter().position(|row| row.as_ref() == Some(cursor)))
            .unwrap_or(0)
    }

    /// `Alt+T`: put the keys on the chip row. It arms the cursor at the chip
    /// that is actually selected, so the keyboard opens where the pointer left
    /// the list — and the row is only drawn while there is something to pick,
    /// so a store with no tags leaves the chord to do nothing.
    pub(super) fn focus_tag_chips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tag_scan.counts.is_empty() {
            return;
        }
        let rows = self.tag_chip_rows();
        self.tag_cursor = self
            .tag_filter
            .clone()
            .filter(|tag| rows.iter().any(|row| row.as_ref() == Some(tag)));
        let focus = self.tag_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// The chip row's keys: the same list grammar the tree uses (`list_nav`),
    /// then `Enter`/`Space` to pick and `Escape` to hand the keys back to the
    /// list. An arrow that cannot move is consumed anyway, so the key never
    /// wanders into the tree behind the head.
    pub(super) fn handle_tag_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            let focus = self.list_focus().clone();
            window.focus(&focus, cx);
            cx.stop_propagation();
            return;
        }
        let rows = self.tag_chip_rows();
        if key == "enter" || key == "space" {
            let picked = rows
                .get(self.tag_cursor_index(&rows))
                .cloned()
                .unwrap_or_default();
            // picking the chip that is already on clears the filter, the same
            // toggle the pointer's press is
            let next = if self.tag_filter == picked {
                None
            } else {
                picked
            };
            self.set_tag_filter(next, cx);
            // the cursor follows the filter, so `Alt+T` next time opens where
            // the list actually is
            self.tag_cursor = self.tag_filter.clone();
            cx.stop_propagation();
            return;
        }
        if let Some(list_key) = list_nav::list_key(event) {
            let Some(next) = list_nav::step(
                Some(self.tag_cursor_index(&rows)),
                rows.len(),
                list_key,
                rows.len(),
            ) else {
                cx.stop_propagation();
                return;
            };
            self.tag_cursor = rows[next].clone();
            cx.notify();
            cx.stop_propagation();
        }
    }

    /// The chip row under the scope row: "All tags" and one chip per tag the
    /// scan found, each with its count.
    ///
    /// Only tags that exist get a chip — an empty row would be furniture. A
    /// capped scan says so in one line under the row, because a chip list that
    /// left notes unread must not read as the whole store.
    pub(super) fn render_tag_chips(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // the row is armed exactly when the window says its handle holds the
        // keys: asking the window is one source of truth, and it cannot lag
        // the frame it is read in
        let armed = self.tag_focus.is_focused(window);
        let scan = self.tag_scan.clone();
        if scan.counts.is_empty() && self.tag_filter.is_none() {
            return div().into_any_element();
        }
        let selected = self.tag_filter.clone();
        let tag_focus = self.tag_focus.clone();
        let cursor = self.tag_cursor.clone();
        let mut row = div()
            .id("notes-tag-chips")
            .debug_selector(|| "notes-tag-chips".into())
            .role(gpui::Role::Toolbar)
            .aria_label("Tags")
            .track_focus(&tag_focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.handle_tag_key(event, window, cx);
            }))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .w_full()
            .min_w_0()
            // the row reads as armed only while it owns the keys: a permanent
            // ring would claim a focus the tree has
            .rounded(px(6.))
            .p_1()
            .when(armed, |row| {
                row.bg(theme::panel())
                    .border_1()
                    .border_color(theme::accent())
            })
            .child(
                div()
                    .id("notes-tag-chip-all")
                    .debug_selector(|| "notes-tag-chip-all".into())
                    // a toggle, so a screen reader reads the selection as the
                    // one-of-these choice it is
                    .a11y_toggle("All tags", selected.is_none())
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_1p5()
                    .py_0p5()
                    .when(selected.is_none(), |chip| {
                        chip.bg(theme::accent_soft()).text_color(theme::text())
                    })
                    .when(selected.is_some(), |chip| {
                        chip.bg(theme::raised()).text_color(theme::text_muted())
                    })
                    // the armed cursor is a second signal, so the row is
                    // readable while the filter and the cursor disagree
                    .when(armed && cursor.is_none(), |chip| {
                        chip.border_1().border_color(theme::accent())
                    })
                    .when(selected.is_some(), |chip| {
                        chip.hover(|s| s.bg(theme::HOVER))
                    })
                    .text_size(px(theme::font_row_meta()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_tag_filter(None, cx);
                    }))
                    .child("All tags"),
            );
        for (tag, count) in &scan.counts {
            let picked = selected.as_deref() == Some(tag.as_str());
            let selector = format!("notes-tag-chip-{tag}");
            let click_tag = Some(tag.clone());
            row = row.child(
                div()
                    .id(SharedString::from(format!("notes-tag-chip-{tag}")))
                    .debug_selector(move || selector.clone())
                    .a11y_toggle(format!("#{tag} ({count})"), picked)
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_1p5()
                    .py_0p5()
                    .when(picked, |chip| {
                        chip.bg(theme::accent_soft()).text_color(theme::text())
                    })
                    .when(!picked, |chip| {
                        chip.bg(theme::raised()).text_color(theme::text_muted())
                    })
                    .when(armed && cursor.as_deref() == Some(tag.as_str()), |chip| {
                        chip.border_1().border_color(theme::accent())
                    })
                    .when(!picked, |chip| chip.hover(|s| s.bg(theme::HOVER)))
                    .text_size(px(theme::font_row_meta()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // picking the chip that is already on clears the filter
                        let next = if this.tag_filter == click_tag {
                            None
                        } else {
                            click_tag.clone()
                        };
                        this.set_tag_filter(next, cx);
                    }))
                    .child(format!("#{tag} {count}")),
            );
        }
        let mut column = div().flex().flex_col().gap_1().w_full().min_w_0();
        column = column.child(row);
        if scan.capped {
            column = column.child(
                div()
                    .id("notes-tag-chips-capped")
                    .debug_selector(|| "notes-tag-chips-capped".into())
                    .text_size(px(theme::font_micro()))
                    .text_color(theme::text_muted())
                    .child(CAPPED_TAGS_LINE),
            );
        }
        column.into_any_element()
    }

    /// The pinned scope: the same rows as the tree, flat, newest pin first.
    ///
    /// It is a list like the tree, so it owns the keyboard while it is drawn:
    /// its own focus handle and key map, and the wheel over it scrolls it. A
    /// pin whose note is gone has no row and is not a cursor stop.
    pub(super) fn render_pinned_list(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let rows = self.pinned_rows();
        let pinned_focus = self.pinned_focus.clone();
        // the pane's own keys: the tree's cursor keys over the flat row list.
        // A key it leaves alone bubbles to the tree pane underneath, whose
        // handler ignores everything in this scope.
        let pane = div()
            .id("notes-pinned-pane")
            .debug_selector(|| "notes-pinned-pane".into())
            .role(gpui::Role::Tree)
            .aria_label("Pinned notes")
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
            let message = match self.tag_filter.as_deref() {
                Some(tag) => format!("No pinned note carries #{tag}"),
                None => "No pinned notes yet".to_string(),
            };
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
                        .child(message),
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
            if let Some(item) = self.pinned_note_item(path) {
                list = list.child(self.render_tree_row(&item, 0, index, editor_text.as_ref(), cx));
            }
        }
        pane.child(list).into_any_element()
    }

    /// What the head prints: "7 notes · 2 pinned", or under a chip
    /// "3 of 240 notes · #ideas" — the filtered count first, so a narrowed
    /// list never reads as the whole store.
    pub(super) fn summary_text(&self) -> String {
        let counts = self.list_counts();
        match self.tag_filter.as_deref() {
            Some(tag) => format!(
                "{} of {} {} · #{tag}",
                counts.shown,
                counts.total,
                note_word(counts.total)
            ),
            None => format!(
                "{} {} · {} pinned",
                counts.shown,
                note_word(counts.shown),
                counts.pinned
            ),
        }
    }

    /// The list's live counts: the notes the list draws (the filtered view
    /// while a chip is on), the store's total behind it, and the pins in
    /// scope.
    pub(super) fn list_counts(&self) -> ListCounts {
        let (shown, pinned) = self.filtered_counts();
        ListCounts {
            shown,
            total: self.note_count,
            pinned,
        }
    }

    /// How many notes the drawn tree holds, and how many are pins inside it.
    /// Both counts are read off the same filtered view, so the head and the
    /// rows cannot disagree.
    ///
    /// The "notes shown" count is the cached membership set's length — the
    /// filtered tree's own note count, built when the view was installed —
    /// and the pin count is a lookup per pin, not a walk of the tree. The head
    /// draws this on every frame.
    pub(super) fn filtered_counts(&self) -> (usize, usize) {
        let pins = self.pinned_rows().len();
        if self.tag_filter.is_none() {
            return (self.note_count, pins);
        }
        (self.note_membership.len(), pins)
    }

    /// The pinned scope's rows: the pins that actually draw, in pin order.
    /// A pin whose note left the tree — or that the tag filter hides — has no
    /// row, so it must not be a cursor stop either: the index the cursor keeps
    /// is an index into this. The membership test is a set lookup against the
    /// paths cached with the tree, not a walk of it: the list head calls this
    /// on every frame, and under a chip it would otherwise be `O(pins ×
    /// notes)`.
    ///
    /// The pinned list is a flat list in pin order and is never re-sorted by
    /// the tree's own order: a pin is a deliberate choice, and "newest first"
    /// would shuffle a hand-made list under the user.
    pub(super) fn pinned_rows(&self) -> Vec<PathBuf> {
        self.prefs
            .pinned
            .iter()
            .map(|relative| self.store_root.join(relative))
            .filter(|path| self.note_membership.contains(path))
            .collect()
    }

    /// A pinned row's cached tree item. `render_pinned_list` used to search
    /// the filtered tree for each row on every frame; the note items are built
    /// with the membership set, so a frame is one map lookup per pin.
    pub(super) fn pinned_note_item(&self, path: &Path) -> Option<Arc<notes_core::NotesTreeItem>> {
        self.note_items.get(path).cloned()
    }

    /// Where a keyboard-opened pinned row menu attaches: the bottom-left of
    /// the cursor's row in the drawn list. Pointer-opened menus keep their
    /// event position, so this only serves Shift+F10 (the `ListKey::Menu`).
    fn pinned_row_menu_anchor(&self, index: usize) -> Option<gpui::Point<gpui::Pixels>> {
        row_menu_anchor(
            self.pinned_scroll.bounds(),
            self.pinned_scroll.offset(),
            index,
        )
    }

    /// The tree's form of [`Self::pinned_row_menu_anchor`]: the uniform list's
    /// viewport and scroll offset reconstruct the row's bottom-left.
    fn tree_row_menu_anchor(&self, index: usize) -> Option<gpui::Point<gpui::Pixels>> {
        let state = self.tree_scroll.0.borrow();
        row_menu_anchor(
            state.base_handle.bounds(),
            state.base_handle.offset(),
            index,
        )
    }

    /// Where the cursor sits in the pinned rows, if it is still one of them.
    pub(super) fn pinned_cursor_index(&self, rows: &[PathBuf]) -> Option<usize> {
        self.tree_cursor
            .as_ref()
            .and_then(|cursor| rows.iter().position(|row| row == cursor))
    }

    /// Moves the pinned list's cursor: the tree's cursor keys over a flat row
    /// list, with the row scrolled into view on every move.
    pub(super) fn move_pinned_cursor(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) {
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
    pub(super) fn pinned_page_rows(&self) -> usize {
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
    pub(super) fn handle_pinned_key(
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
                    let Some(path) = self.cursor_in_scope() else {
                        return;
                    };
                    let rows = self.pinned_rows();
                    let anchor = rows
                        .iter()
                        .position(|row| row == &path)
                        .and_then(|index| self.pinned_row_menu_anchor(index))
                        .unwrap_or_else(|| window.mouse_position());
                    self.open_row_menu(path, false, anchor, cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.control && key == "d" {
            if let Some(path) = self.cursor_in_scope()
                && !self.tree_item_for(&path).is_some_and(|item| item.is_asset)
            {
                self.duplicate_path(path, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        match key {
            "f2" => {
                if let Some(path) = self.cursor_in_scope()
                    && !self.tree_item_for(&path).is_some_and(|item| item.is_asset)
                {
                    self.start_prompt(PromptKind::Rename, path, window, cx);
                }
            }
            "delete" | "backspace" => {
                if let Some(path) = self.cursor_in_scope()
                    && !self.tree_item_for(&path).is_some_and(|item| item.is_asset)
                {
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
    pub(super) fn set_list_scope(
        &mut self,
        scope: ListScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    /// The tree flattened to what is on screen: one entry per visible row,
    /// with its depth. A note store can hold thousands of notes, and the old
    /// recursion built an element for every one of them on every frame; the
    /// flattened form feeds `uniform_list`, which lays out only the rows in
    /// the viewport.
    pub(super) fn visible_tree_rows(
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

    pub(super) fn visible_row_paths(&self) -> Vec<(PathBuf, bool)> {
        let mut rows = Vec::new();
        let tree = self.drawn_tree();
        self.visible_tree_rows(&tree, 0, &mut rows);
        rows.into_iter()
            .map(|(item, _)| (item.full_path.clone(), item.is_folder))
            .collect()
    }

    /// The row behind a cursor or an open note. It reads the drawn tree, so a
    /// row the filter hid has no item and cannot be activated — the editor and
    /// quick open reach notes through their own paths, which is why opening a
    /// hidden note still works.
    pub(super) fn tree_item_for(&self, path: &Path) -> Option<Arc<notes_core::NotesTreeItem>> {
        find_tree_item(&self.drawn_tree(), path)
    }

    /// The cursor row, if the list that is actually drawn contains it. Opening
    /// a note from quick open or search can leave the cursor pointing at a
    /// note a tag filter hides, or at a note the Pinned scope does not hold;
    /// a tree verb reads this, never the bare `tree_cursor`, so it cannot act
    /// on a row the user cannot see.
    pub(super) fn cursor_in_scope(&self) -> Option<PathBuf> {
        let path = self.tree_cursor.as_ref()?;
        let drawn = match self.list_scope {
            ListScope::All => find_tree_item(&self.drawn_tree(), path).is_some(),
            ListScope::Pinned => self.pinned_rows().iter().any(|row| row == path),
        };
        drawn.then(|| path.clone())
    }

    /// Drops a cursor whose row the current filter or pin list no longer
    /// draws. Called after a tag rebuild and a pin change; the frame callers
    /// read the cached membership, never the disk.
    pub(super) fn prune_tree_cursor(&mut self) {
        if self.cursor_in_scope().is_none() {
            self.tree_cursor = None;
        }
    }

    pub(super) fn move_tree_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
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

    pub(super) fn jump_tree_cursor(&mut self, last: bool, cx: &mut Context<Self>) {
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
    pub(super) fn tree_page_rows(&self) -> usize {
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

    pub(super) fn page_tree_cursor(&mut self, down: bool, cx: &mut Context<Self>) {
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

    pub(super) fn collapse_or_parent(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn expand_or_child(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn activate_tree_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.cursor_in_scope() else {
            return;
        };
        let is_folder = self.tree_item_for(&path).is_some_and(|item| item.is_folder);
        self.open_tree_entry(path, is_folder, window, cx);
    }

    pub(super) fn handle_tree_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The chip row is its own keyboard pane. A key it leaves unhandled
        // must not fall through into the tree's verbs — Delete on a chip used
        // to trash whatever note the dimmed tree cursor still named. Global
        // chords still bubble past this handler to the page root.
        if self.tag_focus.is_focused(window) {
            return;
        }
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
            if let Some(path) = self.cursor_in_scope()
                && !self.tree_item_for(&path).is_some_and(|item| item.is_asset)
            {
                self.duplicate_path(path, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.shift && key == "f10" {
            if let Some(path) = self.cursor_in_scope() {
                let is_folder = self.tree_item_for(&path).is_some_and(|item| item.is_folder);
                let rows = self.visible_row_paths();
                let anchor = rows
                    .iter()
                    .position(|(row, _)| row == &path)
                    .and_then(|index| self.tree_row_menu_anchor(index))
                    .unwrap_or_else(|| window.mouse_position());
                self.open_row_menu(path, is_folder, anchor, cx);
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
                if let Some(path) = self.cursor_in_scope()
                    && !self.tree_item_for(&path).is_some_and(|item| item.is_asset)
                {
                    self.start_prompt(PromptKind::Rename, path, window, cx);
                }
            }
            "delete" | "backspace" => {
                if let Some(path) = self.cursor_in_scope()
                    && !self.tree_item_for(&path).is_some_and(|item| item.is_asset)
                {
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
    pub(super) fn tree_row_inset(depth: usize) -> gpui::Pixels {
        px(theme::TREE_INSET + depth as f32 * theme::tree_indent())
    }

    /// The trailing slot a row's numeric fact and its verb share: the number
    /// is drawn at rest and the "..." menu on hover, both centred in the
    /// larger of the two so neither moves when the pointer enters the row.
    fn row_trailer(label: String, actions: gpui::AnyElement) -> gpui::AnyElement {
        div()
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(24.))
            .h(px(24.))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::font_mono_meta()))
                    .text_color(theme::text_muted())
                    .group_hover("notes-row", |s| s.opacity(0.))
                    .child(label),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(actions),
            )
            .into_any_element()
    }

    /// One row of the file tree: 44 px at the base text size, the selected one
    /// lifted with the accent down its left edge, and a `changes` dot on notes
    /// with unsaved text.
    pub(super) fn render_tree_row(
        &mut self,
        item: &notes_core::NotesTreeItem,
        depth: usize,
        index: usize,
        editor_text: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if item.is_folder {
            self.render_folder_band(item, depth, index, cx)
        } else if item.is_asset {
            self.render_asset_row(item, depth, index, cx)
        } else {
            self.render_note_row(item, depth, index, editor_text, cx)
        }
    }

    /// A folder's band: chevron, glyph, quiet name, then how many notes it
    /// holds — the tree's version of station's group band.
    pub(super) fn render_folder_band(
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
            .group("notes-row")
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
            // a folder both drags (into another folder) and drops (a note or a
            // folder onto it); the drag-over wash is the only cue that the drop
            // will land, so it excludes the destination that would be a no-op
            .on_drag(
                DraggedEntry {
                    path: item.full_path.clone(),
                    is_folder: true,
                },
                {
                    let name = item.name.clone();
                    move |_, _, _, cx| {
                        cx.new(|_| DragPreview {
                            name: name.clone(),
                            is_folder: true,
                        })
                    }
                },
            )
            .drag_over::<DraggedEntry>({
                let path = item.full_path.clone();
                move |style, dragged: &DraggedEntry, _, _| {
                    if Self::accepts_drop(dragged, &path) {
                        style.bg(theme::accent_soft())
                    } else {
                        style
                    }
                }
            })
            .on_drop::<DraggedEntry>({
                let path = item.full_path.clone();
                cx.listener(move |this, dragged: &DraggedEntry, window, cx| {
                    this.drop_entry_on_folder(dragged, &path, window, cx);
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
            .child(Self::row_trailer(
                self.folder_counts
                    .get(&item.full_path)
                    .copied()
                    .unwrap_or_default()
                    .to_string(),
                actions,
            ))
            .into_any_element()
    }

    /// An asset's row: a read-only image file, so no open-note marker, pin or
    /// drag. Clicking opens the preview card instead of the editor.
    pub(super) fn render_asset_row(
        &mut self,
        item: &notes_core::NotesTreeItem,
        depth: usize,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let cursor = self.tree_cursor.as_ref() == Some(&item.full_path);
        let age = age_label(item.modified);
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
            .group("notes-row")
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
            .hover(|s| s.bg(theme::panel()))
            .when(cursor && self.list_focused(), |d| d.bg(theme::raised()))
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
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.open_row_menu(path.clone(), false, event.position, cx);
                    cx.stop_propagation();
                })
            })
            .on_click({
                let item = item.clone();
                cx.listener(move |this, _, window, cx| {
                    this.tree_cursor = Some(item.full_path.clone());
                    this.open_asset_preview(item.full_path.clone(), window, cx);
                    cx.notify();
                })
            })
            .child(icon(
                "icons/icon-note.svg",
                px(theme::icon_tiny()),
                theme::text_faint(),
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
            .child(Self::row_trailer(age, actions))
            .into_any_element()
    }

    /// A note's row: the name at name size, the pin when it has one, and the
    /// trailing age / row verb — a full-width band.
    pub(super) fn render_note_row(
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
            .group("notes-row")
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
            // a note is dragged by its whole row: the payload is the path, and
            // the preview is a name chip the pointer carries
            .on_drag(
                DraggedEntry {
                    path: item.full_path.clone(),
                    is_folder: false,
                },
                {
                    let name = item.name.clone();
                    move |_, _, _, cx| {
                        cx.new(|_| DragPreview {
                            name: name.clone(),
                            is_folder: false,
                        })
                    }
                },
            )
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
            .when(pinned, |row| {
                row.child(
                    div()
                        .id(("note-pin", index as u64))
                        .debug_selector(move || pin_selector.clone())
                        .a11y_button("Unpin note")
                        .cursor_pointer()
                        .flex_shrink_0()
                        .size(px(24.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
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
            .child(Self::row_trailer(age, actions))
            .into_any_element()
    }

    /// The row's trailing verb: the row menu, tucked under the numeric fact
    /// until the row is hovered.
    pub(super) fn row_actions(
        &self,
        item: &notes_core::NotesTreeItem,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let action_selector = format!("note-actions-{}", item.name);
        let action_label = if item.is_asset {
            "Asset actions"
        } else {
            "Note actions"
        };
        div()
            .id(("note-actions", index as u64))
            .debug_selector(move || action_selector.clone())
            .a11y_button(action_label)
            .cursor_pointer()
            .flex_shrink_0()
            .size(px(24.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .opacity(0.)
            .group_hover("notes-row", |style| style.opacity(1.))
            .hover(|style| style.bg(theme::raised()).opacity(1.))
            // Mouse opens on the press, as the row menu always has; the click
            // handler is what an accessibility activation invokes.
            .on_mouse_down(MouseButton::Left, {
                let path = item.full_path.clone();
                let is_folder = item.is_folder;
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    this.open_row_menu(path.clone(), is_folder, event.position, cx);
                    cx.stop_propagation();
                })
            })
            .on_click({
                let path = item.full_path.clone();
                let is_folder = item.is_folder;
                cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    this.open_row_menu(path.clone(), is_folder, event.position(), cx);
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
    pub(super) fn render_tree_list(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let mut rows = Vec::new();
        let tree = self.drawn_tree();
        self.visible_tree_rows(&tree, 0, &mut rows);
        // an empty store is a state of its own, and so is a filter that
        // matches nothing: a blank pane would read as a walk still running
        if rows.is_empty() {
            let message = match self.tag_filter.as_deref() {
                Some(tag) => format!("No note carries #{tag}"),
                None => "No notes here yet".to_string(),
            };
            let selector = match self.tag_filter.as_deref() {
                Some(tag) => format!("notes-filter-empty-{tag}"),
                None => "notes-filter-empty".to_string(),
            };
            return div()
                .id("notes-filter-empty")
                .debug_selector(move || selector)
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .text_size(px(theme::font_meta()))
                .text_color(theme::text_muted())
                .child(message)
                .into_any_element();
        }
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
}

/// The bottom-left point of a uniform row in a list, reconstructed from the
/// drawn viewport and scroll offset. `None` before the list has a size or when
/// the row is outside the viewport, so a keyboard opener can fall back to the
/// pointer while the list is still laying out.
fn row_menu_anchor(
    viewport: gpui::Bounds<gpui::Pixels>,
    offset: gpui::Point<gpui::Pixels>,
    index: usize,
) -> Option<gpui::Point<gpui::Pixels>> {
    let row_height = px(theme::scaled(TREE_ROW_HEIGHT));
    if viewport.size.width <= px(0.) || viewport.size.height <= px(0.) || row_height <= px(0.) {
        return None;
    }
    let row_top = viewport.origin.y + offset.y + row_height * index as f32;
    let row_bottom = row_top + row_height;
    let viewport_bottom = viewport.origin.y + viewport.size.height;
    if row_bottom <= viewport.origin.y || row_top >= viewport_bottom {
        return None;
    }
    Some(gpui::point(
        viewport.origin.x + px(theme::TREE_INSET),
        row_bottom.min(viewport_bottom),
    ))
}

/// The pin a press at `cap` would have dropped, when the list is full.
///
/// The newest pin goes to the front, so the note at the end is the one a
/// `truncate` would have taken. `None` means the press may go ahead: the list
/// has room, and the caller inserts.
fn pin_cap_overflow(pinned: &[String], cap: usize) -> Option<&str> {
    if cap == 0 || pinned.len() < cap {
        return None;
    }
    pinned.get(cap - 1).map(String::as_str)
}

/// How a pin is named in a notice: where the note lives, without the store
/// root's absolute path and without the note's `.md` suffix.
fn pin_label(relative: &str) -> String {
    relative.strip_suffix(".md").unwrap_or(relative).to_owned()
}

#[cfg(test)]
mod tests {
    use super::{pin_cap_overflow, pin_label};

    fn pins(count: usize) -> Vec<String> {
        (1..=count).map(|n| format!("note-{n:03}.md")).collect()
    }

    #[test]
    fn the_pin_cap_refuses_only_when_the_list_is_full() {
        // room left: the press may go ahead
        assert_eq!(pin_cap_overflow(&pins(199), 200), None);
        // exactly full: the note at the end is the one that would have gone
        assert_eq!(pin_cap_overflow(&pins(200), 200), Some("note-200.md"));
        // over full (a hand-edited file): still the last one
        assert_eq!(pin_cap_overflow(&pins(205), 200), Some("note-200.md"));
        // an empty list never overflows, and a zero cap is a refusal for any
        // length rather than a panic on `cap - 1`
        assert_eq!(pin_cap_overflow(&[], 200), None);
        assert_eq!(pin_cap_overflow(&[], 0), None);
        assert_eq!(pin_cap_overflow(&pins(3), 0), None);
    }

    #[test]
    fn a_pin_is_named_without_its_suffix_or_store_root() {
        assert_eq!(pin_label("projects/alpha/note.md"), "projects/alpha/note");
        assert_eq!(
            pin_label("note"),
            "note",
            "a name without the suffix is kept"
        );
    }
}
