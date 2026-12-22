//! Actual physical defeat and source-composed Teleport return; no fabricated terminal row.

use super::{
    TestResult,
    fixture::{Harness, debug},
    srx3_native_source_cast_fixtures::NativeOwnerClock,
};

use crate::foundation::RuntimeScopeRefV1;

use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

use oteryn_gameplay_combat_rules::attack::AttackConstants;
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
use oteryn_protocol_oteryn::{boss_encounter as wire, world_spatial_entities::EntityRef};
use oteryn_simulation_determinism::SemanticTimeMicros;

pub(super) async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("real Vemiath Instance fence")?;
    let player = admitted.runtime_actor.ok_or("real Vemiath Player")?;
    let registered = owner
        .activity_runtimes
        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
        .ok_or("real Vemiath runtime")?;
    let view = owner.runtime_view(&registered);
    let clock = NativeOwnerClock::new(&view);
    clock.set(view.owner_now().get());
    super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
    super::first_step_statics::load_first_step_statics(&view)?;
    let (boss, target) = {
        let runtime = view.runtime.lock().await;
        let creature = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|c| runtime.matches_live_creature_identity(c.actor, b"oteryn:creature.vemiath"))
            .ok_or("unchanged native source Vemiath")?;
        (
            creature.actor,
            EntityRef {
                identity: creature.actor.placement_identity(),
                generation: creature.generation,
            },
        )
    };
    // A retained source turn can move Vemiath during the approach. Read the
    // current positions after settling that work and walk only the next step.
    for _ in 0..32 {
        super::srx3_activity_source_fixture::settle_native_work(&view).await?;
        let route = {
            let runtime = view.runtime.lock().await;
            let occupied = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .map(|c| runtime.read_actor_position(c.actor).map(|p| p.position()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(debug)?;
            super::srx3_primal_terminal::source_route(
                view.effective_movement_cells(),
                runtime.read_actor_position(player).map_err(debug)?.position(),
                runtime.read_actor_position(boss).map_err(debug)?.position(),
                &occupied,
                true,
            )?
        };
        let Some(direction) = route.first().copied() else {
            break;
        };
        let (step, _) = view
            .ordinary_paced_step(player, admitted.game_session_id, direction, None, None)
            .await;
        assert_eq!(
            step.disposition,
            oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
        );
        clock.set(view.owner_now().get() + 1_000_000);
    }
    super::srx3_activity_source_fixture::settle_native_work(&view).await?;
    {
        let mut runtime = view.runtime.lock().await;
        let from = runtime.read_actor_position(player).map_err(debug)?.position();
        let to = runtime.read_actor_position(boss).map_err(debug)?.position();
        assert!(
            from.floor == to.floor && from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) == 1,
            "actual Vemiath approach ends in melee range: {from:?} to {to:?}"
        );
        let original = runtime
            .companion_snapshot(boss)
            .map_err(debug)?
            .maximum_health;
        assert!(original > 1);
        // Historical initial injury only: final damage, causal shares, death,
        // corpse, Quest result and terminal state all use their production owners.
        runtime.set_test_creature_health(boss, 1).map_err(debug)?;
        assert_eq!(
            runtime
                .companion_snapshot(boss)
                .map_err(debug)?
                .maximum_health,
            original
        );
        assert!(
            runtime
                .borrow_combat_death()
                .current_session_damage_shares(boss)
                .map_err(debug)?
                .is_empty()
        );
        assert!(!runtime.retains_corpse_projection(boss));
    }
    let mut now = view.owner_now().get();
    assert_eq!(
        view.select_attack_target(player, admitted.game_session_id, 944, Some(target))
            .await,
        AttackIntentDisposition::Ok
    );
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    assert_eq!(
        view.set_fight_modes(player, admitted.game_session_id, modes).await,
        AttackIntentDisposition::Ok
    );
    let interval = AttackConstants::checked_in()
        .ok_or("actual attack cadence")?
        .attack_interval_micros();
    for _ in 0..32 {
        clock.set(now);
        let _ = view.chase_step_now(player, admitted.game_session_id).await;
        h.root.await_ready().await?;
        let turn = SemanticTimeMicros::from_micros(now);
        view.refresh_attack_weapon_at(player, admitted.game_session_id, turn)
            .await;
        h.root.await_ready().await?;
        view.drain_auto_attacks_at(turn).await;
        if view.runtime.lock().await.retains_corpse_projection(boss) {
            break;
        }
        now = now.checked_add(interval).ok_or("actual next swing")?;
    }
    assert!(
        view.runtime.lock().await.retains_corpse_projection(boss),
        "actual physical Vemiath final hit"
    );
    assert_eq!(
        view.drain_kill_rewards(admitted.game_session_id).await,
        crate::gameplay_transport::kill_reward::DrainOutcome::Drained
    );
    drop(clock);
    drop(view);
    let RuntimeScopeRefV1::Instance { instance_id, .. } = fence.runtime_scope else {
        return Err("actual Vemiath Instance".into());
    };
    let (terminal, deadline, now): (i64, i64, i64) = sqlx::query_as(
        "SELECT terminal_at,exit_deadline,floor(extract(epoch FROM clock_timestamp())*1000)::bigint
         FROM game_boss_room_activities WHERE instance_id=encode($1,'hex')::uuid
           AND boss_key='oteryn:boss.vemiath' AND state=2",
    )
    .bind(instance_id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(deadline - terminal, 60_000);
    let remaining = u64::try_from((deadline - now).max(0))?;
    assert!(remaining < 60_000);
    // The return writer uses the fixture quest clock in whole Unix seconds.
    let due_second = deadline.div_euclid(1_000) + i64::from(deadline.rem_euclid(1_000) != 0);
    owner.root.set_test_quest_clock(due_second).map_err(debug)?;
    let mut frames = Vec::new();
    let (_, reply, barrier) = super::boss_activity_fixtures::exchange_command_capture(
        owner,
        admitted,
        "oteryn:boss.vemiath",
        true,
        wire::COMMAND_TYPE_BOSS_DEFEATED,
        &mut frames,
    )
    .await?;
    assert!(matches!(reply, wire::BossActivityReply::Accepted { .. }));
    assert!(barrier.is_some(), "actual native scope99 return");
    assert!(matches!(
        admitted
            .item_fence
            .ok_or("returned actual fence")?
            .runtime_scope,
        RuntimeScopeRefV1::Channel { .. }
    ));
    let runtime = owner.runtime.lock().await;
    let position = runtime
        .read_actor_position(admitted.runtime_actor.ok_or("returned actual Player")?)
        .map_err(debug)?
        .position();
    assert_eq!(
        (position.x, position.y, position.floor),
        (34001, 31820, 15),
        "native return lands at the actual source34111 Teleport destination"
    );
    drop(runtime);
    let stored:(i32,i32,i16)=sqlx::query_as("SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        stored,
        (34001, 31820, 15),
        "durable position agrees with the physical return"
    );
    assert!(!frames.is_empty());
    Ok(())
}
