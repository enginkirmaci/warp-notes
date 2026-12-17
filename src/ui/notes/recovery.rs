//! The Recovered buffers card, and the checked write that parks a buffer on
//! a conflict instead of losing it.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{Context, FontWeight, MouseButton, SharedString, Window, div, px};
use std::path::{Path, PathBuf};
use warpui_kit_core::shell;

use super::{NotesPage, NoticeKind};

impl NotesPage {
    /// Writes `text` to `path` only while the file still matches `expected`;
    /// `Ok(false)` means skipped because it changed on disk. No baseline
    /// (metadata unreadable) keeps the old write-through behavior.
    pub(super) fn write_checked(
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
    pub(super) fn park_conflict(&mut self, path: PathBuf, text: String) {
        self.dirty.insert(path.clone(), text);
        self.conflicts.insert(path.clone());
        if self.open_note.as_ref() == Some(&path) {
            self.conflict = true;
        }
        self.sync_active_tab();
    }

    /// Parks every buffer under `path` (the entry itself included) and hands
    /// back the paths that now have a recovery copy. Used when the entry is
    /// about to leave the store — the Trash moves it, and whatever is in
    /// `dirty` is then the only copy of that text.
    ///
    /// The caller removes the buffers from `dirty` only after the Trash
    /// succeeded (`drop_parked`), and must not move the entry when this
    /// returns an error: a buffer whose only copy could not be written must
    /// stay in memory, never be dropped from `dirty` because the write was
    /// attempted. The open note is handled by the caller (it is written, or
    /// parked as a conflict, before the Trash); a buffer that is still in
    /// `dirty` is a parked one, and parking it is the only honest answer: the
    /// note it belonged to is leaving the store, so a write would recreate a
    /// file the user just deleted.
    pub(super) fn park_scope(&mut self, path: &Path) -> Result<Vec<PathBuf>, String> {
        let scoped: Vec<(PathBuf, String)> = self
            .dirty
            .iter()
            .filter(|(entry, _)| *entry == path || entry.starts_with(path))
            .map(|(entry, text)| (entry.clone(), text.clone()))
            .collect();
        let mut parked = Vec::with_capacity(scoped.len());
        for (entry, text) in &scoped {
            Self::park_recovery(entry, text)?;
            parked.push(entry.clone());
        }
        Ok(parked)
    }

    /// Drops the buffers a successful [`Self::park_scope`] copied. Called only
    /// after the Trash move succeeded, so a failed move leaves the editor and
    /// its parked buffers exactly where they were.
    pub(super) fn drop_parked(&mut self, parked: &[PathBuf]) {
        for entry in parked {
            self.dirty.remove(entry);
            self.conflicts.remove(entry);
            if self.open_note.as_ref() == Some(entry) {
                self.conflict = false;
            }
        }
    }

    /// Adopts a successful write as the new baseline.
    pub(super) fn adopt_saved(&mut self, path: &Path, text: String) {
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
    pub(super) fn recovery_path(path: &Path) -> PathBuf {
        let dir = crate::paths::AppPaths::config_dir().join("recovery");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "note.md".into());
        let name = bounded_recovery_name(&name);
        let rand = notes_core::paste_rand16();
        dir.join(format!("{stamp}-{rand:04x}-{name}"))
    }

    pub(super) fn park_recovery(path: &Path, text: &str) -> Result<PathBuf, String> {
        let target = Self::recovery_path(path);
        match notes_core::write_note(&target, text) {
            Ok(()) => {
                tracing::warn!(
                    "kept the conflicted buffer for {} at {}",
                    path.display(),
                    target.display()
                );
                Ok(target)
            }
            Err(err) => {
                let message = format!(
                    "could not keep a recovery copy of {}: {err}",
                    path.display()
                );
                tracing::warn!("{message}");
                Err(message)
            }
        }
    }

    /// The conflict bar's Reload: drop the local buffer and re-read the note.
    pub(super) fn reload_conflicted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.open_note.clone() else {
            return;
        };
        // the reload is one pair, stat first: the baseline it adopts must
        // describe the text it installs, or the next autosave would see a
        // match on a file that moved after this read
        match notes_core::read_with_meta(&path) {
            Ok((text, meta)) => {
                self.saved_text = text.clone();
                self.saved_meta = Some(meta);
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
    pub(super) fn overwrite_conflicted(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn close_recovery_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    pub(super) fn preview_recovery(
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
    pub(super) fn ask_delete_recovery(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.recovery_confirm = Some(path);
        cx.notify();
    }

    /// Deletes one parked buffer after the row's confirm. This is the app's
    /// own copy, never a note in the store, so it goes for good — the text it
    /// held was the conflict copy of a note the store still has (or the user
    /// already copied it out of the preview).
    pub(super) fn delete_recovery(
        &mut self,
        entry: crate::recovery::RecoveryEntry,
        cx: &mut Context<Self>,
    ) {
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
    pub(super) fn render_recovery_card(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
}

/// The note-name part of a recovery file name, bounded so `<stamp>-<rand>-`
/// plus the name stays within the 255-byte file-name limit. A note whose own
/// name is near the limit would otherwise make the recovery write fail with
/// ENAMETOOLONG, losing the buffer it was meant to save.
fn bounded_recovery_name(name: &str) -> String {
    // `<stamp>` is 15 bytes, plus `-`, 4 hex digits and `-`: 21 bytes.
    const PREFIX_BYTES: usize = 21;
    const NAME_MAX: usize = 255;
    let room = NAME_MAX - PREFIX_BYTES;
    if name.len() <= room {
        return name.to_string();
    }
    let mut end = room;
    while end > 0 && !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_note_name_still_fits_a_recovery_file_name() {
        let long = format!("{}.md", "a".repeat(240));
        let bounded = bounded_recovery_name(&long);
        assert_eq!(bounded.len(), 234);
        assert!(long.starts_with(&bounded));
        assert!(!bounded.is_empty());
    }

    #[test]
    fn a_multibyte_name_is_cut_on_a_character_boundary() {
        let long = "é".repeat(200);
        let bounded = bounded_recovery_name(&long);
        assert!(bounded.len() <= 234);
        assert!(long.starts_with(&bounded));
        assert!(bounded.chars().all(|c| c == 'é'));
    }
}
