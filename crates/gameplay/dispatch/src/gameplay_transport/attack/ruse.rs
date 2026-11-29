use crate::foundation::ExactActorRef;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_foundation::foundation::condition::{ConditionTick, TickKind};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

const BASIS_POINTS: u64 = 10_000;

/// The default Ruse curve in Crystal 201189f8 config.lua.dist, rounded to the published rates.
pub(in crate::gameplay_transport) fn base_chance(tier: u8) -> u64 {
    if tier == 0 {
        return 0;
    }
    let t = u64::from(tier);
    (307576 * t * t + 4406970 * t + 260000 + 50000) / 100000
}

/// Crystal 201189f8 player.cpp:12185-12199 applies equipped boots as a multiplier.
pub(in crate::gameplay_transport) fn worn_chance(armor: u8, boots: u8) -> u64 {
    let boots = u64::from(boots);
    let boost = if boots == 0 {
        0
    } else {
        40 * boots * boots + 170 * boots + 40
    };
    base_chance(armor) * (BASIS_POINTS + boost) / BASIS_POINTS
}

pub(in crate::gameplay_transport) fn occurrence(
    text: &str,
    target: ExactActorRef,
) -> DecisionOccurrenceId {
    let digest = Sha256::new()
        .chain_update(text.as_bytes())
        .chain_update(target.placement_identity())
        .finalize();
    let mut identity = [0; 16];
    identity.copy_from_slice(&digest[..16]);
    DecisionOccurrenceId::from_bytes(identity)
}

pub(in crate::gameplay_transport) fn dodges(
    state: &PlayerSpellState,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    index: u64,
) -> bool {
    let chance = state.equipped_ruse_basis_points();
    chance > 0
        && deterministic_decision_u64(root, occurrence, "tier_ruse", index)
            .is_ok_and(|roll| roll % BASIS_POINTS < chance)
}

pub(in crate::gameplay_transport) fn dodges_condition(
    state: &PlayerSpellState,
    root: &GameplayDecisionRoot,
    target: ExactActorRef,
    tick: &ConditionTick<String>,
) -> bool {
    if state.equipped_ruse_basis_points() == 0
        || !matches!(
            tick.kind,
            TickKind::Damage {
                amount: 1..,
                refused: false,
                ..
            }
        )
    {
        return false;
    }
    // The store's sequence and due time survive retries and batch boundaries.
    let id = occurrence(&format!("condition:{}:{}", tick.sequence, tick.due), target);
    dodges(state, root, id, 0)
}
