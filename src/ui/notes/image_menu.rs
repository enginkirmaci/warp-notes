//! The app-owned context menu for a rendered local image in the live editor.
//!
//! The kit's editable editor menu has no host hook, so the page intercepts a
//! right press over a rendered local image—block or inline, unrevealed or
//! source-revealed—on `#notes-live` before the kit's own menu opens. Every
//! other press falls through to the kit untouched.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, ImgResourceLoader, MouseButton, Pixels, Point, Resource, Window,
    anchored, div, point, px,
};
use warpui_kit_markdown::live::{InlineObjectKind, LiveLineKind};
use warpui_kit_markdown::parse_document;

use super::dialogs::menu_item;
use super::{NotesPage, NoticeKind};

const MARGIN_X_EM: f32 = 1.5;

/// The image menu's model: the open note, the editor state it was opened over,
/// the image's exact Markdown source slice and local path, and its anchor.
#[derive(Clone, Debug)]
pub(super) struct ImageMenu {
    pub(super) note: PathBuf,
    pub(super) tab: usize,
    pub(super) revision: u64,
    pub(super) range: Range<usize>,
    pub(super) selection: Range<usize>,
    pub(super) markdown: String,
    pub(super) path: Option<PathBuf>,
    pub(super) x: f32,
    pub(super) y: f32,
}

/// Resolves a local Markdown image source the way the kit's image store does:
/// beside the note, in its `assets` folder, or under the note store's root.
pub(super) fn resolve_image_path(
    note_path: &Path,
    src: &str,
    asset_root: Option<&Path>,
) -> Option<PathBuf> {
    if src.starts_with("http://") || src.starts_with("https://") {
        return None;
    }
    let decoded = percent_decode(src);
    let plain = Path::new(&decoded);
    let candidates = if plain.is_absolute() {
        vec![plain.to_path_buf()]
    } else {
        let note_dir = note_path.parent()?;
        let mut candidates = Vec::new();
        for root in [Some(note_dir), asset_root].into_iter().flatten() {
            for path in [root.join(plain), root.join("assets").join(plain)] {
                if !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }
        candidates
    };
    candidates.into_iter().find(|path| path.is_file())
}

fn percent_decode(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut ix = 0;
    while ix < bytes.len() {
        let escape = (bytes[ix] == b'%')
            .then(|| src.get(ix + 1..ix + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escape {
            Some(byte) => {
                out.push(byte);
                ix += 3;
            }
            None => {
                out.push(bytes[ix]);
                ix += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

/// The image scale request: `![alt|60](src)` or `![alt|60x40](src)`.
fn requested_size(
    natural_w: f32,
    natural_h: f32,
    want_w: Option<u32>,
    want_h: Option<u32>,
) -> (f32, f32) {
    let aspect = if natural_w > 0. {
        natural_h / natural_w
    } else {
        1.
    };
    match (want_w, want_h) {
        (Some(w), Some(h)) => (w as f32, h as f32),
        (Some(w), None) => (w as f32, w as f32 * aspect),
        _ => (natural_w, natural_h),
    }
}

fn fit_width(width: f32, height: f32, room: f32) -> (f32, f32) {
    if width > room && room > 0. {
        (room, height * room / width)
    } else {
        (width, height)
    }
}

/// Whether the selection touches `range` both ends inclusive, the kit's
/// `Reveal::touches` rule.
fn selection_touches(selection: &Range<usize>, range: &Range<usize>) -> bool {
    selection.start <= range.end && selection.end >= range.start
}

/// A rendered image's window rectangle.
struct ObjectRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl ObjectRect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

/// The shared image rectangle: a block image sits in the column below its
/// source line when revealed, while an inline image sits on its row's bottom
/// edge and moves right of its revealed source.
fn object_rect(
    bounds: Bounds<Pixels>,
    column_left: f32,
    block: bool,
    revealed: bool,
    fitted: (f32, f32),
) -> ObjectRect {
    let bounds_x = bounds.origin.x.as_f32();
    let bounds_y = bounds.origin.y.as_f32();
    let bounds_w = bounds.size.width.as_f32();
    let bounds_h = bounds.size.height.as_f32();
    let (width, height) = fitted;
    if block {
        ObjectRect {
            x: column_left,
            y: if revealed {
                bounds_y + bounds_h
            } else {
                bounds_y
            },
            width,
            height,
        }
    } else {
        let (x, width) = if revealed {
            (bounds_x + bounds_w, width)
        } else {
            (bounds_x, bounds_w)
        };
        ObjectRect {
            x,
            y: bounds_y + bounds_h - height,
            width,
            height,
        }
    }
}

impl NotesPage {
    /// The rendered image under `position`, if it points at a readable local
    /// file.
    pub(super) fn image_target_at(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ImageMenu> {
        let note = self.open_note.clone()?;
        let live = self.live_bounds.get()?;
        let (revision, text, selection, focused) = {
            let editor = self.editor.read(cx);
            (
                editor.revision(),
                editor.value(),
                editor.selected_range(),
                editor.focus_handle().is_focused(window),
            )
        };
        let source = text.as_ref();
        let doc = parse_document(source);
        let em = crate::theme::font_note();
        let width = live.size.width.as_f32();
        let column_width = (width - MARGIN_X_EM * em * 2.).max(em * 4.);
        let column_x = ((width - column_width) / 2.).max(0.);
        let left = live.origin.x.as_f32() + column_x;
        let x = position.x.as_f32();
        let y = position.y.as_f32();
        for line in &doc.lines {
            let Some(body) = source.get(line.range.clone()) else {
                continue;
            };
            let trimmed = body.trim();
            let whole = (!trimmed.is_empty()).then(|| {
                let start = line.range.start + (body.len() - body.trim_start().len());
                start..start + trimmed.len()
            });
            for object in &line.objects {
                let InlineObjectKind::Image {
                    src,
                    width: want_w,
                    height: want_h,
                } = &object.kind
                else {
                    continue;
                };
                let block = matches!(line.kind, LiveLineKind::Paragraph)
                    && whole.as_ref() == Some(&object.range);
                let Some(path) = resolve_image_path(&note, src, Some(self.store_root.as_path()))
                else {
                    continue;
                };
                let resource: Resource = Resource::Path(path.clone().into());
                // the kit's layout already registered the asset through
                // `use_asset`; an event handler reads the same cache entry with
                // `get_asset` because `use_asset` is paint-phase only in this
                // gpui rev.
                let Some(Ok(image)) = window.get_asset::<ImgResourceLoader>(&resource, cx) else {
                    continue;
                };
                let natural = image.size(0);
                let (w, h) = requested_size(
                    natural.width.0 as f32,
                    natural.height.0 as f32,
                    *want_w,
                    *want_h,
                );
                let fitted = fit_width(w, h, column_width);
                let reveal_range = if block { &line.range } else { &object.range };
                let revealed = focused && selection_touches(&selection, reveal_range);
                let Some(bounds) = self.editor.read(cx).range_to_bounds(&object.range) else {
                    continue;
                };
                let rect = object_rect(bounds, left, block, revealed, fitted);
                if rect.contains(x, y) {
                    let markdown = source.get(object.range.clone())?.to_string();
                    return Some(ImageMenu {
                        note,
                        tab: self.active_tab,
                        revision,
                        range: object.range.clone(),
                        selection,
                        markdown,
                        path: Some(path),
                        x,
                        y,
                    });
                }
            }
        }
        None
    }

    /// Opens the image menu at the pointer without taking the keyboard from
    /// the editor, clearing every other popover and menu.
    pub(super) fn open_image_menu(
        &mut self,
        menu: ImageMenu,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.image_menu = Some(menu);
        self.row_menu = None;
        self.template_menu = None;
        self.create_menu = None;
        self.tab_menu = None;
        self.insert_menu = None;
        cx.notify();
    }

    /// Keeps the menu only while the section, note, tab, editor state
    /// (revision and selection) and source slice it was opened over still
    /// match.
    pub(super) fn image_menu_current(&self, menu: &ImageMenu, cx: &Context<Self>) -> bool {
        if self.section != super::Section::Notes
            || self.open_note.as_ref() != Some(&menu.note)
            || self.active_tab != menu.tab
        {
            return false;
        }
        let editor = self.editor.read(cx);
        if editor.revision() != menu.revision || editor.selected_range() != menu.selection {
            return false;
        }
        let value = editor.value();
        value.as_ref().get(menu.range.clone()) == Some(menu.markdown.as_str())
    }

    /// Closes the image menu and puts the keyboard back in the open note.
    pub(super) fn close_image_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_menu.take().is_none() {
            return;
        }
        if self.open_note.is_some() {
            self.editor.update(cx, |state, cx| state.focus(window, cx));
        } else {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }

    /// Copies the stored image file's own bytes and format as an image entry.
    pub(super) fn copy_menu_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.image_menu.clone() else {
            return;
        };
        let outcome = match menu.path.as_ref() {
            Some(path) => match std::fs::read(path) {
                Ok(bytes) => match crate::image_clipboard::format_for_path(path) {
                    Some(format) => {
                        crate::image_clipboard::write_image(cx, bytes, format);
                        Ok(())
                    }
                    None => Err("unsupported image format".to_string()),
                },
                Err(err) => Err(format!("could not read image: {err}")),
            },
            None => Err("no local image file".to_string()),
        };
        self.close_image_menu(window, cx);
        match outcome {
            Ok(()) => self.notice(cx, NoticeKind::Info, "copied image"),
            Err(reason) => self.notice(
                cx,
                NoticeKind::Error,
                &format!("image copy failed: {reason}"),
            ),
        }
    }

    /// Copies the image object's exact Markdown source slice without reading
    /// the file, then closes the menu.
    pub(super) fn copy_menu_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.image_menu.clone() else {
            return;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(menu.markdown));
        self.close_image_menu(window, cx);
        self.notice(cx, NoticeKind::Info, "copied as Markdown");
    }

    /// The image menu's popover over a full-window scrim that closes it on an
    /// outside press. The editor keeps the keyboard while it is up.
    pub(super) fn render_image_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: ImageMenu,
    ) -> AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let mut card = warpui_kit_core::controls::popover_card()
            .id("image-menu")
            .debug_selector(|| "image-menu".into())
            .w(px(crate::theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        if menu.path.is_some() {
            card = card.child(menu_item(
                "image-menu-copy-image",
                "Copy as image",
                None,
                cx.listener(|this, _, window, cx| {
                    this.copy_menu_image(window, cx);
                }),
            ));
        }
        let card = card.child(menu_item(
            "image-menu-copy-markdown",
            "Copy as Markdown",
            None,
            cx.listener(|this, _, window, cx| {
                this.copy_menu_markdown(window, cx);
            }),
        ));
        div()
            .id("image-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_image_menu(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| this.close_image_menu(window, cx)),
            )
            .child(
                anchored()
                    .anchor(gpui::Anchor::TopLeft)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "warpnotes-image-menu-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        dir
    }

    #[test]
    fn a_source_resolves_beside_the_note_or_in_its_assets_folder() {
        let dir = scratch_dir("resolve");
        let note = dir.join("note.md");
        std::fs::write(&note, "").unwrap();
        std::fs::write(dir.join("plain.png"), b"x").unwrap();
        std::fs::write(dir.join("assets/shot image.png"), b"x").unwrap();

        assert_eq!(
            resolve_image_path(&note, "plain.png", None),
            Some(dir.join("plain.png"))
        );
        assert_eq!(
            resolve_image_path(&note, "assets/shot%20image.png", None),
            Some(dir.join("assets/shot image.png"))
        );
        assert_eq!(
            resolve_image_path(&note, "shot%20image.png", None),
            Some(dir.join("assets/shot image.png"))
        );
        assert_eq!(
            resolve_image_path(&note, dir.join("plain.png").to_str().unwrap(), None),
            Some(dir.join("plain.png"))
        );
        assert_eq!(
            resolve_image_path(&note, "https://example.com/a.png", None),
            None
        );
        assert_eq!(
            resolve_image_path(&note, "http://example.com/a.png", None),
            None
        );
        assert_eq!(resolve_image_path(&note, "missing.png", None), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_note_below_a_subfolder_resolves_an_attachment_at_the_store_root() {
        let store = scratch_dir("vault-root");
        let note_dir = store.join("projects").join("warp-station");
        std::fs::create_dir_all(&note_dir).unwrap();
        let note = note_dir.join("To Do.md");
        std::fs::write(&note, "").unwrap();
        let image = store.join("Pasted image 20261222145909.jpg");
        std::fs::write(&image, b"x").unwrap();

        assert_eq!(
            resolve_image_path(&note, "Pasted image 20261222145909.jpg", Some(&store)),
            Some(image)
        );

        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    fn requested_and_fitted_sizes_follow_the_kit_rules() {
        assert_eq!(requested_size(240., 120., None, None), (240., 120.));
        assert_eq!(requested_size(240., 120., Some(60), None), (60., 30.));
        assert_eq!(requested_size(240., 120., Some(60), Some(10)), (60., 10.));
        assert_eq!(fit_width(240., 120., 500.), (240., 120.));
        assert_eq!(fit_width(1000., 500., 500.), (500., 250.));
    }

    #[test]
    fn selection_touches_matches_the_reveal_rule() {
        assert!(selection_touches(&(10..10), &(10..20)));
        assert!(selection_touches(&(20..20), &(10..20)));
        assert!(selection_touches(&(5..25), &(10..20)));
        assert!(!selection_touches(&(9..9), &(10..20)));
        assert!(!selection_touches(&(21..21), &(10..20)));
    }

    #[test]
    fn object_rects_bottom_align_inline_images_and_offset_revealed_blocks() {
        use gpui::size;

        // an inline image on a row whose text box is 24 tall with rows wrapping
        // 40 tall: bottom-aligned to the row's bottom (54), not the text top
        let inline_bounds = Bounds::new(point(px(10.), px(30.)), size(px(60.), px(24.)));
        let inline = object_rect(inline_bounds, 4., false, false, (80., 40.));
        assert_eq!(
            (inline.x, inline.y, inline.width, inline.height),
            (10., 14., 60., 40.)
        );

        // with its source revealed the image starts to the right of the source
        // and takes its fitted width
        let revealed_inline = object_rect(inline_bounds, 4., false, true, (80., 40.));
        assert_eq!(
            (
                revealed_inline.x,
                revealed_inline.y,
                revealed_inline.width,
                revealed_inline.height
            ),
            (70., 14., 80., 40.)
        );

        let block_bounds = Bounds::new(point(px(4.), px(20.)), size(px(1.), px(24.)));
        let unrevealed_block = object_rect(block_bounds, 4., true, false, (160., 120.));
        assert_eq!(
            (
                unrevealed_block.x,
                unrevealed_block.y,
                unrevealed_block.width,
                unrevealed_block.height
            ),
            (4., 20., 160., 120.)
        );
        let revealed_block = object_rect(block_bounds, 4., true, true, (160., 120.));
        assert_eq!(
            (
                revealed_block.x,
                revealed_block.y,
                revealed_block.width,
                revealed_block.height
            ),
            (4., 44., 160., 120.)
        );
    }
}
