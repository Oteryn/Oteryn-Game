//! Mirror Image is reactive everywhere: its pinned Lua has no scene/zone predicate.
//! Use an actual pinned source map/native body and real Character writers;
//! no fictional boss recipe or source-coordinate authority is introduced.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, reset};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use sqlx::ConnectOptions;

#[test]
fn srx3_mirror_actual_auto_attack_publishes_current_character_vocation_postgres() -> TestResult {
    run_auto_attack(AutoAttackCase::Mirror)
}

#[test]
fn encounter_reflection_applies_to_a_live_auto_attack_postgres() -> TestResult {
    run_auto_attack(AutoAttackCase::Reflection)
}

#[test]
fn srx3_auto_attack_expires_fourth_taint_with_database_clock_ahead() -> TestResult {
    run_auto_attack(AutoAttackCase::ExpiringTaints)
}

#[test]
fn srx3_auto_attack_keeps_fourth_taint_with_database_clock_behind() -> TestResult {
    run_auto_attack(AutoAttackCase::LateClockSample)
}

#[test]
fn srx3_auto_attack_rejects_detached_taints_after_the_target_is_cleared() -> TestResult {
    run_auto_attack(AutoAttackCase::CancelledSource)
}

#[derive(Clone, Copy)]
enum AutoAttackCase {
    Mirror,
    Reflection,
    CancelledSource,
    ExpiringTaints,
    LateClockSample,
}

fn run_auto_attack(case: AutoAttackCase) -> TestResult {
    let creature = match case {
        AutoAttackCase::Mirror | AutoAttackCase::CancelledSource => "oteryn:creature.mirror_image",
        AutoAttackCase::Reflection => "oteryn:creature.sand_vortex",
        AutoAttackCase::ExpiringTaints | AutoAttackCase::LateClockSample => "oteryn:creature.bony_sea_devil",
    };
    let cancelled = matches!(case, AutoAttackCase::CancelledSource);
    let mirror = matches!(case, AutoAttackCase::Mirror) || cancelled;
    let late_sample = matches!(case, AutoAttackCase::LateClockSample);
    let expiring = matches!(case, AutoAttackCase::ExpiringTaints | AutoAttackCase::LateClockSample);
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("srx3-soul-war-auto", move || {
        run(async move |admin| {
            reset();
            let scene = super::srx3_activity_source_fixture::SourceScene::new(
                crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsGreed,
                MovementLocalPosition {
                    // Crystal soul_war.lua:362 pairs this waiting tile with the boss arrival.
                    x: if expiring { 33747 } else { 33776 },
                    y: if expiring { 31671 } else { 31665 },
                    floor: 14,
                },
            )?;
            let room = &scene.room;
            let pin = &scene.pin;
            let deps = Dependencies::with_content_and_capacity(
                pin.clone(),
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                8,
            )?;
            let active = scene
                .controller
                .active()
                .ok_or("actual native activation")?;
            let native = active
                .native_gameplay()
                .ok_or("actual full native gameplay")?;
            assert!(native.qualifies_soul_war_callbacks(native.source_digest()));
            let mut h = Harness::create_with_admission_seed(admin, "srx3_mirror_auto", false, false)
                .await?;
            if expiring {
                sqlx::raw_sql(OVERRIDE_TAINT_CLOCK).execute(&h.pool).await?;
                // Only new PostgreSQL sessions take the fixture database's search path.
                h.root = crate::durability::DurabilityRoot::connect_test_runtime(
                    h.pool.connect_options().to_url_lossy().as_str(),
                )?;
                assert!(h.root.maintain_ready_once().await?);
            }
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            super::srx3_activity_source_fixture::install_scene(
                &mut owner,
                &scene,
                crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsGreed,
            )?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, pin).await?;
            let mut admitted = deps.admitted;
            // The expiry case must land a lethal hit through Bony Sea Devil's block.
            let level = if expiring { 1999 } else { 500 };
            super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, level)
                .await?;
            let player = admitted.runtime_actor.ok_or("actual admitted player")?;
            let (image, target, creature_health) = {
                let mut runtime = owner.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                let origin = runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position();
                let at = [(1, 0), (0, 1), (-1, 0), (0, -1)]
                    .into_iter()
                    .map(|(x, y)| MovementLocalPosition {
                        x: origin.x + x,
                        y: origin.y + y,
                        floor: origin.floor,
                    })
                    .find(|at| {
                        room.movement_cells().index().lookup(
                            room.movement_cells().scope(),
                            crate::content::LogicalCell {
                                x: at.x,
                                y: at.y,
                                z: i32::from(at.floor),
                            },
                        ) == Ok(crate::content::CollisionClass::Walkable)
                            && runtime.native_summon_cell_free(*at)
                    })
                    .ok_or("real adjacent walkable native cell")?;
                let image = runtime
                    .spawn_arena_opponent(creature, at, |r, p| {
                        Some(p == at && r.native_summon_cell_free(p))
                    })
                    .map_err(debug)?;
                if expiring {
                    runtime.set_test_creature_health(image, 1).map_err(debug)?;
                }
                assert_eq!(
                    runtime
                        .soul_war_health_callback(image)
                        .map_err(debug)?
                        .is_some(),
                    mirror || expiring,
                );
                let row = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .find(|row| row.actor == image)
                    .ok_or("actual visible source image")?;
                (
                    image,
                    oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                        identity: image.placement_identity(),
                        generation: row.generation,
                    },
                    runtime.companion_snapshot(image).map_err(debug)?.health,
                )
            };
            assert_eq!(
                owner
                    .select_attack_target(player, admitted.game_session_id, 947, Some(target))
                    .await,
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
            if expiring {
                if late_sample {
                    late_clock_sample_swing(&h, &owner, player, admitted.game_session_id).await?;
                } else {
                    expire_during_swing(&h, &owner, player, admitted.game_session_id, image).await?;
                }
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            owner
                .refresh_attack_weapon(player, admitted.game_session_id)
                .await;
            let player_health = {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .read_owned_player_state_test_snapshot(
                        &runtime,
                        player,
                        admitted.game_session_id,
                    )
                    .ok_or("live attacker")?
                    .vitals()
                    .health
            };
            if mirror {
                {
                // Stall the exact taint read, then exercise the Channel runtime
                // independently while the swing is waiting on PostgreSQL.
                let mut blocker = h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_character_soul_war IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *blocker)
                    .await?;
                let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                    .fetch_one(&mut *blocker)
                    .await?;
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(3))
                    .ok_or("semantic swing clock")?;
                let swing = owner.drain_auto_attacks();
                tokio::pin!(swing);
                let waiting = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    loop {
                        let blocked: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE relation='game_character_soul_war'::regclass AND NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
                        ).bind(blocker_pid).fetch_one(&h.pool).await?;
                        if blocked {
                            return Ok::<_, sqlx::Error>(());
                        }
                        tokio::task::yield_now().await;
                    }
                });
                tokio::select! {
                    result = waiting => result??,
                    () = &mut swing => return Err("swing completed before reaching the blocked taint read".into()),
                }
                assert!(
                    owner.runtime.try_lock().is_ok(),
                    "the taint read held the entire Channel runtime"
                );
                let permit = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    owner.spell_lane.acquire(),
                )
                .await?
                .map_err(|_| "unresolved spell lane during a detached read")?;
                drop(permit);
                if cancelled {
                    assert_eq!(
                        owner.select_attack_target(player, admitted.game_session_id, 948, None).await,
                        oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
                    );
                }
                blocker.rollback().await?;
                swing.await;
                }
                if cancelled {
                    use crate::foundation::{CommandId, CommandRef};
                    let runtime = owner.runtime.lock().await;
                    assert_eq!(runtime.companion_snapshot(image).map_err(debug)?.health, creature_health);
                    let lineage = CommandRef::new(admitted.game_session_id, CommandId::new(947).map_err(debug)?);
                    assert!(runtime.current_soul_war_player_source(
                        player, admitted.game_session_id, Some(lineage), owner.owner_now().get(),
                    ).map_err(debug)?.is_none());
                    drop(runtime);
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    return h.cleanup().await;
                }
            }
            for _ in 0..16 {
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(3))
                    .ok_or("semantic swing clock")?;
                owner
                    .refresh_attack_weapon(player, admitted.game_session_id)
                    .await;
                owner.drain_auto_attacks().await;
                let runtime = owner.runtime.lock().await;
                if !runtime.contains_live_creature(image)
                    || (!mirror
                        && runtime.companion_snapshot(image).map_err(debug)?.health
                            < creature_health)
                {
                    break;
                }
            }
            if mirror {
                let runtime = owner.runtime.lock().await;
                assert!(
                    !runtime.contains_live_creature(image),
                    "real auto attack must resolve current native vocation and execute Mirror callback"
                );
                let children = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .filter_map(|row| runtime.companion_snapshot(row.actor).ok())
                    .filter(|snapshot| {
                        snapshot
                            .state
                            .policy
                            .definition_key
                            .ends_with("_s_apparition")
                    })
                    .collect::<Vec<_>>();
                assert_eq!(children.len(), 1);
                assert_eq!(
                    children[0].health, children[0].maximum_health,
                    "original swing is lost; source birth is full native health"
                );
            } else {
                let runtime = owner.runtime.lock().await;
                let landed = creature_health
                    - runtime
                        .companion_snapshot_including_dead(image)
                        .map_err(debug)?
                        .health;
                let states = owner.states.spell_states.lock().await;
                let after = states
                    .read_owned_player_state_test_snapshot(
                        &runtime,
                        player,
                        admitted.game_session_id,
                    )
                    .ok_or("live attacker")?
                    .vitals();
                assert!(landed > 0, "the real swing must hit the encounter creature");
                assert_eq!(
                    after.health,
                    player_health - u32::try_from(landed)?.min(after.max_health.div_ceil(100)),
                    "Sand Vortex returns 100% physical damage, subject to the attacker HP cap",
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })?;
    eprintln!("Actual auto attack elapsed {:?}", started.elapsed());
    Ok(())
}

async fn expire_during_swing(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    player: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::soul_war::TAINT_DURATION_SECONDS;
    use std::time::Duration;

    let now = owner.owner_now().checked_add(3_000_000).map_err(debug)?;
    owner.refresh_attack_weapon_at(player, session, now).await;

    let mut historical = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *historical)
        .await?;
    let expires_at: i64 = sqlx::query_scalar(
        "INSERT INTO game_character_soul_war (character_id, teleport_access, defeated_bosses, first_taint_at, megalomania_completed, final_reward_claimed) \
         VALUES (encode($1,'hex')::uuid, true, 15, floor(extract(epoch FROM pg_catalog.clock_timestamp()))::bigint + 7 - $2, false, false) \
         RETURNING first_taint_at + $2",
    )
    .bind(super::fixture::id(41).as_slice())
    .bind(TAINT_DURATION_SECONDS)
    .fetch_one(&mut *historical)
    .await?;
    sqlx::query("INSERT INTO auto_taint_clock.deadline (shift) VALUES (interval '4 seconds')")
        .execute(&mut *historical)
        .await?;
    historical.commit().await?;

    let permit = owner
        .spell_lane
        .acquire()
        .await
        .map_err(|_| "unresolved spell lane")?;
    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_soul_war IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let swing = owner.drain_auto_attacks_at(now);
    tokio::pin!(swing);
    let blocked_at = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let blocked_at: Option<i64> = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint \
                 FROM pg_locks WHERE relation='game_character_soul_war'::regclass \
                 AND NOT granted AND $1=ANY(pg_blocking_pids(pid)) LIMIT 1",
            )
            .bind(blocker_pid)
            .fetch_optional(&h.pool)
            .await?;
            if let Some(blocked_at) = blocked_at {
                return Ok::<_, sqlx::Error>(blocked_at);
            }
        }
    });
    tokio::select! {
        result = blocked_at => assert!(result?? < expires_at, "the swing observed live taints"),
        () = &mut swing => return Err("swing did not reach the detached taint read".into()),
    }
    blocker.rollback().await?;
    let expiry = sqlx::query("SELECT pg_sleep_until(to_timestamp($1::bigint::double precision) + interval '100 milliseconds')")
        .bind(expires_at - 4)
        .execute(&h.pool);
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(5), expiry) => {
            result??;
        }
        () = &mut swing => return Err("swing completed with the spell lane held".into()),
    }
    drop(permit);
    swing.await;

    let runtime = owner.runtime.lock().await;
    let source = runtime
        .current_soul_war_player_source(
            player,
            session,
            Some(CommandRef::new(session, CommandId::new(947).map_err(debug)?)),
            now.get(),
        )
        .map_err(debug)?
        .ok_or("the real swing published its Soul War source")?;
    assert!(source.realm.is_some(), "player is in the Soul War realm");
    assert_eq!(
        source.taints, 0,
        "the published swing source must drop expired taints"
    );
    assert!(
        !runtime.contains_live_creature(target),
        "the lethal swing killed the creature"
    );
    Ok(())
}

// Only the taint read's standalone clock query waits. The real clock, scope
// reads and swing publication keep running on their normal paths.
const OVERRIDE_TAINT_CLOCK: &str = "
    CREATE SCHEMA auto_taint_clock;
    CREATE TABLE auto_taint_clock.deadline (expiry timestamptz, shift interval NOT NULL);
    CREATE FUNCTION auto_taint_clock.clock_timestamp() RETURNS timestamptz
    LANGUAGE plpgsql VOLATILE AS $clock$
    DECLARE
        sample timestamptz;
        expires timestamptz;
        offset_by interval;
    BEGIN
        IF current_query() LIKE 'SELECT floor(extract(epoch FROM clock_timestamp())%' THEN
            SELECT expiry, shift INTO expires, offset_by FROM auto_taint_clock.deadline;
            IF expires IS NOT NULL THEN
                PERFORM pg_sleep_until(expires - offset_by - interval '2 seconds');
            END IF;
            sample := pg_catalog.clock_timestamp() + COALESCE(offset_by, interval '0 seconds');
            IF expires IS NOT NULL AND sample >= expires THEN
                RAISE EXCEPTION 'test clock sampled after the live-taint window';
            END IF;
            RETURN sample;
        END IF;
        RETURN pg_catalog.clock_timestamp();
    END
    $clock$;
    DO $setup$
    BEGIN
        EXECUTE format('ALTER DATABASE %I SET search_path = public, auto_taint_clock, pg_catalog',
                       current_database());
    END
    $setup$;
";

async fn late_clock_sample_swing(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    player: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::soul_war::TAINT_DURATION_SECONDS;

    let now = owner.owner_now().checked_add(3_000_000).map_err(debug)?;
    owner.refresh_attack_weapon_at(player, session, now).await;
    let mut historical = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *historical)
        .await?;
    let expiry: i64 = sqlx::query_scalar(
        "INSERT INTO game_character_soul_war (character_id, teleport_access, defeated_bosses, first_taint_at, megalomania_completed, final_reward_claimed) \
         VALUES (encode($1,'hex')::uuid, true, 15, floor(extract(epoch FROM pg_catalog.clock_timestamp()))::bigint + 7 - $2, false, false) \
         RETURNING first_taint_at + $2",
    )
    .bind(super::fixture::id(41).as_slice())
    .bind(TAINT_DURATION_SECONDS)
    .fetch_one(&mut *historical)
    .await?;
    sqlx::query("INSERT INTO auto_taint_clock.deadline VALUES (to_timestamp($1::bigint::double precision), interval '-4 seconds')")
        .bind(expiry)
        .execute(&mut *historical)
        .await?;
    historical.commit().await?;

    // Pass the wall-clock expiry before the read. The read counts its own transit
    // against the taint, so a delay inside the clock query would expire it.
    sqlx::query("SELECT pg_sleep_until(to_timestamp($1::bigint::double precision) + interval '2 seconds')")
        .bind(expiry)
        .execute(&h.pool)
        .await?;
    owner.drain_auto_attacks_at(now).await;
    let runtime = owner.runtime.lock().await;
    let source = runtime
        .current_soul_war_player_source(
            player,
            session,
            Some(CommandRef::new(session, CommandId::new(947).map_err(debug)?)),
            now.get(),
        )
        .map_err(debug)?
        .ok_or("the real swing published its Soul War source")?;
    assert!(source.realm.is_some(), "player is in the Soul War realm");
    assert_eq!(source.taints, 4, "the fourth taint is still live");
    Ok(())
}
