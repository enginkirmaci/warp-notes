//! The toasts and the running-jobs panel: what floats over the panes
//! without owning one.

use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use gpui::prelude::*;
use gpui::{Context, FontWeight, MouseButton, SharedString, div, px};
use warpui_kit_core::{motion, shell};

use super::super::{NotesPage, NoticeKind};
use super::NoticeAction;

impl NotesPage {
    /// The toast stack, bottom right: errors carry a close button and a
    /// danger border; everything leaves on its own. Painted last so it rides
    /// above the tree and the editor.
    pub(in crate::ui::notes) fn render_toasts(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if let Some(notice) = &self.notice
            && notice.expires <= std::time::Instant::now()
        {
            self.notice = None;
        }
        let notice = self.notice.clone()?;
        let error = notice.kind == NoticeKind::Error;
        let mut toast = div()
            .id("notes-toast")
            .debug_selector(|| "notes-toast".into())
            .role(gpui::Role::Alert)
            .aria_label(notice.text.clone())
            .occlude()
            .max_w(px(420.))
            .flex()
            .flex_row()
            .items_start()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(if error {
                theme::tint(theme::DANGER)
            } else {
                gpui::Hsla::from(theme::hairline())
            })
            .bg(theme::overlay())
            .shadow_lg()
            .p_2p5()
            .child(icon(
                if error {
                    "icons/icon-alert.svg"
                } else {
                    "icons/icon-info.svg"
                },
                px(theme::icon_small()),
                if error {
                    theme::DANGER
                } else {
                    theme::text_dim()
                },
            ))
            .child(
                div()
                    .min_w_0()
                    .text_size(px(theme::font_body()))
                    .text_color(if error {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(notice.text.clone()),
            );
        if let Some(action) = notice.action.clone() {
            toast = toast.child(
                div()
                    .id("notes-toast-action")
                    .debug_selector(|| "notes-toast-action".into())
                    .a11y_button("Undo")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .px_2()
                    .py_0p5()
                    .text_size(px(theme::font_control()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent_ink())
                    .hover(|style| style.bg(theme::raised()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.notice = None;
                        match action.clone() {
                            NoticeAction::UndoTrash { entry, reopen } => {
                                this.undo_trash(entry, reopen, window, cx);
                            }
                            NoticeAction::UndoEmptyTrash { batch } => {
                                this.undo_empty_trash(batch, window, cx);
                            }
                        }
                    }))
                    .child("Undo"),
            );
        }
        if error {
            toast = toast.child(
                div()
                    .id("notes-toast-close")
                    .debug_selector(|| "notes-toast-close".into())
                    .a11y_button("Dismiss notification")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .p_0p5()
                    .hover(|s| s.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
                    .child(icon(
                        "icons/icon-close.svg",
                        px(theme::active_tokens().icon_nano),
                        theme::text_faint(),
                    )),
            );
        }
        Some(
            div()
                .absolute()
                .bottom_3()
                .right_3()
                .flex()
                .flex_col()
                .items_end()
                // The animation sets `position: relative` for its rise; it must
                // live INSIDE the absolute layer or the toast joins the root
                // flex column and pushes the whole page up.
                .child(motion::enter(("toast-enter", notice.seq), toast))
                .into_any_element(),
        )
    }
}

impl NotesPage {
    /// The running panel, hanging under the title bar's activity chip: every
    /// live job — the store search, the backlinks scan, the About probe —
    /// with what it walks. Closed by a press outside, Escape, or the last job
    /// finishing.
    pub(in crate::ui::notes) fn render_running_panel(&mut self) -> Option<gpui::AnyElement> {
        if !self.running_open {
            return None;
        }
        let jobs = self.running_jobs();
        if jobs.is_empty() {
            // the last job finished while the panel was open: close instead of
            // flashing an empty card
            self.running_open = false;
            return None;
        }
        let count = jobs.len();
        let mut panel = div()
            .id("running-panel")
            .debug_selector(|| "running-panel".into())
            .absolute()
            .top(px(theme::scaled(shell::TITLE_BAR_HEIGHT)))
            .right(px(12.))
            .w(px(380.))
            .occlude()
            .rounded_lg()
            .border_1()
            .border_color(theme::hairline())
            .bg(theme::popup())
            .shadow_lg()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(320.))
            .overflow_y_scroll()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(theme::font_body()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child("Running"),
                    )
                    .child(
                        div()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(if count == 1 {
                                "1 job".to_string()
                            } else {
                                format!("{count} jobs")
                            }),
                    ),
            )
            .child(
                div()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child("In the order they run."),
            );
        for (ix, job) in jobs.into_iter().enumerate() {
            let key = job.key.clone();
            panel = panel.child(
                div()
                    .id(("running-row", ix))
                    .debug_selector(move || format!("running-row-{key}"))
                    .role(gpui::Role::Status)
                    .aria_label(job.title.clone())
                    .flex()
                    .items_start()
                    .gap_2()
                    .rounded(px(4.))
                    .px_1()
                    .py_1()
                    .child(motion::spinner(
                        SharedString::from(format!("running-row-spin-{ix}")),
                        "icons/icon-spinner.svg",
                        px(theme::icon_tiny()),
                        theme::text_muted(),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(theme::font_meta()))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text())
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(job.title),
                            )
                            .when_some(job.detail, |col, detail| {
                                col.child(
                                    div()
                                        .text_size(px(theme::font_meta()))
                                        .text_color(theme::text_faint())
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(detail),
                                )
                            }),
                    ),
            );
        }
        Some(panel.into_any_element())
    }
}
