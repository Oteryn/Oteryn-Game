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
    let select = || owner.select_attack_target_with_refusal(actor, session, 2, Some(entity));
    let before = health(owner, target).await?;
    if matches!(mode, 27 | 28) {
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
        if mode == 27 {
            let mut lock = h.pool.begin().await?;
            sqlx::query("SELECT item_instance_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid FOR UPDATE")
                .bind(id(180).as_slice()).fetch_one(&mut *lock).await?;
            let selection = tokio::time::timeout(Duration::from_millis(250), select()).await;
            assert!(matches!(selection?, Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Busy)));
            // PostgreSQL still holds the worn row. An unrelated admission can take its ledger.
            let mut admission = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN EXCLUSIVE MODE NOWAIT")
                .execute(&mut *admission).await?;
            admission.rollback().await?;
            assert_eq!(owner.push_creature_now(peer, peer_session, push).await, CreaturePushDisposition::Moved);
            lock.rollback().await?;
        } else {
            // Ground movement itself reads game_item_instances on staging. Check
            // that relation separately, then race movement against only equipment.
            let (arrived, resume) = pause_equipment(EquipmentCheckpoint::Selection);
            let lock_items = async {
                tokio::time::timeout(DEADLINE, arrived).await??;
                let mut lock = h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_item_instances IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *lock).await?;
                resume.send(()).map_err(|_| "attack dropped the checkpoint")?;
                Ok::<_, Box<dyn std::error::Error>>(lock)
            };
            let (selection, lock) = tokio::time::timeout(DEADLINE, async {
                tokio::try_join!(async { Ok(select().await) }, lock_items)
            }).await??;
            assert!(matches!(selection, Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Busy)));
            lock.rollback().await?;
            let (arrived, resume) = pause_equipment(EquipmentCheckpoint::Selection);
            let move_while_locked = async {
                tokio::time::timeout(DEADLINE, arrived).await??;
                let mut lock = h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_character_equipment_state IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *lock).await?;
                resume.send(()).map_err(|_| "attack dropped the checkpoint")?;
                Ok::<_, Box<dyn std::error::Error>>(lock)
            };
            let (selection, lock) = tokio::time::timeout(DEADLINE, async {
                tokio::try_join!(async { Ok(select().await) }, move_while_locked)
            }).await??;
            assert!(matches!(selection, Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Busy)));
            // The push resumes a detached lane read. Start it after the
            // competing selection returns Busy, with the SQL lock still held.
            let moved = tokio::time::timeout(
                Duration::from_millis(250),
                owner.push_creature_now(peer, peer_session, push),
            )
            .await?;
            assert_eq!(moved, CreaturePushDisposition::Moved);
            lock.rollback().await?;
        }
        assert_eq!(select().await.map_err(debug)?, AttackIntentDisposition::Ok);
        return Ok(());
    }
    if mode == 29 {
        let (arrived, resume) = pause_equipment(EquipmentCheckpoint::Selection);
        let retire = async {
            tokio::time::timeout(DEADLINE, arrived).await??;
            let mut runtime = owner.runtime.lock().await;
            let (target_session, _) = runtime.present_player_lease(target).map_err(debug)?;
            runtime.remove_terminal_session(target_session, target).map_err(debug)?;
            resume.send(()).map_err(|_| "attack dropped the checkpoint")?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (selection, ()) = tokio::time::timeout(DEADLINE, async {
            tokio::try_join!(async { Ok(select().await) }, retire)
        }).await??;
        assert_eq!(selection.map_err(debug)?, AttackIntentDisposition::TargetNotVisible);
        return Ok(());
    }
    if mode == 34 {
        use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

        let (arrived, resume) = pause_equipment(EquipmentCheckpoint::Selection);
        let change_modes = async {
            tokio::time::timeout(DEADLINE, arrived).await??;
            let lane = tokio::time::timeout(Duration::from_millis(250), owner.spell_lane.acquire())
                .await?
                .map_err(|_| "equipment staging held the spell lane")?;
            drop(lane);
            assert_eq!(
                owner.set_fight_modes(actor, session, attack::FightModes::DEFAULT).await,
                AttackIntentDisposition::Ok,
            );
            resume.send(()).map_err(|_| "selection dropped the equipment checkpoint")?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (selection, ()) = tokio::time::timeout(DEADLINE, async {
            tokio::try_join!(async { Ok(select().await) }, change_modes)
        }).await??;
        assert_eq!(selection, Err(RefusalDetail::TargetNotAllowed));
        let attack = owner.states.attack.lock().await;
        assert_eq!(attack.combat_state(actor, session, owner.owner_now()).target, None);
        drop(attack);
        assert_eq!(health(owner, target).await?, before);
        assert_eq!(protective_charges(h).await?, vec![(1, 2, true); 2]);
        return Ok(());
    }
    if mode == 32 {
        let (arrived, resume) = pause_equipment(EquipmentCheckpoint::Selection);
        let stop = async {
            tokio::time::timeout(DEADLINE, arrived).await??;
            assert_eq!(owner.select_attack_target(actor, session, 3, None).await,
                AttackIntentDisposition::Ok);
            resume.send(()).map_err(|_| "selection dropped the checkpoint")?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (selection, ()) = tokio::time::timeout(DEADLINE, async {
            tokio::try_join!(async { Ok(select().await) }, stop)
        }).await??;
        assert_eq!(selection, Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::AuthorityChanged));
        assert_eq!(owner.states.attack.lock().await.combat_state(actor, session, owner.owner_now()).target, None);
        return Ok(());
    }
    if mode == 33 {
        assert_eq!(select().await.map_err(debug)?, AttackIntentDisposition::Ok);
        let now = owner.owner_now();
        owner.refresh_attack_weapon_at(actor, session, now).await;
        let mut fault = arm(Point::FreshImpactBusy);
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(fault.try_recv(), Ok(()));
        assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 1);
        assert_eq!(owner.select_attack_target(actor, session, 3, None).await,
            AttackIntentDisposition::Ok);
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 0);
        assert_eq!(health(owner, target).await?, before);
        assert_eq!(protective_charges(h).await?, vec![(1, 2, true); 2]);
        return Ok(());
    }
    if matches!(mode, 30 | 31) {
        assert_eq!(select().await.map_err(debug)?, AttackIntentDisposition::Ok);
        let now = owner.owner_now();
        owner.refresh_attack_weapon_at(actor, session, now).await;
        if mode == 31 {
            let mut fault = arm(Point::FreshImpactBusy);
            owner.drain_auto_attacks_at(now).await;
            assert_eq!(fault.try_recv(), Ok(()));
            assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 1);
        }
        let (arrived, resume) = pause_equipment(EquipmentCheckpoint::DrainStaged);
        let change_mode = async {
            tokio::time::timeout(DEADLINE, arrived).await??;
            assert_eq!(
                owner.set_fight_modes(
                    actor,
                    session,
                    attack::FightModes { secure: true, ..attack::FightModes::DEFAULT },
                ).await,
                AttackIntentDisposition::Ok,
            );
            resume.send(()).map_err(|_| "attack dropped the checkpoint")?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let drain = async {
            owner.drain_auto_attacks_at(now).await;
            Ok(())
        };
        tokio::time::timeout(DEADLINE, async { tokio::try_join!(drain, change_mode) }).await??;
        let attack = owner.states.attack.lock().await;
        assert_eq!(attack.pending_pvp_count(), 0);
        assert_eq!(attack.combat_state(actor, session, now).target, None);
        drop(attack);
        assert_eq!(health(owner, target).await?, before);
        assert_eq!(protective_charges(h).await?, vec![(1, 2, true); 2]);
        return Ok(());
    }
    let selecting = matches!(mode, 22 | 35);
    let checkpoint = match mode {
        22 => EquipmentCheckpoint::Selection,
        23 => EquipmentCheckpoint::PreSwing,
        24 | 25 => EquipmentCheckpoint::Impact,
        26 => EquipmentCheckpoint::Commit,
        35 => EquipmentCheckpoint::SelectionRead,
        _ => return Err("unexpected PvP amulet case".into()),
    };
    if !selecting {
        assert_eq!(select().await.map_err(debug)?, AttackIntentDisposition::Ok);
    }
    let now = owner.owner_now();
    if !selecting {
        owner.refresh_attack_weapon_at(actor, session, now).await;
    }
    if mode == 25 {
        let mut fault = arm(Point::FreshImpactBusy);
        owner.drain_auto_attacks_at(now).await;
        assert_eq!(fault.try_recv(), Ok(()));
        assert_eq!(owner.states.attack.lock().await.pending_pvp_count(), 1);
    }
    let target_session = owner.runtime.lock().await.present_player_lease(target).map_err(debug)?.0;
    if mode == 26 {
        // The fixture seeds custody directly, so install the admission owner's
        // derived defence before exercising a melee hit against that budget.
        let equipment = crate::gameplay_transport::equipment_move::read_current_equipment(owner, target_session)
            .await
            .ok_or("defender equipment")?;
        let native = owner.active_generation.and_then(|active| active.native_gameplay()).ok_or("native")?;
        let defence = crate::gameplay_transport::equipment_move::equipment_effects_owner::equipped_defence(&equipment, native)
            .flatten()
            .ok_or("unarmed defender defence")?;
        let runtime = owner.runtime.lock().await;
        owner.states.spell_states.lock().await.get_mut(&runtime, target, target_session)
            .ok_or("defender state")?
            .install_equipped_defence(Some(defence));
        let mut attack = owner.states.attack.lock().await;
        let max_blocks = crate::combat_attack::AttackConstants::checked_in()
            .ok_or("attack constants")?
            .block
            .max_blocks;
        for _ in 1..max_blocks {
            assert!(attack.take_player_block(&runtime, target, target_session, now).is_some());
        }
        assert_eq!(attack.player_blocks(target, target_session), Some(1));
    }
    let expected_queued = usize::from(matches!(mode, 24..=26));
    let (arrived, resume) = pause_equipment(checkpoint);
    let reached = std::sync::atomic::AtomicBool::new(false);
    let change_revision = async {
        tokio::time::timeout(DEADLINE, arrived).await??;
        reached.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(
            owner.runtime.try_lock().is_ok()
                && owner.states.spell_states.try_lock().is_ok()
                && owner.door.try_lock().is_ok()
                && owner.states.attack.try_lock().is_ok(),
            "{checkpoint:?} holds the Channel across its database work",
        );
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
        if selecting {
            return Ok::<_, Box<dyn std::error::Error>>((Some(select().await), now));
        }
        let mut at = now;
        loop {
            owner.drain_auto_attacks_at(at).await;
            if mode != 26 || reached.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok((None, at));
            }
            // The content digest roots every draw. The one block left can stop a whole fist hit
            // (3-6 damage against 2-4 defence), which commits nothing. Swing again with one block.
            at = at.checked_add(2_000_000).map_err(debug)?;
            owner.refresh_attack_weapon_at(actor, session, at).await;
            let runtime = owner.runtime.lock().await;
            let mut attack = owner.states.attack.lock().await;
            assert!(attack.take_player_block(&runtime, target, target_session, at).is_some());
            assert_eq!(attack.player_blocks(target, target_session), Some(1));
        }
    };
    let ((selection, now), ()) = tokio::time::timeout(DEADLINE, async {
        tokio::try_join!(attempt, change_revision)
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
        assert!(matches!(selection, Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Busy)));
        assert_eq!(select().await.map_err(debug)?, AttackIntentDisposition::Ok);
    } else {
        {
            let attack = owner.states.attack.lock().await;
            if mode == 26 {
                assert_eq!(attack.player_blocks(target, target_session), Some(1));
            }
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
        if mode == 26 {
            assert_eq!(owner.states.attack.lock().await.player_blocks(target, target_session), Some(0));
        }
    }
    Ok(())
}
