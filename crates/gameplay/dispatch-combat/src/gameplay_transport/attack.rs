//! Mirror of `gameplay_transport::attack` in `oteryn-gameplay-dispatch`.

use crate::ability::{
    AbilityIntent, AbilityOccurrence, CommitGroup, Effect, EffectPlan, ProposalSource, RevisionSet,
};
use crate::combat_attack::AttackConstants;
use crate::content::LogicalCell;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquippedItem;
use crate::durability::character_proficiency::ProficiencyDefinitions;
use crate::foundation::GameSessionId;
use crate::foundation::{CommandRef, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::combat_execution::actor_atom;
use oteryn_gameplay_combat_rules::dispatch_target::chase_path_tile as chase_path_tile_rule;
use oteryn_gameplay_combat_rules::resolution::SwingWeapon;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::MAX_INTENTS_PER_WINDOW;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{WeaponFacts, WeaponSource};
use oteryn_protocol_oteryn::attack::{
    MAX_ATTACK_TARGET_CHANGES_PER_SECOND, MAX_FIGHT_MODE_CHANGES_PER_SECOND,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use std::sync::Arc;
use tokio::time::Duration;
use tokio::time::Instant;
pub mod activity_transfer;
pub mod charm_combat;
pub mod cyclopedia;
pub mod drain;
pub mod equipped_offence;
pub mod house_transfer;
pub mod momentum;
pub mod monk_shrines;
pub mod perfect_shot;
pub mod player_block;
pub mod ranged;
pub mod shared_experience;
pub mod skill_training;
pub mod swing_inputs;

// Crystal soul_war_mechanics.lua:1091-1098: the event scales each
// post-mitigation component before Game's Wheel additions, including zero.
pub fn cruelty_health_component(component: i64, drain: Option<u64>) -> Option<i64> {
    let Some(drain) = drain else {
        return Some(component);
    };
    let scaled = component as f64 * (1.0 - drain as f64 / 100.0).max(0.0);
    (scaled.is_finite() && scaled >= 0.0 && scaled < i64::MAX as f64).then(|| scaled.trunc() as i64)
}

pub const _: () = assert!(
    MAX_INTENTS_PER_WINDOW as u32 == MAX_ATTACK_TARGET_CHANGES_PER_SECOND
        && MAX_INTENTS_PER_WINDOW as u32 == MAX_FIGHT_MODE_CHANGES_PER_SECOND
);

/// How often a connection with domain 10 runs the owner's swing timer and looks for a changed
/// combat state.
pub const COMBAT_REFRESH: Duration = Duration::from_millis(250);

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

/// CHASE-1: whether a player chase may path over `cell` (CREATURE-AI-0 §5.3 with RANGED-0 §8). It
/// is a Walkable cell of the Movement owner's cells, no closed door blocks it, and it is no
/// teleport, protection-zone or floor-change tile: a chase never changes floors. Unknown tile
/// facts refuse, except on the accepted entry room without a tile document, whose Movement owner
/// admits a step on terrain and doors alone.
pub fn chase_path_tile(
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

/// Translate the runtime swing identity into plain deterministic rule inputs.
pub fn swing_occurrence(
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

pub fn creature_mitigated(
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

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The swing as one Ability plan: a client-proposed damage effect on the held target,
/// committed atomically by the Channel owner under the swing's identity. The target atom is the
/// creature slot's `target_identity` (its definition key), which the owner commit compares.
pub fn swing_plan(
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

pub fn swing_ability_occurrence(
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

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// CHASE-1: the actor-owned pacing deadline of `actor` still ahead of now.
    pub async fn actor_step_deadline_now(&self, actor: ExactActorRef) -> Option<Instant> {
        self.states
            .attack
            .lock()
            .await
            .step_deadline(actor, Instant::now())
    }

    /// CHASE-1: claim `actor`'s pacing clock for one step; `Some` when it is still held.
    pub async fn begin_actor_step_now(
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
    pub async fn record_actor_step_deadline_now(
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
    pub async fn chase_search_waiting_now(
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
    pub async fn chase_yield_to_client(&self, actor: ExactActorRef, session: GameSessionId) {
        let now = self.host.owner_now();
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
    pub async fn refresh_attack_weapon(&self, actor: ExactActorRef, session: GameSessionId) {
        self.refresh_attack_weapon_at_time(actor, session, None)
            .await;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn refresh_attack_weapon_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        self.refresh_attack_weapon_at_time(actor, session, Some(now))
            .await;
    }

    pub async fn refresh_attack_weapon_at_time(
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
        let requested_at = now.unwrap_or_else(|| self.host.owner_now());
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
            None => self.host.read_current_equipment(session).await,
        };
        let Some(equipment) = equipment else {
            return;
        };
        let read_at = now.unwrap_or_else(|| self.host.owner_now());
        if equipment.content_digest != digest || content.source_digest() != digest {
            return;
        }
        let weights = oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(content);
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
            let Some(fence) = current.ok().and_then(|current| {
                oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current.0)
            }) else {
                return;
            };
            let Some(entries) = self
                .root
                .read_quiver_ammunition(
                    self.character,
                    self.holder,
                    &fence,
                    equipment.clone(),
                    &oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(content),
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
        let Some(ranged) = crate::gameplay_transport::attack::ranged::loadout(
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
            let _ = self
                .host
                .refresh_cyclopedia_combat(actor, session, None)
                .await;
        }
    }
}
