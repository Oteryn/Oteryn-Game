use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::stash::StashResponse;

#[path = "exchange.rs"]
pub(super) mod exchange;
#[cfg(any(test, feature = "test-support", bevy_shell))]
#[path = "preflight.rs"]
mod preflight;
#[cfg(any(test, feature = "test-support", bevy_shell))]
#[path = "prices.rs"]
mod prices;
#[cfg(bevy_shell)]
#[path = "row_actions.rs"]
mod row_actions;
#[cfg(bevy_shell)]
#[path = "../0601-stash-container/protocol.rs"]
mod stash_container;

/// The filter and order of the list on screen while another one is asked for.
#[derive(Clone, Debug)]
pub(in crate::play) struct StashOrder {
    query: String,
    category: String,
    trader: String,
    sort: oteryn_client_ui::stash::Sort,
    reverse: bool,
    last_server_page: Option<u32>,
}

impl StashOrder {
    pub(super) fn of(panel: &oteryn_client_ui::stash::StashPanel) -> Self {
        Self {
            query: panel.query.clone(),
            category: panel.category.clone(),
            trader: panel.trader.clone(),
            sort: panel.sort,
            reverse: panel.reverse,
            last_server_page: panel.last_server_page,
        }
    }

    pub(super) fn restore(self, panel: &mut oteryn_client_ui::stash::StashPanel) {
        panel.query = self.query;
        panel.category = self.category;
        panel.trader = self.trader;
        panel.sort = self.sort;
        panel.reverse = self.reverse;
        panel.last_server_page = self.last_server_page;
    }
}

impl Outbox {
    pub(in crate::play) fn stash_publish(&self, session: &impl Stepper) {
        let sources = oteryn_client_ui::depot::DepotPanel {
            items: session.depot_items(),
            ..Default::default()
        };
        let mut mailbox = lock(&self.0);
        mailbox.stash.carried = oteryn_client_ui::depot::deposit_items(&sources);
        mailbox.stash.backpack = sources
            .items
            .inventory
            .main_backpack
            .map(|item| item.handle);
        mailbox.stash.actions_selected =
            session.feature_selected(oteryn_session::stash::CAPABILITY_STASH_ACTIONS_V1);
        mailbox.stash.container_selected = session
            .feature_selected(oteryn_session::container_batch::CAPABILITY_STASH_CONTAINER_V1);
    }
    pub(in crate::play) fn stash_initialize(&self, selected: bool) {
        lock(&self.0).stash.selected = selected;
    }
}

impl Mailbox {
    /// Back to the filter and order of the list on screen, in the saved preferences too.
    pub(in crate::play) fn restore_stash_order(&mut self) {
        if let Some(previous) = self.stash_previous_order.take() {
            previous.restore(&mut self.stash);
            self.stash.preferences_edit = crate::play::feature_0017_attack::view::next_edit();
        }
    }

    pub(super) fn apply_stash_response(&mut self, response: &StashResponse) {
        if response.status == oteryn_session::CommandStatus::Rejected {
            self.restore_stash_order();
        }
        self.stash_previous_order = None;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.stash_fixture_response = Some(response.clone());
        }
        #[cfg(any(test, feature = "test-support", bevy_shell))]
        self.invalidate_stash_prices();
        oteryn_client_ui::stash::apply_result(&mut self.stash, response);
        // Any reply ends the refresh after a container stow, or it would repeat every frame.
        let stowed = self.stash.container_stowed.take();
        if response.reply.outcome == oteryn_session::stash::StashOutcome::Opened
            && let Some(quantity) = stowed
        {
            let noun = if quantity == 1 { "object" } else { "objects" };
            self.stash.feedback = Some(format!("Stowed {quantity} {noun}."));
        }
    }
}

impl Mailbox {
    pub(in crate::play) fn stash_end(&mut self) {
        self.stash_previous_order = None;
        self.stash_receipt_feedback = None;
        #[cfg(any(test, feature = "test-support", bevy_shell))]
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

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_stash_initialize(&self, selected: bool) {
        self.stash_initialize(selected);
    }
    pub fn bevy_stash_result(&self, response: &StashResponse) {
        self.stash_result(response);
    }

    pub(in crate::play) fn stash_result(&self, response: &StashResponse) {
        let mut mailbox = lock(&self.0);
        if !mailbox.logout_pending() {
            mailbox.apply_stash_response(response);
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_stash_container_stowed(&self, quantity: u32) {
        lock(&self.0).stash.container_stowed = Some(quantity);
    }
    pub fn bevy_stash_carried(&self, handle: oteryn_session::ItemHandle, backpack: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.stash.backpack = backpack.then_some(handle);
        mailbox.stash.carried = vec![oteryn_client_runtime::depot::ItemEntry {
            appearance_id: 0,
            handle,
            item_definition_ref: std::num::NonZeroU32::MIN,
            count: if backpack {
                std::num::NonZeroU32::MIN
            } else {
                std::num::NonZeroU32::new(5).unwrap_or(std::num::NonZeroU32::MIN)
            },
            sub_type: 0,
        }];
    }
}
