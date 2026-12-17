//! The Trash card: restore one entry, or empty the whole batch.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{Context, FontWeight, MouseButton, SharedString, Window, div, px};
use std::path::{Path, PathBuf};
use warpui_kit_core::shell;

use super::dialogs::note_word;
use super::titlebar::NoticeAction;
use super::util::store_relative;
use super::{NotesPage, NoticeKind};

/// Empty Trash's armed label: "Empty 1 item?", "Empty 3 items?". The count is
/// in the question, so the second press says what it will take.
pub(super) fn empty_trash_label(count: usize) -> String {
    format!("Empty {count} item{}?", if count == 1 { "" } else { "s" })
}

pub(super) fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|age| age.as_millis())
        .unwrap_or(0)
}

/// The path an Undo should open after `restore_entry` returned `restored`.
///
/// A file restores to itself; a folder may have gained a ` (restored)` suffix
/// to keep a collision's both sides. The old path is never reopened: a live
/// note may have taken it while the entry sat in the Trash, and the user asked
/// for the restored one. A child of the trashed folder maps to the same
/// relative child under the restored folder.
fn restored_reopen_target(
    old_entry: &Path,
    restored: &Path,
    reopen: Option<&Path>,
) -> Option<PathBuf> {
    let reopen = reopen?;
    let target = match reopen.strip_prefix(old_entry) {
        Ok(relative) if !relative.as_os_str().is_empty() => restored.join(relative),
        _ => restored.to_path_buf(),
    };
    target.is_file().then_some(target)
}

impl NotesPage {
    /// Moves a note or folder to Trash. The open buffer (or a buffer inside a
    /// trashed folder) is written or parked as a recovery copy first; every
    /// other parked buffer under the path is parked before the move too. A
    /// failure to park aborts before the Trash touches the store, and a failed
    /// Trash leaves the editor and its parked buffers exactly where they were.
    pub(super) fn trash_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = self.notes_root();
        self.tab_menu = None;
        let open_before = self.open_note.clone();
        let affected = open_before
            .as_ref()
            .is_some_and(|open| open == &path || open.starts_with(&path));
        if affected && let Some(open) = open_before.clone() {
            let text = self.editor.read(cx).value().to_string();
            if self.conflict || self.conflicts.contains(&open) || self.dirty.contains_key(&open) {
                // The buffer is already parked (a conflict, or a failed save).
                // The latest editor text is the one the recovery copy must
                // carry, so replace the entry; `park_scope` copies it with the
                // rest of the scope before the Trash moves the note.
                self.dirty.insert(open, text);
            } else if text != self.saved_text {
                match Self::write_checked(&open, &text, self.saved_meta) {
                    Ok(true) => {
                        self.saved_text = text;
                        self.saved_meta = notes_core::note_meta(&open);
                        self.dirty.remove(&open);
                    }
                    Ok(false) => {
                        if let Err(err) = Self::park_recovery(&open, &text) {
                            self.notice(cx, NoticeKind::Error, &format!("Trash cancelled: {err}"));
                            cx.notify();
                            return;
                        }
                    }
                    Err(err) => {
                        tracing::warn!("could not save {} before Trash: {err}", open.display());
                        if let Err(park_err) = Self::park_recovery(&open, &text) {
                            self.notice(
                                cx,
                                NoticeKind::Error,
                                &format!("Trash cancelled: {park_err}"),
                            );
                            cx.notify();
                            return;
                        }
                    }
                }
            }
        }
        // Every buffer that would lose its only disk copy when the entry moves
        // is parked first. A failure aborts the Trash: moving the note without
        // its text is the data loss this ordering exists to prevent.
        let parked = match self.park_scope(&path) {
            Ok(parked) => parked,
            Err(err) => {
                self.notice(cx, NoticeKind::Error, &format!("Trash cancelled: {err}"));
                cx.notify();
                return;
            }
        };
        match crate::trash::trash_entry(&self.store_root, &path) {
            Ok(entry) => {
                // The recovery copies landed and the entry is in the Trash:
                // the buffers that were parked no longer have a note to wait
                // for. On a failed move they stay in `dirty` (and in memory).
                self.drop_parked(&parked);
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
                self.rebuild_pinned_set();
                self.remember_expanded();
                self.refresh_tree(&scope, cx);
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

    pub(super) fn undo_trash(
        &mut self,
        entry: crate::trash::TrashEntry,
        reopen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::trash::restore_entry(&self.store_root, &entry) {
            Ok(path) => {
                self.reveal_restored(&path, window, cx);
                // The old path may now be a different live note (the collision
                // that gave the restored copy its suffix), or the restored
                // folder may carry ` (restored)`, so the child to reopen is
                // mapped under the restored root, never the old path.
                let old_entry = self.store_root.join(&entry.path);
                if let Some(target) = restored_reopen_target(&old_entry, &path, reopen.as_deref()) {
                    if target != path {
                        self.expand_to(&target);
                        self.remember_expanded();
                    }
                    self.open_note(target, window, cx);
                }
                self.notice(cx, NoticeKind::Info, "restored from Trash");
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("restore failed: {err}")),
        }
        cx.notify();
    }

    pub(super) fn restore_trash_entry(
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
    pub(super) fn reveal_restored(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let outside_scope = !path.starts_with(self.notes_root());
        if outside_scope {
            self.notes_scope = None;
            self.prefs.notes_scope = None;
            self.prefs.save();
            self.tree_loaded_for = None;
            self.reset_search_scope_after_pin_drop(cx);
        }
        let scope = self.notes_root();
        self.refresh_tree(&scope, cx);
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
    pub(super) fn close_trash_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn press_empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let scope = self.notes_root();
        self.refresh_tree(&scope, cx);
        cx.notify();
    }

    /// The toast's Undo for an Empty Trash press: the batch's entry folders go
    /// back among the live entries, then each one is restored through the same
    /// `restore_entry` the per-row Restore uses. The count is what landed, so a
    /// partial put-back is reported instead of a flat "restored".
    pub(super) fn undo_empty_trash(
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
        } else {
            let scope = self.notes_root();
            self.refresh_tree(&scope, cx);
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

    pub(super) fn render_trash_dialog(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
}
