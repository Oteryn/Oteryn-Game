//! Player field HP/condition successors join the existing PvP receipt and death
//! owners. Every tick resolves the current source; lineage is evidence only.

use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::spell_item_transaction as storage;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::actor_conditions::{ruse_dodges_at, stage_typed_hit_after_ruse_with_shielding};
use oteryn_gameplay_foundation::foundation::condition::TickKind;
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
pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::field_step_ingress::PlayerFieldContact;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::field_step_ingress::StepFieldReceipt;
use oteryn_gameplay_foundation::foundation::condition::ConditionLineage;
use oteryn_gameplay_foundation::foundation::condition::ConditionTick;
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
    snow_events: Vec<[u8; 16]>,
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

// Each method is the inherent one of the same name.
impl StepFieldReceipt for PendingPlayerField {
    fn retain_snow_events(&mut self, events: Vec<[u8; 16]>) {
        self.snow_events = events;
    }

    fn retain_step_cooldowns(&mut self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) {
        PendingPlayerField::retain_step_cooldowns(self, runtime, states);
    }

    fn reserve_install(&self, states: &mut ChannelSpellStates) -> Result<(), DurabilityError> {
        PendingPlayerField::reserve_install(self, states)
    }

    fn matches_current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool {
        PendingPlayerField::matches_current(self, runtime, states)
    }

    fn install(self, runtime: &mut ChannelRuntimeV1, states: &mut ChannelSpellStates) {
        PendingPlayerField::install(self, runtime, states);
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FIELD_RESTAGE_BUSY_LANE: ();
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

pub struct PlayerFieldTickFacts {
    pub shielding: u32,
    pub content_digest: [u8; 32],
    pub mint_death: fn() -> Option<crate::durability::character_death::PlayerDeathOccurrence>,
    pub target: Option<PreparedStandingGeometry>,
    pub target_eligible: bool,
    pub actual_position: MovementPositionSnapshot,
    pub object_revision: u64,
    pub sources: Vec<Option<FieldTickSource>>,
}

impl PlayerFieldTickFacts {
    #[allow(
        clippy::too_many_arguments,
        reason = "capture the exact field, actor and object predecessors"
    )]
    pub fn capture(
        owner: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        now_us: u64,
        before: &PlayerSpellState,
        ticks: &[ConditionTick<String>],
    ) -> Result<Self, DurabilityError> {
        let room = owner
            .host
            .rooms()
            .gate_periodic_damage()
            .ok_or(DurabilityError::Unavailable)?;
        let sources = ticks.iter().map(|tick| {
            if let Some(source) = tick.provenance.source.as_deref().filter(|s| s.starts_with("creature:field:")) {
                let origin = crate::durability::spell_items_abi::DurableCreatureFieldOrigin::from_condition_source(source)
                    .ok_or(DurabilityError::Unavailable)?;
                let content = owner.active_generation.and_then(|active| active.native_gameplay())
                    .ok_or(DurabilityError::Unavailable)?;
                if !origin.matches_current_content(runtime, content) {
                    return Err(DurabilityError::Unavailable);
                }
            }
            Ok(tick.provenance.lineage.as_ref().and_then(|historical| {
                let (source, source_session, state) = states.actors.iter().find(|(source, session, _)| {
                    source.placement_identity() == historical.source_actor_placement
                        && *session.as_bytes() == historical.source_session
                })?;
                if states.is_dead(*source) || !runtime.player_control_facts(*source, *source_session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                {
                    return None;
                }
                let source_position = runtime.read_actor_position(*source).ok()?;
                Some(FieldTickSource {
                    actor: *source,
                    session: *source_session,
                    before: state.clone(),
                    position: source_position,
                    eligible: field_actor_eligible(runtime, *source),
                    tile: PreparedStandingGeometry::capture(room, runtime, objects, source_position.position()).ok(),
                    pair: LivePvpActors::capture(runtime, *source, *source_session, actor, session),
                })
            }))
        }).collect::<Result<_, DurabilityError>>()?;
        Ok(Self {
            shielding: before
                .wheel_battle_instinct(runtime, actor, now_us)
                .ok_or(DurabilityError::Unavailable)?
                .shielding,
            content_digest: runtime.content_pin().server_artifact_digest(),
            mint_death: states.mint_death,
            target: PreparedStandingGeometry::capture(room, runtime, objects, position).ok(),
            target_eligible: field_actor_eligible(runtime, actor),
            actual_position: runtime
                .read_actor_position(actor)
                .map_err(|_| DurabilityError::Unavailable)?,
            object_revision: objects.revision(),
            sources,
        })
    }

    pub fn matches_current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        pending: &PendingPlayerField,
    ) -> bool {
        pending.matches_current(runtime, states)
            && runtime.read_actor_position(pending.actor) == Ok(self.actual_position)
            && self.object_revision == objects.revision()
            && self.target_eligible == field_actor_eligible(runtime, pending.actor)
            && pending
                .ticks
                .iter()
                .zip(&self.sources)
                .all(|(tick, source)| {
                    let current = tick.provenance.lineage.as_ref().and_then(|historical| {
                        states.actors.iter().find(|(actor, session, _)| {
                            actor.placement_identity() == historical.source_actor_placement
                                && *session.as_bytes() == historical.source_session
                                && !states.is_dead(*actor)
                                && runtime
                                    .player_control_facts(*actor, *session)
                                    .is_ok_and(|facts| facts.control_loss.is_none())
                        })
                    });
                    match (current, source) {
                        (None, None) => true,
                        (Some((actor, session, state)), Some(source)) => {
                            *actor == source.actor
                                && *session == source.session
                                && state == &source.before
                                && runtime.read_actor_position(*actor) == Ok(source.position)
                                && source.eligible == field_actor_eligible(runtime, *actor)
                                && source
                                    .pair
                                    .as_ref()
                                    .is_none_or(|pair| pair.matches_current(runtime, *session))
                        }
                        _ => false,
                    }
                })
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::too_many_arguments)]
    pub async fn stage_player_field_ticks(
        &self,
        tx: &mut Type2Transaction<'_>,
        captured: &PlayerFieldTickFacts,
        write: &storage::StandingTileWrite<'_>,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        now_us: u64,
        initial: bool,
        before: PlayerSpellState,
        mut next: PlayerSpellState,
        ticks: Vec<ConditionTick<String>>,
    ) -> Result<PendingPlayerField, DurabilityError> {
        let read = write.read();
        if !crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
            .check_current_runtime_capabilities(
                tx,
                read.fence().runtime_scope,
                read.fence().scope_ownership_generation.get(),
                &crate::gameplay_transport::world_required_field_guard::current_check(
                    &self.required_capabilities,
                ),
            )
            .await?
        {
            return Err(DurabilityError::Unavailable);
        }
        let room = self
            .host
            .rooms()
            .gate_periodic_damage()
            .ok_or(DurabilityError::Unavailable)?;
        let mut public_cause = None;
        let mut receipts = Vec::new();
        let mut locks = Vec::new();
        let cycle = cycle_for(actor, session, &before, now_us);
        let condition_next = next.clone();
        for (tick, candidate) in ticks.iter().zip(&captured.sources) {
            let (amount, refused, agony) = match tick.kind {
                TickKind::Damage {
                    amount, refused, ..
                } => (amount, refused, false),
                TickKind::Agony { amount, refused } => (amount, refused, true),
                _ => return Err(DurabilityError::Unavailable),
            };
            if refused {
                continue;
            }
            let hit_kind = match tick.kind {
                TickKind::Damage { element, .. } => {
                    crate::player_lethal::PlayerHitKind::from_dot(element)
                }
                _ => crate::player_lethal::PlayerHitKind::Mitigated,
            };
            let ruse = amount > 0
                && ruse_dodges_at(
                    captured.content_digest,
                    actor,
                    &next,
                    &now_us.to_le_bytes(),
                    next.revision(),
                );
            let stage_hit = |state: &PlayerSpellState, magnitude| {
                stage_typed_hit_after_ruse_with_shielding(
                    state,
                    magnitude,
                    hit_kind,
                    now_us,
                    ruse && magnitude > 0,
                    captured.shielding,
                )
                .map(|(next, damage, _)| (next, damage))
            };
            // Drowning and self-inflicted damage carry no attacker authority.
            if !agony
                && (tick.provenance.is_self_inflicted()
                    || oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::is_environment_drown(
                        &tick.provenance,
                    )
                    || oteryn_gameplay_dispatch_core::gameplay_transport::quest_tool_use::corpse_transform::is_corpse_damage(&tick.provenance)
                    || oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::npc_hazard::is_greeting_damage(&tick.provenance)
                    || oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::ward_waves::is_curse(&tick.provenance))
            {
                next = stage_hit(&next, amount)
                    .map_err(|_| DurabilityError::Unavailable)?
                    .0;
                if next.vitals().health == 0 {
                    break;
                }
                continue;
            }
            // A successful dodge never reaches equipment absorption or its charge writer.
            let protect = async |tx: &mut Type2Transaction<'_>, element, damage| {
                if ruse {
                    Ok(damage)
                } else {
                    self.host
                        .equipped_field_damage(tx, write, element, damage, initial, cycle)
                        .await
                }
            };
            if tick.provenance.source_kind
                == oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind::Creature
            {
                let source = tick
                    .provenance
                    .source
                    .as_deref()
                    .filter(|key| key.starts_with("creature:"))
                    .ok_or(DurabilityError::Unavailable)?;
                let amount = if let TickKind::Damage { element, .. } = tick.kind
                    && source.starts_with("creature:field:")
                {
                    protect(tx, element, amount).await?
                } else {
                    amount
                };
                next = if agony {
                    crate::spell::actor_conditions::stage_agony_hit(&next, amount, now_us)
                        .map(|hit| hit.0)
                } else {
                    stage_hit(&next, amount).map(|hit| hit.0)
                }
                .map_err(|_| DurabilityError::Unavailable)?;
                if next.vitals().health == 0 {
                    public_cause =
                        crate::durability::character_death::PublicDeathCause::from_condition(
                            &tick.provenance,
                        );
                    break;
                }
                continue;
            }
            let player_hit = crate::gameplay_transport::pvp_live::is_player_hit(&tick.provenance);
            if agony
                || !player_hit && tick.provenance.source_kind
                    != oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind::Field
            {
                return Err(DurabilityError::Unavailable);
            }
            let historical = tick
                .provenance
                .lineage
                .as_ref()
                .ok_or(DurabilityError::Unavailable)?;
            if historical.source_content_digest != read.content_digest()
                || historical.source_catalog_digest != read.content_digest()
                || historical.source_scope_generation
                    != read.fence().scope_ownership_generation.get()
                || !player_hit
                    && !tick
                        .provenance
                        .source
                        .as_deref()
                        .is_some_and(|source| source.starts_with("player:field:"))
            {
                return Err(DurabilityError::Unavailable);
            }
            let current_source = if let Some(source) = candidate {
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    self.root.clone(),
                )
                .current_session_in_transaction(tx, source.session)
                .await?;
                oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
                    .filter(|fence| {
                        *fence.character_id.as_bytes() == historical.source_character
                            && fence.character_lease_generation
                                == historical.source_lease_generation
                            && fence.runtime_scope == read.fence().runtime_scope
                            && fence.scope_ownership_generation
                                == read.fence().scope_ownership_generation
                    })
                    .map(|fence| (source, source.session, fence))
            } else {
                None
            };
            let Some((source, source_session, fence)) = current_source else {
                if player_hit {
                    continue;
                }
                // A departed caster cannot grant PvP authority or attribution. The
                // retained field is environmental damage under the current victim's
                // own fence, current World policy and qualified tile instead.
                let policy =
                    crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
                        tx,
                        self.root,
                        read.fence().runtime_scope,
                        read.fence().scope_ownership_generation.get(),
                    )
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                let policy = policy.bind(tx);
                let cells = room.movement_cells();
                let tile = cells
                    .spell_tiles()
                    .lookup(
                        cells.scope(),
                        crate::content::LogicalCell {
                            x: position.x,
                            y: position.y,
                            z: i32::from(position.floor),
                        },
                    )
                    .map_err(|_| DurabilityError::Unavailable)?;
                if policy.mode() != crate::durability::spell_field_policy::FieldWorldType::NoPvp
                    && before.character_facts().level >= policy.protection_level()
                    && !tile.flags().protection_zone
                    && tile.no_pvp_zone() == Some(false)
                {
                    let TickKind::Damage { element, .. } = tick.kind else {
                        return Err(DurabilityError::Unavailable);
                    };
                    let magnitude = protect(tx, element, amount).await?;
                    if initial && magnitude == 0 {
                        next.conditions = before.conditions.clone();
                    }
                    next = stage_hit(&next, magnitude)
                        .map_err(|_| DurabilityError::Unavailable)?
                        .0;
                }
                if next.vitals().health == 0 {
                    break;
                }
                continue;
            };
            if player_hit
                && tick.provenance.source.as_deref()
                    != Some(crate::spell::combat_execution::actor_atom(source.actor).as_str())
            {
                return Err(DurabilityError::Unavailable);
            }
            let command = crate::foundation::CommandRef::new(
                source_session,
                crate::foundation::CommandId::new(historical.source_creation_command)
                    .map_err(|_| DurabilityError::Unavailable)?,
            );
            let authority = storage::assert_delayed_condition_source(
                tx,
                write,
                self.root,
                self.character,
                self.holder,
                &fence,
                command,
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
            let attributed = !tick
                .provenance
                .source
                .as_deref()
                .is_some_and(|source| source.ends_with(":unattributed"));
            if source.actor == actor {
                let policy =
                    crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
                        tx,
                        self.root,
                        authority.runtime_scope(),
                        authority.scope_generation(),
                    )
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                let policy = policy.bind(tx);
                let world = policy.mode().combat_type();
                let permitted = world.is_hardcore()
                    && before.character_facts().level >= policy.protection_level();
                if permitted {
                    let tile = captured
                        .target
                        .as_ref()
                        .ok_or(DurabilityError::Unavailable)?
                        .read(tx, read, room)
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if !tile.flags().protection_zone && tile.no_pvp_zone() == Some(false) {
                        let black:bool=sqlx::query_scalar("SELECT COALESCE((SELECT skull=2 AND skull_until>clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid),false)").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
                        let magnitude = if attributed {
                            oteryn_gameplay_combat_rules::pvp::pvp_damage(
                                amount,
                                black && !world.is_retro(),
                            )
                        } else {
                            amount
                        };
                        let TickKind::Damage { element, .. } = tick.kind else {
                            return Err(DurabilityError::Unavailable);
                        };
                        let magnitude = protect(tx, element, magnitude).await?;
                        if initial && magnitude == 0 {
                            next.conditions = before.conditions.clone();
                        }
                        next = stage_hit(&next, magnitude)
                            .map_err(|_| DurabilityError::Unavailable)?
                            .0;
                    }
                }
                if next.vitals().health == 0 {
                    break;
                }
                continue;
            }
            use oteryn_gameplay_combat_rules::pvp::ExpertMode;
            use oteryn_gameplay_combat_rules::pvp::PvpActor;
            use oteryn_gameplay_combat_rules::pvp::PvpTarget;
            use oteryn_gameplay_combat_rules::pvp::check_pvp_legality_with_protection_level;
            let (Some(source_tile), Some(target_tile), Some(pair)) =
                (&source.tile, &captured.target, &source.pair)
            else {
                continue;
            };
            if !source.eligible || !captured.target_eligible || before.vitals().health == 0 {
                continue;
            }
            let (Ok(a), Ok(t)) = (
                source_tile.read(tx, read, room).await,
                target_tile.read(tx, read, room).await,
            ) else {
                continue;
            };
            let Ok(facts) = crate::durability::pvp_live::read_prepared_live_pvp(
                tx, self.root, &authority, pair,
            )
            .await
            else {
                continue;
            };
            let pvp_source = PvpActor {
                level: source.before.character_facts().level,
                in_protection_zone: a.flags().protection_zone,
                on_no_pvp_tile: a.no_pvp_zone(),
                post_login_immune: facts.post_login_immune,
                black_skull: facts.actor_black,
                secure_mode: false,
                expert_mode: ExpertMode::RedFist,
            };
            let pvp_target = PvpTarget {
                level: before.character_facts().level,
                in_protection_zone: t.flags().protection_zone,
                on_no_pvp_tile: t.no_pvp_zone(),
                marked: facts.marked,
            };
            if check_pvp_legality_with_protection_level(
                facts.world,
                &pvp_source,
                &pvp_target,
                &facts.relation,
                facts.protection_level,
            )
            .is_err()
            {
                continue;
            }
            let TickKind::Damage { element, .. } = tick.kind else {
                return Err(DurabilityError::Unavailable);
            };
            if !attributed {
                let amount = protect(tx, element, amount).await?;
                if initial && amount == 0 {
                    next.conditions = before.conditions.clone();
                }
                next = stage_hit(&next, amount)
                    .map_err(|_| DurabilityError::Unavailable)?
                    .0;
                if next.vitals().health == 0 {
                    break;
                }
                continue;
            }
            // Crystal ConditionDamage::doDamage applies the PvP split and field
            // modifiers only to conditions created by a field.
            let magnitude = if player_hit {
                amount
            } else {
                let magnitude =
                    oteryn_gameplay_combat_rules::pvp::pvp_damage(amount, facts.target_black);
                protect(tx, element, magnitude).await?
            };
            if initial && magnitude == 0 {
                next.conditions = before.conditions.clone();
            }
            let mana_before = next.vitals().mana;
            let (successor, hit) =
                stage_hit(&next, magnitude).map_err(|_| DurabilityError::Unavailable)?;
            let mana_after_shield =
                if successor.wheel_gift_activation() != next.wheel_gift_activation() {
                    // Reuse hit staging to measure shield spend on the same input
                    // with only the rescue disabled. This successor is never committed.
                    let mut without_gift = next.clone();
                    let mut effects = next
                        .wheel_effects_at(now_us)
                        .ok_or(DurabilityError::Unavailable)?
                        .clone();
                    effects.revelation_stages.remove("gift_of_life");
                    without_gift.install_wheel_effects(effects);
                    stage_hit(&without_gift, magnitude)
                        .map_err(|_| DurabilityError::Unavailable)?
                        .0
                        .vitals()
                        .mana
                } else {
                    successor.vitals().mana
                };
            let mana_spent = mana_before
                .checked_sub(mana_after_shield)
                .ok_or(DurabilityError::Unavailable)?;
            let damage = hit
                .applied
                .checked_add(mana_spent)
                .ok_or(DurabilityError::Unavailable)?;
            next = successor;
            next.stage_committed_player_hit_history(
                source.actor,
                source_session,
                historical.source_lease_generation,
                now_us,
            )
            .map_err(|_| DurabilityError::Unavailable)?;
            let (occurrence, binding) = hit_receipt(actor, session, &before, &next, tick);
            self.drop_harmed_copies([source_session, session]);
            crate::durability::pvp_live::record_field_pvp_harm_in_transaction(
                tx, &authority, &facts, occurrence, binding, damage,
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
            receipts.push((occurrence, binding));
            locks.extend(crate::gameplay_transport::pvp_live::harm_locks(
                &facts,
                (source.actor, source_session),
                (actor, session),
            ));
            if next.vitals().health == 0 {
                public_cause = Some(
                    crate::durability::character_death::PublicDeathCause::Player {
                        character_id: historical.source_character,
                    },
                );
                break;
            }
        }
        next.source_set_batch_revision(
            before
                .revision()
                .checked_add(1)
                .ok_or(DurabilityError::Unavailable)?,
        );
        let death = if next.vitals().health == 0 {
            Some(PlayerDeath {
                public_cause,
                occurrence: (captured.mint_death)().ok_or(DurabilityError::Unavailable)?,
                cell: position,
            })
        } else {
            None
        };
        let binding = cycle_binding(&before, &next, position, &ticks);
        crate::durability::pvp_live::record_field_cycle_in_transaction(tx, write, cycle, binding)
            .await
            .map_err(|error| match error {
                storage::SpellItemError::Database(error) => DurabilityError::from(error),
                storage::SpellItemError::Durability(error) => error,
                _ => DurabilityError::Unavailable,
            })?;
        Ok(PendingPlayerField {
            actor,
            session,
            before,
            next,
            condition_next,
            ticks,
            position,
            death,
            fence: *read.fence(),
            content: read.content_digest(),
            target: read.target().clone(),
            receipts,
            snow_events: Vec::new(),
            cycle,
            binding,
            locks,
            now_us,
            initial,
            wheel_shielding: captured.shielding,
        })
    }

    pub async fn resolve_player_field(
        &self,
        permit: SpellLanePermit,
        pending: PendingPlayerField,
    ) -> Result<SpellLanePermit, DurabilityError> {
        let mut receipt = permit.detach_receipt(pending, park);
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let pending = receipt.attempt();
        let captured = {
            let runtime = self
                .runtime
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?;
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?;
            let objects = self
                .door
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?;
            PlayerFieldTickFacts::capture(
                self,
                &runtime,
                &states,
                &objects,
                pending.actor,
                pending.session,
                pending.position,
                pending.now_us,
                &pending.before,
                &pending.ticks,
            )
            .ok()
        };
        let mut context = (self, &captured, &mut receipt);
        let committed = pass.run_with_context(&mut context, |holder, deadline, context| {
            Box::pin(async move {
                let (owner, captured, receipt) = context;
                let mut tx = storage::begin_field_owner_transaction(holder, deadline).await?;
                let pending = receipt.attempt();
                let (fence, content, target) = (pending.fence, pending.content, pending.target.clone());
                let read = receipt.read_standing_player_tile(
                    &mut tx, owner.root, owner.character, owner.holder, &fence, content, &target,
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                let pending = receipt.attempt();
                let committed = crate::durability::pvp_live::field_cycle_matches_in_transaction(
                    &mut tx, &read, pending.cycle, pending.binding,
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                if committed {
                    for (occurrence, binding) in &pending.receipts {
                        if !crate::durability::pvp_live::field_pvp_receipt_matches_in_transaction(
                            &mut tx, &read, *occurrence, *binding,
                        ).await.map_err(|_| DurabilityError::Unavailable)? {
                            return Err(DurabilityError::Unavailable);
                        }
                    }
                    tx.into_inner().rollback().await?;
                    return Ok(true);
                }
                // Absence under the scope lock proves rollback. Try the same
                // retained hit only while its captured actor and source still qualify.
                let Some(captured) = captured.as_ref() else {
                    tx.into_inner().rollback().await?;
                    return Ok(false);
                };
                #[cfg(any(test, feature = "test-support"))]
                let _busy_lane = if FIELD_RESTAGE_BUSY_LANE.try_with(|()| ()).is_ok() {
                    Some(owner.spell_lane.try_acquire().ok_or(DurabilityError::Unavailable)?)
                } else {
                    None
                };
                let permit = receipt.try_permit().ok_or(DurabilityError::Unavailable)?;
                let current = {
                    let runtime = owner.runtime.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    let states = owner.states.spell_states.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    captured.matches_current(&runtime, &states, &objects, pending)
                };
                if !current {
                    tx.into_inner().rollback().await?;
                    return Ok(false);
                }
                let write = read.authorize_write(&mut tx, &permit, owner.root).await
                    .map_err(|_| DurabilityError::Unavailable)?;
                let replacement = owner.stage_player_field_ticks(
                    &mut tx, captured, &write, pending.actor, pending.session, pending.position,
                    pending.now_us, pending.initial, pending.before.clone(),
                    pending.condition_next.clone(), pending.ticks.clone(),
                ).await;
                let mut replacement = match replacement {
                    Ok(replacement) => replacement,
                    // A refused INSERT proves no replacement was committed.
                    // Keep the original occurrence for the next lane turn.
                    Err(error @ DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement)) => {
                        return Err(error);
                    }
                    Err(_) => {
                        tx.into_inner().rollback().await?;
                        return Ok(false);
                    }
                };
                if replacement.next != pending.next || replacement.receipts != pending.receipts
                    || replacement.cycle != pending.cycle || replacement.binding != pending.binding
                {
                    tx.into_inner().rollback().await?;
                    return Ok(false);
                }
                {
                    let runtime = owner.runtime.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    let mut states = owner.states.spell_states.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    if !captured.matches_current(&runtime, &states, &objects, &replacement) {
                        return Err(DurabilityError::Unavailable);
                    }
                    replacement.reserve_install(&mut states)?;
                }
                for event in &pending.snow_events {
                    crate::durability::account_achievement::add_snowbunny_progress(
                        &mut tx, pending.fence.character_id, event,
                    ).await?;
                }
                drop(permit);
                replacement.snow_events = std::mem::take(&mut receipt.attempt_mut().snow_events);
                *receipt.attempt_mut() = replacement;
                receipt.commit(tx.into_inner(), deadline).await?;
                Ok(true)
            })
        }).await?;
        let (mut permit, pending) = receipt.resume().await.ok_or(DurabilityError::Unavailable)?;
        let window = permit.open_commit_window(pending, park);
        if committed {
            #[cfg(any(test, feature = "test-support"))]
            if FIELD_RESTAGE_BUSY_LANE.try_with(|()| ()).is_ok() {
                return Err(DurabilityError::Unavailable);
            }
            let mut runtime = self
                .runtime
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?;
            let mut states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| DurabilityError::Unavailable)?;
            if !window.attempt().matches_current(&runtime, &states) {
                return Err(DurabilityError::Unavailable);
            }
            window.attempt().reserve_install(&mut states)?;
            window.install().install(&mut runtime, &mut states);
        } else {
            window.release();
        }
        Ok(permit)
    }
}
