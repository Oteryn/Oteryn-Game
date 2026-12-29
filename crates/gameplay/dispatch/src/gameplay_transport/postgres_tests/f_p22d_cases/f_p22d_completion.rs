use super::bosstiary_fixtures::{death, settle};
use super::character_title_sources_fixtures::seed_bestiary_kill_history;
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, MigratedDatabaseTemplate, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::combat::CapturedRewardPrincipal;
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
use crate::gameplay_transport::{ComposedFreshAdmission, SeamRooms};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::cyclopedia_tracker::{
    COMMAND_TYPE_BESTIARY_TRACKER, COMMAND_TYPE_BOSSTIARY_TRACKER, TrackerAction, TrackerEntry,
    TrackerRequest, TrackerSnapshot,
};

const RAT: &str = "oteryn:creature.rat";
const BOSS: &str = "oteryn:creature.ferumbras";
// Crystal 201189f8 data-global/monster/mammals/rat.lua:20-29 and src/io/io_bosstiary.hpp:52-55.
const RAT_STAGES: [u32; 3] = [10, 100, 250];
const BOSS_STAGES: [u32; 3] = [1, 3, 5];

#[test]
fn boundary_kills_refresh_only_tracked_entries_with_exact_committed_stages() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let (generation, pin) = activated_with_loot_tables(
            WorldId::decode(&id(42)).map_err(debug)?,
            Some(include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
        let active = generation.active().ok_or("active reward fixture")?;
        let native = active.native_gameplay().ok_or("native reward fixture")?;
        let reward = native.reward_table().row(RAT).map_err(debug)?;
        let race = reward.race.as_ref().ok_or("Rat Bestiary")?;
        let boss = native
            .reward_table()
            .boss(BOSS)
            .ok_or("Ferumbras Bosstiary")?;
        let room = pin.qualified_room().clone();
        let (pin, _, _, _) = pin.into_channel_parts();

        let template = MigratedDatabaseTemplate::create(admin.clone()).await?;
        for (stage, (rat_kills, boss_kills)) in RAT_STAGES.into_iter().zip(BOSS_STAGES).enumerate()
        {
            for tracked in [false, true] {
                let h =
                    Harness::create_from_template(admin.clone(), "p22d_stage_boundary", &template)
                        .await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::with_content(
                    pin.clone(),
                    room.clone(),
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(active);
                owner.rooms = SeamRooms::new(None, Some(&room));
                let mut admitted = deps.admitted;
                deps.initialize(&owner).await;
                owner.admit_progression_session(&mut admitted).await;
                assert!(
                    owner
                        .progression_binding(admitted.game_session_id)
                        .is_some()
                );
                seed_bestiary_kill_history(&h, [(race, rat_kills - 1)]).await?;
                let fence = current_fence(&owner, admitted.game_session_id).await?;
                admitted.item_fence = Some(fence.item_fence());
                {
                    let mut runtime = deps.runtime.lock().await;
                    native
                        .install_companion_policies(&mut runtime)
                        .map_err(debug)?;
                    runtime
                        .initialize_first_entry_position(deps.actor)
                        .map_err(debug)?;
                    runtime
                        .bind_attacker_lease(
                            deps.actor,
                            admitted.game_session_id,
                            CharacterLease::new(
                                CharacterId::decode(fence.character_id.as_bytes())
                                    .map_err(debug)?,
                                fence.character_lease_generation,
                            )
                            .map_err(debug)?,
                        )
                        .map_err(debug)?;
                }
                if tracked {
                    assert_eq!(
                        change(
                            &owner,
                            admitted,
                            COMMAND_TYPE_BESTIARY_TRACKER,
                            TrackerAction::Add,
                            RAT
                        )
                        .await?,
                        expected(false, RAT, rat_kills - 1, RAT_STAGES, false)
                    );
                }
                for _ in 1..boss_kills {
                    let facts = {
                        let mut runtime = deps.runtime.lock().await;
                        death(&mut runtime, fence)?
                    };
                    settle(&owner, facts, boss).await?;
                }
                // The route disallows adding a boss with zero credited kills. Supply tracker
                // membership directly for the first boundary to exercise that read condition.
                assert!(
                    owner
                        .refresh_cyclopedia_tracker(admitted, true)
                        .await
                        .is_empty()
                );
                if tracked && boss_kills == 1 {
                    sqlx::query("INSERT INTO game_character_cyclopedia_tracker (character_id, tracker_kind, creature_key) VALUES (encode($1,'hex')::uuid, 2, $2)")
                    .bind(fence.character_id.as_bytes().as_slice()).bind(BOSS).execute(&h.pool).await?;
                } else if tracked {
                    assert_eq!(
                        change(
                            &owner,
                            admitted,
                            COMMAND_TYPE_BOSSTIARY_TRACKER,
                            TrackerAction::Add,
                            BOSS
                        )
                        .await?,
                        expected(true, BOSS, boss_kills - 1, BOSS_STAGES, false)
                    );
                }

                let boss_death = {
                    let mut runtime = deps.runtime.lock().await;
                    death(&mut runtime, fence)?
                };
                settle(&owner, boss_death, boss).await?;
                queue_rat(&owner, &deps, fence).await?;
                // Crystal iobestiary.cpp:489-506 and io_bosstiary.cpp:192-199 publish
                // the new count after credit. The Oteryn domain 98 contract suppresses
                // refreshes for untracked entries of either kind.
                let boss_after = expected(true, BOSS, boss_kills, BOSS_STAGES, stage == 2);
                let rat_after = expected(false, RAT, rat_kills, RAT_STAGES, stage == 2);
                let boss_push = owner.refresh_cyclopedia_tracker(admitted, true).await;
                drain(&owner, admitted).await?;
                let rat_push = owner.refresh_cyclopedia_tracker(admitted, true).await;
                if tracked {
                    assert_eq!(boss_push, [boss_after]);
                    assert_eq!(rat_push, [rat_after]);
                } else {
                    assert!(boss_push.is_empty());
                    assert!(rat_push.is_empty());
                    assert_eq!(
                        change(
                            &owner,
                            admitted,
                            COMMAND_TYPE_BOSSTIARY_TRACKER,
                            TrackerAction::Add,
                            BOSS
                        )
                        .await?,
                        boss_after
                    );
                    assert_eq!(
                        change(
                            &owner,
                            admitted,
                            COMMAND_TYPE_BESTIARY_TRACKER,
                            TrackerAction::Add,
                            RAT
                        )
                        .await?,
                        rat_after
                    );
                }
                let points: i64 = sqlx::query_scalar("SELECT boss_points::bigint FROM game_character_bosstiary_progress WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2")
                .bind(fence.character_id.as_bytes().as_slice()).bind(BOSS).fetch_one(&h.pool).await?;
                assert_eq!(points, [10, 40, 100][stage]);
                assert!(
                    owner
                        .refresh_cyclopedia_tracker(admitted, true)
                        .await
                        .is_empty()
                );
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
            }
        }
        template.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED boundary_kills_refresh_only_tracked_entries_with_exact_committed_stages"
        );
        Ok(())
    })
}

fn expected(
    boss: bool,
    key: &str,
    kill_count: u32,
    thresholds: [u32; 3],
    completed: bool,
) -> TrackerSnapshot {
    TrackerSnapshot {
        boss,
        entries: vec![TrackerEntry {
            creature_key: key.into(),
            kill_count,
            thresholds,
            completed,
        }],
    }
}

async fn change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u32,
    action: TrackerAction,
    key: &str,
) -> TestResult<TrackerSnapshot> {
    owner
        .execute_cyclopedia_tracker(
            admitted,
            command,
            TrackerRequest::Change {
                action,
                creature_key: key.into(),
            },
        )
        .await?
        .ok_or_else(|| format!("tracker {action:?} {key} refused").into())
}

async fn queue_rat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    let mut runtime = deps.runtime.lock().await;
    let pin = runtime.content_pin().clone();
    let rat = runtime
        .realize_native_qualification_spawn(
            pin,
            RAT,
            MovementLocalPosition {
                x: 1,
                y: 11,
                floor: -7,
            },
        )
        .map_err(debug)?
        .actor;
    runtime
        .commit_monster_lab_damage(rat, b"p22d:rat.lethal", 20)
        .map_err(debug)?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let now = owner.owner_now();
    record_creature_kill(
        &mut runtime,
        KillSink {
            prey: None,
            activity: &[],
            queue: &queue,
            rewards: owner.reward_table(),
            charms: None,
        },
        rat,
        CapturedRewardPrincipal {
            character: CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
            lease_generation: fence.character_lease_generation,
            session: deps.admitted.game_session_id,
            actor: deps.actor,
        },
        now.get() / 1000,
        Some(now),
    );
    assert!(queue.has_session(deps.admitted.game_session_id));
    Ok(())
}

async fn drain(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while owner.drain_kill_rewards(admitted.game_session_id).await != DrainOutcome::Drained {
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat death settlement did not drain".into());
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}
