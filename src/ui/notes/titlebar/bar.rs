//! The window title and the painted title bar: the mark, the family link,
//! the scope chip, the search field's slot, the activity chip and the
//! window controls.

use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use gpui::Focusable;
use gpui::prelude::*;
use gpui::{Context, FontWeight, MouseButton, Window, WindowControlArea, canvas, div, px};
use warpui_kit_core::{about, motion, shell};

use super::super::{NotesPage, Section};
use super::{SEARCH_POPUP_ROWS, SEARCH_RESULTS_ROWS, SEARCH_W};

/// One live job in the title bar's running panel, worded for display. The
/// chip shows the only job's title when one runs; the panel lists every job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunningJob {
    /// Stable id for the row (also the probe selector): "search", "backlinks"
    /// or "about".
    pub key: String,
    /// The one-line phrase, e.g. "Searching" or "Scanning notes".
    pub title: String,
    /// The finer line under the title: what the job walks.
    pub detail: Option<String>,
}

pub(in crate::ui::notes) const SHOW_TOOLTIPS: bool = true;

impl NotesPage {
    pub(in crate::ui::notes) fn set_note_window_title(&self, window: &mut Window) {
        window.set_window_title(&self.note_window_title());
    }

    /// The OS title, in the family's order: what runs, else the open note's
    /// name, else the app alone. Activity leads so a truncated taskbar label
    /// still carries it, and it goes through the kit formatter so the wording
    /// cannot drift from every other suite app.
    pub(in crate::ui::notes) fn note_window_title(&self) -> String {
        match self.activity() {
            Some(activity) => {
                warpui_kit_core::activity::activity_title("Warp Notes", Some(&activity))
            }
            None => self
                .open_note
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| format!("{} — Warp Notes", name.to_string_lossy()))
                .unwrap_or_else(|| "Warp Notes".to_string()),
        }
    }

    /// Every live background job, in a fixed order: the store search, the
    /// backlinks scan, the About probe. The title bar's chip counts this list
    /// and its panel draws it; one caller owns both so the count and the rows
    /// can never disagree.
    pub(crate) fn running_jobs(&self) -> Vec<RunningJob> {
        let mut jobs = Vec::new();
        if self.search_running {
            jobs.push(RunningJob {
                key: "search".into(),
                title: "Searching".into(),
                detail: Some(
                    if self.search_covers_all_notes() {
                        "Every note in the store"
                    } else {
                        "This repository's notes"
                    }
                    .into(),
                ),
            });
        }
        if self.backlinks_building {
            jobs.push(RunningJob {
                key: "backlinks".into(),
                title: "Scanning notes".into(),
                detail: Some("Notes that link to the open one".into()),
            });
        }
        if self.about_scanning {
            jobs.push(RunningJob {
                key: "about".into(),
                title: "Probing".into(),
                detail: Some("The installed suite members".into()),
            });
        }
        jobs
    }

    /// What the title bar says when work runs, from the same list the running
    /// panel draws. An idle window invents no work: the title falls back to
    /// the open note's name.
    pub(crate) fn activity(&self) -> Option<String> {
        match self.running_jobs().as_slice() {
            [] => None,
            [job] => Some(job.title.clone()),
            jobs => Some(format!("{} running", jobs.len())),
        }
    }

    /// Puts the keyboard in the title bar's search field. The one place the
    /// field is focused from, so the plain `Ctrl+K` and the sheet's
    /// `Ctrl+Shift+K` cannot drift apart.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// The window's rect as the settings file stores it. A maximized or
    /// fullscreen window keeps the box it would come back to, so toggling
    /// fullscreen and quitting does not forget where the window stood.
    pub(in crate::ui::notes) fn bounds_rect(window: &Window) -> Option<crate::ui_prefs::WindowBox> {
        use crate::ui_prefs::WindowBox;
        let boxed = match window.window_bounds() {
            gpui::WindowBounds::Windowed(bounds) => bounds,
            gpui::WindowBounds::Maximized(bounds) => bounds,
            gpui::WindowBounds::Fullscreen(bounds) => bounds,
        };
        let boxed = WindowBox {
            x: boxed.origin.x.to_i32(),
            y: boxed.origin.y.to_i32(),
            w: boxed.size.width.to_i32(),
            h: boxed.size.height.to_i32(),
        };
        boxed.sane()
    }

    /// Samples the window's rect on the store loop's interval and writes the
    /// prefs only when it moved: the file is a rewrite, so saving every poll
    /// (let alone every frame) would put the settings doc through hundreds of
    /// atomic replaces for one drag. A drag or a resize therefore lands within
    /// one poll, and the close samples the final rect itself. The prefs are
    /// last-writer-wins across the windows sharing the file, so two windows
    /// each tracking their own rect is the multi-instance answer rather than
    /// an election.
    pub(in crate::ui::notes) fn track_bounds(&mut self, window: &Window) {
        let Some(boxed) = Self::bounds_rect(window) else {
            return;
        };
        if self.prefs.window_box == Some(boxed) {
            return;
        }
        self.prefs.window_box = Some(boxed);
        self.prefs.save();
    }
}

impl NotesPage {
    /// The floating window paints its own title bar: the window is created
    /// with appears_transparent, so without this strip there is no title,
    /// drag region, or window controls. The shell's bar: the brand mark and
    /// name, the repo-scope chip when launch pinned one, the list toggle,
    /// then the window controls.
    pub(in crate::ui::notes) fn render_titlebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // the platform's flag is not enough on Wayland — see the kit helper
        let maximized = shell::is_window_maximized(window, cx);
        // a floating Wayland surface has no maximize state, so the control is
        // not drawn where it could not act — see the kit helper
        let zoom_available = shell::zoom_control_in_render(window, &mut self.zoom_retry);
        shell::title_bar()
            .px(px(14.))
            // the whole bar drags; the window buttons occlude it from the
            // Windows hit test and stop the press so they stay clickable
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    gpui_kit::base::GlobalState::suppress_text_selection(cx);
                    this.titlebar_should_move = true;
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.titlebar_should_move = false;
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, _| {
                    if this.titlebar_should_move {
                        this.titlebar_should_move = false;
                        // a missed mouse-up (the OS move loop swallowed it)
                        // must not turn a later hover into a drag
                        if event.pressed_button == Some(MouseButton::Left) {
                            window.start_window_move();
                        }
                    }
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, _| {
                this.titlebar_should_move = false;
            }))
            // the left column: the app's own mark and name, then the family's
            // link and the scope chip. It is ONE flexible column so the search
            // field between it and the window controls lands on the window's
            // centre; the right side's flexible spacer does the balancing.
            .child(
                shell::title_bar_left()
                    .debug_selector(|| "notes-titlebar-left".into())
                    // the app's own mark, bare in the accent, then the
                    // family's two-voice wordmark — both from `AppId::Notes`
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(about::glyph(
                                about::AppId::Notes,
                                px(theme::icon_large()),
                                theme::accent_ink(),
                            ))
                            .child(shell::wordmark(about::AppId::Notes)),
                    )
                    .child(shell::bar_separator())
                    // the family: the sibling apps this window can open, right
                    // after its own mark and name
                    .child(
                        shell::app_links().child(
                            shell::app_link(
                                "notes-launch-station",
                                about::AppId::Station,
                                "Open Warp Station",
                            )
                            .on_click(|_, _, _| {
                                // the suite's app registry is the one source of
                                // truth for siblings; the kit asks the bundled
                                // helper to repair a missing entry once
                                if let Err(err) = warpui_kit_platform::sibling::open("warp-station")
                                {
                                    tracing::warn!("could not launch warp-station: {err}");
                                }
                            })
                            .when(SHOW_TOOLTIPS, |d| {
                                d.tooltip(crate::ui::tooltip_text("Open Warp Station"))
                            }),
                        ),
                    )
                    .when_some(self.notes_scope.clone(), |row, repo| {
                        row.child(
                            div()
                                .id("notes-scope-chip")
                                .h(px(24.))
                                .px_2p5()
                                .rounded(px(6.))
                                .bg(theme::raised())
                                .flex()
                                .items_center()
                                .text_size(px(theme::font_meta()))
                                .text_color(theme::text_dim())
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .max_w(px(220.))
                                .child(repo),
                        )
                        // up out of the repo's notes folder to the whole store
                        .child(crate::ui::window_button(
                            "notes-up-dir",
                            "icons/icon-arrow-up.svg",
                            "Up to all repositories' notes",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, _, cx| {
                                this.notes_scope = None;
                                this.expanded.clear();
                                // the scope the user reached is the one the
                                // next launch without a --repo pin reopens
                                this.prefs.notes_scope = None;
                                this.remember_expanded();
                                // leave the repo scope without reading the
                                // whole store on the click's frame
                                this.tree_loaded_for = None;
                                let scope = this.notes_root();
                                this.refresh_tree(&scope, cx);
                                this.reset_search_scope_after_pin_drop(cx);
                                cx.notify();
                            }),
                        ))
                    }),
            )
            // search: the app's one search field, in the title bar over the
            // list it searches. The left column is flexible and the spacer on
            // its right balances it, so the field lands on the window's centre.
            .child({
                let box_slot = self.search_field_box.clone();
                div()
                    .occlude()
                    .flex_shrink_0()
                    .w(px(SEARCH_W))
                    .relative()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // paint-phase capture of the field's box: the results popup
                    // hangs off the real one, not a guessed centre
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, _, _| {
                                box_slot.set(Some((
                                    bounds.origin.x.as_f32(),
                                    bounds.size.width.as_f32(),
                                )));
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        warpui_kit_core::field::boxed(
                            "notes-search-field",
                            &self.search.read(cx).focus_handle(cx),
                            window,
                            warpui_kit_core::field::title_height(),
                        )
                        .child(icon(
                            "icons/icon-search.svg",
                            px(theme::icon_small()),
                            theme::text_muted(),
                        ))
                        .child(warpui_kit_core::field::input(&self.search).cleanable(true))
                        // Shift names the chord that also works with the
                        // caret in a note; the plain one is InsertLink there
                        .child(warpui_kit_core::field::kbd("Ctrl Shift K"))
                        // the results hang under the field, so the keyboard
                        // belongs to the search while it has text
                        .on_key_down(cx.listener(
                            |this, event: &gpui::KeyDownEvent, window, cx| {
                                if this.search_results_open {
                                    match event.keystroke.key.as_str() {
                                        "escape" => this.close_search_results(window, cx),
                                        "down" => {
                                            if !this.search_hits.is_empty() {
                                                let last = this
                                                    .search_hits
                                                    .len()
                                                    .min(SEARCH_RESULTS_ROWS)
                                                    .saturating_sub(1);
                                                this.search_selected =
                                                    (this.search_selected + 1).min(last);
                                                this.search_scroll
                                                    .scroll_to_item(this.search_selected);
                                                cx.notify();
                                            }
                                        }
                                        "up" => {
                                            this.search_selected =
                                                this.search_selected.saturating_sub(1);
                                            this.search_scroll.scroll_to_item(this.search_selected);
                                            cx.notify();
                                        }
                                        "enter" => {
                                            if event.keystroke.modifiers.control {
                                                this.open_search_hit_in_new_tab(
                                                    this.search_selected,
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                this.open_search_hit(
                                                    this.search_selected,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }
                                        _ => return,
                                    }
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "escape" {
                                    this.clear_search(window, cx);
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "down" {
                                    if !this.search_hits.is_empty() {
                                        let last = this
                                            .search_hits
                                            .len()
                                            .min(SEARCH_POPUP_ROWS)
                                            .saturating_sub(1);
                                        this.search_selected = (this.search_selected + 1).min(last);
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "up" {
                                    this.search_selected = this.search_selected.saturating_sub(1);
                                    cx.notify();
                                    cx.stop_propagation();
                                } else if event.keystroke.key == "enter" {
                                    if event.keystroke.modifiers.control {
                                        this.open_search_hit_in_new_tab(
                                            this.search_selected,
                                            window,
                                            cx,
                                        );
                                    } else {
                                        this.open_search_hit(this.search_selected, window, cx);
                                    }
                                    cx.stop_propagation();
                                }
                            },
                        )),
                    )
            })
            // the right column: the list toggle, then the window controls. It
            // is flexible and right-aligned so it balances the left column and
            // the search field between them sits on the window's centre.
            .child(
                div()
                    .debug_selector(|| "notes-titlebar-right".into())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .when(self.section == Section::Notes, |row| {
                        let can_back = self.history_index > 0;
                        let can_forward = self.history_index + 1 < self.history.len();
                        row.child(
                            crate::ui::window_button(
                                "notes-back",
                                "icons/icon-arrow-left.svg",
                                "Back",
                                SHOW_TOOLTIPS,
                                cx.listener(|this, _, window, cx| this.go_history(-1, window, cx)),
                            )
                            .when(!can_back, |button| button.opacity(0.45).cursor_default()),
                        )
                        .child(
                            crate::ui::window_button(
                                "notes-forward",
                                "icons/icon-arrow-right.svg",
                                "Forward",
                                SHOW_TOOLTIPS,
                                cx.listener(|this, _, window, cx| this.go_history(1, window, cx)),
                            )
                            .when(!can_forward, |button| button.opacity(0.45).cursor_default()),
                        )
                        .child(crate::ui::window_button(
                            "notes-context-toggle",
                            if self.context_open {
                                "icons/icon-panel-right-on.svg"
                            } else {
                                "icons/icon-panel-right-off.svg"
                            },
                            "Outline and links",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, _, cx| this.toggle_context_panel(cx)),
                        ))
                        .child(crate::ui::window_button(
                            "notes-refresh",
                            "icons/icon-refresh.svg",
                            "Refresh notes from disk",
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, window, cx| this.refresh_from_disk(window, cx)),
                        ))
                        .child(crate::ui::window_button(
                            "notes-list-toggle",
                            if self.list_visible {
                                "icons/icon-panel-left-on.svg"
                            } else {
                                "icons/icon-panel-left-off.svg"
                            },
                            if self.list_visible {
                                "Hide list"
                            } else {
                                "Show list"
                            },
                            SHOW_TOOLTIPS,
                            cx.listener(|this, _, window, cx| this.toggle_list(window, cx)),
                        ))
                    })
                    // the running jobs, stated at the window level: spinner
                    // and word while work runs, nothing at idle. The bar is
                    // one drag region, so the chip occludes it and stops the
                    // press like the window buttons beside it.
                    .when_some(self.activity(), |row, label| {
                        row.child(
                            div()
                                .id("activity-chip")
                                .debug_selector(|| "activity-chip".into())
                                .a11y_button(format!("{label} — show every running job"))
                                .cursor_pointer()
                                .occlude()
                                .flex_shrink_0()
                                .h(px(28.))
                                .px_2p5()
                                .rounded_full()
                                .bg(theme::panel())
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .text_size(px(theme::font_meta()))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::BEHIND)
                                .whitespace_nowrap()
                                .hover(|s| s.bg(theme::raised()))
                                .when(SHOW_TOOLTIPS, |chip| {
                                    chip.tooltip(crate::ui::tooltip_text("Show every running job"))
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.running_open = !this.running_open;
                                    cx.notify();
                                }))
                                .child(motion::spinner(
                                    "activity-spinner",
                                    "icons/icon-spinner.svg",
                                    px(theme::icon_tiny()),
                                    theme::BEHIND,
                                ))
                                .child(label),
                        )
                    })
                    .child(shell::bar_separator())
                    .child(
                        shell::window_cluster()
                            .when(shell::minimize_control_visible(), |row| {
                                row.child(crate::ui::window_button(
                                    "notes-minimize",
                                    "icons/icon-window-minimize.svg",
                                    "Minimize",
                                    SHOW_TOOLTIPS,
                                    |_, window, _| window.minimize_window(),
                                ))
                            })
                            .when(zoom_available, |row| {
                                row.child(shell::window_button(
                                    "notes-zoom",
                                    shell::zoom_label(maximized),
                                    SHOW_TOOLTIPS,
                                    shell::zoom_glyph(maximized, theme::text_muted()),
                                    cx.listener(|_, _, window, cx| {
                                        window.zoom_window();
                                        // the compositor toggles asynchronously —
                                        // nudge a re-render so the maximize/restore
                                        // glyph keeps up
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(shell::window_close_button(
                                "notes-close",
                                SHOW_TOOLTIPS,
                                icon(
                                    "icons/icon-window-close.svg",
                                    px(theme::icon_medium()),
                                    theme::text_muted(),
                                )
                                .into_any_element(),
                                // the buffers land on disk before the window goes —
                                // closing is a save point, not a data-loss risk
                                cx.listener(|this, _, window, cx| {
                                    this.flush_saves(cx);
                                    window.remove_window();
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }
}
