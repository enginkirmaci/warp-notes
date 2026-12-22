//! The `/` command menu inside the live editor: the formatting and insert
//! commands the bar carries, reachable by typing at column 0 of a normal line.
//!
//! Like the `[[` picker it is app-only and non-modal: the editor keeps focus,
//! the typed token stays in the document until accepted, and accepting runs
//! the kit's own format/insert op so one Undo restores the token. The same
//! parser the live editor draws from tells code, frontmatter and table lines
//! apart, so a slash there stays ordinary text.

use gpui::prelude::*;
use gpui::{
    App, Context, KeyBinding, MouseButton, ScrollStrategy, SharedString, Window, WindowBounds, div,
    px, uniform_list,
};
use std::ops::Range;
use std::rc::Rc;
use warpui_kit_core::{field, list_nav, shell};
use warpui_kit_markdown::live::{LiveBlockKind, LiveLineKind};
use warpui_kit_markdown::{Format, parse_document};

use crate::theme;
use crate::ui::A11y;

use super::palette::{fuzzy_score_spans, marked_text};
use super::{NotesPage, Section};

gpui::actions!(
    warp_notes,
    [
        SlashMenuUp,
        SlashMenuDown,
        SlashMenuAccept,
        SlashMenuDismiss
    ]
);

/// The kit's documented editor key context. These bindings are registered
/// after link completion's, so the slash handlers get the first chance at the
/// key while the menu has rows and propagate otherwise.
const EDITOR_CONTEXT: &str = "LiveEditor";

/// The card shows at most this many rows; the catalog is longer, so the rest
/// scroll into view with the selection instead of running past a short window.
const SLASH_VISIBLE_ROWS: usize = 8;

const FOOTER_HINT: &str = "↑↓ move · Enter accept · Esc close";

/// What accepting a row runs. Format commands go through the kit's format op
/// with the typed token removed; the three inserts through the kit's insert
/// ops over the token's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlashAction {
    Format(Format),
    Table,
    Callout,
    Footnote,
}

#[derive(Debug)]
struct SlashEntry {
    id: &'static str,
    label: &'static str,
    keys: Option<&'static str>,
    keywords: &'static str,
    action: SlashAction,
}

/// The catalog, in the order an empty query lists it. The ids are the probe
/// selectors (`slash-menu-{id}`); the labels are what the row prints and what
/// a screen reader speaks.
const CATALOG: &[SlashEntry] = &[
    SlashEntry {
        id: "h1",
        label: "Heading 1",
        keys: None,
        keywords: "h1 heading heading1 title header",
        action: SlashAction::Format(Format::H1),
    },
    SlashEntry {
        id: "h2",
        label: "Heading 2",
        keys: None,
        keywords: "h2 heading heading2 subtitle",
        action: SlashAction::Format(Format::H2),
    },
    SlashEntry {
        id: "h3",
        label: "Heading 3",
        keys: None,
        keywords: "h3 heading heading3 subheading",
        action: SlashAction::Format(Format::H3),
    },
    SlashEntry {
        id: "bullet",
        label: "Bullet list",
        keys: None,
        keywords: "bullet bulleted list ul unordered",
        action: SlashAction::Format(Format::Bullet),
    },
    SlashEntry {
        id: "numbered",
        label: "Numbered list",
        keys: None,
        keywords: "numbered number ordered list ol",
        action: SlashAction::Format(Format::Numbered),
    },
    SlashEntry {
        id: "task",
        label: "Task list",
        keys: Some("Ctrl+L"),
        keywords: "task todo checkbox checklist list",
        action: SlashAction::Format(Format::Task),
    },
    SlashEntry {
        id: "quote",
        label: "Quote",
        keys: None,
        keywords: "quote blockquote citation",
        action: SlashAction::Format(Format::Quote),
    },
    SlashEntry {
        id: "codeblock",
        label: "Code block",
        keys: None,
        keywords: "codeblock code block fence snippet",
        action: SlashAction::Format(Format::CodeBlock),
    },
    SlashEntry {
        id: "hr",
        label: "Horizontal rule",
        keys: None,
        keywords: "hr horizontal rule divider separator",
        action: SlashAction::Format(Format::Hr),
    },
    SlashEntry {
        id: "table",
        label: "Table",
        keys: None,
        keywords: "table grid columns rows",
        action: SlashAction::Table,
    },
    SlashEntry {
        id: "callout",
        label: "Callout",
        keys: None,
        keywords: "callout admonition note tip warning",
        action: SlashAction::Callout,
    },
    SlashEntry {
        id: "footnote",
        label: "Footnote",
        keys: None,
        keywords: "footnote foot note reference citation",
        action: SlashAction::Footnote,
    },
    SlashEntry {
        id: "highlight",
        label: "Highlight",
        keys: None,
        keywords: "highlight mark marker",
        action: SlashAction::Format(Format::Highlight),
    },
    SlashEntry {
        id: "bold",
        label: "Bold",
        keys: Some("Ctrl+B"),
        keywords: "bold strong",
        action: SlashAction::Format(Format::Bold),
    },
    SlashEntry {
        id: "italic",
        label: "Italic",
        keys: Some("Ctrl+I"),
        keywords: "italic emphasis em",
        action: SlashAction::Format(Format::Italic),
    },
    SlashEntry {
        id: "strike",
        label: "Strikethrough",
        keys: None,
        keywords: "strike strikethrough strikeout del",
        action: SlashAction::Format(Format::Strike),
    },
    SlashEntry {
        id: "code",
        label: "Inline code",
        keys: None,
        keywords: "code inline code snippet",
        action: SlashAction::Format(Format::Code),
    },
    SlashEntry {
        id: "link",
        label: "Insert link",
        keys: Some("Ctrl+K"),
        keywords: "link url insert link",
        action: SlashAction::Format(Format::Link),
    },
];

/// One drawn row: the catalog entry plus the label spans the query matched,
/// so the card marks what was typed the way quick open does.
#[derive(Clone, Debug)]
struct SlashRow {
    entry: &'static SlashEntry,
    label_spans: Vec<Range<usize>>,
}

/// One open slash token at the caret. `start` is the `/` byte at column 0 and
/// `query` is everything typed after it up to the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SlashContext {
    start: usize,
    query: String,
}

struct SlashMenuView {
    start: usize,
    /// Where the card hangs: the editor caret right now.
    caret: usize,
    /// Where the typed token actually ends: the caret at the last text
    /// change. A caret-only move inside the token narrows the filter query
    /// without shortening the token, so acceptance still removes the whole
    /// typed command.
    token_end: usize,
    rows: Vec<SlashRow>,
}

/// Binds the menu's keys once per app, after link completion's bindings. At
/// equal context depth the later registration claims the key; a handler that
/// finds no menu with rows propagates, so the link picker and the editor keep
/// their own Up/Down/Enter/Tab/Escape.
pub(super) fn ensure_keys_bound(cx: &mut App) {
    struct Bound;
    impl gpui::Global for Bound {}
    if cx.has_global::<Bound>() {
        return;
    }
    cx.set_global(Bound);
    cx.bind_keys([
        KeyBinding::new("up", SlashMenuUp, Some(EDITOR_CONTEXT)),
        KeyBinding::new("down", SlashMenuDown, Some(EDITOR_CONTEXT)),
        KeyBinding::new("enter", SlashMenuAccept, Some(EDITOR_CONTEXT)),
        KeyBinding::new("tab", SlashMenuAccept, Some(EDITOR_CONTEXT)),
        KeyBinding::new("escape", SlashMenuDismiss, Some(EDITOR_CONTEXT)),
    ]);
}

/// The bare text-level shape of a slash token: the `/` at column 0 of the
/// caret's line and the query from the slash (exclusive) to the caret. Kept
/// separate from the parser guard so both can be unit-tested on their own.
fn slash_context_at(text: &str, caret: usize) -> Option<SlashContext> {
    if caret > text.len() || !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let line_start = before.rfind('\n').map_or(0, |ix| ix + 1);
    let query = before[line_start..].strip_prefix('/')?;
    Some(SlashContext {
        start: line_start,
        query: query.to_string(),
    })
}

/// Whether a slash token sits on a line the live editor renders as code,
/// frontmatter or a table row: those are ordinary text, not a command. The
/// parser is the one the live editor draws from, so the app grows no second
/// markdown scanner for this menu.
fn slash_context_blocked(text: &str, context: &SlashContext) -> bool {
    let document = parse_document(text);
    let Some(line) = document.lines.get(document.line_at(context.start)) else {
        return true;
    };
    if matches!(
        line.kind,
        LiveLineKind::Fence
            | LiveLineKind::Code
            | LiveLineKind::IndentedCode
            | LiveLineKind::Frontmatter
    ) {
        return true;
    }
    line.block.is_some_and(|block| {
        document
            .blocks
            .get(block)
            .is_some_and(|block| matches!(block.kind, LiveBlockKind::Table { .. }))
    })
}

/// The rows for `query`, in a deterministic order: an empty query keeps the
/// catalog order, anything else scores the label and its keyword aliases
/// through the quick-open scorer and breaks ties by catalog position.
fn slash_rows(query: &str) -> Vec<SlashRow> {
    let query = query.trim();
    if query.is_empty() {
        return CATALOG
            .iter()
            .map(|entry| SlashRow {
                entry,
                label_spans: Vec::new(),
            })
            .collect();
    }
    let mut matches: Vec<(i32, usize, Vec<Range<usize>>)> = Vec::new();
    for (index, entry) in CATALOG.iter().enumerate() {
        let label = fuzzy_score_spans(query, entry.label);
        // Each alias is matched on its own: a subsequence may not hop across
        // two unrelated aliases ("c-o-d-e" through "callout admonition note").
        let keywords = entry
            .keywords
            .split_whitespace()
            .filter_map(|word| fuzzy_score_spans(query, word).map(|(score, _)| score))
            .max();
        let score = label
            .as_ref()
            .map(|(score, _)| *score)
            .into_iter()
            .chain(keywords)
            .max();
        let Some(score) = score else {
            continue;
        };
        matches.push((
            score,
            index,
            label.map(|(_, spans)| spans).unwrap_or_default(),
        ));
    }
    matches.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    matches
        .into_iter()
        .map(|(_, index, label_spans)| SlashRow {
            entry: &CATALOG[index],
            label_spans,
        })
        .collect()
}

/// The next selected row for an Up/Down step: `list_nav::step` moves within
/// the list, and the ends wrap to the other side.
fn step_selection(selected: usize, count: usize, key: list_nav::ListKey) -> usize {
    if count == 0 {
        return 0;
    }
    let stepped = list_nav::step(Some(selected), count, key, count).unwrap_or(selected);
    if stepped == selected && count > 1 {
        match key {
            list_nav::ListKey::Up => count - 1,
            list_nav::ListKey::Down => 0,
            _ => selected,
        }
    } else {
        stepped
    }
}

fn slash_row_height() -> f32 {
    theme::scaled(shell::CONTROL_HEIGHT)
}

impl NotesPage {
    /// Called on every editor change, after link completion's observer. A
    /// plain `/query` at column 0 opens (or narrows) the menu; anything else
    /// closes it and clears an earlier Escape. The link picker wins when it
    /// owns the caret, and the slash context cancels it otherwise so the two
    /// popups never coexist.
    pub(super) fn observe_slash_menu(&mut self, cx: &mut Context<Self>) {
        let (text, caret, read_only) = {
            let editor = self.editor.read(cx);
            (
                editor.value(),
                editor.selected_range().end,
                editor.read_only(),
            )
        };
        if read_only {
            self.cancel_slash_menu(cx);
            return;
        }
        let Some(context) = slash_context_at(&text, caret) else {
            self.cancel_slash_menu(cx);
            return;
        };
        if self.link_completion_anchor.is_some() {
            // the note-link picker owns the caret: the two never coexist
            self.cancel_slash_menu(cx);
            return;
        }
        if self.slash_menu_suppressed == Some(context.start) {
            let changed = self.slash_menu_anchor.take().is_some()
                || !self.slash_menu_query.is_empty()
                || self.slash_menu_selected != 0
                || self.slash_menu_typed_end.is_some();
            self.slash_menu_query.clear();
            self.slash_menu_selected = 0;
            self.slash_menu_typed_end = None;
            if changed {
                cx.notify();
            }
            return;
        }
        if self.slash_menu_suppressed.is_some() {
            self.slash_menu_suppressed = None;
        }
        if slash_context_blocked(&text, &context) {
            self.cancel_slash_menu(cx);
            return;
        }
        // the slash context owns the caret from here: the link picker gives way
        self.cancel_link_completion(cx);
        // a text change ends the token here; later caret-only moves must not
        // extend the range an acceptance removes
        self.slash_menu_typed_end = Some(caret);
        let changed =
            self.slash_menu_anchor != Some(context.start) || self.slash_menu_query != context.query;
        if changed {
            self.slash_menu_selected = 0;
            self.slash_menu_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
            self.slash_menu_anchor = Some(context.start);
            self.slash_menu_query = context.query;
            cx.notify();
        }
    }

    /// Clears the menu, its query memory and an Escape suppression.
    pub(super) fn cancel_slash_menu(&mut self, cx: &mut Context<Self>) {
        let changed = self.slash_menu_anchor.is_some()
            || self.slash_menu_suppressed.is_some()
            || !self.slash_menu_query.is_empty()
            || self.slash_menu_selected != 0
            || self.slash_menu_typed_end.is_some();
        self.slash_menu_anchor = None;
        self.slash_menu_suppressed = None;
        self.slash_menu_query.clear();
        self.slash_menu_selected = 0;
        self.slash_menu_typed_end = None;
        if changed {
            cx.notify();
        }
    }

    /// Clears the visible state without notifying; for a render that is
    /// already dropping the card this frame.
    fn clear_slash_menu(&mut self) {
        self.slash_menu_anchor = None;
        self.slash_menu_suppressed = None;
        self.slash_menu_query.clear();
        self.slash_menu_selected = 0;
        self.slash_menu_typed_end = None;
        self.slash_menu_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }

    /// The rows the menu would draw right now. Pure over the cached state and
    /// the editor text: no parser pass, because the observer only records an
    /// anchor after the parser guard passed, and every text change runs the
    /// observer before the next frame. A caret-only move inside the token can
    /// change the query without a text change: it re-filters and resets the
    /// selection here, before any action handler can accept a stale row.
    fn slash_menu_view(&mut self, cx: &mut Context<Self>) -> Option<SlashMenuView> {
        let anchor = self.slash_menu_anchor?;
        self.open_note.as_ref()?;
        let (text, caret) = {
            let editor = self.editor.read(cx);
            if editor.read_only() {
                return None;
            }
            (editor.value(), editor.selected_range().end)
        };
        let context = slash_context_at(&text, caret)?;
        if context.start != anchor {
            return None;
        }
        if self.slash_menu_suppressed == Some(anchor) || self.link_completion_anchor.is_some() {
            return None;
        }
        if self.slash_menu_query != context.query {
            self.slash_menu_query = context.query.clone();
            self.slash_menu_selected = 0;
            self.slash_menu_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        }
        let rows = slash_rows(&context.query);
        if rows.is_empty() {
            return None;
        }
        Some(SlashMenuView {
            start: context.start,
            caret,
            token_end: self.slash_menu_typed_end.unwrap_or(caret),
            rows,
        })
    }

    fn step_slash_menu(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.slash_menu_view(cx) else {
            return false;
        };
        let count = view.rows.len();
        let selected = self.slash_menu_selected.min(count.saturating_sub(1));
        let next = step_selection(selected, count, key);
        self.slash_menu_selected = next;
        self.slash_menu_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    pub(super) fn slash_menu_up(&mut self, cx: &mut Context<Self>) -> bool {
        self.step_slash_menu(list_nav::ListKey::Up, cx)
    }

    pub(super) fn slash_menu_down(&mut self, cx: &mut Context<Self>) -> bool {
        self.step_slash_menu(list_nav::ListKey::Down, cx)
    }

    pub(super) fn slash_menu_accept(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.slash_menu_view(cx) else {
            return false;
        };
        let index = self
            .slash_menu_selected
            .min(view.rows.len().saturating_sub(1));
        self.accept_slash_row(&view, index, window, cx);
        true
    }

    pub(super) fn slash_menu_dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.slash_menu_view(cx) else {
            return false;
        };
        let start = view.start;
        self.slash_menu_anchor = None;
        self.slash_menu_suppressed = Some(start);
        self.slash_menu_query.clear();
        self.slash_menu_selected = 0;
        self.slash_menu_typed_end = None;
        self.slash_menu_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
        true
    }

    fn click_slash_menu_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.slash_menu_view(cx) else {
            return;
        };
        if index >= view.rows.len() {
            return;
        }
        self.slash_menu_selected = index;
        self.accept_slash_row(&view, index, window, cx);
    }

    fn accept_slash_row(
        &mut self,
        view: &SlashMenuView,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = view.rows.get(index) else {
            return;
        };
        let action = row.entry.action;
        let start = view.start;
        let end = view.token_end;
        // clear first, so the edit's Change event cannot see the old token as
        // a menu still to open
        self.clear_slash_menu();
        self.editor.update(cx, |editor, cx| {
            // Even when acceptance starts with the caret moved inside the
            // token, record the typed token's end as the pre-edit selection:
            // Undo should restore the token with the caret after it in every
            // path.
            editor.set_selected_range(end..end, cx);
            match action {
                SlashAction::Format(format) => {
                    editor.apply_format_removing(start..end, format, cx);
                }
                SlashAction::Table => {
                    editor.insert_table_removing(start..end, cx);
                }
                SlashAction::Callout => {
                    editor.insert_callout_removing(start..end, cx);
                }
                SlashAction::Footnote => {
                    editor.insert_footnote_removing(start..end, cx);
                }
            }
            editor.focus(window, cx);
        });
        cx.notify();
    }

    /// Draws the menu over the editor at the caret. It is deliberately not a
    /// modal: no scrim, no focus change, so the next character goes to the
    /// note. A modal card above the page (or leaving the Notes section)
    /// dismisses it instead of drawing under the card.
    pub(super) fn render_slash_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        // A caret that left the token stops being a slash context: hide the
        // menu and drop the token state (typing elsewhere would cancel it on
        // the next change anyway, but an arrow move must not leave it armed).
        if self.slash_menu_anchor.is_some() {
            let still_on_token = {
                let editor = self.editor.read(cx);
                self.open_note.is_some()
                    && slash_context_at(&editor.value(), editor.selected_range().end)
                        .is_some_and(|context| Some(context.start) == self.slash_menu_anchor)
            };
            if !still_on_token {
                self.clear_slash_menu();
            }
        }
        if self.section != Section::Notes || self.overlay_owns_screen() {
            if self.slash_menu_anchor.is_some() || self.slash_menu_suppressed.is_some() {
                self.clear_slash_menu();
            }
            return None;
        }
        let focused = {
            let editor = self.editor.read(cx);
            !editor.read_only() && editor.focus_handle().is_focused(window)
        };
        if !focused {
            if self.slash_menu_anchor.is_some() || self.slash_menu_suppressed.is_some() {
                self.clear_slash_menu();
            }
            return None;
        }
        let view = self.slash_menu_view(cx)?;
        let SlashMenuView { caret, rows, .. } = view;
        let count = rows.len();
        let selected = self.slash_menu_selected.min(count.saturating_sub(1));
        self.slash_menu_selected = selected;
        let rows = Rc::new(rows);

        let Some(anchor) = self.editor.read(cx).range_to_bounds(&(caret..caret)) else {
            // The frame on hand was laid out for the text before the last
            // keystroke; ask for one more so the card hangs under the caret
            // that is actually on screen.
            window.request_animation_frame();
            return None;
        };
        let size = match window.window_bounds() {
            WindowBounds::Windowed(bounds)
            | WindowBounds::Maximized(bounds)
            | WindowBounds::Fullscreen(bounds) => bounds.size,
        };
        let margin = px(8.);
        let width = px(theme::LINK_COMPLETION_WIDTH);
        let visible = count.min(SLASH_VISIBLE_ROWS);
        let list_height = px(slash_row_height() * visible as f32);
        let estimated_height = px(list_height.as_f32() + theme::scaled(24.) + 18.);
        let x = anchor.origin.x.min(size.width - width - margin).max(margin);
        let below = anchor.origin.y + anchor.size.height + px(6.);
        let y = if below + estimated_height + margin > size.height {
            (anchor.origin.y - estimated_height - px(6.)).max(margin)
        } else {
            below
        };

        let card = div()
            .id("slash-menu")
            .debug_selector(|| "slash-menu".into())
            .absolute()
            .left(x)
            .top(y)
            .occlude()
            .w(width)
            .rounded(px(8.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_1()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                uniform_list(
                    SharedString::from("slash-menu-rows"),
                    count,
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        range
                            .map(|index| {
                                this.render_slash_menu_row(&rows[index], index, window, cx)
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.slash_menu_scroll)
                .h(list_height)
                .flex_shrink_0()
                .into_any_element(),
            )
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(FOOTER_HINT),
            );
        Some(card.into_any_element())
    }

    /// One slash row: the label (with the query marked), its shortcut when one
    /// already exists, and the selected wash. The id is the probe selector.
    fn render_slash_menu_row(
        &mut self,
        row: &SlashRow,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = index == self.slash_menu_selected;
        let entry = row.entry;
        let id = entry.id;
        let label = marked_text(
            window,
            entry.label,
            &row.label_spans,
            theme::font_body(),
            theme::text(),
        );
        let mut element = div()
            .id(("slash-menu-row", index as u64))
            .debug_selector(move || format!("slash-menu-{id}"))
            .a11y_menu_item(entry.label)
            .cursor_pointer()
            .rounded(px(6.))
            .px_2()
            .h(px(slash_row_height()))
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .when(selected, |row| row.bg(theme::raised()))
            .when(!selected, |row| row.hover(|s| s.bg(theme::HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.click_slash_menu_row(index, window, cx);
            }))
            .child(div().min_w_0().flex_1().child(label));
        if let Some(keys) = entry.keys {
            element = element.child(div().flex_shrink_0().child(field::kbd(keys)));
        }
        element.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_context_finds_a_column_zero_token_and_its_query() {
        let text = "alpha\n/h1";
        let context = slash_context_at(text, text.len()).expect("a slash token at the caret");
        assert_eq!(context.start, 6);
        assert_eq!(context.query, "h1");

        let bare = slash_context_at("alpha\n/", 7).expect("a bare slash opens the catalog");
        assert_eq!(bare.start, 6);
        assert_eq!(bare.query, "");

        assert!(
            slash_context_at("alpha\n/h1", 6).is_none(),
            "the caret before the slash is not a token"
        );
        assert!(
            slash_context_at("alpha\n/h1", 8).is_some(),
            "the caret inside the query still reads the text before it"
        );
        assert!(
            slash_context_at("alpha/h1", 8).is_none(),
            "a slash mid-line does not open the menu"
        );
        assert!(
            slash_context_at("alpha /h1", 9).is_none(),
            "leading text before the slash is not column 0"
        );
        assert!(
            slash_context_at(" /h1", 4).is_none(),
            "a leading space puts the slash at column 1"
        );
    }

    #[test]
    fn slash_context_is_blocked_in_code_frontmatter_and_tables() {
        let fenced = "```\n/h1\n```\n";
        let context = slash_context_at(fenced, 7).expect("the raw token exists");
        assert!(slash_context_blocked(fenced, &context));

        let frontmatter = "---\n/h1\n---\n";
        let context = slash_context_at(frontmatter, 7).expect("the raw token exists");
        assert!(slash_context_blocked(frontmatter, &context));

        let table_row = "a | b\n--- | ---\n/h1 | y\n";
        let context = slash_context_at(table_row, 20).expect("the raw token exists");
        assert!(slash_context_blocked(table_row, &context));

        let table_header = "/h1 | b\n--- | ---\nfoo | bar\n";
        let context = slash_context_at(table_header, 3).expect("the raw token exists");
        assert!(slash_context_blocked(table_header, &context));

        let indented = "    /h1\n";
        let context = SlashContext {
            start: 4,
            query: "h1".into(),
        };
        assert!(slash_context_blocked(indented, &context));

        let plain = "alpha\n/h1";
        let context = slash_context_at(plain, plain.len()).expect("the raw token exists");
        assert!(!slash_context_blocked(plain, &context));
    }

    #[test]
    fn slash_catalog_keeps_the_contract_order() {
        let ids: Vec<&str> = CATALOG.iter().map(|entry| entry.id).collect();
        assert_eq!(
            ids,
            [
                "h1",
                "h2",
                "h3",
                "bullet",
                "numbered",
                "task",
                "quote",
                "codeblock",
                "hr",
                "table",
                "callout",
                "footnote",
                "highlight",
                "bold",
                "italic",
                "strike",
                "code",
                "link",
            ]
        );
        let labels: Vec<&str> = slash_rows("").iter().map(|row| row.entry.label).collect();
        assert_eq!(
            labels,
            [
                "Heading 1",
                "Heading 2",
                "Heading 3",
                "Bullet list",
                "Numbered list",
                "Task list",
                "Quote",
                "Code block",
                "Horizontal rule",
                "Table",
                "Callout",
                "Footnote",
                "Highlight",
                "Bold",
                "Italic",
                "Strikethrough",
                "Inline code",
                "Insert link",
            ]
        );
        assert_eq!(
            slash_rows("")
                .iter()
                .filter(|row| row.entry.keys.is_some())
                .map(|row| row.entry.id)
                .collect::<Vec<_>>(),
            ["task", "bold", "italic", "link"],
            "only the existing shortcuts carry a keycap"
        );
    }

    #[test]
    fn slash_filter_matches_labels_keywords_and_ties_by_catalog_order() {
        let first = |query: &str| {
            slash_rows(query)
                .first()
                .map(|row| row.entry.id)
                .expect("the query matches a row")
        };
        assert_eq!(first("h1"), "h1");
        assert_eq!(first("foot"), "footnote");
        assert_eq!(first("todo"), "task");
        assert_eq!(first("highlight"), "highlight");

        let code: Vec<&str> = slash_rows("code").iter().map(|row| row.entry.id).collect();
        assert_eq!(
            code,
            ["codeblock", "code"],
            "equal scores keep catalog order, never hash or scan order"
        );
        assert!(
            slash_rows("zzzz-no-command").is_empty(),
            "a query nothing matches hides the menu"
        );
        let first_call = slash_rows("h1");
        let second_call = slash_rows("h1");
        assert_eq!(
            first_call[0].entry.id, second_call[0].entry.id,
            "matching is deterministic across calls"
        );
        assert_eq!(
            first_call[0].label_spans, second_call[0].label_spans,
            "matching is deterministic across calls"
        );
    }

    #[test]
    fn slash_selection_wraps_at_the_ends() {
        use list_nav::ListKey;
        assert_eq!(step_selection(0, 3, ListKey::Up), 2);
        assert_eq!(step_selection(2, 3, ListKey::Down), 0);
        assert_eq!(step_selection(0, 3, ListKey::Down), 1);
        assert_eq!(step_selection(2, 3, ListKey::Up), 1);
        assert_eq!(step_selection(0, 1, ListKey::Down), 0);
        assert_eq!(step_selection(0, 0, ListKey::Down), 0);
    }
}
