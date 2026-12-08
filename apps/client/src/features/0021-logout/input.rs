use crate::play::{Input, PlayLink, PlayView, mailbox::lock};

impl PlayView {
    /// Cancel movement at activation, then queue at most one logout for the next tick.
    pub fn logout(&mut self, link: &PlayLink) {
        lock(&link.mailbox).cancel_target_walk_for_logout();
        self.queue(Input::Logout);
    }
}
