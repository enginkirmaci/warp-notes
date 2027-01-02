//! The small modal surfaces: the rename/new-folder prompt, the row and tab
//! menus, the shortcut sheet, and the focus hand-back they share.

use crate::notes_store as notes_core;
use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{
    App, Context, FontWeight, MouseButton, Pixels, SharedString, Window, anchored, div, point, px,
};
use std::path::{Path, PathBuf};
use warpui_kit_core::shell;
use warpui_kit_core::tooltip::tooltip_text;

use super::templates::TemplateMenu;
use super::tree::ListScope;
use super::{NotesPage, NoticeKind, Section, shortcut_groups};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromptKind {
    Rename,
    NewFolder,
}

#[derive(Clone)]
pub(super) struct PromptState {
    pub(super) kind: PromptKind,
    pub(super) target: PathBuf,
}

#[derive(Clone)]
pub(super) struct RowMenu {
    pub(super) path: PathBuf,
    pub(super) is_folder: bool,
    pub(super) is_asset: bool,
    pub(super) x: f32,
    pub(super) y: f32,
}

/// The tab strip's right-click menu, anchored at the pointer on one tab.
#[derive(Clone, Copy)]
pub(super) struct TabMenu {
    pub(super) index: usize,
    pub(super) x: f32,
    pub(super) y: f32,
}

/// The tree group: cursor moves, file actions and the list toggle.
pub(super) const TREE_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Shift+E", "Focus the tree"),
    ("Up / Down", "Move the tree cursor"),
    ("Home / End", "First / last row"),
    ("Left / Right", "Collapse / expand"),
    ("Tab", "Focus the editor"),
    ("Enter", "Open the selected entry"),
    ("F2", "Rename"),
    ("Delete / Backspace", "Move to Trash"),
    ("Ctrl+D", "Duplicate"),
    ("Shift+F10", "Row actions menu"),
    ("Ctrl+N", "New note"),
    ("Alt+T", "Focus the tag chips"),
    ("Alt+S", "Switch the tree's order"),
    ("Ctrl+\\", "Toggle the list"),
];

/// The editor group: quick open, tabs and history, search, and the note
/// itself. The editor keeps `Tab`/`Shift+Tab` for indent/outdent, so the way
/// back to the tree is `Ctrl+Shift+E`. `Ctrl+Shift+K` is the search chord
/// that works with the caret in a note: the editor's own key context binds
/// `Ctrl+K` to InsertLink, and a binding wins over the page's key handler, so
/// the plain chord cannot reach the search field from there.
pub(super) const EDITOR_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+P", "Quick open"),
    ("Ctrl+Shift+P", "Command palette"),
    ("Ctrl+Shift+K", "Search notes"),
    ("Ctrl+Shift+F", "Full search results"),
    ("Ctrl+Shift+B", "Outline and links"),
    ("Ctrl+F", "Find in note"),
    ("Ctrl+S", "Save now"),
    ("Ctrl+W", "Close the active tab"),
    ("Ctrl+Shift+T", "Reopen the last closed tab"),
    ("Ctrl+Tab", "Next tab"),
    ("Ctrl+Shift+Tab", "Previous tab"),
    ("Ctrl+1…9", "Jump to a tab"),
    ("Alt+Left / Right", "Back / forward"),
    ("Ctrl+,", "Settings"),
    ("Esc", "Close the open layer"),
    ("? / Ctrl+/", "This cheat sheet"),
];

/// The editor's own keys, live in the note: the markdown shortcuts the kit
/// binds in the editor's key context, plus the indent pair. The sheet lists
/// them here because they are the map a writer reaches for, and because the
/// plain `Ctrl+K` row above is taken by InsertLink — a sheet that hid them
/// would tell the user the wrong story about the keys they just pressed.
pub(super) const WRITING_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+B", "Bold"),
    ("Ctrl+I", "Italic"),
    ("Ctrl+K", "Insert link"),
    ("Ctrl+L", "Toggle task"),
    ("Ctrl+D", "Delete line"),
    ("Ctrl+Shift+Z", "Redo"),
    ("Tab / Shift+Tab", "Indent / outdent"),
];

pub(super) fn menu_item(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    keycap: Option<&'static str>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    menu_button(id, label, keycap, false, on_click)
}

pub(super) fn menu_item_danger(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    keycap: Option<&'static str>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    menu_button(id, label, keycap, true, on_click)
}

/// One row of the row/tab menus: the kit's `controls::menu_row`, so the row
/// takes the family's 32 height, its 3 padding and its truncating label
/// instead of an app-side copy. The row's `id` is the element selector and
/// its keycap carries the kit's `menu-key-<keys>` tag.
pub(super) fn menu_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    keycap: Option<&'static str>,
    danger: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    warpui_kit_core::controls::menu_row(
        id,
        label,
        keycap.map(SharedString::from),
        danger,
        theme::font_body(),
        on_click,
    )
}

/// The count's noun: "1 note", "7 notes".
pub(super) fn note_word(count: usize) -> &'static str {
    if count == 1 { "note" } else { "notes" }
}

impl PromptKind {
    fn title(self) -> &'static str {
        match self {
            PromptKind::Rename => "Rename",
            PromptKind::NewFolder => "New folder",
        }
    }

    fn confirm(self) -> &'static str {
        match self {
            PromptKind::Rename => "Rename",
            PromptKind::NewFolder => "Create folder",
        }
    }
}

impl NotesPage {
    pub(super) fn open_row_menu(
        &mut self,
        path: PathBuf,
        is_folder: bool,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let is_asset = !is_folder && notes_core::is_asset_path(&path);
        self.row_menu = Some(RowMenu {
            path,
            is_folder,
            is_asset,
            x: at.x.as_f32(),
            y: at.y.as_f32(),
        });
        self.template_menu = None;
        self.create_menu = None;
        self.tab_menu = None;
        self.prompt = None;
        self.refresh_ai_availability(cx);
        cx.notify();
    }

    /// A right-click on a tab opens its menu where the pointer is. The tab
    /// itself is not activated: the menu acts on the tab under the pointer.
    pub(super) fn open_tab_menu(
        &mut self,
        index: usize,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if index >= self.open_tabs.len() {
            return;
        }
        self.tab_menu = Some(TabMenu {
            index,
            x: at.x.as_f32(),
            y: at.y.as_f32(),
        });
        self.row_menu = None;
        cx.notify();
    }

    pub(super) fn start_prompt(
        &mut self,
        kind: PromptKind,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefill = match kind {
            PromptKind::Rename => {
                if target.is_dir() {
                    target
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default()
                } else {
                    target
                        .file_stem()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_default()
                }
            }
            PromptKind::NewFolder => String::new(),
        };
        self.prompt_input.update(cx, |field, cx| {
            field.set_value(prefill, window, cx);
            // a single-line field parks the caret at the end of a value it is
            // given, so typing would append to the name being renamed
            // ("Welcome" + "Readme" = "WelcomeReadme"): select it, the way a
            // rename field is expected to arrive
            field.select_all(window, cx);
            field.focus(window, cx);
        });
        self.prompt = Some(PromptState { kind, target });
        self.row_menu = None;
        self.search_results_open = false;
        cx.notify();
    }

    pub(super) fn confirm_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let scope = self.notes_root();
        let value = self.prompt_input.read(cx).value().trim().to_string();
        let outcome = match prompt.kind {
            PromptKind::Rename => {
                notes_core::rename_entry(&scope, &prompt.target, &value).map(|new| (new, None))
            }
            PromptKind::NewFolder => {
                let parent = if prompt.target.is_dir() {
                    prompt.target.clone()
                } else {
                    prompt
                        .target
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| scope.clone())
                };
                notes_core::create_folder(&scope, &parent, &value).map(|new| (new, Some(parent)))
            }
        };
        match outcome {
            Ok((new_path, new_parent)) => {
                self.prompt = None;
                self.restore_focus(window, cx);
                // a prompt here renames or creates: a created folder is
                // revealed under its parent, and a rename moves the open path
                if prompt.kind == PromptKind::NewFolder {
                    if let Some(parent) = new_parent {
                        self.expanded.insert(parent);
                        self.remember_expanded();
                    }
                    // one re-walk: the row has to appear under a folder that
                    // may still be collapsed
                    self.refresh_tree(&scope, cx);
                    self.notice(cx, NoticeKind::Info, "folder created");
                } else {
                    // a rename's own re-walk: `after_path_change` follows every
                    // path it touches (tabs, pins, prefs) and then refreshes the
                    // tree exactly once, so the rename does not pay for a second
                    // `load_tree` on this frame
                    self.after_path_change(&prompt.target, &new_path, window, cx);
                    // the old path is gone: the new one's kind is the entry's,
                    // and a folder may be named `x.md`
                    self.rename_pending =
                        Some(if new_path.is_dir() { "folder" } else { "note" }.to_string());
                    // The link pass runs after the path is adopted: the open
                    // note's buffer must be written through its *new* path, or
                    // a rename of the open note would resurrect the old file.
                    // Its disk half walks the whole scope on the background
                    // executor and reports the rename's toast when it lands.
                    let _ =
                        self.rewrite_links_in_scope(&scope, &prompt.target, &new_path, window, cx);
                }
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &err.to_string()),
        }
        cx.notify();
    }

    pub(super) fn render_row_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: RowMenu,
    ) -> gpui::AnyElement {
        if menu.is_asset {
            return self.render_asset_row_menu(cx, menu);
        }
        // anchored measures the card and snaps it inside the window, so a
        // menu opened near the bottom edge moves up instead of running past it
        let at = point(px(menu.x), px(menu.y));
        let path = menu.path.clone();
        let is_folder = menu.is_folder;
        let pinned = self.is_pinned(&path);
        // The tree's row keys belong to the All scope: the pinned list is a
        // flat list with no cursor and answers none of them, so its menu
        // prints no keycaps.
        let keycaps = self.list_scope == ListScope::All;
        let (rewrite_ok, rewrite_reason) = match self.rewrite_selection_state(cx) {
            Ok(()) => (true, ""),
            Err(reason) => (false, reason),
        };
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-row-menu")
            .debug_selector(|| "notes-row-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-menu-open",
                "Open",
                keycaps.then_some("Enter"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.open_tree_entry(path.clone(), is_folder, window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-open-tab",
                "Open in new tab",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.tree_cursor = Some(path.clone());
                        this.open_note_new_tab(path.clone(), window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-open-folder",
                "Open folder",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.open_entry_folder(&path, is_folder, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-rename",
                "Rename…",
                keycaps.then_some("F2"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.start_prompt(PromptKind::Rename, path.clone(), window, cx);
                    }
                }),
            ))
            .when(!is_folder, |card| {
                card.child(menu_item(
                    "notes-menu-duplicate",
                    "Duplicate",
                    keycaps.then_some("Ctrl+D"),
                    cx.listener({
                        let path = path.clone();
                        move |this, _, window, cx| {
                            this.row_menu = None;
                            this.duplicate_path(path.clone(), window, cx);
                        }
                    }),
                ))
            })
            .child(menu_item(
                "notes-menu-move",
                "Move to folder…",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.open_folder_picker(path.clone(), window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-new-note",
                "New note here",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.new_note_here(path.clone(), window, cx);
                    }
                }),
            ))
            // the picker is always offered: a store with no templates gets a
            // card that says where they live, which is how a user finds out
            .child(menu_item(
                "notes-menu-new-from-template",
                "New from template…",
                None,
                cx.listener(|this, _, _, cx| {
                    // the picker stands where this menu stood; the two never
                    // draw together
                    this.template_menu = this.row_menu.as_ref().map(|menu| TemplateMenu {
                        x: menu.x,
                        y: menu.y,
                    });
                    this.row_menu = None;
                    cx.notify();
                }),
            ))
            .child(menu_item(
                "notes-menu-todays-note",
                "Today's note",
                None,
                cx.listener(|this, _, window, cx| {
                    this.open_todays_note(window, cx);
                }),
            ))
            .child(menu_item(
                "notes-menu-new-folder",
                "New folder…",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        let target = if is_folder {
                            path.clone()
                        } else {
                            path.parent().map(Path::to_path_buf).unwrap_or(path.clone())
                        };
                        this.start_prompt(PromptKind::NewFolder, target, window, cx);
                    }
                }),
            ))
            .child(div().h(px(1.)).my_1().bg(theme::hairline()))
            .child(menu_item(
                "notes-menu-copy-path",
                "Copy path",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.copy_entry_path(&path, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-pin",
                if pinned { "Unpin note" } else { "Pin note" },
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.toggle_pin(&path, cx);
                    }
                }),
            ))
            // the head's verbs menu opens this card for the open note, so the
            // two export rows live here rather than in a second popover; a
            // tree row that is not open has no live buffer to copy
            .when(
                !is_folder && self.open_note.as_ref() == Some(&path),
                |card| {
                    let rewrite_row = if rewrite_ok {
                        menu_item(
                            "notes-menu-rewrite-selection",
                            "Rewrite selection with Agent",
                            None,
                            cx.listener(|this, _, window, cx| {
                                if this.rewrite_selection_state(cx).is_err() {
                                    return;
                                }
                                this.row_menu = None;
                                this.start_rewrite_selection(window, cx);
                            }),
                        )
                    } else {
                        disabled_menu_row(
                            "notes-menu-rewrite-selection-disabled",
                            "Rewrite selection with Agent",
                            rewrite_reason,
                        )
                    };
                    card.child(rewrite_row)
                        .child(menu_item(
                            "notes-menu-copy-markdown",
                            "Copy as Markdown",
                            None,
                            cx.listener(|this, _, _, cx| {
                                this.row_menu = None;
                                this.copy_open_note(false, cx);
                            }),
                        ))
                        .child(menu_item(
                            "notes-menu-copy-html",
                            "Copy as HTML",
                            None,
                            cx.listener(|this, _, _, cx| {
                                this.row_menu = None;
                                this.copy_open_note(true, cx);
                            }),
                        ))
                },
            )
            .child(menu_item(
                "notes-menu-trash-dialog",
                "Trash…",
                None,
                cx.listener(|this, _, window, cx| {
                    this.open_trash_dialog(window, cx);
                }),
            ))
            .child(menu_item_danger(
                "notes-menu-trash",
                "Move to Trash",
                keycaps.then_some("Delete"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.row_menu = None;
                        this.trash_path(path.clone(), window, cx);
                    }
                }),
            ));
        div()
            .id("notes-row-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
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

    /// An asset row's menu: only the read-only asset verbs, never a note verb.
    /// Right-click and Shift+F10 both land here through the same `RowMenu`.
    pub(super) fn render_asset_row_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: RowMenu,
    ) -> gpui::AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let path = menu.path.clone();
        let keycaps = self.list_scope == ListScope::All;
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-row-menu")
            .debug_selector(|| "notes-row-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-menu-open",
                "Open",
                keycaps.then_some("Enter"),
                cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| {
                        this.open_tree_entry(path.clone(), false, window, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-copy-image",
                "Copy image",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.copy_asset_image(&path, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-copy-markdown",
                "Copy as Markdown",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.copy_asset_markdown(&path, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-copy-path",
                "Copy path",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.copy_entry_path(&path, cx);
                    }
                }),
            ))
            .child(menu_item(
                "notes-menu-open-folder",
                "Open folder",
                None,
                cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| {
                        this.row_menu = None;
                        this.open_entry_folder(&path, false, cx);
                    }
                }),
            ));
        div()
            .id("notes-row-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.row_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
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

    /// The tab strip's right-click menu: same popover card and scrim as the
    /// tree row menu, anchored where the pointer opened it.
    pub(super) fn render_tab_menu(
        &self,
        cx: &mut Context<Self>,
        menu: TabMenu,
    ) -> gpui::AnyElement {
        // anchored measures the card and snaps it inside the window, so a tab
        // menu never runs off an edge of a narrow window
        let at = point(px(menu.x), px(menu.y));
        let index = menu.index;
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-tab-menu")
            .debug_selector(|| "notes-tab-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-tab-menu-close",
                "Close",
                Some("Ctrl+W"),
                cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_tab(index, window, cx);
                }),
            ))
            .child(menu_item(
                "notes-tab-menu-close-others",
                "Close other tabs",
                None,
                cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_other_tabs(index, window, cx);
                }),
            ))
            .child(menu_item(
                "notes-tab-menu-close-right",
                "Close tabs to the right",
                None,
                cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    this.close_tabs_to_the_right(index, window, cx);
                }),
            ));
        div()
            .id("notes-tab-menu-scrim")
            .debug_selector(|| "notes-tab-menu-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.tab_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.tab_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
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

    pub(super) fn render_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        prompt: PromptState,
    ) -> gpui::AnyElement {
        let kind = prompt.kind;
        let hint = match kind {
            PromptKind::Rename => "The name becomes the file name. Notes keep their .md extension.",
            PromptKind::NewFolder => "The folder is created under the selected folder.",
        };
        let card = shell::dialog_card()
            .id("notes-prompt-card")
            .debug_selector(|| "notes-prompt-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PROMPT_WIDTH))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    this.confirm_prompt(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" {
                    this.prompt = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(shell::dialog_header(
                kind.title(),
                warpui_kit_core::controls::quiet_close("notes-prompt-close-btn", "Close prompt")
                    .debug_selector(|| "notes-prompt-close".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.prompt = None;
                        this.restore_focus(window, cx);
                        cx.notify();
                    })),
            ))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(theme::font_meta()))
                            .text_color(theme::text_muted())
                            .child(hint),
                    )
                    .child(warpui_kit_core::field::text(
                        "notes-prompt-input",
                        &self.prompt_input,
                        window,
                        cx,
                    )),
            )
            .child(shell::dialog_footer(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        div()
                            .id("notes-prompt-cancel")
                            .debug_selector(|| "notes-prompt-cancel".into())
                            .a11y_button("Cancel")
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
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt = None;
                                this.restore_focus(window, cx);
                                cx.notify();
                            }))
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("notes-prompt-confirm")
                            .debug_selector(|| "notes-prompt-confirm".into())
                            .a11y_button(kind.confirm())
                            .cursor_pointer()
                            .rounded(px(6.))
                            .h(px(theme::scaled(shell::CONTROL_HEIGHT)))
                            .px_3()
                            .flex()
                            .items_center()
                            .bg(theme::accent())
                            .text_color(theme::on_accent())
                            .text_size(px(theme::font_control()))
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|style| style.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_prompt(window, cx);
                            }))
                            .child(kind.confirm()),
                    ),
            ));
        shell::dialog_scrim()
            .id("notes-prompt-scrim")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.prompt = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// Opens the keyboard sheet and gives it the keys, so no list or editor
    /// moves under the card.
    pub(super) fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_open {
            return;
        }
        self.shortcut_open = true;
        window.focus(&self.shortcut_focus, cx);
        cx.notify();
    }

    /// Hands the keyboard back after a dialog or a menu closes.
    ///
    /// Every one of those cards owns a field or a scrim, so closing it leaves
    /// gpui's focus on an element that is about to be gone: the keys then go
    /// nowhere until the user clicks. The card was opened from the list pane,
    /// so the list it was opened over takes the keys back and the next arrow
    /// moves the cursor again. A window whose list is hidden or is not the
    /// open section has only the page root to return to.
    pub(super) fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_visible && self.section == Section::Notes {
            let focus = self.list_focus().clone();
            window.focus(&focus, cx);
        } else {
            window.focus(&self.page_focus, cx);
        }
    }

    /// The page root keeps the keyboard after the sheet closes: the sheet is
    /// a global reference card, not a list card, so it hands the keys back to
    /// the window root the global chords live on rather than to a pane.
    pub(super) fn restore_page_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.page_focus, cx);
    }

    /// Whether a modal card above the page currently owns the screen. A
    /// modal's own handler gets the first chance at every key; the page root
    /// must not run a global chord behind it (which would move the focus off
    /// the card and leave it open with no keyboard way out). Menus are
    /// deliberately not included: they do not take focus, and the tab strip's
    /// chords still work over a menu.
    pub(super) fn overlay_owns_screen(&self) -> bool {
        self.asset_preview.is_some()
            || self.prompt.is_some()
            || self.folder_picker.is_some()
            || self.command_palette_open
            || self.palette_open
            || self.trash_open
            || self.recovery_open
            || self.search_results_open
            || self.shortcut_open
            || self.about_license_open
    }

    /// The fallback Escape for a card that reached the page root instead of
    /// its own handler: close the topmost overlay in draw order, so one press
    /// never closes two cards or runs a page action behind them.
    pub(super) fn close_top_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asset_preview.is_some() {
            self.close_asset_preview(window, cx);
        } else if self.about_license_open {
            self.about_license_open = false;
            self.restore_focus(window, cx);
            cx.notify();
        } else if self.search_results_open {
            self.close_search_results(window, cx);
        } else if self.command_palette_open {
            self.close_command_palette(window, cx);
        } else if self.palette_open {
            self.close_palette(window, cx);
        } else if self.shortcut_open {
            self.close_shortcuts(window, cx);
        } else if self.recovery_open {
            self.close_recovery_card(window, cx);
        } else if self.trash_open {
            self.close_trash_dialog(window, cx);
        } else if self.folder_picker.is_some() {
            self.close_folder_picker(window, cx);
        } else if self.prompt.is_some() {
            self.prompt = None;
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Closes the sheet and hands the keyboard back; a focused element that
    /// left the tree would otherwise leave the keys dead until the next click.
    pub(super) fn close_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shortcut_open {
            return;
        }
        self.shortcut_open = false;
        self.restore_page_focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_shortcuts(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let groups = shortcut_groups();
        let page = cx.entity();
        warpui_kit_core::shortcuts::dialog(
            "shortcut-sheet",
            "Keyboard shortcuts",
            &groups,
            &self.shortcut_focus,
            move |_, window, cx| {
                page.update(cx, |this, cx| this.close_shortcuts(window, cx));
            },
        )
    }
}

fn disabled_menu_row(
    id: &'static str,
    label: &'static str,
    reason: &'static str,
) -> gpui::AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(gpui::Role::MenuItem)
        .aria_label(format!("{label} — {reason}"))
        .opacity(0.45)
        .tooltip(tooltip_text(reason))
        .px_3()
        .h(px(warpui_kit_core::shell::scaled(32.)))
        .rounded_md()
        .text_size(px(theme::font_body()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text())
        .flex()
        .items_center()
        .gap_3()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().min_w_0().flex_1().truncate().child(label))
        .into_any_element()
}
