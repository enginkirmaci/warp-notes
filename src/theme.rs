//! The warp-notes theme: the family palette, type and scale from
//! warpui-kit-core, re-exported under the app's `theme::` paths, plus the kit
//! mapping.

// every shared font step and color const stays reachable as `theme::X`
pub use warpui_kit_core::fonts::*;
// the fixed semantic colors stay constants (they never follow the palette),
// and the accent preset system rides along
pub use warpui_kit_core::palette::{
    AccentColors, BEHIND, CHANGES, DANGER, HOVER, SCRIM, current_ramp, tint,
};
// the module itself names `palette::…` when it maps the kit theme
use warpui_kit_core::palette;
pub use warpui_kit_core::shell::scaled;

// ---- shell metrics ----------------------------------------------------------

/// The title bar's height, from the shared shell.
pub const TITLEBAR_H: f32 = warpui_kit_core::shell::TITLE_BAR_HEIGHT;

/// The cap on the store-relative path in the note head. The detail pane's
/// minimum width must not follow the path: a deeper store (repo notes under
/// `projects/`) made the pane wider than the window and pushed the head's
/// controls past its edge.
pub const NOTE_PATH_MAX_W: f32 = 260.;

/// The tree's row-action menu.
pub const MENU_WIDTH: f32 = 224.;

/// The mark that opens an empty editor pane — the "No note open" state. At 28
/// it reads as the pane's illustration rather than as a label glyph, which is
/// why it is bigger than any icon step. It is a named layout constant, not
/// `icon_large() + 8.`: arithmetic on a ladder step drifts with the text
/// factor, and a constant keeps the one deliberate size out of the steps.
pub const EMPTY_MARK_ICON: f32 = 28.;

/// The rename/move/new-folder prompt card.
pub const PROMPT_WIDTH: f32 = 420.;

/// The Trash dialog card.
pub const TRASH_WIDTH: f32 = 620.;

/// The Ctrl+P quick-open card.
pub const PALETTE_WIDTH: f32 = 580.;

/// The `[[` note-completion popup inside the editor.
pub const LINK_COMPLETION_WIDTH: f32 = 420.;

/// The right-hand Outline/Backlinks panel.
pub const CONTEXT_WIDTH: f32 = 260.;

// ---- the notes tree --------------------------------------------------------

/// A tree row's inset before its first glyph.
pub const TREE_INSET: f32 = 10.;

/// The gap between a tree row's glyphs.
pub const TREE_ICON_GAP: f32 = 6.;

/// One tree level's indent: the leading icon slot plus its gap, so a child
/// row's first glyph starts exactly under its parent folder's icon. The icon
/// follows the live text size, so the step does too — a fixed 14 px step slid
/// the child rows left as the text grew.
pub fn tree_indent() -> f32 {
    warpui_kit_core::fonts::icon_tiny() + TREE_ICON_GAP
}

// ---- gpui-kit theme mapping ------------------------------------------------

/// Map the family palette onto gpui-kit's shadcn-style theme tokens. Call
/// after [`gpui_kit::init`], before opening windows.
pub fn apply_kit_theme(cx: &mut gpui::App) {
    // the accent rides the live ramp, read at every retheme so a palette
    // switch moves the kit's primary controls with the rest of the app
    let accent = palette::current_ramp().accent_colors();
    warpui_kit_core::apply_kit_theme(accent, &active_tokens(), palette::current_ramp().base, cx);
}

// ---- the live palette ------------------------------------------------------
// Every surface comes through here, so switching the palette in one settings
// page moves all of them. These were constants; they are functions now for
// exactly that reason, and the names stay the apps' own vocabulary — the
// readers themselves are the kit's, re-exported.

pub use warpui_kit_core::palette::{
    accent, accent_ink, accent_soft, border_light, hairline, line_strong, on_accent, panel, popup,
    raised, surface, text, text_dim, text_muted, well,
};

// the app's older spellings, one-liners over the readers above
pub fn background() -> gpui::Rgba {
    surface()
}
pub fn overlay() -> gpui::Rgba {
    popup()
}
pub fn text_faint() -> gpui::Rgba {
    text_muted()
}
