//! The title bar's search field: the walk, the hits, the popup under the
//! field and the full results view.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{Context, FontWeight, MouseButton, Window, div, px};
use warpui_kit_core::shell;

use super::super::NotesPage;

/// The title bar's search field: the design's `min(460px, 36vw)` measure,
/// fixed so the popup under it can line up with its edges.
pub(in crate::ui::notes) const SEARCH_W: f32 = 460.;

/// How many results the popup lists before it says how many are left. A popup
/// is a glance; the tree is the way to everything.
pub(in crate::ui::notes) const SEARCH_POPUP_ROWS: usize = 8;

/// The full results view is a list, but a 2000-hit store must not lay out
/// every row at once.
pub(in crate::ui::notes) const SEARCH_RESULTS_ROWS: usize = 200;

/// The full results head's word when a search cap cut the answer short: one
/// short line, because a capped result that says nothing reads as "this is
/// the whole store".
pub(in crate::ui::notes) const CAPPED_SEARCH_LINE: &str =
    "Search capped: some notes were not read.";

/// The popup head's shorter form: the popup is one line wide, and its head
/// already carries the hit count.
pub(in crate::ui::notes) const CAPPED_SEARCH_WORD: &str = "some notes not read";

/// The chip row's cap note: one short line, because a capped tag list that
/// said nothing would read as the whole store's tags.
pub(in crate::ui::notes) const CAPPED_TAGS_LINE: &str = "Tags capped: some notes were not read.";

pub(in crate::ui::notes) fn highlighted_excerpt(
    window: &mut Window,
    text: &str,
    term: &str,
) -> gpui::AnyElement {
    let mut style = window.text_style();
    style.font_size = gpui::AbsoluteLength::Pixels(px(theme::font_meta()));
    style.color = theme::text_faint().into();
    let highlight = gpui::HighlightStyle {
        background_color: Some(theme::accent_soft().into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let highlights: Vec<_> = match_ranges(text, term)
        .into_iter()
        .map(|range| (range, highlight))
        .collect();
    gpui::StyledText::new(text.to_string())
        .with_default_highlights(&style, highlights)
        .into_any_element()
}

pub(in crate::ui::notes) fn match_ranges(text: &str, term: &str) -> Vec<std::ops::Range<usize>> {
    if term.is_empty() {
        return Vec::new();
    }
    let lower = text.to_lowercase();
    let term = term.to_lowercase();
    if lower.len() != text.len() {
        // Lowercasing changed the byte length (a non-ASCII case pair), so the
        // offsets would not map back to the original string.
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while let Some(found) = lower[start..].find(&term) {
        let begin = start + found;
        let end = begin + term.len();
        ranges.push(begin..end);
        start = end.max(begin + 1);
    }
    ranges
}

impl NotesPage {
    /// Whether a search should walk the whole store: explicitly asked, or
    /// there is no repo pin for "this repo" to mean.
    pub(in crate::ui::notes) fn search_covers_all_notes(&self) -> bool {
        self.search_all_notes || self.notes_scope.is_none()
    }

    /// Clears the field and cancels any walk still in flight. `set_value` does
    /// not emit `Change`, so without bumping the generation a debounced walk
    /// from the old term could land after this and repopulate the hits.
    pub(in crate::ui::notes) fn clear_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_generation += 1;
        self.search_running = false;
        self.search_hits.clear();
        self.search_capped = false;
        self.search_selected = 0;
        self.search
            .update(cx, |field, cx| field.set_value(String::new(), window, cx));
        cx.notify();
    }

    /// The repo pin was dropped: "this repo" no longer names a scope, so the
    /// chip and the next search are for the whole store. An active query is
    /// rerun instead of showing the old repo's hits under the new label.
    pub(in crate::ui::notes) fn reset_search_scope_after_pin_drop(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.search_all_notes = true;
        let term = self.search.read(cx).value().to_string();
        if !term.trim().is_empty() {
            self.run_search(term, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::notes) fn run_search(&mut self, term: String, cx: &mut Context<Self>) {
        self.search_generation += 1;
        let generation = self.search_generation;
        let term = term.trim().to_string();
        self.search_selected = 0;
        // The old term's rows are not this term's answer: clear them before
        // the debounce, so a press or click during the wait cannot open a hit
        // for a query the user has already replaced.
        self.search_hits.clear();
        self.search_capped = false;
        if term.is_empty() {
            // a cleared field ends the visible search even if a walk from the
            // previous term is still in flight; its answer is superseded and
            // skipped below
            self.search_running = false;
            cx.notify();
            return;
        }
        let root = if self.search_covers_all_notes() {
            self.store_root.clone()
        } else {
            self.notes_root()
        };
        self.search_running = true;
        // a frame is what moves the chip and the OS title onto the new job
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            // the debounce is the point of this task, and a debounce that still
            // walks is not one: the generation is checked *after* the timer and
            // before the spawn, so a keystroke inside the 180 ms window cancels
            // the walk it superseded instead of paying for it and then
            // discarding the answer. This is the same shape
            // `schedule_store_path` uses.
            let live = this
                .update(cx, |this: &mut NotesPage, _| {
                    this.search_generation == generation
                })
                .unwrap_or(false);
            if !live {
                return;
            }
            let _ = this.update(cx, |this: &mut NotesPage, _| this.search_walks += 1);
            let report = cx
                .background_executor()
                .spawn(async move { notes_core::search_report(&root, &term) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                // the field can have moved again while the walk ran
                if this.search_generation == generation {
                    this.search_capped = report.capped;
                    this.search_hits = report.hits;
                    this.search_selected = 0;
                    this.search_scroll.scroll_to_item(0);
                    this.search_running = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::ui::notes) fn open_search_hit(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search_hit_inner(index, false, window, cx);
    }

    pub(in crate::ui::notes) fn open_search_hit_in_new_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search_hit_inner(index, true, window, cx);
    }

    pub(in crate::ui::notes) fn open_search_hit_inner(
        &mut self,
        index: usize,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hit) = self.search_hits.get(index).cloned() else {
            return;
        };
        self.clear_search(window, cx);
        self.search_results_open = false;
        if new_tab {
            self.open_note_anywhere_in_new_tab(hit.path, window, cx);
        } else {
            self.open_note_anywhere(hit.path, window, cx);
        }
    }

    pub(in crate::ui::notes) fn toggle_search_scope(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notes_scope.is_none() {
            return;
        }
        self.search_all_notes = !self.search_all_notes;
        let term = self.search.read(cx).value().to_string();
        self.run_search(term, cx);
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    pub(in crate::ui::notes) fn open_search_results(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search.read(cx).value().trim().is_empty() {
            return;
        }
        self.search_results_open = true;
        self.search_selected = 0;
        self.search_scroll.scroll_to_item(0);
        self.palette_open = false;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.trash_empty_armed = false;
        self.close_shortcuts(window, cx);
        self.search.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    pub(in crate::ui::notes) fn close_search_results(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_results_open = false;
        if self.open_note.is_some() {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }
}

impl NotesPage {
    pub(in crate::ui::notes) fn render_search_results(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let term = self.search.read(cx).value().trim().to_string();
        let hits = self.search_hits.clone();
        let shown = hits.len().min(SEARCH_RESULTS_ROWS);
        let selected = self.search_selected.min(shown.saturating_sub(1));
        let mut list = div()
            .id("search-results-list")
            .debug_selector(|| "search-results-list".into())
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(470.))
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll);
        if hits.is_empty() {
            list = list.child(
                div()
                    .py_4()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_faint())
                    .child(if self.search_running {
                        "Searching…"
                    } else {
                        "No matches."
                    }),
            );
        }
        for (index, hit) in hits.iter().take(shown).enumerate() {
            let path = hit.path.clone();
            let title = hit.title.clone();
            let relative = hit.relative.clone();
            let excerpt = hit.excerpt.clone();
            list = list.child(
                div()
                    .id(("search-result", index as u64))
                    .debug_selector(move || format!("search-result-{index}"))
                    .a11y_button(format!("{} — {}", hit.title, hit.excerpt))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_2()
                    .py_1p5()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when(index == selected, |row| row.bg(theme::raised()))
                    .hover(|row| row.bg(theme::raised()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.clear_search(window, cx);
                        this.open_note_anywhere(path.clone(), window, cx);
                        this.search_results_open = false;
                        cx.notify();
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
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(theme::font_body()))
                                    .text_color(theme::text())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(theme::font_meta()))
                                    .text_color(theme::text_faint())
                                    .child(relative),
                            ),
                    )
                    .child(highlighted_excerpt(window, &excerpt, &term)),
            );
        }
        let scope_label = if self.search_covers_all_notes() {
            "All notes".to_string()
        } else {
            self.notes_scope.clone().unwrap_or_else(|| "Repo".into())
        };
        let card = div()
            .id("search-results-card")
            .debug_selector(|| "search-results-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(760.))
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
                    this.close_search_results(window, cx);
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
                            .child(format!("Search: {term}")),
                    )
                    .child(
                        div()
                            .id("search-results-scope")
                            .debug_selector(|| "search-results-scope".into())
                            .a11y_button("Search scope")
                            .cursor_pointer()
                            .rounded(px(4.))
                            .px_1p5()
                            .py_0p5()
                            .bg(theme::raised())
                            .text_size(px(theme::font_micro()))
                            .text_color(theme::text_muted())
                            .hover(|chip| chip.bg(theme::accent_soft()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_search_scope(window, cx);
                            }))
                            .child(scope_label),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(theme::font_meta()))
                                    .text_color(theme::text_faint())
                                    .child(if self.search_running {
                                        "Searching…".to_string()
                                    } else {
                                        format!("{shown} of {}", hits.len())
                                    }),
                            )
                            // a capped walk is not an empty one: say so once,
                            // in the head, instead of letting the list read as
                            // the whole store
                            .when(self.search_capped, |head| {
                                head.child(
                                    div()
                                        .id("search-results-capped")
                                        .debug_selector(|| "search-results-capped".into())
                                        .role(gpui::Role::Status)
                                        .text_size(px(theme::font_meta()))
                                        .text_color(theme::text_muted())
                                        .child(CAPPED_SEARCH_LINE),
                                )
                            }),
                    ),
            )
            .child(list)
            .child(
                div().flex().flex_row().justify_end().child(
                    div()
                        .id("search-results-close")
                        .debug_selector(|| "search-results-close".into())
                        .a11y_button("Close results")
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
                        .hover(|button| button.opacity(0.9))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_search_results(window, cx);
                        }))
                        .child("Close"),
                ),
            );
        div()
            .id("search-results-scrim")
            .debug_selector(|| "search-results-scrim".into())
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
                    this.close_search_results(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }
}

impl NotesPage {
    /// The search results, as the design's popup under the title bar field.
    /// Absent while the field is empty; the popup is the only thing a search
    /// draws, so the tree underneath keeps its scroll and selection.
    pub(in crate::ui::notes) fn render_search_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        // The field is not at the window's centre — the brand, the app links
        // and the scope chip all sit to its left — so the popup hangs off the
        // field's own painted box rather than a guessed centre. Before the
        // first paint there is no box to hang it from.
        let _ = window;
        let (left, width) = self.search_field_box.get()?;
        let term = self.search.read(cx).value().trim().to_string();
        if term.is_empty() {
            return None;
        }
        let hits = &self.search_hits;
        let scope_label = if self.search_covers_all_notes() {
            "All notes".to_string()
        } else {
            self.notes_scope.clone().unwrap_or_else(|| "Repo".into())
        };
        let mut rows = div().flex().flex_col().gap_0p5().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .child(
                    div()
                        .id("search-scope-chip")
                        .debug_selector(|| "search-scope-chip".into())
                        .a11y_button("Search scope")
                        .cursor_pointer()
                        .rounded(px(6.))
                        .px_1p5()
                        .py_0p5()
                        .bg(theme::raised())
                        .text_size(px(theme::font_row_meta()))
                        .text_color(theme::text_muted())
                        .hover(|chip| chip.bg(theme::HOVER))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_search_scope(window, cx);
                        }))
                        .child(scope_label),
                )
                .child(
                    div()
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_faint())
                        .child(if self.search_running {
                            "Searching…".to_string()
                        } else if self.search_capped {
                            format!(
                                "{} {} · {CAPPED_SEARCH_WORD}",
                                hits.len(),
                                if hits.len() == 1 { "hit" } else { "hits" }
                            )
                        } else {
                            format!(
                                "{} {}",
                                hits.len(),
                                if hits.len() == 1 { "hit" } else { "hits" }
                            )
                        }),
                ),
        );
        if hits.is_empty() {
            rows = rows.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_faint())
                    .child(if self.search_running {
                        "Searching…"
                    } else {
                        "No matches."
                    }),
            );
        }
        // a popup is a glance, not a list: the design caps it and the tree
        // stays the way to reach everything
        for (index, hit) in hits.iter().take(SEARCH_POPUP_ROWS).enumerate() {
            let path = hit.path.clone();
            let selected = index == self.search_selected;
            rows = rows.child(
                div()
                    .id(("notes-search-hit", index as u64))
                    .debug_selector({
                        let title = hit.title.clone();
                        move || format!("notes-search-hit-{title}")
                    })
                    .a11y_button(format!("{} — {}", hit.title, hit.excerpt))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_2()
                    .py_1p5()
                    .flex()
                    .flex_col()
                    .when(selected, |row| row.bg(theme::raised()))
                    .hover(|s| s.bg(theme::raised()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.clear_search(window, cx);
                        this.search_results_open = false;
                        this.open_note_anywhere(path.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::font_body()))
                            .text_color(theme::text_dim())
                            .child(hit.title.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(hit.excerpt.clone()),
                    ),
            );
        }
        if hits.len() > SEARCH_POPUP_ROWS {
            rows = rows.child(
                div()
                    .id("notes-search-all")
                    .debug_selector(|| "notes-search-all".into())
                    .a11y_button("See all results")
                    .cursor_pointer()
                    .rounded(px(4.))
                    .px_2()
                    .py_1()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::accent_ink())
                    .hover(|row| row.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_search_results(window, cx);
                    }))
                    .child(format!("See all {} results", hits.len())),
            );
        }
        Some(
            div()
                .id("notes-search-popup")
                .debug_selector(|| "notes-search-popup".into())
                .absolute()
                .top(px(theme::scaled(shell::TITLE_BAR_HEIGHT)))
                // under the field it belongs to, from its painted box
                .left(px(left))
                .w(px(width))
                .occlude()
                .rounded_lg()
                .border_1()
                .border_color(theme::hairline())
                .bg(theme::overlay())
                .shadow_lg()
                .p_1()
                .child(rows)
                .into_any_element(),
        )
    }
}
