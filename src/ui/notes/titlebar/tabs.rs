//! The strip under the title bar: the list's own tab and one per open
//! note.

use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use gpui::prelude::*;
use gpui::{Context, MouseButton, SharedString, div, px};
use warpui_kit_core::shell;

use super::super::NotesPage;

/// One tab's strip state, read out before the borrow of `self` ends.
pub(in crate::ui::notes) struct TabChip {
    pub(in crate::ui::notes) title: String,
    pub(in crate::ui::notes) active: bool,
    pub(in crate::ui::notes) dirty: bool,
    pub(in crate::ui::notes) preview: bool,
}

impl NotesPage {
    /// The strip under the titlebar: the list's own tab, then one per open
    /// note. The family's shape — `shell::tab_strip()` on the window chrome,
    /// the selected tab joining the surface under it.
    pub(in crate::ui::notes) fn render_tab_strip(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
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
                    // scope it is showing (and reveals it if it was hidden)
                    this.focus_list(window, cx);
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
                        .size(px(22.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|close| close.bg(theme::raised()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_tab(index, window, cx);
                        }))
                        .child(icon(
                            "icons/icon-close.svg",
                            px(theme::active_tokens().icon_tiny),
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
                .size(px(theme::scaled(26.)))
                .ml_1()
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|button| button.bg(theme::raised()))
                .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx)))
                .child(icon(
                    "icons/icon-plus.svg",
                    px(theme::icon_small()),
                    theme::text_muted(),
                )),
        );
        strip.into_any_element()
    }
}
