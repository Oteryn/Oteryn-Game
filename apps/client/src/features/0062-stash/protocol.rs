use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::stash::StashResponse;

#[cfg(any(test, bevy_shell))]
#[path = "prices.rs"]
mod prices;
#[path = "reverse.rs"]
mod reverse;
impl Outbox {
    pub(in crate::play) fn stash_publish(&self, session: &impl Stepper) {
        let sources = oteryn_client_ui::depot::DepotPanel {
            items: session.depot_items(),
            ..Default::default()
        };
        lock(&self.0).stash.carried = oteryn_client_ui::depot::deposit_items(&sources);
    }
    pub(in crate::play) fn stash_initialize(&self, selected: bool) {
        lock(&self.0).stash.selected = selected;
    }
    pub(in crate::play) fn stash_result(&self, response: &StashResponse) {
        let mut mailbox = lock(&self.0);
        #[cfg(any(test, bevy_shell))]
        mailbox.invalidate_stash_prices();
        oteryn_client_ui::stash::apply_result(&mut mailbox.stash, response);
    }
}

impl Mailbox {
    pub(in crate::play) fn stash_end(&mut self) {
        #[cfg(any(test, bevy_shell))]
        self.invalidate_stash_prices();
        self.stash = oteryn_client_ui::stash::StashPanel {
            query: std::mem::take(&mut self.stash.query),
            category: std::mem::take(&mut self.stash.category),
            trader: std::mem::take(&mut self.stash.trader),
            sort: self.stash.sort,
            reverse: self.stash.reverse,
            preferences_edit: self.stash.preferences_edit,
            ..Default::default()
        };
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_stash_initialize(&self, selected: bool) {
        self.stash_initialize(selected);
    }
    pub(crate) fn bevy_stash_result(&self, response: &StashResponse) {
        self.stash_result(response);
    }
}
