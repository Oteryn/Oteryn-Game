//! Hazard level selection, composed with the admitted Character and native durability.

macro_rules! authority_methods {
    () => {
        fn hazard_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn hazard_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> crate::gameplay_transport::guild_intent::GuildReply {
            self.hazard_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hazard::{
    HazardDeathDrop, HazardDrop,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hazard::qualified_source_frame;

/// Resolve current zone membership and source creature eligibility through the combat owner.
pub(super) fn effects(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
) -> Option<oteryn_gameplay_encounters::bosses::hazard_primal::HazardAreaEffects> {
    oteryn_gameplay_combat::hazard::effects_for_monster(runtime, actor, session, target)
}

pub(super) fn outgoing_damage(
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

/// The death event of hazard_primal.lua:99-135 for a masterless creature that is no reward
/// boss; the caller proves both and calls this once per death.
pub(super) fn death_drop(
    runtime: &crate::foundation::ChannelRuntimeV1,
    target: crate::foundation::ExactActorRef,
    occurrence: [u8; 16],
    damagers: &std::collections::BTreeSet<[u8; 16]>,
    forced_draws: Option<(u32, u32)>,
) -> Option<HazardDeathDrop> {
    use oteryn_gameplay_encounter_rules::hazard::{
        gnomprona_runtime_contains, provisional_effects,
    };
    let at = runtime.read_actor_position(target).ok()?.position();
    if !gnomprona_runtime_contains("oteryn:frame/world-bundle-v3", at.x, at.y, at.floor) {
        return None;
    }
    // hazard.lua:30-48: the lowest level among the players of the damage map.
    let mut framed = false;
    let mut lowest = None;
    for (actor, _, session) in runtime.positioned_player_census().ok()? {
        if !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| damagers.contains(lease.character_id().as_bytes()))
        {
            continue;
        }
        framed |= runtime.hazard_world_frame(actor, session);
        let level = runtime.hazard_level(actor, session).unwrap_or(0).max(1);
        if lowest.is_none_or(|(known, _)| level < known) {
            lowest = Some((level, runtime.read_actor_position(actor).ok()?.position()));
        }
    }
    let (level, near) = lowest?;
    if !framed {
        return None;
    }
    let effects = provisional_effects(level).ok()?;
    let draw = |purpose, minimum, maximum| {
        super::echo_warden::draw(runtime, occurrence, purpose, minimum, maximum)
    };
    let pod = forced_draws
        .map(|forced| forced.0)
        .or_else(|| draw("HAZARD_PRIMAL_POD", 0, 999_999))?;
    // hazard_primal.lua:118-131: a pod ends the event, so only a miss can raise the Patriarch.
    let drop = if effects.spawns_primal_pod(pod) {
        HazardDrop::PrimalPod
    } else {
        let plunder = forced_draws
            .map(|forced| forced.1)
            .or_else(|| draw("HAZARD_PLUNDER_PATRIARCH", 1, 100_000))?;
        effects
            .raises_plunder_patriarch(plunder)
            .then_some(HazardDrop::PlunderPatriarch)?
    };
    Some(HazardDeathDrop {
        drop,
        target,
        at,
        near,
    })
}
