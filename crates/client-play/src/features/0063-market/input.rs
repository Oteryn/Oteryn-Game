use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::market::{Intent, request};
impl PlayLink {
    /// Accepts an offer from the same panel snapshot used to display the control.
    #[cfg(bevy_shell)]
    pub fn market_accept_bound(
        &self,
        expected: &oteryn_client_ui::market::MarketPanel,
        offer: &oteryn_client_runtime::market::market::MarketRow,
        amount: u32,
    ) -> bool {
        if offer.definition != expected.definition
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
        self.market_submit_bound(expected, Intent::AcceptOffer, |panel| {
            panel.amount = amount;
            panel.selected_offer = Some(offer.offer);
        })
    }

    #[cfg(bevy_shell)]
    pub fn market_create_bound(
        &self,
        expected: &oteryn_client_ui::market::MarketPanel,
        draft: oteryn_client_runtime::market::market::MarketRequest,
    ) -> bool {
        self.market_submit_bound(expected, Intent::CreateOffer, |panel| {
            panel.definition = draft.definition;
            panel.amount = draft.amount;
            panel.price = draft.price;
            panel.sell = draft.action == 6;
            panel.anonymous = draft.anonymous;
        })
    }

    #[cfg(bevy_shell)]
    fn market_submit_bound(
        &self,
        expected: &oteryn_client_ui::market::MarketPanel,
        intent: Intent,
        edit: impl FnOnce(&mut oteryn_client_ui::market::MarketPanel),
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown
            || mailbox.depot_shutdown
            || mailbox.server_modal.is_active()
            || mailbox.world_input_blocked()
            || mailbox.market_shortcut.is_busy()
            || self.commands.is_closed()
            || mailbox.market != *expected
            || !expected.open
            || expected.view != oteryn_client_ui::market::MarketView::Browse
        {
            return false;
        }
        let mut prepared = mailbox.market.clone();
        edit(&mut prepared);
        let Some(command) = request(&mut prepared, intent) else {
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
    pub fn market_available(&self) -> bool {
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
        } else if !restore_stash(&mut mailbox, &self.commands) {
            mailbox.market.close();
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
            .filter(|row| m.market.offer_selectable(row) || row.side == 0)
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
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market.pending.is_some()
            || matches!(
                mailbox.market.details.pending,
                Some(oteryn_client_ui::market::details::Query::Book { .. })
            )
        {
            return false;
        }
        oteryn_client_ui::market::edit_details(
            &mut mailbox.market,
            item,
            amount,
            price,
            sell,
            anonymous,
        )
    }
    pub fn market_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::market::coin_open_key(events) {
            self.open_coin_market();
            return true;
        }
        if !oteryn_client_ui::market::open_key(events) {
            return false;
        }
        self.open_market();
        true
    }

    pub fn market_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }
    #[cfg(bevy_shell)]
    pub fn market_refresh_personal(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market.open
            && matches!(
                mailbox.market.view,
                oteryn_client_ui::market::MarketView::Own
                    | oteryn_client_ui::market::MarketView::History
            )
            && !mailbox.market_shortcut.is_busy()
            && mailbox.market.details.pending.is_none()
        {
            enqueue_refresh(&mut mailbox, &self.commands);
        }
    }

    /// Reads the next page of the shown own offers or history.
    #[cfg(bevy_shell)]
    pub fn market_next_personal_page(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.market.open
            || mailbox.market_shutdown
            || mailbox.market_shortcut.is_busy()
            || mailbox.market.details.pending.is_some()
        {
            return false;
        }
        let Some(command) = mailbox.market.request_next_page() else {
            return false;
        };
        send_market(&mut mailbox.market, &self.commands, command)
    }

    /// Cancels this own offer, which can be on an earlier page than the last one read.
    #[cfg(bevy_shell)]
    pub fn market_cancel_offer(&self, offer: [u8; 16]) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.market.selected_offer = Some(offer);
        enqueue(&mut mailbox, &self.commands, Intent::CancelOffer);
    }

    pub fn market_stashback(&self) -> bool {
        stashback(&self.mailbox, &self.commands)
    }

    #[cfg(bevy_shell)]
    pub fn market_open_potions(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown
            || !mailbox.market.open
            || mailbox.store.confirmed_purchase.is_some()
        {
            return false;
        }
        let Some(command) =
            oteryn_client_ui::store::browse_shortcut(&mut mailbox.store, "consumables", "potion")
        else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            mailbox.store.abandon_browse();
            return false;
        }
        mailbox.market.close();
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
    if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() {
        return;
    }
    if let Some(command) = request(&mut mailbox.market, intent) {
        send_market(&mut mailbox.market, commands, command);
    }
}

fn enqueue_refresh(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    if !mailbox.market_shortcut.is_busy() {
        super::protocol::details::enqueue_shown_refresh(mailbox, commands);
    }
}

pub(in crate::play) fn send_market(
    panel: &mut oteryn_client_ui::market::MarketPanel,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    command: oteryn_client_ui::market::MarketCommand,
) -> bool {
    if let Err(error) = commands.send(PlayCommand::Market(command)) {
        if let PlayCommand::Market(command) = error.0 {
            panel.cancel_send(&command);
        }
        return false;
    }
    true
}

pub(in crate::play) fn enqueue_legacy_book(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    definition: u32,
) -> bool {
    if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() || commands.is_closed() {
        return false;
    }
    let mut panel = mailbox.market.clone();
    let Some(command) = panel.request_legacy_book(definition) else {
        return false;
    };
    if !send_market(&mut panel, commands, command) {
        mailbox.market.feedback = panel.feedback;
        return false;
    }
    mailbox.market = panel;
    true
}

pub(in crate::play) fn open_from_depot(
    mailbox: &crate::play::mailbox::SharedMailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    let mut m = lock(mailbox);
    if m.market_shutdown {
        return;
    }
    show_market(&mut m);
    m.request_panel_read(
        crate::play::activity_scope::PanelRead::Market,
        commands,
        |mailbox, commands| {
            if mailbox.market.accept_refresh_due() {
                super::protocol::details::enqueue_deferred_refresh(mailbox, commands);
            } else {
                enqueue_refresh(mailbox, commands);
            }
        },
    );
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
    if !mailbox.market.open {
        // A description the server did not give is asked for again in the window opened again.
        mailbox
            .market
            .described
            .retain(|_, item| *item != Default::default());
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
    mailbox.market.close();
    PlayLink::stash_open_locked(mailbox, commands);
    true
}

#[path = "input/coins.rs"]
pub(in crate::play) mod coins;
