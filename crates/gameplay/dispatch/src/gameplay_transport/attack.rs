//! ATTACK-1b: the Channel owner's attack-target state and auto-attack swing timer (ATTACK-0 §3,
//! §4, §9; `docs/architecture/reviews/OTERYN_GAME_ATTACK0_ATTACK_TARGET_AND_AUTO_ATTACK_DECISION_2026-09-30.md`).
//!
//! One entry per (player actor, session): the held creature target, the runtime-only fight modes
//! and the in-fight deadline. A due swing is one `AutoAttack` GAME-ABILITY-01 damage plan
//! committed by the physical owner under the swing identity `(character, lease generation,
//! session, lineage, swing ordinal)`: the lineage is the `CommandRef` of the `ATTACK_TARGET`
//! command that set the target and the ordinal counts the swings of that lineage from 0.
//! ATTACK-2: the swing uses the held melee weapon's attack (fists otherwise), and the creature
//! meets it with its block budget, its source defence and its armor (§4, §5).
//! Player targets use the same physical batch with current PvP legality and durable harm.
//! RANGED-ATTACK-1 resolves ranged Item authoring alongside that melee projection: launcher
//! range and matching ammo, throwing break rules, or a wand/rod's element, bounds and mana.
//! These shots retain the same timer, target, fenced damage and skill-training owners.
//!
//! CHASE-1 (RANGED-0 §8): with `chase=CHASE` and a held target the owner steps the player towards
//! the nearest tile next to it, one Movement-owner step at a time on the player's own pacing
//! clock, along a bounded path search (`combat_attack::chase`). A client step wins: it drops the
//! route and chase re-paths at its next 1,000 ms check. `STAND` never moves the player. `secure`
//! has no creature-target effect; its PvP refusal waits for player targets (PVP-RT-1).

pub(super) use activity_transfer::PreparedActivityAttackStates;
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::activity_transfer;

pub(super) mod charm_combat;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::creature_blow;
mod cyclopedia;
mod drain;
#[cfg(test)]
pub(in crate::gameplay_transport) use drain::CLEAR_RANGED_TARGET_AFTER_PAYMENT;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::entries;
pub(super) mod equipped_offence;
pub(super) use equipped_offence::HitModifiers;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::momentum;
mod monk_shrines;
mod perfect_shot;
pub(super) mod player_block;
pub(super) use player_block::PvpBlock;
pub(in crate::gameplay_transport) mod ranged;
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::shared_experience;
pub(super) mod skill_training;
mod swing_inputs;

#[cfg(test)]
use oteryn_protocol_oteryn::attack::FightMode as WireFightMode;
#[cfg(test)]
use oteryn_protocol_oteryn::attack::encode_actor_combat_state;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::attack::{
    ActorCombatState, AttackIntentDisposition, ChaseMode, FightModes,
};
use oteryn_protocol_oteryn::attack::{
    MAX_ATTACK_TARGET_CHANGES_PER_SECOND, MAX_FIGHT_MODE_CHANGES_PER_SECOND,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};
#[cfg(test)]
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::time::{Duration, Instant};

use super::ComposedFreshAdmission;
use crate::ability::{
    AbilityIntent, AbilityOccurrence, CommitGroup, Effect, EffectPlan, ProposalSource, RevisionSet,
};
use crate::combat_attack::{AttackConstants, BlockBudget, FightMode};
#[cfg(test)]
#[allow(unused_imports)]
use crate::combat_attack::{TargetFacts, TargetRefusal};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{LogicalCell, QualifiedNativeEntryRoom};
use crate::durability::character_equipment::EquippedItem;
use crate::durability::character_proficiency::ProficiencyDefinitions;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::CommandId;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::movement::CardinalStep;
use crate::spell::combat_execution::actor_atom;

// Crystal soul_war_mechanics.lua:1091-1098: the event scales each
// post-mitigation component before Game's Wheel additions, including zero.
fn cruelty_health_component(component: i64, drain: Option<u64>) -> Option<i64> {
    let Some(drain) = drain else {
        return Some(component);
    };
    let scaled = component as f64 * (1.0 - drain as f64 / 100.0).max(0.0);
    (scaled.is_finite() && scaled >= 0.0 && scaled < i64::MAX as f64).then(|| scaled.trunc() as i64)
}

const _: () = assert!(
    MAX_INTENTS_PER_WINDOW as u32 == MAX_ATTACK_TARGET_CHANGES_PER_SECOND
        && MAX_INTENTS_PER_WINDOW as u32 == MAX_FIGHT_MODE_CHANGES_PER_SECOND
);
/// How often a connection with domain 10 runs the owner's swing timer and looks for a changed
/// combat state.
pub const COMBAT_REFRESH: Duration = Duration::from_millis(250);

pub use oteryn_gameplay_combat_rules::resolution::WEAPON_REFRESH_MICROS;

pub use oteryn_gameplay_combat_rules::resolution::SwingWeapon;

/// The swing weapon of equipped hands, resolved by the pure Combat Rules owner.
pub fn swing_weapon(content: &NativeGameplayState, items: &[EquippedItem]) -> Option<SwingWeapon> {
    oteryn_gameplay_combat_rules::resolution::swing_weapon(content, |slot| {
        items.iter().find(|item| item.slot == slot).map(|item| {
            (
                item.definition.production_key.as_str(),
                item.definition.revision_ref.as_str(),
            )
        })
    })
}

use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity;
pub use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivityObservation;

pub use oteryn_gameplay_combat_rules::dispatch_target::in_protection_zone as in_protection_zone_rule;

pub use oteryn_gameplay_combat_rules::dispatch_target::chase_path_tile as chase_path_tile_rule;

/// CHASE-1: whether a player chase may path over `cell` (CREATURE-AI-0 §5.3 with RANGED-0 §8). It
/// is a Walkable cell of the Movement owner's cells, no closed door blocks it, and it is no
/// teleport, protection-zone or floor-change tile: a chase never changes floors. Unknown tile
/// facts refuse, except on the accepted entry room without a tile document, whose Movement owner
/// admits a step on terrain and doors alone.
pub(super) fn chase_path_tile(
    cells: &crate::content::NativeEntryMovementCells,
    blocking: &dyn crate::map::floor::CellBlocker,
    cell: MovementLocalPosition,
) -> bool {
    let target = LogicalCell {
        x: cell.x,
        y: cell.y,
        z: i32::from(cell.floor),
    };
    chase_path_tile_rule(
        cells,
        target,
        crate::movement::source_floor_change::is_source_profile(cells),
    ) && !blocking.blocks(target)
        && !crate::map::floor::is_teleport(cells, target)
}

pub use oteryn_gameplay_combat_rules::charm_hook::run_charm_hook;

use oteryn_gameplay_dispatch_core::gameplay_transport::attack::MAX_INTENTS_PER_WINDOW;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    BLACK_SKULL_RECHECK, WORLD_TYPE_RECHECK,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    ATTACK_INTENT_WINDOW, CombatContinuity, IntentWindow,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    ActorAttack, WeaponFacts, WeaponSource, in_protection_zone, pacified_applied_since, swing_draw,
    target_facts,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    AttackTargetReason, log_target_reason, sees,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    actor_order, pacified_slot, refusal_reason,
};

/// Translate the runtime swing identity into plain deterministic rule inputs.
fn swing_occurrence(
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    tag: &[u8],
) -> DecisionOccurrenceId {
    oteryn_gameplay_combat_rules::resolution::swing_occurrence(
        attacker.placement_identity(),
        (
            *lineage.game_session_id().as_bytes(),
            lineage.command_id().get(),
        ),
        ordinal,
        tag,
    )
}

fn creature_mitigated(
    root: &GameplayDecisionRoot,
    constants: &AttackConstants,
    (attacker, lineage, ordinal): (ExactActorRef, CommandRef, u16),
    damage: i64,
    defence: Option<(u32, u32)>,
    armor: u32,
) -> Option<(i64, oteryn_gameplay_progression::hit_training::HitBlock)> {
    oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block(
        root,
        constants,
        attacker.placement_identity(),
        (
            *lineage.game_session_id().as_bytes(),
            lineage.command_id().get(),
        ),
        ordinal,
        damage,
        defence,
        armor,
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The swing as one Ability plan: a client-proposed damage effect on the held target,
/// committed atomically by the Channel owner under the swing's identity. The target atom is the
/// creature slot's `target_identity` (its definition key), which the owner commit compares.
fn swing_plan(
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    magnitude: i64,
    content_digest: &[u8; 32],
    target_identity: &str,
    formula: &str,
) -> Option<EffectPlan> {
    let issuer = actor_atom(attacker);
    let target_atom = target_identity.to_owned();
    let occurrence = swing_ability_occurrence(attacker, lineage, ordinal, content_digest, formula)?;
    let proposal = AbilityIntent::resolve(
        ProposalSource::Client,
        &issuer,
        &[&target_atom],
        &[&target_atom],
    )
    .ok()?;
    let effect = Effect::damage(&target_atom, magnitude).ok()?;
    let group = CommitGroup::atomic("channel-owner", occurrence.id().as_str()).ok()?;
    EffectPlan::immediate(occurrence, proposal, vec![effect], Vec::new(), group).ok()
}

fn swing_ability_occurrence(
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    content_digest: &[u8; 32],
    formula: &str,
) -> Option<AbilityOccurrence> {
    let occurrence_id = format!(
        "auto-attack:{}:{}:{}:{ordinal}",
        hex(&attacker.placement_identity()),
        hex(lineage.game_session_id().as_bytes()),
        lineage.command_id().get(),
    );
    let revisions = RevisionSet::new(
        "ruleset:attack-v1",
        &format!("content:{}", hex(content_digest)),
        "world:attack-v1",
        formula,
        "simulation:v1",
    )
    .ok()?;
    AbilityOccurrence::new(&occurrence_id, revisions).ok()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// CHASE-1 (RANGED-0 §8): the chase step of `actor` due now, if any, taken as one ordinary
    /// paced step through the Movement owner, which revalidates it like a client step. A step
    /// that does not move drops the route. `None` when the chase takes no step.
    pub(in crate::gameplay_transport) async fn chase_step_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(super::StepOutcome, Option<Duration>)> {
        use super::FreshAdmissionAuthority as _;
        let room = self.rooms().gate_chase_step()?;
        let step = {
            // Lock order: runtime, spell states, door, then attack.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            // DEATH-2 §4.2: a dead player takes no input, the chase included.
            if states.is_dead(actor) {
                return None;
            }
            // The same closed doors a player step reads (`paced_step`).
            let (none, bundle_doors, legacy);
            let blocking: &dyn crate::map::floor::CellBlocker = if self
                .rooms()
                .gate_source_world()
                .is_some_and(|room| room.source_world().is_some())
            {
                none = std::collections::BTreeSet::<LogicalCell>::new();
                &none
            } else if let Some(map) = self.bundle_map() {
                bundle_doors = crate::map::floor::BundleDoors(&map.facts);
                &bundle_doors
            } else {
                legacy = self.door.lock().await.blocking_cells().clone();
                &legacy
            };
            let cells = self.movement_cells();
            let mut attack = self.states.attack.lock().await;
            // Owner time is read once the locks that serialize chase decisions are held, so the
            // Channel search budget sees its windows in order (`RANGED0-RL-03`).
            let now = self.owner_now();
            // ATTACK-0 §4: a `pacified` applied over the held target clears it before the chase
            // reads it.
            attack.settle_pacified_target(&runtime, &states, actor, session);
            attack.settle_invisible_target(&runtime, &states, actor, session, now);
            attack.chase_decision(&runtime, room, actor, session, now, |cell| {
                chase_path_tile(cells, blocking, cell)
            })?
        };
        let direction = match step {
            CardinalStep::North => super::StepDirection::North,
            CardinalStep::East => super::StepDirection::East,
            CardinalStep::South => super::StepDirection::South,
            CardinalStep::West => super::StepDirection::West,
            CardinalStep::NorthEast => super::StepDirection::NorthEast,
            CardinalStep::SouthEast => super::StepDirection::SouthEast,
            CardinalStep::SouthWest => super::StepDirection::SouthWest,
            CardinalStep::NorthWest => super::StepDirection::NorthWest,
        };
        let (outcome, duration) = self.paced_step(actor, session, direction).await;
        if outcome.moved_to.is_none() {
            let blocked = outcome.disposition == super::StepDisposition::Blocked;
            // The refused cell's 2 s starts when the refusal returned (`RANGED0-RL-08`).
            let mut attack = self.states.attack.lock().await;
            let now = self.owner_now();
            attack.chase_step_refused(actor, session, now, blocked);
        }
        Some((outcome, duration))
    }
    /// CHASE-1: the actor-owned pacing deadline of `actor` still ahead of now.
    pub(in crate::gameplay_transport) async fn actor_step_deadline_now(
        &self,
        actor: ExactActorRef,
    ) -> Option<Instant> {
        self.states
            .attack
            .lock()
            .await
            .step_deadline(actor, Instant::now())
    }
    /// CHASE-1: claim `actor`'s pacing clock for one step; `Some` when it is still held.
    pub(in crate::gameplay_transport) async fn begin_actor_step_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
    ) -> Option<Instant> {
        self.states
            .attack
            .lock()
            .await
            .begin_step(actor, holder, Instant::now())
    }
    /// CHASE-1: the claimed step ended; `actor`'s pacing clock is now due at `due`, or free.
    pub(in crate::gameplay_transport) async fn record_actor_step_deadline_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        due: Option<Instant>,
    ) {
        self.states
            .attack
            .lock()
            .await
            .record_step_deadline(actor, holder, Instant::now(), due);
    }
    /// CHASE-1: whether `actor`'s chase search waits for a later owner window.
    pub(in crate::gameplay_transport) async fn chase_search_waiting_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.states
            .attack
            .lock()
            .await
            .chase_search_waiting(actor, session)
    }
    /// CHASE-1: a client step of `actor` wins over its chase.
    pub(in crate::gameplay_transport) async fn chase_yield_to_client(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        let now = self.owner_now();
        self.states
            .attack
            .lock()
            .await
            .chase_yield_to_client(actor, session, now);
    }
    /// Read the swing weapon of this connection's `actor` from the equipment owner when its
    /// held target's swings need one ([`ChannelAttackStates::weapon_read_due`]). A failed read
    /// stores nothing: the swings go on with the last weapon while its equipment has not moved,
    /// and wait without one.
    pub(in crate::gameplay_transport) async fn refresh_attack_weapon(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.refresh_attack_weapon_at_time(actor, session, None)
            .await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn refresh_attack_weapon_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        self.refresh_attack_weapon_at_time(actor, session, Some(now))
            .await;
    }

    async fn refresh_attack_weapon_at_time(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: Option<SemanticTimeMicros>,
    ) {
        let Some(content) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return;
        };
        let requested_at = now.unwrap_or_else(|| self.owner_now());
        let (digest, level) = {
            let runtime = self.runtime.lock().await;
            let level = self.states.spell_states.try_lock().ok().and_then(|states| {
                states
                    .get(&runtime, actor, session)
                    .map(|state| state.character_facts().level)
            });
            (runtime.content_pin().server_artifact_digest(), level)
        };
        let copies = &self.states.owner_copies;
        let due = self.states.attack.lock().await.weapon_read_due(
            actor,
            session,
            &digest,
            level,
            requested_at,
            copies,
        );
        let Some(epoch) = due else {
            return;
        };
        let Some(before) = copies.gear(session) else {
            return;
        };
        let inputs = if copies.note(session).proven() {
            let Some(inputs) = self.swing_inputs(actor, session, true).await else {
                return;
            };
            Some(inputs)
        } else {
            None
        };
        let equipment = match &inputs {
            Some(inputs) => Some(inputs.worn.equipment().clone()),
            None => super::equipment_move::read_current_equipment(self, session).await,
        };
        let Some(equipment) = equipment else {
            return;
        };
        let read_at = now.unwrap_or_else(|| self.owner_now());
        if equipment.content_digest != digest || content.source_digest() != digest {
            return;
        }
        let weights = super::item_ref_admission::NativeItemWeights(content);
        let quiver_entries = if let Some(inputs) = &inputs {
            inputs.quiver.as_ref().clone()
        } else if equipment.items.iter().any(|item| {
            matches!(item.slot, 6 | 10)
                && crate::durability::item_loop_move::ItemLoopContent::is_quiver(
                    &weights,
                    &item.definition,
                )
        }) {
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                self.root.clone(),
            )
            .current_session_at(session)
            .await;
            let Some(fence) = current
                .ok()
                .and_then(|current| super::item_fence_of(current.0))
            else {
                return;
            };
            let Some(entries) = self
                .root
                .read_quiver_ammunition(
                    self.character,
                    self.holder,
                    &fence,
                    equipment.clone(),
                    &super::item_ref_admission::NativeItemWeights(content),
                )
                .await
                .ok()
            else {
                return;
            };
            copies.after_shots(session, entries)
        } else {
            Vec::new()
        };
        if !quiver_entries.is_empty() && level.is_none() {
            return;
        }
        let Some(ranged) = ranged::loadout(
            content,
            &equipment,
            &quiver_entries,
            level.unwrap_or_default(),
        ) else {
            return;
        };
        let Some(weapon) = swing_weapon(content, &equipment.items) else {
            return;
        };
        let item_key = self.proficiency_catalogue.as_ref().and_then(|catalogue| {
            equipment
                .items
                .iter()
                .filter(|item| matches!(item.slot, 5 | 6 | 10))
                .find_map(|item| {
                    catalogue
                        .resolve_weapon(&item.definition.production_key)
                        .map(|value| value.canonical_item_key)
                })
        });
        if inputs.is_none()
            && let Some(catalogue) = self.proficiency_catalogue.as_ref()
            && let Ok((current, _)) =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    self.root.clone(),
                )
                .current_session_at(session)
                .await
            && let Ok(character) =
                crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
            && let Ok((tracks, _)) = self
                .root
                .read_character_proficiency_with_definitions(
                    self.character,
                    character,
                    None,
                    std::sync::Arc::clone(catalogue) as std::sync::Arc<dyn ProficiencyDefinitions>,
                )
                .await
            && let Ok(mut sessions) = self.states.proficiencies.lock()
        {
            let owner = sessions.entry(session).or_default();
            for stored in tracks {
                if let Some(track) = catalogue.live_track(&stored) {
                    owner.install_track(stored.state.item_key().to_owned(), track);
                }
            }
            if let Some(key) = item_key.as_deref()
                && owner.track(key).is_none()
                && let Some(track) = catalogue.empty_track(key)
            {
                owner.install_track(key, track);
            }
        }
        // The combined read or its copy installed the stored tracks already.
        if inputs.as_ref().is_some_and(|inputs| inputs.tracked)
            && let Some(catalogue) = self.proficiency_catalogue.as_ref()
            && let Some(key) = item_key.as_deref()
            && let Ok(mut sessions) = self.states.proficiencies.lock()
            && let Some(owner) = sessions.get_mut(&session)
            && owner.track(key).is_none()
            && let Some(track) = catalogue.empty_track(key)
        {
            owner.install_track(key, track);
        }
        let gear = match &inputs {
            // A write since the copies were taken: the next turn reads again.
            Some(inputs) => match copies.gear_of(inputs.note) {
                Some(gear) => gear,
                None => return,
            },
            None => before,
        };
        self.states.attack.lock().await.store_weapon(
            actor,
            session,
            epoch,
            WeaponFacts {
                weapon,
                item_key,
                ranged,
                content_digest: digest,
            },
            WeaponSource {
                gear,
                inputs: inputs.as_ref().map(|inputs| inputs.note),
                read_at,
            },
        );
        // The Cyclopedia's combat page follows the worn equipment; its own reads would otherwise
        // repeat for every swing.
        if inputs.is_none_or(|inputs| inputs.equipment_read) {
            let _ = self.refresh_cyclopedia_combat(actor, session, None).await;
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "channel_owner_auto_attack_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "attack_gate_tests.rs"]
pub(super) mod gate_tests;

/// SPELL-TARGET-1: a held target inside the spell range but outside the reference window is
/// out of sight (`TargetIllegal` in ordinary combat).
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod sees_tests {
    use super::*;

    fn at(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 7 }
    }

    #[test]
    fn held_swing_preview_skips_the_clone_before_it_is_due() -> Result<(), &'static str> {
        // Guard the cost of the per-attacker loop independently of machine speed.
        let preview = include_str!("attack/drain.rs")
            .split_once("fn swing_candidate_targets(")
            .ok_or("swing preview")?
            .1;
        let before_clone = preview
            .split_once("entry.clone()")
            .ok_or("preview clone")?
            .0;
        assert!(before_clone.contains(".next_due("));
        Ok(())
    }

    #[test]
    fn held_creature_selection_skips_player_census() -> Result<(), &'static str> {
        // Guard the cost of the per-attacker loop independently of machine speed.
        let facts = include_str!("../../../dispatch-core/src/gameplay_transport/attack.rs")
            .split_once("fn target_facts(")
            .ok_or("target resolution")?
            .1;
        let before_players = facts
            .split_once(".visible_players_and_npcs()")
            .ok_or("player census")?
            .0;
        assert!(before_players.contains("contains_live_creature(target)"));
        assert!(before_players.contains("let attackable_kind = if creature"));
        Ok(())
    }

    #[test]
    fn reference_window_bounds_the_held_target() {
        let caster = at(100, 100);
        assert!(sees(caster, at(108, 107)));
        assert!(sees(caster, at(92, 94)));
        assert!(!sees(caster, at(100, 108)), "dy +8 is outside the window");
        assert!(!sees(caster, at(100, 93)), "dy -7 is outside the window");
        assert!(!sees(caster, at(110, 100)), "dx +10 is outside the window");
        assert!(!sees(caster, at(91, 100)), "dx -9 is outside the window");
    }
}

/// ATTACK-2: the swing weapon of the production Item policies, and the creature's block,
/// defence and armor (`player.cpp:405-464`, `creature.cpp:958-990`).
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod weapon_tests {
    use super::*;
    use crate::durability::item_mint::TypedDefinitionRef;
    use oteryn_gameplay_combat_rules::resolution::MeleeSkill;

    fn item(slot: u8, tibia_id: u32) -> EquippedItem {
        EquippedItem {
            wear: None,
            tier: 0,
            slot,
            item_instance_id: [slot; 16],
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: format!("oteryn:item.tibia.i{tibia_id}"),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            state_revision: 1,
        }
    }

    /// The production generation's Item policies, loaded once for every case.
    fn production() -> crate::content::ContentActivationController {
        let world = crate::foundation::WorldId::decode(&uuid(1)).expect("world id");
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None).0
    }

    fn weapon_of(
        controller: &crate::content::ContentActivationController,
        items: &[(u8, u32)],
    ) -> Option<SwingWeapon> {
        let content = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .expect("the production generation");
        let items: Vec<_> = items
            .iter()
            .map(|(slot, tibia_id)| item(*slot, *tibia_id))
            .collect();
        swing_weapon(content, &items)
    }

    #[test]
    fn a_held_melee_weapon_swings_with_its_attack_and_anything_else_with_fists() {
        let production = production();
        let weapon_of = |items: &[(u8, u32)]| weapon_of(&production, items);
        // Sword (3264, attack 14), mace (3286, club, attack 16), wooden shield (3412),
        // spear (3277, distance), arrow (3447, ammunition), wand of darkness (25760).
        // The staff (3289) is a Monk fist weapon with attack 22 since the Monk Vocation
        // Update (MONKFIX-1); before that it was a club weapon with attack 10, which is why
        // the club cases below use the mace.
        assert_eq!(weapon_of(&[]), Some(SwingWeapon::Fists));
        assert_eq!(
            weapon_of(&[(5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 14,
                elemental: None,
                skill: MeleeSkill::Sword
            })
        );
        assert_eq!(
            weapon_of(&[(6, 3286)]),
            Some(SwingWeapon::Melee {
                attack: 16,
                elemental: None,
                skill: MeleeSkill::Club
            })
        );
        assert_eq!(
            weapon_of(&[(6, 3289)]),
            Some(SwingWeapon::Melee {
                attack: 22,
                elemental: None,
                skill: MeleeSkill::Fist
            })
        );
        assert_eq!(
            weapon_of(&[(6, 3412), (5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 14,
                elemental: None,
                skill: MeleeSkill::Sword
            }),
            "a shield is skipped for the other hand"
        );
        assert_eq!(
            weapon_of(&[(6, 3286), (5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 16,
                elemental: None,
                skill: MeleeSkill::Club
            }),
            "the left hand is read first"
        );
        assert_eq!(weapon_of(&[(6, 3412)]), Some(SwingWeapon::Fists));
        assert_eq!(weapon_of(&[(5, 3277)]), Some(SwingWeapon::Fists));
        assert_eq!(weapon_of(&[(5, 25760)]), Some(SwingWeapon::Fists));
        assert_eq!(
            weapon_of(&[(6, 3059), (5, 3074)]),
            Some(SwingWeapon::Fists),
            "the starter spellbook must let the main-hand wand reach ranged resolution"
        );
        assert_eq!(
            weapon_of(&[(6, 3447), (5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 14,
                elemental: None,
                skill: MeleeSkill::Sword
            }),
            "ammunition is skipped"
        );
        assert_eq!(
            weapon_of(&[(10, 3264)]),
            Some(SwingWeapon::Fists),
            "only the hands are read"
        );
        // A hand item without Known weapon facts or policy fails closed: poison field (105)
        // has `weapon: UNKNOWN`; 1 names no policy.
        assert_eq!(weapon_of(&[(5, 105)]), None);
        assert_eq!(weapon_of(&[(6, 1)]), None);
    }

    fn uuid(tag: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }
}

#[cfg(test)]
mod tier_effect_tests {
    use super::*;
    use crate::combat_attack::SwingPoll;
    use crate::gameplay_transport::actor_spell::ChannelSpellStates;
    use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use oteryn_gameplay_domain::domain::uniform_draw::uniform_draw;
    use oteryn_simulation_determinism::deterministic_decision_u64;

    #[test]
    fn global_momentum_shortens_only_eligible_cooldowns_once_per_combat_window()
    -> Result<(), String> {
        let (runtime, actor, session) = runtime_with_player(0x81);
        let start = SemanticTimeMicros::from_micros(1_000_000);
        let now = SemanticTimeMicros::from_micros(3_000_000);
        let full = SemanticTimeMicros::from_micros(8_000_000);
        let short = SemanticTimeMicros::from_micros(3_500_000);
        let reduced = SemanticTimeMicros::from_micros(6_000_000);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(&runtime, actor, session, FACTS, (0, 0), start)
            .ok_or("initialize player")?;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("current player")?;
        state.install_equipped_offence(EquippedOffence {
            helmet_tier: 2,
            ..EquippedOffence::default()
        });
        state.cooldowns.spells.insert("fixture:spell".into(), full);
        state.cooldowns.spells.insert("fixture:short".into(), short);
        for group in ["attack", "focus", "runtime:stairhop"] {
            state.cooldowns.groups.insert(group.into(), full);
        }

        let before = state.cooldowns.clone();
        let who = (actor, session);
        let mut attack = ChannelAttackStates::default();
        // 4.02% wins at tier 2. Neither an idle actor nor a protected tile starts a trial.
        let roll = |_| Some(4_020);
        attack.tick_momentum(&runtime, &mut states, who, start, true, roll);
        attack.record_hit_taken(&runtime, actor, session, start);
        attack.tick_momentum(&runtime, &mut states, who, start, false, roll);
        let cooldowns = |states: &ChannelSpellStates| {
            states
                .get(&runtime, actor, session)
                .map(|state| state.cooldowns.clone())
                .ok_or("current player")
        };
        assert_eq!(cooldowns(&states)?, before);
        attack.tick_momentum(&runtime, &mut states, who, start, true, roll);
        attack.tick_momentum(&runtime, &mut states, who, now, true, roll);
        let after = cooldowns(&states)?;
        assert_eq!(after.spell_ready_at("fixture:spell"), Some(reduced));
        assert_eq!(after.spell_ready_at("fixture:short"), Some(now));
        assert_eq!(after.group_ready_at("focus"), Some(reduced));
        assert_eq!(after.group_ready_at("attack"), Some(full));
        assert_eq!(after.group_ready_at("runtime:stairhop"), Some(full));
        attack.tick_momentum(&runtime, &mut states, who, now, true, roll);
        assert_eq!(cooldowns(&states)?, after);
        Ok(())
    }

    #[test]
    fn global_transcendence_requires_admitted_weapon_use() -> Result<(), String> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(refused_weapon_scenario)
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "Transcendence weapon scenario panicked".to_string())?
    }

    fn refused_weapon_scenario() -> Result<(), String> {
        let (mut runtime, actor, session) = runtime_with_player(0x83);
        let target = runtime
            .admit_test_creature(MovementLocalPosition {
                x: 11,
                y: 10,
                floor: 7,
            })
            .map_err(|error| format!("{error:?}"))?;
        let content = crate::gameplay_transport::equipment_move::equipment_effects_owner::tests::tier_proc_content()
            .map_err(|error| error.to_string())?;
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let wins = |window| {
            deterministic_decision_u64(
                &root,
                DecisionOccurrenceId::from_bytes(actor.placement_identity()),
                "forge.transcendence",
                window,
            )
            .is_ok_and(|draw| uniform_draw(draw, 0, 10_000) < 235)
        };
        const PERIOD: u64 = 2_000_000;
        let window = (1..40_000)
            .find(|window| wins(*window) && wins(*window + 1))
            .ok_or("consecutive successful rolls")?;
        let now = SemanticTimeMicros::from_micros(window * PERIOD);
        let swing_at = SemanticTimeMicros::from_micros(now.get() - 1);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::EliteKnight,
                    ..FACTS
                },
                (0, 0),
                swing_at,
            )
            .ok_or("initialize player")?;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("current player")?
            .install_equipped_offence(EquippedOffence {
                legs_tier: 10,
                ..EquippedOffence::default()
            });
        let mut attack = ChannelAttackStates::default();
        let entry = attack
            .entry(&runtime, actor, session)
            .ok_or("attack owner entry")?;
        let lineage = CommandRef::new(
            session,
            CommandId::new(1).map_err(|error| format!("{error:?}"))?,
        );
        let facts = TargetFacts {
            present_and_visible: true,
            attackable_kind: true,
            alive: true,
            same_floor: true,
            distance: 1,
            attacker_in_protection_zone: false,
            target_in_protection_zone: false,
            attacker_reentry_protected: false,
            target_reentry_protected: false,
        };
        entry
            .state
            .set_target(target, lineage, &facts)
            .map_err(|error| format!("{error:?}"))?;
        assert!(matches!(
            entry.state.poll_swing(swing_at, PERIOD, &facts),
            SwingPoll::Swing(_)
        ));
        // Polling consumes the timer before the later owner can refuse the attack.
        entry.clear_target();
        let who = (actor, session);
        assert!(
            attack
                .prepare_transcendence(&runtime, &states, &content, who, now)
                .is_none()
        );
        let next = SemanticTimeMicros::from_micros(now.get() + PERIOD);
        attack
            .entry(&runtime, actor, session)
            .ok_or("attack owner entry")?
            .record_offensive_action(SemanticTimeMicros::from_micros(next.get() - 1));
        let trial = attack
            .prepare_transcendence(&runtime, &states, &content, who, next)
            .ok_or("admitted swing supplies an offensive action")?;
        attack.commit_transcendence(&runtime, &mut states, who, trial);
        let state = states
            .get(&runtime, actor, session)
            .ok_or("current player")?;
        assert_eq!(state.owned_conditions().outfit_at(next.get()), Some(1593));
        Ok(())
    }
}
