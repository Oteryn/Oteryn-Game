//! Crystal201189f data-global/scripts/systems/hazard_primal.lua:23-81:
//! physical, timestamped Primal pods.

use crate::foundation::ChannelRuntimeV1;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::primal_pods::{Impact, POD_RULES};

pub fn damage(max_health: u32, hazard: u16) -> Option<u32> {
    // hazard_primal.lua:42-48: ceil each percentage separately, then add500.
    let base = u64::from(max_health)
        .checked_mul(POD_RULES.damage_percent)?
        .div_ceil(100);
    u32::try_from(
        base.checked_mul(100 + u64::from(hazard))?
            .div_ceil(100)
            .checked_add(POD_RULES.damage_bonus)?,
    )
    .ok()
}

pub fn damage_window(created: u64, now: u64) -> Option<bool> {
    let elapsed = now.checked_sub(created)?;
    Some((POD_RULES.damage_time_ms..POD_RULES.spawn_time_ms).contains(&elapsed))
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImpactResult {
    Deferred,
    Applied,
    Stale,
}

pub fn hit(
    runtime: &ChannelRuntimeV1,
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    impact: &Impact,
    now_ms: u64,
) -> ImpactResult {
    // An accepted step's delayed impact can never address a reused actor/session
    // or replacement Character lease. No invented creature is the attacker.
    if !runtime
        .bound_attacker_lease(impact.actor, impact.session)
        .is_ok_and(|lease| {
            lease.character_id().as_bytes() == &impact.character
                && lease.generation() == impact.lease
        })
        || !runtime
            .player_control_facts(impact.actor, impact.session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || states.is_dead(impact.actor)
    {
        return ImpactResult::Stale;
    }
    let Some(now) = now_ms.checked_mul(1000) else {
        return ImpactResult::Deferred;
    };
    if states
        .apply_creature_damage_kind(
            runtime,
            impact.actor,
            impact.session,
            impact.amount,
            crate::player_lethal::PlayerHitKind::LifeDrain,
            SemanticTimeMicros::from_micros(now),
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        )
        .is_none()
    {
        return ImpactResult::Deferred;
    }
    ImpactResult::Applied
}

pub fn clear(owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>, runtime: &ChannelRuntimeV1) {
    if let Ok(mut pods) = owner.states.primal_pods.0.lock() {
        let scope = runtime.binding().runtime_scope();
        pods.retain(|pod| pod.pin.scope != scope);
    }
}
