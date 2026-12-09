use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::highscores::{self, Action};
impl PlayLink {
    pub fn highscores_request(&self, action: Action) {
        super::protocol::request(&mut lock(&self.mailbox), &self.commands, action);
    }
    pub fn highscores_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !highscores::open_key(events) {
            return false;
        }
        self.highscores_request(Action::Refresh);
        lock(&self.mailbox).highscores.open = true;
        true
    }
}
