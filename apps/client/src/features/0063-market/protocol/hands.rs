//! Project the authoritative catalogue inspection into the loaded market page.
use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::{inspection, market::Described};

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub(crate) fn market_toggle_hands(&self, hand: u8) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.discovery.inspection.selected || !mailbox.market.open {
            return false;
        }
        let panel = &mut mailbox.market;
        panel.hand_filter = (panel.hand_filter != Some(hand)).then_some(hand);
        panel.hand_failed.clear();
        true
    }

    pub(crate) fn market_request_hand(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.market;
        if !panel.open
            || panel.hand_filter.is_none()
            || panel.hand_pending.is_some()
            || panel.describe_pending.is_some()
            || panel.details.pending.is_some()
        {
            return;
        }
        let Some(ware) = panel.details.items.iter().find(|w| {
            !panel.hand_positions.contains_key(&w.definition)
                && !panel.hand_failed.contains(&w.definition)
        }) else {
            return;
        };
        let Ok(payload) =
            inspection::encode_request(inspection::Request::Catalogue(ware.definition))
        else {
            return;
        };
        let query = FeatureCommand {
            capability: 132,
            kind: 153,
            payload,
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::Feature(query))
            .is_ok()
        {
            panel.hand_pending = Some(ware.definition);
        }
    }

    /// Asks for the name and the attributes of an item, once per item.
    pub(crate) fn market_describe(&self, definition: u32) {
        let mut mailbox = lock(&self.mailbox);
        let ready = mailbox.discovery.inspection.selected;
        let panel = &mut mailbox.market;
        // The answer to one lookup can serve the hand filter as well, so they never overlap.
        if !ready
            || !panel.open
            || panel.hand_pending.is_some()
            || panel.describe_pending.is_some()
            || panel.described.contains_key(&definition)
        {
            return;
        }
        let Ok(payload) = inspection::encode_request(inspection::Request::Catalogue(definition))
        else {
            return;
        };
        let query = FeatureCommand {
            capability: 132,
            kind: 153,
            payload,
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::Feature(query))
            .is_ok()
        {
            panel.describe_pending = Some(definition);
        }
    }
}

impl Outbox {
    pub(crate) fn trade_inspection_result(
        &self,
        command: &FeatureCommand,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let Ok(inspection::Request::Catalogue(definition)) =
            inspection::decode_request(&command.payload)
        else {
            return;
        };
        self.npc_weight_result(definition, result);
        self.item_name_result(definition, result);
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.market;
        let described = panel.describe_pending == Some(definition);
        let hand = panel.hand_pending == Some(definition);
        if !described && !hand {
            return;
        }
        if described {
            panel.describe_pending = None;
        }
        if hand {
            panel.hand_pending = None;
        }
        let Some(item) = (result.status == oteryn_session::CommandStatus::Accepted)
            .then(|| inspection::decode_reply(&result.payload).ok())
            .flatten()
            .and_then(|reply| {
                let [item] = <[_; 1]>::try_from(reply.items).ok()?;
                (reply.status == 1 && item.definition_ref == definition).then_some(item)
            })
        else {
            if described {
                panel.described.insert(definition, Default::default());
            }
            if hand {
                panel.hand_failed.insert(definition);
            }
            return;
        };
        if described {
            panel.described.insert(
                definition,
                Described {
                    name: item.name.clone(),
                    attributes: item.attributes.clone(),
                },
            );
        }
        if !hand {
            return;
        }
        let position = item
            .attributes
            .iter()
            .find(|(label, _)| label == "Body Position")
            .and_then(|(_, position)| match position.as_str() {
                "weapon hand" => Some(1),
                "both hands" => Some(2),
                _ => None,
            });
        panel.hand_positions.insert(definition, position);
    }
}
