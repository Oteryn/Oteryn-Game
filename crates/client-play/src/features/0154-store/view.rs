use crate::play::{PlayLink, mailbox::lock};
#[path = "coin_shop.rs"]
mod coin_shop;
impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn store_inbox_snapshot(&self) -> (oteryn_client_ui::store::StorePanel, u64) {
        let mailbox = lock(&self.mailbox);
        (mailbox.store.clone(), mailbox.store_inbox_list_revision)
    }

    /// Every coin of the Store page read last, and the transferable ones where the server tells them.
    #[cfg(bevy_shell)]
    pub fn store_coins(&self) -> Option<(u64, Option<u64>)> {
        let mailbox = lock(&self.mailbox);
        let page = mailbox.store.browser.page.as_ref()?;
        let transferable = page.transferable_known.then_some(page.transferable);
        Some((page.total, transferable))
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
