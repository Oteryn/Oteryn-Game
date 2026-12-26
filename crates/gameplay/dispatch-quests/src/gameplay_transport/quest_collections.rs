//! Native inventory moves and reward MINTs drive read-only imported COLLECT predicates.

use crate::durability::DurabilityError;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::durability::quest_state::collect_outcome::{
    CollectProbe, CollectProbeStage, CollectTrackGuard, RecoverableCollectReceipt,
    with_collect_probe,
};
use crate::foundation::{ExactActorRef, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
use std::sync::Arc;

pub async fn after_reward(owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>, command: UseCommand) {
    let _ = after_inventory_change(owner, command, false).await;
}

pub fn collect_probe(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    command: &UseCommand,
) -> Option<Arc<CollectProbe>> {
    let catalogue = owner.quest_catalogue.as_ref()?;
    let bindings = catalogue.authored_bindings()?;
    let fence = command.item_fence?;
    if matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
        return None;
    }
    let stages: Vec<_> = bindings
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
    (!stages.is_empty()).then(|| Arc::new(CollectProbe { stages }))
}

/// Whether `carried` holds all items of some authored collection. Only then can a move complete
/// the Collect stage of it, which its transaction decides from the stored tracks and level.
pub fn carries_a_collection(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    carried: &crate::durability::item_use::ItemUseInventory,
) -> bool {
    let Some(bindings) = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.authored_bindings())
    else {
        return false;
    };
    let mut held = std::collections::BTreeMap::<&str, u64>::new();
    for item in carried
        .backpack
        .iter()
        .flat_map(|backpack| &backpack.entries)
        .chain(carried.nested.iter().map(|(_, entry)| entry))
        .map(|entry| &entry.item)
        .chain(&carried.equipment)
        .chain(carried.backpack.iter().map(|backpack| &backpack.backpack))
    {
        *held
            .entry(item.definition.production_key.as_str())
            .or_default() += u64::from(item.quantity);
    }
    bindings
        .quests
        .iter()
        .flat_map(|quest| &quest.stages)
        .any(|stage| {
            let Trigger::Collect { collection } = &stage.trigger else {
                return false;
            };
            collection.items.iter().all(|wanted| {
                held.get(wanted.item.as_str())
                    .is_some_and(|held| *held >= u64::from(wanted.count))
            })
        })
}

/// Reconstruct only from a proven legacy receipt, then settle the original command's rows.
pub async fn finish_replayed_move(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: ExactActorRef,
    command: UseCommand,
    receipt: RecoverableCollectReceipt,
    park_on_busy: bool,
) -> Result<(), DurabilityError> {
    if let Some(probe) = collect_probe(owner, &command)
        && let Some(fence) = command.item_fence
        && let Ok(id) = crate::foundation::CommandId::new(command.command_id)
    {
        with_collect_probe(
            Some(probe),
            owner.root.probe_recovered_quest_collect(
                owner.character,
                owner.holder,
                fence,
                crate::foundation::CommandRef::new(command.game_session_id, id),
                receipt,
            ),
        )
        .await
        .map_err(
            oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::progression_failure,
        )
        .inspect_err(|error| {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "quest_collect_receipt_recovery_deferred reason={error:?}"
            ));
        })?;
    }
    after_move_inner(owner, actor, command, park_on_busy).await
}

pub async fn after_move(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    after_move_inner(owner, actor, command, false).await.is_ok()
}

pub async fn after_move_inner(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: ExactActorRef,
    command: UseCommand,
    park_on_busy: bool,
) -> Result<(), DurabilityError> {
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
        return Ok(());
    }
    after_inventory_change(owner, command, park_on_busy).await
}

pub async fn after_inventory_change(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    command: UseCommand,
    park_on_busy: bool,
) -> Result<(), DurabilityError> {
    let Some(item_fence) = command.item_fence else {
        return Ok(());
    };
    let Ok(command_id) = crate::foundation::CommandId::new(command.command_id) else {
        return Ok(());
    };
    let origin = crate::foundation::CommandRef::new(command.game_session_id, command_id);
    // Custody is already committed. Settle only this command's rows and leave
    // deferred payments to the owner cadence. Live receipt replay can park on checkout.
    match settle_owed_collects_inner(owner, command.game_session_id, Some((item_fence, origin)))
        .await
    {
        Ok(true) => {}
        Ok(false) => owner.host.schedule_quest_refresh(command.game_session_id),
        Err(error) => {
            defer_payment(owner, command.game_session_id, &error);
            if park_on_busy && error.is_holder_unavailable() {
                return Err(error);
            }
        }
    }
    Ok(())
}

pub async fn settle_owed_collects(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: crate::foundation::GameSessionId,
) -> bool {
    match settle_owed_collects_inner(owner, session, None).await {
        Ok(settled) => settled,
        Err(error) => {
            defer_payment(owner, session, &error);
            false
        }
    }
}

pub fn defer_payment(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: crate::foundation::GameSessionId,
    error: &DurabilityError,
) {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "quest_collect_owed_kept reason={error:?}"
    ));
    owner.host.schedule_quest_refresh(session);
}

pub async fn settle_owed_collects_inner(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: crate::foundation::GameSessionId,
    command: Option<(
        crate::durability::item_transfer::CurrentCharacterItemFence,
        crate::foundation::CommandRef,
    )>,
) -> Result<bool, DurabilityError> {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return Ok(true);
    };
    let Some(fence) = owner.current_quest_fence_durable(session).await? else {
        return Ok(true);
    };
    if let Some((item_fence, _)) = command
        && fence.item_fence() != item_fence
    {
        return Ok(false);
    }
    if matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
        return Ok(true);
    }
    let owed = match command {
        Some((item_fence, origin)) => {
            owner
                .root
                .read_command_owed_quest_collects(item_fence.character_id, origin)
                .await
        }
        None => {
            owner
                .root
                .read_owed_quest_collects(fence.character_id, 64)
                .await
        }
    }?;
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
        match outcome.map_err(
            oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::progression_failure,
        )? {
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_) => {
                paid = true;
            }
            QuestTransitionOutcome::Refused(_) => {}
            QuestTransitionOutcome::ObligationClosed => {
                owner.host.schedule_quest_refresh(session);
                return Ok(false);
            }
        }
    }
    if paid {
        owner.host.refresh_quest_session(session, false).await;
    }
    if owed.len() == 64 {
        owner.host.schedule_quest_refresh(session);
    }
    Ok(true)
}
