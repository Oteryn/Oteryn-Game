use super::{Action, Panel};
use oteryn_client_runtime::discovery::quick_loot::{
    CAPABILITY_QUICK_LOOT_DESTINATIONS_V1, COMMAND_TYPE_QUICK_LOOT_DESTINATIONS, QuickLootAction,
    QuickLootCategory, QuickLootRecipient, QuickLootRequest, decode_quick_loot_destinations,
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
    let wire = QuickLootRequest {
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
    let payload = match handle {
        Some(handle) => encode_quick_loot_view_request(&wire, handle),
        None => encode_quick_loot_request(&wire),
    }
    .ok()?;
    panel.pending = Some(Action::Managed(edit));
    panel.feedback = tr!("Waiting for the server").into();
    Some(FeatureCommand {
        capability: CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
        kind: action.command_type(),
        payload,
    })
}

pub fn apply_destination_result(panel: &mut Panel, command: u32, reply: &GatedCommandResult) {
    if command != COMMAND_TYPE_QUICK_LOOT_DESTINATIONS
        || !matches!(panel.pending, Some(Action::Managed(_)))
    {
        return;
    }
    let review = panel.pending.take() == Some(Action::Managed(DestinationEdit::Review));
    if matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        if review {
            if let Ok(saved) = decode_quick_loot_destinations(&reply.payload) {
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
    panel.feedback = tr!("Loot request refused or invalid reply; try again").into();
}
