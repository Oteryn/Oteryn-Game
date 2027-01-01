use crate::play::{
    Outbox,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::player_trade::{PlayerTradeResponse, TradeItems, player_trade};
use oteryn_client_ui::player_trade::PlayerTradePanel;
use oteryn_session::SessionEvent;
impl Outbox {
    pub(in crate::play) fn player_trade_initialize(
        &self,
        selected: bool,
        state: Option<player_trade::State>,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.player_trade.selected = selected;
        mailbox.player_trade.show_requested = state
            .as_ref()
            .is_some_and(|state| matches!(state.phase, 1..=3));
        mailbox.player_trade.state = state;
        mailbox.player_trade.partner =
            oteryn_client_ui::player_trade::picker::active_partner(&mailbox.player_trade);
    }
    pub(in crate::play) fn player_trade_items(&self, items: TradeItems) {
        lock(&self.0).player_trade.items = items;
    }
    pub(in crate::play) fn player_trade_result(&self, response: &PlayerTradeResponse) {
        let mut mailbox = lock(&self.0);
        let running = running(&mailbox.player_trade);
        oteryn_client_ui::player_trade::apply_result(&mut mailbox.player_trade, response);
        mailbox.player_trade_ended(running);
    }
    pub(in crate::play) fn player_trade_container_result(
        &self,
        response: &oteryn_session::GatedCommandResult,
    ) {
        use oteryn_session::container_tree::{
            ContainerViewOutcome as O, decode_container_view_result,
        };
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.player_trade;
        panel.items.pending = false;
        panel.feedback = Some(match decode_container_view_result(&response.payload) {
            Ok(O::Opened | O::Closed) => tr!("Container updated"),
            Ok(O::TooFar) => tr!("Move closer to the container"),
            Ok(O::NotAContainer) => tr!("This item is not a container"),
            Ok(O::TooManyViews) => tr!("Close a container first"),
            _ => tr!("That container is no longer available"),
        });
    }
}

fn running(panel: &PlayerTradePanel) -> bool {
    let state = panel.state.as_ref();
    state.is_some_and(|state| matches!(state.phase, 1..=3))
}

impl Mailbox {
    /// A trade that ended closes its window, and the game window says why.
    fn player_trade_ended(&mut self, was_running: bool) {
        let panel = &mut self.player_trade;
        if !was_running || running(panel) {
            return;
        }
        panel.open = false;
        panel.show_requested = false;
        #[cfg(bevy_shell)]
        {
            let message = panel.state.as_ref().map(|state| state.message.clone());
            let said = message.filter(|message| !message.is_empty());
            if let Some(text) = said.or_else(|| panel.feedback.map(str::to_owned)) {
                self.window_notice(
                    crate::play::feature_local_text_messages::view::NoticeKind::System,
                    text,
                );
            }
        }
    }

    pub(in crate::play) fn player_trade_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            let running = running(&self.player_trade);
            reduce(&mut self.player_trade, event);
            self.player_trade_ended(running);
        }
    }
}

fn reduce(panel: &mut PlayerTradePanel, event: &SessionEvent) {
    match event {
        SessionEvent::Inventory(update) => panel.items.inventory = update.value.clone(),
        SessionEvent::OpenContainer(update) => panel.items.corpse = update.value.clone(),
        SessionEvent::ContainerViews(update) => panel.items.containers = update.value.clone(),
        SessionEvent::PlayerTrade(update) => {
            oteryn_client_ui::player_trade::apply_projection(panel, &update.value);
        }
        _ => {}
    }
}

pub(in crate::play) fn initial_items<S: oteryn_session::SessionStream>(
    session: &oteryn_session::Session<S>,
) -> TradeItems {
    oteryn_client_runtime::player_trade::TradeItems {
        inventory: session.inventory().cloned().unwrap_or_default(),
        corpse: session.open_container().cloned().unwrap_or_default(),
        containers: session.container_views().cloned().unwrap_or_default(),
        can_open: session.is_selected(14),
        pending: false,
    }
}
