//! The create verbs and the two menus that start a note: the list head's
//! `+` menu and the row menu's "New from template…".

use crate::notes_store as notes_core;
use crate::{templates, theme};
use gpui::prelude::*;
use gpui::{Context, MouseButton, Window, anchored, div, point, px};
use std::path::Path;

use super::dialogs::menu_item;
use super::{NotesPage, NoticeKind};

/// The template picker the row menu's "New from template…" opens: a second
/// card over the same anchor, because the kit's menu row has no submenu.
#[derive(Clone, Copy)]
pub(super) struct TemplateMenu {
    pub(super) x: f32,
    pub(super) y: f32,
}

/// The list head's `+` menu: the two ways to start a note from wherever the
/// list is scoped, anchored at the button. It is not a row menu — there is no
/// row under it — so it carries only the create verbs.
#[derive(Clone, Copy)]
pub(super) struct CreateMenu {
    pub(super) x: f32,
    pub(super) y: f32,
}

impl NotesPage {
    pub(super) fn create_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.notes_root() else {
            return;
        };
        let raw_name = self.create_name.read(cx).value().to_string();
        let raw_folder = self.create_folder.read(cx).value().to_string();
        let Some(name) = notes_core::sanitize_entry_name(raw_name.trim(), true) else {
            self.notice(cx, NoticeKind::Info, "Enter a note name");
            return;
        };
        // optional subfolder under the root (sanitized per segment)
        let mut target = root.clone();
        if !raw_folder.trim().is_empty() {
            // an empty segment is a typed separator, not a name: `meetings/`
            // and `a//b` name a folder, and refusing them said the folder was
            // unusable when it was the trailing slash the user meant
            for segment in raw_folder
                .trim()
                .split(['/', '\\'])
                .filter(|segment| !segment.trim().is_empty())
            {
                match notes_core::sanitize_entry_name(segment, false) {
                    Some(clean) => target.push(clean),
                    None => {
                        self.notice(cx, NoticeKind::Info, "Folder name is not usable");
                        return;
                    }
                }
            }
        }
        match notes_core::create_note(&root, &target, &name) {
            Ok(path) => {
                // the template's body lands after the create, so a refused
                // create never writes a file the user did not ask for; a body
                // that cannot be rendered still leaves the empty note the
                // create already made, and says why
                if let Some(template) = self.create_template.take()
                    && let Err(err) = Self::write_template_body(&path, &template)
                {
                    self.notice(
                        cx,
                        NoticeKind::Error,
                        &format!("template not applied: {err}"),
                    );
                }
                self.refresh_tree(&root, cx);
                self.create_open = false;
                self.create_name
                    .update(cx, |f, cx| f.set_value(String::new(), window, cx));
                self.create_folder
                    .update(cx, |f, cx| f.set_value(String::new(), window, cx));
                if let Some(parent) = path.parent() {
                    self.expanded.insert(parent.to_path_buf());
                    self.remember_expanded();
                }
                self.open_note(path, window, cx);
            }
            Err(err) => self.notice(cx, NoticeKind::Error, &format!("note create failed: {err}")),
        }
    }

    /// Renders `template` into the freshly created note at `path`: the title
    /// is the note's stem, and the clock is read once here — the render itself
    /// stays pure.
    pub(super) fn write_template_body(path: &Path, template: &Path) -> anyhow::Result<()> {
        let body = std::fs::read_to_string(template)?;
        let title = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let (date, time) = templates::today();
        notes_core::write_note(
            path,
            &templates::render_template(&body, &title, &date, &time),
        )
    }

    /// The folder a new note lands in when the form's folder field stays
    /// untouched, relative to the pinned scope: the tree cursor's folder when
    /// it sits on one, else the open note's folder, else the scope root. The
    /// address bar of the create form, in the same units `new_note_here`
    /// writes into it, so Ctrl+N lands where the user is looking instead of
    /// always at the root.
    pub(super) fn create_folder_prefill(&self) -> String {
        let Some(root) = self.notes_root() else {
            return String::new();
        };
        let folder = self
            .tree_cursor
            .as_ref()
            .filter(|path| path.is_dir())
            .cloned()
            .or_else(|| {
                self.open_note
                    .as_ref()
                    .and_then(|path| path.parent())
                    .map(Path::to_path_buf)
            });
        // a cursor or a note outside the scope cannot be named relative to it
        // and `create_note` refuses to leave the root anyway, so that case
        // falls back to the scope root the empty field already means
        folder
            .and_then(|folder| {
                folder
                    .strip_prefix(&root)
                    .ok()
                    .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            })
            .unwrap_or_default()
    }

    /// Opens the inline create form pre-pointed at [`Self::create_folder_prefill`]:
    /// Ctrl+N and the list head's plus share it, so both start the same form
    /// in the same folder.
    pub(super) fn open_create_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.create_folder_prefill();
        self.create_open = true;
        self.create_template = None;
        self.create_folder
            .update(cx, |field, cx| field.set_value(folder, window, cx));
        self.create_name
            .update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// The row menu's "New from template…": the same inline form, in the same
    /// folder the plain new note lands in, with the template remembered so
    /// Enter writes its rendered body into the note it creates. A template
    /// that vanished between the menu and the form is reported here, before
    /// the form opens, rather than as an empty note later.
    pub(super) fn open_create_form_from_template(
        &mut self,
        template: &templates::Template,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !template.path.is_file() {
            self.notice(cx, NoticeKind::Info, "that template is gone");
            return;
        }
        self.open_create_form(window, cx);
        self.create_template = Some(template.path.clone());
        self.create_name.update(cx, |field, cx| {
            field.set_value(template.name.clone(), window, cx);
            // a single-line field parks the caret at the end of a value it is
            // given, so typing would append to the template's name
            // ("meetingStandup"): select it instead, the way a rename prefills
            // its field — the template's name is a suggestion, not a prefix
            field.select_all(window, cx);
        });
        cx.notify();
    }

    /// "Today's note": opens `<scope>/journal/<today>.md`, creating it — from
    /// `daily.md` when the store has one — only when it is not already there.
    /// The existence check comes first, so a second press the same day is a
    /// plain open and never rewrites what the user wrote into the day.
    pub(super) fn open_todays_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.notes_root() else {
            return;
        };
        let (date, time) = templates::today();
        let path = templates::daily_path(&scope, &date);
        self.row_menu = None;
        self.template_menu = None;
        if !path.is_file() {
            let body = templates::daily_body(&self.store_root, &date, &time);
            if let Some(parent) = path.parent()
                && let Err(err) = std::fs::create_dir_all(parent)
            {
                self.notice(
                    cx,
                    NoticeKind::Error,
                    &format!("cannot create the journal folder: {err}"),
                );
                return;
            }
            if !path.is_file()
                && let Err(err) = notes_core::write_note(&path, &body)
            {
                self.notice(cx, NoticeKind::Error, &format!("daily note failed: {err}"));
                return;
            }
            self.refresh_tree(&scope, cx);
            self.expand_to(&path);
            self.remember_expanded();
        }
        self.open_note(path, window, cx);
    }

    /// Closes the create form and hands the keyboard back to the list it was
    /// opened over: the fields leave the tree with the form, and focus on a
    /// gone element would swallow the next arrow.
    pub(super) fn close_create_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.create_open = false;
        // an abandoned form must not seed a later note's body
        self.create_template = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// The template picker: one row per `<store>/.warp-notes/templates/*.md`,
    /// anchored where the row menu it opened from sat. Picking one opens the
    /// create form in the folder the plain new note lands in.
    pub(super) fn render_template_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: TemplateMenu,
    ) -> gpui::AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let templates = templates::list_templates(&self.store_root);
        let mut card = warpui_kit_core::controls::popover_card()
            .id("notes-template-menu")
            .debug_selector(|| "notes-template-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if templates.is_empty() {
            card = card.child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(theme::font_body()))
                    .text_color(theme::text_dim())
                    .child("No templates yet — add one under .warp-notes/templates"),
            );
        }
        for template in templates {
            // one row per file: the selector carries the stem, so the probe
            // and the user read the same name
            let selector = format!("notes-template-{}", template.name);
            let label = template.name.clone();
            card = card.child(menu_item(
                selector,
                label,
                None,
                cx.listener(move |this, _, window, cx| {
                    this.template_menu = None;
                    this.open_create_form_from_template(&template, window, cx);
                }),
            ));
        }
        div()
            .id("notes-template-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.template_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.template_menu = None;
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

    /// The list head's `+` menu: the plain form the button beside it already
    /// opens, the template picker, and the day. Both cards the picker needs
    /// stand in the same place, so the menu hands its anchor over.
    pub(super) fn render_create_menu(
        &mut self,
        cx: &mut Context<Self>,
        menu: CreateMenu,
    ) -> gpui::AnyElement {
        let at = point(px(menu.x), px(menu.y));
        let card = warpui_kit_core::controls::popover_card()
            .id("notes-create-menu")
            .debug_selector(|| "notes-create-menu".into())
            .w(px(theme::MENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "notes-menu-head-new-note",
                "New note…",
                None,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.open_create_form(window, cx);
                }),
            ))
            .child(menu_item(
                "notes-menu-head-new-from-template",
                "New from template…",
                None,
                cx.listener(|this, _, _, cx| {
                    this.template_menu = this.create_menu.as_ref().map(|menu| TemplateMenu {
                        x: menu.x,
                        y: menu.y,
                    });
                    this.create_menu = None;
                    cx.notify();
                }),
            ))
            .child(menu_item(
                "notes-menu-head-todays-note",
                "Today's note",
                None,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.open_todays_note(window, cx);
                }),
            ));
        div()
            .id("notes-create-menu-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
                    this.restore_focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.create_menu = None;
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
}
