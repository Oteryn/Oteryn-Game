//! The first owner of a USE: memory. What it does not answer goes to the owners that read and
//! write the database, and those need everything saved that the player was shown before.
use super::*;
use crate::gameplay_transport::item_use::from_memory::{CarriedUse, StoredItems};
use oteryn_protocol_oteryn::world_object::MapUseTarget;

/// What a USE takes from the carried items, if it is a use of a carried item at all.
fn carried_use(intent: &UseIntent, view: Option<&SessionItemView>) -> Option<CarriedUse> {
    if intent.use_with.is_some() || intent.use_with_position.is_some() {
        return None;
    }
    let source = match intent.target {
        UseTarget::Item(handle) => view?.resolve(handle),
        UseTarget::ItemByDefinition(definition) if intent.use_with_map_item.is_none() => {
            return Some(CarriedUse::Definition(definition));
        }
        _ => return None,
    };
    match (source, &intent.use_with_map_item) {
        (None, None) => Some(CarriedUse::Gone),
        (Some(source @ ItemKey::Instance(_)), None) => Some(CarriedUse::Item(source)),
        (Some(source @ ItemKey::Instance(_)), Some(MapUseTarget::Item(target))) => {
            match view?.resolve(*target)? {
                target @ ItemKey::Instance(_) => Some(CarriedUse::Pour(source, target)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `None` hands the USE on, and nothing has happened. No owner behind this can refuse a repeated
/// command from its gate, so the receipt is looked for once more: the first look is left out while
/// memory knows the carried items, and that could have ended since.
pub(super) async fn answer<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    intent: Option<&UseIntent>,
    item_view: Option<&SessionItemView>,
) -> Result<Option<Dispatch>, WriteState> {
    let selected = &admitted.continuity.selected_capabilities;
    if selected.contains(CAPABILITY_ITEM_USE_V1)
        && let Some(source) = intent.and_then(|intent| carried_use(intent, item_view))
        && let Some(outcome) = authority
            .use_from_memory(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                source,
            )
            .await
    {
        return Ok(Some(Dispatch::Use(outcome)));
    }
    match authority.before_stored_items(*admitted).await {
        StoredItems::NothingRemembered => return Ok(None),
        StoredItems::Behind => return Ok(Some(Dispatch::Use(UseOutcome::rejected()))),
        StoredItems::Saved => {}
    }
    let deadline = tokio::time::Instant::now() + transport::COMMAND_HOLDER_WINDOW;
    match super::super::receipt::replay(authority, admitted, command, deadline).await {
        Ok(transport::ReceiptOutcome::Committed(dispatch)) => Ok(Some(dispatch)),
        Ok(transport::ReceiptOutcome::NotIssued) => Ok(None),
        Ok(transport::ReceiptOutcome::ReceiptReadFailed(failure)) => {
            Err(WriteState::ReceiptReadFailed(failure))
        }
        Ok(transport::ReceiptOutcome::IssuedUnknown(original)) => {
            Err(WriteState::IssuedUnknown(original))
        }
        Err(busy) => Ok(Some(Dispatch::Retry(busy))),
    }
}
