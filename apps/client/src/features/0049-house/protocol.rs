//! Refresh the catalogue after a confirmed bid, using its existing query and receipt.
use crate::{
    combat_input::PlayCommand,
    play::{PlayLink, mailbox::lock},
};
use oteryn_client_runtime::house;
use oteryn_session::property_services::house::{HouseAction, decode_house_intent};

impl PlayLink {
    pub(crate) fn refresh_house_auction_after_bid(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() {
            mailbox.properties.house.model.committed_intent = None;
            return;
        }
        let panel = &mut mailbox.properties.house.model;
        if !panel.selected || panel.pending.is_some() {
            return;
        }
        let Some(bid) = panel
            .committed_intent
            .take()
            .and_then(|command| decode_house_intent(&command.payload).ok())
            .filter(|intent| {
                intent.world == panel.world && matches!(intent.action, HouseAction::Bid(_))
            })
        else {
            return;
        };
        let Some(index) = panel
            .page
            .rows
            .iter()
            .position(|row| row.house == bid.house)
        else {
            return;
        };
        // A name-ordered query after the previous row can retrieve the bid house even in a
        // collected catalogue. For auction order, refresh the displayed page instead.
        let query = if panel.auction_order {
            house::auction_query(panel.world, &panel.town, panel.page_after.as_deref())
        } else {
            let previous = index
                .checked_sub(1)
                .map(|index| panel.page.rows[index].house.as_str())
                .or(panel.page_after.as_deref());
            house::query(panel.world, &panel.town, previous)
        };
        match query {
            Ok(command) => {
                if self
                    .commands
                    .send(PlayCommand::Feature(command.clone()))
                    .is_ok()
                {
                    panel.bid_refresh = Some(command.clone());
                    panel.pending = Some(command);
                } else {
                    panel.feedback = tr!("The session has ended").into();
                }
            }
            Err(error) => panel.feedback = error.into(),
        }
    }
}
