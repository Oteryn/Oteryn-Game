use crate::play::{PlayLink, mailbox::lock, activity_scope::PanelRead};
use oteryn_client_ui::highscores::{self, Action};
impl PlayLink {
    pub fn highscores_request(&self, action: Action) {
        super::protocol::request(&mut lock(&self.mailbox), &self.commands, action);
    }
    pub fn highscores_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !highscores::open_key(events) {
            return false;
        }
        self.highscores_open();
        true
    }

    pub(crate) fn highscores_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.highscores.open = true;
        mailbox.request_panel_read(PanelRead::Highscores, &self.commands, |mailbox, commands| {
            super::protocol::request(mailbox, commands, Action::Refresh);
        });
    }

    #[cfg(bevy_shell)]
    pub(crate) fn highscores_close(&self) {
        lock(&self.mailbox).highscores.open = false;
    }
}
