use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::cyclopedia_character::BlessingsPanel;
impl PlayLink {
    pub fn blessings_panel(&self) -> BlessingsPanel {
        lock(&self.mailbox).cyclopedia_character.blessings.clone()
    }
}
