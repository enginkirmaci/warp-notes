//! The tiny `[[` picker inside the live editor: note names at the caret, a
//! Create action for a target no note holds, and an optional create-and-open.
//!
//! The editor stays focused. Two facts make an app-side picker possible
//! without a kit release: the editor's frame answers `range_to_bounds` for the
//! caret, and the page already listens to every editor notification (for the
//! status strip). Keys are claimed with bindings in the editor's documented
//! `LiveEditor` key context; each handler tests whether the picker is up and
//! propagates when it is not, so the editor's own keys keep priority.

use gpui::prelude::*;
use gpui::{App, Context, KeyBinding, MouseButton, Window, WindowBounds, div, px};
use std::ops::Range;
use std::path::{Path, PathBuf};
use warpui_kit_core::list_nav;
use warpui_kit_markdown::live::LiveLineKind;
use warpui_kit_markdown::{MarkdownLiveKind, parse_document};

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;

use super::palette::{fuzzy_score_spans, marked_text};
use super::util::store_relative;
use super::{NotesPage, NoticeKind, palette_row_height};

gpui::actions!(
    warp_notes,
    [
        LinkCompletionUp,
        LinkCompletionDown,
        LinkCompletionAccept,
        LinkCompletionDismiss,
    ]
);

/// The kit's documented editor key context. Binding these actions there keeps
/// them beside the editor's own keys and out of every other field in the app.
const EDITOR_CONTEXT: &str = "LiveEditor";
/// More matches are one keystroke away; an inline card that covers the writer's
/// paragraph is worse than a short list that narrows as they type.
const SUGGESTION_LIMIT: usize = 6;

/// One open `[[target` at the caret. `replace` covers the whole construct,
/// including the closers auto-pair already typed after the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LinkContext {
    start: usize,
    query: String,
    replace: Range<usize>,
}

#[derive(Clone, Debug)]
struct LinkCreate {
    /// The text between the brackets once accepted, without `.md`.
    target: String,
    file_name: String,
    folder: PathBuf,
    folder_label: String,
}

#[derive(Clone, Debug)]
enum LinkCompletionRow {
    Note {
        title: String,
        relative: String,
        title_spans: Vec<Range<usize>>,
        relative_spans: Vec<Range<usize>>,
    },
    Create {
        spec: LinkCreate,
        open: bool,
    },
}

#[derive(Clone, Debug)]
struct LinkCompletionView {
    start: usize,
    replace: Range<usize>,
    rows: Vec<LinkCompletionRow>,
}

/// Binds the picker's keys once per app. They are added after the editor kit
/// and gpui-base have bound their own, so at equal context depth the picker's
/// handlers run first; a handler that finds no picker propagates, and the
/// editor's Enter/Tab/Escape/arrow then run as before.
pub(super) fn ensure_keys_bound(cx: &mut App) {
    struct Bound;
    impl gpui::Global for Bound {}
    if cx.has_global::<Bound>() {
        return;
    }
    cx.set_global(Bound);
    cx.bind_keys([
        KeyBinding::new("up", LinkCompletionUp, Some(EDITOR_CONTEXT)),
        KeyBinding::new("down", LinkCompletionDown, Some(EDITOR_CONTEXT)),
        KeyBinding::new("enter", LinkCompletionAccept, Some(EDITOR_CONTEXT)),
        KeyBinding::new("tab", LinkCompletionAccept, Some(EDITOR_CONTEXT)),
        KeyBinding::new("escape", LinkCompletionDismiss, Some(EDITOR_CONTEXT)),
    ]);
}

/// The bare text-level shape of a link being typed. Kept separate from the
/// code test so it can be reasoned about, and unit-tested, without a parser.
fn link_context_at(text: &str, caret: usize) -> Option<LinkContext> {
    if caret > text.len() || !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let line_start = before.rfind('\n').map_or(0, |ix| ix + 1);
    let start = line_start + before[line_start..].rfind("[[")?;
    if start > 0 {
        let bytes = text.as_bytes();
        // `[[[` is a nested/accidental run, not a clean opening; an embed
        // (`![[...]]`) is a different construct the picker does not serve yet.
        if bytes[start - 1] == b'[' || bytes[start - 1] == b'!' {
            return None;
        }
        // An odd run of backslashes escapes the opening bracket.
        let mut backslashes = 0;
        let mut at = start;
        while at > 0 && bytes[at - 1] == b'\\' {
            backslashes += 1;
            at -= 1;
        }
        if backslashes % 2 == 1 {
            return None;
        }
    }
    let target_before = &text[start + 2..caret];
    if target_before
        .chars()
        .any(|ch| matches!(ch, '[' | ']' | '|' | '#' | '^'))
    {
        return None;
    }
    let line_end = text[caret..].find('\n').map_or(text.len(), |ix| caret + ix);
    let tail = &text[caret..line_end];
    let replace = if let Some(close) = tail.find("]]") {
        // An alias, heading or embed suffix means this is not a plain note
        // target; leave that link to the user rather than clobbering it.
        if tail[..close]
            .chars()
            .any(|ch| matches!(ch, '[' | ']' | '|' | '#' | '^'))
        {
            return None;
        }
        start..caret + close + 2
    } else {
        if tail.chars().any(|ch| matches!(ch, '|' | '#' | '^')) {
            return None;
        }
        // Auto-pair normally leaves two closers; consuming a stray one keeps
        // the replacement from producing `[[target]]]` when one was deleted.
        let closers = tail
            .bytes()
            .take(2)
            .take_while(|byte| *byte == b']')
            .count();
        start..caret + closers
    };
    Some(LinkContext {
        start,
        query: target_before.to_string(),
        replace,
    })
}

/// Whether the link starts in a fenced code block, inline code or a comment.
/// The parser is the same one the live editor draws from; the app does not
/// grow a second markdown scanner for this picker.
fn link_context_in_code(text: &str, context: &LinkContext, caret: usize) -> bool {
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
    let at_caret = caret.saturating_sub(1);
    line.spans.iter().any(|span| {
        matches!(
            span.kind,
            MarkdownLiveKind::InlineCode
                | MarkdownLiveKind::CodeBlock
                | MarkdownLiveKind::CodeFence
                | MarkdownLiveKind::Comment
        ) && (span.range.contains(&context.start) || span.range.contains(&at_caret))
    })
}

/// The sanitized file name and the safe wikilink target for a new note.
fn create_link_target(raw: &str) -> Option<(String, String)> {
    let file_name = notes_core::sanitize_entry_name(raw.trim(), true)?;
    let title = Path::new(&file_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(&file_name)
        .to_string();
    Some((file_name, title))
}

impl NotesPage {
    /// Rebuilds the note list the picker filters against whenever the tree
    /// refreshed. This is called from the existing `note_names_stale` block,
    /// so it never walks the tree on a frame.
    pub(super) fn cache_link_candidates(&mut self) {
        let mut candidates = Vec::new();
        super::palette::collect_palette_items(&self.tree, &self.store_root, &mut candidates);
        self.link_candidates = candidates;
    }

    /// Called on every editor change. A caret inside a plain `[[target` opens
    /// the picker; anything else closes it and clears an earlier Escape.
    pub(super) fn observe_link_completion(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = {
            let editor = self.editor.read(cx);
            (editor.value(), editor.selected_range().end)
        };
        let Some(context) = link_context_at(&text, caret) else {
            self.cancel_link_completion(cx);
            return;
        };
        if self.link_completion_suppressed == Some(context.start) {
            let changed = self.link_completion_anchor.take().is_some()
                || !self.link_completion_query.is_empty()
                || self.link_completion_selected != 0;
            self.link_completion_query.clear();
            self.link_completion_selected = 0;
            if changed {
                cx.notify();
            }
            return;
        }
        if self.link_completion_suppressed.is_some() {
            self.link_completion_suppressed = None;
        }
        if link_context_in_code(&text, &context, caret) {
            self.cancel_link_completion(cx);
            return;
        }
        let changed = self.link_completion_anchor != Some(context.start)
            || self.link_completion_query != context.query;
        if changed {
            self.link_completion_selected = 0;
            self.link_completion_anchor = Some(context.start);
            self.link_completion_query = context.query;
            cx.notify();
        }
    }

    /// Clears the picker, its typed-target memory and an Escape suppression.
    pub(super) fn cancel_link_completion(&mut self, cx: &mut Context<Self>) {
        let changed = self.link_completion_anchor.is_some()
            || self.link_completion_suppressed.is_some()
            || !self.link_completion_query.is_empty()
            || self.link_completion_selected != 0;
        self.link_completion_anchor = None;
        self.link_completion_suppressed = None;
        self.link_completion_query.clear();
        self.link_completion_selected = 0;
        if changed {
            cx.notify();
        }
    }

    /// The rows the picker would draw right now, or `None` when there is no
    /// picker at the caret. Pure over the cached note list; the editor text is
    /// only scanned for the `[[target` shape.
    fn link_completion_view(&self, cx: &App) -> Option<LinkCompletionView> {
        let anchor = self.link_completion_anchor?;
        let open = self.open_note.as_deref()?;
        let editor = self.editor.read(cx);
        let text = editor.value();
        let caret = editor.selected_range().end;
        let context = link_context_at(&text, caret)?;
        if context.start != anchor {
            return None;
        }
        let query = context.query.trim();
        let mut matches: Vec<(i32, String, LinkCompletionRow)> = Vec::new();
        for item in &self.link_candidates {
            if item.path == open {
                continue;
            }
            let title = fuzzy_score_spans(query, &item.title);
            let relative = fuzzy_score_spans(query, &item.relative);
            let score = title
                .as_ref()
                .map(|(score, _)| *score)
                .into_iter()
                .chain(relative.as_ref().map(|(score, _)| *score))
                .max();
            let Some(score) = score else {
                continue;
            };
            matches.push((
                score,
                item.relative.clone(),
                LinkCompletionRow::Note {
                    title: item.title.clone(),
                    relative: item.relative.clone(),
                    title_spans: title.map(|(_, spans)| spans).unwrap_or_default(),
                    relative_spans: relative.map(|(_, spans)| spans).unwrap_or_default(),
                },
            ));
        }
        matches.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        let mut rows: Vec<LinkCompletionRow> = matches
            .into_iter()
            .take(SUGGESTION_LIMIT)
            .map(|(_, _, row)| row)
            .collect();
        if let Some(spec) = self.link_create(query) {
            rows.push(LinkCompletionRow::Create {
                spec: spec.clone(),
                open: false,
            });
            rows.push(LinkCompletionRow::Create { spec, open: true });
        }
        if rows.is_empty() {
            return None;
        }
        Some(LinkCompletionView {
            start: context.start,
            replace: context.replace,
            rows,
        })
    }

    /// A target the loaded scope does not hold. Creation follows the open
    /// note's folder, where `follow_link` also creates an unresolved target.
    fn link_create(&self, query: &str) -> Option<LinkCreate> {
        if query.is_empty() {
            return None;
        }
        let (file_name, target) = create_link_target(query)?;
        let folded = file_name.to_lowercase();
        if self.link_candidates.iter().any(|item| {
            item.path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().to_lowercase() == folded)
        }) {
            return None;
        }
        let folder = self
            .open_note
            .as_deref()
            .and_then(Path::parent)
            .map_or_else(|| self.notes_root(), Path::to_path_buf);
        let relative = store_relative(&self.store_root, &folder);
        Some(LinkCreate {
            target,
            file_name,
            folder,
            folder_label: if relative.is_empty() {
                "the store root".to_string()
            } else {
                relative
            },
        })
    }

    /// Returns true when a picker was up and the row changed.
    fn step_link_completion(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.link_completion_view(cx) else {
            return false;
        };
        let count = view.rows.len();
        let selected = self.link_completion_selected.min(count.saturating_sub(1));
        let next = list_nav::step(Some(selected), count, key, count).unwrap_or(selected);
        self.link_completion_selected = next;
        cx.notify();
        true
    }

    pub(super) fn link_completion_up(&mut self, cx: &mut Context<Self>) -> bool {
        self.step_link_completion(list_nav::ListKey::Up, cx)
    }

    pub(super) fn link_completion_down(&mut self, cx: &mut Context<Self>) -> bool {
        self.step_link_completion(list_nav::ListKey::Down, cx)
    }

    pub(super) fn link_completion_accept(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.link_completion_view(cx) else {
            return false;
        };
        let index = self
            .link_completion_selected
            .min(view.rows.len().saturating_sub(1));
        self.accept_link_completion_row(&view, index, window, cx);
        true
    }

    pub(super) fn link_completion_dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.link_completion_view(cx) else {
            return false;
        };
        self.link_completion_suppressed = Some(view.start);
        self.link_completion_anchor = None;
        self.link_completion_query.clear();
        self.link_completion_selected = 0;
        cx.notify();
        true
    }

    fn click_link_completion_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.link_completion_view(cx) else {
            return;
        };
        if index >= view.rows.len() {
            return;
        }
        self.link_completion_selected = index;
        self.accept_link_completion_row(&view, index, window, cx);
    }

    fn accept_link_completion_row(
        &mut self,
        view: &LinkCompletionView,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = view.rows.get(index).cloned() else {
            return;
        };
        match row {
            LinkCompletionRow::Note { title, .. } => {
                self.cancel_link_completion(cx);
                self.insert_link(&view.replace, &title, window, cx);
                cx.notify();
            }
            LinkCompletionRow::Create { spec, open } => {
                let root = self.notes_root();
                match notes_core::create_note(&root, &spec.folder, &spec.file_name) {
                    Ok(path) => {
                        self.cancel_link_completion(cx);
                        self.insert_link(&view.replace, &spec.target, window, cx);
                        self.refresh_tree(&root, cx);
                        if open {
                            self.open_note(path, window, cx);
                        } else {
                            self.editor
                                .update(cx, |editor, cx| editor.focus(window, cx));
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        self.notice(cx, NoticeKind::Error, &format!("note create failed: {err}"));
                        cx.notify();
                    }
                }
            }
        }
    }

    fn insert_link(
        &mut self,
        replace: &Range<usize>,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = format!("[[{target}]]");
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(replace.clone(), cx);
            editor.insert(link.as_str(), window, cx);
            editor.focus(window, cx);
        });
    }

    /// Draws the picker over the editor at the caret. It is deliberately not
    /// a modal: no scrim, no focus change, so the next character goes to the
    /// note and the editor's own keys still exist underneath.
    pub(super) fn render_link_completion(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let view = self.link_completion_view(cx)?;
        let selected = self
            .link_completion_selected
            .min(view.rows.len().saturating_sub(1));
        self.link_completion_selected = selected;

        let caret = self.editor.read(cx).selected_range().end;
        let Some(anchor) = self.editor.read(cx).range_to_bounds(&(caret..caret)) else {
            // The frame on hand was laid out for the text before the last
            // keystroke; its caret lookup can miss the new end of the line.
            // `cx.notify()` during render does not schedule a frame, so ask
            // for the next frame explicitly; by then the editor has painted
            // and its frame holds the caret the picker must hang under.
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
        let estimated_height =
            px(palette_row_height() * view.rows.len() as f32 + theme::scaled(24.) + 18.);
        let x = anchor.origin.x.min(size.width - width - margin).max(margin);
        let below = anchor.origin.y + anchor.size.height + px(6.);
        let y = if below + estimated_height + margin > size.height {
            (anchor.origin.y - estimated_height - px(6.)).max(margin)
        } else {
            below
        };

        let mut row_elements = Vec::with_capacity(view.rows.len());
        for (index, row) in view.rows.iter().enumerate() {
            row_elements.push(render_link_completion_row(row, index, selected, window, cx));
        }

        let card = div()
            .id("link-completion-card")
            .debug_selector(|| "link-completion-card".into())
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
            .children(row_elements)
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child("↑↓ move · Enter accept · Esc close"),
            );
        Some(card.into_any_element())
    }
}

/// One picker row. Notes show their marked title and relative path; the two
/// create actions show the sanitized target and where it will land. Every row
/// has the same fixed height, so the card's height estimate cannot drift from
/// what it actually draws.
fn render_link_completion_row(
    row: &LinkCompletionRow,
    index: usize,
    selected: usize,
    window: &mut Window,
    cx: &mut Context<NotesPage>,
) -> gpui::AnyElement {
    let (title, relative, title_spans, relative_spans, selector, a11y) = match row {
        LinkCompletionRow::Note {
            title,
            relative,
            title_spans,
            relative_spans,
        } => (
            title.clone(),
            relative.clone(),
            title_spans.clone(),
            relative_spans.clone(),
            format!("link-completion-note-{index}"),
            format!("{title} — {relative}"),
        ),
        LinkCompletionRow::Create { spec, open } => {
            let action = if *open {
                format!("Create and open \"{}\"", spec.target)
            } else {
                format!("Create \"{}\"", spec.target)
            };
            let selector = if *open {
                "link-completion-create-open".to_string()
            } else {
                "link-completion-create".to_string()
            };
            let a11y = if *open {
                format!(
                    "Create note {} in {} and open it",
                    spec.target, spec.folder_label
                )
            } else {
                format!("Create note {} in {}", spec.target, spec.folder_label)
            };
            (
                action,
                format!("in {}", spec.folder_label),
                Vec::new(),
                Vec::new(),
                selector,
                a11y,
            )
        }
    };
    let is_create = matches!(row, LinkCompletionRow::Create { .. });
    let title_color = if is_create {
        theme::accent_ink()
    } else {
        theme::text()
    };
    let title = marked_text(
        window,
        &title,
        &title_spans,
        theme::font_body(),
        title_color,
    );
    let relative = marked_text(
        window,
        &relative,
        &relative_spans,
        theme::font_meta(),
        theme::text_faint(),
    );
    let debug_selector = selector.clone();
    div()
        .id(("link-completion-row", index as u64))
        .debug_selector(move || debug_selector.clone())
        .a11y_button(a11y)
        .cursor_pointer()
        .rounded(px(6.))
        .px_2()
        .w_full()
        .h(px(palette_row_height()))
        .flex()
        .flex_col()
        .justify_center()
        .when(index == selected, |row| row.bg(theme::raised()))
        .when(index != selected, |row| row.hover(|s| s.bg(theme::HOVER)))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.click_link_completion_row(index, window, cx);
        }))
        .child(div().w_full().min_w_0().child(title))
        .child(div().w_full().min_w_0().child(relative))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_context_finds_the_target_and_its_replace_range() {
        let text = "Before [[pin]] after";
        let start = text.find("[[").unwrap();
        let context = link_context_at(text, start + 5).expect("a link target at the caret");
        assert_eq!(context.start, start);
        assert_eq!(context.query, "pin");
        assert_eq!(context.replace, start..start + 7);

        assert!(
            link_context_at(text, start + 1).is_none(),
            "between the two opening brackets is not a target yet"
        );
        assert!(
            link_context_at(text, start + 7).is_none(),
            "after the closing pair is not a target"
        );
    }

    #[test]
    fn link_context_leaves_aliases_headings_and_embedded_runs_alone() {
        let alias = "[[pin|alias]]";
        assert!(link_context_at(alias, 5).is_none());
        let heading = "[[pin#heading]]";
        assert!(link_context_at(heading, 5).is_none());
        let triple = "[[[pin]]]";
        assert!(link_context_at(triple, 6).is_none());
        let embed = "![[pin]]";
        assert!(link_context_at(embed, 6).is_none());
        let escaped = "\\[[pin]]";
        assert!(link_context_at(escaped, 6).is_none());
    }

    #[test]
    fn link_context_rejects_code_and_comments() {
        let fenced = "```\n[[pin]]\n```\n";
        let start = fenced.find("[[").unwrap();
        let context = link_context_at(fenced, start + 5).unwrap();
        assert!(link_context_in_code(fenced, &context, start + 5));

        let inline = "`[[pin]]`";
        let start = inline.find("[[").unwrap();
        let context = link_context_at(inline, start + 5).unwrap();
        assert!(link_context_in_code(inline, &context, start + 5));

        let comment = "%%[[pin]]%%";
        let start = comment.find("[[").unwrap();
        let context = link_context_at(comment, start + 5).unwrap();
        assert!(link_context_in_code(comment, &context, start + 5));

        let plain = "Before [[pin]]";
        let start = plain.find("[[").unwrap();
        let context = link_context_at(plain, start + 5).unwrap();
        assert!(!link_context_in_code(plain, &context, start + 5));
    }

    #[test]
    fn create_targets_are_sanitized_and_need_a_nonempty_name() {
        assert_eq!(
            create_link_target("New/Note"),
            Some(("New-Note.md".to_string(), "New-Note".to_string()))
        );
        assert_eq!(create_link_target("  "), None);
    }
}
