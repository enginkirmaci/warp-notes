//! The app-owned context menu for a rendered local image in the live editor.
//!
//! The kit's editable editor menu has no host hook, so the page intercepts a
//! right press over a rendered block image on `#notes-live` before the kit's
//! own menu opens. Every other press falls through to the kit untouched.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ImgResourceLoader, MouseButton, Pixels, Point, Resource, Window, anchored,
    div, point, px,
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
    pub(super) revision: u64,
    pub(super) range: Range<usize>,
    pub(super) markdown: String,
    pub(super) path: PathBuf,
    pub(super) x: f32,
    pub(super) y: f32,
}

/// Resolves a local Markdown image source the way the kit's image store does.
pub(super) fn resolve_image_path(note_path: &Path, src: &str) -> Option<PathBuf> {
    if src.starts_with("http://") || src.starts_with("https://") {
        return None;
    }
    let decoded = percent_decode(src);
    let plain = Path::new(&decoded);
    let candidates = if plain.is_absolute() {
        vec![plain.to_path_buf()]
    } else {
        let note_dir = note_path.parent()?;
        vec![note_dir.join(plain), note_dir.join("assets").join(plain)]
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

impl NotesPage {
    /// The block image under `position`, if it is rendered and points at a
    /// readable local file.
    pub(super) fn image_target_at(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ImageMenu> {
        let note = self.open_note.clone()?;
        let live = self.live_bounds.get()?;
        let (revision, text) = {
            let editor = self.editor.read(cx);
            (editor.revision(), editor.value())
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
            if !matches!(line.kind, LiveLineKind::Paragraph) {
                continue;
            }
            let Some(body) = source.get(line.range.clone()) else {
                continue;
            };
            let trimmed = body.trim();
            if trimmed.is_empty() {
                continue;
            }
            let start = line.range.start + (body.len() - body.trim_start().len());
            let whole = start..start + trimmed.len();
            let Some(object) = line.objects.iter().find(|object| {
                object.range == whole && matches!(&object.kind, InlineObjectKind::Image { .. })
            }) else {
                continue;
            };
            let InlineObjectKind::Image {
                src,
                width: want_w,
                height: want_h,
            } = &object.kind
            else {
                continue;
            };
            let Some(path) = resolve_image_path(&note, src) else {
                continue;
            };
            let resource: Resource = Resource::Path(path.clone().into());
            // the kit's layout already registered the asset through `use_asset`;
            // an event handler reads the same cache entry with `get_asset`
            // because `use_asset` is paint-phase only in this gpui rev.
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
            let (w, h) = fit_width(w, h, column_width);
            let Some(top) = self
                .editor
                .read(cx)
                .range_to_bounds(&(line.range.start..line.range.start))
            else {
                continue;
            };
            let top = top.origin.y.as_f32();
            if x >= left && x <= left + w && y >= top && y <= top + h {
                let markdown = source.get(object.range.clone())?.to_string();
                return Some(ImageMenu {
                    note,
                    revision,
                    range: object.range.clone(),
                    markdown,
                    path,
                    x,
                    y,
                });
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

    /// Keeps the menu only while the note, revision and source slice it was
    /// opened over still match.
    pub(super) fn image_menu_current(&self, menu: &ImageMenu, cx: &Context<Self>) -> bool {
        if self.section != super::Section::Notes || self.open_note.as_ref() != Some(&menu.note) {
            return false;
        }
        let editor = self.editor.read(cx);
        if editor.revision() != menu.revision {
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
        let outcome = match std::fs::read(&menu.path) {
            Ok(bytes) => match crate::image_clipboard::format_for_path(&menu.path) {
                Some(format) => {
                    crate::image_clipboard::write_image(cx, bytes, format);
                    Ok(())
                }
                None => Err("unsupported image format".to_string()),
            },
            Err(err) => Err(format!("could not read image: {err}")),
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

    /// The image menu's popover over a full-window scrim that closes it on an
    /// outside press. The editor keeps the keyboard while it is up.
    pub(super) fn render_image_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: ImageMenu,
    ) -> AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let card = warpui_kit_core::controls::popover_card()
            .id("image-menu")
            .debug_selector(|| "image-menu".into())
            .w(px(crate::theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "image-menu-copy-image",
                "Copy as image",
                None,
                cx.listener(|this, _, window, cx| {
                    this.copy_menu_image(window, cx);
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
            resolve_image_path(&note, "plain.png"),
            Some(dir.join("plain.png"))
        );
        assert_eq!(
            resolve_image_path(&note, "assets/shot%20image.png"),
            Some(dir.join("assets/shot image.png"))
        );
        assert_eq!(
            resolve_image_path(&note, "shot%20image.png"),
            Some(dir.join("assets/shot image.png"))
        );
        assert_eq!(
            resolve_image_path(&note, dir.join("plain.png").to_str().unwrap()),
            Some(dir.join("plain.png"))
        );
        assert_eq!(resolve_image_path(&note, "https://example.com/a.png"), None);
        assert_eq!(resolve_image_path(&note, "http://example.com/a.png"), None);
        assert_eq!(resolve_image_path(&note, "missing.png"), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requested_and_fitted_sizes_follow_the_kit_rules() {
        assert_eq!(requested_size(240., 120., None, None), (240., 120.));
        assert_eq!(requested_size(240., 120., Some(60), None), (60., 30.));
        assert_eq!(requested_size(240., 120., Some(60), Some(10)), (60., 10.));
        assert_eq!(fit_width(240., 120., 500.), (240., 120.));
        assert_eq!(fit_width(1000., 500., 500.), (500., 250.));
    }
}
