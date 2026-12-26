//! Core part of `gameplay_transport::monster_profile_cycle::native_callbacks::conditions`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;

pub(super) fn expire(
    runtime: &mut ChannelRuntimeV1,
    native: &NativeGameplayState,
    actors: &[ExactActorRef],
    now: u64,
) -> Result<(), ()> {
    runtime.owner_fence().map_err(|_| ())?;
    // Only real completed native think occurrences own this post-attack phase.
    // A condition deadline or another actor's timer does not create an occurrence.
    for &actor in actors {
        let Ok(snapshot) = runtime.companion_snapshot(actor) else {
            continue;
        };
        if !native.creature_profiles().records.iter().any(|record| {
            record.profile.target.key == snapshot.state.policy.definition_key
                && record.profile.target.revision == snapshot.state.policy.definition_revision
        }) {
            continue;
        }
        let mut preview = runtime
            .actor_conditions_at(actor, None, now)
            .map_err(|_| ())?
            .clone();
        if preview.expire_non_ticking(now) {
            let digest = Sha256::new()
                .chain_update(b"oteryn:native-creature-condition-expiry:v1")
                .chain_update(actor.placement_identity())
                .chain_update(actor.actor_local_generation().to_be_bytes())
                .chain_update(now.to_be_bytes())
                .finalize();
            let mut id = [0; 16];
            id.copy_from_slice(&digest[..16]);
            let at = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
            let plan = runtime
                .prepare_actor_condition_expiry(
                    actor,
                    None,
                    DecisionOccurrenceId::from_bytes(id),
                    at,
                )
                .map_err(|_| ())?;
            runtime.commit_actor_condition(&plan, at).map_err(|_| ())?;
        }
    }
    Ok(())
}
