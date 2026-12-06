//! The two keyboard cards over the whole store: quick open (`Ctrl+P`) and
//! the "Move to folder…" picker.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{
    App, Context, FontWeight, MouseButton, ScrollStrategy, SharedString, Window, div, px,
    uniform_list,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use warpui_kit_core::{list_nav, shell};

use super::dialogs::note_word;
use super::util::store_relative;
use super::{NotesPage, NoticeKind, folder_picker_row_height, palette_row_height};

#[derive(Clone, Debug)]
pub(super) struct PaletteItem {
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) relative: String,
}

/// One drawn quick-open row: the note, and the byte ranges of its title and
/// store-relative path that `fuzzy_score_spans` matched. The ranges come from
/// the same walk that ranked the row, so the mark cannot disagree with the
/// order — and an empty query simply marks nothing.
#[derive(Clone, Debug)]
pub(super) struct PaletteRow {
    pub(super) item: PaletteItem,
    title_spans: Vec<std::ops::Range<usize>>,
    relative_spans: Vec<std::ops::Range<usize>>,
}

/// The "Move to folder…" card: the entry being moved, and the scope folder
/// whose descendants it may move into. Its rows are the folders of the tree
/// already in hand, so the card never re-walks the store to fill itself.
#[derive(Clone)]
pub(super) struct FolderPicker {
    /// The note or folder the row menu asked to move.
    pub(super) target: PathBuf,
    /// The scope root: the rows are its folders, and it is the entry's
    /// ancestor, so "move back to the top" is a row like any other.
    pub(super) scope: PathBuf,
}

/// The rows the resting quick-open card shows: pinned and recent first, the
/// rest of the store behind a typed query. Twelve stays here on purpose — a
/// resting card is a glance at what you touched last, and the tree is the way
/// through everything. A typed query has no cap: that is where a user is
/// looking for one specific note, so every match has to be reachable.
pub(super) const PALETTE_RESTING_ROWS: usize = 12;

/// How many quick-open rows fit on screen at once. The typed list holds every
/// match and scrolls; the selection keeps its row in view.
pub(super) const PALETTE_VISIBLE_ROWS: usize = 10;

/// How many folder-picker rows fit on screen at once. The picker lists every
/// folder of the scope and scrolls; the selection keeps its row in view.
pub(super) const FOLDER_PICKER_VISIBLE_ROWS: usize = 10;

/// One folder-picker row's height. Unlike a quick-open row it draws one line
/// (the store-relative path), so the height is one text line plus the same
/// slack the palette row needs to keep the line inside its measured box.
pub(super) const FOLDER_PICKER_ROW_PAD: f32 = 8.;

/// One quick-open row: the title over its store-relative path, two lines, so
/// `uniform_list` can size the whole list from one measured row.
///
/// Every row is laid out into exactly this height. The text style carries no
/// explicit line height, so a `StyledText` measures taller than its font size
/// (ascent + descent + leading); the padding has to cover that difference or
/// the rows overlap — the title of one drawn over the path of the next.
/// `PALETTE_ROW_PAD` is the slack that keeps the two lines inside the row.
pub(super) const PALETTE_ROW_PAD: f32 = 14.;

pub(super) fn collect_palette_items(
    items: &[Arc<notes_core::NotesTreeItem>],
    store_root: &Path,
    out: &mut Vec<PaletteItem>,
) {
    for item in items {
        if item.is_folder {
            collect_palette_items(&item.children, store_root, out);
        } else {
            out.push(PaletteItem {
                path: item.full_path.clone(),
                title: item
                    .name
                    .trim_end_matches(".md")
                    .trim_end_matches(".MD")
                    .to_string(),
                relative: store_relative(store_root, &item.full_path),
            });
        }
    }
}

/// Quick open's empty-query order: pinned notes, then the recent ones, then
/// the rest of the store. A note pinned and opened appears once.
pub(super) fn order_palette_items(
    items: Vec<PaletteItem>,
    pinned: &[String],
    recent: &[String],
) -> Vec<PaletteItem> {
    let mut slots: Vec<Option<PaletteItem>> = items.into_iter().map(Some).collect();
    let by_relative: HashMap<String, usize> = slots
        .iter()
        .enumerate()
        .filter_map(|(index, item)| item.as_ref().map(|item| (item.relative.clone(), index)))
        .collect();
    let mut ordered = Vec::with_capacity(slots.len());
    for relative in pinned.iter().chain(recent.iter()) {
        if let Some(index) = by_relative.get(relative)
            && let Some(item) = slots[*index].take()
        {
            ordered.push(item);
        }
    }
    for item in slots.into_iter().flatten() {
        ordered.push(item);
    }
    ordered
}

/// The quick-open score, and the byte ranges of `candidate` the score came
/// from — one walk, so the row's marking cannot disagree with the ordering
/// that put it there. A second scorer for the highlight would drift.
///
/// A candidate whose lowercase form changes byte length gets no ranges: the
/// walk indexes the folded string, so those offsets would land on the wrong
/// bytes of the original (the same guard `match_ranges` uses).
pub(super) fn fuzzy_score_spans(
    query: &str,
    candidate: &str,
) -> Option<(i32, Vec<std::ops::Range<usize>>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let query = query.to_lowercase();
    let folded = candidate.to_lowercase();
    let aligned = folded.len() == candidate.len();
    let mut query_chars = query.chars();
    let mut wanted = query_chars.next()?;
    let mut score = 0i32;
    let mut streak = 0i32;
    let mut matched = 0usize;
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    for (index, (offset, ch)) in folded.char_indices().enumerate() {
        if ch != wanted {
            streak = 0;
            continue;
        }
        score += 10 + streak * 6;
        let boundary = index == 0
            || matches!(
                folded.chars().nth(index.saturating_sub(1)),
                Some('/' | '\\' | ' ' | '_' | '-' | '.')
            );
        if boundary {
            score += 14;
        }
        streak += 1;
        matched += 1;
        if aligned {
            let end = offset + ch.len_utf8();
            // a run of matched characters marks as one span, not three
            match spans.last_mut() {
                Some(last) if last.end == offset => last.end = end,
                _ => spans.push(offset..end),
            }
        }
        let Some(next) = query_chars.next() else {
            break;
        };
        wanted = next;
    }
    if matched == query.chars().count() {
        Some((score - folded.len() as i32 / 8, spans))
    } else {
        None
    }
}

/// The score alone, for callers that only order: the palette wants the spans
/// too, so it calls [`fuzzy_score_spans`] directly. Kept for the scorer's own
/// tests, which read better without destructuring a pair.
#[cfg(test)]
pub(super) fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    fuzzy_score_spans(query, candidate).map(|(score, _)| score)
}

/// [`super::util::collect_note_paths`]'s sibling, folders only, in the same
/// depth-first order: the folder picker's rows. A drawn folder is a folder that exists, so this reads
/// the walk the list already paid for instead of adding a second one — and the
/// scope root is not in `items`, so the caller pushes it first.
pub(super) fn collect_folder_paths(
    items: &[Arc<notes_core::NotesTreeItem>],
    out: &mut Vec<PathBuf>,
) {
    for item in items {
        if item.is_folder {
            out.push(item.full_path.clone());
            collect_folder_paths(&item.children, out);
        }
    }
}

impl PaletteRow {
    fn unmarked(item: PaletteItem) -> Self {
        Self {
            item,
            title_spans: Vec::new(),
            relative_spans: Vec::new(),
        }
    }

    /// The row's two lines with their match ranges marked, in the same
    /// `StyledText` shape `highlighted_excerpt` uses for full-text hits.
    fn marked_text(
        window: &mut Window,
        text: &str,
        spans: &[std::ops::Range<usize>],
        size: f32,
        color: gpui::Rgba,
    ) -> gpui::AnyElement {
        let mut style = window.text_style();
        style.font_size = gpui::AbsoluteLength::Pixels(px(size));
        style.color = color.into();
        // the row is a fixed height: a long path truncates instead of
        // wrapping the list's uniform-row maths
        style.white_space = gpui::WhiteSpace::Nowrap;
        style.text_overflow = Some(gpui::TextOverflow::Truncate("…".into()));
        let highlight = gpui::HighlightStyle {
            background_color: Some(theme::accent_soft().into()),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let highlights: Vec<_> = spans
            .iter()
            .cloned()
            .map(|span| (span, highlight))
            .collect();
        gpui::StyledText::new(text.to_string())
            .with_default_highlights(&style, highlights)
            .into_any_element()
    }
}

impl NotesPage {
    /// Ctrl+P. Quick open reads the whole store, which is wider than the
    /// tree's own scope, so the card seeds itself from the tree already in
    /// hand (a repo-scoped window sees its own notes at once) and the
    /// background walk then lands the whole store. A store of thousands of
    /// notes is never read inside the key press, and typing never waits on
    /// the walk.
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut seeded = Vec::new();
        // the seed is store-relative like the walk that replaces it, because
        // `relative` is the key the pinned/recent order matches on and the
        // line the row prints: seeding from the scope root made a repo-pinned
        // window open with rows that could never match a pin, and with a path
        // line that changed the moment the walk landed
        collect_palette_items(&self.tree, &self.store_root, &mut seeded);
        seeded.sort_by(|left, right| left.relative.cmp(&right.relative));
        self.palette_open = true;
        self.palette_selected = 0;
        // a reopened card starts at the top of a list, not where the last one
        // was left scrolled to
        self.palette_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.palette_items = order_palette_items(seeded, &self.prefs.pinned, &self.prefs.recent);
        self.prompt = None;
        self.row_menu = None;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.trash_empty_armed = false;
        self.close_shortcuts(window, cx);
        self.search_results_open = false;
        self.palette_input.update(cx, |field, cx| {
            field.set_value(String::new(), window, cx);
            field.focus(window, cx);
        });
        self.palette_generation += 1;
        let generation = self.palette_generation;
        let store_root = self.store_root.clone();
        let pinned = self.prefs.pinned.clone();
        let recent = self.prefs.recent.clone();
        cx.spawn(async move |this, cx| {
            let items = cx
                .background_executor()
                .spawn(async move {
                    let mut items = Vec::new();
                    let tree = notes_core::load_tree(&store_root);
                    collect_palette_items(&tree, &store_root, &mut items);
                    items.sort_by(|left, right| left.relative.cmp(&right.relative));
                    items
                })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                // a closed or reopened palette is not the one this answers
                if this.palette_open && this.palette_generation == generation {
                    this.palette_items = order_palette_items(items, &pinned, &recent);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        self.palette_items.clear();
        if self.open_note.is_some() {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            window.focus(&self.tree_focus, cx);
        }
        cx.notify();
    }

    /// What the card lists right now, and the query that shaped it.
    ///
    /// A typed query is not capped: a user who typed a word is looking for one
    /// note, and the thirteenth match has to be reachable. A resting card
    /// stops at [`PALETTE_RESTING_ROWS`] because it is a glance at what you
    /// touched last — the footer says how many more a query would find.
    pub(super) fn palette_matches(&self, cx: &App) -> (Vec<PaletteRow>, String) {
        let query = self.palette_input.read(cx).value().trim().to_lowercase();
        if query.is_empty() {
            let rows = self
                .palette_items
                .iter()
                .take(PALETTE_RESTING_ROWS)
                .cloned()
                .map(PaletteRow::unmarked)
                .collect();
            return (rows, query);
        }
        let mut rows: Vec<(i32, PaletteRow)> = Vec::new();
        for item in &self.palette_items {
            // one walk per field: the score and its spans cannot disagree, so
            // the marking always explains the ranking that put the row here
            let title = fuzzy_score_spans(&query, &item.title);
            let relative = fuzzy_score_spans(&query, &item.relative);
            let score = title
                .as_ref()
                .map(|(score, _)| *score)
                .into_iter()
                .chain(relative.as_ref().map(|(score, _)| *score))
                .max();
            let Some(score) = score else {
                continue;
            };
            rows.push((
                score,
                PaletteRow {
                    item: item.clone(),
                    title_spans: title.map(|(_, spans)| spans).unwrap_or_default(),
                    relative_spans: relative.map(|(_, spans)| spans).unwrap_or_default(),
                },
            ));
        }
        rows.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| left.1.item.relative.cmp(&right.1.item.relative))
        });
        (rows.into_iter().map(|(_, row)| row).collect(), query)
    }

    pub(super) fn palette_rows(&self, cx: &App) -> Vec<PaletteItem> {
        self.palette_matches(cx)
            .0
            .into_iter()
            .map(|row| row.item)
            .collect()
    }

    /// Moves the quick-open selection the way every list in the app moves its
    /// cursor — `list_nav::step` over the row count, so arrows clamp and Home
    /// and End reach the ends — and asks the list's scroll handle to keep the
    /// row on screen.
    pub(super) fn move_palette_selection(
        &mut self,
        key: list_nav::ListKey,
        cx: &mut Context<Self>,
    ) {
        let count = self.palette_rows(cx).len();
        if count == 0 {
            return;
        }
        let next = list_nav::step(
            Some(self.palette_selected),
            count,
            key,
            PALETTE_VISIBLE_ROWS,
        )
        .unwrap_or(self.palette_selected);
        self.palette_selected = next;
        self.palette_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn open_palette_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.palette_rows(cx);
        let index = self.palette_selected.min(rows.len().saturating_sub(1));
        let Some(item) = rows.get(index).cloned() else {
            return;
        };
        self.palette_selected = index;
        self.palette_open = false;
        self.open_note_anywhere(item.path, window, cx);
    }

    pub(super) fn open_palette_selected_in_new_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.palette_rows(cx);
        let index = self.palette_selected.min(rows.len().saturating_sub(1));
        let Some(item) = rows.get(index).cloned() else {
            return;
        };
        self.palette_selected = index;
        self.palette_open = false;
        self.open_note_new_tab(item.path, window, cx);
    }

    /// The row menu's "Move to folder…": a keyboard-first card over the
    /// folders the tree already in hand knows about, instead of a free-text
    /// path a typo turns into "folder does not exist".
    pub(super) fn open_folder_picker(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = self.notes_root() else {
            return;
        };
        // the rows come from the tree already in hand: the row menu that opens
        // this card is drawn from that same tree, so there is no second walk
        self.folder_picker = Some(FolderPicker {
            target,
            scope: scope.clone(),
        });
        self.folder_picker_selected = 0;
        self.folder_picker_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.row_menu = None;
        self.prompt = None;
        self.palette_open = false;
        self.folder_picker_input.update(cx, |field, cx| {
            field.set_value(String::new(), window, cx);
            field.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn close_folder_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_picker = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// The picker's rows, in tree order: the scope root first (shown as `/`),
    /// then every folder below it, store-relative. The order is the walk's own
    /// depth-first order, so a folder sits next to its siblings the way the
    /// tree draws them, and the root — "move back to the top" — is always the
    /// first row.
    pub(super) fn folder_picker_rows(&self) -> Vec<PathBuf> {
        let Some(picker) = self.folder_picker.as_ref() else {
            return Vec::new();
        };
        let mut rows = vec![picker.scope.clone()];
        collect_folder_paths(&self.tree, &mut rows);
        rows
    }

    /// What the card lists right now: the rows, filtered and ranked by the same
    /// [`fuzzy_score_spans`] walk quick open uses — one scorer, so the picker
    /// and the palette cannot disagree about what "matches".
    pub(super) fn folder_picker_matches(&self, cx: &App) -> Vec<PathBuf> {
        let query = self
            .folder_picker_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let rows = self.folder_picker_rows();
        if query.is_empty() {
            return rows;
        }
        // the row's label is what the user reads and types against, and it is
        // computed once per row: a comparator that re-built it would allocate
        // its way through the sort
        let mut scored: Vec<(i32, String, PathBuf)> = Vec::new();
        for path in rows {
            let label = self.folder_picker_label(&path);
            if let Some((score, _)) = fuzzy_score_spans(&query, &label) {
                scored.push((score, label, path));
            }
        }
        scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        scored.into_iter().map(|(_, _, path)| path).collect()
    }

    /// The row's one line: the store-relative folder path, or `/` for the
    /// scope root itself.
    pub(super) fn folder_picker_label(&self, path: &Path) -> String {
        let Some(picker) = self.folder_picker.as_ref() else {
            return String::new();
        };
        match path.strip_prefix(&picker.scope) {
            Ok(relative) if relative.as_os_str().is_empty() => "/".to_string(),
            Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
            Err(_) => path.to_string_lossy().replace('\\', "/"),
        }
    }

    /// Moves the picker's selection the way every list in the app moves its
    /// cursor — `list_nav::step` over the row count — and asks the list's
    /// scroll handle to keep the row on screen.
    pub(super) fn move_folder_picker_selection(
        &mut self,
        key: list_nav::ListKey,
        cx: &mut Context<Self>,
    ) {
        let count = self.folder_picker_matches(cx).len();
        if count == 0 {
            return;
        }
        let next = list_nav::step(
            Some(self.folder_picker_selected),
            count,
            key,
            FOLDER_PICKER_VISIBLE_ROWS,
        )
        .unwrap_or(self.folder_picker_selected);
        self.folder_picker_selected = next;
        self.folder_picker_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Enter or a press: move the entry into the selected folder through the
    /// same `move_entry` + `after_path_change` pair the prompt used, so tabs,
    /// pins, recent and the editor path keep following the file. The tree
    /// cannot hold a folder inside itself, so the only refusals left are
    /// `move_entry`'s own — an overwrite, or a folder into its descendant.
    pub(super) fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.folder_picker_matches(cx);
        let index = self
            .folder_picker_selected
            .min(rows.len().saturating_sub(1));
        let Some(parent) = rows.get(index).cloned() else {
            return;
        };
        self.folder_picker_selected = index;
        self.pick_folder_path(parent, window, cx);
    }

    /// The "Move to folder…" card: a filter field over the scope's real
    /// folders. It is the palette's shell — a scrim, an occluding card, a
    /// `uniform_list` of rows and the same Home/End capture — because a
    /// keyboard list this app already has should not grow a second dialect.
    pub(super) fn render_folder_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let rows = self.folder_picker_matches(cx);
        let row_count = rows.len();
        let selected = self.folder_picker_selected.min(row_count.saturating_sub(1));
        self.folder_picker_selected = selected;
        let target = self
            .folder_picker
            .as_ref()
            .map(|picker| picker.target.clone());
        let target_name = target
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let footer = if row_count == 0 {
            "Enter to move · Esc to close · no folders match".to_string()
        } else {
            "Enter to move · Esc to close · ↑↓ Home End to choose".to_string()
        };
        let labels: Vec<String> = rows
            .iter()
            .map(|path| self.folder_picker_label(path))
            .collect();
        // `uniform_list` lays out only the rows on screen: a store with
        // hundreds of folders renders a viewport, and the keyboard scrolls
        // the selection into view.
        let list: gpui::AnyElement = if rows.is_empty() {
            div()
                .px_2()
                .py_4()
                .text_size(px(theme::font_body()))
                .text_color(theme::text_faint())
                .child("No folders.")
                .into_any_element()
        } else {
            let targets = Rc::new(rows);
            let labels = Rc::new(labels);
            let visible = row_count.min(FOLDER_PICKER_VISIBLE_ROWS);
            uniform_list(
                SharedString::from("folder-picker-rows"),
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|index| {
                            this.render_folder_picker_row(
                                &targets[index],
                                &labels[index],
                                index,
                                window,
                                cx,
                            )
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.folder_picker_scroll)
            .h(px(folder_picker_row_height() * visible as f32))
            .flex_shrink_0()
            .debug_selector(|| "folder-picker-rows".into())
            .into_any_element()
        };
        let card = div()
            .id("folder-picker")
            .debug_selector(|| "folder-picker".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PALETTE_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(theme::font_brand()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .truncate()
                            .child(format!("Move {target_name} to…")),
                    )
                    .child(
                        div()
                            .id("folder-picker-close")
                            .debug_selector(|| "folder-picker-close".into())
                            .a11y_button("Cancel")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .px_2()
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .flex()
                            .items_center()
                            .text_size(px(theme::font_control()))
                            .text_color(theme::text_muted())
                            .hover(|style| style.bg(theme::raised()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_folder_picker(window, cx);
                            }))
                            .child("Cancel"),
                    ),
            )
            .child(
                div()
                    // Home/End have to win over the caret: a single-line input
                    // binds both unconditionally and its own handler runs
                    // before any key listener above it, so the capture phase is
                    // the one place a Home moves the row and not the caret.
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveHome, _, cx| {
                            this.move_folder_picker_selection(list_nav::ListKey::Home, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveEnd, _, cx| {
                            this.move_folder_picker_selection(list_nav::ListKey::End, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => this.close_folder_picker(window, cx),
                                "down" => {
                                    this.move_folder_picker_selection(list_nav::ListKey::Down, cx)
                                }
                                "up" => {
                                    this.move_folder_picker_selection(list_nav::ListKey::Up, cx)
                                }
                                "pageup" | "page_up" => {
                                    this.move_folder_picker_selection(list_nav::ListKey::PageUp, cx)
                                }
                                "pagedown" | "page_down" => this
                                    .move_folder_picker_selection(list_nav::ListKey::PageDown, cx),
                                "enter" => this.pick_folder(window, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .child(warpui_kit_core::field::text(
                        "folder-picker-input",
                        &self.folder_picker_input,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("folder-picker-list-box")
                    .debug_selector(|| "folder-picker-list".into())
                    .max_h(px(
                        folder_picker_row_height() * FOLDER_PICKER_VISIBLE_ROWS as f32
                    ))
                    .child(list),
            )
            .child(
                div()
                    .debug_selector(|| "folder-picker-footer".into())
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(footer),
            );
        div()
            .id("folder-picker-scrim")
            .debug_selector(|| "folder-picker-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .px_4()
            .pb_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_folder_picker(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// One folder row: its store-relative path, `/` for the scope root. A
    /// press picks it, the way Enter picks the selected row.
    pub(super) fn render_folder_picker_row(
        &mut self,
        path: &Path,
        label: &str,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = index == self.folder_picker_selected;
        let path = path.to_path_buf();
        let a11y = format!("Move to {label}");
        div()
            .id(("folder-picker-row", index as u64))
            .debug_selector(move || format!("folder-picker-row-{index}"))
            .a11y_option(a11y, selected)
            .cursor_pointer()
            .rounded(px(6.))
            .px_2()
            .h(px(folder_picker_row_height()))
            .flex()
            .items_center()
            .when(selected, |row| row.bg(theme::raised()))
            .hover(|row| row.bg(theme::raised()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.folder_picker_selected = index;
                this.pick_folder_path(path.clone(), window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .font_family(SharedString::from(theme::code_font()))
                    .text_size(px(theme::font_mono_meta()))
                    .text_color(theme::text_dim())
                    .child(label.to_string()),
            )
            .into_any_element()
    }

    /// A row press: the same move the keyboard's Enter makes, with the index
    /// already set by the row's own handler.
    pub(super) fn pick_folder_path(
        &mut self,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.folder_picker.clone() else {
            return;
        };
        // `move_entry` answers `Ok(target)` for an unchanged destination, so a
        // folder picked as its own new home would close the card and claim a
        // move that did not happen. Refuse it here, in the same voice
        // `move_entry` uses for the descendant case.
        if parent == picker.target {
            self.notice(
                cx,
                NoticeKind::Error,
                "a folder cannot be moved into itself",
            );
            return;
        }
        let was_folder = picker.target.is_dir();
        match notes_core::move_entry(&picker.scope, &picker.target, &parent) {
            Ok(new_path) => {
                self.folder_picker = None;
                self.restore_focus(window, cx);
                self.after_path_change(&picker.target, &new_path, window, cx);
                // picking the folder it already lives in is a no-op, not a
                // move: closing quietly beats a toast that claims otherwise
                if new_path != picker.target {
                    self.notice(
                        cx,
                        NoticeKind::Info,
                        if was_folder {
                            "folder moved"
                        } else {
                            "note moved"
                        },
                    );
                }
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
        cx.notify();
    }

    pub(super) fn render_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (rows, query) = self.palette_matches(cx);
        let row_count = rows.len();
        let selected = self.palette_selected.min(row_count.saturating_sub(1));
        self.palette_selected = selected;
        // the resting card is capped by design; a typed query is not. The
        // footer has to tell the two apart instead of claiming one thing for
        // both, and `total` is every note this open offered.
        let total = self.palette_items.len();
        let footer = if query.is_empty() {
            if total > row_count {
                format!(
                    "Enter to open · Esc to close · pinned and recent first · \
                     type to search all {total} {}",
                    note_word(total)
                )
            } else {
                "Enter to open · Esc to close · pinned and recent first".to_string()
            }
        } else if row_count == 0 {
            "Enter to open · Esc to close · no notes match".to_string()
        } else {
            format!(
                "Enter to open · Esc to close · {} {} matching \"{query}\"",
                row_count,
                note_word(row_count)
            )
        };
        // `uniform_list` lays out only the rows on screen: a typed query over
        // a big store renders a viewport, not every match, and the keyboard
        // scrolls the selection into view.
        let list: gpui::AnyElement = if rows.is_empty() {
            div()
                .px_2()
                .py_4()
                .text_size(px(theme::font_body()))
                .text_color(theme::text_faint())
                .child("No notes.")
                .into_any_element()
        } else {
            let rows = Rc::new(rows);
            let visible = row_count.min(PALETTE_VISIBLE_ROWS);
            uniform_list(
                SharedString::from("palette-rows"),
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|index| this.render_palette_row(&rows[index], index, window, cx))
                        .collect()
                }),
            )
            .track_scroll(&self.palette_scroll)
            .h(px(palette_row_height() * visible as f32))
            .flex_shrink_0()
            .debug_selector(|| "palette-rows".into())
            .into_any_element()
        };
        let card = div()
            .id("palette-card")
            .debug_selector(|| "palette-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PALETTE_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    // Home/End have to win over the caret: a single-line input
                    // binds both unconditionally (up/down it binds only when
                    // multi-line, which is why those already reached the card)
                    // and its own handler runs before any key listener above
                    // it. An action capture on this wrapper is the one phase
                    // that comes first, and stopping there keeps the caret
                    // still — a Home that moved the caret as well as the row
                    // would be two selections moving at once.
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveHome, _, cx| {
                            this.move_palette_selection(list_nav::ListKey::Home, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveEnd, _, cx| {
                            this.move_palette_selection(list_nav::ListKey::End, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => this.close_palette(window, cx),
                                "down" => this.move_palette_selection(list_nav::ListKey::Down, cx),
                                "up" => this.move_palette_selection(list_nav::ListKey::Up, cx),
                                "pageup" | "page_up" => {
                                    this.move_palette_selection(list_nav::ListKey::PageUp, cx)
                                }
                                "pagedown" | "page_down" => {
                                    this.move_palette_selection(list_nav::ListKey::PageDown, cx)
                                }
                                "enter" => {
                                    if event.keystroke.modifiers.control {
                                        this.open_palette_selected_in_new_tab(window, cx);
                                    } else {
                                        this.open_palette_selected(window, cx);
                                    }
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .child(warpui_kit_core::field::text(
                        "field-palette",
                        &self.palette_input,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("palette-list-box")
                    .debug_selector(|| "palette-list".into())
                    .max_h(px(palette_row_height() * PALETTE_VISIBLE_ROWS as f32))
                    .child(list),
            )
            .child(
                div()
                    .debug_selector(|| "palette-footer".into())
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(footer),
            );
        div()
            .id("palette-scrim")
            .debug_selector(|| "palette-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .px_4()
            .pb_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_palette(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// One quick-open row: the title over its store-relative path, both
    /// marked where the query matched. Two fixed lines, so the list can size
    /// the whole column from one measured row.
    pub(super) fn render_palette_row(
        &mut self,
        row: &PaletteRow,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = index == self.palette_selected;
        let path = row.item.path.clone();
        let title = PaletteRow::marked_text(
            window,
            &row.item.title,
            &row.title_spans,
            theme::font_body(),
            theme::text(),
        );
        let relative = PaletteRow::marked_text(
            window,
            &row.item.relative,
            &row.relative_spans,
            theme::font_meta(),
            theme::text_faint(),
        );
        let title_selector = format!("palette-row-title-{index}");
        let relative_selector = format!("palette-row-relative-{index}");
        let marked_selector = format!("palette-marked-{index}");
        let a11y = format!("{} — {}", row.item.title, row.item.relative);
        // a mark is painted text, not an element, so a row that has one
        // carries a zero-size marker too: that is what a headless probe (and
        // the next reader) can actually find in the frame
        let marked = !row.title_spans.is_empty() || !row.relative_spans.is_empty();
        div()
            .id(("palette-row", index as u64))
            .debug_selector(move || format!("palette-row-{index}"))
            .a11y_button(a11y)
            .cursor_pointer()
            // the marked marker below is positioned against this row
            .relative()
            .rounded(px(6.))
            .px_2()
            .h(px(palette_row_height()))
            .flex()
            .flex_col()
            .justify_center()
            .when(selected, |row| row.bg(theme::raised()))
            .hover(|row| row.bg(theme::raised()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.palette_selected = index;
                this.open_note_anywhere(path.clone(), window, cx);
                this.palette_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .debug_selector(move || title_selector.clone())
                    .w_full()
                    .min_w_0()
                    .child(title),
            )
            .child(
                div()
                    .debug_selector(move || relative_selector.clone())
                    .w_full()
                    .min_w_0()
                    .child(relative),
            )
            .when(marked, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size(px(0.))
                        .debug_selector(move || marked_selector.clone()),
                )
            })
            .into_any_element()
    }
}
