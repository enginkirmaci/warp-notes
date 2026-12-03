//! The value types the rest of the page holds: the toast and its action,
//! and one open tab.

use crate::notes_store as notes_core;
use std::path::PathBuf;

use super::super::NoticeKind;

#[derive(Clone)]
pub(in crate::ui::notes) struct Notice {
    pub(in crate::ui::notes) kind: NoticeKind,
    pub(in crate::ui::notes) text: String,
    pub(in crate::ui::notes) expires: std::time::Instant,
    pub(in crate::ui::notes) action: Option<NoticeAction>,
    /// A counter that moves with every new toast: the entrance animation keys
    /// on it, so a second toast plays its own entrance instead of inheriting
    /// the first one's finished animation (which reads as "no animation").
    pub(in crate::ui::notes) seq: u64,
}

#[derive(Clone)]
pub(in crate::ui::notes) enum NoticeAction {
    UndoTrash {
        entry: crate::trash::TrashEntry,
        reopen: Option<PathBuf>,
    },
    /// The whole Trash was emptied: the toast puts the parked batch back.
    UndoEmptyTrash { batch: crate::trash::EmptiedBatch },
}

#[derive(Clone, Debug)]
pub(in crate::ui::notes) struct OpenTab {
    pub(in crate::ui::notes) path: PathBuf,
    pub(in crate::ui::notes) saved_text: String,
    pub(in crate::ui::notes) saved_meta: Option<notes_core::FileMeta>,
    pub(in crate::ui::notes) conflict: bool,
    /// VS Code's preview tab: a single click in the list lands here and the
    /// next single click takes the slot over. Opening the tab deliberately
    /// (double click, menu, link, launch) keeps it.
    pub(in crate::ui::notes) preview: bool,
    /// The caret this tab was left with, as a byte offset into the note. A
    /// tab switch reloads the document through `set_value`, which parks the
    /// selection at the note start, so the caret is captured on the way out
    /// and put back afterwards. Only the caret travels: `set_value` also
    /// clears the undo stack and returns the viewport to the top, and the kit
    /// exposes no scroll setter, so a tab comes back at its caret rather than
    /// at its pixel scroll or its history (the roadmap's D5 decision).
    pub(in crate::ui::notes) caret: usize,
}
