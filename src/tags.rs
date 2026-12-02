//! The tags a note declares, and the scan that collects them over a scope.
//!
//! A tag is either an inline `#tag` the parser already colours, or a
//! frontmatter `tags:`/`tag:` value. Both are read from
//! [`warpui_kit_markdown::parse_document`], so this module owns no markdown
//! grammar of its own: the parser emits no `Tag` span inside a fence, so a
//! fenced `#word` is prose by construction rather than by a second rule here.
//!
//! The scan mirrors the store search's budget exactly — the same 2000-note
//! walk and the same 2 MiB content cap — because a tag list that silently read
//! less of the store than search does would be a second, quieter answer. A
//! capped scan says so.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use warpui_kit_markdown::live::{LiveBlockKind, MarkdownLiveKind, PropertyType};
use warpui_kit_markdown::parse_document;

use crate::notes_store::{SEARCH_CONTENT_CAP_BYTES, SEARCH_FILE_CAP};

/// Every tag one note declares, in the order it declares them: inline `#tag`
/// spans first, then the frontmatter values. Lowercased and deduped, and a
/// pure-number tag is skipped because the parser refuses `#123` anywhere it
/// could read as a heading or an issue number.
///
/// The frontmatter half reads the document's `Frontmatter` block: a property
/// whose kind is [`PropertyType::Tags`] contributes its list items when it has
/// them (`tags: [a, b]` and the `- a` block form both parse that way), and
/// otherwise its scalar value split on commas, so `tags: a, b` reads too.
pub fn tags_in(text: &str) -> Vec<String> {
    let document = parse_document(text);
    let mut tags: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let tag = raw.trim().trim_start_matches('#').trim().to_lowercase();
        if tag.is_empty() || tag.chars().all(|c| c.is_ascii_digit()) {
            return;
        }
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    };
    for line in &document.lines {
        for span in &line.spans {
            if span.kind == MarkdownLiveKind::Tag {
                push(&text[span.range.clone()]);
            }
        }
    }
    for block in &document.blocks {
        let LiveBlockKind::Frontmatter { properties } = &block.kind else {
            continue;
        };
        for property in properties {
            if property.kind != PropertyType::Tags {
                continue;
            }
            if !property.items.is_empty() {
                for item in &property.items {
                    push(&text[item.text.clone()]);
                }
            } else {
                for part in text[property.value.clone()].split(',') {
                    push(part);
                }
            }
        }
    }
    tags
}

/// What a scan found: every note's tags keyed by path, the tag counts the chip
/// row draws, and whether a cap cut the walk short.
#[derive(Clone, Debug, Default)]
pub struct TagScan {
    pub by_path: HashMap<PathBuf, Vec<String>>,
    /// Sorted by count descending, then tag name, so the chip row is stable
    /// across two scans of an unchanged store.
    pub counts: Vec<(String, usize)>,
    pub capped: bool,
}

impl TagScan {
    /// How many notes carry `tag`, or zero. The head's "12 of 240" line reads
    /// this rather than walking `by_path` on every frame.
    pub fn count_of(&self, tag: &str) -> usize {
        self.counts
            .iter()
            .find(|(name, _)| name == tag)
            .map_or(0, |(_, count)| *count)
    }

    /// Whether the note at `path` declares `tag`. The row filter asks this per
    /// drawn row.
    pub fn declares(&self, path: &Path, tag: &str) -> bool {
        self.by_path
            .get(path)
            .is_some_and(|tags| tags.iter().any(|declared| declared == tag))
    }
}

/// [`scan`] at the store search's budget, which is what the chip row reads.
pub fn scan_scope(scope: &Path) -> TagScan {
    scan(scope, SEARCH_FILE_CAP)
}

/// Reads every `.md` file under `scope` and collects its tags.
///
/// The walk skips dot-directories (the store's own `.warp-notes` holds the
/// Trash, not notes) and mirrors [`crate::notes_store::search_report`]: at most
/// `cap` note files are read, and a file over
/// [`SEARCH_CONTENT_CAP_BYTES`] is skipped with `capped` set, so the chip row
/// cannot imply the whole store was read when it was not.
pub fn scan(scope: &Path, cap: usize) -> TagScan {
    let mut scan = TagScan::default();
    if !scope.is_dir() {
        return scan;
    }
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(scope.to_path_buf());
    let mut visited = 0usize;
    'walk: while let Some(current) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        // a stable walk, so two scans of an unchanged store agree
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().to_string();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if !name.starts_with('.') {
                        queue.push_back(entry.path());
                    }
                }
                Ok(_) if name.to_lowercase().ends_with(".md") => {
                    if visited >= cap {
                        scan.capped = true;
                        break 'walk;
                    }
                    visited += 1;
                    let path = entry.path();
                    if entry
                        .metadata()
                        .is_ok_and(|meta| meta.len() > SEARCH_CONTENT_CAP_BYTES)
                    {
                        scan.capped = true;
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(&path) else {
                        continue;
                    };
                    let tags = tags_in(&text);
                    if !tags.is_empty() {
                        scan.by_path.insert(path, tags);
                    }
                }
                _ => {}
            }
        }
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for tags in scan.by_path.values() {
        for tag in tags {
            *counts.entry(tag.as_str()).or_default() += 1;
        }
    }
    scan.counts = counts
        .into_iter()
        .map(|(tag, count)| (tag.to_string(), count))
        .collect();
    scan.counts
        .sort_by(|(left_tag, left_count), (right_tag, right_count)| {
            right_count
                .cmp(left_count)
                .then_with(|| left_tag.cmp(right_tag))
        });
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_tags_normalize_and_dedupe() {
        assert_eq!(
            tags_in("# Ideas\n\nsee #ideas and #Ideas, not #123.\n"),
            vec!["ideas"]
        );
        assert_eq!(tags_in("#a/b-c_d #x\n"), vec!["a/b-c_d", "x"]);
        assert!(tags_in("plain text, no tags").is_empty());
        assert!(
            tags_in("# 123\n").is_empty(),
            "a pure-number tag is not a tag"
        );
    }

    #[test]
    fn frontmatter_tags_are_read_in_both_shapes() {
        assert_eq!(
            tags_in("---\ntags:\n  - Alpha\n  - beta\n---\nbody\n"),
            vec!["alpha", "beta"]
        );
        assert_eq!(
            tags_in("---\ntag: one, Two\n---\n"),
            vec!["one", "two"],
            "a scalar tag property is comma-split"
        );
        assert_eq!(
            tags_in("---\ntags: [plain]\n---\n#inline\n"),
            vec!["inline", "plain"],
            "inline spans lead, the frontmatter follows"
        );
    }

    #[test]
    fn code_fences_contribute_no_tags() {
        // a fence's body and an indented code line are line kinds of their
        // own; the parser never emits a `Tag` span inside either, so reading
        // its spans is what keeps code out (a bare `# real` outside a fence
        // is a heading, which is why the paragraph carries prose)
        assert_eq!(
            tags_in("```\n# not a tag\n```\n\nsee #real\n"),
            vec!["real"]
        );
        assert_eq!(tags_in("    # not a tag\n\nsee #real\n"), vec!["real"]);
    }

    #[test]
    fn a_scan_counts_and_caps_like_the_search() {
        let dir = std::env::temp_dir().join(format!(
            "warp-notes-tags-{}-{:04x}",
            std::process::id(),
            crate::notes_store::paste_rand16()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("one.md"), "#a #shared\n").unwrap();
        std::fs::write(dir.join("sub/two.md"), "---\ntags: [shared]\n---\n").unwrap();
        std::fs::write(dir.join("sub/three.md"), "no tags here\n").unwrap();
        std::fs::write(dir.join(".hidden/secret.md"), "#hidden\n").unwrap();
        std::fs::write(dir.join("not-a-note.txt"), "#ignored\n").unwrap();

        let found = scan(&dir, SEARCH_FILE_CAP);
        assert!(!found.capped);
        assert_eq!(
            found.counts,
            vec![("shared".to_string(), 2), ("a".to_string(), 1)],
            "count desc, then tag name"
        );
        assert_eq!(found.count_of("shared"), 2);
        assert!(found.declares(&dir.join("one.md"), "a"));
        assert!(
            !found.by_path.contains_key(&dir.join(".hidden/secret.md")),
            "a dot-directory is never walked"
        );
        assert!(
            !found.by_path.contains_key(&dir.join("not-a-note.txt")),
            "only .md files are read"
        );

        // the walk budget: two of the three tagged notes read, the third
        // left behind with the cap set
        for name in ["four.md", "five.md"] {
            std::fs::write(dir.join(name), "#budget\n").unwrap();
        }
        let capped = scan(&dir, 2);
        assert!(capped.capped, "a spent budget says so");
        assert_eq!(capped.by_path.len(), 2, "only two notes were read");

        // an oversized note is skipped and flagged, never read
        let big = dir.join("huge.md");
        std::fs::write(
            &big,
            format!("#big\n{}", "x".repeat(SEARCH_CONTENT_CAP_BYTES as usize)),
        )
        .unwrap();
        let capped = scan(&dir, SEARCH_FILE_CAP);
        assert!(capped.capped, "an over-cap note is not read silently");
        assert!(!capped.by_path.contains_key(&big));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
