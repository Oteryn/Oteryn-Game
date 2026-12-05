//! Native inventory moves and reward MINTs drive read-only imported COLLECT predicates.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::foundation::{ExactActorRef, RuntimeScopeRefV1};
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
use std::sync::Arc;

use crate::durability::quest_state::QuestTransitionOutcome;
use crate::durability::quest_state::collect_outcome::{
    CollectProbe, CollectProbeStage, CollectTrackGuard,
};

pub(super) use after_inventory_change as after_reward;

pub(super) fn collect_probe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: &UseCommand,
) -> Option<Arc<CollectProbe>> {
    let catalogue = owner.quest_catalogue.as_ref()?;
    let bindings = catalogue.authored_bindings()?;
    let fence = command.item_fence?;
    if matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
        return None;
    }
    let stages = bindings
        .quests
        .iter()
        .flat_map(|quest| {
            quest.stages.iter().filter_map(|stage| {
                let Trigger::Collect { collection } = &stage.trigger else {
                    return None;
                };
                let guards: Option<Vec<_>> = collection
                    .storage
                    .iter()
                    .map(|guard| {
                        catalogue
                            .track(&guard.track)
                            .map(|track| CollectTrackGuard {
                                key: guard.track.clone(),
                                initial: track.initial,
                                minimum: guard.minimum,
                                maximum: guard.maximum,
                            })
                    })
                    .collect();
                let admission = quest.admission.as_ref();
                Some(CollectProbeStage {
                    collection: collection.as_ref().clone(),
                    guards: guards?,
                    minimum_level: admission.map_or(0, |value| value.minimum_level),
                    prerequisites: admission
                        .into_iter()
                        .flat_map(|value| &value.prerequisites)
                        .map(|required| required.quest.clone())
                        .collect(),
                })
            })
        })
        .collect();
    Some(Arc::new(CollectProbe { stages }))
}

pub(super) async fn after_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    // Named Houses use an Instance fence, but retain the original Channel actor.
    // Their durable item receipts cannot drive the non-House quest writer.
    // The matching resident and lease remain available during receipt recovery.
    if let Some(fence) = command.item_fence
        && fence.game_session_id == command.game_session_id
        && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
        && owner
            .runtime
            .lock()
            .await
            .house_actor_state(actor, command.game_session_id)
            .is_ok_and(|state| {
                state.scope == fence.runtime_scope
                    && state.generation == fence.scope_ownership_generation
                    && state.lease.generation() == fence.character_lease_generation
                    && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
            })
    {
        return true;
    }
    after_inventory_change(owner, actor, command).await
}

pub(super) async fn after_inventory_change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    settle_owed_collects(owner, command.game_session_id).await
}

pub(super) async fn settle_owed_collects(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> bool {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return true;
    };
    let fence = match owner.current_quest_fence_durable(session).await {
        Ok(Some(fence)) => fence,
        Ok(None) => return true,
        Err(_) => {
            owner.schedule_quest_refresh(session);
            return false;
        }
    };
    if matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
        return true;
    }
    let owed = match owner
        .root
        .read_owed_quest_collects(fence.character_id, 64)
        .await
    {
        Ok(owed) => owed,
        Err(_) => {
            owner.schedule_quest_refresh(session);
            return false;
        }
    };
    let mut paid = false;
    for row in &owed {
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .pay_owed_quest_collect(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                row.origin,
                row.transition_key.clone(),
                Arc::clone(catalogue),
                &owner.premium_coordinator,
            )
            .await;
        drop(slot);
        match outcome {
            Ok(
                QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_),
            ) => paid = true,
            Ok(QuestTransitionOutcome::Refused(_)) => {}
            Ok(QuestTransitionOutcome::ObligationClosed) => {
                owner.schedule_quest_refresh(session);
                return false;
            }
            Err(error) => {
                super::operator_event(&format!("quest_collect_owed_kept reason={error:?}"));
                owner.schedule_quest_refresh(session);
                return false;
            }
        }
    }
    if paid {
        owner.refresh_quest_session(session, false).await;
    }
    if owed.len() == 64 {
        owner.schedule_quest_refresh(session);
    }
    true
}
