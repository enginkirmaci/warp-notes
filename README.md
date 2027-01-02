# warp-notes

Per-repo markdown notes with an Obsidian-style live editor: one notes store on
disk, a folder per repository, and a single editor that renders markdown in
place while you type.

Part of the [warp suite](https://github.com/enginkirmaci/warp-suite). Rust and
GPUI.

The install bundle, the per-app release assets and the app table are in
[warp-suite's README](https://github.com/enginkirmaci/warp-suite#the-suite).

![Warp Notes: the live editor rendering a design note with its properties and a code block](docs/screenshots/editor.png)

## Run

```sh
cargo run            # debug build
cargo test           # unit tests and headless UI probes
```

On Linux, the first build downloads the pinned GPUI crates (`gpui` and
`gpui_platform` `=0.3.0`) from crates.io plus the `warpui-kit-*` crates from
the warp-suite git repository, and takes a while; it needs the usual
Wayland/Vulkan development packages. On Windows, build with
`cargo build --release` and run `target\release\warp-notes.exe` (the release
binary uses the Windows GUI subsystem).

## Workflow

`.flow/workflow.toml` is this repository's workflow template for Warp Flow. It
runs the plan through analysis and approval, builds each task in a worktree,
checks the same things CI does — version consistency, formatting, clippy and
the tests — reviews, bumps once with `scripts/bump.py`, merges with the named
conflict and gate-repair steps, writes the closing summary, and waits for
result approval before cleanup removes the task branches.

## What it does

- **One notes store on disk**: `~/notes`, one repository per folder under
  `projects/`. A standalone window can point it anywhere from Settings; a
  `--store` launch, including Warp Station's, wins and is remembered, so the
  next bare launch reopens the same store.
- **A live editor** that works like Obsidian's live preview: markdown renders
  in place with its syntax hidden until the caret touches it, checkboxes
  toggle on click, Enter continues lists, links and `[[wikilinks]]` open on
  click, and `Ctrl+F` finds. Right-clicking a rendered local image offers
  **Copy as image** and **Copy as Markdown**. Frontmatter is a Properties panel,
  tables grow from their add strips, and images sit inside sentences.
- **Images in the tree**: the supported image files of a folder are listed under
  its notes. A click opens a preview with **Copy image**, **Copy as Markdown**,
  **Copy path** and **Open folder**. The rows are read-only.
- **A folder and file tree** with capped full-text search and dirty-buffer-safe
  navigation. A row's action menu renames, moves, duplicates, creates folders
  and copies store-relative paths, and opens the row's folder in the desktop
  file manager. A rename keeps `[[wikilinks]]` in step: the links that named
  the old stem are rewritten across the open scope, through the editor where
  the buffer is open (so an unsaved note keeps its text and `Ctrl+Z` puts the
  old targets back), and the toast counts them.
- **An order and a tag filter for the list**: the head toggles between name
  order and newest-first, and a chip row carries every `#tag` your notes
  declare (inline or in frontmatter) so one click narrows the tree to it. Both
  are views over the store: a note a chip hides still opens from quick open, a
  tab or a search hit. Dragging a note or folder onto a folder moves it, and
  `Alt+T` / `Alt+S` reach the chips and the order from the keyboard.
- **Copy for elsewhere**: the note menu copies the open buffer as Markdown or
  as one self-contained HTML page (inline style, no scripts, no network), so a
  note pastes into a mail or a folder and reads correctly from `file://`.
- **Trash with Undo**: moving a note or folder to Trash is one action with an
  Undo toast. Entries stay for 30 days, and there is no permanent delete
  outside Empty Trash — which asks before it empties, and can be undone after.
- **Templates and the daily note**: `New from template…` in the `+` menu fills
  a new note from `<store>/.warp-notes/templates/*.md`, and `Today's note`
  opens (or creates) `<scope>/journal/YYYY-MM-DD.md` — never rewriting a day
  you already wrote into.
- **Your parked text is reachable**: a note that conflicted leaves the buffer
  in the app's own recovery folder, and Settings → General → Recovered buffers
  lists what is there, with a read-only preview so you can copy it back.
- **Keyboard-first**: `Ctrl+Shift+E` focuses the tree, `Ctrl+P` quick-opens any
  note (every match, not a short list) and offers one explicit Create row for
  an unmatched name in the folder `Ctrl+N` would use; `Ctrl+Enter` opens the
  selected quick-open row in a new tab. `Ctrl+Shift+K` jumps to the search
  field from anywhere — including the editor, where plain `Ctrl+K` is the
  insert-link shortcut — `Ctrl+Shift+F` opens the full search results,
  `Ctrl+Shift+B` toggles the outline and backlinks panel, and `Ctrl+/` opens
  the shortcut sheet, which lists the editor's own keys too.
- **A command palette**: `Ctrl+Shift+P` opens a searchable list of the curated
  actions — new, template and daily notes, search, list and sort, outline,
  duplicate, copy, rewrite selection with Agent, Settings and the shortcut
  sheet — with each action's shortcut beside it. Commands that need an open
  note stay out of the list until one is open; a command that is present but
  not currently usable (no selection, an oversized selection, Agent
  unavailable, or a rewrite already running) stays visible dimmed with its
  reason. "New from template…" turns the same card into the template picker.
- **One-key AI rewrite for a selection**: select a passage, then run
  **Rewrite selection with Agent** from the command palette or the open note's
  action menu. It uses Warp Agent's headless runtime (no Agent window opens)
  and applies the result as a single undoable edit; `Ctrl+Z` restores the
  original while the note is open, and the normal autosave keeps the restored
  text. If the note, selection or buffer changed while Agent was working, the
  result is shown read-only with Copy/Dismiss instead of being applied. Only
  the selected text (at most 8 KiB, no note path or whole note) is sent, and
  it is persisted in Agent's durable run record; Warp Agent is the only AI
  engine and there is no automatic or background AI.
- **Link completion in the editor**: typing `[[` starts a small picker at the
  caret for the notes this window can link to. Typing narrows it; `Enter`,
  `Tab` or a click replaces the whole auto-paired link with `[[target]]` as
  one undoable edit, and Escape dismisses it. When no note has the typed name,
  the picker offers **Create** (writes the note beside the open one and leaves
  you in the current note) and **Create and open**. Code blocks, inline code
  and comments never suggest; neither does the alias/heading side of an
  existing link or an embed (`![[…]]`).
- **Tabs** under the titlebar: a single click previews, a double click keeps,
  and a middle click opens a note in a tab of its own. `Ctrl+Shift+T` reopens
  the tab you just closed (one window's last ten), and a tab comes back to the
  caret it was left at. Open tabs and the active tab reopen on launch (except
  `--note` and `--repo` launches, which open only what they name).
- **A window that stays put**: it reopens where you left it, at the size you
  left it.
- **Errors can reach the desktop**: while the window is not focused, a save
  that failed or a note that changed on disk mirrors to the system
  notification daemon. Settings → General turns it off; the in-app toast is
  unaffected either way.

## Launch contract

```
warp-notes [--store <path>] [--repo <name>] [--root] [--note <path>] [-V|--version]
```

| Flag | What it does |
| --- | --- |
| `--store` | the notes store root; defaults to `~/notes` or the path saved in Settings. Warp Station passes its resolved `notes_store_path` and wins over the local field; the path is remembered for the next bare launch when it exists. |
| `--repo` | pins the tree to one repository's folder under `projects/` |
| `--root` | opens the whole store outright, beating a `--repo` pin and the remembered scope (clearing the remembered scope, so the next bare launch stays at the root) |
| `--note` | opens that note right away (absolute, or store-relative; it must stay inside the store, and a relative path may not traverse with `..`) |
| `--version`, `-V` | prints the support version line and exits before opening a window |

Multi-instance is free: every launch opens its own window.

## Where it keeps its files

| Path | What |
| --- | --- |
| `~/notes` | the notes store — your content |
| `~/notes/journal/` | today's note, one `YYYY-MM-DD.md` per day (a repo's days live under its own folder when the tree is pinned) |
| `~/notes/.warp-notes/templates/` | your templates — `*.md` files offered by "New from template…"; `daily.md` seeds today's note. Substitutes `{{date}}`, `{{time}}` and `{{title}}` |
| `~/notes/.warp-notes/trash/` | the Trash: deleted notes wait here and purge after 30 days |
| `~/.warp/notes/recovery/` | recovered buffers: a note that lost a conflict has its text parked here, listed under Settings → General ("Recovered buffers") and purged after 30 days |
| `~/.warp/notes/settings.json` | the versioned settings |
| `~/.warp/logs/` | the suite's shared rolling logs |

Both folders under `.warp-notes/` are hidden from the tree and from search:
they are the app's own business, not notes.

## License

GPL-3.0. See [LICENSE](LICENSE).
