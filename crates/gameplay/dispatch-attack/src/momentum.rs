use crate::foundation::ExactActorRef;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_domain::domain::uniform_draw::uniform_draw;
use oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
// The Wheel collector uses thousandths of a percentage point.
const CERTAIN_CHANCE_MILLI: i64 = 100 * 1_000;

pub fn seeded_roll(root: &GameplayDecisionRoot, actor: ExactActorRef, tick: u64) -> Option<i64> {
    let entropy = deterministic_decision_u64(
        root,
        DecisionOccurrenceId::from_bytes(actor.placement_identity()),
        "wheel.momentum",
        tick,
    )
    .ok()?;
    Some(uniform_draw(entropy, 0, CERTAIN_CHANCE_MILLI - 1))
}

/// Total and Wheel contribution in ppm. Crystal player.cpp:10425-10441 scales only the helmet.
pub fn momentum_ppm(offence: &EquippedOffence, wheel: Option<&WheelRuntimeEffects>) -> (i64, i64) {
    if offence.helmet_tier == 0 {
        return (0, 0);
    }
    let tier = i64::from(offence.helmet_tier.min(10));
    let base = (5 * tier * tier + 190 * tier + 5) * 100;
    // Round up to preserve a strict comparison against the integer roll.
    let amplified =
        (base * (1_000_000 + amplification_ppm(offence.boots_tier)) + 999_999) / 1_000_000;
    let wheel = wheel.map_or(0, |effects| effects.gem_value_milli("momentum_chance", ""));
    let wheel = wheel.max(0).saturating_mul(10);
    (amplified.saturating_add(wheel), wheel)
}

pub fn amplification_ppm(boots_tier: u8) -> i64 {
    if boots_tier == 0 {
        return 0;
    }
    let tier = i64::from(boots_tier.min(10));
    (40 * tier * tier + 170 * tier + 40) * 100
}
