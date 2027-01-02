//! Small helpers shared by the chrome surfaces.

use crate::notes_store as notes_core;
use std::sync::Arc;

/// Every note's file name in the tree.
pub(in crate::ui::notes) fn collect_note_names(
    items: &[Arc<notes_core::NotesTreeItem>],
    names: &mut Vec<String>,
) {
    for item in items {
        if item.is_folder {
            collect_note_names(&item.children, names);
        } else if !item.is_asset {
            names.push(item.name.clone());
        }
    }
}
