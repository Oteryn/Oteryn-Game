//! Common fenced/sequenced commit path for native quest observations.

use crate::durability::DurabilityError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmissionRefusal, UseCommand};
use std::sync::Arc;

pub async fn commit_keys(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: ExactActorRef,
    command: UseCommand,
    keys: Vec<String>,
    park_on_busy: bool,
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
    let mut budget = None;
    for key in keys {
        let request = QuestTransitionRequest {
            transition_key: key,
            cause: QuestCause::Command(CommandRef::new(command.game_session_id, ordinal)),
        };
        loop {
            let fence = match owner
                .current_quest_fence_durable(command.game_session_id)
                .await
            {
                Ok(Some(fence)) => fence,
                Err(error) if park_on_busy => {
                    if retry_busy(owner, &mut budget, &error).await {
                        continue;
                    }
                    return false;
                }
                _ => {
                    owner.host.schedule_quest_refresh(command.game_session_id);
                    return false;
                }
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
                    request.clone(),
                    Arc::clone(catalogue),
                    &owner.premium_coordinator,
                )
                .await;
            drop(slot);
            match outcome {
                Ok(
                    QuestTransitionOutcome::Committed(_)
                    | QuestTransitionOutcome::AlreadyCommitted(_),
                ) => {
                    owner
                        .host
                        .refresh_quest_session(command.game_session_id, false)
                        .await;
                    break;
                }
                Ok(_) => break,
                Err(error) => {
                    if park_on_busy
                        && let CharacterProgressionError::Unavailable(error) = &error
                        && retry_busy(owner, &mut budget, error).await
                    {
                        continue;
                    }
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                        "quest_stage_observation_refused reason={error:?}"
                    ));
                    owner.host.schedule_quest_refresh(command.game_session_id);
                    return false;
                }
            }
        }
    }
    true
}

pub async fn retry_busy<'r>(
    owner: &QuestOwner<'_, 'r, '_, '_, impl QuestHost>,
    budget: &mut Option<AdmissionRetryBudget<'r>>,
    error: &DurabilityError,
) -> bool {
    let Some(busy) = oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(error)
    else {
        return false;
    };
    let budget = budget.get_or_insert_with(|| AdmissionRetryBudget::for_item_command(owner.root));
    if budget
        .retries_unavailable(AdmissionRefusal::Unavailable)
        .await
    {
        return true;
    }
    oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
    false
}
