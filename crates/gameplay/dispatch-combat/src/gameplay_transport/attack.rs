//! Mirror of `gameplay_transport::attack` in `oteryn-gameplay-dispatch`.

use crate::ability::{
    AbilityIntent, AbilityOccurrence, CommitGroup, Effect, EffectPlan, ProposalSource, RevisionSet,
};
use crate::combat_attack::AttackConstants;
use crate::content::LogicalCell;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquippedItem;
use crate::foundation::{CommandRef, ExactActorRef, MovementLocalPosition};
use crate::spell::combat_execution::actor_atom;
use oteryn_gameplay_combat_rules::dispatch_target::chase_path_tile as chase_path_tile_rule;
use oteryn_gameplay_combat_rules::resolution::SwingWeapon;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::MAX_INTENTS_PER_WINDOW;
use oteryn_protocol_oteryn::attack::{
    MAX_ATTACK_TARGET_CHANGES_PER_SECOND, MAX_FIGHT_MODE_CHANGES_PER_SECOND,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::Digest;
use tokio::time::Duration;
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
