//! The asset preview card: a supported image file opened from the tree, with
//! copy/open verbs and no live note buffer behind it.

use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{App, ClipboardItem, Context, FontWeight, MouseButton, Window, div, img, px};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use warpui_kit_core::shell;

use super::util::store_relative;
use super::{NotesPage, NoticeKind};

/// One asset open in the preview card. Its decoded image is built once when
/// the card opens and kept until it closes.
#[derive(Clone)]
pub(super) struct AssetPreview {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) relative: String,
    pub(super) image: Option<Arc<gpui::RenderImage>>,
    pub(super) error: Option<String>,
}

/// A destination path as a Markdown image/link target: `/` separators on
/// every platform and every character outside the URL-unreserved set
/// percent-encoded, so spaces, `(`, `)`, `#`, `%` and friends stay part of
/// one destination.
pub(super) fn markdown_destination(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        match ch {
            '/' | '-' | '.' | '_' | '~' => out.push(ch),
            c if c.is_ascii_alphanumeric() => out.push(c),
            other => {
                let mut buf = [0u8; 4];
                for byte in other.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
        }
    }
    out
}

/// The Copy as Markdown payload for an asset: `![<stem>](<store-relative>)`.
pub(super) fn asset_markdown_reference(store_root: &Path, path: &Path) -> String {
    let relative = store_relative(store_root, path);
    let destination = markdown_destination(&relative);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| relative.clone());
    format!("![{stem}]({destination})")
}

/// Decodes the preview image up front so the first card frame already knows
/// the image's real size; every supported format is read, and a corrupt or
/// unreadable file explains itself in the card instead of drawing a silent
/// broken image.
fn load_preview_image(path: &Path, cx: &App) -> Result<Arc<gpui::RenderImage>, String> {
    let bytes = match std::fs::read(path) {
        Err(err) => return Err(format!("Could not read the image: {err}")),
        Ok(bytes) => bytes,
    };
    if bytes.is_empty() {
        return Err("Could not read the image: the file is empty".into());
    }
    match crate::image_clipboard::format_for_path(path) {
        Some(gpui::ImageFormat::Svg) => cx
            .svg_renderer()
            .render_single_frame(&bytes, 1.0)
            .map_err(|err| format!("Could not decode the image: {err}")),
        Some(_) => warpui_kit_core::decode_png_render(&bytes).ok_or_else(|| {
            "Could not decode the image: the file cannot be decoded as an image".to_string()
        }),
        None => Err("Could not decode the image: unsupported image format".into()),
    }
}

impl NotesPage {
    /// Opens the asset preview card without touching any note state: no open
    /// note, tab strip, history or dirty buffer moves.
    pub(super) fn open_asset_preview(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.row_menu = None;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        let relative = store_relative(&self.store_root, &path);
        let (image, error) = match load_preview_image(&path, cx) {
            Ok(image) => (Some(image), None),
            Err(message) => (None, Some(message)),
        };
        if let Some(message) = &error {
            self.notice(cx, NoticeKind::Error, message);
        }
        self.asset_preview = Some(AssetPreview {
            path,
            name,
            relative,
            image,
            error,
        });
        window.focus(&self.asset_preview_focus, cx);
        cx.notify();
    }

    pub(super) fn close_asset_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asset_preview.take().is_none() {
            return;
        }
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// Copies the asset's own bytes and inferred format as one image entry.
    /// Success and failure both keep the card open for the next verb.
    pub(super) fn copy_asset_image(&mut self, path: &Path, cx: &mut Context<Self>) {
        let outcome = match crate::image_clipboard::format_for_path(path) {
            Some(format) => match std::fs::read(path) {
                Ok(bytes) => {
                    crate::image_clipboard::write_image(cx, bytes, format);
                    Ok(())
                }
                Err(err) => Err(format!("could not read image: {err}")),
            },
            None => Err("unsupported image format".to_string()),
        };
        match outcome {
            Ok(()) => self.notice(cx, NoticeKind::Info, "copied image"),
            Err(reason) => self.notice(
                cx,
                NoticeKind::Error,
                &format!("image copy failed: {reason}"),
            ),
        }
        cx.notify();
    }

    pub(super) fn copy_asset_markdown(&mut self, path: &Path, cx: &mut Context<Self>) {
        let markdown = asset_markdown_reference(&self.store_root, path);
        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
        self.notice(cx, NoticeKind::Info, "copied as Markdown");
        cx.notify();
    }

    pub(super) fn render_asset_preview(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(preview) = self.asset_preview.clone() else {
            return div().into_any_element();
        };
        let path = preview.path.clone();
        let name = preview.name.clone();
        let relative = preview.relative.clone();
        let error = preview.error.clone();
        let image = preview.image.clone();

        let preview_body = if let Some(image) = image {
            div()
                .id("asset-preview-image")
                .debug_selector(|| "asset-preview-image".into())
                .max_h(px(320.))
                .overflow_y_scroll()
                .child(
                    img(image)
                        .max_w(px(theme::TRASH_WIDTH - 40.))
                        .max_h(px(320.))
                        .object_fit(gpui::ObjectFit::Contain),
                )
                .into_any_element()
        } else {
            div()
                .id("asset-preview-error")
                .debug_selector(|| "asset-preview-error".into())
                .py_4()
                .text_size(px(theme::font_meta()))
                .text_color(theme::DANGER)
                .child(error.unwrap_or_else(|| "Could not show the image".to_string()))
                .into_any_element()
        };

        let card = shell::dialog_card()
            .id("asset-preview")
            .debug_selector(|| "asset-preview".into())
            .role(gpui::Role::Dialog)
            .track_focus(&self.asset_preview_focus)
            .occlude()
            .w(px(theme::TRASH_WIDTH))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_asset_preview(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(shell::dialog_header_element(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .debug_selector(|| "asset-preview-name".into())
                            .text_size(px(theme::font_brand()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .truncate()
                            .child(name),
                    ),
                warpui_kit_core::controls::quiet_close(
                    "asset-preview-close-btn",
                    "Close asset preview",
                )
                .debug_selector(|| "asset-preview-close".into())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_asset_preview(window, cx);
                })),
            ))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .debug_selector(|| "asset-preview-path".into())
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_muted())
                            .child(relative),
                    )
                    .child(preview_body),
            )
            .child(shell::dialog_footer(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(asset_action_button(
                        "asset-preview-copy-image",
                        "Copy image",
                        cx.listener({
                            let path = path.clone();
                            move |this, _, _, cx| {
                                this.copy_asset_image(&path, cx);
                            }
                        }),
                    ))
                    .child(asset_action_button(
                        "asset-preview-copy-markdown",
                        "Copy as Markdown",
                        cx.listener({
                            let path = path.clone();
                            move |this, _, _, cx| {
                                this.copy_asset_markdown(&path, cx);
                            }
                        }),
                    ))
                    .child(asset_action_button(
                        "asset-preview-copy-path",
                        "Copy path",
                        cx.listener({
                            let path = path.clone();
                            move |this, _, _, cx| {
                                this.copy_entry_path(&path, cx);
                            }
                        }),
                    ))
                    .child(asset_action_button(
                        "asset-preview-open-folder",
                        "Open folder",
                        cx.listener({
                            let path = path.clone();
                            move |this, _, _, cx| {
                                this.open_entry_folder(&path, false, cx);
                            }
                        }),
                    )),
            ));

        shell::dialog_scrim()
            .id("asset-preview-scrim")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_asset_preview(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }
}

fn asset_action_button(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .a11y_button(label)
        .cursor_pointer()
        .rounded(px(6.))
        .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
        .px_3()
        .flex()
        .items_center()
        .text_size(px(theme::font_control()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text())
        .border_1()
        .border_color(theme::line_strong())
        .bg(theme::panel())
        .hover(|style| style.bg(theme::raised()))
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{asset_markdown_reference, markdown_destination};
    use std::path::Path;

    #[test]
    fn asset_markdown_reference_uses_store_relative_slash_path_and_escaped_spaces() {
        let store = Path::new("/tmp/notes");
        let asset = store.join("projects/alpha/assets/my shot 1.png");
        assert_eq!(
            asset_markdown_reference(store, &asset),
            "![my shot 1](projects/alpha/assets/my%20shot%201.png)",
            "the destination is store-relative with forward slashes and encoded spaces"
        );
        let windows_like = "projects\\alpha\\assets\\shot.png";
        assert_eq!(
            markdown_destination(windows_like),
            "projects/alpha/assets/shot.png",
            "backslashes become forward slashes"
        );
    }

    #[test]
    fn markdown_destination_encodes_markdown_and_url_delimiters() {
        let store = Path::new("/tmp/notes");
        let asset = store.join("projects/alpha/assets/Screenshot (1) #2 100%.png");
        assert_eq!(
            asset_markdown_reference(store, &asset),
            "![Screenshot (1) #2 100%](projects/alpha/assets/Screenshot%20%281%29%20%232%20100%25.png)",
            "parentheses, hash and percent are percent-encoded in the destination"
        );
        assert_eq!(
            markdown_destination("a/b/logo (v2) #3?x=1&y=2%,é.png"),
            "a/b/logo%20%28v2%29%20%233%3Fx%3D1%26y%3D2%25%2C%C3%A9.png",
            "only URL-unreserved characters and the path separator stay literal"
        );
    }
}
