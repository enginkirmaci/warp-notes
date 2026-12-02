//! Note templates and the daily note: the two store folders the tree never
//! lists.
//!
//! Templates live at `<store>/.warp-notes/templates/*.md`. The folder is
//! hidden the same way the Trash is — a dot directory, which `load_tree` and
//! every search walker skip — so a template is content for a new note and
//! never a note of its own. A template is plain markdown with three
//! placeholders: `{{date}}` (`YYYY-MM-DD`), `{{time}}` (`HH:MM`) and
//! `{{title}}` (the new note's stem). Any other marker stays as typed.
//!
//! The daily note is `<scope>/journal/YYYY-MM-DD.md`, where the scope is the
//! whole store or the pinned repo's folder, so a repo's days stay with that
//! repo. `.warp-notes/templates/daily.md` seeds a fresh one; without it the
//! day starts as its own heading.
//!
//! `render_template` and `daily_path` take the clock's answer as an argument
//! and never read it — `today()` is the single wrapper around `chrono::Local`
//! — so both are unit-tested without waiting for a date.

use crate::notes_store::repo_notes_root;
use std::path::{Path, PathBuf};

/// The store's own hidden folder. Repeated from `trash` on purpose: the two
/// modules share the folder but not its policy, and a public re-export would
/// make one module's constant the other's contract.
const APP_DIR: &str = ".warp-notes";
const TEMPLATES_DIR: &str = "templates";
/// Where a daily note for a scope lives, under the scope root.
const JOURNAL_DIR: &str = "journal";
/// The template a fresh daily note uses, when it exists.
pub const DAILY_TEMPLATE: &str = "daily.md";

/// One template the row menu can offer: its display name is the file's stem,
/// which is also the name the create form suggests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub path: PathBuf,
}

/// `<store>/.warp-notes/templates`.
pub fn templates_dir(store_root: &Path) -> PathBuf {
    store_root.join(APP_DIR).join(TEMPLATES_DIR)
}

/// The templates in the store, in name order. A missing folder is an empty
/// list, not an error: templates are optional. Dot files and anything that is
/// not a `.md` file are not templates.
pub fn list_templates(store_root: &Path) -> Vec<Template> {
    let Ok(entries) = std::fs::read_dir(templates_dir(store_root)) else {
        return Vec::new();
    };
    let mut templates: Vec<Template> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            if file_name.starts_with('.') || !file_name.to_lowercase().ends_with(".md") {
                return None;
            }
            let name = path.file_stem()?.to_string_lossy().to_string();
            if name.is_empty() {
                return None;
            }
            Some(Template { name, path })
        })
        .collect();
    templates.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    templates
}

/// `<store>/.warp-notes/templates/daily.md`.
pub fn daily_template_path(store_root: &Path) -> PathBuf {
    templates_dir(store_root).join(DAILY_TEMPLATE)
}

/// The clock as the two strings a template substitutes. This is the module's
/// only clock read; everything else takes its answer as an argument.
pub fn today() -> (String, String) {
    let now = chrono::Local::now();
    (
        now.format("%Y-%m-%d").to_string(),
        now.format("%H:%M").to_string(),
    )
}

/// Renders one template body with the note's title and the clock's two stamps.
///
/// The substitution is a single left-to-right pass, so a title that itself
/// spells a marker (`{{date}}`) is text in the finished note, not a second
/// round of substitution. An unknown or unclosed marker is left exactly as
/// the user typed it.
pub fn render_template(body: &str, title: &str, date: &str, time: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    loop {
        let Some(start) = rest.find("{{") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            out.push_str(&rest[start..]);
            break;
        };
        let value = match &after_open[..end] {
            "date" => Some(date),
            "time" => Some(time),
            "title" => Some(title),
            _ => None,
        };
        match value {
            Some(value) => out.push_str(value),
            None => {
                out.push_str("{{");
                out.push_str(&after_open[..end]);
                out.push_str("}}");
            }
        }
        rest = &after_open[end + 2..];
    }
    out
}

/// `<scope_root>/journal/<date>.md`. Pure and date-based: the same date and
/// scope always name the same note, which is what makes a second press on the
/// same day an open instead of a second note.
pub fn daily_path(scope_root: &Path, date: &str) -> PathBuf {
    scope_root.join(JOURNAL_DIR).join(format!("{date}.md"))
}

/// The body a fresh daily note starts with: `daily.md` rendered when the
/// store has one — the day is the title — else the date as a heading.
pub fn daily_body(store_root: &Path, date: &str, time: &str) -> String {
    match std::fs::read_to_string(daily_template_path(store_root)) {
        Ok(body) => render_template(&body, date, date, time),
        Err(_) => format!("# {date}\n"),
    }
}

/// The daily path for a pinned repo's scope, spelled out for callers that
/// only hold the store root. The store root itself is the other scope.
pub fn repo_daily_path(store_root: &Path, repo: &str, date: &str) -> PathBuf {
    daily_path(&repo_notes_root(store_root, repo), date)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "{prefix}-{}-{:04x}",
            std::process::id(),
            crate::notes_store::paste_rand16()
        ))
    }

    #[test]
    fn render_template_replaces_placeholders() {
        let rendered = render_template(
            "# {{title}}\n\n{{date}} {{time}}\n{{not-a-marker}}\n",
            "meeting",
            "2026-12-02",
            "09:05",
        );
        assert_eq!(
            rendered, "# meeting\n\n2026-12-02 09:05\n{{not-a-marker}}\n",
            "the three known markers render; an unknown one stays as typed"
        );

        // a title that spells a marker is the note's name, not a second pass
        assert_eq!(
            render_template("{{title}}", "{{date}}", "2026-12-02", "09:05"),
            "{{date}}"
        );
        // an unclosed marker is text
        assert_eq!(
            render_template("a {{date", "t", "2026-12-02", "09:05"),
            "a {{date"
        );
        // nothing to replace is the body unchanged
        assert_eq!(
            render_template("plain body\n", "t", "2026-12-02", "09:05"),
            "plain body\n"
        );
    }

    #[test]
    fn daily_path_is_stable_and_date_based() {
        let store = Path::new("/store");
        let path = daily_path(store, "2026-12-02");
        assert_eq!(path, PathBuf::from("/store/journal/2026-12-02.md"));
        // stable: the second press the same day resolves to the same note
        assert_eq!(daily_path(store, "2026-12-02"), path);
        assert_ne!(daily_path(store, "2026-12-03"), path);

        // a pinned repo's scope is its own folder, so its journal lives there
        let repo = repo_notes_root(store, "alpha");
        assert_eq!(
            daily_path(&repo, "2026-12-02"),
            store.join("projects").join("alpha/journal/2026-12-02.md")
        );
        assert_eq!(
            repo_daily_path(store, "alpha", "2026-12-02"),
            daily_path(&repo, "2026-12-02")
        );
    }

    #[test]
    fn daily_body_uses_the_template_or_the_date_heading() {
        let store = scratch("warp-notes-templates-daily");
        let _ = std::fs::remove_dir_all(&store);
        std::fs::create_dir_all(&store).unwrap();

        assert_eq!(
            daily_body(&store, "2026-12-02", "09:05"),
            "# 2026-12-02\n",
            "without a daily template the day is its own heading"
        );

        std::fs::create_dir_all(templates_dir(&store)).unwrap();
        std::fs::write(
            daily_template_path(&store),
            "# {{title}}\n\n{{date}} {{time}}\n",
        )
        .unwrap();
        assert_eq!(
            daily_body(&store, "2026-12-02", "09:05"),
            "# 2026-12-02\n\n2026-12-02 09:05\n",
            "a daily template is rendered with the day as the title"
        );

        // the templates folder is the list, and only its notes count
        std::fs::write(templates_dir(&store).join("brief.md"), "# {{title}}\n").unwrap();
        std::fs::write(templates_dir(&store).join(".hidden.md"), "x").unwrap();
        std::fs::write(templates_dir(&store).join("notes.txt"), "x").unwrap();
        let names: Vec<String> = list_templates(&store)
            .into_iter()
            .map(|template| template.name)
            .collect();
        assert_eq!(names, vec!["brief".to_string(), "daily".to_string()]);

        let _ = std::fs::remove_dir_all(&store);
    }
}
