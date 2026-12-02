//! The desktop mirror of an in-app toast: one pure decision, so the rule can
//! be proved without a window, and one fire-and-forget publish, so a missing
//! notification daemon can never touch a save.
//!
//! Only errors cross over, and only while the window is away: an info toast is
//! a confirmation the person just watched happen on screen, and a desktop
//! bubble of the same text over a focused window is duplication.

use warpui_kit_platform::desktop_notify::{
    Category, DesktopNotice, Gating, Severity, wants_desktop,
};

pub use warpui_kit_platform::desktop_notify::Dedup;

use crate::ui::notes::NoticeKind;

/// The product name the daemon's history shows. One const, so the app is named
/// in one place.
pub const APP_NAME: &str = "Warp Notes";

/// What the gate is asked before a notice goes to the desktop: the prefs
/// switch, plus the shape this app always uses (only while away, errors only).
pub fn gating(desktop_notices: bool) -> Gating {
    Gating {
        enabled: desktop_notices,
        // fixed, not a setting: an on-screen toast already said it
        only_when_unfocused: true,
        errors: true,
        action_confirmations: false,
        background_results: false,
    }
}

/// The pure rule: an error toast becomes a desktop notice when the window is
/// away, the switch is on, and the same text has not just fired.
///
/// `focused` is the observed window state; `None` (before the first
/// activation tick) reads as focused, because a launch that starts visible
/// must not rain notifications.
pub fn desktop_copy(
    kind: NoticeKind,
    text: &str,
    focused: Option<bool>,
    gating: Gating,
    dedup: &mut Dedup,
) -> Option<DesktopNotice> {
    let category = match kind {
        NoticeKind::Error => Category::Errors,
        // an in-app confirmation already showed on screen
        NoticeKind::Info => return None,
    };
    wants_desktop(
        APP_NAME,
        category,
        Severity::Error,
        text,
        focused,
        gating,
        dedup,
    )
}

/// Publishes a notice the gate already accepted. The caller must not wait on
/// it: every platform's send is a spawn, and a failure is the caller's log
/// line, never a blocked UI thread.
pub fn publish(notice: &DesktopNotice) {
    if let Err(err) = warpui_kit_platform::desktop_notify::publish(notice) {
        tracing::debug!("desktop notification dropped: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kit's dedup window is its own (5 s) and cannot be shrunk from
    /// outside the crate, so the probe never sleeps: every repeat it asserts
    /// is suppressed happens well inside that window.
    fn dedup() -> Dedup {
        Dedup::default()
    }

    fn error(text: &str, focused: Option<bool>, enabled: bool, dedup: &mut Dedup) -> bool {
        desktop_copy(NoticeKind::Error, text, focused, gating(enabled), dedup).is_some()
    }

    #[test]
    fn only_errors_mirror_and_only_while_the_window_is_away() {
        // an error while the window is away is the case the channel exists for
        let mut seen = dedup();
        assert!(
            error("a note changed on disk", Some(false), true, &mut seen),
            "an error while away mirrors"
        );
        assert!(
            !error("a note changed on disk", Some(false), true, &mut seen),
            "the same text inside the dedup window stays one bubble"
        );

        // an info toast is a confirmation the person watched on screen
        let mut seen = dedup();
        assert!(
            desktop_copy(
                NoticeKind::Info,
                "moved to Trash",
                Some(false),
                gating(true),
                &mut seen
            )
            .is_none(),
            "info notices never leave the window"
        );

        // focused: the toast is already on screen
        let mut seen = dedup();
        assert!(
            !error("a save failed", Some(true), true, &mut seen),
            "a focused window already shows the toast"
        );
        // and before the first activation tick the state reads focused, so a
        // launch does not open with a wall of bubbles
        let mut seen = dedup();
        assert!(
            !error("a save failed", None, true, &mut seen),
            "the before-first-tick state reads focused"
        );

        // the switch silences the channel entirely
        let mut seen = dedup();
        assert!(
            !error("a save failed", Some(false), false, &mut seen),
            "the Desktop notifications switch is the master gate"
        );
    }

    #[test]
    fn a_published_notice_carries_the_app_name() {
        let mut seen = dedup();
        let notice = desktop_copy(
            NoticeKind::Error,
            "a note changed on disk",
            Some(false),
            gating(true),
            &mut seen,
        )
        .expect("the gate allows an error while away");
        assert_eq!(notice.summary, APP_NAME);
        assert_eq!(notice.body, "a note changed on disk");
        assert_eq!(notice.severity, Severity::Error);
    }
}
