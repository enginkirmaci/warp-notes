//! Opening a notes directory in the desktop's file manager.
//!
//! The row menu's "Open folder" is the one door to the host file manager: a
//! note reveals its parent directory, a folder opens itself. The spawn is
//! fire-and-forget — only a failure to start the launcher is reported — and
//! the launcher is reaped on a detached thread so a short-lived `xdg-open`
//! never lingers as a zombie.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
const FILE_MANAGER: &str = "open";
#[cfg(all(unix, not(target_os = "macos")))]
const FILE_MANAGER: &str = "xdg-open";
#[cfg(windows)]
const FILE_MANAGER: &str = "explorer";

/// The directory a tree row's "Open folder" verb reveals: a folder opens
/// itself, a note opens the folder that holds it.
pub fn entry_folder(path: &Path, is_folder: bool) -> PathBuf {
    if is_folder {
        return path.to_path_buf();
    }
    path.parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| path.to_path_buf())
}

/// Opens `folder` with the desktop file manager.
///
/// Returns the launcher's spawn error, not its exit status: the file manager
/// is a separate process this app never waits on.
pub fn open_folder(folder: &Path) -> Result<(), String> {
    let mut command = Command::new(FILE_MANAGER);
    command
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // The release binary is GUI-subsystem; without this every launcher
        // would flash a console window.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|err| format!("{FILE_MANAGER}: {err}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_opens_itself_and_a_note_opens_its_parent() {
        let dir = Path::new("/tmp/notes/projects/alpha");
        assert_eq!(entry_folder(dir, true), dir);
        assert_eq!(
            entry_folder(&dir.join("note.md"), false),
            PathBuf::from("/tmp/notes/projects/alpha")
        );
    }

    #[test]
    fn a_path_without_a_parent_falls_back_to_itself() {
        let root = Path::new("/");
        assert_eq!(entry_folder(root, false), PathBuf::from("/"));
    }
}
