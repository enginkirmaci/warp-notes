//! Ctrl+Shift+P: the curated command palette. Every row is a first-class
//! action with an existing code path (and, where one exists, its shortcut);
//! "New from template…" switches the same card into the template list.

use crate::notes_store as notes_core;
use crate::templates;
use crate::theme;
use crate::ui::A11y;
use gpui::prelude::*;
use gpui::{
    App, Context, MouseButton, ScrollStrategy, SharedString, Window, div, px, uniform_list,
};
use std::ops::Range;
use std::rc::Rc;
use warpui_kit_core::{field, list_nav, shell};

use super::palette::{fuzzy_score_spans, marked_text};
use super::{NotesPage, NoticeKind, Section};

/// Which list the command card is showing. "New from template…" swaps the
/// first list for the store's templates without closing the keyboard card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommandPaletteMode {
    Commands,
    Templates,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandId {
    NewNote,
    NewFromTemplate,
    TodaysNote,
    SearchNotes,
    ToggleList,
    SwitchSort,
    OutlineAndLinks,
    DuplicateNote,
    CopyMarkdown,
    CopyHtml,
    RewriteSelection,
    Settings,
    KeyboardShortcuts,
}

#[derive(Clone, Copy)]
struct CommandSpec {
    id: CommandId,
    label: &'static str,
    keys: Option<&'static str>,
}

/// The first curated slice. A command belongs here only when it is a real
/// action with an existing path, not every internal function the app owns.
const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: CommandId::NewNote,
        label: "New note…",
        keys: Some("Ctrl+N"),
    },
    CommandSpec {
        id: CommandId::NewFromTemplate,
        label: "New from template…",
        keys: None,
    },
    CommandSpec {
        id: CommandId::TodaysNote,
        label: "Today's note",
        keys: None,
    },
    CommandSpec {
        id: CommandId::SearchNotes,
        label: "Search notes",
        keys: Some("Ctrl+Shift+K"),
    },
    CommandSpec {
        id: CommandId::ToggleList,
        label: "Toggle list",
        keys: Some("Ctrl+\\"),
    },
    CommandSpec {
        id: CommandId::SwitchSort,
        label: "Switch sort",
        keys: Some("Alt+S"),
    },
    CommandSpec {
        id: CommandId::OutlineAndLinks,
        label: "Outline and links",
        keys: Some("Ctrl+Shift+B"),
    },
    CommandSpec {
        id: CommandId::DuplicateNote,
        label: "Duplicate note",
        keys: Some("Ctrl+D"),
    },
    CommandSpec {
        id: CommandId::CopyMarkdown,
        label: "Copy as Markdown",
        keys: None,
    },
    CommandSpec {
        id: CommandId::CopyHtml,
        label: "Copy as HTML",
        keys: None,
    },
    CommandSpec {
        id: CommandId::RewriteSelection,
        label: "Rewrite selection with Agent",
        keys: None,
    },
    CommandSpec {
        id: CommandId::Settings,
        label: "Settings",
        keys: Some("Ctrl+,"),
    },
    CommandSpec {
        id: CommandId::KeyboardShortcuts,
        label: "Keyboard shortcuts",
        keys: Some("Ctrl+/"),
    },
];

/// One command row the card can draw. The label is owned because the template
/// rows come from a name on disk; the shortcut is the one the app binds.
#[derive(Clone)]
struct CommandRow {
    label: String,
    keys: Option<&'static str>,
    spans: Vec<Range<usize>>,
    action: CommandAction,
    enabled: bool,
    reason: Option<&'static str>,
}

#[derive(Clone)]
enum CommandAction {
    Command(CommandId),
    Template(templates::Template),
}

/// How many command rows fit on screen at once. The full list scrolls and the
/// selection keeps its row in view, exactly like quick open.
const COMMAND_VISIBLE_ROWS: usize = 10;

/// One command row's height: the kit's control height, so the label and its
/// keycap sit on the same centre line.
fn command_row_height() -> f32 {
    theme::scaled(shell::CONTROL_HEIGHT)
}

fn command_available(id: CommandId, open_note: bool) -> bool {
    match id {
        CommandId::OutlineAndLinks
        | CommandId::DuplicateNote
        | CommandId::CopyMarkdown
        | CommandId::CopyHtml
        | CommandId::RewriteSelection => open_note,
        _ => true,
    }
}

impl NotesPage {
    /// Ctrl+Shift+P. The palette is window-level: it opens over Notes,
    /// Settings and About alike, and a note command brings Notes back before
    /// it draws the surface it needs.
    pub(super) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette_open = true;
        self.refresh_ai_availability(cx);
        self.command_mode = CommandPaletteMode::Commands;
        self.command_templates.clear();
        self.command_selected = 0;
        self.command_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.command_input.update(cx, |field, cx| {
            field.set_value(String::new(), window, cx);
            field.set_placeholder("Run a command…", window, cx);
            field.focus(window, cx);
        });
        // The command palette owns the screen now: nothing from a previous
        // overlay or popover may float above it.
        self.palette_open = false;
        self.prompt = None;
        self.row_menu = None;
        self.template_menu = None;
        self.create_menu = None;
        self.tab_menu = None;
        self.trash_open = false;
        self.recovery_open = false;
        self.recovery_preview = None;
        self.trash_empty_armed = false;
        self.shortcut_open = false;
        self.search_results_open = false;
        cx.notify();
    }

    /// Escape, a scrim click, or a completed command. Hand the keys back to
    /// the editor when Notes has a note open, else to the usual page/list
    /// focus — the card's own field is gone after this frame.
    pub(super) fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.command_palette_open {
            return;
        }
        self.command_palette_open = false;
        if self.section == Section::Notes && self.open_note.is_some() {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }

    /// The "New from template…" command turns the same card into the template
    /// list. The template files are read once here, not on every frame.
    fn enter_template_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_mode = CommandPaletteMode::Templates;
        self.command_templates = templates::list_templates(&self.store_root);
        self.command_selected = 0;
        self.command_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.command_input.update(cx, |field, cx| {
            field.set_value(String::new(), window, cx);
            field.set_placeholder("Choose a template…", window, cx);
            field.focus(window, cx);
        });
        cx.notify();
    }

    fn ensure_notes_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.section != Section::Notes {
            self.set_section(Section::Notes, window, cx);
        }
    }

    /// A row is the command id, or a template's name and path. The query
    /// highlights both through the quick-open scorer so the two keyboard
    /// lists search the same way.
    fn command_rows(&self, cx: &App) -> (Vec<CommandRow>, String) {
        let query = self.command_input.read(cx).value().trim().to_lowercase();
        let mut rows: Vec<(i32, usize, CommandRow)> = Vec::new();
        match self.command_mode {
            CommandPaletteMode::Commands => {
                for (index, spec) in COMMANDS.iter().enumerate() {
                    let (enabled, reason) = if spec.id == CommandId::RewriteSelection {
                        match self.rewrite_selection_state(cx) {
                            Ok(()) => (true, None),
                            Err(reason) => (false, Some(reason)),
                        }
                    } else if command_available(spec.id, self.open_note.is_some()) {
                        (true, None)
                    } else {
                        continue;
                    };
                    let Some((score, spans)) = fuzzy_score_spans(&query, spec.label) else {
                        continue;
                    };
                    rows.push((
                        score,
                        index,
                        CommandRow {
                            label: spec.label.to_string(),
                            keys: spec.keys,
                            spans,
                            action: CommandAction::Command(spec.id),
                            enabled,
                            reason,
                        },
                    ));
                }
            }
            CommandPaletteMode::Templates => {
                for (index, template) in self.command_templates.iter().enumerate() {
                    let Some((score, spans)) = fuzzy_score_spans(&query, &template.name) else {
                        continue;
                    };
                    rows.push((
                        score,
                        index,
                        CommandRow {
                            label: template.name.clone(),
                            keys: None,
                            spans,
                            action: CommandAction::Template(template.clone()),
                            enabled: true,
                            reason: None,
                        },
                    ));
                }
            }
        }
        rows.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
        (rows.into_iter().map(|(_, _, row)| row).collect(), query)
    }

    /// The palette's current rows with their enabled state and disabled
    /// reason, for headless probes.
    pub(super) fn command_states_for_probe(
        &self,
        cx: &App,
    ) -> Vec<(String, bool, Option<&'static str>)> {
        self.command_rows(cx)
            .0
            .into_iter()
            .map(|row| (row.label, row.enabled, row.reason))
            .collect()
    }

    fn move_command_selection(&mut self, key: list_nav::ListKey, cx: &mut Context<Self>) {
        let count = self.command_rows(cx).0.len();
        if count == 0 {
            return;
        }
        let next = list_nav::step(
            Some(self.command_selected),
            count,
            key,
            COMMAND_VISIBLE_ROWS,
        )
        .unwrap_or(self.command_selected);
        self.command_selected = next;
        self.command_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn run_command_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (rows, _) = self.command_rows(cx);
        let index = self.command_selected.min(rows.len().saturating_sub(1));
        let Some(row) = rows.get(index) else {
            return;
        };
        if !row.enabled {
            self.command_selected = index;
            return;
        }
        let action = row.action.clone();
        self.command_selected = index;
        match action {
            CommandAction::Command(id) => self.run_command(id, window, cx),
            CommandAction::Template(template) => {
                self.close_command_palette(window, cx);
                self.ensure_notes_section(window, cx);
                self.reveal_list(cx);
                self.open_create_form_from_template(&template, window, cx);
            }
        }
    }

    /// Every arm calls the same method the menu, title-bar button or chord
    /// calls. Closing happens first so the action's own focus target wins.
    fn run_command(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        if command != CommandId::NewFromTemplate {
            self.close_command_palette(window, cx);
        }
        match command {
            CommandId::NewNote => {
                self.ensure_notes_section(window, cx);
                self.reveal_list(cx);
                self.open_create_form(window, cx);
            }
            CommandId::NewFromTemplate => self.enter_template_mode(window, cx),
            CommandId::TodaysNote => {
                self.ensure_notes_section(window, cx);
                self.open_todays_note(window, cx);
            }
            CommandId::SearchNotes => {
                self.ensure_notes_section(window, cx);
                self.focus_search(window, cx);
            }
            CommandId::ToggleList => {
                self.ensure_notes_section(window, cx);
                self.toggle_list(window, cx);
            }
            CommandId::SwitchSort => {
                self.ensure_notes_section(window, cx);
                self.reveal_list(cx);
                let next = match self.note_sort() {
                    notes_core::NoteSort::Name => notes_core::NoteSort::Modified,
                    notes_core::NoteSort::Modified => notes_core::NoteSort::Name,
                };
                self.set_note_sort(next, cx);
            }
            CommandId::OutlineAndLinks => {
                if self.open_note.is_none() {
                    return;
                }
                self.ensure_notes_section(window, cx);
                self.toggle_context_panel(cx);
            }
            CommandId::DuplicateNote => {
                let Some(path) = self.open_note.clone() else {
                    return;
                };
                self.ensure_notes_section(window, cx);
                self.duplicate_path(path, window, cx);
            }
            CommandId::CopyMarkdown => {
                if self.open_note.is_some() {
                    self.copy_open_note(false, cx);
                }
            }
            CommandId::CopyHtml => {
                if self.open_note.is_some() {
                    self.copy_open_note(true, cx);
                }
            }
            CommandId::RewriteSelection => {
                self.ensure_notes_section(window, cx);
                if let Err(reason) = self.rewrite_selection_state(cx) {
                    self.notice(cx, NoticeKind::Error, reason);
                    return;
                }
                self.start_rewrite_selection(window, cx);
            }
            CommandId::Settings => self.set_section(Section::Settings, window, cx),
            CommandId::KeyboardShortcuts => self.open_shortcuts(window, cx),
        }
    }

    pub(super) fn render_command_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (rows, query) = self.command_rows(cx);
        let row_count = rows.len();
        let selected = self.command_selected.min(row_count.saturating_sub(1));
        self.command_selected = selected;
        let templates_mode = self.command_mode == CommandPaletteMode::Templates;
        let footer = if templates_mode {
            if self.command_templates.is_empty() {
                "Esc to close · no templates yet".to_string()
            } else if query.is_empty() {
                "Enter to use template · Esc to close · type to filter".to_string()
            } else if row_count == 0 {
                "Enter to use template · Esc to close · no templates match".to_string()
            } else {
                format!(
                    "Enter to use template · Esc to close · {} {} matching \"{query}\"",
                    row_count,
                    if row_count == 1 {
                        "template"
                    } else {
                        "templates"
                    }
                )
            }
        } else if query.is_empty() {
            "Enter to run · Esc to close · type to filter".to_string()
        } else if row_count == 0 {
            "Enter to run · Esc to close · no commands match".to_string()
        } else {
            format!(
                "Enter to run · Esc to close · {} {} matching \"{query}\"",
                row_count,
                if row_count == 1 {
                    "command"
                } else {
                    "commands"
                }
            )
        };
        let empty = if templates_mode && self.command_templates.is_empty() {
            "No templates yet — add one under .warp-notes/templates"
        } else if templates_mode {
            "No templates match."
        } else {
            "No commands match."
        };
        let list: gpui::AnyElement = if rows.is_empty() {
            div()
                .debug_selector(|| "command-empty".into())
                .px_2()
                .py_4()
                .text_size(px(theme::font_body()))
                .text_color(theme::text_faint())
                .child(empty)
                .into_any_element()
        } else {
            let rows = Rc::new(rows);
            let visible = row_count.min(COMMAND_VISIBLE_ROWS);
            uniform_list(
                SharedString::from("command-rows"),
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range
                        .map(|index| this.render_command_row(&rows[index], index, window, cx))
                        .collect()
                }),
            )
            .track_scroll(&self.command_scroll)
            .h(px(command_row_height() * visible as f32))
            .flex_shrink_0()
            .debug_selector(|| "command-rows".into())
            .into_any_element()
        };
        let card = div()
            .id("command-card")
            .debug_selector(|| "command-card".into())
            .role(gpui::Role::Dialog)
            .occlude()
            .w(px(theme::PALETTE_WIDTH))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line_strong())
            .bg(theme::popup())
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveHome, _, cx| {
                            this.move_command_selection(list_nav::ListKey::Home, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveEnd, _, cx| {
                            this.move_command_selection(list_nav::ListKey::End, cx);
                            cx.stop_propagation();
                        },
                    ))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => this.close_command_palette(window, cx),
                                "down" => this.move_command_selection(list_nav::ListKey::Down, cx),
                                "up" => this.move_command_selection(list_nav::ListKey::Up, cx),
                                "pageup" | "page_up" => {
                                    this.move_command_selection(list_nav::ListKey::PageUp, cx)
                                }
                                "pagedown" | "page_down" => {
                                    this.move_command_selection(list_nav::ListKey::PageDown, cx)
                                }
                                "enter" => this.run_command_selected(window, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .child(field::text(
                        "field-command",
                        &self.command_input,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("command-list-box")
                    .debug_selector(|| "command-list".into())
                    .max_h(px(command_row_height() * COMMAND_VISIBLE_ROWS as f32))
                    .child(list),
            )
            .child(
                div()
                    .debug_selector(|| "command-footer".into())
                    .text_size(px(theme::font_meta()))
                    .text_color(theme::text_faint())
                    .child(footer),
            );
        div()
            .id("command-scrim")
            .debug_selector(|| "command-scrim".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme::SCRIM)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .px_4()
            .pb_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_command_palette(window, cx);
                }),
            )
            .child(card)
            .into_any_element()
    }

    /// One command row: label on the left, its shortcut on the right. The
    /// label marks the query through the same helper quick open uses.
    fn render_command_row(
        &mut self,
        row: &CommandRow,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = index == self.command_selected;
        let label = marked_text(
            window,
            &row.label,
            &row.spans,
            theme::font_body(),
            theme::text(),
        );
        let keys = row.keys;
        let enabled = row.enabled;
        let reason = row.reason;
        let a11y_label = if enabled {
            row.label.clone()
        } else if let Some(reason) = reason {
            format!("{} — {reason}", row.label)
        } else {
            row.label.clone()
        };
        let mut element = div()
            .id(("command-row", index as u64))
            .debug_selector(move || format!("command-row-{index}"))
            .a11y_menu_item(a11y_label)
            .when(enabled, |row| row.cursor_pointer())
            .when(!enabled, |row| row.opacity(0.55))
            .rounded(px(6.))
            .px_2()
            .h(px(command_row_height()))
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .when(selected, |row| row.bg(theme::raised()))
            .when(enabled, |row| row.hover(|row| row.bg(theme::raised())))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.command_selected = index;
                this.run_command_selected(window, cx);
            }))
            .child(div().min_w_0().flex_1().child(label));
        if !enabled {
            if let Some(reason) = reason {
                element = element.child(
                    div()
                        .debug_selector(move || format!("command-reason-{index}"))
                        .flex_shrink_0()
                        .text_size(px(theme::font_meta()))
                        .text_color(theme::text_faint())
                        .child(reason),
                );
            }
        } else if let Some(keys) = keys {
            element = element.child(
                div()
                    .debug_selector(move || format!("command-key-{index}"))
                    .flex_shrink_0()
                    .child(field::kbd(keys)),
            );
        }
        element.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The palette is curated, not a dump of every internal function: the
    /// labels and shortcuts are unique, and each command that needs an open
    /// note says so in one place.
    #[test]
    fn command_specs_are_unique_and_note_commands_need_a_note() {
        assert_eq!(COMMANDS.len(), 13);
        let mut labels = std::collections::HashSet::new();
        let mut shortcuts = std::collections::HashSet::new();
        for spec in COMMANDS {
            assert!(!spec.label.is_empty(), "a command needs a label");
            assert!(labels.insert(spec.label), "repeated label {}", spec.label);
            if let Some(key) = spec.keys {
                assert!(!key.is_empty(), "{} has an empty shortcut", spec.label);
                assert!(
                    shortcuts.insert(key),
                    "repeated shortcut {key} on {}",
                    spec.label
                );
            }
        }
        let note_only = [
            CommandId::OutlineAndLinks,
            CommandId::DuplicateNote,
            CommandId::CopyMarkdown,
            CommandId::CopyHtml,
            CommandId::RewriteSelection,
        ];
        for spec in COMMANDS {
            assert_eq!(
                command_available(spec.id, false),
                !note_only.contains(&spec.id),
                "{} availability with no open note",
                spec.label
            );
            assert!(
                command_available(spec.id, true),
                "{} needs a note",
                spec.label
            );
        }
    }
}
