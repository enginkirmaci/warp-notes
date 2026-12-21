//! Everything right of the rail: the list, the splitter and the detail
//! pane (or Settings / About).

use crate::theme;
use gpui::prelude::*;
use gpui::{Context, MouseButton, SharedString, Window, canvas, div, px};
use warpui_kit_core::{motion, shell};

use super::super::{NotesPage, SPLITTER_WIDTH, Section};

impl NotesPage {
    /// Everything right of the rail: the list and the editor (or Settings).
    pub(in crate::ui::notes) fn render_body(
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
                // the head and body span the pane; the live editor keeps its
                // own text inset inside the body
                let head = self
                    .open_note
                    .is_some()
                    .then(|| self.render_editor_head(dirty, cx));
                let ai_band = self.render_ai_rewrite_band(cx);
                let body = div()
                    .id("notes-editor-body")
                    .debug_selector(|| "notes-editor-body".into())
                    .flex_1()
                    .min_h_0()
                    .w_full()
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
                            .when_some(ai_band, |column, band| column.child(band))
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
    pub(in crate::ui::notes) fn render_splitter(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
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
}
