//! The window's remembered bits, kept in `~/.warp/notes/settings.json` so
//! they survive restarts: the list width, the reduce-motion choice, and every
//! user-arranged piece of the shell — the open rail section, the list pane's
//! visibility, which note was open and which folders were expanded, and the
//! repo scope reached through the titlebar's up button. It also remembers
//! where the window stood, so a launch reopens it there instead of centring
//! the same 1500×960 box every time. Appearance applies at once (the design
//! has no Save on it), so every change writes straight through. Paths are
//! stored relative to the notes store root, so a store that moves house does
//! not strand them.

use std::path::{Path, PathBuf};

use gpui::{App, Bounds, Pixels, point, px, size};
use serde::{Deserialize, Serialize};
use warpui_kit_core::shell;
use warpui_kit_platform::config::Store;

/// The window a first launch opens at: the design's size, centred on the
/// primary display. A remembered box that no display overlaps falls back to
/// it as well (see [`UiPrefs::window_bounds`]).
pub const DEFAULT_WINDOW_W: f32 = 1500.;
pub const DEFAULT_WINDOW_H: f32 = 960.;

/// The floor and ceiling a remembered rect is clamped into: below the floor
/// the list pane and the editor have no room between them, so it is also the
/// window's `window_min_size` — the live window cannot be dragged under what
/// a later load would refuse. Above the ceiling is not a screen a compositor
/// reports. The origin's ceiling covers a wall of monitors either way.
pub const MIN_WINDOW_W: f32 = 640.;
pub const MIN_WINDOW_H: f32 = 480.;
const MAX_WINDOW_SIDE: i32 = 16_384;
const MAX_ORIGIN: i32 = 65_536;
/// A hand-edited `open_tabs` list is trimmed to a working tab strip's worth.
const MAX_OPEN_TABS_PREF: usize = 50;

/// A window rect in window pixels, the shape the suite's other windows
/// remember (`warp-pomodoro`'s `bounds_full`). Integers keep the settings
/// document `Eq` and the file stable; the window boundary converts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl WindowBox {
    /// The box a hand-edited file is allowed to describe. A side under the
    /// window's own floor is dropped (`warp-pomodoro` drops its broken boxes
    /// the same way) rather than reopened as a 3 px window — and because the
    /// live window's `window_min_size` is that same floor, only a file this
    /// window did not write can be under it. A side above a very wide screen
    /// is clamped instead, since the corner the user left the window in is
    /// still worth keeping. Whether that spot still meets a display is
    /// [`UiPrefs::window_bounds`]'s call.
    pub fn sane(self) -> Option<Self> {
        if self.w < MIN_WINDOW_W as i32 || self.h < MIN_WINDOW_H as i32 {
            return None;
        }
        Some(Self {
            x: self.x.clamp(-MAX_ORIGIN, MAX_ORIGIN),
            y: self.y.clamp(-MAX_ORIGIN, MAX_ORIGIN),
            w: self.w.min(MAX_WINDOW_SIDE),
            h: self.h.min(MAX_WINDOW_SIDE),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    pub list_width: f32,
    pub reduce_motion: bool,
    /// Whether the list pane shows at all (Ctrl+\ and the titlebar toggle).
    pub list_visible: bool,
    /// The rail's open section: "notes", "about" or "settings".
    pub section: String,
    /// The Settings screen's own section: "general" or "appearance".
    pub settings_section: String,
    /// The tree's order: "name" (the walk's order) or "modified" (newest
    /// note first). Folders always lead, whatever the value.
    pub sort: String,
    /// The note that was open, relative to the notes store root.
    pub open_note: Option<String>,
    /// The open tab strip in order, relative to the notes store root.
    pub open_tabs: Vec<String>,
    /// The tree's expanded folders, relative to the notes store root.
    pub expanded: Vec<String>,
    /// Recently opened notes, newest first, relative to the store root.
    pub recent: Vec<String>,
    /// Pinned notes, relative to the store root.
    pub pinned: Vec<String>,
    /// A standalone launch's chosen store root; `--store` wins over it.
    pub store_path: Option<String>,
    /// The repo scope a `--repo` launch pinned or the up button reached.
    pub notes_scope: Option<String>,
    /// Where the window stood, so the next launch reopens it there. `None` is
    /// a launch that has never been moved (or a pre-geometry file): it opens
    /// centred at the design size.
    pub window_box: Option<WindowBox>,
    /// Whether an error toast is mirrored to the desktop while the window is
    /// away (Settings → General).
    pub desktop_notices: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            list_width: shell::LIST_WIDTH,
            reduce_motion: false,
            list_visible: true,
            section: "notes".into(),
            settings_section: "general".into(),
            sort: "name".into(),
            open_note: None,
            open_tabs: Vec::new(),
            expanded: Vec::new(),
            recent: Vec::new(),
            pinned: Vec::new(),
            store_path: None,
            notes_scope: None,
            window_box: None,
            desktop_notices: true,
        }
    }
}

/// The file the prefs live in: the probe's override when one is set, else the
/// app's own settings file.
///
/// Every prefs read goes through here, so a poisoned lock used to be a panic
/// on whichever frame happened to read first. A `RwLock` is poisoned only
/// when a writer panicked mid-write, and this one's writer stores a whole
/// `Option<PathBuf>` in one assignment: the value cannot be half-written, so
/// the way the workspace's other locks do it — take the guard back out of the
/// poison — is right here too. The override is a test hook and the write is
/// one store, so recovering keeps behaviour identical to a clean lock.
fn prefs_path() -> PathBuf {
    let override_path = PREFS_OVERRIDE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(path) = override_path {
        return path;
    }
    crate::paths::AppPaths::config_dir().join("settings.json")
}

/// The rect this launch opens at, read once before the window exists: the
/// remembered box when it still meets a display, else the centred design
/// size. The binary's bootstrap and the headless probe share this, so the
/// probe proves the launch path instead of a copy of it.
pub fn launch_bounds(cx: &App) -> Bounds<Pixels> {
    UiPrefs::load().window_bounds(cx)
}

impl UiPrefs {
    /// Reads the prefs; a missing or unreadable file is simply the defaults,
    /// and a stored width outside the shell's bounds is clamped on load. A
    /// file this build cannot read (a newer schema, a pre-versioning or older
    /// document, corrupt JSON) is logged and left alone, and runs on the
    /// defaults.
    pub fn load() -> Self {
        let path = prefs_path();
        let store = Store::<UiPrefs>::new(path.clone()).preserving_unknown();
        match store.load() {
            Ok(prefs) => prefs.normalized(),
            Err(err) => {
                tracing::warn!("could not read {}: {err}; using defaults", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self) {
        let _ = Store::<UiPrefs>::new(prefs_path())
            .preserving_unknown()
            .save(self);
    }

    /// The rect this window opens at: the remembered box when it still meets
    /// a display, else the centred design size. The call is made once, before
    /// the window exists, because a window that opens off-screen (the monitor
    /// it was left on is gone) is worse than the friction this removes. There
    /// is no attempt to move it back onto a display: the box's sizes were
    /// already clamped on load, so "no display overlaps it at all" is the only
    /// broken case left, and centring is the simplest honest answer.
    ///
    /// Two windows share one settings file (multi-instance is free). Each one
    /// tracks its own rect and writes it on change, so the last window to move
    /// wins — the same last-writer rule the other `UiPrefs` fields follow.
    pub fn window_bounds(&self, cx: &App) -> Bounds<Pixels> {
        self.window_box
            .and_then(WindowBox::sane)
            .map(|boxed| {
                Bounds::new(
                    point(px(boxed.x as f32), px(boxed.y as f32)),
                    size(px(boxed.w as f32), px(boxed.h as f32)),
                )
            })
            .filter(|bounds| {
                cx.displays()
                    .iter()
                    .any(|display| overlaps(display.visible_bounds(), *bounds))
            })
            .unwrap_or_else(|| {
                Bounds::centered(None, size(px(DEFAULT_WINDOW_W), px(DEFAULT_WINDOW_H)), cx)
            })
    }

    /// Values a hand-edited file may hold that the rest of the app would
    /// otherwise have to re-check on every use.
    fn normalized(mut self) -> Self {
        self.list_width = shell::clamp_list_width(self.list_width);
        if self.section != "notes" && self.section != "settings" && self.section != "about" {
            self.section = "notes".into();
        }
        if self.settings_section != "general" && self.settings_section != "appearance" {
            self.settings_section = "general".into();
        }
        // the sort is read on every adopt and on every sort press: a
        // hand-edited value the tree cannot express must not reach either
        if self.sort != "name" && self.sort != "modified" {
            self.sort = "name".into();
        }
        self.recent = normalize_relative_list(self.recent, 20);
        // the pin cap is the list's, not a second number: a hand-edited file
        // that is too long is trimmed here so the interactive refusal is the
        // only path a person can reach the cap through
        self.pinned = normalize_relative_list(self.pinned, crate::ui::notes::MAX_PINS);
        self.open_tabs = normalize_relative_list(self.open_tabs, MAX_OPEN_TABS_PREF);
        self.store_path = self
            .store_path
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty());
        self.window_box = self.window_box.and_then(WindowBox::sane);
        // `desktop_notices` needs no clamp: a hand-edited file can only go
        // wrong by omitting it, and serde's default is the sanitizer there
        self
    }
}

/// Whether two rects share any area. A remembered window is worth reopening
/// only when at least a corner of it is on some display.
fn overlaps(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}

fn normalize_relative_list(paths: Vec<String>, cap: usize) -> Vec<String> {
    let mut normalized = Vec::new();
    for path in paths {
        let path = path.trim().replace('\\', "/");
        if path.is_empty()
            || Path::new(&path).is_absolute()
            || path.split('/').any(|part| part == "..")
        {
            continue;
        }
        if !normalized.contains(&path) {
            normalized.push(path);
        }
    }
    normalized.truncate(cap);
    normalized
}

/// Redirects the prefs file — the headless probes point it at a temp dir so a
/// test run neither reads the developer's own layout nor rewrites it. The
/// probes serialize on one lock, so the override is a plain static slot.
static PREFS_OVERRIDE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// The headless probes' prefs-file override; see [`PREFS_OVERRIDE`].
#[doc(hidden)]
pub fn set_prefs_file_for_probe(path: Option<PathBuf>) {
    // the same recovery `prefs_path` uses: a poisoned override is one whose
    // previous writer panicked, and the value it holds is whole either way
    *PREFS_OVERRIDE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The prefs override is process-global; these tests take turns.
    static PREFS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Every field round-trips, and a document without the newer keys
    /// simply falls back to the defaults for them.
    #[test]
    fn prefs_round_trip_and_default_through_missing_fields() {
        let prefs = UiPrefs {
            list_width: 500.,
            reduce_motion: true,
            list_visible: false,
            section: "settings".into(),
            settings_section: "appearance".into(),
            sort: "modified".into(),
            open_note: Some("alpha/note.md".into()),
            open_tabs: vec!["alpha/note.md".into(), "alpha/other.md".into()],
            expanded: vec!["alpha".into(), "alpha/sub".into()],
            recent: vec!["alpha/note.md".into(), "beta/note.md".into()],
            pinned: vec!["alpha/note.md".into()],
            store_path: Some("/mnt/notes".into()),
            notes_scope: Some("alpha".into()),
            window_box: Some(WindowBox {
                x: 120,
                y: 80,
                w: 1280,
                h: 800,
            }),
            desktop_notices: false,
        };
        let text = serde_json::to_string(&prefs).unwrap();
        let parsed: UiPrefs = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.list_width, 500.);
        assert!(parsed.reduce_motion);
        assert!(!parsed.list_visible);
        assert_eq!(parsed.section, "settings");
        assert_eq!(parsed.settings_section, "appearance");
        assert_eq!(parsed.sort, "modified", "the tree's order round-trips");
        assert_eq!(parsed.open_note.as_deref(), Some("alpha/note.md"));
        assert_eq!(parsed.open_tabs, vec!["alpha/note.md", "alpha/other.md"]);
        assert_eq!(parsed.expanded, vec!["alpha", "alpha/sub"]);
        assert_eq!(parsed.recent, vec!["alpha/note.md", "beta/note.md"]);
        assert_eq!(parsed.pinned, vec!["alpha/note.md"]);
        assert_eq!(parsed.store_path.as_deref(), Some("/mnt/notes"));
        assert_eq!(parsed.notes_scope.as_deref(), Some("alpha"));
        assert!(!parsed.desktop_notices, "the switch round-trips");
        assert_eq!(
            parsed.window_box,
            Some(WindowBox {
                x: 120,
                y: 80,
                w: 1280,
                h: 800
            }),
            "the window rect round-trips"
        );

        let sparse: UiPrefs =
            serde_json::from_str("{\"schema_version\": 1, \"list_width\": 400}").unwrap();
        assert_eq!(sparse.list_width, 400.);
        assert!(sparse.list_visible, "missing keys take the defaults");
        assert_eq!(sparse.section, "notes");
        assert_eq!(sparse.sort, "name", "a file without the key is name order");
        assert_eq!(sparse.open_note, None);
        assert!(sparse.open_tabs.is_empty());
        assert!(
            sparse.desktop_notices,
            "a file written before the switch mirrors errors"
        );
        assert_eq!(sparse.expanded, Vec::<String>::new());
        assert!(sparse.recent.is_empty());
        assert!(sparse.pinned.is_empty());
        assert_eq!(sparse.store_path, None);
        assert_eq!(
            sparse.window_box, None,
            "a file written before the window rect loads as \"never moved\""
        );
    }

    /// A remembered rect is kept when it is sane, dropped when it is not a
    /// window at all, and clamped when it is merely oversized — the file is
    /// hand-editable, so none of these may reach `WindowOptions`.
    #[test]
    fn window_box_is_clamped_or_dropped_on_load() {
        let kept = UiPrefs {
            window_box: Some(WindowBox {
                x: 40,
                y: 60,
                w: 1200,
                h: 900,
            }),
            ..UiPrefs::default()
        }
        .normalized();
        assert_eq!(
            kept.window_box,
            Some(WindowBox {
                x: 40,
                y: 60,
                w: 1200,
                h: 900
            })
        );

        // a 3 px or a 12 px window is not a window: it opens centred instead
        for broken in [
            WindowBox {
                x: 0,
                y: 0,
                w: 3,
                h: 3,
            },
            WindowBox {
                x: 0,
                y: 0,
                w: 12,
                h: 6,
            },
            WindowBox {
                x: 0,
                y: 0,
                w: 0,
                h: 900,
            },
            WindowBox {
                x: 0,
                y: 0,
                w: -1200,
                h: 900,
            },
        ] {
            let prefs = UiPrefs {
                window_box: Some(broken),
                ..UiPrefs::default()
            }
            .normalized();
            assert_eq!(prefs.window_box, None, "dropped: {broken:?}");
        }

        // a tiled off-screen box is clamped, not dropped
        let absurd = UiPrefs {
            window_box: Some(WindowBox {
                x: i32::MAX,
                y: i32::MIN,
                w: 90_000,
                h: 90_000,
            }),
            ..UiPrefs::default()
        }
        .normalized();
        assert_eq!(
            absurd.window_box,
            Some(WindowBox {
                x: MAX_ORIGIN,
                y: -MAX_ORIGIN,
                w: MAX_WINDOW_SIDE,
                h: MAX_WINDOW_SIDE,
            })
        );

        // the JSON path goes through the same pass
        let from_json: UiPrefs = serde_json::from_str(
            "{\"schema_version\": 1, \"window_box\": {\"x\": 0, \"y\": 0, \"w\": 2, \"h\": 2}}",
        )
        .unwrap();
        assert_eq!(from_json.normalized().window_box, None);
    }

    #[test]
    fn recent_and_pinned_lists_normalize_and_dedupe() {
        let prefs = UiPrefs {
            recent: vec![
                "alpha\\note.md".into(),
                "alpha/note.md".into(),
                "../escape.md".into(),
                String::new(),
            ],
            pinned: vec!["beta/note.md".into(), "beta/note.md".into()],
            ..UiPrefs::default()
        }
        .normalized();
        assert_eq!(prefs.recent, vec!["alpha/note.md"]);
        assert_eq!(prefs.pinned, vec!["beta/note.md"]);
    }

    #[test]
    fn open_tabs_list_normalizes_dedupes_and_caps_at_fifty() {
        let mut tabs = vec![
            "alpha\\note.md".into(),
            "alpha/note.md".into(),
            " ../escape.md ".into(),
            "/absolute/note.md".into(),
            "  ".into(),
        ];
        tabs.extend((0..55).map(|i| format!("folder/tab-{i:02}.md")));
        let prefs = UiPrefs {
            open_tabs: tabs,
            ..UiPrefs::default()
        }
        .normalized();
        assert_eq!(prefs.open_tabs.len(), 50);
        assert_eq!(prefs.open_tabs[0], "alpha/note.md");
        assert_eq!(prefs.open_tabs[1], "folder/tab-00.md");
        assert_eq!(prefs.open_tabs[49], "folder/tab-48.md");
    }

    /// A mangled file is the defaults, and a saved width outside the shell's
    /// bounds is clamped on load — with the override pointing at a temp file
    /// so the developer's own prefs are never touched.
    #[test]
    fn load_defaults_on_garbage_and_clamps_width() {
        let _turn = PREFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = std::env::temp_dir().join(format!("warp-notes-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();
        set_prefs_file_for_probe(Some(path.clone()));
        let prefs = UiPrefs::load();
        assert_eq!(prefs, UiPrefs::default());

        let wide = UiPrefs {
            list_width: 5000.,
            ..UiPrefs::default()
        };
        wide.save();
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["schema_version"], 1);
        assert_eq!(saved["list_width"], 5000.0);
        let loaded = UiPrefs::load();
        assert_eq!(
            loaded.list_width,
            shell::clamp_list_width(5000.),
            "the saved width is clamped back into the shell's bounds"
        );
        set_prefs_file_for_probe(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A document from before `schema_version` is not imported: it reads as
    /// the defaults and is left exactly as it was on disk.
    #[test]
    fn a_pre_versioning_file_is_left_alone_and_reads_defaults() {
        let _turn = PREFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = std::env::temp_dir().join(format!("warp-notes-prefs-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        set_prefs_file_for_probe(Some(path.clone()));

        for body in [r#"{"list_width": 400, "section": "settings"}"#, "[]"] {
            std::fs::write(&path, body).unwrap();
            assert_eq!(UiPrefs::load(), UiPrefs::default(), "defaults for: {body}");
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                body,
                "the unsupported file is left as it was"
            );
        }
        set_prefs_file_for_probe(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A poisoned override is recovered, not a panic in every later prefs read.
    ///
    /// The lock is process-global and read on every prefs load and save, so a
    /// panic while one thread held the write guard used to take the whole app
    /// down on the next read. The guard is recovered out of the poison the way
    /// the rest of the workspace does it; the value it holds is a whole
    /// `Option<PathBuf>`, so recovering cannot hand back a half-written one.
    #[test]
    fn a_poisoned_override_is_recovered_not_a_panic() {
        let _turn = PREFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir =
            std::env::temp_dir().join(format!("warp-notes-prefs-poison-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{}").unwrap();
        set_prefs_file_for_probe(Some(path.clone()));

        // Poison the lock the way a panicking writer would: take the write
        // guard on another thread and unwind while it is held.
        let poisoned = std::thread::spawn(|| {
            let _guard = PREFS_OVERRIDE.write().expect("the override is free");
            panic!("a writer panics mid-write");
        })
        .join();
        assert!(poisoned.is_err(), "the lock is now poisoned");
        assert!(PREFS_OVERRIDE.is_poisoned());

        // Every prefs path still answers: the override first, else the app's
        // own file — and neither panics.
        assert_eq!(prefs_path(), path);
        let _ = UiPrefs::load();
        UiPrefs::default().save();
        assert!(path.is_file(), "a save through a recovered lock writes");

        // and setting it again works, because the writer recovers too
        set_prefs_file_for_probe(None);
        assert_ne!(prefs_path(), path);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
