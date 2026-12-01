//! Shared USE and combat drivers for the Court Warlock and Drume scenarios.
use super::{TestResult, fixture::debug};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, OwnerDamageCommand};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub(super) async fn use_lever(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
    placement: &[u8],
    revision: u64,
    command: u64,
) -> UseDisposition {
    let Some(actor) = admitted.runtime_actor else {
        return UseDisposition::Rejected;
    };
    owner
        .use_object(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command,
                item_fence: admitted.item_fence,
            },
            WorldObjectTarget {
                placement: placement.to_vec(),
                expected_revision: revision,
            },
        )
        .await
        .disposition
}
pub(super) async fn tick(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    now: u64,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let states = owner
        .states
        .spell_states
        .try_lock()
        .map_err(|_| "fixture spell state is busy")?;
    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, now);
    Ok(())
}
pub(super) async fn kill(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    command: u64,
) -> TestResult {
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let states = owner
        .states
        .spell_states
        .try_lock()
        .map_err(|_| "fixture spell state is busy")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let lease = runtime
        .bound_attacker_lease(actor, admitted.game_session_id)
        .map_err(debug)?;
    let health = runtime.companion_snapshot(target).map_err(debug)?.health;
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    runtime
        .borrow_exact_actor_commit_at(now)
        .commit_damage_for_bound_attacker(
            target,
            actor,
            CommandRef::new(
                admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            0,
            OwnerDamageCommand {
                target: creature.as_bytes(),
                occurrence: b"cwarlock",
                binding: b"cwarlock-wave-death",
                damage: health,
            },
        )
        .map_err(debug)?;
    for _ in 0..2 {
        crate::gameplay_transport::kill_reward::record_creature_kill(
            &mut runtime,
            crate::gameplay_transport::kill_reward::KillSink {
                prey: Some(&states),
                activity: &[],
                queue: &queue,
                rewards: owner.reward_table(),
                charms: None,
            },
            target,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session: admitted.game_session_id,
                actor,
            },
            now,
            Some(observed),
        );
    }
    Ok(())
}
