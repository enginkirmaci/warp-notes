//! Global per-user locations: the notes store is user content at `~/notes`
//! (repo notes under `projects/<repo>`, shared with Warp Station), the app's own
//! settings live with the other apps' data in `~/.warp/notes`, and the
//! rolling logs go to the suite's shared `~/.warp/logs`.

use std::path::PathBuf;
use warpui_kit_platform::paths;

pub struct AppPaths;

impl AppPaths {
    /// The app's own folder, `~/.warp/notes` — settings only; the store
    /// itself is `~/notes`.
    pub fn config_dir() -> PathBuf {
        paths::app_dir("notes")
    }

    /// The suite's shared logs folder, `~/.warp/logs`.
    pub fn logs_dir() -> PathBuf {
        paths::logs_dir()
    }
}

/// The shared notes store: `~/notes`, with repo notes under `projects/`.
pub fn default_store_root() -> PathBuf {
    paths::notes_store_root()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_is_home_notes_and_not_the_app_folder() {
        assert_eq!(default_store_root(), paths::home().join("notes"));
        assert_ne!(default_store_root(), AppPaths::config_dir());
        assert_eq!(AppPaths::config_dir(), paths::suite_root().join("notes"));
        assert_eq!(AppPaths::logs_dir(), paths::suite_root().join("logs"));
    }
}
