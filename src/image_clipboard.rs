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

/// The system clipboard helper and arguments for an image on a Linux desktop
/// session. Wayland wins when both session variables are present; no session
/// means no external offer.
pub fn clipboard_offer_command(
    format: ImageFormat,
    wayland: bool,
    x11: bool,
) -> Option<(String, Vec<String>)> {
    let mime = format.mime_type().to_owned();
    if wayland {
        Some(("wl-copy".to_owned(), vec!["--type".to_owned(), mime]))
    } else if x11 {
        Some((
            "xclip".to_owned(),
            vec![
                "-selection".to_owned(),
                "clipboard".to_owned(),
                "-t".to_owned(),
                mime,
            ],
        ))
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn env_nonempty(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// Pipes the image bytes to a session clipboard helper without blocking the UI
/// and reaps the child on a detached thread. Failures are logged only.
#[cfg(target_os = "linux")]
fn spawn_clipboard_offer(program: String, args: Vec<String>, bytes: Vec<u8>) {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = match Command::new(&program)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!("system clipboard helper {program} could not start: {err}");
            return;
        }
    };

    std::thread::spawn(move || {
        if let Some(mut stdin) = child.stdin.take()
            && let Err(err) = stdin.write_all(&bytes)
        {
            tracing::warn!("could not write image bytes to {program}: {err}");
        }
        match child.wait() {
            Ok(status) if !status.success() => {
                tracing::warn!("system clipboard helper {program} exited with {status}");
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!("could not wait for system clipboard helper {program}: {err}");
            }
        }
    });
}

/// Writes the file's own bytes and format as one image clipboard entry.
///
/// GPUI's clipboard stays the source of truth for in-app paste and probes. On
/// Linux desktop sessions outside tests, the same bytes are also offered to the
/// session clipboard tool because GPUI's Linux backend publishes only text.
pub fn write_image(cx: &mut App, bytes: Vec<u8>, format: ImageFormat) {
    #[cfg(target_os = "linux")]
    let offer = if cx.is_test() {
        None
    } else {
        let wayland = env_nonempty("WAYLAND_DISPLAY");
        let x11 = env_nonempty("DISPLAY");
        clipboard_offer_command(format, wayland, x11).map(|command| (command, bytes.clone()))
    };

    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(format, bytes)));

    #[cfg(target_os = "linux")]
    if let Some(((program, args), bytes)) = offer {
        spawn_clipboard_offer(program, args, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_selects_wl_copy_with_the_image_mime_type() {
        assert_eq!(
            clipboard_offer_command(ImageFormat::Png, true, false),
            Some((
                "wl-copy".to_owned(),
                vec!["--type".to_owned(), "image/png".to_owned()],
            ))
        );
        assert_eq!(
            clipboard_offer_command(ImageFormat::Jpeg, true, false),
            Some((
                "wl-copy".to_owned(),
                vec!["--type".to_owned(), "image/jpeg".to_owned()],
            ))
        );
        assert_eq!(
            clipboard_offer_command(ImageFormat::Png, true, true),
            Some((
                "wl-copy".to_owned(),
                vec!["--type".to_owned(), "image/png".to_owned()],
            ))
        );
    }

    #[test]
    fn x11_without_wayland_selects_xclip_for_png() {
        assert_eq!(
            clipboard_offer_command(ImageFormat::Png, false, true),
            Some((
                "xclip".to_owned(),
                vec![
                    "-selection".to_owned(),
                    "clipboard".to_owned(),
                    "-t".to_owned(),
                    "image/png".to_owned(),
                ],
            ))
        );
    }

    #[test]
    fn no_desktop_session_selects_no_helper() {
        assert_eq!(
            clipboard_offer_command(ImageFormat::Png, false, false),
            None
        );
        assert_eq!(
            clipboard_offer_command(ImageFormat::Jpeg, false, false),
            None
        );
    }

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
