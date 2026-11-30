//! Mission 02 stages a World USE and commits only Character-owned effects.
use super::*;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::quest_world_callback::QuestWorldToolContext;
use crate::durability::reward_claim_mint::QuestRewardAdmission;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::view::EntryFacts;

pub(super) struct Staged {
    pub actor: ExactActorRef,
    pub expected: MovementPositionSnapshot,
    pub key: u64,
    pub revision: u64,
    pub after: EntryFacts,
    pub cause: QuestCause,
    pub context: QuestWorldToolContext,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn commit_rookie_use(
        &self,
        map: &BundleMap,
        callback: &Callback,
        fence: CurrentCharacterGameplayFence,
        mut slot: RevisionSlot,
        staged: Staged,
    ) -> UseDisposition {
        let Some(catalogue) = &self.quest_catalogue else {
            return UseDisposition::Rejected;
        };
        let native = self
            .active_generation
            .and_then(|generation| generation.native_gameplay());
        let weights =
            native.map(|native| NativeItemWeights(native).with_wheel(self.premium_coordinator));
        let admission = callback
            .item_reward()
            .as_ref()
            .and(native.zip(weights.as_ref()))
            .map(|(native, weights)| QuestRewardAdmission {
                actor_conditions: None,
                carried_use: None,
                creature_use: None,
                peer_use: None,
                native,
                weights,
                fee_payment: None,
            });
        let outcome = slot
            .commit_world_callback_with_items_selected(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: staged.cause,
                },
                std::sync::Arc::clone(catalogue),
                None,
                staged.context.clone(),
                native,
                admission,
                &self.premium_coordinator,
            )
            .await;
        if matches!(outcome, Err(CharacterProgressionError::Unavailable(_))) {
            // The durable receipt may exist even when the acknowledgement is lost.
            return UseDisposition::Rejected;
        }

        let session = fence.game_session_id;
        let (runtime, states) = loop {
            let runtime = self.runtime.lock().await;
            if let Ok(states) = self.states.spell_states.try_lock() {
                break (runtime, states);
            }
            drop(runtime);
            drop(self.states.spell_states.lock().await);
        };
        let current_session = session_is_current(&runtime, staged.actor, fence);
        let current_placement = current_session
            && !states.is_dead(staged.actor)
            && states.spell_idle(&runtime, staged.actor, session)
            && runtime.read_actor_position(staged.actor) == Ok(staged.expected)
            && runtime.content_pin().frame_binding_digest().as_slice()
                == staged.context.placement_context.as_slice()
            && staged.context.content_revision
                == format!(
                    "sha256:{}",
                    hex(&runtime.content_pin().server_artifact_digest())
                )
            && map.facts.object_revision(staged.key) == staged.revision
            && matches(map, callback, staged.key);
        let owns_record = self
            .states
            .quest_callbacks
            .records
            .lock()
            .is_ok_and(|mut records| {
                if records
                    .get(&session)
                    .is_some_and(|record| record.cause == staged.cause)
                {
                    records.remove(&session);
                    true
                } else {
                    false
                }
            });
        let fresh = matches!(&outcome, Ok(QuestTransitionOutcome::Committed(_)));
        match outcome {
            Ok(
                QuestTransitionOutcome::Committed(committed)
                | QuestTransitionOutcome::AlreadyCommitted(committed),
            ) => {
                self.states.loop_ground.invalidate();
                if current_session && owns_record {
                    self.apply_committed_quest_copy(session, fresh, &committed);
                    self.schedule_quest_refresh(session);
                }
                if current_placement
                    && owns_record
                    && map.facts.apply_quest_callback(
                        staged.key,
                        staged.revision,
                        staged.after,
                        &[],
                        &[],
                        false,
                        None,
                    )
                    && fresh
                    && let Some(message) = callback.committed_message(&committed.changes)
                {
                    self.states.chat.push_quest_feedback(session, message);
                }
                drop(states);
                drop(runtime);
                drop(slot);
                if current_session && owns_record {
                    self.refresh_grizzly_kill_snapshot(session).await;
                    self.refresh_native_objective_snapshot(session).await;
                }
                UseDisposition::Committed
            }
            _ => {
                if current_placement
                    && owns_record
                    && let Some(message) = &callback.failure_message
                {
                    self.states.chat.push_quest_feedback(session, message);
                }
                UseDisposition::Rejected
            }
        }
    }
}

pub(super) fn session_is_current(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: CurrentCharacterGameplayFence,
) -> bool {
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}
