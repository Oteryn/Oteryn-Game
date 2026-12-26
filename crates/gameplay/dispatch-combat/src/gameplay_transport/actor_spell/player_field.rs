//! Player field HP/condition successors join the existing PvP receipt and death
//! owners. Every tick resolves the current source; lineage is evidence only.

pub mod entry;

use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::native_world_read::PreparedStandingGeometry;
use crate::durability::pvp_live::LivePvpActors;
use crate::durability::spell_items_abi::DurableFieldOrigin;
use crate::durability::spell_items_abi::SpellGroundTarget;
use crate::foundation::MovementPositionSnapshot;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::monster_combat_lane::native_ticks::PlayerDeath;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_foundation::foundation::condition::ConditionTick;
use oteryn_gameplay_foundation::foundation::condition::{ConditionDefinition, ConditionLineage};
use sha2::{Digest, Sha256};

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

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FIELD_RESTAGE_BUSY_LANE: ();
}

#[derive(Debug)]
pub struct PlayerFieldContact {
    pub origin: DurableFieldOrigin,
    pub item: [u8; 16],
    pub definition: ConditionDefinition,
    pub element: Option<oteryn_gameplay_domain::domain::condition::DotElement>,
    pub attributed: bool,
}

pub fn park(pending: PendingPlayerField) -> Box<dyn std::any::Any + Send> {
    Box::new(crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::PlayerField(Box::new(pending)))
}

pub fn lineage(origin: &DurableFieldOrigin) -> ConditionLineage {
    ConditionLineage {
        source_character: origin.character_id,
        source_session: origin.game_session_id,
        source_lease_generation: origin.character_lease_generation,
        source_actor_placement: origin.actor_placement_digest,
        source_scope_generation: origin.source_scope_generation,
        source_content_digest: origin.content_digest,
        source_catalog_digest: origin.catalog_digest,
        source_creation_command: origin.creation_command_id,
    }
}

pub fn prepare_entry_conditions(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
    before: &PlayerSpellState,
    contact: &PlayerFieldContact,
) -> Result<(PlayerSpellState, Vec<ConditionTick<String>>), DurabilityError> {
    let mut source = format!(
        "player:field:{}",
        contact
            .item
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    if !contact.attributed {
        source.push_str(":unattributed");
    }
    let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
        contact.origin.content_digest,
    );
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&Sha256::digest(source.as_bytes())[..16]);
    let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
        now: now_us,
        base_speed: u16::try_from(before.owned_base_speed())
            .map_err(|_| DurabilityError::Unavailable)?,
        mana_shield_capacity: 0,
        target_reentry_protected: runtime
            .current_player_reentry_protection(actor, session, now_us)
            .map_err(|_| DurabilityError::Unavailable)?,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(occurrence),
    };
    before
        .stage_player_field_entry(
            source,
            &contact.definition,
            &lineage(&contact.origin),
            &facts,
            contact.element,
        )
        .ok_or(DurabilityError::Unavailable)
}

pub fn cycle_for(
    actor: ExactActorRef,
    session: GameSessionId,
    before: &PlayerSpellState,
    now_us: u64,
) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"oteryn:player-field-cycle:v1")
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(before.revision().to_be_bytes())
        .chain_update(now_us.to_be_bytes())
        .finalize()
        .into()
}

pub fn hit_receipt(
    actor: ExactActorRef,
    session: GameSessionId,
    before: &PlayerSpellState,
    next: &PlayerSpellState,
    tick: &ConditionTick<String>,
) -> ([u8; 32], [u8; 32]) {
    let occurrence: [u8; 32] = Sha256::new()
        .chain_update(b"oteryn:player-field-tick:v1")
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(before.revision().to_be_bytes())
        .chain_update(tick.sequence.to_be_bytes())
        .chain_update(tick.due.to_be_bytes())
        .chain_update(
            tick.provenance
                .source
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
        )
        .finalize()
        .into();
    let binding: [u8; 32] = Sha256::digest(
        format!(
            "{tick:?}:{}:{:?}:{:?}",
            before.revision(),
            before.vitals(),
            next.vitals()
        )
        .as_bytes(),
    )
    .into();
    (occurrence, binding)
}

pub fn cycle_binding(
    before: &PlayerSpellState,
    next: &PlayerSpellState,
    position: MovementLocalPosition,
    ticks: &[ConditionTick<String>],
) -> [u8; 32] {
    Sha256::digest(
        format!(
            "{}:{:?}:{:?}:{:?}:{:?}:{position:?}:{ticks:?}",
            before.revision(),
            before.vitals(),
            before.owned_conditions(),
            next.vitals(),
            next.owned_conditions()
        )
        .as_bytes(),
    )
    .into()
}

pub struct FieldTickSource {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub before: PlayerSpellState,
    pub position: MovementPositionSnapshot,
    pub eligible: bool,
    pub tile: Option<PreparedStandingGeometry>,
    pub pair: Option<LivePvpActors>,
}

pub fn field_actor_eligible(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
    !runtime.is_tibiadrome(actor)
        && !runtime
            .actor_staff_visibility(actor)
            .is_ok_and(|facts| facts.0)
}
