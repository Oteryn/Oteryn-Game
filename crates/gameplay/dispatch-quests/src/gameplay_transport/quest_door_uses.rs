//! Bind a native door opening and settle it with its quest transition.

use crate::durability::DurabilityError;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::quest_state::native_doors::NativeQuestDoorOpening;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::door::KeyDoorOpening;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_door_uses::Receipt;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::Arc;

pub fn settle(
    receipt: &Receipt,
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    committed: bool,
) -> Option<()> {
    let map = owner.host.bundle_map()?;
    if &receipt.durable.placement[..32] == map.overlay.base().digest().as_slice() {
        map.facts
            .doors()
            .settle_key_opening(receipt.opening, committed);
    }
    Some(())
}

#[allow(clippy::result_unit_err)]
pub fn prepare(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    fence: CurrentCharacterGameplayFence,
    command: UseCommand,
    key_instance: [u8; 16],
    placement: &[u8],
    opening: KeyDoorOpening,
) -> Result<Option<Arc<Receipt>>, ()> {
    let placement: [u8; 40] = placement.try_into().map_err(|_| ())?;
    if placement[32..] != opening.placement_key().to_be_bytes()
        || command.game_session_id != fence.game_session_id
        || command.item_fence != Some(fence.item_fence())
    {
        return Err(());
    }
    let catalogue = owner.quest_catalogue.as_ref().ok_or(())?;
    let bindings = catalogue.authored_bindings().ok_or(())?;
    let keys = {
        let sessions = owner.states.quest_sessions.lock().map_err(|_| ())?;
        let copy = sessions
            .get(&command.game_session_id)
            .and_then(|state| state.copy.as_ref())
            .ok_or(())?;
        bindings.door_use_candidates(catalogue, copy.tracks(), &placement, opening.key_number())
    };
    let key = match keys.as_slice() {
        [] => return Ok(None),
        [key] if opening.can_settle() => key,
        _ => return Err(()),
    };
    let hash = catalogue
        .transition(key)
        .and_then(|transition| catalogue.definition_hash(&transition.quest))
        .ok_or(())?;
    let captured = Arc::new(Receipt {
        durable: NativeQuestDoorOpening {
            transition: key.clone(),
            placement,
            key_instance,
            key_number: opening.key_number(),
            door_revision: opening.revision(),
            observed_character_revision: fence.expected_character_revision.get(),
            definition_hash: hash,
        },
        opening,
    });
    owner
        .host.bind_use_receipt_owner(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::QuestDoor(
                fence.item_fence(),
                Arc::clone(&captured),
            )),
        )
        .then_some(Some(captured))
        .ok_or(())
}

pub async fn after_opening(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    fence: CurrentCharacterGameplayFence,
    command: UseCommand,
    captured: &Receipt,
) -> UseDisposition {
    let (Some(catalogue), Ok(ordinal)) = (
        owner.quest_catalogue.as_ref(),
        CommandId::new(command.command_id),
    ) else {
        settle(captured, owner, false);
        return UseDisposition::Rejected;
    };
    let reference = CommandRef::new(command.game_session_id, ordinal);
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let outcome = slot
        .commit_native_quest_door(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestCause::Command(reference),
            &captured.durable,
            Arc::clone(catalogue),
        )
        .await;
    drop(slot);
    match outcome {
        Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)) => {
            settle(captured, owner, true);
            owner
                .host
                .refresh_quest_session(command.game_session_id, false)
                .await;
            UseDisposition::Committed
        }
        Err(
            error @ CharacterProgressionError::Unavailable(
                DurabilityError::CommitOutcomeUnknown
                | DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::RootTaskFailed,
            ),
        ) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "quest_door_observation_uncertain reason={error:?}"
            ));
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
            UseDisposition::Rejected
        }
        refused => {
            settle(captured, owner, false);
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "quest_door_observation_refused reason={refused:?}"
            ));
            owner.host.schedule_quest_refresh(command.game_session_id);
            UseDisposition::Rejected
        }
    }
}
