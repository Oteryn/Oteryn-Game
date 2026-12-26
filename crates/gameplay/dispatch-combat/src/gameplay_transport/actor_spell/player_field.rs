//! Player field HP/condition successors join the existing PvP receipt and death
//! owners. Every tick resolves the current source; lineage is evidence only.

use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::SpellGroundTarget;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::monster_combat_lane::native_ticks::PlayerDeath;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_foundation::foundation::condition::ConditionTick;

#[derive(Debug)]
pub struct PendingPlayerField {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub before: PlayerSpellState,
    pub next: PlayerSpellState,
    pub condition_next: PlayerSpellState,
    pub ticks: Vec<ConditionTick<String>>,
    pub position: MovementLocalPosition,
    pub death: Option<PlayerDeath>,
    pub fence: CurrentCharacterItemFence,
    pub content: [u8; 32],
    pub target: SpellGroundTarget,
    pub receipts: Vec<([u8; 32], [u8; 32])>,
    pub cycle: [u8; 32],
    pub binding: [u8; 32],
    pub locks: Vec<(ExactActorRef, GameSessionId, bool)>,
    pub now_us: u64,
    pub initial: bool,
    pub wheel_shielding: u32,
}

impl PendingPlayerField {
    pub fn retain_step_cooldowns(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) {
        let key = oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
        if let Some(deadline) = states
            .get(runtime, self.actor, self.session)
            .and_then(|current| current.cooldowns.group_ready_at(key))
        {
            // Rebase the live predecessor and the retained inputs used to retry the hit.
            self.before.cooldowns.groups.insert(key.into(), deadline);
            self.condition_next
                .cooldowns
                .groups
                .insert(key.into(), deadline);
            if self.death.is_none() {
                self.next.cooldowns.groups.insert(key.into(), deadline);
            }
        }
    }
    pub fn reserve_install(&self, states: &mut ChannelSpellStates) -> Result<(), DurabilityError> {
        states
            .deaths
            .try_reserve(1)
            .map_err(|_| DurabilityError::Unavailable)?;
        states
            .pvp_locks
            .try_reserve(self.locks.len())
            .map_err(|_| DurabilityError::Unavailable)?;
        Ok(())
    }

    pub fn matches_current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool {
        self.before
            .wheel_battle_instinct(runtime, self.actor, self.now_us)
            .map(|bonus| bonus.shielding)
            == Some(self.wheel_shielding)
            && states.get(runtime, self.actor, self.session) == Some(&self.before)
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && runtime
                .read_actor_position(self.actor)
                .is_ok_and(|current| {
                    current.position() == self.position
                        && current.context() == runtime.pinned_movement_context()
                })
            && self.fence.runtime_scope == runtime.binding().runtime_scope()
            && runtime
                .bound_attacker_lease(self.actor, self.session)
                .is_ok_and(|lease| {
                    lease.generation() == self.fence.character_lease_generation
                        && lease.character_id().as_bytes() == self.fence.character_id.as_bytes()
                })
            && states.current_cooldown_transport(
                self.actor,
                self.session,
                self.fence.connection_generation.get(),
            )
            && self.fence.scope_ownership_generation == runtime.binding().scope_generation()
            && runtime.content_pin().server_artifact_digest() == self.content
    }
    pub fn install(self, runtime: &mut ChannelRuntimeV1, states: &mut ChannelSpellStates) {
        if !self.matches_current(runtime, states) {
            return;
        }
        if !states.commit(runtime, self.actor, self.session, self.next) {
            return;
        }
        let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(self.now_us);
        for (actor, session, aggression) in self.locks {
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::record_hit(
                states, actor, session, now, aggression,
            );
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::publish_imbuement_fight(
                states, actor, session, now,
            );
        }
        if let Some(death) = self.death {
            states.deaths.push((self.actor, self.session, death));
        }
    }
}
