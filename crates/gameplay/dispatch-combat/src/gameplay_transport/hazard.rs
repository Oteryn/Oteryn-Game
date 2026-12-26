//! The hazard facts of an attacker and the dodge draw of its target.

/// Resolve current zone membership and source creature eligibility through the combat owner.
pub fn effects(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
) -> Option<oteryn_gameplay_encounters::bosses::hazard_primal::HazardAreaEffects> {
    oteryn_gameplay_combat::hazard::effects_for_monster(runtime, actor, session, target)
}

pub fn outgoing_damage(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
    damage: i64,
    occurrence: (u64, u16),
) -> i64 {
    use sha2::{Digest, Sha256};
    let Some(effects) = effects(runtime, actor, session, target) else {
        return damage;
    };
    let digest = Sha256::new()
        .chain_update(b"HAZARD/dodge/v1")
        .chain_update(actor.placement_identity())
        .chain_update(target.placement_identity())
        .chain_update(target.actor_local_generation().to_be_bytes())
        .chain_update(session.as_bytes())
        .chain_update(occurrence.0.to_be_bytes())
        .chain_update(occurrence.1.to_be_bytes())
        .finalize();
    let draw = u64::from_be_bytes(digest[..8].try_into().unwrap_or_default()) % 1_000_000;
    if effects.creature_dodges(draw as u32) {
        0
    } else {
        damage
    }
}
