use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn party_icon_query_error(&self) -> Option<&'static str> {
        lock(&self.mailbox).properties.party_skull.icon_query_error
    }

    pub fn party_skull_panel(&self) -> oteryn_client_ui::party_skull::Panel {
        lock(&self.mailbox).properties.party_skull.clone()
    }
}

#[path = "pvp_status.rs"]
pub(in crate::play) mod pvp_status;
