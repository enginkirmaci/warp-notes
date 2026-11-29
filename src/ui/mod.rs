//! ui module: the Notes window and the shared titlebar controls.

pub mod about;
pub mod notes;
pub mod settings;

pub use warpui_kit_core::tooltip::tooltip_text;
pub use warpui_kit_core::{A11y, icon};

use gpui::prelude::*;
use gpui::{App, Window, px};

/// One titlebar button carrying a Notes asset: the icon is the app's own, the
/// shape (size, hover wash, occlude, accessible name, id selector) is the
/// kit's [`warpui_kit_core::shell::window_button`].
pub fn window_button(
    id: &'static str,
    icon_path: &'static str,
    label: &'static str,
    show_tooltip: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    warpui_kit_core::shell::window_button(
        id,
        label,
        show_tooltip,
        icon(
            icon_path,
            px(crate::theme::icon_medium()),
            crate::theme::text_muted(),
        )
        .into_any_element(),
        on_click,
    )
}
