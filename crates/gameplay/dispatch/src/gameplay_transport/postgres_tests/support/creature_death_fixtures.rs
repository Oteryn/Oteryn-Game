//! One creature death through the production kill queue. A leaf: the unit-test archive mounts
//! it without the quest scenarios that also use it.
use super::fixture::debug;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

pub(super) async fn death(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult {
    let target = queue_death(owner, admitted, creature, command).await?;
    drain_deaths(owner, admitted, &[target]).await
}

/// Clears the ground of the corpses of a long hunt: every kill lands on one tile, which holds
/// 64 items.
#[allow(dead_code)] // The unit-test archive mounts this file without the two long hunts.
pub(super) async fn clear_hunting_ground(pool: &sqlx::PgPool) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_ground_locations")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn death_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult<crate::foundation::ExactActorRef> {
    let target = queue_death(owner, admitted, creature, command).await?;
    // These callers retain the original actor for subsequent source-death assertions.
    drain_deaths(owner, admitted, &[]).await?;
    Ok(target)
}

pub(super) async fn queue_death(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult<crate::foundation::ExactActorRef> {
    queue_death_with_departure(owner, admitted, creature, command, None).await
}

pub(super) async fn queue_death_with_departure(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
    departed_top_damager: Option<
        crate::durability::character_progression::CurrentCharacterGameplayFence,
    >,
) -> TestResult<crate::foundation::ExactActorRef> {
    queue_death_at(
        owner,
        admitted,
        creature,
        command,
        departed_top_damager,
        None,
    )
    .await
}

pub(super) async fn queue_death_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
    departed_top_damager: Option<
        crate::durability::character_progression::CurrentCharacterGameplayFence,
    >,
    position: Option<crate::foundation::MovementLocalPosition>,
) -> TestResult<crate::foundation::ExactActorRef> {
    use crate::foundation::{CommandId, CommandRef, MovementLocalPosition};
    use crate::gameplay_transport::kill_reward::KillSink;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    owner.refresh_quest_session(session, false).await;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    let target = {
        let mut runtime = owner.runtime.lock().await;
        let at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let policy = runtime.companion_policy(creature).map_err(debug)?;
        let target = runtime
            .admit_encounter_actor(
                creature,
                policy.maximum_health,
                position.unwrap_or(MovementLocalPosition { x: at.x + 1, ..at }),
            )
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, creature)
            .map_err(debug)?;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        if let Some(fence) = departed_top_damager {
            use crate::foundation::{CharacterId, CharacterLease};
            let departed = fence.game_session_id;
            let character = CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(departed).map_err(debug)?;
            let attacker = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    attacker,
                    MovementLocalPosition { x: at.x - 1, ..at },
                )
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    attacker,
                    departed,
                    CharacterLease::new(character, fence.character_lease_generation)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
            let health = runtime.companion_snapshot(target).map_err(debug)?.health;
            runtime
                .borrow_exact_actor_commit_at(now)
                .commit_damage_for_bound_attacker(
                    target,
                    attacker,
                    CommandRef::new(departed, CommandId::new(command).map_err(debug)?),
                    0,
                    crate::foundation::OwnerDamageCommand {
                        target: creature.as_bytes(),
                        occurrence: departed.as_bytes(),
                        binding: b"m25-departed-top-damager",
                        damage: health - 1,
                    },
                )
                .map_err(debug)?;
            runtime.remove_test_actor(attacker).map_err(debug)?;
            assert!(
                runtime
                    .borrow_combat_death()
                    .top_damage_contributor(target)
                    .map_err(debug)?
                    .is_gone()
            );
        }
        let health = runtime.companion_snapshot(target).map_err(debug)?.health;
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                0,
                crate::foundation::OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"qengine-native-trial-death",
                    damage: health,
                },
            )
            .map_err(debug)?;
        for _ in 0..2 {
            crate::gameplay_transport::kill_reward::record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                target,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session,
                    actor,
                },
                now,
                Some(observed),
            );
        }
        target
    };
    Ok(target)
}

// The drain's nested settlement stays on the heap. Construct it off the
// fixture's polling frame so its temporary is gone before the drain is polled.
#[inline(never)]
fn pin_death_drain<F: std::future::Future>(make: impl FnOnce() -> F) -> std::pin::Pin<Box<F>> {
    Box::pin(make())
}

pub(super) async fn drain_deaths(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    targets: &[crate::foundation::ExactActorRef],
) -> TestResult {
    use crate::gameplay_transport::kill_reward::DrainOutcome;
    let session = admitted.game_session_id;
    for _ in 0..2 {
        assert_eq!(
            pin_death_drain(|| owner.drain_kill_rewards(session)).await,
            DrainOutcome::Drained
        );
    }
    // Both duplicate projections and drains have settled before reclaiming the fixture slot.
    for target in targets {
        owner
            .runtime
            .lock()
            .await
            .remove_encounter_actor(*target)
            .map_err(debug)?;
    }
    Ok(())
}
