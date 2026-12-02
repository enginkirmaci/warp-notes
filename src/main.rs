//! WarpNotes — per-repo markdown notes with an Obsidian-style live editor.
// no console window behind the packaged Windows exe; debug builds keep it for logs
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use warp_notes::ui::notes::{Launch, NotesPage};
use warp_notes::{assets, logging, paths, theme};

use gpui::prelude::*;
use gpui::{App, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;
use std::path::PathBuf;

/// The launch contract: `warp-notes [--store <path>] [--repo <name>]
/// [--root] [--note <path>]`. Warp Station's titlebar passes `--root` (the
/// whole store); its repo launchers pass `--repo`. A bare launch roots at
/// ~/notes with nothing pinned. Unknown args are ignored so a stale desktop
/// shortcut never blocks the window.
fn parse_launch() -> Launch {
    let mut launch = Launch::default();
    // args_os: non-UTF-8 argv must degrade to an ignored arg, not panic
    // before the window opens
    let mut args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned());
    while let Some(arg) = args.next() {
        let mut value = || args.next().filter(|v| !v.starts_with('-'));
        match arg.as_str() {
            // resolve_store_root trims and falls back to the shared store, so
            // a stale `--store " "` never becomes a relative directory
            "--store" => {
                launch.store_root = value().map(|v| warp_notes::notes_store::resolve_store_root(&v))
            }
            "--repo" => launch.repo_scope = value(),
            "--root" => launch.whole_store = true,
            "--note" => launch.open_note = value().map(PathBuf::from),
            _ => {}
        }
    }
    launch
}

/// Whether one launch argument asks for the version line. It takes an
/// `OsStr`, not a `&str`, because the argv it reads comes from `args_os`:
/// a non-UTF-8 argument must be an ignored argument, never a panic before
/// the window opens.
fn is_version_arg(arg: &std::ffi::OsStr) -> bool {
    arg == "--version" || arg == "-V"
}

fn main() {
    // The support contract, before migrations and logging: `--version` answers
    // with the same line the About screen copies. args_os for the same reason
    // parse_launch uses it — `std::env::args()` panics on invalid UTF-8.
    if std::env::args_os().skip(1).any(|arg| is_version_arg(&arg)) {
        let build = warpui_kit_core::build_info!();
        println!(
            "{}",
            build.version_line(warpui_kit_core::about::app(
                warpui_kit_core::about::AppId::Notes
            ))
        );
        return;
    }
    // the data folder moved under ~/.warp and the store to ~/notes: absorb
    // the legacy folders before logging picks its file
    paths::migrate_legacy_layout();
    let _log_guard = logging::initialize();
    // crashes reach the rolling log (the warp-agent services::install_panic_hook pattern)
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default_hook(info);
    }));

    application()
        .with_assets(assets::EmbedAssets::new())
        .run(|cx: &mut App| {
            warpui_kit_core::bootstrap::init(cx, None, false, |cx: &mut gpui::App| {
                theme::apply_kit_theme(cx);
            });
            // the editor's find bar; no key context, so no input swallows it
            cx.bind_keys([gpui::KeyBinding::new(
                "ctrl-f",
                warp_notes::ui::notes::OpenFind,
                None,
            )]);

            // the window reopens where it was left, and only a file with no
            // rect (or a rect no display still meets) opens centred: the
            // prefs decide both, so the launch keeps one rule. Multi-instance
            // is free and the rect is last-writer-wins across the windows
            // sharing this file.
            let bounds = warp_notes::ui_prefs::launch_bounds(cx);
            let launch = parse_launch();
            // the floor a remembered rect is clamped to is also the live
            // window's floor: a drag can never leave a box the next launch
            // would refuse to reopen. Fixed when the window is created (this
            // gpui has no runtime setter), so both come from the prefs' own
            // minimum.
            let min_size = size(
                px(warp_notes::ui_prefs::MIN_WINDOW_W),
                px(warp_notes::ui_prefs::MIN_WINDOW_H),
            );
            let _ = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(min_size),
                    app_id: Some("warp-notes".into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Warp Notes".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| NotesPage::new(launch, window, cx)),
            );
            cx.activate(true);
        });
}
