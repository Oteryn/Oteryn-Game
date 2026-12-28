//! Real reset and kill adapters used by the mounted Spider Nest cases.
use super::*;
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_world_change::owner::encounters::{Encounter, definitions};

pub(super) fn recipe() -> TestResult<&'static Encounter> {
    definitions()
        .iter()
        .find(|entry| entry.key == "spider_nest")
        .ok_or_else(|| "Spider Nest recipe".into())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    active: bool,
) -> TestResult {
    use crate::gameplay_transport::kill_reward::KillSink;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    let recipe = recipe()?;
    let epoch = owner.reset_epoch;
    let world = admitted.world_id;
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("Character item fence")?;
    let day = h
        .root
        .world_changes(world, epoch)
        .await?
        .ok_or("current day")?;
    let snapshot = h.root.world_change_snapshot(world, epoch).await?;
    assert_eq!(snapshot.encounters, day.encounters);
    assert_eq!(snapshot.river_flowing, day.river_flowing);
    assert_eq!(snapshot.down_the_drain, day.down_the_drain);
    assert_eq!(recipe.is_open(day.encounters), active);
    let admit = |epoch, fence| {
        h.root
            .admit_world_encounter_entry(owner.character, owner.holder, fence, epoch, recipe)
    };
    assert_eq!(admit(epoch, fence).await?, active);
    assert!(!admit(epoch + 1, fence).await?);
    let mut stale = fence;
    stale.character_lease_generation += 1;
    assert!(!admit(epoch, stale).await?);
    if !active {
        return Ok(());
    }
    owner.admit_progression_session(admitted).await;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native content")?;
    let actor = admitted.runtime_actor.ok_or("Character actor")?;
    let point = {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let policy = runtime.companion_policy(&recipe.creature).map_err(debug)?;
        let (x, y, z) = recipe.home;
        let spawn = oteryn_gameplay_entities::carrier::ActivationSpawnPoint::from((
            (i32::from(x), i32::from(y), i16::from(z)),
            recipe.respawn_ms,
            recipe.creature.clone(),
            u64::try_from(policy.maximum_health)?,
            policy.blocked_by_nearby_players,
        ));
        runtime
            .begin_activation_spawn_sources(vec![(vec![spawn], 5_000)])
            .map_err(debug)?;
        runtime.realize_activation_spawn_window(0).map_err(debug)?;
        let (point, _, live) = runtime.spawn_point_creatures()[0];
        assert!(live.is_some());
        runtime
            .bind_world_spawn_source(point.source, &recipe.key, epoch)
            .map_err(debug)?;
        point
    };
    let queue = owner.states.attack.lock().await.kills().clone();
    for kill in 1..=recipe.kill_goal {
        let now = owner.owner_now();
        {
            let mut runtime = owner.runtime.lock().await;
            let target = runtime.spawn_point_creatures()[0]
                .2
                .ok_or("live Mamma Longlegs")?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(debug)?;
            let health = runtime.companion_snapshot(target).map_err(debug)?.health;
            runtime
                .borrow_exact_actor_commit_at(now.get() / 1000)
                .commit_damage_for_bound_attacker(
                    target,
                    actor,
                    CommandRef::new(
                        session,
                        CommandId::new(20_000 + u64::from(kill)).map_err(debug)?,
                    ),
                    0,
                    crate::foundation::OwnerDamageCommand {
                        target: recipe.creature.as_bytes(),
                        occurrence: session.as_bytes(),
                        binding: b"spider-nest-credited-death",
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
                    now.get() / 1000,
                    Some(now),
                );
            }
        }
        super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[]).await?;
        let progress: i64 = sqlx::query_scalar(
            "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1",
        )
        .bind(&recipe.achievement)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(progress, i64::from(kill));
        assert_eq!(admit(epoch, fence).await?, kill < recipe.kill_goal);
        if kill < recipe.kill_goal {
            let mut runtime = owner.runtime.lock().await;
            let clock = now.get() + u64::from(kill) * (recipe.respawn_ms * 1000 + 5_000_000);
            crate::gameplay_transport::drive_owner_spawns(&mut runtime, clock);
            let due = runtime
                .pending_respawn(point)
                .ok_or("scheduled boss return")?
                .due_micros;
            crate::gameplay_transport::drive_owner_spawns(&mut runtime, due);
            crate::gameplay_transport::drive_owner_spawns(&mut runtime, due + 4_200_000);
        }
    }
    let earned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(&recipe.achievement)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(earned, 1);
    Ok(())
}
