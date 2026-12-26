use super::ExactActorRef;
use oteryn_gameplay_domain::domain::uniform_draw::uniform_draw;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::momentum::{
    amplification_ppm, momentum_ppm,
};

// The Wheel collector uses thousandths of a percentage point.
const CERTAIN_CHANCE_MILLI: i64 = 100 * 1_000;

pub(in crate::gameplay_transport) fn seeded_roll(
    root: &GameplayDecisionRoot,
    actor: ExactActorRef,
    tick: u64,
) -> Option<i64> {
    let entropy = deterministic_decision_u64(
        root,
        DecisionOccurrenceId::from_bytes(actor.placement_identity()),
        "wheel.momentum",
        tick,
    )
    .ok()?;
    Some(uniform_draw(entropy, 0, CERTAIN_CHANCE_MILLI - 1))
}
