use super::{Action, Panel};
use oteryn_client_runtime::discovery::quick_loot::{
    CAPABILITY_QUICK_LOOT_DESTINATIONS_V1, COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
    COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE, QuickLootAction, QuickLootCategory, QuickLootRecipient,
    QuickLootRequest, decode_quick_loot_destinations, decode_quick_loot_result,
    encode_quick_loot_request, encode_quick_loot_view_request,
};
use oteryn_client_runtime::inventory::ItemHandle;
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationKind {
    Loot,
    Obtain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationEdit {
    Review,
    ToggleFallback,
    Distribute(ItemHandle),
    Set(
        DestinationKind,
        Option<QuickLootCategory>,
        Option<ItemHandle>,
    ),
    Clear(DestinationKind, Option<QuickLootCategory>),
}

pub fn destination_request(panel: &mut Panel, edit: DestinationEdit) -> Option<FeatureCommand> {
    if !panel.destinations_selected || panel.pending.is_some() {
        return None;
    }
    let (action, category, recipient, handle) = match edit {
        DestinationEdit::Review => (QuickLootAction::ReviewDestinations, None, None, None),
        DestinationEdit::ToggleFallback => (QuickLootAction::AssignLoot, None, None, None),
        DestinationEdit::Distribute(handle) => {
            (QuickLootAction::Distribute, None, None, Some(handle))
        }
        DestinationEdit::Set(kind, category, handle) => {
            let action = match kind {
                DestinationKind::Loot => QuickLootAction::AssignLoot,
                DestinationKind::Obtain => QuickLootAction::AssignObtain,
            };
            let recipient = if handle.is_some() {
                QuickLootRecipient::Container
            } else {
                QuickLootRecipient::MainContainer
            };
            (action, category, Some(recipient), handle)
        }
        DestinationEdit::Clear(kind, category) => {
            let action = match kind {
                DestinationKind::Loot => QuickLootAction::UnassignLoot,
                DestinationKind::Obtain => QuickLootAction::UnassignObtain,
            };
            (action, category, None, None)
        }
    };
    let mut wire = QuickLootRequest {
        action,
        category,
        recipient,
        corpse: None,
        recipient_id: None,
        fallback_to_main: action == QuickLootAction::AssignLoot
            && panel.saved_destinations.as_ref()?.fallback_to_main,
        filter_mode: None,
        filter_definition_ref: None,
    };
    if edit == DestinationEdit::ToggleFallback {
        let saved = panel.saved_destinations.as_ref()?;
        let current = saved.loot.iter().find(|entry| entry.category.is_none())?;
        wire.recipient = Some(current.recipient);
        wire.recipient_id = current.recipient_id;
        wire.fallback_to_main = !saved.fallback_to_main;
    }
    let payload = match handle {
        Some(handle) => encode_quick_loot_view_request(&wire, handle),
        None => encode_quick_loot_request(&wire),
    }
    .ok()?;
    if edit != DestinationEdit::Review {
        panel.assigned = match edit {
            DestinationEdit::Set(kind, category, Some(bag)) => Some((kind, category, bag)),
            _ => None,
        };
    }
    panel.pending = Some(Action::Managed(edit));
    panel.feedback.clear();
    Some(FeatureCommand {
        capability: CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
        kind: action.command_type(),
        payload,
    })
}

pub fn apply_destination_result(panel: &mut Panel, command: u32, reply: &GatedCommandResult) {
    let Some(Action::Managed(edit)) = panel.pending.as_ref() else {
        return;
    };
    let distribute = matches!(edit, DestinationEdit::Distribute(_));
    let expected = if distribute {
        COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE
    } else {
        COMMAND_TYPE_QUICK_LOOT_DESTINATIONS
    };
    if command != expected {
        return;
    }
    let review = *edit == DestinationEdit::Review;
    panel.pending = None;
    if matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        if distribute {
            if let Ok(result) = decode_quick_loot_result(&reply.payload) {
                let moved = result.items.iter().filter(|item| item.accepted).count();
                panel.feedback = format!("Distributed {moved} of {} items", result.items.len());
                return;
            }
        } else if review {
            if let Ok(saved) = decode_quick_loot_destinations(&reply.payload) {
                // The server names a container by its own number: the first answer after the
                // player chose one tells which number the chosen container has.
                if let Some((kind, category, bag)) = panel.assigned.take()
                    && let Some(id) = match kind {
                        DestinationKind::Loot => &saved.loot,
                        DestinationKind::Obtain => &saved.obtain,
                    }
                    .iter()
                    .find(|entry| entry.category == category)
                    .and_then(|entry| entry.recipient_id)
                {
                    panel.bags.insert(id, bag);
                }
                panel.saved_destinations = Some(saved);
                panel.feedback.clear();
                return;
            }
        } else if reply.payload.is_empty() {
            panel.saved_destinations = None;
            panel.destinations_refresh = true;
            return;
        }
    }
    panel.assigned = None;
    panel.feedback = tr!("Sorry, not possible.").into();
}
