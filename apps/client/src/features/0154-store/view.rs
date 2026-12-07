use crate::play::{PlayLink, mailbox::lock};
#[path = "coin_shop.rs"]
mod coin_shop;
impl PlayLink {
    pub fn store_gift_open(&self) {
        lock(&self.mailbox).store.gift_open = true;
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_snapshot(&self) -> (oteryn_client_ui::store::StorePanel, u64) {
        let mailbox = lock(&self.mailbox);
        (mailbox.store.clone(), mailbox.store_inbox_list_revision)
    }

    #[must_use]
    pub fn store_panel(&self) -> oteryn_client_ui::store::StorePanel {
        lock(&self.mailbox).store.clone()
    }
}
#[path = "native.rs"]
pub(in crate::play) mod native;

#[path = "../local-premium/game_play.rs"]
pub(in crate::play) mod premium_game;
