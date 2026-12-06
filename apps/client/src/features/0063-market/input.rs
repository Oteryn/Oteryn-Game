use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::market::{Intent, request};
impl PlayLink {
    /// Confirms one currently displayed sell offer under the mailbox's single owner lock.
    #[cfg(bevy_shell)]
    pub(crate) fn market_buy_bound(
        &self,
        expected: &oteryn_client_ui::market::MarketPanel,
        offer: &oteryn_client_runtime::market::market::MarketRow,
        amount: u32,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown
            || mailbox.depot_shutdown
            || mailbox.server_modal.is_active()
            || mailbox.world_input_blocked()
            || self.commands.is_closed()
            || mailbox.market != *expected
            || !expected.open
            || !expected.selected
            || expected.view != oteryn_client_ui::market::MarketView::Browse
            || expected.pending.is_some()
            || expected.details.pending.is_some()
            || offer.definition != expected.definition
            || offer.side != 2
            || offer.state != 1
            || offer.price == 0
            || !expected.rows.contains(offer)
            || !(1..=64_000).contains(&amount)
            || amount > offer.amount
            || offer
                .price
                .checked_mul(u64::from(amount))
                .is_none_or(|total| total > 999_999_999_999)
        {
            return false;
        }
        let mut prepared = mailbox.market.clone();
        prepared.amount = amount;
        prepared.selected_offer = Some(offer.offer);
        let Some(command) = request(&mut prepared, Intent::AcceptOffer) else {
            return false;
        };
        if self.commands.send(PlayCommand::Market(command)).is_err() {
            mailbox.market.feedback = Some(tr!("The session has ended"));
            return false;
        }
        mailbox.market = prepared;
        true
    }

    #[cfg(bevy_shell)]
    pub(crate) fn market_available(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.market.selected && !mailbox.market_shutdown
    }

    pub fn market_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown {
            return;
        }
        if open {
            show_market(&mut mailbox);
        } else {
            mailbox.market.open = false;
            restore_stash(&mut mailbox, &self.commands);
        }
    }

    pub fn market_filter_side(&self, side: u8) -> bool {
        if side > 2 {
            return false;
        }
        let mut m = lock(&self.mailbox);
        m.market.side_filter = side;
        m.market.selected_offer = None;
        true
    }

    pub fn market_select_offer(&self, index: usize) {
        let mut m = lock(&self.mailbox);
        m.market.selected_offer = oteryn_client_ui::market::visible_rows(&m.market)
            .get(index)
            .and_then(|index| m.market.rows.get(*index))
            .map(|r| r.offer);
    }

    pub fn market_details(
        &self,
        item: &str,
        amount: &str,
        price: &str,
        sell: bool,
        anonymous: bool,
    ) -> bool {
        oteryn_client_ui::market::edit_details(
            &mut lock(&self.mailbox).market,
            item,
            amount,
            price,
            sell,
            anonymous,
        )
    }
    pub fn market_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::market::coin_open_key(events) {self.open_coin_market();return true;}
        if !oteryn_client_ui::market::open_key(events) {
            return false;
        }
        self.open_market();
        true
    }

    pub fn market_request(&self, intent: Intent) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) = request(&mut mailbox.market, intent)
            && self.commands.send(PlayCommand::Market(command)).is_err()
        {
            mailbox.market.pending = None;
            mailbox.market.feedback = Some(tr!("The session has ended"));
        }
    }
    pub fn market_stashback(&self) -> bool {
        stashback(&self.mailbox, &self.commands)
    }

    #[cfg(bevy_shell)]
    pub(crate) fn market_open_potions(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || !mailbox.market.open || mailbox.store.confirmed_purchase.is_some() {
            return false;
        }
        let Some(command) = oteryn_client_ui::store::browse_with_origin(
            &mut mailbox.store, "consumables", "potion", 0, 0, oteryn_client_ui::store::RequestOrigin::Shortcut,
        ) else { return false; };
        if self.commands.send(PlayCommand::ServerMechanic(command)).is_err() {
            mailbox.store.pending = false;
            return false;
        }
        mailbox.market.open = false;
        mailbox.stash.return_from_market = false;
        mailbox.store.page = oteryn_client_ui::store::StorePage::Catalogue;
        mailbox.store.open = true;
        true
    }

    pub fn open_market(&self) {
        open_from_depot(&self.mailbox, &self.commands);
    }
}

pub(in crate::play) fn enqueue(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if let Some(command) = request(&mut mailbox.market, intent)
        && commands.send(PlayCommand::Market(command)).is_err()
    {
        mailbox.market.pending = None;
        mailbox.market.feedback = Some(tr!("The session has ended"));
    }
}

pub(in crate::play) fn open_from_depot(
    mailbox: &crate::play::mailbox::SharedMailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    let mut m = lock(mailbox);
    if m.market_shutdown {
        return;
    }
    enqueue(&mut m, commands, Intent::Refresh);
    show_market(&mut m);
}

pub(super) fn show_market(mailbox: &mut Mailbox) {
    // An explicit Market open takes precedence over a pending Task Board shortcut.
    mailbox.market_shortcut.cancel();
    if mailbox.stash.open {
        mailbox.stash.return_from_market = true;
        mailbox.stash.open = false;
    }
    #[cfg(bevy_shell)]
    if !mailbox.market.open {
        use crate::play::feature_0199_cyclopedia_character::input::Window;
        mailbox.cyclopedia_openings.begin(Window::Market);
    }
    mailbox.market.open = true;
}

pub(in crate::play) fn stashback(
    mailbox: &crate::play::mailbox::SharedMailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) -> bool {
    restore_stash(&mut lock(mailbox), commands)
}

fn restore_stash(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) -> bool {
    if !std::mem::take(&mut mailbox.stash.return_from_market)
        || mailbox.depot_shutdown
        || mailbox.market_shutdown
    {
        return false;
    }
    mailbox.market.open = false;
    PlayLink::stash_open_locked(mailbox, commands);
    true
}

#[path="input/coins.rs"]
pub(in crate::play) mod coins;
