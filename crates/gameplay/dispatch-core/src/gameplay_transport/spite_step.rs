//! Core part of `gameplay_transport::spite_step`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod megalomania;
pub mod weeping;

use super::actor_spell::ChannelSpellStates;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::durability::quest_state::soul_war_source::SoulWarSourceAction;
use crate::durability::quest_state::soul_war_source::step::PreparedSpiteStep;
use crate::durability::quest_state::soul_war_source::step::SoulWarSourceStep;
use crate::durability::quest_state::soul_war_source::step::SourceStepKind;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::SourceActorReservation;
use crate::foundation::SourceActorReservationProof;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_quests::quest::soul_war::source_items as rule;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct SpiteStepState {
    pub creatures: Arc<crate::movement::monster_map::SourceCreatureStepQueue>,
    pub pending: Vec<PendingStep>,
    pub completed: Vec<(ExactActorRef, GameSessionId, u64)>,
    pub recovery: Vec<(ExactActorRef, GameSessionId, u64)>,
}

#[derive(Debug, Clone)]
pub struct PendingStep {
    pub movement: PreparedSpiteStep,
    pub reservation: SourceActorReservation,
    pub selected: Option<(SoulWarSourceStep, CurrentCharacterGameplayFence)>,
    pub completed_items: Vec<[u8; 16]>,
    pub fire_finished: bool,
    pub quest_finished: bool,
    pub weeping: Option<weeping::PendingWeeping>,
    pub megalomania: Option<megalomania::PendingMegalomania>,
}

impl SpiteStepState {
    pub fn next_due_us(&self) -> Option<u64> {
        self.recovery.iter().map(|(_, _, due)| *due).min()
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn drain_spite_recovery_notices(&self) {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_err() {
            return;
        }
        let now = self.owner_now().get();
        states.spite_steps.recovery.retain(|(actor, session, due)| {
            if runtime.player_control_facts(*actor, *session).is_err() {
                return false;
            }
            if *due > now {
                return true;
            }
            self.states.server_messages.send_current(
                *session,
                ServerMessage::Advance("Your soul has recovered!".into()),
            );
            false
        });
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn resolve_one_spite_step(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), super::LaneStepError> {
        use super::{CheckoutOutcome, CheckoutResult, LaneStepError};
        let pending = self
            .states
            .spell_states
            .lock()
            .await
            .spite_steps
            .pending
            .first()
            .cloned();
        let Some(mut pending) = pending else {
            return Ok(());
        };
        if pending.quest_finished {
            let selected = pending
                .movement
                .source_ground_steps()
                .iter()
                .find(|input| !pending.completed_items.contains(&input.item_instance_id()))
                .map(|input| input.kind());
            return match selected {
                Some(crate::durability::creature_source_items::SourceGroundStepKind::Weeping) => {
                    self.resolve_one_weeping_step(permit, pending).await
                }
                Some(_) => self.resolve_one_megalomania_step(permit, pending).await,
                None => {
                    let mut runtime = self.runtime.lock().await;
                    let mut states = self.states.spell_states.lock().await;
                    finish(&mut runtime, &mut states, &pending).map_err(super::LaneStepError::from)
                }
            };
        }
        if pending.selected.is_none() {
            let fence = self
                .current_quest_fence_durable(pending.movement.session())
                .await;
            let fence = match CheckoutResult::classify(fence).checkout_outcome() {
                CheckoutOutcome::Acquired(Some(fence)) => fence,
                CheckoutOutcome::Busy(busy) => return Err(LaneStepError::Busy(busy)),
                _ => return Err(LaneStepError::Unavailable),
            };
            if !pending.movement.matches_fence(&fence.item_fence()) {
                return Err(LaneStepError::Unavailable);
            }
            {
                let runtime = self.runtime.lock().await;
                runtime
                    .validate_source_actor_reservation(&pending.reservation, &pending.movement)
                    .map_err(|_| LaneStepError::Unavailable)?;
            }
            let read = self
                .root
                .read_standing_player_tile(
                    permit,
                    self.character,
                    self.holder,
                    fence.item_fence(),
                    pending.movement.content_digest(),
                    pending.movement.target().clone(),
                )
                .await
                .map_err(LaneStepError::classify_spell_item)?;
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            runtime
                .validate_source_actor_reservation(&pending.reservation, &pending.movement)
                .map_err(|_| LaneStepError::Unavailable)?;
            let native = self
                .active_generation
                .and_then(|generation| generation.native_gameplay())
                .ok_or(LaneStepError::Unavailable)?;
            let room = self
                .effective_rooms()
                .gate_field_step_ingress()
                .ok_or(LaneStepError::Unavailable)?;
            let selected = pending
                .movement
                .qualify_current_next(
                    &runtime,
                    native,
                    room,
                    &read,
                    &pending.completed_items,
                    pending.fire_finished,
                )
                .ok_or(LaneStepError::Unavailable)?;
            let Some(selected) = selected else {
                if pending.movement.source_ground_steps().is_empty() {
                    finish(&mut runtime, &mut states, &pending)
                        .map_err(|()| LaneStepError::Unavailable)?;
                } else {
                    pending.quest_finished = true;
                    let entry = states
                        .spite_steps
                        .pending
                        .iter_mut()
                        .find(|entry| {
                            entry.movement.event_identity() == pending.movement.event_identity()
                        })
                        .ok_or(LaneStepError::Unavailable)?;
                    *entry = pending;
                }
                return Ok(());
            };
            pending.selected = Some((selected, fence));
            let entry = states
                .spite_steps
                .pending
                .iter_mut()
                .find(|entry| entry.movement.event_identity() == pending.movement.event_identity())
                .ok_or(LaneStepError::Unavailable)?;
            *entry = pending.clone();
        }
        let (input, fence) = pending
            .selected
            .as_ref()
            .ok_or(LaneStepError::Unavailable)?;
        let catalogue = self
            .quest_catalogue
            .as_ref()
            .ok_or(LaneStepError::Unavailable)?;
        let action = SoulWarSourceAction::Step(input.clone());
        let request = action
            .request(fence)
            .map_err(|_| LaneStepError::Unavailable)?;
        if input.kind() == SourceStepKind::Remorse {
            // A known second Remorse must have a representable counter/icon
            // successor before its Item can commit. The physical reservation
            // keeps this same Player current across the detached SQL write.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            runtime
                .validate_source_actor_reservation(&pending.reservation, &pending.movement)
                .map_err(|_| LaneStepError::Unavailable)?;
            states
                .get(
                    &runtime,
                    pending.movement.actor(),
                    pending.movement.session(),
                )
                .ok_or(LaneStepError::Unavailable)?
                .stage_soul_war_torment_counter(0)
                .ok_or(LaneStepError::Unavailable)?;
        }
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        // Retain the original fence after selection. The sole writer reconciles
        // its immutable receipt BEFORE any fresh authority or Ground lookup.
        let result = slot
            .commit_soul_war_source_action(
                self.root,
                self.character,
                self.holder,
                *fence,
                action,
                Arc::clone(catalogue),
                Some((permit, input.context())),
            )
            .await;
        drop(slot);
        let committed = match &result {
            Ok(
                QuestTransitionOutcome::Committed(receipt)
                | QuestTransitionOutcome::AlreadyCommitted(receipt),
            ) => {
                let [change] = receipt.changes.as_slice() else {
                    return Err(LaneStepError::Unavailable);
                };
                if receipt.character_id != fence.character_id
                    || receipt.cause != request.cause
                    || receipt.transition_key != request.transition_key
                    || receipt.quest_key != rule::QUEST
                    || receipt.completes
                    || receipt.experience.is_some()
                {
                    return Err(LaneStepError::Unavailable);
                }
                Some(match input.kind() {
                    SourceStepKind::SpiteFire
                        if change.track == rule::SPITE_FIRE
                            && change.after
                                >= change
                                    .before
                                    .checked_add(56)
                                    .ok_or(LaneStepError::Unavailable)? =>
                    {
                        AppliedStep::Fire(
                            input
                                .recovery_remaining_micros(change.after)
                                .ok_or(LaneStepError::Unavailable)?,
                        )
                    }
                    SourceStepKind::Remorse
                        if change.track == rule::REMORSE
                            && matches!(change.before, 0 | 1)
                            && change.after == 1 - change.before =>
                    {
                        AppliedStep::Remorse {
                            reset: change.before == 1,
                        }
                    }
                    _ => return Err(LaneStepError::Unavailable),
                })
            }
            Err(CharacterProgressionError::Unavailable(error)) => {
                return Err(super::checkout_outcome(error)
                    .map_or(LaneStepError::Unavailable, LaneStepError::Busy));
            }
            Ok(QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed)
            | Err(_) => None,
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        runtime
            .validate_source_actor_reservation(&pending.reservation, &pending.movement)
            .map_err(|_| LaneStepError::Unavailable)?;
        if let Some(AppliedStep::Remorse { reset: true }) = committed {
            let current = states
                .get(
                    &runtime,
                    pending.movement.actor(),
                    pending.movement.session(),
                )
                .ok_or(LaneStepError::Unavailable)?;
            let next = current
                .stage_soul_war_torment_counter(0)
                .ok_or(LaneStepError::Unavailable)?;
            if next.revision() != current.revision()
                && !states.commit(
                    &runtime,
                    pending.movement.actor(),
                    pending.movement.session(),
                    next,
                )
            {
                return Err(LaneStepError::Unavailable);
            }
        }
        if committed.is_some() {
            self.states.loop_ground.invalidate();
        }
        if let Some(AppliedStep::Fire(recovery_micros)) = committed {
            self.states.server_messages.send_current(pending.movement.session(),ServerMessage::Advance("The soul fire was stomped out in time! Your soul will now have to recover before you can do this again.".into()));
            states.spite_steps.recovery.push((
                pending.movement.actor(),
                pending.movement.session(),
                self.owner_now().get().saturating_add(recovery_micros),
            ));
            states.owner_wake.notify_one();
        } else if committed.is_none() && input.cooldown_remaining() > 0 {
            self.states.server_messages.send_current(
                pending.movement.session(),
                ServerMessage::Advance(format!(
                    "His soul won't need to recover again! You need wait {} seconds.",
                    input.cooldown_remaining()
                )),
            );
        }
        if let Some(AppliedStep::Remorse { reset: true }) = committed
            && let Some(room) = self.effective_rooms().gate_field_step_ingress()
            && let Some(map) = super::soul_war_scene::source_map(room)
            && let Some(position) =
                super::soul_war_scene::wire_position(pending.movement.movement().position())
        {
            let captured_name = self
                .states
                .chat
                .speaker_name(pending.movement.session())
                .and_then(|name| {
                    oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(&name).ok()
                });
            map.facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: pending.movement.actor(),
                    position,
                    talk_type: 36,
                    text: "The remorse calms your dread!".into(),
                    captured_name,
                });
            map.facts.emit_movement_effect(position, 50);
        }
        pending.completed_items.push(input.item_instance_id());
        pending.fire_finished |= input.kind() == SourceStepKind::SpiteFire;
        pending.selected = None;
        let entry = states
            .spite_steps
            .pending
            .iter_mut()
            .find(|entry| entry.movement.event_identity() == pending.movement.event_identity())
            .ok_or(LaneStepError::Unavailable)?;
        *entry = pending;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum AppliedStep {
    Fire(u64),
    Remorse { reset: bool },
}

pub fn finish(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    pending: &PendingStep,
) -> Result<(), ()> {
    let index = states
        .spite_steps
        .pending
        .iter()
        .position(|entry| entry.movement.event_identity() == pending.movement.event_identity())
        .ok_or(())?;
    runtime
        .release_source_actors_after_observed_outcome(
            pending.reservation.clone(),
            &pending.movement,
        )
        .map_err(|_| ())?;
    let actor = pending.movement.actor();
    let session = pending.movement.session();
    states
        .spite_steps
        .completed
        .retain(|(old_actor, old_session, _)| *old_actor != actor || *old_session != session);
    states
        .spite_steps
        .completed
        .push((actor, session, pending.movement.movement().revision()));
    states.spite_steps.pending.remove(index);
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SPITE_STEP_CAPTURED_TEST_BARRIER: Arc<tokio::sync::Notify>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_captured_step_for_test() {
    if let Ok(entered) = SPITE_STEP_CAPTURED_TEST_BARRIER.try_with(Arc::clone) {
        entered.notify_one();
        std::future::pending::<()>().await;
    }
}
