//! The rail: the three sections, and the About probe that entering one
//! triggers.

use gpui::prelude::*;
use gpui::{Context, div};
use warpui_kit_core::shell;

use super::super::{NotesPage, Section};

impl NotesPage {
    /// The list pane's visibility, wherever it is toggled from — the state
    /// and its remembered copy move together.
    pub(in crate::ui::notes) fn toggle_list(&mut self, cx: &mut Context<Self>) {
        self.list_visible = !self.list_visible;
        self.prefs.list_visible = self.list_visible;
        self.prefs.save();
        cx.notify();
    }

    /// The rail's open section, remembered so a restart reopens it.
    pub(in crate::ui::notes) fn set_section(&mut self, section: Section, cx: &mut Context<Self>) {
        // a real switch into About re-scans; clicking the rail item that is
        // already open must not throw the landed list away
        if section == Section::About && self.section != Section::About {
            self.refresh_about_members(cx);
        }
        // the tab strip only exists in Notes; a menu left over it must not
        // float above Settings or About
        if section != Section::Notes {
            self.tab_menu = None;
        }
        self.section = section;
        self.prefs.section = match section {
            Section::Notes => "notes",
            Section::About => "about",
            Section::Settings => "settings",
        }
        .into();
        self.prefs.save();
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_section(Section::Notes, cx);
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_section(Section::About, cx);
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_section(Section::Settings, cx);
                })),
            )
            .into_any_element()
    }
}
