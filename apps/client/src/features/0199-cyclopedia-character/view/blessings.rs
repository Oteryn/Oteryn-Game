use crate::{
    combat_input::PlayCommand,
    play::{PlayLink, mailbox::lock},
};
use oteryn_client_ui::cyclopedia_character::{BlessingsPanel, request_blessings};
impl PlayLink {
    pub fn blessings_panel(&self) -> BlessingsPanel {
        lock(&self.mailbox).cyclopedia_character.blessings.clone()
    }
    pub fn blessings_request(&self) {
        if self.commands.is_closed() {
            return;
        }
        let mut mailbox = lock(&self.mailbox);
        let Some(command) = request_blessings(&mut mailbox.cyclopedia_character) else {
            return;
        };
        let panel = &mut mailbox.cyclopedia_character.blessings;
        let holdings_sent = !panel.holdings_selected
            || self.commands.send(PlayCommand::Feature(
                oteryn_client_ui::death_and_blessings::request_holdings()
            )).is_ok();
        if !holdings_sent || self.commands.send(PlayCommand::Feature(command)).is_err() {
            panel.pending = false;
        }
    }
}
