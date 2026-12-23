//! Copying an image file onto the clipboard as an image entry.

use std::path::Path;

use gpui::{App, ClipboardItem, Image, ImageFormat};

/// The clipboard format for an image's file extension, case-insensitive.
pub fn format_for_path(path: &Path) -> Option<ImageFormat> {
    let extension = path.extension()?.to_str()?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "svg" => ImageFormat::Svg,
        "pnm" => ImageFormat::Pnm,
        _ => return None,
    })
}

/// Writes the file's own bytes and format as one image clipboard entry.
pub fn write_image(cx: &mut App, bytes: Vec<u8>, format: ImageFormat) {
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(format, bytes)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_extensions_map_to_their_clipboard_formats() {
        let cases = [
            ("shot.png", ImageFormat::Png),
            ("shot.PNG", ImageFormat::Png),
            ("shot.jpg", ImageFormat::Jpeg),
            ("shot.JPEG", ImageFormat::Jpeg),
            ("anim.gif", ImageFormat::Gif),
            ("photo.webp", ImageFormat::Webp),
            ("bitmap.bmp", ImageFormat::Bmp),
            ("scan.tif", ImageFormat::Tiff),
            ("scan.TIFF", ImageFormat::Tiff),
            ("icon.ico", ImageFormat::Ico),
            ("vector.svg", ImageFormat::Svg),
            ("portable.pnm", ImageFormat::Pnm),
        ];
        for (name, expected) in cases {
            assert_eq!(
                format_for_path(Path::new(name)),
                Some(expected),
                "{name} maps to {expected:?}"
            );
        }
    }

    #[test]
    fn unknown_or_missing_extensions_have_no_format() {
        for name in ["note.txt", "archive.tar.gz", "README", "image."] {
            assert_eq!(format_for_path(Path::new(name)), None, "{name}");
        }
    }
}
