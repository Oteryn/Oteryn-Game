use crate::play::{PlayLink, mailbox::lock};

impl PlayLink {
    pub fn animus_panel(&self) -> oteryn_client_ui::animus_mastery::AnimusPanel {
        lock(&self.mailbox).animus.clone()
    }
}

/// The page buttons without a page behind them, once a page tells where the list ends.
pub(in crate::play) fn idle(mailbox: &crate::play::mailbox::Mailbox) -> Vec<usize> {
    let panel = &mailbox.animus;
    if !panel.loaded {
        return Vec::new();
    }
    crate::play::feature_0115_mail::view::form::idle_pages(panel.has_previous(), panel.has_next())
}

/// Animus Mastery pages for the shared frontend.
pub(in crate::play) fn form(_link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use oteryn_client_ui::animus_mastery::{Intent, panel_text};
    crate::play::feature_0115_mail::view::form::Form {
        title: tr!("Animus Mastery — Ctrl+Alt+Shift+A"),
        labels: &[],
        buttons: &["Refresh", "Previous", "Next"],
        snapshot: |mailbox| {
            let panel = &mailbox.animus;
            (
                panel.open && !mailbox.quest_shutdown,
                panel.pending.is_some(),
                Vec::new(),
                panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.animus.open = value,
        submit: |mailbox, commands, action, _| {
            let intent = match action {
                0 => Intent::Refresh,
                1 => Intent::Previous,
                2 => Intent::Next,
                _ => return,
            };
            super::input::submit(&mut mailbox.animus, commands, intent);
        },
    }
}
