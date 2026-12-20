//! The window chrome: the window title and its title bar, the title bar's
//! search field and its results, the rail, the tab strip, the body and its
//! splitter, the toasts, and the running-jobs panel. One file per surface
//! under this directory.

mod bar;
mod body;
mod rail;
mod search;
mod tabs;
mod toasts;
mod types;
mod util;

// The items the page shares, named at the titlebar's root: the surfaces here
// reach each other through `super::…` and the rest of the page still says
// `titlebar::{…}`. A child module cannot re-export an item past its own
// parent (the item must already be visible there), so the items themselves
// are declared `pub(in crate::ui::notes)` and these re-exports, one level
// down, are the page's. Only what a sibling surface or the page names is
// re-exported here: an unused re-export is a warning.
pub(super) use self::bar::SHOW_TOOLTIPS;
pub(super) use self::search::{CAPPED_TAGS_LINE, SEARCH_POPUP_ROWS, SEARCH_RESULTS_ROWS, SEARCH_W};
// Nothing but the page's tests names `match_ranges` from outside the search
// surface, so its re-export cannot stand in a plain build.
#[cfg(test)]
pub(super) use self::search::match_ranges;
pub(super) use self::types::{Notice, NoticeAction, OpenTab};
pub(super) use self::util::collect_note_names;
