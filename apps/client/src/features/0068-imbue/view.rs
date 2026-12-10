use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::imbue::ImbuePanel;

impl PlayLink {
    #[must_use]
    pub fn imbue_panel(&self) -> ImbuePanel {
        lock(&self.mailbox).imbue.clone()
    }

    pub fn open_imbue(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::Imbue, &self.commands, |mailbox, commands| {
            super::input::enqueue(mailbox, commands, oteryn_client_ui::imbue::Intent::Refresh);
        });
    }
}


impl PlayLink {
    pub fn open_imbue_tracker(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.imbue.tracker_open {
            return;
        }
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::ImbueTracker, &self.commands, |mailbox, commands| {
            super::input::tracker::enqueue(mailbox, commands, true);
        });
    }
}
