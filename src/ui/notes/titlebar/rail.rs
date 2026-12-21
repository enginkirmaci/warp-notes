//! The rail: the three sections, and the About probe that entering one
//! triggers.

use gpui::prelude::*;
use gpui::{Context, Focusable, Window, div};
use warpui_kit_core::shell;

use super::super::{NotesPage, Section};

impl NotesPage {
    /// The list pane's visibility, wherever it is toggled from — the state
    /// and its remembered copy move together.
    pub(in crate::ui::notes) fn toggle_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Hiding the list must not leave the keys on a handle the next frame
        // removes. If the list (or its chip row/create form) owns the focus,
        // hand it to the editor, or to the page root when no note is open.
        let list_owns_keys = self.tree_focus.is_focused(window)
            || self.pinned_focus.is_focused(window)
            || self.tag_focus.is_focused(window)
            || self
                .create_name
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .create_folder
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        let hiding = self.list_visible;
        self.list_visible = !self.list_visible;
        self.prefs.list_visible = self.list_visible;
        self.prefs.save();
        if hiding && list_owns_keys {
            if self.open_note.is_some() {
                self.editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            } else {
                window.focus(&self.page_focus, cx);
            }
        }
        cx.notify();
    }

    /// Puts the keys on the drawn list, revealing it first when it was hidden.
    /// The tree/list focus shortcuts and the strip's home tab share this so a
    /// hidden list can never be the focus target.
    pub(in crate::ui::notes) fn focus_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_list(cx);
        let focus = self.list_focus().clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Shows the list without moving the keys. Commands that put a surface in
    /// the list (the create form) call this before opening it, so a hidden
    /// pane cannot take focus on a control that is not drawn.
    pub(in crate::ui::notes) fn reveal_list(&mut self, cx: &mut Context<Self>) {
        if !self.list_visible {
            self.list_visible = true;
            self.prefs.list_visible = true;
            self.prefs.save();
            cx.notify();
        }
    }

    /// The rail's open section, remembered so a restart reopens it.
    pub(in crate::ui::notes) fn set_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // a real switch into About re-scans; clicking the rail item that is
        // already open must not throw the landed list away
        if section == Section::About && self.section != Section::About {
            self.refresh_about_members(cx);
        }
        // the tab strip only exists in Notes; a menu left over it must not
        // float above Settings or About
        let switching = section != self.section;
        if section != Section::Notes {
            self.tab_menu = None;
            if self.section == Section::Notes {
                self.cancel_ai_rewrite(cx);
            }
        }
        self.section = section;
        self.prefs.section = match section {
            Section::Notes => "notes",
            Section::About => "about",
            Section::Settings => "settings",
        }
        .into();
        self.prefs.save();
        // The outgoing section's controls leave the frame; the root is always
        // drawn, so the keyboard still reaches the window chords (Ctrl+, back
        // to Notes included) instead of dying on a removed element.
        if switching {
            window.focus(&self.page_focus, cx);
        }
        cx.notify();
    }

    /// Re-reads the installed family off the UI thread: `detect_installed`
    /// spawns `<sibling> --version` for every installed app and waits on its
    /// process, so it must never run inside a frame. The seeded row stays on
    /// screen until the answer lands, and a scan already in flight owns the
    /// members it will replace. Entering About is the only caller, besides a
    /// launch that opens on About: a screen nobody visits costs no processes.
    pub(in crate::ui::notes) fn refresh_about_members(&mut self, cx: &mut Context<Self>) {
        use warpui_kit_core::about;

        if self.about_scanning {
            return;
        }
        self.about_scanning = true;
        // a frame is what moves the chip and the OS title onto the scan
        cx.notify();
        cx.spawn(async move |this, cx| {
            let build = warpui_kit_core::build_info!();
            let members = cx
                .background_executor()
                .spawn(async move { about::detect_installed(about::AppId::Notes, &build) })
                .await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                this.about_scanning = false;
                if !members.is_empty() {
                    this.about_members = members;
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl NotesPage {
    /// The rail: the tree and editor's section, with Settings pinned to the
    /// bottom.
    pub(in crate::ui::notes) fn render_rail(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let section = self.section;
        shell::rail()
            .debug_selector(|| "notes-rail".into())
            .child(
                shell::rail_item(
                    "rail-notes",
                    "icons/icon-note.svg",
                    "Notes",
                    section == Section::Notes,
                )
                .debug_selector(|| "rail-notes".into())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.set_section(Section::Notes, window, cx);
                })),
            )
            .child(div().flex_1())
            .child(
                shell::rail_item(
                    "rail-about",
                    "icons/icon-about.svg",
                    "About",
                    section == Section::About,
                )
                .debug_selector(|| "rail-about".into())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.set_section(Section::About, window, cx);
                })),
            )
            .child(
                shell::rail_item(
                    "rail-settings",
                    "icons/icon-cog.svg",
                    "Settings",
                    section == Section::Settings,
                )
                .debug_selector(|| "rail-settings".into())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.set_section(Section::Settings, window, cx);
                })),
            )
            .into_any_element()
    }
}
