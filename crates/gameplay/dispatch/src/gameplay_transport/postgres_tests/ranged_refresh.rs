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
                    {
                        let _held = owner.states.spell_states.lock().await;
                        let mut refresh =
                            std::pin::pin!(owner.refresh_attack_weapon_at(actor, session, now));
                        tokio::time::timeout(
                            Duration::from_secs(5),
                            poll_fn(|cx| {
                                let refreshed = refresh.as_mut().poll(cx);
                                let mut position =
                                    std::pin::pin!(owner.observe_actor_position(actor));
                                assert!(
                                    matches!(position.as_mut().poll(cx), Poll::Ready(Some(_))),
                                    "ranged weapon refresh must leave positions available"
                                );
                                refreshed
                            }),
                        )
                        .await?;
                    }

                    owner.drain_auto_attacks_at(now).await;
                    let quantity: i64 = sqlx::query_scalar(
                        "SELECT quantity FROM game_item_instances
                         WHERE item_instance_id=encode($1,'hex')::uuid",
                    )
                    .bind(id(71).as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(quantity, i64::from(initial_ammo - 1));
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    h.cleanup().await
                }
            )
        },
    )
}
