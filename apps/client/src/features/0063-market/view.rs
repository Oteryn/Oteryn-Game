use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn market_artwork_generation(&self) -> Option<[u8; 32]> {
        let mailbox = lock(&self.mailbox);
        mailbox
            .map
            .as_ref()
            .filter(|_| mailbox.market.details.presentation_selected)
            .map(|map| map.header.content_generation)
    }

    pub fn market_panel(&self) -> oteryn_client_ui::market::MarketPanel {
        lock(&self.mailbox).market.clone()
    }
}
