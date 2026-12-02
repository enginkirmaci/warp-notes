//! The transient toast and its action.

use gpui::Context;

use super::titlebar::{Notice, NoticeAction};
use super::{NotesPage, NoticeKind, notice_ttl};

impl NotesPage {
    /// The bottom-right toast: an error stays longer and carries a close
    /// button; a spawned timer hides it so no user action is needed.
    pub(crate) fn notice(&mut self, cx: &mut Context<Self>, kind: NoticeKind, text: &str) {
        self.notice_with_action(cx, kind, text, None);
    }

    pub(super) fn notice_with_action(
        &mut self,
        cx: &mut Context<Self>,
        kind: NoticeKind,
        text: &str,
        action: Option<NoticeAction>,
    ) {
        let ttl = if action.is_some() {
            std::time::Duration::from_secs(8)
        } else {
            notice_ttl(kind)
        };
        let expires = std::time::Instant::now() + ttl;
        self.notice_seq += 1;
        self.notice = Some(Notice {
            kind,
            text: text.to_string(),
            expires,
            action,
            seq: self.notice_seq,
        });
        // an error also reaches the desktop while the window is away; the
        // gate answers `None` on the focused path, so nothing spawns there
        if let Some(notice) = crate::notify::desktop_copy(
            kind,
            text,
            self.window_focused,
            crate::notify::gating(self.prefs.desktop_notices),
            &mut self.notify_dedup,
        ) && !cx.is_test()
        {
            // fire and forget: a missing daemon must never touch a save.
            // The test scheduler never gets here: a probe must not pop a real
            // bubble, and its windows report inactive, which would.
            crate::notify::publish(&notice);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ttl).await;
            let _ = this.update(cx, |this: &mut NotesPage, cx| {
                // only clear our own toast; a newer one may have replaced it
                if this.notice.as_ref().is_some_and(|n| n.expires == expires) {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}
