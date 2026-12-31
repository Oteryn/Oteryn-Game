//! The same New Frontier playthrough up through the supplies report, plus the two portal crops.
use super::l6_world_pickups_fixtures::NativeCrop;
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness,
    new_frontier_journey_fixtures as frontier,
};
use crate::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub(super) const ROUTE: &str = "tower-access";

pub(super) fn world(
    native: &NativeGameplayState,
    entry: &Callback,
    exit: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    let crop = |callback: &Callback, bytes: &'static [u8]| -> TestResult<NativeCrop> {
        let p = callback.selector.position.ok_or("portal")?;
        let landing = if callback == entry { exit } else { entry }
            .teleport
            .ok_or("portal landing")?;
        Ok(NativeCrop {
            bytes,
            region: (p.floor.unsigned_abs(), p.x / 256, p.y / 256),
            bounds: (p.x, p.y, p.x + 1, landing.y + 1),
            start: (p.x, p.y + 1),
            expected: vec![],
        })
    };
    frontier::world_with(
        native,
        vec![
            crop(
                entry,
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z02-x129-y123.b3"
                ),
            )?,
            crop(
                exit,
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z08-x128-y123.b3"
                ),
            )?,
        ],
    )
}

pub(super) async fn earn(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    Box::pin(frontier::exercise(owner, admitted, h, ROUTE)).await
}

pub(super) async fn strike(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult {
    use super::fixture::debug;
    use crate::foundation::{CommandId, CommandRef, MovementLocalPosition, OwnerDamageCommand};
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let at = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let health = runtime
        .companion_policy(creature)
        .map_err(debug)?
        .maximum_health;
    let target = runtime
        .admit_encounter_actor(
            creature,
            health,
            MovementLocalPosition { x: at.x + 1, ..at },
        )
        .map_err(debug)?;
    runtime
        .install_creature_policy(target, creature)
        .map_err(debug)?;
    runtime
        .borrow_exact_actor_commit_at(owner.owner_now().get() / 1000)
        .commit_damage_for_bound_attacker(
            target,
            actor,
            CommandRef::new(session, CommandId::new(command).map_err(debug)?),
            0,
            OwnerDamageCommand {
                target: creature.as_bytes(),
                occurrence: session.as_bytes(),
                binding: b"nonlethal-encounter-hit",
                damage: 1,
            },
        )
        .map_err(debug)?;
    assert_eq!(
        runtime.companion_snapshot(target).map_err(debug)?.health,
        health - 1
    );
    queue.boss_damage_dealt(&runtime, target, actor, session);
    drop(runtime);
    super::creature_death_fixtures::drain_deaths(owner, admitted, &[]).await?;
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(target)
        .map_err(debug)?;
    Ok(())
}
