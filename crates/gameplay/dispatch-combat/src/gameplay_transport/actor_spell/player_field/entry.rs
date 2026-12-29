//! Initial field damage stages against a captured physical predecessor. The
//! Channel can run other owners while SQL qualifies and records the candidate.

use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::pvp_live::LivePvpActors;
use crate::durability::spell_field_policy::FieldWorldType;
use crate::durability::spell_items_abi::DurableFieldOrigin;
use crate::durability::{
    DurabilityError, pvp_live as pvp_storage, spell_field_policy, spell_item_transaction as storage,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::foundation::{CommandId, CommandRef, GameSessionState};
use crate::gameplay_transport::actor_spell::player_field::{
    PendingPlayerField, PlayerFieldContact,
};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::monster_combat_lane::native_ticks::PlayerDeath;
use crate::spell::cast::PlayerSpellState;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{
    ExpertMode, PvpActor, PvpTarget, check_pvp_legality, pvp_damage,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::field_step_ingress::StepFieldEntry;
use oteryn_gameplay_foundation::foundation::condition::{ConditionTick, TickKind};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementLocalPosition,
    pub level: u32,
    pub eligible: bool,
}

pub fn source_for(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    origin: &DurableFieldOrigin,
) -> Option<Source> {
    let (actor, session, state) = states.actors.iter().find(|(actor, session, _)| {
        actor.placement_identity() == origin.actor_placement_digest
            && *session.as_bytes() == origin.game_session_id
            && !states.is_dead(*actor)
            && runtime
                .player_control_facts(*actor, *session)
                .is_ok_and(|facts| facts.control_loss.is_none())
    })?;
    Some(Source {
        actor: *actor,
        session: *session,
        position: runtime.read_actor_position(*actor).ok()?.position(),
        level: state.character_facts().level,
        eligible: !runtime.is_tibiadrome(*actor)
            && !runtime
                .actor_staff_visibility(*actor)
                .is_ok_and(|facts| facts.0),
    })
}

pub struct PreparedPlayerFieldEntry {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementLocalPosition,
    pub now_us: u64,
    pub before: PlayerSpellState,
    pub next: PlayerSpellState,
    pub ticks: Vec<ConditionTick<String>>,
    pub origin: DurableFieldOrigin,
    pub source: Option<Source>,
    pub pair: Option<LivePvpActors>,
    pub source_tile_open: bool,
    pub target_tile_open: bool,
    pub target_eligible: bool,
    pub attributed: bool,
    pub shielding: u32,
    pub content_digest: [u8; 32],
    pub reentry_protected: bool,
}

impl StepFieldEntry for PreparedPlayerFieldEntry {
    // The inherent method of the same name.
    fn matches_current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool {
        PreparedPlayerFieldEntry::matches_current(self, runtime, states)
    }
}

impl PreparedPlayerFieldEntry {
    #[allow(
        clippy::too_many_arguments,
        reason = "capture the actual field, actor and room owners"
    )]
    pub fn capture(
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        now_us: u64,
        contact: PlayerFieldContact,
    ) -> Result<Self, DurabilityError> {
        let reentry_protected = runtime
            .current_player_reentry_protection(actor, session, now_us)
            .map_err(|_| DurabilityError::Unavailable)?;
        let before = states
            .get(runtime, actor, session)
            .ok_or(DurabilityError::Unavailable)?
            .clone();
        let (next, ticks) =
            crate::gameplay_transport::actor_spell::player_field::prepare_entry_conditions(
                runtime, actor, session, now_us, &before, &contact,
            )?;
        let source = source_for(runtime, states, &contact.origin);
        let static_owner =
            crate::durability::native_world_read::qualified_static_owner(room, runtime, objects)
                .map_err(|_| DurabilityError::Unavailable)?;
        let entry = matches!(
            static_owner,
            crate::durability::native_world_read::WorldStaticOwnerBorrow::Entry(_)
        );
        let pair = source
            .filter(|source| source.actor != actor)
            .and_then(|source| {
                LivePvpActors::capture(runtime, source.actor, source.session, actor, session)
            });
        let source_tile_open =
            source.is_none_or(|source| !entry || !static_owner.blocks_movement(source.position));
        let target_tile_open = !entry || !static_owner.blocks_movement(position);
        let shielding = before
            .wheel_battle_instinct(runtime, actor, now_us)
            .ok_or(DurabilityError::Unavailable)?
            .shielding;
        Ok(Self {
            actor,
            session,
            position,
            now_us,
            before,
            next,
            ticks,
            source,
            pair,
            source_tile_open,
            target_tile_open,
            target_eligible: !runtime.is_tibiadrome(actor)
                && !runtime
                    .actor_staff_visibility(actor)
                    .is_ok_and(|facts| facts.0),
            origin: contact.origin,
            attributed: contact.attributed,
            shielding,
            content_digest: runtime.content_pin().server_artifact_digest(),
            reentry_protected,
        })
    }

    pub fn matches_current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool {
        states.get(runtime, self.actor, self.session) == Some(&self.before)
            && runtime
                .current_player_reentry_protection(self.actor, self.session, self.now_us)
                .is_ok_and(|protected| protected == self.reentry_protected)
            && source_for(runtime, states, &self.origin) == self.source
            && self.pair.as_ref().is_none_or(|pair| {
                self.source
                    .is_some_and(|source| pair.matches_current(runtime, source.session))
            })
            && self
                .before
                .wheel_battle_instinct(runtime, self.actor, self.now_us)
                .is_some_and(|bonus| bonus.shielding == self.shielding)
            && runtime.content_pin().server_artifact_digest() == self.content_digest
            && self.target_eligible
                == (!runtime.is_tibiadrome(self.actor)
                    && !runtime
                        .actor_staff_visibility(self.actor)
                        .is_ok_and(|facts| facts.0))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the actual standing transaction and current content are explicit"
    )]
    pub async fn record(
        &self,
        owner: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
        tx: &mut Type2Transaction<'_>,
        write: &storage::StandingTileWrite<'_>,
        step: &storage::PlayerStepRead,
        room: &crate::content::QualifiedNativeEntryRoom,
        mint_death: fn() -> Option<crate::durability::character_death::PlayerDeathOccurrence>,
    ) -> Result<Option<PendingPlayerField>, DurabilityError> {
        let read = write.read();
        if self.ticks.is_empty() {
            return Ok(None);
        }
        let mut next = self.next.clone();
        let world = spell_field_policy::read_world_field_policy_in_transaction(
            tx,
            owner.root,
            read.fence().runtime_scope,
            read.fence().scope_ownership_generation.get(),
        )
        .await?
        .ok_or(DurabilityError::Unavailable)?;
        let mode = world.mode();
        let level = world.bind(tx).protection_level();
        if mode == FieldWorldType::NoPvp || self.before.character_facts().level < level {
            return Ok(None);
        }
        let source = if let Some(source) = self.source {
            let current = FreshAdmissionStore::from_root(owner.root.clone())
                .current_session_in_transaction(tx, source.session)
                .await?;
            let fence = (current.session_state() == GameSessionState::Active)
                .then(|| oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current))
                .flatten()
                .filter(|fence| {
                    *fence.character_id.as_bytes() == self.origin.character_id
                        && fence.character_lease_generation
                            == self.origin.character_lease_generation
                        && fence.runtime_scope == read.fence().runtime_scope
                        && fence.scope_ownership_generation
                            == read.fence().scope_ownership_generation
                });
            fence.map(|fence| (source, fence))
        } else {
            None
        };
        let scope_content_matches = self.origin.content_digest == read.content_digest()
            && self.origin.catalog_digest == read.content_digest()
            && self.origin.source_scope_generation == read.fence().scope_ownership_generation.get();
        if !scope_content_matches {
            return Err(DurabilityError::Unavailable);
        }
        let authority = if let Some((source, fence)) = source {
            let command = CommandRef::new(
                source.session,
                CommandId::new(self.origin.creation_command_id)
                    .map_err(|_| DurabilityError::Unavailable)?,
            );
            Some(
                storage::assert_standing_field_source(
                    tx,
                    write,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    command,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?,
            )
        } else {
            None
        };
        let mut attacker = None;
        let mut target_black = false;
        let legal = match (source, authority.as_ref()) {
            (None, _) => {
                let cells = room.movement_cells();
                let tile = cells
                    .spell_tiles()
                    .lookup(
                        cells.scope(),
                        crate::content::LogicalCell {
                            x: self.position.x,
                            y: self.position.y,
                            z: i32::from(self.position.floor),
                        },
                    )
                    .map_err(|_| DurabilityError::Unavailable)?;
                !tile.flags().protection_zone && tile.no_pvp_zone() == Some(false)
            }
            (Some((source, fence)), Some(_))
                if source.actor == self.actor
                    && mode == FieldWorldType::PvpEnforced
                    && self.target_tile_open =>
            {
                let tile = step
                    .combat_tile(tx, room, self.position, read)
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                target_black = sqlx::query_scalar("SELECT COALESCE((SELECT skull=2 AND skull_until>clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid),false)")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
                !tile.flags().protection_zone && tile.no_pvp_zone() == Some(false)
            }
            (Some((source, _)), Some(authority))
                if source.actor != self.actor
                    && source.eligible
                    && self.target_eligible
                    && source.level >= level
                    && self.source_tile_open
                    && self.target_tile_open =>
            {
                let Some(pair) = self.pair.as_ref() else {
                    return Ok(None);
                };
                let tiles = async {
                    let a = step.combat_tile(tx, room, source.position, read).await?;
                    let t = step.combat_tile(tx, room, self.position, read).await?;
                    let facts =
                        pvp_storage::read_prepared_live_pvp(tx, owner.root, authority, pair)
                            .await?;
                    Ok::<_, storage::SpellItemError>((a, t, facts))
                }
                .await;
                let Ok((a, t, facts)) = tiles else {
                    return Ok(None);
                };
                let actor = PvpActor {
                    level: source.level,
                    in_protection_zone: a.flags().protection_zone,
                    on_no_pvp_tile: a.no_pvp_zone(),
                    post_login_immune: facts.post_login_immune,
                    black_skull: facts.actor_black,
                    secure_mode: false,
                    expert_mode: ExpertMode::RedFist,
                };
                let target = PvpTarget {
                    level: self.before.character_facts().level,
                    in_protection_zone: t.flags().protection_zone,
                    on_no_pvp_tile: t.no_pvp_zone(),
                    marked: facts.marked,
                };
                if check_pvp_legality(facts.world, &actor, &target, &facts.relation).is_err() {
                    return Ok(None);
                }
                target_black = facts.target_black;
                attacker = Some((source, authority, facts));
                true
            }
            _ => false,
        };
        if !legal {
            return Ok(None);
        }
        let cycle = crate::gameplay_transport::actor_spell::player_field::cycle_for(
            self.actor,
            self.session,
            &self.before,
            self.now_us,
        );
        let mut receipts = Vec::new();
        let mut locks = Vec::new();
        let mut public_cause = None;
        let mut qualified = false;
        for tick in &self.ticks {
            let TickKind::Damage {
                amount,
                refused,
                element,
                ..
            } = tick.kind
            else {
                return Err(DurabilityError::Unavailable);
            };
            if refused {
                continue;
            }
            qualified = true;
            let ruse = amount > 0
                && crate::spell::actor_conditions::ruse_dodges_at(
                    self.content_digest,
                    self.actor,
                    &next,
                    &self.now_us.to_le_bytes(),
                    next.revision(),
                );
            let amount = if self.attributed && source.is_some() {
                pvp_damage(amount, target_black)
            } else {
                amount
            };
            // A successful dodge never reaches equipment absorption or its charge writer.
            let magnitude = if ruse {
                amount
            } else {
                owner
                    .host
                    .equipped_field_damage(tx, write, element, amount, true, cycle)
                    .await?
            };
            if magnitude == 0 {
                next.conditions = self.before.conditions.clone();
            }
            let kind = crate::player_lethal::PlayerHitKind::from_dot(element);
            let stage_hit = |state: &PlayerSpellState, magnitude| {
                crate::spell::actor_conditions::stage_typed_hit_after_ruse_with_shielding(
                    state,
                    magnitude,
                    kind,
                    self.now_us,
                    ruse && magnitude > 0,
                    self.shielding,
                )
            };
            let (successor, hit, _) =
                stage_hit(&next, magnitude).map_err(|_| DurabilityError::Unavailable)?;
            if let Some((source, authority, facts)) = &attacker
                && self.attributed
            {
                let mana_after_shield =
                    if successor.wheel_gift_activation() == next.wheel_gift_activation() {
                        successor.vitals().mana
                    } else {
                        let mut without_gift = next.clone();
                        let mut effects = next
                            .wheel_effects_at(self.now_us)
                            .ok_or(DurabilityError::Unavailable)?
                            .clone();
                        effects.revelation_stages.remove("gift_of_life");
                        without_gift.install_wheel_effects(effects);
                        stage_hit(&without_gift, magnitude)
                            .map_err(|_| DurabilityError::Unavailable)?
                            .0
                            .vitals()
                            .mana
                    };
                let damage = hit
                    .applied
                    .checked_add(
                        next.vitals()
                            .mana
                            .checked_sub(mana_after_shield)
                            .ok_or(DurabilityError::Unavailable)?,
                    )
                    .ok_or(DurabilityError::Unavailable)?;
                next = successor;
                next.stage_committed_player_hit_history(
                    source.actor,
                    source.session,
                    self.origin.character_lease_generation,
                    self.now_us,
                )
                .map_err(|_| DurabilityError::Unavailable)?;
                let (occurrence, binding) =
                    crate::gameplay_transport::actor_spell::player_field::hit_receipt(
                        self.actor,
                        self.session,
                        &self.before,
                        &next,
                        tick,
                    );
                owner.drop_harmed_copies([source.session, self.session]);
                pvp_storage::record_field_pvp_harm_in_transaction(
                    tx, authority, facts, occurrence, binding, damage,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                receipts.push((occurrence, binding));
                locks.extend(crate::gameplay_transport::pvp_live::harm_locks(
                    facts,
                    (source.actor, source.session),
                    (self.actor, self.session),
                ));
                if next.vitals().health == 0 {
                    public_cause = Some(
                        crate::durability::character_death::PublicDeathCause::Player {
                            character_id: self.origin.character_id,
                        },
                    );
                }
            } else {
                next = successor;
            }
            if next.vitals().health == 0 {
                break;
            }
        }
        if !qualified {
            return Ok(None);
        }
        next.source_set_batch_revision(
            self.before
                .revision()
                .checked_add(1)
                .ok_or(DurabilityError::Unavailable)?,
        );
        let death = if next.vitals().health == 0 {
            Some(PlayerDeath {
                public_cause,
                occurrence: mint_death().ok_or(DurabilityError::Unavailable)?,
                cell: self.position,
            })
        } else {
            None
        };
        let binding = crate::gameplay_transport::actor_spell::player_field::cycle_binding(
            &self.before,
            &next,
            self.position,
            &self.ticks,
        );
        pvp_storage::record_field_cycle_in_transaction(tx, write, cycle, binding)
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        Ok(Some(PendingPlayerField {
            actor: self.actor,
            session: self.session,
            before: self.before.clone(),
            next,
            condition_next: self.next.clone(),
            ticks: self.ticks.clone(),
            position: self.position,
            death,
            fence: *read.fence(),
            content: read.content_digest(),
            target: read.target().clone(),
            receipts,
            snow_events: Vec::new(),
            cycle,
            binding,
            locks,
            now_us: self.now_us,
            initial: true,
            wheel_shielding: self.shielding,
        }))
    }
}
