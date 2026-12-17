//! "Copy as Markdown" / "Copy as HTML": one pure renderer over the live
//! parser's document, so the two verbs in the editor's head never grow a
//! markdown scanner of their own (the app's markdown truth is
//! [`warpui_kit_markdown::live::parse_document`]).
//!
//! The HTML is one self-contained file: inline style, no scripts, no fonts
//! over the network, so a pasted document opens from `file://` with no
//! daemon. Every text node goes through [`escape`], which is the security
//! boundary: a note carrying markup must read as text. The two attributes
//! that *act* — `href` and `src` — have a boundary of their own: [`safe_href`]
//! keeps a link to a real destination scheme and neutralizes everything else,
//! and an image is never fetched from a URL at all.

use std::fmt::Write as _;

use warpui_kit_markdown::live::{
    InlineEmphasis, InlineObjectKind, LiveBlockKind, LiveDocument, LiveLine, LiveLineKind,
    MarkdownLiveKind, TableAlign, TableRow, parse_document,
};

/// The document's inline stylesheet: a readable measure, system fonts only,
/// and the few block shapes the parser emits. `color-scheme` plus one media
/// query keeps a pasted note readable on a dark desktop too.
const STYLE: &str = concat!(
    ":root{color-scheme:light dark}",
    "body{margin:0;padding:2.5rem 1.25rem;",
    "font:16px/1.65 -apple-system,BlinkMacSystemFont,\"Segoe UI\",Roboto,Helvetica,Arial,sans-serif;",
    "color:#1c1c1e;background:#fff}",
    "article{max-width:46rem;margin:0 auto}",
    "h1,h2,h3,h4,h5,h6{line-height:1.25;margin:1.6em 0 .6em}",
    "h1{font-size:1.9rem}h2{font-size:1.5rem}h3{font-size:1.25rem}",
    "p,li{overflow-wrap:anywhere}",
    "pre{background:#f3f3f5;border:1px solid #e4e4e7;border-radius:6px;",
    "padding:.8rem 1rem;overflow-x:auto;font-size:.9em;line-height:1.5}",
    "code{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:.92em}",
    "p code{background:#f3f3f5;border-radius:4px;padding:.1em .3em}",
    "blockquote{margin:1em 0;padding-left:1em;border-left:3px solid #d4d4d8;color:#52525b}",
    "hr{border:0;border-top:1px solid #e4e4e7;margin:1.8em 0}",
    "ul,ol{padding-left:1.6em}li{margin:.15em 0}",
    "table{border-collapse:collapse;margin:1em 0}th,td{border:1px solid #e4e4e7;padding:.35em .6em}",
    ".tag{color:#0a6cff}.wikilink{color:#0a6cff}",
    // a link with no destination keeps its words: it reads as prose, not as a
    // control that promises a page it cannot open
    ".link-off{text-decoration:underline dotted;color:inherit}",
    ".image-off{color:#52525b;font-size:.92em}",
    ".task{user-select:none;margin-right:.35em}",
    ".footnote{font-size:.92em;color:#52525b}",
    "@media (prefers-color-scheme:dark){body{color:#f4f4f5;background:#18181b}",
    "pre{background:#27272a;border-color:#3f3f46}p code{background:#27272a}",
    "blockquote{color:#a1a1aa;border-left-color:#3f3f46}hr{border-top-color:#3f3f46}",
    "th,td{border-color:#3f3f46}.image-off{color:#a1a1aa}}"
);

/// Renders `text` as one standalone HTML5 page titled `title`.
///
/// The walk is the parser's line list: it opens and closes list and
/// blockquote nesting as the depth changes, emits the multi-line blocks
/// (frontmatter, code, tables) where they start, and closes everything before
/// `</body>`. Malformed input cannot panic here: every slice is a range the
/// parser produced, and empty text is one blank line.
pub fn to_html(title: &str, text: &str) -> String {
    let doc = parse_document(text);
    let mut page = String::new();
    page.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    page.push_str("<meta name=\"viewport\" content=\"width=device-width\">\n");
    let _ = writeln!(page, "<title>{}</title>", escape(title));
    let _ = writeln!(page, "<style>{STYLE}</style>");
    page.push_str("</head>\n<body>\n<article>\n");

    let mut renderer = Renderer::default();
    // the multi-line blocks speak once, where their first line is reached
    let mut block_at: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for (index, block) in doc.blocks.iter().enumerate() {
        if matches!(
            block.kind,
            LiveBlockKind::Code { .. }
                | LiveBlockKind::Frontmatter { .. }
                | LiveBlockKind::Table { .. }
        ) {
            block_at.insert(block.lines.start, index);
        }
    }
    let mut line = 0;
    while line < doc.lines.len() {
        if let Some(&index) = block_at.get(&line) {
            let block = &doc.blocks[index];
            renderer.break_lists(&mut page);
            match &block.kind {
                LiveBlockKind::Frontmatter { .. } => {
                    // metadata is not prose: keep it out of the reading column
                    // but inside the file, where a later tool can still read it
                    let raw = escape(&text[block.range.clone()]);
                    let _ = writeln!(page, "<!-- frontmatter\n{raw}\n-->");
                }
                LiveBlockKind::Code { lang } => {
                    let body = code_body(&doc, text, block.lines.clone());
                    let class = lang
                        .as_deref()
                        .map(|lang| format!(" class=\"language-{}\"", escape(lang)))
                        .unwrap_or_default();
                    let _ = writeln!(page, "<pre><code{class}>{}</code></pre>", escape(&body));
                }
                LiveBlockKind::Table { columns, rows, .. } => {
                    renderer.table(&doc, text, columns, rows, &mut page);
                }
                _ => {}
            }
            line = block.lines.end;
            continue;
        }
        let current = &doc.lines[line];
        if current.kind == LiveLineKind::IndentedCode {
            // consecutive indented lines are one block
            let start = current.range.start;
            let mut end = current.range.end;
            let mut next = line + 1;
            while let Some(following) = doc.lines.get(next)
                && following.kind == LiveLineKind::IndentedCode
            {
                end = following.range.end;
                next += 1;
            }
            renderer.break_lists(&mut page);
            let _ = writeln!(
                page,
                "<pre><code>{}</code></pre>",
                escape(&text[start..end])
            );
            line = next;
            continue;
        }
        renderer.line(&doc, text, current, &mut page);
        line += 1;
    }
    renderer.finish(&mut page);

    page.push_str("</article>\n</body>\n</html>\n");
    page
}

/// The body of a fenced block, without the fence lines the parser emits as
/// `Fence`/`CodeFence`; an unterminated fence simply runs to the end.
fn code_body(doc: &LiveDocument, text: &str, lines: std::ops::Range<usize>) -> String {
    let mut body = doc.lines[lines.start + 1..lines.end].to_vec();
    if body
        .last()
        .is_some_and(|line| matches!(line.kind, LiveLineKind::Fence | LiveLineKind::Frontmatter))
    {
        body.pop();
    }
    body.iter()
        .map(|line| &text[line.range.clone()])
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Copy, PartialEq)]
enum ListKind {
    Bullet,
    Ordered,
}

/// The open nesting: blockquote depth and one entry per open list level.
#[derive(Default)]
struct Renderer {
    quotes: u8,
    lists: Vec<(ListKind, bool)>,
}

impl Renderer {
    fn line(&mut self, _doc: &LiveDocument, text: &str, line: &LiveLine, out: &mut String) {
        let depth = line.quote.as_ref().map_or(0, |quote| quote.depth);
        let content_start = line
            .quote
            .as_ref()
            .map_or(line.range.start, |quote| quote.range.end);
        match &line.kind {
            // blank lines and block-owned lines keep the open nesting as it
            // is: a loose list must not split into one list per gap
            LiveLineKind::Blank
            | LiveLineKind::Frontmatter
            | LiveLineKind::Fence
            | LiveLineKind::Code => {}
            LiveLineKind::SetextUnderline => {
                // the parser already turned the line above into the heading
            }
            LiveLineKind::Rule => {
                self.block(out, depth);
                out.push_str("<hr>\n");
            }
            LiveLineKind::Heading { level, marker } => {
                self.block(out, depth);
                let level = (*level).clamp(1, 6);
                let _ = writeln!(
                    out,
                    "<h{level}>{}</h{level}>",
                    self.inline(text, line, marker.end, line.range.end)
                );
            }
            LiveLineKind::Paragraph => {
                self.block(out, depth);
                let body = self.inline(text, line, content_start, line.range.end);
                let _ = writeln!(out, "<p>{}</p>", body.trim_start());
            }
            LiveLineKind::IndentedCode => {}
            LiveLineKind::FootnoteDefinition { marker, .. } => {
                self.block(out, depth);
                let _ = writeln!(
                    out,
                    "<p class=\"footnote\">{}{}</p>",
                    escape(&text[marker.start..marker.end]),
                    self.inline(text, line, marker.end, line.range.end)
                );
            }
            LiveLineKind::ListContinuation { .. } => {
                // the item's second paragraph, inside the open <li>
                if !self.lists.is_empty() {
                    // the continuation's own indent is source shape, not text
                    let body = self.inline(text, line, content_start, line.range.end);
                    out.push(' ');
                    out.push_str(body.trim_start());
                }
            }
            LiveLineKind::List(item) => {
                // the quote closes before the list does: a list that drops a
                // quote level leaves its `<li>` inside that quote, and a
                // `</blockquote>` inside an open `<ul>` is not a document any
                // browser renders the way the note reads. Only a depth change
                // breaks the list — two items at one depth are one list.
                if depth != self.quotes {
                    self.break_lists(out);
                }
                self.sync_quotes(depth, out);
                self.open_item(out, item.level, item.number.is_some());
                if let Some(task) = &item.task {
                    let glyph = if task.is_checked() { "☑" } else { "☐" };
                    let _ = write!(out, "<span class=\"task\">{glyph}</span>");
                }
                out.push_str(&self.inline(text, line, item.content_start(), line.range.end));
            }
        }
    }

    /// A line that is not a list item or its continuation ends every open
    /// list: their `<li>` has nothing more to hold.
    fn block(&mut self, out: &mut String, depth: u8) {
        self.break_lists(out);
        self.sync_quotes(depth, out);
    }

    fn break_lists(&mut self, out: &mut String) {
        while !self.lists.is_empty() {
            self.close_top(out);
        }
    }

    fn sync_quotes(&mut self, depth: u8, out: &mut String) {
        while self.quotes > depth {
            out.push_str("</blockquote>\n");
            self.quotes -= 1;
        }
        while self.quotes < depth {
            out.push_str("<blockquote>\n");
            self.quotes += 1;
        }
    }

    fn open_item(&mut self, out: &mut String, level: u8, ordered: bool) {
        let level = level as usize;
        let kind = if ordered {
            ListKind::Ordered
        } else {
            ListKind::Bullet
        };
        while self.lists.len() > level + 1 {
            self.close_top(out);
        }
        if self.lists.len() == level + 1 {
            let (top_kind, li_open) = self.lists[level];
            if li_open {
                out.push_str("</li>\n");
                self.lists[level].1 = false;
            }
            if top_kind != kind {
                self.close_top(out);
            }
        }
        while self.lists.len() < level + 1 {
            // a level the document skipped (an indented item under a
            // paragraph) still needs its own container
            let open_kind = if self.lists.len() == level {
                kind
            } else {
                ListKind::Bullet
            };
            out.push_str(match open_kind {
                ListKind::Ordered => "<ol>\n",
                ListKind::Bullet => "<ul>\n",
            });
            self.lists.push((open_kind, false));
        }
        out.push_str("<li>");
        self.lists[level].1 = true;
    }

    fn close_top(&mut self, out: &mut String) {
        if let Some((kind, open)) = self.lists.pop() {
            if open {
                out.push_str("</li>\n");
            }
            out.push_str(match kind {
                ListKind::Ordered => "</ol>\n",
                ListKind::Bullet => "</ul>\n",
            });
        }
    }

    fn finish(&mut self, out: &mut String) {
        self.break_lists(out);
        self.sync_quotes(0, out);
    }

    /// A GFM table as one `<table>`: the header row from the block's first
    /// line, the body rows after the delimiter, and the delimiter's own
    /// alignment on each cell. The rows are the parser's, not a second split
    /// of the pipes, and every cell's text goes through `inline`, so emphasis,
    /// links and the escape boundary behave exactly as they do in prose.
    fn table(
        &mut self,
        document: &LiveDocument,
        text: &str,
        columns: &[TableAlign],
        rows: &[TableRow],
        out: &mut String,
    ) {
        // the table is its own block: nothing open above it can hold it
        self.break_lists(out);
        self.sync_quotes(0, out);
        out.push_str("<table>\n");
        for (index, row) in rows.iter().enumerate() {
            let header = index == 0;
            let cell = if header { "th" } else { "td" };
            out.push_str("<tr>");
            // the parser guarantees a header line's cell count matches the
            // delimiter's; a body row may be short or long, so the columns
            // decide how many cells the row draws
            for (column, alignment) in columns.iter().enumerate() {
                let align = match alignment {
                    TableAlign::Left => "left",
                    TableAlign::Center => "center",
                    TableAlign::Right => "right",
                };
                let body = self.cell(document, text, row, column);
                let _ = write!(out, "<{cell} style=\"text-align:{align}\">{body}</{cell}>");
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>\n");
    }

    /// One table cell's rendered content, trimmed of the padding the pipes
    /// leave behind. The parser re-parsed each cell as its own inline run and
    /// hung those spans and objects on the row's line, so the cell renders
    /// through the same `inline` walk prose does — emphasis and links inside a
    /// cell behave exactly as they do in a paragraph.
    fn cell(&self, document: &LiveDocument, text: &str, row: &TableRow, column: usize) -> String {
        let Some(range) = row.cells.get(column) else {
            return String::new();
        };
        let Some(line) = document.lines.get(row.line) else {
            return String::new();
        };
        let raw = &text[range.clone()];
        let start = range.start + (raw.len() - raw.trim_start().len());
        let end = range.end.saturating_sub(raw.len() - raw.trim_end().len());
        if start >= end {
            return String::new();
        }
        self.inline(text, line, start, end).trim().to_string()
    }

    /// One line's inline content between `start` and `end`: atomic objects
    /// (links, wikilinks, images) render whole, the spans between them carry
    /// the emphasis and the escaping.
    fn inline(&self, text: &str, line: &LiveLine, start: usize, end: usize) -> String {
        let mut html = String::new();
        let start = start.max(line.range.start).min(line.range.end);
        let end = end.max(start).min(line.range.end);
        let objects: Vec<_> = line
            .objects
            .iter()
            .filter(|object| object.range.start >= start && object.range.end <= end)
            .collect();
        let mut cursor = start;
        for object in objects {
            html.push_str(&render_spans(line, text, cursor, object.range.start));
            match &object.kind {
                InlineObjectKind::Link { url } => {
                    let label = render_label(line, text, object.range.clone());
                    let shown = if label.trim().is_empty() {
                        escape(url)
                    } else {
                        label
                    };
                    match safe_href(url) {
                        // only a destination the reader could open as a page:
                        // `javascript:`/`data:`/`vbscript:` are text, not links
                        Some(href) => {
                            let _ = write!(html, "<a href=\"{}\">{shown}</a>", escape(&href));
                        }
                        // a neutralized link keeps its words but not a live
                        // anchor: `href="#"` would still read as a link the
                        // user can press, and there is nowhere to go
                        None => {
                            let _ = write!(html, "<span class=\"link-off\">{shown}</span>");
                        }
                    }
                }
                InlineObjectKind::WikiLink { .. } => {
                    let label = render_label(line, text, object.range.clone());
                    let _ = write!(html, "<span class=\"wikilink\">{label}</span>");
                }
                InlineObjectKind::Image { src, .. } => {
                    let alt = render_label(line, text, object.range.clone());
                    // the self-contained contract wins over the picture: an
                    // `<img src>` is fetched when the page opens, so a remote
                    // URL is a beacon and a local one is a path that means
                    // nothing outside this machine. A data URI already is the
                    // image, so it travels; everything else is its alt text.
                    if is_data_image(src) {
                        let _ = write!(
                            html,
                            "<img src=\"{}\" alt=\"{}\">",
                            escape(src),
                            escape(&alt)
                        );
                    } else {
                        // no `title` either: the URL is what would have been
                        // fetched, and the page has nothing to say about a
                        // picture it cannot show
                        let _ = write!(
                            html,
                            "<span class=\"image-off\">{}</span>",
                            if alt.trim().is_empty() {
                                "image".to_string()
                            } else {
                                alt
                            }
                        );
                    }
                }
            }
            cursor = object.range.end;
        }
        html.push_str(&render_spans(line, text, cursor, end));
        html
    }
}

/// An object's visible label: its `LinkText`, or the `WikiLink` span, with the
/// emphasis around it. Empty when the construct carries no label text.
fn render_label(line: &LiveLine, text: &str, range: std::ops::Range<usize>) -> String {
    let mut label = String::new();
    for span in &line.spans {
        if span.range.start >= range.start
            && span.range.end <= range.end
            && matches!(
                span.kind,
                MarkdownLiveKind::LinkText | MarkdownLiveKind::WikiLink
            )
            && span.range.start < span.range.end
        {
            label.push_str(&wrap(span.emphasis, escape(&text[span.range.clone()])));
        }
    }
    label
}

/// The spans between two byte offsets, escaped and styled.
fn render_spans(line: &LiveLine, text: &str, start: usize, end: usize) -> String {
    let mut html = String::new();
    for span in &line.spans {
        let from = span.range.start.max(start);
        let to = span.range.end.min(end);
        if from >= to {
            continue;
        }
        let body = escape(&text[from..to]);
        let rendered = match span.kind {
            // hidden source syntax: the live editor fades it, a document
            // never shows it
            MarkdownLiveKind::Marker
            | MarkdownLiveKind::Comment
            | MarkdownLiveKind::HeadingMarker
            | MarkdownLiveKind::ListMarker
            | MarkdownLiveKind::QuoteMarker
            | MarkdownLiveKind::CodeFence
            | MarkdownLiveKind::CodeBlock
            | MarkdownLiveKind::Embed
            | MarkdownLiveKind::HorizontalRule => continue,
            MarkdownLiveKind::InlineCode => format!("<code>{body}</code>"),
            MarkdownLiveKind::WikiLink => format!("<span class=\"wikilink\">{body}</span>"),
            MarkdownLiveKind::Tag => format!("<span class=\"tag\">{body}</span>"),
            MarkdownLiveKind::LinkUrl => {
                // the visible URL is a span too: a bare `javascript:` run is
                // still text, and only a real destination becomes an anchor
                let url = &text[from..to];
                match safe_href(url) {
                    Some(href) => format!("<a href=\"{}\">{}</a>", escape(&href), body),
                    None => format!("<span class=\"link-off\">{body}</span>"),
                }
            }
            MarkdownLiveKind::TaskOpen => "☐ ".to_string(),
            MarkdownLiveKind::TaskDone => "☑ ".to_string(),
            _ => body,
        };
        html.push_str(&wrap(span.emphasis, rendered));
    }
    html
}

/// The emphasis tags around a run, nesting `strong`, `em`, `s` and `mark`.
fn wrap(flags: InlineEmphasis, body: String) -> String {
    if flags == InlineEmphasis::default() {
        return body;
    }
    let mut open = String::new();
    let mut close = String::new();
    if flags.bold {
        open.push_str("<strong>");
        close.insert_str(0, "</strong>");
    }
    if flags.italic {
        open.push_str("<em>");
        close.insert_str(0, "</em>");
    }
    if flags.strike {
        open.push_str("<s>");
        close.insert_str(0, "</s>");
    }
    if flags.highlight {
        open.push_str("<mark>");
        close.insert_str(0, "</mark>");
    }
    format!("{open}{body}{close}")
}

/// The security boundary: every text node and every attribute value passes
/// through here, so a note holding markup reads as text.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// The `href` a note's link may carry into the exported page.
///
/// Escaping is not enough for a URL: `[x](javascript:alert(1))` is a valid
/// attribute value, and the browser runs it. A destination is allowed only
/// when it is one a reader can open as a page — an absolute `http:`/`https:`
/// URL, a `mailto:` address, or a relative path or `#anchor` that stays inside
/// the document. Everything else (`javascript:`, `data:`, `vbscript:`, a
/// `file:` path, a scheme with no letters…) has no href at all, and the
/// renderer prints its words as text.
///
/// The check is on the text the browser will see, not on a decoded form: a
/// scheme is compared after removing the ASCII tab/CR/LF a browser drops
/// anywhere in a URL and trimming the leading whitespace and control bytes it
/// ignores, case-insensitively, the way URL parsing does.
fn safe_href(url: &str) -> Option<String> {
    // URL parsing removes tab, LF and CR wherever they appear — including in
    // the middle of a scheme (`java\tscript:`), which is why trimming only
    // the ends is not enough.
    let stripped: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let trimmed = stripped.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    if trimmed.is_empty() {
        return None;
    }
    // Any other control character could be normalized differently by the
    // browser than by this check; refuse the destination instead of guessing.
    if trimmed.chars().any(char::is_control) {
        return None;
    }
    // a fragment or a relative path is the document's own business; a
    // protocol-relative `//host` is somebody else's, but it is still a page
    // address, not script, and it is resolved like the rest of the page
    if trimmed.starts_with('#') {
        return Some(trimmed.to_string());
    }
    if !has_scheme(trimmed) {
        // A colon before any `/`, `?` or `#` is the scheme position. A head
        // there that is not a valid scheme is not a relative path a browser
        // resolves predictably (it may strip or percent-encode the odd
        // character), so refuse it rather than export an anchor.
        if let Some((head, _)) = trimmed.split_once(':')
            && !head.contains(['/', '?', '#'])
        {
            return None;
        }
        return Some(trimmed.to_string());
    }
    let scheme = trimmed
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(scheme.as_str(), "http" | "https" | "mailto").then(|| trimmed.to_string())
}

/// Whether `url` starts with an explicit `scheme:` run. Letters, digits, `+`,
/// `-` and `.` are what RFC 3986 allows before the colon; a first colon after
/// a `/`, `?` or `#` is path punctuation, not a scheme.
fn has_scheme(url: &str) -> bool {
    let Some((head, _)) = url.split_once(':') else {
        return false;
    };
    !head.is_empty()
        && head
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Whether an image source is already the image itself, so writing it into
/// `src` fetches nothing: a `data:image/...` URI in the exported page.
fn is_data_image(src: &str) -> bool {
    let lowered = src.trim().to_ascii_lowercase();
    lowered.starts_with("data:image/") && lowered.contains(";base64,")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_export_is_a_standalone_escaped_document() {
        let note =
            "# Title\n\n<script>alert(1)</script>\n\n- [x] done\n\n```rust\nfn x() {}\n```\n";
        let html = to_html("Title", note);

        assert!(
            html.starts_with("<!doctype html>"),
            "a standalone document names its doctype"
        );
        assert!(html.contains("<meta charset=\"utf-8\">"));
        assert!(html.contains("<style>"), "the stylesheet travels inline");
        assert!(
            !html.contains("<script>alert(1)</script>"),
            "a note's markup must never become markup"
        );
        assert!(
            html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
            "the script text reads as text: {html}"
        );
        assert!(
            html.contains("<h1>Title</h1>"),
            "an ATX heading renders as h1: {html}"
        );
        assert!(
            html.contains("<pre><code class=\"language-rust\">fn x() {}</code></pre>"),
            "a fenced block lands inside pre/code: {html}"
        );
        assert!(
            html.contains("<span class=\"task\">☑</span>"),
            "a checked task renders its glyph: {html}"
        );
        assert!(
            !html.contains("http://") && !html.contains("https://"),
            "no font or stylesheet reference may leave the file"
        );
        assert!(html.ends_with("</body>\n</html>\n"));
    }

    #[test]
    fn html_export_survives_the_empty_and_frontmatter_only_note() {
        for note in ["", "---\ntitle: Only frontmatter\n---\n", "---\n"] {
            let html = to_html("Note", note);
            assert!(html.starts_with("<!doctype html>"), "{note:?}");
            assert!(html.contains("</article>"), "{note:?}");
            assert!(html.contains("</body>"), "{note:?}");
            assert!(html.contains("</html>"), "{note:?}");
            assert_eq!(
                html.matches("<blockquote>").count(),
                html.matches("</blockquote>").count(),
                "quotes close: {note:?}"
            );
            assert_eq!(
                html.matches("<ul>").count() + html.matches("<ol>").count(),
                html.matches("</ul>").count() + html.matches("</ol>").count(),
                "lists close: {note:?}"
            );
            assert_eq!(
                html.matches("<li>").count(),
                html.matches("</li>").count(),
                "items close: {note:?}"
            );
        }
        let frontmatter = to_html("Note", "---\ntitle: hidden\n---\n");
        assert!(
            frontmatter.contains("<!-- frontmatter"),
            "frontmatter travels as a comment: {frontmatter}"
        );
        assert!(
            !frontmatter.contains("<p>title:"),
            "frontmatter is not visible prose: {frontmatter}"
        );
    }

    #[test]
    fn the_sample_document_closes_every_container() {
        let note = "> a quote\n> > nested\n\n- one\n- two\n  - two point five\n\n1. first\n2. second\n\na paragraph\n\n    indent code\n\n[^1]: note text\n";
        let html = to_html("Sample", note);
        for tag in ["ul", "ol", "blockquote", "li"] {
            assert_eq!(
                html.matches(&format!("<{tag}>")).count(),
                html.matches(&format!("</{tag}>")).count(),
                "{tag} closes: {html}"
            );
        }
        assert!(html.contains("<pre><code>"), "indented code is a block");
    }

    /// A table is one block, not three paragraphs: the delimiter row is
    /// source syntax and must not reach the document, and the cells become a
    /// real `<table>` so the page reads the way the editor draws it.
    #[test]
    fn a_gfm_table_renders_as_a_table() {
        let html = to_html("Table", "| a | b |\n| --- | ---: |\n| 1 | 2 |\n");
        assert!(
            html.contains("<table>"),
            "a table block becomes a table: {html}"
        );
        assert!(
            !html.contains("| --- |"),
            "the delimiter row is syntax, never prose: {html}"
        );
        assert!(
            !html.contains("<p>| a | b |</p>"),
            "the rows are not paragraphs of pipes: {html}"
        );
        assert!(
            html.contains(">a</th>") && html.contains(">1</td>"),
            "the header and the body cell land in their own cells: {html}"
        );
        assert!(
            html.contains("<th style=\"text-align:right\">b</th>"),
            "the delimiter's alignment travels: {html}"
        );
    }

    /// A table inside a blockquote still closes its containers in order.
    #[test]
    fn a_quoted_table_closes_its_blockquote() {
        let html = to_html("Q", "> | a | b |\n> | --- | --- |\n> | 1 | 2 |\n");
        assert!(html.contains("</blockquote>"), "the quote closes: {html}");
        assert_eq!(
            html.matches("<blockquote>").count(),
            html.matches("</blockquote>").count()
        );
    }

    /// Stepping out of a quoted list into a top-level list must close the
    /// item and the list *before* the blockquote, or the document nests a
    /// `</blockquote>` inside an `<li>` and the second list renders outside
    /// its own container.
    #[test]
    fn leaving_a_quoted_list_closes_the_list_before_the_quote() {
        let html = to_html("Lists", "> - a\n\n- b\n");
        let close_quote = html.find("</blockquote>").expect("the quote closes");
        assert!(
            html.find("</li>").is_some_and(|at| at < close_quote),
            "the quoted item closes before its quote: {html}"
        );
        assert!(
            html.find("</ul>").is_some_and(|at| at < close_quote),
            "the quoted list closes before its quote: {html}"
        );
        assert_eq!(
            html.matches("<ul>").count(),
            html.matches("</ul>").count(),
            "every list closes: {html}"
        );
        assert_eq!(
            html.matches("<li>").count(),
            html.matches("</li>").count(),
            "every item closes: {html}"
        );
    }

    /// Escaping is not the link boundary: `javascript:` is a perfectly valid
    /// attribute value, so a note carrying one used to export a live script
    /// link. Only a destination a reader can open as a page survives.
    #[test]
    fn a_link_scheme_that_is_not_a_page_is_neutralized() {
        for note in [
            "[x](javascript:alert(1))\n",
            "[x](JavaScript:alert(1))\n",
            "[x](  javascript:alert(1))\n",
            "[x](data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==)\n",
            "[x](vbscript:msgbox(1))\n",
        ] {
            let html = to_html("Hostile", note);
            assert!(
                !html.contains("href=\"javascript:") && !html.contains("href=\"JavaScript:"),
                "no live script link may leave the export: {html}"
            );
            assert!(
                !html.contains("href=\"data:") && !html.contains("href=\"vbscript:"),
                "no non-page scheme may leave the export: {html}"
            );
            // the words stay, as text: the reader sees what the note said
            assert!(
                html.contains("<span class=\"link-off\">x</span>"),
                "the neutralized link keeps its label: {html}"
            );
        }
    }

    /// A browser drops ASCII tab/CR/LF anywhere in a URL before it parses
    /// the scheme, so `<java\tscript:...>` is a live script link to it. The
    /// autolink parser accepts the form; the export must not.
    #[test]
    fn a_scheme_split_by_whitespace_control_bytes_is_neutralized() {
        for url in [
            "java\tscript://%0aalert(1)",
            "java\nscript://%0aalert(1)",
            "java\rscript://%0aalert(1)",
        ] {
            assert_eq!(safe_href(url), None, "{url:?} must not be a page address");
        }
        let html = to_html("Hostile", "<java\tscript://%0aalert(1)>\n");
        assert!(
            !html.contains("<a ") && !html.contains("href="),
            "the split scheme must not become an anchor: {html}"
        );
        assert!(
            html.contains("class=\"link-off\""),
            "its words stay as text: {html}"
        );
    }

    /// A page address is the point of a link, so the allowed schemes and a
    /// relative path still become real anchors.
    #[test]
    fn a_page_link_survives_as_an_anchor() {
        let html = to_html(
            "Links",
            "[a](https://example.com/x?q=1) [b](http://example.com) [c](mailto:a@b.c) \
             [d](notes/other.md) [e](#section)\n",
        );
        for href in [
            "https://example.com/x?q=1",
            "http://example.com",
            "mailto:a@b.c",
            "notes/other.md",
            "#section",
        ] {
            assert!(
                html.contains(&format!("<a href=\"{href}\">")),
                "{href} is a page address and stays a link: {html}"
            );
        }
        assert!(
            !html.contains("class=\"link-off\""),
            "nothing here needed neutralizing: {html}"
        );
    }

    /// An `<img src>` is a fetch the moment the page opens, which the
    /// self-contained contract forbids. A remote image is its alt text; a data
    /// URI is already the image and travels.
    #[test]
    fn an_image_is_never_fetched_from_a_url() {
        let remote = to_html("Remote", "![a tracker](https://example.com/pixel.png)\n");
        assert!(
            !remote.contains("<img"),
            "a remote image must not be fetched by the exported page: {remote}"
        );
        assert!(
            !remote.contains("src=") && !remote.contains("https://example.com/pixel.png"),
            "no remote URL reaches the page at all: {remote}"
        );
        assert!(
            remote.contains("a tracker"),
            "the alt text is what the page shows: {remote}"
        );

        let local = to_html("Local", "![a shot](assets/paste.png)\n");
        assert!(
            !local.contains("<img"),
            "a local path means nothing outside this machine: {local}"
        );
        assert!(local.contains("a shot"), "its alt text stands in: {local}");

        let inline = to_html("Inline", "![dot](data:image/png;base64,iVBORw0KGgo=)\n");
        assert!(
            inline.contains("<img src=\"data:image/png;base64,iVBORw0KGgo=\""),
            "a data URI is the image itself, so it is not a fetch: {inline}"
        );
        assert!(
            inline.contains("alt=\"dot\""),
            "the alt text travels with it: {inline}"
        );
    }

    /// A bare URL is a `LinkUrl` span, not just a link object: the span path
    /// writes its own anchor and needs the same boundary.
    #[test]
    fn a_scheme_less_destination_is_still_no_script() {
        // `www.` is normalized to https by the parser and must stay callable
        let html = to_html("Bare", "see www.example.com and https://example.com\n");
        assert!(
            html.contains("<a href=\"https://www.example.com\">"),
            "a bare www address is a page address: {html}"
        );
        // a colon that is path punctuation, not a scheme
        let path = to_html("Path", "[x](notes/a:b.md)\n");
        assert!(
            path.contains("<a href=\"notes/a:b.md\">"),
            "a colon inside a relative path is not a scheme: {path}"
        );
    }
}
