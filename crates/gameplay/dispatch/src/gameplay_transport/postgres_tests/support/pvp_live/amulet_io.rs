use super::*;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::pvp_live::faults::{
    EquipmentCheckpoint, Point, arm, pause_equipment,
};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};

const DEADLINE: Duration = Duration::from_secs(5);

pub(super) async fn exercise(
    mode: i16,
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
    target: ExactActorRef,
    entity: EntityRef,
) -> TestResult {
    assert_eq!(
        owner
            .expert_fight_modes(
                actor,
                session,
                1,
                ExpertFightModes {
                    modes: attack::FightModes {
                        secure: false,
                        ..attack::FightModes::DEFAULT
                    },
                    expert: ExpertMode::RedFist,
                }
            )
            .await
            .map_err(debug)?,
        AttackIntentDisposition::Ok
    );
    let select = || owner.select_attack_target(actor, session, 2, Some(entity));
    let before = health(owner, target).await?;
    if mode == 27 {
        let peer =
            observer::initialize_peer(deps, owner, SPLASH_SECOND_SHOOTER, SPLASH_SECOND_SESSION)
                .await?;
        let peer_session = GameSessionId::decode(&id(SPLASH_SECOND_SESSION)).map_err(debug)?;
        assert!(owner.ensure_source_map_initialized().await);
        let push = {
            let mut runtime = owner.runtime.lock().await;
            let content = owner
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or("native")?;
            runtime
                .install_companion_policies(content.policies().clone())
                .map_err(debug)?;
            let key = "oteryn:creature.troll";
            let hp = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
            runtime
                .realize_activation_spawns(vec![(vec![(2, 12, -7)], 60_000, 0, key.into(), hp)])
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let creature = visible.creatures.first().ok_or("push target")?;
            CreaturePushIntent {
                target: EntityRef {
                    identity: creature.actor.placement_identity(),
                    generation: creature.generation,
                },
                destination: owner
                    .wire_position_frame(&runtime)
                    .and_then(|frame| {
                        frame.project(MovementLocalPosition {
                            x: 3,
                            y: 12,
                            floor: -7,
                        })
                    })
                    .ok_or("push destination")?,
            }
        };
        let mut lock = h.pool.begin().await?;
        sqlx::query("SELECT item_instance_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid FOR UPDATE")
            .bind(id(180).as_slice()).fetch_one(&mut *lock).await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *lock)
            .await?;
        let move_while_blocked = async {
            tokio::time::timeout(DEADLINE, async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)) AND query LIKE '%game_character_equipment_slots%FOR UPDATE OF i%')",
                    ).bind(blocker).fetch_one(&h.pool).await?;
                    if waiting { break; }
                    tokio::task::yield_now().await;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            }).await??;
            eprintln!("worn item lookup is blocked in PostgreSQL");
            let moved = tokio::time::timeout(
                Duration::from_millis(250),
                owner.push_creature_now(peer, peer_session, push),
            )
            .await;
            lock.rollback().await?;
            let outcome =
                moved.map_err(|_| "unrelated Channel push waited on the worn-item row")?;
            assert_eq!(outcome, CreaturePushDisposition::Moved);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (selection, movement) = tokio::join!(select(), move_while_blocked);
        movement?;
        assert_eq!(selection, AttackIntentDisposition::Ok);
        return Ok(());
    }
    let checkpoint = match mode {
        22 => EquipmentCheckpoint::Selection,
        23 => EquipmentCheckpoint::PreSwing,
        24 | 25 => EquipmentCheckpoint::Impact,
        26 => EquipmentCheckpoint::Commit,
        _ => return Err("unexpected PvP amulet case".into()),
    };
    if mode != 22 {
        assert_eq!(select().await, AttackIntentDisposition::Ok);
    }
    let now = owner.owner_now();
    if mode != 22 {
        owner.refresh_attack_weapon_at(actor, session, now).await;
    }
    if mode == 25 {
        let mut fault = arm(Point::FreshImpactBusy);
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(fault.try_recv(), Ok(()));
        assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 1);
    }
    let expected_queued = usize::from(matches!(mode, 24..=26));
    let (arrived, resume) = pause_equipment(checkpoint);
    let change_revision = async {
        tokio::time::timeout(DEADLINE, arrived).await??;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let changed = sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(101).as_slice()).execute(&mut *tx).await?;
        assert_eq!(changed.rows_affected(), 1);
        tx.commit().await?;
        eprintln!("{checkpoint:?}: bumped equipment revision during attack");
        resume
            .send(())
            .map_err(|_| "attack dropped the checkpoint")?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let attempt = async {
        if mode == 22 {
            Some(select().await)
        } else {
            owner.drain_auto_attacks_at(now).await;
            None
        }
    };
    let (selection, ()) = tokio::time::timeout(DEADLINE, async {
        tokio::try_join!(async { Ok(attempt.await) }, change_revision)
    })
    .await??;
    assert_eq!(
        health(owner, target).await?,
        before,
        "{checkpoint:?} applied damage"
    );
    assert_eq!(
        protective_charges(h).await?,
        vec![(1, 2, true); 2],
        "{checkpoint:?} spent protection"
    );
    let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(harm, 0, "{checkpoint:?} committed harm");
    if let Some(selection) = selection {
        assert_eq!(selection, AttackIntentDisposition::Rejected);
        assert_eq!(select().await, AttackIntentDisposition::Ok);
    } else {
        {
            let attack = owner.states.attack.lock().await;
            assert_eq!(
                attack.combat_state(actor, session, now).target,
                Some(entity)
            );
            assert_eq!(
                attack.pending_pvp_count(),
                expected_queued,
                "{checkpoint:?} lost the retryable impact"
            );
        }
        owner.drain_auto_attacks_at(now).await;
        let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(harm, 1, "{checkpoint:?} could not retry at the same time");
        assert_eq!(protective_charges(h).await?, vec![(1, 1, true); 2]);
    }
    Ok(())
}
