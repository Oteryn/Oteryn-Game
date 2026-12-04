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
    pub(crate) fn market_request_funds(&self) -> bool {
        use oteryn_client_runtime::npc_shop::resources;
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.npc_shop.live.resources_selected || mailbox.market.funds_pending {
            return false;
        }
        let query = oteryn_client_runtime::raw_feature::FeatureCommand {
            capability: resources::CAPABILITY_ATELIER_RESOURCES_V1,
            kind: resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
            payload: resources::encode_query(),
        };
        mailbox.market.funds_pending = self.commands.send(PlayCommand::Feature(query)).is_ok();
        mailbox.market.funds = None;
        mailbox.market.funds_pending
    }
    pub fn market_query(&self, query: Query) -> bool {
        enqueue(&mut lock(&self.mailbox), &self.commands, query)
    }

    #[cfg(bevy_shell)]
    pub(crate) fn market_open_book(&self, definition: u32) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.market_shutdown || self.commands.is_closed() {
            return false;
        }
        let Some(command) = details::request_open_book(&mut mailbox.market, definition) else {
            return false;
        };
        if !send(&mut mailbox, &self.commands, command) {
            mailbox.task_board.weekly_market_feedback = mailbox.market.details.feedback.take();
            return false;
        }
        mailbox.task_board.weekly_market_feedback = None;
        true
    }

    #[cfg(bevy_shell)]
    pub(crate) fn market_cancel_open_book(&self) {
        details::cancel_open_book(&mut lock(&self.mailbox).market);
    }
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    query: Query,
) -> bool {
    let Some(command) = details::request(&mut mailbox.market, query) else {
        return false;
    };
    send(mailbox, commands, command)
}

fn send(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: oteryn_client_runtime::raw_feature::FeatureCommand,
) -> bool {
    if commands.send(PlayCommand::Feature(command)).is_err() {
        mailbox.market.details.pending = None;
        mailbox.market.details.open_book_on_reply = false;
        mailbox.market.details.feedback = Some("The session has ended");
        return false;
    }
    true
}
impl Outbox {
    pub(crate) fn market_funds_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        if !mailbox.market.funds_pending {
            return;
        }
        mailbox.market.funds_pending = false;
        mailbox.market.funds = (result.status == oteryn_session::CommandStatus::Accepted)
            .then(|| oteryn_client_runtime::npc_shop::resources::decode_reply(&result.payload).ok())
            .flatten()
            .map(|r| (r.carried_gold, r.bank_gold));
    }
    #[cfg(all(test, bevy_shell))]
    pub(crate) fn bevy_market_resources_selected(&self) {
        lock(&self.0).npc_shop.live.resources_selected = true;
    }
    pub(in crate::play) fn market_details_end(&self) {
        lock(&self.0).market.details = Default::default();
    }
    pub(in crate::play) fn market_details_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        let mailbox = &mut *mailbox;
        if mailbox.stash.open || !mailbox.task_board.open {
            details::cancel_open_book(&mut mailbox.market);
        }
        let carries_statistics = matches!(
            mailbox.market.details.pending,
            Some(Query::Book { .. } | Query::Statistics { .. })
        );
        let shortcut = mailbox.market.details.open_book_on_reply;
        let applied = details::apply(&mut mailbox.market, command, result.status, &result.payload);
        if shortcut && !applied && !mailbox.market.details.open_book_on_reply {
            mailbox.task_board.weekly_market_feedback = mailbox.market.details.feedback.take();
        }
        if applied
            && carries_statistics
            && let Some(stats) = &mailbox.market.details.statistics
        {
            let (id, price) = (stats.definition, stats.average);
            #[cfg(bevy_shell)]
            mailbox.screen_loot.market_price(id, price);
            mailbox.refresh_loot_quote(id, price, oteryn_client_ui::analyser::PriceSource::Market);
        }
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_market_initialize(&self, selected: bool) {
        self.market_initialize(selected);
    }
    pub(crate) fn bevy_market_reply(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_session::GatedCommandResult,
    ) {
        self.market_details_result(command, result);
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_market_response(
        &self,
        response: &oteryn_client_runtime::market::MarketResponse,
    ) {
        self.market_result(response);
    }
}
