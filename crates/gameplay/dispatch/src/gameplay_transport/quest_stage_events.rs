//! Common fenced/sequenced commit path for native quest observations.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use std::sync::Arc;

pub(super) async fn commit_keys(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    keys: Vec<String>,
) -> bool {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return true;
    };
    if keys.is_empty() {
        return true;
    }
    if owner
        .runtime
        .lock()
        .await
        .player_control_facts(actor, command.game_session_id)
        .is_err()
    {
        return false;
    }
    let Ok(ordinal) = CommandId::new(command.command_id) else {
        return false;
    };
    let mut notified = false;
    for key in keys {
        let Ok(Some(fence)) = owner.current_quest_fence(command.game_session_id).await else {
            return false;
        };
        if command.item_fence != Some(fence.item_fence()) {
            return false;
        }
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_quest_transition_with_admission(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: key,
                    cause: QuestCause::Command(CommandRef::new(command.game_session_id, ordinal)),
                },
                Arc::clone(catalogue),
                &owner.premium_coordinator,
            )
            .await;
        drop(slot);
        match outcome {
            Ok(
                outcome @ (QuestTransitionOutcome::Committed(_)
                | QuestTransitionOutcome::AlreadyCommitted(_)),
            ) => {
                notified =
                    notified || owner.publish_quest_commit(command.game_session_id, &outcome);
                owner
                    .refresh_quest_session(command.game_session_id, false)
                    .await
            }
            Ok(_) => {}
            Err(error) => {
                super::operator_event(&format!("quest_stage_observation_refused reason={error:?}"));
                owner.schedule_quest_refresh(command.game_session_id);
                return false;
            }
        }
    }
    true
}
