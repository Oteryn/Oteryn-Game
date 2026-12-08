//! Refresh the catalogue after a confirmed bid, using its existing query and receipt.
use crate::play::{
    PlayLink,
    feature_0049_house::input::exchange::{self, Reservation},
    mailbox::{lock, logout::ExchangeSlot},
};
use oteryn_client_runtime::house;
use oteryn_session::property_services::house::{HouseAction, decode_house_intent};

impl PlayLink {
    pub(crate) fn refresh_house_auction_after_bid(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() {
            if !mailbox.owns_exchange_slot(ExchangeSlot::House) {
                let panel = &mut mailbox.properties.house.model;
                panel.committed_intent = None;
                panel.bid_refresh_next = None;
            }
            return;
        }
        let panel = &mut mailbox.properties.house.model;
        if !panel.selected || panel.pending.is_some() {
            return;
        }
        let committed = panel
            .committed_intent
            .take()
            .and_then(|command| decode_house_intent(&command.payload).ok())
            .filter(|intent| {
                intent.world == panel.world && matches!(intent.action, HouseAction::Bid(_))
            });
        let (target, after) = if let Some(bid) = committed {
            panel.bid_refresh_next = None;
            // A bid can extend the deadline and move the house off its auction page.
            // Read in house-key order from the nearest cursor we have already seen.
            let after = panel
                .page
                .rows
                .iter()
                .map(|row| &row.house)
                .filter(|house| **house < bid.house)
                .max()
                .cloned();
            (bid.house, after)
        } else if let Some((target, cursor)) = panel.bid_refresh_next.take() {
            (target, Some(cursor))
        } else {
            return;
        };
        if !panel.page.rows.iter().any(|row| row.house == target) {
            return;
        }
        let query = house::query(panel.world, &panel.town, after.as_deref());
        match query {
            Ok(command) => {
                let mut prepared = mailbox.properties.house.clone();
                prepared.model.bid_refresh = Some((target, command.clone()));
                prepared.model.pending_after = after;
                prepared.model.pending = Some(command.clone());
                exchange::enqueue(
                    &mut mailbox,
                    &self.commands,
                    command,
                    Reservation::Catalogue(Box::new(prepared)),
                    false,
                );
            }
            Err(error) => panel.feedback = error.into(),
        }
    }
}
