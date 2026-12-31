//! Native jar Use enters the same live control lane as other map callbacks.

mod entrance;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::mummy::Pending;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_world_change::counter::ordered_use::{Outcome, mummy};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub fn disposition(outcome: Option<Outcome>) -> UseDisposition {
    match outcome {
        Some(Outcome::Advanced | Outcome::Opened) => UseDisposition::Committed,
        Some(Outcome::Failed | Outcome::Cooldown) => UseDisposition::Exhausted,
        Some(Outcome::OutOfOrder) => UseDisposition::RequirementNotMet,
        Some(Outcome::PremiumRequired) => UseDisposition::PremiumRequired,
        None => UseDisposition::Rejected,
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn reconcile_mummy_use(&self, session: GameSessionId) -> bool {
        let pending = match self.states.quest_callbacks.mummy.lock() {
            Ok(records) => records.get(&session).copied(),
            Err(_) => return false,
        };
        let Some(pending) = pending else {
            return true;
        };
        let Ok(result) = self
            .root
            .reconcile_mummy_use(
                self.character,
                pending.scope,
                pending.epoch,
                pending.command,
                pending.step,
            )
            .await
        else {
            return false;
        };
        if self
            .states
            .command_ingress
            .complete_quest_callback(pending.command, disposition(result))
            .is_none()
        {
            return false;
        }
        self.states
            .quest_callbacks
            .mummy
            .lock()
            .is_ok_and(|mut records| {
                records.remove(&session);
                true
            })
    }

    pub async fn use_mummy_jar(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        resolved: &oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapObjectTarget<()>,
        step: u8,
    ) -> UseDisposition {
        // Settle delivery outside the spell lane. The writer decides under the root lock.
        let _ = self
            .host
            .session_premium_gate(command.game_session_id)
            .await;
        let Ok(_permit) = self.host.spell_lane_permit().await else {
            return UseDisposition::Rejected;
        };
        let Ok(Some(fence)) = self.current_quest_fence(command.game_session_id).await else {
            return UseDisposition::Rejected;
        };
        let fence = fence.item_fence();
        if command.item_fence != Some(fence) {
            return UseDisposition::Rejected;
        }
        let player_at = {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err()
                || runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !runtime
                    .bound_attacker_lease(actor, command.game_session_id)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
            {
                return UseDisposition::Rejected;
            }
            let Some(at) = runtime
                .read_actor_position(actor)
                .ok()
                .and_then(|at| native(at.position()))
            else {
                return UseDisposition::Rejected;
            };
            if !oteryn_gameplay_dispatch_core::gameplay_transport::map_door::reachable(
                at,
                resolved.pos,
            ) {
                return UseDisposition::TooFar;
            }
            use crate::map::view::MapFacts;
            if map.facts.object_revision(resolved.placement_key) != target.expected_revision {
                return UseDisposition::StaleState;
            }
            at
        };
        if self.states.spell_states.lock().await.is_dead(actor) {
            return UseDisposition::Rejected;
        }
        if !self
            .states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
        {
            return UseDisposition::Exhausted;
        }
        let Ok(id) = CommandId::new(command.command_id) else {
            return UseDisposition::Rejected;
        };
        let reference = CommandRef::new(command.game_session_id, id);
        {
            let Ok(mut records) = self.states.quest_callbacks.mummy.lock() else {
                return UseDisposition::Rejected;
            };
            if records.contains_key(&command.game_session_id) {
                return UseDisposition::Rejected;
            }
            records.insert(
                command.game_session_id,
                Pending {
                    scope: fence.runtime_scope,
                    epoch: self.reset_epoch,
                    command: reference,
                    step,
                },
            );
        }
        let Ok(result) = self
            .root
            .use_mummy_jar(
                self.character,
                self.holder,
                fence,
                self.reset_epoch,
                reference,
                step,
                &self.premium_coordinator,
            )
            .await
        else {
            // Keep ingress unresolved so reconnect can consult the durable
            // receipt without re-authorizing the original Use.
            return UseDisposition::Rejected;
        };
        if let Ok(mut records) = self.states.quest_callbacks.mummy.lock() {
            records.remove(&command.game_session_id);
        }
        let Some(use_result) = result else {
            return UseDisposition::Rejected;
        };
        let result = Some(use_result.outcome);
        if use_result.replay {
            return disposition(result);
        }
        // Fandom Ornate Canopic Jar defines the effects. Crystal places failure on the user.
        match use_result.outcome {
            Outcome::Advanced | Outcome::Opened => {
                map.facts
                    .emit_movement_effect(resolved.pos, mummy::EXPLOSION);
            }
            Outcome::Failed => {
                map.facts.emit_movement_effect(player_at, mummy::DEATH);
            }
            _ => {}
        }
        let message = match result {
            Some(Outcome::Failed) => Some(mummy::FAILED),
            Some(Outcome::Cooldown) => Some(mummy::COOLDOWN),
            Some(Outcome::Opened) => Some(mummy::OPENED),
            _ => None,
        };
        if let Some(message) = message {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, message);
        }
        disposition(result)
    }
}
