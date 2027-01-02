//! The native browser and portable tests use the same command queue and result caller.
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::market::details::{self, Query};
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn market_request_funds(&self) -> bool {
        self.count_funds(false)
    }
    /// Counts the gold again without the player's request; the last sum stays until the answer.
    #[cfg(bevy_shell)]
    pub fn market_refresh_funds(&self) -> bool {
        self.count_funds(true)
    }
    /// The carried and the banked gold that the server counted last.
    #[cfg(bevy_shell)]
    pub fn counted_gold(&self) -> Option<u64> {
        let (carried, bank) = lock(&self.mailbox).market.funds?;
        Some(carried.saturating_add(bank))
    }
    #[cfg(bevy_shell)]
    pub fn gold_being_counted(&self) -> bool {
        lock(&self.mailbox).market.funds_pending
    }
    #[cfg(bevy_shell)]
    fn count_funds(&self, automatic: bool) -> bool {
        use oteryn_client_runtime::npc_shop::resources;
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market.funds_pending {
            return false;
        }
        if !mailbox.npc_shop.live.resources_selected {
            if automatic {
                return false;
            }
            mailbox.market.funds_feedback =
                Some(tr!("Checking funds is unavailable in this session."));
            return false;
        }
        let query = oteryn_client_runtime::raw_feature::FeatureCommand {
            capability: resources::CAPABILITY_ATELIER_RESOURCES_V1,
            kind: resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
            payload: resources::encode_query(),
        };
        mailbox.market.funds_pending = self.commands.send(PlayCommand::Feature(query)).is_ok();
        if !automatic {
            mailbox.market.funds = None;
        }
        mailbox.market.funds_feedback =
            (!mailbox.market.funds_pending).then(|| tr!("The session has ended"));
        mailbox.market.funds_pending
    }
    /// Reads the whole catalogue again for a newly opened window; an earlier refusal stays.
    #[cfg(bevy_shell)]
    pub fn market_restart_catalogue(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() {
            return false;
        }
        let query = Query::Catalogue {
            filter: Default::default(),
            page: 0,
        };
        let Some(command) = details::request_automatic(&mut mailbox.market, query) else {
            return false;
        };
        send(&mut mailbox, &self.commands, command)
    }

    pub fn market_query(&self, query: Query) -> bool {
        enqueue(&mut lock(&self.mailbox), &self.commands, query)
    }

    #[cfg(bevy_shell)]
    pub fn market_refresh_stock(&self, bootstrap: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() || self.commands.is_closed()
        {
            return false;
        }
        if mailbox.market.accept_refresh_due() {
            return enqueue_deferred_refresh(&mut mailbox, &self.commands);
        }
        let Some(command) = details::request_stock_refresh(&mut mailbox.market, bootstrap) else {
            return false;
        };
        send(&mut mailbox, &self.commands, command);
        true
    }

    /// Marks the displayed item for a depot lookup; the next stock refresh sends it.
    #[cfg(bevy_shell)]
    pub fn market_request_sale_stock(
        &self,
        expected: &oteryn_client_ui::market::MarketPanel,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        mailbox.market == *expected && details::request_sale_stock(&mut mailbox.market)
    }

    #[cfg(bevy_shell)]
    pub fn market_open_catalogue_book(&self, definition: u32) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() || self.commands.is_closed()
        {
            return false;
        }
        let Some(command) = details::request_catalogue_book(&mut mailbox.market, definition) else {
            return false;
        };
        send(&mut mailbox, &self.commands, command)
    }

    #[cfg(bevy_shell)]
    pub fn market_open_stash_book(&self, definition: u32) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() || self.commands.is_closed()
        {
            return false;
        }
        let Some(command) = details::request_stash_book(&mut mailbox.market, definition) else {
            return false;
        };
        if !send(&mut mailbox, &self.commands, command) {
            return false;
        }
        super::super::input::show_market(&mut mailbox);
        true
    }

    #[cfg(bevy_shell)]
    pub fn market_open_book(&self, definition: u32) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || self.commands.is_closed() {
            return false;
        }
        let mailbox = &mut *mailbox;
        let Some(command) = mailbox.market_shortcut.request(&mailbox.market, definition) else {
            return false;
        };
        if self.commands.send(PlayCommand::Feature(command)).is_err() {
            mailbox.market_shortcut = Default::default();
            mailbox.task_board.weekly_market_feedback = Some("The session has ended");
            return false;
        }
        mailbox.task_board.weekly_market_feedback = None;
        true
    }

    #[cfg(bevy_shell)]
    pub fn market_cancel_open_book(&self) {
        lock(&self.mailbox).market_shortcut.cancel();
    }

    #[cfg(bevy_shell)]
    pub fn market_shortcut_waiting(&self) -> bool {
        lock(&self.mailbox).market_shortcut.is_waiting()
    }

    #[cfg(bevy_shell)]
    pub fn market_shortcut_busy(&self) -> bool {
        lock(&self.mailbox).market_shortcut.is_busy()
    }
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    query: Query,
) -> bool {
    if mailbox.market_shutdown || mailbox.market_shortcut.is_busy() {
        return false;
    }
    let Some(command) = details::request(&mut mailbox.market, query) else {
        return false;
    };
    send(mailbox, commands, command)
}

pub(in crate::play) fn enqueue_deferred_refresh(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> bool {
    if !mailbox.market.open
        || !mailbox.market.accept_refresh_due()
        || mailbox.market_shortcut.is_busy()
        || commands.is_closed()
    {
        return false;
    }
    enqueue_shown_refresh(mailbox, commands)
}

/// Reads the shown list again from where it starts, a detailed book as such.
pub(in crate::play) fn enqueue_shown_refresh(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> bool {
    match super::trade_refresh(&mut mailbox.market) {
        Some(super::TradeRefresh::Book(book)) => send(mailbox, commands, book),
        Some(super::TradeRefresh::Market(command)) => {
            super::super::input::send_market(&mut mailbox.market, commands, command)
        }
        None => false,
    }
}

fn send(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: oteryn_client_runtime::raw_feature::FeatureCommand,
) -> bool {
    if commands.send(PlayCommand::Feature(command)).is_err() {
        details::cancel_request(&mut mailbox.market, "The session has ended");
        return false;
    }
    true
}
impl Outbox {
    pub fn market_catalogue_presentation_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        let market = &mut mailbox.market;
        market.details.presentation_selected = market.selected && selected;
    }

    pub fn market_funds_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        if !mailbox.market.funds_pending {
            return;
        }
        use oteryn_session::CommandStatus;
        mailbox.market.funds_pending = false;
        let balances = match (result.status, result.payload.as_slice()) {
            (CommandStatus::Rejected, _) | (CommandStatus::DuplicateReplay, []) => {
                Err(tr!("The server refused the balance request."))
            }
            (CommandStatus::Accepted | CommandStatus::DuplicateReplay, payload) => {
                oteryn_client_runtime::npc_shop::resources::decode_reply(payload)
                    .map_err(|_| tr!("The server returned an invalid balance result."))
            }
            (CommandStatus::DuplicateOutcomeExpired, _) => {
                Err(tr!("The balance result expired. Check funds again."))
            }
        };
        match balances {
            Ok(r) => mailbox.market.funds = Some((r.carried_gold, r.bank_gold)),
            Err(message) => mailbox.market.funds_feedback = Some(message),
        }
    }
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_market_resources_selected(&self) {
        lock(&self.0).npc_shop.live.resources_selected = true;
    }
    /// As if a window had asked for the gold: an answer that nobody waits for is dropped.
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_market_funds_asked(&self) {
        lock(&self.0).market.funds_pending = true;
    }
    pub(in crate::play) fn market_details_end(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.market.details = Default::default();
        mailbox.market_shortcut = Default::default();
    }
    pub(in crate::play) fn market_details_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        let mailbox = &mut *mailbox;
        if mailbox.stash.open || !mailbox.task_board.open {
            mailbox.market_shortcut.cancel();
        }
        match mailbox
            .market_shortcut
            .receive(command, result.status, &result.payload)
        {
            Ok(true) => return,
            Ok(false) => {}
            Err(feedback) => {
                mailbox.task_board.weekly_market_feedback = Some(feedback);
                return;
            }
        }
        let carries_statistics = matches!(
            mailbox.market.details.pending,
            Some(Query::Book { .. } | Query::Statistics { .. })
        );
        if details::apply(&mut mailbox.market, command, result.status, &result.payload)
            && carries_statistics
        {
            mailbox.publish_market_statistics();
        }
    }
}

impl Mailbox {
    pub(in crate::play) fn publish_market_statistics(&mut self) {
        if let Some(stats) = &self.market.details.statistics {
            let (id, price) = (stats.definition, stats.average);
            #[cfg(bevy_shell)]
            self.screen_loot.market_price(id, price);
            self.refresh_loot_quote(id, price, oteryn_client_ui::analyser::PriceSource::Market);
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_market_initialize(&self, selected: bool) {
        self.market_initialize(selected);
    }
    pub fn bevy_market_reply(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_session::GatedCommandResult,
    ) {
        self.market_details_result(command, result);
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_market_response(&self, response: &oteryn_client_runtime::market::MarketResponse) {
        self.market_result(response);
    }
}
