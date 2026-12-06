//! The detail pane's note: the editor, its head and bars, and the
//! Outline/Backlinks panel beside it.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use crate::ui::icon;
use gpui::prelude::*;
use gpui::{App, Context, FontWeight, MouseButton, SharedString, WeakEntity, Window, div, px};
use std::path::{Path, PathBuf};
use warpui_kit_core::{motion, shell};
use warpui_kit_markdown::live::LiveLineKind;
use warpui_kit_markdown::{LiveEditor, apply, note_key, parse_document};

use super::util::{backlinks_for, edited_age};
use super::{NotesPage, NoticeKind};

/// What the status bar counts over the open note. Computed once per document
/// revision, not once per frame: the scan is the length of the note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TextStats {
    pub(super) words: usize,
    pub(super) chars: usize,
    pub(super) lines: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Heading {
    pub(super) level: u8,
    pub(super) label: String,
    pub(super) byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContextTab {
    Outline,
    Links,
}

#[derive(Clone, Debug)]
pub(super) struct Backlink {
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) relative: String,
}

/// The backlinks scan's cap. A note linked from thousands of notes is a hub,
/// not a page a list can show; the panel says so rather than clipping silently.
pub(super) const BACKLINK_CAP: usize = 200;

pub(super) fn byte_to_char(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

pub(super) fn char_to_byte(text: &str, char_ix: usize) -> usize {
    text.char_indices()
        .nth(char_ix)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

/// The toolbar glyph buttons' spoken names — the visible labels ("B", "H1")
/// are shorthand, not names.
pub(super) fn format_label(format: &str) -> &'static str {
    match format {
        "bold" => "Bold",
        "italic" => "Italic",
        "strike" => "Strikethrough",
        "code" => "Inline code",
        "link" => "Insert link",
        "h1" => "Heading 1",
        "h2" => "Heading 2",
        "h3" => "Heading 3",
        "bullet" => "Bullet list",
        "numbered" => "Numbered list",
        "task" => "Task list",
        "quote" => "Quote",
        "codeblock" => "Code block",
        "hr" => "Horizontal rule",
        _ => "Format",
    }
}

/// The note's folder, compacted to `~/…` when it lives in the home folder.
/// The head shows where the note sits, not its file name again.
///
/// A store the app was handed outside the home folder has no home prefix to
/// collapse and reads whole by construction, so there is one rule here: swap
/// `$HOME` for `~` when the path leads with it. (An earlier version also
/// tested the store root against `$HOME` for the "show it whole" case, but
/// both arms returned the same string — and with `HOME` unset,
/// `starts_with("")` is true of every path, so the test could never mean
/// anything.)
pub(super) fn compact_path(_store_root: &Path, path: &Path) -> String {
    let folder = path.parent().unwrap_or(path);
    let display = folder.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && display.starts_with(&home) => {
            display.replacen(&home, "~", 1)
        }
        _ => display,
    }
}

pub(super) fn headings_for(text: &str) -> Vec<Heading> {
    let document = parse_document(text);
    let mut headings = Vec::new();
    for line in &document.lines {
        let LiveLineKind::Heading { level, marker } = &line.kind else {
            continue;
        };
        let start = marker.end;
        let Some(label) = text.get(start..line.range.end) else {
            continue;
        };
        let label = label.trim().trim_end_matches('#').trim();
        if label.is_empty() {
            continue;
        }
        headings.push(Heading {
            level: *level,
            label: label.to_string(),
            byte: start,
        });
    }
    headings
}

impl NotesPage {
    pub(super) fn toggle_context_panel(&mut self, cx: &mut Context<Self>) {
        self.context_open = !self.context_open;
        if self.context_open && self.context_tab == ContextTab::Links {
            self.refresh_backlinks(cx);
        }
        cx.notify();
    }

    pub(super) fn set_context_tab(&mut self, tab: ContextTab, cx: &mut Context<Self>) {
        self.context_tab = tab;
        if tab == ContextTab::Links {
            self.refresh_backlinks(cx);
        }
        cx.notify();
    }

    pub(super) fn refresh_backlinks(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open_note.clone() else {
            self.backlinks.clear();
            self.backlinks_capped = false;
            self.backlinks_for = None;
            self.backlinks_building = false;
            return;
        };
        let Some(scope) = self.notes_root() else {
            return;
        };
        let Some(name) = open.file_name() else {
            return;
        };
        let target = note_key(&name.to_string_lossy());
        let store_root = self.store_root.clone();
        self.backlinks_generation += 1;
        let generation = self.backlinks_generation;
        self.backlinks_building = true;
        self.backlinks_for = Some(target.clone());
        self.backlinks.clear();
        self.backlinks_capped = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (links, capped) = cx
                .background_executor()
                .spawn(async move { backlinks_for(&scope, &store_root, &target, &open) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                if this.backlinks_generation == generation {
                    this.backlinks = links;
                    this.backlinks_capped = capped;
                    this.backlinks_building = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn outline_headings(&mut self, cx: &mut Context<Self>) -> Vec<Heading> {
        let revision = self.editor.read(cx).revision();
        if let Some((cached, headings)) = &self.outline_cache
            && *cached == revision
        {
            return headings.clone();
        }
        let text = self.editor.read(cx).value();
        let headings = headings_for(&text);
        self.outline_cache = Some((revision, headings.clone()));
        headings
    }

    pub(super) fn apply_format(
        &mut self,
        format: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // the kit editor owns the selection: read it, apply over the exact
        // range, and restore the op's returned selection
        let text = self.editor.read(cx).value().to_string();
        let range = self.editor.read(cx).selected_range();
        let start_ch = byte_to_char(&text, range.start);
        let end_ch = byte_to_char(&text, range.end);
        let result = apply::markdown_apply(format, &text, start_ch, end_ch - start_ch);
        self.editor.update(cx, |state, cx| {
            // replace_all keeps the undo stack, unlike set_value
            state.replace_all(result.text.as_str(), window, cx);
            let start_b = char_to_byte(&result.text, result.start);
            let end_b = char_to_byte(&result.text, result.start + result.length);
            state.set_selected_range(start_b..end_b, cx);
        });
        cx.notify();
    }

    /// The paste hook on the live editor: a clipboard IMAGE becomes a file
    /// saved next to the open note plus a relative markdown ref inserted at
    /// the caret (the dirty marker flows from the usual buffer comparison).
    /// Text entries win — Windows delivers text+image as one mixed item and
    /// Wayland offers text alongside images — so a real text paste is never
    /// hijacked, and returning `false` lets the editor's own text insertion
    /// run (a no-op for image-only clipboards). A failed save still consumes
    /// the paste: the user asked to paste an image, not to spill its bytes.
    pub(super) fn paste_from_clipboard(
        page: &WeakEntity<Self>,
        item: &gpui::ClipboardItem,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if item.entries.iter().any(
            |entry| matches!(entry, gpui::ClipboardEntry::String(text) if !text.text.is_empty()),
        ) {
            return false;
        }
        let Some(image) = item.entries.iter().find_map(|entry| match entry {
            gpui::ClipboardEntry::Image(image) => Some(image),
            _ => None,
        }) else {
            return false;
        };
        let Some(page) = page.upgrade() else {
            return false;
        };
        let Some(folder) = page
            .read(cx)
            .open_note
            .as_ref()
            .and_then(|path| path.parent())
            .map(Path::to_path_buf)
        else {
            return false;
        };
        match notes_core::insert_image_asset(&folder, image.format.extension(), &image.bytes) {
            Ok(relative) => {
                let editor = page.read(cx).editor.clone();
                editor.update(cx, |state, cx| {
                    state.insert(format!("![image]({relative})\n"), window, cx);
                });
                true
            }
            Err(err) => {
                page.update(cx, |page, cx| {
                    page.notice(cx, NoticeKind::Error, &format!("image paste failed: {err}"))
                });
                true
            }
        }
    }

    pub(super) fn render_context_panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tab_button = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .a11y_tab(label, active)
                .relative()
                .cursor_pointer()
                .h(px(theme::scaled(32.)))
                .px_2()
                .flex()
                .items_center()
                .text_size(px(theme::font_row_meta()))
                .when(active, |button| {
                    button
                        .text_color(theme::text())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(2.))
                                .child(motion::grow_mark(
                                    SharedString::from(format!("context-tab-mark-{id}")),
                                    theme::accent(),
                                )),
                        )
                })
                .when(!active, |button| {
                    button
                        .text_color(theme::text_dim())
                        .hover(|button| button.text_color(theme::text()))
                })
                .child(label)
        };
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(theme::scaled(36.)))
            .border_b_1()
            .border_color(theme::hairline());
        for tab in [ContextTab::Outline, ContextTab::Links] {
            let (id, label) = match tab {
                ContextTab::Outline => ("context-tab-outline", "Outline"),
                ContextTab::Links => ("context-tab-links", "Links"),
            };
            header = header.child(tab_button(id, label, self.context_tab == tab).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.set_context_tab(tab, cx);
                }),
            ));
        }
        header = header
            .child(div().flex_1())
            .child(
                div()
                    .id("context-refresh")
                    .debug_selector(|| "context-refresh".into())
                    .a11y_button("Refresh panel")
                    .cursor_pointer()
                    .rounded(px(4.))
                    .p_0p5()
                    .hover(|button| button.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.context_tab == ContextTab::Links {
                            this.refresh_backlinks(cx);
                        } else {
                            this.outline_cache = None;
                            cx.notify();
                        }
                    }))
                    .child(icon(
                        "icons/icon-refresh.svg",
                        px(theme::icon_tiny()),
                        theme::text_faint(),
                    )),
            )
            .child(
                div()
                    .id("context-close")
                    .debug_selector(|| "context-close".into())
                    .a11y_button("Close panel")
                    .cursor_pointer()
                    .rounded(px(4.))
                    .p_0p5()
                    .hover(|button| button.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.context_open = false;
                        cx.notify();
                    }))
                    .child(icon(
                        "icons/icon-close.svg",
                        px(theme::icon_tiny()),
                        theme::text_faint(),
                    )),
            );

        let mut list = div()
            .id("context-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2();
        match self.context_tab {
            ContextTab::Outline => {
                let headings = self.outline_headings(cx);
                if headings.is_empty() {
                    list = list.child(
                        div()
                            .px_2()
                            .py_2()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child("No headings."),
                    );
                }
                for (index, heading) in headings.iter().enumerate() {
                    let byte = heading.byte;
                    list = list.child(
                        div()
                            .id(("context-heading", index as u64))
                            .debug_selector(move || format!("context-heading-{index}"))
                            .a11y_button(format!("Jump to {}", heading.label))
                            .cursor_pointer()
                            .rounded(px(4.))
                            .py_0p5()
                            .pl(px(6. + heading.level.saturating_sub(1) as f32 * 10.))
                            .pr_2()
                            .truncate()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_dim())
                            .hover(|row| row.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.editor.update(cx, |editor, cx| {
                                    editor.focus(window, cx);
                                    editor.set_selected_range(byte..byte, cx);
                                });
                                cx.notify();
                            }))
                            .child(heading.label.clone()),
                    );
                }
            }
            ContextTab::Links => {
                if self.backlinks_building {
                    // never motion alone: the scan names itself, the animated
                    // element carries the words in the accessibility tree
                    list = list.child(
                        div()
                            .id("backlinks-scanning")
                            .debug_selector(|| "backlinks-scanning".into())
                            .role(gpui::Role::Status)
                            .aria_label("Scanning notes")
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_2()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child(motion::spinner(
                                "backlinks-spinner",
                                "icons/icon-spinner.svg",
                                px(theme::icon_tiny()),
                                theme::accent_ink(),
                            ))
                            .child("Scanning notes…"),
                    );
                } else if self.backlinks.is_empty() {
                    list = list.child(
                        div()
                            .px_2()
                            .py_2()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_faint())
                            .child("No backlinks."),
                    );
                }
                for (index, link) in self.backlinks.iter().enumerate() {
                    let path = link.path.clone();
                    list = list.child(
                        div()
                            .id(("context-link", index as u64))
                            .debug_selector(move || format!("context-link-{index}"))
                            .a11y_button(format!("Open {}", link.title))
                            .cursor_pointer()
                            .rounded(px(4.))
                            .px_2()
                            .py_1()
                            .flex()
                            .flex_col()
                            .hover(|row| row.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_note_anywhere(path.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(theme::font_body()))
                                    .text_color(theme::text())
                                    .child(link.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(theme::font_meta()))
                                    .text_color(theme::text_faint())
                                    .child(link.relative.clone()),
                            ),
                    );
                }
                // the scan caps at 200 links: say so once at the list's foot
                if self.backlinks_capped {
                    list = list.child(
                        div()
                            .id("backlinks-capped")
                            .debug_selector(|| "backlinks-capped".into())
                            .role(gpui::Role::Status)
                            .px_2()
                            .py_1()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_muted())
                            .child(format!("Showing the first {BACKLINK_CAP} links.")),
                    );
                }
            }
        }

        div()
            .id("notes-context-panel")
            .debug_selector(|| "notes-context-panel".into())
            .w(px(theme::CONTEXT_WIDTH))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(theme::border_light())
            .bg(theme::panel())
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }

    /// The find bar: the term, the match count, Enter/Shift+Enter to walk the
    /// matches, Escape or × to close. It keeps the keyboard, so the editor's
    /// selection marks the match without stealing the typing.
    pub(super) fn render_find_bar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let count = self.find_hits.len();
        let counter = if count == 0 {
            "No matches".to_string()
        } else {
            format!("{}/{}", self.find_index + 1, count)
        };
        div()
            .id("notes-find-bar")
            .debug_selector(|| "notes-find-bar".into())
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_4()
            .pb_2()
            .border_b_1()
            .border_color(theme::border_light())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" => {
                                let delta = if event.keystroke.modifiers.shift {
                                    -1
                                } else {
                                    1
                                };
                                this.step_find(delta, cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                this.close_find(window, cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(warpui_kit_core::field::text(
                        "field-find",
                        &self.find,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(counter),
            )
            .child(
                div()
                    .id("notes-find-close")
                    .a11y_button("Close find")
                    .cursor_pointer()
                    .rounded(px(6.))
                    .size(px(theme::scaled(26.)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::raised()))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx)))
                    .child(icon(
                        "icons/icon-close.svg",
                        px(theme::icon_tiny()),
                        theme::text_muted(),
                    )),
            )
            .into_any_element()
    }

    /// The changed-on-disk bar: autosave is paused until the user picks which
    /// copy wins. Reload drops the buffer; Overwrite writes it deliberately.
    pub(super) fn render_conflict_bar(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let button = |id: &'static str, label: &'static str, color: gpui::Rgba| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .a11y_button(label)
                .cursor_pointer()
                .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                .px_3()
                .rounded(px(6.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .bg(theme::raised())
                .text_size(px(theme::font_control()))
                .text_color(color)
                .hover(|s| s.bg(theme::accent_soft()))
                .child(label)
        };
        div()
            .id("note-conflict")
            .debug_selector(|| "note-conflict".into())
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_2()
            .bg(theme::tint(theme::DANGER))
            .border_b_1()
            .border_color(theme::tint(theme::DANGER))
            .child(
                div()
                    .w_full()
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::DANGER)
                    .child("This note changed on disk. Autosave is paused."),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .child(button("conflict-reload", "Reload", theme::text()).on_click(
                        cx.listener(|this, _, window, cx| this.reload_conflicted(window, cx)),
                    ))
                    .child(
                        button("conflict-overwrite", "Overwrite", theme::DANGER)
                            .on_click(cx.listener(|this, _, _, cx| this.overwrite_conflicted(cx))),
                    ),
            )
            .into_any_element()
    }

    /// The status strip: "N words · N chars · N lines", the unsaved hint,
    /// and "Ln x, Col y".
    ///
    /// The counts scan the whole document, and this bar re-renders on every
    /// caret move and every editor notify — so they are cached against the
    /// editor's revision, which moves only when the text does. Without that,
    /// a long note paid a full pass over its bytes per keystroke.
    pub(super) fn render_status_bar(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // `stats_revision` is None exactly while no note is open, so opening
        // and closing both invalidate it without a separate flag
        let (line, col) = if self.open_note.is_some() {
            let byte = self.editor.read(cx).selected_range().start;
            self.editor.read(cx).line_col(byte)
        } else {
            (1, 1)
        };
        let revision = self
            .open_note
            .is_some()
            .then(|| self.editor.read(cx).revision());
        if self.stats_revision != revision {
            self.stats_revision = revision;
            self.text_stats = match revision {
                Some(_) => {
                    let text = self.editor.read(cx).value();
                    TextStats {
                        words: text.split_whitespace().count(),
                        chars: text.chars().count(),
                        lines: text.lines().count(),
                    }
                }
                None => TextStats::default(),
            };
        }
        let TextStats {
            words,
            chars,
            lines,
        } = self.text_stats;
        let dirty = self.open_note.is_some() && self.is_dirty(cx);
        let mut strip = div()
            .id("notes-status")
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .py_1p5()
            .border_t_1()
            .border_color(theme::border_light())
            .text_size(px(theme::font_meta()))
            .text_color(theme::text_faint())
            .child(format!("{words} words · {chars} chars · {lines} lines"))
            .child(div().flex_1());
        if self.conflict {
            strip = strip.child(div().text_color(theme::DANGER).child("Changed on disk"));
        } else if dirty {
            // saving is automatic: the mark only says the write is still a
            // second of typing silence away
            strip = strip.child(div().text_color(theme::CHANGES).child("Unsaved"));
        }
        strip
            .child(format!("Ln {line}, Col {col}"))
            .into_any_element()
    }

    /// The editor's head: the file name in mono, the unsaved mark, Save, and
    /// Move to Trash, over the format bar.
    /// The editor's head: the note's identity, its facts, then the tools —
    /// Warp Station's detail head.
    pub(super) fn render_editor_head(
        &mut self,
        dirty: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // formatting row: fourteen buttons in four groups — text styles and
        // links; headings; lists and quote; block inserts. Icon buttons where
        // the asset set has a glyph and short text labels for the rest.
        let mut formats = div().flex().flex_row().items_center().gap_0p5();
        let spec: [(&str, &str, Option<&str>, bool); 14] = [
            ("bold", "B", None, false),
            ("italic", "I", None, false),
            ("strike", "S", None, false),
            ("code", "", Some("icons/icon-code.svg"), false),
            ("link", "", Some("icons/icon-link.svg"), false),
            ("h1", "H1", None, true),
            ("h2", "H2", None, false),
            ("h3", "H3", None, false),
            ("bullet", "", Some("icons/icon-list-bullet.svg"), true),
            ("numbered", "", Some("icons/icon-list-ordered.svg"), false),
            ("task", "", Some("icons/icon-task.svg"), false),
            ("quote", "", Some("icons/icon-quote.svg"), false),
            ("codeblock", "", Some("icons/icon-code-block.svg"), true),
            ("hr", "—", None, false),
        ];
        for (format, label, icon_path, separator) in spec {
            if separator {
                formats = formats.child(
                    div()
                        .mx_1()
                        .h(px(theme::scaled(14.)))
                        .w(px(1.))
                        .bg(theme::line_strong()),
                );
            }
            let mut button = div()
                .id(SharedString::from(format!("fmt-{format}")))
                .a11y_button(format_label(format))
                .cursor_pointer()
                .rounded(px(6.))
                .size(px(theme::scaled(26.)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(theme::font_meta()))
                .text_color(theme::text_muted())
                .hover(|s| s.bg(theme::raised()).text_color(theme::text()))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.apply_format(format, window, cx)),
                );
            if let Some(path) = icon_path {
                button = button.child(icon(path, px(theme::icon_tiny()), theme::text_muted()));
            } else {
                button = button.child(label);
            }
            formats = formats.child(button);
        }

        let title = self
            .open_note
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());
        let pin_path = self.open_note.clone();
        let pinned = pin_path.as_deref().is_some_and(|path| self.is_pinned(path));
        let toggle_path = pin_path.clone();
        let verbs_path = pin_path.clone();

        div()
            .id("notes-toolbar")
            .debug_selector(|| "notes-toolbar".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .pt_4()
            .px(px(theme::scaled(shell::DETAIL_PADDING)))
            .pb_2()
            .border_b_1()
            .border_color(theme::hairline())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::scaled(10.)))
                    .min_h(px(theme::scaled(36.)))
                    .child(
                        div()
                            .id("note-pin-toggle")
                            .debug_selector(|| "note-pin-toggle".into())
                            .a11y_toggle(if pinned { "Unpin note" } else { "Pin note" }, pinned)
                            .cursor_pointer()
                            .flex_shrink_0()
                            .size(px(theme::scaled(24.)))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|d| d.bg(theme::raised()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(path) = toggle_path.clone() {
                                    this.toggle_pin(&path, cx);
                                }
                            }))
                            .child(icon(
                                if pinned {
                                    "icons/icon-star-filled.svg"
                                } else {
                                    "icons/icon-star.svg"
                                },
                                px(theme::icon_medium()),
                                if pinned {
                                    theme::accent_ink()
                                } else {
                                    theme::text_muted()
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("note-title")
                            .debug_selector(|| "note-title".into())
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(theme::font_screen_title()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(title),
                    )
                    .when(self.conflict, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(theme::font_meta()))
                                .text_color(theme::DANGER)
                                .child("● changed on disk"),
                        )
                    })
                    .when(dirty && !self.conflict, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(theme::font_meta()))
                                .text_color(theme::CHANGES)
                                .child("● unsaved"),
                        )
                    })
                    .child(
                        warpui_kit_core::controls::icon_button("note-verbs", "Note menu")
                            .debug_selector(|| "note-verbs".into())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    if let Some(path) = verbs_path.clone() {
                                        this.open_row_menu(path, false, event.position, cx);
                                    }
                                    cx.stop_propagation();
                                }),
                            )
                            .child(icon(
                                "icons/icon-more.svg",
                                px(theme::icon_small()),
                                theme::text_dim(),
                            )),
                    ),
            )
            .when_some(self.open_note.clone(), |toolbar, path| {
                let age = edited_age(&path, &mut self.age_cache);
                toolbar.child(
                    div()
                        .mt_1()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(theme::scaled(14.)))
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_dim())
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(SharedString::from(theme::code_font()))
                                .text_size(px(theme::font_mono_meta()))
                                .max_w(px(theme::scaled(theme::NOTE_PATH_MAX_W)))
                                .child(compact_path(&self.store_root, &path)),
                        )
                        .child(format!("Edited {age}")),
                )
            })
            .child(formats)
            .into_any_element()
    }

    /// The live editor at note size; everything else scales from it.
    pub(super) fn editor_element(&self, cx: &Context<Self>) -> LiveEditor {
        let page = cx.weak_entity();
        LiveEditor::new(&self.editor)
            .aria_label("Note body")
            .text_size(px(theme::font_note()))
            .surface(theme::panel())
            .on_paste(move |item, window, cx| Self::paste_from_clipboard(&page, item, window, cx))
    }

    pub(super) fn render_editor(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.open_note.is_none() {
            let can_create = self.notes_scope.is_some() || !self.tree.is_empty();
            return div()
                .id("notes-empty")
                .debug_selector(|| "notes-empty".into())
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(icon(
                    "icons/icon-note.svg",
                    px(theme::EMPTY_MARK_ICON),
                    theme::text_faint(),
                ))
                .child(
                    div()
                        .text_size(px(theme::font_heading()))
                        .text_color(theme::text_muted())
                        .child("No note open"),
                )
                .child(
                    div()
                        .text_size(px(theme::font_body()))
                        .text_color(theme::text_faint())
                        .child("Pick one from the tree, or start a new note."),
                )
                .when(can_create, |column| {
                    column.child(
                        div()
                            .id("notes-empty-new")
                            .debug_selector(|| "notes-empty-new".into())
                            .a11y_button("New note")
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_4()
                            .mt_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(theme::font_control()))
                            .font_weight(FontWeight::MEDIUM)
                            // the design's plain button: panel fill, control
                            // border — the accent outline was this app's own
                            // invention, and the empty state's one primary is
                            // the New note control in the tree above it
                            .border_1()
                            .border_color(theme::line_strong())
                            .bg(theme::panel())
                            .text_color(theme::text())
                            .hover(|s| s.bg(theme::raised()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_create_form(window, cx);
                            }))
                            .child(icon(
                                "icons/icon-plus.svg",
                                px(theme::icon_tiny()),
                                theme::text_dim(),
                            ))
                            .child("New note"),
                    )
                })
                .into_any_element();
        }
        // the right pane of the Tab order, only while the live editor is
        // drawn (the empty state above has no input to land in)
        let editor_focus = self.editor.read(cx).focus_handle().clone();
        self.pane_nav.register(&editor_focus);
        div()
            .id("notes-live")
            .debug_selector(|| "notes-live".into())
            .flex_1()
            .min_h_0()
            // the editor scrolls on every wheel over its surface (its own
            // handler, scrollbar included) and never chains past its edge —
            // so the event ends here instead of reaching anything outside
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.editor_element(cx))
            .into_any_element()
    }
}
