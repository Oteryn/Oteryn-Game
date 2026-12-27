//! Carried Adventurer's Stone admission and its paired Guild return.
use super::*;
use crate::durability::character_last_position::{FinalLastPosition, LastVitals};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::adventurers_stone::GuildStoneTravel;
use crate::foundation::MovementPositionSnapshot;
use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::PendingStone;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::StoneMove;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::adventurers_stone::report_stone_move;
use oteryn_gameplay_dispatch_quests::gameplay_transport::adventurers_stone::{
    movement_cause, tile, unfinished,
};

// Pinned donor doNotTeleport, lines 48-58, with only temple admission enabled.

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn refuse_stone(&self, session: GameSessionId) -> UseDisposition {
        self.quests().refuse_stone(session)
    }

    pub(super) async fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> Result<UseDisposition, UseDisposition> {
        self.quests()
            .use_adventurers_stone(actor, command, fence, item)
            .await
    }

    pub(super) async fn commit_stone_move(
        &self,
        map: &crate::map::boot::BundleMap,
        movement: StoneMove,
    ) -> Option<MovementPositionSnapshot> {
        self.run_stone_move(map, movement, None).await
    }

    /// Movement, capture and resume finish a travel whose commit outcome stayed unknown
    /// before they can overwrite its saved landing.
    pub(super) async fn resume_guild_stone_move(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let pending = match self.states.guild_stone_moves.pending.lock() {
            Ok(pending) => pending.get(&session).copied(),
            Err(_) => return false,
        };
        let Some(pending) = pending else {
            return true;
        };
        if pending.movement.actor != actor || self.states.spell_states.lock().await.is_dead(actor) {
            // A new actor restores the durable landing through first entry; death's respawn
            // owns placement.
            self.states.guild_stone_moves.forget(session);
            return true;
        }
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let Ok((current, _)) = super::FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await
        else {
            return false;
        };
        let Some(fresh) = super::item_fence_of(current) else {
            return false;
        };
        // Same-session recovery may advance only the connection, as for a Dawnport departure.
        let mut movement = pending.movement;
        movement.fence.connection_generation = fresh.connection_generation;
        if movement.fence != fresh {
            return false;
        }
        self.run_stone_move(map, movement, Some(pending.placed))
            .await
            .is_some()
    }

    async fn run_stone_move(
        &self,
        map: &crate::map::boot::BundleMap,
        movement: StoneMove,
        stored: Option<FinalLastPosition>,
    ) -> Option<MovementPositionSnapshot> {
        let StoneMove {
            actor,
            fence,
            command,
            expected,
            destination,
            travel,
        } = movement;
        let session = command.game_session_id();
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let _hold = self
            .states
            .guild_stone_moves
            .start(session, stored.is_some())
            .or_else(|| unfinished("start", "travel_running"))?;
        // Travel advances the quest and Character root together. It follows the
        // same spell lane then Character revision order as other quest callbacks.
        let mut revision = self.revision_sequencer.acquire(fence.character_id).await;
        let (proof, placed, from) = {
            let (runtime, states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            let state = states
                .get(&runtime, actor, session)
                .or_else(|| unfinished("actor", "no_spell_state"))?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .ok()
                .or_else(|| unfinished("actor", "no_lease"))?;
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
                || states.is_dead(actor)
            {
                return unfinished("actor", "changed");
            }
            // A resumed travel installs from the live position; its landing is the stored one.
            let from = match stored {
                Some(_) => runtime
                    .read_actor_position(actor)
                    .ok()
                    .or_else(|| unfinished("actor", "no_position"))?,
                None => expected,
            };
            // Crystal 201189f8 src/game/game.cpp:3275 `internalTeleport` uses `FLAG_NOLIMIT`:
            // another creature on the temple tile does not refuse the landing.
            let proof = crate::map::floor::prepare_quest_step_refusal(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                from,
                destination,
                super::pvp_live::pz_blocked(&states, actor, session, self.owner_now()),
                &closed,
            )
            .inspect_err(|error| report_stone_move("landing", movement_cause(error)))
            .ok()?;
            let placed = stored.unwrap_or_else(|| {
                let mut placed = self.placed_record(&runtime, destination);
                placed.record.vitals = state
                    .saved_vitals()
                    .and_then(|(health, mana)| LastVitals::new(health, mana));
                placed.record.rest = Some(state.bed_rest_snapshot(self.owner_now().get()));
                placed
            });
            (proof, placed, from)
        };
        self.states
            .guild_stone_moves
            .pending
            .lock()
            .ok()?
            .insert(session, PendingStone { movement, placed });
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let attempt = async || {
            self.root
                .commit_guild_stone_travel(
                    self.character,
                    self.holder,
                    fence,
                    command,
                    travel,
                    placed,
                )
                .await
        };
        #[cfg(test)]
        if self
            .states
            .guild_stone_moves
            .reject_once
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            // The store refused this run and kept nothing of it.
            self.states.guild_stone_moves.forget(session);
            return unfinished("commit", "test_rejected");
        }
        let result = budget.retry_command_guard(attempt).await;
        #[cfg(test)]
        let busy_lookup = self
            .states
            .guild_stone_moves
            .busy_lookup
            .swap(false, std::sync::atomic::Ordering::SeqCst);
        #[cfg(test)]
        let result = if busy_lookup && stored.is_none() {
            result.and(Err(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            ))
        } else {
            result
        };
        let lost = matches!(
            result,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        );
        let result = if lost {
            // Resolve the same command and captured landing through its immutable receipt.
            budget.retry_command_guard(attempt).await
        } else {
            result
        };
        #[cfg(test)]
        let result = if busy_lookup {
            // The commit happened, its outcome was lost and the lookup, or the resume, found
            // the holder busy.
            result.and(Err(crate::durability::DurabilityError::HolderBusy(
                crate::durability::HolderBusy::for_test(),
            )))
        } else {
            result
        };
        #[cfg(test)]
        let result = if self
            .states
            .guild_stone_moves
            .lose_outcome
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            // The commit happened, but its outcome and the receipt lookup were both lost.
            result.and(Err(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            ))
        } else {
            result
        };
        revision.observe_endgame_progression();
        if let Err(error) = result {
            // A busy checkout issued nothing, but an earlier attempt of this travel may have
            // committed: its outcome was lost, or this is the resume of such a travel.
            let unproven = lost || stored.is_some();
            let busy = super::checkout_outcome(&error);
            report_stone_move("commit", super::logout::durability_failure_kind(&error));
            // Only a proven refusal or an unstarted travel releases the record; an unknown
            // outcome keeps it, so the committed landing is installed before any capture.
            if (busy.is_some() && !unproven)
                || matches!(error, crate::durability::DurabilityError::CommitRejected)
            {
                self.states.guild_stone_moves.forget(session);
            }
            // A resumed travel keeps its own retry; both fresh travels report a busy holder.
            // Running a lost travel again would read the origin it already consumed.
            if !lost
                && (stored.is_none() || matches!(travel, GuildStoneTravel::Enter { .. }))
                && let Some(busy) = busy
            {
                super::park_command(busy);
            }
            return None;
        }
        let mut runtime = self.runtime.lock().await;
        let arrival = runtime
            .commit_source_step(proof)
            .ok()
            .or_else(|| unfinished("install", "refused"))?;
        self.states.guild_stone_moves.forget(session);
        let _ = map.facts.emit_movement_effect(
            tile(from.position())?,
            super::character_home_town::TELEPORT_EFFECT,
        );
        let _ = map.facts.emit_movement_effect(
            tile(destination)?,
            super::character_home_town::TELEPORT_EFFECT,
        );
        Some(arrival)
    }
}
