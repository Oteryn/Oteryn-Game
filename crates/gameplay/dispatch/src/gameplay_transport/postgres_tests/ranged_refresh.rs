use super::full_world_support::{TestResult, world_scenario};
use super::kill_reward_e2e_fixtures::scenario_thread;
use std::future::{Future, poll_fn};
use std::task::Poll;

#[test]
fn ranged_refresh_leaves_positions_available_while_spell_state_is_busy() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(
        "ranged-refresh-contention",
        scenario_thread::LARGE_STACK_BYTES,
        || {
            world_scenario!(
                "ranged_refresh_busy",
                |h,
                 _request,
                 seal,
                 authority,
                 world_id,
                 native,
                 world,
                 cells,
                 room,
                 pin,
                 deps,
                 actor,
                 session,
                 owner,
                 fence,
                 admitted| {
                    let mut tx = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica")
                        .execute(&mut *tx)
                        .await?;
                    let initial_ammo = 100;
                    for (seed, key, quantity, slot) in [
                        (70, "oteryn:item.tibia.i3350", 1, 6_i16),
                        (71, "oteryn:item.tibia.i3447", initial_ammo, 10),
                    ] {
                        sqlx::raw_sql(sqlx::AssertSqlSafe(
                            crate::durability::item_fee_burn::test_support::item(
                                seed,
                                key,
                                "definition-r1",
                                quantity,
                            ),
                        ))
                        .execute(&mut *tx)
                        .await?;
                        sqlx::query(
                            "INSERT INTO game_character_equipment_slots
                                (character_id, world_id, slot, item_instance_id, placed_transaction_id)
                             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3,
                                     encode($4,'hex')::uuid, encode($4,'hex')::uuid)",
                        )
                        .bind(id(41).as_slice())
                        .bind(id(42).as_slice())
                        .bind(slot)
                        .bind(id(seed).as_slice())
                        .execute(&mut *tx)
                        .await?;
                    }
                    tx.commit().await?;

                    step_west(&mut owner, actor, session).await?;
                    assert_eq!(step_west(&mut owner, actor, session).await?, TRADE_CELL);
                    let now = owner.owner_now();
                    {
                        let mut runtime = owner.runtime.lock().await;
                        let rat = runtime
                            .realize_native_qualification_spawn(
                                pin.clone(),
                                "oteryn:creature.rat",
                                RAT_CELL,
                            )
                            .map_err(debug)?;
                        let target = EntityRef {
                            identity: rat.actor.placement_identity(),
                            generation: rat.actor.actor_local_generation(),
                        };
                        assert_eq!(
                            owner.states.attack.lock().await.set_target(
                                &runtime,
                                Some(&room),
                                actor,
                                session,
                                now,
                                Some(target),
                                1,
                            ),
                            AttackIntentDisposition::Ok
                        );
                    }
                    let outcome: TestResult = async {
                        let held = owner.states.spell_states.lock().await;
                        let mut refresh =
                            std::pin::pin!(owner.refresh_attack_weapon_at(actor, session, now));
                        let mut parked = 0_u32;
                        tokio::time::timeout(Duration::from_secs(5), async {
                            // The refresh rests between polls, so a lock it keeps across a
                            // wait blocks the position read here.
                            while poll_fn(|cx| Poll::Ready(refresh.as_mut().poll(cx)))
                                .await
                                .is_pending()
                            {
                                parked += 1;
                                let position = tokio::time::timeout(
                                    Duration::from_secs(1),
                                    owner.observe_actor_position(actor),
                                )
                                .await;
                                if !matches!(position, Ok(Some(_))) {
                                    return Err("ranged weapon refresh must leave positions available");
                                }
                                tokio::time::sleep(Duration::from_millis(1)).await;
                            }
                            Ok(())
                        })
                        .await??;
                        drop(held);
                        if parked == 0 {
                            return Err("the refresh never waited, so nothing was contended".into());
                        }

                        owner.drain_auto_attacks_at(now).await;
                        let quantity: i64 = sqlx::query_scalar(
                            "SELECT quantity FROM game_item_instances
                             WHERE item_instance_id=encode($1,'hex')::uuid",
                        )
                        .bind(id(71).as_slice())
                        .fetch_one(&h.pool)
                        .await?;
                        if quantity != i64::from(initial_ammo - 1) {
                            return Err(format!("one shot must use one bolt, {quantity} left").into());
                        }
                        Ok(())
                    }
                    .await;
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    // A failed check still removes its database.
                    let cleanup = h.cleanup().await;
                    outcome?;
                    cleanup
                }
            )
        },
    )
}
