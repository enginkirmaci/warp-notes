//! Headless probe for the Notes window: the carded sidebar, opening a note
//! from the tree, the single Obsidian-style live editor, task checkboxes
//! toggling on click, Enter continuing lists, wikilinks leading to notes, and
//! the launch contract (--repo pins the scope, --note opens a note right away).

use warp_notes::theme;
use warp_notes::ui::notes::{Launch, NotesPage};
use warp_notes::ui_prefs::{UiPrefs, set_prefs_file_for_probe};

use gpui::{
    AppContext, Bounds, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext, px, size,
};
use std::path::PathBuf;

fn seed_notes(home: &std::path::Path) {
    let notes = home.join("notes/projects/alpha");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("note.md"), "# Note\n\nHello **world**.\n").unwrap();
    std::fs::write(notes.join("task.md"), "- [ ] alpha task\nplain\n").unwrap();
    std::fs::write(notes.join("list.md"), "- alpha\n").unwrap();
    let beta = home.join("notes/projects/beta");
    std::fs::create_dir_all(&beta).unwrap();
    std::fs::write(beta.join("beta.md"), "# Beta\n").unwrap();
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector)
}

/// Same-binary gpui tests share one process and the store root is created
/// per scenario under a unique temp dir, but the drawn frame is shared —
/// serialize the scenarios that seed their own notes tree on this lock
/// (poison-tolerant: one failure must not fail the rest).
static HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn hold_home() -> std::sync::MutexGuard<'static, ()> {
    HOME_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let b = bounds(cx, selector).unwrap_or_else(|| panic!("{selector} missing from the frame"));
    let center = Point {
        x: b.origin.x + b.size.width / 2.,
        y: b.origin.y + b.size.height / 2.,
    };
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

fn click_str(cx: &mut VisualTestContext, selector: &str) {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} missing from the frame"));
    let center = Point {
        x: b.origin.x + b.size.width / 2.,
        y: b.origin.y + b.size.height / 2.,
    };
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// A double click: the platform's second press and release carry
/// `click_count: 2`, so both clicks reach the element.
fn double_click(cx: &mut VisualTestContext, selector: &str) {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} missing from the frame"));
    let center = Point {
        x: b.origin.x + b.size.width / 2.,
        y: b.origin.y + b.size.height / 2.,
    };
    for click_count in 1..=2 {
        cx.simulate_event(MouseDownEvent {
            position: center,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: center,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
        });
        cx.run_until_parked();
        cx.update(|window, cx| drop(window.draw(cx)));
    }
}

fn middle_click(cx: &mut VisualTestContext, selector: &str) {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} missing from the frame"));
    let center = Point {
        x: b.origin.x + b.size.width / 2.,
        y: b.origin.y + b.size.height / 2.,
    };
    cx.simulate_mouse_down(center, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Middle, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// A right click: the platform's secondary button, which opens the menus the
/// probe then reads.
fn right_click(cx: &mut VisualTestContext, selector: &str) {
    let selector: &'static str = Box::leak(selector.to_string().into_boxed_str());
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} missing from the frame"));
    let center = Point {
        x: b.origin.x + b.size.width / 2.,
        y: b.origin.y + b.size.height / 2.,
    };
    cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// Move the open note to Trash through the head's verb menu: the detail head
/// carries no Trash button of its own.
fn trash_open_note(cx: &mut VisualTestContext) {
    click(cx, "note-verbs");
    click(cx, "notes-menu-trash");
}

fn set_prompt(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, value: &str) {
    let input = page.read_with(cx, |page, _| page.prompt_input_handle().clone());
    cx.update(|window, cx| {
        input.update(cx, |field, cx| {
            field.set_value(value.to_string(), window, cx)
        });
    });
    cx.run_until_parked();
}

fn set_palette(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, value: &str) {
    let input = page.read_with(cx, |page, _| page.palette_input_handle().clone());
    cx.update(|window, cx| {
        input.update(cx, |field, cx| {
            field.set_value(value.to_string(), window, cx)
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// Points HOME at the scenario while the guard lives; a standalone launch
/// (no `--store`) resolves its store from it.
struct HomeSwap {
    prior: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl HomeSwap {
    fn set(home: &std::path::Path) -> Self {
        let prior = ["HOME", "USERPROFILE"]
            .into_iter()
            .map(|key| (key, std::env::var_os(key)))
            .collect::<Vec<_>>();
        for (key, _) in &prior {
            // SAFETY: process-global env, serialized by HOME_LOCK
            unsafe { std::env::set_var(key, home) };
        }
        Self { prior }
    }
}

impl Drop for HomeSwap {
    fn drop(&mut self) {
        for (key, value) in self.prior.drain(..) {
            match value {
                Some(value) => unsafe { std::env::set_var(key, value) },
                None => unsafe { std::env::remove_var(key) },
            }
        }
    }
}

fn temp_home(prefix: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("{prefix}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    seed_notes(&home);
    point_prefs_at(&home);
    home
}

/// The scenario's prefs live inside its own temp home: a relaunch inside the
/// scenario reads them back, and the developer's own
/// ~/.warp/notes/settings.json is neither read nor rewritten by a test run.
/// Scenarios serialize on the home lock, so the global override never crosses
/// between them.
fn point_prefs_at(home: &std::path::Path) {
    set_prefs_file_for_probe(Some(home.join("settings.json")));
}

fn open_page(
    cx: &mut TestAppContext,
    launch: Launch,
) -> (gpui::WindowHandle<NotesPage>, gpui::Entity<NotesPage>) {
    open_page_sized(cx, launch, size(px(1000.), px(700.)))
}

fn open_page_sized(
    cx: &mut TestAppContext,
    launch: Launch,
    window_size: gpui::Size<Pixels>,
) -> (gpui::WindowHandle<NotesPage>, gpui::Entity<NotesPage>) {
    let mut page: Option<gpui::Entity<NotesPage>> = None;
    let handle = cx.open_window(window_size, |window, cx| {
        page = Some(cx.entity());
        NotesPage::new(launch, window, cx)
    });
    (handle, page.unwrap())
}

/// The output of a task the test has already run to completion, e.g. an
/// `open_window` request after `run_until_parked`.
fn ready<T: 'static>(task: gpui::Task<T>) -> T {
    use std::future::Future as _;
    let mut task = std::pin::pin!(task);
    match task
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the task has not finished; run the executor first"),
    }
}

#[gpui::test]
fn repo_scope_up_button_tree_and_live_editor(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    let home = temp_home("warpnotes-probe-scope");
    // --repo alpha: the first open pins to that repo's notes folder
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the shell list pane at the shell's default width
    let sidebar = bounds(cx, "notes-sidebar").expect("notes sidebar must render");
    assert_eq!(
        sidebar.size.width,
        px(warpui_kit_core::shell::LIST_WIDTH),
        "the list keeps the shell's 432px default"
    );

    // the text size moved from the tree's foot to the Settings section
    assert!(
        bounds(cx, "text-size-normal").is_none(),
        "the tree no longer carries the text size",
    );
    click(cx, "rail-settings");
    assert!(
        bounds(cx, "text-size-normal").is_some(),
        "Settings carries the text size",
    );
    // the palette is the same live picker the other apps carry, so a note on
    // Plum does not stay on a hardcoded Copper row. It lives in Appearance.
    click(cx, "settings-section-Appearance");
    for key in ["copper", "plum", "pine", "blue", "gray"] {
        let selector: &'static str = Box::leak(format!("palette-{key}").into_boxed_str());
        assert!(
            bounds(cx, selector).is_some(),
            "Settings offers the {key} palette",
        );
    }
    click(cx, "rail-notes");

    // repo-scoped launch roots at that repo's notes folder
    assert!(
        bounds(cx, "note-item-note.md").is_some(),
        "--repo pins the tree to the repo's notes",
    );
    assert!(
        bounds(cx, "notes-up-dir").is_some(),
        "repo-scoped notes show the up button",
    );
    assert!(
        bounds(cx, "note-item-beta.md").is_none(),
        "other repos' notes stay hidden while scoped",
    );

    // up leaves the repo folder for the whole store: repo folders live under
    // projects/, so the root shows that one folder, not its children
    click(cx, "notes-up-dir");
    assert!(
        bounds(cx, "note-item-projects").is_some(),
        "up shows the store root, where projects/ groups the repo folders"
    );
    assert!(
        bounds(cx, "note-item-alpha").is_none(),
        "a repo folder is not a sibling of the store's own folders"
    );
    assert!(
        bounds(cx, "notes-up-dir").is_none(),
        "store root has no up button"
    );

    // open projects/, then the repo folder, then a note from the tree
    click(cx, "note-item-projects");
    assert!(
        bounds(cx, "note-item-alpha").is_some(),
        "projects/ holds every repo folder"
    );
    assert!(
        bounds(cx, "note-item-beta").is_some(),
        "projects/ holds every repo folder"
    );
    click(cx, "note-item-alpha");
    click(cx, "note-item-note.md");
    assert!(
        bounds(cx, "notes-toolbar").is_some(),
        "the note header strip appears once a note is open",
    );

    // single surface: the live editor IS the pane, the mode switcher is gone
    assert!(
        bounds(cx, "notes-live").is_some(),
        "the live editor pane renders"
    );
    for mode in [
        "notes-mode-Edit",
        "notes-mode-Live",
        "notes-mode-Split",
        "notes-mode-Preview",
    ] {
        assert!(
            bounds(cx, mode).is_none(),
            "the {mode} mode switcher is gone"
        );
    }

    // clicking a task checkbox toggles it in place — the box is the `[ ]`
    // span of the first line, toggling keeps its offsets stable. Collapse
    // first: alpha was expanded by the note-open walk above, and the click
    // would fold it instead of showing task.md. The caret moves off the line
    // first: right on the marker the box shows as source, as in Obsidian.
    click(cx, "notes-collapse-all");
    click(cx, "note-item-projects");
    click(cx, "note-item-alpha");
    click(cx, "note-item-task.md");
    cx.update(|_, cx| {
        let editor = page.read(cx).editor_handle().clone();
        editor.update(cx, |state, cx| state.set_selected_range(18..18, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let box_center = {
        let b = cx
            .update(|_, cx| {
                page.read(cx)
                    .editor_handle()
                    .read(cx)
                    .range_to_bounds(&(2..5))
            })
            .expect("the task box has layout bounds");
        Point::new(
            b.origin.x + b.size.width / 2.,
            b.origin.y + b.size.height / 2.,
        )
    };
    cx.simulate_click(box_center, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("- [x]"),
            "clicking the box checks the task: {value:?}"
        );
    });
    cx.simulate_click(box_center, Modifiers::default());
    cx.run_until_parked();
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("- [ ]"),
            "clicking again unchecks it: {value:?}"
        );
        assert_eq!(
            page.read(cx).editor_handle().read(cx).selected_range(),
            18..18,
            "a checkbox click leaves the caret where it was"
        );
    });

    // Enter inside a list item continues the list. The real key path is the
    // kit's Enter action (the harness's simulated-IME keystroke would also
    // inject a literal '\n' before deferred events run), so dispatch the
    // action itself.
    click(cx, "note-item-list.md");
    cx.update(|window, cx| {
        let editor = page.read(cx).editor_handle().clone();
        editor.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selected_range(7..7, cx); // end of "- alpha"
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::base::input::Enter {
                secondary: false,
                shift: false,
            }),
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("- alpha\n- "),
            "Enter continues the list: {value:?}"
        );
    });

    // typing markdown on the live surface drives the live highlighter on
    // every edit (its parse must not panic and the buffer must hold)
    click(cx, "note-item-note.md");
    let live = bounds(cx, "notes-live").unwrap();
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("# Heading\n\n**bold** and `code`\n- [x] done\n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-live").is_some(),
        "the live pane survives markdown typing"
    );
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("# Heading"),
            "typed markdown reached the buffer: {value:?}"
        );
        assert!(
            value.contains("**bold**"),
            "typed bold markers intact: {value:?}"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn opening_a_note_puts_the_keyboard_in_the_editor(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-focus");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-note.md");
    cx.simulate_input("x");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.starts_with('x'),
            "typing goes straight into the opened note: {value:?}"
        );
    });
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn tree_focus_emphasis_tracks_the_keyboard(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tree-emphasis");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    // Focus listeners only reach the page while the window counts as active;
    // headless windows start inactive.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        // one draw dispatches focus events, the next renders their effect
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // The tree owns the keys: it raises a cursor row that is not the open note.
    let focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    draw(cx);
    cx.simulate_keystrokes("down down");
    cx.run_until_parked();
    draw(cx);
    page.read_with(cx, |page, _| {
        assert!(
            page.tree_focused_for_probe(),
            "focusing the tree marks it focused"
        );
        let cursor = page.tree_cursor_for_probe().expect("the tree has a cursor");
        assert_eq!(
            page.open_note_path(),
            None,
            "the cursor row is a non-selected row"
        );
        assert!(
            cursor.extension().is_some_and(|ext| ext == "md"),
            "the cursor landed on a note row: {}",
            cursor.display()
        );
    });
    assert!(
        bounds(cx, "note-cursor-emphasis").is_some(),
        "the focused tree draws the cursor emphasis"
    );
    let cursor = page
        .read_with(cx, |page, _| page.tree_cursor_for_probe())
        .expect("the tree keeps its cursor");

    // Enter hands the keyboard to the editor: the cursor row stays, the
    // emphasis does not.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    page.read_with(cx, |page, _| {
        assert!(
            !page.tree_focused_for_probe(),
            "opening a note hands the keyboard to the editor"
        );
        assert!(
            page.open_note_path().is_some(),
            "Enter opened the cursor note"
        );
        assert_eq!(
            page.tree_cursor_for_probe(),
            Some(cursor.clone()),
            "the cursor row stays while the editor owns the keys"
        );
    });
    assert!(
        bounds(cx, "note-cursor-emphasis").is_none(),
        "the editor-owned tree draws no cursor emphasis"
    );

    // Ctrl+Shift+E returns the keys to the tree and the emphasis with them.
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    draw(cx);
    page.read_with(cx, |page, _| {
        assert!(
            page.tree_focused_for_probe(),
            "Ctrl+Shift+E returns the keyboard to the tree"
        );
    });
    assert!(
        bounds(cx, "note-cursor-emphasis").is_some(),
        "the emphasis returns with the tree's focus"
    );

    cx.deactivate_window();
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn following_a_wikilink_opens_or_creates_the_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-wiki");
    let notes = home.join("notes/projects/alpha");
    std::fs::write(
        notes.join("links.md"),
        "see [[list]] and [[Brand New]]\n\nend",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(PathBuf::from("projects/alpha/links.md")),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the existing note: focused caret parked below, so the link renders
    let caret_away = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let editor = page.read(cx).editor_handle().clone();
            let end = editor.read(cx).value().len();
            editor.update(cx, |state, cx| state.set_selected_range(end..end, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| drop(window.draw(cx)));
    };
    caret_away(cx);
    let link_at = |cx: &mut VisualTestContext, needle: &str| {
        cx.update(|_, cx| {
            let editor = page.read(cx).editor_handle().read(cx);
            let start = editor.value().find(needle).unwrap();
            editor
                .range_to_bounds(&(start..start + needle.len()))
                .expect("the link has bounds")
        })
    };
    let bounds = link_at(cx, "list");
    cx.simulate_click(
        Point::new(
            bounds.origin.x + px(2.),
            bounds.origin.y + bounds.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.starts_with("- alpha"),
            "the link opened list.md: {value:?}"
        );
    });

    // a link to a note that does not exist creates it, as Obsidian does
    click(cx, "note-item-links.md");
    caret_away(cx);
    let bounds = link_at(cx, "Brand New");
    cx.simulate_click(
        Point::new(
            bounds.origin.x + px(2.),
            bounds.origin.y + bounds.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        notes.join("Brand New.md").is_file(),
        "the missing note was created beside the open one"
    );
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert_eq!(value, "", "and opened empty");
    });
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn note_arg_opens_the_requested_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    let home = temp_home("warpnotes-probe-note");
    // --note projects/beta/beta.md (store-relative): opens right away, no
    // scope pin
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: Some(PathBuf::from("projects/beta/beta.md")),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("# Beta"),
            "--note opens the requested note: {value:?}"
        );
    });
    // whole-store root: projects/ is the one folder holding the repo folders
    assert!(
        bounds(cx, "note-item-projects").is_some(),
        "a --note launch without --repo roots at the whole store",
    );
    assert!(
        bounds(cx, "notes-toolbar").is_some(),
        "the note header strip is up"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The titlebar's launch shape: `--root` opens the whole store even when the
/// prefs remember a repo pin, and drops that pin for the next bare launch.
#[gpui::test]
fn root_launch_overrides_a_remembered_repo_scope(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    let home = temp_home("warpnotes-probe-root");
    let prefs_path = home.join("settings.json");
    std::fs::write(
        &prefs_path,
        r#"{"schema_version": 1, "notes_scope": "alpha"}"#,
    )
    .unwrap();
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: true,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // projects/ is at the root (the repo folders are inside it), nothing is
    // pinned
    assert!(
        bounds(cx, "note-item-projects").is_some(),
        "--root shows every repo folder",
    );
    assert!(
        bounds(cx, "notes-up-dir").is_none(),
        "the root has no scope chip or up button",
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&prefs_path).unwrap()).unwrap();
    assert!(
        saved["notes_scope"].is_null(),
        "the remembered pin is dropped: {saved}",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// With `--repo` pinned, a relative `--note` is read inside that repo's
/// folder: `--repo alpha --note note.md` opens `alpha/note.md` (the smoke
/// test's launch shape, which used to land on "No note open").
#[gpui::test]
fn a_relative_note_opens_inside_the_pinned_repo(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-repo-note");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(PathBuf::from("note.md")),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("# Note"),
            "the repo-relative note opened: {value:?}"
        );
    });
    let _ = std::fs::remove_dir_all(&home);
}

// ---- image paste ----------------------------------------------------------

/// A valid 1x1 RGBA PNG (magic + IHDR + IDAT + IEND).
const PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc, 0xcf, 0xc0, 0x50,
    0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// A valid 80x60 RGBA PNG so a preview card's first frame has a real height
/// to show rather than the strip a pre-decode layout would reserve.
const PREVIEW_PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x50, 0x00, 0x00, 0x00, 0x3c, 0x08, 0x06, 0x00, 0x00, 0x00, 0xf1, 0x27, 0x3d,
    0x8c, 0x00, 0x00, 0x00, 0x67, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0xed, 0xd0, 0x31, 0x01, 0x00,
    0x00, 0x04, 0x00, 0x30, 0x99, 0x64, 0x12, 0x56, 0x2b, 0x3a, 0x38, 0x5c, 0x3b, 0x56, 0x60, 0xd1,
    0x95, 0xc3, 0x5d, 0x48, 0x10, 0x28, 0x50, 0xa0, 0x40, 0x04, 0x0a, 0x14, 0x28, 0x10, 0x81, 0x02,
    0x05, 0x0a, 0x44, 0xa0, 0x40, 0x81, 0x02, 0x11, 0x28, 0x50, 0xa0, 0x40, 0x04, 0x0a, 0x14, 0x28,
    0x10, 0x81, 0x02, 0x05, 0x0a, 0x44, 0xa0, 0x40, 0x81, 0x02, 0x11, 0x28, 0x50, 0xa0, 0x40, 0x04,
    0x0a, 0x14, 0x28, 0x10, 0x81, 0x02, 0x05, 0x0a, 0x14, 0x28, 0x42, 0xa0, 0x40, 0x81, 0x02, 0x11,
    0x28, 0x50, 0xa0, 0x40, 0x04, 0x0a, 0x14, 0x28, 0x10, 0x81, 0x5f, 0x16, 0xbe, 0x2f, 0x52, 0x55,
    0xa6, 0x8f, 0x25, 0x3a, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

struct PasteProbe {
    cx: &'static mut VisualTestContext,
    page: gpui::Entity<NotesPage>,
    home: PathBuf,
    /// holds the scenario lock for the whole scenario, not just the setup
    _guard: std::sync::MutexGuard<'static, ()>,
}

/// A window with the seeded alpha note open in the live editor, the editor
/// focused. Each caller passes its own temp-dir prefix — same-binary tests
/// share a process id, and one caller's cleanup must not wipe another's tree.
fn paste_probe(tcx: &mut TestAppContext, prefix: &str) -> PasteProbe {
    let guard = hold_home();
    tcx.update(gpui_kit::init);
    tcx.update(theme::apply_kit_theme);

    let home = temp_home(prefix);
    let (handle, page) = open_page(
        tcx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), tcx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-note.md");
    cx.update(|window, cx| {
        let editor = page.read(cx).editor_handle().clone();
        editor.update(cx, |state, cx| state.focus(window, cx));
    });
    cx.run_until_parked();
    // into_mut hands back a &'static mut — deref-copy into the probe struct
    PasteProbe {
        cx,
        page,
        home,
        _guard: guard,
    }
}

fn dispatch_paste(probe: &mut PasteProbe) {
    probe
        .cx
        .update(|window, cx| window.dispatch_action(Box::new(gpui_kit::base::input::Paste), cx));
    probe.cx.run_until_parked();
    probe.cx.update(|window, cx| drop(window.draw(cx)));
}

#[gpui::test]
fn pasting_a_clipboard_image_saves_an_asset_and_inserts_a_ref(tcx: &mut TestAppContext) {
    let mut probe = paste_probe(tcx, "warpnotes-paste-img");
    probe.cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            PNG_BYTES.to_vec(),
        )))
    });
    dispatch_paste(&mut probe);

    probe.cx.update(|_, cx| {
        let page = probe.page.read(cx);
        let value = page.editor_value(cx);
        assert!(
            value.contains("![image](assets/paste-"),
            "image paste inserts a relative markdown ref: {value:?}"
        );
        assert!(
            value.starts_with("![image](assets/paste-"),
            "the ref lands at the caret and is complete: {value:?}"
        );
        assert!(page.is_dirty(cx), "pasting marks the note dirty");
    });

    let assets = probe.home.join("notes/projects/alpha/assets");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&assets)
        .expect("the assets folder is created next to the note")
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1, "exactly one asset per paste: {entries:?}");
    let path = entries.remove(0);
    assert_eq!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("png"),
        "{}",
        path.display()
    );
    assert!(
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("paste-"),
        "{}",
        path.display()
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        PNG_BYTES,
        "bytes land on disk unchanged"
    );

    let _ = std::fs::remove_dir_all(&probe.home);
}

#[gpui::test]
fn pasting_text_never_writes_an_asset(tcx: &mut TestAppContext) {
    let mut probe = paste_probe(tcx, "warpnotes-paste-text");
    probe.cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted text".into()))
    });
    dispatch_paste(&mut probe);

    probe.cx.update(|_, cx| {
        let value = probe.page.read(cx).editor_value(cx);
        assert!(
            value.contains("pasted text"),
            "text paste inserts as text: {value:?}"
        );
    });
    assert!(
        !probe.home.join("notes/projects/alpha/assets").exists(),
        "text paste writes no asset folder"
    );

    let _ = std::fs::remove_dir_all(&probe.home);
}

#[gpui::test]
fn a_mixed_clipboard_pastes_text_not_image(tcx: &mut TestAppContext) {
    // Windows delivers text+image as ONE item with multiple entries; the
    // text entry must win and no asset may be written
    let mut probe = paste_probe(tcx, "warpnotes-paste-mix");
    probe.cx.update(|_, cx| {
        let mut item = gpui::ClipboardItem::new_string("mixed text wins".into());
        item.entries
            .push(gpui::ClipboardEntry::Image(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                PNG_BYTES.to_vec(),
            )));
        cx.write_to_clipboard(item)
    });
    dispatch_paste(&mut probe);

    probe.cx.update(|_, cx| {
        let value = probe.page.read(cx).editor_value(cx);
        assert!(
            value.contains("mixed text wins"),
            "the text entry is pasted: {value:?}"
        );
        assert!(
            !value.contains("![image]"),
            "the image entry is ignored: {value:?}"
        );
    });
    assert!(
        !probe.home.join("notes/projects/alpha/assets").exists(),
        "mixed paste writes no asset folder"
    );

    let _ = std::fs::remove_dir_all(&probe.home);
}

#[gpui::test]
fn right_clicking_a_rendered_block_image_copies_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-image-menu");
    let alpha = home.join("notes/projects/alpha");
    let assets = alpha.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("shot.png"), PNG_BYTES).unwrap();
    let note = alpha.join("image.md");
    std::fs::write(
        &note,
        "# Note\n\n![shot|160x120](assets/shot.png)\n\nplain line\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| editor.update(cx, |state, cx| state.focus(window, cx)));
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }

    let live = bounds(cx, "notes-live").expect("the live editor is drawn");
    let value = page.read_with(cx, |page, cx| page.editor_value(cx));
    let image_offset = value
        .find("![shot")
        .expect("the image source is in the note");
    let image_top = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(image_offset..image_offset))
        })
        .expect("the image line is laid out")
        .origin
        .y;
    let image_left = live.origin.x + px(1.5 * theme::font_note());
    let image_center = Point::new(image_left + px(80.), image_top + px(60.));

    cx.simulate_mouse_down(image_center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(image_center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_some(),
        "right-clicking the rendered image opens the app menu"
    );
    assert!(
        bounds(cx, "image-menu-copy-image").is_some(),
        "the menu offers Copy as image"
    );
    assert!(
        bounds(cx, "kbd:ctrl-c").is_none(),
        "the kit editor menu does not open behind the image menu"
    );

    click(cx, "image-menu-copy-image");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as image writes the clipboard");
    assert_eq!(item.entries.len(), 1, "one image entry: {item:?}");
    match &item.entries[0] {
        gpui::ClipboardEntry::Image(image) => {
            assert_eq!(image.bytes, PNG_BYTES, "the source file's own bytes");
            assert_eq!(image.format, gpui::ImageFormat::Png);
        }
        other => panic!("expected an image entry, got {other:?}"),
    }
    assert!(
        bounds(cx, "image-menu").is_none(),
        "copying closes the image menu"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("copied image"),
    );

    let plain_offset = value
        .find("plain line")
        .expect("the plain line is in the note");
    let plain_bounds = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(plain_offset..plain_offset + "plain line".len()))
        })
        .expect("the plain line is laid out");
    let plain_point = Point::new(
        plain_bounds.origin.x + px(4.),
        plain_bounds.origin.y + plain_bounds.size.height / 2.,
    );
    cx.simulate_mouse_down(plain_point, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(plain_point, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_none(),
        "a text line does not open the image menu"
    );
    assert!(
        bounds(cx, "kbd:ctrl-c").is_some(),
        "the kit editor menu still opens on plain text"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_vault_root_embed_renders_and_offers_its_image_menu(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-vault-root-image");
    let notes = home.join("notes");
    let alpha = notes.join("projects/alpha");
    std::fs::create_dir_all(&alpha).unwrap();
    // Obsidian keeps pasted attachments at the vault root by default; the
    // note itself lives in a nested project folder.
    std::fs::write(notes.join("Pasted image 20261222145909.png"), PNG_BYTES).unwrap();
    let note = alpha.join("To Do.md");
    std::fs::write(
        &note,
        "# Note\n\n- [ ] merge editor ![[Pasted image 20261222145909.png|80x40]] end\n\nplain line\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(notes.clone()),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| editor.update(cx, |state, cx| state.focus(window, cx)));
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }

    let value = page.read_with(cx, |page, cx| page.editor_value(cx));
    let markdown = "![[Pasted image 20261222145909.png|80x40]]";
    let image_offset = value
        .find(markdown)
        .expect("the embed source is in the note");
    let image_bounds = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(image_offset..image_offset + markdown.len()))
        })
        .expect("the inline image is laid out");
    let row_bottom = image_bounds.origin.y + image_bounds.size.height;
    let image_center = Point::new(
        image_bounds.origin.x + px(40.),
        row_bottom - px(40.) + px(20.),
    );

    cx.simulate_mouse_down(image_center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(image_center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_some(),
        "a bare embed at the vault root renders as an image"
    );
    click(cx, "image-menu-copy-image");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as image writes the clipboard");
    match &item.entries[0] {
        gpui::ClipboardEntry::Image(image) => {
            assert_eq!(image.bytes, PNG_BYTES, "the vault-root file's own bytes");
        }
        other => panic!("expected an image entry, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn right_clicking_an_inline_image_opens_its_menu(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-inline-image-menu");
    let alpha = home.join("notes/projects/alpha");
    let assets = alpha.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("shot.png"), PNG_BYTES).unwrap();
    let note = alpha.join("image.md");
    std::fs::write(
        &note,
        "# Note\n\nBefore ![dot|80x40](assets/shot.png) after\n\n- item ![bullet|80x40](assets/shot.png) end\n\n> quote ![quoted|80x40](assets/shot.png) done\n\nplain line\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| editor.update(cx, |state, cx| state.focus(window, cx)));
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }

    let value = page.read_with(cx, |page, cx| page.editor_value(cx));
    let markdown = "![dot|80x40](assets/shot.png)";
    let image_offset = value
        .find(markdown)
        .expect("the inline image is in the note");
    let image_bounds = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(image_offset..image_offset + markdown.len()))
        })
        .expect("the inline image is laid out");
    // the kit bottom-aligns the image to its row; |80x40 is 80 wide, 40 tall
    let row_bottom = image_bounds.origin.y + image_bounds.size.height;
    let image_center = Point::new(
        image_bounds.origin.x + px(40.),
        row_bottom - px(40.) + px(20.),
    );

    cx.simulate_mouse_down(image_center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(image_center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_some(),
        "right-clicking the inline image opens the app menu"
    );
    assert!(
        bounds(cx, "image-menu-copy-image").is_some(),
        "the menu offers Copy as image"
    );
    assert!(
        bounds(cx, "kbd:ctrl-c").is_none(),
        "the kit editor menu does not open behind the image menu"
    );

    click(cx, "image-menu-copy-image");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as image writes the clipboard");
    assert_eq!(item.entries.len(), 1, "one image entry: {item:?}");
    match &item.entries[0] {
        gpui::ClipboardEntry::Image(image) => {
            assert_eq!(image.bytes, PNG_BYTES, "the source file's own bytes");
            assert_eq!(image.format, gpui::ImageFormat::Png);
        }
        other => panic!("expected an image entry, got {other:?}"),
    }
    assert!(
        bounds(cx, "image-menu").is_none(),
        "copying closes the image menu"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("copied image"),
    );

    // With the caret touching the image its Markdown source is revealed in
    // front of the picture; the rendered target moves right of the source.
    editor.update(cx, |state, cx| {
        state.set_selected_range(image_offset + 2..image_offset + 2, cx)
    });
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    let revealed_bounds = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(image_offset..image_offset + markdown.len()))
        })
        .expect("the revealed inline image is laid out");
    let revealed_bottom = revealed_bounds.origin.y + revealed_bounds.size.height;
    let revealed_left = revealed_bounds.origin.x + revealed_bounds.size.width;
    let revealed_center = Point::new(revealed_left + px(40.), revealed_bottom - px(40.) + px(20.));

    cx.simulate_mouse_down(revealed_center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(revealed_center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_some(),
        "right-clicking the revealed inline image opens the app menu"
    );
    assert!(
        bounds(cx, "image-menu-copy-image").is_some(),
        "the revealed inline menu offers Copy as image"
    );
    click(cx, "image-menu-copy-image");
    assert!(
        bounds(cx, "image-menu").is_none(),
        "copying the revealed inline image closes the menu"
    );

    // Inline images inside a list item and a quote flow with their text.
    for markdown in [
        "![bullet|80x40](assets/shot.png)",
        "![quoted|80x40](assets/shot.png)",
    ] {
        let offset = value
            .find(markdown)
            .expect("the inline image is in the note");
        let flowed = editor
            .read_with(cx, |state, _| {
                state.range_to_bounds(&(offset..offset + markdown.len()))
            })
            .expect("the flowed image is laid out");
        let row_bottom = flowed.origin.y + flowed.size.height;
        let center = Point::new(flowed.origin.x + px(40.), row_bottom - px(40.) + px(20.));
        cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| drop(window.draw(cx)));
        assert!(
            bounds(cx, "image-menu").is_some(),
            "right-clicking {markdown} opens the app menu"
        );
        click(cx, "image-menu-copy-image");
    }

    let text_offset = value.find("Before").expect("the text before the image");
    let text_bounds = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(text_offset..text_offset + "Before".len()))
        })
        .expect("the text is laid out");
    let text_point = Point::new(
        text_bounds.origin.x + px(4.),
        text_bounds.origin.y + text_bounds.size.height / 2.,
    );
    cx.simulate_mouse_down(text_point, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(text_point, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_none(),
        "right-clicking surrounding text does not open the image menu"
    );
    assert!(
        bounds(cx, "kbd:ctrl-c").is_some(),
        "the kit editor menu still opens on surrounding text"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn right_clicking_a_revealed_image_opens_its_menu(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-revealed-image-menu");
    let alpha = home.join("notes/projects/alpha");
    let assets = alpha.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("shot.png"), PNG_BYTES).unwrap();
    let note = alpha.join("image.md");
    std::fs::write(
        &note,
        "# Note\n\n![shot|160x120](assets/shot.png)\n\nplain line\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| editor.update(cx, |state, cx| state.focus(window, cx)));
    let value = page.read_with(cx, |page, cx| page.editor_value(cx));
    let image_offset = value
        .find("![shot")
        .expect("the image source is in the note");
    // put the caret inside the image's markdown line so its source is revealed
    editor.update(cx, |state, cx| {
        state.set_selected_range(image_offset + 2..image_offset + 2, cx)
    });
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }

    let live = bounds(cx, "notes-live").expect("the live editor is drawn");
    let source_bounds = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(image_offset..image_offset))
        })
        .expect("the revealed source line is laid out");
    let image_top = source_bounds.origin.y + source_bounds.size.height;
    let image_left = live.origin.x + px(1.5 * theme::font_note());
    // Click near the bottom of the rendered picture: a caret-top rectangle
    // (the pre-reveal rule) would end one line-height above here and miss.
    let image_center = Point::new(image_left + px(80.), image_top + px(108.));

    cx.simulate_mouse_down(image_center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(image_center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "image-menu").is_some(),
        "right-clicking the revealed image opens the app menu"
    );
    assert!(
        bounds(cx, "image-menu-copy-image").is_some(),
        "the menu offers Copy as image"
    );
    assert!(
        bounds(cx, "kbd:ctrl-c").is_none(),
        "the kit editor menu does not open behind the image menu"
    );

    click(cx, "image-menu-copy-image");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as image writes the clipboard");
    match &item.entries[0] {
        gpui::ClipboardEntry::Image(image) => {
            assert_eq!(image.bytes, PNG_BYTES, "the source file's own bytes");
            assert_eq!(image.format, gpui::ImageFormat::Png);
        }
        other => panic!("expected an image entry, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn image_menu_copies_markdown_and_closes_on_navigation_and_escape(cx: &mut TestAppContext) {
    fn right_press(cx: &mut VisualTestContext, point: Point<Pixels>) {
        cx.simulate_mouse_down(point, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(point, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| drop(window.draw(cx)));
    }

    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-image-menu-lifecycle");
    let alpha = home.join("notes/projects/alpha");
    let assets = alpha.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("shot.png"), PNG_BYTES).unwrap();
    let note = alpha.join("image.md");
    let markdown = "![shot|160x120](assets/shot.png)";
    std::fs::write(
        &note,
        format!(
            "# Note\n\n{markdown}\n\n![r](https://example.com/a.png)\n\n![gone](assets/missing.png)\n\nplain line\n"
        ),
    )
    .unwrap();
    std::fs::write(alpha.join("other.md"), "# Other\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| editor.update(cx, |state, cx| state.focus(window, cx)));
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }

    let live = bounds(cx, "notes-live").expect("the live editor is drawn");
    let value = page.read_with(cx, |page, cx| page.editor_value(cx));
    let image_offset = value
        .find(markdown)
        .expect("the image source is in the note");
    let image_top = editor
        .read_with(cx, |state, _| {
            state.range_to_bounds(&(image_offset..image_offset))
        })
        .expect("the image line is laid out")
        .origin
        .y;
    let image_left = live.origin.x + px(1.5 * theme::font_note());
    let image_point = Point::new(image_left + px(80.), image_top + px(60.));

    right_press(cx, image_point);
    assert!(
        bounds(cx, "image-menu").is_some(),
        "right-clicking the block image opens the image menu"
    );
    assert!(
        bounds(cx, "image-menu-copy-markdown").is_some(),
        "the menu offers Copy as Markdown"
    );
    assert!(
        bounds(cx, "image-menu-copy-image").is_some(),
        "the local image also offers Copy as image"
    );

    click(cx, "image-menu-copy-markdown");
    assert!(
        bounds(cx, "image-menu").is_none(),
        "Copy as Markdown closes the menu"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("copied as Markdown"),
        "the notice names the copied format"
    );
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as Markdown writes the clipboard");
    assert_eq!(item.entries.len(), 1, "one string entry: {item:?}");
    match &item.entries[0] {
        gpui::ClipboardEntry::String(text) => {
            assert_eq!(text.text.to_string(), markdown, "the image's exact source");
        }
        other => panic!("expected a string entry, got {other:?}"),
    }

    // Escape closes the menu, leaves the caret where it was, and keeps the
    // keyboard in the editor.
    let caret_before = page.read_with(cx, |page, cx| page.editor_selected_range(cx));
    let editor_focus = editor.read_with(cx, |state, _| state.focus_handle().clone());
    right_press(cx, image_point);
    assert!(bounds(cx, "image-menu").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "image-menu").is_none(),
        "Escape closes the image menu"
    );
    assert!(
        cx.update(|window, _| editor_focus.is_focused(window)),
        "Escape returns the keyboard to the editor"
    );
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_selected_range(cx)),
        caret_before,
        "Escape assigns no selection change beyond the editor's own"
    );

    // A caret move drops the menu without acting.
    right_press(cx, image_point);
    assert!(bounds(cx, "image-menu").is_some());
    let plain_offset = value
        .find("plain line")
        .expect("the plain line is in the note");
    editor.update(cx, |state, cx| {
        state.set_selected_range(plain_offset..plain_offset, cx);
    });
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    assert!(
        bounds(cx, "image-menu").is_none(),
        "a caret move closes the image menu"
    );

    // An outside left press on the scrim closes it.
    right_press(cx, image_point);
    assert!(bounds(cx, "image-menu").is_some());
    let outside = Point::new(
        live.origin.x + live.size.width - px(20.),
        live.origin.y + live.size.height - px(20.),
    );
    cx.simulate_click(outside, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "image-menu").is_none(),
        "an outside left press closes the image menu"
    );

    // And an outside right press does too.
    right_press(cx, image_point);
    assert!(bounds(cx, "image-menu").is_some());
    cx.simulate_mouse_down(outside, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(outside, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "image-menu").is_none(),
        "an outside right press closes the image menu"
    );

    // Switching section drops the menu without touching the clipboard.
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel".into())));
    right_press(cx, image_point);
    assert!(bounds(cx, "image-menu").is_some());
    cx.simulate_keystrokes("ctrl-,");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_none(),
        "Ctrl+, left the Notes section"
    );
    assert!(
        bounds(cx, "image-menu").is_none(),
        "a section switch drops the image menu"
    );
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("the sentinel clipboard item");
    let copied = item.entries.iter().find_map(|entry| match entry {
        gpui::ClipboardEntry::String(text) => Some(text.text.to_string()),
        _ => None,
    });
    assert_eq!(
        copied.as_deref(),
        Some("sentinel"),
        "switching section copies nothing"
    );

    cx.simulate_keystrokes("ctrl-,");
    cx.run_until_parked();
    cx.update(|window, cx| editor.update(cx, |state, cx| state.focus(window, cx)));
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }

    // Remote and missing local sources keep the kit's editor menu and never
    // open an image menu.
    for absent in [
        "![r](https://example.com/a.png)",
        "![gone](assets/missing.png)",
    ] {
        let offset = value.find(absent).expect("the source line is in the note");
        let line = editor
            .read_with(cx, |state, _| {
                state.range_to_bounds(&(offset..offset + absent.len()))
            })
            .unwrap_or_else(|| panic!("{absent} is laid out"));
        let point = Point::new(
            line.origin.x + px(4.),
            line.origin.y + line.size.height / 2.,
        );
        right_press(cx, point);
        assert!(
            bounds(cx, "image-menu").is_none(),
            "right-clicking {absent} opens no image menu"
        );
        assert!(
            bounds(cx, "kbd:ctrl-c").is_some(),
            "right-clicking {absent} leaves the kit editor menu"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| drop(window.draw(cx)));
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn ctrl_f_opens_find_and_selects_the_first_match(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    // main.rs registers this; the probe builds the window directly
    cx.update(|cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "ctrl-f",
            warp_notes::ui::notes::OpenFind,
            None,
        )]);
    });

    let home = temp_home("warpnotes-probe-find");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: Some(home.join("notes/projects/alpha/note.md")),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the design's Ctrl+F opens the bar on the open note
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-find-bar").is_some(),
        "Ctrl+F opens the find bar"
    );

    // typing walks the editor's text: the first "world" is selected (byte 16)
    cx.simulate_input("world");
    cx.run_until_parked();
    let selected = cx.read_entity(&page, |page, cx| page.editor_selected_range(cx));
    assert_eq!(
        selected,
        16..21,
        "the first match is selected in the editor"
    );

    // Escape closes it and gives the editor the keyboard back
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-find-bar").is_none(),
        "Escape closes the find bar"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// The list head's counts and the pinned rows read the note paths cached
/// with the tree, and window activation walks the store on the background
/// executor: before NT3 each of those was a full re-walk of the store on the
/// UI thread, per frame for the counts.
///
/// The per-frame half is asserted against the cache's own build counter, not
/// against the summary string: the old probe read `"3 notes · 0 pinned"`,
/// which a full walk of a three-note tree also answers, so it passed while
/// `pinned_rows` allocated a `PathBuf` per note on every frame.
#[gpui::test]
fn the_counts_and_a_refresh_do_not_walk_the_tree_per_frame(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-walk-cache");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the counts are settled from the installed tree without a second walk
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "3 notes · 0 pinned"
    );
    // the drawn tree's note set is built by the install and is the same set a
    // walk would find; the membership tests below are lookups into it
    let installed = page.read_with(cx, |page, _| {
        (
            page.note_membership_builds_for_probe(),
            page.note_membership_for_probe(),
            page.drawn_note_count_by_walk_for_probe(),
        )
    });
    assert_eq!(
        installed.1.len(),
        installed.2,
        "the cached set is the drawn tree's own note count"
    );

    // Refresh returns to its frame before the store is read: the walk runs on
    // the background executor, so the frame that pressed the button still
    // has the old tree and the new note lands on a later frame.
    std::fs::write(alpha.join("fresh.md"), "# Fresh\n").unwrap();
    // the refresh runs synchronously as far as the caller returns: the store
    // walk is handed to the executor, so the cached paths are still the old
    // tree when this call comes back
    cx.update(|window, cx| {
        page.update(cx, |page, cx| page.refresh_from_disk_for_probe(window, cx));
    });
    assert!(
        !cx.read_entity(&page, |page, _| page.note_paths_for_probe())
            .iter()
            .any(|path| path.file_name().and_then(|name| name.to_str()) == Some("fresh.md")),
        "the refresh did not read the store on the frame's own thread"
    );
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-item-fresh.md").is_some(),
        "the background walk still lands the note"
    );
    // and the head's count followed the same install
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "4 notes · 0 pinned"
    );

    // pin the new note: the pinned rows are membership tests against the
    // cached set, so the pin shows up without re-walking
    click(cx, "note-item-fresh.md");
    click_str(cx, "note-actions-fresh.md");
    click(cx, "notes-menu-pin");
    click(cx, "notes-list-scope-pinned");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-item-fresh.md").is_some(),
        "the pinned row draws from the cached paths"
    );
    assert!(bounds(cx, "notes-pinned-empty").is_none());

    // The frame's membership tests — the head's counts and the pinned rows —
    // read the set built with the tree. Repaint the list several times and
    // check neither counter moved: a per-frame walk would move the walk count,
    // and a probe that only asserted the summary string could not tell. The
    // walk count is the one that matters, because the bug was an allocation
    // per note per frame, not a rebuild of a set that did not exist.
    let (builds_before, walks_before) = page.read_with(cx, |page, _| {
        (
            page.note_membership_builds_for_probe(),
            page.note_path_walks_for_probe(),
        )
    });
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    let (builds_after, walks_after) = page.read_with(cx, |page, _| {
        (
            page.note_membership_builds_for_probe(),
            page.note_path_walks_for_probe(),
        )
    });
    assert_eq!(
        builds_after, builds_before,
        "the pinned rows and the counts did not rebuild the membership set per frame"
    );
    assert_eq!(
        walks_after, walks_before,
        "no frame flattened the tree to test a pin's membership"
    );

    // A tag filter hides every note: the membership set follows the drawn
    // view, is rebuilt exactly once by the filter's own install, and the pin
    // count is a lookup rather than `O(pins × notes)`.
    page.update(cx, |page, cx| {
        page.set_tag_filter_for_probe(Some("nothing-carries-this".into()), cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let filtered = page.read_with(cx, |page, _| {
        (
            page.note_membership_builds_for_probe(),
            page.note_membership_for_probe(),
            page.list_summary_for_probe(),
            page.drawn_note_count_by_walk_for_probe(),
        )
    });
    assert_eq!(
        filtered.0,
        builds_before + 1,
        "the filter's install rebuilt the set once"
    );
    assert!(filtered.1.is_empty(), "no note carries that tag");
    assert_eq!(
        filtered.1.len(),
        filtered.3,
        "and the set still matches the drawn tree"
    );
    assert_eq!(
        filtered.2, "0 of 4 notes · #nothing-carries-this",
        "the head counts the filtered view"
    );
    let (builds_filtered, walks_filtered) = page.read_with(cx, |page, _| {
        (
            page.note_membership_builds_for_probe(),
            page.note_path_walks_for_probe(),
        )
    });
    for _ in 0..3 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    let (builds_after, walks_after) = page.read_with(cx, |page, _| {
        (
            page.note_membership_builds_for_probe(),
            page.note_path_walks_for_probe(),
        )
    });
    assert_eq!(
        builds_after, builds_filtered,
        "a filtered frame reads the set too, and does not rebuild it per pin"
    );
    assert_eq!(
        walks_after, walks_filtered,
        "a filtered frame does not walk the tree per pin"
    );
    page.update(cx, |page, cx| page.set_tag_filter_for_probe(None, cx));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let _ = std::fs::remove_dir_all(&home);
}

/// A full pin list refuses the new pin, naming the note that would have fallen
/// off — it does not evict the oldest one in silence.
///
/// Search, tags and backlinks all announce their caps; the pins' 200 was a
/// bare `truncate`, so the note at the end of the list disappeared with no
/// word and the pin count in the head stayed at 200. The refusal is the same
/// `NoticeKind::Info` vocabulary those use, and the pin list is untouched.
#[gpui::test]
fn a_full_pin_list_refuses_the_new_pin_and_names_the_one_it_kept(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-pin-cap");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // A full list, oldest last: the last entry is the one a truncate would
    // have dropped. The pins are store-relative, as the prefs hold them.
    let pinned: Vec<String> = (1..=200).map(|n| format!("note-{n:03}.md")).collect();
    let oldest = pinned.last().cloned().expect("the fixture is not empty");
    page.update(cx, |page, _| page.set_pinned_for_probe(pinned.clone()));

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-pin");
    cx.run_until_parked();

    let after = page.read_with(cx, |page, _| page.pinned_for_probe());
    assert_eq!(
        after, pinned,
        "the refusal leaves the pin list exactly as it was"
    );
    assert!(
        !after.iter().any(|entry| entry == "note.md"),
        "the new pin was not added either"
    );
    let notice = page
        .read_with(cx, |page, _| page.notice_text_for_probe())
        .expect("the refusal says something");
    assert!(
        notice.contains("Pin list is full"),
        "the notice names the cap: {notice}"
    );
    assert!(
        notice.contains("note-200"),
        "the notice names the note it kept instead of dropping: {notice}"
    );
    assert!(
        notice.contains(&oldest.trim_end_matches(".md").to_string()) || notice.contains("note-200"),
        "the named note is the one at the end of the list: {notice}"
    );

    // One pinned note fewer makes room: the next press goes through.
    page.update(cx, |page, _| {
        let mut shorter = pinned.clone();
        shorter.pop();
        page.set_pinned_for_probe(shorter);
    });
    cx.update(|window, cx| drop(window.draw(cx)));
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-pin");
    cx.run_until_parked();
    let after = page.read_with(cx, |page, _| page.pinned_for_probe());
    assert_eq!(after.len(), 200, "the press that fits lands");
    assert_eq!(
        after.first().map(String::as_str),
        Some("projects/alpha/note.md"),
        "the newest pin goes to the front, store-relative like the rest"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("note pinned")
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Closing a dialog or a menu hands the keyboard back to the list it was
/// opened over. Before NT5 only the shortcut sheet restored focus, so
/// escaping a rename left the keys on a field that was no longer drawn and
/// the next arrow did nothing until a click.
#[gpui::test]
fn closing_a_dialog_returns_the_keys_to_the_list(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-focus-return");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    let tree_focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    let cursor = page
        .read_with(cx, |page, _| page.tree_cursor_for_probe())
        .expect("the focused tree parked a cursor");

    // the rename prompt: opening it takes the keys, Escape must give them back
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "notes-prompt-card").is_some(),
        "F2 opens the rename prompt"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "notes-prompt-card").is_none(),
        "Escape closes the prompt"
    );
    assert!(
        cx.update(|window, _| tree_focus.is_focused(window)),
        "the tree has the keys back after the prompt closes"
    );
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    assert_ne!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(cursor.clone()),
        "the arrow moves the tree cursor instead of going nowhere"
    );

    // the row menu's scrim is the same promise
    let row_cursor = page.read_with(cx, |page, _| page.tree_cursor_for_probe());
    right_click(cx, "note-item-note.md");
    assert!(bounds(cx, "notes-row-menu").is_some());
    cx.simulate_click(Point::new(px(900.), px(600.)), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "notes-row-menu").is_none(),
        "a press outside dismisses the row menu"
    );
    assert!(
        cx.update(|window, _| tree_focus.is_focused(window)),
        "the tree has the keys back after the row menu closes"
    );
    let before_arrow = page.read_with(cx, |page, _| page.tree_cursor_for_probe());
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    assert_ne!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        before_arrow,
        "the tree answers the next arrow after the menu closes"
    );
    let _ = row_cursor;

    // and the Trash dialog, opened from Settings
    click(cx, "rail-settings");
    click(cx, "settings-trash-open");
    assert!(bounds(cx, "notes-trash-dialog").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "notes-trash-dialog").is_none(),
        "Escape closes the Trash dialog"
    );
    let page_focus = page.read_with(cx, |page, _| page.page_focus_handle());
    assert!(
        cx.update(|window, _| page_focus.is_focused(window)),
        "with the list out of the section, the page root takes the keys"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The find bar counts matches of the text that is on screen: before NT2 the
/// count and the byte ranges were walked only when the term changed, so any
/// edit (typing, the format bar, Undo, a reload) left Enter selecting offsets
/// of a document that no longer existed.
#[gpui::test]
fn the_find_count_follows_an_edit(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    cx.update(|cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "ctrl-f",
            warp_notes::ui::notes::OpenFind,
            None,
        )]);
    });

    let home = temp_home("warpnotes-probe-find-stale");
    let note = home.join("notes/projects/alpha/note.md");
    std::fs::write(&note, "# Note\n\nneedle one\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_input("needle");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.find_hit_count_for_probe()),
        1,
        "one needle in the seeded note"
    );

    // editing the document moves the count: a stale bar would still say 1
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| {
        let text = editor.read(cx).value().to_string();
        editor.update(cx, |state, cx| {
            state.replace_all(format!("{text}needle two\n"), window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.find_hit_count_for_probe()),
        2,
        "the count follows the text the user just typed"
    );

    // Enter walks the recomputed matches, so the second one is now reachable
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let second = page.read_with(cx, |page, cx| page.editor_selected_range(cx));
    page.read_with(cx, |page, cx| {
        assert_eq!(
            &page.editor_value(cx)[second.clone()],
            "needle",
            "Enter selects a match of the current text: {second:?}"
        );
    });
    assert!(
        second.start > 16,
        "the second match is later in the document: {second:?}"
    );

    // a format-bar op is an edit too: the bar's own bold wraps nothing here,
    // so type the same term into the new text and watch the count settle
    cx.update(|window, cx| {
        let text = editor.read(cx).value().to_string();
        editor.update(cx, |state, cx| {
            state.replace_all(format!("{text}needle three\n"), window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.find_hit_count_for_probe()),
        3,
        "every further edit recomputes the matches"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let _ = std::fs::remove_dir_all(&home);
}

/// A store with thousands of notes must cost what a small one costs: the tree
/// is virtualized, so only the rows in the viewport are laid out. Before the
/// `uniform_list` change every note became an element on every frame.
#[gpui::test]
fn a_large_store_lays_out_only_the_visible_rows(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    let home = std::env::temp_dir().join(format!("warpnotes-probe-large-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let notes = home.join("notes/projects/alpha");
    std::fs::create_dir_all(&notes).unwrap();
    point_prefs_at(&home);
    // 2000 notes: comfortably more than a viewport can show
    for ix in 0..2000 {
        std::fs::write(notes.join(format!("note-{ix:04}.md")), "# t\n").unwrap();
    }

    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the first rows are on screen
    assert!(
        bounds(cx, "note-item-note-0000.md").is_some(),
        "the top of the tree renders",
    );
    // and the far end of the list is not laid out at all: with 2000 rows and a
    // 700px window, the virtualized list stops long before the last note
    assert!(
        bounds(cx, "note-item-note-1999.md").is_none(),
        "rows past the viewport are never built",
    );
    let visible = (0..2000)
        .filter(|ix| {
            let selector: &'static str =
                Box::leak(format!("note-item-note-{ix:04}.md").into_boxed_str());
            bounds(cx, selector).is_some()
        })
        .count();
    assert!(
        visible < 60,
        "a 700px pane lays out a screenful, not the store ({visible} rows)",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Search lives in the title bar, not the list: the field is the design's one
/// search control, and its results are a popup under it — the tree keeps its
/// scroll and selection while you type. The popup is capped, so a broad term
/// matching the whole store never builds hundreds of rows.
#[gpui::test]
fn search_sits_in_the_titlebar_and_caps_its_popup(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    let home = std::env::temp_dir().join(format!("warpnotes-probe-hits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let notes = home.join("notes/projects/alpha");
    std::fs::create_dir_all(&notes).unwrap();
    point_prefs_at(&home);
    // every file matches the term, by name and by body
    for ix in 0..600 {
        std::fs::write(
            notes.join(format!("shared-{ix:04}.md")),
            format!("# shared {ix}\n\nshared body {ix}\n"),
        )
        .unwrap();
    }

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the search field is in the title bar, and the list pane has none
    let field = bounds(cx, "notes-search-field").expect("the search field is in the title bar");
    // the design puts it centred: two flexible columns, the field between them
    let window_centre = cx.update(|window, _| window.viewport_size().width) / 2.;
    let field_centre = field.origin.x + field.size.width / 2.;
    assert!(
        (field_centre - window_centre).abs() < px(2.),
        "the search field sits on the window's centre \
         (field centre {field_centre:?}, window centre {window_centre:?})",
    );
    assert!(
        bounds(cx, "field-search").is_none(),
        "the list pane no longer carries a search field",
    );

    // with nothing typed there is no popup over the tree
    assert!(
        bounds(cx, "notes-search-popup").is_none(),
        "an empty field draws no popup",
    );

    // the search the page runs on a keystroke, run straight: the field's
    // Change path debounces on a real timer, which a headless probe has no
    // reason to wait out for a result set
    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("shared", window, cx));
        page.update(cx, |page, cx| {
            page.run_search_for_probe("shared".into(), cx)
        });
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let hits = cx.read_entity(&page, |page, cx| page.search_hit_count(cx));
    assert_eq!(hits, 600, "the search matched every seeded note");

    // the results are the title bar's popup, capped: a glance, not a list
    let popup = bounds(cx, "notes-search-popup").expect("a term with matches opens the popup");
    let field = bounds(cx, "notes-search-field").expect("the field");
    assert!(
        (popup.origin.x - field.origin.x).abs() < px(2.),
        "the popup hangs off the field's left edge ({popup:?} vs {field:?})",
    );
    assert!(
        (popup.size.width - field.size.width).abs() < px(2.),
        "the popup is the field's width ({popup:?} vs {field:?})",
    );
    assert!(
        popup.origin.y >= field.origin.y + field.size.height - px(1.),
        "the popup sits under the field ({popup:?} vs {field:?})",
    );
    // the tree is still the list underneath, so the pane keeps working
    assert!(
        bounds(cx, "notes-tree-rows").is_some(),
        "the tree stays the list while the popup shows",
    );
    // The store enumerates files in `readdir` order, not by name, so count
    // what the popup laid out rather than naming a row.
    let built = (0..600)
        .filter(|ix| {
            let selector: &'static str =
                Box::leak(format!("notes-search-hit-shared-{ix:04}").into_boxed_str());
            bounds(cx, selector).is_some()
        })
        .count();
    assert!(built > 0, "the popup lists its matches");
    assert!(
        built <= 8,
        "the popup caps its rows rather than building 600 ({built})",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The status bar's counts scan the whole note, and the bar re-renders on
/// every caret move — so they are cached against the editor's revision. This
/// pins that: a redraw with no edit reuses the cached counts, and an edit
/// recomputes them.
#[gpui::test]
fn status_counts_are_cached_until_the_text_changes(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-stats");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-note.md");

    let (words, chars, lines, revision) = cx.read_entity(&page, |page, _| page.text_stats());
    assert!(words > 0, "the open note was counted");
    assert!(chars >= words, "chars cover the words");
    assert!(lines > 0, "the note has lines");
    let revision = revision.expect("the counts carry the revision they came from");

    // a redraw with nothing typed keeps the cached numbers and revision
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let (w2, c2, l2, r2) = cx.read_entity(&page, |page, _| page.text_stats());
    assert_eq!((w2, c2, l2), (words, chars, lines), "no edit, no recount");
    assert_eq!(r2, Some(revision), "the cached revision still stands");

    // typing moves the revision, so the next frame recounts
    click(cx, "notes-editor-column");
    cx.simulate_input("one two three four");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let (w3, _, _, r3) = cx.read_entity(&page, |page, _| page.text_stats());
    assert!(w3 > words, "typed words reach the count ({w3} vs {words})",);
    assert_ne!(r3, Some(revision), "the revision followed the edit");

    let _ = std::fs::remove_dir_all(&home);
}

/// Saving is automatic: a second of typing silence writes the note, and no
/// surface carries a save step. The debounce rides the test clock.
#[gpui::test]
fn edits_autosave_after_the_debounce(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-autosave");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-note.md");

    let note = home.join("notes/projects/alpha/note.md");
    let on_disk = std::fs::read_to_string(&note).unwrap();
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("typed without saving");
    cx.run_until_parked();

    // the write waits out the idle second, not the keystroke
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        on_disk,
        "the debounce has not run yet"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    let saved = std::fs::read_to_string(&note).unwrap();
    assert!(
        saved.contains("typed without saving"),
        "the idle second wrote the note: {saved:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A note changed externally is never overwritten by autosave: the conflict
/// bar offers Reload / Overwrite, and only Overwrite replaces the disk copy
/// (audit A1).
#[gpui::test]
fn an_external_edit_becomes_a_conflict_not_a_silent_overwrite(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-conflict");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("typed locally");
    cx.run_until_parked();

    // an editor outside the app writes the same note
    std::fs::write(&note, "# Note\n\nEXTERNAL\n").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Note\n\nEXTERNAL\n",
        "autosave must not overwrite the external copy"
    );
    assert!(
        bounds(cx, "note-conflict").is_some(),
        "the conflict bar must offer a choice"
    );
    assert!(
        page.read_with(cx, |page, cx| page.is_dirty(cx)),
        "the local buffer stays unsaved"
    );

    eprintln!(
        "before overwrite: bounds={:?} disk={:?}",
        bounds(cx, "conflict-overwrite"),
        std::fs::read_to_string(&note)
    );
    click(cx, "conflict-overwrite");
    eprintln!("after overwrite: disk={:?}", std::fs::read_to_string(&note));
    assert!(
        std::fs::read_to_string(&note)
            .unwrap()
            .contains("typed locally"),
        "Overwrite is the deliberate path that replaces the disk copy"
    );
    assert!(bounds(cx, "note-conflict").is_none());
    assert!(!page.read_with(cx, |page, cx| page.is_dirty(cx)));

    // ...and Reload drops the local buffer instead
    let live = bounds(cx, "notes-live").expect("the live editor still renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.simulate_input(" again");
    cx.run_until_parked();
    std::fs::write(&note, "# Note\n\nEXTERNAL2\n").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(bounds(cx, "note-conflict").is_some());
    click(cx, "conflict-reload");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Note\n\nEXTERNAL2\n",
        "Reload keeps the disk copy"
    );
    assert!(!page.read_with(cx, |page, cx| page.is_dirty(cx)));
    assert!(bounds(cx, "note-conflict").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn window_title_follows_the_open_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-title");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert_eq!(
        cx.window_title().as_deref(),
        Some("Warp Notes"),
        "a window with no note keeps the app title"
    );
    click(cx, "note-item-note.md");
    assert_eq!(
        cx.window_title().as_deref(),
        Some("note.md — Warp Notes"),
        "the title follows the open note"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The OS title carries running work, in the family's `<activity> — <app>`
/// order, and returns to the note (or the app) when the job lands.
#[gpui::test]
fn window_title_states_the_activity_while_a_job_runs(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-title-activity");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the store search's in-flight flag is what the activity line reads; a
    // headless frame never catches the real debounced walk mid-flight
    page.update(cx, |page, cx| page.set_search_running_for_probe(true, cx));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        cx.window_title().as_deref(),
        Some("Searching — Warp Notes"),
        "a running job leads the OS title"
    );

    // the job lands and the window is idle again, so the app name returns
    page.update(cx, |page, cx| page.set_search_running_for_probe(false, cx));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        cx.window_title().as_deref(),
        Some("Warp Notes"),
        "the title drops the activity when the job lands"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn refresh_sees_an_externally_created_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-refresh");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let notes = home.join("notes/projects/alpha");
    std::fs::write(notes.join("fresh.md"), "# Fresh\n").unwrap();
    assert!(
        bounds(cx, "note-item-fresh.md").is_none(),
        "the tree is stale until refresh"
    );
    click(cx, "notes-refresh");
    assert!(
        bounds(cx, "note-item-fresh.md").is_some(),
        "refresh picks up a note created outside the app"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// "Collapse all" is a fold the next launch must honour: it clears the set
/// and saves it, so a restart does not re-expand every folder.
#[gpui::test]
fn collapse_all_is_remembered_for_the_next_launch(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-collapse");
    let prefs_path = home.join("settings.json");
    // the whole store, so a folder is a row that can be expanded by hand
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: true,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // expand a folder by hand, then collapse everything
    click(cx, "note-item-projects");
    cx.run_until_parked();
    let before: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&prefs_path).unwrap()).unwrap();
    assert!(
        !before["expanded"].as_array().unwrap().is_empty(),
        "expanding a folder remembers it: {before}"
    );
    click(cx, "notes-collapse-all");
    cx.run_until_parked();
    let after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&prefs_path).unwrap()).unwrap();
    assert_eq!(
        after["expanded"].as_array().map(Vec::len),
        Some(0),
        "Collapse all saves the empty fold: {after}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The store is polled, not only re-read on activation: a file another
/// program writes appears on its own, and an unchanged store costs nothing.
#[gpui::test]
fn the_poll_sees_an_external_write_without_an_activation(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-poll");
    let notes = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "3 notes · 0 pinned"
    );

    // an editor beside the app writes a note; no refresh button, no
    // activation — one poll interval later the row is there
    std::fs::write(notes.join("polled.md"), "# Polled\n").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-item-polled.md").is_some(),
        "the poll lands a note written outside the app"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "4 notes · 0 pinned",
        "the head's count followed the same install"
    );

    // an unchanged store is not re-installed: the poll's frames leave the
    // tree's own `Arc` alone, so the rows keep their identity and nothing
    // repaints for a walk that found the same files
    let before = page.read_with(cx, |page, _| page.tree_identity_for_probe());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_identity_for_probe()),
        before,
        "a poll that found no change installs no new tree"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn refresh_reloads_a_clean_open_note_and_conflicts_a_dirty_one(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-refresh-conflict");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    std::fs::write(&note, "# Note\n\nchanged outside\n").unwrap();
    click(cx, "notes-refresh");
    page.read_with(cx, |page, cx| {
        assert!(
            page.editor_value(cx).contains("changed outside"),
            "a clean buffer follows the disk: {:?}",
            page.editor_value(cx)
        );
    });
    assert!(
        bounds(cx, "note-conflict").is_none(),
        "a clean reload is not a conflict"
    );

    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("typed locally");
    cx.run_until_parked();
    std::fs::write(&note, "# Note\n\nchanged again outside\n").unwrap();
    click(cx, "notes-refresh");
    assert!(
        bounds(cx, "note-conflict").is_some(),
        "a dirty buffer becomes a conflict instead of being overwritten"
    );
    page.read_with(cx, |page, cx| {
        assert!(page.editor_value(cx).contains("typed locally"));
    });

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn rename_updates_disk_editor_and_prefs(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-rename");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-rename");
    set_prompt(cx, &page, "renamed");
    click(cx, "notes-prompt-confirm");

    let alpha = home.join("notes/projects/alpha");
    assert!(!alpha.join("note.md").exists(), "the old name is gone");
    assert_eq!(
        std::fs::read_to_string(alpha.join("renamed.md")).unwrap(),
        "# Note\n\nHello **world**.\n"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("renamed.md")));
    });
    assert_eq!(
        cx.window_title().as_deref(),
        Some("renamed.md — Warp Notes"),
        "the title follows the renamed note"
    );
    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(
        prefs["open_note"], "projects/alpha/renamed.md",
        "the remembered note follows the rename"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The find bar's cache is keyed on the note it walked, and a rename rewrites
/// that note's path without touching its text. If the key is not rewritten
/// with it, the next frame reads the rename as "another document" and throws
/// the matches away — a bar that says "No matches" over text that never moved.
#[gpui::test]
fn renaming_the_open_note_keeps_the_find_matches(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    // main.rs registers this; the probe builds the window directly
    cx.update(|cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "ctrl-f",
            warp_notes::ui::notes::OpenFind,
            None,
        )]);
    });
    let home = temp_home("warpnotes-probe-rename-find");
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("note.md"), "# Note\n\nneedle and needle.\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // a find with the bar open, over a term the note really carries
    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("needle");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.find_hit_count_for_probe()),
        2,
        "the probe found both needles first"
    );

    // the rename lands with the find bar still open over the note — the
    // verb is reachable from the row menu while the bar owns the field
    let renamed = alpha.join("renamed.md");
    let target = alpha.join("note.md");
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.rename_through_prompt_for_probe(target, "renamed", window, cx);
        });
    });
    draw(cx);
    assert!(renamed.is_file(), "the rename landed on disk");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(renamed),
        "the editor follows the renamed note"
    );
    assert!(
        bounds(cx, "notes-find-bar").is_some(),
        "the bar is still open over the renamed note"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.find_hit_count_for_probe()),
        2,
        "the matches belong to the text, which did not move with the file"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn move_note_updates_the_open_path(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-move");
    let alpha = home.join("notes/projects/alpha");
    std::fs::create_dir_all(alpha.join("archive")).unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-move");
    // the free-text path prompt is gone: the card lists the real folders, so
    // this old scenario drives the picker instead (the scope root is row 0)
    set_folder_picker(cx, &page, "archive");
    click(cx, "folder-picker-row-0");

    assert!(!alpha.join("note.md").exists());
    assert_eq!(
        std::fs::read_to_string(alpha.join("archive/note.md")).unwrap(),
        "# Note\n\nHello **world**.\n"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("archive/note.md")));
    });
    assert_eq!(cx.window_title().as_deref(), Some("note.md — Warp Notes"));

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn duplicate_opens_a_unique_copy_and_new_folder_expands(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-copy-folder");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-duplicate");
    let alpha = home.join("notes/projects/alpha");
    assert_eq!(
        std::fs::read_to_string(alpha.join("note copy.md")).unwrap(),
        "# Note\n\nHello **world**.\n"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("note copy.md")));
    });

    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-new-folder");
    set_prompt(cx, &page, "ideas");
    click(cx, "notes-prompt-confirm");
    assert!(alpha.join("ideas").is_dir());
    assert!(
        bounds(cx, "note-item-ideas").is_some(),
        "the new folder is visible under the open repo"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn copy_path_writes_the_store_relative_path(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-copy-path");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-copy-path");
    let item = cx.update(|_, cx| cx.read_from_clipboard()).unwrap();
    let text = item.entries.iter().find_map(|entry| match entry {
        gpui::ClipboardEntry::String(text) => Some(text.text.clone()),
        _ => None,
    });
    assert_eq!(text.as_deref(), Some("projects/alpha/note.md"));

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn trash_undo_restores_the_note_and_reopens_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-undo");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    trash_open_note(cx);
    assert!(!note.exists(), "the live copy is gone");
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), None);
    });
    assert_eq!(cx.window_title().as_deref(), Some("Warp Notes"));
    assert!(
        bounds(cx, "notes-toast-action").is_some(),
        "the toast offers Undo"
    );

    click(cx, "notes-toast-action");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Note\n\nHello **world**.\n"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(note.clone()));
    });
    assert_eq!(cx.window_title().as_deref(), Some("note.md — Warp Notes"));

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn trashing_a_dirty_note_keeps_its_text_for_undo(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-dirty");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("typed before trash");
    cx.run_until_parked();
    trash_open_note(cx);
    assert!(!note.exists());

    click(cx, "notes-toast-action");
    page.read_with(cx, |page, cx| {
        assert!(page.editor_value(cx).contains("typed before trash"));
    });
    assert!(
        std::fs::read_to_string(&note)
            .unwrap()
            .contains("typed before trash")
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn trash_dialog_restores_and_empties(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-dialog");
    let alpha = home.join("notes/projects/alpha");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    trash_open_note(cx);
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-trash");
    assert!(!alpha.join("note.md").exists());
    assert!(!alpha.join("task.md").exists());

    click(cx, "rail-settings");
    click(cx, "settings-trash-open");
    assert!(bounds(cx, "notes-trash-dialog").is_some());
    click_str(cx, "trash-restore-0");
    assert!(alpha.join("task.md").is_file(), "the newest entry is back");

    click(cx, "trash-empty");
    // Empty Trash asks first: the second press is the deed
    click(cx, "trash-empty-confirm");
    assert!(
        warp_notes::trash::list_trash(&home.join("notes")).is_empty(),
        "Empty Trash clears the rest"
    );
    // the card closes itself once the trash is empty, so the Undo the toast
    // offers is not behind the scrim
    assert!(bounds(cx, "notes-trash-dialog").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn trashing_a_folder_closes_the_note_inside(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-folder");
    let alpha = home.join("notes/projects/alpha");
    std::fs::create_dir_all(alpha.join("archive")).unwrap();
    std::fs::write(alpha.join("archive/inside.md"), "inside").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(alpha.join("archive/inside.md")),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click_str(cx, "note-actions-archive");
    click(cx, "notes-menu-trash");
    assert!(!alpha.join("archive").exists());
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), None);
    });

    click(cx, "notes-toast-action");
    assert!(alpha.join("archive/inside.md").is_file());
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("archive/inside.md")));
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// The Trash takes a note's only disk copy. A buffer for a note that is *not*
/// open — a conflict parked by an earlier note switch — has no write and no
/// recovery file unless `trash_path` parks it, so trashing the folder it lives
/// in used to destroy the text outright. The scenario is the exact window the
/// bug was reported in: edit A, let A conflict, switch to B, trash A's folder.
#[gpui::test]
fn trashing_a_folder_parks_the_conflicted_buffer_of_a_note_inside_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-trash-scope");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let alpha = home.join("notes/projects/alpha");
    // the buffer's note lives in a folder of its own, so the exact report is
    // reproduced: the conflicted note is not open, and the Trash takes the
    // folder that holds its only disk copy
    let drafts = alpha.join("drafts");
    std::fs::create_dir_all(&drafts).unwrap();
    let parked = drafts.join("parked.md");
    let other = alpha.join("other.md");
    std::fs::write(drafts.join("inside.md"), "inside\n").unwrap();
    std::fs::write(&parked, "# Parked\n").unwrap();
    std::fs::write(&other, "# Other\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(parked.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    // the recovery folder is this scenario's own: the park must land under the
    // swapped HOME, never the developer's ~/.warp/notes/recovery
    assert!(
        recovery_dir(&home).starts_with(&home),
        "the scenario owns its recovery folder: {}",
        recovery_dir(&home).display()
    );

    // edit A, then let an outside writer claim it: the buffer is parked, not
    // autosaved
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("only copy of this text");
    cx.run_until_parked();
    std::fs::write(&parked, "# Parked\n\nan outside edit\n").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-conflict").is_some(),
        "A's buffer conflicted with the outside edit"
    );
    page.read_with(cx, |page, _| {
        assert!(
            page.parked_buffers_for_probe().contains(&parked),
            "the conflicted buffer is parked for A"
        );
    });

    // switch to B: A is no longer the open note, so the only copy of its text
    // is the `dirty` entry
    click(cx, "note-item-other.md");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(other.clone()));
        assert!(
            page.parked_buffers_for_probe().contains(&parked),
            "A stays parked while B is open"
        );
    });

    // trash the folder A lives in: the disk copy goes with it, so nothing but
    // a recovery file can carry the buffer out
    click_str(cx, "note-actions-drafts");
    click(cx, "notes-menu-trash");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(!drafts.exists(), "the folder went to the Trash");
    page.read_with(cx, |page, _| {
        assert!(
            !page.parked_buffers_for_probe().contains(&parked),
            "A's buffer is no longer waiting in memory"
        );
    });

    let folder = recovery_dir(&home);
    let copies: Vec<String> = std::fs::read_dir(&folder)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        copies
            .iter()
            .any(|body| body.contains("only copy of this text")),
        "A's text reached a recovery copy before the folder left the store: {copies:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn keyboard_tree_moves_and_opens(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tree-keys");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("down down enter");
    page.read_with(cx, |page, _| {
        assert_eq!(page.tree_cursor_for_probe(), Some(alpha.join("note.md")));
        assert_eq!(page.open_note_path(), Some(alpha.join("note.md")));
    });

    // Ctrl+Shift+E leaves the editor and returns to the tree, where F2 acts
    // on the cursor row.
    cx.simulate_keystrokes("ctrl-shift-e f2");
    assert!(
        bounds(cx, "notes-prompt-card").is_some(),
        "Ctrl+Shift+E moved focus to the tree"
    );
    click(cx, "notes-prompt-cancel");

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn keyboard_tree_keeps_the_cursor_in_view(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tree-scroll");
    let alpha = home.join("notes/projects/alpha");
    for index in 0..40 {
        std::fs::write(
            alpha.join(format!("row-{index:02}.md")),
            format!("# Row {index}\n"),
        )
        .unwrap();
    }
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        page.read_with(cx, |page, _| page.tree_scroll_offset_for_probe())
            .y
            < px(0.),
        "End scrolls the tree to the cursor row"
    );
    page.read_with(cx, |page, _| {
        assert!(
            page.tree_cursor_for_probe().is_some(),
            "End leaves the cursor on the last row"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn search_selects_with_arrows(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-keys");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| {
            field.set_value("alpha", window, cx);
            field.focus(window, cx);
        });
        page.update(cx, |page, cx| page.run_search_for_probe("alpha".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app) >= 2),
        "the fixture has two alpha hits"
    );
    cx.simulate_keystrokes("down enter");
    page.read_with(cx, |page, _| {
        assert_eq!(
            page.search_selected_for_probe(),
            0,
            "opening the hit resets the selection"
        );
        assert!(page.open_note_path().is_some(), "Enter opens the hit");
    });

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn shortcut_sheet_opens_closes_and_owns_the_keys(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-shortcuts");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        // one draw dispatches focus events, the next renders their effect
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    click(cx, "note-item-note.md");
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    let cursor = page
        .read_with(cx, |page, _| page.tree_cursor_for_probe())
        .expect("the focused tree parked a cursor");

    // Ctrl+/ opens the shared card, which carries the kit's selectors.
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "shortcut-sheet-card").is_some(),
        "Ctrl+/ opens the shared card"
    );
    assert!(
        bounds(cx, "shortcut-sheet-list").is_some(),
        "the body is the kit's list"
    );
    assert!(
        bounds(cx, "shortcut-sheet-close").is_some(),
        "the close button is the kit's"
    );
    let sheet_focus = page.read_with(cx, |page, _| page.shortcut_focus_handle());
    assert!(
        cx.update(|window, _| sheet_focus.is_focused(window)),
        "the card takes keyboard focus while it is up"
    );

    // The card takes the keyboard: Down must not move the tree under it.
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(cursor.clone()),
        "the tree must not move while the sheet has the keys"
    );

    // Escape closes first and hands the keys to the page root, not the tree.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(bounds(cx, "shortcut-sheet-card").is_none());
    let page_focus = page.read_with(cx, |page, _| page.page_focus_handle());
    assert!(
        cx.update(|window, _| page_focus.is_focused(window)),
        "Escape returns focus to the page root"
    );
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(cursor),
        "closing the sheet returns focus to the page root"
    );

    // `?` is the alias while no text surface owns the keys.
    cx.simulate_keystrokes("?");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "shortcut-sheet-card").is_some(),
        "? opens the sheet"
    );

    // The kit close button and a scrim press are the two close paths.
    click(cx, "shortcut-sheet-close");
    assert!(bounds(cx, "shortcut-sheet-card").is_none());
    assert!(
        cx.update(|window, _| page_focus.is_focused(window)),
        "the close button returns focus to the page root"
    );
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    draw(cx);
    let scrim = bounds(cx, "shortcut-sheet-dialog").expect("the dialog fills the window");
    cx.simulate_click(
        Point {
            x: scrim.origin.x + px(8.),
            y: scrim.origin.y + px(8.),
        },
        Modifiers::default(),
    );
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "shortcut-sheet-card").is_none(),
        "a scrim press closes the shared card"
    );
    assert!(
        cx.update(|window, _| page_focus.is_focused(window)),
        "a scrim press returns focus to the page root"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn shortcut_env_hook_opens_the_sheet(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-shortcuts-env");
    // WARP_NOTES_SHORTCUTS=1 is read once at window construction. The lock
    // above serializes every page-building scenario, so the process-wide
    // variable cannot leak into another test's window.
    struct HookEnv;
    impl Drop for HookEnv {
        fn drop(&mut self) {
            // SAFETY: the HOME lock keeps other page-building scenarios out;
            // no other thread reads this variable while it is set.
            unsafe { std::env::remove_var("WARP_NOTES_SHORTCUTS") };
        }
    }
    // SAFETY: as above.
    unsafe { std::env::set_var("WARP_NOTES_SHORTCUTS", "1") };
    let _hook = HookEnv;
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "shortcut-sheet-card").is_some(),
        "the hook opens the sheet on launch"
    );
    let sheet_focus = page.read_with(cx, |page, _| page.shortcut_focus_handle());
    assert!(
        cx.update(|window, _| sheet_focus.is_focused(window)),
        "the launched sheet holds the keys from the first frame"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "shortcut-sheet-card").is_none(),
        "the launched sheet closes like any other"
    );

    drop(_hook);
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn tab_moves_between_the_tree_and_the_editor(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-panes");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // With no note open the editor pane is not drawn, so Tab from the tree
    // has nowhere to go and the tree keeps the keys.
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    draw(cx);
    assert!(
        page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "Ctrl+Shift+E focuses the tree"
    );
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    draw(cx);
    assert!(
        page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "with no editor drawn, Tab is not a pane move"
    );

    click(cx, "note-item-note.md");
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    draw(cx);

    // The tree's row start: Shift+Tab stays there.
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    draw(cx);
    assert!(
        page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "Shift+Tab at the tree's row start is a no-op"
    );

    // Tab is the tree's pane move; the editor now owns the keys.
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    draw(cx);
    assert!(
        !page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "Tab moves the keys from the tree to the editor"
    );
    let before = page.read_with(cx, |page, cx| page.editor_value(cx));
    cx.simulate_input("x");
    cx.run_until_parked();
    draw(cx);
    let typed = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert_ne!(
        before, typed,
        "the editor, not a dead void, received the keys after Tab"
    );

    // The editor keeps Tab/Shift+Tab for indent/outdent: neither leaves for
    // the tree, and Ctrl+Shift+E stays the way back.
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    draw(cx);
    let indented = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert_ne!(typed, indented, "Tab indents in the live editor");
    assert!(
        !page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "the editor's Tab does not jump to the tree"
    );
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    draw(cx);
    let outdented = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert_ne!(indented, outdented, "Shift+Tab outdents in the live editor");
    assert!(
        !page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "the editor's Shift+Tab does not jump to the tree"
    );
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    draw(cx);
    assert!(
        page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "Ctrl+Shift+E is the way back to the tree"
    );

    // `?` is text in the editor, not the sheet.
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    draw(cx);
    assert!(
        !page.read_with(cx, |page, _| page.tree_focused_for_probe()),
        "Tab moved back into the editor"
    );
    cx.simulate_input("?");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "shortcut-sheet-card").is_none(),
        "? typed in the editor stays text"
    );

    // Opening from the editor takes the keys off it as well.
    cx.simulate_keystrokes("ctrl-/");
    cx.run_until_parked();
    draw(cx);
    let parked = page.read_with(cx, |page, cx| page.editor_value(cx));
    cx.simulate_input("y");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        parked,
        "the sheet keeps the editor from typing under it"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(bounds(cx, "shortcut-sheet-card").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn f2_and_delete_operate_on_the_cursor(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tree-edit");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("down down f2");
    assert!(bounds(cx, "notes-prompt-card").is_some(), "F2 opens Rename");
    click(cx, "notes-prompt-cancel");
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    assert!(
        !alpha.join("note.md").exists(),
        "Delete trashes the cursor note"
    );
    assert!(bounds(cx, "notes-toast-action").is_some());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn quick_open_filters_and_opens_a_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    assert!(
        bounds(cx, "palette-card").is_some(),
        "Ctrl+P opens quick open"
    );
    set_palette(cx, &page, "task");
    click(cx, "palette-row-0");
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("task.md")));
    });
    assert!(bounds(cx, "palette-card").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

/// An unmatched quick-open query is still a way into a new note: one explicit
/// Create row, in the folder Ctrl+N would have prefilled, opens the fresh note
/// with the keyboard already in the editor.
#[gpui::test]
fn quick_open_creates_a_note_in_the_open_notes_folder(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-create");
    let alpha = home.join("notes/projects/alpha");
    let meetings = alpha.join("meetings");
    std::fs::create_dir_all(&meetings).unwrap();
    let open = meetings.join("standup.md");
    std::fs::write(&open, "# standup\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(open.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "weekly sync");
    assert!(
        bounds(cx, "palette-create").is_some(),
        "an unmatched query offers one explicit Create row"
    );
    click(cx, "palette-create");

    let created = meetings.join("weekly sync.md");
    assert!(
        created.is_file(),
        "the Create row writes in the open note's folder: {created:?}"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created),
        "the created note opens in the editor"
    );
    assert!(
        bounds(cx, "palette-card").is_none(),
        "creating a note closes quick open"
    );

    cx.simulate_input("x");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.starts_with('x'),
            "the keyboard lands in the new note's body: {value:?}"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// The Create row follows every note match, so the keyboard can walk past the
/// matches and Enter makes the new note instead of opening one of them.
#[gpui::test]
fn quick_open_create_row_follows_matches_and_opens_from_the_keyboard(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-create-last");
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("weekly.md"), "# Weekly\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "week");
    assert!(
        bounds(cx, "palette-row-0").is_some(),
        "the existing weekly note is a match"
    );
    assert!(
        bounds(cx, "palette-create").is_some(),
        "an unmatched name still offers the Create row"
    );

    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.palette_selected_for_probe()),
        1,
        "the Create row is after the note match"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let created = alpha.join("week.md");
    assert!(created.is_file(), "Enter on Create wrote {created:?}");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created)
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// An exact existing name is an open, not a second copy — even when the note
/// lives outside the pinned repo and quick open had to drop the pin.
#[gpui::test]
fn quick_open_does_not_offer_to_recreate_an_existing_name(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-existing");
    let beta = home.join("notes/projects/beta/beta.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "beta");
    assert!(
        bounds(cx, "palette-row-0").is_some(),
        "the existing beta note is listed"
    );
    assert!(
        bounds(cx, "palette-create").is_none(),
        "an existing name must not offer a second note"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(beta),
        "Enter opens the existing note"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A query that leaves no usable file name has nothing to create: no row, no
/// file, and Enter does not invent one.
#[gpui::test]
fn quick_open_offers_no_create_for_an_unusable_name(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-unusable");
    let alpha = home.join("notes/projects/alpha");
    let mut before: Vec<_> = std::fs::read_dir(&alpha)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .collect()
        })
        .unwrap_or_default();
    before.sort();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "...");
    assert!(
        bounds(cx, "palette-create").is_none(),
        "dots alone sanitize to no note name"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let mut after: Vec<_> = std::fs::read_dir(&alpha)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .collect()
        })
        .unwrap_or_default();
    after.sort();
    assert_eq!(
        after, before,
        "Enter with no usable name must not write a note"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A file that lands between the Create row and Enter is a refusal, not an
/// overwrite: the card stays up with its toast and the file on disk is left
/// exactly as it was.
#[gpui::test]
fn quick_open_create_failure_keeps_the_card_and_the_file(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-create-race");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "race");
    assert!(
        bounds(cx, "palette-create").is_some(),
        "the Create row was offered"
    );
    let raced = alpha.join("race.md");
    std::fs::write(&raced, "# on disk\n").unwrap();

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "palette-card").is_some(),
        "a failed create leaves the card up so the query can be corrected"
    );
    assert_eq!(
        std::fs::read_to_string(&raced).unwrap(),
        "# on disk\n",
        "the existing file is never clobbered"
    );
    let toast = page
        .read_with(cx, |page, _| page.notice_text_for_probe())
        .unwrap_or_default();
    assert!(
        toast.contains("already exists"),
        "the failure says why: {toast:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Quick open's Ctrl+Enter is the new-tab form for both kinds of row: a
/// freshly created note joins the strip like any other open.
#[gpui::test]
fn ctrl_enter_creates_a_quick_open_note_in_a_new_tab(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-create-tab");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "fresh");
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let created = alpha.join("fresh.md");
    assert!(created.is_file(), "Ctrl+Enter wrote {created:?}");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("note.md"), created.clone()],
        "the new note opens in a tab of its own"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created)
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Ctrl+Shift+P is the command door: a query filters the curated actions,
/// Enter runs the selected one, and the card closes behind it.
#[gpui::test]
fn command_palette_filters_and_runs_a_command(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-commands-toggle");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "the list starts visible"
    );

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_some(),
        "Ctrl+Shift+P opens the command palette"
    );
    assert!(
        bounds(cx, "palette-card").is_none(),
        "the note quick open stays shut"
    );

    cx.simulate_input("toggle");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-row-0").is_some(),
        "the query filters to Toggle list"
    );
    assert!(
        bounds(cx, "command-key-0").is_some(),
        "the row prints the shortcut it knows"
    );
    let row = bounds(cx, "command-row-0").expect("the Toggle list row");
    let card = bounds(cx, "command-card").expect("the command card");
    let key = bounds(cx, "command-key-0").expect("the Toggle list keycap");
    assert!(
        row.size.width > card.size.width - px(40.),
        "the command row spans the card so its selected fill is full width"
    );
    assert!(
        key.origin.x > row.origin.x + row.size.width / 2.,
        "the keycap sits at the row's right edge"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_none(),
        "running a command closes the palette"
    );
    assert!(bounds(cx, "notes-sidebar").is_none(), "Toggle list ran");

    let _ = std::fs::remove_dir_all(&home);
}

/// Commands that act on the open note are not offered as dead rows: with no
/// note open the query has no match, and once a note is open the same query
/// copies that note's live buffer.
#[gpui::test]
fn command_palette_hides_note_commands_until_a_note_is_open(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-commands-context");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_some(),
        "the command palette is up"
    );
    cx.simulate_input("markdown");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-row-0").is_none(),
        "Copy as Markdown needs an open note"
    );
    assert!(
        bounds(cx, "command-empty").is_some(),
        "the palette says there is no valid match"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_none(),
        "Escape closes the palette"
    );

    click(cx, "note-item-note.md");
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_input("markdown");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-row-0").is_some(),
        "the open note makes Copy as Markdown available"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_none(),
        "the command closed the palette"
    );
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("the copy leaves a clipboard item");
    let text = item.entries.iter().find_map(|entry| match entry {
        gpui::ClipboardEntry::String(text) => Some(text.text.clone()),
        _ => None,
    });
    assert_eq!(
        text.as_deref(),
        Some("# Note\n\nHello **world**.\n"),
        "the live note text reaches the clipboard"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Escape hands the keyboard back to the editor, which is where the user was
/// before the command door opened.
#[gpui::test]
fn command_palette_escape_returns_the_keys_to_the_editor(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-commands-escape");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_some(),
        "Ctrl+Shift+P opens the command palette"
    );
    assert!(
        bounds(cx, "palette-card").is_none(),
        "it does not fall through to the note picker"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_none(),
        "Escape closes the palette"
    );

    cx.simulate_input("x");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.starts_with('x'),
            "typing lands in the editor again: {value:?}"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// "New from template…" is not a dead end: the same card lists the templates,
/// then opens the create form with the chosen one, which writes its body.
#[gpui::test]
fn new_from_template_command_picks_a_template_and_creates_the_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-commands-template");
    let alpha = home.join("notes/projects/alpha");
    let templates = home.join("notes/.warp-notes/templates");
    std::fs::create_dir_all(&templates).unwrap();
    std::fs::write(templates.join("meeting.md"), "Agenda for {{title}}\n").unwrap();
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_input("template");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-row-0").is_some(),
        "New from template is a command"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_some(),
        "the card stays open for the template choice"
    );

    cx.simulate_input("meeting");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-row-0").is_some(),
        "the template is listed"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_none(),
        "picking a template leaves the palette"
    );
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "the create form is armed with the template"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let created = alpha.join("meeting.md");
    assert!(created.is_file(), "the template command wrote {created:?}");
    assert_eq!(
        std::fs::read_to_string(&created).unwrap(),
        "Agenda for meeting\n",
        "the template body is rendered into the new note"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The palette is a window-level door: it opens over Settings, reaches the
/// keyboard sheet, and a note command returns to Notes with its form ready.
#[gpui::test]
fn command_palette_works_from_settings_and_reaches_shortcuts(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-commands-settings");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_input("settings");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_none(),
        "Settings is on screen"
    );

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_some(),
        "the palette still opens over Settings"
    );
    cx.simulate_input("keyboard shortcuts");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "shortcut-sheet-card").is_some(),
        "the Keyboard shortcuts command opens the sheet"
    );
    assert!(
        bounds(cx, "command-card").is_none(),
        "the closed palette does not sit under the sheet"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "shortcut-sheet-card").is_none(),
        "Escape closes the sheet"
    );

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_input("new note");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "New note brings Notes back"
    );
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "New note opens the form"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// New note brings back a hidden list before opening its form: the form lives
/// in the list pane, so focusing it while the pane is gone would type into a
/// control nobody can see.
#[gpui::test]
fn new_note_command_reveals_the_hidden_list(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-commands-hidden-list");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-\\");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_none(),
        "the list starts hidden"
    );

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "command-card").is_some(),
        "the command palette opens without the list"
    );
    cx.simulate_input("new note");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "New note reveals the list"
    );
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "the form is visible in the revealed list"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn recent_order_survives_a_relaunch(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-recent");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "note-item-task.md");
    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(prefs["recent"][0], "projects/alpha/task.md");
    assert_eq!(prefs["recent"][1], "projects/alpha/note.md");

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn pinned_notes_render_and_unpin(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-pin");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-pin");
    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(prefs["pinned"][0], "projects/alpha/note.md");

    // the pin shows up as the list head's Pinned scope, not a band over the tree
    click(cx, "notes-list-scope-pinned");
    assert_eq!(
        page.read_with(cx, |page, _| page.list_scope_for_probe()),
        "pinned"
    );
    assert!(bounds(cx, "note-item-note.md").is_some(), "the pinned row");
    assert!(bounds(cx, "notes-pinned-empty").is_none());

    click_str(cx, "note-pin-note.md");
    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(prefs["pinned"].as_array().map(Vec::len), Some(0));
    assert!(
        bounds(cx, "notes-pinned-empty").is_some(),
        "the empty pinned scope says so"
    );

    click(cx, "notes-list-scope-all");
    assert_eq!(
        page.read_with(cx, |page, _| page.list_scope_for_probe()),
        "all"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The Pinned scope is a list like the tree, so it must own the keyboard the
/// moment it is drawn: before NT1 it had no focus handle at all, and every
/// cursor key was swallowed by the tree handler that had already returned.
#[gpui::test]
fn the_pinned_scope_answers_the_tree_keys(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-pinned-keys");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    // focus listeners only reach the page while the window counts as active
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // two pins, so an arrow has somewhere to go
    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-pin");
    click(cx, "note-item-task.md");
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-pin");

    // switching to Pinned hands the keys to the pinned list itself
    click(cx, "notes-list-scope-pinned");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.list_scope_for_probe()),
        "pinned"
    );
    let pinned_focus = page.read_with(cx, |page, _| page.pinned_focus_handle());
    assert!(
        cx.update(|window, _| pinned_focus.is_focused(window)),
        "the scope switch focuses the pinned list, not the hidden tree"
    );
    assert!(
        page.read_with(cx, |page, _| page.list_focused_for_probe()),
        "the pinned list reads as the armed list"
    );

    // Down lands on the first pin, Down again on the second
    let first = page.read_with(cx, |page, _| page.tree_cursor_for_probe());
    assert_eq!(first, None, "the cursor started clean on the scope switch");
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    let after_one = page
        .read_with(cx, |page, _| page.tree_cursor_for_probe())
        .expect("Down parks the cursor on the first pin");
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    let after_two = page
        .read_with(cx, |page, _| page.tree_cursor_for_probe())
        .expect("Down steps the pinned cursor");
    assert_ne!(
        after_one, after_two,
        "the arrow moves the cursor between the two pins"
    );

    // End/Home are the ends of the flat list, and Enter opens the cursor row
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    draw(cx);
    let first_row = page.read_with(cx, |page, _| page.tree_cursor_for_probe());
    assert_eq!(
        first_row.clone(),
        Some(after_one.clone()),
        "Home returns to the first pin"
    );
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(after_two.clone()),
        "End goes to the last pin"
    );
    // F2 is the pinned list's too, and Escaping the rename hands the keys
    // back to the list it was opened over
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "notes-prompt-card").is_some(),
        "F2 opens the rename prompt from the pinned list"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(bounds(cx, "notes-prompt-card").is_none());
    assert!(
        cx.update(|window, _| pinned_focus.is_focused(window)),
        "closing the prompt returns the keys to the pinned list"
    );
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(after_one.clone()),
        "the pinned list still answers the cursor keys after the prompt"
    );

    // Enter opens the row under the cursor
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    draw(cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(after_two.clone()),
        "Enter opens the pinned row under the cursor"
    );

    // a click on a pinned row opens it like the tree's: the cursor follows the
    // click and the editor takes the keys (opening a note is the point)
    click(cx, "note-item-note.md");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(home.join("notes/projects/alpha/note.md")),
        "a click on a pinned row opens that note"
    );
    // Ctrl+Shift+E is the way back, and it lands on the drawn list
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.update(|window, _| pinned_focus.is_focused(window)),
        "Ctrl+Shift+E lands on the pinned list while that scope is drawn"
    );

    // the pane move still works from the pinned list: Tab lands in the editor,
    // the editor keeps its own Tab, and Ctrl+Shift+E is the way back
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    draw(cx);
    let editor_focus = page.read_with(cx, |page, cx| {
        page.editor_handle().read(cx).focus_handle().clone()
    });
    assert!(
        cx.update(|window, _| editor_focus.is_focused(window)),
        "Tab moves from the pinned list into the editor"
    );

    // the tree is untouched: switching back to All restores its own handler
    click(cx, "notes-list-scope-all");
    draw(cx);
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx);
    assert!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe())
            .is_some(),
        "the All scope still answers the tree keys"
    );
    assert!(alpha.join("note.md").is_file());

    let _ = std::fs::remove_dir_all(&home);
}

/// A pinned cursor that steps off the bottom of the list scrolls the list:
/// the design's "the cursor scrolls into view on every move" applies to the
/// Pinned scope exactly as it does to the tree.
#[gpui::test]
fn the_pinned_cursor_scrolls_into_view(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-pinned-scroll");
    let alpha = home.join("notes/projects/alpha");
    // enough pins to overflow the pane at the probe's window height
    let pinned: Vec<String> = (0..40)
        .map(|ix| {
            let name = format!("pin-{ix:02}.md");
            std::fs::write(alpha.join(&name), "# t\n").unwrap();
            format!("projects/alpha/{name}")
        })
        .collect();
    // the pins are remembered between sessions, so seed them before the open
    std::fs::write(
        home.join("settings.json"),
        serde_json::json!({ "schema_version": 1, "pinned": pinned }).to_string(),
    )
    .unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);
    click(cx, "notes-list-scope-pinned");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "43 notes · 40 pinned"
    );

    let before = page.read_with(cx, |page, _| page.pinned_scroll_offset_for_probe());
    // End walks the cursor to the last of forty rows, well past one screenful
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    draw(cx);
    let last = page.read_with(cx, |page, _| {
        page.tree_cursor_for_probe().and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
    });
    assert_eq!(
        last.as_deref(),
        Some("pin-39.md"),
        "End lands on the last pin"
    );
    let after = page.read_with(cx, |page, _| page.pinned_scroll_offset_for_probe());
    assert!(
        after.y < before.y,
        "the pinned list scrolled to keep the cursor in view: {before:?} -> {after:?}"
    );
    // and Home brings it back
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    draw(cx);
    let back = page.read_with(cx, |page, _| page.pinned_scroll_offset_for_probe());
    assert!(
        back.y > after.y,
        "Home scrolls back to the first pin: {after:?} -> {back:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn quick_open_arrows_select_the_next_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-arrows");
    let alpha = home.join("notes/projects/alpha");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p down enter");
    assert!(
        bounds(cx, "palette-card").is_none(),
        "Enter closes quick open"
    );
    let opened = cx.read_entity(&_page, |page, _| page.open_note_path());
    assert_eq!(opened, Some(alpha.join("note.md")));

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn quick_open_drops_a_repo_pin_for_another_repo(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-scope");
    let beta = home.join("notes/projects/beta/beta.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "beta");
    click(cx, "palette-row-0");
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(beta.clone()));
        assert_eq!(
            page.notes_scope_for_probe(),
            None,
            "the repo pin is dropped"
        );
    });
    assert!(
        bounds(cx, "note-item-projects").is_some(),
        "the tree reopened at the whole store"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn quick_open_skips_the_hidden_app_folder(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-hidden");
    let notes = home.join("notes");
    std::fs::create_dir_all(notes.join(".warp-notes")).unwrap();
    std::fs::write(notes.join(".warp-notes/hidden.md"), "hidden").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(notes.clone()),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "hidden");
    assert!(
        bounds(cx, "palette-row-0").is_none(),
        "the hidden app folder never reaches quick open"
    );
    click(cx, "palette-scrim");

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn search_finds_notes_in_other_repos_and_drops_the_pin(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-all");
    let beta = home.join("notes/projects/beta/beta.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("beta", window, cx));
        page.update(cx, |page, cx| page.run_search_for_probe("beta".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)) >= 1,
        "a repo-pinned window still searches the whole store"
    );
    click_str(cx, "notes-search-hit-beta");
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(beta.clone()));
        assert_eq!(page.notes_scope_for_probe(), None);
    });

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn search_scope_chip_narrows_to_the_pinned_repo(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-scope");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = _page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("beta", window, cx));
        _page.update(cx, |page, cx| page.run_search_for_probe("beta".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "search-scope-chip").is_some(),
        "the scope chip is in the popup"
    );
    click(cx, "search-scope-chip");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        cx.read_entity(&_page, |page, app| page.search_hit_count(app)),
        0,
        "the pinned repo has no beta note"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The search debounce actually debounces: a keystroke inside its 180 ms
/// window cancels the walk it superseded. `search_generation` used to be
/// checked only *after* the walk, so every keystroke ran a full store scan
/// (two of them, before the report became one walk) and threw the answer
/// away.
///
/// The probe counts the walks that actually reached the background executor,
/// not the hits: a superseded job that still walked would show as a second
/// walk, whether or not its answer was later overwritten.
#[gpui::test]
fn a_keystroke_inside_the_debounce_cancels_the_walk(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-debounce");
    let alpha = home.join("notes/projects/alpha");
    for index in 0..300 {
        std::fs::write(
            alpha.join(format!("seed-{index:03}.md")),
            format!("needle number {index}\n"),
        )
        .unwrap();
    }
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let walks =
        |cx: &mut VisualTestContext| cx.read_entity(&page, |page, _| page.search_walks_for_probe());
    assert_eq!(walks(cx), 0, "no search has reached the walk yet");

    // the first term's timer starts, and stops 60 ms in: short of its 180 ms,
    // so the walk has not begun
    cx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.run_debounced_search_for_probe("needle".into(), cx)
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(60));
    cx.run_until_parked();
    assert_eq!(walks(cx), 0, "the debounce has not elapsed yet");

    // the second term supersedes the first inside that window, then the clock
    // runs past both timers: the first job must return without walking
    cx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.run_debounced_search_for_probe("number 7".into(), cx)
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        walks(cx),
        1,
        "only the live term walked; the superseded keystroke cost no store scan"
    );
    let hits = cx.read_entity(&page, |page, app| page.search_hit_count(app));
    assert!(
        hits > 0 && hits < 300,
        "the live term's hits landed, not the superseded whole-store answer: {hits}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A search that hits a cap says so once, in the results head, instead of
/// letting a partial answer read as the whole store.
#[gpui::test]
fn a_capped_search_marks_its_results_head(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-capped");
    let notes = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // an ordinary search over three notes fits its budget: no mark
    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("alpha", window, cx));
        page.update(cx, |page, cx| page.run_search_for_probe("alpha".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "search-results-capped").is_none(),
        "a search inside its caps claims no cap"
    );

    // a note over the 2 MB content cap is not read; the head must say the
    // answer is partial rather than "No matches."
    let big = notes.join("huge.md");
    let mut body = String::from("# Huge\n\needle\n");
    body.push_str(&"x".repeat(2 * 1024 * 1024));
    std::fs::write(&big, body).unwrap();
    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("needle", window, cx));
        page.update(cx, |page, cx| {
            page.run_search_for_probe("needle".into(), cx)
        });
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|_, cx| page.update(cx, |page, cx| page.open_search_results_for_probe(cx)));
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "search-results-card").is_some(),
        "the full results open"
    );
    assert!(
        bounds(cx, "search-results-capped").is_some(),
        "the results head marks a capped search"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn ctrl_shift_f_opens_the_full_results(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-shortcut");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("alpha", window, cx));
        page.update(cx, |page, cx| page.run_search_for_probe("alpha".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-f");
    assert!(bounds(cx, "search-results-card").is_some());
    click(cx, "search-results-close");
    assert!(bounds(cx, "search-results-card").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn full_results_open_beyond_the_popup_cap(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-full");
    let notes = home.join("notes/projects/alpha");
    for index in 0..20 {
        std::fs::write(notes.join(format!("shared-{index:02}.md")), "shared body\n").unwrap();
    }
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = _page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("shared", window, cx));
        _page.update(cx, |page, cx| {
            page.run_search_for_probe("shared".into(), cx)
        });
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-search-all").is_some(),
        "the popup offers the full view"
    );
    click(cx, "notes-search-all");
    assert!(bounds(cx, "search-results-card").is_some());
    assert!(
        bounds(cx, "search-result-3").is_some(),
        "the list goes past the popup cap"
    );
    click(cx, "search-results-close");
    assert!(bounds(cx, "search-results-card").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

fn set_store_path(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, value: &str) {
    let input = page.read_with(cx, |page, _| page.store_path_input_handle().clone());
    cx.update(|window, cx| {
        input.update(cx, |field, cx| {
            field.set_value(value.to_string(), window, cx);
            field.focus(window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.update(|window, cx| drop(window.draw(cx)));
}

fn type_editor(cx: &mut VisualTestContext, text: &str) {
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[gpui::test]
fn tabs_keep_their_buffers_and_close(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tabs");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    type_editor(cx, " first buffer");
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-open-tab");
    type_editor(cx, " second buffer");
    click_str(cx, "note-actions-list.md");
    click(cx, "notes-menu-open-tab");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![
            alpha.join("note.md"),
            alpha.join("task.md"),
            alpha.join("list.md")
        ]
    );
    assert!(bounds(cx, "notes-tab-strip").is_some());

    click(cx, "note-tab-0");
    page.read_with(cx, |page, cx| {
        assert!(page.editor_value(cx).contains("first buffer"));
    });
    click(cx, "note-tab-1");
    page.read_with(cx, |page, cx| {
        assert!(page.editor_value(cx).contains("second buffer"));
    });
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);

    click(cx, "note-tab-close-1");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe())
            .len(),
        2
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join("list.md"))
    );
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 0);
    cx.simulate_keystrokes("ctrl-shift-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);

    cx.simulate_keystrokes("ctrl-w ctrl-w");
    assert!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    // the strip stays: its home tab names the list
    assert!(bounds(cx, "notes-tab-strip").is_some());
    assert!(bounds(cx, "notes-strip-home").is_some());
    assert!(bounds(cx, "note-tab-0").is_none());
    assert_eq!(cx.window_title().as_deref(), Some("Warp Notes"));

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_single_click_previews_and_a_double_click_keeps_the_tab(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-preview-tabs");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // one click: a preview tab, and the next click takes its slot over
    click(cx, "note-item-note.md");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("note.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![true]
    );
    click(cx, "note-item-task.md");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("task.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![true]
    );

    // a double click in the list keeps the note it lands on
    double_click(cx, "note-item-list.md");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("list.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false]
    );

    // the kept tab stays put; the click plants a preview beside it
    click(cx, "note-item-note.md");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("list.md"), alpha.join("note.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false, true]
    );
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);

    // the app keeps one preview slot: with the kept tab active, the click
    // takes over the preview tab that is already there
    click(cx, "note-tab-0");
    click(cx, "note-item-task.md");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("list.md"), alpha.join("task.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false, true]
    );
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);

    // double-clicking the tab keeps it too
    double_click(cx, "note-tab-1");
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false, false]
    );

    // the middle button always opens a tab of its own
    middle_click(cx, "note-item-note.md");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![
            alpha.join("list.md"),
            alpha.join("task.md"),
            alpha.join("note.md")
        ]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false, false, false]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join("note.md"))
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn ctrl_enter_opens_quick_open_in_a_new_tab(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tabs-palette");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    cx.simulate_keystrokes("ctrl-p");
    set_palette(cx, &page, "task");
    cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("note.md"), alpha.join("task.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join("task.md"))
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn back_forward_walks_the_open_history(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-history");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "note-item-task.md");
    click(cx, "note-item-list.md");
    cx.simulate_keystrokes("alt-left");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join("task.md"))
    );
    cx.simulate_keystrokes("alt-left");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join("note.md"))
    );
    cx.simulate_keystrokes("alt-right");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join("task.md"))
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_toast_floats_without_shrinking_the_page(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-toast-float");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    let before = bounds(cx, "notes-editor-column").expect("the editor column");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-pin");
    let after = bounds(cx, "notes-editor-column").expect("the editor column");
    assert_eq!(
        before, after,
        "the floating toast must not join the root flex column"
    );
    assert!(bounds(cx, "notes-toast").is_some());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn store_path_setting_is_editable_and_applies(cx: &mut TestAppContext) {
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-store-path");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: None,
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "rail-settings");
    assert!(
        bounds(cx, "field-notes-store").is_some(),
        "the store is editable"
    );
    let vault = home.join("vault");
    set_store_path(cx, &page, vault.to_string_lossy().as_ref());
    page.read_with(cx, |page, _| {
        assert_eq!(page.store_root_for_probe(), vault);
    });
    assert!(vault.is_dir(), "the chosen store is created");
    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(prefs["store_path"], vault.to_string_lossy().as_ref());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_store_launched_with_store_is_read_only(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-store-pinned");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "rail-settings");
    assert!(
        bounds(cx, "field-notes-store").is_none(),
        "--store wins; the path is shown read-only"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// `--store` wins for its window and is remembered: before NT7 the launch
/// store lived in memory only, so the next bare launch (a desktop entry, a
/// terminal) silently reopened ~/notes and the Settings copy blamed a Warp
/// Station setting that a standalone launch never consults.
#[gpui::test]
fn a_launch_store_is_remembered_for_the_next_launch(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-store-remembered");

    // the launch store is a real directory: a typo in a shortcut must never
    // repoint every later launch at a path that does not exist
    let vault = home.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(vault.clone()),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(
        prefs["store_path"],
        vault.to_string_lossy().as_ref(),
        "the launch store lands in the versioned prefs"
    );
    assert_eq!(
        prefs["schema_version"], 1,
        "the versioned store did the write"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A bare launch follows `UiPrefs.store_path`, which is what makes the
/// remembered `--store` above reach a desktop entry.
#[gpui::test]
fn a_bare_launch_opens_the_remembered_store(cx: &mut TestAppContext) {
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-store-bare");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let vault = home.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(
        home.join("settings.json"),
        serde_json::json!({
            "schema_version": 1,
            "store_path": vault.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let (handle, page) = open_page(cx, Launch::default());
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.store_root_for_probe()),
        vault,
        "a launch with no --store opens the remembered one, not ~/notes"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn outline_lists_headings_and_jumps(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-outline");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "notes-context-toggle");
    assert!(bounds(cx, "notes-context-panel").is_some());
    assert!(bounds(cx, "context-heading-0").is_some());
    click(cx, "context-heading-0");
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_selected_range(cx).start, 2);
    });
    click(cx, "context-close");
    assert!(bounds(cx, "notes-context-panel").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn backlinks_list_the_linking_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-backlinks");
    let alpha = home.join("notes/projects/alpha");
    let beta = home.join("notes/projects/beta/beta.md");
    std::fs::write(alpha.join("note.md"), "# Note\n\nsee [[beta]]\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: Some(beta.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "notes-context-toggle");
    click(cx, "context-tab-links");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "context-link-0").is_some(),
        "the alpha note links to beta"
    );
    click(cx, "context-link-0");
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("note.md")));
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// A note linked from more notes than the panel shows states the cap at the
/// list's foot, so a clipped list does not read as the whole answer.
#[gpui::test]
fn the_backlinks_panel_states_its_cap(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-backlinks-cap");
    let alpha = home.join("notes/projects/alpha");
    let beta = home.join("notes/projects/beta/beta.md");
    // 201 linking notes: one over the panel's 200-row cap
    for index in 0..201 {
        std::fs::write(
            alpha.join(format!("linker-{index:03}.md")),
            format!("# Linker {index}\n\nsee [[beta]]\n"),
        )
        .unwrap();
    }
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: Some(beta.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "notes-context-toggle");
    click(cx, "context-tab-links");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "context-link-0").is_some(),
        "the linking notes are listed"
    );
    assert!(
        bounds(cx, "backlinks-capped").is_some(),
        "the panel says it stopped at its cap"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Everything the user arranges comes back on relaunch: the open note, the
/// tree's expanded folders, the hidden list pane, the rail's section and the
/// scope the up button reached.
#[gpui::test]
fn a_relaunch_restores_the_arranged_ui(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-restore");
    let launch = Launch {
        store_root: Some(home.join("notes")),
        repo_scope: Some("alpha".into()),
        open_note: None,
        whole_store: false,
    };

    // arrange: up to the whole store, expand alpha, open a note, hide the
    // list, move the rail to Settings
    let (handle, _page) = open_page(cx, launch.clone());
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "notes-up-dir");
    click(cx, "note-item-projects");
    click(cx, "note-item-alpha");
    click(cx, "note-item-note.md");
    click(cx, "notes-list-toggle");
    click(cx, "rail-settings");
    cx.update(|window, cx| drop(window.draw(cx)));

    // relaunch: no --note and no --repo pin, and the arranged state comes
    // back — a --repo launch would pin the scope again by contract
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: launch.store_root.clone(),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the Settings screen came back, so the note's chrome is not on screen
    assert!(
        bounds(cx, "text-size-normal").is_some(),
        "the rail reopens on Settings"
    );

    // back on Notes: the open note, the whole-store scope and the hidden
    // list pane all came back with it
    click(cx, "rail-notes");
    assert!(
        bounds(cx, "notes-toolbar").is_some(),
        "the last open note is open again"
    );
    assert!(
        bounds(cx, "notes-sidebar").is_none(),
        "the hidden list pane stays hidden"
    );
    assert!(
        bounds(cx, "notes-up-dir").is_none(),
        "the restored scope is the store root, so there is no up button"
    );

    // showing the list again reveals the whole-store scope and the
    // remembered expansion
    click(cx, "notes-list-toggle");
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "the toggle brings the list back"
    );
    assert!(
        bounds(cx, "note-item-beta").is_some(),
        "the up button's whole-store scope comes back"
    );
    assert!(
        bounds(cx, "note-item-task.md").is_some(),
        "the expanded folder stayed expanded"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn tree_rows_fill_the_pane(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-row-width");
    seed_notes(&home);
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let sidebar = bounds(cx, "notes-sidebar").expect("the list pane");
    let row = bounds(cx, "note-item-note.md").expect("the note row");
    // the list's hairline border is the one pixel the row does not own
    let inner = sidebar.size.width - px(1.);
    assert!(
        (row.size.width - inner).abs() <= px(2.),
        "the row must span the pane: row {} vs inner {}",
        row.size.width,
        inner
    );
    assert_eq!(
        row.size.height,
        px(theme::scaled(warp_notes::ui::notes::TREE_ROW_HEIGHT)),
        "the family's row height"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn tree_children_start_under_their_parents_icon(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tree-indent");
    seed_notes(&home);
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: true,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // projects -> alpha -> note.md: three levels of one store
    click_str(cx, "note-item-projects");
    click_str(cx, "note-item-alpha");

    let projects = bounds(cx, "note-name-projects").expect("the projects folder name");
    let alpha = bounds(cx, "note-name-alpha").expect("the alpha folder name");
    let note = bounds(cx, "note-name-note.md").expect("the note's name");

    // one level steps in by the leading icon slot and its gap, at the live
    // text size where the icons grew with it
    let step = alpha.origin.x - projects.origin.x;
    let expected = px(theme::icon_tiny() + theme::TREE_ICON_GAP);
    assert!(
        (step - expected).abs() <= px(0.5),
        "a level indents by the icon slot plus its gap: {step} vs {expected}"
    );
    // a note's name sits in its folder's name column, so its icon — one slot
    // left of the name — starts exactly under the folder's icon
    assert!(
        (note.origin.x - alpha.origin.x).abs() <= px(0.5),
        "the note name lines up with the folder it lives in: {} vs {}",
        note.origin.x,
        alpha.origin.x
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn folder_bands_carry_their_note_count(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-band-count");
    seed_notes(&home);
    std::fs::create_dir_all(home.join("notes/projects/alpha/sub")).unwrap();
    std::fs::write(home.join("notes/projects/alpha/sub/one.md"), "# One\n").unwrap();
    std::fs::write(home.join("notes/projects/alpha/sub/two.md"), "# Two\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert_eq!(
        page.read_with(cx, |page, _| page.band_count_for_probe("sub")),
        Some(2)
    );
    assert!(
        bounds(cx, "note-item-sub").is_some(),
        "the folder band renders"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn list_head_counts_notes_and_pins(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-head-counts");
    seed_notes(&home);
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(bounds(cx, "notes-list-summary").is_some());
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "3 notes · 0 pinned"
    );

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-pin");
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "3 notes · 1 pinned"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_strip_sits_above_both_panes(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-strip");
    seed_notes(&home);
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let strip = bounds(cx, "notes-tab-strip").expect("the strip is always there");
    let sidebar = bounds(cx, "notes-sidebar").expect("the list pane");
    let detail = bounds(cx, "notes-detail").expect("the detail pane");
    assert!(
        strip.origin.y + strip.size.height <= sidebar.origin.y + px(1.),
        "the strip sits above the panes"
    );
    assert!(
        (strip.origin.x - sidebar.origin.x).abs() <= px(1.),
        "the strip starts with the list"
    );
    assert!(
        strip.origin.x + strip.size.width >= detail.origin.x + detail.size.width - px(1.),
        "the strip spans the stage"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_home_tab_focuses_the_tree(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-home-tab");
    seed_notes(&home);
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "notes-strip-home");
    let tree_focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    assert_eq!(
        cx.update(|window, cx| window.focused(cx)),
        Some(tree_focus),
        "the home tab hands the keyboard to the tree"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_head_leads_with_the_note_title(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-head");
    seed_notes(&home);
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    let pane = bounds(cx, "notes-detail").expect("the detail pane");
    let title = bounds(cx, "note-title").expect("the note title");
    assert!(
        title.origin.x >= pane.origin.x + px(24.),
        "the head starts at the detail padding"
    );
    assert!(
        title.size.height > px(20.),
        "the title is set at the screen-title step"
    );
    assert!(bounds(cx, "note-verbs").is_some(), "the verb cluster");
    assert!(
        bounds(cx, "note-trash").is_none(),
        "Trash moved into the verb menu"
    );
    assert!(bounds(cx, "note-pin-toggle").is_some());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_verb_menu_trashes_the_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-verbs");
    seed_notes(&home);
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "note-verbs");
    assert!(
        bounds(cx, "notes-row-menu").is_some(),
        "the verb menu opens"
    );
    click(cx, "notes-menu-trash");
    assert!(!note.exists(), "the note went to Trash");
    assert_eq!(page.read_with(cx, |page, _| page.open_note_path()), None);
    assert!(
        bounds(cx, "notes-toast-action").is_some(),
        "Undo is offered"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn empty_state_offers_a_new_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-empty");
    seed_notes(&home);
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(bounds(cx, "notes-empty").is_some(), "nothing is open");
    click(cx, "notes-empty-new");
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "the empty state starts the new-note form"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_row_menu_draws_each_shortcut_as_a_keycap(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-menu-keycaps");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // A right click on a tree row opens the menu; the four rows that answer a
    // tree key print that key as a right-aligned keycap. The rows are the
    // kit's `controls::menu_row`, so the keycap carries the family's
    // `menu-key-<keys>` selector (Station and Agent probes read the same).
    right_click(cx, "note-item-note.md");
    let card = bounds(cx, "notes-row-menu").expect("the tree row menu opens on a right click");
    for (row, key) in [
        ("notes-menu-open", "menu-key-Enter"),
        ("notes-menu-rename", "menu-key-F2"),
        ("notes-menu-duplicate", "menu-key-Ctrl+D"),
        ("notes-menu-trash", "menu-key-Delete"),
    ] {
        let row_bounds = bounds(cx, row).unwrap_or_else(|| panic!("{row} missing from the frame"));
        let key_bounds = bounds(cx, key).unwrap_or_else(|| panic!("{key} missing from the frame"));
        let row_right = row_bounds.origin.x + row_bounds.size.width;
        let key_right = key_bounds.origin.x + key_bounds.size.width;
        assert!(
            key_bounds.origin.x + key_bounds.size.width / 2.
                > row_bounds.origin.x + row_bounds.size.width / 2.,
            "{row} puts its keycap on the right"
        );
        assert!(
            key_right <= row_right && row_right - key_right <= px(16.),
            "{row} keeps its keycap inside the row's right padding"
        );
        assert!(
            key_right <= card.origin.x + card.size.width,
            "{key} stays inside the menu card"
        );
    }
    // The rows are the kit's `controls::menu_row`, not the app's own copy.
    for row in ["notes-menu-open", "notes-menu-rename"] {
        let row_bounds = bounds(cx, row).expect("the row");
        println!("ROW {row} = {}", row_bounds.size.height);
    }
    //
    // A row with no shortcut prints no keycap: the family's own selector is
    // absent, and so is the old app-side one.
    for absent in ["menu-key-Shift O", "notes-menu-open-tab-key"] {
        assert!(
            bounds(cx, absent).is_none(),
            "{absent} is drawn by a row with no shortcut"
        );
    }

    // The pinned scope is a flat list with no tree cursor: it answers none of
    // those keys, so its menu prints no keycaps.
    click(cx, "notes-menu-pin");
    click(cx, "notes-list-scope-pinned");
    right_click(cx, "note-item-note.md");
    assert!(bounds(cx, "notes-row-menu").is_some());
    for key in [
        "menu-key-Enter",
        "menu-key-F2",
        "menu-key-Ctrl+D",
        "menu-key-Delete",
    ] {
        assert!(
            bounds(cx, key).is_none(),
            "{key} is absent in the pinned scope"
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_row_menu_offers_open_folder_for_notes_and_folders(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-open-folder");
    std::fs::create_dir_all(home.join("notes/projects/alpha/archive")).unwrap();
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // A note reveals the folder that holds it; a folder row opens itself.
    right_click(cx, "note-item-note.md");
    assert!(
        bounds(cx, "notes-menu-open-folder").is_some(),
        "a note row offers Open folder"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    right_click(cx, "note-item-archive");
    assert!(
        bounds(cx, "notes-menu-open-folder").is_some(),
        "a folder row offers Open folder"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn shift_f10_opens_the_cursor_rows_actions(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-row-menu-key");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // park the pointer far from the list: the keyboard menu must not open
    // where the mouse happens to rest
    cx.simulate_mouse_move(
        Point::new(px(900.), px(600.)),
        None::<MouseButton>,
        Modifiers::default(),
    );
    cx.run_until_parked();

    let focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    // one step down, so the cursor is on a row whose menu is worth opening
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let cursor = page
        .read_with(cx, |page, _| page.tree_cursor_for_probe())
        .expect("the cursor is on a row");
    let row_selector: &'static str = Box::leak(
        format!(
            "note-item-{}",
            cursor.file_name().unwrap().to_string_lossy()
        )
        .into_boxed_str(),
    );
    let row = bounds(cx, row_selector).expect("the cursor row is drawn");
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let menu = bounds(cx, "notes-row-menu")
        .expect("Shift+F10 opens the row menu for the keyboard, as the shortcut sheet says");
    assert!(
        menu.origin.x >= row.origin.x - px(1.)
            && menu.origin.x <= row.origin.x + row.size.width
            && menu.origin.y >= row.origin.y
            && menu.origin.y <= row.origin.y + row.size.height + px(12.),
        "the keyboard menu hangs off the cursor row ({menu:?} vs {row:?}), not the pointer at (900, 600)"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The pinned scope is the same list surface as the tree, so the sheet's
/// "Row actions menu" chord has to open it there too — the pinned list has no
/// other way to reach the menu with a keyboard.
#[gpui::test]
fn shift_f10_opens_the_row_menu_in_the_pinned_scope(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-pinned-menu-key");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    // pin the note through the row menu, then switch to the pinned scope
    right_click(cx, "note-item-note.md");
    click(cx, "notes-menu-pin");
    click(cx, "notes-list-scope-pinned");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        None,
        "the scope switch parked the cursor"
    );

    cx.simulate_mouse_move(
        Point::new(px(900.), px(600.)),
        None::<MouseButton>,
        Modifiers::default(),
    );
    cx.run_until_parked();
    let focus = page.read_with(cx, |page, _| page.pinned_focus_handle());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(alpha.join("note.md")),
        "the pinned list owns the cursor keys"
    );
    cx.update(|window, cx| drop(window.draw(cx)));
    let row = bounds(cx, "note-item-note.md").expect("the pinned row is drawn");
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let menu = bounds(cx, "notes-row-menu").expect("Shift+F10 opens the pinned row's menu");
    assert!(
        menu.origin.x >= row.origin.x - px(1.)
            && menu.origin.x <= row.origin.x + row.size.width
            && menu.origin.y >= row.origin.y
            && menu.origin.y <= row.origin.y + row.size.height + px(12.),
        "the pinned keyboard menu hangs off the pinned row ({menu:?} vs {row:?}), not the pointer at (900, 600)"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_row_menu_opened_low_stays_inside_a_short_window(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-menu-fit");
    // shorter than the row menu: a menu opened at the first row cannot hang
    // below it and must be pulled back inside
    let window_h = px(520.);
    let (handle, _page) = open_page_sized(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
        size(px(1000.), window_h),
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let row = bounds(cx, "note-item-note.md").expect("the note row");
    right_click(cx, "note-item-note.md");
    let menu = bounds(cx, "notes-row-menu").expect("the row menu opens");
    let fits = menu.size.height <= window_h - px(16.);
    assert!(menu.origin.y >= px(8.), "the menu's top stays inside");
    if fits {
        assert!(
            menu.origin.y + menu.size.height <= window_h - px(8.) + px(1.),
            "the menu's bottom stops inside the window: {} vs {window_h}",
            menu.origin.y + menu.size.height
        );
        assert!(
            menu.origin.y < row.origin.y,
            "a menu that would hang below opens pulled up, not clipped"
        );
    } else {
        // a text size that makes the menu taller than the window pins it to
        // the top margin; there is no room to show it whole
        assert!(
            (menu.origin.y - px(8.)).abs() <= px(1.),
            "an oversized menu pins to the top margin: {}",
            menu.origin.y
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}

/// Opens three tabs (note.md previewed, then task.md and list.md kept) and
/// leaves the last one active: the starting point of the tab-menu probes.
fn open_three_tabs(cx: &mut VisualTestContext) {
    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-open-tab");
    click_str(cx, "note-actions-list.md");
    click(cx, "notes-menu-open-tab");
}

#[gpui::test]
fn the_tab_menu_opens_on_a_right_click_and_closes_a_tab(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tab-menu");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    open_three_tabs(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe())
            .len(),
        3
    );
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 2);

    // The home chip is not a note tab: it opens no menu.
    right_click(cx, "notes-strip-home");
    assert!(
        bounds(cx, "notes-tab-menu").is_none(),
        "the Notes home chip has no tab menu"
    );
    // Nor is the + button a tab.
    right_click(cx, "notes-tab-new");
    assert!(
        bounds(cx, "notes-tab-menu").is_none(),
        "the new-tab button has no tab menu"
    );

    // A right click on a background tab opens the menu without activating it.
    right_click(cx, "note-tab-0");
    assert!(bounds(cx, "notes-tab-menu").is_some(), "the tab menu opens");
    assert_eq!(
        page.read_with(cx, |page, _| page.active_tab_for_probe()),
        2,
        "the right click opens the menu without activating the tab"
    );
    for row in [
        "notes-tab-menu-close",
        "notes-tab-menu-close-others",
        "notes-tab-menu-close-right",
    ] {
        assert!(bounds(cx, row).is_some(), "{row} is in the tab menu");
    }
    let row = bounds(cx, "notes-tab-menu-close").expect("the Close row");
    let key = bounds(cx, "menu-key-Ctrl+W").expect("Close carries its keycap");
    let row_right = row.origin.x + row.size.width;
    let key_right = key.origin.x + key.size.width;
    assert!(
        key.origin.x + key.size.width / 2. > row.origin.x + row.size.width / 2.,
        "the Ctrl W keycap is right-aligned"
    );
    assert!(
        key_right <= row_right && row_right - key_right <= px(16.),
        "the Ctrl W keycap sits on the row's right"
    );

    // Close closes the tab the menu names, not the active one.
    click(cx, "notes-tab-menu-close");
    assert!(
        bounds(cx, "notes-tab-menu").is_none(),
        "the menu closes with its row"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("task.md"), alpha.join("list.md")]
    );

    // Escape dismisses the menu and leaves the strip alone.
    right_click(cx, "note-tab-0");
    assert!(bounds(cx, "notes-tab-menu").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-tab-menu").is_none(),
        "Escape dismisses the tab menu"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe())
            .len(),
        2
    );

    // A press outside the card dismisses it too.
    right_click(cx, "note-tab-1");
    assert!(bounds(cx, "notes-tab-menu").is_some());
    cx.simulate_click(Point::new(px(900.), px(600.)), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-tab-menu").is_none(),
        "a press outside the menu dismisses it"
    );

    // A tab strip change while the menu is open closes the menu with it.
    right_click(cx, "note-tab-0");
    assert!(bounds(cx, "notes-tab-menu").is_some());
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-tab-menu").is_none(),
        "the menu goes with the strip change"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![alpha.join("task.md")]
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn the_tab_menu_closes_other_tabs_and_the_tabs_to_its_right(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tab-menu-ranges");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // Close other tabs keeps the right-clicked tab and makes it the active one.
    open_three_tabs(cx);
    right_click(cx, "note-tab-0");
    click(cx, "notes-tab-menu-close-others");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone()]
    );
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 0);
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(note.clone())
    );

    // Close tabs to the right keeps the active tab when it is not in the
    // closed range.
    open_three_tabs(cx);
    click(cx, "note-tab-0");
    right_click(cx, "note-tab-1");
    click(cx, "notes-tab-menu-close-right");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), alpha.join("task.md")]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.active_tab_for_probe()),
        0,
        "an active tab left of the range stays active"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(note.clone())
    );

    // When the active tab is inside the range, the right-clicked tab takes
    // the focus.
    click_str(cx, "note-actions-list.md");
    click(cx, "notes-menu-open-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 2);
    right_click(cx, "note-tab-0");
    click(cx, "notes-tab-menu-close-right");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone()]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.active_tab_for_probe()),
        0,
        "the right-clicked tab takes the focus its closed range held"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(note)
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The search chord the sheet advertises is the one that actually reaches the
/// title bar field, and the plain `Ctrl+K` really is the editor's InsertLink
/// — the sheet used to claim both for search, and only the second was true.
///
/// The failure this pins: `Ctrl+K` sits in the editor's own key context as
/// InsertLink (`warpui-kit-markdown`), and a key binding is dispatched before
/// the page's `on_key_down`, so with the caret in a note the plain chord wraps
/// the line in `[]()` instead of focusing search. `Ctrl+Shift+K` is bound
/// without a context in `main.rs`, exactly like `Ctrl+F`, so it survives the
/// editor; this probe proves that against the real editor, not a mock.
#[gpui::test]
fn search_chord_reaches_the_field_where_the_editor_swallows_ctrl_k(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-chord");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    click(cx, "note-item-note.md");
    draw(cx);
    // park the caret at the very start, so a link op has a known shape
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_selected_range(0..0, cx)));
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    draw(cx);

    let field_focus = cx.read_entity(&page, |page, cx| page.search_focus_handle(cx));
    assert!(
        !cx.update(|window, _| field_focus.is_focused(window)),
        "the fixture starts with the editor, not the search field, focused"
    );

    // Ctrl+K with the caret in the note is InsertLink: the text changes and
    // search stays out of it.
    cx.simulate_keystrokes("ctrl-k");
    draw(cx);
    let linked = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert_ne!(
        linked, "# Note\n\nHello **world**.\n",
        "Ctrl+K in the editor must wrap a link, not quietly focus search"
    );
    assert!(
        linked.starts_with("[]()"),
        "the kit's InsertLink parks an empty link at the caret: {linked:?}"
    );
    assert!(
        !cx.update(|window, _| field_focus.is_focused(window)),
        "the plain chord never reaches the search field from the editor"
    );

    // The chord the sheet advertises does reach it.
    cx.simulate_keystrokes("ctrl-shift-k");
    draw(cx);
    assert!(
        cx.update(|window, _| field_focus.is_focused(window)),
        "Ctrl+Shift+K is the search chord that works with the caret in a note"
    );

    // ...and from the tree, where nothing swallows it, the plain chord still
    // lands: the old key keeps working everywhere it ever did.
    cx.simulate_keystrokes("escape ctrl-shift-e");
    draw(cx);
    cx.simulate_keystrokes("ctrl-k");
    draw(cx);
    assert!(
        cx.update(|window, _| field_focus.is_focused(window)),
        "Ctrl+K keeps focusing search outside the editor"
    );

    assert!(alpha.join("note.md").is_file());
    let _ = std::fs::remove_dir_all(&home);
}
/// Parks the live editor's caret at `at`, the way the reader leaves it before
/// a tab switch.
fn set_caret(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, at: usize) {
    cx.update(|_, cx| {
        let editor = page.read(cx).editor_handle().clone();
        editor.update(cx, |state, cx| state.set_selected_range(at..at, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// The caret a tab was left with comes back with it. `set_value` parks the
/// selection at the note start, so without this every switch lands on line 1,
/// column 1 — the gap this slice closes. The path is one: click, Ctrl+Tab,
/// Ctrl+1..9, back/forward and reopening an open tab all run through
/// `activate_tab`, which saves the outgoing caret and restores the incoming
/// one.
#[gpui::test]
fn tabs_come_back_to_their_caret(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tab-caret");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // tab A is kept and its caret parks mid-word
    double_click(cx, "note-item-note.md");
    set_caret(cx, &page, 10);
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            10..10,
            "the probe parked A's caret mid-note"
        );
    });

    // tab B takes a tab of its own, with a caret that differs from A's
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-open-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);
    set_caret(cx, &page, 7);

    // back through the strip: A's own caret returns, not B's
    click(cx, "note-tab-0");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(note.clone())
    );
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            10..10,
            "a click on the tab comes back to A's caret"
        );
    });

    // Ctrl+Tab / Ctrl+Shift+Tab are the same path
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            7..7,
            "B came back to its own caret"
        );
    });
    cx.simulate_keystrokes("ctrl-shift-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 0);
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_handle().read(cx).selected_range(), 10..10);
    });

    // Ctrl+1 activates by index
    cx.simulate_keystrokes("ctrl-2");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);
    cx.simulate_keystrokes("ctrl-1");
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            10..10,
            "Ctrl+1 restores A's caret"
        );
    });

    // reopening a tab that is already open activates it in place: the early
    // return in `open_note_inner` must leave the caret alone, not reload
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);
    click(cx, "note-item-note.md");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 0);
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            10..10,
            "reopening an open tab keeps the caret it already had"
        );
    });

    // back/forward history walks the same path: the reopen above recorded
    // note.md, so back lands on task.md's tab and forward returns
    cx.simulate_keystrokes("alt-left");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            7..7,
            "the history walk restores B's caret"
        );
    });
    cx.simulate_keystrokes("alt-right");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 0);
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_handle().read(cx).selected_range(), 10..10);
    });

    // a preview tab is the same tab: a single click plants it beside the kept
    // one, and leaving it and coming back restores its caret too
    click(cx, "note-item-list.md");
    assert_eq!(page.read_with(cx, |page, _| page.active_tab_for_probe()), 1);
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_handle().read(cx).selected_range(), 0..0);
    });
    assert_eq!(
        page.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false, true, false]
    );
    set_caret(cx, &page, 3);
    click(cx, "note-tab-0");
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_handle().read(cx).selected_range(), 10..10);
    });
    click(cx, "note-tab-1");
    page.read_with(cx, |page, cx| {
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            3..3,
            "the preview tab comes back to its caret"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// A tab that was inactive while its note changed on disk comes back with a
/// stale byte offset; it must clamp to the new text instead of panicking.
#[gpui::test]
fn a_stale_tab_caret_clamps_to_the_new_text(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tab-caret-clamp");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    double_click(cx, "note-item-note.md");
    set_caret(cx, &page, 20);
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-open-tab");

    // the inactive note shrinks outside the app: 24 bytes become 4, so the
    // remembered offset of 20 now points past the end
    std::fs::write(&note, "# A\n").unwrap();
    click(cx, "note-tab-0");
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_value(cx), "# A\n");
        assert_eq!(
            page.editor_handle().read(cx).selected_range(),
            4..4,
            "a stale caret clamps to the end of the new text, never panics"
        );
    });

    // the clamped caret is what the tab now remembers, so a second round trip
    // is stable
    cx.simulate_keystrokes("ctrl-tab");
    cx.simulate_keystrokes("ctrl-shift-tab");
    page.read_with(cx, |page, cx| {
        assert_eq!(page.editor_handle().read(cx).selected_range(), 4..4);
    });

    let _ = std::fs::remove_dir_all(&home);
}
/// The create form's name field, typed into by handle: the prefill and the
/// form's own state are what these probes read, and a click on the field
/// would only re-place the caret.
fn set_create_name(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, value: &str) {
    let input = page.read_with(cx, |page, _| page.create_name_input_handle().clone());
    cx.update(|window, cx| {
        input.update(cx, |field, cx| {
            field.set_value(value.to_string(), window, cx)
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// The create form's folder field, read back as the user sees it.
fn create_folder_value(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>) -> String {
    let input = page.read_with(cx, |page, _| page.create_folder_input_handle().clone());
    cx.update(|_, cx| input.read(cx).value().to_string())
}

/// Ctrl+N is the keyboard's own new note: it opens the form with the name
/// field armed, Enter in that field writes the note to disk and opens it —
/// no pointer at the app's most keyboard-ish moment.
#[gpui::test]
fn ctrl_n_then_enter_creates_the_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-create-enter");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "Ctrl+N opens the inline form"
    );
    // typing lands in the name field, not in the tree or the editor
    cx.simulate_input("keyboard note");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let name_handle = page.read_with(cx, |page, _| page.create_name_input_handle().clone());
    assert_eq!(
        cx.update(|_, cx| name_handle.read(cx).value().to_string()),
        "keyboard note",
        "the name field has the keys, so typing lands in it"
    );

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let created = alpha.join("keyboard note.md");
    assert!(
        created.is_file(),
        "Enter in the name field created the note on disk: {created:?}"
    );
    assert!(
        bounds(cx, "note-create-form").is_none(),
        "a successful create closes the form"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created),
        "the new note opens in the editor"
    );

    // the second field is a submit surface too: tab into the folder field,
    // name a note and press Enter there — a form that only answers Enter in
    // one of its fields still costs the pointer
    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    set_create_name(cx, &page, "from folder field");
    let folder_handle = page.read_with(cx, |page, _| page.create_folder_input_handle().clone());
    cx.update(|window, cx| {
        folder_handle.update(cx, |field, cx| field.focus(window, cx));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        alpha.join("from folder field.md").is_file(),
        "Enter in the folder field creates the note too"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Escape is the way back out: the form closes, nothing reaches the disk, and
/// the list has the keys again so the next arrow moves the cursor.
/// The folder field is a path, so a typed trailing or doubled separator is
/// the user naming a folder, not part of its name: `meetings/` must create
/// `meetings/<note>.md` instead of refusing the whole form.
#[gpui::test]
fn the_create_folder_field_ignores_a_trailing_separator(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-create-folder-slash");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    set_create_name(cx, &page, "standup");
    let folder_handle = page.read_with(cx, |page, _| page.create_folder_input_handle().clone());
    cx.update(|window, cx| {
        folder_handle.update(cx, |field, cx| {
            field.set_value("meetings/".to_string(), window, cx)
        });
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        alpha.join("meetings/standup.md").is_file(),
        "a trailing separator names the folder; the note lands inside it"
    );

    // and a doubled separator inside the path is the same folder
    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    set_create_name(cx, &page, "second");
    let folder_handle = page.read_with(cx, |page, _| page.create_folder_input_handle().clone());
    cx.update(|window, cx| {
        folder_handle.update(cx, |field, cx| {
            field.set_value("meetings//standups".to_string(), window, cx)
        });
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        alpha.join("meetings/standups/second.md").is_file(),
        "an empty segment is skipped, not refused"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn escape_closes_the_create_form_without_writing(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-create-escape");
    let alpha = home.join("notes/projects/alpha");
    let before: Vec<_> = std::fs::read_dir(&alpha)
        .map(|entries| entries.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let tree_focus = page.read_with(cx, |page, _| page.tree_focus_handle());

    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    set_create_name(cx, &page, "never written");

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-create-form").is_none(),
        "Escape closes the form"
    );
    assert!(
        !alpha.join("never written.md").exists(),
        "nothing was written"
    );
    let after: Vec<_> = std::fs::read_dir(&alpha)
        .map(|entries| entries.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    assert_eq!(before.len(), after.len(), "the folder gained no entry");
    assert!(
        cx.update(|window, _| tree_focus.is_focused(window)),
        "the list has the keys back after the form closes"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Ctrl+N points the form where the user is looking: with the tree cursor on
/// a folder row the folder field is prefilled with it, and the created note
/// lands inside that folder instead of the scope root.
#[gpui::test]
fn ctrl_n_prefills_the_cursor_folder(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-create-folder");
    let alpha = home.join("notes/projects/alpha");
    // a folder the tree can hold a cursor on
    let demo = alpha.join("demo");
    std::fs::create_dir_all(&demo).unwrap();
    std::fs::write(demo.join("inside.md"), "# Inside\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // clicking the folder row parks the tree cursor on it and expands it
    click(cx, "note-item-demo");
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(demo.clone()),
        "the row press puts the cursor on the folder"
    );

    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        create_folder_value(cx, &page),
        "demo",
        "the folder field is prefilled with the cursor's folder, relative to the scope"
    );

    set_create_name(cx, &page, "in demo");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let created = demo.join("in demo.md");
    assert!(
        created.is_file(),
        "the note landed inside the cursor's folder: {created:?}"
    );
    assert!(
        !alpha.join("in demo.md").exists(),
        "and not at the scope root"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created),
        "the note inside the folder is the one that opened"
    );

    let _ = std::fs::remove_dir_all(&home);
}
/// The remember-where-the-window-stood rule, end to end in one scratch HOME:
/// the first launch opens centred at the design size, the rect the window
/// reports after a move is written through on the store poll, and a second
/// launch in the same HOME opens at that rect instead of centred. The rect is
/// asserted from the window (`window.bounds()`), never from the prefs field,
/// and the window is opened through the same `WindowOptions` `main.rs` builds
/// so the launch path itself is under test. The headless platform carries an
/// explicitly opened origin through (no compositor re-places it) but never
/// generates a move, so the origin is only asserted on the reopen.
#[gpui::test]
fn remembered_window_rect_reopens_the_next_launch(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    /// Opens the page the way the binary does: the prefs decide the box, and
    /// nothing else puts a size on the window.
    fn open_at_launch_bounds(
        cx: &mut TestAppContext,
        launch: Launch,
    ) -> (gpui::AnyWindowHandle, gpui::Entity<NotesPage>) {
        let bounds = cx.update(|cx| warp_notes::ui_prefs::launch_bounds(cx));
        let opening = cx.update(|cx| {
            gpui_kit::open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| NotesPage::new(launch, window, cx)),
            )
        });
        cx.run_until_parked();
        ready(opening).expect("notes window opens")
    }

    let home = temp_home("warpnotes-probe-geometry");
    let launch = Launch {
        store_root: Some(home.join("notes")),
        repo_scope: None,
        open_note: None,
        whole_store: false,
    };

    // first launch, nothing remembered: the design's centred box
    let (handle, _page) = open_at_launch_bounds(cx, launch.clone());
    let cx = VisualTestContext::from_window(handle, cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let fresh = cx.update(|window, _| window.bounds());
    assert_eq!(
        fresh.size,
        size(
            px(warp_notes::ui_prefs::DEFAULT_WINDOW_W),
            px(warp_notes::ui_prefs::DEFAULT_WINDOW_H)
        ),
        "a launch with no remembered rect opens at the design size"
    );

    // the user drags the window: the next poll samples the new rect and
    // writes it through (this window is the only one open in the test app)
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    let resized = cx.update(|window, _| window.bounds());
    assert_eq!(
        resized.size,
        size(px(1180.), px(820.)),
        "the window reports the size the poll sampled"
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(saved["window_box"]["w"], 1180);
    assert_eq!(saved["window_box"]["h"], 820);

    // closing saves the final rect too, not just the last poll's sample
    cx.simulate_resize(size(px(1240.), px(860.)));
    cx.run_until_parked();
    assert!(cx.simulate_close(), "the window closes as asked");
    let after_close: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(
        after_close["window_box"]["w"], 1240,
        "the close samples the rect it went away with"
    );

    // the next launch in the same HOME opens at the remembered box
    let restored = warp_notes::ui_prefs::UiPrefs::load()
        .window_box
        .expect("the poll and the close both wrote it");
    assert_eq!((restored.w, restored.h), (1240, 860));
    let (handle, _page) = open_at_launch_bounds(cx, launch);
    let cx = VisualTestContext::from_window(handle, cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        cx.update(|window, _| window.bounds()),
        gpui::Bounds::new(
            Point {
                x: px(restored.x as f32),
                y: px(restored.y as f32),
            },
            size(px(1240.), px(860.))
        ),
        "the second launch opens at the remembered rect, not the design's"
    );

    let _ = std::fs::remove_dir_all(&home);
}
/// `Ctrl+P` used to stop at the twelfth row: both `palette_rows` branches ended
/// in `.take(12)`, so the thirteenth match of a twenty-note query could not be
/// reached at all. The typed list is now the whole result set in a
/// `uniform_list`, and the selection scrolls its row into view.
#[gpui::test]
fn quick_open_reaches_a_match_past_the_twelfth_row(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-long");
    let alpha = home.join("notes/projects/alpha");
    // twenty notes that all match "rowtwo", so a query over them has more
    // results than the old twelve-row window could show
    let names: Vec<String> = (0..20)
        .map(|ix| {
            let name = format!("rowtwo-{ix:02}.md");
            std::fs::write(alpha.join(&name), format!("# rowtwo {ix}\n")).unwrap();
            name
        })
        .collect();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    assert!(
        bounds(cx, "palette-card").is_some(),
        "Ctrl+P opens the card"
    );

    set_palette(cx, &page, "rowtwo");
    draw(cx);
    // the typed list is the whole answer, not a dozen of it
    let rows = page.read_with(cx, |page, cx| page.palette_rows_for_probe(cx));
    assert!(
        rows.len() > 12,
        "a typed query is not capped at twelve: {} rows",
        rows.len(),
    );
    assert!(
        rows.iter().all(|path| path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("rowtwo-"))),
        "every row is a query match",
    );

    // Down walks the selection past the twelfth row; the list scrolls with it
    // rather than leaving the cursor off screen.
    for _ in 0..12 {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
    }
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.palette_selected_for_probe()),
        12,
        "twelve Downs land on the thirteenth row",
    );
    // the list scrolled with the selection: a row stepped past the viewport
    // must be on screen, or the keyboard would walk through an invisible list
    let scrolled = page.read_with(cx, |page, _| page.palette_scroll_offset_for_probe());
    assert!(
        scrolled.y < px(0.),
        "the list scrolls to keep the thirteenth row in view: {scrolled:?}",
    );
    let selected = page.read_with(cx, |page, cx| {
        page.palette_rows_for_probe(cx)
            .get(page.palette_selected_for_probe())
            .cloned()
    });
    let thirteenth = selected.expect("the thirteenth row exists");
    assert_eq!(
        thirteenth
            .file_name()
            .map(|n| n.to_string_lossy().to_string()),
        Some("rowtwo-12.md".to_string()),
        "the scorer's order puts rowtwo-12.md thirteenth",
    );
    // the row is on screen: uniform_list renders only the viewport, so a row
    // past the first screenful is drawn exactly when the selection brought it
    // into view
    assert!(
        bounds(cx, "palette-row-12").is_some(),
        "the selected thirteenth row is rendered, not clipped out of the list",
    );

    // End reaches the last row: the explicit Create action now follows every
    // match, so the notes keep their order and the create stays last.
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    draw(cx);
    let last_index = page.read_with(cx, |page, cx| page.palette_rows_for_probe(cx).len());
    assert_eq!(
        page.read_with(cx, |page, _| page.palette_selected_for_probe()),
        last_index,
        "End goes to the Create row after the last match",
    );
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.palette_selected_for_probe()),
        0,
        "Home goes back to the first match",
    );

    // walk back to the thirteenth and open it: the note that opens is the
    // thirteenth match, which the old cap made unreachable
    for _ in 0..12 {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
    }
    draw(cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "palette-card").is_none(),
        "Enter closes quick open",
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(alpha.join(names[12].clone())),
        "Enter opens the thirteenth match, not a row the cap allowed",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A typed row shows why it matched: `fuzzy_score_spans` — the same walk that
/// ranks the row, not a second scorer — reports the byte ranges the row marks,
/// and the rendered row carries the darkening highlight those ranges paint.
#[gpui::test]
fn quick_open_marks_the_text_that_matched(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-mark");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    // the resting card marks nothing: there is no query to mark
    assert!(
        bounds(cx, "palette-marked-0").is_none(),
        "an empty query leaves the rows unmarked",
    );

    set_palette(cx, &page, "task");
    draw(cx);
    assert!(bounds(cx, "palette-row-0").is_some(), "the match is listed");
    assert!(
        bounds(cx, "palette-marked-0").is_some(),
        "a typed row carries the mark its match ranges paint",
    );
    assert!(
        bounds(cx, "palette-row-title-0").is_some(),
        "the title is a rendered element, so the mark lands in the frame",
    );

    // the mark is not a second opinion: the rendered row's spans are the
    // scorer's own, and they select the query from the title
    let marked = page.read_with(cx, |page, cx| {
        page.palette_rows_for_probe(cx)
            .first()
            .map(|path| path.file_name().map(|n| n.to_string_lossy().to_string()))
    });
    assert_eq!(
        marked.flatten().as_deref(),
        Some("task.md"),
        "the marked row is the query's best match",
    );

    // clearing the query goes back to the resting list, and the marks go with
    // it — the row selector survives, the mark does not
    set_palette(cx, &page, "");
    draw(cx);
    assert!(
        bounds(cx, "palette-row-0").is_some(),
        "the resting card still lists pinned and recent notes",
    );
    assert!(
        bounds(cx, "palette-marked-0").is_none(),
        "a cleared query clears the marks",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The resting card stays capped on purpose, and says so: its footer names the
/// larger list a query reaches instead of claiming the twelve rows are the
/// store.
#[gpui::test]
fn the_resting_card_footer_names_the_way_to_the_rest(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-footer");
    let alpha = home.join("notes/projects/alpha");
    for ix in 0..20 {
        std::fs::write(alpha.join(format!("extra-{ix:02}.md")), "# extra\n").unwrap();
    }
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "palette-footer").is_some(),
        "the resting card carries the footer the hint lives in",
    );
    // the resting list stops at twelve even though the store is bigger
    let rows = page.read_with(cx, |page, cx| page.palette_rows_for_probe(cx));
    assert_eq!(rows.len(), 12, "the resting card stays at twelve rows");

    // a typed query reaches every match
    set_palette(cx, &page, "extra");
    let rows = page.read_with(cx, |page, cx| page.palette_rows_for_probe(cx));
    assert_eq!(rows.len(), 20, "a typed query lists every match");

    let _ = std::fs::remove_dir_all(&home);
}

/// The quick-open rows must not be drawn on top of each other.
///
/// A `uniform_list` lays every row out into one measured height, and the row
/// holds two `StyledText` lines whose natural height is larger than their font
/// size. The first cut of the typed list sized the row at 40 px and the rows
/// overlapped — visible in a capture as one title drawn over the next row's
/// path — while every probe still passed, because none of them measured a row.
/// This one does: the drawn row boxes must stack without intersecting.
#[gpui::test]
fn quick_open_rows_do_not_overlap(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-palette-rows");
    // a store wide enough to fill the card, then a query that matches it all
    for index in 0..20 {
        std::fs::write(
            home.join(format!("notes/projects/alpha/row-{index:02}.md")),
            format!("# Row {index}\n\nbody {index}\n"),
        )
        .unwrap();
    }
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    // a query wide enough to fill the card, so several rows are laid out
    let input = page.read_with(cx, |page, _| page.palette_input_handle().clone());
    cx.update(|window, cx| {
        input.update(cx, |field, cx| {
            field.set_value("row".to_string(), window, cx)
        });
    });
    draw(cx);
    cx.run_until_parked();
    draw(cx);

    // The row's own box is placed by the list; what overflowed was the two
    // text lines inside it — the path of one row sat under the title of the
    // next. So measure the lines: each title over its own path, and the pair
    // contained by the row that owns them.
    let mut rows = 0;
    for index in 0..6usize {
        let row: &'static str = Box::leak(format!("palette-row-{index}").into_boxed_str());
        let title: &'static str = Box::leak(format!("palette-row-title-{index}").into_boxed_str());
        let path: &'static str =
            Box::leak(format!("palette-row-relative-{index}").into_boxed_str());
        let (Some(row), Some(title), Some(path)) =
            (bounds(cx, row), bounds(cx, title), bounds(cx, path))
        else {
            break;
        };
        rows += 1;
        assert!(
            title.origin.y + title.size.height <= path.origin.y + px(0.5),
            "row {index}: the path line starts above the title's foot"
        );
        assert!(
            path.origin.y + path.size.height <= row.origin.y + row.size.height + px(0.5),
            "row {index}: its text is {} tall inside a {} row — the overflow lands on the next row",
            (path.origin.y + path.size.height) - title.origin.y,
            row.size.height
        );
    }
    assert!(rows > 2, "the card drew {rows} row(s) to measure");

    let _ = std::fs::remove_dir_all(&home);
}

/// "New from template…" seeds the create form's name field with the template's
/// stem and its body with the rendered template: the note on disk is the
/// template with the title, date and time filled in, in the folder the plain
/// new note lands in.
#[gpui::test]
fn new_from_template_uses_the_template_body(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-template-body");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let templates = store.join(".warp-notes/templates");
    std::fs::create_dir_all(&templates).unwrap();
    std::fs::write(
        templates.join("brief.md"),
        "# {{title}}\n\nopened {{date}} at {{time}}\n",
    )
    .unwrap();
    // a dot file and a non-markdown file are not templates the menu offers
    std::fs::write(templates.join(".hidden.md"), "# hidden\n").unwrap();
    std::fs::write(templates.join("notes.txt"), "# text\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(store.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the row menu lists the picker beside the plain verbs
    click_str(cx, "note-actions-note.md");
    assert!(
        bounds(cx, "notes-menu-new-from-template").is_some(),
        "the row menu offers the templates",
    );
    click(cx, "notes-menu-new-from-template");
    assert!(
        bounds(cx, "notes-template-brief").is_some(),
        "the picker lists the store's templates by stem",
    );
    assert!(
        bounds(cx, "notes-template-.hidden").is_none(),
        "a dot file is not a template row",
    );
    click_str(cx, "notes-template-brief");
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "picking a template opens the create form",
    );
    let name_handle = page.read_with(cx, |page, _| page.create_name_input_handle().clone());
    assert_eq!(
        cx.update(|_, cx| name_handle.read(cx).value().to_string()),
        "brief",
        "the form's name field starts from the template's stem",
    );
    // The prefill is selected, not merely placed: a single-line field parks
    // the caret at the end of a value it is given, so typing used to append to
    // the template's name ("briefStandup.md") instead of replacing it.
    let selected = cx.update(|_, cx| name_handle.read(cx).selected_range().clone());
    assert_eq!(
        selected,
        0.."brief".len(),
        "the template's stem is selected so typing replaces it",
    );

    // the store's hidden folder is never a row in the tree
    assert!(
        bounds(cx, "note-item-.warp-notes").is_none(),
        "the templates folder stays out of the tree",
    );

    // typing replaces the selection instead of appending to it
    cx.simulate_keystrokes("standup");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        cx.update(|_, cx| name_handle.read(cx).value().to_string()),
        "standup",
        "typing over the prefill replaces the template's name",
    );

    // Enter in the armed name field is the form's submit, same as Ctrl+N's
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let created = alpha.join("standup.md");
    assert!(created.is_file(), "the note landed in the pinned repo");
    let body = std::fs::read_to_string(&created).unwrap();
    assert!(
        body.starts_with("# standup\n\nopened "),
        "the template rendered the title: {body:?}",
    );
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert!(
        body.contains(&today) && body.contains(" at "),
        "the template rendered the clock: {body:?}",
    );
    assert!(
        !body.contains("{{"),
        "no placeholder survives the render: {body:?}",
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created),
        "the new note opens",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// "Today's note" creates `<scope>/journal/<today>.md` on the first press and
/// opens the same file on the second — while an existing daily note keeps the
/// bytes (and the mtime) the user last wrote.
/// "New note here" is the plain create verb. A template picked by "New from
/// template…" and then abandoned (the form closed) must not seed its body
/// into the next note, which is what the create form's own paths all guard
/// against — this one used to be the gap.
#[gpui::test]
fn an_abandoned_template_does_not_seed_new_note_here(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-template-leak");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let templates = store.join(".warp-notes/templates");
    std::fs::create_dir_all(&templates).unwrap();
    std::fs::write(templates.join("brief.md"), "# {{title}} brief\n").unwrap();

    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(store.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // pick a template, then abandon the form
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-new-from-template");
    click_str(cx, "notes-template-brief");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-create-form").is_none(),
        "the abandoned form closed"
    );

    // the plain verb must not carry the template it left behind
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-new-note");
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "New note here opens the form"
    );
    cx.simulate_input("plain");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let created = alpha.join("plain.md");
    assert!(created.is_file(), "the note was created");
    assert_eq!(
        std::fs::read_to_string(&created).unwrap(),
        "",
        "a plain new note is empty, never a template picked earlier"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn todays_note_creates_then_reopens(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-daily");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let templates = store.join(".warp-notes/templates");
    std::fs::create_dir_all(&templates).unwrap();
    std::fs::write(
        templates.join("daily.md"),
        "# {{title}}\n\njournal {{date}}\n",
    )
    .unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(store.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // the row menu carries the day next to the create verbs
    click_str(cx, "note-actions-note.md");
    assert!(
        bounds(cx, "notes-menu-todays-note").is_some(),
        "the row menu offers today's note",
    );
    click(cx, "notes-menu-todays-note");

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    // a pinned repo keeps its days in its own folder, not the store's
    let daily = alpha.join("journal").join(format!("{today}.md"));
    assert!(
        daily.is_file(),
        "the first press created the day under the pinned repo: {daily:?}",
    );
    let opened = page.read_with(cx, |page, _| page.open_note_path());
    assert_eq!(opened, Some(daily.clone()), "the day opens");
    let first = std::fs::read_to_string(&daily).unwrap();
    assert!(
        first.starts_with(&format!("# {today}")) && first.contains(&format!("journal {today}")),
        "the daily template rendered with the day as its title: {first:?}",
    );

    // the user writes into the day; the second press must not touch that
    std::fs::write(&daily, "# my day\n\nkept\n").unwrap();
    let before = std::fs::metadata(&daily).unwrap().modified().unwrap();
    let written = std::fs::read_to_string(&daily).unwrap();

    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-todays-note");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(daily.clone()),
        "the second press opens the same note",
    );
    assert_eq!(
        std::fs::read_to_string(&daily).unwrap(),
        written,
        "the second press does not rewrite the existing day",
    );
    assert_eq!(
        std::fs::metadata(&daily).unwrap().modified().unwrap(),
        before,
        "the file was never touched, so its mtime is unchanged",
    );
    assert_eq!(
        std::fs::read_dir(alpha.join("journal"))
            .map(|entries| entries.filter_map(|e| e.ok()).count())
            .unwrap_or_default(),
        1,
        "one day, one note",
    );

    // the list head's plus keeps its one-click form and carries the same two
    // ways to start a note in a caret beside it, so the day is reachable
    // without a row to right-click
    click(cx, "note-new-menu");
    assert!(
        bounds(cx, "notes-menu-head-new-from-template").is_some(),
        "the head menu offers the templates",
    );
    assert!(
        bounds(cx, "notes-menu-head-todays-note").is_some(),
        "the head menu offers the day",
    );

    let _ = std::fs::remove_dir_all(&home);
}
/// D7's follow-up: a rename rewrites the `[[wikilinks]]` that named the old
/// stem, in every note of the scope, and says how many it moved. The three
/// spellings prove the splice touches the target only: a bare link, an alias
/// and a heading suffix all point at the new name, and the rest of the
/// sentence is byte-identical.
#[gpui::test]
fn rename_rewrites_the_wikilinks_that_named_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-link-rename");
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("alpha.md"), "# Alpha\n\nits own note\n").unwrap();
    std::fs::write(
        alpha.join("beta.md"),
        "See [[alpha]] and [[alpha|the first]] and [[alpha#Notes]].\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-alpha.md");
    click_str(cx, "note-actions-alpha.md");
    click(cx, "notes-menu-rename");
    set_prompt(cx, &page, "gamma");
    click(cx, "notes-prompt-confirm");

    assert!(
        alpha.join("gamma.md").exists() && !alpha.join("alpha.md").exists(),
        "the rename itself landed"
    );
    // the confirmed rename's own frame has already drained the background
    // jobs the click helper parks on; the tree follows the new name
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-item-gamma.md").is_some(),
        "the tree follows the rename"
    );
    let beta = std::fs::read_to_string(alpha.join("beta.md")).unwrap();
    assert_eq!(
        beta, "See [[gamma]] and [[gamma|the first]] and [[gamma#Notes]].\n",
        "the target moved, the alias and the heading stayed"
    );
    assert_eq!(
        std::fs::read_to_string(alpha.join("gamma.md")).unwrap(),
        "# Alpha\n\nits own note\n",
        "the renamed note's own text is untouched"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe()),
        Some("note renamed · 3 links updated".to_string()),
        "the toast counts what it moved, once the pass lands"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(
            page.note_paths_for_probe()
                .iter()
                .filter(|path| path.file_name().is_some_and(|name| name == "beta.md"))
                .count(),
            1,
            "beta.md is still one note in the tree"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// A rename never reloads the open buffer: the links in it change as one
/// editor edit, so the unsaved text survives and `Ctrl+Z` takes the old
/// targets back. A blind disk write would lose the buffer and its history.
#[gpui::test]
fn rename_keeps_a_dirty_buffer_and_its_undo(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-link-dirty");
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("alpha.md"), "# Alpha\n").unwrap();
    std::fs::write(alpha.join("beta.md"), "<- [[alpha]] and more.\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // open beta and type into it: the buffer is dirty before the rename
    click(cx, "note-item-beta.md");
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-end");
    cx.simulate_input("draft");
    cx.run_until_parked();
    let typed = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert!(typed.contains("draft"), "the probe typed into the buffer");

    click_str(cx, "note-actions-alpha.md");
    click(cx, "notes-menu-rename");
    set_prompt(cx, &page, "gamma");
    click(cx, "notes-prompt-confirm");

    let renamed = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert!(
        renamed.contains("[[gamma]]"),
        "the dirty buffer followed the rename: {renamed:?}"
    );
    assert!(
        renamed.contains("draft"),
        "and kept the unsaved text: {renamed:?}"
    );
    // the edit went through the editor, so one undo puts the old target back;
    // the rename prompt handed the keys back to the list, so take the editor
    // again first
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undone = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert!(
        undone.contains("[[alpha]]") && !undone.contains("[[gamma]]"),
        "Ctrl+Z restored the original link: {undone:?}"
    );
    assert!(
        undone.contains("draft"),
        "and left the rest of the buffer alone: {undone:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The pass only owns links that resolved before the rename: a target that
/// already named no note is someone else's typo, not this rename's edge.
#[gpui::test]
fn a_link_that_already_fails_to_resolve_is_left_alone(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-link-missing");
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("alpha.md"), "# Alpha\n").unwrap();
    std::fs::write(alpha.join("beta.md"), "[[missing]] then [[alpha]]\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click_str(cx, "note-actions-alpha.md");
    click(cx, "notes-menu-rename");
    set_prompt(cx, &page, "gamma");
    click(cx, "notes-prompt-confirm");

    assert_eq!(
        std::fs::read_to_string(alpha.join("beta.md")).unwrap(),
        "[[missing]] then [[gamma]]\n",
        "the broken link is untouched, the resolved one moved"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe()),
        Some("note renamed · 1 link updated".to_string()),
        "only the link that resolved counts"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The folder case shares the same pass: renaming a folder moves the links
/// that start with its path, keeps the heading suffix, and leaves a link that
/// leads with some other folder alone.
#[gpui::test]
fn a_folder_rename_moves_the_links_under_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-link-folder");
    let alpha = home.join("notes/projects/alpha");
    std::fs::create_dir_all(alpha.join("plans")).unwrap();
    std::fs::write(alpha.join("plans/roadmap.md"), "# Roadmap\n").unwrap();
    std::fs::write(
        alpha.join("beta.md"),
        "[[plans/roadmap]] and [[alpha/plans/roadmap#Goals]]\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // collapse nothing: the folder band is drawn even when closed
    click_str(cx, "note-actions-plans");
    click(cx, "notes-menu-rename");
    set_prompt(cx, &page, "roadmaps");
    click(cx, "notes-prompt-confirm");

    let beta = std::fs::read_to_string(alpha.join("beta.md")).unwrap();
    assert_eq!(
        beta, "[[roadmaps/roadmap]] and [[alpha/plans/roadmap#Goals]]\n",
        "the link that led with the folder moved; the heading stayed and a \
         link that leads elsewhere is not this folder's"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe()),
        Some("folder renamed · 1 link updated".to_string()),
        "the toast says folder and counts the moved link"
    );
    assert!(alpha.join("roadmaps/roadmap.md").exists());

    let _ = std::fs::remove_dir_all(&home);
}

fn set_folder_picker(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, value: &str) {
    let input = page.read_with(cx, |page, _| page.folder_picker_input_handle().clone());
    cx.update(|window, cx| {
        input.update(cx, |field, cx| {
            field.set_value(value.to_string(), window, cx)
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

/// The row menu's "Move to folder…" used to be a free-text path: a typo got
/// "folder does not exist" and nothing showed which folders existed. The card
/// now lists the scope's real folders from the tree already in hand, filters
/// them with the palette's scorer, and Enter moves the note through the same
/// `move_entry` + `after_path_change` pair — so the open path follows.
#[gpui::test]
fn move_to_folder_picks_a_folder_from_the_list(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-folder-pick");
    let alpha = home.join("notes/projects/alpha");
    // a nested tree: the picker must list the scope root and every folder
    // below it, at any depth
    std::fs::create_dir_all(alpha.join("archive/deep")).unwrap();
    std::fs::create_dir_all(alpha.join("drafts")).unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-move");
    draw(cx);
    assert!(
        bounds(cx, "folder-picker").is_some(),
        "the row menu opens the picker card",
    );
    assert!(
        bounds(cx, "folder-picker-input").is_some(),
        "the card has a filter field",
    );
    assert!(
        bounds(cx, "folder-picker-row-0").is_some(),
        "the card lists the scope root first, so 'move back to the top' is a row",
    );

    let rows = page.read_with(cx, |page, cx| page.folder_picker_rows_for_probe(cx));
    assert_eq!(
        rows.first(),
        Some(&alpha),
        "the scope root is the first row: {rows:?}",
    );
    assert!(
        rows.contains(&alpha.join("archive")) && rows.contains(&alpha.join("archive/deep")),
        "every real folder is listed, nested ones included: {rows:?}",
    );
    assert!(
        rows.contains(&alpha.join("drafts")),
        "the folders next to the entry are listed too: {rows:?}",
    );

    // type a filter: the list narrows to the folders the scorer matches
    set_folder_picker(cx, &page, "deep");
    draw(cx);
    let rows = page.read_with(cx, |page, cx| page.folder_picker_rows_for_probe(cx));
    assert_eq!(
        rows,
        vec![alpha.join("archive/deep")],
        "the filter narrows the list to the matching folder: {rows:?}",
    );

    // Enter picks the selected row and the note moves, on disk and in the page
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(
        bounds(cx, "folder-picker").is_none(),
        "Enter closes the card",
    );
    assert!(!alpha.join("note.md").exists(), "the old path is gone");
    assert_eq!(
        std::fs::read_to_string(alpha.join("archive/deep/note.md")).unwrap(),
        "# Note\n\nHello **world**.\n",
        "the note is at the picked folder on disk",
    );
    page.read_with(cx, |page, _| {
        assert_eq!(
            page.open_note_path(),
            Some(alpha.join("archive/deep/note.md")),
            "the editor followed the move, not just the toast",
        );
        assert_eq!(
            page.tab_paths_for_probe(),
            vec![alpha.join("archive/deep/note.md")],
            "the tab followed the move",
        );
    });
    assert_eq!(
        cx.window_title().as_deref(),
        Some("note.md — Warp Notes"),
        "the window title follows the moved note",
    );
    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(
        prefs["open_note"], "projects/alpha/archive/deep/note.md",
        "the remembered note follows the move",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Escape on the folder picker closes it and leaves the note exactly where it
/// was: a card that can move a file must be cancellable.
#[gpui::test]
fn move_picker_escape_leaves_the_note_alone(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-folder-escape");
    let alpha = home.join("notes/projects/alpha");
    std::fs::create_dir_all(alpha.join("archive")).unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    click(cx, "note-item-note.md");
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-move");
    draw(cx);
    assert!(bounds(cx, "folder-picker").is_some(), "the picker is up");

    // the selection is on a folder that would move it, and none of it happens
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        bounds(cx, "folder-picker").is_none(),
        "Escape closes the card",
    );
    assert!(
        alpha.join("note.md").exists(),
        "the note stays where it was after Escape",
    );
    assert!(
        !alpha.join("archive/note.md").exists(),
        "nothing landed in the folder the selection pointed at",
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(alpha.join("note.md")));
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// The picker is a keyboard list like the quick open: the selection walks
/// down and the list scrolls to keep the row in view, so a folder past the
/// tenth row is reachable without a pointer.
#[gpui::test]
fn the_move_picker_keeps_its_selection_in_view(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-folder-scroll");
    let alpha = home.join("notes/projects/alpha");
    // enough folders that the ten-row viewport has to scroll
    for index in 0..16 {
        std::fs::create_dir_all(alpha.join(format!("folder-{index:02}"))).unwrap();
    }
    // the folders sort above the notes, so the note is opened by launch: the
    // tree draws only its viewport and the row would be below the fold
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(alpha.join("note.md")),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // the folders sort above the note, so the row would sit below the tree's
    // viewport: reach the note with the keyboard instead of a click
    cx.simulate_keystrokes("ctrl-shift-e end shift-f10");
    draw(cx);
    click(cx, "notes-menu-move");
    draw(cx);
    let row_count = page.read_with(cx, |page, cx| page.folder_picker_rows_for_probe(cx).len());
    assert!(
        row_count > 10,
        "the probe seeded {row_count} folder rows, enough to overflow the viewport",
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.folder_picker_scroll_offset_for_probe()),
        gpui::Point::default(),
        "a fresh card starts at the top of its list",
    );

    for _ in 0..12 {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
    }
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.folder_picker_selected_for_probe()),
        12,
        "twelve Downs land on the thirteenth row",
    );
    let scrolled = page.read_with(cx, |page, _| page.folder_picker_scroll_offset_for_probe());
    assert!(
        scrolled.y < px(0.),
        "the list scrolls to keep the stepped row in view: {scrolled:?}",
    );
    assert!(
        bounds(cx, "folder-picker-row-12").is_some(),
        "the selected row is drawn, not clipped out of the viewport",
    );

    // End reaches the last row, Home comes back to the root row
    cx.simulate_keystrokes("end");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.folder_picker_selected_for_probe()),
        row_count - 1,
        "End goes to the last folder",
    );
    cx.simulate_keystrokes("home");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.folder_picker_selected_for_probe()),
        0,
        "Home goes back to the scope root",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Moving the open note must not look like an external edit: the tab follows
/// the new path and the buffer stays clean, so no conflict bar appears.
///
/// The first cut of the folder picker moved the file and updated `open_note`,
/// and the next store poll then compared the *old* baseline with the new
/// file's metadata and raised "changed on disk" over a note the user had just
/// moved themselves — visible in a capture, invisible to a probe that only
/// read the path.
#[gpui::test]
fn moving_the_open_note_keeps_the_buffer_clean(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-move-conflict");
    let alpha = home.join("notes/projects/alpha");
    std::fs::create_dir_all(alpha.join("archive")).unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    cx.update(|window, cx| drop(window.draw(cx)));
    click_str(cx, "note-actions-note.md");
    click(cx, "notes-menu-move");
    set_folder_picker(cx, &page, "archive");
    click(cx, "folder-picker-row-0");

    let moved = alpha.join("archive/note.md");
    assert!(moved.is_file(), "the move landed on disk");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(moved.clone()),
        "the tab followed the move",
    );
    // the note was not touched by anyone else, so the editor must not claim a
    // conflict: that is the difference between a move and an external edit
    assert!(
        bounds(cx, "note-conflict").is_none(),
        "a move the user made is not a changed-on-disk conflict",
    );
    // ...and the next store poll, which is where the false conflict surfaced,
    // still finds nothing to complain about
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.update(|window, cx| {
        page.update(cx, |page, cx| page.refresh_from_disk_for_probe(window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-conflict").is_none(),
        "a poll after the move still sees a clean buffer",
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The rename field arrives with the old name selected, so typing replaces it
/// instead of appending to it.
///
/// `set_value` follows HTML `<input>`: a single-line field parks the caret at
/// the end. F2 on `Welcome.md` therefore turned a typed `Readme` into
/// `WelcomeReadme.md` — and the same wart in the template prefill made
/// `meeting` + `Standup` into `meetingStandup.md`. Both prefills now select
/// what they put in the field.
#[gpui::test]
fn the_rename_prompt_selects_the_name_it_prefills(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-rename-select");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("ctrl-shift-e f2");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let field = page.read_with(cx, |page, _| page.prompt_input_handle().clone());
    assert_eq!(
        cx.update(|_, cx| field.read(cx).selected_range().clone()),
        0.."note".len(),
        "the old name is selected, so typing replaces it",
    );
    cx.simulate_keystrokes("renamed");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| field.read(cx).value().to_string()),
        "renamed",
        "typing over the prefill does not append to the old name",
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(alpha.join("renamed.md").is_file());
    assert!(!alpha.join("noterenamed.md").exists());

    let _ = std::fs::remove_dir_all(&home);
}

/// `Ctrl+Shift+T` is the undo for `Ctrl+W`: the tab closes, and the chord brings
/// it back as a kept tab that takes the focus.
///
/// The stack is consumed as it is used — a second press restores the tab that
/// was closed before it rather than opening the first one twice — and an empty
/// stack is a no-op, so the chord never invents a tab. Closing the middle tab
/// is the awkward case the strip has: the re-opened tab is appended rather than
/// inserted, and what the probe pins is that the path, the kept state and the
/// focus are all back.
#[gpui::test]
fn ctrl_shift_t_reopens_the_closed_tab(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-reopen");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let task = alpha.join("task.md");
    let list = alpha.join("list.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    open_three_tabs(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), task.clone(), list.clone()]
    );

    // close the middle tab: the stack holds it, newest first
    click(cx, "note-tab-close-1");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), list.clone()]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe()),
        vec![task.clone()],
        "a tab closed by its own × lands on the reopen stack"
    );

    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), list.clone(), task.clone()],
        "the closed tab is back, and only once"
    );
    // the first tab is still the preview `open_three_tabs` left behind; the
    // reopened one is kept, so the next single click in the list cannot take
    // its slot over
    assert!(
        !page.read_with(cx, |page, _| page.preview_tabs_for_probe())[2],
        "a reopened tab is kept, not a preview the next click takes over"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(task.clone()),
        "the reopened note takes the focus"
    );
    assert!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe())
            .is_empty(),
        "reopening consumes the entry"
    );

    // an empty stack is a no-op, not a duplicate
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), list.clone(), task.clone()],
        "a second press with nothing closed changes nothing"
    );

    // newest first: two closes come back in the reverse order of the closes
    click(cx, "note-tab-close-2");
    click(cx, "note-tab-close-0");
    assert_eq!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe()),
        vec![note.clone(), task.clone()],
        "the stack is newest first"
    );
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(note.clone()),
        "the most recently closed tab comes back first"
    );
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(task.clone()),
        "the next press restores the tab closed before it"
    );

    // "Close other tabs" is a deliberate close too, so the tabs it takes are
    // re-openable: the menu closes right to left so the strip's indices stay
    // valid, which puts the leftmost closed tab on top of the stack — the
    // chords then walk the strip back left to right, the way it read.
    right_click(cx, "note-tab-1");
    click(cx, "notes-tab-menu-close-others");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone()]
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe()),
        vec![list.clone(), task.clone()],
        "the tabs a menu closed land on the reopen stack"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A note that went away is reported, not recreated.
///
/// The trap: `open_note_inner` hands a missing path to `read_note`, which reads
/// an empty string rather than failing, so a reopen would show a blank note and
/// the next autosave would leave an empty file where the user deleted one. The
/// chord checks the disk first and drops the entry instead, in the same short
/// voice the template menu uses for its own gone file.
#[gpui::test]
fn reopening_a_trashed_note_does_not_resurrect_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-reopen-gone");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let task = alpha.join("task.md");
    let list = alpha.join("list.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    open_three_tabs(cx);
    click(cx, "note-tab-close-0");
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![task.clone(), list.clone()]
    );

    // the note leaves the disk behind the app's back, as a Trash from another
    // window would
    std::fs::remove_file(&note).unwrap();
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        !note.exists(),
        "the chord must not recreate a note the user deleted"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![task, list],
        "the strip is untouched and no empty tab appeared"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe()),
        Some("that note is gone".to_string()),
        "the app says so in its notice voice"
    );
    assert!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe())
            .is_empty(),
        "a note that is gone is dropped rather than retried on every press"
    );

    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------
// Recovered buffers (Settings → General)
// ---------------------------------------------------------------------------

/// A parked buffer's name as `park_recovery` writes it: local `%Y%m%d-%H%M%S`,
/// a 4-hex rand and the note's own file name.
fn parked_name(stamp: &str, rand: &str, note: &str) -> String {
    format!("{stamp}-{rand}-{note}")
}

/// A stamp the launch purge will keep: the real park is never older than 30
/// days, and a stamp far in the past would (correctly) be purged on open.
fn parked_stamp(seconds_ago: i64) -> String {
    (chrono::Local::now() - chrono::Duration::seconds(seconds_ago))
        .format("%Y%m%d-%H%M%S")
        .to_string()
}

/// A scratch config folder under the scenario's own home, so a probe never
/// reads or writes the developer's real recovery folder.
fn recovery_dir(home: &std::path::Path) -> PathBuf {
    warp_notes::recovery::dir(&home.join(".warp").join("notes"))
}

fn park_copy(home: &std::path::Path, name: &str, body: &str) -> PathBuf {
    let dir = recovery_dir(home);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}

#[gpui::test]
fn recovered_buffers_list_what_was_parked(cx: &mut TestAppContext) {
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-recovery-list");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    // two plausible parks: a conflicting "note.md" and a stray "todo.md"
    park_copy(
        &home,
        &parked_name(&parked_stamp(2 * 86_400), "0a1b", "note.md"),
        "mine\n",
    );
    park_copy(
        &home,
        &parked_name(&parked_stamp(3_600), "beef", "todo.md"),
        "todo\n",
    );

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "rail-settings");
    click(cx, "settings-recovery-open");
    assert!(
        bounds(cx, "notes-recovery-dialog").is_some(),
        "the Recovered buffers card opens from Settings"
    );
    // both rows are drawn, newest first, each naming its note's file
    assert!(bounds(cx, "recovery-row-0").is_some());
    assert!(bounds(cx, "recovery-row-1").is_some());
    assert!(bounds(cx, "recovery-row-2").is_none());
    let newest = bounds(cx, "recovery-open-0").expect("the newest row has its verbs");
    let older = bounds(cx, "recovery-open-1").expect("the older row has its verbs");
    assert!(
        newest.origin.y < older.origin.y,
        "the newest park is listed first"
    );
    // the row's own text is the note's name, which a probe reads off the list
    // summary the card draws from
    let names: Vec<String> = warp_notes::recovery::list(&recovery_dir(&home))
        .into_iter()
        .map(|entry| entry.note_name)
        .collect();
    assert_eq!(names, ["todo.md", "note.md"], "both note names are listed");

    // Open shows the text read-only and never writes a note
    click(cx, "recovery-open-1");
    assert!(bounds(cx, "recovery-preview").is_some(), "Open previews it");
    // the header names the note the buffer belongs to, not the file the app
    // parked it in: the id prefix is the app's bookkeeping, not the user's
    let header = page
        .read_with(cx, |page, _| page.recovery_preview_name_for_probe())
        .expect("the preview remembers whose text it is");
    assert_eq!(header, "note.md", "the preview header names the note");
    assert_eq!(
        std::fs::read_to_string(home.join("notes/projects/alpha/note.md")).unwrap(),
        "# Note\n\nHello **world**.\n",
        "opening a parked buffer leaves the note alone"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-recovery-dialog").is_none(),
        "Escape closes the card"
    );
    let page_focus = page.read_with(cx, |page, _| page.page_focus_handle());
    assert!(
        cx.update(|window, _| page_focus.is_focused(window)),
        "with the list out of the section, the page root takes the keys back"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_recovered_buffer_can_be_deleted(cx: &mut TestAppContext) {
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-recovery-delete");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    let doomed = park_copy(
        &home,
        &parked_name(&parked_stamp(2 * 86_400), "0a1b", "note.md"),
        "mine\n",
    );
    let kept = park_copy(
        &home,
        &parked_name(&parked_stamp(3_600), "beef", "todo.md"),
        "todo\n",
    );

    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "rail-settings");
    click(cx, "settings-recovery-open");
    // the newest row is todo.md, the older one note.md. The first press asks.
    click(cx, "recovery-delete-1");
    assert!(
        doomed.exists(),
        "one press only asks; the copy is still there"
    );
    assert!(bounds(cx, "recovery-delete-yes-1").is_some());
    // Keep puts the row back without deleting
    click(cx, "recovery-delete-cancel-1");
    assert!(doomed.exists(), "Keep deletes nothing");
    assert!(bounds(cx, "recovery-delete-1").is_some());

    click(cx, "recovery-delete-1");
    click(cx, "recovery-delete-yes-1");
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(!doomed.exists(), "the confirmed copy's file is gone");
    assert!(kept.exists(), "the other copy is untouched");
    assert_eq!(
        warp_notes::recovery::list(&recovery_dir(&home)).len(),
        1,
        "the card lists only the survivor now"
    );
    assert!(
        bounds(cx, "recovery-row-1").is_none(),
        "its row is gone too"
    );
    assert_eq!(
        warp_notes::recovery::list(&recovery_dir(&home))[0].note_name,
        "todo.md",
        "the still-listed copy is the untouched one"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn an_unparseable_recovery_file_is_listed_not_dropped(cx: &mut TestAppContext) {
    // a stray name must not crash the card: it is the user's text either way
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-recovery-stray");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    park_copy(
        &home,
        &parked_name(&parked_stamp(3_600), "0a1b", "note.md"),
        "mine\n",
    );
    // a copy some earlier build (or a hand-edit) left behind: no stamp
    park_copy(&home, "left-behind-copy.md", "precious\n");

    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "rail-settings");
    click(cx, "settings-recovery-open");
    assert!(
        bounds(cx, "recovery-row-1").is_some(),
        "a name that does not parse still gets a row"
    );
    // the stray is the older row and its age cell says so rather than
    // claiming a time it cannot know (the row carries no note age of its own)
    click(cx, "recovery-open-0");
    assert!(
        bounds(cx, "recovery-preview").is_some(),
        "the dated copy opens its preview"
    );
    let entries = warp_notes::recovery::list(&recovery_dir(&home));
    assert_eq!(entries.len(), 2);
    let stray = entries
        .iter()
        .find(|entry| entry.path.ends_with("left-behind-copy.md"))
        .expect("the stray is listed");
    assert_eq!(stray.parked_at, None, "it claims no age it cannot know");
    assert_eq!(stray.note_name, "left-behind-copy.md");

    let _ = std::fs::remove_dir_all(&home);
}

/// Empty Trash is the one control that destroys everything at once, so it asks
/// first: the first press arms the button (the frame draws the confirm
/// selector) and only the second press empties. Before this, one click on
/// `trash-empty` was already the delete.
#[gpui::test]
fn empty_trash_arms_before_it_empties(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-arm");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(store.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    trash_open_note(cx);
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-trash");
    assert_eq!(warp_notes::trash::list_trash(&store).len(), 2);

    click(cx, "rail-settings");
    click(cx, "settings-trash-open");
    assert!(bounds(cx, "notes-trash-dialog").is_some());

    click(cx, "trash-empty");
    assert_eq!(
        warp_notes::trash::list_trash(&store).len(),
        2,
        "the first press only arms: nothing on disk moved"
    );
    assert!(
        bounds(cx, "trash-empty-confirm").is_some(),
        "the armed control is drawn under its own selector"
    );
    assert!(
        bounds(cx, "trash-empty").is_none(),
        "the unarmed control is gone, so the two states are distinct"
    );
    assert!(!alpha.join("note.md").exists(), "the notes stay trashed");

    click(cx, "trash-empty-confirm");
    assert!(
        warp_notes::trash::list_trash(&store).is_empty(),
        "the second press is the deed"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The arm belongs to the card, not to the window: Escape, a press elsewhere
/// in the card and closing it all disarm, so a reopened card never inherits a
/// confirmation the user has forgotten about.
#[gpui::test]
fn a_disarmed_empty_trash_deletes_nothing(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-disarm");
    let store = home.join("notes");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(store.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    trash_open_note(cx);
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-trash");
    assert_eq!(warp_notes::trash::list_trash(&store).len(), 2);

    click(cx, "rail-settings");
    click(cx, "settings-trash-open");
    click(cx, "trash-empty");
    assert!(bounds(cx, "trash-empty-confirm").is_some());

    // Escape closes the card and must take the arm with it
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(bounds(cx, "notes-trash-dialog").is_none());
    assert_eq!(warp_notes::trash::list_trash(&store).len(), 2);

    click(cx, "settings-trash-open");
    assert!(
        bounds(cx, "trash-empty").is_some(),
        "a reopened card starts disarmed"
    );
    click(cx, "trash-empty");
    assert_eq!(
        warp_notes::trash::list_trash(&store).len(),
        2,
        "the reopened press only arms; the old arm did not survive"
    );

    // a press elsewhere in the card also disarms, without emptying
    assert!(
        bounds(cx, "trash-empty-confirm").is_some(),
        "the second press armed it again"
    );
    let row = bounds(cx, "trash-row-0").expect("a row");
    let press = Point::new(
        row.origin.x + row.size.width / 2.,
        row.origin.y + row.size.height / 2.,
    );
    cx.simulate_click(press, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(bounds(cx, "trash-empty").is_some(), "the arm is off again");
    assert_eq!(warp_notes::trash::list_trash(&store).len(), 2);
    assert!(
        bounds(cx, "notes-trash-dialog").is_some(),
        "a press inside the card does not close it"
    );
    // and the close button's path disarms too
    click(cx, "trash-empty");
    click(cx, "trash-close");
    assert!(bounds(cx, "notes-trash-dialog").is_none());
    click(cx, "settings-trash-open");
    assert!(bounds(cx, "trash-empty").is_some());
    click(cx, "trash-empty");
    assert_eq!(warp_notes::trash::list_trash(&store).len(), 2);

    let _ = std::fs::remove_dir_all(&home);
}

/// A confirmed empty still keeps the notes: the entries are renamed into one
/// `emptied-<epoch>` batch folder, the toast's Undo puts them back, and the
/// dialog lists nothing while they are parked.
#[gpui::test]
fn emptying_the_trash_can_be_undone(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-empty-undo");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(store.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    trash_open_note(cx);
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-trash");
    assert_eq!(warp_notes::trash::list_trash(&store).len(), 2);

    click(cx, "rail-settings");
    click(cx, "settings-trash-open");
    click(cx, "trash-empty");
    click(cx, "trash-empty-confirm");
    assert!(warp_notes::trash::list_trash(&store).is_empty());
    assert!(
        !alpha.join("note.md").exists() && !alpha.join("task.md").exists(),
        "the emptied notes are not live"
    );

    assert!(
        bounds(cx, "notes-toast-action").is_some(),
        "the toast offers the undo"
    );
    click(cx, "notes-toast-action");
    assert!(
        alpha.join("note.md").is_file() && alpha.join("task.md").is_file(),
        "the undo puts every emptied note back through restore_entry"
    );
    assert_eq!(
        std::fs::read_to_string(alpha.join("note.md")).unwrap(),
        "# Note\n\nHello **world**.\n",
        "the payload travels with the entry"
    );
    assert!(
        warp_notes::trash::list_trash(&store).is_empty(),
        "restored entries leave the trash"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Copy as HTML takes the live buffer (unsaved edits included), renders the
/// standalone document through `export::to_html`, and lands it on the
/// clipboard.
#[gpui::test]
fn copy_as_html_puts_a_document_on_the_clipboard(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-copy-html");
    // a script tag and a fence: the two shapes the escape rule and the block
    // renderer have to get right
    let body = "# Note\n\n<script>alert(1)</script>\n\n```rust\nfn x() {}\n```\n";
    std::fs::write(home.join("notes/projects/alpha/note.md"), body).unwrap();
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "note-verbs");
    assert!(
        bounds(cx, "notes-menu-copy-html").is_some(),
        "the head's verbs menu carries the HTML verb"
    );
    assert!(
        bounds(cx, "notes-menu-copy-markdown").is_some(),
        "the head's verbs menu carries the Markdown verb"
    );
    click(cx, "notes-menu-copy-html");
    assert!(
        bounds(cx, "notes-toast").is_some(),
        "the copy confirms itself"
    );
    let toast = _page.read_with(cx, |page, _| page.notice_text_for_probe());
    assert_eq!(
        toast.as_deref(),
        Some("copied as HTML"),
        "the toast names the format, not the byte count"
    );

    // gpui's test platform keeps a real clipboard (`current_clipboard_item`),
    // so the document is read back rather than inferred from the toast
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("a clipboard item");
    let text = item.entries.iter().find_map(|entry| match entry {
        gpui::ClipboardEntry::String(text) => Some(text.text.clone()),
        _ => None,
    });
    let copied = text.expect("the clipboard carries the exported text");
    assert!(
        copied.starts_with("<!doctype html>"),
        "the clipboard carries a standalone document, got: {}",
        &copied[..copied.len().min(60)]
    );
    assert!(
        copied.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
        "the note's markup reads as text"
    );
    assert!(
        copied.contains("<pre><code class=\"language-rust\">fn x() {}</code></pre>"),
        "the fence lands in pre/code"
    );
    // and the pure function, against the same buffer
    let rendered = warp_notes::export::to_html("note", body);
    assert!(rendered.starts_with("<!doctype html>"));

    let _ = std::fs::remove_dir_all(&home);
}

/// The Desktop notifications switch is persisted the moment it flips: Settings
/// has no Save.
#[gpui::test]
fn the_desktop_notices_switch_lands_in_the_prefs_file(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-desktop-notices");
    let prefs_path = home.join("settings.json");
    // general now carries five rows, so the window is tall enough to draw the
    // switch without scrolling the pane
    let (handle, _page) = open_page_sized(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
        size(px(1000.), px(1000.)),
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "rail-settings");
    assert!(
        bounds(cx, "settings-row-Desktop notifications").is_some(),
        "General carries the row"
    );
    let before: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&prefs_path).unwrap()).unwrap();
    assert_eq!(
        before["desktop_notices"], true,
        "the mirror is on by default"
    );

    click_str(cx, "switch-Desktop notifications");
    let after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&prefs_path).unwrap()).unwrap();
    assert_eq!(
        after["desktop_notices"], false,
        "flipping the switch writes the prefs file"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Writes a note and stamps its mtime, so the two sort orders can disagree
/// deterministically (a sleep would make the probe slow and flaky).
fn stamp_note(path: &std::path::Path, text: &str, secs: u64) {
    std::fs::write(path, text).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
        .unwrap();
}

/// The names of the rows the list draws, in draw order — name and kind, so a
/// probe can prove the folders never move below a note.
fn drawn_row_names(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>) -> Vec<String> {
    page.read_with(cx, |page, _| {
        page.drawn_rows_for_probe()
            .into_iter()
            .map(|(path, is_folder)| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                if is_folder { format!("{name}/") } else { name }
            })
            .collect()
    })
}

#[gpui::test]
fn the_tree_sorts_by_name_or_newest_first(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-sort");
    let alpha = home.join("notes/projects/alpha");
    // a controlled tree: two folders that sort after the notes by name, and
    // three notes whose name order and mtime order are exact opposites
    std::fs::remove_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(alpha.join("aaa-folder")).unwrap();
    std::fs::create_dir_all(alpha.join("zzz-folder")).unwrap();
    std::fs::write(alpha.join("zzz-folder/inner.md"), "# Inner\n").unwrap();
    stamp_note(&alpha.join("aaa-old.md"), "# Old\n", 1_000);
    stamp_note(&alpha.join("mmm-mid.md"), "# Mid\n", 2_000);
    stamp_note(&alpha.join("zzz-new.md"), "# New\n", 3_000);
    // a folder's own children follow the same key
    stamp_note(&alpha.join("aaa-folder/a-inner.md"), "# A\n", 1_000);
    stamp_note(&alpha.join("aaa-folder/z-inner.md"), "# Z\n", 3_000);

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    assert_eq!(
        page.read_with(cx, |page, _| page.note_sort_for_probe()),
        "name",
        "a fresh window draws the store's own order"
    );
    assert_eq!(
        drawn_row_names(cx, &page),
        vec![
            "aaa-folder/",
            "zzz-folder/",
            "aaa-old.md",
            "mmm-mid.md",
            "zzz-new.md"
        ],
        "folders lead by name, then the notes by name"
    );
    // the collapsed folders' children are still sorted: the drawn tree holds
    // them in the same order
    assert_eq!(
        page.read_with(cx, |page, _| {
            page.drawn_note_rows_for_probe()
                .into_iter()
                .map(|path| path.to_string_lossy().to_string())
                .filter(|path| path.contains("aaa-folder"))
                .collect::<Vec<_>>()
        }),
        vec![
            alpha
                .join("aaa-folder/a-inner.md")
                .to_string_lossy()
                .to_string(),
            alpha
                .join("aaa-folder/z-inner.md")
                .to_string_lossy()
                .to_string(),
        ],
        "a folder's children are sorted too"
    );

    // the control: newest first
    click(cx, "notes-list-sort-modified");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.note_sort_for_probe()),
        "modified"
    );
    assert_eq!(
        drawn_row_names(cx, &page),
        vec![
            "aaa-folder/",
            "zzz-folder/",
            "zzz-new.md",
            "mmm-mid.md",
            "aaa-old.md"
        ],
        "the notes flip to newest first and the folders stay above them"
    );
    assert_eq!(
        page.read_with(cx, |page, _| {
            page.drawn_note_rows_for_probe()
                .into_iter()
                .map(|path| path.to_string_lossy().to_string())
                .filter(|path| path.contains("aaa-folder"))
                .collect::<Vec<_>>()
        }),
        vec![
            alpha
                .join("aaa-folder/z-inner.md")
                .to_string_lossy()
                .to_string(),
            alpha
                .join("aaa-folder/a-inner.md")
                .to_string_lossy()
                .to_string(),
        ],
        "the children flipped with the rest"
    );

    // the choice is the prefs': the next launch draws the same order
    let saved = warp_notes::ui_prefs::UiPrefs::load();
    assert_eq!(saved.sort, "modified", "the choice wrote through");
    assert!(
        bounds(cx, "notes-list-sort").is_some(),
        "the sort control is in the list head"
    );
    assert!(
        bounds(cx, "notes-list-sort-name").is_some(),
        "and it offers the name order back"
    );

    // back to the name order
    click(cx, "notes-list-sort-name");
    draw(cx);
    assert_eq!(
        drawn_row_names(cx, &page),
        vec![
            "aaa-folder/",
            "zzz-folder/",
            "aaa-old.md",
            "mmm-mid.md",
            "zzz-new.md"
        ],
        "the control switches back"
    );
    assert_eq!(warp_notes::ui_prefs::UiPrefs::load().sort, "name");

    let _ = std::fs::remove_dir_all(&home);
}
/// Two folders whose notes declare tags in the two ways a note can: inline
/// `#tag` spans and a frontmatter `tags:` list. One folder ends up with no
/// tagged note at all, which the filter must not keep on screen.
#[gpui::test]
fn the_tag_chips_filter_the_tree_and_its_folders(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tag-chips");
    let alpha = home.join("notes/projects/alpha");
    std::fs::remove_dir_all(&alpha).unwrap();
    for folder in ["aaa-ideas", "mmm-plain", "zzz-mixed"] {
        std::fs::create_dir_all(alpha.join(folder)).unwrap();
    }
    // aaa-ideas: an inline tag only
    std::fs::write(
        alpha.join("aaa-ideas/one.md"),
        "# One\n\nsome thoughts #ideas #work\n",
    )
    .unwrap();
    // mmm-plain: nothing tagged, so its folder must vanish under a chip —
    // except for the one note that declares a tag of its own
    std::fs::write(alpha.join("mmm-plain/two.md"), "# Two\n\nplain note\n").unwrap();
    std::fs::write(alpha.join("mmm-plain/five.md"), "# Five\n\n#other\n").unwrap();
    // zzz-mixed: a frontmatter tag, and an untagged sibling
    std::fs::write(
        alpha.join("zzz-mixed/three.md"),
        "---\ntags: [ideas]\n---\n# Three\n",
    )
    .unwrap();
    std::fs::write(alpha.join("zzz-mixed/four.md"), "# Four\n\nno tags\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // the chip row is drawn from the background scan, with the counts
    assert!(
        bounds(cx, "notes-tag-chip-all").is_some(),
        "the chip row is under the scope row"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_counts_for_probe()),
        vec![
            ("ideas".to_string(), 2),
            ("other".to_string(), 1),
            ("work".to_string(), 1)
        ],
        "counts sort by count desc, then name"
    );
    assert!(
        bounds(cx, "notes-tag-chip-ideas").is_some(),
        "a chip per tag that exists"
    );
    assert!(
        bounds(cx, "notes-tag-chip-work").is_some(),
        "a chip per tag that exists"
    );
    assert!(
        bounds(cx, "notes-tag-chip-nothing").is_none(),
        "a tag nobody declares gets no chip"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "5 notes · 0 pinned",
        "an unfiltered head counts the store"
    );

    // pick #ideas: only the two notes that declare it survive, and only the
    // folders that hold one of them
    click(cx, "notes-tag-chip-ideas");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_filter_for_probe()),
        Some("ideas".to_string())
    );
    assert_eq!(
        drawn_row_names(cx, &page),
        vec!["aaa-ideas/", "zzz-mixed/"],
        "the plain folder and every untagged note are hidden"
    );
    assert!(
        bounds(cx, "note-item-one.md").is_none(),
        "a note inside a collapsed folder is not a row"
    );
    assert!(
        bounds(cx, "note-item-three.md").is_none(),
        "a note inside a collapsed folder is not a row, tag or not"
    );
    assert!(
        bounds(cx, "note-item-mmm-plain").is_none(),
        "a folder with no tagged descendant has no band"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "2 of 5 notes · #ideas",
        "the head counts the filter, not the store"
    );

    // opening the surviving folder shows only the surviving note
    click(cx, "note-item-aaa-ideas");
    draw(cx);
    assert_eq!(
        drawn_row_names(cx, &page),
        vec!["aaa-ideas/", "one.md", "zzz-mixed/"],
        "the expanded folder holds just its tagged note"
    );

    // a note that declares the tag only in its frontmatter still counts
    click(cx, "notes-tag-chip-work");
    draw(cx);
    assert_eq!(
        drawn_row_names(cx, &page),
        vec!["aaa-ideas/", "one.md"],
        "switching chips re-prunes the tree"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "1 of 5 notes · #work"
    );

    // All tags clears the filter and the whole store comes back
    click(cx, "notes-tag-chip-all");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_filter_for_probe()),
        None
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "5 notes · 0 pinned"
    );
    assert!(
        bounds(cx, "note-item-mmm-plain").is_some(),
        "the untagged folder is back"
    );

    // the pinned scope follows the filter too, and stays in pin order: a pin
    // is a deliberate choice, so "newest first" never reshuffles it
    page.update(cx, |page, cx| {
        page.set_tag_filter_for_probe(Some("ideas".into()), cx)
    });
    draw(cx);
    // aaa-ideas stayed expanded above, so its surviving note is a row
    assert!(
        bounds(cx, "note-item-one.md").is_some(),
        "the tagged note is a row again"
    );
    click_str(cx, "note-actions-one.md");
    click(cx, "notes-menu-pin");
    click(cx, "notes-list-scope-pinned");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.list_scope_for_probe()),
        "pinned"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "2 of 5 notes · #ideas",
        "the head counts the same view in both scopes"
    );
    assert!(
        bounds(cx, "notes-pinned-list").is_some(),
        "the pinned note draws while its tag is on"
    );
    page.update(cx, |page, cx| {
        page.set_tag_filter_for_probe(Some("other".into()), cx)
    });
    draw(cx);
    assert!(
        bounds(cx, "notes-pinned-empty").is_some(),
        "a pin whose tag the new chip does not want has no row"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "1 of 5 notes · #other",
        "the head follows the new chip"
    );
    page.update(cx, |page, cx| page.set_tag_filter_for_probe(None, cx));
    draw(cx);
    assert!(
        bounds(cx, "notes-pinned-empty").is_none(),
        "clearing the chip brings the pin back"
    );
    click(cx, "notes-list-scope-all");
    draw(cx);
    page.update(cx, |page, cx| page.set_tag_filter_for_probe(None, cx));
    draw(cx);

    // a filter that matches nothing says so instead of drawing a blank pane
    page.update(cx, |page, cx| {
        page.set_tag_filter_for_probe(Some("ghost".into()), cx)
    });
    draw(cx);
    assert!(
        bounds(cx, "notes-filter-empty-ghost").is_some(),
        "the empty state is a line, not a blank pane"
    );
    assert!(
        page.read_with(cx, |page, _| page.list_summary_for_probe())
            .starts_with("0 of 5 notes"),
        "the head says what the filter found"
    );
    page.update(cx, |page, cx| page.set_tag_filter_for_probe(None, cx));
    draw(cx);

    let _ = std::fs::remove_dir_all(&home);
}
/// A tag filter is a view of the list, not a gate on the app: quick open
/// still reads the whole store, and a note the chips hide opens like any
/// other — the editor never asked the row list for permission.
#[gpui::test]
fn a_tag_filtered_out_note_still_opens_from_quick_open(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tag-palette");
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("hidden.md"), "# Hidden\n\nno tags on this one\n").unwrap();
    std::fs::write(alpha.join("tagged.md"), "# Tagged\n\n#ideas\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    click(cx, "notes-tag-chip-ideas");
    draw(cx);
    assert_eq!(
        drawn_row_names(cx, &page),
        vec!["tagged.md"],
        "the untagged note is hidden by the chip"
    );
    assert!(
        bounds(cx, "note-item-hidden.md").is_none(),
        "its row is gone from the pane"
    );

    // Ctrl+P reads the store, not the drawn list
    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    assert!(
        bounds(cx, "palette-card").is_some(),
        "Ctrl+P opens quick open under a filter"
    );
    set_palette(cx, &page, "hidden");
    draw(cx);
    click(cx, "palette-row-0");
    draw(cx);
    page.read_with(cx, |page, _| {
        assert_eq!(
            page.open_note_path(),
            Some(alpha.join("hidden.md")),
            "the filtered-out note opens"
        );
    });
    // and the editor holds its text, not an empty pane
    cx.update(|_, cx| {
        let value = page.read(cx).editor_value(cx);
        assert!(
            value.contains("no tags on this one"),
            "the editor shows the note's text: {value:?}"
        );
    });
    // the list is still filtered: opening a note is not a chip press
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_filter_for_probe()),
        Some("ideas".to_string()),
        "the filter survives the open"
    );
    assert_eq!(drawn_row_names(cx, &page), vec!["tagged.md"]);

    let _ = std::fs::remove_dir_all(&home);
}
/// The chip row is its own line under the scope row, not a second control
/// crammed beside it: the head's three bands must not overlap, and the chips
/// must stay inside the list pane's width so a long tag cannot push the pane
/// wider than the shell's split.
#[gpui::test]
fn the_tag_chip_row_does_not_overlap_the_scope_row(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tag-geometry");
    let alpha = home.join("notes/projects/alpha");
    // a long tag: the chip row has to wrap inside the pane, never widen it
    std::fs::write(
        alpha.join("note.md"),
        "# Note\n\n#ideas #a-very-long-tag-name-for-the-row\n",
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    let sidebar = bounds(cx, "notes-sidebar").expect("the list pane");
    let scope = bounds(cx, "notes-list-scope-all").expect("the scope segmented control");
    let sort = bounds(cx, "notes-list-sort").expect("the sort control");
    let chips = bounds(cx, "notes-tag-chip-all").expect("the All tags chip");
    let rows = bounds(cx, "notes-tree-rows").expect("the tree list");
    draw(cx);

    // the head's rows stack: each one ends before the next begins. The sort
    // control lives in the tools row beside the collapse button, so it is
    // the scope row that follows it.
    let summary = bounds(cx, "notes-list-summary").expect("the summary line");
    assert!(
        summary.origin.y + summary.size.height <= scope.origin.y + px(1.),
        "the summary row sits above the scope row: {summary:?} vs {scope:?}"
    );
    assert!(
        sort.origin.y + sort.size.height <= scope.origin.y + px(1.),
        "the sort control shares the tools row: {sort:?} vs {scope:?}"
    );
    assert!(
        scope.origin.y + scope.size.height <= chips.origin.y + px(1.),
        "the chip row is below the scope row, not over it: {scope:?} vs {chips:?}"
    );
    assert!(
        chips.origin.y + chips.size.height <= rows.origin.y + px(1.),
        "the chip row stays above the tree: {chips:?} vs {rows:?}"
    );
    // the chips never spill out of the pane
    assert!(
        chips.origin.x >= sidebar.origin.x - px(1.)
            && chips.origin.x + chips.size.width <= sidebar.origin.x + sidebar.size.width + px(1.),
        "the chip row stays inside the list pane: {chips:?} in {sidebar:?}"
    );
    // and the long tag wrapped instead of widening the pane
    let long = bounds(cx, "notes-tag-chip-a-very-long-tag-name-for-the-row")
        .expect("the long tag has a chip");
    assert!(
        long.origin.x + long.size.width <= sidebar.origin.x + sidebar.size.width + px(1.),
        "a long tag chip is clipped to the pane's width: {long:?} in {sidebar:?}"
    );
    assert_eq!(
        sidebar.size.width,
        px(warpui_kit_core::shell::LIST_WIDTH),
        "the chip row did not stretch the pane"
    );
    // the editor's head is a different pane: the chips are under the list's
    // own scope row, never beside the note's title
    if let Some(editor_head) = bounds(cx, "notes-toolbar") {
        assert!(
            chips.origin.y + chips.size.height <= editor_head.origin.y + px(1.)
                || chips.origin.x + chips.size.width <= editor_head.origin.x,
            "the chip row never overlaps the editor's head: {chips:?} vs {editor_head:?}"
        );
    }
    let _ = page;

    let _ = std::fs::remove_dir_all(&home);
}
/// The tags come from the two places a note can declare them — inline `#tag`
/// spans and the frontmatter `tags:` list — and never from a fence. The probe
/// asserts the parser contract through the app's own function, and then the
/// scan's budget, so a chip row can never imply it read the whole store.
#[gpui::test]
fn tags_come_from_inline_hashtags_and_frontmatter_not_code_fences(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);

    // the pure half: a fence's body is a `CodeBlock` line, so the parser
    // never emits a Tag span inside one
    assert_eq!(
        warp_notes::tags::tags_in("```\n#fenced\n```\n\nsee #real and #Real\n"),
        vec!["real"],
        "a fenced tag is not a tag, and the duplicates fold"
    );
    assert_eq!(
        warp_notes::tags::tags_in("---\ntags: [alpha, beta]\n---\nbody #gamma\n"),
        vec!["gamma", "alpha", "beta"],
        "frontmatter values follow the inline spans"
    );
    assert!(
        warp_notes::tags::tags_in("plain prose without a tag").is_empty(),
        "a note can declare none"
    );

    // the scan half: the same caps as search, and the verdict is stated
    let home = temp_home("warpnotes-probe-tag-scan-cap");
    let alpha = home.join("notes/projects/alpha");
    let scope = home.join("notes");
    std::fs::write(alpha.join("tagged.md"), "# Tagged\n\n#ideas\n").unwrap();
    let clean = warp_notes::tags::scan_scope(&scope);
    assert!(
        !clean.capped,
        "three notes fit the 2000-note budget: {}",
        clean.counts.len()
    );
    // an oversized note is skipped and the cap is flagged rather than read
    let big = alpha.join("huge.md");
    std::fs::write(
        &big,
        format!(
            "#big\n{}",
            "x".repeat(warp_notes::notes_store::SEARCH_CONTENT_CAP_BYTES as usize)
        ),
    )
    .unwrap();
    let capped = warp_notes::tags::scan_scope(&scope);
    assert!(
        capped.capped,
        "a note over the content cap is not read silently"
    );
    assert!(
        !capped.by_path.contains_key(&big),
        "and it contributes no tags"
    );
    // the page installs the same verdict, so the chip row can say it
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(scope.clone()),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        page.read_with(cx, |page, _| page.tag_scan_capped_for_probe()),
        "the page's scan carries the cap"
    );
    assert!(
        bounds(cx, "notes-tag-chips-capped").is_some(),
        "the chip row says it stopped at the cap"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A drag: press on the source row, move past gpui's 2 px threshold so the
/// drag starts, move again onto the destination (the hovered hitbox is what
/// the drop reads), then release. This is the sequence gpui's own drag test
/// dispatches, so the probe exercises the real `on_drag`/`on_drop` path
/// rather than a helper the app added for tests.
fn drag_onto(cx: &mut VisualTestContext, from: &'static str, to: &'static str) {
    let start = bounds(cx, from).unwrap_or_else(|| panic!("{from} missing from the frame"));
    let end = bounds(cx, to).unwrap_or_else(|| panic!("{to} missing from the frame"));
    let origin = Point {
        x: start.origin.x + start.size.width / 2.,
        y: start.origin.y + start.size.height / 2.,
    };
    let target = Point {
        x: end.origin.x + end.size.width / 2.,
        y: end.origin.y + end.size.height / 2.,
    };
    cx.simulate_mouse_down(origin, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    // past the threshold: this is the frame that turns the press into a drag
    cx.simulate_mouse_move(
        Point {
            x: origin.x + px(8.),
            y: origin.y + px(8.),
        },
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn a_note_dragged_onto_a_folder_moves_there(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-drag");
    let alpha = home.join("notes/projects/alpha");
    std::fs::remove_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(alpha.join("archive")).unwrap();
    std::fs::write(alpha.join("archive/old.md"), "# Old\n").unwrap();
    std::fs::write(alpha.join("loose.md"), "# Loose\n\nbody\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    assert!(
        alpha.join("loose.md").is_file(),
        "the note starts at the scope root"
    );
    drag_onto(cx, "note-item-loose.md", "note-item-archive");
    draw(cx);

    assert!(
        alpha.join("archive/loose.md").is_file(),
        "the drop moved the note into the folder it landed on"
    );
    assert!(
        !alpha.join("loose.md").exists(),
        "and it is not in two places"
    );
    // the buffer followed the move, the way the row menu's Move does: a drag
    // that renamed the path out from under an open note would raise a conflict
    assert!(
        page.read_with(cx, |page, _| page
            .note_paths_for_probe()
            .iter()
            .any(|path| path.ends_with("archive/loose.md"))),
        "the tree shows the note in its new home"
    );
    // the destination is expanded: a row dropped into a collapsed band reads
    // as a delete
    assert!(
        bounds(cx, "note-item-loose.md").is_some(),
        "the moved note is visible, not hidden in a collapsed folder"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_drop_that_could_not_move_says_why(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-drag-into-self");
    let alpha = home.join("notes/projects/alpha");
    std::fs::remove_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(alpha.join("outer/inner")).unwrap();
    std::fs::write(alpha.join("outer/inner/deep.md"), "# Deep\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // the inner folder only draws once its parent is open, and a drag needs
    // both rows on screen
    click(cx, "note-item-outer");
    draw(cx);

    // a folder dragged into its own descendant: `accepts_drop` refuses it, so
    // the row never lights up and the drop is refused with the same voice the
    // Move card uses
    drag_onto(cx, "note-item-outer", "note-item-inner");
    draw(cx);

    assert!(
        alpha.join("outer/inner").is_dir(),
        "a folder cannot be moved into itself, so nothing moved"
    );
    assert!(
        alpha.join("outer/inner/deep.md").is_file(),
        "the descendant is still where it was"
    );
    let notice = page
        .read_with(cx, |page, _| page.notice_text_for_probe())
        .unwrap_or_default();
    assert!(
        notice.contains("cannot be moved into itself"),
        "a refused drop names why: {notice:?}"
    );

    // A drop onto the folder the entry already lives in is the other refusal,
    // and the one only `accepts_drop` makes: `move_entry` answers Ok with the
    // same path for it, so a drop that got that far would fire a "note moved"
    // toast over a note that did not move.
    std::fs::write(alpha.join("outer/here.md"), "# Here\n").unwrap();
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.refresh_from_disk_for_probe(window, cx);
        });
    });
    draw(cx);
    drag_onto(cx, "note-item-here.md", "note-item-outer");
    draw(cx);
    assert!(
        alpha.join("outer/here.md").is_file(),
        "the note stayed where it was"
    );
    let notice = page
        .read_with(cx, |page, _| page.notice_text_for_probe())
        .unwrap_or_default();
    assert!(
        !notice.contains("note moved"),
        "a no-op drop claims nothing: {notice:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn alt_t_arms_the_tag_chips_and_the_arrows_walk_them(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tag-keys");
    let alpha = home.join("notes/projects/alpha");
    // the seeded fixture is replaced wholesale, so the folder has to come back
    std::fs::remove_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::write(alpha.join("one.md"), "# One\n\n#ideas #work\n").unwrap();
    std::fs::write(alpha.join("two.md"), "# Two\n\n#ideas\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);
    assert!(
        !page
            .read_with(cx, |page, _| page.tag_counts_for_probe())
            .is_empty(),
        "the scan landed before the keys are asked for"
    );

    // Alt+T is the way in: the chords live in the page root, so the tree's
    // focus does not have to be given up by hand first
    cx.simulate_keystrokes("alt-t");
    // the focus callbacks land on a deferred task, so the frame is drawn after
    // the queue drains — the same order every focus probe here uses
    cx.run_until_parked();
    draw(cx);
    let handle = page.read_with(cx, |page, _| page.tag_focus_handle());
    assert!(
        cx.update(|window, _| handle.is_focused(window)),
        "Alt+T lands on the chip row"
    );

    // the chips draw in scan order (count desc, then name): #ideas 2, #work 1
    // — plus the "All tags" chip in front of them
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_cursor_for_probe()),
        Some("ideas".to_string()),
        "one step down lands on the first tag chip"
    );

    // Enter picks the armed chip, and the list narrows around it
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_filter_for_probe()),
        Some("ideas".to_string()),
        "Enter applies the chip the cursor is on"
    );
    assert!(
        page.read_with(cx, |page, _| page.list_summary_for_probe())
            .contains("#ideas"),
        "the head follows the filter the keyboard set"
    );

    // Escape hands the keys back to the list it heads
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        !cx.update(|window, _| handle.is_focused(window)),
        "Escape leaves the chip row"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn a_store_with_no_tags_has_no_chip_row_to_focus(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-no-tags");
    let alpha = home.join("notes/projects/alpha");
    // the seeded fixture is replaced wholesale, so the folder has to come back
    std::fs::remove_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::write(alpha.join("plain.md"), "# Plain\n\nno tags here\n").unwrap();

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    assert!(
        page.read_with(cx, |page, _| page.tag_counts_for_probe())
            .is_empty(),
        "a note with no tag declares none"
    );

    // the chord is a no-op rather than a focus move onto a row that is not
    // drawn: a keyboard user must not land in an invisible surface
    let handle = page.read_with(cx, |page, _| page.tag_focus_handle());
    cx.simulate_keystrokes("alt-t");
    cx.run_until_parked();
    assert!(
        !cx.update(|window, _| handle.is_focused(window)),
        "Alt+T does nothing while the chip row is not drawn"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn alt_s_switches_the_trees_order(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-alt-s");
    let alpha = home.join("notes/projects/alpha");
    // the seeded fixture is replaced wholesale, so the folder has to come back
    std::fs::remove_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&alpha).unwrap();
    stamp_note(&alpha.join("aaa-old.md"), "# Old\n", 1_000);
    stamp_note(&alpha.join("zzz-new.md"), "# New\n", 9_000);

    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    assert_eq!(
        page.read_with(cx, |page, _| page.note_sort_for_probe()),
        "name",
        "a launch opens in name order"
    );

    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, _| page.note_sort_for_probe()),
        "modified",
        "Alt+S toggles to newest-first"
    );
    // and it lands in the prefs, because the order is a remembered choice
    assert!(
        std::fs::read_to_string(home.join("settings.json"))
            .unwrap_or_default()
            .contains("\"modified\""),
        "the chord writes through like the control does"
    );

    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, _| page.note_sort_for_probe()),
        "name",
        "the chord is a toggle, not a one-way move"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A buffer the Trash would take must have its recovery copy *before* the
/// note moves. If that copy cannot be written, the Trash is cancelled and the
/// buffer stays parked in memory; the note is still in the store.
#[gpui::test]
fn trashing_aborts_when_the_recovery_copy_cannot_be_written(cx: &mut TestAppContext) {
    let _guard = hold_home();
    let home = temp_home("warpnotes-probe-trash-park-fail");
    let _home = HomeSwap::set(&home);
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    // the recovery folder cannot be created or written: a file sits at its
    // place, the deterministic version of a full or read-only settings dir
    let recovery = recovery_dir(&home);
    std::fs::create_dir_all(recovery.parent().unwrap()).unwrap();
    std::fs::write(&recovery, "not a directory").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // edit, then let an outside writer claim the note: the buffer is parked as
    // a conflict and is the only copy of the typed text once the note moves
    let live = bounds(cx, "notes-live").expect("the live editor renders");
    cx.simulate_click(
        Point::new(
            live.origin.x + live.size.width / 2.,
            live.origin.y + live.size.height / 2.,
        ),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_input("only copy of this text");
    cx.run_until_parked();
    std::fs::write(&note, "# Note\n\nan outside edit\n").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "note-conflict").is_some(),
        "the buffer conflicted with the outside edit"
    );

    trash_open_note(cx);
    assert!(
        note.is_file(),
        "the note must not move when its buffer cannot be parked first"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(note.clone()));
        assert!(
            page.parked_buffers_for_probe().contains(&note),
            "the buffer stays parked in memory"
        );
        assert!(
            page.notice_text_for_probe()
                .is_some_and(|text| text.contains("Trash cancelled")),
            "the refusal explains itself: {:?}",
            page.notice_text_for_probe()
        );
    });
    assert!(
        warp_notes::trash::list_trash(&home.join("notes")).is_empty(),
        "nothing reached the Trash"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Undo opens what restore actually produced. A live note recreated at the
/// old path is not the restored copy; opening it would show the wrong text.
#[gpui::test]
fn trash_undo_opens_the_restored_copy_when_the_old_name_is_taken(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-undo-collision");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    trash_open_note(cx);
    // someone creates a new note at the old name while the Trash entry waits
    std::fs::write(&note, "new live body").unwrap();
    click(cx, "notes-toast-action");

    let restored = alpha.join("note (restored).md");
    assert_eq!(
        std::fs::read_to_string(&restored).unwrap(),
        "# Note\n\nHello **world**.\n"
    );
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "new live body",
        "the live note at the old name is untouched"
    );
    page.read_with(cx, |page, cx| {
        assert_eq!(page.open_note_path(), Some(restored.clone()));
        assert!(
            page.editor_value(cx).contains("Hello **world**"),
            "the editor shows the restored text, not the live note"
        );
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// The folder case of the same collision: the open child is reopened under
/// the ` (restored)` folder, never under the live folder that took its name.
#[gpui::test]
fn trash_undo_reopens_a_folder_child_under_the_restored_folder(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-trash-undo-folder-collision");
    let alpha = home.join("notes/projects/alpha");
    let folder = alpha.join("archive");
    let inside = folder.join("inside.md");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&inside, "inside").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(inside.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click_str(cx, "note-actions-archive");
    click(cx, "notes-menu-trash");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&inside, "live inside").unwrap();
    click(cx, "notes-toast-action");

    let restored = alpha.join("archive (restored)/inside.md");
    assert_eq!(std::fs::read_to_string(&restored).unwrap(), "inside");
    assert_eq!(
        std::fs::read_to_string(&inside).unwrap(),
        "live inside",
        "the live folder is untouched"
    );
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(restored.clone()));
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// A mistyped `--store` is created for this window to use, but never written
/// to the prefs: the next bare launch keeps the store that existed before.
#[gpui::test]
fn a_missing_launch_store_is_not_remembered(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-store-missing");
    let _home = HomeSwap::set(&home);
    let keep = home.join("notes");
    let settings = home.join("settings.json");
    std::fs::write(
        &settings,
        serde_json::json!({
            "schema_version": 1,
            "store_path": keep.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    let missing = home.join("notse");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(missing.clone()),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let prefs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(
        prefs["store_path"],
        keep.to_string_lossy().as_ref(),
        "a typo must not repoint every later launch"
    );
    assert!(
        missing.is_dir(),
        "the current window still has the store it was launched with"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// Editing with the find bar open recomputes the count and ranges, but must
/// not move the editor selection back onto the first match while the user is
/// typing at another caret.
#[gpui::test]
fn a_document_edit_does_not_steal_the_caret_from_the_find_bar(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    cx.update(|cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "ctrl-f",
            warp_notes::ui::notes::OpenFind,
            None,
        )]);
    });
    let home = temp_home("warpnotes-probe-find-caret");
    let note = home.join("notes/projects/alpha/note.md");
    std::fs::write(&note, "# Note\n\nneedle one\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: None,
            open_note: Some(note.clone()),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_input("needle");
    cx.run_until_parked();
    let first = page.read_with(cx, |page, cx| page.editor_selected_range(cx));
    let text = page.read_with(cx, |page, cx| page.editor_value(cx));
    assert_eq!(&text[first], "needle");

    // move to the document start and focus the editor while the find bar is
    // still open, then type
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.focus(window, cx);
            state.set_selected_range(0..0, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_input("X");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let selected = page.read_with(cx, |page, cx| page.editor_selected_range(cx));
    assert_eq!(
        selected,
        1..1,
        "the caret stays after the typed character; the recompute must not select a match"
    );
    assert!(
        page.read_with(cx, |page, cx| page.editor_value(cx))
            .starts_with("X# Note"),
        "the typed character landed at the caret"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// The chip row is its own pane: Delete there must not reach the tree's
/// cursor verb and trash the note behind the dimmed row.
#[gpui::test]
fn tree_verbs_do_not_fire_from_the_tag_chip_row(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-tag-keys");
    let alpha = home.join("notes/projects/alpha");
    let tagged = alpha.join("tagged.md");
    std::fs::write(&tagged, "# Tagged\n\n#ideas\n").unwrap();
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    assert!(
        bounds(cx, "notes-tag-chip-ideas").is_some(),
        "the chip row is drawn"
    );

    click(cx, "note-item-tagged.md");
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("alt-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        tagged.is_file(),
        "Delete on a chip must not trash the tree cursor's note"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Opening a note that the tag chip hides must not arm the tree cursor on it:
/// a following tree verb would otherwise act on an invisible row.
#[gpui::test]
fn a_filtered_out_note_does_not_arm_the_tree_cursor(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-hidden-cursor");
    let alpha = home.join("notes/projects/alpha");
    let tagged = alpha.join("tagged.md");
    let hidden = alpha.join("hidden.md");
    std::fs::write(&tagged, "# Tagged\n\n#ideas\n").unwrap();
    std::fs::write(&hidden, "# Hidden\n\nno tags\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    click(cx, "notes-tag-chip-ideas");
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    assert!(
        bounds(cx, "note-item-hidden.md").is_none(),
        "the chip hides the note"
    );

    // open the hidden note through quick open, which reads the whole store
    cx.simulate_keystrokes("ctrl-p");
    cx.update(|window, cx| drop(window.draw(cx)));
    set_palette(cx, &page, "hidden");
    click(cx, "palette-row-0");
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(hidden.clone()),
        "the hidden note opened"
    );
    assert_ne!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(hidden.clone()),
        "the cursor must not point at a row the filter hides"
    );

    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert!(hidden.is_file(), "a tree verb must not trash a hidden note");
    assert!(tagged.is_file(), "nor the visible one by accident");

    let _ = std::fs::remove_dir_all(&home);
}

/// A fresh whole-store window (no repo pin, empty store) still offers the
/// first note: both the list head's plus and the empty-state button draw.
#[gpui::test]
fn an_empty_whole_store_offers_the_create_controls(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-empty-root");
    let empty = home.join("empty-store");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(empty.clone()),
            repo_scope: None,
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert!(
        bounds(cx, "note-new").is_some(),
        "the list head offers New note"
    );
    assert!(
        bounds(cx, "notes-empty-new").is_some(),
        "the empty state offers New note"
    );
    click(cx, "notes-empty-new");
    assert!(
        bounds(cx, "note-create-form").is_some(),
        "the empty state starts the new-note form"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Closing the last tab removes the editor from the frame; the window chords
/// must still reach the page root instead of dying on the removed handle.
#[gpui::test]
fn closing_the_last_tab_keeps_the_window_chords_alive(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-last-tab-focus");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    assert!(
        bounds(cx, "notes-empty").is_some(),
        "the empty state is drawn"
    );

    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "palette-card").is_some(),
        "Ctrl+P still answers after the last tab closed"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Switching section removes the old controls from the frame; the section
/// chord must still answer, and the hidden list must not hold or receive the
/// keys.
#[gpui::test]
fn sections_and_the_list_keep_a_live_keyboard_focus_target(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-section-focus");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // from the list, Ctrl+, goes to Settings and Ctrl+, comes back
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-,");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_none(),
        "Settings replaced Notes"
    );
    cx.simulate_keystrokes("ctrl-,");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "Ctrl+, still returns to Notes after the section switch"
    );

    // hide the list while the tree owns the keys: Ctrl+\ must still answer
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-\\");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(bounds(cx, "notes-sidebar").is_none(), "the list is hidden");
    cx.simulate_keystrokes("ctrl-\\");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "the hide chord still answers from the editor"
    );

    // hide it again and ask for the tree: the chord reveals it rather than
    // focusing a hidden pane
    cx.simulate_keystrokes("ctrl-\\");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-sidebar").is_some(),
        "Ctrl+Shift+E reveals a hidden list before focusing it"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// A modal owns the keyboard: no page chord runs behind it, and Escape still
/// closes it because its own field kept the focus.
#[gpui::test]
fn a_modal_gates_the_page_chords_while_it_is_open(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-modal-keys");
    let (handle, _page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-note.md");
    cx.update(|window, cx| drop(window.draw(cx)));

    // quick open: Ctrl+N must not open the create form behind the card
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(bounds(cx, "palette-card").is_some(), "quick open is up");
    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "palette-card").is_some(),
        "the palette is still up"
    );
    assert!(
        bounds(cx, "note-create-form").is_none(),
        "Ctrl+N did not open the create form behind the palette"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "palette-card").is_none(),
        "Escape still closes the card whose field kept the focus"
    );

    // rename prompt: Ctrl+K must not move the focus to the search field
    cx.simulate_keystrokes("ctrl-shift-e f2");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-prompt-card").is_some(),
        "the rename prompt is up"
    );
    cx.simulate_keystrokes("ctrl-k");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-prompt-card").is_none(),
        "Escape still closes the prompt after Ctrl+K"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// An error raised while a modal card stays open must be above its scrim,
/// not dimmed and unclickable underneath it.
#[gpui::test]
fn a_toast_from_a_modal_is_above_its_scrim(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-modal-toast");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-note.md");
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.simulate_keystrokes("ctrl-shift-e f2");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    set_prompt(cx, &page, "task");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-prompt-card").is_some(),
        "the prompt stays open on error"
    );
    assert!(
        bounds(cx, "notes-toast").is_some(),
        "the error toast is raised"
    );

    click(cx, "notes-toast-close");
    assert!(
        bounds(cx, "notes-toast").is_none(),
        "the click reached the toast above the prompt's scrim"
    );
    assert!(
        bounds(cx, "notes-prompt-card").is_some(),
        "the prompt is still open; the click did not hit its scrim"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// A new term's rows are not the old term's rows: the previous hits are gone
/// while the debounce and walk run, so Enter cannot open a stale result.
#[gpui::test]
fn a_new_search_term_drops_the_previous_hits_until_the_walk_lands(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-stale");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("alpha", window, cx));
        page.update(cx, |page, cx| page.run_search_for_probe("alpha".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)) > 0,
        "the first query found notes"
    );

    // a new term starts a new debounce: the old hits must not remain clickable
    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| {
            field.set_value("beta", window, cx);
        });
    });
    cx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.run_debounced_search_for_probe("beta".into(), cx)
        })
    });
    cx.run_until_parked();
    assert_eq!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)),
        0,
        "the old term's hits are gone before the new walk lands"
    );
    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.focus(window, cx));
    });
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        None,
        "Enter cannot open a hit from the superseded query"
    );

    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)) > 0,
        "the new term's hits land once its walk completes"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Clearing the field cancels the pending walk: the old answer cannot land
/// after the clear and repopulate the hits.
#[gpui::test]
fn clearing_a_search_during_the_debounce_stays_cleared(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-clear");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|_, cx| {
        page.update(cx, |page, cx| {
            page.run_debounced_search_for_probe("alpha".into(), cx)
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(50));
    cx.run_until_parked();
    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.focus(window, cx));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    assert_eq!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)),
        0,
        "the cancelled walk did not repopulate the cleared field"
    );
    assert_eq!(
        cx.read_entity(&page, |page, _| page.search_walks_for_probe()),
        0,
        "the walk never started"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Ctrl+Enter on a search hit is still a new tab and still drops an outside
/// repo pin, so the tree and the open note agree.
#[gpui::test]
fn new_tab_open_from_search_drops_the_pin_and_reveals_the_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-new-tab");
    let beta = home.join("notes/projects/beta/beta.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let sync_loads = page.read_with(cx, |page, _| page.sync_tree_loads_for_probe());

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| {
            field.set_value("beta", window, cx);
            field.focus(window, cx);
        });
        page.update(cx, |page, cx| page.run_search_for_probe("beta".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)) > 0,
        "the search found the other repo's note"
    );
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    page.read_with(cx, |page, _| {
        assert_eq!(page.open_note_path(), Some(beta.clone()));
        assert_eq!(
            page.notes_scope_for_probe(),
            None,
            "the outside-pin drop reaches the new-tab path too"
        );
        assert!(
            page.tab_paths_for_probe().contains(&beta),
            "the note opened in a tab"
        );
        assert_eq!(
            page.sync_tree_loads_for_probe(),
            sync_loads,
            "dropping the pin for an out-of-scope hit walked in the background"
        );
    });
    let _ = std::fs::remove_dir_all(&home);
}

/// Dropping the repo pin resets the search scope and reruns an active query:
/// the chip cannot keep claiming a narrowed scope while the pin is gone.
#[gpui::test]
fn dropping_the_pin_resets_the_search_scope_and_reruns(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-unpin");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("beta", window, cx));
        page.update(cx, |page, cx| page.run_search_for_probe("beta".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    // narrow the popup to the pinned repo: alpha has no "beta"
    click(cx, "search-scope-chip");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)),
        0,
        "the narrowed search finds nothing in the pinned repo"
    );

    click(cx, "notes-up-dir");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    page.read_with(cx, |page, _| {
        assert_eq!(page.notes_scope_for_probe(), None, "the pin is gone");
    });
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)) > 0,
        "the active search reran for the whole store"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Switching stores leaves every path-keyed list behind: a closed tab from
/// the old store must not be re-openable in the new one.
#[gpui::test]
fn changing_the_store_clears_the_closed_tab_stack(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-store-closed-tabs");
    let _home = HomeSwap::set(&home);
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: None,
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    open_three_tabs(cx);
    click(cx, "note-tab-close-1");
    assert!(
        !page
            .read_with(cx, |page, _| page.closed_tabs_for_probe())
            .is_empty(),
        "the closed tab is on the reopen stack"
    );

    click(cx, "rail-settings");
    let vault = home.join("vault");
    set_store_path(cx, &page, vault.to_string_lossy().as_ref());
    page.read_with(cx, |page, _| {
        assert_eq!(page.store_root_for_probe(), vault);
        assert!(
            page.closed_tabs_for_probe().is_empty(),
            "the old store's closed tab did not follow the switch"
        );
        assert!(page.tab_paths_for_probe().is_empty());
    });

    let _ = std::fs::remove_dir_all(&home);
}

/// A rename rewrites every path-keyed stack: history still walks to the
/// renamed note, and Ctrl+Shift+T restores the renamed closed tab instead of
/// pointing at a path that no longer exists.
#[gpui::test]
fn a_rename_rewrites_history_and_the_closed_tab_stack(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-rename-history");
    let alpha = home.join("notes/projects/alpha");
    let note = alpha.join("note.md");
    let task = alpha.join("task.md");
    let renamed = alpha.join("renamed.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    click(cx, "note-item-note.md");
    click(cx, "note-item-task.md");
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe()),
        vec![task.clone()],
        "closing the only tab put task.md on the reopen stack"
    );

    // rename the closed note from its row
    click_str(cx, "note-actions-task.md");
    click(cx, "notes-menu-rename");
    set_prompt(cx, &page, "renamed");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(renamed.is_file());
    assert!(!task.exists());
    assert_eq!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe()),
        vec![renamed.clone()],
        "the closed tab followed the rename"
    );

    // history: back to note.md, forward to the renamed note
    cx.simulate_keystrokes("alt-left");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(note),
        "Alt+Left still reaches the note before the renamed one"
    );
    cx.simulate_keystrokes("alt-right");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(renamed.clone()),
        "Alt+Right reaches the renamed note, not the old path"
    );

    // and the closed-tab stack opens the renamed note
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(renamed),
        "Ctrl+Shift+T restored the renamed note"
    );
    assert!(
        page.read_with(cx, |page, _| page.closed_tabs_for_probe())
            .is_empty()
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// The full results list keeps the arrow-key selection in view instead of
/// moving it below the viewport.
#[gpui::test]
fn search_results_arrows_scroll_the_selected_row_into_view(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-scroll");
    let alpha = home.join("notes/projects/alpha");
    for index in 0..24 {
        std::fs::write(
            alpha.join(format!("bulk-{index:02}.md")),
            format!("# Bulk {index}\n\ncommon body\n"),
        )
        .unwrap();
    }
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("common", window, cx));
        page.update(cx, |page, cx| {
            page.run_search_for_probe("common".into(), cx)
        });
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        cx.read_entity(&page, |page, app| page.search_hit_count(app)) >= 20,
        "the fixture fills the results list past its height"
    );

    click(cx, "notes-search-all");
    assert!(bounds(cx, "search-results-card").is_some());
    for _ in 0..20 {
        cx.simulate_keystrokes("down");
    }
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
    assert_eq!(
        page.read_with(cx, |page, _| page.search_selected_for_probe()),
        20
    );
    assert!(
        page.read_with(cx, |page, _| page.search_scroll_offset_for_probe())
            .y
            < px(0.),
        "the list scrolled to keep the selected row in view"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// The popup hangs under the search field but stays up when the caret moves
/// to the editor; Escape from the editor clears it too.
#[gpui::test]
fn escape_from_the_editor_clears_the_search_popup(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-search-escape");
    let note = home.join("notes/projects/alpha/note.md");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.update(|window, cx| {
        let field = page.read(cx).search_handle().clone();
        field.update(cx, |field, cx| field.set_value("note", window, cx));
        page.update(cx, |page, cx| page.run_search_for_probe("note".into(), cx));
        drop(window.draw(cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-search-popup").is_some(),
        "the popup is up"
    );

    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        bounds(cx, "notes-search-popup").is_none(),
        "Escape in the editor clears the popup"
    );
    page.read_with(cx, |page, cx| {
        assert_eq!(page.search_handle().read(cx).value().as_ref(), "");
    });
    let _ = std::fs::remove_dir_all(&home);
}

/// Leaving a repo pin is a store walk, but not on the click's frame: the
/// opening frame reads synchronously once, and every later scope move uses the
/// background executor.
#[gpui::test]
fn a_scope_change_walks_the_tree_off_the_frame(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-scope-walk");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let opening_loads = page.read_with(cx, |page, _| page.sync_tree_loads_for_probe());
    assert!(
        opening_loads >= 1,
        "the opening frame read the tree once synchronously"
    );

    click(cx, "notes-up-dir");
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, _| page.sync_tree_loads_for_probe()),
        opening_loads,
        "the scope change walked in the background, not on the frame's thread"
    );
    assert!(
        bounds(cx, "note-item-projects").is_some(),
        "the background walk still landed the store root"
    );
    let _ = std::fs::remove_dir_all(&home);
}

fn link_probe_home(prefix: &str) -> PathBuf {
    let home = temp_home(prefix);
    let alpha = home.join("notes/projects/alpha");
    std::fs::write(alpha.join("link.md"), "Before ").unwrap();
    std::fs::write(alpha.join("pineapple.md"), "Pineapple\n").unwrap();
    std::fs::write(alpha.join("mango.md"), "Mango\n").unwrap();
    home
}

fn open_link_probe(
    cx: &mut TestAppContext,
    home: &std::path::Path,
) -> (gpui::WindowHandle<NotesPage>, gpui::Entity<NotesPage>) {
    open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(home.join("notes/projects/alpha/link.md")),
            whole_store: false,
        },
    )
}

fn set_editor_caret(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>, byte: usize) {
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    cx.update(|_, cx| {
        editor.update(cx, |editor, cx| editor.set_selected_range(byte..byte, cx));
    });
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    cx.run_until_parked();
}

fn set_editor_caret_at_end(cx: &mut VisualTestContext, page: &gpui::Entity<NotesPage>) {
    let end = page.read_with(cx, |page, cx| page.editor_value(cx).len());
    set_editor_caret(cx, page, end);
}

fn draw_twice(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| drop(window.draw(cx)));
        cx.run_until_parked();
    }
}

/// `[[` opens the link picker at the caret, the typed target narrows it, and
/// Enter replaces the whole auto-paired link with one undoable edit. The card
/// is anchored below the caret rather than parked at the window corner.
#[gpui::test]
fn bracket_suggestions_filter_and_insert_a_note_link(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-insert");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-card").is_some(),
        "typing [[ opens note suggestions at the caret"
    );
    assert!(
        bounds(cx, "link-completion-create").is_none(),
        "an empty target offers no Create row"
    );

    cx.simulate_input("pin");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-card").is_some(),
        "typing the target keeps the picker up"
    );
    assert!(
        bounds(cx, "link-completion-create").is_some(),
        "a partial unmatched target also offers Create"
    );
    let card = bounds(cx, "link-completion-card").expect("the picker card");
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    let caret = page.read_with(cx, |page, cx| page.editor_selected_range(cx).end);
    let caret_bounds = cx
        .update(|_, cx| editor.read(cx).range_to_bounds(&(caret..caret)))
        .expect("the caret has layout bounds");
    assert!(
        card.origin.y > caret_bounds.origin.y,
        "the picker hangs below the caret, not at the window origin: \
         card {card:?}, caret {caret_bounds:?}"
    );

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "accepting the suggestion closes the picker"
    );
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[pineapple]]",
        "Enter replaces the whole auto-paired link, not just the typed prefix"
    );

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[pin]]",
        "the completed link is one undoable editor edit"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn exact_link_target_does_not_offer_create(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-exact");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[pineapple");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-note-0").is_some(),
        "the existing note is offered"
    );
    assert!(
        bounds(cx, "link-completion-create").is_none()
            && bounds(cx, "link-completion-create-open").is_none(),
        "an exact file name is not offered as a second copy"
    );
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[pineapple]]",
        "Tab accepts the selected suggestion and consumes the indent"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// The picker is keyboard-first, but its rows are ordinary click targets: a
/// pointer pick inserts the same link and hands the caret back to the editor.
#[gpui::test]
fn clicking_a_link_suggestion_accepts_it(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-click");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[man");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(bounds(cx, "link-completion-card").is_some());
    click_str(cx, "link-completion-note-0");
    draw_twice(cx);
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[mango]]",
        "clicking the picker's row inserts that note"
    );
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "the picker closes after a pointer pick"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn creating_from_a_link_keeps_the_current_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-create");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[fresh idea");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-create").is_some()
            && bounds(cx, "link-completion-create-open").is_some(),
        "a new target offers both explicit create actions"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw_twice(cx);

    let created = home.join("notes/projects/alpha").join("fresh idea.md");
    assert!(
        created.is_file(),
        "Enter on Create writes the note beside the current one"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(home.join("notes/projects/alpha/link.md")),
        "Create leaves the current note open"
    );
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[fresh idea]]",
        "the accepted link is in the current buffer"
    );
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "the picker closes after creating a note"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn creating_and_opening_from_a_link_opens_the_new_note(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-create-open");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[fresh open");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-create-open").is_some(),
        "the second create row is on screen"
    );
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    draw_twice(cx);

    let created = home.join("notes/projects/alpha").join("fresh open.md");
    assert!(created.is_file(), "Create and open wrote the note");
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        Some(created),
        "Create and open switches to the new note"
    );
    let source = std::fs::read_to_string(home.join("notes/projects/alpha/link.md")).unwrap();
    assert!(
        source.contains("Before [[fresh open]]"),
        "the source note saved the link before switching: {source:?}"
    );
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "the picker is gone after the switch"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// A collision that appeared after the row was built must not overwrite the
/// file or drop the picker: the same explicit-create contract quick open has.
#[gpui::test]
fn a_failed_link_create_keeps_the_picker_and_the_existing_file(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-create-failure");
    let alpha = home.join("notes/projects/alpha");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[fresh idea");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-create").is_some(),
        "the row was offered before the file existed"
    );
    let raced = alpha.join("fresh idea.md");
    std::fs::write(&raced, "existing\n").unwrap();

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw_twice(cx);
    assert_eq!(
        std::fs::read_to_string(&raced).unwrap(),
        "existing\n",
        "the failed create left the file that won the race alone"
    );
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[fresh idea]]",
        "the rejected link was not accepted into the note"
    );
    assert!(
        bounds(cx, "link-completion-card").is_some(),
        "a failed create leaves the picker up to try another row"
    );
    let notice = page.read_with(cx, |page, _| page.notice_text_for_probe());
    assert!(
        notice
            .as_deref()
            .is_some_and(|text| text.contains("note create failed")),
        "the failure is visible: {notice:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Escape closes the picker without touching the text; the same link does not
/// pop back open on the next character. Leaving it and typing a new `[[`
/// still works because the suppressed start was cleared with the old link.
#[gpui::test]
fn escape_dismisses_link_suggestions_without_reopening(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = link_probe_home("warpnotes-probe-link-escape");
    let (handle, page) = open_link_probe(cx, &home);
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret_at_end(cx, &page);
    draw_twice(cx);

    cx.simulate_input("[[pin");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(bounds(cx, "link-completion-card").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "Escape closes the picker"
    );
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[pin]]",
        "Escape leaves the typed brackets alone"
    );

    cx.simulate_input("e");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "the dismissed link does not reopen on its next character"
    );
    assert_eq!(
        page.read_with(cx, |page, cx| page.editor_value(cx)),
        "Before [[pine]]"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn link_suggestions_stay_out_of_code_blocks(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-link-code");
    let code = home.join("notes/projects/alpha/code.md");
    std::fs::write(&code, "```\n\n```\n").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(code),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    draw_twice(cx);
    set_editor_caret(cx, &page, 4);
    draw_twice(cx);

    cx.simulate_input("[[");
    cx.run_until_parked();
    draw_twice(cx);
    assert!(
        bounds(cx, "link-completion-card").is_none(),
        "the live editor does not offer notes while the caret is in a code block"
    );
    assert!(
        page.read_with(cx, |page, cx| page.editor_value(cx))
            .contains("[["),
        "the brackets were still typed into the code"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// A window with one note open in the live editor, the toolbar drawn, and the
/// scenario lock held. Each toolbar probe passes its own temp-dir prefix.
struct ToolbarProbe {
    cx: &'static mut VisualTestContext,
    page: gpui::Entity<NotesPage>,
    home: PathBuf,
    _guard: std::sync::MutexGuard<'static, ()>,
}

fn toolbar_probe(tcx: &mut TestAppContext, prefix: &str, body: &str) -> ToolbarProbe {
    let guard = hold_home();
    tcx.update(gpui_kit::init);
    tcx.update(theme::apply_kit_theme);
    let home = temp_home(prefix);
    let note = home.join("notes/projects/alpha/note.md");
    std::fs::write(&note, body).unwrap();
    let (handle, page) = open_page(
        tcx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(note),
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), tcx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    draw_twice(cx);
    ToolbarProbe {
        cx,
        page,
        home,
        _guard: guard,
    }
}

impl ToolbarProbe {
    /// Parks the caret at `byte` and gives the editor the keyboard, the way a
    /// reader leaves it before reaching for the toolbar.
    fn caret(&mut self, byte: usize) {
        set_editor_caret(self.cx, &self.page, byte);
        draw_twice(self.cx);
    }

    fn click(&mut self, selector: &'static str) {
        click(self.cx, selector);
        draw_twice(self.cx);
    }

    fn value(&mut self) -> String {
        self.page
            .read_with(self.cx, |page, cx| page.editor_value(cx))
    }

    fn selection(&mut self) -> std::ops::Range<usize> {
        self.page
            .read_with(self.cx, |page, cx| page.editor_selected_range(cx))
    }

    fn has(&mut self, selector: &'static str) -> bool {
        bounds(self.cx, selector).is_some()
    }

    fn format_state(&mut self) -> warpui_kit_markdown::FormatState {
        self.page.read_with(self.cx, |page, cx| {
            page.editor_handle().read(cx).format_state()
        })
    }

    fn editor_focused(&mut self) -> bool {
        let focus = self.page.read_with(self.cx, |page, cx| {
            page.editor_handle().read(cx).focus_handle().clone()
        });
        self.cx.update(|window, _| focus.is_focused(window))
    }

    fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
        draw_twice(self.cx);
    }

    /// Puts `body` back in the editor (and the caret at `byte`), so a probe
    /// can drive the same text through the keyboard after the toolbar did.
    fn reset_to(&mut self, body: &str, byte: usize) {
        let editor = self
            .page
            .read_with(self.cx, |page, _| page.editor_handle().clone());
        self.cx.update(|window, cx| {
            editor.update(cx, |state, cx| state.replace_all(body, window, cx));
        });
        self.cx.run_until_parked();
        self.caret(byte);
    }

    /// Gives the editor a non-collapsed selection and the keyboard.
    fn select(&mut self, range: std::ops::Range<usize>) {
        let editor = self
            .page
            .read_with(self.cx, |page, _| page.editor_handle().clone());
        self.cx.update(|window, cx| {
            editor.update(cx, |state, cx| {
                state.set_selected_range(range, cx);
                state.focus(window, cx);
            });
        });
        self.cx.run_until_parked();
        draw_twice(self.cx);
    }

    /// Sends a chord through the real key path and settles the frame.
    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
        draw_twice(self.cx);
    }

    /// Dispatches the editor's own Undo action, the way the kit stores it.
    fn undo(&mut self) {
        self.cx.update(|window, cx| {
            window.dispatch_action(Box::new(gpui_kit::base::input::Undo), cx);
        });
        self.cx.run_until_parked();
        draw_twice(self.cx);
    }
}

/// An empty line is a starting point, not a no-op: clicking H1 writes the
/// marker there, leaves the caret immediately after it with nothing selected,
/// keeps the editor's keyboard, and typing continues the heading.
#[gpui::test]
fn toolbar_heading_starts_on_an_empty_line_and_typing_continues(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-toolbar-h1", "alpha\n");
    probe.caret(6);
    probe.click("fmt-h1");
    assert_eq!(
        probe.value(),
        "alpha\n# ",
        "H1 on an empty line writes the marker at that line"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret rests right after the marker with no selection"
    );
    assert!(
        probe.editor_focused(),
        "the toolbar click hands the keyboard back to the editor"
    );
    probe.type_text("Heading");
    assert_eq!(
        probe.value(),
        "alpha\n# Heading",
        "typing after the toolbar click continues inside the heading"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The list button starts a marker on an empty line the same way.
#[gpui::test]
fn toolbar_bullet_starts_on_an_empty_line_and_typing_continues(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-toolbar-bullet", "alpha\n");
    probe.caret(6);
    probe.click("fmt-bullet");
    assert_eq!(
        probe.value(),
        "alpha\n- ",
        "bullet on an empty line writes its marker at that line"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret rests right after the bullet marker with no selection"
    );
    assert!(
        probe.editor_focused(),
        "the toolbar click hands the keyboard back to the editor"
    );
    probe.type_text("item");
    assert_eq!(
        probe.value(),
        "alpha\n- item",
        "typing after the toolbar click continues inside the list item"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The station's "Task" button starts a task line on an empty line, and the
/// caret lands after the whole marker so the first character is the task text.
#[gpui::test]
fn toolbar_task_starts_on_an_empty_line_and_typing_continues(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-toolbar-task", "alpha\n");
    probe.caret(6);
    probe.click("fmt-task");
    assert_eq!(
        probe.value(),
        "alpha\n- [ ] ",
        "Task on an empty line writes the checkbox marker at that line"
    );
    assert_eq!(
        probe.selection(),
        12..12,
        "the caret rests right after the task marker with no selection"
    );
    assert!(
        probe.editor_focused(),
        "the toolbar click hands the keyboard back to the editor"
    );
    probe.type_text("do it");
    assert_eq!(
        probe.value(),
        "alpha\n- [ ] do it",
        "typing after the toolbar click continues inside the task"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Focus retention after a toolbar click: the editor's own focus handle is
/// still the focused one and `simulate_input` lands in the note.
#[gpui::test]
fn toolbar_click_keeps_editor_focus_so_typing_lands_in_the_note(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-toolbar-focus", "alpha\n");
    probe.caret(5);
    probe.click("fmt-h2");
    let after_click = probe.value();
    assert!(
        after_click.starts_with("## alpha"),
        "the H2 click converted the line: {after_click:?}"
    );
    assert!(
        probe.editor_focused(),
        "the editor's focus handle is focused after a toolbar click"
    );
    probe.type_text("!");
    let after_typing = probe.value();
    assert_ne!(
        after_typing, after_click,
        "typing after the toolbar click must change the note"
    );
    assert!(
        after_typing.contains('!'),
        "typing after the toolbar click lands in the note: {after_typing:?}"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Toolbar and keyboard are one engine: converting a heading line to a task
/// from the toolbar drops the `# ` marker, and Ctrl+L produces the same text.
#[gpui::test]
fn toolbar_task_converts_a_heading_line_like_ctrl_l(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-toolbar-parity", "# Title\n");
    probe.caret(3);
    probe.click("fmt-task");
    let toolbar_value = probe.value();
    assert_eq!(
        toolbar_value, "- [ ] Title\n",
        "the toolbar Task button converts the heading line and drops the heading marker"
    );
    assert!(
        !toolbar_value.contains('#'),
        "a heading turned into a task keeps no heading marker: {toolbar_value:?}"
    );

    // The keyboard path must land on the same text from the same starting
    // line — the toolbar is not a second formatter.
    probe.reset_to("# Title\n", 3);
    probe.cx.simulate_keystrokes("ctrl-l");
    probe.cx.run_until_parked();
    draw_twice(probe.cx);
    let keyboard_value = probe.value();
    assert_eq!(
        keyboard_value, toolbar_value,
        "Ctrl+L and the toolbar Task button produce the same text"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The Ekle door's Table row: clicking `fmt-insert` opens the `insert-menu`
/// card, Table inserts a header, a delimiter and two body rows of two cells
/// each with the caret in the first header cell, and the menu closes with the
/// editor focused again.
#[gpui::test]
fn insert_menu_table_inserts_a_two_by_two_table_and_returns_focus(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-table", "");
    probe.caret(0);
    probe.click("fmt-insert");
    assert!(
        probe.has("insert-menu"),
        "the insert door opens the insert-menu card"
    );
    probe.click("insert-menu-table");
    assert!(
        !probe.has("insert-menu"),
        "picking a row closes the insert menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor gets the keyboard back after inserting a table"
    );

    let value = probe.value();
    let lines: Vec<&str> = value.lines().collect();
    assert_eq!(
        lines.len(),
        4,
        "the table is a header, delimiter and two body rows: {value:?}"
    );
    let cells = |line: &str| -> usize {
        let trimmed = line.trim();
        assert!(
            trimmed.starts_with('|') && trimmed.ends_with('|'),
            "a table row is pipe-delimited: {line:?}"
        );
        trimmed[1..trimmed.len() - 1].split('|').count()
    };
    for line in &lines {
        assert_eq!(cells(line), 2, "the table has two columns: {value:?}");
    }
    assert!(
        lines[1].contains("---"),
        "the second line is the delimiter row: {value:?}"
    );

    let selection = probe.selection();
    assert_eq!(
        selection.start, selection.end,
        "inserting a table leaves no selection behind"
    );
    let pipes: Vec<usize> = value.match_indices('|').map(|(ix, _)| ix).take(3).collect();
    assert_eq!(pipes.len(), 3, "the header row has three pipes: {value:?}");
    assert!(
        pipes[0] < selection.start && selection.start < pipes[1],
        "the caret sits in the first header cell (pipes at {:?}, caret {:?}): {value:?}",
        pipes,
        selection.start
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The Ekle door's Callout row: clicking `fmt-insert` opens the `insert-menu`
/// card, Callout inserts a `> [!note]` block with the caret on the content
/// line right after `> `, and the menu closes with the editor focused again.
#[gpui::test]
fn insert_menu_callout_inserts_a_note_callout_and_returns_focus(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-callout", "");
    probe.caret(0);
    probe.click("fmt-insert");
    assert!(
        probe.has("insert-menu"),
        "the insert door opens the insert-menu card"
    );
    probe.click("insert-menu-callout");
    assert!(
        !probe.has("insert-menu"),
        "picking a row closes the insert menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor gets the keyboard back after inserting a callout"
    );

    let value = probe.value();
    assert!(
        value.starts_with("> [!note]"),
        "the callout opens with the note marker: {value:?}"
    );
    let content_start = value
        .find('\n')
        .map(|ix| ix + 1)
        .expect("the callout has a content line after its header");
    assert!(
        value[content_start..].starts_with("> "),
        "the content line carries the quote marker: {value:?}"
    );
    assert_eq!(
        probe.selection(),
        content_start + 2..content_start + 2,
        "the caret sits on the content line right after `> `"
    );
    probe.type_text("note body");
    assert_eq!(
        probe.value().lines().nth(1),
        Some("> note body"),
        "typing after the callout insert continues on the content line"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Active format: the toolbar reads the block state of the line the caret is
/// on. An H2, a bullet, an open task, a checked task and a quote each report
/// their own `is_active` state and do not claim the others.
#[gpui::test]
fn toolbar_format_state_reports_the_caret_lines_block(cx: &mut TestAppContext) {
    use warpui_kit_markdown::{Format, ListKind};

    let body = "## Heading two\n- bullet item\n- [ ] open task\n- [x] done task\n> quoted line\n";
    let mut probe = toolbar_probe(cx, "warpnotes-probe-format-state", body);

    probe.caret(body.find("Heading two").unwrap());
    let h2 = probe.format_state();
    assert_eq!(h2.heading, Some(2), "the caret is on an H2 line");
    assert!(h2.is_active(Format::H2), "H2 is active on an H2 line");
    assert!(!h2.is_active(Format::H1), "an H2 line is not H1");
    assert!(!h2.is_active(Format::H3), "an H2 line is not H3");
    assert_eq!(h2.list, None, "an H2 line is not a list");
    assert!(!h2.quote, "an H2 line is not a quote");
    assert!(!h2.code_block, "an H2 line is not a code block");

    probe.caret(body.find("bullet item").unwrap());
    let bullet = probe.format_state();
    assert_eq!(
        bullet.list,
        Some(ListKind::Bullet),
        "the caret is on a bullet line"
    );
    assert!(
        bullet.is_active(Format::Bullet),
        "Bullet is active on a bullet line"
    );
    assert!(
        !bullet.is_active(Format::Numbered),
        "a bullet is not a numbered item"
    );
    assert!(!bullet.is_active(Format::Task), "a bullet is not a task");
    assert_eq!(bullet.heading, None, "a bullet line is not a heading");
    assert!(!bullet.quote, "a bullet line is not a quote");

    probe.caret(body.find("open task").unwrap());
    let open = probe.format_state();
    assert_eq!(
        open.list,
        Some(ListKind::Task),
        "the caret is on an open task line"
    );
    assert!(
        open.is_active(Format::Task),
        "Task is active on an open task line"
    );
    assert!(
        !open.is_active(Format::Bullet),
        "a task line is not a plain bullet"
    );
    assert!(
        !open.is_active(Format::Numbered),
        "a task line is not a numbered item"
    );
    assert_eq!(open.heading, None, "a task line is not a heading");

    probe.caret(body.find("done task").unwrap());
    let done = probe.format_state();
    assert_eq!(
        done.list,
        Some(ListKind::Task),
        "a checked task is still a task line"
    );
    assert!(
        done.is_active(Format::Task),
        "Task stays active on a checked task line"
    );

    probe.caret(body.find("quoted line").unwrap());
    let quote = probe.format_state();
    assert!(quote.quote, "the caret is on a quote line");
    assert!(
        quote.is_active(Format::Quote),
        "Quote is active on a quote line"
    );
    assert_eq!(quote.heading, None, "a quote line is not a heading");
    assert_eq!(quote.list, None, "a quote line is not a list");
    assert!(!quote.is_active(Format::Task), "a quote line is not a task");
    assert!(
        !quote.is_active(Format::Bold),
        "inline formats are not line-wide state"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The first Escape closes the Ekle menu even while the editor has a
/// non-collapsed selection: the kit's Escape action collapses the selection
/// without propagating to the page root, so the menu must notice the editor
/// state moved. Focus stays in the editor.
#[gpui::test]
fn insert_menu_first_escape_closes_it_with_an_editor_selection(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(
        cx,
        "warpnotes-probe-insert-escape-selection",
        "alpha beta\n",
    );
    probe.select(0..5);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the insert menu opens");
    assert_eq!(
        probe.selection(),
        0..5,
        "the toolbar click keeps the editor selection"
    );
    assert!(
        probe.editor_focused(),
        "opening the insert menu keeps the keyboard in the editor"
    );
    probe.keys("escape");
    assert_eq!(
        probe.selection(),
        5..5,
        "the kit's Escape collapsed the selection without propagating"
    );
    assert!(
        !probe.has("insert-menu"),
        "the first Escape closes the insert menu with a non-collapsed selection"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Escape closes the menu"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// With a collapsed caret the kit's Escape propagates to the page root, which
/// closes the menu; the editor keeps the keyboard.
#[gpui::test]
fn insert_menu_escape_with_a_caret_closes_it_and_keeps_focus(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-escape-caret", "alpha beta\n");
    probe.caret(2);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the insert menu opens");
    probe.keys("escape");
    assert!(
        !probe.has("insert-menu"),
        "Escape closes the insert menu with a caret"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Escape closes the menu"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// A press outside the card closes the Ekle menu and hands the keyboard back
/// to the editor.
#[gpui::test]
fn insert_menu_outside_click_closes_it(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-outside", "alpha beta\n");
    probe.caret(2);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the insert menu opens");
    let live = bounds(probe.cx, "notes-live").expect("the editor body is drawn");
    let outside = Point::new(
        live.origin.x + live.size.width / 2.,
        live.origin.y + live.size.height / 2.,
    );
    probe.cx.simulate_click(outside, Modifiers::default());
    probe.cx.run_until_parked();
    draw_twice(probe.cx);
    assert!(
        !probe.has("insert-menu"),
        "a click outside the card closes the insert menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor gets the keyboard back after an outside click"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Switching to another note closes the Ekle menu, which belonged to the note
/// it was opened on; the other note opens.
#[gpui::test]
fn insert_menu_closes_when_another_note_becomes_active(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-switch", "alpha beta\n");
    let alpha = probe.home.join("notes/projects/alpha");
    double_click(probe.cx, "note-item-task.md");
    draw_twice(probe.cx);
    assert_eq!(
        probe
            .page
            .read_with(probe.cx, |page, _| page.open_note_path()),
        Some(alpha.join("task.md")),
        "the second note is open in its own tab"
    );
    probe.caret(2);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the insert menu opens");
    probe.keys("ctrl-1");
    assert!(
        !probe.has("insert-menu"),
        "switching notes closes the insert menu"
    );
    assert_eq!(
        probe
            .page
            .read_with(probe.cx, |page, _| page.open_note_path()),
        Some(alpha.join("note.md")),
        "the other note is now open"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Closing the note closes the Ekle menu with it.
#[gpui::test]
fn insert_menu_closes_when_the_note_tab_closes(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-close", "alpha beta\n");
    probe.caret(2);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the insert menu opens");
    probe.keys("ctrl-w");
    assert!(
        !probe.has("insert-menu"),
        "closing the note tab closes the insert menu"
    );
    assert_eq!(
        probe
            .page
            .read_with(probe.cx, |page, _| page.open_note_path()),
        None,
        "the note tab is closed"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Typing `/` at column 0 opens the slash menu with the token still in the
/// document; Enter accepts the filtered H1 command, removes the token, starts
/// the heading at the empty line, and typing continues in it.
#[gpui::test]
fn slash_menu_opens_at_line_start_and_applies_h1(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-h1", "alpha\n");
    probe.caret(6);
    probe.type_text("/h1");
    assert_eq!(
        probe.value(),
        "alpha\n/h1",
        "the slash token stays in the document until accepted"
    );
    assert!(
        probe.has("slash-menu"),
        "typing / at column 0 opens the slash menu"
    );
    assert!(
        probe.editor_focused(),
        "the slash menu takes no focus from the editor"
    );
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n# ",
        "Enter accepts H1 and removes the slash token"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret rests right after the accepted heading marker"
    );
    assert!(
        !probe.has("slash-menu"),
        "accepting a command closes the slash menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after accepting"
    );
    probe.type_text("Heading");
    assert_eq!(
        probe.value(),
        "alpha\n# Heading",
        "typing continues inside the accepted heading"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// An empty query lists the catalog in order; Down moves the selection to the
/// second row (H2) and Enter accepts it.
#[gpui::test]
fn slash_menu_down_arrow_accepts_the_second_command(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-down", "alpha\n");
    probe.caret(6);
    probe.type_text("/");
    assert!(
        probe.has("slash-menu"),
        "an empty slash query shows the full catalog"
    );
    probe.keys("down enter");
    assert_eq!(
        probe.value(),
        "alpha\n## ",
        "Down selects H2 and Enter accepts it"
    );
    assert_eq!(
        probe.selection(),
        9..9,
        "the caret rests right after the H2 marker"
    );
    assert!(!probe.has("slash-menu"), "accepting closes the slash menu");
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after accepting"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Typing filters the rows; a mouse click accepts the filtered row, removes
/// the token, inserts the footnote reference and definition, and leaves focus
/// in the editor.
#[gpui::test]
fn slash_menu_filters_and_mouse_click_accepts(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-filter-click", "alpha\n");
    probe.caret(6);
    probe.type_text("/foot");
    assert_eq!(
        probe.value(),
        "alpha\n/foot",
        "the slash token stays in the document until accepted"
    );
    assert!(probe.has("slash-menu"), "the slash menu stays open");
    assert!(
        probe.has("slash-menu-footnote"),
        "the query filters to Footnote"
    );
    assert!(
        !probe.has("slash-menu-h1"),
        "non-matching rows are filtered out"
    );
    probe.click("slash-menu-footnote");
    assert_eq!(
        probe.value(),
        "alpha\n[^1]\n\n[^1]: ",
        "Footnote replaces the token with a reference and a definition"
    );
    assert_eq!(
        probe.selection(),
        10..10,
        "the caret lands right after the inserted reference"
    );
    assert!(
        !probe.has("slash-menu"),
        "clicking a row closes the slash menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after the click accept"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// `/table` accepted from the slash menu replaces the token with the 2x2
/// table (header, delimiter, two body rows) and puts the caret in the first
/// header cell.
#[gpui::test]
fn slash_menu_table_replaces_the_token(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-table", "alpha\n");
    probe.caret(6);
    probe.type_text("/table");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("enter");
    let value = probe.value();
    assert_eq!(
        value, "alpha\n|   |   |\n| --- | --- |\n|   |   |\n|   |   |",
        "Table replaces the token with the four-line table"
    );
    assert!(
        !value.contains("/table"),
        "the accepted slash token is removed: {value:?}"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret lands in the first header cell"
    );
    assert!(!probe.has("slash-menu"), "accepting closes the slash menu");
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after accepting"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// `/highlight` on an empty line wraps the empty line in `====` with the
/// caret between the marks; typing fills the highlight.
#[gpui::test]
fn slash_menu_highlight_accepts_a_token(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-highlight", "alpha\n");
    probe.caret(6);
    probe.type_text("/highlight");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n====",
        "Highlight removes the token and wraps the empty line"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret sits between the highlight marks"
    );
    assert!(!probe.has("slash-menu"), "accepting closes the slash menu");
    probe.type_text("mark");
    assert_eq!(
        probe.value(),
        "alpha\n==mark==",
        "typing fills the accepted highlight"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Escape dismisses the menu but leaves the token alone, and typing a query
/// that would otherwise match does not reopen the suppressed token; removing
/// the token and typing a fresh `/` opens it again.
#[gpui::test]
fn slash_menu_escape_dismisses_and_typing_does_not_reopen(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-escape", "alpha\n");
    probe.caret(6);
    probe.type_text("/");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("escape");
    assert!(!probe.has("slash-menu"), "Escape dismisses the slash menu");
    assert_eq!(
        probe.value(),
        "alpha\n/",
        "Escape leaves the slash token in the document"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Escape"
    );
    probe.type_text("h1");
    assert_eq!(
        probe.value(),
        "alpha\n/h1",
        "typing continues after the dismissed slash"
    );
    assert!(
        !probe.has("slash-menu"),
        "typing after Escape must not reopen the suppressed slash token, even for a matching query"
    );
    probe.keys("backspace backspace backspace");
    assert_eq!(
        probe.value(),
        "alpha\n",
        "removing the token removes the suppressed slash"
    );
    probe.type_text("/");
    assert_eq!(probe.value(), "alpha\n/");
    assert!(
        probe.has("slash-menu"),
        "a fresh slash after removing the token reopens the menu"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// A slash typed inside a fenced code block is ordinary code text: no menu
/// opens and the token stays in the buffer.
#[gpui::test]
fn slash_menu_does_not_open_inside_a_code_fence(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-code-fence", "```\n\n```\n");
    probe.caret(4);
    probe.type_text("/h1");
    assert_eq!(
        probe.value(),
        "```\n/h1\n```\n",
        "the slash and query stay as code text"
    );
    assert!(
        !probe.has("slash-menu"),
        "no slash menu opens inside a fenced code block"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Accepting a slash command is one undoable edit: one Undo restores the
/// `/h1` token and the caret that sat after it. The restored token may be
/// re-detected by the menu, so this asserts the text/selection only.
#[gpui::test]
fn slash_menu_accept_is_one_undo_step(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-undo", "alpha\n");
    probe.caret(6);
    probe.type_text("/h1");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n# ",
        "the accepted H1 transformed the line"
    );
    assert_eq!(probe.selection(), 8..8);
    probe.undo();
    assert_eq!(
        probe.value(),
        "alpha\n/h1",
        "one Undo restores the removed slash token"
    );
    assert_eq!(
        probe.selection(),
        9..9,
        "one Undo restores the caret after the restored token"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The Ekle menu's Highlight row wraps the editor selection in `==` marks,
/// closes the menu, and returns the keyboard to the editor.
#[gpui::test]
fn insert_menu_highlight_wraps_the_selection(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-highlight", "word\n");
    probe.select(0..4);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the Ekle menu opens");
    assert!(
        probe.has("insert-menu-highlight"),
        "the Ekle menu lists Highlight"
    );
    probe.click("insert-menu-highlight");
    assert_eq!(
        probe.value(),
        "==word==\n",
        "Highlight wraps the editor selection"
    );
    assert!(
        !probe.has("insert-menu"),
        "the row click closes the Ekle menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor gets the keyboard back after Highlight"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The Ekle menu's Footnote row inserts `[^1]` at the caret and appends the
/// matching definition, leaving the caret after the reference.
#[gpui::test]
fn insert_menu_footnote_inserts_reference_and_definition(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-footnote", "alpha\n");
    probe.caret(5);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the Ekle menu opens");
    assert!(
        probe.has("insert-menu-footnote"),
        "the Ekle menu lists Footnote"
    );
    probe.click("insert-menu-footnote");
    assert_eq!(
        probe.value(),
        "alpha[^1]\n\n[^1]: ",
        "Footnote inserts the reference at the caret and the definition at the end"
    );
    assert_eq!(
        probe.selection(),
        9..9,
        "the caret lands right after the inserted reference"
    );
    assert!(
        !probe.has("insert-menu"),
        "the row click closes the Ekle menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor gets the keyboard back after Footnote"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Tab accepts the highlighted slash command just like Enter, removing the
/// token and applying H1.
#[gpui::test]
fn slash_menu_tab_accepts_the_command(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-tab", "alpha\n");
    probe.caret(6);
    probe.type_text("/h1");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("tab");
    assert_eq!(
        probe.value(),
        "alpha\n# ",
        "Tab accepts the slash command and removes the token"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret rests right after the accepted heading marker"
    );
    assert!(
        !probe.has("slash-menu"),
        "accepting with Tab closes the slash menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Tab accept"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// A slash that is not at column 0 does not open the menu.
#[gpui::test]
fn slash_menu_does_not_open_mid_line(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-midline", "alpha\n");
    probe.caret(5);
    probe.type_text("/h1");
    assert_eq!(
        probe.value(),
        "alpha/h1\n",
        "the slash and query stay as ordinary text mid-line"
    );
    assert!(
        !probe.has("slash-menu"),
        "the slash trigger only fires at column 0 of a line"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// A wide window: the note body fills the editor column, the live text column
/// starts at the head's left inset and the first visual row of a long
/// paragraph spreads across the pane instead of stopping at the kit's 700 px
/// readable measure.
#[gpui::test]
fn the_note_body_and_text_spread_across_the_detail_pane(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-detail-width");
    let notes = home.join("notes/projects/alpha");
    // short words keep the last wrap notch narrow, so the row ends close to
    // the mirrored right inset whatever the test font's advance widths are
    let paragraph = "a b ".repeat(400);
    std::fs::write(notes.join("wide.md"), &paragraph).unwrap();
    let (handle, page) = open_page_sized(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: Some(PathBuf::from("projects/alpha/wide.md")),
            whole_store: false,
        },
        size(px(1700.), px(1000.)),
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let body = bounds(cx, "notes-editor-body").expect("the note body renders");
    let column = bounds(cx, "notes-editor-column").expect("the editor column renders");
    assert!(
        (body.origin.x - column.origin.x).abs() <= px(0.5),
        "the body starts at the editor column, not a centred box: body {body:?}, column {column:?}"
    );
    assert!(
        (body.size.width - column.size.width).abs() <= px(0.5),
        "the body fills the editor column's width: body {body:?}, column {column:?}"
    );

    let pin = bounds(cx, "note-pin-toggle").expect("the note head's pin renders");
    let editor = page.read_with(cx, |page, _| page.editor_handle().clone());
    let caret_at = |cx: &mut VisualTestContext, offset: usize| {
        cx.update(|_, cx| {
            editor
                .read(cx)
                .range_to_bounds(&(offset..offset))
                .unwrap_or_else(|| panic!("the caret at byte {offset} has bounds"))
        })
    };
    let first = caret_at(cx, 0);
    assert!(
        (first.origin.x - pin.origin.x).abs() <= px(1.),
        "the text starts at the head's DETAIL_PADDING inset: caret {first:?}, pin {pin:?}"
    );

    // the first visual row is every caret sharing byte 0's y
    let mut row_last = first;
    let mut row_span = px(0.);
    for offset in 1..=paragraph.len() {
        let caret = caret_at(cx, offset);
        if (caret.origin.y - first.origin.y).abs() > px(0.5) {
            continue;
        }
        let span = caret.origin.x - first.origin.x;
        if span > row_span {
            row_span = span;
            row_last = caret;
        }
    }
    let body_right = body.origin.x + body.size.width;
    assert!(
        body_right - row_last.origin.x <= px(3. * theme::font_note()),
        "the first visual row reaches within 3 em of the body's right edge: \
         last caret {row_last:?}, body {body:?}"
    );
    assert!(
        row_span.as_f32() > body.size.width.as_f32() * 0.75,
        "the first visual row spans more than 75% of the body: \
         span {row_span:?}, body {body:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// Accepting `/table` is one undo step, and its Undo restores the token with
/// the caret collapsed after it (not with the token selected).
#[gpui::test]
fn slash_menu_table_undo_restores_a_caret_after_the_token(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-table-undo", "alpha\n");
    probe.caret(6);
    probe.type_text("/table");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n|   |   |\n| --- | --- |\n|   |   |\n|   |   |",
        "Enter inserts the table and removes the token"
    );
    assert_eq!(probe.selection(), 8..8);
    probe.undo();
    assert_eq!(
        probe.value(),
        "alpha\n/table",
        "one Undo restores the removed /table token"
    );
    assert_eq!(
        probe.selection(),
        12..12,
        "Undo leaves a collapsed caret after the restored token, not the token selected"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Undo"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Accepting `/footnote` is one undo step, and its Undo restores the token
/// with the caret collapsed after it.
#[gpui::test]
fn slash_menu_footnote_undo_restores_a_caret_after_the_token(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-footnote-undo", "alpha\n");
    probe.caret(6);
    probe.type_text("/footnote");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n[^1]\n\n[^1]: ",
        "Enter inserts the footnote reference and definition"
    );
    assert_eq!(probe.selection(), 10..10);
    probe.undo();
    assert_eq!(
        probe.value(),
        "alpha\n/footnote",
        "one Undo restores the removed /footnote token"
    );
    assert_eq!(
        probe.selection(),
        15..15,
        "Undo leaves a collapsed caret after the restored token, not the token selected"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Undo"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Accepting `/callout` is one undo step, and its Undo restores the token
/// with the caret collapsed after it.
#[gpui::test]
fn slash_menu_callout_undo_restores_a_caret_after_the_token(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-callout-undo", "alpha\n");
    probe.caret(6);
    probe.type_text("/callout");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n> [!note]\n> ",
        "Enter inserts the callout block and removes the token"
    );
    assert_eq!(
        probe.selection(),
        18..18,
        "the caret lands on the callout's content line"
    );
    probe.undo();
    assert_eq!(
        probe.value(),
        "alpha\n/callout",
        "one Undo restores the removed /callout token"
    );
    assert_eq!(
        probe.selection(),
        14..14,
        "Undo leaves a collapsed caret after the restored token, not the token selected"
    );
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after Undo"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// A Footnote picked from the Ekle menu inside an unclosed code fence is
/// inert: the kit guards code, so the note is untouched while the menu still
/// closes and returns the keyboard to the editor.
#[gpui::test]
fn insert_menu_footnote_inside_a_code_fence_is_inert(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-insert-footnote-fence", "```\ncode");
    probe.caret(8);
    probe.click("fmt-insert");
    assert!(probe.has("insert-menu"), "the Ekle menu opens");
    assert!(
        probe.has("insert-menu-footnote"),
        "the Ekle menu lists Footnote"
    );
    probe.click("insert-menu-footnote");
    assert_eq!(
        probe.value(),
        "```\ncode",
        "Footnote inside a code fence leaves the note unchanged"
    );
    assert!(
        !probe.value().contains("[^1]"),
        "no footnote reference is inserted inside code"
    );
    assert!(
        !probe.has("insert-menu"),
        "the row click closes the Ekle menu"
    );
    assert!(
        probe.editor_focused(),
        "the editor gets the keyboard back after the inert Footnote"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Moving the caret inside the typed slash token changes the query back to
/// empty: the selected row resets to the first match (H1 again), the menu
/// stays open, and accepting removes the whole typed `/h` token.
#[gpui::test]
fn slash_menu_caret_move_resets_the_selection_and_keeps_the_token(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-caret-reset", "alpha\n");
    probe.caret(6);
    probe.type_text("/h");
    assert_eq!(
        probe.value(),
        "alpha\n/h",
        "the typed token stays in the note"
    );
    assert!(
        probe.has("slash-menu"),
        "typing /h opens the filtered slash menu"
    );
    probe.keys("down");
    assert!(
        probe.has("slash-menu"),
        "Down moves the selected row without closing the menu"
    );
    probe.keys("left");
    assert_eq!(
        probe.value(),
        "alpha\n/h",
        "moving the caret leaves the token in the document"
    );
    assert_eq!(
        probe.selection(),
        7..7,
        "Left puts the caret just after the slash"
    );
    assert!(
        probe.has("slash-menu"),
        "the menu stays open with the empty query after the caret move"
    );
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n# ",
        "the query reset selects H1 and the whole /h token is removed"
    );
    assert_eq!(
        probe.selection(),
        8..8,
        "the caret lands right after the accepted heading marker"
    );
    assert!(!probe.has("slash-menu"), "accepting closes the slash menu");
    assert!(
        probe.editor_focused(),
        "the editor keeps the keyboard after accepting"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// Accepting an insert from a caret moved inside the typed token still records
/// the token's end as the pre-edit selection, so Undo restores `/table` with a
/// collapsed caret after it rather than at the moved caret.
#[gpui::test]
fn slash_menu_insert_undo_after_caret_move_inside_the_token_returns_its_end(
    cx: &mut TestAppContext,
) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-table-undo-inside", "alpha\n");
    probe.caret(6);
    probe.type_text("/table");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("left left");
    assert_eq!(
        probe.value(),
        "alpha\n/table",
        "moving the caret leaves the token in the note"
    );
    assert_eq!(
        probe.selection(),
        10..10,
        "the caret sits inside the typed token"
    );
    assert!(
        probe.has("slash-menu"),
        "the narrowed query still matches Table"
    );
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n|   |   |\n| --- | --- |\n|   |   |\n|   |   |",
        "Enter accepts Table and removes the whole typed token"
    );
    probe.undo();
    assert_eq!(
        probe.value(),
        "alpha\n/table",
        "one Undo restores the removed /table token"
    );
    assert_eq!(
        probe.selection(),
        12..12,
        "Undo returns the caret to the typed token's end, not the moved caret"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// The same pre-edit end rule holds for a format command accepted while the
/// caret sits inside the token.
#[gpui::test]
fn slash_menu_format_undo_after_caret_move_inside_the_token_returns_its_end(
    cx: &mut TestAppContext,
) {
    let mut probe = toolbar_probe(cx, "warpnotes-probe-slash-format-undo-inside", "alpha\n");
    probe.caret(6);
    probe.type_text("/h1");
    assert!(probe.has("slash-menu"), "the slash menu opens");
    probe.keys("left left");
    assert_eq!(
        probe.value(),
        "alpha\n/h1",
        "moving the caret leaves the token in the note"
    );
    assert_eq!(
        probe.selection(),
        7..7,
        "the caret sits inside the typed token"
    );
    assert!(
        probe.has("slash-menu"),
        "the menu stays open with the empty query"
    );
    probe.keys("enter");
    assert_eq!(
        probe.value(),
        "alpha\n# ",
        "the query reset chooses H1 and the whole /h1 token is removed"
    );
    probe.undo();
    assert_eq!(
        probe.value(),
        "alpha\n/h1",
        "one Undo restores the removed /h1 token"
    );
    assert_eq!(
        probe.selection(),
        9..9,
        "Undo returns the caret to the typed token's end, not the moved caret"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

/// One-key AI spike: replacing a selected passage is one undoable edit. The
/// normal autosave writes the replacement, and one Ctrl+Z after that autosave
/// puts the original back on disk. Undo history is per-open-buffer (see the
/// `set_value` path); this probe does not claim it survives a reload.
#[gpui::test]
fn selection_rewrite_is_one_undo_across_autosave(cx: &mut TestAppContext) {
    let mut probe = toolbar_probe(
        cx,
        "warpnotes-probe-ai-rewrite-undo",
        "# Note\n\nHello **world**.\n",
    );
    let note = probe.home.join("notes/projects/alpha/note.md");
    probe.select(8..24);
    assert_eq!(probe.selection(), 8..24, "the passage is selected");

    let editor = probe
        .page
        .read_with(probe.cx, |page, _| page.editor_handle().clone());
    probe.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.insert("Hi **world**.", window, cx);
        });
    });
    probe.cx.run_until_parked();
    assert_eq!(probe.value(), "# Note\n\nHi **world**.\n");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Note\n\nHello **world**.\n",
        "the write waits for the autosave debounce"
    );

    probe
        .cx
        .executor()
        .advance_clock(std::time::Duration::from_secs(2));
    probe.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Note\n\nHi **world**.\n",
        "the normal autosave writes the replacement"
    );

    probe.undo();
    assert_eq!(
        probe.value(),
        "# Note\n\nHello **world**.\n",
        "one Ctrl+Z restores the original selection"
    );
    probe
        .cx
        .executor()
        .advance_clock(std::time::Duration::from_secs(2));
    probe.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "# Note\n\nHello **world**.\n",
        "the restore is autosaved and survives a reload"
    );

    probe.undo();
    assert_eq!(
        probe.value(),
        "# Note\n\nHello **world**.\n",
        "the replacement was one undo step; no earlier edit remains"
    );
    let _ = std::fs::remove_dir_all(&probe.home);
}

mod ai_rewrite_probe {
    use super::*;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use warpui_kit_platform::ai_action::Availability;

    fn executable(path: &Path) {
        std::fs::write(path, "").expect("write fake executable");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).expect("chmod");
        }
    }

    /// A fake installed Agent: registry entry + companion beside the GUI.
    fn install_fake_agent(home: &Path) {
        let warp = home.join(".warp");
        let bin = home.join("bin");
        std::fs::create_dir_all(&warp).expect("warp dir");
        std::fs::create_dir_all(&bin).expect("bin dir");
        let gui = bin.join("warp-agent");
        executable(&gui);
        executable(&bin.join("warp-agent-cli"));
        let registry = serde_json::json!({
            "schema_version": 1,
            "apps": { "warp-agent": gui.to_string_lossy() }
        });
        std::fs::write(
            warp.join("apps.json"),
            serde_json::to_vec(&registry).expect("registry json"),
        )
        .expect("write registry");
    }

    struct FakeAgentDoor {
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
        prompts: Arc<Mutex<Vec<String>>>,
    }

    impl FakeAgentDoor {
        fn start(home: &Path, result: &'static str) -> Self {
            Self::start_with_gate(home, result, None)
        }

        fn start_with_gate(
            home: &Path,
            result: &'static str,
            gate: Option<Arc<AtomicBool>>,
        ) -> Self {
            let dir = home.join(".warp/agent");
            std::fs::create_dir_all(&dir).expect("agent dir");
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind fake agent");
            let port = listener.local_addr().expect("fake agent addr").port();
            let token = "probe-token".to_owned();
            std::fs::write(dir.join("ipc.port"), port.to_string()).expect("write port");
            std::fs::write(dir.join("ipc.token"), &token).expect("write token");

            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = Arc::clone(&stop);
            let prompts = Arc::new(Mutex::new(Vec::new()));
            let prompts_thread = Arc::clone(&prompts);
            let cancelled = Arc::new(AtomicBool::new(false));
            let cancelled_thread = Arc::clone(&cancelled);
            let handle = thread::spawn(move || {
                listener
                    .set_nonblocking(true)
                    .expect("nonblocking fake agent");
                while !stop_thread.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let token = token.clone();
                            let prompts = Arc::clone(&prompts_thread);
                            let gate = gate.clone();
                            let cancelled = Arc::clone(&cancelled_thread);
                            thread::spawn(move || {
                                serve(stream, &token, result, prompts, gate, cancelled)
                            });
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                stop,
                handle: Some(handle),
                prompts,
            }
        }

        fn prompts(&self) -> Vec<String> {
            self.prompts.lock().expect("prompts").clone()
        }
    }

    impl Drop for FakeAgentDoor {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn serve(
        stream: TcpStream,
        token: &str,
        result: &str,
        prompts: Arc<Mutex<Vec<String>>>,
        gate: Option<Arc<AtomicBool>>,
        cancelled: Arc<AtomicBool>,
    ) {
        let _ = stream.set_nonblocking(false);
        let mut reader = BufReader::new(stream);
        let mut write = reader.get_ref().try_clone().expect("clone fake stream");
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let Ok(auth) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            return;
        };
        if auth.get("auth").and_then(|value| value.as_str()) != Some(token) {
            let _ = writeln!(write, "{}", serde_json::json!({"ok": false}));
            return;
        }
        let _ = writeln!(write, "{}", serde_json::json!({"ok": true}));
        let mut next_run = 0u64;
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let Ok(frame) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
                return;
            };
            let id = frame
                .get("id")
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            let reply = match frame.get("cmd").and_then(|value| value.as_str()) {
                Some("ping") => serde_json::json!({
                    "id": id, "ok": true, "version": 4, "app": "warp-agent"
                }),
                Some("run-prompt") => {
                    next_run += 1;
                    if let Some(prompt) = frame.get("prompt").and_then(|value| value.as_str()) {
                        prompts.lock().expect("prompts").push(prompt.to_owned());
                    }
                    serde_json::json!({
                        "id": id, "ok": true, "run": format!("run-{next_run}"), "state": "queued"
                    })
                }
                Some("run") => {
                    let running = gate
                        .as_ref()
                        .is_some_and(|gate| !gate.load(Ordering::SeqCst));
                    if cancelled.load(Ordering::SeqCst) {
                        serde_json::json!({
                            "id": id,
                            "ok": true,
                            "run": frame.get("run").cloned().unwrap_or(serde_json::Value::Null),
                            "state": "cancelled"
                        })
                    } else if running {
                        serde_json::json!({
                            "id": id,
                            "ok": true,
                            "run": frame.get("run").cloned().unwrap_or(serde_json::Value::Null),
                            "state": "running"
                        })
                    } else {
                        serde_json::json!({
                            "id": id,
                            "ok": true,
                            "run": frame.get("run").cloned().unwrap_or(serde_json::Value::Null),
                            "state": "completed",
                            "result": result
                        })
                    }
                }
                Some("cancel") => {
                    cancelled.store(true, Ordering::SeqCst);
                    serde_json::json!({
                        "id": id,
                        "ok": true,
                        "run": frame.get("run").cloned().unwrap_or(serde_json::Value::Null),
                        "state": "cancelled"
                    })
                }
                _ => serde_json::json!({"id": id, "ok": false, "error": "unknown: command"}),
            };
            if writeln!(write, "{}", reply).is_err() {
                return;
            }
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| drop(window.draw(cx)));
    }

    fn wait_until(
        cx: &mut VisualTestContext,
        mut ready: impl FnMut(&mut VisualTestContext) -> bool,
    ) -> bool {
        (0..400).any(|_| {
            cx.run_until_parked();
            if ready(cx) {
                true
            } else {
                thread::sleep(Duration::from_millis(5));
                false
            }
        })
    }

    #[gpui::test]
    fn the_command_is_disabled_without_a_selection_and_enabled_with_one(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-state",
            "# Note\n\nHello **world**.\n",
        );
        let _home = HomeSwap::set(&probe.home);
        install_fake_agent(&probe.home);

        probe.cx.simulate_keystrokes("ctrl-shift-p");
        draw(probe.cx);
        probe.cx.simulate_input("rewrite");
        draw(probe.cx);
        let states = probe.page.read_with(probe.cx, |page, cx| {
            page.command_palette_states_for_probe(cx)
        });
        let (_, enabled, reason) = states
            .iter()
            .find(|(label, _, _)| label == "Rewrite selection with Agent")
            .expect("the rewrite command is listed");
        assert!(!enabled, "no selection disables the command");
        assert_eq!(*reason, Some("Select text to rewrite"));

        probe.cx.simulate_keystrokes("escape");
        draw(probe.cx);
        probe.select(8..24);

        probe.cx.simulate_keystrokes("ctrl-shift-p");
        draw(probe.cx);
        probe.cx.simulate_input("rewrite");
        draw(probe.cx);
        let ready = wait_until(probe.cx, |cx| {
            probe
                .page
                .read_with(cx, |page, cx| page.command_palette_states_for_probe(cx))
                .iter()
                .any(|(label, enabled, _)| label == "Rewrite selection with Agent" && *enabled)
        });
        assert!(
            ready,
            "the command enables once the selection and Agent are ready"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn the_open_note_menu_offers_the_disabled_rewrite_row_with_a_reason(cx: &mut TestAppContext) {
        let probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-menu",
            "# Note\n\nHello **world**.\n",
        );
        let _home = HomeSwap::set(&probe.home);
        install_fake_agent(&probe.home);

        click(probe.cx, "note-verbs");
        draw(probe.cx);
        assert!(
            bounds(probe.cx, "notes-menu-rewrite-selection-disabled").is_some(),
            "the open note's menu carries the disabled rewrite row"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn a_rewrite_through_the_door_applies_one_undoable_edit(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-apply",
            "# Note\n\nHello **world**.\n",
        );
        let _home = HomeSwap::set(&probe.home);
        install_fake_agent(&probe.home);
        let door = FakeAgentDoor::start(&probe.home, "Hi **world**.");
        probe.page.update(probe.cx, |page, cx| {
            page.refresh_ai_availability_for_probe(cx)
        });
        probe.select(8..24);

        probe.cx.simulate_keystrokes("ctrl-shift-p");
        draw(probe.cx);
        probe.cx.simulate_input("rewrite");
        draw(probe.cx);
        let ready = wait_until(probe.cx, |cx| {
            probe
                .page
                .read_with(cx, |page, cx| page.command_palette_states_for_probe(cx))
                .iter()
                .any(|(label, enabled, _)| label == "Rewrite selection with Agent" && *enabled)
        });
        assert!(ready, "availability and selection enable the command");
        probe.cx.simulate_keystrokes("enter");
        draw(probe.cx);
        let applied = wait_until(probe.cx, |cx| {
            probe.page.read_with(cx, |page, cx| {
                !page.ai_rewrite_in_flight_for_probe()
                    && page.editor_value(cx) == "# Note\n\nHi **world**.\n"
            })
        });
        assert!(
            applied,
            "the rewrite applied: value={:?}, fallback={:?}, notice={:?}",
            probe.value(),
            probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_fallback_for_probe()),
            probe
                .page
                .read_with(probe.cx, |page, _| page.notice_text_for_probe()),
        );
        assert_eq!(probe.value(), "# Note\n\nHi **world**.\n");
        assert!(
            probe
                .page
                .read_with(probe.cx, |page, _| page.has_ai_undo_watch_for_probe()),
            "the applied rewrite is watching for an immediate undo"
        );
        let notice = probe
            .page
            .read_with(probe.cx, |page, _| page.notice_text_for_probe());
        assert_eq!(
            notice.as_deref(),
            Some("Selection rewritten with Agent — Ctrl+Z to undo")
        );
        let notice_text = notice.as_deref().unwrap_or("");
        assert!(
            !notice_text.contains("Hello") && !notice_text.contains("Hi"),
            "the toast never carries the selection or the answer"
        );
        let prompt = door.prompts().join("\n");
        assert!(
            prompt.contains("Hello **world**."),
            "the selection was sent"
        );
        assert!(
            !prompt.contains("notes/projects/"),
            "the note path is not sent"
        );
        probe.cx.executor().advance_clock(Duration::from_secs(2));
        probe.cx.run_until_parked();
        let note = probe.home.join("notes/projects/alpha/note.md");
        assert_eq!(
            std::fs::read_to_string(&note).unwrap(),
            "# Note\n\nHi **world**.\n",
            "autosave writes the replacement"
        );
        probe.undo();
        assert_eq!(probe.value(), "# Note\n\nHello **world**.\n");
        assert!(
            !probe
                .page
                .read_with(probe.cx, |page, _| page.has_ai_undo_watch_for_probe()),
            "the undo consumed the watch"
        );
        probe.cx.executor().advance_clock(Duration::from_secs(2));
        probe.cx.run_until_parked();
        assert_eq!(
            std::fs::read_to_string(&note).unwrap(),
            "# Note\n\nHello **world**.\n",
            "the restore is autosaved"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn a_changed_selection_shows_a_read_only_result_instead_of_applying(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-race",
            "# Note\n\nHello **world**.\n",
        );
        let page = probe.page.clone();
        probe.page.update(probe.cx, |page, _| {
            page.set_ai_availability_for_probe(Availability::Ready);
        });
        probe.select(8..24);
        assert!(
            probe.cx.update(|window, cx| {
                page.update(cx, |page, cx| page.start_ai_rewrite_for_probe(window, cx))
            }),
            "the rewrite is in flight"
        );
        draw(probe.cx);
        assert!(
            bounds(probe.cx, "notes-ai-rewrite-strip").is_some(),
            "the busy strip is showing"
        );

        probe.select(0..6);
        probe.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                page.complete_ai_rewrite_for_probe("Hi **world**.", window, cx)
            });
        });
        draw(probe.cx);
        assert!(
            probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_fallback_for_probe())
                .is_some(),
            "the late answer is shown read-only"
        );
        assert_eq!(
            probe.value(),
            "# Note\n\nHello **world**.\n",
            "a changed selection is never overwritten"
        );
        assert!(bounds(probe.cx, "notes-ai-fallback").is_some());
        assert!(bounds(probe.cx, "notes-ai-rewrite-preview").is_some());
        click(probe.cx, "notes-ai-dismiss");
        draw(probe.cx);
        assert!(
            probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_fallback_for_probe())
                .is_none(),
            "Dismiss closes the fallback"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn cancel_keeps_the_buffer_and_drops_the_result(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-cancel",
            "# Note\n\nHello **world**.\n",
        );
        let page = probe.page.clone();
        probe.page.update(probe.cx, |page, _| {
            page.set_ai_availability_for_probe(Availability::Ready);
        });
        probe.select(8..24);
        assert!(probe.cx.update(|window, cx| {
            page.update(cx, |page, cx| page.start_ai_rewrite_for_probe(window, cx))
        }));
        draw(probe.cx);
        assert!(
            probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_in_flight_for_probe())
        );
        click(probe.cx, "notes-ai-cancel");
        draw(probe.cx);
        assert!(
            !probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_in_flight_for_probe()),
            "Cancel clears the in-flight request"
        );
        assert_eq!(
            probe.value(),
            "# Note\n\nHello **world**.\n",
            "a canceled answer never applies"
        );
        assert!(
            probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_fallback_for_probe())
                .is_none(),
            "a canceled answer does not open the fallback"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn an_uninstalled_agent_disables_the_command_with_a_named_reason(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-missing",
            "# Note\n\nHello **world**.\n",
        );
        let _home = HomeSwap::set(&probe.home);
        // Deliberately no registry/companion under this HOME.
        probe.select(8..24);
        probe.cx.simulate_keystrokes("ctrl-shift-p");
        draw(probe.cx);
        probe.cx.simulate_input("rewrite");
        draw(probe.cx);
        let unavailable = wait_until(probe.cx, |cx| {
            probe
                .page
                .read_with(cx, |page, cx| page.command_palette_states_for_probe(cx))
                .iter()
                .any(|(label, enabled, reason)| {
                    label == "Rewrite selection with Agent"
                        && !*enabled
                        && *reason == Some("Warp Agent is not installed")
                })
        });
        assert!(
            unavailable,
            "an uninstalled Agent disables the command with a named reason"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn an_oversized_selection_is_refused_before_any_request(cx: &mut TestAppContext) {
        let body = format!("# Note\n\n{}", "x".repeat(9000));
        let mut probe = toolbar_probe(cx, "warpnotes-probe-ai-oversize", &body);
        probe.page.update(probe.cx, |page, _| {
            page.set_ai_availability_for_probe(Availability::Ready);
        });
        probe.select(8..body.len());
        probe.cx.simulate_keystrokes("ctrl-shift-p");
        draw(probe.cx);
        probe.cx.simulate_input("rewrite");
        draw(probe.cx);
        let states = probe.page.read_with(probe.cx, |page, cx| {
            page.command_palette_states_for_probe(cx)
        });
        let (_, enabled, reason) = states
            .iter()
            .find(|(label, _, _)| label == "Rewrite selection with Agent")
            .expect("the rewrite command is listed");
        assert!(!enabled);
        assert_eq!(*reason, Some("The selection is longer than 8 KiB"));
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn leaving_notes_cancels_an_in_flight_rewrite(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-leave",
            "# Note\n\nHello **world**.\n",
        );
        let page = probe.page.clone();
        probe.page.update(probe.cx, |page, _| {
            page.set_ai_availability_for_probe(Availability::Ready);
        });
        probe.select(8..24);
        assert!(probe.cx.update(|window, cx| {
            page.update(cx, |page, cx| page.start_ai_rewrite_for_probe(window, cx))
        }));
        probe.cx.simulate_keystrokes("ctrl-,");
        probe.cx.run_until_parked();
        probe.cx.update(|window, cx| drop(window.draw(cx)));
        assert!(
            !probe
                .page
                .read_with(probe.cx, |page, _| page.ai_rewrite_in_flight_for_probe()),
            "leaving the Notes section cancels the request"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }

    #[gpui::test]
    fn a_noop_answer_is_left_unchanged_without_an_undo_claim(cx: &mut TestAppContext) {
        let mut probe = toolbar_probe(
            cx,
            "warpnotes-probe-ai-noop",
            "# Note\n\nHello **world**.\n",
        );
        let _home = HomeSwap::set(&probe.home);
        install_fake_agent(&probe.home);
        let _door = FakeAgentDoor::start(&probe.home, "Hello **world**.");
        probe.page.update(probe.cx, |page, cx| {
            page.refresh_ai_availability_for_probe(cx)
        });
        probe.select(8..24);
        probe.cx.simulate_keystrokes("ctrl-shift-p");
        draw(probe.cx);
        probe.cx.simulate_input("rewrite");
        draw(probe.cx);
        let ready = wait_until(probe.cx, |cx| {
            probe
                .page
                .read_with(cx, |page, cx| page.command_palette_states_for_probe(cx))
                .iter()
                .any(|(label, enabled, _)| label == "Rewrite selection with Agent" && *enabled)
        });
        assert!(ready);
        probe.cx.simulate_keystrokes("enter");
        draw(probe.cx);
        let noop = wait_until(probe.cx, |cx| {
            probe
                .page
                .read_with(cx, |page, _| page.notice_text_for_probe())
                .as_deref()
                == Some("Selection left unchanged")
        });
        assert!(
            noop,
            "the no-op answer says the selection was left unchanged"
        );
        assert_eq!(probe.value(), "# Note\n\nHello **world**.\n");
        assert!(
            !probe
                .page
                .read_with(probe.cx, |page, _| page.has_ai_undo_watch_for_probe()),
            "no undo step or undo claim is armed for an unchanged answer"
        );
        let _ = std::fs::remove_dir_all(&probe.home);
    }
}

fn bare_launch(store: &std::path::Path) -> Launch {
    Launch {
        store_root: Some(store.to_path_buf()),
        repo_scope: None,
        open_note: None,
        whole_store: false,
    }
}

#[gpui::test]
fn open_tabs_survive_a_relaunch(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-open-tabs-relaunch");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let note = alpha.join("note.md");
    let task = alpha.join("task.md");
    let list = alpha.join("list.md");

    let (handle, _page) = open_page(
        cx,
        Launch {
            repo_scope: Some("alpha".into()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // mixed preview (note.md) and kept (task.md, list.md) tabs, with the
    // middle tab left active
    open_three_tabs(cx);
    click(cx, "note-tab-1");
    assert_eq!(UiPrefs::load().open_tabs.len(), 3);

    let (handle2, page2) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle2.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page2.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), task.clone(), list.clone()]
    );
    assert_eq!(
        page2.read_with(cx, |page, _| page.active_tab_for_probe()),
        1
    );
    assert_eq!(
        page2.read_with(cx, |page, _| page.open_note_path()),
        Some(task.clone())
    );
    assert_eq!(
        page2.read_with(cx, |page, _| page.preview_tabs_for_probe()),
        vec![false, false, false],
        "restored tabs are all kept tabs, never previews"
    );

    // `--root` (whole_store) launches restore the strip too
    let (handle3, page3) = open_page(
        cx,
        Launch {
            whole_store: true,
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle3.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page3.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note, task, list]
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn closed_and_trashed_tabs_stay_closed_after_relaunch(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-closed-tabs-relaunch");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let task = alpha.join("task.md");
    let list = alpha.join("list.md");

    let (handle, _page) = open_page(
        cx,
        Launch {
            repo_scope: Some("alpha".into()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    open_three_tabs(cx);
    click(cx, "note-tab-close-0");
    assert_eq!(
        UiPrefs::load().open_tabs,
        vec!["projects/alpha/task.md", "projects/alpha/list.md"]
    );

    // close a non-active tab: it stays closed on relaunch
    let (handle2, page2) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle2.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page2.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![task.clone(), list.clone()]
    );

    // trashing an active open tab also removes it from the saved strip
    click(cx, "note-tab-0");
    trash_open_note(cx);
    assert_eq!(
        page2.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![list.clone()]
    );
    assert_eq!(
        UiPrefs::load().open_tabs,
        vec!["projects/alpha/list.md"],
        "trashed tab's path is dropped from the persisted strip"
    );
    let (handle3, page3) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle3.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page3.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![list]
    );

    // closing every remaining tab leaves neither tabs nor an active note
    click(cx, "note-tab-close-0");
    assert!(
        page3
            .read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    let (handle4, page4) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle4.into(), cx).into_mut();
    cx.run_until_parked();
    assert!(
        page4
            .read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    assert_eq!(page4.read_with(cx, |page, _| page.open_note_path()), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn relaunch_skips_missing_saved_tabs_and_falls_back_sensibly(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-missing-tabs-relaunch");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let note = alpha.join("note.md");
    let task = alpha.join("task.md");
    let list = alpha.join("list.md");

    let (handle, _page) = open_page(
        cx,
        Launch {
            repo_scope: Some("alpha".into()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    open_three_tabs(cx);
    click(cx, "note-tab-1");

    // the active tab's file disappears, and a hand-edited entry escapes the store
    std::fs::remove_file(&task).unwrap();
    let mut prefs = UiPrefs::load();
    prefs.open_tabs.push("../outside.md".into());
    prefs.save();

    let (handle2, page2) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle2.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page2.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![note.clone(), list.clone()]
    );
    assert_eq!(
        page2.read_with(cx, |page, _| page.active_tab_for_probe()),
        1,
        "when open_note is gone, the last surviving tab is active"
    );
    assert_eq!(
        page2.read_with(cx, |page, _| page.open_note_path()),
        Some(list.clone())
    );
    assert_eq!(
        UiPrefs::load().open_tabs,
        vec!["projects/alpha/note.md", "projects/alpha/list.md"],
        "dropped entries are pruned from prefs.open_tabs"
    );

    // and when nothing survives, no stale note opens either
    let mut prefs = UiPrefs::load();
    prefs.open_tabs = vec!["projects/alpha/task.md".into()];
    prefs.open_note = Some("projects/alpha/task.md".into());
    prefs.save();
    let (handle3, page3) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle3.into(), cx).into_mut();
    cx.run_until_parked();
    assert!(
        page3
            .read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    assert_eq!(page3.read_with(cx, |page, _| page.open_note_path()), None);
    assert!(UiPrefs::load().open_tabs.is_empty());
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn note_launch_does_not_restore_saved_tab_set(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-note-launch-tabs");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let beta = store.join("projects/beta/beta.md");
    let list = alpha.join("list.md");

    let (handle, _page) = open_page(
        cx,
        Launch {
            repo_scope: Some("alpha".into()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    open_three_tabs(cx);

    // --repo keeps its existing single-note fallback, not the saved strip
    let (handle2, page2) = open_page(
        cx,
        Launch {
            repo_scope: Some("alpha".into()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle2.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page2.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![list]
    );

    // --note opens only the requested note
    let (handle3, page3) = open_page(
        cx,
        Launch {
            open_note: Some(beta.clone()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle3.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page3.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![beta.clone()]
    );
    assert_eq!(
        page3.read_with(cx, |page, _| page.open_note_path()),
        Some(beta)
    );

    // switching store clears both open_tabs in memory and the saved list
    let other_store = home.join("other-store");
    cx.update(|window, cx| {
        page3.update(cx, |page, cx| {
            page.apply_store_path_for_probe(other_store.clone(), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(
        page3
            .read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    assert!(UiPrefs::load().open_tabs.is_empty());
    assert_eq!(UiPrefs::load().open_note, None);

    // the old store opened bare does not resurrect the cleared strip either
    let (handle4, page4) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle4.into(), cx).into_mut();
    cx.run_until_parked();
    assert!(
        page4
            .read_with(cx, |page, _| page.tab_paths_for_probe())
            .is_empty()
    );
    assert_eq!(page4.read_with(cx, |page, _| page.open_note_path()), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn renaming_an_open_tab_updates_the_saved_tab_strip(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-rename-open-tab");
    let store = home.join("notes");
    let alpha = store.join("projects/alpha");
    let note = alpha.join("note.md");
    let renamed = alpha.join("renamed-note.md");

    let (handle, page) = open_page(
        cx,
        Launch {
            repo_scope: Some("alpha".into()),
            ..bare_launch(&store)
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    open_three_tabs(cx);
    click(cx, "note-tab-0");
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.rename_through_prompt_for_probe(note.clone(), "renamed-note", window, cx);
        });
    });
    cx.run_until_parked();
    assert!(renamed.is_file());
    assert!(
        UiPrefs::load()
            .open_tabs
            .contains(&"projects/alpha/renamed-note.md".to_string())
    );
    assert!(
        !UiPrefs::load()
            .open_tabs
            .contains(&"projects/alpha/note.md".to_string())
    );

    let (handle2, page2) = open_page(cx, bare_launch(&store));
    let cx = VisualTestContext::from_window(handle2.into(), cx).into_mut();
    cx.run_until_parked();
    assert_eq!(
        page2.read_with(cx, |page, _| page.tab_paths_for_probe()),
        vec![
            renamed.clone(),
            alpha.join("task.md"),
            alpha.join("list.md")
        ]
    );
    assert_eq!(
        page2.read_with(cx, |page, _| page.open_note_path()),
        Some(renamed)
    );
    let _ = std::fs::remove_dir_all(&home);
}

// ---- asset rows and preview -----------------------------------------------

/// An expanded assets folder's visible rows from the probe: path names and
/// kinds in draw order.
fn visible_kinds(
    cx: &mut VisualTestContext,
    page: &gpui::Entity<NotesPage>,
) -> Vec<(String, &'static str)> {
    page.read_with(cx, |page, _| {
        page.drawn_row_kinds_for_probe()
            .into_iter()
            .map(|(path, kind)| {
                (
                    path.file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    kind,
                )
            })
            .collect()
    })
}

/// A seeded repo-scoped window with `assets/shot.png`, `assets/pic.jpg`, a
/// nested note, a markdown note inside assets, an asset-only folder and
/// unsupported files.
fn asset_store(prefix: &str) -> (PathBuf, PathBuf) {
    let home = temp_home(prefix);
    let alpha = home.join("notes/projects/alpha");
    let assets = alpha.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("shot.png"), PNG_BYTES).unwrap();
    std::fs::write(assets.join("pic.jpg"), b"\xff\xd8\xff\xe0not-really-a-jpeg").unwrap();
    std::fs::write(assets.join("inner.md"), "# Inner\n\n#tag\n").unwrap();
    std::fs::write(assets.join("skip.txt"), "ignored").unwrap();
    let only_assets = alpha.join("only-assets");
    std::fs::create_dir_all(&only_assets).unwrap();
    std::fs::write(only_assets.join("diagram.png"), PNG_BYTES).unwrap();
    std::fs::write(alpha.join("README"), "ignored").unwrap();
    std::fs::create_dir_all(alpha.join("sub")).unwrap();
    std::fs::write(alpha.join("sub/child.md"), "# Child\n").unwrap();
    (home, alpha)
}

#[gpui::test]
fn assets_are_listed_without_becoming_notes(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let (home, alpha) = asset_store("warpnotes-probe-assets-list");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    // expand the assets folder; its children draw notes first, assets last
    click(cx, "note-item-assets");
    draw(cx);
    // expand the asset-only folder so its asset row is drawn before filtering
    click(cx, "note-item-only-assets");
    draw(cx);
    assert!(
        bounds(cx, "note-item-diagram.png").is_some(),
        "the asset-only folder shows its asset row"
    );
    assert!(
        bounds(cx, "note-item-shot.png").is_some(),
        "asset row draws"
    );
    assert!(
        bounds(cx, "note-item-pic.jpg").is_some(),
        "jpg asset row draws"
    );
    assert!(
        bounds(cx, "note-item-inner.md").is_some(),
        "nested note draws"
    );
    assert!(
        bounds(cx, "note-item-skip.txt").is_none(),
        "unsupported files stay out of the tree"
    );
    let kinds = visible_kinds(cx, &page);
    let position = |name: &str| {
        kinds
            .iter()
            .position(|(candidate, _)| candidate == name)
            .unwrap_or_else(|| panic!("{name} is not in the visible rows: {kinds:?}"))
    };
    assert_eq!(
        kinds[position("inner.md")].1,
        "note",
        "the markdown note inside assets is a note"
    );
    assert_eq!(kinds[position("pic.jpg")].1, "asset");
    assert_eq!(kinds[position("shot.png")].1, "asset");
    assert!(
        position("inner.md") < position("pic.jpg") && position("pic.jpg") < position("shot.png"),
        "notes lead and assets follow in name order: {kinds:?}"
    );

    // the folder band counts every non-folder entry; the head counts notes only
    assert_eq!(
        page.read_with(cx, |page, _| page.band_count_for_probe("assets")),
        Some(3),
        "assets folder band counts inner.md + pic.jpg + shot.png"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.band_count_for_probe("sub")),
        Some(1)
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.list_summary_for_probe()),
        "5 notes · 0 pinned",
        "seed notes (3) + child.md + inner.md, assets excluded"
    );

    // note-only surfaces never see the assets
    let shot = alpha.join("assets/shot.png");
    let pic = alpha.join("assets/pic.jpg");
    let (paths, membership) = page.read_with(cx, |page, _| {
        (
            page.note_paths_for_probe(),
            page.note_membership_for_probe(),
        )
    });
    assert!(
        !paths.contains(&shot) && !paths.contains(&pic),
        "asset paths are not note paths: {paths:?}"
    );
    assert!(
        !membership.contains(&shot) && !membership.contains(&pic),
        "asset paths are not note membership"
    );
    assert!(
        membership.contains(&alpha.join("assets/inner.md")),
        "the note inside assets stays a note"
    );

    // pinning an asset path directly still leaves it out of the pinned rows
    page.update(cx, |page, cx| {
        page.set_pinned_for_probe(vec!["projects/alpha/assets/shot.png".to_string()]);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        page.read_with(cx, |page, _| page.pinned_rows_for_probe())
            .is_empty(),
        "an asset is never a pinned row"
    );
    page.update(cx, |page, cx| {
        page.set_pinned_for_probe(Vec::new());
        cx.notify();
    });

    // quick open lists notes only
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let palette = page.read_with(cx, |page, cx| page.palette_rows_for_probe(cx));
    assert!(
        !palette.contains(&shot) && !palette.contains(&pic),
        "quick open never lists assets: {palette:?}"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // clicking an asset row opens the preview but leaves the open note/tabs alone
    click(cx, "note-item-note.md");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    let open_before = page.read_with(cx, |page, _| page.open_note_path());
    let tabs_before = page.read_with(cx, |page, _| page.tab_paths_for_probe());
    assert!(open_before.is_some(), "the note row opened a note");
    click(cx, "note-item-shot.png");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        page.read_with(cx, |page, _| page.asset_preview_path_for_probe()),
        Some(shot.clone()),
        "clicking the asset opens its preview"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        open_before,
        "opening the preview leaves the open note where it was"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tab_paths_for_probe()),
        tabs_before,
        "opening the preview does not add or switch a tab"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        page.read_with(cx, |page, _| page.asset_preview_path_for_probe())
            .is_none(),
        "Escape closes the preview"
    );

    // a tag filter hides every asset and prunes an asset-only folder
    draw(cx);
    assert!(
        bounds(cx, "notes-tag-chip-tag").is_some(),
        "the tagged note's tag chip draws"
    );
    click(cx, "notes-tag-chip-tag");
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tag_filter_for_probe()),
        Some("tag".to_string())
    );
    for hidden in [
        "note-item-shot.png",
        "note-item-pic.jpg",
        "note-item-diagram.png",
        "note-item-only-assets",
    ] {
        assert!(
            bounds(cx, hidden).is_none(),
            "the tag filter hides {hidden}"
        );
    }
    assert!(
        bounds(cx, "note-item-inner.md").is_some(),
        "the tagged note stays under its chip"
    );
    click(cx, "notes-tag-chip-all");
    draw(cx);
    assert!(
        bounds(cx, "note-item-shot.png").is_some(),
        "clearing the tag filter brings the asset rows back"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn asset_preview_copies_and_closes(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let (home, alpha) = asset_store("warpnotes-probe-asset-preview");
    let corrupt = alpha.join("assets/bad.png");
    std::fs::write(&corrupt, b"not a png at all").unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);

    let shot = alpha.join("assets/shot.png");
    click(cx, "note-item-assets");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "note-item-bad.png").is_some(),
        "the corrupt png row is still listed by extension"
    );

    // click opens the card with the filename, relative path and preview image
    click(cx, "note-item-shot.png");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.asset_preview_path_for_probe()),
        Some(shot.clone())
    );
    assert!(
        bounds(cx, "asset-preview").is_some(),
        "the preview card draws"
    );
    assert!(bounds(cx, "asset-preview-name").is_some(), "filename draws");
    assert!(
        bounds(cx, "asset-preview-path").is_some(),
        "relative path draws"
    );
    assert!(
        bounds(cx, "asset-preview-image").is_some(),
        "the read-only image preview draws"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        None,
        "the preview never opens a note"
    );

    // a modal card owns the screen: a global chord does nothing behind it
    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "note-create-form").is_none(),
        "Ctrl+N does not run behind the preview card"
    );

    // Copy image writes the file's bytes and inferred format
    click(cx, "asset-preview-copy-image");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy image writes the clipboard");
    assert_eq!(item.entries.len(), 1, "one image entry: {item:?}");
    match &item.entries[0] {
        gpui::ClipboardEntry::Image(image) => {
            assert_eq!(image.bytes, PNG_BYTES, "the source file's own bytes");
            assert_eq!(image.format, gpui::ImageFormat::Png);
        }
        other => panic!("expected an image entry, got {other:?}"),
    }
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("copied image")
    );
    assert!(
        bounds(cx, "asset-preview").is_some(),
        "a copy keeps the card open"
    );

    // Copy as Markdown uses the store-relative slash path
    click(cx, "asset-preview-copy-markdown");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as Markdown writes the clipboard");
    match &item.entries[0] {
        gpui::ClipboardEntry::String(text) => {
            assert_eq!(
                text.text.to_string(),
                "![shot](projects/alpha/assets/shot.png)"
            );
        }
        other => panic!("expected a string entry, got {other:?}"),
    }
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("copied as Markdown")
    );
    assert!(bounds(cx, "asset-preview").is_some());

    // Copy path reuses the store-relative path copy
    click(cx, "asset-preview-copy-path");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy path writes the clipboard");
    match &item.entries[0] {
        gpui::ClipboardEntry::String(text) => {
            assert_eq!(text.text.to_string(), "projects/alpha/assets/shot.png");
        }
        other => panic!("expected a string entry, got {other:?}"),
    }
    assert_eq!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .as_deref(),
        Some("copied projects/alpha/assets/shot.png")
    );

    // Escape closes and restores the list focus; Enter on the cursor reopens it
    let tree_focus = page.read_with(cx, |page, _| page.tree_focus_handle());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview").is_none(),
        "Escape closes the card"
    );
    assert!(
        cx.update(|window, _| tree_focus.is_focused(window)),
        "Escape restores list focus"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(shot.clone()),
        "the asset row stays the tree cursor"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview").is_some(),
        "Enter on the asset cursor opens the preview"
    );

    // the Close button closes and restores focus
    click(cx, "asset-preview-close");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview").is_none(),
        "Close closes the card"
    );
    assert!(
        cx.update(|window, _| tree_focus.is_focused(window)),
        "Close restores list focus"
    );

    // a scrim click closes too
    click(cx, "note-item-shot.png");
    cx.run_until_parked();
    draw(cx);
    cx.simulate_click(Point::new(px(20.), px(20.)), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview").is_none(),
        "a scrim click closes the card"
    );
    assert!(
        cx.update(|window, _| tree_focus.is_focused(window)),
        "the scrim close restores list focus"
    );

    // a removed file still opens a card, with an explanatory message
    std::fs::remove_file(&shot).unwrap();
    click(cx, "note-item-shot.png");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview").is_some(),
        "the missing file's card still draws"
    );
    assert!(
        bounds(cx, "asset-preview-error").is_some(),
        "the card explains the read failure"
    );
    assert!(
        page.read_with(cx, |page, _| page.asset_preview_error_for_probe())
            .is_some(),
        "the probe reports the preview error"
    );
    assert!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .is_some(),
        "a missing file raises an error toast"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        None,
        "the failed preview still never opens a note"
    );

    // a failing Copy image toasts an error and keeps the card open
    click(cx, "asset-preview-copy-image");
    cx.run_until_parked();
    draw(cx);
    let copy_error = page.read_with(cx, |page, _| page.notice_text_for_probe());
    assert!(
        copy_error
            .as_deref()
            .is_some_and(|text| text.contains("image copy failed")),
        "a failed image copy raises an error toast: {copy_error:?}"
    );
    assert!(
        bounds(cx, "asset-preview").is_some(),
        "a failed copy keeps the card open"
    );
    assert!(
        bounds(cx, "asset-preview-error").is_some(),
        "a failed copy leaves the preview message in place"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);

    // corrupt bytes explain themselves rather than panicking
    click(cx, "note-item-bad.png");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview-error").is_some(),
        "corrupt bytes show an in-card message"
    );
    assert!(
        page.read_with(cx, |page, _| page.asset_preview_error_for_probe())
            .as_deref()
            .is_some_and(|message| message.contains("decode")),
        "the message names the decode failure"
    );
    assert_eq!(page.read_with(cx, |page, _| page.open_note_path()), None);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);

    // a corrupt non-PNG asset (seeded invalid JPEG) also fails the decode check
    click(cx, "note-item-pic.jpg");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "asset-preview-error").is_some(),
        "a corrupt JPEG shows an in-card message"
    );
    assert!(
        page.read_with(cx, |page, _| page.asset_preview_error_for_probe())
            .as_deref()
            .is_some_and(|message| message.contains("decode")),
        "a corrupt JPEG reports a decode failure"
    );
    assert!(
        page.read_with(cx, |page, _| page.notice_text_for_probe())
            .is_some(),
        "a corrupt JPEG raises an error toast"
    );
    assert_eq!(
        page.read_with(cx, |page, _| page.open_note_path()),
        None,
        "a corrupt JPEG still never opens a note"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn asset_preview_shows_full_image_on_first_open_and_encodes_markdown_names(
    cx: &mut TestAppContext,
) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let home = temp_home("warpnotes-probe-asset-preview-first-open");
    let alpha = home.join("notes/projects/alpha");
    let assets = alpha.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    let parens = assets.join("Screenshot (1) #2.png");
    std::fs::write(&parens, PREVIEW_PNG_BYTES).unwrap();
    let logo = assets.join("logo.svg");
    std::fs::write(
        &logo,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="120" height="80" fill="#d2691e"/></svg>"##,
    )
    .unwrap();
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    click(cx, "note-item-assets");

    // A filename with parentheses and a hash still draws as an image on the
    // very first frame the card is open, at its full 60px height.
    click_str(cx, "note-item-Screenshot (1) #2.png");
    assert_eq!(
        page.read_with(cx, |page, _| page.asset_preview_path_for_probe()),
        Some(parens.clone()),
        "the parenthesised asset opens its preview"
    );
    let preview_error = page.read_with(cx, |page, _| page.asset_preview_error_for_probe());
    assert!(
        preview_error.is_none() && bounds(cx, "asset-preview-error").is_none(),
        "the parenthesised asset is not a preview error: {preview_error:?}"
    );
    let first_open =
        bounds(cx, "asset-preview-image").expect("the preview image draws on first open");
    assert!(
        first_open.size.height >= px(40.),
        "the first open shows the full 60px preview, not a pre-decode strip: {first_open:?}"
    );
    click(cx, "asset-preview-copy-markdown");
    let item = cx
        .update(|_, cx| cx.read_from_clipboard())
        .expect("Copy as Markdown writes the clipboard");
    match &item.entries[0] {
        gpui::ClipboardEntry::String(text) => {
            assert_eq!(
                text.text.to_string(),
                "![Screenshot (1) #2](projects/alpha/assets/Screenshot%20%281%29%20%232.png)",
                "the Markdown destination encodes spaces, parentheses and hash"
            );
        }
        other => panic!("expected a string entry, got {other:?}"),
    }
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // An SVG preview's height is known on the first open too.
    click_str(cx, "note-item-logo.svg");
    assert_eq!(
        page.read_with(cx, |page, _| page.asset_preview_path_for_probe()),
        Some(logo),
        "the SVG asset opens its preview"
    );
    let svg_open = bounds(cx, "asset-preview-image").expect("the SVG preview image draws");
    assert!(
        svg_open.size.height >= px(60.),
        "the SVG's full 80px height shows on first open, not a strip: {svg_open:?}"
    );
    assert!(bounds(cx, "asset-preview-error").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[gpui::test]
fn asset_rows_offer_only_asset_verbs(cx: &mut TestAppContext) {
    let _guard = hold_home();
    cx.update(gpui_kit::init);
    cx.update(theme::apply_kit_theme);
    let (home, alpha) = asset_store("warpnotes-probe-asset-verbs");
    let shot = alpha.join("assets/shot.png");
    let (handle, page) = open_page(
        cx,
        Launch {
            store_root: Some(home.join("notes")),
            repo_scope: Some("alpha".into()),
            open_note: None,
            whole_store: false,
        },
    );
    let cx = VisualTestContext::from_window(handle.into(), cx).into_mut();
    cx.run_until_parked();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| drop(window.draw(cx)));
            cx.run_until_parked();
        }
    };
    draw(cx);
    click(cx, "note-item-assets");
    cx.run_until_parked();
    draw(cx);

    // right-click opens the asset menu with only the asset verbs
    right_click(cx, "note-item-shot.png");
    cx.run_until_parked();
    draw(cx);
    assert!(bounds(cx, "notes-row-menu").is_some(), "the row menu opens");
    for present in [
        "notes-menu-open",
        "notes-menu-copy-image",
        "notes-menu-copy-markdown",
        "notes-menu-copy-path",
        "notes-menu-open-folder",
    ] {
        assert!(
            bounds(cx, present).is_some(),
            "the asset menu offers {present}"
        );
    }
    for absent in [
        "notes-menu-open-tab",
        "notes-menu-rename",
        "notes-menu-duplicate",
        "notes-menu-move",
        "notes-menu-new-note",
        "notes-menu-new-from-template",
        "notes-menu-todays-note",
        "notes-menu-new-folder",
        "notes-menu-pin",
        "notes-menu-trash",
        "notes-menu-trash-dialog",
    ] {
        assert!(
            bounds(cx, absent).is_none(),
            "the asset menu omits note-only verb {absent}"
        );
    }
    cx.simulate_click(Point::new(px(900.), px(600.)), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    assert!(bounds(cx, "notes-row-menu").is_none());

    // click the asset so the cursor is on its row, then Escape back to the list
    click(cx, "note-item-shot.png");
    cx.run_until_parked();
    draw(cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        page.read_with(cx, |page, _| page.tree_cursor_for_probe()),
        Some(shot.clone()),
        "the asset row is the cursor"
    );

    // Shift+F10 opens the same asset menu on the asset cursor
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    draw(cx);
    assert!(
        bounds(cx, "notes-row-menu").is_some(),
        "Shift+F10 opens the asset row menu"
    );
    assert!(bounds(cx, "notes-menu-copy-image").is_some());
    assert!(bounds(cx, "notes-menu-rename").is_none());
    cx.simulate_click(Point::new(px(900.), px(600.)), Modifiers::default());
    cx.run_until_parked();
    draw(cx);

    // F2, Delete/Backspace and Ctrl+D are no-ops on an asset cursor
    let asset_entries = || {
        let mut names: Vec<String> = std::fs::read_dir(alpha.join("assets"))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    };
    let entries_before = asset_entries();
    for key in ["f2", "delete", "backspace", "ctrl-d"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        draw(cx);
        assert!(
            bounds(cx, "notes-prompt-card").is_none(),
            "{key} does not open the rename prompt over an asset"
        );
        assert!(shot.is_file(), "{key} leaves the asset file on disk");
        assert_eq!(
            page.read_with(cx, |page, _| page.open_note_path()),
            None,
            "{key} does not open a note"
        );
        assert_eq!(
            asset_entries(),
            entries_before,
            "{key} leaves the assets folder listing unchanged"
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}
